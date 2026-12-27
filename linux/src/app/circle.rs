//! The user's other devices: what they share comes and goes by itself, told
//! through [`Sink`]; what the user is asked about them is the desk's
//! ([`mphant_desk::Circle`]).

use std::rc::Rc;
use std::sync::Arc;

use gtk::glib;
use mphant_client::circle::{Circle, CircleSink, Joining, OwnDevice};
use mphant_client::replies::Reply;
use mphant_client::{Client, Device, Enrolled};
use mphant_desk::{CircleAct, CircleConfirm, CircleRow};
use mphant_protocol::DeviceKind;
use mphant_protocol::circle::{Fingerprint, Id};

use super::App;
use super::adding::{kind, new};
use super::machines::own_name;
use crate::model::Machine;
use crate::settings::devices::{self, Known};
use crate::{hub, store};

/// What the user's devices tell the app.
enum News {
    Changed,
    Came(Box<Enrolled>, Option<String>),
    Gone(Vec<Fingerprint>),
    Removed(Option<String>),
    ShutOut(Fingerprint, Option<String>),
    Asks(Joining),
    /// It could not be kept.
    Failed(String),
}

/// Keeps what they know of each other, and hands on the rest.
struct Sink {
    logins: store::Logins,
    news: async_channel::Sender<News>,
}

impl Sink {
    fn post(&self, news: News) {
        // Unbounded: sending never waits, and fails only once the app is gone.
        let _ = self.news.try_send(news);
    }
}

impl CircleSink for Sink {
    fn save(&self, state: String) {
        // It is kept before anybody else hears of what it holds.
        if let Err(why) = self.logins.store(store::CIRCLE, &state) {
            self.post(News::Failed(why));
        }
    }

    fn changed(&self) {
        self.post(News::Changed);
    }

    fn came(&self, machine: Enrolled, by: Option<String>) {
        self.post(News::Came(Box::new(machine), by));
    }

    fn gone(&self, hubs: Vec<Fingerprint>) {
        self.post(News::Gone(hubs));
    }

    fn removed(&self, by: Option<String>) {
        self.post(News::Removed(by));
    }

    fn shut_out(&self, hub: Fingerprint, by: Option<String>) {
        self.post(News::ShutOut(hub, by));
    }

    fn asks_to_join(&self, join: Joining) {
        self.post(News::Asks(join));
    }
}

impl App {
    /// Reads what the user's devices know of each other, before anything
    /// connects.
    pub(super) fn load_circle(self: &Rc<Self>, device: &Arc<Device>) {
        let saved = match self.logins.login(store::CIRCLE) {
            Ok(saved) => saved,
            // Starting anew would throw away what is there.
            Err(why) => return self.say(&why, true),
        };
        let hubs: Vec<Fingerprint> = {
            let state = self.state.borrow();
            let kept = state.machines.iter().filter_map(|machine| {
                let login = self.logins.login(&machine.id).ok()??;
                mphant_client::entry::hub_of(&login)
            });
            kept.map(Fingerprint).collect()
        };
        let (news, heard) = async_channel::unbounded();
        let sink = Arc::new(Sink {
            logins: self.logins.clone(),
            news,
        });
        let circle = {
            let _inside = self.rt.enter();
            let (device, own) = (device.clone(), self.own_device());
            Circle::new(device, own, saved.as_deref(), hubs, sink)
        };
        self.circle.replace(Some(Arc::new(circle)));
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            while let Ok(news) = heard.recv().await {
                match weak.upgrade() {
                    Some(app) => app.heard_of_devices(news),
                    None => return,
                }
            }
        });
        self.circle_changed();
    }

    /// This computer as the others are to see it.
    pub(super) fn own_device(&self) -> OwnDevice {
        let state = self.state.borrow();
        let own = state.machines.iter().find(|machine| machine.is_local());
        OwnDevice {
            name: own_name(),
            kind: DeviceKind::Computer,
            hub: own.and_then(|own| own.fingerprint).map(Fingerprint),
        }
    }

    pub(super) fn circle(&self) -> Option<Arc<Circle>> {
        self.circle.borrow().clone()
    }

    fn heard_of_devices(self: &Rc<Self>, news: News) {
        match news {
            News::Changed => self.circle_changed(),
            News::Came(enrolled, by) => match self.keep(new(*enrolled), None) {
                Ok(name) => {
                    self.desk.borrow_mut().came(&name, by.as_deref());
                    self.changed();
                }
                Err(why) => self.say(&why, true),
            },
            News::Gone(hubs) => {
                let gone: Vec<(String, String)> = {
                    let state = self.state.borrow();
                    let gone = state.machines.iter().filter(|machine| {
                        let hub = machine.fingerprint.map(Fingerprint);
                        hub.is_some_and(|hub| hubs.contains(&hub))
                    });
                    gone.map(|m| (m.id.clone(), m.name())).collect()
                };
                for (id, _) in &gone {
                    self.remove_machine(id);
                }
                let names: Vec<String> = gone.into_iter().map(|(_, name)| name).collect();
                self.desk.borrow_mut().gone(&names);
                self.changed();
            }
            News::Removed(by) => {
                let response = self.desk.borrow_mut().removed(by.as_deref());
                self.respond(response);
            }
            News::ShutOut(hub, by) => {
                let mut desk = self.desk.borrow_mut();
                let response = desk.shut_out(&hub.to_string(), by.as_deref());
                drop(desk);
                self.respond(response);
            }
            News::Asks(join) => {
                let response = self.desk.borrow_mut().asks_to_join(mphant_desk::Joining {
                    number: join.number,
                    machine_id: join.hub.to_string(),
                    from: join.from,
                    devices: join.devices,
                    machines: join.machines,
                    our_devices: join.our_devices,
                    our_machines: join.our_machines,
                });
                self.respond(response);
            }
            News::Failed(why) => self.say(&why, true),
        }
    }

    /// Tells the desk what the user's devices are now, and what this one can
    /// give them.
    fn circle_changed(self: &Rc<Self>) {
        let Some(circle) = self.circle() else { return };
        let offers = {
            let state = self.state.borrow();
            let hubs = state.machines.iter().filter_map(|m| m.fingerprint);
            let offers = hubs.map(Fingerprint).filter_map(|hub| {
                Some(mphant_desk::Offer {
                    machine_id: hub.to_string(),
                    first: circle.sharing(hub)?.first,
                })
            });
            offers.collect()
        };
        let machines = circle.machines().into_iter();
        let machines = machines.map(|machine| mphant_desk::CircleMachine {
            machine_id: machine.hub.to_string(),
            name: machine.name,
        });
        let known = mphant_desk::Circle {
            devices: circle.devices().into_iter().map(device).collect(),
            machines: machines.collect(),
            offers,
        };
        let response = self.desk.borrow_mut().set_circle(known);
        self.respond(response);
        // The settings list them.
        self.changed();
    }

    /// Whether the device a hub knows by `info_id` is one of the user's.
    pub(super) fn is_own_device(&self, info_id: &str) -> bool {
        let circle = self.circle();
        let devices = circle.map(|circle| circle.devices()).unwrap_or_default();
        devices.iter().any(|device| device.info_id == info_id)
    }

    // MARK: - What the user says

    /// Has the user's devices do something that a hub answers. Without a word
    /// of `done` a failure is said in the status line.
    fn with_circle<F>(
        self: &Rc<Self>,
        run: impl FnOnce(Arc<Circle>) -> F,
        done: impl FnOnce(&Rc<App>, Result<(), String>) + 'static,
    ) where
        F: Future<Output = Reply<()>> + Send + 'static,
    {
        let Some(circle) = self.circle() else { return };
        let task = self.rt.spawn(run(circle));
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let answer = match task.await {
                Ok(Ok(answer)) => answer.map_err(|why| hub::sentence(&why)),
                Ok(Err(e)) => Err(hub::message(&e)),
                Err(e) => Err(e.to_string()),
            };
            if let Some(app) = weak.upgrade() {
                done(&app, answer);
                app.changed();
            }
        });
    }

    fn says_problem(self: &Rc<Self>, done: Result<(), String>) {
        if let Err(why) = done {
            self.say(&why, true);
        }
    }

    /// The device that came with the code `ticket` is the user's.
    pub(super) fn let_join(self: &Rc<Self>, machine: String, ticket: u64) {
        let Some(client) = self.client(&machine) else {
            return;
        };
        self.with_circle(
            |circle| async move { circle.joins(&client, ticket).await },
            move |app, done| {
                let problem = done.err();
                let mut desk = app.desk.borrow_mut();
                desk.joined(&machine, ticket, problem.as_deref());
            },
        );
    }

    /// The machine nearby that asks at this computer is the user's.
    pub(super) fn lets_in(self: &Rc<Self>, client: Arc<Client>, ask: u64) {
        self.with_circle(
            |circle| async move { circle.lets_in(&client, ask).await },
            Self::says_problem,
        );
    }

    pub(super) fn join(&self, number: u64, joins: bool) {
        let Some(circle) = self.circle() else { return };
        if joins {
            circle.join(number);
        } else {
            circle.decline(number);
        }
    }

    pub(super) fn share(self: &Rc<Self>, machine_id: &str) {
        if let Ok(hub) = machine_id.parse() {
            self.with_circle(
                move |circle| async move { circle.share(hub).await },
                Self::says_problem,
            );
        }
    }

    pub(super) fn keep_here(&self, machine_id: &str) {
        if let (Some(circle), Ok(hub)) = (self.circle(), machine_id.parse()) {
            circle.keep_here(hub);
        }
    }

    /// Has the hub on this computer trust the user's devices anew.
    pub(super) fn start_over(self: &Rc<Self>) {
        if let Some(client) = self.own_machine() {
            self.with_circle(
                |circle| async move { circle.start_over(&client).await },
                Self::says_problem,
            );
        }
    }

    // MARK: - The settings

    /// The user's devices but this one, each once.
    pub fn known_devices(&self, machines: &[Machine]) -> Vec<Known> {
        let circle = self.circle();
        let devices = circle.as_ref().map(|circle| circle.devices());
        let shared = circle.map(|circle| circle.machines()).unwrap_or_default();
        let shared: Vec<Fingerprint> = shared.into_iter().map(|machine| machine.hub).collect();
        devices::known(machines, &devices.unwrap_or_default(), &shared)
    }

    /// What can be done to a machine and a device for all of them, or to this
    /// device: [`mphant_desk::Desk::circle_rows`].
    pub fn circle_rows(&self, machine_id: Option<&str>, device: Option<&str>) -> Vec<CircleRow> {
        self.desk.borrow().circle_rows(machine_id, device)
    }

    pub fn circle_confirm(&self, act: &CircleAct) -> Option<CircleConfirm> {
        let let_in = match (act, self.circle()) {
            (CircleAct::RemoveDevice { id }, Some(circle)) => {
                let id = id.parse::<Id>().ok()?;
                circle.goes_with(id).into_iter().map(device).collect()
            }
            _ => Vec::new(),
        };
        self.desk.borrow().circle_confirm(act, let_in)
    }

    /// Does what the user said yes to; `keep` are the devices that stay
    /// though the one that goes let them in.
    pub fn circle_act(self: &Rc<Self>, act: &CircleAct, keep: &[String], its_machine: bool) {
        let Some(circle) = self.circle() else { return };
        match act {
            CircleAct::Share { machine_id } => self.share(machine_id),
            CircleAct::RemoveMachine { machine_id } => {
                if let Ok(hub) = machine_id.parse() {
                    circle.remove_machine(hub);
                }
            }
            CircleAct::RemoveDevice { id } => {
                let keep: Vec<Id> = keep.iter().filter_map(|id| id.parse().ok()).collect();
                if let Ok(id) = id.parse() {
                    let removed = circle.remove_device(id, &keep, its_machine);
                    self.says_problem(removed.map_err(|why| hub::sentence(&why)));
                }
            }
            CircleAct::Leave => {
                self.rt.spawn(async move { circle.leave().await });
            }
        }
    }
}

fn device(device: mphant_client::circle::CircleDevice) -> mphant_desk::CircleDevice {
    mphant_desk::CircleDevice {
        id: device.id.to_string(),
        name: device.name,
        kind: kind(device.kind),
        this: device.this,
        since: device.since,
        machine: device.hub.map(|hub| hub.to_string()),
    }
}
