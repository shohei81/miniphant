//! A session as a conversation: what its harness wrote into its transcript,
//! as the hub reads it, in one column; and the steps of one alone. The app's
//! field for the agent and what it opens are [`crate::desk::talk`]'s.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::{Rc, Weak};

use gtk::prelude::*;
use gtk::{glib, pango};
use mphant_client::steps;
use mphant_desk::{
    Attachment, Block, Outgoing, Scroll, Step, StepDetail, StepKind, StripPart, Window,
};
use mphant_protocol::{ChatMessage, MessageFile, Role};
use pulldown_cmark::{Event, Parser, Tag, TagEnd};

use crate::desk::icon::{self, Icon};
use crate::desk::steps::{self as step_rows, StepRow};
use crate::desk::tiles;
use crate::l10n::{japanese, tr};
use crate::markdown::{self, LoadImage, Markdown};
use crate::reel::{Content, Reel};
use crate::selecting::{self, Rows, Selecting, Selects, Text};
use crate::widgets;

/// Between what was said and done.
const GAP: i32 = 14;

/// One session's conversation as far as this device has seen it: the end of
/// the hub's history with live messages applied on top, in `seq` order.
#[derive(Default)]
pub struct ChatLog {
    pub messages: Vec<Rc<ChatMessage>>,
    /// False until the conversation arrived, so an empty one is not shown too
    /// early.
    pub loaded: bool,
    pub failure: Option<String>,
    /// The connection the history was asked for on.
    pub generation: u64,
    /// While the history is awaited.
    arrived_while_loading: Option<Vec<Rc<ChatMessage>>>,
    /// What the hub sends again after it had the messages forgotten, until it
    /// is all here.
    again: Option<Again>,
    /// Another one with every change, and of no two logs that say something
    /// the same.
    revision: u64,
}

#[derive(Default)]
struct Again {
    messages: Vec<Rc<ChatMessage>>,
    /// Something came since [`ChatLog::settle`] looked last.
    goes_on: bool,
}

/// What the desk was told of a conversation last.
#[derive(Default)]
pub struct Told {
    messages: Vec<Rc<ChatMessage>>,
    /// Its last turn went on.
    pub running: bool,
}

thread_local! {
    /// The last [`ChatLog::revision`] there was.
    static REVISIONS: Cell<u64> = const { Cell::new(0) };
}

impl ChatLog {
    /// The history was asked for on this connection.
    pub fn loading(generation: u64) -> Self {
        Self {
            generation,
            arrived_while_loading: Some(Vec::new()),
            ..Self::default()
        }
    }

    fn change(&mut self) {
        REVISIONS.set(REVISIONS.get() + 1);
        self.revision = REVISIONS.get();
    }

    /// A live message: new, or in place of the one with its number. True when
    /// what is on show is another now.
    pub fn apply(&mut self, message: ChatMessage) -> bool {
        let message = Rc::new(message);
        if let Some(arrived) = &mut self.arrived_while_loading {
            arrived.push(message.clone());
        }
        if let Some(again) = &mut self.again {
            again.goes_on = true;
            put(&mut again.messages, message);
            return false;
        }
        self.change();
        put(&mut self.messages, message);
        true
    }

    /// The messages are to be forgotten, and a history that is still on its
    /// way with them. Those that stay in the conversation arrive again one by
    /// one, so the old ones are on show until they are in. True when
    /// [`settle`](Self::settle) is to be called from now on.
    pub fn clear(&mut self) -> bool {
        self.arrived_while_loading = None;
        if let Some(again) = &mut self.again {
            again.messages.clear();
            again.goes_on = true;
            return false;
        }
        self.again = Some(Again::default());
        true
    }

    /// Shows what came again, unless something has since the last call: then
    /// it is false, and there may be more.
    pub fn settle(&mut self) -> bool {
        if let Some(again) = &mut self.again
            && std::mem::take(&mut again.goes_on)
        {
            return false;
        }
        if let Some(again) = self.again.take() {
            self.change();
            self.messages = again.messages;
            self.loaded = true;
        }
        true
    }

    pub fn finish_loading(&mut self, history: Vec<ChatMessage>) {
        let Some(arrived) = self.arrived_while_loading.take() else {
            return;
        };
        self.change();
        self.messages = history.into_iter().map(Rc::new).collect();
        // A live message may be older than the history that crossed it on
        // the way; it must not take back text the history already has.
        for message in arrived {
            let stale = self
                .messages
                .iter()
                .find(|m| m.seq == message.seq)
                .is_some_and(|known| {
                    (known.done && !message.done)
                        || (known.done == message.done && known.text.len() > message.text.len())
                });
            if !stale {
                put(&mut self.messages, message);
            }
        }
        self.loaded = true;
        self.failure = None;
    }

    pub fn fail_loading(&mut self, reason: String) {
        self.change();
        self.arrived_while_loading = None;
        self.failure = Some(reason);
    }

    /// The conversation as the desk's cursor walks through it, where the desk
    /// was `told` of it: how many of those blocks are still right, from the
    /// start, and all that follow them now. None when nothing is another.
    /// `running`: its last turn goes on.
    pub fn tell(&self, told: &mut Told, running: bool) -> Option<(usize, Vec<Block>)> {
        let (same, more) = {
            let known = entries(&told.messages, told.running);
            let entries = entries(&self.messages, running);
            let both = entries.iter().zip(&known);
            let same = both.take_while(|(entry, known)| entry == known).count();
            let is_told = same == entries.len() && same == known.len();
            let more = || (same, entries[same..].iter().map(Entry::block).collect());
            (
                same_messages(&told.messages, &self.messages),
                (!is_told).then(more),
            )
        };
        told.running = running;
        told.messages.truncate(same);
        told.messages.extend_from_slice(&self.messages[same..]);
        more
    }
}

/// How many of them are the very same, from the first on.
fn same_messages(some: &[Rc<ChatMessage>], others: &[Rc<ChatMessage>]) -> usize {
    let both = some.iter().zip(others);
    both.take_while(|(one, other)| Rc::ptr_eq(one, other))
        .count()
}

/// Puts a message in its place, or in that of the one with its number.
fn put(messages: &mut Vec<Rc<ChatMessage>>, message: Rc<ChatMessage>) {
    let at = messages.partition_point(|m| m.seq < message.seq);
    match messages.get_mut(at) {
        Some(known) if known.seq == message.seq => *known = message,
        _ => messages.insert(at, message),
    }
}

/// When the user said something last. Its number tells less: a hub that
/// reads a transcript again may count from elsewhere in it.
fn last_said(messages: &[Rc<ChatMessage>]) -> Option<i64> {
    let said = messages.iter().rfind(|m| m.role == Role::User);
    said.map(|message| message.at)
}

/// The file a link in a conversation names, relative to the session's folder
/// `cwd`, and the line: `src/main.rs:12`, `/work/src/main.rs#L12`. None for
/// what is no file in it.
pub fn file_link(link: &str, cwd: Option<&str>) -> Option<(String, Option<u32>)> {
    if link.contains("://") || link.starts_with("mailto:") {
        return None;
    }
    let (path, line) = match link.split_once("#L").or_else(|| link.split_once(':')) {
        // A place in the line may follow.
        Some((path, rest)) => (path, rest.split([':', '-']).next()?.parse().ok()),
        None => (link, None),
    };
    let path = match path.strip_prefix('/') {
        Some(_) => path.strip_prefix(cwd?)?.strip_prefix('/')?,
        None => path.trim_start_matches("./"),
    };
    (!path.is_empty() && !path.starts_with('#')).then(|| (path.to_owned(), line))
}

/// The code blocks of a Markdown text, without their fences.
fn code_blocks(markdown: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut open = None;
    for event in Parser::new(markdown) {
        match event {
            Event::Start(Tag::CodeBlock(_)) => open = Some(String::new()),
            Event::Text(text) => {
                if let Some(code) = &mut open {
                    code.push_str(&text);
                }
            }
            Event::End(TagEnd::CodeBlock) => found.extend(open.take()),
            _ => {}
        }
    }
    found
}

/// One thing in the column: a message, or the steps an agent took in a row
/// (`mphant_client::steps`, the rule every app shows a conversation by).
#[derive(PartialEq)]
enum Entry<'a> {
    Message(&'a Rc<ChatMessage>),
    Steps(Steps<'a>),
}

#[derive(PartialEq)]
struct Steps<'a> {
    messages: &'a [Rc<ChatMessage>],
    /// They belong to the turn the agent works on. A step that has no end in
    /// the transcript of another one was stopped.
    runs: bool,
    /// They are done: they fold into one line.
    folds: bool,
    took_ms: Option<u64>,
}

impl Steps<'_> {
    fn taken(&self) -> Vec<Step> {
        self.messages.iter().map(|m| step(m, self.runs)).collect()
    }
}

impl Entry<'_> {
    fn block(&self) -> Block {
        match self {
            Entry::Message(message) => Block {
                seq: message.seq,
                user: message.role == Role::User,
                text: message.text.clone(),
                steps: Vec::new(),
                folds: false,
                took_ms: None,
                files: message.files.iter().map(attachment).collect(),
                code: if message.role == Role::Agent {
                    code_blocks(&message.text)
                } else {
                    Vec::new()
                },
            },
            Entry::Steps(steps) => Block {
                seq: steps.messages[0].seq,
                user: false,
                text: String::new(),
                steps: steps.taken(),
                folds: steps.folds,
                took_ms: steps.took_ms,
                code: Vec::new(),
                files: Vec::new(),
            },
        }
    }

    fn seq(&self) -> u64 {
        match self {
            Entry::Message(message) => message.seq,
            Entry::Steps(steps) => steps.messages[0].seq,
        }
    }
}

fn step(message: &ChatMessage, running: bool) -> Step {
    Step {
        seq: message.seq,
        failed: message.failed,
        running: running && !message.done,
        ..step_of(message.step.clone().unwrap_or_default())
    }
}

/// What a step is, apart from where it stands and how it went.
pub fn step_of(step: mphant_protocol::Step) -> Step {
    use mphant_protocol::StepKind as Kind;
    Step {
        kind: match step.kind {
            Kind::Run => StepKind::Run,
            Kind::Read => StepKind::Read,
            Kind::Edit => StepKind::Edit,
            Kind::Search => StepKind::Search,
            Kind::Web => StepKind::Web,
            Kind::Agent => StepKind::Agent,
            Kind::Plan => StepKind::Plan,
            Kind::Ask => StepKind::Ask,
            Kind::Compact => StepKind::Compact,
            Kind::Tool => StepKind::Tool,
        },
        title: step.title,
        target: step.target,
        added: step.added,
        removed: step.removed,
        took_ms: step.took_ms,
        subagents: step.subagents,
        ..Step::default()
    }
}

fn entries(messages: &[Rc<ChatMessage>], running: bool) -> Vec<Entry<'_>> {
    let lines: Vec<steps::Line> = messages.iter().map(|m| steps::Line::from(&**m)).collect();
    let last_turn = messages.iter().rposition(|m| m.role == Role::User);
    steps::blocks(&lines, running)
        .into_iter()
        .map(|block| match block {
            steps::Block::Message(i) => Entry::Message(&messages[i]),
            steps::Block::Steps { start, end } => Entry::Steps(Steps {
                messages: &messages[start..end],
                runs: running && last_turn.is_none_or(|said| start > said),
                folds: false,
                took_ms: None,
            }),
            steps::Block::Folded {
                start,
                end,
                seconds,
                ..
            } => {
                let messages = &messages[start..end];
                // The transcript's clock has whole seconds; what the steps
                // themselves say is finer.
                let took: Option<u64> = messages
                    .iter()
                    .map(|m| m.step.as_ref().and_then(|step| step.took_ms))
                    .sum();
                Entry::Steps(Steps {
                    messages,
                    runs: false,
                    folds: true,
                    took_ms: if seconds > 0 {
                        Some(seconds * 1000)
                    } else {
                        took
                    },
                })
            }
        })
        .collect()
}

/// What the user said, over the steps that came of it.
#[derive(Clone, PartialEq)]
struct Turn {
    /// The number of the first of them.
    steps: u64,
    message: Rc<ChatMessage>,
    count: usize,
    took_ms: Option<u64>,
    runs: bool,
}

impl Turn {
    fn said(&self) -> String {
        let words: Vec<&str> = self.message.text.split_whitespace().collect();
        words.join(" ")
    }

    /// `10:42 · 7 steps · 1 min 12 s`.
    fn detail(&self) -> String {
        let count = self.count;
        let counted = tr(
            format!("{count} step{}", if count == 1 { "" } else { "s" }),
            format!("{count}ステップ"),
        );
        let how = if self.runs {
            Some(tr("running", "実行中").to_owned())
        } else {
            let took = self.took_ms;
            took.map(|took| mphant_desk::steps::duration(took, japanese()))
        };
        let when = glib::DateTime::from_unix_local(self.message.at)
            .and_then(|time| time.format("%H:%M"))
            .map(String::from)
            .ok();
        let parts: Vec<String> = [when, Some(counted), how].into_iter().flatten().collect();
        parts.join(" · ")
    }
}

fn turns(entries: &[Entry], running: bool) -> Vec<Turn> {
    let is_said = |entry: &&Entry| matches!(entry, Entry::Message(m) if m.role == Role::User);
    let mut turns = Vec::new();
    let mut at = 0;
    while at < entries.len() {
        let after = entries[at + 1..].iter().position(|entry| is_said(&entry));
        let end = after.map_or(entries.len(), |after| at + 1 + after);
        let steps: Vec<&Steps> = entries[at..end]
            .iter()
            .filter_map(|entry| match entry {
                Entry::Steps(steps) => Some(steps),
                Entry::Message(_) => None,
            })
            .collect();
        if let (Entry::Message(said), Some(first)) = (&entries[at], steps.first())
            && said.role == Role::User
        {
            turns.push(Turn {
                steps: first.messages[0].seq,
                message: Rc::clone(said),
                count: steps.iter().map(|steps| steps.messages.len()).sum(),
                took_ms: steps.iter().map(|steps| steps.took_ms).sum(),
                runs: running && end == entries.len(),
            });
        }
        at = end;
    }
    turns
}

/// One row of the column.
#[derive(PartialEq)]
struct Row {
    /// The number of the block it belongs to.
    block: u64,
    gap: i32,
    kind: Kind,
}

#[derive(PartialEq)]
enum Kind {
    Message(Rc<ChatMessage>),
    /// Over the steps of a turn, where they stand alone.
    Turn(Turn),
    /// The line that stands for steps that are done, and opens to them.
    Fold {
        steps: Vec<Rc<ChatMessage>>,
        took_ms: Option<u64>,
    },
    Step {
        message: Rc<ChatMessage>,
        /// [`Steps::runs`].
        runs: bool,
        /// What went in and came out stands below it.
        open: bool,
    },
}

/// A [`Row`] as it is to be, before anybody knows whether it is new.
struct Next<'a> {
    block: u64,
    gap: i32,
    kind: NextKind<'a>,
}

enum NextKind<'a> {
    Message(&'a Rc<ChatMessage>),
    Turn(Turn),
    Fold(&'a Steps<'a>),
    Step(&'a Rc<ChatMessage>, bool, bool),
}

impl Next<'_> {
    fn is(&self, row: &Row) -> bool {
        let same = match (&self.kind, &row.kind) {
            (NextKind::Message(new), Kind::Message(old)) => *new == old,
            (NextKind::Turn(new), Kind::Turn(old)) => new == old,
            (NextKind::Fold(new), Kind::Fold { steps, took_ms }) => {
                new.took_ms == *took_ms && new.messages == steps
            }
            (
                NextKind::Step(new, now_runs, opens),
                Kind::Step {
                    message,
                    runs,
                    open,
                },
            ) => *new == message && now_runs == runs && opens == open,
            _ => false,
        };
        same && self.block == row.block && self.gap == row.gap
    }

    fn row(self) -> Row {
        Row {
            block: self.block,
            gap: self.gap,
            kind: match self.kind {
                NextKind::Message(message) => Kind::Message(message.clone()),
                NextKind::Turn(turn) => Kind::Turn(turn),
                NextKind::Fold(steps) => Kind::Fold {
                    steps: steps.messages.to_vec(),
                    took_ms: steps.took_ms,
                },
                NextKind::Step(message, runs, open) => Kind::Step {
                    message: message.clone(),
                    runs,
                    open,
                },
            },
        }
    }
}

/// A row's widget: what is in it, with room for the cursor's mark around it.
struct Made {
    block: gtk::Widget,
    body: Body,
}

enum Body {
    Plain,
    /// It grows in place while the agent writes it.
    Reply(Markdown),
    Turn {
        said: gtk::Label,
        detail: gtk::Label,
    },
    Fold(Fold),
    Step(Box<RefCell<StepRow>>),
}

impl Row {
    /// Where the cursor can be: a block or a step, by its number, and whether
    /// it is a step.
    fn spot(&self) -> Option<(u64, bool)> {
        match &self.kind {
            Kind::Message(_) | Kind::Fold { .. } => Some((self.block, false)),
            Kind::Step { message, .. } => Some((message.seq, true)),
            Kind::Turn(_) => None,
        }
    }

    fn seq(&self) -> Option<u64> {
        self.spot().map(|(seq, _)| seq)
    }

    /// Whether it says all that it will.
    fn is_whole(&self) -> bool {
        !matches!(&self.kind, Kind::Message(message) if !message.done)
    }

    /// As it is read out when the cursor comes to it.
    fn spoken(&self, agent: &str, is_open: bool) -> String {
        match &self.kind {
            Kind::Message(message) => {
                let text = match message.role {
                    Role::Agent => markdown::spoken(&message.text),
                    _ => message.text.clone(),
                };
                let files = message.files.iter().map(|file| file.name.clone());
                let said = files.chain([text]).filter(|part| !part.is_empty());
                let said = said.collect::<Vec<_>>().join("\n");
                match who(message.role, agent) {
                    who if said.is_empty() => who.to_owned(),
                    who => format!("{who}: {said}"),
                }
            }
            Kind::Turn(turn) => turn.said(),
            Kind::Fold { steps, took_ms } => {
                let state = if is_open {
                    tr("open", "展開中")
                } else {
                    tr("folded", "折りたたみ中")
                };
                format!("{}, {state}", summary(steps, *took_ms))
            }
            Kind::Step { message, runs, .. } => step_rows::spoken(&step(message, *runs)),
        }
    }
}

/// Whose words a message is.
fn who(role: Role, agent: &str) -> &str {
    match role {
        Role::User => tr("You", "あなた"),
        Role::Problem => tr("Error", "エラー"),
        Role::Stopped => tr("Stopped", "停止しました"),
        Role::Agent | Role::Action => agent,
    }
}

/// Steps that are done in one line: `Read 2 files, ran 3 commands · 18 s`.
fn summary(steps: &[Rc<ChatMessage>], took_ms: Option<u64>) -> String {
    let steps: Vec<Step> = steps.iter().map(|m| step(m, false)).collect();
    mphant_desk::steps::summary(&steps, took_ms, japanese())
}

impl Content for Row {
    /// The number of the block or the step, and which of its rows this is.
    type Key = Key;
    type Made = Made;

    fn key(&self) -> Key {
        match &self.kind {
            Kind::Message(_) => (self.block, 0),
            Kind::Turn(_) => (self.block, 1),
            Kind::Fold { .. } => (self.block, 2),
            Kind::Step { message, .. } => (message.seq, 3),
        }
    }

    fn gap(&self) -> i32 {
        self.gap
    }

    fn guess(&self, width: i32) -> i32 {
        const LINE: i32 = 22;
        match &self.kind {
            Kind::Message(message) => {
                let line = (width / 8).max(1) as usize;
                let rows = message.text.lines().map(|text| text.len() / line + 1);
                rows.sum::<usize>() as i32 * LINE
            }
            _ => LINE,
        }
    }

    fn alike(&self) -> Option<u8> {
        match &self.kind {
            Kind::Message(_) | Kind::Step { open: true, .. } => None,
            _ => Some(self.key().1),
        }
    }

    fn widget(made: &Made) -> &gtk::Widget {
        &made.block
    }

    fn adopt(&self, old: &Self, made: &Made) -> bool {
        match (&self.kind, &made.body) {
            (Kind::Message(message), Body::Reply(reply)) if message.role == Role::Agent => {
                reply.set_source(&message.text);
            }
            (Kind::Message(_), _) => return self.kind == old.kind,
            (Kind::Turn(turn), Body::Turn { said, detail }) => {
                said.set_text(&turn.said());
                detail.set_text(&turn.detail());
            }
            (Kind::Fold { steps, took_ms }, Body::Fold(fold)) => fold.say(steps, *took_ms),
            (Kind::Step { message, runs, .. }, Body::Step(row)) => {
                row.borrow_mut().show(&step(message, *runs));
            }
            _ => return false,
        }
        true
    }

    fn stays(made: &Made) -> bool {
        matches!(&made.body, Body::Reply(reply) if reply.has_pictures())
            || widgets::has_selection(&made.block)
    }
}

/// Something the user did in a conversation.
pub enum Act<'a> {
    /// Clicked on a block, or on the line that stands for its steps.
    Block { seq: u64, fold: bool },
    /// Clicked on a step.
    Step(u64),
    /// Clicked on its way to the subagents it started.
    Follow(u64),
    /// Clicked on a link, as it is written.
    Link(&'a str),
    /// Clicked on a file that was sent, by its path.
    File(String),
    /// Wants a message back that waits to be sent, by its key.
    TakeBack(u64),
    /// Scrolled: the block or the step that is in the middle now.
    Middle(u64),
    /// Selected this text with the pointer, up to that block or step.
    Select { seq: u64, text: String },
    /// Came to something a screen reader is to say, or it is new there.
    Say(&'a str),
}

type Acts = Rc<dyn Fn(Act<'_>)>;

/// Where a conversation's pictures come from.
pub struct Images {
    /// Those a reply shows.
    pub whole: LoadImage,
    /// Those that were sent, as tiles.
    pub small: LoadImage,
}

pub struct Conversation {
    pub root: gtk::ScrolledWindow,
    /// Shows the steps alone, all of them.
    only_steps: bool,
    rows: Rc<Reel<Row>>,
    note: gtk::Box,
    /// Below them, what was sent and is not in the conversation yet.
    outgoing: gtk::Box,
    sent: RefCell<Vec<Outgoing>>,
    /// What `rows` were made from: the log's revision, and whether its last
    /// turn went on.
    log: Cell<Option<(u64, bool)>>,
    marks: RefCell<Marks>,
    images: Images,
    /// [`last_said`] of what is on show.
    said: Cell<Option<i64>>,
    /// What [`Act::Middle`] named last, until something else is drawn.
    told: Cell<Option<u64>>,
    acts: Acts,
    /// To bring into view once there are messages.
    wanted: Cell<Option<u64>>,
    /// The session, and the agent, as they are called.
    name: RefCell<String>,
    agent: RefCell<String>,
    /// The cursor came to something a screen reader has not said yet.
    unsaid: Cell<bool>,
    selecting: Selecting<Key>,
    /// The desk knows of what is selected.
    selects: Cell<bool>,
}

/// The number of the block or the step, and which of its rows this is.
type Key = (u64, u8);

/// What is on its way stands after everything else.
const ON_ITS_WAY: Key = (u64::MAX, 0);

impl Selects for Conversation {
    type Key = Key;

    fn selecting(&self) -> &Selecting<Key> {
        &self.selecting
    }

    fn root(&self) -> &gtk::ScrolledWindow {
        &self.root
    }

    fn roll(&self) -> &gtk::Widget {
        self.rows.roll.upcast_ref()
    }

    fn rows(&self) -> Rows<Key> {
        let mut rows = Vec::new();
        self.rows.each(|row, made| {
            let parts = match (made, &row.kind) {
                (
                    Some(Made {
                        body: Body::Reply(reply),
                        ..
                    }),
                    _,
                ) => reply.texts("\n\n"),
                (Some(made), _) => texts_in(&made.block),
                (None, Kind::Message(message)) if message.role != Role::Stopped => {
                    vec![selecting::Part::Source(message.text.clone())]
                }
                (None, _) => Vec::new(),
            };
            rows.push((row.key(), parts));
        });
        rows.push((ON_ITS_WAY, texts_in(self.outgoing.upcast_ref())));
        rows
    }

    fn scroll_by(&self, by: f64) -> bool {
        self.rows.scroll(by)
    }

    fn hold(&self) {
        self.rows.stay();
    }

    fn selected(&self, text: String, (seq, _): Key) {
        self.selects.set(true);
        (self.acts)(Act::Select { seq, text });
    }
}

/// The texts of a row that is no reply: each on lines of its own.
fn texts_in(widget: &gtk::Widget) -> Vec<selecting::Part> {
    let labels = selecting::labels(widget).into_iter().enumerate();
    let texts = labels.map(|(index, label)| Text {
        label,
        gap: if index == 0 { "\n\n" } else { "\n" }.to_owned(),
        mark: String::new(),
    });
    texts.map(selecting::Part::Text).collect()
}

/// What the desk adds to what was said: where its cursor is and what is open.
#[derive(Default)]
struct Marks {
    /// The cursor is drawn.
    shows: bool,
    reading: bool,
    /// The block and the step of it the desk's cursor is on.
    cursor: (Option<u64>, Option<u64>),
    unfolded: Vec<u64>,
    opened: Vec<u64>,
    whole: Vec<u64>,
    /// Below each of the opened steps.
    details: Vec<Option<StepDetail>>,
}

impl Marks {
    fn new<'a>(
        window: &Window,
        reading: bool,
        detail: &dyn Fn(u64) -> Option<&'a StepDetail>,
    ) -> Self {
        let details = window.opened.iter().map(|step| detail(*step).cloned());
        Self {
            shows: window.marked,
            reading,
            cursor: (window.block, window.step),
            unfolded: window.unfolded.clone(),
            opened: window.opened.clone(),
            whole: window.whole.clone(),
            details: details.collect(),
        }
    }

    /// Whether they are these.
    fn are<'a>(
        &self,
        window: &Window,
        reading: bool,
        detail: &dyn Fn(u64) -> Option<&'a StepDetail>,
    ) -> bool {
        let mut below = self.opened.iter().zip(&self.details);
        self.shows == window.marked
            && self.reading == reading
            && self.cursor == (window.block, window.step)
            && self.unfolded == window.unfolded
            && self.opened == window.opened
            && self.whole == window.whole
            && below.all(|(step, known)| known.as_ref() == detail(*step))
    }

    /// What stands below a step that is open, and whether all of it does.
    fn below(&self, step: u64) -> Option<(Option<&StepDetail>, bool)> {
        let at = self.opened.iter().position(|opened| *opened == step)?;
        Some((self.details[at].as_ref(), self.whole.contains(&step)))
    }
}

impl Conversation {
    pub fn new(images: Images, only_steps: bool, acts: impl Fn(Act<'_>) + 'static) -> Rc<Self> {
        let note = widgets::vbox(0);
        note.set_margin_bottom(GAP);
        let outgoing = widgets::vbox(GAP);
        outgoing.set_margin_top(GAP);
        outgoing.set_visible(false);
        let view = Rc::new_cyclic(|view: &Weak<Self>| {
            let (makes, moves) = (view.clone(), view.clone());
            let ends = [note.clone().upcast(), outgoing.clone().upcast()];
            let rows = Reel::new(
                if only_steps {
                    gtk::AccessibleRole::List
                } else {
                    gtk::AccessibleRole::Log
                },
                ends,
                [if only_steps { 20 } else { 16 }, 16],
                // The newest message is beside the field, also in a short one.
                !only_steps,
                move |row| {
                    let view = makes.upgrade().expect("its rows go with it");
                    view.make(row)
                },
                move || {
                    if let Some(view) = moves.upgrade()
                        && let Some(seq) = view.middle()
                        && view.told.replace(Some(seq)) != Some(seq)
                    {
                        (view.acts)(Act::Middle(seq));
                    }
                },
            );
            rows.root.add_css_class("conversation");
            Self {
                root: rows.root.clone(),
                only_steps,
                rows,
                note,
                outgoing,
                sent: RefCell::default(),
                log: Cell::new(None),
                marks: RefCell::default(),
                images,
                said: Cell::new(None),
                told: Cell::new(None),
                acts: Rc::new(acts),
                wanted: Cell::new(None),
                name: RefCell::default(),
                agent: RefCell::new(tr("Agent", "エージェント").to_owned()),
                unsaid: Cell::new(false),
                selecting: Selecting::default(),
                selects: Cell::new(false),
            }
        });
        selecting::watch(&view);
        let weak = Rc::downgrade(&view);
        view.rows.draw_over(move |snapshot| {
            if let Some(view) = weak.upgrade() {
                selecting::draw(&*view, snapshot);
            }
        });
        view
    }

    /// What has the keyboard while it is read.
    pub fn reader(&self) -> &gtk::Widget {
        self.rows.roll.upcast_ref()
    }

    /// Whose conversation it is, for a screen reader.
    pub fn set_name(&self, session: &str) {
        if *self.name.borrow() == session {
            return;
        }
        self.name.replace(session.to_owned());
        let name = if self.only_steps {
            tr(format!("Steps: {session}"), format!("手順: {session}"))
        } else {
            tr(
                format!("Conversation: {session}"),
                format!("会話: {session}"),
            )
        };
        let roll = &self.rows.roll;
        roll.update_property(&[gtk::accessible::Property::Label(&name)]);
    }

    /// Draws the conversation, with the desk's cursor and folds. `reading`:
    /// it has the keyboard. `detail` answers for a step's input and output.
    /// This is called with every key and every word: where nothing here is
    /// another, no message is gone over.
    pub fn show<'a>(
        self: &Rc<Self>,
        log: &ChatLog,
        running: bool,
        window: &Window,
        reading: bool,
        detail: &dyn Fn(u64) -> Option<&'a StepDetail>,
    ) {
        if *self.sent.borrow() != window.outgoing {
            self.show_outgoing(&window.outgoing);
        }
        if self.selects.replace(window.selects) && !window.selects && !self.selecting.is_dragging()
        {
            // It was copied, or dropped.
            selecting::clear(&**self);
        }
        let now = Some((log.revision, running));
        let is_new = self.log.replace(now) != now;
        if !is_new && self.marks.borrow().are(window, reading, detail) {
            return;
        }
        let strip = window.composer.iter().flat_map(|composer| &composer.strip);
        if let Some(agent) = strip.into_iter().find(|item| item.part == StripPart::Agent) {
            self.agent.replace(agent.text.clone());
        }
        let marks = Marks::new(window, reading, detail);
        let before = self.marks.replace(marks);
        // Who reads something further up stays there while more comes, and
        // while something opens.
        if reading && self.cursor().is_some_and(|at| at + 1 < self.rows.len()) {
            self.rows.stay();
        }
        // What stands below the step under the cursor is another: it is
        // looked at.
        let reveals = {
            let marks = self.marks.borrow();
            let step = marks.cursor.1.filter(|_| marks.shows);
            step.filter(|step| marks.below(*step) != before.below(*step))
        };
        if is_new || before.unfolded != window.unfolded || before.opened != window.opened {
            self.show_rows(log, running, window);
        }
        self.rows.each_made(|row, made| self.mark(row, made));
        self.told.set(None);
        let said = last_said(&log.messages);
        let said_before = self.said.replace(said);
        // Nobody wants what is selected to go away.
        if said_before != said && !self.selecting.has_any() {
            // What comes of it is at the end.
            self.to_end(said_before.is_some());
        }
        self.speak(&before, is_new);
        if let Some(step) = reveals.or(self.wanted.take()) {
            self.reveal(step);
        }
    }

    /// Has a screen reader say what the cursor came to, and what opened there:
    /// each once. Where it came by itself, with what is new, an answer is said
    /// when all of it is there, not with each word.
    fn speak(&self, before: &Marks, is_new: bool) {
        let marks = self.marks.borrow();
        if !marks.reading {
            return self.unsaid.set(false);
        }
        let (block, step) = marks.cursor;
        let is_open = |marks: &Marks| block.is_some_and(|block| marks.unfolded.contains(&block));
        let below = step.and_then(|step| marks.below(step));
        let was_below = step.and_then(|step| before.below(step));
        if !before.reading
            || before.cursor != marks.cursor
            || step.is_none() && is_open(before) != is_open(&marks)
            || was_below.is_some() && below.is_none()
        {
            self.unsaid.set(true);
        }
        let Some(at) = self.cursor() else { return };
        let mut words = Vec::new();
        if self.unsaid.get() && (!is_new || self.rows.get(at, Row::is_whole) == Some(true)) {
            self.unsaid.set(false);
            let agent = self.agent.borrow();
            let row = self.rows.get(at, |row| row.spoken(&agent, is_open(&marks)));
            words.extend(row);
        }
        if let Some((Some(detail), is_whole)) = below
            && (was_below != below || !words.is_empty())
        {
            let kind = self.rows.get(at, |row| match &row.kind {
                Kind::Step { message, runs, .. } => self::step(message, *runs).kind,
                _ => StepKind::default(),
            });
            words.extend(kind.map(|kind| step_rows::spoken_below(kind, detail, is_whole)));
        }
        if !words.is_empty() {
            (self.acts)(Act::Say(&words.join("\n")));
        }
    }

    /// Draws what was sent and is not in the conversation yet.
    fn show_outgoing(self: &Rc<Self>, sent: &[Outgoing]) {
        widgets::clear(&self.outgoing);
        for one in sent {
            let block = article(4, who(Role::User, ""));
            block.add_css_class("block");
            block.append(&self.said(&one.text, &one.files));
            if one.waits {
                let line = widgets::hbox(6);
                line.add_css_class("detail");
                line.set_halign(gtk::Align::End);
                line.append(&Icon::new("clock", 14));
                let words = tr("Sends once connected", "接続したら送信");
                line.append(&widgets::label(words, &[]));
                let words = tr("Put back into the message", "入力欄に戻す");
                let back = widgets::icon_button("undo-2", words);
                back.set_focusable(false);
                let (key, acts) = (one.key, self.acts.clone());
                back.connect_clicked(move |_| acts(Act::TakeBack(key)));
                line.append(&back);
                block.append(&line);
            }
            self.outgoing.append(&block);
        }
        self.outgoing.set_visible(!sent.is_empty());
        self.sent.replace(sent.to_vec());
        if !sent.is_empty() {
            // What was just sent is looked at, wherever one was.
            self.to_end(self.log.get().is_some());
        }
    }

    /// Goes to the end by itself. `leads`: the desk's cursor comes along.
    fn to_end(self: &Rc<Self>, leads: bool) {
        self.rows.to_end();
        if !leads {
            return;
        }
        let weak = Rc::downgrade(self);
        // The desk is at work while it is drawn.
        glib::idle_add_local_full(glib::Priority::HIGH, move || {
            if let Some(view) = weak.upgrade()
                && let Some(last) = view.rows.len().checked_sub(1)
                && let Some(seq) = view.rows.rfind_map(last, Row::seq)
            {
                (view.acts)(Act::Middle(seq));
            }
            glib::ControlFlow::Break
        });
    }

    /// Finds out what the rows are now, and changes those that are others.
    fn show_rows(&self, log: &ChatLog, running: bool, window: &Window) {
        let mut entries = entries(&log.messages, running);
        let mut turns = Vec::new();
        if self.only_steps {
            turns = self::turns(&entries, running);
            entries.retain(|entry| matches!(entry, Entry::Steps(_)));
        }
        self.show_note(log, entries.is_empty());
        let unfolded: HashSet<u64> = window.unfolded.iter().copied().collect();
        let mut turns = turns.into_iter().peekable();
        let mut after_steps = false;
        let mut next = entries
            .iter()
            .flat_map(|entry| {
                let block = entry.seq();
                let is_steps = matches!(entry, Entry::Steps(_));
                let joins = std::mem::replace(&mut after_steps, is_steps) && is_steps;
                let gap = if joins && !self.only_steps { 4 } else { GAP };
                let turn = turns.next_if(|turn| turn.steps == block);
                let (line, steps) = match entry {
                    Entry::Message(message) => (Some(NextKind::Message(message)), None),
                    Entry::Steps(steps) => {
                        let folds = steps.folds && !self.only_steps;
                        let is_open = !folds || unfolded.contains(&block);
                        let line = folds.then_some(NextKind::Fold(steps));
                        (line, is_open.then_some(steps))
                    }
                };
                let heads = turn.map(NextKind::Turn).into_iter().chain(line);
                let has_head = steps.is_some() && heads.size_hint().0 > 0;
                let heads = heads.map(move |kind| (kind, gap));
                let steps = steps.into_iter().flat_map(move |steps| {
                    let first = if has_head { 6 } else { gap };
                    let gaps = std::iter::once(first).chain(std::iter::repeat(0));
                    steps.messages.iter().zip(gaps).map(move |(message, gap)| {
                        let open = window.opened.contains(&message.seq);
                        (NextKind::Step(message, steps.runs, open), gap)
                    })
                });
                heads
                    .chain(steps)
                    .map(move |(kind, gap)| Next { block, gap, kind })
            })
            .peekable();
        // A conversation grows at its end, and unfolds in the middle.
        let same = self.rows.same_until(&mut next, Next::is);
        let mut fresh: Vec<Next> = next.collect();
        let after = self.rows.same_after(same, &fresh, Next::is);
        fresh.truncate(fresh.len() - after);
        let gone = self.rows.len() - same - after;
        if gone > 0 || !fresh.is_empty() {
            let fresh = fresh.into_iter().map(Next::row).collect();
            self.rows.splice(same, gone, fresh);
        }
    }

    /// Draws the desk's cursor on a row, and what is folded and open.
    fn mark(&self, row: &Row, made: &Made) {
        let marks = self.marks.borrow();
        let here = marks.shows && marks.cursor.0 == Some(row.block);
        let step = marks.cursor.1.filter(|_| here);
        match (&made.body, &row.kind) {
            (Body::Plain | Body::Reply(_), _) => widgets::choose(&made.block, &made.block, here),
            (Body::Fold(fold), _) => {
                widgets::choose(&fold.line, &fold.line, here && step.is_none());
                fold.open(marks.unfolded.contains(&row.block));
            }
            (Body::Step(view), Kind::Step { message, .. }) => {
                let seq = message.seq;
                let below = marks.below(seq);
                view.borrow_mut().mark(step == Some(seq), below);
            }
            _ => {}
        }
    }

    fn show_note(&self, log: &ChatLog, is_empty: bool) {
        widgets::clear(&self.note);
        if let Some(why) = &log.failure {
            self.note.append(&widgets::error_line(why));
        } else if !log.loaded {
            self.note.append(&widgets::loading_line(tr(
                "Reading the conversation",
                "会話を読み込んでいます",
            )));
        } else if self.only_steps && is_empty {
            self.note
                .append(&widgets::label(tr("No steps", "手順なし"), &["detail"]));
        }
        self.note.set_visible(self.note.first_child().is_some());
    }

    fn make(&self, row: &Row) -> Made {
        let seq = row.block;
        let block = match &row.kind {
            Kind::Message(message) => article(0, who(message.role, &self.agent.borrow())),
            _ => widgets::vbox(0),
        };
        let (widget, body): (gtk::Widget, Body) = match &row.kind {
            Kind::Message(message) => self.draw_message(message),
            Kind::Turn(turn) => {
                let line = widgets::hbox(8);
                line.add_css_class("turn");
                let said = widgets::label(&turn.said(), &["turn-said"]);
                said.set_accessible_role(gtk::AccessibleRole::Heading);
                said.set_ellipsize(pango::EllipsizeMode::End);
                said.set_hexpand(true);
                line.append(&said);
                let detail = widgets::label(&turn.detail(), &["quiet"]);
                line.append(&detail);
                (line.upcast(), Body::Turn { said, detail })
            }
            Kind::Fold { steps, took_ms } => {
                let fold = Fold::new(seq, &self.acts);
                fold.say(steps, *took_ms);
                (fold.line.clone().upcast(), Body::Fold(fold))
            }
            Kind::Step { message, runs, .. } => {
                let (press, follow, link) =
                    (self.acts.clone(), self.acts.clone(), self.acts.clone());
                let row = StepRow::new(
                    move |step| press(Act::Step(step)),
                    move |step| follow(Act::Follow(step)),
                    move |address| link(Act::Link(address)),
                    &step(message, *runs),
                );
                (row.root.clone().upcast(), Body::Step(Box::new(row.into())))
            }
        };
        block.add_css_class("block");
        block.append(&widget);
        let click = gtk::GestureClick::new();
        let acts = self.acts.clone();
        click.connect_released(move |_, _, _, _| acts(Act::Block { seq, fold: false }));
        block.add_controller(click);
        let block = block.upcast();
        let made = Made { block, body };
        self.mark(row, &made);
        made
    }

    fn draw_message(&self, message: &ChatMessage) -> (gtk::Widget, Body) {
        let widget = match message.role {
            Role::User => {
                let files: Vec<Attachment> = message.files.iter().map(attachment).collect();
                self.said(&message.text, &files).upcast()
            }
            Role::Agent => {
                let reply = Markdown::new(self.images.whole.clone());
                let acts = self.acts.clone();
                reply.on_link(move |link| acts(Act::Link(link)));
                reply.set_source(&message.text);
                return (self.with_copy(&reply).upcast(), Body::Reply(reply));
            }
            // Every action is a step.
            Role::Action | Role::Problem => {
                let line = widgets::hbox(8);
                line.add_css_class("problem");
                let icon = Icon::new("circle-alert", icon::SMALL);
                icon.set_valign(gtk::Align::Start);
                line.append(&icon);
                line.append(&widgets::text(&message.text, &["chat"]));
                line.upcast()
            }
            Role::Stopped => {
                let line = widgets::hbox(8);
                line.add_css_class("stopped");
                line.append(&Icon::new("circle-stop", icon::SMALL));
                line.append(&widgets::label(tr("Stopped", "停止しました"), &[]));
                line.upcast()
            }
        };
        (widget, Body::Plain)
    }

    /// Your message at the right, the files that went with it over it.
    fn said(&self, text: &str, files: &[Attachment]) -> gtk::Box {
        if files.is_empty() {
            return bubble(text);
        }
        let both = widgets::vbox(6);
        let paths: Vec<String> = files.iter().map(|file| file.path.clone()).collect();
        let acts = self.acts.clone();
        let open: tiles::Act = Rc::new(move |at| acts(Act::File(paths[at as usize].clone())));
        let tiles = tiles::view(files, Some(&self.images.small), &open, None);
        tiles.set_align(1.0);
        both.append(&tiles);
        if !text.is_empty() {
            both.append(&bubble(text));
        }
        both
    }

    pub fn scroll(&self, by: Scroll) {
        let by = match by {
            Scroll::Lines(lines) => f64::from(lines) * 22.0,
            Scroll::HalfPages(halves) => f64::from(halves) * self.rows.page() / 2.0,
            // The desk's cursor went there itself.
            Scroll::Top => return self.rows.to_top(),
            Scroll::Bottom => return self.rows.to_end(),
        };
        // At either end only the cursor goes on, a spot at a time.
        if !self.rows.scroll(by)
            && let Some(seq) = self.beside_cursor(by > 0.0)
        {
            self.told.set(Some(seq));
            (self.acts)(Act::Middle(seq));
        }
    }

    /// The row the desk's cursor is on; the last one without one.
    fn cursor(&self) -> Option<usize> {
        let (block, step) = self.marks.borrow().cursor;
        let Some(seq) = step.or(block) else {
            return self.rows.len().checked_sub(1);
        };
        let spot = Some((seq, step.is_some()));
        self.rows.rfind(|row| row.spot() == spot)
    }

    fn beside_cursor(&self, after: bool) -> Option<u64> {
        let at = self.cursor()?;
        if after {
            self.rows.find_map(at + 1, Row::seq)
        } else {
            self.rows.rfind_map(at.checked_sub(1)?, Row::seq)
        }
    }

    /// Brings a block or a step into view, moving as little as it can.
    pub fn reveal(&self, seq: u64) {
        if self.rows.len() == 0 {
            self.wanted.set(Some(seq));
            return;
        }
        // The line over the steps and the first of them have one number; the
        // cursor knows which it is.
        let is = |row: &Row| row.seq() == Some(seq);
        let (_, step) = self.marks.borrow().cursor;
        let spot = Some((seq, step == Some(seq)));
        let at = self.rows.rfind(|row| row.spot() == spot);
        if let Some(at) = at.or_else(|| self.rows.rfind(is)) {
            self.rows.reveal(at);
        }
    }

    /// What is in the middle of what is on show: the last spot that begins
    /// above it.
    fn middle(&self) -> Option<u64> {
        let above = self.rows.rfind_map(self.rows.middle()?, Row::seq);
        above.or_else(|| self.rows.find_map(0, Row::seq))
    }

    /// A reply with its Copy button, drawn only while the pointer is over
    /// the reply: it copies the reply as Markdown.
    fn with_copy(&self, reply: &Markdown) -> gtk::Overlay {
        let block = gtk::Overlay::new();
        block.add_css_class("reply");
        block.set_child(Some(reply));
        let copy = widgets::icon_button("copy", tr("Copy", "コピー"));
        copy.add_css_class("copy");
        copy.set_focusable(false);
        copy.set_halign(gtk::Align::End);
        copy.set_valign(gtk::Align::Start);
        let source = reply.downgrade();
        copy.connect_clicked(move |copy| {
            if let Some(reply) = source.upgrade() {
                copy.clipboard().set_text(&reply.source());
            }
        });
        block.add_overlay(&copy);
        block
    }
}

/// The steps an agent took in a row, as one line that opens to all of them:
/// `Read 2 files, ran 3 commands · 18 s`.
struct Fold {
    line: gtk::Button,
    chevron: Icon,
    summary: gtk::Label,
}

impl Fold {
    fn new(seq: u64, acts: &Acts) -> Self {
        let content = widgets::hbox(6);
        let summary = widgets::label("", &[]);
        summary.set_ellipsize(pango::EllipsizeMode::End);
        content.append(&summary);
        let chevron = Icon::new("chevron-right", 14);
        content.append(&chevron);
        let line = gtk::Button::new();
        line.set_child(Some(&content));
        line.add_css_class("fold");
        line.set_focusable(false);
        let press = acts.clone();
        line.connect_clicked(move |_| press(Act::Block { seq, fold: true }));
        Self {
            line,
            chevron,
            summary,
        }
    }

    fn say(&self, steps: &[Rc<ChatMessage>], took_ms: Option<u64>) {
        let summary = summary(steps, took_ms);
        self.summary.set_text(&summary);
        widgets::name(&self.line, &summary);
    }

    fn open(&self, open: bool) {
        self.chevron.set(if open {
            "chevron-down"
        } else {
            "chevron-right"
        });
        self.line
            .update_state(&[gtk::accessible::State::Expanded(Some(open))]);
    }
}

fn attachment(file: &MessageFile) -> Attachment {
    Attachment {
        name: file.name.clone(),
        path: file.path.clone(),
        // One that is gone can only be named.
        picture: file.picture && file.size.is_some(),
        size: file.size,
    }
}

/// The room of a message, which a screen reader tells from the others by who
/// wrote it.
fn article(spacing: i32, who: &str) -> gtk::Box {
    let article: gtk::Box = glib::Object::builder()
        .property("orientation", gtk::Orientation::Vertical)
        .property("spacing", spacing)
        .property("accessible-role", gtk::AccessibleRole::Article)
        .build();
    article.update_property(&[gtk::accessible::Property::Label(who)]);
    article
}

/// Your message: a fill bubble at the right.
fn bubble(text: &str) -> gtk::Box {
    let label = widgets::text(text, &["chat"]);
    label.set_max_width_chars(64);
    let bubble = widgets::hbox(0);
    bubble.add_css_class("bubble");
    bubble.append(&label);
    bubble.set_halign(gtk::Align::End);
    bubble
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    fn message(seq: u64, role: Role, text: &str) -> ChatMessage {
        ChatMessage {
            seq,
            at: 100 + seq as i64,
            role,
            text: text.into(),
            done: true,
            failed: false,
            step: None,
            files: Vec::new(),
        }
    }

    fn action(seq: u64, kind: mphant_protocol::StepKind, target: &str) -> ChatMessage {
        ChatMessage {
            step: Some(mphant_protocol::Step {
                kind,
                title: "Tool".into(),
                target: Some(target.into()),
                ..mphant_protocol::Step::default()
            }),
            ..message(seq, Role::Action, target)
        }
    }

    fn log(messages: Vec<ChatMessage>) -> ChatLog {
        let mut log = ChatLog::loading(1);
        log.finish_loading(messages);
        log
    }

    /// All of them, for a desk that knows none.
    fn blocks(log: &ChatLog, running: bool) -> Vec<Block> {
        let more = log.tell(&mut Told::default(), running);
        more.map_or_else(Vec::new, |(_, blocks)| blocks)
    }

    #[test]
    fn the_desk_gets_only_what_is_another() {
        use mphant_protocol::StepKind as Kind;
        let mut log = log(vec![
            message(1, Role::User, "Fix it"),
            message(2, Role::Agent, "I look"),
            action(3, Kind::Read, "a.rs"),
        ]);
        let mut told = Told::default();
        assert_eq!(log.tell(&mut told, true), Some((0, blocks(&log, true))));
        assert_eq!(log.tell(&mut told, true), None);
        log.apply(message(4, Role::Agent, "Do"));
        // The step before it folds.
        let (same, more) = log.tell(&mut told, true).unwrap();
        assert_eq!((same, more.len()), (2, 2));
        log.apply(message(4, Role::Agent, "Done"));
        let (same, more) = log.tell(&mut told, true).unwrap();
        assert_eq!((same, more[0].text.as_str()), (3, "Done"));
        // The turn is over, and its latest step folds.
        log.apply(action(5, Kind::Run, "make"));
        log.tell(&mut told, true);
        let known = blocks(&log, true);
        let (same, more) = log.tell(&mut told, false).unwrap();
        let all: Vec<Block> = known[..same].iter().cloned().chain(more).collect();
        assert!(same < known.len());
        assert_eq!(all, blocks(&log, false));
        let log = self::log(Vec::new());
        assert_eq!(log.tell(&mut told, false), Some((0, Vec::new())));
    }

    #[test]
    fn what_comes_again_is_shown_once_it_is_all_there() {
        let mut log = log(vec![
            message(1, Role::User, "Fix it"),
            message(2, Role::Agent, "Done"),
        ]);
        let texts = |log: &ChatLog| -> Vec<String> {
            log.messages.iter().map(|m| m.text.clone()).collect()
        };
        let (revision, said) = (log.revision, last_said(&log.messages));
        assert!(log.clear());
        // The connection was away for a while: the hub counts from elsewhere.
        let first = ChatMessage {
            at: said.unwrap(),
            ..message(7, Role::User, "Fix it")
        };
        assert!(!log.apply(first));
        assert!(!log.settle(), "there may be more");
        assert!(!log.apply(message(8, Role::Agent, "Done")));
        assert!(!log.apply(message(9, Role::Agent, "And more")));
        assert_eq!(texts(&log), ["Fix it", "Done"]);
        assert_eq!(log.revision, revision, "nothing is drawn again");
        assert!(!log.settle());
        assert!(log.settle());
        assert_eq!(texts(&log), ["Fix it", "Done", "And more"]);
        assert_eq!(last_said(&log.messages), said, "nobody said anything");
        // From now on each is shown as it comes.
        assert!(log.apply(message(10, Role::Agent, "Next")));
        assert_eq!(log.messages.len(), 4);
    }

    #[test]
    fn a_conversation_that_is_begun_anew_is_empty() {
        let mut log = log(vec![message(1, Role::User, "Fix it")]);
        assert!(log.clear());
        assert!(!log.clear(), "one is waited for already");
        assert!(!log.settle());
        assert!(log.settle());
        assert!(log.messages.is_empty());
    }

    #[test]
    fn a_history_from_before_a_conversation_began_anew_is_out_of_date() {
        for comes_late in [false, true] {
            let mut log = ChatLog::loading(1);
            log.apply(message(8, Role::Agent, "Old"));
            assert!(log.clear());
            log.apply(message(1, Role::User, "New"));
            if comes_late {
                while !log.settle() {}
            }
            log.finish_loading(vec![message(7, Role::User, "Old")]);
            while !log.settle() {}
            let texts: Vec<_> = log.messages.iter().map(|m| m.text.as_str()).collect();
            assert_eq!(texts, ["New"], "late: {comes_late}");
            assert!(log.loaded);
        }
    }

    /// Until nothing is left to lay out and to measure.
    fn settle() {
        let end = Instant::now() + Duration::from_secs(20);
        let mut quiet = Instant::now();
        while quiet.elapsed() < Duration::from_millis(200) && Instant::now() < end {
            if glib::MainContext::default().iteration(false) {
                quiet = Instant::now();
            }
        }
    }

    #[gtk::test]
    fn scrolling_tells_once_what_is_in_the_middle_now() {
        let nothing: LoadImage = Rc::new(|_, _| ());
        let images = Images {
            whole: nothing.clone(),
            small: nothing,
        };
        let told = Rc::new(RefCell::new(Vec::new()));
        let tells = told.clone();
        let view = Conversation::new(images, false, move |act| {
            if let Act::Middle(seq) = act {
                tells.borrow_mut().push(seq);
            }
        });
        let mut desk = mphant_desk::Desk::new(None).shown().windows.remove(0);
        let log = log((1..=60).map(|n| message(n, Role::User, "Go on")).collect());
        view.show(&log, false, &desk, false, &|_| None);
        let window = gtk::Window::new();
        window.set_default_size(800, 400);
        window.set_child(Some(&view.root));
        window.present();
        let rows = view.root.vadjustment();
        // Once all of them were measured nothing is guessed any more.
        settle();
        // Where the 30th message begins in the middle: all are as tall.
        let begins = 16.0 + 29.0 * (rows.upper() - 32.0 + f64::from(GAP)) / 60.0;
        let middle = begins - rows.page_size() / 2.0;
        for to in [middle, middle + 1.0, middle - 1.0, middle - 2.0, middle] {
            rows.set_value(to);
        }
        assert_eq!(told.take(), [30, 29, 30]);
        // A key took the cursor elsewhere since.
        desk.block = Some(5);
        view.show(&log, false, &desk, false, &|_| None);
        rows.set_value(middle + 1.0);
        assert_eq!(told.take(), [30]);
        rows.set_value(0.0);
        rows.set_value(rows.upper());
        let ends = told.take();
        assert!(ends[0] < 10 && ends[1] > 50, "{ends:?}");
        window.destroy();
    }

    /// A conversation in a window of its own.
    struct Open {
        view: Rc<Conversation>,
        /// [`Act::Middle`].
        told: Rc<Cell<Option<u64>>>,
        /// [`Act::Say`].
        said: Rc<RefCell<Vec<String>>>,
        /// [`Act::Select`].
        selected: Rc<RefCell<Vec<String>>>,
        log: ChatLog,
        desk: Window,
        window: gtk::Window,
    }

    impl Open {
        fn new(messages: Vec<ChatMessage>) -> Self {
            let nothing: LoadImage = Rc::new(|_, _| ());
            let images = Images {
                whole: nothing.clone(),
                small: nothing,
            };
            let told = Rc::new(Cell::new(None));
            let said = Rc::<RefCell<Vec<String>>>::default();
            let selected = Rc::<RefCell<Vec<String>>>::default();
            let (tells, says, selects) = (told.clone(), said.clone(), selected.clone());
            let view = Conversation::new(images, false, move |act| match act {
                Act::Middle(seq) => tells.set(Some(seq)),
                Act::Say(words) => says.borrow_mut().push(words.to_owned()),
                Act::Select { text, .. } => selects.borrow_mut().push(text),
                _ => {}
            });
            let window = gtk::Window::new();
            window.set_default_size(800, 400);
            window.set_child(Some(&view.root));
            let desk = mphant_desk::Desk::new(None).shown().windows.remove(0);
            let open = Self {
                view,
                told,
                said,
                selected,
                log: log(messages),
                desk,
                window,
            };
            open.show();
            open.window.present();
            settle();
            open
        }

        fn show(&self) {
            let reading = self.desk.block.is_some();
            self.view
                .show(&self.log, false, &self.desk, reading, &|_| None);
        }

        /// Goes to a block or a step, as with a key.
        fn go(&mut self, block: u64, step: Option<u64>) {
            (self.desk.block, self.desk.step) = (Some(block), step);
            self.show();
            self.view.reveal(step.unwrap_or(block));
            settle();
        }

        fn labels(&self) -> Vec<gtk::Label> {
            fn into(widget: &gtk::Widget, all: &mut Vec<gtk::Label>) {
                if let Some(label) = widget.downcast_ref::<gtk::Label>() {
                    all.push(label.clone());
                }
                let mut child = widget.first_child();
                while let Some(widget) = child {
                    into(&widget, all);
                    child = widget.next_sibling();
                }
            }
            let mut all = Vec::new();
            into(self.view.root.upcast_ref(), &mut all);
            all
        }

        /// Whether the widgets are in the order one reads them in, which a
        /// screen reader goes by.
        fn is_in_order(&self) -> bool {
            let places: Vec<f32> = (self.labels().iter())
                .filter(|label| label.text().starts_with("Question") && label.is_mapped())
                .filter_map(|label| label.compute_bounds(&self.view.root))
                .map(|bounds| bounds.y())
                .collect();
            places.len() > 1 && places.is_sorted()
        }

        /// Drags from the beginning of one text to the end of another.
        fn drag(&self, from: &str, to: &str) -> String {
            let place = |text: &str| {
                let labels = self.labels().into_iter();
                let mut found = labels.filter(|label| label.text() == text && label.is_mapped());
                let bounds = found.next().expect("it is on show");
                bounds.compute_bounds(&self.view.root).unwrap()
            };
            let (from, to) = (place(from), place(to));
            selecting::press(&self.view, from.x() + 1.0, from.center().y());
            selecting::go_on(&self.view, to.x().into(), to.center().y().into());
            let end = f64::from(to.x() + to.width() + 9.0);
            selecting::go_on(&self.view, end, to.center().y().into());
            selecting::end(&self.view);
            self.selected.borrow().last().cloned().unwrap_or_default()
        }

        /// Where a text is in the window, when it is on show.
        fn place(&self, text: &str) -> Option<f32> {
            let height = self.view.root.height() as f32;
            let labels = self.labels().into_iter();
            labels
                .filter(|label| label.text() == text && label.is_mapped())
                .filter_map(|label| label.compute_bounds(&self.view.root))
                .find(|at| at.y() >= 0.0 && at.y() + at.height() <= height)
                .map(|at| at.y())
        }
    }

    impl Drop for Open {
        fn drop(&mut self) {
            self.window.destroy();
        }
    }

    /// So many turns, each of a question, 40 steps and an answer, whose numbers
    /// begin at 100 for each.
    fn turns_of_steps(count: u64) -> Vec<ChatMessage> {
        let turn = |turn: u64| {
            let first = turn * 100;
            let steps = (1..=40).map(move |n| {
                let target = format!("{turn}-{n}.rs");
                action(first + n, mphant_protocol::StepKind::Read, &target)
            });
            let words = "words that go on below ".repeat(1 + turn as usize % 40);
            let answer = format!("Answer {turn}\n\n{words}\n\n```\ncode {turn}\n```");
            std::iter::once(message(first, Role::User, &format!("Question {turn}")))
                .chain(steps)
                .chain([message(first + 41, Role::Agent, &answer)])
        };
        (1..=count).flat_map(turn).collect()
    }

    #[gtk::test]
    fn a_long_conversation_has_widgets_only_for_what_is_near() {
        let mut open = Open::new(turns_of_steps(250));
        assert!(open.place("code 250").is_some());
        let few = open.labels().len();
        assert!(few < 200, "{few}");
        open.view.scroll(Scroll::Top);
        settle();
        assert!(open.place("Question 1").is_some());
        for by in [1, 1, 1, 1, 1, 1, -1, -1, -1, -1] {
            open.view.scroll(Scroll::HalfPages(by));
            settle();
        }
        assert!(open.is_in_order());
        // All steps are on show, 10000 of them, and one far down is looked for.
        open.desk.unfolded = (1..=250).map(|turn| turn * 100 + 1).collect();
        open.go(12001, Some(12020));
        assert!(open.place("120-20.rs").is_some());
        open.view.scroll(Scroll::HalfPages(-1));
        open.view.scroll(Scroll::HalfPages(1));
        settle();
        assert!(open.place("120-20.rs").is_some());
        open.view.scroll(Scroll::Bottom);
        settle();
        assert!(open.place("code 250").is_some());
        let many = open.labels().len();
        assert!(many < 1000, "{many}");
    }

    #[gtk::test]
    fn what_is_read_stays_in_its_place_while_others_change() {
        let mut open = Open::new(turns_of_steps(60));
        open.go(3000, None);
        let before = open.place("Question 30").expect("it is on show");
        // One above that was never on show turns out to be longer, more comes
        // below, and the steps above open.
        let longer = "a long line\n\n".repeat(30);
        open.log.apply(message(2941, Role::Agent, &longer));
        open.log.apply(message(9000, Role::Agent, "More"));
        open.show();
        settle();
        assert_eq!(open.place("Question 30"), Some(before));
        open.desk.unfolded = vec![2901, 3001];
        open.show();
        settle();
        assert_eq!(open.place("Question 30"), Some(before));
        assert!(open.place("30-1.rs").is_some());
    }

    #[gtk::test]
    fn the_end_stays_on_show_while_an_answer_grows() {
        let mut open = Open::new(turns_of_steps(30));
        let mut text = String::new();
        for line in 0..60 {
            text += &format!("Line {line}\n\n");
            open.log.apply(message(9000, Role::Agent, &text));
            open.show();
        }
        settle();
        assert!(open.place("Line 59").is_some());
        // Somebody reads further up, and what was sent leads to the end again.
        open.view.scroll(Scroll::HalfPages(-2));
        settle();
        assert!(open.place("Line 59").is_none());
        open.log
            .apply(message(9000, Role::Agent, &(text + "Line 60")));
        open.show();
        settle();
        assert!(open.place("Line 60").is_none());
        open.log.apply(message(9001, Role::User, "Go on"));
        open.show();
        settle();
        assert!(open.place("Go on").is_some());
        assert_eq!(open.told.get(), Some(9001), "the cursor came along");
    }

    #[gtk::test]
    fn steps_open_below_their_line_at_the_end_too() {
        let mut open = Open::new(turns_of_steps(60));
        assert_eq!(open.told.get(), None, "a window begins where it was left");
        // The line over the last steps is on show, as is the end.
        open.go(6001, None);
        let line = "Read 40 files · 40 s";
        let before = open.place(line).expect("it is on show");
        open.desk.unfolded = vec![6001];
        open.show();
        settle();
        assert_eq!(open.place(line), Some(before));
        assert!(open.place("60-1.rs").is_some());
    }

    #[gtk::test]
    fn what_is_selected_is_still_so_after_scrolling_away() {
        let open = Open::new(turns_of_steps(60));
        let find = || {
            let mut labels = open.labels().into_iter();
            labels.find(|label| label.text() == "code 60")
        };
        find().expect("it is on show").select_region(0, 4);
        open.view.scroll(Scroll::Top);
        settle();
        assert!(open.place("code 60").is_none());
        let selected = find().and_then(|label| label.selection_bounds());
        assert_eq!(selected, Some((0, 4)));
    }

    #[gtk::test]
    fn a_drag_selects_from_any_text_to_any_other() {
        let answer = "# 結果\n\n原因は**順番**です。\n\n- 一つ目\n  - 入れ子\n- `code`\n\n\
                      | 名前 | 値 |\n| --- | --- |\n| a | 一 |\n\n```\nlet a;\nlet b;\n```\n\n終わり";
        let mut open = Open::new(vec![
            message(1, Role::User, "見て"),
            message(2, Role::Agent, answer),
        ]);
        let all = "見て\n\n結果\n\n原因は順番です。\n\n• 一つ目\n  • 入れ子\n• code\n\n\
                   名前\t値\na\t一\n\nlet a;\nlet b;\n\n終わり";
        assert_eq!(open.drag("見て", "終わり"), all);
        assert_eq!(open.drag("入れ子", "入れ子"), "入れ子", "without its mark");
        // It stays while more is said, which does not lead to the end.
        open.desk.selects = true;
        open.show();
        open.log.apply(message(3, Role::Agent, "More\n\n"));
        open.show();
        settle();
        assert!(open.view.selecting.has_any());
        // It was copied, or the user pressed Esc.
        open.desk.selects = false;
        open.show();
        assert!(!open.view.selecting.has_any());
    }

    #[gtk::test]
    fn a_screen_reader_hears_each_thing_once() {
        let mut open = Open::new(turns_of_steps(3));
        assert_eq!(open.said.take(), [""; 0], "nobody reads it yet");
        open.go(301, None);
        open.show();
        assert_eq!(open.said.take(), ["Read 40 files · 40 s, folded"]);
        open.desk.unfolded = vec![301];
        open.show();
        assert_eq!(open.said.take(), ["Read 40 files · 40 s, open"]);
        open.go(301, Some(302));
        assert_eq!(open.said.take(), ["Tool, 3-2.rs"]);
        // An answer that is written while the cursor is at the end.
        open.go(341, None);
        open.said.take();
        for text in ["I", "I am", "I am **done**"] {
            let mut part = message(400, Role::Agent, text);
            part.done = false;
            open.log.apply(part);
            open.desk.block = Some(400);
            open.show();
        }
        assert_eq!(open.said.take(), [""; 0]);
        open.log.apply(message(400, Role::Agent, "I am **done**."));
        open.show();
        open.show();
        assert_eq!(open.said.take(), ["Agent: I am done."]);
    }

    #[gtk::test]
    fn a_short_conversation_stands_at_the_bottom() {
        let open = Open::new(vec![message(1, Role::User, "Hello")]);
        let at = open.place("Hello").expect("it is on show");
        assert!(at > open.view.root.height() as f32 / 2.0, "{at}");
    }

    #[test]
    fn the_cursor_walks_messages_and_folded_steps() {
        use mphant_protocol::StepKind as Kind;
        let log = log(vec![
            message(1, Role::User, "Fix it"),
            action(2, Kind::Read, "a.rs"),
            action(3, Kind::Edit, "a.rs"),
            message(
                4,
                Role::Agent,
                "Done:\n\n```rust\nfn a() {}\n```\n\nand `b`.",
            ),
        ]);
        let blocks = blocks(&log, false);
        let shape: Vec<_> = blocks.iter().map(|b| (b.seq, b.user, b.folds)).collect();
        assert_eq!(
            shape,
            [(1, true, false), (2, false, true), (4, false, false)]
        );
        let steps: Vec<_> = blocks[1].steps.iter().map(|s| (s.seq, s.kind)).collect();
        assert_eq!(steps, [(2, StepKind::Read), (3, StepKind::Edit)]);
        assert_eq!(
            blocks[1].summary(false),
            "Read 1 file, changed 1 file · 2 s"
        );
        assert_eq!(blocks[2].code, ["fn a() {}\n"]);
        // While the turn runs its latest step stands below the others.
        let shape = |log: &ChatLog| -> Vec<_> {
            let blocks = self::blocks(log, true);
            blocks.iter().map(|b| (b.steps.len(), b.folds)).collect()
        };
        assert_eq!(shape(&log), [(0, false), (2, true), (0, false)]);
        let mut log = log;
        log.messages.truncate(3);
        assert_eq!(shape(&log), [(0, false), (1, true), (1, false)]);
    }

    #[test]
    fn the_steps_of_a_turn_stand_under_what_was_said() {
        use mphant_protocol::StepKind as Kind;
        let log = log(vec![
            action(1, Kind::Read, "before.rs"),
            message(2, Role::User, "Fix\nit"),
            action(3, Kind::Read, "a.rs"),
            message(4, Role::Agent, "Next"),
            action(5, Kind::Run, "make"),
            message(6, Role::User, "Thanks"),
            message(7, Role::User, "And?"),
            action(8, Kind::Run, "ls"),
        ]);
        let entries = entries(&log.messages, true);
        let turns = turns(&entries, true);
        let shown: Vec<_> = turns.iter().map(|t| (t.steps, t.said())).collect();
        assert_eq!(shown, [(3, "Fix it".into()), (8, "And?".into())]);
        let details = [turns[0].detail(), turns[1].detail()];
        assert!(details[0].contains("2 steps"), "{details:?}");
        assert!(details[1].ends_with("running"), "{details:?}");
    }

    #[test]
    fn only_a_working_agents_step_runs() {
        let mut open = action(2, mphant_protocol::StepKind::Run, "sleep 9");
        open.done = false;
        let log = log(vec![message(1, Role::User, "Wait"), open]);
        assert!(blocks(&log, true)[1].steps[0].running);
        // It was stopped, and has no end in the transcript.
        assert!(!blocks(&log, false)[1].steps[0].running);
        let mut log = log;
        log.apply(message(3, Role::User, "Go on"));
        assert!(!blocks(&log, true)[1].steps[0].running);
    }

    #[test]
    fn a_link_to_a_file_leads_into_the_sessions_folder() {
        let file = |link| file_link(link, Some("/work"));
        let at = |path: &str, line| Some((path.to_owned(), line));
        assert_eq!(file("src/main.rs:12"), at("src/main.rs", Some(12)));
        assert_eq!(file("./README.md"), at("README.md", None));
        assert_eq!(file("/work/a.rs#L3-L9"), at("a.rs", Some(3)));
        assert_eq!(file("a.rs:7:2"), at("a.rs", Some(7)));
        for other in [
            "https://example.com/a:1",
            "/etc/passwd",
            "/workshop/a",
            "#top",
        ] {
            assert_eq!(file(other), None, "{other}");
        }
    }

    #[test]
    fn a_live_message_never_takes_back_what_the_history_has() {
        let mut log = ChatLog::loading(1);
        log.apply(message(2, Role::Agent, "Hel"));
        log.apply(message(3, Role::Agent, "Next"));
        log.finish_loading(vec![
            message(1, Role::User, "Hi"),
            message(2, Role::Agent, "Hello"),
        ]);
        let texts: Vec<_> = log.messages.iter().map(|m| m.text.as_str()).collect();
        assert_eq!(texts, ["Hi", "Hello", "Next"]);
    }
}
