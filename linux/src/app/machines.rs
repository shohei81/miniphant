//! The machines this app has: their logins in the keyring, their hub
//! connections, renaming and removing them, and the devices of their hubs.

use std::rc::Rc;
use std::sync::Arc;

use gtk::glib;
use mphant_client::check::{Checked, Miss, Unreached};
use mphant_client::entry::hub_of;
use mphant_client::hosts::Host;
use mphant_client::{Client, Connection, Device, DeviceKey, Error, KeepAlive};
use mphant_protocol::login::{InvalidLink, Login, Reach};
use mphant_protocol::{Command, ServerMessage};

use super::App;
use crate::hub::{self, Forward};
use crate::l10n::tr;
use crate::model::{ConnState, Machine, MachineId};
use crate::{localhub, sheets, store};

/// A login that was just given, with what comes with it.
pub(super) struct New {
    pub login: Login,
    /// What the machine calls itself.
    pub machine: String,
    /// The host it is reached through with `ssh`.
    pub ssh: Option<String>,
}

/// `MPHANT_NEARBY_PORT`, as `mphd` has it: for trying the app out where it
/// touches nothing outside this computer.
pub(super) fn nearby_port() -> Option<u16> {
    std::env::var("MPHANT_NEARBY_PORT").ok()?.parse().ok()
}

/// What machines call this computer.
pub(super) fn own_name() -> String {
    glib::host_name().to_string()
}

impl App {
    /// Reads the key this device is known by, then the logins, which are
    /// worth nothing elsewhere without it.
    pub(super) fn load_logins(self: &Rc<Self>, machines: Vec<MachineId>) {
        let key = self.rt.spawn(store::device_key());
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let key = key.await.unwrap_or_else(|e| Err(e.to_string()));
            let Some(app) = weak.upgrade() else { return };
            match key {
                Ok(key) => {
                    let _inside = app.rt.enter();
                    let key = DeviceKey::from_bytes(key);
                    let device = match nearby_port() {
                        Some(_) => Device::on_this_machine(key),
                        None => Device::new(key),
                    };
                    app.device.replace(Some(device));
                }
                // Each machine says it for itself.
                Err(why) => app.say(&why, true),
            }
            for id in machines {
                app.load_login(id);
            }
            app.is_ready.set(true);
            if let Some(link) = app.opened_with.take() {
                app.follow_link(&link);
            }
        });
    }

    fn load_login(self: &Rc<Self>, id: MachineId) {
        let task = self.rt.spawn(store::login(id.clone()));
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let found = task.await.unwrap_or_else(|e| Err(e.to_string()));
            let Some(app) = weak.upgrade() else { return };
            if let Ok(Some(text)) = &found
                && let Some(machine) = app.state.borrow_mut().machine_mut(&id)
            {
                machine.fingerprint = hub_of(text);
            }
            let state = match found.map(|text| text.map(|text| text.parse::<Login>())) {
                Ok(Some(Ok(login))) => match app.connect(&id, login) {
                    Ok(()) => return,
                    Err(why) => ConnState::NoLogin(Some(why)),
                },
                Ok(Some(Err(InvalidLink::Newer))) => {
                    ConnState::NoLogin(Some(hub::sentence(&InvalidLink::Newer.to_string())))
                }
                // From before machines were reached by their keys.
                Ok(Some(Err(_)) | None) => ConnState::NoLogin(None),
                Err(why) => ConnState::NoLogin(Some(why)),
            };
            app.set_state(&id, state);
        });
    }

    fn set_state(self: &Rc<Self>, id: &str, state: ConnState) {
        if let Some(machine) = self.state.borrow_mut().machine_mut(id) {
            machine.state = state;
        }
        self.machines_changed();
    }

    /// Replaces a machine's hub connection with one for `login`.
    fn connect(self: &Rc<Self>, id: &str, login: Login) -> Result<(), String> {
        let generation = self.generations.get() + 1;
        self.generations.set(generation);
        let device = self.device.borrow().clone();
        let mut state = self.state.borrow_mut();
        let is_visible = !state.hidden;
        let Some(machine) = state.machine_mut(id) else {
            return Ok(());
        };
        let forward = Arc::new(Forward {
            machine: id.to_owned(),
            generation,
            events: self.events.clone(),
        });
        let _inside = self.rt.enter();
        let client = match (&machine.ssh, &login.reach) {
            (Some(host), _) => {
                let host = Host::new(host).map_err(|e| hub::sentence(&e.to_string()))?;
                Client::start_host(login.clone(), Arc::new(host), forward, KeepAlive::default())
            }
            (None, Reach::Peer { .. }) if device.is_none() => {
                return Err(no_key());
            }
            (None, _) => Client::start(login.clone(), device, forward),
        };
        machine.reset_for(login, Arc::new(client), generation);
        // Only this computer is where the app is.
        if machine.is_local()
            && let Some(client) = &machine.client
        {
            client.set_visible(is_visible);
        }
        drop(state);
        self.machines_changed();
        Ok(())
    }

    /// Takes a new login into the keyring and connects with it: for a machine
    /// the app has already, in place of the old one. It is stored before
    /// anything connects, so a machine never exists without it. `done` gets
    /// the machine's name.
    pub(super) fn keep(
        self: &Rc<Self>,
        new: New,
        done: impl FnOnce(&Rc<App>, Result<String, String>) + 'static,
    ) {
        let hub = Some(new.login.fingerprint);
        let known = {
            let state = self.state.borrow();
            let mut machines = state.machines.iter();
            machines
                .find(|m| m.fingerprint == hub)
                .map(|m| m.id.clone())
        };
        let id = known.clone().unwrap_or_else(store::new_id);
        let stored = store::store_login(id.clone(), new.machine.clone(), new.login.to_string());
        let task = self.rt.spawn(stored);
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let stored = task.await.unwrap_or_else(|e| Err(e.to_string()));
            let Some(app) = weak.upgrade() else { return };
            if let Err(why) = stored {
                return done(&app, Err(why));
            }
            let name = {
                let mut state = app.state.borrow_mut();
                if known.is_none() {
                    state.machines.push(Machine::new(id.clone(), None));
                }
                let called = state.listed_as(&id, &new.machine);
                let Some(machine) = state.machine_mut(&id) else {
                    return;
                };
                machine.ssh = new.ssh;
                if !called.is_empty() {
                    machine.hub_name = Some(called);
                }
                machine.name()
            };
            let connected = app.connect(&id, new.login);
            app.save();
            done(&app, connected.map(|()| name));
        });
    }

    pub fn rename(self: &Rc<Self>, id: &str, name: &str) {
        let name = name.trim();
        if let Some(machine) = self.state.borrow_mut().machine_mut(id) {
            machine.custom_name = (!name.is_empty()).then(|| name.to_owned());
        }
        self.save();
        self.machines_changed();
    }

    /// Whether other computers on the network see this one.
    pub fn set_hidden(self: &Rc<Self>, hidden: bool) {
        {
            let mut state = self.state.borrow_mut();
            state.hidden = hidden;
            for machine in state.machines.iter().filter(|m| m.is_local()) {
                if let Some(client) = &machine.client {
                    client.set_visible(!hidden);
                }
            }
        }
        self.save();
        self.changed();
    }

    /// Connects to the machine once more, apart from its live connection,
    /// from whatever network this computer is on now. `None` when there is no
    /// login to try. A success also retries the live connection at once.
    pub fn check_connection(
        self: &Rc<Self>,
        id: &str,
    ) -> Option<impl Future<Output = Checked> + use<>> {
        let (login, ssh, client) = {
            let state = self.state.borrow();
            let machine = state.machine(id)?;
            let login = machine.login.clone()?;
            (login, machine.ssh.clone(), machine.client.clone())
        };
        let device = self.device.borrow().clone();
        let task = self.rt.spawn(async move {
            match ssh.map(|host| Host::new(&host)) {
                Some(Ok(host)) => match Connection::connect_host(&host, &login).await {
                    Ok(hub) => Checked::Reached {
                        route: hub.route(),
                        control: hub.control(),
                    },
                    Err(Error::Rejected) => unreached(Miss::Revoked, String::new()),
                    Err(Error::Outdated) => unreached(Miss::Outdated, String::new()),
                    Err(Error::Untrusted(why)) => unreached(Miss::OtherHub, why),
                    Err(e) => unreached(Miss::NoHub, e.to_string()),
                },
                Some(Err(e)) => unreached(Miss::NoHub, e.to_string()),
                None => Connection::check(&login, device.as_ref()).await,
            }
        });
        Some(async move {
            let checked = task
                .await
                .unwrap_or_else(|e| unreached(Miss::NoHub, e.to_string()));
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
        let machine = state.machines.remove(index);
        drop(state);
        self.withdraw(id, machine.sessions.iter().map(|s| s.id.as_str()));
        drop(machine);
        self.rt.spawn(store::remove_login(id.to_owned()));
        self.save();
        self.machines_changed();
    }

    /// Has the hub on this computer let this app in, through its `mphd`,
    /// which starts it if need be.
    pub fn join_local(self: &Rc<Self>) {
        let name = own_name();
        let task = self.rt.spawn_blocking(move || localhub::join(&name));
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let joined = task.await.unwrap_or_else(|e| Err(e.to_string()));
            let Some(app) = weak.upgrade() else { return };
            match joined {
                Ok((login, machine)) => {
                    let new = New {
                        login,
                        machine,
                        ssh: None,
                    };
                    app.keep(new, |app, kept| {
                        if let Err(why) = kept {
                            sheets::failure(app, &why);
                        }
                    });
                }
                Err(why) => sheets::failure(&app, &why),
            }
        });
    }

    /// The network came back, or is another one.
    pub fn reconnect_all(&self) {
        if let Some(device) = &*self.device.borrow() {
            let _inside = self.rt.enter();
            device.network_changed();
        }
        for machine in &self.state.borrow().machines {
            if let Some(client) = &machine.client {
                client.reconnect();
            }
        }
    }

    // MARK: - The devices of the hubs

    /// Asks a machine which devices may reach it.
    pub(super) fn load_devices(self: &Rc<Self>, machine: &str) {
        self.change_devices(machine, Command::Devices, |_, _| {});
    }

    pub fn load_all_devices(self: &Rc<Self>) {
        let machines: Vec<MachineId> = {
            let state = self.state.borrow();
            let told = state.machines.iter().filter(|m| m.connected() && m.control);
            told.map(|m| m.id.clone()).collect()
        };
        for machine in machines {
            self.load_devices(&machine);
        }
    }

    /// A command that is answered with the devices as they are now.
    pub fn change_devices(
        self: &Rc<Self>,
        machine: &str,
        command: Command,
        done: impl FnOnce(&Rc<App>, Result<(), String>) + 'static,
    ) {
        let id = machine.to_owned();
        self.call(machine, command, move |app, answer| {
            let said = match answer {
                Ok(ServerMessage::Devices { devices, .. }) => {
                    if let Some(machine) = app.state.borrow_mut().machine_mut(&id) {
                        machine.devices = Some(devices);
                    }
                    app.machines_changed();
                    Ok(())
                }
                Ok(_) => Ok(()),
                Err(why) => Err(why),
            };
            done(app, said);
        });
    }
}

/// `ssh` finds the way: there is no relay to say anything of.
fn unreached(miss: Miss, detail: String) -> Checked {
    Checked::Unreached(Unreached {
        miss,
        relay: None,
        local: true,
        detail,
    })
}

pub(super) fn no_key() -> String {
    tr(
        "The key of this computer is not in the keyring.",
        "キーリングにこのパソコンの鍵がありません。",
    )
    .to_owned()
}
