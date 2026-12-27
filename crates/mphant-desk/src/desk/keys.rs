//! Whose key it is, and when to wait before that is known.

use std::time::{Duration, Instant};

use super::compose::is_send;
use super::connect::PAUSE;
use super::overview::Group;
use super::{CONFIRM, Content, Desk, ERROR_STAYS, Over};
use crate::key::{Code, Key};
use crate::keymap::Scope;
use crate::reader::Step;
use crate::{Effect, InputArea, Response, SessionRef, TerminalInfo, Typing, WindowId};

/// How long a message is marked after it was copied.
const COPIED: Duration = Duration::from_millis(600);
/// How long the keys after `<Esc>` wait for the hub to say that the agent is
/// in Normal mode.
const SETTLE: Duration = Duration::from_millis(400);
/// How often they wait that long again for what the agent asks: two seconds in
/// all.
const LONGER: u32 = 4;
/// How long the desk trusts its own word that an agent is in Insert mode.
const ASSUME: Duration = Duration::from_millis(1500);
/// The pause in typing after which the files are searched.
pub(super) const FIND_PAUSE: Duration = Duration::from_millis(120);

/// How long an agent that does not work may show no place to write before its
/// whole screen is shown.
const BLANK: Duration = Duration::from_secs(1);
/// When another question of an agent has come up after an answer.
const ASK_AGAIN: Duration = Duration::from_millis(150);
/// How often it is asked for while the hub still sees the one answered, which
/// then stands again: the answer did not reach the agent.
const TRIES: u32 = 12;

const MOST: u32 = 99_999;

/// Keys of the app under way.
#[derive(Debug)]
pub(super) struct Sequence {
    pub scope: Scope,
    pub keys: Vec<Key>,
    /// All that was typed, for the status line.
    pub typed: Vec<Key>,
    count: Option<u32>,
    /// The last key was a digit of `count`.
    counting: bool,
    /// `y` was typed: from this one of the keys on they are the motion it
    /// takes, and this was its number.
    pub motion: Option<(usize, Option<u32>)>,
    since: Instant,
    /// The user hesitated, so the hints show until it ends.
    pub hinted: bool,
}

impl Sequence {
    fn new(scope: Scope) -> Self {
        Self {
            scope,
            keys: Vec::new(),
            typed: Vec::new(),
            count: None,
            counting: false,
            motion: None,
            since: Instant::now(),
            hinted: false,
        }
    }

    fn total(&self) -> Option<u32> {
        match (self.count, self.motion.and_then(|(_, count)| count)) {
            (None, None) => None,
            (a, b) => Some(a.unwrap_or(1).saturating_mul(b.unwrap_or(1)).min(MOST)),
        }
    }
}

/// Keys typed after one that may change who reads: `<Esc>` to an agent in
/// Insert mode, `<Esc>` or `<CR>` to its popup. With the app's numbers for
/// them.
#[derive(Debug)]
pub(super) struct Hold {
    window: WindowId,
    session: SessionRef,
    since: Instant,
    keys: Vec<(Key, u64)>,
    /// The hub has not said Insert yet, so that comes before the answer to
    /// `<Esc>`.
    insert_first: bool,
    popup: Option<PopupThen>,
    /// How often they waited longer.
    longer: u32,
}

/// Where the agent took input when a key went to its popup.
#[derive(Debug, Clone, Copy)]
struct PopupThen(Option<InputArea>);

#[derive(Debug, PartialEq, Eq)]
enum Fate {
    /// It belongs to whatever has the keyboard in the app.
    Pass,
    Taken,
    Held,
}

/// Who gets keys that are not the app's.
enum Place {
    /// An agent in its Normal mode.
    Agent(SessionRef),
    Types(SessionRef, Typing),
    /// The app's own field for an agent.
    Composer,
    /// The question card in its place.
    Question(SessionRef),
    /// An agent's terminal over its conversation.
    Popup,
    /// Nobody: a text, the sidebar, an empty window, or a terminal that
    /// cannot be typed into.
    Nobody,
}

enum Timer {
    Hold,
    Hint,
    Find,
    Assumed(SessionRef),
    Confirm,
    /// An agent has shown no place to write for a while.
    Blank(SessionRef),
    /// Another question may have followed the answer.
    AskAgain(SessionRef),
    /// A code is out of date.
    Invite,
    /// What was copied has been marked for long enough.
    Copied,
    /// The overview is not what it could be.
    Overview,
    /// What may be wrong with a machine is to be asked for again.
    Diagnosis,
    /// An agent has not written down a message it took.
    Posted,
    /// Subagents have gone on with their work.
    Subagents,
}

impl Desk {
    /// A key was pressed. `event` is the app's number for it, for
    /// [`crate::Effect::Pass`]. While an input method composes, its keys are
    /// its own and do not come here.
    pub fn key(&mut self, key: Key, event: u64) -> Response {
        let mut out = Vec::new();
        self.lapse(&mut out);
        // What was said has been read by now.
        self.message
            .take_if(|(message, since)| !message.error || since.elapsed() >= ERROR_STAYS);
        self.arm_card();
        if key.code != Code::Enter {
            self.left_shell = None;
        }
        self.escapes = if key.canonical().is(Code::Esc) {
            self.escapes + 1
        } else {
            0
        };
        let fate = self.route(key.canonical(), event, &mut out);
        self.respond(fate != Fate::Pass, out)
    }

    /// [`Response::wait_ms`] passed without another key.
    pub fn timeout(&mut self) -> Response {
        let mut out = Vec::new();
        if let Some((_, timer)) = self.timers().into_iter().min_by_key(|(at, _)| *at) {
            self.fire(timer, &mut out);
        }
        self.respond(true, out)
    }

    fn route(&mut self, key: Key, event: u64, out: &mut Vec<Effect>) -> Fate {
        if self.takes_for_card(key, out) {
            return Fate::Taken;
        }
        if self.over.is_some() {
            return if self.over_key(key, out) {
                Fate::Taken
            } else {
                Fate::Pass
            };
        }
        // Shortcuts of the app's own menu.
        let is_foreign = key.cmd
            && !self.keymap.look(Scope::Always, &[key]).any()
            && !self.keymap.look(Scope::Reading, &[key]).any();
        if is_foreign && !(is_send(key) && matches!(self.place(), Place::Composer)) {
            return Fate::Pass;
        }
        if let Some(hold) = &mut self.hold {
            hold.keys.push((key, event));
            return Fate::Held;
        }
        if let Some(sequence) = self.sequence.take()
            && (sequence.scope == Scope::Always || !self.keymap.look(Scope::Always, &[key]).any())
        {
            self.follow(sequence, key, out);
            return Fate::Taken;
        }
        if self.begins(Scope::Always, key, out) {
            return Fate::Taken;
        }
        match self.place() {
            Place::Agent(session) => {
                let terminal = self.terminals.entry(session.clone()).or_default();
                if !terminal.commands.waits() && self.begins(Scope::Normal, key, out) {
                    return Fate::Taken;
                }
                self.confirm = None;
                let terminal = self.terminals.entry(session).or_default();
                if terminal.commands.pass(key) {
                    terminal.assumed = Some(Instant::now());
                }
                Fate::Pass
            }
            Place::Types(session, typing) => {
                self.confirm = None;
                match typing {
                    Typing::Shell if key.is(Code::Esc) && self.config.options.shell_esc => {
                        self.leave_shell(out);
                        Fate::Taken
                    }
                    // `q<CR>` out of habit is no command for the shell.
                    Typing::Shell
                        if key.is(Code::Enter)
                            && self.left_shell.is_some_and(|at| at.elapsed() < PAUSE) =>
                    {
                        Fate::Taken
                    }
                    Typing::Insert if key.is(Code::Esc) => {
                        let terminal = self.terminals.entry(session.clone()).or_default();
                        terminal.assumed = None;
                        let insert_first = terminal.said != Some(Typing::Insert);
                        self.hold = Some(Hold {
                            window: self.layout.focus(),
                            session,
                            since: Instant::now(),
                            keys: Vec::new(),
                            insert_first,
                            popup: None,
                            longer: 0,
                        });
                        Fate::Pass
                    }
                    _ => Fate::Pass,
                }
            }
            Place::Composer => {
                self.confirm = None;
                if self.composer_key(key, out) {
                    Fate::Taken
                } else {
                    Fate::Pass
                }
            }
            Place::Question(session) => {
                self.question_key(&session, key, out);
                Fate::Taken
            }
            Place::Popup => {
                self.confirm = None;
                if key == Key::ctrl('w') && self.begins(Scope::Normal, key, out) {
                    return Fate::Taken;
                }
                if self.leaves_dialog(key) {
                    return Fate::Taken;
                }
                if key.is(Code::Esc) || key.is(Code::Enter) {
                    self.hold_after_popup();
                }
                Fate::Pass
            }
            Place::Nobody => {
                let is_list = self.in_overview();
                let scope = if self.sidebar.focused || is_list {
                    Scope::Sidebar
                } else if self.is_free() || self.reads_text() || self.talks(self.pane()) {
                    Scope::Reading
                } else {
                    // A terminal that is on its way, or whose machine is away:
                    // letters are text for it.
                    Scope::Normal
                };
                let is_count = key.text().is_some_and(|c| matches!(c, '1'..='9'));
                if is_list && let Some(group) = key.text().and_then(Group::keyed) {
                    self.show_group(Some(group));
                } else if is_count {
                    self.follow(Sequence::new(scope), key, out);
                } else if self.begins(scope, key, out) {
                    return Fate::Taken;
                } else if key.is(Code::Esc) {
                    self.escape(out);
                } else if key == Key::ctrl('c') && self.is_chat(self.pane()) {
                    self.stop(out);
                }
                Fate::Taken
            }
        }
    }

    fn place(&self) -> Place {
        if self.sidebar.focused {
            return Place::Nobody;
        }
        let pane = self.pane();
        if self.draft_ahead(pane).is_some() {
            return Place::Composer;
        }
        let Content::Session(session) = &pane.content else {
            return Place::Nobody;
        };
        if self.is_chat(pane) {
            return if !self.may_write(session) {
                Place::Nobody
            } else if self.popup(pane).is_some() {
                Place::Popup
            } else if pane.reading {
                Place::Nobody
            } else if self.question_shown(pane).is_some() && !self.writes_own(pane) {
                Place::Question(session.clone())
            } else {
                Place::Composer
            };
        }
        if pane.frozen || !self.can_type(session) {
            return Place::Nobody;
        }
        match self.typing(session) {
            Typing::Normal => Place::Agent(session.clone()),
            typing => Place::Types(session.clone(), typing),
        }
    }

    fn can_type(&self, session: &SessionRef) -> bool {
        self.machine(&session.machine)
            .is_some_and(|machine| machine.connected && machine.control)
    }

    /// Who reads what is typed, as far as is known.
    fn typing(&self, session: &SessionRef) -> Typing {
        let terminal = self.terminals.get(session);
        if terminal.is_some_and(|terminal| terminal.assumed.is_some()) {
            return Typing::Insert;
        }
        let is_agent = || self.info(session).is_some_and(|info| info.agent.is_some());
        terminal
            .and_then(|terminal| terminal.said)
            .unwrap_or_else(|| {
                if is_agent() {
                    Typing::Plain
                } else {
                    Typing::Shell
                }
            })
    }

    /// The same for the status line: a line typed after `/` is text.
    /// None when nobody reads.
    pub(super) fn typing_shown(&self) -> Option<Typing> {
        match self.place() {
            Place::Nobody | Place::Composer | Place::Question(_) => None,
            Place::Popup => Some(Typing::Program),
            Place::Types(_, typing) => Some(typing),
            Place::Agent(session) => {
                let in_line = self
                    .terminals
                    .get(&session)
                    .is_some_and(|terminal| terminal.commands.in_line());
                Some(if in_line {
                    Typing::Insert
                } else {
                    Typing::Normal
                })
            }
        }
    }

    // ── Sequences ──────────────────────────────────────────────────────

    /// Takes the key when one of the app's commands starts with it.
    pub(super) fn begins(&mut self, scope: Scope, key: Key, out: &mut Vec<Effect>) -> bool {
        let begins = self.keymap.look(scope, &[key]).any();
        if begins {
            self.follow(Sequence::new(scope), key, out);
        }
        begins
    }

    /// The next key of a sequence: it runs its command, goes on, or ends
    /// without one.
    fn follow(&mut self, mut sequence: Sequence, key: Key, out: &mut Vec<Effect>) {
        let scope = sequence.scope;
        sequence.since = Instant::now();
        sequence.typed.push(key);
        sequence.keys.push(key);
        let mut hit = self.keymap.look(scope, &sequence.keys);
        if !hit.any()
            && let [first, second] = &mut sequence.keys[..]
            && *first == Key::ctrl('w')
            && let Code::Char(c) = second.code
            && *second == Key::ctrl(c)
            && c != 'c'
        {
            // `Ctrl` was not let go yet.
            *second = c.into();
            hit = self.keymap.look(scope, &sequence.keys);
        }

        let digit = key.text().and_then(|c| c.to_digit(10));
        if let Some(digit) = digit
            && (sequence.counting || digit > 0 && !hit.any())
        {
            sequence.keys.pop();
            let count = sequence.count.unwrap_or(0);
            sequence.count = Some((count * 10 + digit).min(MOST));
            sequence.counting = true;
            self.sequence = Some(sequence);
            return;
        }
        sequence.counting = false;

        if let Some((from, _)) = sequence.motion
            && !hit.any()
        {
            let hit = self.keymap.look(scope, &sequence.keys[from..]);
            if let Some(motion) = hit.command.and_then(Step::of) {
                self.copy_passed(motion, sequence.total(), out);
            } else if hit.more {
                self.sequence = Some(sequence);
            }
            return;
        }
        let Some(command) = hit.command else {
            if hit.more {
                self.sequence = Some(sequence);
            } else if scope == Scope::Composer {
                // It was a command of the field, such as `gg`.
                for key in sequence.keys {
                    self.edit(key, out);
                }
            }
            return;
        };
        if command == "read.copy" {
            if self.has_selection() {
                return self.execute(command, None, out);
            }
            if self.reads_text() {
                sequence.motion = Some((sequence.keys.len(), sequence.count.take()));
                self.sequence = Some(sequence);
                return;
            }
        }
        if hit.more {
            self.sequence = Some(sequence);
        } else {
            self.execute(command, sequence.total(), out);
        }
    }

    // ── After <Esc> ────────────────────────────────────────────────────

    pub(super) fn terminal_said(
        &mut self,
        session: &SessionRef,
        info: TerminalInfo,
        out: &mut Vec<Effect>,
    ) {
        self.changed = Some(Instant::now());
        let is_dialog = |info: &TerminalInfo| info.input.is_some_and(|input| input.dialog);
        let typing = info.typing;
        let terminal = self.terminals.entry(session.clone()).or_default();
        let opened = is_dialog(&info) && !is_dialog(&terminal.info);
        terminal.info = info;
        let changed = terminal.said != Some(typing);
        if changed {
            terminal.said = Some(typing);
            terminal.assumed = None;
            terminal.commands = Default::default();
        }
        let Some(hold) = &mut self.hold else { return };
        if hold.session != *session || hold.popup.is_some() {
            return;
        }
        // The first Insert may be the answer to an `i` before `<Esc>`: Normal
        // is still to come.
        let is_late = changed && typing == Typing::Insert && hold.insert_first;
        if is_late {
            hold.insert_first = false;
        }
        if opened || changed && !is_late {
            self.settle(true, out);
        }
    }

    /// The key that goes to the popup now may close it.
    fn hold_after_popup(&mut self) {
        let pane = self.pane();
        // The screen the user opened stays until he leaves it.
        if pane.dialog {
            return;
        }
        let Some(session) = pane.content.session().cloned() else {
            return;
        };
        let input = self.terminals.get(&session).and_then(|t| t.info.input);
        self.hold = Some(Hold {
            window: self.layout.focus(),
            session,
            since: Instant::now(),
            keys: Vec::new(),
            insert_first: false,
            popup: Some(PopupThen(input)),
            longer: 0,
        });
    }

    /// Keys are held after one for a popup, and whether the agent's next
    /// dialog is a popup or a question card is still being asked.
    fn awaits_question(&self) -> bool {
        self.hold
            .as_ref()
            .filter(|hold| hold.popup.is_some())
            .and_then(|hold| self.terminals.get(&hold.session))
            .is_some_and(|terminal| terminal.awaited)
    }

    /// Settles the keys typed after one for a popup, once the hub says that
    /// it is gone or that there is another one.
    pub(super) fn settle_popup(&mut self, out: &mut Vec<Effect>) {
        let Some(hold) = &self.hold else { return };
        let Some(PopupThen(before)) = hold.popup else {
            return;
        };
        let Some(terminal) = self.terminals.get(&hold.session) else {
            return;
        };
        if terminal.awaited {
            return;
        }
        let settles = match terminal.info.input {
            // It is being drawn.
            None => false,
            Some(input) if input.dialog => before != Some(input),
            // Without its dialog the session may still count as waiting for a
            // moment.
            Some(_) => !terminal.asks,
        };
        if settles {
            self.settle(true, out);
        }
    }

    /// Gives the held keys to whoever reads now, as far as the hub has said. A
    /// field has them typed anew; when not `anew`, it gets none, and only those
    /// that work everywhere count there.
    fn settle(&mut self, anew: bool, out: &mut Vec<Effect>) {
        let Some(hold) = self.hold.take() else {
            return;
        };
        if self.layout.focus() != hold.window || !self.panes.contains_key(&hold.window) {
            return drop_events(hold.keys.iter().map(|(_, event)| *event), out);
        }
        let mut keys = hold.keys.into_iter();
        while let Some((key, event)) = keys.next() {
            // Only the app can hand keys to a field in turn with those the
            // desk takes. What it gives anew comes back to `key`.
            let is_fields = match self.place() {
                Place::Composer => true,
                Place::Popup => false,
                _ => hold.popup.is_some(),
            };
            let is_fields = is_fields && self.over.is_none() && self.hold.is_none();
            if is_fields && anew {
                let events = std::iter::once(event).chain(keys.map(|(_, event)| event));
                out.push(Effect::Retype {
                    events: events.collect(),
                });
                // A question that came up instead was not read yet.
                self.typed_at = Some(Instant::now());
                return;
            }
            let is_apps = self.sequence.is_some() || self.keymap.look(Scope::Always, &[key]).any();
            if is_fields && !is_apps {
                drop_events([event], out);
                continue;
            }
            let window = self.layout.focus();
            let was_over = self.over.is_some();
            match self.route(key, event, out) {
                // A field that has just opened: the app would not know that
                // the key was meant for it.
                Fate::Pass if was_over => {
                    if let Some(c) = key.text() {
                        self.type_on(c, out);
                    }
                    drop_events([event], out);
                }
                Fate::Pass => match out.last_mut() {
                    Some(Effect::Pass {
                        window: same,
                        events,
                    }) if *same == window => events.push(event),
                    _ => out.push(Effect::Pass {
                        window,
                        events: vec![event],
                    }),
                },
                Fate::Taken => drop_events([event], out),
                // After another `<Esc>`.
                Fate::Held => {}
            }
        }
    }

    // ── Time ───────────────────────────────────────────────────────────

    /// What the desk waits for, and until when.
    fn timers(&self) -> Vec<(Instant, Timer)> {
        let mut timers = Vec::new();
        if let Some(hold) = &self.hold {
            timers.push((hold.since + SETTLE, Timer::Hold));
        }
        if let Some(sequence) = &self.sequence
            && !sequence.hinted
            && !sequence.keys.is_empty()
        {
            let hint = Duration::from_millis(self.config.options.hint_ms.into());
            timers.push((sequence.since + hint, Timer::Hint));
        }
        // What a question stands over is looked for once that is answered.
        if let Some(since) = self.find_since
            && !matches!(self.over, Some(Over::End(_)))
        {
            timers.push((since + self.find_pause(), Timer::Find));
        }
        for (session, terminal) in &self.terminals {
            if let Some(since) = terminal.assumed {
                timers.push((since + ASSUME, Timer::Assumed(session.clone())));
            }
            if let Some(since) = terminal.blank_since {
                timers.push((since + BLANK, Timer::Blank(session.clone())));
            }
            if let Some(since) = terminal.ask_again {
                timers.push((since + ASK_AGAIN, Timer::AskAgain(session.clone())));
            }
        }
        if let Some(at) = self.invite_ends() {
            timers.push((at, Timer::Invite));
        }
        if let Some((_, since)) = self.copied {
            timers.push((since + COPIED, Timer::Copied));
        }
        if let Some(at) = self.overview_until() {
            timers.push((at, Timer::Overview));
        }
        if let Some(at) = self.diagnosis_until() {
            timers.push((at, Timer::Diagnosis));
        }
        if let Some(at) = self.posted_until() {
            timers.push((at, Timer::Posted));
        }
        if let Some(at) = self.crews_until() {
            timers.push((at, Timer::Subagents));
        }
        if let Some((_, since)) = &self.confirm {
            timers.push((*since + CONFIRM, Timer::Confirm));
        }
        timers
    }

    pub(super) fn wait(&self) -> Option<u32> {
        let (at, _) = self.timers().into_iter().min_by_key(|(at, _)| *at)?;
        let left = at.saturating_duration_since(Instant::now());
        Some(left.as_micros().div_ceil(1000) as u32)
    }

    /// A key came before the app's timer did.
    fn lapse(&mut self, out: &mut Vec<Effect>) {
        let now = Instant::now();
        for (at, timer) in self.timers() {
            if at <= now && !matches!(timer, Timer::Hint | Timer::Find) {
                self.fire(timer, out);
            }
        }
    }

    fn fire(&mut self, timer: Timer, out: &mut Vec<Effect>) {
        match timer {
            Timer::Hold => {
                let is_open = self.awaits_question();
                match &mut self.hold {
                    // Soon it is known whether that is a popup too.
                    Some(hold) if is_open && hold.longer < LONGER => {
                        hold.longer += 1;
                        hold.since = Instant::now();
                    }
                    _ => self.settle(!is_open, out),
                }
            }
            Timer::Blank(session) => {
                if let Some(terminal) = self.terminals.get_mut(&session) {
                    terminal.blank_since = None;
                    terminal.blank = true;
                }
            }
            Timer::AskAgain(session) => {
                if let Some(terminal) = self.terminals.get_mut(&session) {
                    terminal.tries += 1;
                    let goes_on = terminal.answered.is_some() && terminal.tries < TRIES;
                    terminal.ask_again = goes_on.then(Instant::now);
                    terminal.asked = false;
                    // If it asks no more there is nothing to wait for.
                    terminal.awaited = terminal.asks;
                }
            }
            Timer::Find => self.find(out),
            Timer::Invite => self.invite_ended(),
            Timer::Copied => self.copied = None,
            Timer::Overview => self.renew_overview(),
            Timer::Diagnosis => self.renew_diagnosis(),
            Timer::Posted => self.lose_patience(),
            // They are asked for with whatever happens then.
            Timer::Subagents => {}
            Timer::Assumed(session) => {
                if let Some(terminal) = self.terminals.get_mut(&session) {
                    terminal.assumed = None;
                }
            }
            Timer::Confirm => {
                self.confirm = None;
                self.message.take_if(|(message, _)| !message.error);
            }
            Timer::Hint => {
                let Some(mut sequence) = self.sequence.take() else {
                    return;
                };
                // Longer keys start with these, but the user stopped here, and
                // gave them this meaning himself.
                let hit = self.keymap.look(sequence.scope, &sequence.keys);
                match hit.command {
                    Some(command) if hit.own && sequence.motion.is_none() => {
                        self.execute(command, sequence.total(), out);
                    }
                    _ => {
                        sequence.hinted = true;
                        self.sequence = Some(sequence);
                    }
                }
            }
        }
    }

    /// Something other than a key happened: what was typed so far is done
    /// with.
    pub(super) fn interrupt(&mut self, out: &mut Vec<Effect>) {
        // Another `<Esc>` among the held keys holds those after it anew.
        while self.hold.is_some() {
            // Typed anew they would come after what happens now.
            self.settle(false, out);
        }
        self.sequence = None;
        match self.over.take() {
            Some(Over::Prompt(prompt)) => self.cancel(prompt, out),
            Some(Over::Picker(_)) => {
                self.find_since = None;
                self.cancel_add(out);
            }
            Some(Over::Invite(invite)) => self.close_invite(&invite, out),
            Some(Over::End(_)) => self.find_since = None,
            None => {}
        }
    }
}

fn drop_events(events: impl IntoIterator<Item = u64>, out: &mut Vec<Effect>) {
    for event in events {
        match out.last_mut() {
            Some(Effect::Drop { events }) => events.push(event),
            _ => out.push(Effect::Drop {
                events: vec![event],
            }),
        }
    }
}
