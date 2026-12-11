//! Connectors: the services the bots on a machine can reach. A bot's page
//! opens its machine's connectors, those in use first with what each still
//! needs; a connector's sheet adds it, takes its keys, signs in to its
//! service, checks it and removes it; the bot form chooses which a bot may
//! use. A read-only device sees the list and nothing more.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use adw::prelude::*;
use gtk::{gio, glib};
use mphant_protocol::{Command, Connector, ConnectorState, ServerMessage};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::app::App;
use crate::model::MachineId;
use crate::sheets;
use crate::widgets::{self, Pill, Sheet};

/// What the hub said its connectors are.
enum Listed {
    Loading,
    Failed(String),
    Got(Vec<Connector>),
}

/// What runs when a connector's sheet closes.
type Closed = Box<dyn Fn()>;

/// The connectors of one machine, in the sheet a bot's page opens.
pub struct Page {
    pub root: gtk::Box,
    pub machine: MachineId,
    listed: RefCell<Listed>,
    /// Bumped with every answer, so a redraw happens only for news.
    version: Cell<u64>,
    drawn: Cell<Option<(u64, bool, bool)>>,
    /// The connector's sheet that is open, refilled with every answer.
    detail: RefCell<Weak<Detail>>,
    /// A connector whose sheet opens once the list is in, and what to do
    /// when that sheet closes.
    opening: RefCell<Option<(String, Closed)>>,
}

impl Page {
    pub fn new(app: &Rc<App>, machine: &str) -> Rc<Self> {
        let page = Self::new_unloaded(machine);
        page.load(app);
        page
    }

    fn new_unloaded(machine: &str) -> Rc<Self> {
        Rc::new(Self {
            root: widgets::vbox(24),
            machine: machine.to_owned(),
            listed: RefCell::new(Listed::Loading),
            version: Cell::new(0),
            drawn: Cell::new(None),
            detail: RefCell::new(Weak::new()),
            opening: RefCell::new(None),
        })
    }

    /// Asks the hub again, and shows what it says here and in the sheet.
    pub fn load(self: &Rc<Self>, app: &Rc<App>) {
        let connected = app
            .state
            .borrow()
            .machine(&self.machine)
            .is_some_and(|m| m.connected());
        if !connected {
            self.update(app);
            return;
        }
        let weak = Rc::downgrade(self);
        // A page that only opens a connector's sheet lives in that sheet,
        // and until then in this call.
        let opening = self.opening.borrow().is_some().then(|| self.clone());
        app.call(&self.machine, Command::Connectors, move |app, answer| {
            let Some(page) = weak.upgrade().or(opening) else {
                return;
            };
            *page.listed.borrow_mut() = match answer {
                Ok(ServerMessage::Connectors { connectors, .. }) => Listed::Got(connectors),
                Ok(_) => Listed::Failed("The hub answered with something else.".to_owned()),
                Err(why) => Listed::Failed(why),
            };
            page.version.set(page.version.get() + 1);
            page.update(app);
            let opening = page.opening.borrow_mut().take();
            if let Some((name, closed)) = opening {
                if let Some(detail) = Detail::open(app, &page, &name) {
                    detail.sheet.dialog.connect_closed(move |_| closed());
                }
                return;
            }
            let open = page.detail.borrow().upgrade();
            if let Some(detail) = open
                && let Listed::Got(list) = &*page.listed.borrow()
            {
                match list.iter().find(|c| c.name == detail.name) {
                    Some(connector) => detail.fill(app, connector),
                    None => {
                        detail.sheet.dialog.close();
                    }
                }
            }
        });
    }

    pub fn update(self: &Rc<Self>, app: &Rc<App>) {
        let (connected, control, name) = {
            let state = app.state.borrow();
            let Some(machine) = state.machine(&self.machine) else {
                return;
            };
            (machine.connected(), machine.control, machine.name())
        };
        let signature = (self.version.get(), connected, control);
        let previous = self.drawn.replace(Some(signature));
        if previous == Some(signature) {
            return;
        }
        // Back from offline: what the hub has may have changed meanwhile.
        if connected && previous.is_some_and(|(_, was, _)| !was) {
            self.load(app);
        }
        widgets::clear(&self.root);
        if !connected {
            self.root.append(&widgets::label(
                &format!("“{name}” is not connected"),
                &["detail"],
            ));
            return;
        }
        let listed = self.listed.borrow();
        let list = match &*listed {
            Listed::Loading => {
                self.root
                    .append(&widgets::loading_line("Asking the hub for its connectors"));
                return;
            }
            Listed::Failed(why) => {
                self.root.append(&widgets::error_line(why));
                return;
            }
            Listed::Got(list) => list,
        };
        let row = |connector: &Connector| {
            let button = control.then(|| {
                let (text, label) =
                    if connector.state == ConnectorState::NotAdded && !connector.custom {
                        ("Add", format!("Add {}", connector.title))
                    } else {
                        ("Manage", format!("Manage {}", connector.title))
                    };
                let button = widgets::small_pill(text, Pill::Normal);
                button.update_property(&[gtk::accessible::Property::Label(&label)]);
                let (app, page, name) = (
                    Rc::downgrade(app),
                    Rc::downgrade(self),
                    connector.name.clone(),
                );
                button.connect_clicked(move |_| {
                    if let (Some(app), Some(page)) = (app.upgrade(), page.upgrade()) {
                        Detail::open(&app, &page, &name);
                    }
                });
                button.upcast::<gtk::Widget>()
            });
            widgets::settings_row(&connector.title, &standing(connector), button.as_ref())
        };
        let in_use: Vec<gtk::Widget> = list
            .iter()
            .filter(|c| c.custom || c.state != ConnectorState::NotAdded)
            .map(row)
            .collect();
        let more: Vec<gtk::Widget> = list
            .iter()
            .filter(|c| !c.custom && c.state == ConnectorState::NotAdded)
            .map(row)
            .collect();
        let in_use = if in_use.is_empty() {
            vec![widgets::settings_row("None yet", "", None)]
        } else {
            in_use
        };
        self.root
            .append(&widgets::settings_section("In use", &in_use));
        if !more.is_empty() {
            self.root
                .append(&widgets::settings_section("More to add", &more));
        }
        let note = if control {
            format!(
                "Connectors run on “{name}”, and its bots reach them there. Keys and sign-ins stay in that machine's vault."
            )
        } else {
            "This device is paired read-only: it sees the connectors, and a device that may control the machine adds and changes them.".to_owned()
        };
        let note = widgets::text(&note, &["detail"]);
        note.set_margin_start(4);
        self.root.append(&note);
    }

    fn listed(&self, name: &str) -> Option<Connector> {
        match &*self.listed.borrow() {
            Listed::Got(list) => list.iter().find(|c| c.name == name).cloned(),
            _ => None,
        }
    }
}

/// Opens a connector's sheet away from Settings, e.g. from the first run
/// of a bot or its page; `closed` runs when the sheet closes.
pub fn open(app: &Rc<App>, machine: &str, name: &str, closed: impl Fn() + 'static) {
    let page = Page::new_unloaded(machine);
    *page.opening.borrow_mut() = Some((name.to_owned(), Box::new(closed)));
    page.load(app);
}

/// Where a connector stands, in a few words; nothing more for one that is
/// simply ready, as the default state is not drawn.
fn standing(connector: &Connector) -> String {
    if connector.custom {
        return "Set up by hand in apps.toml".to_owned();
    }
    match connector.state {
        ConnectorState::NeedsSignIn if missing_keys(connector) => "Needs a key".to_owned(),
        ConnectorState::NeedsSignIn => "Needs sign-in".to_owned(),
        ConnectorState::Failing => match &connector.problem {
            Some(problem) => format!("Not working: {problem}"),
            None => "Not working".to_owned(),
        },
        _ => connector.description.clone(),
    }
}

pub fn missing_keys(connector: &Connector) -> bool {
    connector.secrets.iter().any(|s| !s.set && !s.optional)
}

/// How the last check of a connector went, while its sheet is open.
#[derive(Clone)]
enum Check {
    Idle,
    Running,
    Works,
    Failed(String),
}

/// A connector's sheet: what it is, and what can be done with it.
struct Detail {
    sheet: Sheet,
    page: Rc<Page>,
    machine: MachineId,
    name: String,
    check: RefCell<Check>,
    busy: Cell<bool>,
}

impl Detail {
    fn open(app: &Rc<App>, page: &Rc<Page>, name: &str) -> Option<Rc<Self>> {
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

    fn fill(self: &Rc<Self>, app: &Rc<App>, connector: &Connector) {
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

/// The connectors of `machine`, which every bot on it shares: added, set
/// up and removed here. `closed` runs when the sheet closes.
pub fn machine_sheet(app: &Rc<App>, machine: &str, title: &str, closed: impl Fn() + 'static) {
    let sheet = Sheet::new(&format!("Connectors on “{title}”"), "", 560);
    growing(&sheet, 560);
    let page = Page::new(app, machine);
    sheet.content.append(&page.root);
    sheet.cancel("Done");
    let held = RefCell::new(Some(page));
    sheet.dialog.connect_closed(move |_| {
        held.borrow_mut().take();
        closed();
    });
    sheet.present(&app.window);
}

/// A sheet whose content changes while it is open: a dialog keeps the
/// height it opened with unless it follows what it holds.
pub fn growing(sheet: &Sheet, width: i32) {
    sheet.dialog.set_follows_content_size(true);
    // A sentence of the hub's, or the sheet's own message, would otherwise
    // widen it to its own length.
    sheet.failure.set_max_width_chars(width / 10);
    if let Some(body) = sheet.dialog.child() {
        body.set_width_request(width);
        let mut child = body.first_child();
        while let Some(widget) = child {
            if let Some(label) = widget.downcast_ref::<gtk::Label>() {
                label.set_max_width_chars(width / 10);
            }
            child = widget.next_sibling();
        }
    }
}

/// A group of settings rows without a label above it.
fn group(rows: &[gtk::Widget]) -> gtk::Box {
    let group = widgets::vbox(0);
    group.add_css_class("group");
    for row in rows {
        group.append(row);
    }
    group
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

/// Opens a page in this computer's browser.
fn open_page(app: &Rc<App>, url: &str, failed: impl FnOnce(String) + 'static) {
    gtk::UriLauncher::new(url).launch(
        Some(&app.window),
        None::<&gio::Cancellable>,
        move |result| {
            if let Err(e) = result {
                failed(format!("The browser did not open: {e}"));
            }
        },
    );
}

/// What to do once a sign-in has ended, however it ended.
pub type Done = Rc<dyn Fn(&Rc<App>)>;

/// Signs in to a connector's service in this computer's browser. The hub
/// is the client and the service sends the browser back to an address on
/// the hub's machine. A hub on this computer takes it there itself; for one
/// elsewhere the app answers on the same port here while the browser is
/// open and hands the address on, or the user pastes it where that port
/// cannot be had.
pub fn sign_in(app: &Rc<App>, machine: &str, connector: &str, title: &str, done: Done) {
    let sheet = Rc::new(Sheet::new(&format!("Sign in to {title}"), "", 440));
    growing(&sheet, 440);
    let status = widgets::vbox(12);
    status.append(&widgets::loading_line("Asking the hub where to sign in"));
    sheet.content.append(&status);
    sheet.cancel("Cancel");
    // What answers the browser here, while the sheet is open.
    let catcher: Rc<RefCell<Option<tokio::task::JoinHandle<()>>>> = Rc::default();
    // The sheet holds itself while it is open.
    let held = (catcher.clone(), RefCell::new(Some(sheet.clone())));
    sheet.dialog.connect_closed(move |_| {
        if let Some(task) = held.0.borrow_mut().take() {
            task.abort();
        }
        held.1.borrow_mut().take();
    });
    sheet.present(&app.window);
    let local = app
        .state
        .borrow()
        .machine(machine)
        .is_some_and(|m| m.is_local());
    let (machine, connector, title) = (machine.to_owned(), connector.to_owned(), title.to_owned());
    let start = Command::SignIn {
        connector: connector.clone(),
    };
    let sheet_held = sheet.clone();
    app.call(&machine.clone(), start, move |app, answer| {
        let sheet = sheet_held;
        let (url, code, redirect) = match answer {
            Ok(ServerMessage::SignIn {
                url, code, redirect, ..
            }) => (url, code, redirect),
            Ok(_) => {
                widgets::clear(&status);
                sheet.fail("The hub answered with something else.");
                return;
            }
            Err(why) => {
                widgets::clear(&status);
                sheet.fail(&why);
                return;
            }
        };
        let failing = Rc::downgrade(&sheet);
        let fail = move |why: String| {
            if let Some(sheet) = failing.upgrade() {
                sheet.fail(&why);
            }
        };
        open_page(app, &url, fail.clone());
        widgets::clear(&status);
        let hand_back = |redirect: &str| -> Option<(String, bool)> {
            if local {
                return None;
            }
            Some((redirect.to_owned(), listen(app, &machine, &connector, redirect, &sheet, &catcher)))
        };
        match (&code, redirect.as_deref().and_then(hand_back)) {
            (Some(code), _) => {
                status.append(&widgets::text(
                    "Enter this code on the page that opened in the browser.",
                    &["body"],
                ));
                let shown = widgets::label(code, &["title", "mono"]);
                shown.set_selectable(true);
                status.append(&shown);
            }
            (None, Some((_, listening))) => {
                status.append(&widgets::text(
                    if listening {
                        "Finish in the browser. When it is done, it comes back here by itself."
                    } else {
                        "Finish in the browser. It ends on a page that does not load: copy that page's whole address and paste it here."
                    },
                    &["body"],
                ));
                status.append(&paste_field(app, &machine, &connector, &sheet));
            }
            (None, None) => status.append(&widgets::text(
                "Finish in the browser. When it is done, it comes back here by itself.",
                &["body"],
            )),
        }
        let again = widgets::small_pill("Open the page again", Pill::Normal);
        again.set_halign(gtk::Align::Start);
        let app_weak = Rc::downgrade(app);
        again.connect_clicked(move |_| {
            if let Some(app) = app_weak.upgrade() {
                open_page(&app, &url, fail.clone());
            }
        });
        status.append(&again);

        // However it ends: the hub says when it holds the sign-in.
        let (back, done) = (Rc::downgrade(&sheet), done.clone());
        let wait = Command::AwaitSignIn {
            connector: connector.clone(),
        };
        app.call(&machine, wait, move |app, answer| {
            match answer {
                Ok(_) => {
                    if let Some(sheet) = back.upgrade() {
                        sheet.dialog.close();
                    }
                }
                Err(why) => {
                    if let Some(sheet) = back.upgrade() {
                        sheet.fail(&format!("Sign-in to {title} did not work: {why}"));
                    }
                }
            }
            done(app);
        });
    });
}

/// The field for the address the browser ended on, for when it cannot
/// come back by itself.
fn paste_field(app: &Rc<App>, machine: &str, connector: &str, sheet: &Rc<Sheet>) -> gtk::Box {
    let entry = widgets::entry("http://127.0.0.1:…/callback?…");
    let use_it = widgets::small_pill("Use address", Pill::Normal);
    use_it.set_sensitive(false);
    let button = use_it.clone();
    entry.connect_changed(move |e| button.set_sensitive(e.text().contains("state=")));
    widgets::submits(&use_it, &[entry.upcast_ref()]);
    let (app_weak, sheet_weak, machine, connector, typed) = (
        Rc::downgrade(app),
        Rc::downgrade(sheet),
        machine.to_owned(),
        connector.to_owned(),
        entry.clone(),
    );
    use_it.connect_clicked(move |_| {
        if let (Some(app), Some(sheet)) = (app_weak.upgrade(), sheet_weak.upgrade()) {
            finish(
                &app,
                &machine,
                &connector,
                typed.text().trim().to_owned(),
                &sheet,
            );
        }
    });
    let line = widgets::hbox(8);
    entry.set_hexpand(true);
    line.append(&entry);
    line.append(&use_it);
    widgets::field(
        "Address the browser ended on",
        &line,
        Some("Only needed if the browser does not come back by itself."),
    )
}

fn finish(app: &Rc<App>, machine: &str, connector: &str, redirect: String, sheet: &Rc<Sheet>) {
    sheet.fail("");
    let weak = Rc::downgrade(sheet);
    let command = Command::FinishSignIn {
        connector: connector.to_owned(),
        redirect,
    };
    app.call(machine, command, move |_, answer| {
        if let (Err(why), Some(sheet)) = (answer, weak.upgrade()) {
            sheet.fail(&why);
        }
    });
}

/// Answers on the redirect's port on this computer while the sheet is open,
/// and hands what the browser came back with to the hub. False where the
/// port cannot be had here.
fn listen(
    app: &Rc<App>,
    machine: &str,
    connector: &str,
    redirect: &str,
    sheet: &Rc<Sheet>,
    catcher: &Rc<RefCell<Option<tokio::task::JoinHandle<()>>>>,
) -> bool {
    let Some(port) = redirect_port(redirect) else {
        return false;
    };
    let Ok(listener) = std::net::TcpListener::bind(("127.0.0.1", port)) else {
        return false;
    };
    if listener.set_nonblocking(true).is_err() {
        return false;
    }
    let (found, came_back) = async_channel::bounded::<String>(1);
    *catcher.borrow_mut() = Some(app.rt.spawn(catch(listener, port, found)));
    let (app_weak, sheet_weak, machine, connector) = (
        Rc::downgrade(app),
        Rc::downgrade(sheet),
        machine.to_owned(),
        connector.to_owned(),
    );
    glib::spawn_future_local(async move {
        if let Ok(address) = came_back.recv().await
            && let (Some(app), Some(sheet)) = (app_weak.upgrade(), sheet_weak.upgrade())
        {
            finish(&app, &machine, &connector, address, &sheet);
        }
    });
    true
}

/// Takes the browser's request for the callback and passes on the address
/// it was sent to.
async fn catch(listener: std::net::TcpListener, port: u16, found: async_channel::Sender<String>) {
    let Ok(listener) = tokio::net::TcpListener::from_std(listener) else {
        return;
    };
    loop {
        let Ok((mut stream, _)) = listener.accept().await else {
            return;
        };
        let mut request = vec![0u8; 16 * 1024];
        let read = stream.read(&mut request).await.unwrap_or(0);
        let request = String::from_utf8_lossy(&request[..read]).into_owned();
        let mut words = request.split_whitespace();
        let target = match (words.next(), words.next()) {
            (Some("GET"), Some(target)) if target.starts_with("/callback") => Some(target),
            _ => None,
        };
        let page = if target.is_some() {
            "Done. Go back to Miniphant."
        } else {
            "Nothing here. Go back to Miniphant."
        };
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
            page.len()
        );
        let _ = stream.write_all(response.as_bytes()).await;
        if let Some(target) = target {
            let _ = found.send(format!("http://127.0.0.1:{port}{target}")).await;
            return;
        }
    }
}

/// The port of `http://127.0.0.1:<port>/…`.
fn redirect_port(address: &str) -> Option<u16> {
    let rest = address.strip_prefix("http://127.0.0.1:")?;
    rest.split('/').next()?.parse().ok()
}

/// The bot form's choice of what the bot may use: every connector, also
/// those added later, or the ones switched on. Hidden where the hub offers
/// no choice, as one before connectors does.
pub struct BotField {
    pub root: gtk::Box,
    hint: gtk::Label,
    every: gtk::Switch,
    list: gtk::Box,
    chosen: RefCell<Vec<String>>,
    /// The bot's choice when the form opened: `None` for every one.
    initial: Option<Vec<String>>,
    offered: RefCell<Option<Vec<Connector>>>,
    /// The machine asked last, so a late answer for another is dropped.
    asked: RefCell<String>,
}

impl BotField {
    pub fn new(initial: Option<Vec<String>>) -> Rc<Self> {
        let root = widgets::vbox(6);
        root.append(&widgets::label("Connectors", &["label"]));
        let hint = widgets::text("", &["detail"]);
        root.append(&hint);
        let every = gtk::Switch::new();
        every.set_active(initial.is_none());
        every.update_property(&[gtk::accessible::Property::Label("Every connector")]);
        let list = widgets::vbox(0);
        list.add_css_class("group");
        list.append(&widgets::settings_row(
            "Every connector",
            "Also those added later",
            Some(every.upcast_ref()),
        ));
        root.append(&list);
        root.set_visible(false);
        let field = Rc::new(Self {
            root,
            hint,
            every,
            list,
            chosen: RefCell::new(initial.clone().unwrap_or_default()),
            initial,
            offered: RefCell::new(None),
            asked: RefCell::new(String::new()),
        });
        let weak = Rc::downgrade(&field);
        field.every.connect_active_notify(move |_| {
            if let Some(field) = weak.upgrade() {
                field.draw();
            }
        });
        field
    }

    /// Asks the machine what it has, for a new bot there or a bot of it.
    pub fn load(self: &Rc<Self>, app: &Rc<App>, machine: &str) {
        *self.asked.borrow_mut() = machine.to_owned();
        *self.offered.borrow_mut() = None;
        self.root.set_visible(false);
        let name = app
            .state
            .borrow()
            .machine(machine)
            .map(|m| m.name())
            .unwrap_or_default();
        let (weak, asked) = (Rc::downgrade(self), machine.to_owned());
        app.call(machine, Command::Connectors, move |_, answer| {
            let Some(field) = weak.upgrade() else { return };
            if *field.asked.borrow() != asked {
                return;
            }
            // A hub that does not answer this offers no choice.
            let Ok(ServerMessage::Connectors { connectors, .. }) = answer else {
                return;
            };
            field
                .hint
                .set_text(&format!("What the bot may use on {name}."));
            let offered: Vec<Connector> = connectors
                .into_iter()
                .filter(|c| c.custom || c.state != ConnectorState::NotAdded)
                .collect();
            if offered.is_empty() {
                field.hint.set_text(&format!(
                    "No connectors on {name} yet. Add them from a bot's page."
                ));
            }
            *field.offered.borrow_mut() = Some(offered);
            field.root.set_visible(true);
            field.draw();
        });
    }

    fn draw(self: &Rc<Self>) {
        // Every row but the first, which holds the switch for every one.
        while let Some(row) = self.list.first_child().and_then(|f| f.next_sibling()) {
            self.list.remove(&row);
        }
        let offered = self.offered.borrow();
        let Some(offered) = offered.as_ref().filter(|o| !o.is_empty()) else {
            self.list.set_visible(false);
            return;
        };
        self.list.set_visible(true);
        if self.every.is_active() {
            return;
        }
        for connector in offered {
            let switch = gtk::Switch::new();
            switch.set_active(self.chosen.borrow().contains(&connector.name));
            switch.update_property(&[gtk::accessible::Property::Label(&connector.title)]);
            let (weak, name) = (Rc::downgrade(self), connector.name.clone());
            switch.connect_active_notify(move |switch| {
                if let Some(field) = weak.upgrade() {
                    let mut chosen = field.chosen.borrow_mut();
                    chosen.retain(|n| *n != name);
                    if switch.is_active() {
                        chosen.push(name.clone());
                    }
                }
            });
            self.list.append(&widgets::settings_row(
                &connector.title,
                "",
                Some(switch.upcast_ref()),
            ));
        }
    }

    /// What to send the hub after the bot is saved: nothing where it offers
    /// no choice or nothing changed, else the choice (`None` for every one).
    pub fn change(&self, creating: bool) -> Option<Option<Vec<String>>> {
        let offered = self.offered.borrow();
        let offered = offered.as_ref()?;
        let choice = if self.every.is_active() {
            None
        } else {
            // In the hub's order, and only what it still has.
            let chosen = self.chosen.borrow();
            Some(
                offered
                    .iter()
                    .filter(|c| chosen.contains(&c.name))
                    .map(|c| c.name.clone())
                    .collect::<Vec<_>>(),
            )
        };
        let before = if creating { None } else { self.initial.clone() };
        (choice != before).then_some(choice)
    }
}
