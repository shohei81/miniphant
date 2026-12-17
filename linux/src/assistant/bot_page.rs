//! A bot's page: what it knows, what it does by itself and what it may
//! touch, with its engine under More.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use mphant_protocol::{Bot, Command, Connector, ConnectorState, ServerMessage, SkillInfo};

use super::{group, schedule};
use crate::app::App;
use crate::model::BotRef;
use crate::widgets::{self, Pill, Sheet};
use crate::{browser, connectors, sheets, transfer};

/// What a button on the bot page does.
type Action = Box<dyn Fn(&Rc<App>)>;

/// A bot's page: what it knows about the user, what it does by itself,
/// what it may touch, its instructions, and under More what answers.
struct BotPage {
    sheet: Sheet,
    bot: BotRef,
    connectors: RefCell<Option<Result<Vec<Connector>, String>>>,
    instructions: RefCell<Option<String>>,
    role_title: RefCell<Option<String>>,
    /// What it may use as this page last set it, until the hub's list of
    /// bots says the same.
    chosen: RefCell<Option<Option<Vec<String>>>>,
    filling: Cell<bool>,
    /// The hub's skills; `None` until it answered, or always on a hub
    /// before protocol 16.
    skills: RefCell<Option<Result<Vec<SkillInfo>, String>>>,
    /// The skills it may follow as this page last set them, like `chosen`.
    chosen_skills: RefCell<Option<Option<Vec<String>>>>,
}

/// The protocol version that brought skills.
const SKILLS_SINCE: u32 = 16;

pub fn bot_page(app: &Rc<App>, bot: BotRef) {
    let Some(found) = app
        .state
        .borrow()
        .machine(&bot.machine)
        .and_then(|m| m.bot(&bot.bot).cloned())
    else {
        return;
    };
    let sheet = Sheet::new(&found.title, "", 560);
    connectors::growing(&sheet, 560);
    sheet.back();
    let page = Rc::new(BotPage {
        sheet,
        bot: bot.clone(),
        connectors: RefCell::default(),
        instructions: RefCell::default(),
        role_title: RefCell::default(),
        chosen: RefCell::default(),
        filling: Cell::new(false),
        skills: RefCell::default(),
        chosen_skills: RefCell::default(),
    });
    let held = RefCell::new(Some(page.clone()));
    page.sheet.dialog.connect_closed(move |_| {
        held.borrow_mut().take();
    });
    page.fill(app);
    page.sheet.present(&app.window);
    page.load(app, found.role.as_deref());
}

impl BotPage {
    fn load(self: &Rc<Self>, app: &Rc<App>, role: Option<&str>) {
        let weak = Rc::downgrade(self);
        app.call(
            &self.bot.machine,
            Command::Connectors,
            move |app, answer| {
                let Some(page) = weak.upgrade() else { return };
                *page.connectors.borrow_mut() = Some(match answer {
                    Ok(ServerMessage::Connectors { connectors, .. }) => Ok(connectors),
                    Ok(_) => Err(String::new()),
                    Err(why) => Err(why),
                });
                page.fill(app);
            },
        );
        if self.has_skills(app) {
            let weak = Rc::downgrade(self);
            app.call(&self.bot.machine, Command::Skills, move |app, answer| {
                let Some(page) = weak.upgrade() else { return };
                *page.skills.borrow_mut() = Some(match answer {
                    Ok(ServerMessage::Skills { skills, .. }) => Ok(skills),
                    Ok(_) => Err(String::new()),
                    Err(why) => Err(why),
                });
                page.fill(app);
            });
        }
        let weak = Rc::downgrade(self);
        let command = Command::Instructions {
            bot: self.bot.bot.clone(),
        };
        app.call(&self.bot.machine, command, move |app, answer| {
            let Some(page) = weak.upgrade() else { return };
            if let Ok(ServerMessage::Text { text, .. }) = answer {
                *page.instructions.borrow_mut() = Some(text);
                page.fill(app);
            }
        });
        if let Some(role) = role.map(str::to_owned) {
            let weak = Rc::downgrade(self);
            app.call(&self.bot.machine, Command::Roles, move |app, answer| {
                let Some(page) = weak.upgrade() else { return };
                if let Ok(ServerMessage::Roles { roles, .. }) = answer
                    && let Some(found) = roles.into_iter().find(|r| r.name == role)
                {
                    *page.role_title.borrow_mut() = Some(found.title);
                    page.fill(app);
                }
            });
        }
    }

    fn fill(self: &Rc<Self>, app: &Rc<App>) {
        if self.filling.replace(true) {
            return;
        }
        self.draw(app);
        self.filling.set(false);
    }

    fn draw(self: &Rc<Self>, app: &Rc<App>) {
        let state = app.state.borrow();
        let Some(machine) = state.machine(&self.bot.machine) else {
            return;
        };
        let Some(bot) = machine.bot(&self.bot.bot).cloned() else {
            drop(state);
            self.sheet.dialog.close();
            return;
        };
        let control = machine.control && machine.connected();
        let machine_name = machine.name();
        drop(state);
        let content = &self.sheet.content;
        widgets::clear(content);
        widgets::clear(&self.sheet.actions);
        let button = |text: &str, label: &str, run: Action| -> Option<gtk::Widget> {
            control.then(|| {
                let button = widgets::small_pill(text, Pill::Normal);
                widgets::name(&button, label);
                let app_weak = Rc::downgrade(app);
                button.connect_clicked(move |_| {
                    if let Some(app) = app_weak.upgrade() {
                        run(&app);
                    }
                });
                button.upcast()
            })
        };

        // What it knows about you.
        let machine_id = self.bot.machine.clone();
        let about = button(
            "Edit",
            "Edit what every bot knows about you",
            Box::new(move |app| transfer::user_notes(app, &machine_id)),
        );
        let at = self.bot.clone();
        let remembers = button(
            "Edit",
            "Edit what it remembers",
            Box::new(move |app| transfer::memory(app, at.clone())),
        );
        content.append(&widgets::settings_section(
            "What it knows about you",
            &[
                widgets::settings_row(
                    "About you",
                    &format!("Shared by every bot on {machine_name}"),
                    about.as_ref(),
                ),
                widgets::settings_row(
                    "What it remembers",
                    "It writes this itself",
                    remembers.as_ref(),
                ),
            ],
        ));

        // What it does by itself.
        let mut rows: Vec<gtk::Widget> = Vec::new();
        for routine in &bot.routines {
            let (at, name, weak) = (self.bot.clone(), routine.name.clone(), Rc::downgrade(self));
            let remove = button(
                "Remove",
                &format!("Remove {}", schedule(routine)),
                Box::new(move |app| {
                    let command = Command::RemoveRoutine {
                        bot: at.bot.clone(),
                        routine: name.clone(),
                    };
                    let weak = weak.clone();
                    app.call(&at.machine, command, move |app, answer| {
                        if let Some(page) = weak.upgrade() {
                            match answer {
                                Ok(_) => {}
                                Err(why) => page.sheet.fail(&why),
                            }
                            // The hub's list of bots follows; until then, ask it.
                            page.refill_soon(app);
                        }
                    });
                }),
            );
            rows.push(widgets::settings_row(
                &schedule(routine),
                &routine.what,
                remove.as_ref(),
            ));
        }
        if rows.is_empty() {
            rows.push(widgets::settings_row("Nothing yet", "", None));
        }
        let (at, title, dialog) = (
            self.bot.clone(),
            bot.title.clone(),
            self.sheet.dialog.clone(),
        );
        if let Some(add) = button(
            "Add",
            "Add something it does by itself",
            Box::new(move |app| {
                dialog.close();
                sheets::new_routine(app, at.clone(), title.clone());
            }),
        ) {
            rows.push(widgets::settings_row(
                "Add",
                "At a time of day or on an interval",
                Some(&add),
            ));
        }
        content.append(&widgets::settings_section("What it does by itself", &rows));

        // Its browser, when it may use one.
        if self.uses_browser(&bot) {
            let mut rows: Vec<gtk::Widget> = Vec::new();
            let (at, dialog) = (self.bot.clone(), self.sheet.dialog.clone());
            if let Some(open) = button(
                "Open",
                "Sign in to a site for this bot",
                Box::new(move |app| {
                    dialog.close();
                    app.select_bot(at.clone());
                    browser::take_over(app, &at);
                }),
            ) {
                rows.push(widgets::settings_row(
                    "Sign in to a site for this bot",
                    "Use its browser yourself; it waits until you hand it back",
                    Some(&open),
                ));
            }
            let (at, dialog) = (self.bot.clone(), self.sheet.dialog.clone());
            if let Some(forget) = button(
                "Forget",
                "Forget this browser",
                Box::new(move |app| {
                    dialog.close();
                    sheets::forget_browser(app, at.clone());
                }),
            ) {
                rows.push(widgets::settings_row(
                    "Forget this browser",
                    "Every site it is signed in to forgets it",
                    Some(&forget),
                ));
            }
            if !rows.is_empty() {
                content.append(&widgets::settings_section("Browser", &rows));
            }
        }

        // What it may touch.
        content.append(&self.touch_section(app, &bot, control, &machine_name));

        // The skills it may follow, on a hub that has them.
        if self.has_skills(app) {
            content.append(&self.skills_section(app, &bot, control, &machine_name));
        }

        // Instructions.
        let instructions = self
            .instructions
            .borrow()
            .clone()
            .map(|text| cut(&text, 160))
            .unwrap_or_default();
        let label = self
            .role_title
            .borrow()
            .clone()
            .unwrap_or_else(|| "Its instructions".to_owned());
        let at = self.bot.clone();
        let edit = button(
            "Edit",
            "Edit its instructions",
            Box::new(move |app| sheets::bot_sheet(app, Some(at.clone()))),
        );
        content.append(&widgets::settings_section(
            "Instructions",
            &[widgets::settings_row(&label, &instructions, edit.as_ref())],
        ));

        // More: what answers, its folder, Export and Remove.
        let answered = match &bot.model {
            Some(model) => format!("{} · {model}", bot.engine),
            None => bot.engine.clone(),
        };
        let at = self.bot.clone();
        let change = button(
            "Change",
            "Change what answers",
            Box::new(move |app| sheets::bot_sheet(app, Some(at.clone()))),
        );
        let at = self.bot.clone();
        let export = button(
            "Export",
            "Export the bot",
            Box::new(move |app| transfer::export(app, at.clone())),
        );
        let (at, dialog) = (self.bot.clone(), self.sheet.dialog.clone());
        let remove = button(
            "Remove",
            "Remove the bot",
            Box::new(move |app| {
                dialog.close();
                sheets::remove_bot(app, at.clone());
            }),
        );
        content.append(&widgets::settings_section(
            "More",
            &[
                widgets::settings_row("Answered by", &answered, change.as_ref()),
                widgets::settings_row(
                    "Working folder",
                    bot.cwd.as_deref().unwrap_or("Its own"),
                    None,
                ),
                widgets::settings_row(
                    "Export",
                    "Everything it keeps, as one file",
                    export.as_ref(),
                ),
                widgets::settings_row(
                    "Remove",
                    "Its memory and conversation go too",
                    remove.as_ref(),
                ),
            ],
        ));
        if !control {
            content.append(&widgets::text(
                "This device is paired read-only",
                &["detail"],
            ));
        }
        self.sheet.cancel("Close");
    }

    /// Whether the bot's machine speaks a protocol with skills.
    fn has_skills(&self, app: &Rc<App>) -> bool {
        app.state
            .borrow()
            .machine(&self.bot.machine)
            .is_some_and(|m| m.protocol >= SKILLS_SINCE)
    }

    /// The skills it may follow: every one, or a switch each.
    fn skills_section(
        self: &Rc<Self>,
        app: &Rc<App>,
        bot: &Bot,
        control: bool,
        machine: &str,
    ) -> gtk::Box {
        const TITLE: &str = "Skills it may follow";
        let all = match self.skills.borrow().as_ref() {
            None => {
                let section = widgets::vbox(8);
                section.append(&widgets::label(TITLE, &["label"]));
                section.append(&widgets::loading_line("Asking the hub"));
                return section;
            }
            Some(Err(why)) => {
                let section = widgets::vbox(8);
                section.append(&widgets::label(TITLE, &["label"]));
                if !why.is_empty() {
                    section.append(&widgets::error_line(why));
                }
                return section;
            }
            Some(Ok(all)) => all.clone(),
        };
        if all.is_empty() {
            return widgets::settings_section(
                TITLE,
                &[widgets::settings_row(
                    &format!("{machine} has no skills yet."),
                    "",
                    None,
                )],
            );
        }
        let chosen = self
            .chosen_skills
            .borrow()
            .clone()
            .unwrap_or_else(|| bot.skills.clone());
        let switch_row = |title: &str, detail: &str, on: bool, set: Box<dyn Fn(bool)>| {
            let switch = gtk::Switch::new();
            switch.set_active(on);
            switch.set_sensitive(control);
            widgets::name(&switch, title);
            switch.connect_active_notify(move |s| set(s.is_active()));
            widgets::settings_row(title, detail, Some(switch.upcast_ref()))
        };
        let mut rows: Vec<gtk::Widget> = Vec::new();
        let names: Vec<String> = all.iter().map(|s| s.name.clone()).collect();
        let (weak, app_weak) = (Rc::downgrade(self), Rc::downgrade(app));
        rows.push(switch_row(
            "Every skill on this machine",
            "Also what is added later",
            chosen.is_none(),
            Box::new(move |on| {
                if let (Some(page), Some(app)) = (weak.upgrade(), app_weak.upgrade()) {
                    page.choose_skills(&app, (!on).then(|| names.clone()));
                }
            }),
        ));
        if let Some(chosen) = &chosen {
            for skill in &all {
                let (weak, app_weak, name, now) = (
                    Rc::downgrade(self),
                    Rc::downgrade(app),
                    skill.name.clone(),
                    chosen.clone(),
                );
                rows.push(switch_row(
                    &skill.name,
                    &skill.description,
                    chosen.contains(&skill.name),
                    Box::new(move |on| {
                        if let (Some(page), Some(app)) = (weak.upgrade(), app_weak.upgrade()) {
                            let mut next: Vec<String> =
                                now.iter().filter(|n| **n != name).cloned().collect();
                            if on {
                                next.push(name.clone());
                            }
                            page.choose_skills(&app, Some(next));
                        }
                    }),
                ));
            }
        }
        widgets::settings_section(TITLE, &rows)
    }

    fn choose_skills(self: &Rc<Self>, app: &Rc<App>, skills: Option<Vec<String>>) {
        if self.filling.get() {
            return;
        }
        *self.chosen_skills.borrow_mut() = Some(skills.clone());
        let command = Command::SetBotSkills {
            bot: self.bot.bot.clone(),
            skills,
        };
        let weak = Rc::downgrade(self);
        app.call(&self.bot.machine, command, move |app, answer| {
            let Some(page) = weak.upgrade() else { return };
            if let Err(why) = answer {
                *page.chosen_skills.borrow_mut() = None;
                page.sheet.fail(&why);
            }
            page.fill(app);
        });
    }

    /// Whether the bot has a browser: it is open, or the machine has the
    /// browser connector and the bot may use it.
    fn uses_browser(&self, bot: &Bot) -> bool {
        if bot.browser {
            return true;
        }
        let added = self.connectors.borrow().as_ref().is_some_and(|listed| {
            listed.as_ref().is_ok_and(|all| {
                all.iter()
                    .any(|c| c.name == "browser" && c.state != ConnectorState::NotAdded)
            })
        });
        let chosen = self
            .chosen
            .borrow()
            .clone()
            .unwrap_or_else(|| bot.connectors.clone());
        added && chosen.is_none_or(|names| names.iter().any(|n| n == "browser"))
    }

    /// The connectors it may use, a switch each; the others of the
    /// catalogue under Others, with Add for one the machine does not have.
    fn touch_section(
        self: &Rc<Self>,
        app: &Rc<App>,
        bot: &Bot,
        control: bool,
        machine: &str,
    ) -> gtk::Box {
        let listed = self.connectors.borrow();
        let all = match listed.as_ref() {
            None => {
                let section = widgets::vbox(8);
                section.append(&widgets::label("What it may touch", &["label"]));
                section.append(&widgets::loading_line("Asking the hub"));
                return section;
            }
            Some(Err(why)) => {
                let section = widgets::vbox(8);
                section.append(&widgets::label("What it may touch", &["label"]));
                if !why.is_empty() {
                    section.append(&widgets::error_line(why));
                }
                return section;
            }
            Some(Ok(all)) => all.clone(),
        };
        drop(listed);
        let chosen = self
            .chosen
            .borrow()
            .clone()
            .unwrap_or_else(|| bot.connectors.clone());
        let in_use: Vec<&Connector> = all
            .iter()
            .filter(|c| c.custom || c.state != ConnectorState::NotAdded)
            .collect();
        let mut rows: Vec<gtk::Widget> = Vec::new();
        let switch_row = |title: &str, detail: &str, on: bool, set: Box<dyn Fn(bool)>| {
            let switch = gtk::Switch::new();
            switch.set_active(on);
            switch.set_sensitive(control);
            widgets::name(&switch, title);
            switch.connect_active_notify(move |s| set(s.is_active()));
            widgets::settings_row(title, detail, Some(switch.upcast_ref()))
        };
        let names: Vec<String> = in_use.iter().map(|c| c.name.clone()).collect();
        let (weak, app_weak) = (Rc::downgrade(self), Rc::downgrade(app));
        let every_names = names.clone();
        rows.push(switch_row(
            "Everything connected on this machine",
            "Also what is added later",
            chosen.is_none(),
            Box::new(move |on| {
                if let (Some(page), Some(app)) = (weak.upgrade(), app_weak.upgrade()) {
                    page.choose(&app, (!on).then(|| every_names.clone()));
                }
            }),
        ));
        if let Some(chosen) = &chosen {
            for connector in &in_use {
                let (weak, app_weak, name, now) = (
                    Rc::downgrade(self),
                    Rc::downgrade(app),
                    connector.name.clone(),
                    chosen.clone(),
                );
                rows.push(switch_row(
                    &connector.title,
                    "",
                    chosen.contains(&connector.name),
                    Box::new(move |on| {
                        if let (Some(page), Some(app)) = (weak.upgrade(), app_weak.upgrade()) {
                            let mut next: Vec<String> =
                                now.iter().filter(|n| **n != name).cloned().collect();
                            if on {
                                next.push(name.clone());
                            }
                            page.choose(&app, Some(next));
                        }
                    }),
                ));
            }
        }
        if in_use.is_empty() {
            rows.push(widgets::settings_row(
                &format!("Nothing is connected on {machine} yet."),
                "",
                None,
            ));
        }
        let section = widgets::settings_section("What it may touch", &rows);
        let others: Vec<gtk::Widget> = all
            .iter()
            .filter(|c| !c.custom && c.state == ConnectorState::NotAdded)
            .map(|connector| {
                let add = control.then(|| {
                    let add = widgets::small_pill("Add", Pill::Normal);
                    widgets::name(&add, &format!("Add {}", connector.title));
                    let (weak, app_weak, name) = (
                        Rc::downgrade(self),
                        Rc::downgrade(app),
                        connector.name.clone(),
                    );
                    add.connect_clicked(move |button| {
                        if let (Some(page), Some(app)) = (weak.upgrade(), app_weak.upgrade()) {
                            button.set_sensitive(false);
                            page.add(&app, &name);
                        }
                    });
                    add.upcast::<gtk::Widget>()
                });
                widgets::settings_row(&connector.title, &connector.description, add.as_ref())
            })
            .collect();
        if !others.is_empty() {
            let heading = widgets::label("Others", &["label"]);
            heading.set_margin_start(4);
            heading.set_margin_top(8);
            section.append(&heading);
            section.append(&group(&others));
        }
        if control {
            let open = widgets::small_pill("Open", Pill::Normal);
            widgets::name(&open, &format!("Open the connectors on “{machine}”"));
            let (weak, app_weak, title) =
                (Rc::downgrade(self), Rc::downgrade(app), machine.to_owned());
            open.connect_clicked(move |_| {
                let (Some(page), Some(app)) = (weak.upgrade(), app_weak.upgrade()) else {
                    return;
                };
                let weak = Rc::downgrade(&page);
                let app_weak = Rc::downgrade(&app);
                // What was added or removed there shows here when it closes.
                connectors::machine_sheet(&app, &page.bot.machine, &title, move || {
                    if let (Some(page), Some(app)) = (weak.upgrade(), app_weak.upgrade()) {
                        page.load(&app, None);
                    }
                });
            });
            let row = widgets::settings_row(
                &format!("Connectors on “{machine}”"),
                "Shared by every bot there: add, set up or remove them",
                Some(open.upcast_ref()),
            );
            row.set_margin_top(8);
            section.append(&group(&[row]));
        }
        section
    }

    fn choose(self: &Rc<Self>, app: &Rc<App>, connectors: Option<Vec<String>>) {
        if self.filling.get() {
            return;
        }
        *self.chosen.borrow_mut() = Some(connectors.clone());
        let command = Command::SetBotConnectors {
            bot: self.bot.bot.clone(),
            connectors,
        };
        let weak = Rc::downgrade(self);
        app.call(&self.bot.machine, command, move |app, answer| {
            let Some(page) = weak.upgrade() else { return };
            if let Err(why) = answer {
                *page.chosen.borrow_mut() = None;
                page.sheet.fail(&why);
            }
            page.fill(app);
        });
    }

    /// Adds a connector to the machine, lets the bot use it, and opens its
    /// sheet for what it needs.
    fn add(self: &Rc<Self>, app: &Rc<App>, name: &str) {
        let command = Command::AddConnector {
            connector: name.to_owned(),
        };
        let (weak, name) = (Rc::downgrade(self), name.to_owned());
        app.call(&self.bot.machine, command, move |app, answer| {
            let Some(page) = weak.upgrade() else { return };
            if let Err(why) = answer {
                page.sheet.fail(&why);
                return;
            }
            let chosen = page.chosen.borrow().clone().unwrap_or_else(|| {
                app.state
                    .borrow()
                    .machine(&page.bot.machine)
                    .and_then(|m| m.bot(&page.bot.bot))
                    .and_then(|b| b.connectors.clone())
            });
            if let Some(mut chosen) = chosen
                && !chosen.contains(&name)
            {
                chosen.push(name.clone());
                page.choose(app, Some(chosen));
            }
            let back = Rc::downgrade(&page);
            let app_weak = Rc::downgrade(app);
            connectors::open(app, &page.bot.machine, &name, move || {
                if let (Some(page), Some(app)) = (back.upgrade(), app_weak.upgrade()) {
                    page.load(&app, None);
                }
            });
            page.load(app, None);
        });
    }

    /// Draws again once the hub's list of bots has had time to follow a
    /// change made here.
    fn refill_soon(self: &Rc<Self>, app: &Rc<App>) {
        let (weak, app_weak) = (Rc::downgrade(self), Rc::downgrade(app));
        glib::timeout_add_local_once(std::time::Duration::from_millis(400), move || {
            if let (Some(page), Some(app)) = (weak.upgrade(), app_weak.upgrade()) {
                page.fill(&app);
            }
        });
    }
}

/// The start of a text, on one line.
fn cut(text: &str, chars: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(chars) {
        Some((at, _)) => format!("{}…", &line[..at]),
        None => line,
    }
}
