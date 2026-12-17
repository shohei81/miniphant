//! The connectors a bot may use, as a field of the bot form.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use mphant_protocol::{Command, Connector, ConnectorState, ServerMessage};

use crate::app::App;
use crate::widgets;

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
        widgets::name(&every, "Every connector");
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
            widgets::name(&switch, &connector.title);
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
