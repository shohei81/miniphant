//! Letting devices in, and adding machines: what the desk asks for on the way
//! ([`Effect::Invite`] to [`Effect::AnswerAsk`]), carried out with the hubs,
//! the network and `ssh`.
//!
//! [`Effect::Invite`]: mphant_desk::Effect::Invite
//! [`Effect::AnswerAsk`]: mphant_desk::Effect::AnswerAsk

use std::collections::HashMap;
use std::os::unix::fs::DirBuilderExt;
use std::rc::Rc;
use std::sync::Arc;

use gtk::glib;
use gtk::prelude::*;
use mphant_client::hosts::{self, HostError};
use mphant_client::introduce::{enroll_with_all, introduce};
use mphant_client::nearby::{self, AskError, Found, Nearby, NearbyListener, Reach};
use mphant_client::{Client, Device, Enrolled, Error, LinkFrom};
use mphant_desk::trouble::Trouble;
use mphant_desk::{
    Accept, ConnectState, DeviceKind, JoinAnswer, JoinRequest, Newcomer, SessionRef, SshHost,
    WindowId,
};
use mphant_protocol::login::{InvalidLink, Invitation};
use mphant_protocol::{AskAnswer, Command, Introduced, NewSession, ServerMessage, hex};
use tokio::sync::oneshot;
use tokio::task::AbortHandle;

use super::App;
use super::machines::{New, nearby_port, no_key, own_name};
use crate::l10n::tr;
use crate::{hub, localhub};

/// The machines being added, by the desk's number.
pub(super) type Adding = HashMap<u32, Way>;

/// One of them, on its way.
pub(super) struct Way {
    task: Option<AbortHandle>,
    /// Says that both screens showed the same digits, and what the user agrees
    /// to.
    accept: Option<oneshot::Sender<Accept>>,
    /// The host's name, and what `ssh` needs a person for.
    host: String,
    command: Vec<String>,
    /// That puts Miniphant there.
    installs: bool,
    /// The terminal that runs it.
    session: Option<SessionRef>,
}

/// What a task says on its way.
enum Step {
    Digits {
        number: String,
        allowed: bool,
        /// It wants to be let in here too.
        both: bool,
        /// It says that this computer is its user's own.
        own: bool,
    },
    /// `ssh` cannot go on alone; the command does what it needs.
    Person {
        command: Vec<String>,
        install: bool,
    },
    Done {
        new: Box<New>,
        both: bool,
    },
    Failed(String),
}

type Steps = async_channel::Sender<Step>;

/// What is found goes to the main loop through a channel.
struct Seen(async_channel::Sender<Vec<Found>>);

impl NearbyListener for Seen {
    fn changed(&self, machines: Vec<Found>) {
        let _ = self.0.try_send(machines);
    }
}

pub(super) fn kind(kind: mphant_protocol::DeviceKind) -> DeviceKind {
    use mphant_protocol::DeviceKind as Is;
    match kind {
        Is::Phone => DeviceKind::Phone,
        Is::Tablet => DeviceKind::Tablet,
        Is::Computer => DeviceKind::Computer,
    }
}

impl App {
    pub(super) fn client(&self, machine: &str) -> Option<Arc<Client>> {
        self.state.borrow().machine(machine)?.client.clone()
    }

    /// This computer's own machine, when this app may let others in there.
    pub(super) fn own_machine(&self) -> Option<Arc<Client>> {
        let state = self.state.borrow();
        let mut machines = state.machines.iter();
        let own = machines.find(|m| m.is_local() && m.connected() && m.control)?;
        own.client.clone()
    }

    // MARK: - A code for another device

    pub(super) fn invite(self: &Rc<Self>, ask: u32, machine: String, control: bool) {
        let Some(client) = self.client(&machine) else {
            return;
        };
        // The link gets a key the hub never sees: what comes along later is
        // sealed with it.
        let task = self.rt.spawn(async move { client.invite(control).await });
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let invited = match task.await {
                Ok(Ok(invited)) => invited.map_err(|why| hub::refused(&why)),
                Ok(Err(e)) => Err(hub::message(&e)),
                Err(e) => Err(hub::other(&e)),
            };
            let Some(app) = weak.upgrade() else { return };
            match invited {
                Ok(code) => {
                    let response = app.desk.borrow_mut().invited(
                        ask,
                        &machine,
                        code.ticket,
                        &code.link,
                        code.until,
                    );
                    app.respond(response);
                }
                Err(why) => app.desk.borrow_mut().invite_failed(ask, &why),
            }
            app.changed();
        });
    }

    pub(super) fn close_invite(self: &Rc<Self>, machine: &str, ticket: u64) {
        // One that is gone needs no closing.
        self.call(machine, Command::CloseInvite { ticket }, |_, _| {});
    }

    pub(super) fn device_added(self: &Rc<Self>, machine: &str, added: &mphant_client::DeviceAdded) {
        let circle = self.circle().zip(self.client(machine)).zip(added.ticket);
        let newcomer = circle.and_then(|((circle, client), ticket)| circle.asks(&client, ticket));
        let newcomer = newcomer.map(|newcomer| Newcomer {
            name: newcomer.name,
            kind: kind(newcomer.kind),
            machines: newcomer.machines,
        });
        let (id, added) = (machine.to_owned(), added.clone());
        // The hub's list tells which device it is, by more than its name.
        self.change_devices(machine, Command::Devices, move |app, _| {
            let known = {
                let state = app.state.borrow();
                let devices = state.machine(&id).and_then(|m| m.devices.as_ref());
                let mut devices = devices.into_iter().flatten();
                let device = devices.find(|device| device.name == added.name);
                let info_id = device.and_then(|device| device.id.as_deref());
                info_id.is_some_and(|info_id| app.is_own_device(info_id))
            };
            let kind = kind(added.kind);
            let mut desk = app.desk.borrow_mut();
            let response = desk.device_added(&id, &added.name, kind, added.ticket, newcomer, known);
            drop(desk);
            app.respond(response);
        });
    }

    /// Gives the device that came with the code `ticket` the other machines
    /// too.
    pub(super) fn introduce(
        self: &Rc<Self>,
        machine: String,
        ticket: u64,
        control: bool,
        others: Vec<String>,
    ) {
        let Some(to) = self.client(&machine) else {
            return;
        };
        let others: Vec<(String, String, Arc<Client>)> = {
            let state = self.state.borrow();
            let found = others.iter().filter_map(|id| state.machine(id));
            found
                .filter_map(|m| Some((m.id.clone(), m.name(), m.client.clone()?)))
                .collect()
        };
        let ids: Vec<String> = others.iter().map(|(id, ..)| id.clone()).collect();
        let task = self.rt.spawn(async move {
            let others: Vec<(String, &Client)> = others
                .iter()
                .map(|(_, name, client)| (name.clone(), &**client))
                .collect();
            introduce(&to, ticket, control, &others).await
        });
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let came = match task.await {
                Ok(Ok(Ok(came))) => came,
                // The sheet says which machines the device did not get.
                _ => Vec::new(),
            };
            let Some(app) = weak.upgrade() else { return };
            let got = ids.into_iter().zip(came).filter(|(_, came)| *came);
            let got: Vec<String> = got.map(|(id, _)| id).collect();
            app.desk.borrow_mut().introduced(&machine, ticket, &got);
            app.changed();
        });
    }

    /// Another device of the user's gave this computer its machines. Those
    /// that are new here are named: nobody asked for each of them.
    pub(super) fn introduced(self: &Rc<Self>, machines: Vec<Introduced>) {
        let Some(device) = self.device.borrow().clone() else {
            return;
        };
        let known: Vec<[u8; 32]> = {
            let state = self.state.borrow();
            let hubs = state.machines.iter().filter_map(|m| m.fingerprint);
            hubs.collect()
        };
        let had = known.clone();
        let task = self.rt.spawn(async move {
            let kind = mphant_protocol::DeviceKind::Computer;
            enroll_with_all(&device, machines, &known, &own_name(), kind).await
        });
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let came = task.await.unwrap_or_default();
            let Some(app) = weak.upgrade() else { return };
            let (mut added, mut problems) = (Vec::new(), Vec::new());
            for one in came {
                match one.enrolled {
                    Ok(enrolled) => {
                        let is_new = !had.contains(&enrolled.login.fingerprint);
                        match app.keep(new(enrolled), None) {
                            Ok(name) if is_new => added.push(name),
                            Ok(_) => {}
                            Err(why) => problems.push(why),
                        }
                    }
                    Err(e) => problems.push(format!("{}: {}", one.machine, enrolling(&e))),
                }
            }
            // In one line: the next one would take its place.
            let failed = !problems.is_empty();
            if !added.is_empty() {
                problems.insert(0, came_along(&added));
            }
            if !problems.is_empty() {
                app.say(&problems.join(" · "), failed);
            }
        });
    }

    // MARK: - Machines that can be added

    /// Looks for machines nearby for as long as the picker is open, and reads
    /// the names in the SSH configuration.
    pub(super) fn find_machines(self: &Rc<Self>) {
        let hosts = hosts::ssh_hosts().into_iter().map(|host| SshHost {
            detail: match (&host.user, &host.address) {
                (Some(user), address) => {
                    format!("{user}@{}", address.as_deref().unwrap_or(&host.name))
                }
                (None, address) => address.clone().unwrap_or_default(),
            },
            name: host.name,
        });
        let has: Vec<String> = {
            let state = self.state.borrow();
            let hosts = state.machines.iter().filter(|m| m.connected());
            hosts.filter_map(|m| m.ssh.clone()).collect()
        };
        let hosts = hosts.filter(|host| !has.contains(&host.name)).collect();
        self.desk.borrow_mut().set_ssh_hosts(hosts);
        self.changed();
        if self.nearby.borrow().is_some() || self.state.borrow().hidden {
            return;
        }
        let (seen, found) = async_channel::unbounded();
        let looking = {
            let _inside = self.rt.enter();
            let reach = nearby_port().map_or(Reach::Network, |port| Reach::Machine { port });
            Nearby::look_on(reach, Arc::new(Seen(seen)))
        };
        match looking {
            Ok(looking) => drop(self.nearby.replace(Some(looking))),
            Err(why) => return self.say(&hub::other(why), true),
        }
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            while let Ok(found) = found.recv().await {
                let Some(app) = weak.upgrade() else { return };
                app.found.replace(found);
                app.show_found();
            }
        });
    }

    /// The picker has closed.
    pub(super) fn stop_finding(&self) {
        if self.adding.borrow().is_empty() {
            self.nearby.take();
        }
    }

    /// Those nearby but for this computer and the machines the app has.
    pub(super) fn show_found(self: &Rc<Self>) {
        let nearby = {
            let state = self.state.borrow();
            let own = self.own_peer.borrow();
            // One without a login is to be found: it is added once more.
            let has = |id: &[u8; 32]| {
                let mut logins = state.machines.iter().filter_map(|m| m.login.as_ref());
                logins.any(|login| login.fingerprint == *id)
            };
            let found = self.found.borrow();
            let others = found.iter().filter(|machine| {
                own.as_deref() != Some(&hex::encode(&machine.id)) && !has(&machine.id)
            });
            others
                .map(|machine| mphant_desk::Nearby {
                    peer: hex::encode(&machine.id),
                    name: machine.name.clone(),
                    version: machine.version.clone(),
                })
                .collect()
        };
        self.desk.borrow_mut().set_nearby(nearby);
        self.changed();
    }

    // MARK: - Adding one

    /// Runs a task that adds a machine, and tells the desk what it says.
    fn add<F>(self: &Rc<Self>, ask: u32, run: impl FnOnce(Steps) -> F)
    where
        F: Future<Output = Result<(New, bool), Step>> + Send + 'static,
    {
        let (steps, said) = async_channel::unbounded();
        let work = run(steps.clone());
        let task = self.rt.spawn(async move {
            let last = match work.await {
                Ok((new, both)) => Step::Done {
                    new: Box::new(new),
                    both,
                },
                Err(step) => step,
            };
            let _ = steps.send(last).await;
        });
        let mut adding = self.adding.borrow_mut();
        let way = adding.entry(ask).or_insert_with(|| Way {
            task: None,
            accept: None,
            host: String::new(),
            command: Vec::new(),
            installs: false,
            session: None,
        });
        way.task = Some(task.abort_handle());
        drop(adding);
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            while let Ok(step) = said.recv().await {
                match weak.upgrade() {
                    Some(app) if app.adding.borrow().contains_key(&ask) => app.step(ask, step),
                    _ => return,
                }
            }
        });
    }

    fn step(self: &Rc<Self>, ask: u32, step: Step) {
        let state = match step {
            Step::Digits {
                number,
                allowed,
                both,
                own,
            } => ConnectState::Digits {
                number,
                allowed,
                both,
                own,
                confirmed: false,
            },
            Step::Person { command, install } => {
                let mut adding = self.adding.borrow_mut();
                let Some(way) = adding.get_mut(&ask) else {
                    return;
                };
                // The picker has closed for the terminal, so what is left to
                // do is only said.
                if way.session.take().is_some() {
                    let host = way.host.clone();
                    let signed_in = install && !way.installs;
                    drop(adding);
                    let why = if signed_in {
                        tr(
                            format!("Add {host} once more to install Miniphant there."),
                            format!(
                                "{host}をもう一度追加すると、Miniphantをインストールできます。"
                            ),
                        )
                    } else {
                        tr(
                            format!(
                                "Add {host} once more to go on: the terminal was closed before."
                            ),
                            format!(
                                "{host}をもう一度追加すると続けられます。ターミナルが途中で閉じられました。"
                            ),
                        )
                    };
                    return self.not_added(ask, &why);
                }
                way.installs = install;
                // What the user would type; the options that are ours say
                // nothing to them.
                let line = if install {
                    localhub::INSTALL.to_owned()
                } else {
                    format!("ssh {}", way.host)
                };
                way.command = command;
                if install {
                    ConnectState::NotInstalled { line }
                } else {
                    ConnectState::NeedsTerminal { line }
                }
            }
            Step::Done { new, both } => {
                let entry = self.is_again(&new);
                let hub = hex::encode(&new.login.fingerprint);
                match self.keep(*new, entry.as_deref()) {
                    Ok(name) => {
                        self.adding.borrow_mut().remove(&ask);
                        self.desk.borrow_mut().machine_added(ask, &hub, &name, both);
                        self.changed();
                    }
                    Err(why) => self.not_added(ask, &why),
                }
                return;
            }
            Step::Failed(why) => return self.not_added(ask, &why),
        };
        let response = self.desk.borrow_mut().connecting(ask, state);
        self.respond(response);
    }

    fn not_added(self: &Rc<Self>, ask: u32, problem: &str) {
        self.adding.borrow_mut().remove(&ask);
        let state = ConnectState::Failed {
            problem: problem.to_owned(),
        };
        let response = self.desk.borrow_mut().connecting(ask, state);
        self.respond(response);
    }

    pub(super) fn cancel_add(&self, ask: u32) {
        let way = self.adding.borrow_mut().remove(&ask);
        if let Some(task) = way.and_then(|way| way.task) {
            task.abort();
        }
    }

    /// Asks a machine nearby to let this one in.
    pub(super) fn ask(self: &Rc<Self>, ask: u32, peer: &str) {
        let device = self.device.borrow().clone();
        let found = self.found.borrow();
        let found = found.iter().find(|m| hex::encode(&m.id) == peer).cloned();
        let own = self.own_machine();
        let (accept, accepted) = oneshot::channel();
        self.add(ask, |steps| async move {
            let device = device.ok_or_else(|| Step::Failed(no_key()))?;
            let found = found.ok_or_else(|| {
                Step::Failed(asking(&AskError::Unreachable(String::new()), "").to_owned())
            })?;
            ask_in(&device, found, own, accepted, &steps).await
        });
        if let Some(way) = self.adding.borrow_mut().get_mut(&ask) {
            way.accept = Some(accept);
        }
    }

    pub(super) fn accept_ask(&self, ask: u32, how: Accept) {
        let mut adding = self.adding.borrow_mut();
        if let Some(accept) = adding.get_mut(&ask).and_then(|way| way.accept.take()) {
            let _ = accept.send(how);
        }
    }

    pub(super) fn ssh_add(self: &Rc<Self>, ask: u32, host: String) {
        self.add(ask, {
            let host = host.clone();
            move |_| async move {
                match hosts::ssh_add(&host, &own_name(), &|_| ()).await {
                    Ok(joined) => {
                        let new = New {
                            login: joined.login,
                            machine: joined.machine,
                            ssh: Some(host),
                        };
                        Ok((new, false))
                    }
                    Err(HostError::NeedsPerson { command }) => Err(Step::Person {
                        command,
                        install: false,
                    }),
                    Err(HostError::NoHub { install }) => Err(Step::Person {
                        command: install,
                        install: true,
                    }),
                    Err(e) => Err(Step::Failed(hub::explain(e.trouble(), e))),
                }
            }
        });
        if let Some(way) = self.adding.borrow_mut().get_mut(&ask) {
            way.host = host;
        }
    }

    /// Does in a terminal of this computer what `ssh` needs a person for.
    /// The shell ends with it once it is done, and only then: what went wrong
    /// stays to be read, and can be tried again there.
    pub(super) fn run_in_terminal(self: &Rc<Self>, ask: u32, window: WindowId, machine: String) {
        let line = {
            let adding = self.adding.borrow();
            let Some(way) = adding.get(&ask) else { return };
            format!("{} && exit", hosts::command_line(&way.command))
        };
        let command = Command::NewSession(NewSession {
            cwd: signing_in(),
            text: Some(line),
            ..NewSession::default()
        });
        let of = machine.clone();
        self.call(&machine, command, move |app, answer| {
            match answer {
                Ok(ServerMessage::SessionOpened { session, .. }) => {
                    let session = SessionRef {
                        machine: of,
                        session,
                    };
                    if let Some(way) = app.adding.borrow_mut().get_mut(&ask) {
                        way.session = Some(session.clone());
                    }
                    app.desk.borrow_mut().opened(window, session);
                }
                Ok(_) => {}
                Err(why) => {
                    let response = app.desk.borrow_mut().failed(window, &why);
                    app.respond(response);
                    app.not_added(ask, &why);
                }
            }
            app.changed();
        });
    }

    /// Goes on with the machines whose terminal has ended.
    pub(super) fn terminals_ended(self: &Rc<Self>, machine: &str) {
        let ended: Vec<(u32, String)> = {
            let state = self.state.borrow();
            let Some(here) = state.machine(machine) else {
                return;
            };
            let adding = self.adding.borrow();
            let gone = |way: &Way| {
                let session = way.session.as_ref().filter(|s| s.machine == machine);
                session.is_some_and(|s| here.connected() && here.session(&s.session).is_none())
            };
            let ended = adding.iter().filter(|(_, way)| gone(way));
            ended.map(|(ask, way)| (*ask, way.host.clone())).collect()
        };
        for (ask, host) in ended {
            let is_new = self
                .adding
                .borrow()
                .get(&ask)
                .and_then(|way| way.task.as_ref())
                .is_none_or(AbortHandle::is_finished);
            // Not again while it tries.
            if is_new {
                self.ssh_add(ask, host);
            }
        }
    }

    /// Adds the machine a link leads to, the one on the clipboard when there
    /// is none.
    pub(super) fn paste_link(self: &Rc<Self>, ask: u32, link: Option<String>) {
        let device = self.device.borrow().clone();
        let clipboard = self.window.clipboard();
        let (read, text) = oneshot::channel();
        match link {
            Some(link) => drop(read.send(link)),
            None => clipboard.read_text_async(gtk::gio::Cancellable::NONE, move |text| {
                let text = text.ok().flatten().unwrap_or_default();
                let _ = read.send(text.to_string());
            }),
        }
        self.add(ask, |_| async move {
            let text = text.await.unwrap_or_default();
            follow(device, text.trim()).await.map(|new| (new, false))
        });
    }

    /// The app was opened with a link. Anybody can have written it, so it only
    /// goes into the picker, where the user says whether to follow it.
    pub fn follow_link(self: &Rc<Self>, link: &str) {
        if let Err(e) = link.trim().parse::<Invitation>() {
            return self.say(&no_invitation(e), true);
        }
        self.close_settings();
        let response = self.desk.borrow_mut().offer_link(link.trim());
        self.respond(response);
    }

    // MARK: - Another machine wants in

    pub(super) fn wants_in(
        self: &Rc<Self>,
        machine: &str,
        request: Option<mphant_client::WantsIn>,
    ) {
        let request = request.map(|request| JoinRequest {
            id: request.ask,
            name: request.name,
            kind: kind(request.kind),
            number: request.number,
            both: request.both,
            joins: request.joins,
        });
        let is_new = request.is_some();
        self.desk.borrow_mut().set_join_request(machine, request);
        if is_new && !self.window.is_active() {
            self.app.send_notification(
                Some("join"),
                &gtk::gio::Notification::new(tr(
                    "Another machine wants to connect",
                    "ほかのマシンが接続を求めています",
                )),
            );
        } else {
            self.app.withdraw_notification("join");
        }
        self.changed();
    }

    pub(super) fn answer_ask(self: &Rc<Self>, machine: &str, ask: u64, answer: JoinAnswer) {
        let answer = match answer {
            JoinAnswer::Own => {
                if let Some(client) = self.client(machine) {
                    self.lets_in(client, ask);
                }
                return;
            }
            JoinAnswer::Refuse => AskAnswer::Refuse,
            JoinAnswer::Allow => AskAnswer::Allow,
            JoinAnswer::AllowBoth => AskAnswer::AllowBoth,
        };
        self.report(
            machine,
            Command::AnswerAsk {
                ask,
                answer,
                link: None,
            },
        );
    }
}

fn came_along(names: &[String]) -> String {
    let all = names.join(", ");
    let were = if names.len() == 1 { "was" } else { "were" };
    tr(
        format!("{all} {were} added too"),
        format!("{}も追加しました", names.join("、")),
    )
}

pub(super) fn new(enrolled: Enrolled) -> New {
    New {
        login: enrolled.login,
        machine: enrolled.machine,
        ssh: None,
    }
}

/// The folder of the terminal that signs in: an empty one, for a session's
/// folder is what devices that only watch may read.
fn signing_in() -> String {
    let folder = glib::user_runtime_dir().join("mph/ssh");
    let made = std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&folder);
    match made {
        Ok(()) => folder.to_string_lossy().into_owned(),
        // The hub shows nothing of the home folder to them either.
        Err(_) => "~".into(),
    }
}

/// Why a link adds no machine. Only an invitation does: a login is another
/// device's, or one somebody else made up.
fn no_invitation(error: InvalidLink) -> String {
    match error {
        InvalidLink::Unknown => tr(
            "Copy the link of “Add a phone or computer” there, or the one “mphd pair” prints.",
            "相手のマシンで「スマートフォンやパソコンを追加」か「mphd pair」のリンクをコピーしてください。",
        )
        .to_owned(),
        InvalidLink::Newer => too_new(),
        InvalidLink::Old => hub::explain(Trouble::Outdated, error),
        InvalidLink::Invitation | InvalidLink::Login => hub::explain(Trouble::Used, error),
    }
}

/// A link is of a newer Miniphant than this one.
pub(super) fn too_new() -> String {
    tr(
        "Update Miniphant on this computer first: the link is of a newer one.",
        "先にこのパソコンのMiniphantを更新してください。新しいMiniphantのリンクです。",
    )
    .to_owned()
}

/// Enrolls with what a link names.
async fn follow(device: Option<Arc<Device>>, link: &str) -> Result<New, Step> {
    let invitation = link
        .parse::<Invitation>()
        .map_err(|e| Step::Failed(no_invitation(e)))?;
    let device = device.ok_or_else(|| Step::Failed(no_key()))?;
    let kind = mphant_protocol::DeviceKind::Computer;
    let enrolled = device
        .enroll(&invitation, LinkFrom::User, &own_name(), kind)
        .await;
    enrolled.map(new).map_err(|e| Step::Failed(enrolling(&e)))
}

/// Why a device was not let in with an invitation.
fn enrolling(error: &Error) -> String {
    match error {
        Error::Used => tr(
            "Make a new link there: each works once, for 10 minutes.",
            "相手のマシンで新しいリンクを作ってください。リンクは10分間、1回だけ使えます。",
        )
        .to_owned(),
        Error::Unreachable(_) => tr(
            "Check that the machine is on, and that both are on the same network or on Tailscale: it is silent.",
            "マシンの電源が入っていて、両方が同じネットワークかTailscaleにあることを確認してください。応答がありません。",
        )
        .to_owned(),
        e => hub::message(e),
    }
}

fn asking(error: &AskError, name: &str) -> String {
    match error {
        AskError::Refused => tr(
            format!("{name} refused."),
            format!("{name}が接続を拒否しました。"),
        ),
        AskError::TimedOut => tr(
            format!("Allow it on the screen of {name}, then try again."),
            format!("{name}の画面で許可してから、もう一度試してください。"),
        ),
        AskError::Unreachable(_) => tr(
            "Check that the machine is on and online, then try again: it is silent.",
            "マシンの電源とネットワークを確認して、もう一度試してください。応答がありません。",
        )
        .to_owned(),
        AskError::Busy => tr(
            format!("Try again in a minute: {name} answers another machine."),
            format!("1分ほど待ってから試してください。{name}は別のマシンに応答中です。"),
        ),
        AskError::Untrusted => tr(
            format!("Check {name}: what answered is not it for certain, and got nothing."),
            format!(
                "{name}を確認してください。応答した相手が本物か確認できず、何も送信していません。"
            ),
        ),
    }
}

/// Asks `found` to let this computer in; `own` can let it in here too.
async fn ask_in(
    device: &Arc<Device>,
    found: Found,
    own: Option<Arc<Client>>,
    accepted: oneshot::Receiver<Accept>,
    steps: &Steps,
) -> Result<(New, bool), Step> {
    let failed = |e: AskError| Step::Failed(asking(&e, &found.name));
    let kind = mphant_protocol::DeviceKind::Computer;
    let mut asked = nearby::ask(device, &found, own_name(), kind, own.is_some())
        .await
        .map_err(failed)?;
    let number = asked.digits().to_owned();
    let digits = |allowed, both, own| Step::Digits {
        number: number.clone(),
        allowed,
        both,
        own,
    };
    let _ = steps.send(digits(false, false, false)).await;
    let wants_both = asked.answered().await.map_err(failed)?;
    let _ = steps.send(digits(true, wants_both, asked.is_own())).await;
    // It is gone when the user gives up, and this task with it.
    let how = accepted.await.map_err(|_| failed(AskError::TimedOut))?;
    if how == Accept::Own {
        let enrolled = asked.accept_own().await.map_err(failed)?;
        return Ok((new(enrolled), false));
    }
    let both = how == Accept::BothWays;
    let let_in = asked.accept(own.as_deref(), both).await.map_err(failed)?;
    let both = matches!(let_in.back, Some(Ok(())));
    Ok((new(let_in.enrolled), both))
}
