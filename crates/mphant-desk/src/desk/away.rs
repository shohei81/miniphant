//! What the user wants of a machine that is away. It is reached for, and what
//! he wanted is done as soon as it is there, wherever he is by then, unless he
//! drops it.

use std::time::Duration;

use super::end::End;
use super::near::Near;
use super::{Content, Desk, Pane};
use crate::clock::Instant;
use crate::command;
use crate::key::{Code, capped, symbols};
use crate::{Effect, Machine, Message, Mode, SessionRef, View, WindowId};

/// How long after a start failed its machine may turn out to be away.
const LOST: Duration = Duration::from_secs(10);

#[derive(Debug)]
pub(super) struct Wanted {
    machine: String,
    does: Does,
    /// [`Effect::Reconnect`] went out.
    asked: bool,
    /// It takes the keyboard: it is done where the user asked for it, or when
    /// he asks for it again.
    needs_him: bool,
}

#[derive(Debug, Clone, PartialEq)]
enum Does {
    /// To be connected: what else there was cannot wait.
    Nothing,
    Command {
        name: &'static str,
        count: Option<u32>,
        at: At,
    },
    /// A line, without its `:`.
    Line { line: String, at: At },
    End {
        sessions: Vec<SessionRef>,
        force: bool,
        tree: bool,
    },
    /// Opens again what the user had ended.
    Undo { sessions: Vec<SessionRef>, at: At },
    /// Opens again what did not, in the window that says so.
    Reopen {
        session: SessionRef,
        window: WindowId,
    },
}

/// Where something was asked for, and what was there.
#[derive(Debug, Clone, PartialEq)]
struct At {
    window: WindowId,
    in_sidebar: bool,
    content: Content,
    near: Near,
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
        let at = self.at(machine);
        let running = self.running.filter(|(name, _)| may_wait(name));
        let does = match (self.running_line.clone(), running) {
            (Some(line), _) => Does::Line { line, at },
            (None, Some((name, count))) => Does::Command { name, count, at },
            (None, None) => Does::Nothing,
        };
        self.add_wanted(machine, does);
        // It is what the line says from now on.
        self.message = None;
    }

    fn at(&self, machine: &str) -> At {
        let near = self.near().filter(|near| near.machine == machine);
        At {
            window: self.layout.focus(),
            in_sidebar: self.sidebar.focused,
            content: self.pane().content.clone(),
            near: near.unwrap_or_else(|| Near {
                machine: machine.into(),
                session: None,
            }),
        }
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
                needs_him: false,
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

    /// Opens the sessions again once their machine is there.
    pub(super) fn reopens_later(&mut self, machine: &str, sessions: Vec<SessionRef>) {
        let is_away = |machine: &Machine| !machine.connected && machine.needs.is_none();
        if !self.machine(machine).is_some_and(is_away) {
            return self.want(machine);
        }
        let at = self.at(machine);
        self.add_wanted(machine, Does::Undo { sessions, at });
        self.message = None;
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

    /// Does what waited for a machine that is there now, wherever the user is by
    /// then. Only what takes the keyboard waits for him.
    pub(super) fn do_wanted(&mut self, out: &mut Vec<Effect>) {
        let mut next = 0;
        while let Some(wanted) = self.wanted.get(next) {
            let machine = self.machine(&wanted.machine);
            let is_paired = machine.is_some();
            let is_there = machine.is_none_or(|machine| machine.connected);
            if !is_there || is_paired && wanted.needs_him && !self.can_ask(&wanted.does) {
                next += 1;
                continue;
            }
            let mut wanted = self.wanted.remove(next);
            if !is_paired {
                self.say_lost(&wanted.does);
            } else if self.do_one(&wanted, out) {
                wanted.needs_him = true;
                self.wanted.insert(next, wanted);
                next += 1;
            }
        }
    }

    /// True when it needs the user first; then nothing was done.
    fn do_one(&mut self, wanted: &Wanted, out: &mut Vec<Effect>) -> bool {
        let does = &wanted.does;
        match does {
            Does::Nothing => {
                let name = self.machine(&wanted.machine).map(|one| one.name.clone());
                let text = self.tr("Connected to {}", "{}に接続しました");
                if self.message.is_none() {
                    self.say(&text.replace("{}", &name.unwrap_or_default()), false);
                }
                false
            }
            Does::Command { at, .. } | Does::Line { at, .. } | Does::Undo { at, .. } => {
                if self.is_at(at) {
                    self.carry_out_wanted(does, out);
                    return false;
                }
                self.do_aside(does, at, out)
            }
            Does::End { .. } if self.is_calm() => {
                self.carry_out_wanted(does, out);
                false
            }
            Does::End { .. } => {
                let over = self.over.take();
                let before = out.len();
                self.carry_out_wanted(does, out);
                let asks = self.over.is_some();
                if asks {
                    out.truncate(before);
                }
                self.over = over;
                self.message_stays = self.message.is_some();
                asks
            }
            Does::Reopen { session, window } => {
                let is_its = |pane: &Pane| pane.content == Content::Empty;
                if self.panes.get(window).is_some_and(is_its) {
                    self.reopen_in(session, *window, out);
                    return false;
                }
                let mut at = self.at(&wanted.machine);
                at.window = *window;
                at.in_sidebar = false;
                let sessions = vec![session.clone()];
                self.do_aside(
                    &Does::Undo {
                        sessions,
                        at: at.clone(),
                    },
                    &at,
                    out,
                )
            }
        }
    }

    fn carry_out_wanted(&mut self, does: &Does, out: &mut Vec<Effect>) {
        match does {
            Does::Command { name, count, at } => {
                self.meant = Some(at.near.clone());
                self.execute(name, *count, out);
            }
            Does::Line { line, at } => {
                self.meant = Some(at.near.clone());
                self.obey_line(line, out);
            }
            Does::Undo { sessions, at } => self.open_all_again(sessions, at.in_sidebar, out),
            Does::End {
                sessions,
                force,
                tree,
            } => {
                let sessions = sessions.iter().filter(|of| self.info(of).is_some());
                let sessions: Vec<_> = sessions.cloned().collect();
                if !sessions.is_empty() {
                    let (force, tree) = (*force, *tree);
                    self.end_all(sessions, End { force, tree }, out);
                }
            }
            Does::Nothing | Does::Reopen { .. } => {}
        }
        self.meant = None;
    }

    /// Does it where the user asked for it, else beside the window he is in or
    /// in a tab of its own, and says so. He keeps the keyboard and what he works
    /// in. True when it needs both; then nothing was done.
    fn do_aside(&mut self, does: &Does, at: &At, out: &mut Vec<Effect>) -> bool {
        let from = self.layout.focus();
        let in_sidebar = std::mem::replace(&mut self.sidebar.focused, false);
        let over = self.over.take();
        let sequence = self.sequence.take();
        let message = self.message.take();
        let before = out.len();
        self.works_in = Some(from);
        if self.is_its(at) {
            self.layout.set_focus(at.window);
        }
        let was = self.shows_here();
        self.carry_out_wanted(does, out);
        let is_new = self.shows_here() != was;
        let window = self.layout.focus();
        self.works_in = None;
        let asks = self.over.is_some();
        self.layout.set_focus(from);
        self.sidebar.focused = in_sidebar;
        self.over = over;
        self.sequence = sequence;
        if asks {
            out.truncate(before);
            self.message = message;
            return true;
        }
        if is_new && window != from && self.panes.contains_key(&from) {
            self.say_there(does, &at.near.machine, window);
        } else if !is_new && self.message.is_none() && out.len() == before {
            self.say_lost(does);
        } else if self.message.is_none() {
            self.message = message;
            return false;
        }
        self.message_stays = true;
        false
    }

    fn shows_here(&self) -> (WindowId, Content, Option<WindowId>) {
        let pane = self.pane();
        (self.layout.focus(), pane.content.clone(), pane.starting)
    }

    /// Its window shows what it did, or nothing any more.
    fn is_its(&self, at: &At) -> bool {
        let pane = self.panes.get(&at.window);
        pane.is_some_and(|pane| pane.content == at.content || pane.content == Content::Empty)
    }

    fn is_calm(&self) -> bool {
        self.over.is_none() && self.sequence.is_none() && self.mode() == Mode::Normal
    }

    /// The user is where he asked for it, and writes nothing.
    fn is_at(&self, at: &At) -> bool {
        at.window == self.layout.focus()
            && at.in_sidebar == self.sidebar.focused
            && self.is_its(at)
            && self.is_calm()
    }

    fn can_ask(&self, does: &Does) -> bool {
        match does {
            Does::Command { at, .. } | Does::Line { at, .. } => self.is_at(at),
            _ => self.is_calm(),
        }
    }

    /// The user asks again for what needed him: it is about the place where he
    /// did at first.
    pub(super) fn takes_command(&mut self, command: &str) -> Option<Near> {
        self.takes(|does| match does {
            Does::Command { name, at, .. } if *name == command => Some(at.near.clone()),
            _ => None,
        })
    }

    /// The same of a line. False when it did not wait.
    pub(super) fn goes_on_with(&mut self, typed: &str, out: &mut Vec<Effect>) -> bool {
        let near = self.takes(|does| match does {
            Does::Line { line, at } if line == typed => Some(at.near.clone()),
            _ => None,
        });
        if near.is_none() {
            return false;
        }
        self.meant = near;
        self.obey_line(typed, out);
        self.meant = None;
        true
    }

    fn takes(&mut self, near: impl Fn(&Does) -> Option<Near>) -> Option<Near> {
        let mut all = self.wanted.iter().enumerate();
        let (at, near) = all.find_map(|(at, one)| {
            let is_offered = one.needs_him && self.is_ready(&one.machine);
            Some((at, near(&one.does).filter(|_| is_offered)?))
        })?;
        self.wanted.remove(at);
        Some(near)
    }

    /// What was done out of the user's sight, and the key that leads there.
    fn say_there(&mut self, does: &Does, machine: &str, window: WindowId) {
        let machine = self.machine(machine).map_or("", |machine| &machine.name);
        let text = self.tr(
            "“{}” is done on {machine}: {keys} leads there",
            "{machine}で「{}」を実行しました。{keys} で移動できます",
        );
        let text = text
            .replace("{}", &self.wanted_title(does))
            .replace("{machine}", machine);
        let tab = self.layout.tab_of(window);
        let tab = tab.filter(|tab| *tab != self.layout.current());
        match tab.map(|tab| tab + 1) {
            Some(tab) if tab > 9 => {
                let keys = capped(&format!("{tab}gt"));
                self.say(&text.replace("{keys}", &keys), false);
            }
            Some(tab) => self.propose(&format!("tab.{tab}"), &text),
            None => self.propose("window.last", &text),
        }
    }

    fn say_lost(&mut self, does: &Does) {
        if matches!(does, Does::Nothing) {
            return;
        }
        let text = self.tr(
            "“{}” could not be done any more",
            "「{}」は実行できなくなりました",
        );
        self.say(&text.replace("{}", &self.wanted_title(does)), true);
    }

    /// `<Esc>` drops what waits, and does what else it does. A question that
    /// waits for the user to stop writing comes when he does.
    pub(super) fn drops_wanted(&mut self) {
        let writes = self.mode() != Mode::Normal;
        self.wanted
            .retain(|one| writes && one.needs_him && matches!(one.does, Does::End { .. }));
    }

    fn wanted_title(&self, does: &Does) -> String {
        let title = |name| {
            command::find(name)
                .map_or("", |spec| spec.title(self.japanese))
                .to_string()
        };
        match does {
            Does::Nothing => String::new(),
            Does::Command { name, .. } => title(name),
            Does::Line { line, .. } => format!(":{line}"),
            Does::End { .. } => self.tr("End session", "セッションを終了").into(),
            Does::Undo { .. } => title("session.reopen"),
            Does::Reopen { .. } => self.tr("Open it again", "開き直す").into(),
        }
    }

    /// What waits, for the line at the bottom while nothing else is said.
    pub(super) fn wanted_said(&self) -> Option<Message> {
        let wanted = self.wanted.last()?;
        let machine = self.machine(&wanted.machine)?;
        let what = self.wanted_title(&wanted.does);
        if wanted.needs_him && machine.connected {
            return Some(self.asks_for_him(&wanted.does, &machine.name, &what));
        }
        if wanted.does == Does::Nothing {
            let text = self.tr("Connecting to {}…", "{}に接続しています…");
            return Some(said(&text.replace("{}", &machine.name)));
        }
        let text = self.tr(
            "“{}” waits for {machine}. {keys} drops it",
            "{machine}に接続したら「{}」を実行します。{keys} で取り消し",
        );
        Some(said(&self.with_escape(text, &machine.name, &what)))
    }

    fn asks_for_him(&self, does: &Does, machine: &str, what: &str) -> Message {
        let (again, command) = match does {
            Does::Command { name, .. } => {
                let keys = self.keys_said(name);
                (keys.unwrap_or_else(|| self.line_for(name)), *name)
            }
            Does::Line { .. } => (what.into(), ""),
            _ => {
                let text = self.tr(
                    "“{}” has a question for you once you stop writing",
                    "入力が終わったら「{}」について確認します",
                );
                return said(&text.replace("{}", what));
            }
        };
        let text = self.tr(
            "{machine} is connected: {again} goes on there. {keys} drops it",
            "{machine}に接続しました。{again} で続けられます。{keys} で取り消し",
        );
        let text = text.replace("{again}", &again);
        Message {
            command: command.into(),
            ..said(&self.with_escape(&text, machine, ""))
        }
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
