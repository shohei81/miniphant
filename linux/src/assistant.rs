//! Bots as assistants (docs/assistant.md): a new bot starts from what the
//! user wants help with, the hub's roles, and its first run ends with the
//! bot doing something; each bot has a page saying what it knows, what it
//! does by itself and what it may touch. Engines show only under the
//! page's More, and in the first run when nothing can answer yet.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use mphant_protocol::{
    Bot, BotRole, Command, Connector, ConnectorState, EngineChoice, EngineKind, Routine,
    ServerMessage,
};

use crate::app::App;
use crate::model::{BotRef, MachineId, NameProblem, bot_name, name_problem};
use crate::widgets::{self, Pill, Sheet};
use crate::{browser, connectors, sheets, transfer};

const WEEK: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

/// A routine's schedule as people say it: "Weekdays at 08:00", "Every 2h".
pub fn schedule(routine: &Routine) -> String {
    match (&routine.at, &routine.every) {
        (Some(at), _) => {
            let mut days: Vec<&str> = routine.days.iter().map(String::as_str).collect();
            days.sort_by_key(|d| WEEK.iter().position(|w| w == d));
            days.dedup();
            match days.as_slice() {
                [] => format!("Every day at {at}"),
                d if d == WEEK => format!("Every day at {at}"),
                d if d == &WEEK[..5] => format!("Weekdays at {at}"),
                d if d == &WEEK[5..] => format!("Weekends at {at}"),
                d => format!(
                    "{} at {at}",
                    d.iter()
                        .map(|d| capitalized(d))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            }
        }
        (None, Some(every)) => format!("Every {every}"),
        (None, None) => "Not scheduled".to_owned(),
    }
}

fn capitalized(word: &str) -> String {
    let mut chars = word.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// A bot row's second line: what it does next by itself ("Brief at
/// 08:00", "Bills on Mon at 08:00"), or nothing. Never what answers.
pub fn next_by_itself(bot: &Bot) -> String {
    let now = glib::DateTime::now_local().ok();
    let minutes_now = now
        .as_ref()
        .map_or(0, |n| n.hour() as i64 * 60 + n.minute() as i64);
    // Monday 0.
    let today = now.as_ref().map_or(0, |n| n.day_of_week() as i64 - 1);
    let mut soonest: Option<(i64, String)> = None;
    for routine in &bot.routines {
        let name = capitalized(&routine.name.replace('-', " "));
        let Some(at) = &routine.at else { continue };
        let Some((h, m)) = at
            .split_once(':')
            .and_then(|(h, m)| Some((h.parse::<i64>().ok()?, m.parse::<i64>().ok()?)))
        else {
            continue;
        };
        let minute = h * 60 + m;
        // The first day from today, counting today only if it is still to come.
        let wait = (0..8).find(|ahead| {
            let day = WEEK[((today + ahead) % 7) as usize];
            let runs = routine.days.is_empty() || routine.days.iter().any(|d| d == day);
            runs && (*ahead > 0 || minute > minutes_now)
        });
        let Some(ahead) = wait else { continue };
        let line = match ahead {
            0 => format!("{name} at {at}"),
            1 => format!("{name} tomorrow at {at}"),
            _ => format!(
                "{name} on {} at {at}",
                capitalized(WEEK[((today + ahead) % 7) as usize])
            ),
        };
        let key = ahead * 24 * 60 + minute;
        if soonest.as_ref().is_none_or(|(k, _)| key < *k) {
            soonest = Some((key, line));
        }
    }
    if let Some((_, line)) = soonest {
        return line;
    }
    bot.routines
        .iter()
        .find_map(|r| {
            r.every
                .as_ref()
                .map(|every| format!("{} every {every}", capitalized(&r.name.replace('-', " "))))
        })
        .unwrap_or_default()
}

// MARK: - The first run

/// What the first run has gathered so far.
struct FirstRun {
    sheet: Sheet,
    machine: RefCell<MachineId>,
    machines: Vec<(MachineId, String)>,
    roles: RefCell<Vec<BotRole>>,
    role: RefCell<Option<BotRole>>,
    /// The name the user gave it, its title.
    title: RefCell<String>,
    /// What the user said it should be like, in their own words.
    about: RefCell<Option<String>>,
    routines: RefCell<Vec<String>>,
    /// An engine was chosen in the first run: failures stay on that step.
    tried_engine: Cell<bool>,
}

/// New bot: its name and what it should be like, then a role to start from
/// if any, the role's connectors, what it will do by itself, and Start.
/// Blank, last among the roles, keeps the form.
pub fn new_bot(app: &Rc<App>) {
    let state = app.state.borrow();
    let machines: Vec<(MachineId, String)> = state
        .machines
        .iter()
        .filter(|m| m.connected() && m.control)
        .map(|m| (m.id.clone(), m.name()))
        .collect();
    let preferred = state
        .selected_machine()
        .map(|m| m.id.clone())
        .filter(|id| machines.iter().any(|(m, _)| m == id))
        // A machine with no bots yet is where one is wanted.
        .or_else(|| {
            state
                .machines
                .iter()
                .find(|m| m.connected() && m.control && m.bots.is_empty())
                .map(|m| m.id.clone())
        });
    drop(state);
    let Some(first) = preferred.or_else(|| machines.first().map(|(id, _)| id.clone())) else {
        sheets::failure(
            app,
            "No machine this device may make a bot on is connected.",
        );
        return;
    };
    let sheet = Sheet::new("New bot", "", 520);
    connectors::growing(&sheet, 520);
    let run = Rc::new(FirstRun {
        sheet,
        machine: RefCell::new(first),
        machines,
        roles: RefCell::default(),
        role: RefCell::default(),
        about: RefCell::default(),
        title: RefCell::default(),
        routines: RefCell::default(),
        tried_engine: Cell::new(false),
    });
    let held = RefCell::new(Some(run.clone()));
    run.sheet.dialog.connect_closed(move |_| {
        held.borrow_mut().take();
    });
    run.sheet.present(&app.window);
    run.name_step(app);
}

impl FirstRun {
    fn machine(&self) -> MachineId {
        self.machine.borrow().clone()
    }

    fn machine_name(&self) -> String {
        let machine = self.machine();
        self.machines
            .iter()
            .find(|(id, _)| *id == machine)
            .map(|(_, n)| n.clone())
            .unwrap_or_default()
    }

    /// Empties the sheet for the next step.
    fn step(&self, title: &str) {
        self.sheet.dialog.set_title(title);
        if let Some(heading) = self
            .sheet
            .dialog
            .child()
            .and_then(|body| body.first_child())
            .and_downcast::<gtk::Label>()
        {
            heading.set_text(title);
        }
        widgets::clear(&self.sheet.content);
        widgets::clear(&self.sheet.actions);
        self.sheet.fail("");
    }

    /// Step 1: what it should be called and, optionally, be like. A name a
    /// bot on the machine has is refused here, before the hub is asked.
    fn name_step(self: &Rc<Self>, app: &Rc<App>) {
        self.step("What should your bot be called?");
        let content = &self.sheet.content;
        if self.machines.len() > 1 {
            let names: Vec<String> = self.machines.iter().map(|(_, n)| n.clone()).collect();
            let index = self
                .machines
                .iter()
                .position(|(id, _)| *id == self.machine())
                .unwrap_or(0);
            let select = widgets::select(&names, index);
            let (weak, app_weak) = (Rc::downgrade(self), Rc::downgrade(app));
            select.connect_selected_notify(move |select| {
                let (Some(run), Some(app)) = (weak.upgrade(), app_weak.upgrade()) else {
                    return;
                };
                if let Some((id, _)) = run.machines.get(select.selected() as usize) {
                    *run.machine.borrow_mut() = id.clone();
                    run.name_step(&app);
                }
            });
            content.append(&widgets::field("Machine", &select, None));
        }
        let name = widgets::entry("Pal");
        name.set_text(&self.title.borrow());
        content.append(&widgets::field("Name", &name, None));
        let taken = widgets::error_line("");
        taken.set_visible(false);
        content.append(&taken);
        let like = widgets::entry("");
        like.set_text(self.about.borrow().as_deref().unwrap_or_default());
        content.append(&widgets::field(
            "What should it be like? (optional)",
            &like,
            None,
        ));
        self.sheet.cancel("Cancel");
        let next = widgets::pill("Continue", Pill::Primary);
        let bots: Vec<String> = app
            .state
            .borrow()
            .machine(&self.machine())
            .map(|m| m.bots.iter().map(|b| b.name.clone()).collect())
            .unwrap_or_default();
        let check = {
            let (next, taken) = (next.clone(), taken.clone());
            move |title: &str| {
                let problem = name_problem(title, bots.iter().map(String::as_str));
                // Said once there is a name to say it about.
                let said = match &problem {
                    Some(NameProblem::Taken(name)) => {
                        format!("A bot called “{name}” is already there. Choose another name.")
                    }
                    _ => String::new(),
                };
                taken.set_text(&said);
                taken.set_visible(!said.is_empty());
                next.set_sensitive(problem.is_none());
            }
        };
        check(&name.text());
        let weak = Rc::downgrade(self);
        name.connect_changed(move |e| {
            check(&e.text());
            if let Some(run) = weak.upgrade() {
                *run.title.borrow_mut() = e.text().to_string();
            }
        });
        let weak = Rc::downgrade(self);
        like.connect_changed(move |e| {
            if let Some(run) = weak.upgrade() {
                let words = e.text().trim().to_owned();
                *run.about.borrow_mut() = (!words.is_empty()).then_some(words);
            }
        });
        widgets::submits(&next, &[name.upcast_ref(), like.upcast_ref()]);
        let (weak, app_weak) = (Rc::downgrade(self), Rc::downgrade(app));
        next.connect_clicked(move |_| {
            if let (Some(run), Some(app)) = (weak.upgrade(), app_weak.upgrade()) {
                run.load_roles(&app);
            }
        });
        self.sheet.actions.append(&next);
        name.grab_focus();
    }

    fn load_roles(self: &Rc<Self>, app: &Rc<App>) {
        self.step("Start from a role?");
        self.sheet
            .content
            .append(&widgets::loading_line("Asking the hub what it offers"));
        self.sheet.cancel("Cancel");
        let weak = Rc::downgrade(self);
        app.call(&self.machine(), Command::Roles, move |app, answer| {
            let Some(run) = weak.upgrade() else { return };
            match answer {
                Ok(ServerMessage::Roles { roles, .. }) => *run.roles.borrow_mut() = roles,
                // A hub before roles: the form, as before.
                _ => run.roles.borrow_mut().clear(),
            }
            run.choose_role(app);
        });
    }

    /// Step 2, optional: a role to start from, No starting point for just
    /// the name and the user's words, or Blank.
    fn choose_role(self: &Rc<Self>, app: &Rc<App>) {
        self.step("Start from a role?");
        let content = &self.sheet.content;
        let roles = self.roles.borrow().clone();
        let title = self.title.borrow().trim().to_owned();
        if !roles.is_empty() {
            content.append(&widgets::text(
                &format!(
                    "Optional: a role gives {title} instructions, connectors and routines to start from."
                ),
                &["detail"],
            ));
        }
        let mut rows: Vec<gtk::Widget> = Vec::new();
        // The role that takes the user's own words.
        if let Some(own) = roles.iter().find(|r| r.name == "assistant").cloned() {
            let (weak, app_weak) = (Rc::downgrade(self), Rc::downgrade(app));
            rows.push(choice_row(
                "No starting point",
                "Just its name and what it should be like",
                move || {
                    if let (Some(run), Some(app)) = (weak.upgrade(), app_weak.upgrade()) {
                        run.chose(&app, own.clone());
                    }
                },
            ));
        }
        for role in roles.iter().filter(|r| r.name != "assistant") {
            let (weak, app_weak, chosen) = (Rc::downgrade(self), Rc::downgrade(app), role.clone());
            rows.push(choice_row(&role.title, &role.summary, move || {
                if let (Some(run), Some(app)) = (weak.upgrade(), app_weak.upgrade()) {
                    run.chose(&app, chosen.clone());
                }
            }));
        }
        let (weak, app_weak) = (Rc::downgrade(self), Rc::downgrade(app));
        rows.push(choice_row(
            "Blank",
            "Write its instructions yourself",
            move || {
                if let (Some(run), Some(app)) = (weak.upgrade(), app_weak.upgrade()) {
                    run.sheet.dialog.close();
                    sheets::bot_sheet(&app, None);
                }
            },
        ));
        if roles.is_empty() {
            content.append(&widgets::text(
                &format!(
                    "{} offers no roles. Update Miniphant there to start from one.",
                    self.machine_name()
                ),
                &["detail"],
            ));
        }
        content.append(&group(&rows));
        let back = widgets::pill("Back", Pill::Normal);
        let (weak, app_weak) = (Rc::downgrade(self), Rc::downgrade(app));
        back.connect_clicked(move |_| {
            if let (Some(run), Some(app)) = (weak.upgrade(), app_weak.upgrade()) {
                run.name_step(&app);
            }
        });
        self.sheet.actions.append(&back);
        self.sheet.cancel("Cancel");
    }

    fn chose(self: &Rc<Self>, app: &Rc<App>, role: BotRole) {
        *self.routines.borrow_mut() = role.routines.iter().map(|r| r.name.clone()).collect();
        let connectors = !role.connectors.is_empty();
        *self.role.borrow_mut() = Some(role);
        if connectors {
            self.connect(app);
        } else {
            self.by_itself(app);
        }
    }

    /// Step 2: the role's connectors, each Added or with Add.
    fn connect(self: &Rc<Self>, app: &Rc<App>) {
        let Some(role) = self.role.borrow().clone() else {
            return;
        };
        self.step(&format!("{} works best with", self.title.borrow().trim()));
        let list = widgets::vbox(0);
        list.append(&widgets::loading_line("Asking the hub where each stands"));
        self.sheet.content.append(&list);
        self.sheet.content.append(&widgets::text(
            "Nothing here is needed now. It can be added later on the bot's page.",
            &["detail"],
        ));
        let skip = widgets::pill("Skip", Pill::Plain);
        let next = widgets::pill("Continue", Pill::Primary);
        for button in [&skip, &next] {
            let (weak, app_weak) = (Rc::downgrade(self), Rc::downgrade(app));
            button.connect_clicked(move |_| {
                if let (Some(run), Some(app)) = (weak.upgrade(), app_weak.upgrade()) {
                    run.by_itself(&app);
                }
            });
            self.sheet.actions.append(button);
        }
        let weak = Rc::downgrade(self);
        app.call(&self.machine(), Command::Connectors, move |app, answer| {
            let Some(run) = weak.upgrade() else { return };
            widgets::clear(&list);
            let all = match answer {
                Ok(ServerMessage::Connectors { connectors, .. }) => connectors,
                Ok(_) => Vec::new(),
                Err(why) => {
                    list.append(&widgets::error_line(&why));
                    return;
                }
            };
            let rows: Vec<gtk::Widget> = role
                .connectors
                .iter()
                .filter_map(|name| all.iter().find(|c| c.name == *name))
                .map(|c| run.connector_row(app, c))
                .collect();
            list.append(&group(&rows));
        });
    }

    fn connector_row(self: &Rc<Self>, app: &Rc<App>, connector: &Connector) -> gtk::Widget {
        let (detail, button) = match connector.state {
            ConnectorState::Ready => ("Added".to_owned(), None),
            ConnectorState::NotAdded => (connector.description.clone(), Some("Add")),
            ConnectorState::NeedsSignIn if connectors::missing_keys(connector) => {
                ("Needs a key".to_owned(), Some("Open"))
            }
            ConnectorState::NeedsSignIn => ("Needs sign-in".to_owned(), Some("Open")),
            _ => (
                connector
                    .problem
                    .clone()
                    .unwrap_or_else(|| "Not working".to_owned()),
                Some("Open"),
            ),
        };
        let button = button.map(|text| {
            let button = widgets::small_pill(text, Pill::Normal);
            button.update_property(&[gtk::accessible::Property::Label(&format!(
                "{text} {}",
                connector.title
            ))]);
            let (weak, app_weak, name) = (
                Rc::downgrade(self),
                Rc::downgrade(app),
                connector.name.clone(),
            );
            let adding = connector.state == ConnectorState::NotAdded;
            button.connect_clicked(move |_| {
                let (Some(run), Some(app)) = (weak.upgrade(), app_weak.upgrade()) else {
                    return;
                };
                let machine = run.machine();
                let again = Rc::downgrade(&run);
                let back = Rc::downgrade(&app);
                let closed = move || {
                    if let (Some(run), Some(app)) = (again.upgrade(), back.upgrade()) {
                        run.connect(&app);
                    }
                };
                if adding {
                    // Its own add, then its sheet for what it needs.
                    let name = name.clone();
                    let command = Command::AddConnector {
                        connector: name.clone(),
                    };
                    let sheet = Rc::downgrade(&run);
                    app.call(&machine.clone(), command, move |app, answer| match answer {
                        Ok(_) => connectors::open(app, &machine, &name, closed),
                        Err(why) => {
                            if let Some(run) = sheet.upgrade() {
                                run.sheet.fail(&why);
                            }
                        }
                    });
                } else {
                    connectors::open(&app, &machine, &name, closed);
                }
            });
            button.upcast::<gtk::Widget>()
        });
        widgets::settings_row(&connector.title, &detail, button.as_ref())
    }

    /// Step 3: the role's routines, each with a switch; Start.
    fn by_itself(self: &Rc<Self>, app: &Rc<App>) {
        let Some(role) = self.role.borrow().clone() else {
            return;
        };
        self.step("It will also do this by itself");
        if role.routines.is_empty() {
            self.sheet.content.append(&widgets::text(
                "It does nothing by itself until you add a routine on its page.",
                &["detail"],
            ));
        } else {
            let rows: Vec<gtk::Widget> = role
                .routines
                .iter()
                .map(|routine| {
                    let switch = gtk::Switch::new();
                    switch.set_active(self.routines.borrow().contains(&routine.name));
                    switch.update_property(&[gtk::accessible::Property::Label(&schedule(routine))]);
                    let (weak, name) = (Rc::downgrade(self), routine.name.clone());
                    switch.connect_active_notify(move |switch| {
                        if let Some(run) = weak.upgrade() {
                            let mut chosen = run.routines.borrow_mut();
                            chosen.retain(|n| *n != name);
                            if switch.is_active() {
                                chosen.push(name.clone());
                            }
                        }
                    });
                    widgets::settings_row(
                        &schedule(routine),
                        &routine.what,
                        Some(switch.upcast_ref()),
                    )
                })
                .collect();
            self.sheet.content.append(&group(&rows));
        }
        self.sheet.cancel("Cancel");
        let start = widgets::pill("Start", Pill::Primary);
        let (weak, app_weak) = (Rc::downgrade(self), Rc::downgrade(app));
        start.connect_clicked(move |button| {
            if let (Some(run), Some(app)) = (weak.upgrade(), app_weak.upgrade()) {
                button.set_sensitive(false);
                run.start(&app, None);
            }
        });
        self.sheet.actions.append(&start);
    }

    /// Has the hub make the bot, choose what answers (unless `engine`) and
    /// do the first thing; its chat opens on it.
    fn start(self: &Rc<Self>, app: &Rc<App>, engine: Option<(String, Option<String>)>) {
        let Some(role) = self.role.borrow().clone() else {
            return;
        };
        self.sheet.fail("");
        let spinner = widgets::spinner();
        self.sheet.actions.prepend(&spinner);
        let (engine, model) = engine.map_or((None, None), |(e, m)| (Some(e), m));
        let chosen = self.routines.borrow().clone();
        let command = Command::CreateBotFromRole {
            role: role.name.clone(),
            name: bot_name(self.title.borrow().trim()),
            title: Some(self.title.borrow().trim().to_owned()),
            engine,
            model,
            about: self.about.borrow().clone(),
            routines: Some(
                role.routines
                    .iter()
                    .map(|r| r.name.clone())
                    .filter(|n| chosen.contains(n))
                    .collect(),
            ),
            start: true,
        };
        let machine = self.machine();
        let weak = Rc::downgrade(self);
        app.call(&machine.clone(), command, move |app, answer| {
            let Some(run) = weak.upgrade() else { return };
            spinner.set_visible(false);
            match answer {
                Ok(ServerMessage::BotCreated { bot, notes, .. }) => {
                    run.sheet.dialog.close();
                    app.select_bot(BotRef { machine, bot });
                    if !notes.is_empty() {
                        good_to_know(app, &notes);
                    }
                }
                Ok(_) => run.sheet.fail("The hub answered with something else."),
                Err(why) => run.no_engine(app, why),
            }
        });
    }

    /// When the hub could not make the bot: where nothing can answer, the
    /// engines and what each needs, the only place the first run names them.
    fn no_engine(self: &Rc<Self>, app: &Rc<App>, why: String) {
        let weak = Rc::downgrade(self);
        app.call(&self.machine(), Command::Engines, move |app, answer| {
            let Some(run) = weak.upgrade() else { return };
            let engines = match answer {
                Ok(ServerMessage::Engines { engines, .. }) => engines,
                _ => Vec::new(),
            };
            // A harness that is ready would have been chosen: the failure
            // is another, and is shown where Start was.
            let harness = engines
                .iter()
                .any(|e| e.ready && e.kind == EngineKind::Harness);
            if engines.is_empty() || (harness && !run.tried_engine.get()) {
                run.by_itself(app);
                run.sheet.fail(&why);
                return;
            }
            run.choose_engine(app, &engines, &why);
        });
    }

    fn choose_engine(self: &Rc<Self>, app: &Rc<App>, engines: &[EngineChoice], why: &str) {
        self.step("Choose what answers");
        self.sheet.content.append(&widgets::text(
            &format!(
                "Nothing on {} can answer yet. Choose one and do what it needs.",
                self.machine_name()
            ),
            &["body"],
        ));
        let rows: Vec<gtk::Widget> = engines
            .iter()
            .map(|engine| {
                let needs = match (engine.ready, engine.kind) {
                    (true, EngineKind::Harness) => "Installed".to_owned(),
                    (true, EngineKind::Provider) => "Has a key; name a model".to_owned(),
                    (false, EngineKind::Harness) => {
                        format!("Not installed on {}", self.machine_name())
                    }
                    (false, EngineKind::Provider) => "Needs an API key".to_owned(),
                };
                let row = widgets::settings_row(&engine.name, &needs, None);
                if engine.ready {
                    let line = row.clone().downcast::<gtk::Box>().expect("a row");
                    let model = (engine.kind == EngineKind::Provider).then(|| {
                        let model = widgets::entry("Model");
                        model.set_width_chars(16);
                        model.set_valign(gtk::Align::Center);
                        line.append(&model);
                        model
                    });
                    let use_it = widgets::small_pill("Use", Pill::Normal);
                    use_it.set_valign(gtk::Align::Center);
                    let (weak, app_weak, name) =
                        (Rc::downgrade(self), Rc::downgrade(app), engine.name.clone());
                    use_it.connect_clicked(move |button| {
                        let (Some(run), Some(app)) = (weak.upgrade(), app_weak.upgrade()) else {
                            return;
                        };
                        let model = model
                            .as_ref()
                            .map(|m| m.text().trim().to_owned())
                            .filter(|m| !m.is_empty());
                        button.set_sensitive(false);
                        run.tried_engine.set(true);
                        run.start(&app, Some((name.clone(), model)));
                    });
                    line.append(&use_it);
                }
                row
            })
            .collect();
        self.sheet.content.append(&group(&rows));
        self.sheet.fail(why);
        self.sheet.cancel("Cancel");
    }
}

/// What the hub said the user should know about the new bot.
fn good_to_know(app: &Rc<App>, notes: &[String]) {
    let sheet = Sheet::new("Good to know", "", 420);
    for note in notes {
        sheet.content.append(&widgets::text(note, &["body"]));
    }
    let ok = widgets::pill("OK", Pill::Primary);
    let dialog = sheet.dialog.clone();
    ok.connect_clicked(move |_| {
        dialog.close();
    });
    sheet.actions.append(&ok);
    sheet.present(&app.window);
}

/// A row that is pressed as a whole: a title and a second line.
fn choice_row(title: &str, detail: &str, pressed: impl Fn() + 'static) -> gtk::Widget {
    let button = gtk::Button::new();
    button.add_css_class("settings-row");
    button.add_css_class("choice");
    let lines = widgets::vbox(2);
    lines.set_margin_top(8);
    lines.set_margin_bottom(8);
    lines.set_valign(gtk::Align::Center);
    lines.append(&widgets::text(title, &["body"]));
    if !detail.is_empty() {
        lines.append(&widgets::text(detail, &["detail"]));
    }
    button.set_child(Some(&lines));
    button.update_property(&[gtk::accessible::Property::Label(title)]);
    button.connect_clicked(move |_| pressed());
    button.upcast()
}

fn group(rows: &[gtk::Widget]) -> gtk::Box {
    let group = widgets::vbox(0);
    group.add_css_class("group");
    for row in rows {
        group.append(row);
    }
    group
}

// MARK: - The bot page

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
}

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
                button.update_property(&[gtk::accessible::Property::Label(label)]);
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
            switch.update_property(&[gtk::accessible::Property::Label(title)]);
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
                    add.update_property(&[gtk::accessible::Property::Label(&format!(
                        "Add {}",
                        connector.title
                    ))]);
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
            open.update_property(&[gtk::accessible::Property::Label(&format!(
                "Open the connectors on “{machine}”"
            ))]);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn at(time: &str, days: &[&str]) -> Routine {
        Routine {
            name: "brief".into(),
            what: String::new(),
            at: Some(time.into()),
            days: days.iter().map(|d| (*d).to_owned()).collect(),
            every: None,
            report: true,
            until: None,
        }
    }

    #[test]
    fn schedules_read_as_people_say_them() {
        assert_eq!(schedule(&at("08:00", &[])), "Every day at 08:00");
        assert_eq!(
            schedule(&at("07:30", &["fri", "mon", "tue", "wed", "thu"])),
            "Weekdays at 07:30"
        );
        assert_eq!(schedule(&at("10:00", &["sun", "sat"])), "Weekends at 10:00");
        assert_eq!(schedule(&at("09:00", &["wed", "mon"])), "Mon, Wed at 09:00");
    }
}
