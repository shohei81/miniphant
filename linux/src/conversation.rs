//! A session as a conversation: what its harness wrote into its transcript,
//! as the hub reads it, in one column; and the steps of one alone. The app's
//! field for the agent and what it opens are [`crate::desk::talk`]'s.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{glib, pango};
use mphant_client::steps;
use mphant_desk::{Attachment, Block, Outgoing, Scroll, Step, StepDetail, StepKind, Window};
use mphant_protocol::{ChatMessage, MessageFile, Role};
use pulldown_cmark::{Event, Parser, Tag, TagEnd};

use crate::desk::icon::{self, Icon};
use crate::desk::set_class;
use crate::desk::steps::Timeline;
use crate::desk::tiles;
use crate::l10n::{japanese, tr};
use crate::markdown::{LoadImage, Markdown};
use crate::panes::Column;
use crate::widgets;

/// One session's conversation as far as this device has seen it: the end of
/// the hub's history with live messages applied on top, in `seq` order.
#[derive(Default)]
pub struct ChatLog {
    pub messages: Vec<ChatMessage>,
    /// False until the conversation arrived, so an empty one is not shown too
    /// early.
    pub loaded: bool,
    pub failure: Option<String>,
    /// The connection the history was asked for on.
    pub generation: u64,
    /// While the history is awaited.
    arrived_while_loading: Option<Vec<ChatMessage>>,
    /// What the hub sends again after it had the messages forgotten, until it
    /// is all here.
    again: Option<Again>,
    /// Another one with every change, and of no two logs that say something
    /// the same.
    revision: u64,
}

#[derive(Default)]
struct Again {
    messages: Vec<ChatMessage>,
    /// Something came since [`ChatLog::settle`] looked last.
    goes_on: bool,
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
        self.messages = history;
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
    /// has `known` of it: how many of those are still right, from the start,
    /// and all that follow them now. `running`: its last turn goes on.
    pub fn blocks_after(&self, known: &[Block], running: bool) -> (usize, Vec<Block>) {
        let entries = entries(&self.messages, running);
        let both = entries.iter().zip(known);
        let same = both.take_while(|(entry, block)| entry.is(block)).count();
        (same, entries[same..].iter().map(Entry::block).collect())
    }
}

/// Puts a message in its place, or in that of the one with its number.
fn put(messages: &mut Vec<ChatMessage>, message: ChatMessage) {
    if let Some(known) = messages.iter_mut().rev().find(|m| m.seq == message.seq) {
        *known = message;
    } else if let Some(next) = messages.iter().position(|m| m.seq > message.seq) {
        messages.insert(next, message);
    } else {
        messages.push(message);
    }
}

/// When the user said something last. Its number tells less: a hub that
/// reads a transcript again may count from elsewhere in it.
fn last_said(messages: &[ChatMessage]) -> Option<i64> {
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
enum Entry<'a> {
    Message(&'a ChatMessage),
    Steps(Steps<'a>),
}

struct Steps<'a> {
    messages: &'a [ChatMessage],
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

    /// Whether [`block`](Self::block) would make this one. Its code is its
    /// text's, which is not read again for it.
    fn is(&self, block: &Block) -> bool {
        match self {
            Entry::Message(message) => {
                block.steps.is_empty()
                    && block.seq == message.seq
                    && block.user == (message.role == Role::User)
                    && block.text == message.text
                    && message
                        .files
                        .iter()
                        .map(attachment)
                        .eq(block.files.iter().cloned())
            }
            Entry::Steps(steps) => {
                block.seq == steps.messages[0].seq
                    && block.folds == steps.folds
                    && block.took_ms == steps.took_ms
                    && block.steps == steps.taken()
            }
        }
    }

    fn runs(&self) -> bool {
        matches!(self, Entry::Steps(steps) if steps.runs)
    }
    fn messages(&self) -> &[ChatMessage] {
        match self {
            Entry::Message(m) => std::slice::from_ref(*m),
            Entry::Steps(steps) => steps.messages,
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

fn entries(messages: &[ChatMessage], running: bool) -> Vec<Entry<'_>> {
    let lines: Vec<steps::Line> = messages.iter().map(steps::Line::from).collect();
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
struct Turn {
    /// The number of the first of them.
    steps: u64,
    said: String,
    /// `10:42 · 7 steps · 1 min 12 s`.
    detail: String,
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
            let count: usize = steps.iter().map(|steps| steps.messages.len()).sum();
            let counted = tr(
                format!("{count} step{}", if count == 1 { "" } else { "s" }),
                format!("{count}ステップ"),
            );
            let took: Option<u64> = steps.iter().map(|steps| steps.took_ms).sum();
            let how = if running && end == entries.len() {
                Some(tr("running", "実行中").to_owned())
            } else {
                took.map(|took| mphant_desk::steps::duration(took, japanese()))
            };
            let when = glib::DateTime::from_unix_local(said.at)
                .and_then(|time| time.format("%H:%M"))
                .map(String::from)
                .ok();
            turns.push(Turn {
                steps: first.messages[0].seq,
                said: said.text.split_whitespace().collect::<Vec<_>>().join(" "),
                detail: [when, Some(counted), how]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(" · "),
            });
        }
        at = end;
    }
    turns
}

/// What an entry was drawn from last; a change draws it again.
struct Drawn {
    seq: u64,
    messages: Vec<ChatMessage>,
    /// [`Steps::runs`].
    runs: bool,
    /// The entry with the cursor's mark around it.
    block: gtk::Box,
    body: Body,
}

enum Body {
    Plain,
    /// It grows in place while the agent writes it.
    Reply(Markdown),
    Steps(Folding),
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
    /// All that is scrolled.
    page: Column,
    column: gtk::Box,
    note: gtk::Box,
    drawn: RefCell<Vec<Drawn>>,
    /// Below them, what was sent and is not in the conversation yet.
    outgoing: gtk::Box,
    sent: RefCell<Vec<Outgoing>>,
    /// What `drawn` was made from: the log's revision, and whether its last
    /// turn went on.
    log: Cell<Option<(u64, bool)>>,
    marks: RefCell<Marks>,
    images: Images,
    /// The end is on show, and stays so while the conversation grows.
    following: Cell<bool>,
    /// [`last_said`] of what is on show.
    said: Cell<Option<i64>>,
    /// The scrolling under way is the app's own.
    placing: Cell<bool>,
    /// What [`Act::Middle`] named last, until something else is drawn.
    told: Cell<Option<u64>>,
    /// How long the conversation is and how much of it is on show, once that
    /// was laid out.
    extent: Cell<(f64, f64)>,
    acts: Acts,
    /// To bring into view once there are messages.
    wanted: Cell<Option<u64>>,
    /// The block and the step of it the desk's cursor is on.
    cursor: Cell<(Option<u64>, Option<u64>)>,
}

/// What the desk adds to what was said: where its cursor is and what is open.
#[derive(Default)]
struct Marks {
    /// The cursor is drawn.
    shows: bool,
    reading: bool,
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
}

/// A place the cursor can be: a block or a step, by its number.
struct Spot {
    seq: u64,
    is_step: bool,
    widget: gtk::Widget,
}

impl Conversation {
    pub fn new(images: Images, only_steps: bool, acts: impl Fn(Act<'_>) + 'static) -> Rc<Self> {
        let column = widgets::vbox(14);
        let note = widgets::vbox(0);
        let content = widgets::vbox(14);
        if only_steps {
            content.set_margin_top(20);
        } else {
            // The newest message is beside the field, also in a short one.
            content.set_valign(gtk::Align::End);
            content.set_margin_top(16);
        }
        content.set_margin_bottom(16);
        // In line with the messages' text.
        note.add_css_class("block");
        content.append(&note);
        content.append(&column);
        let outgoing = widgets::vbox(14);
        outgoing.set_visible(false);
        content.append(&outgoing);
        let root = gtk::ScrolledWindow::new();
        root.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        let page = Column::new(&content);
        root.set_child(Some(&page));
        root.add_css_class("conversation");
        let view = Rc::new(Self {
            root,
            only_steps,
            page,
            column,
            note,
            drawn: RefCell::default(),
            outgoing,
            sent: RefCell::default(),
            log: Cell::new(None),
            marks: RefCell::default(),
            images,
            following: Cell::new(true),
            said: Cell::new(None),
            placing: Cell::new(false),
            told: Cell::new(None),
            extent: Cell::new((0.0, 0.0)),
            acts: Rc::new(acts),
            wanted: Cell::new(None),
            cursor: Cell::new((None, None)),
        });
        let rows = view.root.vadjustment();
        let weak = Rc::downgrade(&view);
        rows.connect_value_changed(move |rows| {
            let Some(view) = weak.upgrade() else { return };
            // What became shorter moves up by itself: nobody scrolled.
            if view.placing.get() || view.extent.get() != (rows.upper(), rows.page_size()) {
                return;
            }
            view.following
                .set(rows.value() >= rows.upper() - rows.page_size() - 4.0);
            if let Some(seq) = view.middle()
                && view.told.replace(Some(seq)) != Some(seq)
            {
                (view.acts)(Act::Middle(seq));
            }
        });
        // Something came or the window changed: the end stays on show.
        let weak = Rc::downgrade(&view);
        rows.connect_changed(move |_| {
            let Some(view) = weak.upgrade() else { return };
            if view.following.get() {
                view.place(f64::MAX);
            }
            let weak = weak.clone();
            glib::idle_add_local_full(glib::Priority::HIGH, move || {
                if let Some(view) = weak.upgrade() {
                    let rows = view.root.vadjustment();
                    view.extent.set((rows.upper(), rows.page_size()));
                    // Where it was placed while it was laid out counts from
                    // the next layout on.
                    if let Some(page) = view.root.child() {
                        page.queue_allocate();
                    }
                }
                glib::ControlFlow::Break
            });
        });
        view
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
        let now = Some((log.revision, running));
        let is_new = self.log.replace(now) != now;
        if is_new {
            self.show_messages(log, running);
        } else if self.marks.borrow().are(window, reading, detail) {
            return;
        }
        self.marks.replace(Marks::new(window, reading, detail));
        self.told.set(None);
        self.cursor.set((window.block, window.step));
        let reveals = self.mark(window, detail);
        let says_more = is_new && {
            let said = last_said(&log.messages);
            self.said.replace(said) != said
        };
        if says_more {
            // What comes of it is at the end.
            self.following.set(true);
            self.place(f64::MAX);
        } else if reading {
            // Who reads something further up stays there while more comes.
            let spots = self.spots();
            if self.cursor(&spots).is_some_and(|at| at + 1 < spots.len()) {
                self.following.set(false);
            }
        }
        if let Some(step) = reveals.or(self.wanted.take()) {
            self.reveal(step);
        }
    }

    /// Draws what was sent and is not in the conversation yet.
    fn show_outgoing(&self, sent: &[Outgoing]) {
        widgets::clear(&self.outgoing);
        for one in sent {
            let block = widgets::vbox(4);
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
            self.following.set(true);
            self.place(f64::MAX);
        }
    }

    /// Draws what was said and done, and only what is another now.
    fn show_messages(&self, log: &ChatLog, running: bool) {
        let mut entries = entries(&log.messages, running);
        let mut turns = Vec::new();
        if self.only_steps {
            turns = self::turns(&entries, running);
            entries.retain(|entry| matches!(entry, Entry::Steps(_)));
        }
        self.show_note(log, entries.is_empty());
        let mut drawn = self.drawn.borrow_mut();
        // What stays at the front is kept; a conversation grows at its end.
        let kept = entries.len().min(drawn.len());
        for gone in drawn.drain(kept..) {
            self.column.remove(&gone.block);
        }
        for (at, entry) in entries.iter().enumerate() {
            let seq = entry.messages()[0].seq;
            let known = drawn.get_mut(at).filter(|known| known.seq == seq);
            if !known.is_some_and(|known| known.grow(entry)) {
                let new = self.draw(entry);
                if let Some(old) = drawn.get_mut(at) {
                    self.column.insert_child_after(&new.block, Some(&old.block));
                    self.column.remove(&old.block);
                    *old = new;
                } else {
                    self.column.append(&new.block);
                    drawn.push(new);
                }
            }
            if let Body::Steps(folding) = &drawn[at].body {
                folding.set_turn(turns.iter().find(|turn| turn.steps == seq));
            }
            let is_steps = |entry: &Entry| matches!(entry, Entry::Steps(_));
            let joined = at > 0 && is_steps(entry) && is_steps(&entries[at - 1]);
            set_class(&drawn[at].block, "joined", joined && !self.only_steps);
        }
    }

    /// Draws the desk's cursor, and what is folded and open. Answers with the
    /// step under the cursor when something else stands below it now.
    fn mark<'a>(
        &self,
        window: &Window,
        detail: &dyn Fn(u64) -> Option<&'a StepDetail>,
    ) -> Option<u64> {
        let mut reveals = None;
        for drawn in self.drawn.borrow().iter() {
            let here = window.marked && window.block == Some(drawn.seq);
            let step = window.step.filter(|_| here);
            let Body::Steps(folding) = &drawn.body else {
                set_class(&drawn.block, "cursor", here);
                continue;
            };
            let folds = folding.folds.get() && !self.only_steps;
            let open = !folds || window.unfolded.contains(&drawn.seq);
            folding.fold(folds, open);
            set_class(&folding.line, "cursor", here && step.is_none());
            if open {
                let timeline = &folding.timeline;
                if timeline.mark(step, &window.opened, &window.whole, detail) {
                    reveals = step;
                }
            }
        }
        reveals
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
            self.note.append(&widgets::label(
                tr("Nothing was done yet", "まだ何も実行していません"),
                &["detail"],
            ));
        }
        self.note.set_visible(self.note.first_child().is_some());
    }

    fn draw(&self, entry: &Entry) -> Drawn {
        let seq = entry.messages()[0].seq;
        let (widget, body) = match entry {
            Entry::Message(message) => self.draw_message(message),
            Entry::Steps(steps) => {
                let folding = Folding::new(seq, &self.acts);
                folding.set(steps);
                (folding.root.clone().upcast(), Body::Steps(folding))
            }
        };
        let block = widgets::vbox(0);
        block.add_css_class("block");
        block.append(&widget);
        let click = gtk::GestureClick::new();
        let acts = self.acts.clone();
        click.connect_released(move |_, _, _, _| acts(Act::Block { seq, fold: false }));
        block.add_controller(click);
        Drawn {
            seq,
            messages: entry.messages().to_vec(),
            runs: entry.runs(),
            block,
            body,
        }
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
        let rows = self.root.vadjustment();
        let by = match by {
            Scroll::Lines(lines) => f64::from(lines) * 22.0,
            Scroll::HalfPages(halves) => f64::from(halves) * rows.page_size() / 2.0,
            // The desk's cursor went there itself.
            Scroll::Top => {
                self.following.set(false);
                return self.place(0.0);
            }
            Scroll::Bottom => {
                self.following.set(true);
                return self.place(f64::MAX);
            }
        };
        let before = rows.value();
        rows.set_value(before + by);
        // At either end only the cursor goes on, a spot at a time.
        if rows.value() == before
            && let Some(seq) = self.beside_cursor(by > 0.0)
        {
            self.told.set(Some(seq));
            (self.acts)(Act::Middle(seq));
        }
    }

    /// From the top to the bottom.
    fn spots(&self) -> Vec<Spot> {
        self.drawn.borrow().iter().flat_map(Drawn::spots).collect()
    }

    /// Where the desk's cursor is; the last spot without one.
    fn cursor(&self, spots: &[Spot]) -> Option<usize> {
        let (block, step) = self.cursor.get();
        let Some(seq) = step.or(block) else {
            return spots.len().checked_sub(1);
        };
        spots
            .iter()
            .position(|spot| spot.seq == seq && spot.is_step == step.is_some())
    }

    fn beside_cursor(&self, after: bool) -> Option<u64> {
        let spots = self.spots();
        let at = self.cursor(&spots)?;
        let to = if after { at + 1 } else { at.checked_sub(1)? };
        spots.get(to).map(|spot| spot.seq)
    }

    /// Brings a block or a step into view, moving as little as it can. It
    /// may have been drawn just now, so this waits until it has its place.
    pub fn reveal(self: &Rc<Self>, seq: u64) {
        let weak = Rc::downgrade(self);
        glib::idle_add_local_full(glib::Priority::LOW, move || {
            if let Some(view) = weak.upgrade() {
                view.reveal_now(seq);
            }
            glib::ControlFlow::Break
        });
    }

    fn reveal_now(&self, seq: u64) {
        const AROUND: f64 = 16.0;
        let rows = self.root.vadjustment();
        let spots = self.spots();
        if spots.is_empty() {
            self.wanted.set(Some(seq));
            return;
        }
        // The line over the steps and the first of them have one number; the
        // cursor knows which it is.
        let at = self
            .cursor(&spots)
            .filter(|at| spots[*at].seq == seq)
            .or_else(|| spots.iter().position(|spot| spot.seq == seq));
        let Some((top, bottom)) = at.and_then(|at| self.place_of(&spots[at].widget)) else {
            return;
        };
        let (value, page) = (rows.value(), rows.page_size());
        if top < value || bottom - top > page {
            self.place(top - AROUND);
        } else if bottom > value + page {
            self.place(bottom + AROUND - page);
        }
        self.following
            .set(rows.value() >= rows.upper() - page - 4.0);
    }

    fn place(&self, value: f64) {
        let rows = self.root.vadjustment();
        self.placing.set(true);
        rows.set_value(value.min(rows.upper() - rows.page_size()));
        self.placing.set(false);
    }

    /// Where something begins and ends, from the top of the conversation.
    fn place_of(&self, widget: &gtk::Widget) -> Option<(f64, f64)> {
        // Not from what is on show: that moves only with the next layout.
        let bounds = widget.compute_bounds(&self.page)?;
        let top = f64::from(bounds.y());
        Some((top, top + f64::from(bounds.height())))
    }

    /// What is in the middle of what is on show: the last spot that begins
    /// above it. It is looked for with each step of the wheel, so not all are
    /// gone through.
    fn middle(&self) -> Option<u64> {
        let rows = self.root.vadjustment();
        let middle = rows.value() + rows.page_size() / 2.0;
        // What came just now has no width, nor a place.
        let begins_above = |widget: &gtk::Widget| {
            let place = self.place_of(widget).filter(|_| widget.width() > 0);
            place.is_some_and(|(top, _)| top <= middle)
        };
        let drawn = self.drawn.borrow();
        let end = drawn.partition_point(|drawn| begins_above(drawn.block.upcast_ref()));
        let above = drawn[..end].iter().rev();
        let nearest = above
            .flat_map(|drawn| drawn.spots().into_iter().rev())
            .find(|spot| begins_above(&spot.widget));
        let nearest = nearest.or_else(|| drawn.iter().flat_map(Drawn::spots).next());
        nearest.map(|spot| spot.seq)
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

impl Drawn {
    /// Where the cursor can be in it, from the top to the bottom.
    fn spots(&self) -> Vec<Spot> {
        let block = |widget: gtk::Widget| Spot {
            seq: self.seq,
            is_step: false,
            widget,
        };
        let Body::Steps(folding) = &self.body else {
            return vec![block(self.block.clone().upcast())];
        };
        let mut spots = Vec::new();
        if folding.line.is_visible() {
            spots.push(block(folding.line.clone().upcast()));
        }
        if folding.timeline.root.is_visible() {
            let rows = folding.timeline.rows().into_iter();
            spots.extend(rows.map(|(seq, widget)| Spot {
                seq,
                is_step: true,
                widget,
            }));
        }
        spots
    }

    /// Takes the entry as it is now, where that needs no other widgets.
    fn grow(&mut self, entry: &Entry) -> bool {
        if self.runs == entry.runs() && self.messages == entry.messages() {
            // Only whether the steps fold may be another now.
            if let (Body::Steps(folding), Entry::Steps(steps)) = (&self.body, entry) {
                folding.say(steps);
            }
            return true;
        }
        match (&self.body, entry) {
            (Body::Reply(reply), Entry::Message(message)) if message.role == Role::Agent => {
                reply.set_source(&message.text);
            }
            (Body::Steps(folding), Entry::Steps(steps)) => folding.set(steps),
            _ => return false,
        }
        self.runs = entry.runs();
        self.messages = entry.messages().to_vec();
        true
    }
}

/// The steps an agent took in a row: `Read 2 files, ran 3 commands · 18 s`,
/// which opens to all of them, or the steps alone while their turn runs.
struct Folding {
    root: gtk::Box,
    /// What the user said, in the view of the steps alone.
    turn: gtk::Box,
    said: gtk::Label,
    turn_detail: gtk::Label,
    line: gtk::Button,
    chevron: Icon,
    summary: gtk::Label,
    timeline: Timeline,
    steps: RefCell<Vec<Step>>,
    /// [`Steps::folds`].
    folds: Cell<bool>,
    /// [`Steps::took_ms`], as `summary` has it.
    took_ms: Cell<Option<u64>>,
    /// What [`fold`](Self::fold) was told last.
    folded: Cell<Option<(bool, bool)>>,
}

impl Folding {
    fn new(seq: u64, acts: &Acts) -> Self {
        let root = widgets::vbox(6);
        let turn = widgets::hbox(8);
        turn.add_css_class("turn");
        turn.set_visible(false);
        let said = widgets::label("", &["turn-said"]);
        said.set_accessible_role(gtk::AccessibleRole::Heading);
        said.set_ellipsize(pango::EllipsizeMode::End);
        said.set_hexpand(true);
        turn.append(&said);
        let turn_detail = widgets::label("", &["quiet"]);
        turn.append(&turn_detail);
        root.append(&turn);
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
        line.set_halign(gtk::Align::Start);
        let press = acts.clone();
        line.connect_clicked(move |_| press(Act::Block { seq, fold: true }));
        root.append(&line);
        let press = acts.clone();
        let follow = acts.clone();
        let timeline = Timeline::new(
            move |step| press(Act::Step(step)),
            move |step| follow(Act::Follow(step)),
        );
        root.append(&timeline.root);
        Self {
            root,
            turn,
            said,
            turn_detail,
            line,
            chevron,
            summary,
            timeline,
            steps: RefCell::default(),
            folds: Cell::new(false),
            took_ms: Cell::new(None),
            folded: Cell::new(None),
        }
    }

    fn set(&self, steps: &Steps) {
        let taken = steps.taken();
        self.timeline.show(&taken);
        self.steps.replace(taken);
        self.folds.set(false);
        self.say(steps);
    }

    /// Puts the line that stands for the steps into words, unless it has them.
    fn say(&self, steps: &Steps) {
        let folded = self.folds.replace(steps.folds);
        let took_ms = self.took_ms.replace(steps.took_ms);
        if !steps.folds || (folded && took_ms == steps.took_ms) {
            return;
        }
        let taken = self.steps.borrow();
        let summary = mphant_desk::steps::summary(&taken, steps.took_ms, japanese());
        if self.summary.text() != summary {
            self.summary.set_text(&summary);
            widgets::name(&self.line, &summary);
        }
    }

    fn set_turn(&self, turn: Option<&Turn>) {
        if let Some(turn) = turn {
            self.said.set_text(&turn.said);
            self.turn_detail.set_text(&turn.detail);
        }
        self.turn.set_visible(turn.is_some());
    }

    fn fold(&self, folds: bool, open: bool) {
        let now = Some((folds, open));
        if self.folded.replace(now) == now {
            return;
        }
        self.line.set_visible(folds);
        self.timeline.root.set_visible(open);
        if folds {
            self.chevron.set(if open {
                "chevron-down"
            } else {
                "chevron-right"
            });
            self.line
                .update_state(&[gtk::accessible::State::Expanded(Some(open))]);
        }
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
        log.blocks_after(&[], running).1
    }

    #[test]
    fn the_desk_gets_only_what_is_another() {
        use mphant_protocol::StepKind as Kind;
        let mut log = log(vec![
            message(1, Role::User, "Fix it"),
            message(2, Role::Agent, "I look"),
            action(3, Kind::Read, "a.rs"),
        ]);
        let known = blocks(&log, true);
        assert_eq!(log.blocks_after(&known, true), (known.len(), Vec::new()));
        log.apply(message(4, Role::Agent, "Do"));
        // The step before it folds.
        let (same, more) = log.blocks_after(&known, true);
        assert_eq!((same, more.len()), (known.len() - 1, 2));
        let known = blocks(&log, true);
        log.apply(message(4, Role::Agent, "Done"));
        let (same, more) = log.blocks_after(&known, true);
        assert_eq!((same, more[0].text.as_str()), (known.len() - 1, "Done"));
        // The turn is over, and its latest step folds.
        log.apply(action(5, Kind::Run, "make"));
        let known = blocks(&log, true);
        let (same, more) = log.blocks_after(&known, false);
        let all: Vec<Block> = known[..same].iter().cloned().chain(more).collect();
        assert!(same < known.len());
        assert_eq!(all, blocks(&log, false));
        let log = self::log(Vec::new());
        assert_eq!(log.blocks_after(&known, false), (0, Vec::new()));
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
        let end = Instant::now() + Duration::from_secs(5);
        while view.extent.get().0 <= rows.page_size() && Instant::now() < end {
            glib::MainContext::default().iteration(false);
        }
        // Where the 30th message begins in the middle.
        let begins = {
            let drawn = view.drawn.borrow();
            view.place_of(drawn[29].block.upcast_ref()).unwrap().0
        };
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
        let log = self::log(log.messages[..3].to_vec());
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
        let shown: Vec<_> = turns.iter().map(|t| (t.steps, t.said.as_str())).collect();
        assert_eq!(shown, [(3, "Fix it"), (8, "And?")]);
        assert!(turns[0].detail.contains("2 steps"), "{}", turns[0].detail);
        assert!(turns[1].detail.ends_with("running"), "{}", turns[1].detail);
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
