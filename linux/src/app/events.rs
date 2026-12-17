//! What the hubs report, applied to the state, and the notifications it
//! brings.

use std::rc::Rc;

use mphant_client::Status;
use mphant_protocol::Approval;

use super::{App, EVERYTHING, PANE};
use crate::hub::{self, Envelope, Event};
use crate::model::{BotRef, ConnState, SessionRef};
use crate::notify::{self, Target};
use crate::{browser, store};

impl App {
    pub(super) fn handle(self: &Rc<Self>, (id, generation, event): Envelope) {
        let mut state = self.state.borrow_mut();
        let Some(machine) = state.machine_mut(&id) else {
            return;
        };
        if machine.generation != generation
            || machine.client.is_none() && !matches!(event, Event::Status(_))
        {
            return;
        }
        let mut redraw = EVERYTHING;
        match event {
            Event::Status(Status::Connecting) => machine.state = ConnState::Connecting,
            Event::Status(Status::Connected) => {
                machine.state = ConnState::Connected;
                // What was said while the connection was down is only in
                // the history.
                let followed: Vec<String> = machine
                    .chats
                    .iter()
                    .filter(|(_, c)| c.followed)
                    .map(|(b, _)| b.clone())
                    .collect();
                // The hub forgets what a connection followed when it ends.
                let sessions: Vec<String> = machine
                    .session_chats
                    .iter()
                    .filter(|(_, c)| c.followed)
                    .map(|(s, _)| s.clone())
                    .collect();
                drop(state);
                for bot in followed {
                    self.load_history(&id, &bot);
                }
                for session in sessions {
                    self.follow_session(&id, &session);
                }
                self.changed();
                return;
            }
            Event::Status(Status::Retrying(e)) => {
                machine.state = ConnState::Retrying(hub::message(&e))
            }
            Event::Status(Status::Stopped(e)) => {
                let stopped = match e {
                    mphant_client::Error::Untrusted(why) => ConnState::Untrusted(why),
                    _ => ConnState::Rejected,
                };
                let change = machine.stop(stopped);
                let watched = state
                    .browser
                    .as_ref()
                    .filter(|w| w.bot.machine == id)
                    .map(|w| w.bot.bot.clone());
                drop(state);
                if let Some(bot) = watched {
                    browser::closed(self, &id, &bot);
                }
                for session in change.ended {
                    notify::withdraw(&self.app, &notify::blocked_id(&id, &session));
                }
                self.changed();
                return;
            }
            Event::Machine(snapshot) => {
                let change = machine.apply_machine(snapshot);
                let name = machine.name();
                drop(state);
                self.announce_blocked(&id, &name, change);
                self.changed();
                return;
            }
            Event::Bots(bots) => {
                machine.apply_bots(bots);
                let lost = state.call.as_ref().is_some_and(|c| {
                    c.machine == id
                        && state
                            .machine(&id)
                            .is_some_and(|m| m.bot(&c.bot.bot).is_none())
                });
                drop(state);
                // A call cannot go on without its bot.
                if lost {
                    self.end_call();
                }
                self.changed();
                browser::bots_changed(self, &id);
                return;
            }
            Event::Approvals(approvals) => {
                let (added, removed) = machine.apply_approvals(approvals);
                drop(state);
                self.announce_approvals(&id, added, removed);
                self.changed();
                return;
            }
            Event::Notice(notice) => {
                let subtitle = match &notice.bot {
                    Some(bot) => machine
                        .bot(bot)
                        .map(|b| b.title.clone())
                        .unwrap_or_else(|| bot.clone()),
                    None => machine.name(),
                };
                let target = Target::Notice(id.clone(), notice.id, notice.bot.clone());
                drop(state);
                // Shown in front, in the chat of the bot that sent it: seen.
                if notice.bot.is_some() && self.is_in_front(&target) {
                    self.seen_notice(&id, notice.id);
                    return;
                }
                notify::post(
                    self,
                    &notify::notice_id(&id, notice.id),
                    &notice.title,
                    &subtitle,
                    &notice.body,
                    Some(target),
                    false,
                );
                return;
            }
            Event::Chat(bot, message) => {
                machine.chat(&bot).apply(message);
                redraw = PANE;
            }
            Event::Answered(bot) => {
                drop(state);
                self.announce_reply(&id, &bot);
                return;
            }
            Event::Cleared(bot) => {
                machine.chat(&bot).clear();
                redraw = PANE;
            }
            Event::SessionChat(session, message) => {
                if let Some(chat) = machine.session_chats.get_mut(&session) {
                    chat.apply(message);
                }
                redraw = PANE;
            }
            Event::SessionCleared(session) => {
                if let Some(chat) = machine.session_chats.get_mut(&session) {
                    chat.clear();
                }
                redraw = PANE;
            }
            Event::ChatSeen(bot, seq) => {
                let seen = machine
                    .notified_replies
                    .get(&bot)
                    .is_some_and(|notified| *notified <= seq);
                if seen {
                    machine.notified_replies.remove(&bot);
                    drop(state);
                    notify::withdraw(&self.app, &notify::reply_id(&id, &bot));
                }
                return;
            }
            Event::NoticesSeen(notices) => {
                drop(state);
                for notice in notices {
                    notify::withdraw(&self.app, &notify::notice_id(&id, notice));
                }
                return;
            }
            // The hub moved to another relay: its link is kept with it, so
            // the next start goes there too.
            Event::RelayChanged(link) => {
                machine.hub_relay = link.relay.clone();
                machine.link = Some(link.clone());
                let name = machine.name();
                drop(state);
                self.rt
                    .spawn(store::store_link(id.clone(), name, link.to_string()));
                self.changed();
                return;
            }
            Event::CallEnded(reason) => {
                let ours = state.call.as_ref().is_some_and(|c| c.machine == id);
                drop(state);
                if ours {
                    crate::call::finish_from_hub(self, reason);
                }
                return;
            }
            Event::BrowserFrame(frame, texture) => {
                drop(state);
                browser::frame(self, &id, frame, texture);
                return;
            }
            Event::BrowserClosed(bot) => {
                drop(state);
                browser::closed(self, &id, &bot);
                return;
            }
        }
        drop(state);
        self.mark(redraw);
    }

    fn announce_blocked(
        self: &Rc<Self>,
        machine: &str,
        machine_name: &str,
        change: crate::model::BlockedChange,
    ) {
        for session in change.ended {
            notify::withdraw(&self.app, &notify::blocked_id(machine, &session));
        }
        for session in change.began {
            let target = Target::Session(SessionRef {
                machine: machine.to_owned(),
                session: session.id.clone(),
            });
            notify::post(
                self,
                &notify::blocked_id(machine, &session.id),
                &format!("{} is waiting for you", session.agent),
                &format!("{machine_name} · {}", session.workspace),
                &crate::model::session_title(&session),
                Some(target),
                false,
            );
        }
    }

    fn announce_approvals(self: &Rc<Self>, machine: &str, added: Vec<Approval>, removed: Vec<u64>) {
        for approval in removed {
            notify::withdraw(&self.app, &notify::approval_id(machine, approval));
        }
        let state = self.state.borrow();
        let Some(m) = state.machine(machine) else {
            return;
        };
        let posts: Vec<_> = added
            .iter()
            .map(|a| {
                (
                    a.id,
                    format!("{} asks: {}", state.asker(m, a), a.title),
                    m.name(),
                    a.detail.clone(),
                    m.control,
                )
            })
            .collect();
        drop(state);
        for (id, title, subtitle, body, control) in posts {
            let target = Target::Approval(machine.to_owned(), id);
            // A read-only device can look but not answer.
            notify::post(
                self,
                &notify::approval_id(machine, id),
                &title,
                &subtitle,
                &body,
                Some(target),
                control,
            );
        }
    }

    fn announce_reply(self: &Rc<Self>, machine: &str, bot: &str) {
        let bot_ref = BotRef {
            machine: machine.to_owned(),
            bot: bot.to_owned(),
        };
        // On a call with the bot the user hears what comes of it.
        if self
            .state
            .borrow()
            .call
            .as_ref()
            .is_some_and(|c| c.bot == bot_ref)
        {
            return;
        }
        if self.is_in_front(&Target::Bot(bot_ref.clone())) {
            return;
        }
        let mut state = self.state.borrow_mut();
        let Some(m) = state.machine_mut(machine) else {
            return;
        };
        let Some((reply, seq)) = m.chat(bot).last_reply().map(|r| (r.text.clone(), r.seq)) else {
            return;
        };
        m.notified_replies.insert(bot.to_owned(), seq);
        let title = m
            .bot(bot)
            .map(|b| b.title.clone())
            .unwrap_or_else(|| bot.to_owned());
        let subtitle = m.name();
        drop(state);
        let body = crate::markdown::plain(&reply, 240);
        notify::post(
            self,
            &notify::reply_id(machine, bot),
            &title,
            &subtitle,
            &body,
            Some(Target::Bot(bot_ref)),
            false,
        );
    }
}
