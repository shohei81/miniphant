//! Whose key it is, and when to wait before that is known.

use std::time::Duration;

use super::compose::TYPING;
use super::connect::PAUSE;
use super::{CONFIRM, Content, Desk, ERROR_STAYS, Over, Pane};
use crate::clock::Instant;
use crate::command::Does;
use crate::config::{Config, Options};
use crate::key::{Code, Key, capped, symbols, written};
use crate::keymap::{Bind, Keymap, Origin, Scope};
use crate::picker::{Kind, now};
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
/// How long the question of an agent that waits may take to come. The hub needs
/// up to 2.5 s for all of a long one.
pub(super) const UNREAD: Duration = Duration::from_secs(3);
/// The number of a key that a map stands for.
pub(super) const NO_EVENT: u64 = u64::MAX;
/// How often lines and keys may stand for others in turn.
pub(super) const DEEPEST: u32 = 20;
/// How long after a key that resizes the next one goes on without its prefix.
const GOES_ON: Duration = Duration::from_secs(1);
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
    /// All that was typed, for the status line, and the app's numbers for it.
    pub typed: Vec<Key>,
    events: Vec<u64>,
    count: Option<u32>,
    /// The last key was a digit of `count`.
    counting: bool,
    /// `y` was typed: from this one of the keys on they are the motion it
    /// takes, and this was its number.
    pub motion: Option<(usize, Option<u32>)>,
    since: Instant,
    /// The next key is the letter of a mark, for this command.
    mark: Option<&'static str>,
    /// The user hesitated, so the hints show until it ends.
    pub hinted: bool,
}

/// `<C-w>>` was typed a moment ago: the last key alone goes on.
#[derive(Debug)]
pub(super) struct Resizing {
    scope: Scope,
    /// The keys before the last.
    before: Vec<Key>,
    count: Option<u32>,
    since: Instant,
}

impl Sequence {
    fn new(scope: Scope) -> Self {
        Self {
            scope,
            keys: Vec::new(),
            typed: Vec::new(),
            events: Vec::new(),
            count: None,
            counting: false,
            motion: None,
            since: Instant::now(),
            mark: None,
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
    /// A page the user works in.
    Page,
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
    /// An agent waits, and no question has come.
    Unread(SessionRef),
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
    /// A page is to be loaded, once more.
    Page,
    /// The card takes keys again.
    Card,
    /// Nobody writes in the field any more while a question waits.
    Field,
}

impl Desk {
    /// A key was pressed. `event` is the app's number for it, for
    /// [`crate::Effect::Pass`]. While an input method composes, its keys are
    /// its own and do not come here.
    pub fn key(&mut self, key: Key, event: u64) -> Response {
        let mut out = Vec::new();
        self.lapse(&mut out);
        // What was said has been read by now.
        let stays = self.message_stays;
        self.message
            .take_if(|(message, since)| !message.error && !stays || since.elapsed() >= ERROR_STAYS);
        // The field may have given way to a question since.
        self.watch_questions();
        self.arm_card();
        if key.code != Code::Enter {
            self.left_shell = None;
        }
        self.escapes = if key.canonical().is(Code::Esc) {
            self.escapes + 1
        } else {
            0
        };
        if self.escapes > 0 && self.over.is_none() {
            self.drops_wanted();
        }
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
        if self.takes_for_card(key, out) || self.leaves_split(key, event, out) {
            return Fate::Taken;
        }
        if self.over.is_some() {
            return if self.over_key(key, out) {
                Fate::Taken
            } else {
                Fate::Pass
            };
        }
        let place = self.place();
        let scope = self.scope_of(&place);
        // Shortcuts of the app's own menu.
        if key.cmd && !self.keymap.look(scope, &[key]).any() {
            return Fate::Pass;
        }
        if let Some(hold) = &mut self.hold {
            hold.keys.push((key, event));
            return Fate::Held;
        }
        if let Some(sequence) = self.sequence.take() {
            // A key that works everywhere does so in the middle of others, too.
            let keys = [&sequence.keys[..], &[key]].concat();
            let is_everywhere = self.keymap.look(Scope::Terminal, &[key]).any();
            if !is_everywhere || self.keymap.look(sequence.scope, &keys).any() {
                self.follow(sequence, key, event, out);
                return Fate::Taken;
            }
        }
        if self.resizes_on(key, out) || self.sees_screen(key) {
            return Fate::Taken;
        }
        match place {
            Place::Agent(session) => {
                if self.keeps_from_dialog(&session, key) {
                    return Fate::Taken;
                }
                let terminal = self.terminals.entry(session.clone()).or_default();
                let scope = if terminal.commands.waits() {
                    Scope::Terminal
                } else {
                    Scope::Agent
                };
                if self.begins(scope, key, event, out) {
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
                if self.begins(Scope::Terminal, key, event, out)
                    || self.keeps_from_dialog(&session, key)
                {
                    return Fate::Taken;
                }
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
                if self.composer_key(key, event, out) {
                    Fate::Taken
                } else {
                    Fate::Pass
                }
            }
            Place::Question(session) => {
                self.question_key(&session, key, event, out);
                Fate::Taken
            }
            Place::Popup => {
                let scope = if key == Key::ctrl('w') {
                    Scope::Agent
                } else {
                    Scope::Terminal
                };
                if self.begins(scope, key, event, out) {
                    return Fate::Taken;
                }
                let session = self.pane().content.session().cloned();
                if session.is_some_and(|session| self.keeps_from_dialog(&session, key)) {
                    return Fate::Taken;
                }
                self.confirm = None;
                if self.leaves_dialog(key) {
                    return Fate::Taken;
                }
                if key.is(Code::Esc) || key.is(Code::Enter) {
                    self.hold_after_popup();
                }
                Fate::Pass
            }
            Place::Page => {
                if self.begins(scope, key, event, out) {
                    return Fate::Taken;
                }
                self.confirm = None;
                Fate::Pass
            }
            // The rest of a word that was typed when the terminal went away.
            Place::Nobody if self.is_cut_off(key) => Fate::Taken,
            Place::Nobody => {
                self.uses_normal();
                if !self.is_vim() {
                    if !self.begins(scope, key, event, out) {
                        self.is_text(key, event, out);
                    }
                } else if counts(key) {
                    self.follow(Sequence::new(scope), key, event, out);
                } else {
                    self.begins(scope, key, event, out);
                }
                Fate::Taken
            }
        }
    }

    /// A letter that no key of the standard keyboard takes goes to where one
    /// writes, or looks for something.
    fn is_text(&mut self, key: Key, event: u64, out: &mut Vec<Effect>) {
        if key.text().is_none_or(|c| c == ' ') || event == NO_EVENT {
            return;
        }
        if self.sidebar.focused {
            self.ask_filter();
        } else if self.pane().frozen {
            self.thaw();
        } else if self.has_composer(self.pane()) {
            self.write_here();
        } else {
            return;
        }
        let events = vec![event];
        out.push(Effect::Retype { events });
    }

    /// In the list of a window that was just split off, the keys that lead to
    /// other windows do so. The split goes with that.
    fn leaves_split(&mut self, key: Key, event: u64, out: &mut Vec<Effect>) -> bool {
        const GOES: [&str; 9] = [
            "window.left",
            "window.down",
            "window.up",
            "window.right",
            "window.next",
            "window.previous",
            "window.last",
            "window.top",
            "window.bottom",
        ];
        let is_its = matches!(&self.over, Some(Over::Picker(picker)) if matches!(picker.kind, Kind::Sessions));
        if !is_its || !self.is_split() {
            return false;
        }
        let scope = Scope::List;
        let is_begun = self.sequence.is_some();
        let sequence = self.sequence.take().unwrap_or_else(|| Sequence::new(scope));
        if is_begun && (key.is(Code::Esc) || key == Key::ctrl('c')) {
            return true;
        }
        let keys = [&sequence.keys[..], &[key]].concat();
        let hit = self.keymap.look(scope, &keys);
        let command = hit.command();
        let is_way = command.is_some_and(|name| GOES[..4].contains(&name));
        let leads = |key| self.is_vim() && key == Key::ctrl('w');
        let is_users = |key| {
            let bind = self.keymap.look(Scope::Picker, &[key]).bind;
            bind.is_some_and(|bind| bind.from.is_own())
        };
        if !is_begun && (is_users(key) || !leads(key) && !(is_way && key.is_chord())) {
            return false;
        }
        let list = self.over.take();
        if let Some("window.close" | "window.quit") = command {
            self.take_back_split();
        } else {
            if command.is_some_and(|name| !GOES.contains(&name)) {
                self.take_back_split();
            }
            self.follow(sequence, key, event, out);
        }
        if self.sequence.is_some() && self.over.is_none() {
            self.over = list;
        } else if self.over.is_none() {
            self.find_since = None;
        }
        true
    }

    /// Whose keys count there.
    fn scope_of(&self, place: &Place) -> Scope {
        match place {
            Place::Agent(_) => Scope::Agent,
            Place::Types(..) | Place::Popup => Scope::Terminal,
            Place::Page if self.is_vim() => Scope::Terminal,
            Place::Page => Scope::InPage,
            Place::Question(_) => Scope::Card,
            Place::Composer => self.composer_scope(),
            Place::Nobody if self.sidebar.focused || self.in_overview() => {
                if self.selects_sessions() {
                    Scope::ListSelecting
                } else {
                    Scope::List
                }
            }
            Place::Nobody if self.in_page() => Scope::Page,
            Place::Nobody if self.has_selection() => Scope::Selecting,
            // There is nothing to read, but something to open.
            Place::Nobody if self.is_free() => Scope::List,
            Place::Nobody => Scope::Reading,
        }
    }

    /// Whose keys count where the keyboard is now.
    pub(super) fn scope_here(&self) -> Scope {
        self.scope_of(&self.place())
    }

    fn place(&self) -> Place {
        if self.sidebar.focused {
            return Place::Nobody;
        }
        let pane = self.pane();
        if self.draft_ahead(pane).is_some() {
            return Place::Composer;
        }
        if self.page_is_typed() {
            return Place::Page;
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
            } else if self.card_takes(pane) {
                Place::Question(session.clone())
            } else {
                Place::Composer
            };
        }
        if self.rests(pane) {
            return Place::Nobody;
        }
        match self.typing(session) {
            Typing::Normal => Place::Agent(session.clone()),
            typing => Place::Types(session.clone(), typing),
        }
    }

    pub(super) fn can_type(&self, session: &SessionRef) -> bool {
        self.machine(&session.machine)
            .is_some_and(|machine| machine.connected && machine.control)
            && !self.is_gone(session)
    }

    /// It shows a terminal that is not typed into: the keys are those of Normal
    /// mode.
    pub(super) fn rests(&self, pane: &Pane) -> bool {
        let Content::Session(session) = &pane.content else {
            return false;
        };
        let is_normal = || {
            let terminal = self.terminals.get(session);
            self.is_vim() && terminal.is_some_and(|one| one.normal)
        };
        !self.is_chat(pane) && (pane.frozen || !self.can_type(session) || is_normal())
    }

    /// Who uses Normal mode while the terminal here is away finds it when that
    /// is back.
    fn uses_normal(&mut self) {
        let pane = self.pane();
        if !self.is_vim() || self.sidebar.focused || !self.rests(pane) {
            return;
        }
        if let Some(session) = pane.content.session().cloned() {
            self.terminals.entry(session).or_default().normal = true;
        }
    }

    /// Whether a letter was meant for a terminal that nobody can type into any
    /// more, or not yet, as only a pause can tell.
    fn is_cut_off(&mut self, key: Key) -> bool {
        let goes_on = |at: &mut Instant| at.elapsed() < TYPING;
        self.cut_off = self.cut_off.take_if(goes_on);
        let pane = self.pane();
        let is_there =
            !self.sidebar.focused && (pane.starting.is_some() || self.rests(pane) && !pane.frozen);
        let is_letter =
            is_there && !key.is_chord() && !key.is(Code::Esc) && key != self.config.leader;
        if self.cut_off.is_none() || self.sequence.is_some() || !is_letter {
            return false;
        }
        self.cut_off = Some(Instant::now());
        true
    }

    /// The rest of a text that was typed into the agent's terminal when a dialog
    /// came up there. Sent on, it would answer that.
    fn keeps_from_dialog(&mut self, session: &SessionRef, key: Key) -> bool {
        let now = Instant::now();
        let is_text = key.text().is_some() || key.is(Code::Backspace);
        let is_chord = key.is_chord() && !is_text;
        let Some(terminal) = self.terminals.get_mut(session).filter(|_| !is_chord) else {
            return false;
        };
        let goes_on = |at: &mut Instant| at.elapsed() < PAUSE;
        terminal.kept = terminal.kept.take_if(goes_on).map(|_| now);
        terminal.keyed = is_text.then_some(now);
        terminal.kept.is_some()
    }

    /// Who reads what is typed, as far as is known.
    fn typing(&self, session: &SessionRef) -> Typing {
        if !self.is_vim() {
            // All keys are the program's, whatever they mean to it.
            return Typing::Plain;
        }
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
            Place::Popup | Place::Page => Some(Typing::Program),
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

    /// Takes the key when something there starts with it.
    pub(super) fn begins(
        &mut self,
        scope: Scope,
        key: Key,
        event: u64,
        out: &mut Vec<Effect>,
    ) -> bool {
        let begins = self.keymap.look(scope, &[key]).any();
        if begins {
            self.follow(Sequence::new(scope), key, event, out);
        }
        begins
    }

    /// A key in the composer's Normal mode while nothing is under way there.
    pub(super) fn begin_edit(&mut self, key: Key, event: u64, out: &mut Vec<Effect>) {
        self.follow(Sequence::new(self.composer_scope()), key, event, out);
    }

    /// The next key of a sequence: it does what is bound to them, goes on, or
    /// ends without anything.
    fn follow(&mut self, mut sequence: Sequence, key: Key, event: u64, out: &mut Vec<Effect>) {
        let scope = sequence.scope;
        sequence.since = Instant::now();
        sequence.typed.push(key);
        sequence.events.push(event);
        if let Some(command) = sequence.mark {
            return match key.text() {
                Some(name) if command == "mark.set" => self.set_mark(name),
                Some('\'' | '`') => self.execute("jump.back", None, out),
                Some(name) => self.go_to_mark(name, out),
                None => {}
            };
        }
        if key.is(Code::Backspace) && sequence.hinted && sequence.keys.pop().is_some() {
            // One step back in the panel.
            sequence.typed.truncate(sequence.typed.len() - 2);
            if !sequence.typed.is_empty() {
                self.sequence = Some(sequence);
            }
            return;
        }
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
            if let Some(motion) = hit.command().and_then(Step::of) {
                self.copy_passed(motion, sequence.total(), out);
            } else if hit.more {
                self.sequence = Some(sequence);
            }
            return;
        }
        let Some(bind) = hit.bind else {
            if hit.more {
                self.sequence = Some(sequence);
            } else if hit.dead {
                // The user took it away.
            } else if scope.is_composer() && sequence.keys.len() == 1 {
                self.edit_with(sequence.count, &[key], out);
            } else if matches!(scope, Scope::Terminal | Scope::InPage)
                || scope == Scope::Agent && !scope.begins(sequence.keys[0], self.config.leader)
            {
                self.pass_on(sequence.events, out);
            }
            return;
        };
        let command = hit.command();
        if command == Some("read.copy") && !scope.is_composer() {
            if self.has_selection() {
                return self.execute("read.copy", None, out);
            }
            if !self.is_vim() {
                return self.execute("read.copy_line", None, out);
            }
            if self.reads_text() {
                sequence.motion = Some((sequence.keys.len(), sequence.count.take()));
                self.sequence = Some(sequence);
                return;
            }
        }
        if hit.more {
            self.sequence = Some(sequence);
            return;
        }
        let bind = bind.clone();
        let count = sequence.total();
        self.run_bind(&bind, count, out);
        let is_size = matches!(
            command,
            Some("window.wider" | "window.narrower" | "window.taller" | "window.shorter")
        );
        if is_size && sequence.keys.len() > 1 {
            sequence.keys.pop();
            self.resizing = Some(Resizing {
                scope,
                before: sequence.keys,
                count,
                since: Instant::now(),
            });
        }
    }

    /// A lone `>` right after `<C-w>>`.
    fn resizes_on(&mut self, key: Key, out: &mut Vec<Effect>) -> bool {
        let Some(mut on) = self.resizing.take() else {
            return false;
        };
        if on.since.elapsed() >= GOES_ON {
            return false;
        }
        let keys = [&on.before[..], &[key]].concat();
        let command = self.keymap.look(on.scope, &keys).command();
        let Some(
            command @ ("window.wider" | "window.narrower" | "window.taller" | "window.shorter"),
        ) = command
        else {
            return false;
        };
        self.execute(command, on.count, out);
        on.since = Instant::now();
        self.resizing = Some(on);
        true
    }

    /// Does what is bound to keys, which were typed or stand for others.
    pub(super) fn run_bind(&mut self, bind: &Bind, count: Option<u32>, out: &mut Vec<Effect>) {
        match &bind.does {
            Does::Command(name) => self.execute(name, count, out),
            Does::Line(line) => self.obey_text(line, out),
            Does::Keys(keys) => self.feed(keys, out),
            Does::Nothing => {}
        }
        if bind.from == Origin::Before {
            self.name_the_new(bind);
        }
    }

    /// The key that was used has another by now: says so once a day.
    fn name_the_new(&mut self, bind: &Bind) {
        let Does::Command(command) = bind.does else {
            return;
        };
        let today = now() / (24 * 60 * 60);
        let old = written(&bind.keys);
        if self.told.insert(old, today) == Some(today) || self.message.is_some() {
            return;
        }
        if let Some(new) = self.keys_said(command) {
            let text = self
                .tr(
                    "The key for this is {new} now; {old} goes on",
                    "このキーは {new} に変わりました。{old} も引き続き使えます",
                )
                .replace("{new}", &new)
                .replace("{old}", &capped(&symbols(&bind.keys, self.signs())));
            self.say(&text, false);
        }
    }

    /// The next key is the letter of a mark.
    pub(super) fn await_mark(&mut self, command: &'static str) {
        let mut sequence = Sequence::new(self.scope_here());
        sequence.mark = Some(command);
        let keys = self.keymap.bound(command);
        sequence.typed = keys.first().map_or_else(Vec::new, |keys| keys.to_vec());
        self.sequence = Some(sequence);
    }

    /// Hands keys that were taken as the beginning of something to the terminal
    /// after all.
    fn pass_on(&mut self, events: Vec<u64>, out: &mut Vec<Effect>) {
        if matches!(
            self.place(),
            Place::Types(..) | Place::Agent(_) | Place::Popup | Place::Page
        ) {
            let window = self.layout.focus();
            out.push(Effect::Pass { window, events });
        } else {
            drop_events(events, out);
        }
    }

    /// Types keys as if the user did, each with the meaning it has without any
    /// maps.
    pub(super) fn feed(&mut self, keys: &[Key], out: &mut Vec<Effect>) {
        if self.deep >= DEEPEST {
            return;
        }
        self.deep += 1;
        let plain = Keymap::new(
            &Config {
                leader: self.config.leader,
                options: Options {
                    keyboard: self.config.options.keyboard,
                    ..Options::default()
                },
                ..Config::default()
            },
            &[],
            self.mac,
        );
        let mapped = std::mem::replace(&mut self.keymap, plain);
        for key in keys {
            let to_terminal = self.over.is_none()
                && self.sequence.is_none()
                && match self.place() {
                    Place::Types(..) | Place::Popup => true,
                    Place::Agent(_) => !self.keymap.look(Scope::Agent, &[*key]).any(),
                    _ => false,
                };
            if to_terminal {
                self.press(*key, out);
                continue;
            }
            // No event of the app's stands for it.
            if self.route(*key, NO_EVENT, out) == Fate::Pass
                && let Some(c) = key.text()
            {
                if self.over.is_some() {
                    self.type_on(c, out);
                } else if let Some(draft) = self.draft_here() {
                    draft.editor.write(&c.to_string());
                }
            }
        }
        self.keymap = mapped;
        self.deep -= 1;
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
            let is_apps =
                self.sequence.is_some() || self.keymap.look(Scope::Terminal, &[key]).any();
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
            && sequence.mark.is_none()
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
            if let Some(since) = terminal.may_ask
                && self.hides_notice(session)
            {
                timers.push((since + UNREAD, Timer::Unread(session.clone())));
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
        if let Some(at) = self.pages_until() {
            timers.push((at, Timer::Page));
        }
        if let Some(at) = self.card_until() {
            timers.push((at, Timer::Card));
        }
        if let Some(at) = self.field_until() {
            timers.push((at, Timer::Field));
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
                    terminal.wanted |= terminal.follows_command();
                }
            }
            Timer::Unread(session) => {
                if let Some(terminal) = self.terminals.get_mut(&session) {
                    terminal.may_ask = None;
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
            Timer::Subagents | Timer::Page => {}
            Timer::Card => self.mistyped = None,
            Timer::Field => self.leave_field(),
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
                match hit.bind {
                    Some(bind) if bind.from.is_own() && sequence.motion.is_none() => {
                        let bind = bind.clone();
                        self.run_bind(&bind, sequence.total(), out);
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
            Some(Over::Picker(picker)) => {
                self.find_since = None;
                self.leave_line(&picker);
                self.cancel_add(out);
            }
            Some(Over::Invite(invite)) => self.close_invite(&invite, out),
            Some(Over::End(_)) => self.find_since = None,
            None => {}
        }
    }
}

/// It begins a number, before a command.
pub(super) fn counts(key: Key) -> bool {
    key.text().is_some_and(|c| matches!(c, '1'..='9'))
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
