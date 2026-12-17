//! A new bot's first run: what the user wants help with, the role it
//! starts from, the connectors it reaches, what it does by itself, and the
//! engine when nothing can answer yet.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use mphant_protocol::{
    BotRole, Command, Connector, ConnectorState, EngineChoice, EngineKind, ServerMessage,
};

use super::{group, schedule};
use crate::app::App;
use crate::model::{BotRef, MachineId, NameProblem, bot_name, name_problem};
use crate::widgets::{self, Pill, Sheet};
use crate::{connectors, sheets};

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
            widgets::name(&button, &format!("{text} {}", connector.title));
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
                    widgets::name(&switch, &schedule(routine));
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
                    (true, EngineKind::Provider | EngineKind::Remote) => {
                        "Has a key; name a model".to_owned()
                    }
                    (false, EngineKind::Harness) => {
                        format!("Not installed on {}", self.machine_name())
                    }
                    (false, EngineKind::Provider | EngineKind::Remote) => {
                        "Needs an API key".to_owned()
                    }
                };
                let row = widgets::settings_row(&engine.name, &needs, None);
                if engine.ready {
                    let line = row.clone().downcast::<gtk::Box>().expect("a row");
                    let model = (engine.kind != EngineKind::Harness).then(|| {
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
    widgets::name(&button, title);
    button.connect_clicked(move |_| pressed());
    button.upcast()
}
