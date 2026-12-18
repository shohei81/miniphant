//! Commands to the hubs, and the voice call.

use std::rc::Rc;

use gtk::glib;
use mphant_protocol::{Command, ServerMessage};

use super::App;
use crate::call::Call;
use crate::model::BotRef;
use crate::{hub, sheets};

impl App {
    /// Sends a command to a machine's hub; `done` gets the answer, or the
    /// refusal or failure in words for the user.
    pub fn call(
        self: &Rc<Self>,
        machine: &str,
        command: Command,
        done: impl FnOnce(&Rc<App>, Result<ServerMessage, String>) + 'static,
    ) {
        let client = self
            .state
            .borrow()
            .machine(machine)
            .and_then(|m| m.client.clone());
        let Some(client) = client else {
            done(
                self,
                Err("This device is not paired with the machine.".to_owned()),
            );
            return;
        };
        let task = self.rt.spawn(async move { client.call(command).await });
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let answer = match task.await {
                Ok(Ok(ServerMessage::Failed { message, .. })) => Err(hub::sentence(&message)),
                Ok(Ok(answer)) => Ok(answer),
                Ok(Err(e)) => Err(hub::message(&e)),
                Err(e) => Err(e.to_string()),
            };
            if let Some(app) = weak.upgrade() {
                done(&app, answer);
            }
        });
    }

    /// A command whose failure has no form to be shown in: it is shown in
    /// a dialog of its own.
    pub fn report(self: &Rc<Self>, machine: &str, command: Command) {
        self.call(machine, command, |app, answer| {
            if let Err(why) = answer {
                sheets::failure(app, &why);
            }
        });
    }

    /// Fetches the end of a bot's conversation, now and after every
    /// reconnect from here on; live messages are applied on top.
    pub fn load_history(self: &Rc<Self>, machine: &str, bot: &str) {
        let mut state = self.state.borrow_mut();
        let Some(m) = state.machine_mut(machine) else {
            return;
        };
        let chat = m.chat(bot);
        chat.followed = true;
        if !m.connected() {
            return;
        }
        m.chat(bot).begin_loading();
        drop(state);
        let (id, name) = (machine.to_owned(), bot.to_owned());
        self.call(
            machine,
            Command::History {
                bot: bot.to_owned(),
                limit: 200,
            },
            move |app, answer| {
                if let Some(m) = app.state.borrow_mut().machine_mut(&id) {
                    match answer {
                        Ok(ServerMessage::History { messages, .. }) => {
                            m.chat(&name).finish_loading(messages)
                        }
                        Ok(_) => m.chat(&name).finish_loading(Vec::new()),
                        Err(why) => m.chat(&name).fail_loading(why),
                    }
                }
                app.pane_changed();
            },
        );
    }

    /// Reads a session's conversation and follows it on this connection,
    /// now and after every reconnect, until [`leave_session`](Self::leave_session).
    pub fn follow_session(self: &Rc<Self>, machine: &str, session: &str) {
        let mut state = self.state.borrow_mut();
        let Some(m) = state.machine_mut(machine) else {
            return;
        };
        let connected = m.connected();
        let chat = m.session_chats.entry(session.to_owned()).or_default();
        chat.followed = true;
        if !connected {
            return;
        }
        chat.begin_loading();
        drop(state);
        let (id, name) = (machine.to_owned(), session.to_owned());
        self.call(
            machine,
            Command::SessionChat {
                session: session.to_owned(),
                limit: 200,
            },
            move |app, answer| {
                if let Some(chat) = app
                    .state
                    .borrow_mut()
                    .machine_mut(&id)
                    .and_then(|m| m.session_chats.get_mut(&name))
                {
                    match answer {
                        Ok(ServerMessage::SessionHistory { messages, .. }) => {
                            chat.finish_loading(messages)
                        }
                        Ok(_) => chat.finish_loading(Vec::new()),
                        Err(why) => chat.fail_loading(why),
                    }
                }
                app.pane_changed();
            },
        );
    }

    /// Stops following a session's conversation and forgets it.
    pub fn leave_session(self: &Rc<Self>, machine: &str, session: &str) {
        let connected = {
            let mut state = self.state.borrow_mut();
            let Some(m) = state.machine_mut(machine) else {
                return;
            };
            if m.session_chats.remove(session).is_none() {
                return;
            }
            m.connected()
        };
        if connected {
            let command = Command::LeaveSessionChat {
                session: session.to_owned(),
            };
            // Following also ends with the connection; nothing to tell.
            self.call(machine, command, |_, _| {});
        }
    }

    /// Tells the hub that the conversation with `bot` is on screen down to
    /// `seq`, so other devices take their notifications of it away (#33).
    pub fn seen(self: &Rc<Self>, bot: &BotRef, seq: u64) {
        let command = Command::Seen {
            bot: bot.bot.clone(),
            seq,
        };
        // A hub too old to know it has nothing to tell other devices.
        self.call(&bot.machine, command, |_, _| {});
    }

    /// Tells the hub that a notice was seen here.
    pub fn seen_notice(self: &Rc<Self>, machine: &str, notice: u64) {
        if notice != 0 {
            self.call(machine, Command::SeenNotice { notice }, |_, _| {});
        }
    }

    pub fn decide(self: &Rc<Self>, machine: &str, approval: u64, allow: bool) {
        let key = (machine.to_owned(), approval);
        if !self.state.borrow_mut().deciding.insert(key.clone()) {
            return;
        }
        self.changed();
        self.call(
            machine,
            Command::Decide { approval, allow },
            move |app, answer| {
                app.state.borrow_mut().deciding.remove(&key);
                if let Err(why) = answer {
                    sheets::failure(app, &why);
                }
                app.changed();
            },
        );
    }

    pub fn stop_bot(self: &Rc<Self>, bot: &BotRef) {
        self.report(
            &bot.machine,
            Command::Stop {
                bot: bot.bot.clone(),
            },
        );
    }

    pub fn new_chat(self: &Rc<Self>, bot: &BotRef) {
        self.report(
            &bot.machine,
            Command::NewChat {
                bot: bot.bot.clone(),
            },
        );
    }

    pub fn remove_bot(self: &Rc<Self>, bot: &BotRef) {
        let removed = bot.clone();
        self.call(
            &bot.machine,
            Command::RemoveBot {
                bot: bot.bot.clone(),
            },
            move |app, answer| match answer {
                Ok(_) => {
                    let mut state = app.state.borrow_mut();
                    if let Some(machine) = state.machine_mut(&removed.machine) {
                        machine.bot_removed(&removed.bot);
                    }
                    if state.bot.as_ref() == Some(&removed) {
                        state.bot = None;
                    }
                    drop(state);
                    app.save();
                    app.changed();
                }
                Err(why) => sheets::failure(app, &why),
            },
        );
    }

    // MARK: - Calls

    pub fn start_call(self: &Rc<Self>, bot: BotRef) {
        {
            let state = self.state.borrow();
            let Some(machine) = state.machine(&bot.machine) else {
                return;
            };
            if !machine.connected() || !machine.control {
                return;
            }
        }
        self.end_call();
        self.state.borrow_mut().call = Some(Call::new(&bot));
        self.changed();
        let wanted = bot.clone();
        self.call(&bot.machine, Command::Voice, move |app, answer| {
            // Unless the user has moved on while the hub answered.
            let current = app
                .state
                .borrow()
                .call
                .as_ref()
                .is_some_and(|c| c.bot == wanted);
            if !current {
                return;
            }
            match answer {
                Ok(ServerMessage::Voice { voice: Some(_), .. }) => crate::call::start(app, &wanted),
                Ok(_) => {
                    app.end_call();
                    app.show_voice_settings(&wanted.machine, true);
                }
                Err(why) => crate::call::finish(app, Some(why)),
            }
        });
    }

    pub fn end_call(self: &Rc<Self>) {
        crate::call::end(self);
    }
}
