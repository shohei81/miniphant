//! A voice call with a bot: the audio both ways, and the bar that takes the
//! composer's place while it lasts.

use std::rc::Rc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::glib;
use mphant_protocol::{Command, Role};

use crate::app::App;
use crate::audio::{Player, Recorder};
use crate::model::{BotRef, MachineId};
use crate::widgets::{self, Pill};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Phase {
    Connecting,
    Live,
    /// Why the call ended, when the user did not end it.
    Ended(String),
}

pub struct Call {
    pub machine: MachineId,
    pub bot: BotRef,
    pub phase: Phase,
    pub muted: bool,
    pub started: Option<Instant>,
    /// The last message before the call, to tell what was said on it.
    pub since: u64,
    /// The newest levels of what the microphone hears, newest last.
    pub levels: [f32; 6],
    /// Whether the hub has the call, so that ending it must tell the hub.
    placed: bool,
    recorder: Option<Recorder>,
    meter: Option<glib::SourceId>,
}

impl Call {
    pub fn new(bot: &BotRef) -> Self {
        Self {
            machine: bot.machine.clone(),
            bot: bot.clone(),
            phase: Phase::Connecting,
            muted: false,
            started: None,
            since: 0,
            levels: [0.0; 6],
            placed: false,
            recorder: None,
            meter: None,
        }
    }

    pub fn is_up(&self) -> bool {
        !matches!(self.phase, Phase::Ended(_))
    }
}

/// Places the call once the hub is known to have a voice model.
pub fn start(app: &Rc<App>, bot: &BotRef) {
    let mut state = app.state.borrow_mut();
    let Some(machine) = state.machine_mut(&bot.machine) else {
        return;
    };
    let since = machine.chat(&bot.bot).messages.last().map_or(0, |m| m.seq);
    // The bot may speak first, so its voice has somewhere to go before the
    // hub is asked.
    let player = Player::start();
    let started = match player {
        Ok(player) => {
            *machine.player.lock().unwrap() = Some(player);
            Ok(())
        }
        Err(why) => Err(why),
    };
    if let Some(call) = state.call.as_mut() {
        call.since = since;
    }
    drop(state);
    if let Err(why) = started {
        finish(app, Some(why));
        return;
    }
    let wanted = bot.clone();
    app.call(
        &bot.machine,
        Command::StartCall {
            bot: bot.bot.clone(),
        },
        move |app, answer| {
            let mut state = app.state.borrow_mut();
            let ours = state
                .call
                .as_ref()
                .is_some_and(|c| c.bot == wanted && c.phase == Phase::Connecting);
            if let Err(why) = answer {
                drop(state);
                if ours {
                    finish(app, Some(why));
                }
                return;
            }
            if !ours {
                // Ended while the hub answered: it has the call now, and is told.
                drop(state);
                app.report(&wanted.machine, Command::EndCall);
                return;
            }
            let client = state
                .machine(&wanted.machine)
                .and_then(|m| m.client.clone());
            let Some(client) = client else { return };
            let recorder = Recorder::start(move |audio| client.send_audio(audio));
            let call = state.call.as_mut().expect("checked above");
            call.placed = true;
            match recorder {
                Ok(recorder) => {
                    call.recorder = Some(recorder);
                    call.phase = Phase::Live;
                    call.started = Some(Instant::now());
                    let weak = Rc::downgrade(app);
                    call.meter = Some(glib::timeout_add_local(
                        Duration::from_millis(80),
                        move || {
                            let Some(app) = weak.upgrade() else {
                                return glib::ControlFlow::Break;
                            };
                            let mut state = app.state.borrow_mut();
                            let Some(call) = state.call.as_mut() else {
                                return glib::ControlFlow::Break;
                            };
                            let level = call.recorder.as_ref().map_or(0.0, Recorder::level);
                            call.levels.rotate_left(1);
                            call.levels[5] = level;
                            drop(state);
                            app.pane_changed();
                            glib::ControlFlow::Continue
                        },
                    ));
                    drop(state);
                }
                Err(why) => {
                    drop(state);
                    finish(app, Some(why));
                }
            }
            app.changed();
        },
    );
}

/// The user ends the call.
pub fn end(app: &Rc<App>) {
    let call = app.state.borrow_mut().call.take();
    if let Some(call) = call {
        hang_up(app, call);
        app.changed();
    }
}

fn hang_up(app: &Rc<App>, mut call: Call) {
    call.recorder = None;
    if let Some(meter) = call.meter.take() {
        meter.remove();
    }
    if let Some(machine) = app.state.borrow().machine(&call.machine) {
        machine.player.lock().unwrap().take();
    }
    // Nothing to tell the user if this fails: the hub ends a call with its
    // connection anyway.
    if call.placed {
        app.call(&call.machine, Command::EndCall, |_, _| {});
    }
}

/// The call cannot go on, for `reason`; the bar says so until closed.
pub fn finish(app: &Rc<App>, reason: Option<String>) {
    let mut state = app.state.borrow_mut();
    let Some(call) = state.call.as_mut() else {
        return;
    };
    if !call.is_up() {
        return;
    }
    let ended = Call {
        machine: call.machine.clone(),
        bot: call.bot.clone(),
        phase: Phase::Ended(reason.unwrap_or_else(|| "The call ended.".to_owned())),
        muted: false,
        started: None,
        since: call.since,
        levels: [0.0; 6],
        placed: false,
        recorder: None,
        meter: None,
    };
    let running = std::mem::replace(call, ended);
    drop(state);
    hang_up(app, running);
    app.changed();
}

/// The hub ended the call, and has let go of it already.
pub fn finish_from_hub(app: &Rc<App>, reason: Option<String>) {
    if let Some(call) = app.state.borrow_mut().call.as_mut() {
        call.placed = false;
    }
    let reason = match reason {
        None => "The call ended.".to_owned(),
        Some(reason) if reason.ends_with('.') => reason,
        Some(reason) => format!("The call ended: {reason}."),
    };
    finish(app, Some(reason));
}

pub fn toggle_mute(app: &Rc<App>) {
    let mut state = app.state.borrow_mut();
    if let Some(call) = state.call.as_mut() {
        call.muted = !call.muted;
        if let Some(recorder) = &call.recorder {
            recorder
                .muted
                .store(call.muted, std::sync::atomic::Ordering::Relaxed);
        }
    }
    drop(state);
    app.pane_changed();
}

/// A voice call, where the composer is and in its shape: how loud it is,
/// what it is doing, how long it has lasted, and the two things to do.
pub struct CallBar {
    pub root: gtk::Box,
    bars: Vec<gtk::Box>,
    word: gtk::Label,
    elapsed: gtk::Label,
    mute: gtk::Button,
}

impl CallBar {
    pub fn new(app: &Rc<App>, title: &str) -> Self {
        let root = widgets::hbox(8);
        root.add_css_class("composer");
        root.update_property(&[gtk::accessible::Property::Label(&format!(
            "Call with {title}"
        ))]);
        let meter = widgets::hbox(2);
        meter.set_valign(gtk::Align::Center);
        let bars: Vec<gtk::Box> = (0..6)
            .map(|_| {
                let bar = widgets::hbox(0);
                bar.add_css_class("level");
                bar.set_valign(gtk::Align::Center);
                meter.append(&bar);
                bar
            })
            .collect();
        root.append(&meter);
        let word = widgets::label("Connecting", &["chat"]);
        word.set_width_chars(9);
        root.append(&word);
        let elapsed = widgets::label("", &["chat", "detail"]);
        elapsed.set_hexpand(true);
        root.append(&elapsed);
        let mute = widgets::pill("Mute", Pill::Normal);
        mute.set_tooltip_text(Some("Stop the bot from hearing you"));
        let weak = Rc::downgrade(app);
        mute.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                toggle_mute(&app);
            }
        });
        root.append(&mute);
        let end_button = widgets::pill("End", Pill::Danger);
        end_button.set_tooltip_text(Some("End the call"));
        let weak = Rc::downgrade(app);
        end_button.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.end_call();
            }
        });
        root.append(&end_button);
        Self {
            root,
            bars,
            word,
            elapsed,
            mute,
        }
    }

    pub fn update(&self, app: &Rc<App>, call: &Call) {
        let state = app.state.borrow();
        let machine = state.machine(&call.machine);
        let speaking = machine.is_some_and(|m| {
            m.player
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(Player::playing)
        });
        let working = machine.is_some_and(|m| {
            m.bot(&call.bot.bot).is_some_and(|b| b.busy)
                || m.chats.get(&call.bot.bot).is_some_and(|c| {
                    c.messages
                        .iter()
                        .any(|x| x.seq > call.since && x.role == Role::Action && !x.done)
                })
        });
        let word = match &call.phase {
            Phase::Connecting => "Connecting",
            Phase::Ended(_) => "Ended",
            Phase::Live if speaking => "Speaking",
            Phase::Live if working => "Working",
            Phase::Live if call.muted => "Muted",
            Phase::Live => "Listening",
        };
        self.word.set_text(word);
        self.elapsed
            .set_text(&call.started.map_or(String::new(), |s| {
                let seconds = s.elapsed().as_secs();
                format!("{}:{:02}", seconds / 60, seconds % 60)
            }));
        self.mute
            .set_label(if call.muted { "Unmute" } else { "Mute" });
        self.mute.set_tooltip_text(Some(if call.muted {
            "Let the bot hear you again"
        } else {
            "Stop the bot from hearing you"
        }));
        for (bar, level) in self.bars.iter().zip(call.levels) {
            bar.set_size_request(3, 4 + (level * 14.0) as i32);
        }
    }
}
