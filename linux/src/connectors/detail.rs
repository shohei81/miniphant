//! A connector's sheet: adding it, its keys, signing in to its service,
//! checking it and removing it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use mphant_protocol::{Command, Connector, ConnectorState};

use super::page::Page;
use super::sign_in::sign_in;
use super::{group, growing, missing_keys};
use crate::app::App;
use crate::model::MachineId;
use crate::sheets;
use crate::widgets::{self, Pill, Sheet};

/// How the last check of a connector went, while its sheet is open.
#[derive(Clone)]
enum Check {
    Idle,
    Running,
    Works,
    Failed(String),
}

/// A connector's sheet: what it is, and what can be done with it.
pub(super) struct Detail {
    pub(super) sheet: Sheet,
    page: Rc<Page>,
    machine: MachineId,
    pub(super) name: String,
    check: RefCell<Check>,
    busy: Cell<bool>,
}

impl Detail {
    pub(super) fn open(app: &Rc<App>, page: &Rc<Page>, name: &str) -> Option<Rc<Self>> {
        let connector = page.listed(name)?;
        let sheet = Sheet::new(&connector.title, &connector.description, 520);
        let detail = Rc::new(Self {
            sheet,
            page: page.clone(),
            machine: page.machine.clone(),
            name: name.to_owned(),
            check: RefCell::new(Check::Idle),
            busy: Cell::new(false),
        });
        growing(&detail.sheet, 520);
        *page.detail.borrow_mut() = Rc::downgrade(&detail);
        detail.fill(app, &connector);
        // The sheet holds itself while it is open.
        let held = RefCell::new(Some(detail.clone()));
        detail.sheet.dialog.connect_closed(move |_| {
            held.borrow_mut().take();
        });
        detail.sheet.present(&app.window);
        Some(detail)
    }

    fn reload(&self, app: &Rc<App>) {
        self.page.load(app);
    }

    pub(super) fn fill(self: &Rc<Self>, app: &Rc<App>, connector: &Connector) {
        self.draw(app, connector);
    }

    fn draw(self: &Rc<Self>, app: &Rc<App>, connector: &Connector) {
        let content = &self.sheet.content;
        widgets::clear(content);
        widgets::clear(&self.sheet.actions);
        let machine = app
            .state
            .borrow()
            .machine(&self.machine)
            .map(|m| m.name())
            .unwrap_or_default();
        let check = self.check.borrow().clone();
        if connector.state == ConnectorState::Failing
            && !matches!(check, Check::Failed(_) | Check::Works)
            && let Some(problem) = &connector.problem
        {
            content.append(&widgets::error_line(problem));
        }

        let mut facts = Vec::new();
        if !connector.runs.is_empty() {
            facts.push(widgets::settings_row("Runs", &connector.runs, None));
        }
        if let Some(requires) = &connector.requires {
            facts.push(widgets::settings_row(
                &format!("Needs on {machine}"),
                requires,
                None,
            ));
        }
        if let Some(source) = &connector.source {
            facts.push(link_row("About it", source));
        }
        if !facts.is_empty() {
            content.append(&widgets::settings_section("What it is", &facts));
        }

        if connector.custom {
            content.append(&widgets::text(
                &format!(
                    "This one was set up by hand in apps.toml on {machine} and is changed there."
                ),
                &["detail"],
            ));
            let (check_row, check_line) = self.check_row(app, &check);
            content.append(&group(&[check_row]));
            if let Some(line) = check_line {
                content.append(&line);
            }
            self.sheet.cancel("Close");
            return;
        }
        if connector.state == ConnectorState::NotAdded {
            self.sheet.cancel("Cancel");
            let add = widgets::pill("Add", Pill::Primary);
            add.set_sensitive(!self.busy.get());
            let (weak, app_weak) = (Rc::downgrade(self), Rc::downgrade(app));
            add.connect_clicked(move |button| {
                let (Some(detail), Some(app)) = (weak.upgrade(), app_weak.upgrade()) else {
                    return;
                };
                button.set_sensitive(false);
                detail.run(
                    &app,
                    Command::AddConnector {
                        connector: detail.name.clone(),
                    },
                );
            });
            self.sheet.actions.append(&add);
            return;
        }

        if !connector.secrets.is_empty() {
            content.append(&self.keys_section(app, connector, &machine));
        }
        let mut rows: Vec<gtk::Widget> = Vec::new();
        if connector.oauth {
            let (detail, button) = if connector.signed_in {
                ("Signed in", Some("Sign in again"))
            } else if missing_keys(connector) {
                ("Store its keys first", None)
            } else {
                ("Not signed in", Some("Sign in"))
            };
            let button = button.map(|text| {
                let button = widgets::small_pill(text, Pill::Normal);
                button.set_sensitive(!self.busy.get());
                let (weak, app_weak) = (Rc::downgrade(self), Rc::downgrade(app));
                let title = connector.title.clone();
                button.connect_clicked(move |_| {
                    let (Some(detail), Some(app)) = (weak.upgrade(), app_weak.upgrade()) else {
                        return;
                    };
                    let back = Rc::downgrade(&detail);
                    sign_in(
                        &app,
                        &detail.machine,
                        &detail.name,
                        &title,
                        Rc::new(move |app: &Rc<App>| {
                            if let Some(detail) = back.upgrade() {
                                detail.reload(app);
                            }
                        }),
                    );
                });
                button.upcast::<gtk::Widget>()
            });
            rows.push(widgets::settings_row("Sign-in", detail, button.as_ref()));
        }
        let (check_row, check_line) = self.check_row(app, &check);
        rows.push(check_row);

        let remove = widgets::small_pill("Remove", Pill::Normal);
        remove.set_sensitive(!self.busy.get());
        let (weak, app_weak, title) = (
            Rc::downgrade(self),
            Rc::downgrade(app),
            connector.title.clone(),
        );
        remove.connect_clicked(move |_| {
            if let (Some(detail), Some(app)) = (weak.upgrade(), app_weak.upgrade()) {
                detail.confirm_remove(&app, &title);
            }
        });
        rows.push(widgets::settings_row(
            "Remove",
            "Bots can no longer use it",
            Some(remove.upcast_ref()),
        ));
        content.append(&group(&rows));
        if let Some(line) = check_line {
            content.append(&line);
        }
        self.sheet.cancel("Close");
    }

    /// The keys it asks for, each typed into a field that is never filled
    /// in again: the hub only says whether it holds one.
    fn keys_section(
        self: &Rc<Self>,
        app: &Rc<App>,
        connector: &Connector,
        machine: &str,
    ) -> gtk::Box {
        let section = widgets::vbox(12);
        let heading = widgets::label("Keys", &["label"]);
        heading.set_margin_start(4);
        section.append(&heading);
        let mut fields: Vec<(String, gtk::PasswordEntry)> = Vec::new();
        for secret in &connector.secrets {
            let entry = gtk::PasswordEntry::new();
            entry.set_show_peek_icon(true);
            let mut note = secret.help.clone();
            if secret.set {
                if !note.is_empty() {
                    note.push(' ');
                }
                note.push_str(&format!(
                    "One is stored on {machine}; type a new one to replace it."
                ));
            }
            let title = if secret.optional {
                format!("{} (optional)", secret.label)
            } else {
                secret.label.clone()
            };
            let field = widgets::field(&title, &entry, (!note.is_empty()).then_some(note.as_str()));
            if let Some(link) = &secret.link {
                field.append(&link_label("Where to get it", link));
            }
            section.append(&field);
            fields.push((secret.key.clone(), entry));
        }
        let store = widgets::small_pill("Store keys", Pill::Normal);
        store.set_halign(gtk::Align::End);
        store.set_sensitive(false);
        let fields = Rc::new(fields);
        for (_, entry) in fields.iter() {
            let (store, fields, busy) = (store.clone(), fields.clone(), Rc::downgrade(self));
            entry.connect_changed(move |_| {
                let typed = fields.iter().any(|(_, e)| !e.text().trim().is_empty());
                store.set_sensitive(typed && busy.upgrade().is_some_and(|d| !d.busy.get()));
            });
        }
        let (weak, app_weak) = (Rc::downgrade(self), Rc::downgrade(app));
        let typed_fields = fields.clone();
        store.connect_clicked(move |button| {
            let (Some(detail), Some(app)) = (weak.upgrade(), app_weak.upgrade()) else {
                return;
            };
            button.set_sensitive(false);
            let typed: Vec<(String, String)> = typed_fields
                .iter()
                .map(|(key, e)| (key.clone(), e.text().trim().to_owned()))
                .filter(|(_, secret)| !secret.is_empty())
                .collect();
            detail.store_keys(&app, typed);
        });
        let entries: Vec<gtk::Widget> = fields.iter().map(|(_, e)| e.clone().upcast()).collect();
        let refs: Vec<&gtk::Widget> = entries.iter().collect();
        widgets::submits(&store, &refs);
        section.append(&store);
        section
    }

    /// The row that checks it, and the line saying how the check went.
    fn check_row(
        self: &Rc<Self>,
        app: &Rc<App>,
        check: &Check,
    ) -> (gtk::Widget, Option<gtk::Widget>) {
        let button = widgets::small_pill("Check", Pill::Normal);
        button.set_sensitive(!self.busy.get() && !matches!(check, Check::Running));
        let (weak, app_weak) = (Rc::downgrade(self), Rc::downgrade(app));
        button.connect_clicked(move |_| {
            let (Some(detail), Some(app)) = (weak.upgrade(), app_weak.upgrade()) else {
                return;
            };
            *detail.check.borrow_mut() = Check::Running;
            detail.refill(&app);
            let back = Rc::downgrade(&detail);
            app.call(
                &detail.machine,
                Command::CheckConnector {
                    connector: detail.name.clone(),
                },
                move |app, answer| {
                    let Some(detail) = back.upgrade() else { return };
                    *detail.check.borrow_mut() = match answer {
                        Ok(_) => Check::Works,
                        Err(why) => Check::Failed(why),
                    };
                    // The hub's word on it changed with the check.
                    detail.reload(app);
                },
            );
        });
        let row = widgets::settings_row(
            "Check",
            "Starts it and asks for its tools",
            Some(button.upcast_ref()),
        );
        let line: Option<gtk::Widget> = match check {
            Check::Idle => None,
            Check::Running => {
                Some(widgets::loading_line("Checking… the first time can take minutes").upcast())
            }
            Check::Works => Some(widgets::label("It works", &["detail"]).upcast()),
            Check::Failed(why) => Some(widgets::error_line(why).upcast()),
        };
        if let Some(line) = &line {
            line.set_margin_start(4);
        }
        (row, line)
    }

    /// Fills the sheet again with what was last heard of the connector.
    fn refill(self: &Rc<Self>, app: &Rc<App>) {
        if let Some(connector) = self.page.listed(&self.name) {
            self.fill(app, &connector);
        }
    }

    /// Sends a command; when it is done, asks the hub where things stand.
    fn run(self: &Rc<Self>, app: &Rc<App>, command: Command) {
        self.busy.set(true);
        self.sheet.fail("");
        let weak = Rc::downgrade(self);
        app.call(&self.machine, command, move |app, answer| {
            let Some(detail) = weak.upgrade() else { return };
            detail.busy.set(false);
            match answer {
                Ok(_) => detail.reload(app),
                Err(why) => {
                    detail.sheet.fail(&why);
                    detail.refill(app);
                }
            }
        });
    }

    fn store_keys(self: &Rc<Self>, app: &Rc<App>, mut typed: Vec<(String, String)>) {
        let Some((key, secret)) = typed.pop() else {
            self.busy.set(false);
            self.reload(app);
            return;
        };
        self.busy.set(true);
        self.sheet.fail("");
        let weak = Rc::downgrade(self);
        let command = Command::SetConnectorSecret {
            connector: self.name.clone(),
            key,
            secret,
        };
        app.call(&self.machine, command, move |app, answer| {
            let Some(detail) = weak.upgrade() else { return };
            match answer {
                Ok(_) => detail.store_keys(app, typed),
                Err(why) => {
                    detail.busy.set(false);
                    detail.sheet.fail(&why);
                    detail.reload(app);
                }
            }
        });
    }

    fn confirm_remove(self: &Rc<Self>, app: &Rc<App>, title: &str) {
        let machine = app
            .state
            .borrow()
            .machine(&self.machine)
            .map(|m| m.name())
            .unwrap_or_default();
        let sheet = Sheet::new(
            &format!("Remove {title}?"),
            &format!("The bots on {machine} can no longer use it."),
            400,
        );
        let forget = gtk::CheckButton::with_label("Forget its keys and sign-in");
        sheet.content.append(&forget);
        sheet.content.append(&widgets::text(
            "Otherwise they stay in the vault for when it is added again.",
            &["detail"],
        ));
        sheet.cancel("Cancel");
        let remove = widgets::pill("Remove", Pill::Danger);
        let (weak, app_weak, dialog) = (
            Rc::downgrade(self),
            Rc::downgrade(app),
            sheet.dialog.clone(),
        );
        remove.connect_clicked(move |_| {
            dialog.close();
            let (Some(detail), Some(app)) = (weak.upgrade(), app_weak.upgrade()) else {
                return;
            };
            let command = Command::RemoveConnector {
                connector: detail.name.clone(),
                forget: forget.is_active(),
            };
            let back = Rc::downgrade(&detail);
            app.call(&detail.machine, command, move |app, answer| match answer {
                Ok(_) => {
                    if let Some(detail) = back.upgrade() {
                        detail.sheet.dialog.close();
                        detail.reload(app);
                    }
                }
                Err(why) => sheets::failure(app, &why),
            });
        });
        sheet.actions.append(&remove);
        sheet.present(&app.window);
    }
}

/// A settings row whose second line is a link.
fn link_row(title: &str, url: &str) -> gtk::Widget {
    let row = widgets::hbox(12);
    row.add_css_class("settings-row");
    let lines = widgets::vbox(2);
    lines.set_hexpand(true);
    lines.set_margin_top(8);
    lines.set_margin_bottom(8);
    lines.append(&widgets::text(title, &["body"]));
    lines.append(&link_label(url, url));
    row.append(&lines);
    row.upcast()
}

/// Text that opens a page in the browser.
fn link_label(text: &str, url: &str) -> gtk::Label {
    let label = widgets::text("", &["detail", "link"]);
    label.set_markup(&format!(
        "<a href=\"{}\">{}</a>",
        glib::markup_escape_text(url),
        glib::markup_escape_text(text)
    ));
    label
}
