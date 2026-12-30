//! The app's own field under a conversation, the question card in its place,
//! and the agent's terminal over it.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::circle::Seen;
use super::connect::PAUSE;
use super::keys::{NO_EVENT, UNREAD};
use super::numbers::MENTION;
use super::outbox::is_command;
use super::past::Ended;
use super::talk::running;
use super::{Content, Desk, Pane, label};
use crate::clock::Instant;
use crate::command::{self, Does};
use crate::editor::{Did, Editor};
use crate::key::{self, Code, Key, capped, symbols, uncapped};
use crate::keymap::Scope;
use crate::motion::length;
use crate::picker::short;
use crate::reader::Search;
use crate::{
    AgentCommand, Attachment, CardChoice, Choice, Composer, Effect, Found, Message, Mode, Offers,
    PickerRow, Popup, Question, QuestionCard, QuestionKind, Response, Rows, Scroll, ScrollKeys,
    SessionInfo, SessionRef, Status, Step, StripPart, Unsent, WindowId, fuzzy, icon,
};

/// What `card.half_down` or `card.half_up` does to a card.
pub(super) fn half_a_page(window: Option<WindowId>, command: &str) -> Effect {
    let by = if command == "card.half_down" { 1 } else { -1 };
    Effect::ScrollCard {
        window,
        by: Scroll::HalfPages(by),
    }
}

/// All it asks stands in its title.
fn says_nothing(question: &Question) -> bool {
    question.text.trim().is_empty()
        && question
            .code
            .as_ref()
            .is_none_or(|code| code.trim().is_empty())
}

/// How many messages are remembered for each session.
const SENT: usize = 50;
/// How long after the last typed key a question takes keys as its answer.
pub(super) const TYPING: Duration = Duration::from_millis(500);

/// How long after a command its dialog is what the user asked for.
const FOLLOWS: Duration = Duration::from_secs(5);

/// How long the first keys of a map wait for the others while one writes.
const BEGUN: Duration = Duration::from_secs(1);

impl super::Terminal {
    /// Its question may still be on its way from the hub.
    fn is_read(&self) -> bool {
        self.may_ask.is_some_and(|since| since.elapsed() < UNREAD)
    }

    /// What the agent shows now came right after the user's command.
    pub(super) fn follows_command(&mut self) -> bool {
        let commanded = self.commanded.take();
        commanded.is_some_and(|at| at.elapsed() < FOLLOWS)
    }
}

/// What names another session in a message, after `@` and before its number.
const SESSION: &str = MENTION.split_at(1).1;
/// The hubs that know what to make of that, by their protocol.
const MENTIONS: u32 = 21;
/// How many sessions are offered before the files, unless one is asked for.
const SESSIONS: usize = 6;

/// What is written to an agent.
#[derive(Debug, Clone)]
pub(super) struct Draft {
    /// [`Composer::draft`]. It stays the same wherever the draft goes.
    pub number: u64,
    pub editor: Editor,
    /// They go along.
    pub(super) files: Vec<Attachment>,
    /// What was sent before, the last one last.
    pub(super) sent: Vec<String>,
    /// Which of the messages before it shows, from the last one, the text of
    /// that one, and what was written when the user went there.
    back: Option<(usize, String, String)>,
    offering: Option<Offering>,
    /// The word whose offers the user closed.
    declined: Option<String>,
    /// The text and the files `<C-c>` took away.
    cleared: Option<(String, Vec<Attachment>)>,
    /// To be sent as soon as the agent is there.
    pub waits: bool,
    /// When a key last went into it.
    keyed: Option<Instant>,
    /// The native field has a letter that it did not tell of yet, as while an
    /// input method composes.
    begun: bool,
    /// Its beginning went out before the app was closed, and nobody knows
    /// whether the agent has it.
    pub unsure: bool,
    /// Text and cursor as the native field has them.
    native: (String, u32),
    revision: u32,
}

#[derive(Debug, Clone, Default)]
struct Offering {
    /// The word before the cursor that is completed.
    word: String,
    rows: Vec<Offer>,
    chosen: usize,
}

#[derive(Debug, Clone)]
struct Offer {
    row: PickerRow,
    /// What is written in place of the word.
    text: String,
    /// Another session, which is known at once; files are looked for.
    is_session: bool,
}

/// None is given twice.
fn number() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(0);
    LAST.fetch_add(1, Ordering::Relaxed) + 1
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            number: number(),
            editor: Editor::new(""),
            files: Vec::new(),
            sent: Vec::new(),
            back: None,
            offering: None,
            declined: None,
            cleared: None,
            waits: false,
            keyed: None,
            begun: false,
            unsure: false,
            native: Default::default(),
            revision: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct SavedDraft {
    /// For as long as the app runs.
    #[serde(skip, default = "number")]
    number: u64,
    text: String,
    files: Vec<SavedFile>,
    sent: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    unsure: bool,
}

/// The size came later: versions up to 0.1.7 wrote the name and the path.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
enum SavedFile {
    Sized(String, String, Option<u64>),
    Named(String, String),
}

impl From<SavedFile> for Attachment {
    fn from(saved: SavedFile) -> Self {
        match saved {
            SavedFile::Sized(name, path, size) => Self::new(name, path, size),
            SavedFile::Named(name, path) => Self::new(name, path, None),
        }
    }
}

impl Attachment {
    fn new(name: String, path: String, size: Option<u64>) -> Self {
        Self {
            picture: icon::is_picture(&name),
            name,
            path,
            size,
        }
    }
}

impl From<&Attachment> for SavedFile {
    fn from(file: &Attachment) -> Self {
        Self::Sized(file.name.clone(), file.path.clone(), file.size)
    }
}

impl From<SavedDraft> for Draft {
    fn from(saved: SavedDraft) -> Self {
        Self {
            number: saved.number,
            editor: Editor::new(&saved.text),
            files: saved.files.into_iter().map(Into::into).collect(),
            sent: saved.sent,
            unsure: saved.unsure,
            ..Self::default()
        }
    }
}

impl Draft {
    pub fn of(text: &str) -> Self {
        Self {
            editor: Editor::new(text),
            ..Self::default()
        }
    }

    pub fn is_empty(&self) -> bool {
        self.editor.is_empty() && self.files.is_empty()
    }

    /// Somebody writes here, or stopped only a moment ago.
    fn is_in_use(&self) -> bool {
        !self.is_empty() || self.begun || self.keyed.is_some_and(|at| at.elapsed() < TYPING)
    }

    /// None when there is nothing to keep.
    pub fn saved(&self) -> Option<SavedDraft> {
        let keeps = !self.is_empty() || !self.sent.is_empty();
        keeps.then(|| SavedDraft {
            number: self.number,
            text: self.editor.whole(),
            files: self.files.iter().map(Into::into).collect(),
            sent: self.sent.clone(),
            unsure: self.unsure,
        })
    }
}

impl Desk {
    // ── What the app tells ─────────────────────────────────────────────

    /// The native field of the composer changed, by typing, an input method,
    /// the mouse or a paste. Offsets count Unicode scalar values. Also for a
    /// paste while the field is not editing.
    pub fn written(&mut self, window: WindowId, text: &str, cursor: u32) -> Response {
        let mut out = Vec::new();
        let session = self.panes.get(&window);
        let session = session.and_then(|pane| pane.content.session());
        let asks = session.is_some_and(|session| self.asks_something(session));
        if let Some(draft) = self.draft_mut(window) {
            draft.begun = false;
            let is_insert = draft.editor.is_insert();
            // The return key is the desk's. One that reached the field all the
            // same, as while a popup came or went, begins no line.
            if is_insert && adds_only_a_line(&draft.editor, text, cursor) {
                draft.native = (text.into(), cursor);
                return self.respond(true, out);
            }
            // Who writes on has not finished the message he sent.
            draft.waits &= !asks || draft.editor.is(text);
            draft.editor.written(text, cursor);
            if is_insert {
                draft.native = (draft.editor.whole(), draft.editor.cursor_offset());
            }
            self.offer(window, &mut out);
        }
        self.respond(true, out)
    }

    /// A file the user pasted, dropped or chose is on the hub's machine, at
    /// `path` and `size` bytes long. `draft` is the [`Composer::draft`] of the
    /// window when it was: the file goes along with that message, wherever it
    /// is now.
    pub fn attached(&mut self, draft: u64, name: &str, path: &str, size: u64) {
        self.attach_file(draft, Attachment::new(name.into(), path.into(), Some(size)));
    }

    /// Answers [`crate::Effect::TakeAlong`] with where the conversation is.
    pub fn took_along(&mut self, draft: u64, path: &str) {
        let name = "conversation.md".into();
        self.attach_file(draft, Attachment::new(name, path.into(), None));
    }

    pub(super) fn attach_named_file(&mut self, number: u64, name: String, path: String) {
        self.attach_file(number, Attachment::new(name, path, None));
    }

    fn attach_file(&mut self, number: u64, file: Attachment) {
        let own = self.terminals.values_mut();
        let mut own = own.filter_map(|terminal| terminal.own.as_deref_mut());
        let ahead = self.starts.iter_mut();
        let mut drafts = ahead
            .filter_map(|start| start.draft.as_mut())
            .chain(self.drafts.values_mut())
            .chain(&mut self.spare);
        let ended = self.ended.iter_mut();
        let mut ended = ended.filter_map(|ended| ended.draft.as_mut());
        if let Some(own) = own.find(|draft| draft.number == number) {
            own.editor.write(&format!("{} ", file.path));
        } else if let Some(draft) = drafts.find(|draft| draft.number == number) {
            draft.files.push(file);
        } else if let Some(saved) = ended.find(|saved| saved.number == number) {
            saved.files.push((&file).into());
        }
        self.tidy();
    }

    /// What was written for a session that did not start: it goes back to the
    /// one that ended, or waits for the next one, which gets it only when the
    /// user sends it.
    pub(super) fn keep_unsent(&mut self, draft: Option<Draft>, ended: Option<Ended>) {
        if let Some(mut ended) = ended {
            ended.draft = draft.and_then(|draft| draft.saved());
            self.ended.push_front(ended);
        } else if let Some(draft) = draft.filter(|draft| !draft.is_empty()) {
            self.spare.push(Draft {
                waits: false,
                ..draft
            });
        }
    }

    /// Answers [`crate::Effect::AskCommands`].
    pub fn set_agent_commands(&mut self, session: &SessionRef, commands: Vec<AgentCommand>) {
        // None only means that it cannot tell now.
        if !commands.is_empty() {
            self.agent_commands.insert(session.clone(), commands);
        }
        for window in self.windows_with(session) {
            self.refresh_commands(window);
        }
    }

    /// Answers [`crate::Effect::AskQuestion`], with none when there is no
    /// question or the hub could not say.
    pub fn set_question(&mut self, session: &SessionRef, question: Option<Question>) {
        let Some(terminal) = self.terminals.get_mut(session) else {
            return;
        };
        terminal.unsaid = terminal.unsaid.saturating_sub(1);
        let seen = |question: &Option<Question>| question.as_ref().map(|q| q.seen.clone());
        if terminal.answered.is_some() {
            let is_new = question.is_some() && seen(&question) != terminal.answered;
            if !is_new && terminal.ask_again.is_some() {
                // What follows has not come up yet.
                return;
            }
            terminal.answered = None;
            terminal.ask_again = None;
        }
        // Of a session that does not wait yet the hub reads no question, and
        // right after an answer it may wait no more before that is told here.
        let is_settled = |at: Instant| at.elapsed() >= UNREAD;
        let is_known =
            terminal.blocked && terminal.unsaid == 0 && terminal.replied.is_none_or(is_settled);
        // One without answers gets no card, and may be what is left of the last.
        let has_card = |question: &Question| !question.choices.is_empty();
        if question.as_ref().is_some_and(has_card) || is_known {
            terminal.may_ask = None;
        } else if terminal.question.as_ref().is_some_and(has_card) && terminal.may_ask.is_none() {
            // The card goes, and what comes next is not told yet.
            terminal.may_ask = Some(Instant::now());
        }
        terminal.awaited = false;
        if seen(&question) != seen(&terminal.question) {
            // One answer was ticked: the cursor stays on it.
            let is_same_list = question
                .as_ref()
                .zip(terminal.question.as_ref())
                .is_some_and(|(new, old)| same_list(new, old));
            if !is_same_list {
                terminal.chosen = 0;
            }
            if !is_same_list {
                terminal.read = None;
                self.questions_so_far += 1;
                terminal.number = self.questions_so_far;
                terminal.led = false;
            }
            // Nothing is approved with the first key that is not all there.
            terminal.whole = question.as_ref().is_some_and(|question| question.cut);
            terminal.writing = false;
            terminal.own = None;
        }
        terminal.question = question.filter(|_| terminal.asks);
        self.renew_overview();
        self.tidy();
    }

    fn windows_with(&self, session: &SessionRef) -> Vec<WindowId> {
        let shows = |pane: &Pane| pane.content == Content::Session(session.clone());
        let windows = self.panes.iter().filter(|(_, pane)| shows(pane));
        windows.map(|(window, _)| *window).collect()
    }

    // ── What follows from what the hub said ────────────────────────────

    /// The agent's terminal or its status changed.
    pub(super) fn watch_agent(&mut self, session: &SessionRef) {
        let info = self.info(session);
        let is_agent = info.is_some_and(|info| info.agent.is_some());
        let status = info.map_or(Status::Unknown, |info| info.status);
        let Some(terminal) = self.terminals.get_mut(session) else {
            return;
        };
        let input = terminal.info.input;
        let is_blank = is_agent
            && !terminal.info.starting
            && input.is_none()
            && terminal.info.rows > 0
            && status != Status::Working
            && terminal
                .info
                .agent
                .as_ref()
                .is_none_or(|agent| agent.activity.is_none());
        if !is_blank {
            terminal.blank = false;
            terminal.blank_since = None;
        } else if !terminal.blank && terminal.blank_since.is_none() {
            terminal.blank_since = Some(Instant::now());
        }
        let asks = is_agent && (status == Status::Blocked || input.is_some_and(|i| i.dialog));
        if asks != terminal.asks {
            if asks {
                terminal.wanted |= terminal.follows_command();
            } else if terminal.wanted {
                terminal.commanded = Some(Instant::now());
            }
            terminal.asks = asks;
            let goes_on = |at: &Instant| at.elapsed() < PAUSE;
            terminal.kept = terminal.keyed.filter(|at| asks && goes_on(at));
            terminal.question = None;
            terminal.writing = false;
            terminal.own = None;
            terminal.asked = false;
            terminal.awaited = asks;
            terminal.may_ask = asks.then(Instant::now);
            terminal.ask_again = None;
            terminal.answered = None;
        }
        let blocked = status == Status::Blocked;
        if blocked && !terminal.blocked && terminal.question.is_none() {
            // The hub reads questions only of a session that waits; what is
            // on show stays until it answers.
            terminal.asked = false;
            terminal.may_ask = Some(Instant::now());
        }
        terminal.blocked = blocked;
        let has_reason = terminal.asks || terminal.blank;
        terminal.wanted &= has_reason;
        for window in self.windows_with(session) {
            if let Some(pane) = self.panes.get_mut(&window) {
                pane.by_hand &= asks;
            }
        }
    }

    /// Asks for the questions of agents that wait, for the sidebar, and of
    /// those with a dialog whose conversations are open.
    pub(super) fn ask_questions(&mut self, out: &mut Vec<Effect>) {
        let mut sessions: Vec<SessionRef> = self
            .panes
            .values()
            .filter(|pane| self.is_chat(pane))
            .filter_map(|pane| pane.content.session().cloned())
            .collect();
        let waiting = self
            .terminals
            .iter()
            .filter(|(_, terminal)| terminal.blocked);
        sessions.extend(waiting.map(|(session, _)| session.clone()));
        sessions.sort_by(|a, b| (&a.machine, &a.session).cmp(&(&b.machine, &b.session)));
        sessions.dedup();
        for session in sessions {
            if let Some(terminal) = self.terminals.get_mut(&session)
                && terminal.asks
                && !terminal.asked
            {
                terminal.asked = true;
                terminal.unsaid += 1;
                out.push(Effect::AskQuestion(session));
            }
        }
    }

    /// Sends what was written to an agent that has just come up.
    pub(super) fn send_waiting(&mut self, out: &mut Vec<Effect>) {
        let ready: Vec<SessionRef> = self
            .drafts
            .iter()
            .filter(|(session, draft)| draft.waits && self.takes_input(session))
            .map(|(session, _)| session.clone())
            .collect();
        for session in ready {
            self.send_draft(&session, out);
        }
    }

    /// The agent is there and asks nothing. One whose field cannot be found
    /// gets the message all the same: its hub tells when it cannot take it.
    fn takes_input(&self, session: &SessionRef) -> bool {
        let terminal = self.terminals.get(session);
        if let Some(info) = terminal.map(|terminal| &terminal.info)
            && info.rows > 0
            && self.is_heard(session)
        {
            let is_dialog = info.input.is_some_and(|input| input.dialog);
            return !info.starting && !is_dialog && !self.asks_something(session);
        }
        // Without its terminal here nobody says when it takes input. Its hub
        // waits for that itself.
        let is_there = |info: &SessionInfo| info.agent.is_some() && info.status != Status::Blocked;
        !self.is_on_show(session)
            && self.machine(&session.machine).is_some_and(|m| m.connected)
            && self.info(session).is_some_and(is_there)
    }

    /// The agent wants an answer first, whatever is written to it.
    fn asks_something(&self, session: &SessionRef) -> bool {
        let terminal = self.terminals.get(session);
        terminal.is_some_and(|terminal| terminal.asks)
    }

    fn is_starting(&self, session: &SessionRef) -> bool {
        let terminal = self.terminals.get(session);
        terminal.is_some_and(|terminal| terminal.info.starting)
    }

    /// Every conversation has a draft, and the native fields hear of what
    /// changed in them.
    pub(super) fn tidy_composers(&mut self) {
        let plain = !self.is_vim();
        let is_unsure = |draft: &mut Draft| std::mem::take(&mut draft.unsure);
        if self.draft_here().is_some_and(is_unsure) {
            self.say_unsent(&Unsent::Unknown);
        }
        let windows: Vec<WindowId> = self.panes.keys().copied().collect();
        for window in windows {
            let pane = &self.panes[&window];
            if self.is_chat(pane)
                && let Some(session) = pane.content.session().cloned()
            {
                self.drafts.entry(session.clone()).or_default();
                let field = self
                    .terminals
                    .get(&session)
                    .filter(|_| !pane.adopted)
                    .and_then(|terminal| terminal.info.agent.as_ref())
                    .map(|agent| agent.text.clone());
                if let Some(text) = field
                    && let Some(pane) = self.panes.get_mut(&window)
                {
                    pane.adopted = true;
                    let draft = self.drafts.entry(session).or_default();
                    // A lone `/` is the hub's, which reads the commands.
                    let text = text.trim();
                    if draft.editor.is_empty() && text != "/" {
                        draft.editor.set(text);
                    }
                }
            }
            let Some(draft) = self.draft_mut(window) else {
                continue;
            };
            if plain {
                draft.editor.insert_near();
            }
            let cursor = draft.editor.cursor_offset();
            if cursor != draft.native.1 || !draft.editor.is(&draft.native.0) {
                draft.native = (draft.editor.whole(), cursor);
                draft.revision += 1;
            }
        }
    }

    // ── Whose composer ─────────────────────────────────────────────────

    /// Whether this device may write to the session, now or later.
    pub(super) fn may_write(&self, session: &SessionRef) -> bool {
        self.machine(&session.machine)
            .is_some_and(|machine| machine.control)
    }

    pub(super) fn has_composer(&self, pane: &Pane) -> bool {
        let of_session = || {
            self.is_chat(pane)
                && pane
                    .content
                    .session()
                    .is_some_and(|session| self.may_write(session))
        };
        self.draft_ahead(pane).is_some() || of_session()
    }

    /// What is written to an agent on its way.
    pub(super) fn draft_ahead(&self, pane: &Pane) -> Option<&Draft> {
        let window = pane.starting?;
        let start = self.starts.iter().find(|start| start.window == window);
        start?.draft.as_ref()
    }

    /// The composer has the keyboard, or the question in its place.
    pub(super) fn in_composer(&self) -> bool {
        let pane = self.pane();
        !self.sidebar.focused
            && self.has_composer(pane)
            && !pane.reading
            && self.popup(pane).is_none()
    }

    /// The question that stands in the composer's place.
    pub(super) fn question_shown(&self, pane: &Pane) -> Option<&Question> {
        let terminal = self.chat_terminal(pane)?;
        if pane.by_hand || pane.dialog || !self.may_write(pane.content.session()?) {
            return None;
        }
        let question = terminal.question.as_ref()?;
        (!question.choices.is_empty()).then_some(question)
    }

    /// Its number.
    pub(super) fn number_shown(&self, pane: &Pane) -> Option<u64> {
        self.question_shown(pane)?;
        Some(self.chat_terminal(pane)?.number)
    }

    /// The question has the keyboard, in the composer's place.
    pub(super) fn card_takes(&self, pane: &Pane) -> bool {
        self.question_shown(pane).is_some() && !self.writes_own(pane) && !self.keeps_field(pane)
    }

    /// Somebody writes while the agent asks something: the field stays below the
    /// card and has the keyboard, until he goes to the card.
    pub(super) fn keeps_field(&self, pane: &Pane) -> bool {
        self.question_shown(pane).is_some()
            && !self.writes_own(pane)
            && self.chat_terminal(pane).is_some_and(|one| !one.led)
            && self.message_of(pane).is_some_and(Draft::is_in_use)
    }

    /// Nothing is written to the agent here.
    pub(super) fn is_message_empty(&self) -> bool {
        self.message_of(self.pane()).is_none_or(Draft::is_empty)
    }

    /// What is written to the agent of a conversation, whatever stands there.
    fn message_of(&self, pane: &Pane) -> Option<&Draft> {
        self.drafts.get(pane.content.session()?)
    }

    /// From the text to the question beside it. False when there is none.
    pub(super) fn go_to_card(&mut self) -> bool {
        if !self.keeps_field(self.pane()) {
            return false;
        }
        let vim = self.is_vim();
        let Some(session) = self.pane().content.session().cloned() else {
            return false;
        };
        if let Some(terminal) = self.terminals.get_mut(&session) {
            terminal.led = true;
        }
        if let Some(draft) = self.drafts.get_mut(&session) {
            draft.offering = None;
            if vim {
                draft.editor.end_insert();
            }
        }
        true
    }

    /// The card has the keyboard, and a text waits below it.
    fn has_text_below(&self, pane: &Pane) -> bool {
        self.card_takes(pane) && self.message_of(pane).is_some_and(|draft| !draft.is_empty())
    }

    /// Back to that text. False when there is none.
    pub(super) fn go_to_text(&mut self) -> bool {
        let session = self.pane().content.session().cloned();
        let has_text = self.has_text_below(self.pane());
        let terminal = session.and_then(|of| self.terminals.get_mut(&of));
        let Some(terminal) = terminal.filter(|_| has_text) else {
            return false;
        };
        terminal.led = false;
        true
    }

    /// A key that is no answer yet, as the question has only just the keys.
    fn say_again(&mut self) {
        let text = self.tr("Press it again to answer", "もう一度押すと回答します");
        self.say(text, false);
    }

    /// The command that does so with a key.
    pub(super) fn leads_to_card(&self) -> &'static str {
        match self.composer_scope() {
            Scope::Insert => "insert.leave",
            _ => "read.cancel",
        }
    }

    /// The composer takes the user's own words for an answer.
    pub(super) fn writes_own(&self, pane: &Pane) -> bool {
        self.question_shown(pane).is_some()
            && self
                .chat_terminal(pane)
                .is_some_and(|terminal| terminal.writing && terminal.own.is_some())
    }

    pub(super) fn draft_of<'a>(&'a self, pane: &'a Pane) -> Option<&'a Draft> {
        if let Some(draft) = self.draft_ahead(pane) {
            return Some(draft);
        }
        if !self.has_composer(pane) {
            return None;
        }
        if self.writes_own(pane) {
            return self.chat_terminal(pane)?.own.as_deref();
        }
        self.drafts.get(pane.content.session()?)
    }

    pub(super) fn draft_mut(&mut self, window: WindowId) -> Option<&mut Draft> {
        let pane = self.panes.get(&window)?;
        if !self.has_composer(pane) {
            return None;
        }
        let session = pane.content.session().cloned();
        if self.writes_own(pane) {
            return self.terminals.get_mut(&session?)?.own.as_deref_mut();
        }
        match session {
            Some(session) => Some(self.drafts.entry(session).or_default()),
            None => {
                let mut starts = self.starts.iter_mut();
                let start = starts.find(|start| start.window == window);
                start?.draft.as_mut()
            }
        }
    }

    pub(super) fn draft_here(&mut self) -> Option<&mut Draft> {
        self.draft_mut(self.layout.focus())
    }

    /// The keyboard goes to the composer, to write.
    pub(super) fn write_here(&mut self) {
        let pane = self.pane_mut();
        pane.reading = false;
        if let Some(draft) = self.draft_here() {
            draft.editor.insert_near();
        }
    }

    /// The user goes to a session that asks something. Who does not write now
    /// does not once that is answered: the next key is a command, as before.
    pub(super) fn keep_mode_for(&mut self, session: &SessionRef) {
        let asks = self
            .info(session)
            .is_some_and(|info| info.status == Status::Blocked);
        if asks && self.is_vim() && self.mode() != Mode::Insert {
            let draft = self.drafts.entry(session.clone()).or_default();
            draft.editor.end_insert();
        }
    }

    pub(super) fn click_composer(&mut self, at: u32, extend: bool) {
        self.pane_mut().reading = false;
        let vim = self.is_vim();
        if let Some(draft) = self.draft_here() {
            if !extend {
                draft.editor.click(at);
                draft.editor.insert_here();
            } else if vim {
                draft.editor.extend(at);
            }
        }
    }

    pub(super) fn composer_mode(&self) -> Mode {
        if self.card_takes(self.pane()) {
            return Mode::Normal;
        }
        let Some(draft) = self.draft_of(self.pane()) else {
            return Mode::Normal;
        };
        match draft.editor.selects_lines() {
            _ if draft.editor.is_insert() => Mode::Insert,
            Some(true) => Mode::VisualLine,
            Some(false) => Mode::Visual,
            None => Mode::Normal,
        }
    }

    /// The keys of a command under way in it.
    pub(super) fn composer_pending(&self) -> Option<String> {
        let draft = self.draft_of(self.pane()).filter(|_| self.in_composer())?;
        Some(symbols(draft.editor.pending(), self.signs()))
    }

    // ── Keys ───────────────────────────────────────────────────────────

    /// The composer's mode, for its keys.
    pub(super) fn composer_scope(&self) -> Scope {
        let draft = self.draft_of(self.pane());
        match draft.map(|draft| &draft.editor) {
            Some(editor) if editor.is_insert() => Scope::Insert,
            Some(editor) if editor.selects_lines().is_some() => Scope::ComposerVisual,
            _ => Scope::Composer,
        }
    }

    /// False when the key belongs to the native field.
    pub(super) fn composer_key(&mut self, key: Key, event: u64, out: &mut Vec<Effect>) -> bool {
        if self.writes_own(self.pane()) {
            return self.own_words_key(key, out);
        }
        let Some(draft) = self.draft_here() else {
            return true;
        };
        if key.is(Code::Backspace) && draft.editor.is_empty() && draft.files.pop().is_some() {
            return true;
        }
        let is_insert = draft.editor.is_insert();
        if is_insert || !draft.is_empty() {
            draft.keyed = Some(Instant::now());
        }
        let taken = if is_insert {
            self.insert_key(key, out)
        } else {
            self.command_key(key, event, out);
            true
        };
        if !taken
            && key.text().is_some()
            && let Some(draft) = self.draft_here()
        {
            draft.begun = true;
        }
        if taken {
            self.offer(self.layout.focus(), out);
        }
        taken
    }

    fn insert_key(&mut self, key: Key, out: &mut Vec<Effect>) -> bool {
        self.typed_at = Some(Instant::now());
        let has_offers = self.has_offers();
        if has_offers {
            let moves = ["pick.next", "pick.previous"];
            if let Some(command) = self.keymap.means(Scope::Picker, key, &moves) {
                self.choose_offer(command == "pick.next");
                return true;
            }
        }
        // `jk` may stand for something, though both are typed.
        let begun = self.begun.take();
        let begun = begun.filter(|(_, since)| since.elapsed() < BEGUN);
        let mut keys = begun.map_or_else(Vec::new, |(keys, _)| keys);
        keys.push(key);
        let mut hit = self.keymap.look(Scope::Insert, &keys);
        if !hit.any() && keys.len() > 1 {
            keys.drain(..keys.len() - 1);
            hit = self.keymap.look(Scope::Insert, &keys);
        }
        if let Some(bind) = hit.bind {
            let bind = bind.clone();
            let typed = keys[..keys.len() - 1].iter();
            let typed = typed.filter(|key| key.text().is_some()).count() as u32;
            if let Some(draft) = self.draft_here().filter(|_| typed > 0) {
                draft.editor.replace_before(typed, "");
            }
            return match bind.does {
                Does::Command(name) if name.starts_with("insert.") => {
                    self.insert_command(name, out)
                }
                _ => {
                    self.run_bind(&bind, None, out);
                    true
                }
            };
        }
        let is_dead = hit.dead;
        if hit.more {
            self.begun = Some((keys, Instant::now()));
            return key.text().is_none();
        }
        if is_agents(key) {
            if !is_dead {
                self.press(key, out);
            }
            return true;
        }
        false
    }

    pub(super) fn is_draft_empty(&self) -> bool {
        self.draft_of(self.pane()).is_none_or(Draft::is_empty)
    }

    pub(super) fn has_offers(&self) -> bool {
        self.draft_of(self.pane())
            .and_then(|draft| draft.offering.as_ref())
            .is_some_and(|offering| !offering.rows.is_empty())
    }

    fn choose_offer(&mut self, down: bool) {
        let offering = self.draft_here().and_then(|draft| draft.offering.as_mut());
        if let Some(offering) = offering {
            let count = offering.rows.len();
            let by = if down { 1 } else { count - 1 };
            offering.chosen = (offering.chosen + by) % count;
        }
    }

    /// What the keys of Insert mode do. False when the key belongs to the native
    /// field after all.
    pub(super) fn insert_command(&mut self, command: &str, out: &mut Vec<Effect>) -> bool {
        let has_offers = self.has_offers();
        let vim = self.is_vim();
        if self.writes_own(self.pane()) && command == "insert.send" {
            self.answer_in_words(out);
            return true;
        }
        if command == "insert.leave" && (vim || !has_offers) && self.go_to_card() {
            return true;
        }
        let Some(draft) = self.draft_here() else {
            self.only_in_conversations();
            return true;
        };
        match command {
            "insert.send" if has_offers => self.take_offer(None, true, out),
            "insert.send" => self.send(out),
            "insert.newline" => draft.editor.write("\n"),
            "insert.complete" => self.take_offer(None, false, out),
            "insert.earlier" if draft.editor.on_first_line() => return self.go_back(true),
            "insert.later" if draft.editor.on_last_line() => return self.go_back(false),
            "insert.leave" => {
                if vim {
                    draft.offering = None;
                    draft.editor.end_insert();
                } else if has_offers {
                    draft.declined = draft.offering.take().map(|offering| offering.word);
                } else if !std::mem::take(&mut self.marks) && self.stop(out) {
                    let text = self.tr(
                        "Esc told the agent to stop",
                        "Escでエージェントに停止を伝えました",
                    );
                    self.say(text, false);
                }
            }
            "insert.delete_word" => draft.editor.delete_word(),
            "insert.delete_line" => draft.editor.delete_line_start(),
            "insert.clear" => self.clear_or_stop(out),
            _ => return false,
        }
        true
    }

    fn command_key(&mut self, key: Key, event: u64, out: &mut Vec<Effect>) {
        let scope = self.composer_scope();
        let ends = ["read.cancel", "agent.interrupt"];
        let ends = self.keymap.means(scope, key, &ends).is_some();
        let Some(draft) = self.draft_here() else {
            return;
        };
        if !draft.editor.waits() {
            return self.begin_edit(key, event, out);
        }
        if ends {
            return draft.editor.give_up();
        }
        if draft.editor.awaits_any() {
            return self.edit(key, out);
        }
        // The rest of a command under way: a key that was moved means there what
        // it means elsewhere.
        let hit = self.keymap.look(scope, &[key]);
        let spec = hit.command().and_then(command::find);
        let typed = spec.filter(|spec| spec.edits()).map(command::Spec::typed);
        match typed.and_then(key::parse) {
            Some(typed) => self.edit_with(None, &typed, out),
            None if hit.dead => {}
            None => self.edit(key, out),
        }
    }

    /// Hands a command to the field, with its number before it.
    pub(super) fn edit_with(&mut self, count: Option<u32>, keys: &[Key], out: &mut Vec<Effect>) {
        for digit in count
            .into_iter()
            .flat_map(|count| count.to_string().into_bytes())
        {
            self.edit(char::from(digit).into(), out);
        }
        for key in keys {
            self.edit(*key, out);
        }
        // A number alone is no command.
        let is_done = keys.is_empty();
        if let Some(draft) = self.draft_here().filter(|_| is_done) {
            draft.editor.give_up();
        }
    }

    /// `<Esc>` and what else means the same: takes back what is begun, and
    /// nothing else.
    pub(super) fn cancel_begun(&mut self, out: &mut Vec<Effect>) {
        if !self.in_composer() {
            return self.escape(out);
        }
        let Some(draft) = self.draft_here() else {
            return;
        };
        if draft.editor.is_busy() {
            draft.editor.give_up();
        } else if !self.go_to_card() {
            self.marks = false;
            self.say_what_stops();
        }
    }

    /// `<C-c>` in Normal mode: stops the agent and leaves the draft, unless
    /// something is begun.
    pub(super) fn interrupt_agent(&mut self, out: &mut Vec<Effect>) {
        if self.in_composer()
            && let Some(draft) = self.draft_here()
        {
            if draft.editor.is_busy() {
                draft.editor.give_up();
            } else if draft.waits {
                draft.waits = false;
            } else {
                self.stop(out);
            }
        } else if self.is_chat(self.pane()) && !self.sidebar.focused {
            self.stop(out);
        } else {
            self.cancel_begun(out);
        }
    }

    /// Out of whatever runs in the terminal here, or of Insert mode.
    pub(super) fn leave_terminal(&mut self, out: &mut Vec<Effect>) {
        if self.popup(self.pane()).is_some() {
            let pane = self.pane_mut();
            pane.dialog = false;
            pane.by_hand = false;
            pane.escaped = false;
            self.want_screen(false);
        }
        self.type_in_page(false);
        let pane = self.pane();
        if self.has_composer(pane) {
            let vim = self.is_vim();
            if let Some(draft) = self.draft_here().filter(|_| vim) {
                draft.offering = None;
                draft.editor.end_insert();
            }
        } else if matches!(pane.content, Content::Session(_)) && !pane.frozen && !self.is_chat(pane)
        {
            self.leave_shell(out);
        }
    }

    /// Shift-Tab in the agent's own field, which changes its mode.
    pub(super) fn press_next_mode(&mut self, out: &mut Vec<Effect>) {
        let key = Key {
            shift: true,
            ..Code::Tab.into()
        };
        self.press(key, out);
    }

    /// A key of a command in Normal or Visual mode.
    pub(super) fn edit(&mut self, key: Key, out: &mut Vec<Effect>) {
        let Some(draft) = self.draft_here() else {
            return;
        };
        let takes_back = !draft.editor.waits() && key.is(Code::Char('u'));
        let did = draft.editor.key(key);
        if takes_back
            && let Some((text, files)) = &mut draft.cleared
            && draft.editor.is(text)
        {
            draft.files.append(files);
            draft.cleared = None;
        }
        match did {
            Did::Done { copied: Some(text) } => self.copy(text, out),
            Did::Above => {
                self.go_back(true);
            }
            Did::Below => {
                self.go_back(false);
            }
            Did::Done { copied: None } | Did::Waits | Did::Nothing => {}
        }
    }

    /// Presses a key in the agent's own terminal.
    pub(super) fn press(&mut self, key: Key, out: &mut Vec<Effect>) {
        if let Content::Session(session) = &self.pane().content {
            out.push(Effect::Press {
                session: session.clone(),
                keys: vec![pressed(key)],
            });
        }
    }

    fn clear_or_stop(&mut self, out: &mut Vec<Effect>) {
        let Some(draft) = self.draft_here() else {
            return;
        };
        if draft.is_empty() {
            self.stop(out);
        } else {
            let files = std::mem::take(&mut draft.files);
            draft.cleared = Some((draft.editor.whole(), files));
            draft.editor.clear();
            draft.waits = false;
        }
    }

    /// `<Esc>` again and again is meant for the agent: says what is.
    pub(super) fn say_what_stops(&mut self) {
        if self.escapes < 2 || !self.may_stop(self.pane()) {
            return;
        }
        let keys = ["agent.interrupt", "agent.stop"].map(|command| self.keys_said(command));
        let mut keys = keys.into_iter().flatten();
        let text = match (keys.next(), keys.next()) {
            (Some(one), Some(other)) => self
                .tr(
                    "{} or {also} stops the agent",
                    "エージェントは {} か {also} で止まります",
                )
                .replace("{}", &one)
                .replace("{also}", &other),
            (Some(one), None) => self
                .tr("{} stops the agent", "エージェントは {} で止まります")
                .replace("{}", &one),
            _ => return,
        };
        self.say(&text, false);
    }

    /// Stops the agent; false when it does not work.
    pub(super) fn stop(&mut self, out: &mut Vec<Effect>) -> bool {
        let pane = self.pane();
        if !self.may_stop(pane) {
            return false;
        }
        if let Content::Session(session) = &pane.content {
            out.push(Effect::Stop(session.clone()));
        }
        true
    }

    // ── What was sent before ───────────────────────────────────────────

    /// False when there is nothing that way.
    fn go_back(&mut self, up: bool) -> bool {
        let said: Vec<String> = match &self.pane().content {
            Content::Session(session) => self
                .blocks
                .get(session)
                .into_iter()
                .flatten()
                .filter(|block| block.user)
                .map(|block| block.text.clone())
                .collect(),
            _ => Vec::new(),
        };
        let Some(draft) = self.draft_here() else {
            return false;
        };
        // The conversation has them too, but not commands.
        let mut before = said;
        before.retain(|text| !draft.sent.contains(text));
        before.extend(draft.sent.iter().cloned());
        let text = draft.editor.whole();
        let back = draft.back.take().filter(|(_, shown, _)| *shown == text);
        let (step, written) = match back {
            // There may be fewer by now, as after `/clear`.
            Some((step, _, written)) => (step.min(before.len() + 1), written),
            None => (0, text),
        };
        let step = match (up, step) {
            (true, step) if step < before.len() => step + 1,
            (false, step) if step > 0 => step - 1,
            (_, 0) => return false,
            (_, step) => {
                let shown = draft.editor.whole();
                draft.back = Some((step, shown, written));
                return true;
            }
        };
        if step == 0 {
            draft.editor.set(&written);
            return true;
        }
        let shown = before.swap_remove(before.len() - step);
        draft.editor.set(&shown);
        draft.back = Some((step, shown, written));
        true
    }

    // ── Sending ────────────────────────────────────────────────────────

    pub(super) fn send_or_stop(&mut self, out: &mut Vec<Effect>) {
        if self.writes_own(self.pane()) {
            return self.answer_in_words(out);
        }
        let is_empty = self.draft_here().is_none_or(|draft| draft.is_empty());
        if is_empty {
            self.stop(out);
        } else {
            self.send(out);
        }
    }

    fn send(&mut self, out: &mut Vec<Effect>) {
        let Some(draft) = self.draft_here() else {
            return;
        };
        if draft.editor.whole().trim().is_empty() && draft.files.is_empty() {
            // Empty lines are nothing to keep either.
            draft.editor.set("");
            if self.keeps_field(self.pane()) {
                self.say_again();
            }
            return;
        }
        let pane = self.pane();
        let Content::Session(session) = &pane.content else {
            // It is still on its way.
            if let Some(draft) = self.draft_here() {
                draft.waits = true;
            }
            return;
        };
        let session = session.clone();
        let is_coming = self.fresh.contains(&session) || self.is_starting(&session);
        let asks = self.asks_something(&session);
        if asks || is_coming && !self.takes_input(&session) {
            if let Some(draft) = self.draft_here() {
                draft.waits = true;
            }
            return;
        }
        self.send_draft(&session, out);
    }

    fn send_draft(&mut self, session: &SessionRef, out: &mut Vec<Effect>) {
        let Some(draft) = self.drafts.get_mut(session) else {
            return;
        };
        let written = draft.editor.whole().trim().to_string();
        let files = std::mem::take(&mut draft.files);
        // A command has to stand first to be one.
        let is_command = is_command(&written);
        let mut parts: Vec<String> = files.iter().map(|file| file.path.clone()).collect();
        if !written.is_empty() {
            parts.insert(if is_command { 0 } else { parts.len() }, written.clone());
        }
        let text = parts.join(if is_command { " " } else { "\n" });
        draft.sent.retain(|sent| *sent != written);
        if !written.is_empty() {
            draft.sent.push(written.clone());
        }
        if draft.sent.len() > SENT {
            draft.sent.remove(0);
        }
        draft.editor.set("");
        draft.waits = false;
        draft.keyed = None;
        draft.back = None;
        draft.offering = None;
        if is_command && let Some(terminal) = self.terminals.get_mut(session) {
            terminal.commanded = Some(Instant::now());
        }
        self.post(session, written, files);
        out.push(Effect::Send {
            session: session.clone(),
            text: self.for_hub(session, &text).into_owned(),
        });
    }

    /// Adds to what is written to an agent, on lines of its own.
    pub(super) fn add_to_draft(&mut self, session: SessionRef, text: &str) {
        let draft = self.drafts.entry(session).or_default();
        let before = draft.editor.whole();
        let before = before.trim_end();
        let gap = if before.is_empty() { "" } else { "\n\n" };
        draft.editor.set(&format!("{before}{gap}{text}"));
    }

    /// What a file of a message, sent or not, is called.
    pub(super) fn file_name(&self, session: &SessionRef, path: &str) -> Option<String> {
        let written = self.drafts.get(session).into_iter();
        let written = written.flat_map(|draft| &draft.files);
        let sent = self.blocks.get(session).into_iter().flatten();
        written
            .chain(sent.flat_map(|block| &block.files))
            .find(|file| file.path == path)
            .map(|file| file.name.clone())
    }

    pub(super) fn attach(&mut self, out: &mut Vec<Effect>) {
        let window = self.layout.focus();
        if self.writes_own(self.pane()) {
            // An answer is words alone.
        } else if self.has_composer(self.pane()) {
            out.push(Effect::Attach { window });
        } else {
            self.only_in_conversations();
        }
    }

    pub(super) fn detach(&mut self, index: u32) {
        if let Some(draft) = self.draft_here()
            && (index as usize) < draft.files.len()
        {
            draft.files.remove(index as usize);
        }
    }

    pub(super) fn only_in_conversations(&mut self) {
        let text = self.tr(
            "This works in a conversation",
            "会話を表示しているときに使えます",
        );
        self.say(text, false);
    }

    // ── Offers ─────────────────────────────────────────────────────────

    pub(super) fn offer_commands(&mut self, out: &mut Vec<Effect>) {
        let Some(draft) = self.draft_here() else {
            return self.only_in_conversations();
        };
        let text = draft.editor.whole();
        if !text.is_empty() && !text.starts_with('/') {
            let text = self.tr(
                "Commands need an empty field",
                "コマンドを使うには入力欄を空にしてください",
            );
            return self.say(text, false);
        }
        self.write_here();
        if let Some(draft) = self.draft_here()
            && text.is_empty()
        {
            draft.editor.write("/");
        }
        self.offer(self.layout.focus(), out);
    }

    /// Offers what may complete the word before the cursor.
    fn offer(&mut self, window: WindowId, out: &mut Vec<Effect>) {
        if self.panes.get(&window).is_some_and(|p| self.writes_own(p)) {
            return;
        }
        let session = self
            .panes
            .get(&window)
            .and_then(|pane| pane.content.session().cloned());
        let Some(draft) = self.draft_mut(window) else {
            return;
        };
        let before = draft.editor.before_cursor();
        let word = before
            .rsplit(char::is_whitespace)
            .next()
            .unwrap_or_default()
            .to_string();
        let is_command = word.starts_with('/') && draft.editor.is(&word);
        let is_offered = is_command || word.starts_with('@');
        if draft.declined.as_ref() != Some(&word) {
            draft.declined = None;
        }
        if !draft.editor.is_insert() || !is_offered || draft.declined.is_some() {
            draft.offering = None;
            return;
        }
        let Some(session) = session else { return };
        if draft.offering.as_ref().is_some_and(|old| old.word == word) {
            return;
        }
        let old = draft.offering.take();
        let sessions = word.strip_prefix('@');
        let sessions = sessions.map(|query| self.sessions_for(&session, query));
        let Some(draft) = self.draft_mut(window) else {
            return;
        };
        let is_new = old
            .as_ref()
            .is_none_or(|old| old.word.starts_with('/') != is_command);
        // The files there were, until the others come.
        let old = old.filter(|_| !is_new).map(|old| old.rows);
        let old = old.into_iter().flatten().filter(|offer| !offer.is_session);
        draft.offering = Some(Offering {
            word,
            rows: sessions.into_iter().flatten().chain(old).collect(),
            chosen: 0,
        });
        if !is_command {
            self.find_since = Some(Instant::now());
            return;
        }
        if is_new {
            out.push(Effect::AskCommands(session));
        }
        self.refresh_commands(window);
    }

    fn refresh_commands(&mut self, window: WindowId) {
        let commands = self
            .panes
            .get(&window)
            .and_then(|pane| pane.content.session())
            .and_then(|session| self.agent_commands.get(session))
            .cloned()
            .unwrap_or_default();
        let Some(offering) = self
            .draft_mut(window)
            .and_then(|draft| draft.offering.as_mut())
        else {
            return;
        };
        let Some(query) = offering.word.strip_prefix('/') else {
            return;
        };
        let chosen = offering.rows.get(offering.chosen);
        let chosen = chosen
            .filter(|_| offering.chosen > 0)
            .map(|offer| offer.text.clone());
        let mut rows: Vec<_> = commands
            .into_iter()
            .filter_map(|AgentCommand { name, detail }| {
                let found = fuzzy::find(query, name.strip_prefix('/').unwrap_or(&name))?;
                let shift = u32::from(name.starts_with('/'));
                let order = (name != offering.word, -found.score);
                let offer = Offer {
                    text: name.clone(),
                    row: PickerRow {
                        text: name,
                        detail,
                        matched: found.at.into_iter().map(|at| at + shift).collect(),
                        ..PickerRow::default()
                    },
                    is_session: false,
                };
                Some((order, offer))
            })
            .collect();
        rows.sort_by_key(|(order, _)| *order);
        offering.rows = rows.into_iter().map(|(_, row)| row).collect();
        offering.chosen = chosen
            .and_then(|name| offering.rows.iter().position(|offer| offer.text == name))
            .unwrap_or(0);
    }

    /// The pause in typing after `@` came.
    pub(super) fn find_offers(&mut self, out: &mut Vec<Effect>) {
        let Content::Session(session) = &self.pane().content else {
            return;
        };
        let session = session.clone();
        let query = self
            .draft_here()
            .and_then(|draft| draft.offering.as_ref()?.word.strip_prefix('@'))
            .map(Into::into);
        if let Some(query) = query {
            self.asks += 1;
            out.push(Effect::Find {
                ask: self.asks,
                session,
                text: false,
                query,
            });
        }
    }

    pub(super) fn offer_files(&mut self, found: Vec<Found>) {
        let Some(offering) = self.draft_here().and_then(|draft| draft.offering.as_mut()) else {
            return;
        };
        let Some(query) = offering.word.strip_prefix('@') else {
            return;
        };
        let files = found.into_iter().map(|Found { path, .. }| Offer {
            text: format!("@{path}"),
            row: PickerRow {
                icon: Some(icon::file(&path).into()),
                matched: fuzzy::find(query, &path)
                    .map(|found| found.at)
                    .unwrap_or_default(),
                text: path,
                ..PickerRow::default()
            },
            is_session: false,
        });
        let files: Vec<_> = files.collect();
        offering.rows.retain(|offer| offer.is_session);
        // One of the sessions may have been chosen meanwhile.
        if offering.chosen >= offering.rows.len() {
            offering.chosen = 0;
        }
        offering.rows.extend(files);
    }

    /// The other sessions of the machine that `query` may stand for: the one of
    /// that number first, then in the order of the sidebar.
    fn sessions_for(&self, here: &SessionRef, query: &str) -> Vec<Offer> {
        let sessions = self.sessions().filter(|(machine, info)| {
            machine.id == here.machine && machine.protocol >= MENTIONS && info.id != here.session
        });
        // What it is written as finds them, too.
        let word = query.strip_prefix(SESSION);
        let is_begun = query.len() > 2 && SESSION.starts_with(query);
        let query = word.unwrap_or(if is_begun { "" } else { query });
        let search = Search::new(query.into(), false, false);
        let mut offers: Vec<_> = sessions
            .filter_map(|(machine, info)| {
                let number = self.number_of(&SessionRef::of(machine, info));
                let mut text = format!("{number}  {}", label(info));
                if let Some(title) = info.title.as_ref().filter(|title| **title != info.name) {
                    text = format!("{text}  {title}");
                }
                let found = search.in_line(&text).flat_map(|(from, to)| from..to);
                let matched: Vec<u32> = found.collect();
                if matched.is_empty() && !query.is_empty() {
                    return None;
                }
                let folder = info.cwd.as_deref();
                let folder = folder.map(|cwd| short(cwd, self.home(&machine.id)));
                let offer = Offer {
                    text: format!("{MENTION}{number}"),
                    row: PickerRow {
                        text,
                        detail: folder.unwrap_or_default(),
                        matched,
                        status: Some(info.status),
                        icon: Some(icon::agent(info.agent.as_deref())),
                        ..PickerRow::default()
                    },
                    is_session: true,
                };
                Some((number != query, offer))
            })
            .collect();
        offers.sort_by_key(|(is_other, _)| *is_other);
        let most = if word.is_some() || is_begun {
            usize::MAX
        } else {
            SESSIONS
        };
        offers
            .into_iter()
            .map(|(_, offer)| offer)
            .take(most)
            .collect()
    }

    /// Writes out the chosen offer, or this one; `run` sends a command at
    /// once.
    pub(super) fn take_offer(&mut self, index: Option<u32>, run: bool, out: &mut Vec<Effect>) {
        let Some(draft) = self.draft_here() else {
            return;
        };
        let Some(offering) = draft.offering.take() else {
            return;
        };
        let chosen = index.map_or(offering.chosen, |index| index as usize);
        let Some(offer) = offering.rows.get(chosen) else {
            draft.offering = Some(offering);
            return;
        };
        draft.editor.insert_here();
        let count = length(&offering.word);
        if run && offering.word.starts_with('/') {
            draft.editor.replace_before(count, &offer.text);
            self.send(out);
        } else {
            let text = format!("{} ", offer.text);
            draft.editor.replace_before(count, &text);
        }
    }

    // ── Questions and the agent's own screen ───────────────────────────

    pub(super) fn question_key(
        &mut self,
        session: &SessionRef,
        key: Key,
        event: u64,
        out: &mut Vec<Effect>,
    ) {
        let does = self.keymap.look(Scope::Card, &[key]).command();
        let is_armed = self.question_here.as_ref().is_some_and(Seen::is_armed);
        let takes_text = !is_armed || !self.is_vim();
        if takes_text && let Some(draft) = self.drafts.get_mut(session) {
            // It came up under the fingers, or letters are always text: this is the
            // first of one, which the app hands to the field once that is there.
            let begins = |c: char| !c.is_ascii_digit() && c != ' ';
            if draft.editor.is_insert() && key.text().is_some_and(begins) && event != NO_EVENT {
                draft.keyed = Some(Instant::now());
                if let Some(terminal) = self.terminals.get_mut(session) {
                    terminal.led = false;
                }
                let events = vec![event];
                out.push(Effect::Retype { events });
                return;
            }
        }
        if does == Some("card.leave") {
            // Whatever comes after the answer, one is in Normal mode now.
            if self.is_vim()
                && let Some(draft) = self.drafts.get_mut(session)
            {
                draft.editor.end_insert();
            }
            // Back to the text he came from.
            if self.go_to_text() {
                return;
            }
            if !self.is_vim() {
                // To the agent it would mean no.
                let text = self.tr(
                    "Answer with a number, or with ↑ ↓ and Enter",
                    "番号、または ↑ ↓ と Enter で回答できます",
                );
                return self.say(text, false);
            }
        }
        // The rest of what was typed when it came up is no answer.
        let is_its = does.is_some_and(|name| name.starts_with("card."));
        let is_writing = || {
            let draft = self.drafts.get(session);
            draft.is_some_and(|draft| draft.editor.is_insert())
        };
        if !is_armed && (is_its || !key.is_chord() && is_writing()) {
            if is_its && does != Some("card.leave") {
                self.say_again();
            }
            return;
        }
        if self.is_mistyped() {
            return;
        }
        match does.filter(|name| name.starts_with("card.")) {
            Some(command) => {
                if !self.does_on_card(session, command, out) {
                    self.mistyped = Some(Instant::now());
                }
            }
            None if self.begins(Scope::Card, key, event, out) => {}
            None => self.mistyped = Some(Instant::now()),
        }
    }

    /// What a key of the card does. False when it means nothing on this one.
    pub(super) fn does_on_card(
        &mut self,
        session: &SessionRef,
        command: &str,
        out: &mut Vec<Effect>,
    ) -> bool {
        let question = self.question_shown(self.pane());
        let count = question.map_or(0, |question| question.choices.len() as u32);
        let is_cut = question.is_some_and(|question| question.cut);
        let says_nothing = question.is_some_and(says_nothing);
        let Some(terminal) = self.terminals.get_mut(session) else {
            return false;
        };
        let is_read = terminal.read == Some(true) || says_nothing;
        if terminal.answered.is_some() {
            return true;
        }
        let is_whole = is_cut && terminal.whole;
        match command {
            "card.next" | "card.previous" => {
                // The offer to show all of it stands before the first answer.
                let offers = u32::from(is_cut);
                let all = (count + offers).max(1);
                let at = if is_whole {
                    0
                } else {
                    terminal.chosen + offers
                };
                let by = if command == "card.next" { 1 } else { all - 1 };
                let to = (at + by) % all;
                terminal.whole = to < offers;
                terminal.chosen = to.saturating_sub(offers);
            }
            "card.answer" if is_whole => self.pane_mut().by_hand = true,
            // What is out of sight is read before it is allowed.
            "card.answer" if !is_read => out.push(Effect::ScrollCard {
                window: Some(self.layout.focus()),
                by: Scroll::HalfPages(2),
            }),
            "card.answer" => {
                let chosen = terminal.chosen;
                self.answer(chosen, out);
            }
            "card.dialog" => self.pane_mut().by_hand = true,
            "card.half_down" | "card.half_up" => {
                let window = Some(self.layout.focus());
                out.push(half_a_page(window, command));
            }
            command => {
                let number = command
                    .strip_prefix("card.")
                    .and_then(|at| at.parse::<u32>().ok());
                match number.filter(|number| (1..=count).contains(number)) {
                    Some(number) => self.answer(number - 1, out),
                    None => return false,
                }
            }
        }
        true
    }

    /// Whether the end of what [`crate::Window::question`] is about is on show,
    /// to be told whenever its card was laid out or scrolled, with its
    /// [`QuestionCard::ask`]. Once it was, `<CR>` gives the chosen answer, and
    /// before it reads on. True when that changes what is drawn.
    pub fn set_card_view(&mut self, window: WindowId, ask: &str, ends: bool) -> bool {
        let session = self
            .panes
            .get(&window)
            .and_then(|pane| pane.content.session());
        let Some(terminal) = session.cloned().and_then(|of| self.terminals.get_mut(&of)) else {
            return false;
        };
        let is_it = terminal
            .question
            .as_ref()
            .is_some_and(|question| question.seen == ask);
        // What was read once stays so.
        if !is_it || terminal.read == Some(true) || terminal.read == Some(ends) {
            return false;
        }
        let was = terminal.read.replace(ends);
        !(was.is_none() && ends)
    }

    /// `<CR>` reads on.
    pub(super) fn reads_on(&self, pane: &Pane) -> bool {
        let question = self.question_shown(pane);
        let terminal = self.chat_terminal(pane);
        question.is_some_and(|question| !says_nothing(question))
            && terminal.is_some_and(|one| {
                let offers = one.whole && question.is_some_and(|question| question.cut);
                one.read == Some(false) && !offers
            })
    }

    pub(super) fn scroll_keys(&self) -> ScrollKeys {
        let shown = |command| {
            let keys = self.keymap.key_of(Scope::Card, command);
            keys.map_or(String::new(), |keys| symbols(keys, self.signs()))
        };
        ScrollKeys {
            down: shown("card.half_down"),
            up: shown("card.half_up"),
            on: String::new(),
        }
    }

    /// The answer whose number this key is, from 0.
    pub(super) fn answer_of(&self, key: Key) -> Option<u32> {
        const ANSWERS: [&str; 9] = [
            "card.1", "card.2", "card.3", "card.4", "card.5", "card.6", "card.7", "card.8",
            "card.9",
        ];
        let command = self.keymap.means(Scope::Card, key, &ANSWERS)?;
        let at = ANSWERS.iter().position(|answer| *answer == command)?;
        Some(at as u32)
    }

    /// When the card on show takes keys again, after others were typed.
    pub(super) fn card_until(&self) -> Option<Instant> {
        let pane = self.pane();
        self.mistyped
            .filter(|_| self.card_takes(pane))
            .map(|since| since + TYPING)
    }

    /// When the field here, in which nothing is left, gives way to a question,
    /// also to one that is still on its way.
    pub(super) fn field_until(&self) -> Option<Instant> {
        let pane = self.pane();
        let session = pane.content.session().filter(|_| self.is_chat(pane))?;
        let draft = self.message_of(pane).filter(|draft| draft.is_empty())?;
        let since = draft.keyed.filter(|_| self.asks_something(session))?;
        Some(since + TYPING)
    }

    pub(super) fn leave_field(&mut self) {
        let session = self.pane().content.session().cloned();
        if let Some(draft) = session.and_then(|of| self.drafts.get_mut(&of)) {
            draft.keyed = None;
        }
    }

    /// A key right after one that meant nothing on a card means nothing
    /// either: it is a word, and no answer.
    pub(super) fn is_mistyped(&mut self) -> bool {
        let goes_on = |at: &mut Instant| at.elapsed() < TYPING;
        self.mistyped = self.mistyped.take_if(goes_on).map(|_| Instant::now());
        self.mistyped.is_some()
    }

    pub(super) fn answer(&mut self, index: u32, out: &mut Vec<Effect>) {
        if self.question_shown(self.pane()).is_none() {
            return;
        }
        let Content::Session(session) = &self.pane().content else {
            return;
        };
        let session = session.clone();
        if self.machine_problem(&session) {
            return;
        }
        let Some(terminal) = self.terminals.get_mut(&session) else {
            return;
        };
        if terminal.answered.is_some() {
            return;
        }
        let choice = terminal
            .question
            .as_ref()
            .and_then(|question| question.choices.get(index as usize));
        let Some(choice) = choice else { return };
        if choice.writes {
            terminal.chosen = index;
            terminal.whole = false;
            terminal.writing = true;
            let own = terminal.own.get_or_insert_default();
            own.editor.insert_near();
            return;
        }
        let keys = choice.keys.clone();
        self.give_answer(session, keys, None, out);
    }

    fn give_answer(
        &mut self,
        session: SessionRef,
        keys: Vec<String>,
        text: Option<String>,
        out: &mut Vec<Effect>,
    ) {
        let Some(terminal) = self.terminals.get_mut(&session) else {
            return;
        };
        terminal.writing = false;
        terminal.own = None;
        if let Some(question) = &terminal.question {
            let seen = question.seen.clone();
            // It may ask something else right after. The card stays until
            // that is known, so that nothing flickers and no key goes astray.
            terminal.answered = Some(seen.clone());
            terminal.tries = 0;
            terminal.awaited = true;
            terminal.ask_again = Some(Instant::now());
            terminal.unsaid += 1;
            terminal.replied = Some(Instant::now());
            terminal.may_ask = terminal.replied;
            out.push(Effect::Answer {
                session,
                seen,
                keys,
                text,
            });
        }
    }

    /// The field for the user's own words has no modes. False when the key
    /// belongs to it.
    fn own_words_key(&mut self, key: Key, out: &mut Vec<Effect>) -> bool {
        self.typed_at = Some(Instant::now());
        let Some(draft) = self.draft_here() else {
            return true;
        };
        let is_empty = draft.editor.is_empty();
        let own = [
            "insert.send",
            "insert.leave",
            "insert.clear",
            "insert.delete_word",
            "insert.delete_line",
            "insert.newline",
            "insert.complete",
        ];
        let command = self.keymap.means(Scope::Insert, key, &own);
        match command {
            Some("insert.send") => self.answer_in_words(out),
            Some("insert.clear") if !is_empty => {
                self.insert_command("insert.clear", out);
            }
            Some("insert.leave" | "insert.clear") => {
                if let Content::Session(session) = &self.pane().content
                    && let Some(terminal) = self.terminals.get_mut(&session.clone())
                {
                    terminal.writing = false;
                    // The next key is meant for the card.
                    self.typed_at = None;
                }
            }
            Some(command @ ("insert.delete_word" | "insert.delete_line")) => {
                self.insert_command(command, out);
            }
            // It is one line, and nothing here is the agent's.
            Some(_) => {}
            None => return is_agents(key),
        }
        true
    }

    fn answer_in_words(&mut self, out: &mut Vec<Effect>) {
        let words = self.draft_here().map(|draft| draft.editor.whole());
        let words = words.unwrap_or_default();
        // A line end would send the first line alone.
        let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
        let Content::Session(session) = &self.pane().content else {
            return;
        };
        let session = session.clone();
        if words.is_empty() || self.machine_problem(&session) {
            return;
        }
        let chosen = self.terminals.get(&session).and_then(|terminal| {
            let choices = &terminal.question.as_ref()?.choices;
            choices.get(terminal.chosen as usize)
        });
        if let Some(choice) = chosen {
            let keys = choice.keys.clone();
            self.give_answer(session, keys, Some(words), out);
        }
    }

    pub(super) fn open_dialog(&mut self) {
        if !self.has_screen() {
            return self.only_in_conversations();
        }
        let pane = self.pane_mut();
        pane.dialog = !pane.dialog;
        pane.escaped = false;
    }

    /// Whether the focused conversation has a screen of its agent to open.
    pub(super) fn has_screen(&self) -> bool {
        let session = self.pane().content.session();
        self.is_chat(self.pane())
            && session
                .and_then(|session| self.terminals.get(session))
                .is_some_and(|terminal| terminal.info.rows > 0)
    }

    /// The second `<Esc>` in a row leaves the agent's screen the user
    /// opened; the first is the agent's.
    pub(super) fn leaves_dialog(&mut self, key: Key) -> bool {
        let pane = self.pane_mut();
        let is_esc = key.is(Code::Esc);
        let leaves = pane.dialog && pane.escaped && is_esc;
        pane.escaped = is_esc && !leaves;
        pane.dialog &= !leaves;
        leaves
    }

    /// A click beside the popup.
    pub(super) fn leave_popup(&mut self) {
        if self.popup(self.pane()).is_none() {
            return;
        }
        let pane = self.pane_mut();
        if pane.dialog {
            pane.dialog = false;
        } else if pane.by_hand {
            // Back to the card, when there is one.
            pane.by_hand = false;
        } else {
            self.want_screen(false);
        }
    }

    // ── What is drawn ──────────────────────────────────────────────────

    pub(super) fn may_stop(&self, pane: &Pane) -> bool {
        let session = pane.content.session().filter(|_| self.is_chat(pane));
        self.said_activity(pane).is_some() || session.is_some_and(|session| self.works(session))
    }

    fn chat_terminal(&self, pane: &Pane) -> Option<&super::Terminal> {
        if !self.is_chat(pane) {
            return None;
        }
        self.terminals.get(pane.content.session()?)
    }

    /// What the agent says that it does.
    fn said_activity(&self, pane: &Pane) -> Option<&str> {
        let agent = self.chat_terminal(pane)?.info.agent.as_ref()?;
        agent.activity.as_deref()
    }

    /// The same, or that it is on its way.
    pub(super) fn activity(&self, pane: &Pane) -> Option<String> {
        if self.chat_terminal(pane)?.info.starting {
            return Some(self.tr("Starting…", "起動しています…").into());
        }
        self.said_activity(pane).map(Into::into)
    }

    pub(super) fn popup(&self, pane: &Pane) -> Option<Popup> {
        let terminal = self.chat_terminal(pane)?;
        let last = terminal.info.rows.checked_sub(1)?;
        let all = Rows {
            top: 0,
            bottom: last,
        };
        let rows = if pane.dialog {
            all
        } else if !terminal.wanted && !pane.by_hand {
            return None;
        } else if terminal.asks {
            if terminal.awaited || self.question_shown(pane).is_some() {
                return None;
            }
            terminal.info.input.map_or(all, |input| Rows {
                top: input.top.min(last),
                bottom: input.bottom.min(last),
            })
        } else if terminal.blank {
            all
        } else {
            return None;
        };
        Some(Popup {
            title: self.agent_title(pane),
            rows,
            whole: rows == all,
        })
    }

    /// A window would say where the agent waits, but that its question may
    /// still come.
    pub(super) fn hides_notice(&self, session: &SessionRef) -> bool {
        self.panes.values().any(|pane| {
            let terminal = self.chat_terminal(pane);
            pane.content.session() == Some(session)
                && terminal.is_some_and(|terminal| terminal.info.rows > 0)
                && self.popup(pane).is_none()
                && (self.question_shown(pane).is_none()
                    || terminal.is_some_and(|terminal| terminal.answered.is_some()))
        })
    }

    /// The agent shows something that is not here.
    fn waits_on_screen(&self, pane: &Pane) -> bool {
        let Some(terminal) = self.chat_terminal(pane) else {
            return false;
        };
        let is_here = self.popup(pane).is_some() || self.question_shown(pane).is_some();
        let is_known = !terminal.awaited || terminal.asks && !terminal.is_read();
        !is_here && terminal.info.rows > 0 && is_known && (terminal.asks || terminal.blank)
    }

    /// The same in words, and how one gets to see it: once no question for a
    /// card can come of it any more.
    ///
    /// Beside a question it says which key leads there from the text.
    pub(super) fn notice(&self, pane: &Pane) -> Option<Message> {
        let terminal = self.chat_terminal(pane)?;
        if self.keeps_field(pane) {
            let is_insert = self.message_of(pane).is_some_and(|d| d.editor.is_insert());
            let (scope, command) = if is_insert {
                (Scope::Insert, "insert.leave")
            } else {
                (Scope::Composer, "read.cancel")
            };
            let keys = capped(&symbols(self.keymap.key_of(scope, command)?, self.signs()));
            let text = self.tr(
                "{keys} goes to the question: your text stays, nothing stops",
                "{keys} で質問に移ります。文章は残り、何も止まりません",
            );
            let (text, keys) = uncapped(&text.replace("{keys}", &keys));
            return Some(Message {
                text,
                keys,
                error: false,
                command: String::new(),
            });
        }
        if self.has_text_below(pane) {
            let keys = self.keymap.key_of(Scope::Card, "card.leave")?;
            let keys = capped(&symbols(keys, self.signs()));
            let text = self.tr(
                "Go back to your text with {keys}",
                "{keys} で書きかけの文章に戻ります",
            );
            let (text, keys) = uncapped(&text.replace("{keys}", &keys));
            return Some(Message {
                text,
                keys,
                error: false,
                command: String::new(),
            });
        }
        if !self.waits_on_screen(pane) || terminal.asks && terminal.is_read() {
            return None;
        }
        let text = if terminal.asks {
            self.tr(
                "{} waits for an answer on its own screen: {keys} opens it",
                "{}が独自の画面で返事を待っています。{keys} で開きます",
            )
        } else {
            self.tr(
                "{} shows a screen of its own: {keys} opens it",
                "{}が独自の画面を表示しています。{keys} で開きます",
            )
        };
        let keys = self.keymap.key_of(Scope::Card, "card.dialog");
        let keys = keys.map(|keys| capped(&symbols(keys, self.signs())));
        let keys = keys.or_else(|| self.keys_said("agent.dialog"));
        let text = text.replace("{}", &self.agent_title(pane));
        let text = text.replace("{keys}", &keys.unwrap_or_default());
        let (text, keys) = uncapped(&text);
        Some(Message {
            text,
            keys,
            error: false,
            command: "agent.dialog".into(),
        })
    }

    /// Opens what the agent shows of its own.
    pub(super) fn see_screen(&mut self) {
        self.want_screen(true);
    }

    fn want_screen(&mut self, wanted: bool) {
        let session = self.pane().content.session().cloned();
        if let Some(terminal) = session.and_then(|of| self.terminals.get_mut(&of)) {
            terminal.wanted = wanted;
        }
    }

    /// The key of the notice, wherever in the conversation the keyboard is.
    pub(super) fn sees_screen(&mut self, key: Key) -> bool {
        let is_its = self.keymap.look(Scope::Card, &[key]).command() == Some("card.dialog");
        let sees = is_its
            && !self.sidebar.focused
            && !self.has_offers()
            && self.waits_on_screen(self.pane());
        if sees {
            self.see_screen();
        }
        sees
    }

    pub(super) fn card(&self, pane: &Pane) -> Option<QuestionCard> {
        let question = self.question_shown(pane)?;
        let terminal = self.chat_terminal(pane)?;
        let chosen = terminal.chosen;
        let info = self.info(pane.content.session()?);
        let agent = info.and_then(|info| info.agent.as_deref());
        Some(QuestionCard {
            agent: self.agent_title(pane),
            agent_icon: icon::agent(agent),
            kind: question.kind,
            icon: icon::question(question.kind).into(),
            title: question.title.clone(),
            text: question.text.clone(),
            code: question.code.clone(),
            cut: question.cut,
            whole: question.cut && terminal.whole && !self.keeps_field(pane),
            choices: question
                .choices
                .iter()
                .map(|choice| CardChoice {
                    label: choice.label.clone(),
                    detail: choice.detail.clone(),
                    kind: choice.kind,
                    writes: choice.writes,
                })
                .collect(),
            chosen: if self.keeps_field(pane) {
                question.choices.len() as u32
            } else {
                chosen.min(question.choices.len() as u32 - 1)
            },
            writing: self.writes_own(pane) || self.keeps_field(pane),
            ask: question.seen.clone(),
            scroll_keys: ScrollKeys {
                on: if self.reads_on(pane) {
                    let keys = self.keymap.key_of(Scope::Card, "card.answer");
                    keys.map_or(String::new(), |keys| symbols(keys, self.signs()))
                } else {
                    String::new()
                },
                ..self.scroll_keys()
            },
        })
    }

    /// What a waiting session asks, or what a working one does, in a line. Of
    /// one the app does not hear of now it is not known what it does.
    pub(super) fn note(
        &self,
        session: &SessionRef,
        info: &SessionInfo,
        is_heard: bool,
    ) -> Option<String> {
        info.agent.as_ref()?;
        let terminal = self.terminals.get(session);
        let line = |text: &str| {
            let line = text.lines().map(str::trim).find(|line| !line.is_empty());
            line.map(str::to_string)
        };
        match info.status {
            Status::Blocked => {
                let question = terminal?.question.as_ref()?;
                let title = question.title.as_deref().and_then(line);
                let code = question.code.as_deref().and_then(line);
                let is_approval = question.kind == QuestionKind::Approval;
                match (title, code.filter(|_| is_approval)) {
                    (Some(title), Some(code)) => Some(format!("{title}: {code}")),
                    (None, Some(code)) => Some(code),
                    (title, None) => line(&question.text).or(title),
                }
            }
            Status::Working => {
                let terminal = terminal.filter(|_| is_heard);
                let agent = terminal.and_then(|terminal| terminal.info.agent.as_ref());
                let activity = agent.and_then(|agent| line(agent.activity.as_deref()?));
                activity.or_else(|| {
                    let blocks = self.blocks.get(session).filter(|_| is_heard)?;
                    running(blocks).map(Step::said)
                })
            }
            _ => None,
        }
    }

    pub(super) fn harness_title(&self, machine: &str, name: &str) -> String {
        self.start_options
            .get(machine)
            .into_iter()
            .flat_map(|options| &options.harnesses)
            .find(|harness| harness.name == name)
            .map_or_else(|| name.into(), |harness| harness.title.clone())
    }

    fn agent_title(&self, pane: &Pane) -> String {
        let named = pane.content.session().and_then(|session| {
            let name = self.info(session)?.agent.as_deref()?;
            Some(self.harness_title(&session.machine, name))
        });
        named.or_else(|| pane.harness.clone()).unwrap_or_default()
    }

    pub(super) fn composer(&self, pane: &Pane) -> Option<Composer> {
        let draft = self.draft_of(pane)?;
        if self.writes_own(pane) {
            return Some(Composer {
                draft: draft.number,
                text: draft.native.0.clone(),
                revision: draft.revision,
                cursor: draft.native.1,
                insert: true,
                placeholder: self.tr("In your own words", "自分の言葉で答える").into(),
                ..Composer::default()
            });
        }
        if self.card_takes(pane) {
            return None;
        }
        let title = self.agent_title(pane);
        let session = pane.content.session();
        let asks = session.is_some_and(|session| self.asks_something(session));
        let placeholder = match (draft.waits, self.japanese) {
            (true, false) if asks => "Sent as soon as the question is answered".into(),
            (true, true) if asks => "質問に回答したら送信します".into(),
            (false, false) => format!("Message {title}"),
            (false, true) => format!("{title}へのメッセージ"),
            (true, false) => format!("Sent as soon as {title} is there"),
            (true, true) => format!("{title}の準備ができたら送信します"),
        };
        let (strip, context, about) = if draft.waits {
            (Vec::new(), None, vec![placeholder.clone()])
        } else {
            let context = self.context_shown(pane);
            let strip = self.strip_of(pane.content.session(), title);
            let agent = self.chat_terminal(pane);
            let agent = agent.and_then(|terminal| terminal.info.agent.as_ref());
            // What stands beside it is not told twice.
            let is_new = |one: &&String| {
                strip.iter().all(|item| match item.part {
                    StripPart::Model => !one.to_lowercase().contains(&item.text.to_lowercase()),
                    StripPart::Effort => !one.eq_ignore_ascii_case(&item.text),
                    _ => true,
                })
            };
            let says_context = pane.content.session().and_then(|session| {
                let context = self.info(session)?.context.as_ref()?;
                context.percent
            });
            let about = agent.into_iter().flat_map(|agent| match says_context {
                Some(_) => &agent.rest,
                None => &agent.about,
            });
            let about = about.filter(is_new).cloned().collect();
            (strip, context, about)
        };
        Some(Composer {
            draft: draft.number,
            text: draft.native.0.clone(),
            revision: draft.revision,
            cursor: draft.native.1,
            selected: draft.editor.selected(),
            insert: draft.editor.is_insert(),
            placeholder,
            attachments: draft.files.clone(),
            strip,
            context,
            about,
            working: self.may_stop(pane),
            offers: draft
                .offering
                .as_ref()
                .filter(|offering| !offering.rows.is_empty())
                .map(|offering| Offers {
                    rows: offering
                        .rows
                        .iter()
                        .map(|offer| offer.row.clone())
                        .collect(),
                    chosen: offering.chosen as u32,
                }),
        })
    }
}

/// The same answers, whichever of them are ticked.
fn same_list(a: &Question, b: &Question) -> bool {
    let name = |choice: &Choice| choice.label.trim_start_matches(['☐', '☑', ' ']).to_string();
    let is_list = |question: &Question| {
        let mut choices = question.choices.iter();
        choices.any(|choice| choice.label.starts_with(['☐', '☑']))
    };
    is_list(a) && is_list(b) && a.choices.iter().map(name).eq(b.choices.iter().map(name))
}

/// `after` is `before` with a line begun right before the cursor.
fn adds_only_a_line(before: &Editor, after: &str, cursor: u32) -> bool {
    let Some(at) = (cursor as usize).checked_sub(1) else {
        return false;
    };
    let mut rest = after.chars();
    if rest.nth(at) != Some('\n') {
        return false;
    }
    let rest = rest.as_str();
    let start = &after[..after.len() - rest.len() - 1];
    before.whole().strip_prefix(start) == Some(rest)
}

/// Keys that mean something to an agent and that a text field does not use
/// itself.
fn is_agents(key: Key) -> bool {
    let Code::Char(c) = key.code else {
        return key.code == Code::Tab && key.shift;
    };
    match (key.ctrl, key.alt) {
        (true, false) => !"abcdefhkvxyz".contains(c),
        (false, true) => !"bdf".contains(c),
        (true, true) => true,
        (false, false) => false,
    }
}

/// As the protocol writes keys.
fn pressed(key: Key) -> String {
    let mut name = String::new();
    let (code, shift) = match key.code {
        Code::Tab => ("tab".to_string(), key.shift),
        Code::Enter => ("enter".into(), key.shift),
        Code::Esc => ("esc".into(), false),
        Code::Backspace => ("backspace".into(), key.shift),
        Code::Up => ("up".into(), key.shift),
        Code::Down => ("down".into(), key.shift),
        Code::Left => ("left".into(), key.shift),
        Code::Right => ("right".into(), key.shift),
        Code::Char(' ') => ("space".into(), false),
        Code::Char(c) => (c.to_ascii_lowercase().into(), c.is_ascii_uppercase()),
        _ => (String::new(), key.shift),
    };
    for (held, prefix) in [(key.ctrl, "ctrl+"), (key.alt, "alt+"), (shift, "shift+")] {
        if held {
            name.push_str(prefix);
        }
    }
    name + &code
}
