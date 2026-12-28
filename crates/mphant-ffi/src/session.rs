//! Sessions: what they are, starting and ending them, and talking to their
//! agents.

use std::mem;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Waker};

use mphant_client::{Answered, Folders, FoundConversations, FoundFolders, Opened, StepDetail};
use mphant_protocol::{
    AgentAccount, AgentCommand, AgentField, AgentModel, ChatMessage, Choice, ChoiceKind,
    ContextUse, Conversation, EngineUsage, FolderEntry, FoundConversation, InputArea, KnownFolder,
    MessageFile, NewSession, Question, QuestionKind, Session, SessionStatus, SetUpStep, Step,
    StepKind, Subagent, SubagentStatus, TerminalState, Typing, UsageWindow, Viewport,
};

use crate::hub::{Hub, HubError, reply};
use crate::words;

/// A terminal the hub keeps on its machine: a coding agent's, or a shell's.
#[uniffi::remote(Record)]
pub struct Session {
    /// Its number on the machine, counting up from 1 and never given again.
    pub id: String,
    /// The harness running in it, e.g. `claude`, also when the user started
    /// it by hand in a shell. None for a shell.
    pub agent: Option<String>,
    /// What a list calls it: the name the user gave it, else its folder's.
    pub name: String,
    pub status: SessionStatus,
    /// The title the program in it set.
    pub title: Option<String>,
    /// Where it works now.
    pub cwd: Option<String>,
    /// Whether [`Hub::follow_session`] shows its conversation as messages.
    pub chat: bool,
    /// The git repository `cwd` is in, by name, and its branch; absent
    /// outside a repository.
    pub repo: Option<String>,
    pub branch: Option<String>,
    /// When it last did something, in seconds since the Unix epoch.
    pub active_at: Option<u64>,
    /// What its working tree has changed; absent outside a repository.
    pub changes: Option<WorkingChanges>,
    /// What [`NewSession::resume`] takes to go on with its conversation once
    /// it has ended; absent while there is nothing to go on with.
    #[uniffi(default = None)]
    pub conversation: Option<String>,
    /// The model the agent uses now, an [`AgentModel::id`] where the harness
    /// lists it, and the effort; absent when the hub cannot tell.
    #[uniffi(default = None)]
    pub model: Option<String>,
    #[uniffi(default = None)]
    pub effort: Option<String>,
    /// The user keeps it at hand: lists have it before the others of its
    /// machine.
    #[uniffi(default = false)]
    pub pinned: bool,
    /// The hub made the working tree it works in ([`NewSession::worktree`]);
    /// [`Hub::close_session`] can take it away again.
    #[uniffi(default = false)]
    pub worktree: bool,
    /// What runs in a shell now, by the name of its file, e.g. `vim`; absent at
    /// its prompt and for an agent.
    #[uniffi(default = None)]
    pub program: Option<String>,
    /// Which run of the agent this is: the next one has another. What is typed
    /// for it goes to no other.
    #[uniffi(default = None)]
    pub run: Option<String>,
    /// How many agents work for this one now that it started itself, also when
    /// its own turn is over: the session counts as working then. It takes
    /// prompts as ever, and [`Hub::stop`] does not stop them.
    #[uniffi(default = 0)]
    pub subagents: u32,
    /// How full the agent's context is; absent before its first answer and
    /// when nothing tells. Beside it [`agent_about`] says what the agent's
    /// screen says of the rest.
    #[uniffi(default = None)]
    pub context: Option<ContextUse>,
}

/// What an agent's model had before it for its last answer.
#[uniffi::remote(Record)]
pub struct ContextUse {
    /// Tokens, that answer included.
    pub tokens: u64,
    /// How many the model takes; absent when nothing tells. Then there is no
    /// [`context_percent`] either, and the tokens stand alone.
    #[uniffi(default = None)]
    pub window: Option<u64>,
    /// The command that shortens it, as the agent takes it, e.g. `/compact`.
    #[uniffi(default = None)]
    pub compact: Option<String>,
}

/// How full a context is, from 0 to 100; none without a window.
#[uniffi::export]
pub fn context_percent(context: &ContextUse) -> Option<u8> {
    context.percent()
}

/// What there is to show of [`AgentField::about`] beside the session's
/// [`Session::context`]: without how full the context is where that says so
/// itself, and all of it where it does not.
#[uniffi::export]
pub fn agent_about(about: Vec<String>, context: Option<ContextUse>) -> Vec<String> {
    mphant_client::context::about(about, context.as_ref())
}

pub type WorkingChanges = mphant_protocol::Changes;

/// How much a working tree differs from its last commit.
#[uniffi::remote(Record)]
pub struct WorkingChanges {
    pub files: u32,
    /// In lines.
    pub added: u32,
    pub removed: u32,
}

/// What a session is doing.
#[uniffi::remote(Enum)]
pub enum SessionStatus {
    /// The agent works on a turn, or the shell runs a command.
    Working,
    /// The agent waits for the user's answer: [`Hub::question`].
    Blocked,
    /// It stopped working, and nobody has looked since: [`Hub::seen`].
    Done,
    /// It waits to be told what to do.
    Idle,
    /// A status added after this version.
    Unknown,
}

/// The part of a device's screen a terminal is shown in.
#[uniffi::remote(Record)]
pub struct Viewport {
    pub cols: u16,
    pub rows: u16,
    /// Terminals are shown light on dark.
    pub dark: bool,
}

/// What a device that shows a terminal knows of it beside its content.
#[uniffi::remote(Record)]
pub struct TerminalState {
    /// The size it has: this device's, or the one another device gave it.
    pub cols: u16,
    pub rows: u16,
    /// Who reads what is typed now.
    pub typing: Typing,
    /// Where an agent takes input, when the hub can tell.
    pub input: Option<InputArea>,
    /// What the agent's own text field and status rows say; none for a
    /// shell, or when it cannot be read.
    pub agent: Option<AgentField>,
    /// A harness is on its way and there is nothing of it to see yet.
    #[uniffi(default = false)]
    pub starting: bool,
}

/// What an agent shows around its text field.
#[uniffi::remote(Record)]
pub struct AgentField {
    /// What is written in the agent's own field and not sent. A proposal or
    /// a placeholder is none.
    pub text: String,
    /// What it says of itself, short, in its words: model, mode, context.
    pub about: Vec<String>,
    /// What it says it does, while it works, e.g. `Catapulting… 2s`.
    pub activity: Option<String>,
}

/// A slash command of an agent.
#[uniffi::remote(Record)]
pub struct AgentCommand {
    /// As typed, with its `/`.
    pub name: String,
    pub detail: String,
}

/// Who reads what is typed into a terminal now.
#[uniffi::remote(Enum)]
pub enum Typing {
    /// A shell at its prompt, or a program that goes line by line.
    Shell,
    /// An agent's text field without Vim's modes.
    Plain,
    /// An agent's text field in Vim's Insert mode.
    Insert,
    /// An agent's text field in Vim's Normal or Visual mode: keys are
    /// commands, not text.
    Normal,
    /// A program that has the whole screen, such as an editor.
    Program,
}

/// The rows of an agent's terminal where it takes input, with the menu,
/// picker or question it shows there; counted from 0 at the top of the
/// screen, both ends included.
#[uniffi::remote(Record)]
pub struct InputArea {
    pub top: u16,
    pub bottom: u16,
    /// More than the text field is open: a menu, a picker or a question.
    pub open: bool,
    /// A picker, settings or a question stands in place of the text field;
    /// `open` is true too.
    pub dialog: bool,
}

/// What sessions can be started with on a machine.
#[derive(uniffi::Record)]
pub struct StartOptions {
    /// The home folder there, which `~` stands for.
    pub home: String,
    /// The harnesses the hub knows, the installed ones first.
    pub harnesses: Vec<Harness>,
    /// The folders sessions were last started in, the latest first, then
    /// those the hub knows from elsewhere, the likeliest first.
    pub folders: Vec<KnownFolder>,
    /// The harnesses are being asked now: what is said of them may be old
    /// or missing. Ask again after a second.
    pub more: bool,
}

/// A coding agent the hub can start.
#[derive(uniffi::Record)]
pub struct Harness {
    /// What [`Hub::new_session`] and [`Session::agent`] call it, e.g.
    /// `claude`.
    pub name: String,
    /// What people call it, e.g. `Claude Code`.
    pub title: String,
    /// Whether its program is on the machine.
    pub installed: bool,
    /// Its version, e.g. `2.1.358`. Like all that follows absent while the
    /// hub has not asked it yet, when it did not answer, and for a harness
    /// the hub only knows how to start.
    pub version: Option<String>,
    pub account: AgentAccount,
    /// The models a session can be started with, in the harness's order.
    pub models: Vec<AgentModel>,
    /// What it uses when no model is chosen: an [`AgentModel::id`], also one
    /// that is not listed.
    pub default_model: Option<String>,
    /// The effort it uses when none is chosen, when that is not simply the
    /// model's own ([`AgentModel::default_effort`]).
    pub default_effort: Option<String>,
    /// Why no model can be chosen, in a sentence, when there is a reason.
    pub detail: Option<String>,
    /// What [`Hub::set_up_agent`] can do for it.
    pub steps: Vec<SetUpStep>,
    /// Its earlier conversations can be gone on with
    /// ([`NewSession::resume`]), and it takes another model while it runs
    /// ([`Hub::set_model`]).
    #[uniffi(default = false)]
    pub resumes: bool,
    #[uniffi(default = false)]
    pub switches: bool,
}

impl From<mphant_client::StartOptions> for StartOptions {
    fn from(options: mphant_client::StartOptions) -> Self {
        Self {
            home: options.home,
            harnesses: options.harnesses.into_iter().map(Into::into).collect(),
            folders: options.folders,
            more: options.more,
        }
    }
}

impl From<mphant_protocol::Harness> for Harness {
    fn from(harness: mphant_protocol::Harness) -> Self {
        Self {
            name: harness.name,
            title: harness.title,
            installed: harness.installed,
            version: harness.version,
            account: harness.account,
            models: harness.models,
            default_model: harness.default_model,
            default_effort: harness.default_effort,
            detail: words::note(harness.why, harness.detail),
            steps: harness.steps,
            resumes: harness.resumes,
            switches: harness.switches,
        }
    }
}

/// Whether the user is signed in to a harness.
#[uniffi::remote(Enum)]
pub enum AgentAccount {
    SignedOut,
    SignedIn {
        /// With what, in two or three words without a name or an address:
        /// `Claude Max`, `ChatGPT`, `API key`, `3 providers`. May be empty.
        with: String,
    },
    /// The hub cannot tell, or not yet.
    Unknown,
}

/// A model a harness offers.
#[uniffi::remote(Record)]
pub struct AgentModel {
    /// What [`NewSession::model`] takes.
    pub id: String,
    /// What people call it, e.g. `Opus 5.6`.
    pub title: String,
    /// What tells it from others, in a few words, e.g. its provider.
    pub detail: Option<String>,
    /// The efforts it can work with, for [`NewSession::effort`], the
    /// smallest first where the harness has an order: its own words, such as
    /// `high`. Empty when it has none to choose.
    pub efforts: Vec<String>,
    /// The one of them it uses when none is chosen, when that is known.
    pub default_effort: Option<String>,
}

/// What to call an effort, in every language.
#[uniffi::export]
pub fn effort_title(effort: &str) -> String {
    mphant_desk::effort_title(effort)
}

/// What a harness needs before it can be used: [`Hub::set_up_agent`].
#[uniffi::remote(Enum)]
pub enum SetUpStep {
    Install,
    SignIn,
}

/// A session to open: [`Hub::new_session`].
#[uniffi::remote(Record)]
pub struct NewSession {
    /// An existing folder of the machine, absolute or starting with `~`.
    pub cwd: String,
    /// A [`Harness::name`]; a shell without one.
    #[uniffi(default = None)]
    pub harness: Option<String>,
    /// An [`AgentModel::id`] the harness lists, for this session; without
    /// one the harness decides.
    #[uniffi(default = None)]
    pub model: Option<String>,
    /// One of the model's [`AgentModel::efforts`], or of the default model's
    /// without `model`; without one the harness decides.
    #[uniffi(default = None)]
    pub effort: Option<String>,
    /// What is submitted first, once it takes input.
    #[uniffi(default = None)]
    pub text: Option<String>,
    /// The size of its terminal until a device shows it with another.
    #[uniffi(default = None)]
    pub viewport: Option<Viewport>,
    /// The harness's text field starts in its Vim mode, this once.
    #[uniffi(default = false)]
    pub vim: bool,
    /// A [`Conversation::id`] or [`Session::conversation`] of the harness: it
    /// goes on with that one, in the folder it has.
    #[uniffi(default = None)]
    pub resume: Option<String>,
    /// It works in a working tree of its own of the repository `cwd` is in,
    /// which the hub makes. What is not committed in `cwd` does not come along.
    /// Refused outside a repository and together with `resume`, and by a hub
    /// before protocol 21.
    #[uniffi(default = None)]
    pub worktree: Option<NewWorktree>,
    /// The [`Session::id`] of one that has ended and goes on as this one: it
    /// has that number again when it is free, but not from a hub before
    /// protocol 22.
    #[uniffi(default = None)]
    pub was: Option<String>,
}

pub type NewWorktree = mphant_protocol::NewWorktree;

/// A working tree to make for a session.
#[uniffi::remote(Record)]
pub struct NewWorktree {
    /// The branch it has: one that is there and checked out nowhere, else a new
    /// one from the commit `cwd` has checked out. Without a name the hub gives
    /// one.
    #[uniffi(default = None)]
    pub branch: Option<String>,
    /// The one that `cwd` was in, which the hub removed with its session, is made
    /// once more in the same place. Not by a hub before protocol 22.
    #[uniffi(default = false)]
    pub again: bool,
}

/// What a harness kept of a conversation on the machine.
#[uniffi::remote(Record)]
pub struct Conversation {
    /// A [`Harness::name`].
    pub agent: String,
    /// The harness's own for it: what [`NewSession::resume`] takes.
    pub id: String,
    /// What it is about, in one line.
    pub title: String,
    /// The folder the harness worked in, absolute.
    pub cwd: String,
    /// When something was last said in it, in seconds since the Unix epoch.
    pub used_at: u64,
    /// The session that has it open now.
    pub session: Option<String>,
}

/// The conversations [`Hub::find_conversations`] found, the one used last
/// first.
#[uniffi::remote(Record)]
pub struct FoundConversations {
    pub found: Vec<FoundConversation>,
    /// There are more, or there may be: the time was up.
    pub truncated: bool,
}

/// A conversation in which it was said.
#[uniffi::remote(Record)]
pub struct FoundConversation {
    pub conversation: Conversation,
    /// The line in which it was said last, cut when very long.
    pub text: String,
    /// Who said that, the user or the agent.
    pub role: ChatRole,
    /// How many messages have it.
    pub messages: u32,
}

/// A folder the hub proposes for a new session.
#[uniffi::remote(Record)]
pub struct KnownFolder {
    /// Absolute.
    pub path: String,
    /// When a session was last started in it, in seconds since the Unix
    /// epoch; absent for one the hub knows from elsewhere.
    pub used_at: Option<u64>,
    /// It is in a git repository: [`NewSession::worktree`] works there.
    #[uniffi(default = false)]
    pub repo: bool,
}

/// The folders [`Hub::find_folders`] found, the best first.
#[uniffi::remote(Record)]
pub struct FoundFolders {
    pub folders: Vec<KnownFolder>,
    /// The machine still looks: ask again after a moment.
    pub more: bool,
    /// Where it did not look, absolute, as macOS would ask the user first. It
    /// does look once one of them was listed ([`Hub::folders`]).
    pub closed: Vec<String>,
}

/// The folders in one of the machine.
#[uniffi::remote(Record)]
pub struct Folders {
    /// The folder listed, absolute.
    pub path: String,
    /// By name.
    pub folders: Vec<FolderEntry>,
    /// It held more than these.
    pub truncated: bool,
}

#[uniffi::remote(Record)]
pub struct FolderEntry {
    pub name: String,
    /// It is the top of a git repository.
    pub repo: bool,
}

/// A session [`Hub::new_session`] opened.
#[derive(uniffi::Record)]
pub struct OpenedSession {
    pub session: String,
    /// Why the first message was not sent, when it was not; e.g. the
    /// harness asks something first.
    pub unsent: Option<String>,
}

impl From<Opened> for OpenedSession {
    fn from(opened: Opened) -> Self {
        Self {
            session: opened.session,
            unsent: opened.unsent.map(|refusal| words::refusal(&refusal)),
        }
    }
}

/// What a blocked session asks, as its terminal shows it.
#[uniffi::remote(Record)]
pub struct Question {
    pub kind: QuestionKind,
    /// What it is about in a word or two, e.g. `Bash command`.
    pub title: Option<String>,
    /// The question and what explains it, without title and code.
    pub text: String,
    /// The command or change it is about.
    pub code: Option<String>,
    /// Not all of what it would do is here: the card says to look at the
    /// agent's own screen.
    #[uniffi(default = false)]
    pub cut: bool,
    /// The answers the screen offers, in order; empty when the hub makes
    /// out none.
    pub choices: Vec<Choice>,
    /// Stands for this question as shown, for [`Hub::answer`].
    pub seen: String,
}

#[uniffi::remote(Enum)]
pub enum QuestionKind {
    /// Whether the agent may do something.
    Approval,
    Question,
}

/// One answer a question offers.
#[uniffi::remote(Record)]
pub struct Choice {
    /// What the screen calls it, e.g. `Yes, and don't ask again`.
    pub label: String,
    /// What explains it.
    pub detail: Option<String>,
    pub kind: ChoiceKind,
    /// Pressing them in order picks it: [`Hub::answer`].
    pub keys: Vec<String>,
    /// It takes own words: hand them to [`Hub::answer`] as `text`.
    pub writes: bool,
}

#[uniffi::remote(Enum)]
pub enum ChoiceKind {
    /// Allows it this once.
    Allow,
    /// Allows more than this: for the session, or always.
    AllowMore,
    Deny,
    /// An answer to a question.
    Pick,
}

/// What became of [`Hub::answer`].
#[uniffi::remote(Enum)]
pub enum Answered {
    Pressed,
    /// Nothing was pressed; the session asks this now, or nothing.
    Changed {
        question: Option<Question>,
    },
}

pub type ChatRole = mphant_protocol::Role;

/// Who a [`ChatMessage`] is from, or what it is.
#[uniffi::remote(Enum)]
pub enum ChatRole {
    User,
    Agent,
    /// Something the agent did, e.g. a command it ran or a file it changed.
    Action,
    /// An error that ended the turn, in the harness's words.
    Problem,
    /// The user stopped the turn here.
    Stopped,
}

/// One entry of a session's conversation.
#[uniffi::remote(Record)]
pub struct ChatMessage {
    /// Position in the conversation, growing with every message.
    pub seq: u64,
    /// Seconds since the Unix epoch.
    pub at: i64,
    pub role: ChatRole,
    pub text: String,
    /// False while the agent is still writing or the action still runs.
    pub done: bool,
    /// The action did not succeed. Only actions fail.
    pub failed: bool,
    /// What the action was, for [`ChatRole::Action`].
    pub step: Option<Step>,
    /// The files the user sent with it, in their order. `text` does not name
    /// them. Only the user's messages have any.
    #[uniffi(default = [])]
    pub files: Vec<MessageFile>,
}

/// A file that goes with a [`ChatMessage`].
#[uniffi::remote(Record)]
pub struct MessageFile {
    /// What to call it, e.g. `sketch.png`.
    pub name: String,
    /// For [`Hub::download`]: absolute, on the machine.
    pub path: String,
    /// It is a picture a device can show.
    pub picture: bool,
    /// In bytes; absent when the file is not there any more.
    pub size: Option<u64>,
}

/// Something an agent did.
#[uniffi::remote(Record)]
pub struct Step {
    pub kind: StepKind,
    /// In a word or two, in the harness's terms, e.g. `Bash`.
    pub title: String,
    /// A command, a path relative to the working folder, a query.
    pub target: Option<String>,
    /// Lines, for an edit, when the transcript says.
    pub added: Option<u32>,
    pub removed: Option<u32>,
    pub took_ms: Option<u64>,
    /// The subagents it started ([`Subagent::id`]), once the harness tells.
    #[uniffi(default = [])]
    pub subagents: Vec<String>,
}

/// An agent that a session's agent, or a subagent of its, started to work for
/// it: [`Hub::subagents`].
#[uniffi::remote(Record)]
pub struct Subagent {
    /// Names it within its session: its conversation is followed as
    /// `<session>/<id>`, by [`Hub::follow_session`] and [`Hub::step_detail`].
    pub id: String,
    /// What it is to do, in a line; empty when that is not known.
    pub title: String,
    /// What kind of agent it is, in its harness's word, e.g. `Explore`.
    pub role: Option<String>,
    pub status: SubagentStatus,
    /// What it does now, or did last.
    pub step: Option<Step>,
    /// In seconds since the Unix epoch.
    pub started_at: Option<u64>,
    /// None while it works, and when nothing tells how it ended.
    pub ended_at: Option<u64>,
    /// The subagent that started it; none when the session's own agent did.
    pub parent: Option<String>,
    /// Whether its conversation can be followed.
    pub chat: bool,
}

#[uniffi::remote(Enum)]
pub enum SubagentStatus {
    Working,
    /// It ended, by itself or because the user stopped it.
    Done,
    Failed,
    /// It does not work any more, and nothing tells how it ended.
    Unknown,
}

#[uniffi::remote(Enum)]
pub enum StepKind {
    Run,
    Read,
    Edit,
    Search,
    Web,
    /// Work given to another agent.
    Agent,
    Plan,
    Ask,
    /// The conversation was made shorter.
    Compact,
    /// Any other tool.
    Tool,
}

/// What went into a step and what came out.
#[uniffi::remote(Record)]
pub struct StepDetail {
    /// The command, or the arguments as a person reads them; a patch for an
    /// edit.
    pub input: String,
    /// None while the step runs, or when the transcript has none.
    pub output: Option<String>,
    /// `output` is only the end of it.
    pub cut: bool,
}

/// One usage window of an engine's account, e.g. Claude's five hours.
#[uniffi::remote(Record)]
pub struct UsageWindow {
    /// How long the window runs: 300 for five hours, 10080 for a week.
    pub minutes: u32,
    /// The models it alone counts, e.g. `Opus`; absent when it counts all.
    pub models: Option<String>,
    /// How much of it is used, in percent from 0 to 100.
    pub used_percent: u8,
    /// Unix seconds when it starts over, when known.
    pub resets_at: Option<u64>,
}

/// What an engine last recorded of its account's usage windows.
#[uniffi::remote(Record)]
pub struct EngineUsage {
    /// As in [`Session::agent`], e.g. `claude` or `codex`.
    pub engine: String,
    /// Unix seconds when the engine recorded these numbers.
    pub as_of: u64,
    /// Shortest window first.
    pub windows: Vec<UsageWindow>,
}

/// Implemented by the app for one session's chat, passed to
/// [`Hub::follow_session`]. Called on a background thread.
#[uniffi::export(with_foreign)]
pub trait SessionChatListener: Send + Sync {
    /// A message in the session's conversation: new, or replacing the one
    /// with the same `seq` (a step that finished, a reply that grew).
    fn message(&self, message: ChatMessage);
    /// The session went on in another conversation, e.g. it was started
    /// over in the terminal: drop its messages; the new ones follow.
    fn cleared(&self);
}

#[uniffi::export]
impl Hub {
    /// What sessions can be started with on the machine.
    pub async fn start_options(&self) -> Result<StartOptions, HubError> {
        reply(self.client.start_options().await).map(Into::into)
    }

    /// The folders in `path`, an absolute folder of the machine or `~`.
    /// Needs control access.
    pub async fn folders(&self, path: String) -> Result<Folders, HubError> {
        reply(self.client.folders(path).await)
    }

    /// Folders below the home folder of the machine, beside those of
    /// [`start_options`](Self::start_options): the last word of `query` is for the
    /// folder's name, those before it for anywhere in its path. Answers within a
    /// moment with what was found by then, at most `limit`. A new search ends the
    /// one before. Refused by hubs before protocol 23. Needs control access.
    pub async fn find_folders(&self, query: String, limit: u32) -> Result<FoundFolders, HubError> {
        reply(self.client.find_folders(query, limit).await)
    }

    /// Opens a terminal, running a harness or a shell. Returns once it takes
    /// input or asks something. Refused with a model or an effort the
    /// harness does not list, and for a harness whose start would sign the
    /// user in.
    pub async fn new_session(&self, new: NewSession) -> Result<OpenedSession, HubError> {
        reply(self.client.new_session(new).await).map(Into::into)
    }

    /// Opens a session in which the harness's own command installs it or
    /// signs the user in ([`Harness::steps`]). It ends with that command;
    /// ask for [`start_options`](Self::start_options) again then.
    pub async fn set_up_agent(
        &self,
        harness: String,
        step: SetUpStep,
        viewport: Option<Viewport>,
    ) -> Result<OpenedSession, HubError> {
        reply(self.client.set_up_agent(harness, step, viewport).await).map(Into::into)
    }

    /// What the harnesses on the machine kept of earlier conversations and can
    /// go on with, the one used last first, at most `limit` of them. Needs
    /// control access.
    pub async fn conversations(&self, limit: u32) -> Result<Vec<Conversation>, HubError> {
        reply(self.client.conversations(limit).await)
    }

    /// Those of the earlier conversations in which the user or the agent said
    /// `query`, in any case unless it has a capital letter, the one used last
    /// first, at most `limit` of them. Takes two seconds at most and has what
    /// was found by then. A new search ends the one before, which is refused
    /// then. Needs control access.
    pub async fn find_conversations(
        &self,
        query: String,
        limit: u32,
    ) -> Result<FoundConversations, HubError> {
        reply(self.client.find_conversations(query, limit).await)
    }

    /// Has the session's agent go on with another model, or another effort of
    /// the one it then has. Only for a harness that [`Harness::switches`].
    pub async fn set_model(
        &self,
        session: String,
        model: Option<String>,
        effort: Option<String>,
    ) -> Result<(), HubError> {
        reply(self.client.set_model(session, model, effort).await)
    }

    /// Writes the session's conversation into a file on the machine, as
    /// Markdown, for another agent to read, and returns its absolute path.
    pub async fn write_conversation(&self, session: String) -> Result<String, HubError> {
        reply(self.client.write_conversation(session).await)
    }

    /// Ends the session: its terminal and every program in it, and with
    /// `remove_worktree` the working tree the hub made for it
    /// ([`Session::worktree`]). That is refused, and the session goes on, while
    /// something there is not committed or another session works there. The
    /// branch stays when it has commits of its own.
    #[uniffi::method(default(remove_worktree = false))]
    pub async fn close_session(
        &self,
        session: String,
        remove_worktree: bool,
    ) -> Result<(), HubError> {
        reply(self.client.close_session(session, remove_worktree).await)
    }

    /// Gives the session a name, or takes it back without one.
    pub async fn rename_session(
        &self,
        session: String,
        name: Option<String>,
    ) -> Result<(), HubError> {
        reply(self.client.rename_session(session, name).await)
    }

    /// Pins the session, on every device, or lets it go again.
    pub async fn pin_session(&self, session: String, on: bool) -> Result<(), HubError> {
        reply(self.client.pin_session(session, on).await)
    }

    /// Says the session was on screen here, with the app in front: one that
    /// is `Done` becomes idle on every device.
    pub async fn seen(&self, session: String) -> Result<(), HubError> {
        reply(self.client.seen(session).await)
    }

    /// Submits a prompt to the session's agent, in place of what stands in
    /// its own text field, or a command line to a shell. A text that begins
    /// with `/` or `!` is a command. Refused while the agent asks something.
    /// Fails while there is no connection; [`send_prompt`](Self::send_prompt)
    /// waits for one.
    pub async fn prompt(&self, session: String, text: String) -> Result<(), HubError> {
        reply(self.client.prompt(session, text).await)
    }

    /// Presses keys in the session's terminal, e.g. `enter`, `esc`,
    /// `shift+tab`, `1`.
    pub async fn keys(&self, session: String, keys: Vec<String>) -> Result<(), HubError> {
        reply(self.client.keys(session, keys).await)
    }

    /// The slash commands the session's agent knows, as its own menu lists
    /// them, its custom ones and skills included. Empty when there is
    /// nothing to read now: ask again later.
    pub async fn agent_commands(&self, session: String) -> Result<Vec<AgentCommand>, HubError> {
        reply(self.client.agent_commands(session).await)
    }

    /// Stops what the session's agent does now, the way its harness wants
    /// it.
    pub async fn stop(&self, session: String) -> Result<(), HubError> {
        reply(self.client.stop(session).await)
    }

    /// What a blocked session asks, read from its terminal now. `None` when
    /// it waits for nothing.
    pub async fn question(&self, session: String) -> Result<Option<Question>, HubError> {
        reply(self.client.question(session).await)
    }

    /// Presses `keys` in the session's terminal if it still asks the
    /// question `seen` ([`Question::seen`]), which the hub reads again
    /// first, then types `text` and sends it, for a choice that takes own
    /// words ([`Choice::writes`]). Otherwise nothing is pressed, and the
    /// answer is what it asks now.
    pub async fn answer(
        &self,
        session: String,
        seen: String,
        keys: Vec<String>,
        text: Option<String>,
    ) -> Result<Answered, HubError> {
        reply(self.client.answer(session, seen, keys, text).await)
    }

    /// The last `lines` lines of the session's terminal, as plain text.
    pub async fn read(&self, session: String, lines: u32) -> Result<String, HubError> {
        reply(self.client.read(session, lines).await)
    }

    /// The last `limit` messages of a session's conversation, oldest first,
    /// as its harness wrote them into its transcript. Only for a session
    /// whose [`Session::chat`] is true. From then on `listener` hears what
    /// changes, until [`leave_session`](Self::leave_session). On each new
    /// connection the client follows it again by itself: `listener` hears
    /// `cleared` and the conversation anew, or, when this is called again
    /// there first, the call returns it; a call soon after returns the
    /// conversation as it stands, read once either way. Replace the messages
    /// with what it returns (numbers start over with each call). A message
    /// that is not `done` is a step still running, or one waiting for the
    /// user while the session's status is `Blocked`. A call that fails, or
    /// that Kotlin cancels, leaves the session again, unless it was followed
    /// anew meanwhile; a cancelled task of Swift does not end the call.
    pub async fn follow_session(
        &self,
        session: String,
        limit: u32,
        listener: Arc<dyn SessionChatListener>,
    ) -> Result<Vec<ChatMessage>, HubError> {
        self.listeners
            .lock()
            .expect("listeners lock")
            .insert(session.clone(), listener.clone());
        let asked = Asked {
            hub: self,
            session: &session,
            listener: &listener,
        };
        let messages = reply(self.client.follow_session(session.clone(), limit).await)?;
        mem::forget(asked);
        Ok(messages)
    }

    /// The whole of a step in a session's conversation, by its
    /// [`ChatMessage::seq`].
    pub async fn step_detail(&self, session: String, seq: u64) -> Result<StepDetail, HubError> {
        reply(self.client.step_detail(session, seq).await)
    }

    /// The subagents of a session's conversation, the latest first. Ask again
    /// when [`Session::subagents`] changes, and every two seconds while they are
    /// on show and one is at work.
    pub async fn subagents(&self, session: String) -> Result<Vec<Subagent>, HubError> {
        reply(self.client.subagents(session).await)
    }

    /// Stops following a session's conversation.
    pub async fn leave_session(&self, session: String) -> Result<(), HubError> {
        self.listeners
            .lock()
            .expect("listeners lock")
            .remove(&session);
        reply(self.client.leave_session(session).await)
    }
}

/// A session the hub was asked to follow and has not agreed to yet. Dropped,
/// it is left again, unless another listener took its place.
struct Asked<'a> {
    hub: &'a Hub,
    session: &'a str,
    listener: &'a Arc<dyn SessionChatListener>,
}

impl Drop for Asked<'_> {
    fn drop(&mut self) {
        // Held until the hub is asked, so that a follow from now on comes
        // after it.
        let mut listeners = self.hub.listeners.lock().expect("listeners lock");
        if listeners
            .get(self.session)
            .is_some_and(|now| Arc::ptr_eq(now, self.listener))
        {
            listeners.remove(self.session);
            // The first poll sends it; nobody waits for the answer.
            let left = pin!(self.hub.client.leave_session(self.session.to_owned()));
            let _ = left.poll(&mut Context::from_waker(Waker::noop()));
        }
    }
}
