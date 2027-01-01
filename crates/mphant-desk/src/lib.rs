//! How the desktop apps are worked, apart from any toolkit: the windows and
//! tabs, the keys, the commands they stand for, the pickers, and the texts a
//! cursor moves through. Both apps draw what [`Desk::shown`] says, hand in
//! every key, and carry out the [`Effect`]s that need a hub or the system.
//!
//! A conversation has a field of the app's own, with Vim's modes, the same for
//! every agent. What an agent opens over its screen shows over the
//! conversation, as a card when it is a question that can be read.
//!
//! In its terminal an agent's text field is its own, with its own Vim mode. While it
//! is in Normal mode ([`Typing::Normal`]), and not waiting for the rest of a
//! command, two kinds of keys belong to the app: what starts with the leader
//! and what starts with `<C-w>`. Every other key goes to the agent. A shell
//! has no such mode, so `<Esc>` at its prompt gives the keyboard to the app,
//! and its text to a cursor, until `i`. A program with the whole screen keeps
//! every key but `<C-\><C-n>`, which leads out of all of them, and those of
//! `[keys.terminal]`.
//!
//! Everywhere else a key means what it means in Neovim. Everything has a name
//! ([`Desk::commands`]): a key, a menu, a button, a line after `:` and the
//! palette all run the same command, from one table of keys by mode
//! ([`command`]). The mouse does nothing the keyboard cannot.
//!
//! ```text
//! key ──► Desk::key ──► Response { consumed, effects, wait_ms }
//!                          │            │         └ call Desk::timeout after this long
//!                          │            └ start a session, scroll a conversation, copy…
//!                          └ false: the terminal or the native field with the keyboard gets it
//! Desk::shown ──► tabs, windows with their frames, sidebar, status line, picker, hints
//! Desk::lines ──► the lines of a window that shows text
//! ```
//!
//! Every type here is made of strings, integers, `f64`, `bool`, lists and
//! options only, so `mphant-ffi` can mirror it for Swift.

pub mod anywhere;
mod clock;
pub mod code;
pub mod command;
pub mod config;
mod desk;
mod editor;
mod file;
mod fuzzy;
pub mod icon;
pub mod import;
pub mod key;
mod keymap;
mod layout;
mod links;
mod motion;
mod near;
pub mod palette;
mod pending;
mod picker;
#[cfg(all(test, unix))]
#[path = "../../mphant-client/tests/common/program.rs"]
mod program;
pub mod reader;
mod settings;
pub mod steps;
mod themes;
pub mod trouble;

pub use command::CommandInfo;
pub use config::Options;
pub use desk::Desk;
pub use key::{Code, Key};
pub use links::{PageSpan, page_spans};
pub use mphant_protocol::Page;
pub use palette::{Look, Palette, TerminalColors};
pub use settings::{
    Setting, SettingChoice, SettingGroup, SettingKind, SettingPage, SettingValue, Settings,
};
pub use themes::{Swatch, ThemeChoice, ThemeFamily, ThemeFile, theme_families, theme_files};

use serde::{Deserialize, Serialize};

/// Names a window for as long as it is open, also while it moves within its
/// tab or to another, and in the saved layout. Never used again.
pub type WindowId = u32;

/// A session of a paired machine. `machine` is the app's own id for the
/// machine, `session` the hub's for the session.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SessionRef {
    pub machine: String,
    pub session: String,
}

/// What a window shows.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum View {
    /// Nothing yet: the app says which keys start something.
    Empty,
    /// A session. As a conversation (`chat`), its messages are drawn over
    /// the part of its terminal where the agent takes input; otherwise the
    /// terminal has the whole window.
    Session { session: SessionRef, chat: bool },
    /// A folder in the session's working folder; empty for that one itself.
    Files { session: SessionRef, path: String },
    /// A file in the session's working folder.
    File { session: SessionRef, path: String },
    /// What changed there: against `HEAD`, or during a turn.
    Diff {
        session: SessionRef,
        turn: Option<u32>,
    },
    /// Everything the agent did in this session: the steps of its
    /// conversation alone, always unfolded, the newest last.
    Execution { session: SessionRef },
    /// The commands and their keys.
    Help,
    /// The sessions of all machines, in groups by what they do.
    Overview,
    /// What may be wrong with a machine and the way to it, as the client core
    /// tells it, also of one that is not connected. The window asks for it anew
    /// every few seconds while it is on show.
    Diagnosis { machine: String },
    /// The agents that a session's agent started, as a tree.
    Subagents { session: SessionRef },
    /// The conversation of one of them, by its [`Subagent::id`]: to read, not
    /// to write to. It is followed as [`SessionRef::subagent`].
    Subagent { session: SessionRef, id: String },
    /// A page that a program serves on the session's machine, or an HTML file of
    /// its folder, in a web view: [`Window::page`]. Where it is changes as the
    /// user goes on in it.
    Page { session: SessionRef, at: PageAt },
}

/// Where a page is.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PageAt {
    /// Its address at the machine, `http://localhost:5173/pricing`.
    Address(String),
    /// A file of the session's folder, relative to that.
    File {
        path: String,
        /// The place in it the user went to, `#/7`; empty for its beginning.
        place: String,
    },
}

/// What a key means depends on it; the status line names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mode {
    /// The app's keys work: beside an agent's own Normal mode, or in a text
    /// or the sidebar.
    Normal,
    Visual,
    VisualLine,
    /// What is typed is text for an agent or a shell.
    Insert,
    /// Every key goes to a program.
    Program,
    /// A search or a new name is typed in the app's native field.
    Prompt,
    /// The picker is open; its query is typed in the app's native field.
    Pick,
}

/// The part of a window with the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    /// The terminal or the web view, which gets what is typed.
    Terminal,
    /// The conversation or the text, or a terminal or a page in Normal mode, live
    /// or [`Window::frozen`].
    Reading,
    /// The app's own field under a conversation, or the question in its
    /// place.
    Composer,
}

/// Who reads what is typed into a session's terminal, as its hub says.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Typing {
    #[default]
    Shell,
    /// An agent's text field without Vim's modes.
    Plain,
    Insert,
    Normal,
    Program,
}

// ── What the app tells the desk ────────────────────────────────────────

/// What a session's hub says of its terminal beside its content.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TerminalInfo {
    pub typing: Typing,
    pub cols: u32,
    pub rows: u32,
    /// Where an agent takes input, when the hub can tell.
    pub input: Option<InputArea>,
    /// None for a shell, or when it cannot be read.
    pub agent: Option<AgentField>,
    /// An agent is on its way, and there is nothing of it to see yet.
    pub starting: bool,
}

/// The rows where an agent takes input, from 0, both ends included.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InputArea {
    pub top: u32,
    pub bottom: u32,
    /// More than the text field is open.
    pub open: bool,
    /// A picker, settings or a question stands in place of the text field.
    pub dialog: bool,
}

/// What an agent's own screen says around its text field.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentField {
    /// Written in its field and not sent.
    pub text: String,
    /// What it says of itself: model, mode, context.
    pub about: Vec<String>,
    /// The same without how full its context is, for where
    /// [`SessionInfo::context`] says that.
    pub rest: Vec<String>,
    /// What it does, while it works.
    pub activity: Option<String>,
}

/// A command an agent knows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentCommand {
    /// As typed, with its `/`.
    pub name: String,
    pub detail: String,
}

/// What a session asks its user.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Question {
    pub kind: QuestionKind,
    /// What it is about in a word or two, e.g. `Bash command`.
    pub title: Option<String>,
    /// The question and what explains it, without title and code.
    pub text: String,
    /// The command or change it is about.
    pub code: Option<String>,
    /// Not all of what it would do is here.
    pub cut: bool,
    /// Empty when the hub makes out none: the agent's own dialog is shown.
    pub choices: Vec<Choice>,
    /// Stands for this question, for [`Effect::Answer`].
    pub seen: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum QuestionKind {
    /// Whether the agent may do something.
    Approval,
    #[default]
    Question,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Choice {
    pub label: String,
    /// What explains it.
    pub detail: Option<String>,
    pub kind: ChoiceKind,
    /// Pressing them in order picks it.
    pub keys: Vec<String>,
    /// The user's own words are typed after the keys.
    pub writes: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum ChoiceKind {
    /// This once.
    Allow,
    /// Also from now on.
    AllowMore,
    Deny,
    #[default]
    Pick,
}

/// A paired machine, in the order the sidebar lists them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Machine {
    pub id: String,
    pub name: String,
    /// Its hub answers, and `sessions` is what it has now.
    pub connected: bool,
    /// The version of the protocol its hub speaks; 0 until it has said so.
    pub protocol: u32,
    /// Whether this device may type and start sessions there.
    pub control: bool,
    /// It is the computer the app runs on.
    pub here: bool,
    /// Whether a phone or a tablet is paired with it; none until the app
    /// knows.
    pub has_phone: Option<bool>,
    /// By number.
    pub sessions: Vec<SessionInfo>,
    /// By what the user's other devices know it, the fingerprint of its hub's
    /// certificate, once the app knows.
    pub machine_id: Option<String>,
    /// What the user has to do before it can be connected, in a sentence; none
    /// while the app goes on trying by itself.
    pub needs: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionInfo {
    /// The hub's number for it.
    pub id: String,
    /// The harness; none for a shell.
    pub agent: Option<String>,
    pub name: String,
    pub title: Option<String>,
    pub cwd: Option<String>,
    pub branch: Option<String>,
    pub status: Status,
    /// Whether it can be shown as a conversation.
    pub chat: bool,
    /// Of its working tree; none outside of a repository.
    pub changes: Option<Changes>,
    /// When its status changed last, in seconds since the Unix epoch.
    pub active_at: Option<u64>,
    /// How many agents work for it that its agent started.
    pub subagents: u32,
    /// A [`Conversation::id`]: what is said in it can be gone on with once it
    /// has ended.
    pub conversation: Option<String>,
    /// The [`Model::id`] and the effort the agent uses now, as far as its hub
    /// can tell.
    pub model: Option<String>,
    pub effort: Option<String>,
    /// It stands before the others of its machine.
    pub pinned: bool,
    /// Its hub made the working tree it works in, and can take it away again.
    pub worktree: bool,
    /// What runs in a shell now, e.g. `vim`; none at its prompt.
    pub program: Option<String>,
    /// How full its agent's context is, once its hub knows.
    pub context: Option<ContextUse>,
}

/// What an agent's model had before it for its last answer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ContextUse {
    pub tokens: u64,
    /// How many the model takes, when that is known.
    pub window: Option<u64>,
    /// How full that is, from 0 to 100, as every app of the hub tells it.
    pub percent: Option<u32>,
    /// The command that shortens it, e.g. `/compact`.
    pub compact: Option<String>,
}

/// What a harness kept of a conversation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Conversation {
    /// A [`Harness::name`].
    pub agent: String,
    /// The harness's own for it.
    pub id: String,
    /// What it is about, in one line.
    pub title: String,
    /// The folder the harness worked in.
    pub cwd: String,
    /// When something was last said in it, in seconds since the Unix epoch.
    pub used_at: u64,
    /// The session of the same machine that has it open now.
    pub session: Option<String>,
}

/// What a machine found for [`Effect::FindConversations`], the one used last
/// first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FoundConversations {
    pub found: Vec<FoundConversation>,
    /// There are more, or there may be: the time was up.
    pub truncated: bool,
}

/// A conversation in which it was said.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FoundConversation {
    pub conversation: Conversation,
    /// The line in which it was said.
    pub text: String,
    /// The user said it, not the agent.
    pub by_user: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Changes {
    pub files: u32,
    /// Lines.
    pub added: u32,
    pub removed: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Status {
    Working,
    Blocked,
    Done,
    #[default]
    Idle,
    Unknown,
}

/// What sessions can be started with on a machine.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StartOptions {
    /// The home folder there, shown as `~`.
    pub home: String,
    /// Those that can be used first.
    pub harnesses: Vec<Harness>,
    /// The likeliest first.
    pub folders: Vec<Folder>,
    /// More of the harnesses is on its way.
    pub more: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Harness {
    /// e.g. `claude`.
    pub name: String,
    /// e.g. `Claude Code`.
    pub title: String,
    pub state: HarnessState,
    /// e.g. `2.1.358`, once the hub has asked it.
    pub version: Option<String>,
    /// How the user is signed in, in two or three words, e.g. `Claude Max`.
    pub account: Option<String>,
    /// Empty when it names none, or has not yet.
    pub models: Vec<Model>,
    /// The [`Model::id`] it uses when none is chosen.
    pub model: Option<String>,
    /// The effort it uses then, when that is not the model's own.
    pub effort: Option<String>,
    /// Why no model can be chosen, in a sentence.
    pub detail: Option<String>,
    /// What it needs before it can be used, when the hub can do that.
    pub set_up: Option<SetUpStep>,
    /// Its earlier conversations can be gone on with.
    pub resumes: bool,
    /// It takes another model or effort while it runs.
    pub switches: bool,
}

/// A harness as the settings list it: whether a machine has it, and what for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HarnessRow {
    /// What heads this row and those after it that have the same.
    pub group: String,
    /// A [`Harness::name`].
    pub name: String,
    pub icon: String,
    pub title: String,
    /// Its version, what it needs, and what Miniphant can do with it.
    pub detail: String,
    /// It can be used now.
    pub ready: bool,
    /// How the user is signed in, at the right.
    pub account: Option<String>,
    /// What a button at the right does for it, and what the button says.
    pub set_up: Option<SetUpStep>,
    pub action: Option<String>,
}

/// Whether a session can be started with a harness.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum HarnessState {
    #[default]
    Ready,
    SignedOut,
    NotInstalled,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Model {
    /// What the harness is given.
    pub id: String,
    /// e.g. `Opus 5.6`.
    pub title: String,
    /// Quieter: what tells it from the others.
    pub detail: String,
    /// The efforts it can be given, the lowest first; none when it has no
    /// such choice.
    pub efforts: Vec<String>,
    /// The one it uses when none is chosen.
    pub effort: Option<String>,
}

/// What to call an effort, in every language: it is the harness's own word,
/// which its commands take, too.
pub fn effort_title(effort: &str) -> String {
    if effort == "xhigh" {
        return "Extra high".into();
    }
    let mut letters = effort.chars();
    let first = letters.next().into_iter().flat_map(char::to_uppercase);
    first.chain(letters).collect()
}

/// What a harness needs before it can be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SetUpStep {
    Install,
    SignIn,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    /// Absolute.
    pub path: String,
    /// When a session was last started in it, in seconds since the Unix
    /// epoch.
    pub used_at: Option<u64>,
    /// It is in a git repository.
    pub repo: bool,
}

/// What [`Desk::set_found_folders`] is told, the best first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FoundFolders {
    pub folders: Vec<Folder>,
    /// The machine still looks.
    pub more: bool,
    /// Where it did not look, absolute, as macOS would ask the user first.
    pub closed: Vec<String>,
}

/// A folder in another one, for [`Desk::set_folders`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListedFolder {
    pub name: String,
    /// It is the top of a git repository.
    pub repo: bool,
}

/// A working tree to make for a new session.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewWorktree {
    /// Without one the hub makes up a name.
    pub branch: Option<String>,
    /// The one that went with its session is made again, in the same place.
    pub again: bool,
}

/// The text of a window that shows [`View::Files`], [`View::File`],
/// [`View::Diff`] or a shell's frozen terminal. [`View::Help`] and
/// [`View::Overview`] and [`View::Subagents`] the desk writes itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Text {
    pub lines: Vec<TextLine>,
    /// The line the cursor starts on, from 0; the last one when beyond it.
    pub line: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextLine {
    /// Without a line end. A tab reaches to the next fourth cell.
    pub text: String,
    /// What stands left of the text and is no part of it, e.g. its number.
    pub gutter: String,
    pub kind: LineKind,
    /// What `<CR>` and `gf` open from here.
    pub target: Option<Target>,
    /// Quiet, at the right edge, and no part of the text, e.g. a file's size.
    pub detail: String,
    /// Lines a file's changes add and remove, for its heading; not in `text`.
    pub added: Option<u32>,
    pub removed: Option<u32>,
    /// Pieces of `text` in colours of their own, from left to right.
    pub spans: Vec<Span>,
}

/// A piece of a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    /// In characters (grapheme clusters).
    pub start: u32,
    /// Up to but not including.
    pub end: u32,
    pub paint: Paint,
}

/// What a piece of a line is, which decides its colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Paint {
    /// In bold.
    Heading,
    /// Keys to press: the accent.
    Key,
    /// A family of commands: the second hue, [`Palette::magenta`].
    Group,
    /// The name of a command: quiet.
    Command,
    /// How many lines came and went.
    Added,
    Removed,
    /// A mode, in the colour of its label in the status line.
    ModeNormal,
    ModeInsert,
    ModeVisual,
    ModeProgram,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LineKind {
    #[default]
    Plain,
    Added,
    Removed,
    /// The head of a hunk: where `]c` and `[c` go.
    Hunk,
    /// The head of a file's changes: where `]]` and `[[` go.
    Heading,
    /// Quiet: a hint, or something left out.
    Quiet,
}

/// Paths are relative to the session's working folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Target {
    Folder {
        path: String,
    },
    /// `line` from 1.
    File {
        path: String,
        line: Option<u32>,
    },
    Session {
        session: SessionRef,
    },
    /// One of the session's, by its [`Subagent::id`].
    Subagent {
        id: String,
    },
    /// A line of the command line, or the name of a command: the text offers to
    /// do it.
    Run {
        line: String,
    },
    /// Brings the file to this computer: [`Effect::Save`].
    Save {
        path: String,
    },
}

/// A piece of a conversation the cursor stands on: a message, or the steps
/// an agent took in a row. The line that stands for folded steps is
/// [`Block::summary`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Block {
    /// The number of its first message; stays the same while it grows.
    pub seq: u64,
    /// What the user said: where `{` and `}` go.
    pub user: bool,
    /// What `y` copies and `/` looks in: Markdown as written. Empty for
    /// steps, which have their own.
    pub text: String,
    /// What the agent did, in order; none for a message.
    pub steps: Vec<Step>,
    /// The steps can be folded, and are at first. Not those that run, wait for
    /// an answer or are the latest of a turn that runs: they are always on show.
    pub folds: bool,
    /// How long all of the steps took, when known.
    pub took_ms: Option<u64>,
    /// The code blocks in it, for `yc`.
    pub code: Vec<String>,
    /// The files sent with it.
    pub files: Vec<Attachment>,
}

/// Something an agent did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Step {
    /// The number of its message; no two in a conversation have the same.
    pub seq: u64,
    pub kind: StepKind,
    /// What it was for in the agent's words, e.g. `Run the tests`, or what did
    /// it in the harness's, e.g. `Bash`.
    pub title: String,
    /// What it was done to: a command, a query, a path relative to the
    /// session's working folder.
    pub target: Option<String>,
    /// Lines an edit added and removed.
    pub added: Option<u32>,
    pub removed: Option<u32>,
    pub took_ms: Option<u64>,
    pub failed: bool,
    pub running: bool,
    /// The subagents it started, by their [`Subagent::id`], once the hub
    /// tells: it has a button that leads to them, [`Click::Follow`].
    pub subagents: Vec<String>,
}

/// An agent that a session's agent, or a subagent of its, started to work for
/// it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Subagent {
    pub id: String,
    /// What it is to do; may be empty.
    pub title: String,
    /// What kind of agent it is, in its harness's word, e.g. `Explore`.
    pub role: Option<String>,
    pub status: SubagentStatus,
    /// What it does now, or did last.
    pub step: Option<Step>,
    /// In seconds since the Unix epoch.
    pub started_at: Option<u64>,
    pub ended_at: Option<u64>,
    /// The subagent that started it, which the list may lack; none for the
    /// session's own agent.
    pub parent: Option<String>,
    /// Whether its conversation can be shown.
    pub chat: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum SubagentStatus {
    Working,
    Done,
    Failed,
    /// It does not work any more, and nothing tells how it ended.
    #[default]
    Unknown,
}

/// Its icon is [`icon::step`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum StepKind {
    Run,
    Read,
    Edit,
    Search,
    Web,
    /// Gave work to another agent.
    Agent,
    Plan,
    /// Asked the user something.
    Ask,
    /// Shortened its context.
    Compact,
    /// Any other tool.
    #[default]
    Tool,
}

/// What went into a step and what came out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StepDetail {
    /// A command, arguments as a person reads them, or an edit's patch.
    pub input: String,
    /// None while the step runs.
    pub output: Option<String>,
    /// Only the end of the output is here.
    pub cut: bool,
}

/// A result of an [`Effect::Find`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub path: String,
    /// From 1; none for a file found by its name.
    pub line: Option<u32>,
    /// The line's text.
    pub text: String,
}

/// What another device is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum DeviceKind {
    Phone,
    Tablet,
    #[default]
    Computer,
}

/// A machine on the same network that can be asked to let this one in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Nearby {
    /// What tells it from others, which [`Effect::Ask`] names.
    pub peer: String,
    pub name: String,
    /// Of its Miniphant.
    pub version: String,
}

/// A host of the user's SSH configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshHost {
    /// As the configuration names it, which [`Effect::SshAdd`] gives back.
    pub name: String,
    /// Quieter: user and address.
    pub detail: String,
}

/// Another machine wants to be let in to one of this app's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinRequest {
    /// The hub's number for it.
    pub id: u64,
    /// Who asks.
    pub name: String,
    pub kind: DeviceKind,
    /// Six digits that both screens show.
    pub number: String,
    /// It would let this machine in as well.
    pub both: bool,
    /// It can be one of the user's devices, and this app may say so.
    pub joins: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum JoinAnswer {
    Refuse,
    Allow,
    /// Also lets this machine in to the one that asks. Only with
    /// [`JoinRequest::both`].
    AllowBoth,
    /// It is the user's own: the devices and machines of both are one from
    /// then on. Only with [`JoinRequest::joins`].
    Own,
}

/// What the user's devices know of each other, by the fingerprints of the
/// machines' certificates ([`Machine::machine_id`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Circle {
    /// This one too. Empty while the user has no other.
    pub devices: Vec<CircleDevice>,
    /// Those that all of them have.
    pub machines: Vec<CircleMachine>,
    /// Those only this device has and can give to the others.
    pub offers: Vec<Offer>,
}

/// One of the user's devices.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CircleDevice {
    pub id: String,
    pub name: String,
    pub kind: DeviceKind,
    /// It is this one.
    pub this: bool,
    /// When it was let in, in seconds since the Unix epoch.
    pub since: Option<u64>,
    /// The machine it runs on.
    pub machine: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CircleMachine {
    pub machine_id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub machine_id: String,
    /// Nobody asked the user yet whether the other devices are theirs.
    pub first: bool,
}

/// This device came with a code of another, and either has something that the
/// other's devices would get.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Joining {
    /// For [`Effect::Join`] and [`Effect::DeclineJoin`].
    pub number: u64,
    /// The machine the code was for: this device has that one anyway.
    pub machine_id: String,
    /// The device whose code it was, by name, and then what each side has.
    pub from: String,
    pub devices: Vec<String>,
    pub machines: Vec<String>,
    pub our_devices: Vec<String>,
    pub our_machines: Vec<String>,
}

/// A device that came with a code and proved what it says of itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Newcomer {
    pub name: String,
    pub kind: DeviceKind,
    /// What the machines are called that it gets if it is the user's.
    pub machines: Vec<String>,
}

/// Something the mouse did.
#[derive(Debug, Clone, PartialEq)]
pub enum Click {
    /// In a window: that part gets the keyboard.
    Window {
        window: WindowId,
        part: Part,
    },
    /// On a character of a window's text, or dragging to one: selects as in
    /// Visual mode when `extend`.
    Text {
        window: WindowId,
        line: u32,
        /// In characters (grapheme clusters).
        column: u32,
        extend: bool,
    },
    /// What the pointer selected in a conversation, as plain text: a selection
    /// like that of Visual mode. The app draws it for as long as
    /// [`Window::selects`].
    Select {
        window: WindowId,
        /// The message or step it ends in, where the cursor goes.
        seq: u64,
        text: String,
    },
    /// On a block of a conversation; `fold` when on its fold line.
    Block {
        window: WindowId,
        seq: u64,
        fold: bool,
    },
    /// On a step of a conversation; `open` does what `<CR>` does there: shows
    /// its input and output, then all lines when there are more, then hides
    /// them.
    Step {
        window: WindowId,
        seq: u64,
        open: bool,
    },
    /// On the button of a step that started subagents: shows the conversation
    /// of the one, or the list.
    Follow {
        window: WindowId,
        seq: u64,
    },
    /// On [`Window::subagents`]: shows the list.
    Subagents {
        window: WindowId,
    },
    /// On a link in a conversation to a file of the session's working
    /// folder, `path` relative to it: opens it as `gf` does in a text.
    /// `line` from 1.
    File {
        window: WindowId,
        path: String,
        line: Option<u32>,
    },
    /// On any other link in what a window shows. One that leads to a page of the
    /// session's machine opens here, as `gx` does it; the others go to the
    /// browser.
    Link {
        window: WindowId,
        link: String,
    },
    /// On [`Window::served`]: opens the page, or the list of several.
    Served {
        window: WindowId,
    },
    /// On [`PageTrouble::start`].
    StartPage {
        window: WindowId,
    },
    /// On a character of the composer while the native field is not editing;
    /// `at` in Unicode scalar values. Selects up to there when `extend`.
    Compose {
        window: WindowId,
        at: u32,
        extend: bool,
    },
    /// On an offer over the composer.
    Offer {
        window: WindowId,
        index: u32,
    },
    /// On an answer to the question.
    Choice {
        window: WindowId,
        index: u32,
    },
    /// On the composer's button: sends, or stops the agent while it works
    /// and the field is empty.
    Send {
        window: WindowId,
    },
    /// To choose files for the message.
    Attach {
        window: WindowId,
    },
    /// Takes a file away from it.
    Detach {
        window: WindowId,
        index: u32,
    },
    /// On a file of the composer or of a message, by its path: opens it in a
    /// window beside the conversation.
    Attachment {
        window: WindowId,
        path: String,
    },
    /// On the button of a message that waits for its machine, by
    /// [`Outgoing::key`]: puts it back into the composer.
    TakeBack {
        window: WindowId,
        key: u64,
    },
    CloseWindow {
        window: WindowId,
    },
    /// On the button in a window's head: splits it, side by side.
    Split {
        window: WindowId,
    },
    /// On [`Head::back`].
    Back {
        window: WindowId,
    },
    Tab {
        index: u32,
    },
    CloseTab {
        index: u32,
    },
    /// On a session in the sidebar; opened beside the focused window with
    /// `split`.
    Session {
        session: SessionRef,
        split: bool,
    },
    /// On the sidebar's ground.
    Sidebar,
    /// On a row of the picker.
    Pick {
        index: u32,
    },
    /// On a choice of [`Picker::strip`]: lists what it can be instead, as its
    /// key does.
    Strip {
        part: StripPart,
    },
    /// The same on [`Composer::strip`].
    Run {
        window: WindowId,
        part: StripPart,
    },
    /// On [`Composer::context`], while there is a [`ContextShown::warning`].
    Compact {
        window: WindowId,
    },
    /// On [`Window::notice`].
    Screen {
        window: WindowId,
    },
    /// On the button of a session in the sidebar that ends it.
    End {
        session: SessionRef,
    },
    /// In the menu of a session: pins it, or lets it go when it is pinned.
    Pin {
        session: SessionRef,
    },
    /// Beside the picker or the sheet: closes it.
    Away,
    /// On a button of the sheet.
    Sheet {
        action: SheetAction,
    },
    /// On the buttons of a picker that connects ([`Picker::connect`]). One
    /// that goes on counts only once it has been on show for half a second,
    /// as `<CR>` does.
    Connect {
        answer: ConnectAnswer,
    },
    /// On an answer to [`Shown::request`], with what its card says: when
    /// another one has taken its place meanwhile, the click was not meant for
    /// that. Counts only once the card has been on show for half a second.
    Request {
        /// [`RequestCard::hub`].
        hub: String,
        /// [`RequestCard::id`].
        id: u64,
        answer: JoinAnswer,
    },
    /// On an answer to [`Shown::asks`], from 0. Counts only once the card has
    /// been on show for half a second.
    Answer {
        index: u32,
    },
    /// The line between two windows was dragged to `ratio` of the space both
    /// share.
    Divider {
        id: u32,
        ratio: f64,
    },
    /// It was double-clicked: the space is shared evenly.
    Equalize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConnectAnswer {
    /// `<Esc>`.
    Stop,
    /// `<CR>`.
    Go,
    /// `b`: also lets the other machine in to this computer. Only when it
    /// asks for that, [`ConnectState::Digits`] says so.
    GoBothWays,
    /// `o`: only opens its sessions, where `<CR>` says that it is the user's
    /// own: with `own` of [`ConnectState::Digits`].
    GoOneWay,
}

/// What the sheet with the code can do, and its key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SheetAction {
    /// `<Esc>`, `q`; `<CR>` once a device is connected.
    Close,
    /// `<CR>` while [`InviteState::Connected`] has a question: says yes to it.
    /// Counts only once the question has been on show for half a second, so
    /// that the user has seen who came.
    Give,
    /// `<Esc>`, `n` while it asks: the device gets no other machine.
    NotNow,
    /// `n`, and `<CR>` once the code is out of date or there is none.
    NewCode,
    /// `c`, `y`.
    CopyLink,
    /// `w`: whether the device may type or only watch. Makes a new code.
    Control,
    /// `r`: opens the settings, for how this machine is reached.
    Reach,
    /// `a`: the page with the app takes the place of the code, for a phone without
    /// it. Again, or `<Esc>` or `<CR>`: the code is back.
    App,
    /// `1` … and `<CR>`: this answer of [`Sheet::End`], from 0.
    Answer { index: u32 },
}

// ── What the desk asks of the app ──────────────────────────────────────

/// What came of a key, a command or a click.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Response {
    /// The key did its work here, or is held until it is known whose it is
    /// ([`Effect::Pass`]). Otherwise it belongs to the terminal or the
    /// native field that has the keyboard.
    pub consumed: bool,
    /// To carry out in this order.
    pub effects: Vec<Effect>,
    /// Call [`Desk::timeout`] when this many milliseconds passed. Every
    /// response takes the place of the one before it: its wait counts, and
    /// none means there is nothing to wait for.
    pub wait_ms: Option<u32>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// Hands the key events held under these numbers ([`Desk::key`]) to the
    /// terminal of this window, in this order. Right after `<Esc>` it takes
    /// the hub a moment to tell that the agent is in Normal mode; keys typed
    /// in it wait here rather than reach the wrong reader.
    Pass { window: WindowId, events: Vec<u64> },
    /// Takes the key events held under these numbers as if they were pressed
    /// now, in this order: each goes to [`Desk::key`] under a new number and,
    /// when that does not take it, to the field that has the keyboard, input
    /// method included. First give the keyboard to what [`Desk::shown`] says.
    /// They were typed while an agent's popup closed.
    Retype { events: Vec<u64> },
    /// Forgets the key events held under these numbers.
    Drop { events: Vec<u64> },
    /// Starts a session, then [`Desk::opened`] or [`Desk::failed`] with the
    /// same `window`. `harness` none for a shell.
    Start {
        window: WindowId,
        machine: String,
        cwd: String,
        harness: Option<String>,
        /// Start the harness's text field in its Vim mode.
        vim: bool,
        /// A [`Model::id`] and one of its efforts; none for the harness's own
        /// choice.
        model: Option<String>,
        effort: Option<String>,
        /// A [`Conversation::id`] of the harness to go on with.
        resume: Option<String>,
        /// It gets a working tree of its own of the repository `cwd` is in.
        worktree: Option<NewWorktree>,
        /// The number of the session that goes on as this one, which it has again
        /// where its hub can do that.
        was: Option<String>,
    },
    /// Has a running agent go on with another model or effort; what is none
    /// stays. Why it does not is said with [`Desk::say`].
    SetModel {
        session: SessionRef,
        model: Option<String>,
        effort: Option<String>,
    },
    /// Writes the conversation of `session` into a file on its machine, for
    /// another agent to read, then [`Desk::took_along`] with the same
    /// `draft`.
    TakeAlong { draft: u64, session: SessionRef },
    /// Lists what the harnesses of a machine kept of earlier conversations,
    /// then [`Desk::set_conversations`].
    ListConversations { machine: String },
    /// Searches for what was said in the earlier conversations of a machine,
    /// then [`Desk::set_found_conversations`] with the same `ask`. One that
    /// comes back after a later one is ignored.
    FindConversations {
        ask: u32,
        machine: String,
        query: String,
    },
    /// Opens a session that installs a harness or signs the user in to it,
    /// then [`Desk::opened`] or [`Desk::failed`] with the same `window`.
    SetUpAgent {
        window: WindowId,
        machine: String,
        harness: String,
        step: SetUpStep,
    },
    /// Ends the session. When that is refused: [`Desk::not_ended`].
    Close(SessionRef),
    /// The same, and removes the working tree its hub made for it.
    CloseAndRemove(SessionRef),
    Rename {
        session: SessionRef,
        name: Option<String>,
    },
    /// Pins the session, or lets it go. It is shown so once
    /// [`Desk::set_machines`] says it.
    Pin { session: SessionRef, on: bool },
    /// Loads what the window shows and hands it in with [`Desk::set_text`].
    /// Also asked for again by `r`.
    Load { window: WindowId, view: View },
    /// Puts a copy of a file on the session's machine into the downloads of this
    /// computer, shows it there and says so with [`Desk::say`]. It is not opened:
    /// an agent may have written it.
    Save { session: SessionRef, path: String },
    /// Tries at once to connect to this machine: the user wants something there.
    Reconnect { machine: String },
    /// Hands in a shell's text, scrollback included, with
    /// [`Desk::set_text`], and carries out what comes of that at once: it is
    /// what the key was for. The window shows it in place of the live terminal
    /// while [`Window::frozen`]. Every row of the screen is a line, empty
    /// ones at its end too, so that nothing jumps; [`Text::line`] is the
    /// row of the terminal's cursor.
    Freeze { window: WindowId },
    /// Scrolls the conversation of a window; the place of every other text
    /// is in [`Window::top`].
    Scroll { window: WindowId, by: Scroll },
    /// Scrolls what [`Window::question`] is about, where it is too long to be
    /// on show at once; without a window that of the card in the middle, of
    /// [`Shown::request`], [`Shown::asks`] or [`Sheet::End`].
    ScrollCard {
        window: Option<WindowId>,
        by: Scroll,
    },
    /// Brings a block of the conversation into view.
    Reveal { window: WindowId, seq: u64 },
    /// Lists the folders in `path` of the machine, then
    /// [`Desk::set_folders`].
    ListFolders { machine: String, path: String },
    /// Looks for folders of the machine by letters of their names, then
    /// [`Desk::set_found_folders`] with the same `ask`. One that comes back after
    /// a later one is ignored.
    FindFolders {
        ask: u32,
        machine: String,
        query: String,
    },
    /// Searches the session's folder, then [`Desk::set_found`] with the same
    /// `ask`. One that comes back after a later one is ignored.
    Find {
        ask: u32,
        session: SessionRef,
        /// The files' text, not their names.
        text: bool,
        query: String,
    },
    /// Sends a message, a command or attachments' paths to the agent, in
    /// place of what stands in its own field: now, or once its machine is
    /// there again. Then at once [`Desk::sent`] with the key it goes by, and
    /// [`Desk::set_prompts`] and [`Desk::returned`] with what becomes of it.
    Send { session: SessionRef, text: String },
    /// Takes back a message that waits for its machine, if it has not gone out
    /// by now: [`Desk::set_prompts`] tells.
    TakeBack { session: SessionRef, key: u64 },
    /// Stops what the agent does now.
    Stop(SessionRef),
    /// Presses keys in the session's terminal, written as the protocol
    /// writes them, e.g. `shift+tab`.
    Press {
        session: SessionRef,
        keys: Vec<String>,
    },
    /// Answers the question `seen` by pressing a choice's keys.
    Answer {
        session: SessionRef,
        seen: String,
        keys: Vec<String>,
        /// The user's own words, typed after the keys.
        text: Option<String>,
    },
    /// Reads what went into a step and what came out, then
    /// [`Desk::set_step_detail`].
    LoadStep { session: SessionRef, seq: u64 },
    /// Asks for the subagents of a session, then [`Desk::set_subagents`].
    AskSubagents(SessionRef),
    /// Asks for the agent's commands, then [`Desk::set_agent_commands`].
    AskCommands(SessionRef),
    /// Asks what the agent wants to know, then [`Desk::set_question`], with
    /// none when there is no question or the hub cannot say.
    AskQuestion(SessionRef),
    /// Lets the user choose files, uploads them to the machine of the
    /// window's session, then [`Desk::attached`] for each, with the
    /// [`Composer::draft`] the window has now.
    Attach { window: WindowId },
    /// Puts text on the system's clipboard.
    Copy(String),
    /// Opens an address of the web in the browser. Whoever wrote the text it
    /// stands in chose it.
    OpenLink(String),
    /// Has the web view of a page do something, by [`PageShown::number`]. There is
    /// one for each of [`Shown::pages`], from the first [`PageAct::Load`] on.
    Page { page: u64, act: PageAct },
    /// Asks what programs of a machine serve as pages, for a session alone or all
    /// of them, then [`Desk::set_pages`] with the same two.
    AskPages {
        machine: String,
        session: Option<String>,
    },
    /// Opens the configuration file in the user's editor.
    OpenConfig,
    /// Writes the configuration file, which has this text now. It counts
    /// already: [`Desk::options`] and [`Desk::look`] may be others.
    WriteConfig(String),
    /// Another look is tried out, or no more: [`Desk::look`] has it.
    Dress,
    /// Writes this file into the folder with the user's themes. It counts
    /// already.
    WriteTheme(ThemeFile),
    /// Takes the file of the theme with this name away.
    RemoveTheme(String),
    /// Looks for what other terminals are set to, then [`Desk::set_imports`].
    FindImports,
    /// Lets the user choose a theme or another terminal's configuration, then
    /// [`Desk::offer_import`].
    ChooseImport,
    /// Reads this one, which may begin with `~`, then [`Desk::offer_import`].
    ReadImport(String),
    /// Shows [`Desk::import_sheet`].
    ShowImport,
    /// Opens the app's own settings.
    Settings,
    /// Shows the page of the first start.
    Welcome,
    /// Asks the machine's hub to invite a device, then [`Desk::invited`] or
    /// [`Desk::invite_failed`] with the same `ask`.
    Invite {
        ask: u32,
        machine: String,
        control: bool,
    },
    /// Takes back an invitation nobody used.
    CloseInvite { machine: String, ticket: u64 },
    /// The user gives a new device the other machines too: asks each of
    /// `machines` for an invitation and hands them, sealed, to the device that
    /// used the invitation `ticket` of `machine`. Then [`Desk::introduced`].
    Introduce {
        machine: String,
        ticket: u64,
        control: bool,
        machines: Vec<String>,
    },
    /// The user says that the device that used the invitation `ticket` of
    /// `machine` is theirs. Then [`Desk::joined`].
    LetJoin { machine: String, ticket: u64 },
    /// The user joins the devices of another: [`Joining::number`].
    Join { number: u64 },
    /// They do not.
    DeclineJoin { number: u64 },
    /// Gives a machine, by its [`Machine::machine_id`], to the user's other
    /// devices. Why that did not work is said with [`Desk::say`].
    Share { machine_id: String },
    /// The user keeps it to this device.
    KeepHere { machine_id: String },
    /// Has the hub on this computer trust the user's devices anew. Why that did
    /// not work is said with [`Desk::say`].
    StartOver,
    /// The picker *Add a machine* has opened: look for machines nearby and
    /// read the SSH configuration, then [`Desk::set_nearby`] and
    /// [`Desk::set_ssh_hosts`], again when they change.
    FindMachines,
    /// Asks a machine nearby to let this one in. Of this, [`Effect::SshAdd`]
    /// and [`Effect::Paste`] tell with [`Desk::connecting`], and in the end
    /// with [`Desk::machine_added`], each with the same `ask`.
    Ask { ask: u32, peer: String },
    /// Adds the machine of a host of the SSH configuration, or of one the
    /// user typed, such as `user@box`, without asking the user anything.
    SshAdd { ask: u32, host: String },
    /// Adds the machine a link leads to; without one, the link on the
    /// system's clipboard.
    Paste { ask: u32, link: Option<String> },
    /// The user has compared the digits, and the other side allows it:
    /// finish what [`Effect::Ask`] began.
    AcceptAsk { ask: u32, how: Accept },
    /// Gives up adding a machine.
    CancelAdd { ask: u32 },
    /// Opens the page of the system's settings that allows the app the local
    /// network.
    NetworkSettings,
    /// Starts a terminal on `machine`, this computer, that does what
    /// [`Effect::SshAdd`] could not without the user, or with `install` puts
    /// Miniphant on the host first. Then [`Desk::opened`] or [`Desk::failed`]
    /// with the same `window`, and later as after `SshAdd`.
    RunInTerminal {
        ask: u32,
        window: WindowId,
        machine: String,
        host: String,
        install: bool,
    },
    /// Answers a [`JoinRequest`].
    AnswerAsk {
        machine: String,
        id: u64,
        answer: JoinAnswer,
    },
    /// Leaves the app. Sessions go on.
    Quit,
}

/// What the user agrees to with a machine nearby.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Accept {
    /// This app opens its sessions.
    OneWay,
    /// It gets into this computer, too.
    BothWays,
    /// It is the user's own.
    Own,
}

/// Why a prompt was not sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unsent {
    /// The hub, or the app, refused it, for this reason in words.
    Refused { reason: String },
    /// It waited for an hour.
    Late,
    /// It went out, and the connection broke before the answer.
    Unknown,
}

/// What the web view of a page is to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageAct {
    /// Asks the machine's page door for the address that leads there from this
    /// device, tells it with [`Desk::page_leads`] and loads it. When nothing
    /// answers, or it is refused: [`Desk::page_failed`]. With `again` what is on
    /// show loads anew, at the place it is scrolled to.
    Load {
        session: SessionRef,
        at: PageAt,
        again: bool,
    },
    Back,
    Forward,
    Scroll(Scroll),
    /// Goes to the next place with this text, then [`Desk::page_found`]. While it
    /// is typed (`ahead`) that may be where one is already. An empty text takes the
    /// mark away.
    Find {
        text: String,
        back: bool,
        ahead: bool,
    },
    /// Takes a picture of what is on show and brings it to the machine of
    /// `session`, then [`Desk::attached`] with this `draft`; and hands in what is
    /// selected in the page with [`Desk::page_quoted`]. The page may be off show by
    /// then.
    Tell {
        draft: u64,
        session: SessionRef,
    },
    /// Opens what it shows in the browser, by its address on this device.
    Browse,
}

/// What a web view has now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PageSaid {
    /// On this device.
    pub address: String,
    pub title: String,
    /// There is something to go back to in it, and forward.
    pub back: bool,
    pub forward: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scroll {
    /// Lines of text, down when positive.
    Lines(i32),
    /// Halves of what is on show, down when positive.
    HalfPages(i32),
    Top,
    Bottom,
}

// ── What the app draws ─────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    pub mode: Mode,
    /// All of them; drawn when there are two or more, those that are
    /// [`Tab::shown`].
    pub tabs: Vec<Tab>,
    /// Those there is no room for, on both sides: how many, to draw at the
    /// ends of the others. A click goes to the nearest of them.
    pub tabs_before: MoreTabs,
    pub tabs_after: MoreTabs,
    /// The current tab's windows, from the top left to the bottom right; the
    /// focused one alone while it is zoomed.
    pub windows: Vec<Window>,
    pub dividers: Vec<Divider>,
    pub sidebar: Sidebar,
    pub status: StatusLine,
    pub prompt: Option<Prompt>,
    pub picker: Option<Picker>,
    pub sheet: Option<Sheet>,
    /// Another machine wants in. Drawn over everything, with no answer
    /// chosen. The answers are numbered as they stand: that it is the user's
    /// own if [`RequestCard::joins`], allow, allow both ways if
    /// [`RequestCard::both`], refuse. `m`, `y`, `b` and `n` do the same.
    pub request: Option<RequestCard>,
    /// What the user is asked or told about their devices. Drawn over
    /// everything like the request, which comes first: it came by itself, so
    /// the keyboard stays where it is, and its keys count after a pause in
    /// typing ([`Desk::card_key`]).
    pub asks: Option<AskCard>,
    /// What may follow the keys typed so far. Empty until the user
    /// hesitates ([`Options::hint_ms`]).
    pub hints: Vec<Hint>,
    /// The pages whose web views the app keeps, on show or not, by
    /// [`PageShown::number`]: those of the tabs the user was in lately. All others
    /// go, with whatever runs in them.
    pub pages: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tab {
    pub title: String,
    /// The number of that session, when another tab has the same title.
    pub number: Option<String>,
    /// The mark of the session its focused window is about.
    pub icon: Option<String>,
    pub current: bool,
    /// There is room for it: see [`Desk::set_tabs_room`].
    pub shown: bool,
    /// A session in it waits for the user.
    pub waiting: bool,
    /// Every session a window of this tab shows, or goes back to when its
    /// text is closed. Their terminals stay alive, on show or not. Empty for a
    /// tab nobody was in lately: a terminal is there again as soon as one
    /// goes to it.
    pub held: Vec<Held>,
}

/// Tabs there is no room for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MoreTabs {
    pub count: u32,
    /// A session in one of them waits for the user.
    pub waiting: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    pub window: WindowId,
    pub session: SessionRef,
}

/// In points, from the top left of the area given to [`Desk::set_area`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    pub id: WindowId,
    /// Of what it shows, without its head.
    pub frame: Rect,
    /// The line on top of it, when its tab has two windows or more, or when it
    /// shows something one went to from a session.
    pub head: Option<Head>,
    pub view: View,
    /// It has the keyboard, unless the sidebar, the prompt or the picker
    /// does.
    pub focused: bool,
    pub part: Part,
    /// A session starts here ([`Effect::Start`]).
    pub starting: bool,
    /// Why there is nothing to see: the session did not start or has ended,
    /// or the text could not be loaded.
    pub problem: Option<String>,
    /// The keys in that, as in [`Message::keys`].
    pub problem_keys: Vec<(u32, u32)>,
    /// The block the cursor is on in a conversation, by its `seq`.
    pub block: Option<u64>,
    /// The step of that block the cursor is on, by its `seq`; none when it is
    /// on the block itself.
    pub step: Option<u64>,
    /// Whether to draw where the cursor is in a conversation: its messages have
    /// the keyboard, or something there was just copied.
    pub marked: bool,
    /// What [`Click::Select`] told of is still selected.
    pub selects: bool,
    /// The blocks that are unfolded, by their `seq`. Those that cannot be
    /// folded are not among them.
    pub unfolded: Vec<u64>,
    /// The steps whose input and output show below them, by their `seq`:
    /// [`Desk::step_detail`].
    pub opened: Vec<u64>,
    /// Those of them that show all lines, not only [`steps::STEP_LINES`].
    pub whole: Vec<u64>,
    /// A shell shows its text, not the live terminal.
    pub frozen: bool,
    /// Its long lines go on below, broken where they reach the edge, rather than
    /// beyond it.
    pub wrap: bool,
    /// How many lines [`Desk::lines`] has for it.
    pub lines: u32,
    /// The first of them on show; see [`Desk::set_view`].
    pub top: u32,
    /// Where the cursor is in them, when it is drawn.
    pub cursor: Option<Position>,
    /// What was sent and is not in the conversation yet, in order: drawn at its
    /// end.
    pub outgoing: Vec<Outgoing>,
    /// The field under a conversation.
    pub composer: Option<Composer>,
    /// Stands in the composer's place, or over it: [`QuestionCard::writing`].
    pub question: Option<QuestionCard>,
    /// What the agent does, while it works.
    pub activity: Option<String>,
    /// `3 subagents at work`, below that, on a button for
    /// [`Click::Subagents`]: in the conversation of their session while there
    /// are any.
    pub subagents: Option<String>,
    /// The agent whose conversation or steps it shows is at work itself: its
    /// last turn is not over. See [`Desk::works`].
    pub works: bool,
    /// The agent's terminal over the conversation. Only the user opens it.
    pub popup: Option<Popup>,
    /// The terminal takes the size of this window: it is on show. Else it is
    /// behind the conversation, and has the size for that whatever the window's
    /// is (`mphant_term::Size::unseen`).
    pub follows: bool,
    /// The agent shows something of its own that is not here: a line over the
    /// composer. A click on it opens that: [`Click::Screen`].
    pub notice: Option<Message>,
    /// With [`View::Page`].
    pub page: Option<PageShown>,
    /// In a conversation: what is served for its session and not on show beside it,
    /// by its title or address. A button for [`Click::Served`].
    pub served: Option<String>,
}

/// A page in a window. Its head has buttons that run `page.reload`, `page.phone`,
/// `read.quote` and `read.link`, and in a menu the others of its commands.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PageShown {
    /// Names its web view, which stays the same wherever the window goes.
    pub number: u64,
    /// Its title, else its address.
    pub title: String,
    /// At the machine, as one reads it: `localhost:5173/pricing`.
    pub address: String,
    /// The same to copy.
    pub link: String,
    /// `page.back` and `page.forward` lead somewhere.
    pub back: bool,
    pub forward: bool,
    /// It is as wide as a phone, and is told that it is one.
    pub phone: bool,
    /// The web view has it, and is drawn.
    pub here: bool,
    /// It is an HTML file: `read.open` shows its source.
    pub file: bool,
    /// In place of the page.
    pub trouble: Option<PageTrouble>,
}

/// Why there is no page to see, and what helps. It is tried again by itself while
/// nothing answers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PageTrouble {
    pub text: String,
    /// What the button says that has the agent start its program,
    /// [`Click::StartPage`], and its key in symbols; empty for none.
    pub start: Option<String>,
    pub start_key: String,
    /// The same of the one that runs `page.reload`.
    pub again: String,
    pub again_key: String,
}

/// A message on its way into a conversation, drawn like one that is in it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outgoing {
    /// Tells it from the others.
    pub key: u64,
    pub text: String,
    pub files: Vec<Attachment>,
    /// It is sent once its machine is connected: says so, with a button that
    /// puts it back into the composer ([`Click::TakeBack`]).
    pub waits: bool,
}

/// What a window shows, in one line.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Head {
    pub frame: Rect,
    /// The harness, for two letters where there is no mark for it.
    pub agent: Option<String>,
    /// The mark of the agent, or of a shell.
    pub icon: Option<String>,
    /// With more than one machine the name of its own: to draw before the number,
    /// and never left out for want of room.
    pub machine: Option<String>,
    /// The session's name.
    pub name: String,
    /// The number of that session, which `:b` takes: quietly, before the name.
    pub number: Option<String>,
    /// Quieter: its title, or which file or view of it this is.
    pub detail: String,
    pub branch: Option<String>,
    /// The way back from what one went to, a button at the very left:
    /// [`Click::Back`]. Never cut.
    pub back: Option<WayBack>,
}

/// Where `q` leads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WayBack {
    /// `1 miniphant`, `changes`: to draw after a `‹`.
    pub text: String,
    /// The key that does it, in symbols; empty for none.
    pub key: String,
}

/// The app's own text field for an agent. Offsets count Unicode scalar
/// values.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Composer {
    /// The number of the message that is written here. What is uploaded for
    /// it takes a while, and finds it by this wherever it is then
    /// ([`Desk::attached`]).
    pub draft: u64,
    pub text: String,
    /// Grew when the desk changed text or cursor; only then set the native
    /// field to them.
    pub revision: u32,
    pub cursor: u32,
    /// From, and up to but not including.
    pub selected: Option<(u32, u32)>,
    /// The native field has the keyboard; else draw a block cursor.
    pub insert: bool,
    pub placeholder: String,
    /// The files that go with the message.
    pub attachments: Vec<Attachment>,
    /// The agent, its model and its effort, each with what lists its others:
    /// [`Click::Run`]. Empty while a message waits for the agent.
    pub strip: Vec<StripItem>,
    /// What else there is to say: that a message waits, or what the agent
    /// says of its mode.
    pub about: Vec<String>,
    /// How full the agent's context is, between the two.
    pub context: Option<ContextShown>,
    /// The agent works: the button stops it while the field is empty.
    pub working: bool,
    pub offers: Option<Offers>,
}

/// How full an agent's context is, as it is drawn.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ContextShown {
    /// `42 %`, or the tokens alone: `84k`.
    pub figure: String,
    /// `84k of 200k tokens`, for who points at it.
    pub detail: String,
    /// `Context 85 % full · /compact`: it is nearly full. Takes the place of
    /// the figure where there is room for it. Either has the colour of what
    /// wants attention then, and a click on it writes the command into the
    /// composer: [`Click::Compact`].
    pub warning: Option<String>,
    /// The keys that do the same, in symbols; empty for none.
    pub key: String,
}

/// A file that goes with a message.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Attachment {
    pub name: String,
    /// On the machine of the session.
    pub path: String,
    /// It can be shown as a picture.
    pub picture: bool,
    /// In bytes, when known.
    pub size: Option<u64>,
}

/// The agent's commands, or sessions and files, over the composer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Offers {
    pub rows: Vec<PickerRow>,
    pub chosen: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QuestionCard {
    /// The title of the agent that asks, and its mark.
    pub agent: String,
    pub agent_icon: String,
    pub kind: QuestionKind,
    pub icon: String,
    pub title: Option<String>,
    pub text: String,
    pub code: Option<String>,
    /// Not all of what it would do is here: over the answers stands the offer to
    /// show all of it, which does what `card.dialog` does.
    pub cut: bool,
    /// That offer is what is chosen, and none of the answers.
    pub whole: bool,
    pub choices: Vec<CardChoice>,
    /// Which of them the key gives that answers. As many as there are while the
    /// user writes his message: none.
    pub chosen: u32,
    /// The user writes his own words for the chosen answer, or was writing a
    /// message when it came up: [`Window::composer`] is the field for that,
    /// below it, and has the keyboard.
    pub writing: bool,
    /// Which question it is, for [`crate::Desk::set_card_view`].
    pub ask: String,
    pub scroll_keys: ScrollKeys,
}

/// The keys that lead through a card too long to be on show at once
/// ([`Effect::ScrollCard`]), in symbols; empty for none.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScrollKeys {
    pub down: String,
    pub up: String,
    /// What reads on before it gives the chosen answer, while the end of it was
    /// not on show yet: this goes before the others. Empty once it was.
    pub on: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CardChoice {
    pub label: String,
    pub detail: Option<String>,
    pub kind: ChoiceKind,
    /// Choosing it opens a field for the user's own words.
    pub writes: bool,
}

/// Rows of a terminal, from 0, both ends included.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Rows {
    pub top: u32,
    pub bottom: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Popup {
    /// The agent's.
    pub title: String,
    pub rows: Rows,
    /// It takes the whole screen.
    pub whole: bool,
}

/// A place in a text: a line, and a column in characters (grapheme
/// clusters), both from 0.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Position {
    pub line: u32,
    pub column: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Divider {
    pub id: u32,
    /// The windows are side by side and the line is upright.
    pub upright: bool,
    /// The line itself.
    pub frame: Rect,
    /// The space the windows on both sides share.
    pub area: Rect,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sidebar {
    pub visible: bool,
    /// It stands at the right of the windows, mirrored.
    pub right: bool,
    pub focused: bool,
    /// The session the cursor is on; the focused window's while the sidebar
    /// does not have the keyboard.
    pub cursor: Option<SessionRef>,
    /// Only what matches is listed; the prompt edits it.
    pub filter: String,
    pub listed: Vec<Listed>,
    /// No phone is paired yet: a row that runs `device.add`.
    pub add_phone: bool,
}

/// A row of the sidebar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub session: SessionRef,
    /// The session's number, which `:b` takes: before the name.
    pub number: String,
    /// Of its agent, or of a shell.
    pub icon: String,
    /// A second line for what matters now: what a waiting session asks, what
    /// a working one does.
    pub note: Option<String>,
    /// Lines changed in its working tree; none when there are none.
    pub added: Option<u32>,
    pub removed: Option<u32>,
    /// How many agents work for it that its agent started.
    pub subagents: u32,
    /// The pinned ones of a machine come first.
    pub pinned: bool,
    /// It is among those `V` selects.
    pub selected: bool,
    /// A window of the current tab shows it, or something of it.
    pub on_show: bool,
    /// What it is called: a shell by what runs in it and its folder.
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StatusLine {
    /// `NORMAL`, `INSERT`, `SEARCH`, …; [`Shown::mode`] tells its colour.
    pub mode: String,
    /// Of the session of the focused window, as in its [`Head`].
    pub agent: Option<String>,
    pub icon: Option<String>,
    /// See [`Head::machine`].
    pub machine: Option<String>,
    pub name: String,
    /// See [`Head::number`].
    pub number: Option<String>,
    pub detail: String,
    pub branch: Option<String>,
    /// Lines changed in its working tree; none when there are none.
    pub added: Option<u32>,
    pub removed: Option<u32>,
    /// The keys typed so far, in symbols.
    pub pending: String,
    /// `12,4  38%` in a text; `2 of 7` while a search is typed; else empty.
    pub ruler: String,
    /// Sessions that wait for the user, on all machines.
    pub waiting: u32,
    /// The keys that lead to the next of them, in symbols; empty for none.
    pub waiting_key: String,
    /// The keys that count now, at the right end. What there is no room for is
    /// left out from the end, but never one that is [`MomentKey::back`].
    pub moment: Vec<MomentKey>,
    pub message: Option<Message>,
}

/// A key of the moment: `shown` in a cap, `text` quietly behind it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MomentKey {
    /// In symbols, e.g. `⌃k`; empty where `text` is about all keys.
    pub shown: String,
    /// What it does, in a word or two.
    pub text: String,
    /// The command a click on it runs; empty for what only a key can do.
    pub command: String,
    /// It leads back, or out of a program.
    pub back: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub text: String,
    /// The pieces of it that are keys, to draw in caps, in order: from, and up
    /// to but not including, in characters.
    pub keys: Vec<(u32, u32)>,
    pub error: bool,
    /// The command a click on it runs, which is what it offers; empty for none.
    pub command: String,
}

/// One line typed at the bottom, in the app's native field: a search, the
/// sidebar's filter or a session's new name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prompt {
    /// `/`, `?`, or a word such as `Name`.
    pub label: String,
    /// What the field starts with; from then on the field has the text and
    /// [`Desk::typed`] tells of it.
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picker {
    /// It is for this window, which was just split off: drawn in it, and the
    /// window goes again when nothing is chosen.
    pub window: Option<WindowId>,
    pub title: String,
    /// Stands right before the field, in its font: `:` for the command line,
    /// else empty.
    pub prefix: String,
    /// The field's text. The app sets it when it differs from what the
    /// field has: `<Tab>` completes and `<C-w>` takes a folder away.
    pub query: String,
    /// The rest of the likeliest completion, drawn quietly behind the query.
    pub ghost: String,
    pub placeholder: String,
    pub rows: Vec<PickerRow>,
    pub chosen: u32,
    /// Results are on their way.
    pub busy: bool,
    /// Drawn before the rows, under its group like them, but quiet and not to
    /// be chosen: that machines nearby are still looked for.
    pub looking: Option<PickerRow>,
    /// A machine is being added. In [`ConnectState::Connecting`] the field
    /// and the rows stay, with a spinner in place of the icon of the `chosen`
    /// one; every other state is drawn instead of them.
    pub connect: Option<Connect>,
    /// What a new session runs, to draw below the rows; empty in every other
    /// picker.
    pub strip: Vec<StripItem>,
    /// Whether it gets a working tree of its own, and on which branch, to draw
    /// below that. Empty where there can be none.
    pub tree: Vec<StripItem>,
    /// Quiet, below everything else; empty for none.
    pub footnote: String,
}

/// One of the choices a session starts with, or goes on with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StripItem {
    pub part: StripPart,
    pub icon: Option<String>,
    /// e.g. `Claude Code`.
    pub text: String,
    /// In symbols, to draw, e.g. `⌃A`; empty for none.
    pub key: String,
    /// The rows are what it can be.
    pub open: bool,
    /// Whether it is on, when it is a switch.
    pub on: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StripPart {
    /// `<C-a>`
    Agent,
    /// `<C-o>`
    Model,
    /// `<C-e>`
    Effort,
    /// `<C-r>`
    Machine,
    /// `<C-g>`: turns it on and off, and lists nothing.
    Worktree,
    /// `<C-b>`
    Branch,
}

/// A machine that is being added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connect {
    /// The machine's name, or what stands in a sentence for that of a link.
    pub name: String,
    pub icon: String,
    pub state: ConnectState,
    /// In [`ConnectState::NeedsTerminal`] and [`ConnectState::NotInstalled`]
    /// the chosen of the two answers: 0 goes on, 1 is *Not now*. `<CR>` takes
    /// it, `1` and `2` take theirs.
    pub chosen: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ConnectState {
    #[default]
    Connecting,
    /// Its screen shows these digits too. Somebody there has to allow it, and
    /// then the user has to say with `<CR>` that they are the same.
    Digits {
        /// Shown in two groups of three.
        number: String,
        /// The other side allows it: only now can the user go on.
        allowed: bool,
        /// It wants to type in the sessions of this computer as well, known
        /// once it allows. The user may choose that with `b`; `<CR>` leaves
        /// it out.
        both: bool,
        /// The other side says that this computer is its user's own. Then
        /// `<CR>` says so here, too, `o` only opens its sessions, and `both` is
        /// not on offer.
        own: bool,
        /// The user has gone on. The desk fills it in.
        confirmed: bool,
    },
    /// SSH wants a password or an answer, which is given in a terminal.
    NeedsTerminal {
        /// What `ssh` said, else the command that is run.
        line: String,
    },
    /// There is no Miniphant on it. It is installed in a terminal.
    NotInstalled {
        /// The command that does it.
        line: String,
    },
    /// The system asks the user whether the app may use the local network, and
    /// lets nothing through before that. It goes on by itself once the user
    /// allows it. Of the systems with this desk only macOS does so.
    NetworkAsked,
    /// The user did not allow it, now or long ago. `<CR>` opens the page where
    /// it can be, and then it goes on by itself.
    NetworkDenied,
    /// Why not, in a sentence. `<CR>` tries again.
    Failed { problem: String },
}

/// A row that leads to an import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportOffer {
    /// `Import from Ghostty`.
    pub title: String,
    /// `Tokyo Night · JetBrains Mono 13`, or the names of several.
    pub detail: String,
}

/// What an import would bring, to choose from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportSheet {
    /// `Import from Ghostty`.
    pub title: String,
    /// The file or the profile it was read from.
    pub from: String,
    pub rows: Vec<ImportRow>,
    /// What the app has nothing like, in one line; empty for none.
    pub stays: String,
    pub button: String,
}

/// Something with a tick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportRow {
    pub id: String,
    pub icon: String,
    pub title: String,
    pub detail: String,
    pub on: bool,
    /// Of colours: the light ones and the dark ones, those there are.
    pub swatches: Vec<Swatch>,
}

/// Something of the app's own that stands over the windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sheet {
    /// Add a phone or a computer.
    Invite(InviteSheet),
    /// Whether sessions are to end, and what becomes of their working trees. Its
    /// answers are [`SheetAction::Answer`]. The last one, chosen at first, ends
    /// nothing, as [`SheetAction::Close`] does.
    End(AskCard),
}

/// A question in the middle of the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskCard {
    pub title: String,
    /// The mark of an agent, or another icon.
    pub icon: String,
    pub text: Option<String>,
    /// Its answers, numbered from 1; with one there is only something to say.
    pub choices: Vec<CardChoice>,
    /// The one `<CR>` takes; none until the user has chosen one.
    pub chosen: Option<u32>,
    pub scroll_keys: ScrollKeys,
}

/// A code to scan. What its buttons do: [`SheetAction`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InviteSheet {
    /// The name of the machine the code leads to.
    pub machine: String,
    pub state: InviteState,
    /// The device may type and start sessions, not only watch.
    pub control: bool,
    /// The one code on show is the app's page.
    pub app: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InviteState {
    /// The code is on its way.
    Preparing,
    Waiting {
        /// What the code holds.
        link: String,
        /// In seconds since the Unix epoch.
        until: u64,
    },
    Connected {
        name: String,
        kind: DeviceKind,
        icon: String,
        /// The one the code leads to first, then those the user gave it.
        machines: Vec<InvitedMachine>,
        /// Whether it gets more than that.
        question: Option<InviteQuestion>,
    },
    OutOfDate,
    /// Why there is no code, in a sentence.
    Failed {
        problem: String,
    },
}

/// Whether a device that has come is the user's, or gets the other machines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InviteQuestion {
    pub title: String,
    pub text: String,
    /// What [`SheetAction::Give`] and [`SheetAction::NotNow`] say.
    pub yes: String,
    pub no: String,
}

/// A machine a new device was to get.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvitedMachine {
    pub name: String,
    pub icon: String,
    /// It is the computer the app runs on.
    pub here: bool,
    pub state: InvitedState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InvitedState {
    /// The device has it.
    Added,
    /// It is on its way.
    Coming,
    /// It could not be reached, and needs a code of its own.
    Missed,
}

/// See [`JoinRequest`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestCard {
    /// The hub that says so, by the app's own id, and its number there, for
    /// [`Click::Request`].
    pub hub: String,
    pub id: u64,
    /// Who asks.
    pub name: String,
    pub kind: DeviceKind,
    pub icon: String,
    /// In two groups of three.
    pub number: String,
    /// Whether [`JoinAnswer::AllowBoth`] is on offer.
    pub both: bool,
    /// Whether [`JoinAnswer::Own`] is, in its place.
    pub joins: bool,
    /// The name of the machine it wants in to.
    pub machine: String,
    /// How many more wait behind it.
    pub more: u32,
    pub scroll_keys: ScrollKeys,
}

/// What the user can do to a machine or a device for all of their devices.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CircleAct {
    /// Gives this machine to the others.
    Share { machine_id: String },
    /// Takes it from all of them.
    RemoveMachine { machine_id: String },
    /// Takes every machine from a device: [`CircleDevice::id`].
    RemoveDevice { id: String },
    /// This device goes its own way.
    Leave,
}

/// A row with a button for one of these, in the settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CircleRow {
    pub act: CircleAct,
    pub icon: String,
    pub title: String,
    pub detail: String,
    /// What the button says.
    pub button: String,
    /// It ends something: [`Desk::circle_confirm`] comes first.
    pub danger: bool,
}

/// What is asked before something ends on all of the user's devices.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CircleConfirm {
    pub title: String,
    pub text: String,
    /// What the button says that does it.
    pub button: String,
    /// Stands over `let_in`; empty without any.
    pub let_in_title: String,
    /// The devices that came in through the one that goes, each with a switch,
    /// on for one to keep, which it is at first.
    pub let_in: Vec<LetIn>,
    /// What a switch says, on at first, for the machine the device runs on; none
    /// when there is no such machine.
    pub its_machine: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LetIn {
    /// [`CircleDevice::id`]
    pub id: String,
    pub icon: String,
    pub name: String,
    /// When, in seconds since the Unix epoch.
    pub since: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PickerRow {
    /// What heads this row and those after it that have the same; drawn where
    /// it changes. Empty for none.
    pub group: String,
    pub text: String,
    /// A session's number, before it.
    pub number: Option<String>,
    /// Quieter, at the right.
    pub detail: String,
    /// The keys that do the same, in symbols, at the right end; empty for none.
    pub keys: String,
    /// The characters of `text` that matched.
    pub matched: Vec<u32>,
    /// It is a line somebody wrote: what does not fit is left out at its end,
    /// not in the middle.
    pub prose: bool,
    /// A session's, drawn as the sidebar draws it.
    pub status: Option<Status>,
    pub icon: Option<String>,
    /// It is the choice in force, to mark with a tick.
    pub current: bool,
    /// Drawn quietly: an agent that cannot be used yet.
    pub quiet: bool,
    /// What `<CR>` does with it first, e.g. `Sign in`.
    pub action: Option<String>,
}

/// `shown` is drawn as [`Paint::Key`], `text` as [`Paint::Group`] when more
/// keys follow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hint {
    /// Only what is still to be typed, as Vim writes keys, e.g. `<C-w>`.
    pub keys: String,
    /// The same in symbols, to draw.
    pub shown: String,
    /// The command's title, or the group's name when more keys follow.
    pub text: String,
    pub group: bool,
    /// Of the command or the group; none for what moves through a text.
    pub icon: Option<String>,
}

/// A line of a window's text as it is drawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub text: String,
    pub gutter: String,
    pub kind: LineKind,
    /// Selected characters: from, and up to but not including.
    pub selected: Option<(u32, u32)>,
    /// What the search found in it, likewise.
    pub found: Vec<(u32, u32)>,
    /// In a list of files or sessions, and at the heading of a file's changes.
    pub icon: Option<String>,
    /// See [`TextLine::detail`].
    pub detail: String,
    /// See [`TextLine::added`].
    pub added: Option<u32>,
    pub removed: Option<u32>,
    /// See [`TextLine::spans`].
    pub spans: Vec<Span>,
}
