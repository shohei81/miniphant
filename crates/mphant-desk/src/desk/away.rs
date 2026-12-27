//! What the user wants of a machine that is away. It is reached for, and what
//! he wanted is done as soon as it is there, unless he drops it.

use std::time::Duration;

use super::end::End;
use super::{Content, Desk};
use crate::clock::Instant;
use crate::command;
use crate::key::{Code, capped, symbols};
use crate::{Effect, Message, Mode, SessionRef, View, WindowId};

/// How long after a start failed its machine may turn out to be away.
const LOST: Duration = Duration::from_secs(10);

#[derive(Debug)]
pub(super) struct Wanted {
    machine: String,
    does: Does,
    /// [`Effect::Reconnect`] went out.
    asked: bool,
}

#[derive(Debug, PartialEq)]
enum Does {
    /// To be connected: what else there was cannot wait.
    Nothing,
    /// A command, in the window it was given in.
    Command {
        name: &'static str,
        count: Option<u32>,
        window: WindowId,
        in_sidebar: bool,
    },
    /// The same of a line, without its `:`.
    Line {
        line: String,
        window: WindowId,
        in_sidebar: bool,
    },
    End {
        sessions: Vec<SessionRef>,
        force: bool,
        tree: bool,
    },
    /// Opens again what ended, in the window that says so.
    Reopen {
        session: SessionRef,
        window: WindowId,
    },
}

/// Those that do later what they would do now. An answer or a message would
/// meet something else by then.
fn may_wait(command: &str) -> bool {
    let first = command.split('.').next().unwrap_or_default();
    matches!(first, "agent" | "terminal" | "file" | "session" | "machine")
}

impl Desk {
    /// Reaches for a machine, and does then what the user has just asked for.
    pub(super) fn wait_for(&mut self, machine: &str) {
        let window = self.layout.focus();
        let in_sidebar = self.sidebar.focused;
        let running = self.running.filter(|(name, _)| may_wait(name));
        let does = match (self.running_line.clone(), running) {
            (Some(line), _) => Does::Line {
                line,
                window,
                in_sidebar,
            },
            (None, Some((name, count))) => Does::Command {
                name,
                count,
                window,
                in_sidebar,
            },
            (None, None) => Does::Nothing,
        };
        self.add_wanted(machine, does);
        // It is what the line says from now on.
        self.message = None;
    }

    /// Reaches for a machine that is not ready, or says what it needs.
    pub(super) fn reach(&mut self, machine: &str) {
        let is_away = self
            .machine(machine)
            .is_some_and(|machine| !machine.connected && machine.needs.is_none());
        if is_away {
            self.add_wanted(machine, Does::Nothing);
        } else {
            self.want(machine);
        }
    }

    fn add_wanted(&mut self, machine: &str, does: Does) {
        let is_same = |one: &Wanted| one.machine == machine && one.does == does;
        if !self.wanted.iter().any(is_same) {
            self.wanted.push(Wanted {
                machine: machine.into(),
                does,
                asked: false,
            });
        }
    }

    /// Whether a view is of a machine that is away, which is reached for then.
    pub(super) fn reaches_for(&mut self, view: &View) -> bool {
        let content = Content::Text(view.clone());
        let machine = content.session().and_then(|of| self.machine(&of.machine));
        let Some(machine) = machine.filter(|machine| !machine.connected) else {
            return false;
        };
        if machine.needs.is_none() {
            let id = machine.id.clone();
            self.add_wanted(&id, Does::Nothing);
        }
        true
    }

    /// Ends the sessions once their machines are there. False when they are.
    pub(super) fn ends_later(&mut self, sessions: &[SessionRef], how: End) -> bool {
        let is_away = |id: &str| {
            let machine = self.machine(id);
            machine.is_some_and(|machine| !machine.connected && machine.needs.is_none())
        };
        let away = sessions.iter().find(|session| is_away(&session.machine));
        let Some(machine) = away.map(|session| session.machine.clone()) else {
            return false;
        };
        let does = Does::End {
            sessions: sessions.to_vec(),
            force: how.force,
            tree: how.tree,
        };
        self.add_wanted(&machine, does);
        self.message = None;
        true
    }

    /// An end was to be undone, and the start failed. It is tried again if the
    /// connection was lost.
    pub(super) fn retry_later(&mut self, session: SessionRef, window: WindowId) {
        self.lost = Some((session, window, Instant::now()));
        self.settle_lost();
    }

    pub(super) fn settle_lost(&mut self) {
        self.lost.take_if(|(.., at)| at.elapsed() > LOST);
        let machines = &self.machines;
        let is_away = |id: &str| machines.iter().any(|one| one.id == id && !one.connected);
        if let Some((session, window, _)) = self.lost.take_if(|(of, ..)| is_away(&of.machine)) {
            let machine = session.machine.clone();
            self.add_wanted(&machine, Does::Reopen { session, window });
        }
    }

    pub(super) fn reach_wanted(&mut self, out: &mut Vec<Effect>) {
        for wanted in &mut self.wanted {
            if !std::mem::replace(&mut wanted.asked, true) {
                let machine = wanted.machine.clone();
                out.push(Effect::Reconnect { machine });
            }
        }
    }

    /// Does what waited for a machine that is there now. A command waits on
    /// until the user is where he gave it, and writes nothing.
    pub(super) fn do_wanted(&mut self, out: &mut Vec<Effect>) {
        let mut at = 0;
        while let Some(wanted) = self.wanted.get(at) {
            let is_there = self
                .machine(&wanted.machine)
                .is_none_or(|machine| machine.connected);
            let is_free = match &wanted.does {
                Does::Command {
                    window, in_sidebar, ..
                }
                | Does::Line {
                    window, in_sidebar, ..
                } => {
                    let is_here =
                        *window == self.layout.focus() && *in_sidebar == self.sidebar.focused;
                    let is_calm = self.over.is_none() && self.mode() == Mode::Normal;
                    is_here && is_calm || !self.panes.contains_key(window)
                }
                _ => true,
            };
            if !is_there || !is_free {
                at += 1;
                continue;
            }
            let Wanted { machine, does, .. } = self.wanted.remove(at);
            match does {
                Does::Nothing => {
                    let name = self.machine(&machine).map(|one| one.name.clone());
                    let text = self.tr("Connected to {}", "{}に接続しました");
                    if self.message.is_none() {
                        self.say(&text.replace("{}", &name.unwrap_or_default()), false);
                    }
                }
                Does::Command {
                    name,
                    count,
                    window,
                    ..
                } => {
                    let starts = matches!(name, "agent.new" | "terminal.new");
                    if self.panes.contains_key(&window) && (starts || self.is_near(&machine)) {
                        self.meant = Some(machine);
                        self.execute(name, count, out);
                        self.meant = None;
                    }
                }
                Does::Line { line, window, .. } => {
                    if self.panes.contains_key(&window) && self.is_near(&machine) {
                        self.meant = Some(machine);
                        self.obey_line(&line, out);
                        self.meant = None;
                    }
                }
                Does::End {
                    sessions,
                    force,
                    tree,
                } => {
                    let sessions = sessions.into_iter().filter(|of| self.info(of).is_some());
                    let sessions: Vec<_> = sessions.collect();
                    if !sessions.is_empty() {
                        self.end_all(sessions, End { force, tree }, out);
                    }
                }
                Does::Reopen { session, window } => self.reopen_in(&session, window, out),
            }
        }
    }

    /// What is about the window's session is about none on another machine.
    fn is_near(&self, machine: &str) -> bool {
        self.is_free() || self.near().is_some_and(|near| near.machine == machine)
    }

    /// `<Esc>` drops what waits, and does what else it does.
    pub(super) fn drops_wanted(&mut self) {
        self.wanted.clear();
    }

    /// What waits, for the line at the bottom while nothing else is said.
    pub(super) fn wanted_said(&self) -> Option<Message> {
        let wanted = self.wanted.last()?;
        let machine = self.machine(&wanted.machine)?;
        let line;
        let what = match &wanted.does {
            Does::Nothing => {
                let text = self.tr("Connecting to {}…", "{}に接続しています…");
                return Some(said(&text.replace("{}", &machine.name)));
            }
            Does::Command { name, .. } => {
                command::find(name).map_or("", |spec| spec.title(self.japanese))
            }
            Does::Line { line: typed, .. } => {
                line = format!(":{typed}");
                &line
            }
            Does::End { .. } => self.tr("End session", "セッションを終了"),
            Does::Reopen { .. } => self.tr("Open it again", "開き直す"),
        };
        let text = self.tr(
            "“{}” waits for {machine}. {keys} drops it",
            "{machine}に接続したら「{}」を実行します。{keys} で取り消し",
        );
        Some(said(&self.with_escape(text, &machine.name, what)))
    }

    /// Why a window has nothing to show yet, while its machine is away.
    pub(super) fn waits_here(&self, window: WindowId) -> Option<String> {
        let pane = &self.panes[&window];
        let away = |id: &str| self.machine(id).filter(|machine| !machine.connected);
        let reopens = self.wanted.iter().find_map(|wanted| match &wanted.does {
            Does::Reopen {
                session,
                window: of,
            } if *of == window => Some(session),
            _ => None,
        });
        if let Some(session) = reopens.filter(|_| pane.content == Content::Empty) {
            let machine = away(&session.machine)?;
            let text = self.tr(
                "Your session opens again as soon as {machine} is connected. {keys} drops that",
                "{machine}に接続したら、セッションを開き直します。{keys} で取り消し",
            );
            return Some(self.with_escape(text, &machine.name, ""));
        }
        if pane.text.is_some() || !pane.content.is_loaded() {
            return None;
        }
        let machine = away(&pane.content.session()?.machine)?;
        let text = self.tr(
            "This loads as soon as {machine} is connected",
            "{machine}に接続したら表示します",
        );
        Some(text.replace("{machine}", &machine.name))
    }

    fn with_escape(&self, text: &str, machine: &str, what: &str) -> String {
        let keys = capped(&symbols(&[Code::Esc.into()], self.mac));
        text.replace("{}", what)
            .replace("{machine}", machine)
            .replace("{keys}", &keys)
    }
}

fn said(text: &str) -> Message {
    let (text, keys) = crate::key::uncapped(text);
    Message {
        text,
        keys,
        error: false,
        command: String::new(),
    }
}
