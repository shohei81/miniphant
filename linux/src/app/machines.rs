//! The machines this app has: their logins, their hub
//! connections, renaming and removing them, and the devices of their hubs.

use std::rc::Rc;
use std::sync::Arc;

use gtk::glib;
use mphant_client::check::{Checked, Hint, Unreached};
use mphant_client::entry::hub_of;
use mphant_client::hosts::Host;
use mphant_client::{Client, Connection, Device, DeviceKey, Error, KeepAlive};
use mphant_protocol::circle::Fingerprint;
use mphant_protocol::login::{InvalidLink, Login, Reach};
use mphant_protocol::{AwakeWhen, Command, ServerMessage};

use super::App;
use super::adding::too_new;
use crate::hub::{self, Forward};
use crate::l10n::tr;
use crate::model::{ConnState, Machine, MachineId};
use crate::settings::devices::Known;
use crate::{localhub, store};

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
    /// worth nothing elsewhere without it, and connects.
    pub(super) fn load_logins(self: &Rc<Self>) {
        match self.logins.device_key() {
            Ok(key) => {
                let _inside = self.rt.enter();
                let device = Device::new(DeviceKey::from_bytes(key));
                self.load_circle(&device);
                self.device.replace(Some(device));
            }
            // Each machine says it for itself.
            Err(why) => self.say(&why, true),
        }
        let machines: Vec<MachineId> = {
            let state = self.state.borrow();
            state.machines.iter().map(|m| m.id.clone()).collect()
        };
        for id in machines {
            if self.state.borrow().machine(&id).is_some_and(|m| m.shown)
                && let Err(state) = self.load_login(&id)
            {
                self.set_state(&id, state);
            }
        }
        self.join_again();
    }

    fn load_login(self: &Rc<Self>, id: &str) -> Result<(), ConnState> {
        let because = |why| ConnState::NoLogin(Some(why));
        let text = self.logins.login(id).map_err(because)?;
        let text = text.ok_or(ConnState::NoLogin(None))?;
        if let Some(hub) = hub_of(&text)
            && let Some(machine) = self.state.borrow_mut().machine_mut(id)
        {
            machine.fingerprint = Some(hub);
        }
        let login = text.parse::<Login>().map_err(|e| match e {
            InvalidLink::Newer => because(too_new()),
            // An earlier version's, which leads nowhere now.
            _ => ConnState::NoLogin(None),
        })?;
        self.connect(id, login).map_err(because)
    }

    /// The hub on this computer lets the app in by itself, so nobody has to
    /// do anything when its login is gone.
    fn join_again(self: &Rc<Self>) {
        let name = own_name();
        let short = name.split('.').next().unwrap_or_default().to_owned();
        let of = {
            let state = self.state.borrow();
            let mut machines = state.machines.iter();
            let lost = machines.find(|m| m.is_lost_local(&short));
            lost.map(|m| m.id.clone())
        };
        let Some(id) = of else { return };
        self.set_state(&id, ConnState::Connecting);
        let task = self.rt.spawn_blocking(move || localhub::join(&name));
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let joined = task.await.unwrap_or_else(|e| Err(hub::other(e)));
            let Some(app) = weak.upgrade() else { return };
            let kept = joined.and_then(|(login, machine)| {
                let is_it = {
                    let state = app.state.borrow();
                    state
                        .machine(&id)
                        .is_some_and(|m| m.is_lost_local(&machine))
                };
                if !is_it {
                    return Err(tr(
                        "Another hub answers on this computer.",
                        "このパソコンでは別のハブが応答しています。",
                    )
                    .to_owned());
                }
                let new = New {
                    login,
                    machine,
                    ssh: None,
                };
                app.keep(new, Some(&id))
            });
            if let Err(why) = kept {
                app.set_state(&id, ConnState::NoLogin(Some(why)));
            }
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
                let host = Host::new(host).map_err(|e| hub::explain(e.trouble(), e))?;
                let (login, host) = (login.clone(), Arc::new(host));
                Client::start_host(login, host, device, forward, KeepAlive::default())
            }
            (None, Reach::Peer(_)) if device.is_none() => {
                return Err(no_key());
            }
            (None, _) => Client::start(login.clone(), device, forward),
        };
        let client = Arc::new(client);
        machine.reset_for(login, client.clone(), generation);
        self.desk.borrow_mut().parted(id);
        // Only this computer is where the app is.
        if machine.is_local()
            && let Some(client) = &machine.client
        {
            client.set_visible(is_visible);
        }
        drop(state);
        self.name_own_hub();
        if let Some(circle) = self.circle() {
            circle.attach(&client);
        }
        self.machines_changed();
        Ok(())
    }

    /// Tells the machines which hub runs on the computer of this app, so that
    /// they list the two as one device.
    fn name_own_hub(&self) {
        let own = self.own_device();
        if let Some(device) = &*self.device.borrow() {
            device.set_machine(own.hub.map(|hub| hub.to_string()));
        }
        if let Some(circle) = self.circle() {
            circle.set_own(own);
        }
    }

    /// Whether a machine's sessions show here. The app stays paired with it.
    pub fn show_machine(self: &Rc<Self>, id: &str, shown: bool) {
        let gone = {
            let mut state = self.state.borrow_mut();
            let Some(machine) = state.machine_mut(id) else {
                return;
            };
            machine.shown = shown;
            if shown {
                Vec::new()
            } else {
                machine.stop(ConnState::Connecting)
            }
        };
        self.withdraw(id, gone.iter().map(|s| s.id.as_str()));
        if shown && let Err(state) = self.load_login(id) {
            self.set_state(id, state);
        }
        self.save();
        self.count_usage();
        self.machines_changed();
    }

    /// Ends all there is with a device: what it may use, and that its own
    /// sessions show here, on both sides. A computer of the user's others, or
    /// a machine they all have, is only taken off this one.
    pub fn remove_known(self: &Rc<Self>, known: &Known) {
        if let (true, Some(id)) = (known.stays_with_others(), &known.machine) {
            return self.remove_machine(id);
        }
        for used in &known.uses {
            let (device, machine) = (known.name.clone(), used.machine_name.clone());
            let command = Command::RevokeDevice {
                name: used.name.clone(),
            };
            self.change_devices(&used.machine, command, move |app, done| {
                if done.is_err() {
                    let said = tr(
                        format!("{device} may still use {machine}: remove it once more."),
                        format!("{device}は今も{machine}を使えます。もう一度外してください。"),
                    );
                    app.say(&said, true);
                }
            });
        }
        let Some(id) = &known.machine else { return };
        let (client, name) = {
            let state = self.state.borrow();
            let machine = state.machine(id);
            let own = machine.and_then(|m| {
                let mut devices = m.devices.iter().flatten();
                devices.find(|d| d.this).map(|d| d.name.clone())
            });
            let client = machine.filter(|m| m.connected() && m.control);
            (client.and_then(|m| m.client.clone()), own)
        };
        let task = client.zip(name).map(|(client, name)| {
            self.rt
                .spawn(async move { client.call(Command::RevokeDevice { name }).await })
        });
        let (weak, id, name) = (Rc::downgrade(self), id.clone(), known.name.clone());
        glib::spawn_future_local(async move {
            let ended = match task {
                // A hub hangs up on a device it does not know any more.
                Some(task) => matches!(
                    task.await,
                    Ok(Ok(ServerMessage::Devices { .. }) | Err(Error::Rejected))
                ),
                None => false,
            };
            let Some(app) = weak.upgrade() else { return };
            app.remove_machine(&id);
            if !ended {
                let said = tr(
                    format!(
                        "Removed here. Remove this computer on {name}, too: Settings › Devices."
                    ),
                    format!(
                        "ここから削除しました。{name}の設定 › デバイスでも、このパソコンを削除してください。"
                    ),
                );
                app.say(&said, false);
            }
        });
    }

    /// Keeps a new login and connects with it: for a machine the app has
    /// already, in place of the old one, and else for `entry`, one without a
    /// login that the user or this computer's own hub says it is. It is
    /// stored before anything connects, so a machine never exists without
    /// it. Answers with the machine's name.
    pub(super) fn keep(self: &Rc<Self>, new: New, entry: Option<&str>) -> Result<String, String> {
        let hub = Some(new.login.fingerprint);
        let known = {
            let state = self.state.borrow();
            let mut machines = state.machines.iter();
            let known = machines.find(|m| m.fingerprint == hub);
            known.map(|m| m.id.clone())
        };
        let known = known.or_else(|| entry.map(str::to_owned));
        let id = known.clone().unwrap_or_else(store::new_id);
        self.logins.store(&id, &new.login.to_string())?;
        let name = {
            let mut state = self.state.borrow_mut();
            if known.is_none() {
                state.machines.push(Machine::new(id.clone(), None));
            }
            let called = state.listed_as(&id, &new.machine);
            let machine = state.machine_mut(&id).expect("it is among them");
            machine.ssh = new.ssh;
            machine.shown = true;
            if !called.is_empty() {
                machine.hub_name = Some(called);
            }
            machine.name()
        };
        let connected = self.connect(&id, new.login);
        self.save();
        connected.map(|()| name)
    }

    /// The user goes about connecting this machine again, whose login is
    /// gone: what is added next takes its place if it is called the same.
    pub fn connect_again(self: &Rc<Self>, id: &str) {
        self.again.replace(Some(id.to_owned()));
        self.run("machine.add");
    }

    /// The machine without a login that `new` is, by [`connect_again`].
    ///
    /// [`connect_again`]: Self::connect_again
    pub(super) fn is_again(&self, new: &New) -> Option<MachineId> {
        let state = self.state.borrow();
        let id = self.again.borrow();
        let machine = state.machine(id.as_deref()?)?;
        let is_it = machine.login.is_none()
            && machine.fingerprint.is_none()
            && machine.hub_name.as_deref() == Some(new.machine.as_str());
        is_it.then(|| machine.id.clone())
    }

    pub fn rename(self: &Rc<Self>, id: &str, name: &str) {
        let name = name.trim();
        if let Some(machine) = self.state.borrow_mut().machine_mut(id) {
            machine.custom_name = (!name.is_empty()).then(|| name.to_owned());
        }
        self.save();
        self.machines_changed();
    }

    /// Whether other computers on the network see this one, and it them.
    pub fn set_hidden(self: &Rc<Self>, hidden: bool) {
        {
            let mut state = self.state.borrow_mut();
            state.hidden = hidden;
            if hidden {
                self.nearby.take();
                self.found.borrow_mut().clear();
            }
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
                    Err(Error::Rejected) => unreached(Hint::Revoked, String::new()),
                    Err(Error::Outdated) => unreached(Hint::Outdated, String::new()),
                    Err(Error::Untrusted(why)) => unreached(Hint::OtherHub, why),
                    Err(e) => unreached(Hint::HubAwake, e.to_string()),
                },
                Some(Err(e)) => unreached(Hint::HubAwake, e.to_string()),
                None => Connection::check(&login, device.as_ref()).await,
            }
        });
        Some(async move {
            let checked = task
                .await
                .unwrap_or_else(|e| unreached(Hint::HubAwake, e.to_string()));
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
        if let (Some(circle), Some(hub)) = (self.circle(), machine.fingerprint) {
            circle.forget(Fingerprint(hub));
        }
        self.withdraw(id, machine.sessions.iter().map(|s| s.id.as_str()));
        drop(machine);
        self.stores.borrow_mut().remove(id);
        if let Err(why) = self.logins.remove(id) {
            self.say(&why, true);
        }
        self.save();
        self.name_own_hub();
        self.count_usage();
        self.machines_changed();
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

    /// Until it is asked for again: it is out of date by then.
    pub fn forget_awake(&self) {
        for machine in &mut self.state.borrow_mut().machines {
            machine.awake = None;
        }
    }

    /// Asks this computer's hub what it does to keep it awake, from now on as
    /// `when` has it.
    pub fn load_awake(self: &Rc<Self>, when: Option<AwakeWhen>) {
        let here = {
            let state = self.state.borrow();
            let own = state.machines.iter().find(|m| m.is_local());
            own.filter(|m| m.connected()).map(|m| m.id.clone())
        };
        let Some(id) = here else { return };
        let machine = id.clone();
        self.call(&machine, Command::Awake { when }, move |app, answer| {
            let awake = match answer {
                Ok(ServerMessage::Awake { awake, .. }) => Some(awake),
                // It is too old for it.
                _ => None,
            };
            let is_new = app
                .state
                .borrow_mut()
                .machine_mut(&id)
                .is_some_and(|machine| std::mem::replace(&mut machine.awake, awake) != awake);
            if is_new {
                app.machines_changed();
            }
        });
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

/// `ssh` finds the way: no network has to be the same.
fn unreached(hint: Hint, detail: String) -> Checked {
    let hints = vec![hint];
    Checked::Unreached(Unreached { hints, detail })
}

pub(super) fn no_key() -> String {
    tr(
        "Make the logins in ~/.local/share/miniphant readable: the key of this computer is there.",
        "~/.local/share/miniphant のログインを読めるようにしてください。このパソコンの鍵があります。",
    )
    .to_owned()
}
