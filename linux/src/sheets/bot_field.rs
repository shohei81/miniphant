//! What a bot may use or follow, as fields of the bot form.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use mphant_protocol::{Command, ConnectorState, ServerMessage};

use crate::app::App;
use crate::widgets;

/// Which of the machine's things a field chooses among.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The connectors a bot may use.
    Connectors,
    /// The skills a bot may follow, on a hub with them (protocol 16).
    Skills,
}

impl Kind {
    fn label(self) -> &'static str {
        match self {
            Kind::Connectors => "Connectors",
            Kind::Skills => "Skills",
        }
    }

    fn every(self) -> &'static str {
        match self {
            Kind::Connectors => "Every connector",
            Kind::Skills => "Every skill",
        }
    }

    fn hint(self, machine: &str) -> String {
        match self {
            Kind::Connectors => format!("What the bot may use on {machine}."),
            Kind::Skills => format!("What the bot may follow on {machine}."),
        }
    }

    fn none_yet(self, machine: &str) -> String {
        match self {
            Kind::Connectors => {
                format!("No connectors on {machine} yet. Add them from a bot's page.")
            }
            Kind::Skills => format!("{machine} has no skills yet."),
        }
    }

    fn command(self) -> Command {
        match self {
            Kind::Connectors => Command::Connectors,
            Kind::Skills => Command::Skills,
        }
    }

    /// The hub's answer as what may be chosen, in its order; `None` for an
    /// answer that offers no choice.
    fn offered(self, answer: ServerMessage) -> Option<Vec<Offer>> {
        match (self, answer) {
            (Kind::Connectors, ServerMessage::Connectors { connectors, .. }) => Some(
                connectors
                    .into_iter()
                    .filter(|c| c.custom || c.state != ConnectorState::NotAdded)
                    .map(|c| Offer {
                        name: c.name,
                        title: c.title,
                        detail: String::new(),
                    })
                    .collect(),
            ),
            (Kind::Skills, ServerMessage::Skills { skills, .. }) => Some(
                skills
                    .into_iter()
                    .map(|s| Offer {
                        title: s.name.clone(),
                        name: s.name,
                        detail: s.description,
                    })
                    .collect(),
            ),
            _ => None,
        }
    }

    /// The command that sets the bot's choice (`None` for every one).
    fn set(self, bot: String, choice: Option<Vec<String>>) -> Command {
        match self {
            Kind::Connectors => Command::SetBotConnectors {
                bot,
                connectors: choice,
            },
            Kind::Skills => Command::SetBotSkills {
                bot,
                skills: choice,
            },
        }
    }
}

/// One thing the machine offers.
struct Offer {
    name: String,
    title: String,
    detail: String,
}

/// The bot form's choice of what the bot may use or follow: every one, also
/// those added later, or the ones switched on. Hidden where the hub offers
/// no choice, as one before connectors or skills does.
pub struct BotField {
    pub root: gtk::Box,
    kind: Kind,
    hint: gtk::Label,
    every: gtk::Switch,
    list: gtk::Box,
    chosen: RefCell<Vec<String>>,
    /// The bot's choice when the form opened: `None` for every one.
    initial: Option<Vec<String>>,
    offered: RefCell<Option<Vec<Offer>>>,
    /// The machine asked last, so a late answer for another is dropped.
    asked: RefCell<String>,
}

impl BotField {
    pub fn new(kind: Kind, initial: Option<Vec<String>>) -> Rc<Self> {
        let root = widgets::vbox(6);
        root.append(&widgets::label(kind.label(), &["label"]));
        let hint = widgets::text("", &["detail"]);
        root.append(&hint);
        let every = gtk::Switch::new();
        every.set_active(initial.is_none());
        widgets::name(&every, kind.every());
        let list = widgets::vbox(0);
        list.add_css_class("group");
        list.append(&widgets::settings_row(
            kind.every(),
            "Also those added later",
            Some(every.upcast_ref()),
        ));
        root.append(&list);
        root.set_visible(false);
        let field = Rc::new(Self {
            root,
            kind,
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
        let (name, has_skills) = app
            .state
            .borrow()
            .machine(machine)
            .map(|m| (m.name(), m.has_skills()))
            .unwrap_or_default();
        if self.kind == Kind::Skills && !has_skills {
            return;
        }
        let (weak, asked) = (Rc::downgrade(self), machine.to_owned());
        app.call(machine, self.kind.command(), move |_, answer| {
            let Some(field) = weak.upgrade() else { return };
            if *field.asked.borrow() != asked {
                return;
            }
            // A hub that does not answer this offers no choice.
            let Some(offered) = answer.ok().and_then(|a| field.kind.offered(a)) else {
                return;
            };
            field.hint.set_text(&if offered.is_empty() {
                field.kind.none_yet(&name)
            } else {
                field.kind.hint(&name)
            });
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
        for offer in offered {
            let switch = gtk::Switch::new();
            switch.set_active(self.chosen.borrow().contains(&offer.name));
            widgets::name(&switch, &offer.title);
            let (weak, name) = (Rc::downgrade(self), offer.name.clone());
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
                &offer.title,
                &offer.detail,
                Some(switch.upcast_ref()),
            ));
        }
    }

    /// What to send the hub after the bot is saved: nothing where it offers
    /// no choice or nothing changed, else the command setting the choice.
    pub fn change(&self, bot: &str, creating: bool) -> Option<Command> {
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
                    .filter(|o| chosen.contains(&o.name))
                    .map(|o| o.name.clone())
                    .collect::<Vec<_>>(),
            )
        };
        let before = if creating { None } else { self.initial.clone() };
        (choice != before).then(|| self.kind.set(bot.to_owned(), choice))
    }
}
