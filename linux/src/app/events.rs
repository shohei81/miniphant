//! What the hubs report, applied to the state, and the notifications it
//! brings.

use std::rc::Rc;
use std::time::Duration;

use gtk::glib;
use gtk::prelude::*;
use mphant_client::hosts::HostError;
use mphant_client::{Error, Notice, Status};
use mphant_desk::{SessionRef, Unsent};
use mphant_protocol::Session;

use super::{App, SettingsPage};
use crate::conversation::ChatLog;
use crate::hub::{self, Envelope, Event};
use crate::l10n::{japanese, tr};
use crate::model::{self, Changes, ConnState};
use crate::notify::{self, Target};
use crate::sound;
use crate::widgets;

/// A conversation that is sent again is all there once nothing more of it has
/// come for this long.
const SETTLED: Duration = Duration::from_millis(60);

impl App {
    pub(super) fn handle(self: &Rc<Self>, (id, generation, event): Envelope) {
        let mut state = self.state.borrow_mut();
        let called = match &event {
            Event::Machine(snapshot) => Some(state.listed_as(&id, &snapshot.name)),
            _ => None,
        };
        let Some(machine) = state.machine_mut(&id) else {
            return;
        };
        if machine.generation != generation || machine.client.is_none() {
            return;
        }
        match event {
            Event::Status(Status::Connecting) => {
                // A lost connection that is tried again says why it was lost
                // until it is back.
                if matches!(machine.state, ConnState::Connected | ConnState::NoLogin(_)) {
                    machine.state = ConnState::Connecting;
                }
                drop(state);
                self.machines_changed();
            }
            Event::Status(Status::Connected) => {
                machine.reached();
                let control = machine.control;
                drop(state);
                if control {
                    self.load_devices(&id);
                }
                self.machines_changed();
                self.load_start_options();
                self.load_usage();
            }
            Event::Status(Status::Retrying(e)) => {
                let was_there = machine.connected();
                if was_there {
                    machine.answered = Some(model::now());
                }
                machine.state = match e {
                    Error::Outdated => ConnState::Outdated(hub::message(&e)),
                    Error::Host(HostError::NeedsPerson { .. }) => ConnState::SignIn,
                    _ => ConnState::Retrying,
                };
                drop(state);
                if was_there {
                    self.save();
                }
                self.machines_changed();
            }
            Event::Status(Status::Stopped(e)) => {
                let gone = machine.stop(match e {
                    // Or its host shows another key.
                    Error::Untrusted(_) | Error::Host(_) => ConnState::Untrusted(hub::message(&e)),
                    _ => ConnState::Rejected,
                });
                drop(state);
                self.withdraw(&id, gone.iter().map(|s| s.id.as_str()));
                self.desk.borrow_mut().parted(&id);
                self.machines_changed();
            }
            Event::Machine(snapshot) => {
                let changes = machine.apply(snapshot);
                let is_renamed = machine.hub_name != called;
                machine.hub_name = called;
                let name = machine.name();
                let is_here = machine.is_local();
                // An agent went to work, say.
                let shows_awake = is_here && state.settings == Some(SettingsPage::Devices);
                drop(state);
                if shows_awake {
                    self.load_awake(None);
                }
                if is_renamed {
                    self.save();
                }
                self.machines_changed();
                self.announce(&id, &name, changes);
                self.terminals_ended(&id);
            }
            Event::Notice(notice) => {
                let name = machine.name();
                drop(state);
                self.announce_notice(&id, &name, notice);
            }
            Event::Chat(session, mut message) => {
                let of = machine.session_ref(&session);
                self.number(&of, &mut message);
                let log = machine.chats.get_mut(&session);
                let is_shown = log.is_some_and(|log| log.apply(message));
                drop(state);
                if is_shown {
                    self.chat_changed(&of);
                }
            }
            Event::ChatCleared(session) => {
                let of = machine.session_ref(&session);
                let begins = machine.chats.get_mut(&session).is_some_and(ChatLog::clear);
                drop(state);
                if begins {
                    self.settle_soon(of);
                }
            }
            Event::Prompts(session, prompts) => {
                let of = machine.session_ref(&session);
                drop(state);
                let prompts: Vec<_> = prompts.iter().map(|one| (one.key, one.sent)).collect();
                let response = self.desk.borrow_mut().set_prompts(&of, &prompts);
                self.respond(response);
            }
            Event::Returned(session, prompts, why) => {
                let of = machine.session_ref(&session);
                drop(state);
                let keys: Vec<_> = prompts.iter().map(|one| one.key).collect();
                let why = match why {
                    mphant_client::Unsent::Refused { reason } => Unsent::Refused {
                        reason: hub::refused(&reason),
                    },
                    mphant_client::Unsent::Late => Unsent::Late,
                    mphant_client::Unsent::Unknown => Unsent::Unknown,
                };
                let response = self.desk.borrow_mut().returned(&of, &keys, Some(why));
                self.respond(response);
            }
            Event::NoticesSeen(notices) => {
                drop(state);
                for notice in notices {
                    notify::withdraw(&self.app, &notify::notice_id(&id, notice));
                }
            }
            Event::Route(route) => {
                machine.route = Some(route);
                drop(state);
                self.machines_changed();
            }
            // The client goes the new way by itself; the next start does with
            // what is kept.
            Event::Login(login) => {
                let text = login.to_string();
                machine.login = Some(login);
                drop(state);
                if let Err(why) = self.logins.store(&id, &text) {
                    self.say(&why, true);
                }
            }
            Event::DeviceAdded(device) => {
                drop(state);
                self.device_added(&id, &device);
            }
            Event::Introduced(machines) => {
                drop(state);
                self.introduced(machines);
            }
            // Both users have said yes to it.
            Event::LetBack(back) => {
                drop(state);
                self.introduced(vec![back]);
            }
            Event::Asked(request) => {
                drop(state);
                self.wants_in(&id, request);
            }
            Event::Visible(peer) => {
                drop(state);
                self.own_peer.replace(peer);
                self.show_found();
            }
        }
    }

    /// Shows a conversation that is sent again once it is all there.
    fn settle_soon(self: &Rc<Self>, session: SessionRef) {
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(SETTLED, move || {
            let Some(app) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let is_there = app
                .state
                .borrow_mut()
                .machine_mut(&session.machine)
                .and_then(|machine| machine.chats.get_mut(&session.session))
                .is_none_or(ChatLog::settle);
            if !is_there {
                return glib::ControlFlow::Continue;
            }
            app.chat_changed(&session);
            glib::ControlFlow::Break
        });
    }

    /// Tells the desk what the machines are now.
    pub(super) fn machines_changed(self: &Rc<Self>) {
        let machines: Vec<mphant_desk::Machine> = self
            .state
            .borrow()
            .machines
            .iter()
            .filter(|machine| machine.shown)
            .map(crate::model::Machine::for_desk)
            .collect();
        self.handed
            .borrow_mut()
            .retain(|session, _| model::remembers(&machines, session));
        self.thumbnails
            .borrow_mut()
            .retain(|(session, _), _| model::remembers(&machines, session));
        let response = self.desk.borrow_mut().set_machines(machines);
        self.respond(response);
        self.changed();
    }

    pub(super) fn withdraw<'a>(&self, machine: &str, sessions: impl Iterator<Item = &'a str>) {
        for session in sessions {
            let session = SessionRef {
                machine: machine.to_owned(),
                session: session.to_owned(),
            };
            notify::withdraw(&self.app, &notify::session_id(&session));
        }
    }

    fn announce(self: &Rc<Self>, machine: &str, machine_name: &str, changes: Changes) {
        self.withdraw(machine, changes.settled.iter().map(String::as_str));
        let options = self.desk.borrow().options().clone();
        let (several, tells) = {
            let state = self.state.borrow();
            (state.has_several(), state.tells.clone())
        };
        let post = |session: &Session, title: String, told: bool, sound: &Option<String>| {
            let at = SessionRef {
                machine: machine.to_owned(),
                session: session.id.clone(),
            };
            // Who looks elsewhere hears the notification.
            if self.window.is_active() {
                widgets::announce(&self.window, &title);
            }
            // What is on screen in the focused window needs no word of it.
            if self.is_in_front(&at) {
                return;
            }
            let detail = crate::model::session_detail(session, several.then_some(machine_name));
            let id = notify::session_id(&at);
            if tells.on && told {
                notify::post(&self.app, &id, &title, &detail, &Target::Session(at));
            }
            if let Some(sound) = sound {
                sound::play(sound);
            }
        };
        for session in &changes.waiting {
            let name = &session.name;
            let title = tr(
                format!("{name} is waiting for you"),
                format!("{name}があなたを待っています"),
            );
            post(session, title, tells.waiting, &options.sound_waiting);
        }
        for session in &changes.finished {
            let name = &session.name;
            let title = tr(format!("{name} is done"), format!("{name}が完了しました"));
            post(session, title, tells.finished, &options.sound_done);
        }
    }

    fn announce_notice(self: &Rc<Self>, machine: &str, machine_name: &str, mut notice: Notice) {
        let target = Target::Notice(machine.to_owned(), notice.id, notice.session.clone());
        // One about several sessions has been seen once the hub says so.
        let stays = notice.returned.is_some();
        if let Some(returned) = &notice.returned {
            (notice.title, notice.body) = returned.sentences(japanese());
        }
        // Shown in front, in the window of the session it is about: seen.
        if !stays && target.session().is_some_and(|at| self.is_in_front(&at)) {
            self.say(&format!("{}: {}", notice.title, notice.body), false);
            self.seen_notice(machine, notice.id);
            return;
        }
        let (several, tells) = {
            let state = self.state.borrow();
            (state.has_several(), state.tells.on && state.tells.notices)
        };
        if !tells {
            return;
        }
        let body = if several {
            format!("{machine_name}\n{}", notice.body)
        } else {
            notice.body
        };
        let id = notify::notice_id(machine, notice.id);
        notify::post(&self.app, &id, &notice.title, &body, &target);
    }
}
