//! The paired machines: their links in the keyring, their hub connections,
//! pairing, renaming and removing them.

use std::rc::Rc;
use std::sync::Arc;

use gtk::glib;
use mphant_client::check::{Checked, Unreached};
use mphant_client::{Client, Connection};
use mphant_protocol::PairingLink;

use super::App;
use crate::hub::Forward;
use crate::model::{ConnState, Machine, MachineId};
use crate::{localhub, notify, sheets, store};

impl App {
    pub(super) fn load_link(self: &Rc<Self>, id: MachineId) {
        let task = self.rt.spawn(store::link(id.clone()));
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let found = task.await.unwrap_or_else(|e| Err(e.to_string()));
            let Some(app) = weak.upgrade() else { return };
            match found {
                // A stored link that no longer parses is as good as none.
                Ok(Some(link)) => {
                    if app.connect(&id, &link).is_err() {
                        app.set_state(&id, ConnState::LinkMissing(None));
                    }
                }
                Ok(None) => app.set_state(&id, ConnState::LinkMissing(None)),
                Err(why) => app.set_state(&id, ConnState::LinkMissing(Some(why))),
            }
        });
    }

    fn set_state(self: &Rc<Self>, id: &str, state: ConnState) {
        if let Some(machine) = self.state.borrow_mut().machine_mut(id) {
            machine.state = state;
        }
        self.changed();
    }

    /// Replaces a machine's hub connection with one for `link`.
    fn connect(self: &Rc<Self>, id: &str, link: &str) -> Result<(), String> {
        let link: PairingLink = link
            .parse()
            .map_err(|_| "Not a Miniphant pairing link.".to_owned())?;
        let generation = self.generations.get() + 1;
        self.generations.set(generation);
        let mut state = self.state.borrow_mut();
        let machine = state
            .machine_mut(id)
            .ok_or("The machine is no longer paired.")?;
        let forward = Forward {
            machine: id.to_owned(),
            generation,
            events: self.events.clone(),
            player: machine.player.clone(),
        };
        let client = {
            let _inside = self.rt.enter();
            Arc::new(Client::start(link.clone(), Arc::new(forward)))
        };
        if machine.relay.is_some() {
            client.set_relay(machine.relay.clone());
        }
        machine.reset_for(&link, client, generation);
        drop(state);
        self.changed();
        Ok(())
    }

    /// Pairs a new machine. The link goes to the keyring before anything
    /// connects, so a machine never exists without its stored credential.
    pub fn add_machine(
        self: &Rc<Self>,
        link: String,
        name: Option<String>,
        done: impl FnOnce(Result<(), String>) + 'static,
    ) {
        let Ok(parsed) = link.parse::<PairingLink>() else {
            done(Err("Not a Miniphant pairing link.".to_owned()));
            return;
        };
        let id = store::new_id();
        let label = name.clone().unwrap_or_else(|| parsed.addr.clone());
        let task = self
            .rt
            .spawn(store::store_link(id.clone(), label, link.clone()));
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let stored = task.await.unwrap_or_else(|e| Err(e.to_string()));
            let Some(app) = weak.upgrade() else { return };
            if let Err(why) = stored {
                done(Err(why));
                return;
            }
            app.state
                .borrow_mut()
                .machines
                .push(Machine::new(id.clone(), name));
            let connected = app.connect(&id, &link);
            app.save();
            done(connected);
        });
    }

    /// Gives an existing machine a new pairing link, e.g. after a revoke.
    pub fn repair(
        self: &Rc<Self>,
        id: &str,
        link: String,
        done: impl FnOnce(Result<(), String>) + 'static,
    ) {
        if link.parse::<PairingLink>().is_err() {
            done(Err("Not a Miniphant pairing link.".to_owned()));
            return;
        }
        let name = self
            .state
            .borrow()
            .machine(id)
            .map(Machine::name)
            .unwrap_or_default();
        let task = self
            .rt
            .spawn(store::store_link(id.to_owned(), name, link.clone()));
        let weak = Rc::downgrade(self);
        let id = id.to_owned();
        glib::spawn_future_local(async move {
            let stored = task.await.unwrap_or_else(|e| Err(e.to_string()));
            let Some(app) = weak.upgrade() else { return };
            done(stored.and_then(|()| app.connect(&id, &link)));
        });
    }

    pub fn rename(self: &Rc<Self>, id: &str, name: &str) {
        let name = name.trim();
        if let Some(machine) = self.state.borrow_mut().machine_mut(id) {
            machine.custom_name = (!name.is_empty()).then(|| name.to_owned());
        }
        self.save();
        self.changed();
    }

    /// Reaches the machine through the relay `host` instead of the one its
    /// hub names, or, with an empty `host`, through that one again.
    pub fn set_relay(self: &Rc<Self>, id: &str, host: &str) -> Result<(), String> {
        let host = match host.trim() {
            "" => None,
            typed => Some(
                mphant_protocol::relay::host(typed)
                    .ok_or_else(|| format!("“{typed}” is not a relay host."))?,
            ),
        };
        if let Some(machine) = self.state.borrow_mut().machine_mut(id) {
            if let Some(client) = &machine.client {
                client.set_relay(host.clone());
            }
            machine.relay = host;
        }
        self.save();
        self.changed();
        Ok(())
    }

    /// Connects to the machine once more, apart from its live connection,
    /// from whatever network this computer is on now, through the relay
    /// chosen here if there is one. `None` when there is no link to try. A
    /// success also retries the live connection at once.
    pub fn check_connection(
        self: &Rc<Self>,
        id: &str,
    ) -> Option<impl Future<Output = Checked> + use<>> {
        let (link, client) = {
            let state = self.state.borrow();
            let machine = state.machine(id)?;
            let mut link = machine.link.clone()?;
            if machine.relay.is_some() {
                link.relay = machine.relay.clone();
            }
            (link, machine.client.clone())
        };
        let task = self.rt.spawn(async move { Connection::check(&link).await });
        Some(async move {
            let checked = task.await.unwrap_or_else(|e| {
                Checked::Unreached(Unreached {
                    direct: None,
                    relay: None,
                    detail: e.to_string(),
                })
            });
            if matches!(checked, Checked::Reached { .. })
                && let Some(client) = client
            {
                client.reconnect();
            }
            checked
        })
    }

    pub fn remove_machine(self: &Rc<Self>, id: &str) {
        let mut state = self.state.borrow_mut();
        let Some(index) = state.machines.iter().position(|m| m.id == id) else {
            return;
        };
        if state.call.as_ref().is_some_and(|c| c.machine == id) {
            drop(state);
            self.end_call();
            state = self.state.borrow_mut();
        }
        let machine = state.machines.remove(index);
        for session in &machine.sessions {
            notify::withdraw(&self.app, &notify::blocked_id(id, &session.id));
        }
        for approval in &machine.approvals {
            notify::withdraw(&self.app, &notify::approval_id(id, approval.id));
        }
        if state.session.as_ref().is_some_and(|s| s.machine == id) {
            state.session = None;
        }
        if state.bot.as_ref().is_some_and(|b| b.machine == id) {
            state.bot = None;
        }
        if state.voice_machine.as_deref() == Some(id) {
            state.voice_machine = None;
        }
        drop(state);
        drop(machine);
        self.rt.spawn(store::remove_link(id.to_owned()));
        self.save();
        self.changed();
    }

    /// Pairs a machine again with a link the user brings.
    pub fn pair_again(self: &Rc<Self>, id: &str) {
        sheets::pairing(self, Some(id.to_owned()), None);
    }

    /// Pairs this app with the hub on this computer through its `mphd`,
    /// as a device named after the computer.
    pub fn pair_local(self: &Rc<Self>) {
        let Some(addr) = localhub::address() else {
            sheets::failure(self, "The hub on this computer is not running.");
            return;
        };
        let host: String = glib::host_name()
            .to_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .take(24)
            .collect();
        let task = self.rt.spawn_blocking(move || {
            // A name already paired is taken by an earlier install of the app.
            let mut last = Err(String::new());
            for n in 1..10 {
                let name = if n == 1 {
                    format!("{host}-app")
                } else {
                    format!("{host}-app-{n}")
                };
                last = localhub::pair(&name, true, Some(&addr));
                if !last.as_ref().is_err_and(|e| e.contains("already paired")) {
                    break;
                }
            }
            last
        });
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let paired = task.await.unwrap_or_else(|e| Err(e.to_string()));
            let Some(app) = weak.upgrade() else { return };
            match paired {
                Ok(link) => app.add_machine(link, None, {
                    let weak = Rc::downgrade(&app);
                    move |result| {
                        if let (Err(why), Some(app)) = (result, weak.upgrade()) {
                            sheets::failure(&app, &why);
                        }
                    }
                }),
                Err(why) => {
                    sheets::failure(&app, &why);
                    app.changed();
                }
            }
        });
    }

    pub fn reconnect_all(&self) {
        for machine in &self.state.borrow().machines {
            if let Some(client) = &machine.client {
                client.reconnect();
            }
        }
    }
}
