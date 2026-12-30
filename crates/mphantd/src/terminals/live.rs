//! One terminal as the hub follows it: its screen, the agent that runs in
//! it, and what both say of the session.

mod away;
mod report;

pub(super) use away::Again;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use mphant_protocol::diagnostics::{ConversationFrom, UnreadWhy};
use mphant_protocol::{Session, SessionStatus, TerminalState, Typing};
use mphant_term::{Fed, Held, Host, Screen, Size};
use serde::{Deserialize, Serialize};

use super::asked::Questions;
use super::commands::{Reading, Source};
use super::guard::Guard;
use super::shape::{Healing, Heals, Settling};
use super::subagents::Crew;
use super::using::Using;
use super::window::Window;
use super::writes::Writes;
use super::{SCROLLBACK, SETTLED, STARTUP, folder_name, unix_now};
use crate::agents::{self, Known, Listed, Uses};
use crate::git::Place;
use crate::question;
use crate::status::{self, Changes, Doing, Status};
use crate::transcript::{self, AgentSession, Found, Reference, Roots, Watch, Writer};
use crate::typing::{self, Field};
use crate::worktree::Turns;
use crate::written;
use report::Misses;

/// The labels a terminal has for a later hub: the name the user gave it,
/// that they pinned it, the harness it was started with, until that runs, and
/// the id that was told to use, that it is shown dark on light, its status, the
/// prompts that were typed into it last, the agent in it, and the one that left
/// it to its shell.
pub(super) const NAME: &str = "name";
pub(super) const PINNED: &str = "pinned";
pub(super) const GIVEN: &str = "given";
pub(super) const LIGHT: &str = "light";
pub(super) const TOLD: &str = "told";
pub(super) const PROMPTED: &str = "prompted";
const AGENT: &str = "agent";
const ENDED: &str = "ended";

/// How many prompts a terminal remembers by their marks. Only those a device
/// may still ask for count, which has one under way for each session.
const PROMPTS: usize = 16;
/// Output after which the host is given a new checkpoint.
const CHECKPOINT: u64 = 1 << 20;
/// How long an agent is looked for again after a program came to the
/// foreground: a wrapper starts it, or a shell becomes it.
const STARTING: Duration = Duration::from_secs(5);
/// How often it is, and how often one that was found is seen to.
const PROBE: Duration = Duration::from_millis(300);
/// How long a program that says it is in the middle of drawing is left to
/// finish. One that was ended there never does.
const DRAWS: Duration = Duration::from_millis(150);
/// How often the screen of an agent is read whose own signs are unknown.
const GUESS: Duration = Duration::from_millis(400);
/// How often the devices hear what an agent says it does, which counts the
/// seconds and the words.
const TELLS: Duration = Duration::from_millis(500);
/// How long such an agent prints nothing once it takes input.
const QUIET: Duration = Duration::from_millis(700);
/// How long what the shell printed just before it started an agent may be on
/// its way here.
const GREETS: Duration = Duration::from_millis(200);
/// How old an agent is that should have shown its text field once.
const SHOWS: Duration = Duration::from_secs(3);

pub(super) struct Live {
    pub screen: Screen,
    /// Where the next output starts, in all it ever printed.
    offset: u64,
    checkpointed: u64,
    pub checkpoint_due: bool,
    /// The devices that show it.
    pub windows: Vec<Arc<Window>>,
    /// The one whose size it has.
    pub owner: Option<Weak<Window>>,
    /// The size it is about to have.
    pub settling: Option<Settling>,
    pub healing: Healing,
    /// How often its agent's text field could not be read.
    misses: Misses,
    /// Devices do not hear yet that the text field got lost.
    holds: bool,
    /// What its agent is writing.
    pub writes: Writes,
    /// It is shown dark on light.
    pub light: bool,
    /// The marks of the prompts typed into it last ([`super::once`]), the
    /// latest first.
    prompted: Vec<String>,
    /// Its first program: the shell, also one a harness was started from.
    pub first: u32,
    /// Who leads the group in the foreground, and since when.
    front: u32,
    fronted: Instant,
    /// What that is, when it is not the shell itself.
    runs: Option<String>,
    probed: Option<Instant>,
    pub name: Option<String>,
    pub pinned: bool,
    pub cwd: Option<String>,
    pub agent: Option<Agent>,
    /// The one before it, which comes back when the user had only stopped
    /// it (Ctrl-Z).
    parked: Option<Agent>,
    /// What an earlier hub knew of the agent.
    noted: Option<Noted>,
    /// The harness the hub started, until it runs, and the id it gave it.
    given: Option<(String, Option<String>)>,
    /// With what the hub started it, until it runs: pi writes over its own
    /// command line.
    pub chosen: Uses,
    /// The hub started its harness in Vim mode.
    pub vim: bool,
    /// What it was before the process that held it was gone, until its agent
    /// runs again.
    back: Option<Again>,
    pub field: Field,
    pub status: Status,
    /// Since when it asks something.
    pub asking: Option<Instant>,
    pub questions: Questions,
    /// Keeps keys from a question that nobody has seen yet.
    pub guard: Guard,
    /// When the session last did something, in seconds since the epoch.
    active: u64,
    pub turns: Turns,
    /// When a device last typed into it, and when last Enter was among
    /// that.
    typed: Option<Instant>,
    /// The agent that was here last, while there is only its shell.
    ended: Option<String>,
    sent: Option<SystemTime>,
    /// What the devices were last told.
    pub shown: TerminalState,
    told: Instant,
    /// Its agent's menu, or all of what it asks, is read right now.
    pub reading: Option<Reading>,
    /// The size it has for the devices while the hub gives it another one, to
    /// read all of what its agent asks.
    pub unfolded: Option<Size>,
    /// When it last printed, and since when that is unread.
    printed: Option<Instant>,
    pub unread: Option<Instant>,
    /// Since when it is in the middle of drawing.
    drawing: Option<Instant>,
    /// Nothing is on its screen.
    bare: bool,
    labelled: HashMap<&'static str, String>,
}

/// A coding agent in a terminal's foreground.
pub(super) struct Agent {
    known: &'static Known,
    pid: u32,
    pub started: SystemTime,
    /// When it was found, and its age then.
    seen: (Instant, Duration),
    tty: Option<String>,
    /// Its Vim mode was seen to be on.
    vim: bool,
    /// The hub had it start in that.
    in_vim: bool,
    /// The model it uses, as it said last.
    model: Option<String>,
    /// What it uses, as a device is told.
    pub using: Using,
    /// Reads what its transcript says of that, and when it did so last.
    watch: Option<Watch>,
    read: Option<Instant>,
    /// It repeats the prompts it is sent in a way the hub knows, so that one
    /// that does not show has scrolled away.
    repeats: bool,
    /// It showed where it takes input at least once.
    ready: bool,
    /// So did the text in there. omp may have its field in a shape of an
    /// extension's.
    reads: bool,
    /// The hub was there when it started.
    watched: bool,
    /// The hub started it, so that it has nothing to do until it is told.
    ours: bool,
    /// The id it was told to keep its conversation under.
    given: Option<String>,
    /// The one its own hook reported last.
    hooked: Option<String>,
    /// The id of the conversation it was last seen in, and of the one before,
    /// with when it left that.
    seen_in: Option<String>,
    before: Option<(String, Instant)>,
    /// How `found` was.
    found_from: ConversationFrom,
    found: Option<AgentSession>,
    /// What it showed of the conversation it was last told to go on with.
    resumed: Vec<String>,
    /// When it last showed the name of the one it has.
    named: Option<SystemTime>,
    /// The subagents of the one it has.
    pub crew: Option<Crew>,
    /// The conversation that is known to have something of the user's in it.
    kept: Option<String>,
    /// When its latest turn began.
    turn: Option<SystemTime>,
    /// It was seen to take up a prompt.
    took: bool,
    changes: Changes,
}

/// An [`Agent`] as a label keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Noted {
    name: String,
    pid: u32,
    /// In milliseconds since the epoch.
    started: u64,
    vim: bool,
    model: Option<String>,
    given: Option<String>,
    hooked: Option<String>,
    found: Option<(String, String)>,
    #[serde(default)]
    using: Option<Using>,
}

pub(super) fn millis(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64)
}

impl Agent {
    fn new(running: agents::Running, watched: bool) -> Option<Self> {
        let process = agents::process(running.pid)?;
        let (uses, in_vim) = agents::given(running);
        Some(Self {
            known: running.agent,
            pid: running.pid,
            started: process.started,
            seen: (Instant::now(), process.age()),
            tty: process.tty,
            vim: false,
            in_vim,
            model: None,
            using: Using::new(uses, millis(process.started)),
            watch: None,
            read: None,
            repeats: false,
            ready: false,
            reads: false,
            watched,
            ours: false,
            given: None,
            hooked: None,
            seen_in: None,
            before: None,
            found_from: ConversationFrom::Earlier,
            found: None,
            resumed: Vec::new(),
            named: None,
            crew: None,
            kept: None,
            turn: None,
            took: false,
            changes: Changes::default(),
        })
    }

    pub fn name(&self) -> &'static str {
        self.known.name
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    fn age(&self) -> Duration {
        let (at, age) = self.seen;
        age + at.elapsed()
    }

    /// Its process did not end, nor does another one have its number by now.
    pub fn lives(&self) -> bool {
        agents::started(self.pid) == Some(self.started)
    }

    pub fn known(&self) -> &'static Known {
        self.known
    }

    /// Whether the hub reads its conversation.
    pub fn chats(&self) -> bool {
        transcript::AGENTS.contains(&self.known.name)
    }

    /// The conversation it has now, once that is known.
    pub fn conversation(&self) -> Option<AgentSession> {
        let hooked = self.hooked.as_ref().map(|id| AgentSession {
            agent: self.known.name.to_owned(),
            kind: "id".to_owned(),
            value: id.clone(),
        });
        hooked.or_else(|| self.found.clone())
    }

    /// The id it goes on with that conversation by.
    pub fn conversation_id(&self) -> Option<&str> {
        let found = || self.found.as_ref().and_then(transcript::id_of);
        let known = self.hooked.as_deref().or_else(found);
        known.or(self.given.as_deref())
    }

    /// Notes when it begins another conversation.
    fn sees_conversation(&mut self) {
        if self.conversation_id() == self.seen_in.as_deref() {
            return;
        }
        let now = self.conversation_id().map(str::to_owned);
        let left = std::mem::replace(&mut self.seen_in, now);
        if let Some(left) = left {
            self.before = Some((left, Instant::now()));
        }
    }

    /// It was in this conversation until `lately`.
    pub fn had(&self, id: &str, lately: Duration) -> bool {
        let before = self.before.as_ref();
        self.seen_in.as_deref() == Some(id)
            || before.is_some_and(|(left, at)| left == id && at.elapsed() < lately)
    }

    fn note(&self) -> Noted {
        Noted {
            name: self.known.name.to_owned(),
            pid: self.pid,
            started: millis(self.started),
            vim: self.vim,
            model: self.model.clone(),
            given: self.given.clone(),
            hooked: self.hooked.clone(),
            found: self.found.clone().map(|found| (found.kind, found.value)),
            using: Some(self.using.clone()),
        }
    }

    /// Goes on from what an earlier hub noted, if that was this agent.
    fn recall(&mut self, noted: &Noted) -> bool {
        if (noted.pid, noted.started) != (self.pid, millis(self.started)) {
            return false;
        }
        self.vim = noted.vim;
        self.model.clone_from(&noted.model);
        self.ready = true;
        if let Some(using) = &noted.using {
            self.using.clone_from(using);
        }
        self.given.clone_from(&noted.given);
        self.hooked.clone_from(&noted.hooked);
        self.found = noted.found.clone().map(|(kind, value)| AgentSession {
            agent: noted.name.clone(),
            kind,
            value,
        });
        true
    }
}

/// What came of [`Live::look`].
#[derive(Default)]
pub(super) struct Look {
    pub told: Option<Told>,
    /// The subagents of its agent have to be read.
    pub crew: bool,
    /// Something happened that the keeper has to look into.
    pub stirs: bool,
    /// What the devices must hear.
    pub state: Option<TerminalState>,
    /// The size its program is given for a moment, or again.
    pub size: Option<Size>,
    /// When to look again although nothing is printed.
    pub again: Option<Duration>,
}

/// The session has another status than before.
pub(super) struct Told {
    pub from: SessionStatus,
    pub to: SessionStatus,
}

impl Live {
    /// A terminal the host holds, and what its program still waits to hear.
    pub fn new(held: Held) -> (Self, Vec<u8>) {
        let label = |name: &str| held.labels.get(name).cloned();
        let light = held.labels.contains_key(LIGHT);
        let mut screen = Screen::new(held.size, SCROLLBACK, !light);
        let (answered, fresh) = held.replay.split_at(held.replay.len() - held.fresh);
        screen.feed(answered);
        let answer = screen.feed(fresh).answer;
        let (status, active) = label(TOLD)
            .and_then(|told| {
                let (status, active) = told.split_once(' ')?;
                let status = serde_json::from_value(status.into()).ok()?;
                Some((status, active.parse().ok()?))
            })
            .unwrap_or((SessionStatus::Idle, held.started_at));
        let now = Instant::now();
        let mut noted: Option<Noted> =
            label(AGENT).and_then(|noted| serde_json::from_str(&noted).ok());
        // It may have reported another one while no hub was there.
        if let (Some(noted), Some(hooked)) = (&mut noted, label(super::CONVERSATION))
            && noted.given.is_some()
        {
            noted.hooked = Some(hooked);
        }
        let given = label(GIVEN).map(|given| match given.split_once(' ') {
            Some((name, id)) => (name.to_owned(), Some(id.to_owned())),
            None => (given, None),
        });
        let ended = label(ENDED).or_else(|| Some(noted.as_ref()?.name.clone()));
        let mut live = Self {
            screen,
            offset: held.offset,
            checkpointed: held.offset.saturating_sub(held.replay.len() as u64),
            checkpoint_due: false,
            windows: Vec::new(),
            owner: None,
            settling: None,
            healing: Healing::default(),
            misses: Misses::default(),
            holds: false,
            writes: Writes::default(),
            light,
            prompted: label(PROMPTED)
                .map(|marks| marks.split(' ').map(str::to_owned).collect())
                .unwrap_or_default(),
            first: held.pid,
            front: held.pid,
            fronted: now,
            runs: None,
            probed: None,
            name: label(NAME),
            pinned: held.labels.contains_key(PINNED),
            cwd: None,
            agent: None,
            parked: None,
            noted,
            given,
            chosen: Uses::default(),
            vim: false,
            back: None,
            field: Field::default(),
            status: Status::new(status),
            asking: None,
            questions: Questions::default(),
            guard: Guard::default(),
            active,
            turns: Turns::default(),
            typed: None,
            ended,
            sent: None,
            shown: TerminalState::default(),
            told: now,
            reading: None,
            unfolded: None,
            // What is replayed was printed long ago.
            printed: (held.offset > 0).then(|| now.checked_sub(QUIET).unwrap_or(now)),
            unread: None,
            drawing: None,
            bare: false,
            labelled: labelled(&held.labels),
        };
        live.shown = live.state();
        (live, answer)
    }

    /// Takes what the program printed, and hands it on to the devices.
    pub fn feed(&mut self, bytes: &[u8], offset: u64) -> Fed {
        let fed = self.screen.feed(bytes);
        if self.unfolded.is_none() {
            for window in &self.windows {
                window.output(&fed.shown);
            }
        }
        if let Some(settling) = &mut self.settling {
            settling.printed = true;
        }
        self.printed = Some(Instant::now());
        self.offset = offset + bytes.len() as u64;
        self.checkpoint_due |= self.offset - self.checkpointed >= CHECKPOINT;
        fed
    }

    pub fn checkpoint(&mut self, host: &Host, id: u64) {
        host.checkpoint(id, self.offset, self.screen.checkpoint(SCROLLBACK));
        self.checkpointed = self.offset;
        self.checkpoint_due = false;
    }

    /// What a device that shows it knows of it now.
    pub fn state(&self) -> TerminalState {
        let size = self.unfolded.unwrap_or(self.screen.size());
        // What the hub types to read the agent's menu is nothing to them, nor
        // is a field that may be back in a moment. What is typed goes to
        // whatever has taken its place.
        let field = match &self.reading {
            Some(reading) => &reading.before,
            None if self.holds => &self.healing.before,
            None => &self.field,
        };
        let typing = match &self.reading {
            Some(reading) => reading.before.typing,
            None => self.field.typing,
        };
        let mut agent = field.agent.clone();
        if let Some(says) = &mut agent {
            let model = self.agent.as_ref().and_then(|agent| agent.model.clone());
            says.about.splice(0..0, model);
            says.activity
                .take_if(|_| self.status.told() != SessionStatus::Working);
        }
        TerminalState {
            cols: size.cols,
            rows: size.rows,
            typing,
            input: field.area,
            agent,
            starting: self.has_nothing_yet(),
        }
    }

    /// A harness is on its way and takes no input yet, nor is there anything
    /// of it to look at: no screen, or one it is still drawing.
    fn has_nothing_yet(&self) -> bool {
        if self.is_away() {
            return true;
        }
        let Some(agent) = &self.agent else {
            return self.awaits() && self.fronted.elapsed() < STARTUP;
        };
        let age = agent.age();
        // What the shell printed before says nothing of the harness.
        let printed = self.printed.is_some_and(|at| at.elapsed() + GREETS < age);
        status::tells(agent.known.name)
            && agent.watched
            && !agent.ready
            && self.status.told() != SessionStatus::Blocked
            && (self.bare || !printed || !self.is_quiet())
            && age < STARTUP
    }

    /// The harness the hub started is not there yet.
    pub fn awaits(&self) -> bool {
        self.given.is_some() && !self.left()
    }

    /// It has printed nothing for a while.
    fn is_quiet(&self) -> bool {
        self.printed.is_some_and(|at| at.elapsed() >= QUIET)
    }

    /// A key was pressed for it, whether it gets that or not.
    pub fn was_typed(&mut self) {
        self.typed = Some(Instant::now());
    }

    /// `bytes` are typed into it.
    pub fn types(&mut self, bytes: &[u8]) {
        self.was_typed();
        // As it is, or in the kitty protocol.
        if bytes.contains(&b'\r') || bytes.windows(4).any(|key| key == b"\x1b[13") {
            self.sent = Some(SystemTime::now());
        }
        // While its agent draws the question anew, nothing seems to be asked.
        if self.asking.is_some() || self.questions.is_open() {
            self.questions.typed(bytes);
        }
    }

    /// Another process leads the foreground.
    pub fn foreground(&mut self, pid: u32) {
        if self.front != pid {
            self.front = pid;
            self.fronted = Instant::now();
            self.probed = None;
        }
    }

    /// The agent's own hook reported its session.
    pub fn hooked(&mut self, id: String) {
        // Only the harness the hub started has the hook.
        if let Some(agent) = &mut self.agent {
            if agent.given.is_some() {
                agent.hooked = Some(id);
            }
        } else if let Some((name, given)) = &mut self.given
            && matches!(&**name, "claude" | "pi")
        {
            *given = Some(id);
        }
    }

    /// Something was printed, and it is all there.
    pub fn printed(&self) -> bool {
        self.printed.is_some_and(|at| at.elapsed() >= SETTLED)
    }

    /// The agent waits for an answer.
    pub fn asks(&self) -> bool {
        self.agent.is_some()
            && self.status.own() != SessionStatus::Working
            && self.does() == Doing::Asks
    }

    /// Only subagents of its agent wait for an answer: nothing of its own goes on.
    pub fn others_ask(&self) -> bool {
        let look = self.sees();
        self.agent_name() == "agy" && typing::agy_rests(&look, &self.read(&look))
    }

    /// Its screen, as the rules for its agent look at it.
    fn sees(&self) -> typing::Look {
        typing::Look::of(self.agent_name(), &self.screen)
    }

    /// What it does at this moment, steady or not.
    pub fn does(&self) -> Doing {
        self.doing(&self.sees(), Instant::now())
    }

    /// The agent has nothing to do and nothing in its text field, which has
    /// the keyboard.
    pub fn rests(&self) -> bool {
        self.agent.as_ref().is_some_and(|agent| agent.ready)
            && !status::in_turn(self.status.own())
            && self.field.area.is_some_and(|area| !area.open)
            && self.field.text() == Some("")
            && self.does() == Doing::Nothing
    }

    /// The harness that was started does not take input yet. One that shows
    /// nothing the hub knows for as long as a start may take counts as
    /// started, and so does a program the hub does not know that runs in its
    /// place.
    pub fn starts(&self) -> bool {
        match &self.agent {
            Some(agent) => agent.watched && agent.age() < STARTUP && !self.ready(),
            None => self.awaits() && (self.front == self.first || self.fronted.elapsed() < STARTUP),
        }
    }

    /// An agent was here before its shell was: what comes may be meant for it.
    pub fn had_agent(&self) -> bool {
        self.agent.is_some() || self.ended.is_some()
    }

    /// Its agent did not end, but has not got the keyboard (Ctrl-Z).
    pub fn has_stopped_agent(&self) -> bool {
        let mut agents = self.agent.iter().chain(&self.parked);
        agents.any(|agent| agent.lives() && agents::is_agent(agent.pid))
    }

    /// Something was sent to its agent before.
    pub fn was_told(&self) -> bool {
        let agent = self.agent.as_ref();
        agent.is_some_and(|agent| agent.took || agent.turn.is_some() || !agent.watched)
    }

    /// Its agent was seen to take up a prompt.
    pub fn took_prompt(&mut self) {
        if let Some(agent) = &mut self.agent {
            agent.took = true;
        }
    }

    /// The agent took up `prompt`, which its text field no longer shows: it
    /// works, or repeats it. A quick answer may have scrolled that away.
    pub fn took_up(&self, prompt: &str) -> bool {
        // More than a prompt and its answer take, seconds after it was sent.
        const LINES: usize = 500;
        let row = prompt.lines().map(str::trim).find(|row| !row.is_empty());
        // What fits into a row of a narrow terminal.
        let begin: String = row.unwrap_or_default().chars().take(16).collect();
        self.does() == Doing::Working || self.screen.text(LINES).contains(&begin)
    }

    /// The hub can read its agent's text field: it did before.
    pub fn shows_field(&self) -> bool {
        self.agent.as_ref().is_some_and(|agent| agent.reads)
    }

    pub fn last_printed(&self) -> Option<Instant> {
        self.printed
    }

    /// When someone last typed into it.
    pub fn typed(&self) -> Option<Instant> {
        self.typed
    }

    /// Whose commands its agent offers, if the hub can read its menu.
    pub fn source(&self) -> Option<Source> {
        let agent = self.agent.as_ref()?.name();
        status::tells(agent).then_some((agent, self.cwd.clone()?))
    }

    /// The menu its agent has open.
    pub fn menu(&self) -> typing::Menu {
        let look = self.sees();
        typing::menu(self.agent_name(), &look, &self.read(&look))
    }

    /// The harness the hub started takes input or asks something, or it
    /// ended and left a shell behind.
    pub fn ready(&self) -> bool {
        match &self.agent {
            Some(agent) if status::tells(agent.known.name) => agent.ready || self.asks(),
            Some(_) => self.is_quiet(),
            None => self.left(),
        }
    }

    /// Whether the shell that starts a harness has become the one that is
    /// left behind.
    fn left(&self) -> bool {
        !agents::starts(self.first)
    }

    /// What the agent asks on its screen.
    pub fn asked(&self) -> Option<question::Asked> {
        let look = self.sees();
        let field = self.read(&look);
        question::read(self.agent_name(), &look, &field)
    }

    /// The same once all of what it is about shows, as `before` does not.
    pub fn asked_whole(&self, before: &question::Asked) -> Option<question::Asked> {
        let look = self.sees();
        let field = self.read(&look);
        question::opened(self.agent_name(), &look, &field, before).filter(question::Asked::is_whole)
    }

    /// Whether `hint` stands among the last rows, where agents name their keys.
    pub fn shows_hint(&self, hint: &str) -> bool {
        const LAST: usize = 6;
        let rows = self.screen.rows();
        let last = rows.iter().rev().filter(|row| !row.trim().is_empty());
        last.take(LAST).any(|row| row.contains(hint))
    }

    pub fn agent_name(&self) -> &'static str {
        self.agent.as_ref().map_or("", Agent::name)
    }

    /// An answer in words was picked, and it takes them now.
    pub fn takes_words(&self) -> bool {
        let look = self.sees();
        question::takes_words(self.agent_name(), &look)
    }

    fn read(&self, look: &typing::Look) -> Field {
        match &self.agent {
            Some(agent) => typing::read(agent.known.name, look, agent.vim),
            None => Field {
                typing: if look.alternate {
                    Typing::Program
                } else {
                    Typing::Shell
                },
                ..Field::default()
            },
        }
    }

    fn doing(&self, look: &typing::Look, now: Instant) -> Doing {
        let Some(agent) = &self.agent else {
            // What a shell runs because someone told it to, and not a
            // program one works in, such as an editor.
            let told = self.typed.is_some() || self.status.in_turn();
            return match told && self.front != self.first && !look.alternate {
                true => Doing::Working,
                false => Doing::Nothing,
            };
        };
        let field = self.read(look);
        // What it asks before it ever took input is its own question too.
        let working = self.status.in_turn() || !agent.ready;
        match status::doing(agent.known.name, look, &field, working) {
            // Its signs turn while it starts up, too.
            Doing::Working if agent.ours && self.sent.is_none() => Doing::Nothing,
            Doing::Nothing if !status::tells(agent.known.name) => agent.changes.doing(now),
            doing => doing,
        }
    }

    /// Reads the screen and the system at `now`.
    pub fn look(&mut self, now: Instant) -> Look {
        if self.unfolded.is_some() {
            // Nothing happens that anyone is to hear of.
            return Look::default();
        }
        let quiet = self
            .printed
            .is_none_or(|at| now.duration_since(at) >= SETTLED);
        self.unread = None;
        let drawing = self.screen.updating();
        if !drawing {
            self.drawing = None;
        } else if now.duration_since(*self.drawing.get_or_insert(now)) < DRAWS {
            return Look {
                again: Some(SETTLED),
                ..Look::default()
            };
        }
        let settled = quiet && !drawing;
        let changed = self.find_agent(now);
        // It did not start, and whatever the shell runs now is not it.
        if self.agent.is_none() && self.given.is_some() && self.left() {
            self.ended = self.given.take().map(|(name, _)| name);
        }
        self.settle_back();
        if let Some(agent) = &mut self.agent {
            agent.sees_conversation();
        }
        let look = self.sees();
        self.bare = look.is_bare();
        let mut field = self.read(&look);
        let shell = self.agent.is_none();
        if let Some(agent) = &mut self.agent {
            if let Some(vim) = field.vim {
                agent.vim = vim;
            }
            if field.model.is_some() {
                agent.model.clone_from(&field.model);
            }
            if settled {
                let (says, banner) = typing::uses(agent.known.name, &look, &field);
                agent.using.sees(says, banner, millis(SystemTime::now()));
            }
            agent.ready |= field.area.is_some_and(|area| !area.dialog);
            agent.reads |= field.text().is_some();
            if !status::tells(agent.known.name) {
                agent.changes.see(&look.rows, self.typed, now);
            }
        }
        // Half a frame may look like Normal mode, which would take keys from
        // the agent. It is read again in a moment.
        let guess = field.typing == Typing::Normal && self.field.typing != Typing::Normal;
        if guess && !settled {
            field.typing = match self.field.typing {
                Typing::Shell | Typing::Program => Typing::Plain,
                before => before,
            };
        }
        let before = std::mem::replace(&mut self.field, field);
        if before.area.is_some() && self.field.area.is_none() {
            self.healing.before = before;
        }

        let doing = self.doing(&look, now);
        let heals = self.heal(&look.rows, doing, now);
        self.holds = heals.holds;
        self.asking = (doing == Doing::Asks).then(|| self.asking.unwrap_or(now));
        self.guards(now);
        let (from, own) = (self.status.told(), self.status.own());
        if self.status.see(doing, shell, now)
            && !status::in_turn(own)
            && status::in_turn(self.status.own())
            && let Some(agent) = &mut self.agent
        {
            agent.turn = Some(SystemTime::now());
            self.writes.turn(now);
        }
        let crew = self.crew_due(self.printed, now);
        let (helped, unsure) = self.is_helped(now);
        self.status.helps(helped);
        let to = self.status.told();
        // Without an answer it may only be drawn anew.
        let left = settled && doing != Doing::Asks && self.questions.is_answered();
        if left || to != SessionStatus::Blocked && doing != Doing::Asks {
            self.questions.gone();
        }
        let told = (from != to).then_some(Told { from, to });
        if told.is_some() {
            self.active = unix_now();
        }
        if settled && self.status.told() == SessionStatus::Working {
            self.read_writing(&look, now);
        }
        let place = self.agent.as_ref().map_or(self.front, |agent| agent.pid);
        // Its folder is read whenever an agent was looked for above. Else that
        // is made up for, also when nothing more is printed.
        let skipped = self
            .probed
            .filter(|&at| at != now)
            .map(|at| PROBE.saturating_sub(now.duration_since(at)));
        let cwd = match skipped {
            Some(_) => None,
            None => agents::folder(place).map(|folder| folder.to_string_lossy().into_owned()),
        };
        let moved = cwd.is_some() && cwd != self.cwd;
        if moved {
            self.cwd = cwd;
        }

        let mut state = Some(self.state()).filter(|state| *state != self.shown);
        let mut tell = None;
        if let Some(new) = &state {
            let early = TELLS.saturating_sub(now.duration_since(self.told));
            if !early.is_zero() && only_does(&self.shown, new) {
                tell = Some(early);
                state = None;
            } else {
                self.shown.clone_from(new);
                self.told = now;
            }
        }
        let guesses = self.agent.as_ref().map(|a| !status::tells(a.known.name));
        let sent = self
            .sent
            .is_some_and(|sent| sent.elapsed().is_ok_and(|since| since < STARTING));
        let starts = shell && now.duration_since(self.fronted) < STARTING;
        let again = [
            self.status.wait(shell, now),
            unsure,
            crew.filter(|due| !due.is_zero()),
            guesses.unwrap_or(false).then_some(GUESS),
            skipped,
            starts.then_some(PROBE),
            self.shown.starting.then_some(PROBE),
            (!quiet).then_some(SETTLED),
            tell,
            heals.again,
        ];
        Look {
            stirs: changed || moved || sent || told.is_some() || self.status.in_turn(),
            told,
            crew: crew.is_some_and(|due| due.is_zero()),
            state,
            size: heals.size,
            again: again.into_iter().flatten().min(),
        }
    }

    /// Sees to a text field that should be there and is not. What the agent
    /// asks stands in its place, and what the hub cannot read it does not
    /// miss.
    fn heal(&mut self, rows: &[String], doing: Doing, now: Instant) -> Heals {
        let lost = self.missing(doing);
        let size = self.screen.size();
        if self.reading.is_none() && self.settling.is_none() {
            self.misses.see(lost, size, now);
        }
        self.healing
            .see(lost.is_some(), size, rows, self.printed, now)
    }

    /// Why its agent's text field, which should be there, cannot be read.
    fn missing(&self, doing: Doing) -> Option<UnreadWhy> {
        let agent = self.agent.as_ref()?;
        // One that has drawn nothing at all may be at its first start since it was
        // updated, which takes longer.
        let since = if self.bare { STARTUP } else { SHOWS };
        let shows = status::tells(agent.known.name) && (agent.ready || agent.age() >= since);
        let lost = shows
            && self.field.area.is_none()
            && self.reading.is_none()
            && self.settling.is_none()
            && doing != Doing::Asks;
        lost.then_some(match () {
            () if self.bare => UnreadWhy::Empty,
            () if self.drawing.is_some() => UnreadWhy::Drawing,
            () if agent.ready => UnreadWhy::Covered,
            () => UnreadWhy::Never,
        })
    }

    /// Reads what the agent writes from its screen, where that is all that
    /// tells it.
    fn read_writing(&mut self, look: &typing::Look, now: Instant) {
        let Some(agent) = &mut self.agent else {
            return;
        };
        let wanted = self.writes.asked(now) && !self.writes.told;
        if agent.repeats && !wanted {
            return;
        }
        let name = agent.known.name;
        let grounds = typing::grounds(&self.screen);
        let (prompt, rows) = typing::writing(name, look, &self.field, grounds);
        agent.repeats |= prompt;
        let Some((top, bottom)) = rows.filter(|_| wanted && agent.repeats) else {
            return;
        };
        let above = self.screen.total().saturating_sub(look.rows.len());
        let rows: Vec<written::Row> = (top..=bottom)
            .map(|row| self.screen.line(above + row))
            .collect();
        if let Some(block) = written::last(name, &rows, look.cols, prompt) {
            let tells = agent.ours && agents::tells_writing(name);
            self.writes.see(name, block, look.cols, tells, now);
        }
    }

    /// Finds out which agent runs in the foreground now. Returns whether it
    /// is another one than before.
    fn find_agent(&mut self, now: Instant) -> bool {
        // The host looks only now and then.
        if let Some(front) = agents::foreground(self.first) {
            self.foreground(front);
        }
        if self.probed.is_some_and(|at| now.duration_since(at) < PROBE) {
            return false;
        }
        let is_shell = self.front == self.first;
        self.runs = (!is_shell).then(|| agents::program(self.front)).flatten();
        // Unless another process came to the foreground, the agent that was
        // found there is all there is to look at.
        let stays = self.probed.replace(now).is_some();
        if stays
            && let Some(agent) = &self.agent
            && agent.lives()
            && agents::is_agent(agent.pid)
        {
            return false;
        }
        let running = agents::running(self.front);
        let same = |agent: &Agent| {
            running.is_some_and(|running| running.pid == agent.pid) && agent.lives()
        };
        if self.agent.as_ref().map_or(running.is_none(), same) {
            return false;
        }
        self.writes.forget();
        self.healing.forget();
        self.misses = Misses::default();
        let before = self.agent.take();
        if let Some(before) = &before {
            self.ended = Some(before.name().to_owned());
        }
        // One that is stopped may come back, one that is over does not.
        let parked = before.or_else(|| self.parked.take());
        self.parked = parked.filter(Agent::lives);
        let Some(running) = running else {
            return true;
        };
        if self
            .parked
            .as_ref()
            .is_some_and(|agent| agent.pid == running.pid)
        {
            self.agent = self.parked.take();
            self.ended = None;
            return true;
        }
        let watched = self.noted.is_none() && self.printed.is_some();
        let Some(mut agent) = Agent::new(running, watched) else {
            return false;
        };
        let recalled = self.noted.take().is_some_and(|noted| agent.recall(&noted));
        if !recalled
            && let Some((name, id)) = self.given.take()
            && name == agent.known.name
        {
            agent.watched = true;
            agent.ours = true;
            agent.given = id;
            let chosen = std::mem::take(&mut self.chosen);
            agent.using.began(chosen);
        }
        self.agent = Some(agent);
        self.ended = None;
        true
    }

    /// The labels that must be written again.
    pub fn labels(&mut self) -> Vec<(&'static str, Option<String>)> {
        let agent = self
            .agent
            .as_ref()
            .or(self.parked.as_ref())
            .map(|agent| serde_json::to_string(&agent.note()).expect("notes serialize"));
        let given = self.given.as_ref().map(|(name, id)| match id {
            Some(id) => format!("{name} {id}"),
            None => name.clone(),
        });
        // Until the agent that was there is found again, its note stands.
        let agent = agent.or_else(|| {
            self.noted
                .as_ref()
                .map(|noted| serde_json::to_string(noted).expect("notes serialize"))
        });
        let mut changed = Vec::new();
        for (key, value) in [
            (AGENT, agent),
            (GIVEN, given),
            (ENDED, self.ended.clone()),
            (TOLD, Some(self.told_label())),
        ] {
            if self.labelled.get(key) != value.as_ref() {
                match &value {
                    Some(value) => self.labelled.insert(key, value.clone()),
                    None => self.labelled.remove(key),
                };
                changed.push((key, value));
            }
        }
        changed
    }

    /// Notes the prompt with this mark, and returns the label that says so.
    pub fn went_out(&mut self, mark: &str) -> String {
        self.prompted.truncate(PROMPTS - 1);
        self.prompted.insert(0, mark.to_owned());
        self.prompted.join(" ")
    }

    /// Whether the prompt with this mark was typed into it.
    pub fn had(&self, mark: &str) -> bool {
        self.prompted.iter().any(|one| one == mark)
    }

    pub fn told_label(&self) -> String {
        status_label(self.status.told(), self.active)
    }

    /// Whether a turn of the agent began or ended with this change of its
    /// status: its number, and which of the two.
    pub fn boundary(
        &mut self,
        from: SessionStatus,
        to: SessionStatus,
        now: u64,
    ) -> Option<(u32, bool)> {
        match (status::in_turn(from), status::in_turn(to)) {
            (false, true) if self.agent.is_some() => Some((self.turns.begin(now), true)),
            (true, false) => self.turns.end().map(|number| (number, false)),
            _ => None,
        }
    }

    /// What to look for to learn the agent's conversation, if the hub does
    /// not hear it from the agent itself.
    pub fn search(&self) -> Option<Search> {
        let agent = self.agent.as_ref()?;
        if !agent.chats() || agent.hooked.is_some() {
            return None;
        }
        let at = SystemTime::now();
        let look = self.sees();
        let named = typing::named(agent.known.name, &look).filter(|_| !self.screen.updating());
        Some(Search {
            at,
            agent: agent.known.name,
            pid: agent.pid,
            started: agent.started,
            tty: agent.tty.clone(),
            given: agent.given.clone(),
            turn: agent.turn,
            sent: self.sent.filter(|sent| *sent >= agent.started),
            watched: agent.watched,
            title: self
                .screen
                .title()
                .and_then(|title| clean(title, Some(agent.known)))
                .unwrap_or_default(),
            resumed: self.resumed(agent, &look).unwrap_or_default(),
            named: named.map(str::to_owned),
            seen: agent.named,
            cwd: agents::folder(agent.pid)?,
            current: agent.found.clone(),
        })
    }

    /// What `agent` shows of a conversation that it was told to go on with,
    /// unless that was looked for before.
    fn resumed(&self, agent: &Agent, look: &typing::Look) -> Option<Vec<String>> {
        let field = self.read(look);
        let shown = typing::resumed(agent.known.name, look, &field)?;
        let new = shown != agent.resumed && !self.screen.updating();
        new.then(|| shown.to_vec())
    }

    /// What came of [`Search::find`].
    pub fn found(&mut self, search: &Search, found: Option<Found>) {
        let agent = self.agent.as_mut();
        let Some(agent) = agent.filter(|agent| agent.pid == search.pid) else {
            return;
        };
        if !search.resumed.is_empty() {
            agent.resumed.clone_from(&search.resumed);
        }
        if let Some(found) = found {
            if search.named.is_some() && found.from == Some(ConversationFrom::Screen) {
                agent.named = Some(search.at);
            } else if agent.found.as_ref() != Some(&found.session) {
                agent.named = None;
            }
            agent.found = Some(found.session);
            agent.found_from = found.from.unwrap_or(agent.found_from);
        }
    }

    /// The harness and the id of the conversation that is open in it, or is
    /// about to be.
    pub fn conversation(&self) -> Option<(&str, &str)> {
        match &self.agent {
            Some(agent) => Some((agent.name(), agent.conversation_id()?)),
            None => {
                let (name, id) = self.given.as_ref().filter(|_| self.awaits())?;
                Some((name, id.as_deref()?))
            }
        }
    }

    /// What nobody else's conversation is called where transcripts are looked
    /// for: its agent's, also before anything is said in it, and while the agent
    /// that an earlier hub noted is not found again.
    pub fn owns(&self) -> Option<String> {
        let agent = self.agent.as_ref().or(self.parked.as_ref());
        let agent = agent.map(Agent::note);
        let Some(noted) = agent.as_ref().or(self.noted.as_ref()) else {
            return self.given.as_ref()?.1.clone();
        };
        let found = noted.found.as_ref().map(|(_, value)| value);
        let known = noted.hooked.as_ref().or(found).or(noted.given.as_ref());
        known.cloned()
    }

    /// The conversation of its agent, as long as nobody knows of anything in it.
    pub fn unsure(&self) -> Option<(&'static str, String)> {
        let agent = self.agent.as_ref().filter(|agent| agent.chats())?;
        let id = agent.conversation_id()?;
        (agent.kept.as_deref() != Some(id)).then(|| (agent.name(), id.to_owned()))
    }

    /// The conversation `id` of its agent has something of the user's in it.
    pub fn keeps(&mut self, id: String) {
        if let Some(agent) = &mut self.agent {
            agent.kept = Some(id);
        }
    }

    /// What reads the model its agent wrote down last, if it did something
    /// since that was read.
    pub fn watch(&mut self) -> Option<Watch> {
        let agent = self.agent.as_mut().filter(|agent| agent.chats())?;
        let session = Some(agent.conversation()?);
        // Another conversation counts at once.
        let known = agent
            .watch
            .take_if(|watch| watch.reference.session != session || self.printed >= agent.read);
        if agent.watch.is_some() {
            return None;
        }
        agent.read = Some(Instant::now());
        let known = known.filter(|watch| watch.reference.session == session);
        Some(known.unwrap_or_else(|| {
            Watch::new(Reference {
                session,
                cwd: self.cwd.clone(),
            })
        }))
    }

    /// What came of [`Self::watch`]. Returns whether it is new.
    pub fn watched(&mut self, watch: Watch, listed: Listed) -> bool {
        let Some(agent) = &mut self.agent else {
            return false;
        };
        if agent.conversation() != watch.reference.session {
            return false;
        }
        let new = agent.using.reads(listed, &watch.wrote);
        agent.watch = Some(watch);
        new
    }

    /// Whether its agent uses what is `wanted`.
    pub fn uses(&self, wanted: &Uses) -> bool {
        self.agent
            .as_ref()
            .is_some_and(|agent| agent.using.has(wanted))
    }

    /// The session as every device sees it.
    pub fn session(&self, id: u64, user: &Path, places: &HashMap<String, Place>) -> Session {
        let agent = self.agent.as_ref();
        let back = self.back.as_ref().filter(|_| agent.is_none());
        let known = agent.map(|agent| agent.known);
        let known = known.or_else(|| back?.known());
        let place = self.cwd.as_ref().and_then(|cwd| places.get(cwd));
        let folder = || {
            let cwd = self.cwd.as_deref()?;
            Some(folder_name(cwd, user))
        };
        Session {
            id: id.to_string(),
            agent: known.map(|known| known.name.to_owned()),
            run: agent.map(Agent::run),
            name: self
                .name
                .clone()
                .or_else(folder)
                .unwrap_or_else(|| id.to_string()),
            pinned: self.pinned,
            worktree: match (place, back) {
                (Some(place), _) => place.ours,
                (None, back) => back.is_some_and(|back| back.tree),
            },
            program: self.runs.clone().filter(|_| known.is_none()),
            status: self.status.told(),
            title: self.screen.title().and_then(|title| clean(title, known)),
            cwd: self.cwd.clone(),
            chat: known.is_some_and(|known| transcript::AGENTS.contains(&known.name)),
            repo: place.map(|place| place.repo.clone()),
            branch: place.and_then(|place| place.branch.clone()),
            // Counted beside it.
            changes: None,
            active_at: Some(self.active),
            conversation: match agent {
                Some(agent) => (agent.kept.clone())
                    .filter(|kept| Some(kept.as_str()) == agent.conversation_id()),
                None => back
                    .filter(|back| back.said)
                    .and_then(|back| back.conversation.clone()),
            },
            model: match agent {
                Some(agent) => agent.using.told.model.clone(),
                None => back.and_then(|back| back.model.clone()),
            },
            effort: match agent {
                Some(agent) => agent.using.told.effort.clone(),
                None => back.and_then(|back| back.effort.clone()),
            },
            subagents: self.subagents(),
            context: agent.and_then(|agent| agent.using.context.clone()),
        }
    }
}

/// A session's status and when it last did something, as its label has them.
fn status_label(status: SessionStatus, active: u64) -> String {
    let status = serde_json::to_value(status).expect("a status serializes");
    format!("{} {active}", status.as_str().unwrap_or("idle"))
}

/// Whether nothing changed but what the agent says it does.
fn only_does(before: &TerminalState, now: &TerminalState) -> bool {
    let (Some(was), Some(is)) = (&before.agent, &now.agent) else {
        return false;
    };
    was.activity.is_some()
        && is.activity.is_some()
        && (&was.text, &was.about) == (&is.text, &is.about)
        && (before.cols, before.rows, before.typing, before.input)
            == (now.cols, now.rows, now.typing, now.input)
}

/// The labels there are, to write only those that change.
fn labelled(labels: &BTreeMap<String, String>) -> HashMap<&'static str, String> {
    [AGENT, GIVEN, ENDED, TOLD]
        .into_iter()
        .filter_map(|key| Some((key, labels.get(key)?.clone())))
        .collect()
}

/// A program's title without the signs that turn while it works, which
/// would change the list many times a second, and without what only names
/// the agent. None when nothing is left.
fn clean(title: &str, agent: Option<&Known>) -> Option<String> {
    let title = title.trim();
    let title = match agent.map(|agent| agent.name) {
        None => title.to_owned(),
        // `π > folder`
        Some("omp") => unsigned(title.strip_prefix("π ").unwrap_or(title)).to_owned(),
        // `π - conversation - folder`
        Some("pi") => title.strip_prefix("π - ").unwrap_or(title).to_owned(),
        // `⚑ 1 needs you · Antigravity CLI · conversation`
        Some("agy") => {
            let own = title.split_once("Antigravity CLI");
            let title = own.map_or(title, |(_, rest)| rest);
            title.strip_prefix(" · ").unwrap_or(title).to_owned()
        }
        // `[ ! ] Action Required | conversation | folder`
        Some("codex") => {
            let title = unsigned(title);
            let asks = title.split_once("] Action Required | ");
            asks.map_or(title, |(_, rest)| rest).to_owned()
        }
        // `OC | conversation`
        Some("opencode") => title.strip_prefix("OC | ").unwrap_or(title).to_owned(),
        // `⚠ Action required - ⠸ - what it does - conversation - grok`
        Some("grok") => {
            let mut parts: Vec<&str> = title.split(" - ").collect();
            parts.pop_if(|part| *part == "grok");
            if let Some(turns) = parts.iter().position(|part| unsigned(part).is_empty()) {
                parts.drain(..parts.len().min(turns + 2));
            }
            parts.join(" - ")
        }
        Some(_) => unsigned(title).to_owned(),
    };
    let names = |known: &Known| {
        [known.title, known.name]
            .iter()
            .any(|name| title.eq_ignore_ascii_case(name))
    };
    (!title.is_empty() && !agent.is_some_and(names)).then_some(title)
}

/// `title` without the signs at its start.
fn unsigned(title: &str) -> &str {
    title.trim_start_matches(|c: char| {
        !c.is_alphanumeric() && !matches!(c, '~' | '/' | '.' | '(' | '[' | '"' | '\'')
    })
}

/// An agent whose conversation is looked for.
pub(super) struct Search {
    at: SystemTime,
    agent: &'static str,
    pid: u32,
    started: SystemTime,
    tty: Option<String>,
    given: Option<String>,
    turn: Option<SystemTime>,
    sent: Option<SystemTime>,
    watched: bool,
    title: String,
    resumed: Vec<String>,
    named: Option<String>,
    seen: Option<SystemTime>,
    cwd: PathBuf,
    current: Option<AgentSession>,
}

impl Search {
    /// Blocks while it reads the harness's folders.
    pub fn find(&self, roots: &Roots, taken: &HashSet<String>) -> Option<Found> {
        let writer = Writer {
            agent: self.agent,
            pid: self.pid,
            cwd: &self.cwd,
            started: self.started,
            tty: self.tty.as_deref(),
            given: self.given.as_deref(),
            turn: self.turn,
            sent: self.sent,
            watched: self.watched,
            title: &self.title,
            resumed: &self.resumed,
            named: self.named.as_deref(),
            seen: self.seen,
        };
        transcript::find(roots, &writer, self.current.as_ref(), taken)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::os::unix::process::CommandExt;
    use std::process::{Child, Command, Stdio};

    use super::*;

    #[test]
    fn a_title_that_turns_while_the_agent_works_stays_the_same_on_the_list() {
        let clean = |title: &str, agent: &str| clean(title, agents::named(agent));
        for (title, agent, shown) in [
            ("π ⠸ Fix the build", "omp", Some("Fix the build")),
            ("π ! Fix the build", "omp", Some("Fix the build")),
            ("π > work", "omp", Some("work")),
            ("π - work", "pi", Some("work")),
            (
                "π - Fix the build - work",
                "pi",
                Some("Fix the build - work"),
            ),
            ("◐ Claude Code", "claude", None),
            ("✳ Fix the build", "claude", Some("Fix the build")),
            ("⠸ go | work", "codex", Some("go | work")),
            (
                "[ ! ] Action Required | go | work",
                "codex",
                Some("go | work"),
            ),
            ("⠼ - Responding - grok", "grok", None),
            ("⠼ - Responding - run it - grok", "grok", Some("run it")),
            (
                "⚠ Action required - ⠸ - Remove a folder… - run it - grok",
                "grok",
                Some("run it"),
            ),
            ("run it - grok", "grok", Some("run it")),
            ("Antigravity CLI", "agy", None),
            ("Antigravity CLI · Run it", "agy", Some("Run it")),
            (
                "⚑ 1 needs you · Antigravity CLI · Run it",
                "agy",
                Some("Run it"),
            ),
            ("my own title", "agy", Some("my own title")),
            ("grok", "grok", None),
            ("OpenCode", "opencode", None),
            ("OC | Fix the build", "opencode", Some("Fix the build")),
        ] {
            assert_eq!(clean(title, agent).as_deref(), shown, "{title}");
        }
        assert_eq!(
            super::clean("~/src — zsh", None).as_deref(),
            Some("~/src — zsh")
        );
    }

    #[test]
    fn a_conversation_is_its_agents_before_that_one_is_found_again() {
        let owns = |label: &str, value: String| {
            let held = Held {
                id: 1,
                pid: 1,
                size: Size { cols: 80, rows: 24 },
                labels: BTreeMap::from([(label.to_owned(), value)]),
                started_at: 0,
                replay: Vec::new(),
                fresh: 0,
                offset: 0,
            };
            Live::new(held).0.owns()
        };
        assert_eq!(owns(GIVEN, "claude a-1".into()).as_deref(), Some("a-1"));
        assert_eq!(owns(GIVEN, "codex".into()), None);
        let noted = |hooked: Option<&str>, found: Option<&str>| Noted {
            name: "claude".into(),
            pid: 1,
            started: 0,
            vim: false,
            model: None,
            given: Some("a-1".into()),
            hooked: hooked.map(str::to_owned),
            found: found.map(|id| ("id".into(), id.into())),
            using: None,
        };
        for (noted, own) in [
            (noted(None, None), "a-1"),
            (noted(None, Some("a-2")), "a-2"),
            (noted(Some("a-3"), Some("a-2")), "a-3"),
        ] {
            let noted = serde_json::to_string(&noted).unwrap();
            assert_eq!(owns(AGENT, noted).as_deref(), Some(own));
        }
    }

    #[test]
    fn a_program_in_the_place_of_the_harness_is_waited_for_as_long_as_a_start_takes() {
        let mut shell = std::process::Command::new("/bin/sh")
            .args(["-c", "sleep 60; true"])
            .process_group(0)
            .spawn()
            .unwrap();
        let held = Held {
            id: 1,
            pid: shell.id(),
            size: Size { cols: 80, rows: 24 },
            labels: BTreeMap::from([(GIVEN.to_owned(), "claude".to_owned())]),
            started_at: 0,
            replay: Vec::new(),
            fresh: 0,
            offset: 0,
        };
        let (mut live, _) = Live::new(held);
        // A wrapper of the user's that the hub does not know.
        live.foreground(live.first + 1);
        assert!(live.state().starting && live.starts());
        live.fronted = live.fronted.checked_sub(STARTUP).unwrap();
        assert!(!live.state().starting && !live.starts());
        // SAFETY: only sends a signal to the group made above.
        unsafe { libc::killpg(shell.id() as i32, libc::SIGKILL) };
        shell.wait().unwrap();
    }

    /// `script` in a shell without a terminal, so that the one the tests may
    /// run in has no say in who is in the foreground.
    fn shell(script: &str, dir: &Path) -> (Child, Live) {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]).current_dir(dir);
        command.stdin(Stdio::piped());
        // SAFETY: `setsid` is safe between fork and exec.
        unsafe {
            command.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
        let shell = command.spawn().unwrap();
        let held = Held {
            id: 1,
            pid: shell.id(),
            size: Size { cols: 80, rows: 24 },
            labels: BTreeMap::new(),
            started_at: 0,
            replay: Vec::new(),
            fresh: 0,
            offset: 0,
        };
        (shell, Live::new(held).0)
    }

    fn end(mut shell: Child) {
        // SAFETY: only sends a signal to the group its `setsid` made.
        unsafe { libc::killpg(shell.id() as i32, libc::SIGKILL) };
        shell.wait().unwrap();
    }

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mphd-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.canonicalize().unwrap()
    }

    fn until(mut done: impl FnMut() -> bool) {
        let came = (0..3000).any(|_| {
            std::thread::sleep(Duration::from_millis(20));
            done()
        });
        assert!(came, "it never came");
    }

    #[test]
    fn an_agent_is_searched_for_again_only_once_it_is_gone() {
        let dir = folder("live-agents");
        std::fs::write(dir.join("claude"), "sleep 60\nexit\n").unwrap();
        std::fs::write(dir.join("codex"), "read _\nexec sleep 60\n").unwrap();
        let script = "/bin/sh ./claude; /bin/sh ./codex; exit";
        let (mut shell, mut live) = shell(script, &dir);
        let mut now = Instant::now();
        let mut probe = |live: &mut Live| {
            now += PROBE;
            live.look(now);
            live.agent.as_ref().map(|agent| (agent.name(), agent.pid))
        };
        until(|| probe(&mut live).is_some());
        let (name, claude) = probe(&mut live).unwrap();
        assert_eq!(name, "claude");

        // A search from here would find none.
        let front = std::mem::replace(&mut live.front, std::process::id());
        assert_eq!(probe(&mut live), Some(("claude", claude)));
        // One is made when another process comes to the foreground.
        live.foreground(front);
        assert_eq!(probe(&mut live), Some(("claude", claude)));
        live.foreground(std::process::id());
        assert_eq!(probe(&mut live), None);
        live.foreground(front);
        assert_eq!(probe(&mut live), Some(("claude", claude)));

        // It ends, and the same shell starts another one.
        // SAFETY: only sends a signal to a child of the shell.
        unsafe { libc::kill(claude as i32, libc::SIGKILL) };
        until(|| probe(&mut live).is_some_and(|(name, _)| name == "codex"));
        let (_, codex) = probe(&mut live).unwrap();
        assert_ne!(codex, claude);
        assert!(live.parked.is_none());

        // The same process becomes another program.
        let started = agents::process(codex).unwrap().started;
        shell.stdin.as_mut().unwrap().write_all(b"\n").unwrap();
        until(|| probe(&mut live).is_none());
        assert_eq!(agents::process(codex).unwrap().started, started);
        assert_eq!(live.ended.as_deref(), Some("codex"));
        assert!(!live.has_stopped_agent());
        end(shell);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn half_a_drawing_is_not_read_unless_it_never_ends() {
        let dir = folder("live-drawing");
        let (shell, mut live) = shell("read _", &dir);
        // The alternate screen, within a drawing.
        let half = b"\x1b[?2026h\x1b[?1049h";
        let rest = b"\x1b[?1049l\x1b[?2026l";
        let mut program = |bytes: &[u8], now: Instant| {
            live.feed(bytes, 0);
            live.look(now);
            live.state().typing == Typing::Program
        };
        let now = Instant::now();
        assert!(!program(half, now));
        assert!(!program(b"", now + DRAWS - SETTLED));
        assert!(!program(rest, now + DRAWS));

        // Whoever began this one was ended before it was done.
        let now = now + DRAWS * 2;
        assert!(!program(half, now));
        assert!(program(b"", now + DRAWS));
        end(shell);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_folder_is_read_now_and_then_and_when_the_foreground_changes() {
        let dir = folder("live-folders");
        for name in ["one", "two"] {
            std::fs::create_dir(dir.join(name)).unwrap();
        }
        let (mut first, mut live) = shell("read _; cd ../two; read _", &dir.join("one"));
        // Nothing is on its way that would have it looked at anyhow.
        live.fronted = live.fronted.checked_sub(STARTING).unwrap();
        let is =
            |live: &Live, name: &str| live.cwd.as_deref().map(Path::new) == Some(&dir.join(name));
        let now = Instant::now();
        assert!(live.look(now).stirs);
        assert!(is(&live, "one"));

        first.stdin.as_mut().unwrap().write_all(b"\n").unwrap();
        until(|| agents::folder(first.id()) == Some(dir.join("two")));
        // Not yet, but it does not take more output to see it.
        let look = live.look(now + SETTLED);
        assert!(!look.stirs && is(&live, "one"));
        assert_eq!(look.again, Some(PROBE - SETTLED));
        let look = live.look(now + PROBE);
        assert!(look.stirs && is(&live, "two"));
        assert_eq!(look.again, None);

        let (second, _) = shell("read _", &dir);
        live.foreground(second.id());
        assert!(live.look(now + PROBE + SETTLED).stirs);
        assert_eq!(live.cwd.as_deref().map(Path::new), Some(&*dir));
        end(first);
        end(second);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
