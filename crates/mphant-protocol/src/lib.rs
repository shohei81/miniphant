//! Wire types shared by the Miniphant hub (`mphd`) and its clients.
//!
//! Messages are JSON text frames over a TLS WebSocket.

use std::fmt;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Default address the hub listens on and clients connect to.
pub const DEFAULT_ADDR: &str = "127.0.0.1:4747";

/// Upper bound for a single message in either direction.
pub const MAX_MESSAGE_BYTES: usize = 1 << 20;

/// What this version of the protocol knows, announced by the hub in
/// [`ServerMessage::Welcome`].
///
/// - 17: the hub keeps the terminals of its machine itself and sends them
///   as they are ([`Command::Attach`]).
/// - 18: harnesses say what they can be started with ([`Harness::models`])
///   and are set up from a device ([`Command::SetUpAgent`]); a device says
///   which hub is on its own computer ([`Command::OwnHub`]).
/// - 19: what the harnesses kept of earlier conversations is listed
///   ([`Command::Conversations`]) and gone on with ([`NewSession::resume`]);
///   a session says which model it uses and takes another
///   ([`Session::model`], [`Command::SetModel`]), and its conversation can be
///   handed to another harness ([`Command::WriteConversation`]).
/// - 20: a session can be pinned ([`Session::pinned`],
///   [`Command::PinSession`]).
/// - 21: a session can have a working tree of its own ([`NewSession::worktree`]).
///   Conversations are found by what was said in them
///   ([`Command::FindConversations`]).
///   A hub says what it knows of itself and of how it reads its sessions
///   ([`Command::Diagnostics`]).
///   The agents that an agent started are counted ([`Session::subagents`]),
///   listed ([`Command::Subagents`]) and followed.
///   A prompt can have a key, by which it is typed once however often it
///   is sent ([`Command::Prompt`]).
///   What is sent to an agent can name another session, `@session:3`
///   ([`Command::Prompt`]).
///   A session says how full its agent's context is ([`Session::context`]).
/// - 22: the user's devices know each other ([`circle`], [`Command::Book`]).
///   The usage says whose it is ([`UsageReading`]), and what is paid by use
///   ([`UsageSpent`]).
///   A working tree that went with its session is made once more
///   ([`NewWorktree::again`]). A shell says what runs in it
///   ([`Session::program`]).
///   A session that is opened again keeps its number ([`NewSession::was`]).
///   What an agent asks to do is whole, or says that it is not
///   ([`Question::cut`]).
///   What is typed says for which agent it is meant ([`Request::meant_for`]),
///   and which run of one is there ([`Session::run`]).
/// - 23: the hub keeps its computer awake while that is of use
///   ([`Command::Awake`]). Folders are found by a few letters of their names
///   ([`Command::FindFolders`]).
/// - 24: a device sees the pages that programs serve on the hub's machine
///   ([`Command::Pages`], [`Command::Connect`]), and reads a file in parts
///   ([`Command::Download`]).
pub const PROTOCOL_VERSION: u32 = 24;

/// The oldest hub a client of this version speaks to. Hubs before it kept
/// bots and followed another program's terminals; a client leaves such a
/// hub alone and says that it is too old.
pub const OLDEST_HUB: u32 = 17;

pub mod ask;
pub mod circle;
pub mod diagnostics;
pub mod login;
pub mod returned;
pub mod stream;
pub mod trouble;

pub use returned::Returned;
pub use trouble::{Trouble, Why};

/// The most of a file [`Command::ReadFile`] sends; a larger one reads as
/// [`FileBody::TooLarge`].
pub const MAX_FILE_BYTES: u64 = 256 * 1024;

/// The most entries [`ServerMessage::Files`] and [`ServerMessage::Folders`]
/// list of one folder.
pub const MAX_FOLDER_ENTRIES: usize = 1000;

/// The largest file [`Command::Upload`] and [`Command::Download`] carry, and the
/// largest part of one.
pub const MAX_TRANSFER_BYTES: u64 = 32 * 1024 * 1024;

/// The most of a step's output, and of its input, that
/// [`ServerMessage::StepDetail`] carries, in bytes.
pub const MAX_STEP_BYTES: usize = 64 * 1024;

/// The most entries [`ServerMessage::Conversations`] lists, whatever the
/// device asked for.
pub const MAX_CONVERSATIONS: u32 = 1000;

/// The most of a conversation [`Command::WriteConversation`] writes down, in
/// bytes: its end.
pub const MAX_WRITTEN_BYTES: usize = 200 * 1024;

/// The most entries [`ServerMessage::FoundFiles`],
/// [`ServerMessage::FoundText`] and [`ServerMessage::FoundConversations`] name,
/// whatever the device asked for.
pub const MAX_FOUND: u32 = 500;

/// The most entries [`ServerMessage::Subagents`] lists.
pub const MAX_SUBAGENTS: u32 = 200;

/// How long the key of a [`Command::Prompt`] stands for it: a device sends
/// neither the prompt nor its key again later than this after it made the
/// key.
pub const PROMPT_KEY_LASTS: Duration = Duration::from_secs(60 * 60);

pub mod hex {
    pub fn encode(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Lowercase hex only, so every byte string has exactly one encoding.
    pub fn decode(text: &str) -> Option<Vec<u8>> {
        let digit = |c: u8| match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            _ => None,
        };
        let (pairs, []) = text.as_bytes().as_chunks::<2>() else {
            return None;
        };
        pairs
            .iter()
            .map(|&[high, low]| Some(digit(high)? << 4 | digit(low)?))
            .collect()
    }

    /// 32 bytes as text, for `#[serde(with = "hex::bytes")]`.
    pub mod bytes {
        use serde::de::Error;
        use serde::{Deserialize, Deserializer, Serializer};

        pub fn serialize<S: Serializer>(bytes: &[u8; 32], to: S) -> Result<S::Ok, S::Error> {
            to.serialize_str(&super::encode(bytes))
        }

        pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<[u8; 32], D::Error> {
            let text = String::deserialize(from)?;
            super::decode(&text)
                .and_then(|bytes| bytes.try_into().ok())
                .ok_or_else(|| D::Error::custom("not 32 bytes in hex"))
        }
    }
}

/// What a paired device is, for its icon.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    Phone,
    Tablet,
    /// Also a kind added after this version.
    #[default]
    #[serde(other)]
    Computer,
}

/// A device paired with a machine: [`ServerMessage::Devices`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceInfo {
    /// Unique on its machine.
    pub name: String,
    #[serde(default)]
    pub kind: DeviceKind,
    /// Its system as it said when it was paired, e.g. `iOS 26.2`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
    /// Whether it may do more than watch and read.
    pub control: bool,
    /// When it was last connected, in seconds since the Unix epoch; absent
    /// when it never was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen: Option<u64>,
    /// When it last came over Tailscale, in seconds since the Unix epoch: it
    /// reaches this machine from anywhere. Absent when it never did, and from a
    /// hub before 0.1.16.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_anywhere: Option<u64>,
    /// It is connected now.
    #[serde(default)]
    pub connected: bool,
    /// It is the one that asked.
    #[serde(default)]
    pub this: bool,
    /// The same for one device on every machine it is paired with, in hex.
    /// Absent for one that has no key, as it came over SSH or runs here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// The hub on the device's own computer, by its certificate's
    /// fingerprint in hex, so that a list can show the two as one. Only the
    /// device's word ([`Command::OwnHub`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
}

/// An invitation to another machine, one of those that
/// [`Command::Introduce`] seals.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Introduced {
    /// What that machine is called.
    pub machine: String,
    /// A [`login::Invitation`] as text.
    pub link: String,
}

impl fmt::Debug for Introduced {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Introduced({})", self.machine)
    }
}

/// What the user of a visible machine says to one that asks to be let in
/// ([`ServerMessage::Asks`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AskAnswer {
    /// Its key is not heard again for ten minutes.
    Refuse,
    /// It gets control of this machine.
    Allow,
    /// And this machine of it, when [`ServerMessage::Asks`] says `both`.
    AllowBoth,
}

/// A terminal the hub keeps on its machine: a coding agent's, or a shell's.
/// It goes on whether or not a device looks at it, and across restarts of
/// the hub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    /// Its number on the machine, counting up from 1 and never given again.
    /// What people type: `mph attach 3`, `:b 3`.
    pub id: String,
    /// The harness running in it, a [`Harness::name`] such as `claude`,
    /// also when the user started it by hand in a shell. None for a shell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// Which run of the agent this is: once it ended, the next one has another,
    /// also in the same conversation. For [`MeantFor`]. Absent for a shell and
    /// from hubs before 22.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    /// What a list calls it: the name the user gave it, else its folder's.
    pub name: String,
    /// The user keeps it at hand: lists have it before the others of its
    /// machine.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    pub status: SessionStatus,
    /// The title the program in it set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Where it works now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// Whether the hub reads this agent's conversation, so that
    /// [`Command::SessionChat`] shows it as messages.
    #[serde(default)]
    pub chat: bool,
    /// The name of the git repository `cwd` is in, as `git` reads it on the
    /// hub: the main checkout's folder, also for a linked worktree. Absent
    /// outside a repository.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    /// The branch checked out there; absent on a detached head.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// The hub made the working tree it works in ([`NewSession::worktree`]);
    /// [`Command::CloseSession`] can take it away again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub worktree: bool,
    /// What runs in a shell now, by the name of its file, e.g. `vim`. Absent at
    /// its prompt, for an agent, and from hubs before 22.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    /// What the working tree of `cwd` has changed against `HEAD`, untracked
    /// files included. Absent outside a repository and before the hub
    /// counted them. It counts when a turn or a shell's command ends and
    /// when someone looks at the session, so an agent at work may be ahead
    /// of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes: Option<Changes>,
    /// When it last did something, in seconds since the Unix epoch, for
    /// the age a list shows. Absent when the hub cannot tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_at: Option<u64>,
    /// What [`NewSession::resume`] takes to go on with the agent's
    /// conversation once this session has ended. Absent while there is
    /// nothing to go on with: for a shell, before the first message, and for
    /// a harness that cannot ([`Harness::resumes`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation: Option<String>,
    /// The model the agent uses now: an [`AgentModel::id`] where the harness
    /// lists it, else its own name for it. Absent when the hub cannot tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The effort it uses now, one of [`AgentModel::efforts`]. Absent when the
    /// hub cannot tell or the model has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// How many agents work for this one now that it started itself: its
    /// subagents, and theirs ([`Command::Subagents`] lists them, with those
    /// that are done). While there are any the session is
    /// [`SessionStatus::Working`], unless it waits for the user, also when its
    /// own agent has ended its turn. It takes prompts then as ever.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub subagents: u32,
    /// How full the agent's context is, from its transcript. Absent before the
    /// first answer of a conversation, for some harnesses after a compaction
    /// until the next one, and when the harness writes nothing of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<ContextUse>,
}

fn is_zero(count: &u32) -> bool {
    *count == 0
}

/// What an agent's model had before it for its last answer. That of its
/// subagents does not count. A session tells it anew once the percentage is
/// another one, or without a window once the tokens are by a twentieth.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextUse {
    /// Tokens, that answer included.
    pub tokens: u64,
    /// How many the model takes; absent when neither transcript nor harness
    /// tells.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<u64>,
    /// The command that shortens it, as the agent takes it, e.g. `/compact`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compact: Option<String>,
}

impl ContextUse {
    /// How full it is, from 0 to 100; none without a window.
    pub fn percent(&self) -> Option<u8> {
        let window = u128::from(self.window.filter(|window| *window > 0)?);
        let percent = (u128::from(self.tokens) * 100 + window / 2) / window;
        Some(percent.min(100) as u8)
    }
}

/// An agent that a session's agent, or a subagent of its, started to work for
/// it: [`Command::Subagents`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subagent {
    /// Names it within its session. Its conversation is followed, and its
    /// steps are opened, as `<session>/<id>` where a command takes the session
    /// of a conversation: [`Command::SessionChat`], [`Command::StepDetail`],
    /// [`Command::LeaveSessionChat`].
    pub id: String,
    /// What it is to do, in a line: what the one that started it calls the
    /// work, else how its task begins. Empty when neither is known.
    pub title: String,
    /// What kind of agent it is, in its harness's word, e.g. `Explore`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default)]
    pub status: SubagentStatus,
    /// What it does now, or did last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<Step>,
    /// In seconds since the Unix epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<u64>,
    /// Absent while it works, and when nothing tells how it ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<u64>,
    /// The subagent that started it; absent when the session's own agent did.
    /// The list may not have it, when it has many.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// Whether its conversation can be followed.
    #[serde(default)]
    pub chat: bool,
}

/// What a [`Subagent`] is doing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubagentStatus {
    Working,
    /// It ended, by itself or because the user stopped it.
    Done,
    Failed,
    /// It does not work any more, and nothing tells how it ended: its agent
    /// was killed, for one. Also a status added after this client.
    #[default]
    #[serde(other)]
    Unknown,
}

/// How much a working tree has changed: see [`Session::changes`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Changes {
    pub files: u32,
    /// Lines, without those of binary files.
    pub added: u32,
    pub removed: u32,
}

/// What a session is doing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionStatus {
    /// The agent works on a turn, or the shell runs a command.
    Working,
    /// The agent waits for the user's answer: [`Command::Question`].
    Blocked,
    /// It stopped working, and nobody has looked since: [`Command::Seen`].
    Done,
    /// It waits to be told what to do.
    #[default]
    Idle,
    /// A status added after this client.
    #[serde(other)]
    Unknown,
}

/// When a hub keeps its computer awake. The screen may always go dark.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AwakeWhen {
    /// While an agent works or waits for an answer; on battery not for long when
    /// it only waits.
    #[default]
    Agents,
    /// Whenever it is plugged in, and on battery as [`Agents`](Self::Agents).
    PluggedIn,
    Never,
    /// One added after this version.
    #[serde(other)]
    Unknown,
}

/// What a hub does about it now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AwakeNow {
    /// The computer may sleep.
    #[default]
    Free,
    /// It is kept awake, as an agent works.
    Works,
    /// It is kept awake, as an agent waits for an answer.
    Waits,
    /// It is kept awake, as it is plugged in.
    PluggedIn,
    /// It may sleep: an agent waits, but has for long, on battery.
    WaitedLong,
    /// It should be kept awake, and nothing on the computer does that.
    Unable,
    /// The hub is just finding out, or one added after this version.
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Awake {
    pub when: AwakeWhen,
    pub now: AwakeNow,
}

/// The part of a device's screen a terminal is shown in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Viewport {
    pub cols: u16,
    pub rows: u16,
    /// The device shows terminals light on dark. A program that asks the
    /// terminal for its colours is told accordingly.
    #[serde(default)]
    pub dark: bool,
}

/// What a device that shows a terminal knows of it beside its content.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalState {
    /// The size it has. An emulator of another size shows it garbled.
    pub cols: u16,
    pub rows: u16,
    /// Who reads what is typed now.
    #[serde(default)]
    pub typing: Typing,
    /// Where an agent takes input, when the hub can tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<InputArea>,
    /// What an agent shows around its text field; none for a shell, and
    /// when the hub cannot read it, as while a dialog stands in its place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<AgentField>,
    /// The harness the hub started here takes no input yet, and there is
    /// nothing to see of it so far or it is still drawing: a device has
    /// nothing to show but that it starts.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub starting: bool,
}

/// An agent's text field and what its screen says beside it, for a device
/// that shows a field of its own instead.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentField {
    /// What is written in the field and not sent. A prompt the agent
    /// proposes there, or a placeholder, is no text.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// What the agent says of itself, short and in its own words: its
    /// model, its mode, how full its context is, e.g. `Opus 5.6`, `auto mode
    /// on`, `5%`. Vim's mode, hints about keys, the folder and the branch
    /// are left out. Where [`Session::context`] says how full it is too, a
    /// device shows that alone (`mphant_client::context::about`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub about: Vec<String>,
    /// What it says it does while it works, e.g. `Catapulting… 2s · ↓ 12
    /// tokens`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<String>,
}

/// Who reads what is typed into a terminal now, as the hub makes out from
/// its screen. A device decides by it which keys are its own.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Typing {
    /// A shell at its prompt, or a program that goes line by line.
    #[default]
    Shell,
    /// An agent's text field without Vim's modes.
    Plain,
    /// An agent's text field in Vim's Insert mode.
    Insert,
    /// An agent's text field in Vim's Normal or Visual mode: keys are
    /// commands, not text.
    Normal,
    /// A program that has the whole screen, such as an editor: every key is
    /// its own. What a later hub says that this client does not know reads
    /// as this, which takes nothing away from the program.
    #[serde(other)]
    Program,
}

/// The rows of an agent's terminal where it takes input, with the menu,
/// picker or question it shows there; counted from 0 at the top, both ends
/// included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputArea {
    pub top: u16,
    pub bottom: u16,
    /// More than the text field is open: a menu, a picker or a question.
    #[serde(default)]
    pub open: bool,
    /// A picker, settings or a question stands in place of the text field;
    /// `open` is true then too. A menu beside the field is no dialog.
    #[serde(default)]
    pub dialog: bool,
}

/// A coding agent the hub can start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Harness {
    /// What [`Command::NewSession`] and [`Session::agent`] call it, e.g.
    /// `claude`.
    pub name: String,
    /// What people call it, e.g. `Claude Code`.
    pub title: String,
    /// Whether its program is on the hub's machine.
    pub installed: bool,
    /// Its version, e.g. `2.1.358`. Like all that follows absent while the
    /// hub has not asked it yet, when it did not answer, and for a harness
    /// the hub only knows how to start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default)]
    pub account: AgentAccount,
    /// The models a session can be started with, in the harness's order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<AgentModel>,
    /// What it uses when no model is chosen: an [`AgentModel::id`], also one
    /// that is not listed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_model: Option<String>,
    /// The effort it uses when none is chosen, when that is not simply the
    /// model's own ([`AgentModel::default_effort`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_effort: Option<String>,
    /// Why no model can be chosen, in a sentence to show, when there is a
    /// reason.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// The kind of that, for an app that says it in its own language.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<Why>,
    /// What [`Command::SetUpAgent`] can do for it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<SetUpStep>,
    /// Its earlier conversations can be gone on with: [`NewSession::resume`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub resumes: bool,
    /// It takes another model or effort while it runs: [`Command::SetModel`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub switches: bool,
}

/// Whether the user is signed in to a harness.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum AgentAccount {
    SignedOut,
    SignedIn {
        /// With what, in two or three words without a name or an address:
        /// `Claude Max`, `ChatGPT`, `API key`, `3 providers`. May be empty.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        with: String,
    },
    /// The hub cannot tell, or not yet.
    #[default]
    #[serde(other)]
    Unknown,
}

/// A model a harness offers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AgentModel {
    /// What [`NewSession::model`] takes, e.g. `opus` or `openai/gpt-6`.
    pub id: String,
    /// What people call it, e.g. `Opus 5.6`.
    pub title: String,
    /// What tells it from others, in a few words, e.g. its provider.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// The efforts it can work with, for [`NewSession::effort`], the
    /// smallest first where the harness has an order: its own words, such as
    /// `high`. Empty when it has none to choose.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub efforts: Vec<String>,
    /// The one of them it uses when none is chosen, when that is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_effort: Option<String>,
}

/// What a harness needs before it can be used: [`Command::SetUpAgent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SetUpStep {
    Install,
    SignIn,
}

/// A session to open: [`Command::NewSession`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewSession {
    /// An existing folder of the hub's machine, absolute or starting with
    /// `~`.
    pub cwd: String,
    /// A [`Harness::name`]; the user's shell without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness: Option<String>,
    /// An [`AgentModel::id`] the harness lists, for this session; without
    /// one the harness decides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// One of the model's [`AgentModel::efforts`], or of the default model's
    /// without `model`; without one the harness decides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// What the hub submits once it takes input: to a harness as the first
    /// message, unless it asks something first
    /// ([`ServerMessage::SessionOpened`]'s `unsent`); to a shell as a
    /// command line. It can name sessions as a [`Command::Prompt`] does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The size of its terminal until a device attaches with another.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewport: Option<Viewport>,
    /// A harness that has a Vim mode for its text field starts in it, this
    /// once: its own settings stay as the user left them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub vim: bool,
    /// A [`Conversation::id`] of this harness, or a [`Session::conversation`]:
    /// it goes on with that one. `cwd` is then the one the conversation has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resume: Option<String>,
    /// It works in a working tree of its own of the repository `cwd` is in,
    /// which the hub makes, so that it does not meet others at work there: in
    /// the same folder of it, where there is one. What is not committed in
    /// `cwd` does not come along. Refused outside a repository and, unless it is
    /// made [`again`](NewWorktree::again), together with `resume`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<NewWorktree>,
    /// The [`Session::id`] of one that has ended and goes on as this one: it
    /// has that number again, so that all that names it stays right. Should
    /// it not be free, it gets a new one, as from hubs before 22.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<String>,
}

/// A working tree to make for a session: [`NewSession::worktree`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewWorktree {
    /// The branch it has: one that is there and checked out nowhere, also one
    /// that only a remote has, else a new one from the commit `cwd` has checked
    /// out. Without a name the hub gives one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// The one that `cwd` was in, which the hub removed with its session, is made
    /// once more in the same place: on the branch it had or, where that is gone
    /// too, on a new one of that name from the commit it was at. `branch` does
    /// not count then, nor does any of this when the folder is there. What git
    /// ignored in it does not come back. Hubs before 22 do not know this, and
    /// make another one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub again: bool,
}

/// What a harness kept of a conversation on the hub's machine, whoever
/// started it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conversation {
    /// A [`Harness::name`].
    pub agent: String,
    /// The harness's own for it: what [`NewSession::resume`] takes.
    pub id: String,
    /// What it is about, in one line: the title the harness gave it, else
    /// how the user began.
    pub title: String,
    /// The folder the harness worked in. Absolute; it need not exist any more.
    pub cwd: String,
    /// When something was last said in it, in seconds since the Unix epoch.
    pub used_at: u64,
    /// The [`Session::id`] that has it open now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
}

/// A conversation [`Command::FindConversations`] found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundConversation {
    pub conversation: Conversation,
    /// The line in which it was said last, cut when very long.
    pub text: String,
    /// Who said that: [`Role::User`] or [`Role::Agent`].
    pub role: Role,
    /// How many messages have it.
    pub messages: u32,
}

/// A folder the hub proposes for a new session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownFolder {
    /// Absolute.
    pub path: String,
    /// When a session was last started in it, in seconds since the Unix
    /// epoch; absent for one the hub knows from elsewhere, such as zoxide's
    /// or ghq's list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used_at: Option<u64>,
    /// It is in a git repository: [`NewSession::worktree`] works there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub repo: bool,
}

/// A command an agent offers under `/`, the user's own and those of skills
/// included, as its menu shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentCommand {
    /// As typed, with its `/`.
    pub name: String,
    /// What the menu says of it; may be cut, or empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
}

/// What a program serves on the hub's machine, over HTTP:
/// [`Command::Pages`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page {
    pub port: u16,
    /// It speaks TLS: its address begins with `https`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub https: bool,
    /// The page's title, if it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The program that serves it, e.g. `vite`.
    #[serde(default)]
    pub program: String,
    /// The [`Session::id`] of the one it was started from, or in whose folder
    /// it works: of several there the one that was asked for, or used last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// It took the connection and said nothing within a second: it may be
    /// building its page, or be no server for pages at all.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub silent: bool,
}

impl Page {
    /// Its address at the machine.
    pub fn address(&self) -> String {
        let scheme = if self.https { "https" } else { "http" };
        format!("{scheme}://localhost:{}/", self.port)
    }
}

/// A line [`Command::FindText`] found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextMatch {
    /// Relative to the session's working folder.
    pub path: String,
    /// From 1.
    pub line: u32,
    /// The line, cut when very long.
    pub text: String,
}

/// One entry of [`ServerMessage::Folders`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderEntry {
    pub name: String,
    /// It is the top of a git repository.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub repo: bool,
}

/// Who a [`ChatMessage`] is from, or what it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    /// Position in the conversation, growing with every message.
    pub seq: u64,
    /// Seconds since the Unix epoch.
    pub at: i64,
    pub role: Role,
    pub text: String,
    /// False while the agent is still writing or the action still runs.
    pub done: bool,
    /// The action did not succeed. Only actions fail.
    #[serde(default)]
    pub failed: bool,
    /// What the action is, in parts; `text` says the same in one line. Only
    /// actions have one, and every one does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<Step>,
    /// The files the user sent with it, in their order. `text` does not name
    /// them. Only the user's messages have any.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<MessageFile>,
}

/// A file that goes with a [`ChatMessage`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MessageFile {
    /// What to call it, e.g. `sketch.png`.
    pub name: String,
    /// For [`Command::Download`]: absolute, on the hub's machine.
    pub path: String,
    /// It is a picture a device can show.
    #[serde(default)]
    pub picture: bool,
    /// In bytes; absent when the file is not there any more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
}

/// Something an agent did, as a list of steps shows it.
/// [`Command::StepDetail`] reads the rest.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub kind: StepKind,
    /// What it was for, in the agent's words where its harness asks for some,
    /// `Run the tests`; else what did it, in the harness's own word: `Bash`,
    /// `Read`, `apply_patch`.
    pub title: String,
    /// What it was done to, on one line and cut when long: a command, a
    /// query, a path, which is relative to the working folder when it lies
    /// in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// Lines an edit added and removed, when the transcript tells.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed: Option<u32>,
    /// How long it took in milliseconds, once it ended and when the
    /// transcript tells. Where the harness notes only when a step began and
    /// when its result was there, the time the user took to allow it counts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub took_ms: Option<u64>,
    /// The subagents it started ([`Subagent::id`]), once the harness tells.
    /// Only a step that is an [`StepKind::Agent`] has any.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subagents: Vec<String>,
}

/// What kind of thing a [`Step`] is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
    /// Ran a command.
    Run,
    /// Read a file or a folder.
    Read,
    /// Wrote, changed or deleted files.
    Edit,
    /// Searched files or their text.
    Search,
    /// Fetched a page or searched the web.
    Web,
    /// Gave work to another agent.
    Agent,
    /// Wrote down or changed its plan.
    Plan,
    /// Asked the user something.
    Ask,
    /// The harness shortened its context.
    Compact,
    /// Any other tool, and a kind added after this client.
    #[default]
    #[serde(other)]
    Tool,
}

/// One usage window of an engine's account, e.g. Claude's five hours, as
/// the engine last recorded it on the hub's machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageWindow {
    /// How long the window runs: 300 for five hours, 10080 for a week.
    pub minutes: u32,
    /// The models it alone counts, e.g. `Opus`; absent when it counts all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub models: Option<String>,
    /// How much of it is used, in percent from 0 to 100.
    pub used_percent: u8,
    /// Unix seconds when it starts over, when known. A window that started
    /// over since the engine recorded it reads as unused, without this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<u64>,
}

/// What an engine last recorded of its account's usage windows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineUsage {
    /// The harness, as in [`Session::agent`], e.g. `claude` or `codex`.
    pub engine: String,
    /// Unix seconds when the engine recorded these numbers.
    pub as_of: u64,
    /// Shortest window first.
    pub windows: Vec<UsageWindow>,
}

/// What a program on the hub's machine last wrote down of the limits of one
/// account. A quota belongs to a provider and an account: other programs and
/// other machines may have read the same one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageReading {
    /// The harness that wrote it down, as in [`Session::agent`].
    pub harness: String,
    /// Whose limits they are, e.g. `anthropic`, `openai`.
    pub provider: String,
    /// Absent when nothing says whose the numbers are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<UsageAccount>,
    /// Unix seconds when the provider gave these numbers.
    pub as_of: u64,
    /// Those that count all models first, the shortest first.
    pub windows: Vec<UsageWindow>,
    /// Money the provider itself reports beside them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extra: Vec<UsageExtra>,
}

/// Whose a [`UsageReading`] is, as far as it is known.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageAccount {
    /// Hashes of what the provider calls the user and the organization, or
    /// workspace, and of the e-mail address: the same on every machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub org: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    /// The e-mail address, the organization's name and the plan, e.g. `Max 5x`,
    /// to show: only for a device with control access.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub organization: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
}

/// Money a provider reports beside an account's limits. Amounts are in
/// millionths of `unit`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageExtra {
    pub kind: ExtraKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used: Option<u64>,
    /// Absent when there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left: Option<u64>,
    /// A currency as in ISO 4217, e.g. `USD`, or `credits`.
    pub unit: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtraKind {
    /// Paid on top of the plan.
    Extra,
    /// Bought beforehand.
    Credits,
    /// A kind added after this client.
    #[default]
    #[serde(other)]
    Unknown,
}

/// What a harness on the hub's machine used of a provider by key, without a
/// limit, as it wrote it down itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageSpent {
    pub harness: String,
    /// As in [`UsageReading::provider`].
    pub provider: String,
    /// Since the day and the month began where the device is.
    pub today: UsageSum,
    pub month: UsageSum,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageSum {
    /// In millionths of a US dollar, from the harness's list prices: the bill
    /// may differ. Absent when nothing has a price.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<u64>,
    pub tokens: u64,
    /// Those of them without a price.
    #[serde(default)]
    pub unpriced: u64,
}

/// Sent by a client. The hub answers every request with exactly one
/// [`ServerMessage::Done`], [`ServerMessage::Text`] or
/// [`ServerMessage::Failed`] carrying the same `id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub id: u64,
    /// The agent that what the command types is meant for, as the device knew it
    /// when the user wrote that: for [`Command::Prompt`], [`Command::Keys`],
    /// [`Command::Answer`], [`Command::Stop`] and [`Command::SetModel`]. The hub
    /// types it to that agent or to nobody ([`Why::NoSession`]): a shell would
    /// run the words, and another agent would act on them.
    ///
    /// Without it, as from devices before 22, a prompt goes to the agent there
    /// is, or to a shell that no agent has left.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meant_for: Option<MeantFor>,
    #[serde(flatten)]
    pub command: Command,
}

/// An agent in a session: [`Request::meant_for`]. It is the one with the same
/// conversation, or in the same run where that is not known.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeantFor {
    /// Its [`Session::agent`].
    pub agent: String,
    /// Its [`Session::run`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    /// Its [`Session::conversation`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation: Option<String>,
}

impl MeantFor {
    /// The agent `session` has now, if it has one.
    pub fn in_session(session: &Session) -> Option<Self> {
        Some(Self {
            agent: session.agent.clone()?,
            run: session.run.clone(),
            conversation: session.conversation.clone(),
        })
    }
}

/// A part of a file: [`Command::Download`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    /// In bytes from its beginning.
    pub from: u64,
    /// At most so many, and at most [`MAX_TRANSFER_BYTES`]; fewer where the file
    /// ends.
    pub most: u64,
}

/// `session` is a [`Session::id`]. Commands that change something or type
/// into a terminal need a device with control access; a read-only device can
/// look at everything a session shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    /// What a session can be started with on this machine. Answered with
    /// [`ServerMessage::StartOptions`], at once with what is known: when
    /// that says there is `more` on its way, ask again after a second.
    StartOptions,
    /// Opens a session in which the harness's own command installs it or
    /// signs the user in ([`Harness::steps`]). It ends with that command;
    /// what [`Command::StartOptions`] says is read anew then. Answered with
    /// [`ServerMessage::SessionOpened`].
    SetUpAgent {
        /// A [`Harness::name`].
        harness: String,
        step: SetUpStep,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        viewport: Option<Viewport>,
    },
    /// Lists the folders in `path`, for choosing where a session works: an
    /// absolute folder of the hub's machine, `~` for the home folder.
    /// Hidden ones are left out. Answered with [`ServerMessage::Folders`].
    /// Needs control access: it looks beyond the folders sessions work in.
    Folders { path: String },
    /// Finds folders below the home folder for a new session, beside those of
    /// [`ServerMessage::StartOptions`]: the last word of `query` is for the
    /// folder's name, those before it for anywhere in its path, in any case. A
    /// new search ends the one before on this connection. Answered with
    /// [`ServerMessage::FoundFolders`] within a moment, with what was found by
    /// then: when that says there may be `more`, ask again after another. Hidden
    /// folders, other volumes and what programs build are left out. Needs control
    /// access. From [`PROTOCOL_VERSION`] 23 on.
    FindFolders { query: String, limit: u32 },
    /// Opens a terminal, running a harness or the user's shell. Answered
    /// with [`ServerMessage::SessionOpened`] once the harness takes input or
    /// asks something. Refused with a model or an effort the harness does
    /// not list, and for a harness whose start would sign the user in.
    NewSession(NewSession),
    /// The conversations the harnesses on this machine kept that can be gone
    /// on with, the one used last first, at most `limit` of them and
    /// [`MAX_CONVERSATIONS`]. Answered with [`ServerMessage::Conversations`].
    /// Needs control access: it looks beyond the sessions there are.
    Conversations { limit: u32 },
    /// Finds conversations, as [`Command::Conversations`] lists them, in which
    /// the user or the agent said `query`, in any case unless it has a capital
    /// letter; the one used last first. A new search ends the one before on
    /// this connection. Answered with [`ServerMessage::FoundConversations`]
    /// after two seconds at most, with what was found by then. Needs control
    /// access.
    FindConversations { query: String, limit: u32 },
    /// Ends the session: its terminal and every program in it. Its
    /// conversation stays with the harness ([`Session::conversation`]).
    CloseSession {
        session: String,
        /// And the working tree the hub made for it. Refused, and the session
        /// goes on, while something there is not committed or another session
        /// works there; what git ignores does not count. The branch stays,
        /// unless the hub made it and it has no commit of its own.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        remove_worktree: bool,
    },
    /// Gives the session a name of the user's choosing, or takes it back
    /// ([`Session::name`]).
    RenameSession {
        session: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    /// Pins the session ([`Session::pinned`]), or lets it go again.
    PinSession { session: String, on: bool },
    /// The session was on screen on this device, with the app in front. One
    /// that is [`SessionStatus::Done`] becomes idle for every device, which
    /// clear their notifications about it. Read-only devices may report.
    Seen { session: String },
    /// Submits a prompt to the agent, in place of what stands in its text
    /// field, or a command line to a shell. One that begins with `/` or `!`
    /// reaches the agent as the command it is. Refused while the agent asks
    /// something ([`SessionStatus::Blocked`]) or has a dialog open
    /// ([`InputArea::dialog`]).
    ///
    /// To an agent `@session:3`, a word of its own and not in code, is another
    /// session of this machine: in its place the agent gets the path of a file
    /// with what that one changed since the last commit and the end of its
    /// conversation, kept as long as one that [`Command::Upload`] brought. The
    /// conversation shows what was sent. A number of no other session stays as
    /// it is.
    Prompt {
        session: String,
        text: String,
        /// A number the device makes up at random for this prompt, so that it
        /// can send it again when the connection broke before the answer. The
        /// hub submits one key of a device once, also when that connection is
        /// gone, and answers the second as the first. It knows the key for
        /// [`PROMPT_KEY_LASTS`] at least; one before protocol 21 ignores it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key: Option<u64>,
    },
    /// Has the session's agent go on with another model, an
    /// [`AgentModel::id`] of its harness, or another effort of the model it
    /// then has; what is absent stays. Only for a harness that
    /// [`Harness::switches`]. Refused while the agent asks something, and,
    /// by a harness that takes no command meanwhile, while it works. Answered
    /// with [`ServerMessage::Done`] once the agent was told; what it then
    /// uses is in [`Session::model`] and [`Session::effort`].
    SetModel {
        session: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effort: Option<String>,
    },
    /// Writes the session's conversation into a file on the hub's machine,
    /// for another agent to read: as Markdown, what was said in full and what
    /// was done a line each, at most [`MAX_WRITTEN_BYTES`] of its end.
    /// Answered with [`ServerMessage::Uploaded`]; the file is kept as long as
    /// one that [`Command::Upload`] brought. Only for a session whose
    /// [`Session::chat`] is true.
    WriteConversation { session: String },
    /// Stops what the agent does now, the way its harness wants it, whatever
    /// its Vim mode. Nothing happens when it does nothing.
    Stop { session: String },
    /// The commands the agent offers under `/`. The hub reads them from the
    /// agent's own menu while it is at rest, which shows in its terminal for
    /// a moment, and remembers them for its harness and folder. Answered
    /// with [`ServerMessage::AgentCommands`], empty when there are none to
    /// read now. Read-only devices may ask, and hear what is remembered.
    AgentCommands { session: String },
    /// Presses keys in the terminal, e.g. `enter`, `esc`, `shift+tab`,
    /// `ctrl+c`, `1`.
    Keys { session: String, keys: Vec<String> },
    /// What the session waits for, read from its terminal now. Answered
    /// with [`ServerMessage::Question`]. Read-only devices may ask.
    Question { session: String },
    /// Presses `keys` in the session's terminal if it still shows the
    /// question `seen` ([`Question::seen`]), read again first: answered
    /// with [`ServerMessage::Done`] once pressed. When the question changed,
    /// was answered elsewhere or cannot be read, nothing is pressed and the
    /// answer is [`ServerMessage::Question`] with what it shows now.
    ///
    /// `text` goes with a choice that takes words of one's own
    /// ([`Choice::writes`]): it is typed after the keys, once the agent
    /// takes it, and sent.
    Answer {
        session: String,
        seen: String,
        keys: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
    /// Reads the last `lines` lines of the terminal as plain text. Answered
    /// with [`ServerMessage::Text`].
    Read { session: String, lines: u32 },
    /// Shows the terminal on this connection, live, as `channel`, a number
    /// of the device's choosing that names it in what follows and in the
    /// binary messages ([`stream`]). Answered with [`ServerMessage::Done`],
    /// then the terminal's state and content. It is watched and typed into
    /// until [`Command::Detach`], [`ServerMessage::Detached`] or the
    /// connection ends.
    ///
    /// A terminal has one size, for every device that shows it: the one of
    /// the device that last attached with a `viewport`, resized or typed.
    /// Every other hears [`ServerMessage::Terminal`]. Without a `viewport`
    /// the device shows it at the size it has and never changes that; a
    /// read-only device can only do so.
    Attach {
        session: String,
        channel: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        viewport: Option<Viewport>,
    },
    /// The device shows `channel` at another size now, or claims the size
    /// back from another device.
    Resize { channel: u32, viewport: Viewport },
    /// Stops showing the terminal; the session goes on. Or gives up a file
    /// that is on its way on `channel`: a [`Command::Download`] stops, and of
    /// a [`Command::Upload`], which is not answered then, nothing is kept. An
    /// older hub waits for the rest of a file until the connection ends. Or ends
    /// what [`Command::Connect`] opened.
    Detach { channel: u32 },
    /// Connects `channel`, a number of the device's choosing not in use, to a
    /// port of the machine's own loopback, for a page that a program serves
    /// there: at `127.0.0.1`, or at `::1` when nothing answers at the first.
    /// Answered with [`ServerMessage::Done`] once it is open. The bytes go both
    /// ways as [`stream`] data; the device's may follow at once, without waiting
    /// for the answer. [`ServerMessage::Detached`] says that it broke off.
    /// Refused for the ports of the hub itself. Needs control access: what
    /// listens there trusts whoever is on the machine. From
    /// [`PROTOCOL_VERSION`] 24 on.
    Connect { port: u16, channel: u32 },
    /// What programs of the user serve over HTTP on this machine's loopback:
    /// those started from a session, or that work in a folder below the home
    /// folder, or with `session` those of that one alone, which are all that work
    /// in its folder and were started from no other. The hub asks each for its
    /// page, which takes a second at most. Answered with
    /// [`ServerMessage::Pages`]. Needs control access. From
    /// [`PROTOCOL_VERSION`] 24 on.
    Pages {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session: Option<String>,
        /// What the hub heard of a program before will do: only one that is new
        /// is asked. For a device that has a page on show and wants to know which
        /// ports there are.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        known: bool,
    },
    /// Reads the last `limit` messages of a session's conversation, as its
    /// harness wrote them into its transcript, and follows it on this
    /// connection: changes arrive as [`ServerMessage::SessionChat`] and
    /// [`ServerMessage::SessionCleared`] until [`Command::LeaveSessionChat`]
    /// or the connection ends. Answered with
    /// [`ServerMessage::SessionHistory`], which replaces whatever the client
    /// held for the session: message numbers start over with each reading.
    /// Only for a session whose [`Session::chat`] is true, or one of its
    /// subagents ([`Subagent::id`]); read-only devices may ask.
    SessionChat { session: String, limit: u32 },
    /// Stops following a session's conversation on this connection.
    LeaveSessionChat { session: String },
    /// Reads what a step of a conversation was given and what came of it.
    /// `seq` is the [`ChatMessage::seq`] of a message with a
    /// [`ChatMessage::step`], as the device has it from following the
    /// session's conversation ([`Command::SessionChat`]). Answered with
    /// [`ServerMessage::StepDetail`]; refused when the step is not in the
    /// conversation any more. Read-only devices may ask.
    StepDetail { session: String, seq: u64 },
    /// The subagents of the session's conversation, the latest first, at most
    /// [`MAX_SUBAGENTS`]. Answered with [`ServerMessage::Subagents`]. Ask again
    /// when [`Session::subagents`] changes, and every two seconds while they
    /// are on show and one is at work. Read-only devices may ask.
    Subagents { session: String },
    /// Lists one folder of the session's working folder: `path` is relative
    /// to it, empty for the working folder itself, and may not leave it
    /// (`..`, an absolute path, a link pointing out). In a git repository
    /// what git ignores is left out, and `.git` always. Answered with
    /// [`ServerMessage::Files`]. Read-only devices may ask.
    Files {
        session: String,
        #[serde(default)]
        path: String,
    },
    /// Reads a text file in the session's working folder, `path` as in
    /// [`Command::Files`]. Answered with [`ServerMessage::FileText`].
    ReadFile { session: String, path: String },
    /// Finds files in the session's working folder whose path matches
    /// `query` loosely, its letters in order, the best first; every file
    /// when it is empty. In a git repository what git ignores is left out.
    /// Answered with [`ServerMessage::FoundFiles`]. Read-only devices may
    /// ask.
    FindFiles {
        session: String,
        query: String,
        limit: u32,
    },
    /// Finds lines in the text files of the session's working folder that
    /// contain `query`, in any case unless it has a capital letter. Answered
    /// with [`ServerMessage::FoundText`]. Read-only devices may ask.
    FindText {
        session: String,
        query: String,
        limit: u32,
    },
    /// Reads a file as it is, e.g. a picture a message names. `path` is
    /// relative to the session's working folder and may not leave it; an
    /// absolute one needs control access. Answered with
    /// [`ServerMessage::Download`], then its bytes as [`stream`] data on
    /// `channel`, a number of the device's choosing not in use. Read-only
    /// devices may ask.
    Download {
        session: String,
        path: String,
        channel: u32,
        /// This part of it alone, of a file of any size. A hub before protocol
        /// 24 sends all of it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        part: Option<Part>,
        /// A page asks for it that was opened from this folder, relative to the
        /// session's and empty for that itself. Whoever wrote the page is not the
        /// user: nothing on the way to the file may be hidden, in the path asked
        /// for as in the one it leads to, but `.well-known`. Where the session
        /// works in the home folder or above it, only what is in the page's own
        /// folder is read, and of the home folder itself only what lies directly
        /// in it. All else is answered as if it were not there. From
        /// [`PROTOCOL_VERSION`] 24 on.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        page: Option<String>,
    },
    /// Puts a file of the device on the hub's machine for an agent to read,
    /// e.g. a photo: its `size` bytes, at most [`MAX_TRANSFER_BYTES`],
    /// follow as [`stream`] data on `channel`. Answered with
    /// [`ServerMessage::Uploaded`] once they are there. The hub deletes
    /// uploads after a week.
    Upload {
        /// What the device calls it; the hub keeps its extension.
        name: String,
        size: u64,
        channel: u32,
    },
    /// The changes in the session's working folder as unified diffs:
    /// without `turn`, the working tree against `HEAD`, untracked files
    /// included; with it, what changed during that [`DiffTurn`]. Only in a
    /// git repository. Answered with [`ServerMessage::Diff`].
    Diff {
        session: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        turn: Option<u32>,
    },
    /// Reads how much of each account's limits is used, and what is paid by
    /// use, from what the harnesses recorded on the hub's machine. Answered with
    /// [`ServerMessage::Usage`]; nothing is asked of a harness or a provider to
    /// learn it, so the numbers are as old as the harnesses' last turn.
    Usage {
        /// The device's time zone, e.g. `Asia/Tokyo`, by which *today* and this
        /// month began; the hub's own without it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        zone: Option<String>,
    },
    /// Shows a notice on every connected device, this one included, about
    /// `session` when it names one. Answered with [`ServerMessage::Done`]
    /// naming the notice, which tells it from another device's notice with
    /// the same words.
    Notify {
        title: String,
        body: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session: Option<String>,
    },
    /// The notice with this [`ServerMessage::Notice`] `id` was seen on this
    /// device: its notification was opened, or the notice was shown in the
    /// app while it was in front. The hub tells every device with
    /// [`ServerMessage::NoticesSeen`]. Read-only devices may report.
    SeenNotice { notice: u64 },
    /// Opens an invitation: a code that pairs one device, within ten minutes,
    /// which may do more than watch when `control` says so. Answered with
    /// [`ServerMessage::Invited`]; [`ServerMessage::DeviceAdded`] says when it
    /// was used. The hub is reachable from other machines while one is open.
    /// Needs control access, as everything about devices does.
    Invite { control: bool },
    /// Closes an invitation by its [`ServerMessage::Invited`] `ticket`, e.g.
    /// when the code is not on show any more. One that is gone already is
    /// closed too.
    CloseInvite { ticket: u64 },
    /// What the hub knows of itself and of how it reads its sessions, to find
    /// out what is wrong. Answered with [`ServerMessage::Diagnostics`]. Needs
    /// control access: it names devices and addresses.
    Diagnostics,
    /// When the hub keeps its computer awake, from now on if `when` says so, and
    /// what it does now. Answered with [`ServerMessage::Awake`]. From
    /// [`PROTOCOL_VERSION`] 23 on.
    Awake {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        when: Option<AwakeWhen>,
    },
    /// The devices paired with this machine. Answered with
    /// [`ServerMessage::Devices`].
    Devices,
    /// Gives a device another name. Answered with
    /// [`ServerMessage::Devices`].
    RenameDevice { from: String, to: String },
    /// Ends a device's pairing and its connections, which may be this one.
    /// Answered with [`ServerMessage::Devices`].
    RevokeDevice { name: String },
    /// Which hub runs on this device's own computer, by its certificate's
    /// fingerprint in hex, or that none does: [`DeviceInfo::machine`]. From
    /// [`PROTOCOL_VERSION`] 18 on; read-only devices may say it.
    OwnHub {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hub: Option<String>,
    },
    /// Hands the device that used the invitation `ticket`
    /// ([`ServerMessage::Invited`]) more machines, which it hears of with
    /// [`ServerMessage::Introduced`], now or when it connects within ten
    /// minutes. So a phone that was paired with one machine gets all the
    /// user's others. The hub cannot read `sealed`, nor make one the device
    /// would take: it is a list of [`Introduced`] sealed with
    /// [`login::Invitation::share`].
    Introduce { ticket: u64, sealed: String },
    /// Has the hub trust the user's devices as `device` knows them, which is
    /// this one. Only from a login without a key, which is the hub's own
    /// machine's, or from a device that `mphd pair` let in as long as the hub
    /// trusts nobody. Answered with [`ServerMessage::Book`].
    Trust {
        device: circle::Id,
        entries: Vec<circle::Entry>,
        /// The user says so. It lifts what the machine said against this device,
        /// which nothing does that an app sends by itself.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        start_over: bool,
    },
    /// Keeps what this device and the hub know of the user's devices and
    /// machines in step. Answered with [`ServerMessage::Done`] when the digest
    /// is the hub's, which then has nothing to say. Else the hub takes
    /// `entries` in and answers with [`ServerMessage::Book`]; from then on
    /// this connection hears of every change of it.
    Book {
        /// What this device is among them, if it is one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        device: Option<circle::Id>,
        digest: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        entries: Option<Vec<circle::Entry>>,
    },
    /// Has the hub trust none of the user's devices any more. Only from a login
    /// without a key.
    Distrust,
    /// Lets other machines on the local network see this one and ask to be
    /// let in ([`ask`]), for as long as this connection lasts and until it
    /// says otherwise: the hub is visible while any connection wants it so.
    /// For the app on the hub's own machine, while it is open and the user
    /// did not turn it off. Answered with [`ServerMessage::Visible`].
    Visible { on: bool },
    /// Answers the machine that asks as `ask` ([`ServerMessage::Asks`]).
    /// Refused when it does not ask any more.
    AnswerAsk {
        ask: u64,
        answer: AskAnswer,
        /// With [`AskAnswer::Allow`], where the machine that asks is the user's
        /// own ([`ServerMessage::Asks::joins`]): a code of this app for the hub,
        /// for that machine's app to join with. Only from the app on the hub's
        /// own machine.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        link: Option<String>,
    },
}

/// Sent by the hub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
    /// The first message on every connection.
    Welcome {
        /// Whether this device may do more than watch and read.
        control: bool,
        /// The hub's [`PROTOCOL_VERSION`]; 0 from hubs older than the field.
        #[serde(default)]
        protocol: u32,
        /// The version of Miniphant the hub comes from, e.g. `0.1.11`: a phone
        /// brings its app to the one its machines have.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        version: Option<String>,
    },
    /// Every session on the hub's machine, by number. Sent on connect and
    /// again whenever it changes. When a command changes it, the device that
    /// sent the command hears the new list before the command's answer.
    Sessions {
        machine: String,
        sessions: Vec<Session>,
    },
    /// Something an agent or a device wants the user to see now. Not
    /// replayed to devices that connect later, but for one with `returned`.
    Notice {
        /// Names the notice in [`Command::SeenNotice`] and
        /// [`ServerMessage::NoticesSeen`]; unique on its hub, also across
        /// restarts.
        id: u64,
        /// The session it is about, when there is one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session: Option<String>,
        title: String,
        body: String,
        /// The hub itself says so: it opened the sessions again that ended with
        /// the process that held them. `title` and `body` say the same in English,
        /// and `session` is the first of those that were at work. Each device
        /// hears it once, also one that connects later, until it was seen. It is
        /// about all of these sessions: that one of them is on screen does not
        /// make it seen.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        returned: Option<Returned>,
    },
    /// These notices were seen on some device ([`Command::SeenNotice`], or
    /// their session was after they arrived): clear their notifications.
    /// Sent as it happens, and on connect for the notices seen most
    /// recently.
    NoticesSeen {
        notices: Vec<u64>,
    },
    /// Answers [`Command::StartOptions`].
    StartOptions {
        id: u64,
        /// The home folder of the hub's user, which `~` stands for.
        home: String,
        /// The harnesses the hub knows, the installed ones first.
        harnesses: Vec<Harness>,
        /// The folders sessions were last started in, the latest first, then
        /// those the hub knows from elsewhere, the likeliest first.
        folders: Vec<KnownFolder>,
        /// The harnesses are being asked now: what is said of them may be
        /// old or missing.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        more: bool,
    },
    /// Answers [`Command::Folders`], by name.
    Folders {
        id: u64,
        /// The folder listed, absolute.
        path: String,
        folders: Vec<FolderEntry>,
        /// It held more than [`MAX_FOLDER_ENTRIES`].
        #[serde(default)]
        truncated: bool,
    },
    /// Answers [`Command::FindFolders`], the best first.
    FoundFolders {
        id: u64,
        folders: Vec<KnownFolder>,
        /// The folders are still being looked through.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        more: bool,
        /// Those of the home folder it did not look into, absolute, as macOS would
        /// ask the user first. It does look once a device listed one of them
        /// ([`Command::Folders`]).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        closed: Vec<String>,
    },
    /// Answers [`Command::Conversations`], the one used last first.
    Conversations {
        id: u64,
        conversations: Vec<Conversation>,
    },
    /// Answers [`Command::FindConversations`], the one used last first.
    FoundConversations {
        id: u64,
        found: Vec<FoundConversation>,
        /// There are more, or there may be: the time was up.
        #[serde(default)]
        truncated: bool,
    },
    /// The state of the terminal shown as `channel`: sent first of all, and
    /// whenever it changes. After another device changed the size, the
    /// terminal is drawn anew behind it.
    Terminal {
        channel: u32,
        #[serde(flatten)]
        state: TerminalState,
    },
    /// The terminal shown as `channel` is not shown any more: its session
    /// ended, or `reason` says what went wrong. Or what [`Command::Connect`]
    /// opened broke off.
    Detached {
        channel: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    /// Answers [`Command::SessionChat`], oldest first. A message that is
    /// not `done` is a step still running, or waiting for the user while
    /// the session's status is `blocked`.
    SessionHistory {
        id: u64,
        session: String,
        messages: Vec<ChatMessage>,
    },
    /// A new message in a followed session's conversation, or a newer
    /// version of one already sent: a known `seq` replaces the old one. The
    /// answer the agent is writing is the last one, not `done`; what comes
    /// next may take its `seq`, whoever that is from.
    SessionChat {
        session: String,
        message: ChatMessage,
    },
    /// Forget the followed session's messages. Sent when the user started a
    /// new conversation in the terminal, rewound the conversation (Codex
    /// goes on in a new rollout file), its transcript was replaced, or an
    /// answer was begun and never written down.
    /// The messages still in the conversation then arrive again as
    /// [`ServerMessage::SessionChat`] with the `seq` they had, followed by
    /// new ones.
    SessionCleared {
        session: String,
    },
    /// Answers [`Command::StepDetail`].
    StepDetail {
        id: u64,
        session: String,
        seq: u64,
        /// The command, or the arguments as a person reads them; for an edit
        /// a unified patch, its paths relative to the working folder, whose
        /// line numbers count from the piece replaced when the transcript
        /// does not say where that stood. Longer than [`MAX_STEP_BYTES`] it
        /// ends with a line `…`.
        input: String,
        /// What it said, as plain text without escape sequences; a picture
        /// as its type and size. Absent while it runs, and when the harness
        /// did not keep it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        output: Option<String>,
        /// `output` is only the end of it: it was longer than
        /// [`MAX_STEP_BYTES`].
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        cut: bool,
    },
    /// Answers [`Command::Subagents`].
    Subagents {
        id: u64,
        session: String,
        subagents: Vec<Subagent>,
    },
    /// Answers [`Command::Usage`].
    Usage {
        id: u64,
        /// What Claude Code and Codex recorded, for devices that do not know
        /// `readings`.
        engines: Vec<EngineUsage>,
        /// All that was recorded, and whose it is; a hub before protocol 22
        /// has only `engines`.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        readings: Vec<UsageReading>,
        /// What is paid by use this month. Missing while the hub still reads
        /// the conversations for the first time.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        spent: Vec<UsageSpent>,
    },
    /// Answers [`Command::Files`]: folders first, then files, each by name.
    /// `truncated` when the folder held more than [`MAX_FOLDER_ENTRIES`].
    Files {
        id: u64,
        path: String,
        entries: Vec<FileEntry>,
        #[serde(default)]
        truncated: bool,
    },
    /// Answers [`Command::FindFiles`]: paths relative to the working folder.
    FoundFiles {
        id: u64,
        files: Vec<String>,
        /// There are more.
        #[serde(default)]
        truncated: bool,
    },
    /// Answers [`Command::FindText`].
    FoundText {
        id: u64,
        matches: Vec<TextMatch>,
        /// There are more.
        #[serde(default)]
        truncated: bool,
    },
    /// Answers [`Command::Download`]; `size` bytes follow, which are the file's
    /// or those of the part that was asked for.
    Download {
        id: u64,
        size: u64,
        /// How long the whole file is, when a part was asked for.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        whole: Option<u64>,
    },
    /// Answers [`Command::Pages`], by port.
    Pages {
        id: u64,
        pages: Vec<Page>,
    },
    /// Answers [`Command::Upload`] and [`Command::WriteConversation`].
    Uploaded {
        id: u64,
        /// Where the file is, absolute.
        path: String,
    },
    /// Answers [`Command::ReadFile`].
    FileText {
        id: u64,
        path: String,
        /// In bytes.
        size: u64,
        body: FileBody,
    },
    /// Answers [`Command::Diff`]: the changed files, and the turns the hub
    /// can show the changes of, oldest first.
    Diff {
        id: u64,
        files: Vec<FileDiff>,
        turns: Vec<DiffTurn>,
    },
    /// Answers [`Command::NewSession`]: the new session's [`Session::id`].
    /// When the first message was not sent, why, in a sentence to show
    /// beside it, e.g. that the harness asks something first; the session
    /// is open all the same.
    SessionOpened {
        id: u64,
        session: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unsent: Option<String>,
        /// The kind of that.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unsent_why: Option<Why>,
    },
    /// Answers [`Command::Question`] and an [`Command::Answer`] that did
    /// not press its keys: what the session asks now. `None` when it waits
    /// for nothing, or its screen cannot be read.
    Question {
        id: u64,
        session: String,
        question: Option<Question>,
    },
    /// Answers [`Command::AgentCommands`], in the order of the agent's menu.
    AgentCommands {
        id: u64,
        session: String,
        commands: Vec<AgentCommand>,
    },
    /// Answers [`Command::Invite`].
    Invited {
        id: u64,
        /// Names the invitation in [`Command::CloseInvite`] and
        /// [`ServerMessage::DeviceAdded`].
        ticket: u64,
        /// A [`login::Invitation`] as text. Whoever has it can pair one
        /// device.
        link: String,
        /// When it is out of date, in seconds since the Unix epoch.
        until: u64,
    },
    /// A device was paired, or paired anew. Sent to every connected device
    /// with control.
    DeviceAdded {
        /// Its [`DeviceInfo::name`].
        name: String,
        kind: DeviceKind,
        /// The invitation it used, if it used one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ticket: Option<u64>,
        /// What it says to the app whose code that was. The hub passes it on
        /// and cannot make one up.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        joining: Option<circle::Joining>,
    },
    /// Answers [`Command::Book`] and [`Command::Trust`], and tells a connection
    /// that sent one of them when it is another book.
    Book {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<u64>,
        /// All the hub knows; nothing for a device that is none of the user's.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        entries: Vec<circle::Entry>,
        /// The hub trusts this device as one of the user's.
        member: bool,
        /// This device may have the hub trust its own.
        #[serde(default)]
        may_share: bool,
        /// Where the hub is found from other machines, when it is.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        address: Option<login::Address>,
        /// By what this device is out here, if it is.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        gone: Option<circle::Entry>,
        /// The app of this machine is out here until its user starts over.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        out: bool,
    },
    /// Answers [`Command::Devices`] and the commands that change them.
    Devices {
        id: u64,
        devices: Vec<DeviceInfo>,
    },
    /// Answers [`Command::Awake`].
    Awake {
        id: u64,
        awake: Awake,
    },
    /// Answers [`Command::Diagnostics`].
    Diagnostics {
        id: u64,
        report: Box<diagnostics::Diagnostics>,
    },
    /// Invitations to other machines of the user's, for this device alone and
    /// sealed with what its own invitation held ([`Command::Introduce`]): it
    /// enrolls with each. What does not open is none. They may arrive again
    /// on a later connection; the ones used then are no news.
    Introduced {
        sealed: String,
    },
    /// How to reach this hub from another machine from now on. Sent to
    /// devices that come from one, right after the welcome and whenever it
    /// changes, so that they keep up with it in their [`login::Login`].
    Reach(login::Address),
    /// Answers [`Command::Visible`].
    Visible {
        id: u64,
        /// The fingerprint the hub is announced with, in hex, for an app that
        /// looks for machines to leave its own out. Absent when this
        /// connection does not want it visible.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        peer: Option<String>,
    },
    /// The way to the machine that was allowed both ways
    /// ([`AskAnswer::AllowBoth`]), whose user confirmed it: for the app on the
    /// hub's own machine, the one that wants it [`Command::Visible`]. No other
    /// takes it: a hub must not be able to add machines to devices elsewhere.
    LetBack(Introduced),
    /// Another machine wants to be let in. Sent to every connected device
    /// with control, and on connect while it asks. Its user sees the same
    /// `number` there: only if it is the same is the machine the one it
    /// says it is. One asks at a time.
    Asks {
        /// For [`Command::AnswerAsk`] and [`ServerMessage::AskEnded`].
        ask: u64,
        /// What the machine calls itself, on one line.
        name: String,
        kind: DeviceKind,
        /// Six digits, to be shown in two groups of three.
        number: String,
        /// It has a hub that can let this machine in too:
        /// [`AskAnswer::AllowBoth`] is offered.
        #[serde(default)]
        both: bool,
        /// Its app can be one of the user's devices: the app on the hub's own
        /// machine may answer with a link ([`Command::AnswerAsk`]).
        #[serde(default)]
        joins: bool,
    },
    /// It asks no more: it was answered on some device, gave up, or nobody
    /// answered within [`ask::PATIENCE`].
    AskEnded {
        ask: u64,
    },
    /// The command succeeded.
    Done {
        id: u64,
        /// Answering [`Command::Notify`]: the id of the
        /// [`ServerMessage::Notice`] it showed. Absent for other commands.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        notice: Option<u64>,
    },
    Text {
        id: u64,
        text: String,
    },
    /// The command was refused or failed; why, in a sentence.
    Failed {
        id: u64,
        message: String,
        /// Its kind, for an app that says it in its own language.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<Why>,
    },
}

/// What an entry of a folder is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileKind {
    Folder,
    File,
    /// A link that points out of the working folder or nowhere: listed, but
    /// not read.
    Link,
    /// A kind added after this client.
    #[serde(other)]
    Other,
}

/// One entry of [`ServerMessage::Files`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub name: String,
    pub kind: FileKind,
    /// In bytes, for a file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
}

/// A file's content, or why it is not sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FileBody {
    Text {
        text: String,
    },
    /// Larger than [`MAX_FILE_BYTES`].
    TooLarge,
    /// Not text: it holds a NUL byte or is not UTF-8.
    Binary,
    /// A reason added after this client.
    #[serde(other)]
    Unknown,
}

/// One file's changes in [`ServerMessage::Diff`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileDiff {
    /// Relative to the session's working folder.
    pub path: String,
    /// Where a renamed file was before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    pub added: u32,
    pub removed: u32,
    /// Changes git does not show as lines; no hunks.
    #[serde(default)]
    pub binary: bool,
    /// There are more changes than `hunks` has: they are the first, or none. The
    /// counts are of all.
    #[serde(default)]
    pub too_large: bool,
    pub hunks: Vec<Hunk>,
}

/// A hunk of a unified diff.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hunk {
    /// The first line's number in the old file and the new one.
    pub old_start: u32,
    pub new_start: u32,
    /// What follows the second `@@`, e.g. the enclosing function; may be
    /// empty.
    #[serde(default)]
    pub context: String,
    /// Each line led by its mark: ` ` kept, `+` added, `-` removed.
    pub lines: Vec<String>,
}

/// A line of a [`Hunk`] with its numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiffLine<'a> {
    /// `' '`, `'+'` or `'-'`.
    pub mark: char,
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub text: &'a str,
}

impl Hunk {
    /// The hunk's header as `git diff` writes it:
    /// `@@ -212,6 +212,10 @@ impl Call {`.
    pub fn header(&self) -> String {
        let old = self.lines.iter().filter(|l| !l.starts_with('+')).count();
        let new = self.lines.iter().filter(|l| !l.starts_with('-')).count();
        let header = format!("@@ -{},{old} +{},{new} @@", self.old_start, self.new_start);
        if self.context.is_empty() {
            header
        } else {
            format!("{header} {}", self.context)
        }
    }

    /// The hunk's lines with their old and new line numbers.
    pub fn numbered(&self) -> impl Iterator<Item = DiffLine<'_>> {
        let (mut old, mut new) = (self.old_start, self.new_start);
        self.lines.iter().map(move |line| {
            let mark = line.chars().next().unwrap_or(' ');
            let text = line.get(1..).unwrap_or("");
            let (o, n) = match mark {
                '+' => (None, Some(new)),
                '-' => (Some(old), None),
                _ => (Some(old), Some(new)),
            };
            if o.is_some() {
                old += 1;
            }
            if n.is_some() {
                new += 1;
            }
            DiffLine {
                mark: if o.is_some() && n.is_some() {
                    ' '
                } else {
                    mark
                },
                old: o,
                new: n,
                text,
            }
        })
    }
}

/// What a blocked session asks, as its terminal shows it. Of several questions in one dialog, the one that
/// shows: the next one follows once it is answered, as another question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    #[serde(default)]
    pub kind: QuestionKind,
    /// What the agent writes above it, e.g. `Bash command` or `Database`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The question and what explains it, without title and code; empty
    /// when those say it all. The end of the screen when the hub cannot
    /// tell the question apart.
    pub text: String,
    /// The command it would run, or the change it would make.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// Not all of what it would do is here: the agent's screen does not show
    /// it, and its transcript does not tell for certain. A device says so.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cut: bool,
    /// The answers the screen offers, in order; empty when it shows none
    /// the hub makes out.
    pub choices: Vec<Choice>,
    /// Stands for this question as shown, for [`Command::Answer`].
    pub seen: String,
}

/// What a [`Question`] is for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestionKind {
    /// Whether the agent may do something.
    Approval,
    /// Anything else it wants to know.
    #[default]
    #[serde(other)]
    Question,
}

/// One answer a question offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    /// What the screen calls it, e.g. `Yes, and don't ask again`.
    pub label: String,
    /// What the screen says it means, e.g. `The one in production`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default)]
    pub kind: ChoiceKind,
    /// The keys that pick it, pressed in order, for [`Command::Answer`]:
    /// `1`, `y`, or in a list without such keys `down`, `down`, `enter` from
    /// where its mark stands.
    pub keys: Vec<String>,
    /// It takes words of one's own: the `text` of [`Command::Answer`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub writes: bool,
}

/// What picking a [`Choice`] does.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChoiceKind {
    /// Lets the agent do it this once.
    Allow,
    /// Lets it do such things from now on, in this session or for good.
    AllowMore,
    /// Refuses it.
    Deny,
    /// Answers a question that is no approval.
    #[default]
    #[serde(other)]
    Pick,
}

/// A turn of the session the hub saw, from the agent starting to work to
/// it stopping, whose changes [`Command::Diff`] shows. The hub keeps the
/// last few turns since it started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffTurn {
    /// Counts up from 1 for each session.
    pub number: u32,
    /// In seconds since the Unix epoch.
    pub started_at: u64,
    /// How many files it changed; absent while the turn goes on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<u32>,
}

impl ServerMessage {
    /// The request this message answers, if it is a reply.
    pub fn reply_id(&self) -> Option<u64> {
        match self {
            Self::Done { id, .. }
            | Self::Text { id, .. }
            | Self::StartOptions { id, .. }
            | Self::Folders { id, .. }
            | Self::FoundFolders { id, .. }
            | Self::Conversations { id, .. }
            | Self::FoundConversations { id, .. }
            | Self::SessionOpened { id, .. }
            | Self::Question { id, .. }
            | Self::SessionHistory { id, .. }
            | Self::StepDetail { id, .. }
            | Self::Subagents { id, .. }
            | Self::Usage { id, .. }
            | Self::Files { id, .. }
            | Self::FoundFiles { id, .. }
            | Self::FoundText { id, .. }
            | Self::Download { id, .. }
            | Self::Pages { id, .. }
            | Self::Uploaded { id, .. }
            | Self::FileText { id, .. }
            | Self::Diff { id, .. }
            | Self::AgentCommands { id, .. }
            | Self::Visible { id, .. }
            | Self::Invited { id, .. }
            | Self::Devices { id, .. }
            | Self::Diagnostics { id, .. }
            | Self::Awake { id, .. }
            | Self::Failed { id, .. } => Some(*id),
            Self::Book { id, .. } => *id,
            Self::Welcome { .. }
            | Self::Sessions { .. }
            | Self::Terminal { .. }
            | Self::Detached { .. }
            | Self::SessionChat { .. }
            | Self::SessionCleared { .. }
            | Self::Notice { .. }
            | Self::NoticesSeen { .. }
            | Self::Asks { .. }
            | Self::LetBack(_)
            | Self::AskEnded { .. }
            | Self::DeviceAdded { .. }
            | Self::Introduced { .. }
            | Self::Reach { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_is_one_flat_object() {
        let request = Request {
            id: 7,
            meant_for: None,
            command: Command::Keys {
                session: "3".into(),
                keys: vec!["enter".into()],
            },
        };
        let json = serde_json::to_string(&request).unwrap();
        assert_eq!(
            json,
            r#"{"id":7,"type":"keys","session":"3","keys":["enter"]}"#
        );
        assert_eq!(serde_json::from_str::<Request>(&json).unwrap(), request);
    }

    /// No field of a command is called as one of the request.
    #[test]
    fn what_a_device_knows_of_the_others_reaches_the_hub() {
        let device = circle::Id([1; 32]);
        for command in [
            Command::Trust {
                device,
                entries: Vec::new(),
                start_over: true,
            },
            Command::Book {
                device: Some(device),
                digest: "00".into(),
                entries: None,
            },
        ] {
            let request = Request {
                id: 7,
                meant_for: Some(MeantFor {
                    agent: "claude".into(),
                    run: Some("812-1".into()),
                    conversation: None,
                }),
                command,
            };
            let json = serde_json::to_string(&request).unwrap();
            assert_eq!(serde_json::from_str::<Request>(&json).unwrap(), request);
        }
    }

    #[test]
    fn a_newer_hub_and_an_older_one_are_told_apart() {
        // A hub from before this protocol is still understood far enough to
        // say that it is too old.
        let old = r#"{"type":"welcome","control":true,"herdr_socket":"/tmp/h.sock","protocol":16}"#;
        let ServerMessage::Welcome { protocol, .. } = serde_json::from_str(old).unwrap() else {
            panic!("not a welcome");
        };
        assert!(protocol < OLDEST_HUB);

        // A session says no more than it must, and a status from a later
        // hub is still a session's.
        let shell = r#"{"id":"3","name":"src","status":"napping","later":1}"#;
        let shell: Session = serde_json::from_str(shell).unwrap();
        assert_eq!(shell.status, SessionStatus::Unknown);
        assert_eq!((shell.agent, shell.chat), (None, false));
    }

    #[test]
    fn a_shell_needs_no_more_than_a_folder() {
        let open: Command = serde_json::from_str(r#"{"type":"new_session","cwd":"~"}"#).unwrap();
        assert_eq!(
            open,
            Command::NewSession(NewSession {
                cwd: "~".into(),
                ..NewSession::default()
            })
        );
    }

    #[test]
    fn what_a_later_hub_says_of_typing_leaves_every_key_to_the_program() {
        let later = r#"{"type":"terminal","channel":2,"cols":80,"rows":24,"typing":"dictating"}"#;
        let ServerMessage::Terminal { channel, state } = serde_json::from_str(later).unwrap()
        else {
            panic!("not a terminal's state");
        };
        assert_eq!((channel, state.typing), (2, Typing::Program));
        assert_eq!(state.input, None);
        let normal = ServerMessage::Terminal {
            channel: 2,
            state: TerminalState {
                cols: 80,
                rows: 24,
                typing: Typing::Normal,
                input: Some(InputArea {
                    top: 20,
                    bottom: 23,
                    open: false,
                    dialog: false,
                }),
                agent: None,
                starting: false,
            },
        };
        let json = serde_json::to_string(&normal).unwrap();
        assert_eq!(
            json,
            r#"{"type":"terminal","channel":2,"cols":80,"rows":24,"typing":"normal","input":{"top":20,"bottom":23,"open":false,"dialog":false}}"#
        );
        assert_eq!(
            serde_json::from_str::<ServerMessage>(&json).unwrap(),
            normal
        );
    }

    #[test]
    fn a_terminal_says_of_its_agents_field_only_what_there_is() {
        let state = TerminalState {
            cols: 100,
            rows: 30,
            typing: Typing::Insert,
            input: Some(InputArea {
                top: 5,
                bottom: 8,
                open: false,
                dialog: false,
            }),
            agent: Some(AgentField {
                text: String::new(),
                about: vec!["Opus 5.6".into(), "auto mode on".into()],
                activity: None,
            }),
            starting: false,
        };
        let json = serde_json::to_value(&state).unwrap();
        assert_eq!(
            json["agent"],
            serde_json::json!({
                "about": ["Opus 5.6", "auto mode on"],
            })
        );
        assert_eq!(
            serde_json::from_value::<TerminalState>(json).unwrap(),
            state
        );
        let shell: TerminalState = serde_json::from_str(r#"{"cols":80,"rows":24}"#).unwrap();
        assert_eq!((shell.input, shell.agent), (None, None));
    }

    #[test]
    fn an_agents_commands_are_asked_for_and_answered_by_name() {
        let asked: Request =
            serde_json::from_str(r#"{"id":4,"type":"agent_commands","session":"3"}"#).unwrap();
        assert_eq!(
            asked.command,
            Command::AgentCommands {
                session: "3".into()
            }
        );
        let answer: ServerMessage = serde_json::from_str(
            r#"{"type":"agent_commands","id":4,"session":"3","commands":[{"name":"/model","detail":"Switch model"},{"name":"/mine"}]}"#,
        )
        .unwrap();
        assert_eq!(answer.reply_id(), Some(4));
        let ServerMessage::AgentCommands { commands, .. } = answer else {
            panic!("{answer:?}");
        };
        assert_eq!((&*commands[1].name, &*commands[1].detail), ("/mine", ""));
    }

    #[test]
    fn a_step_says_what_there_is_and_a_later_kind_is_some_tool() {
        let message = r#"{"seq":4,"at":1,"role":"action","text":"Dream: x","done":true,"step":{"kind":"dream","title":"Dream","took_ms":1200}}"#;
        let message: ChatMessage = serde_json::from_str(message).unwrap();
        let step = message.step.unwrap();
        assert_eq!((step.kind, step.took_ms), (StepKind::Tool, Some(1200)));
        assert_eq!((&step.target, step.added), (&None, None));
        let edit = Step {
            kind: StepKind::Edit,
            title: "Edit".into(),
            target: Some("src/a.rs".into()),
            added: Some(7),
            removed: Some(0),
            took_ms: None,
            subagents: Vec::new(),
        };
        assert_eq!(
            serde_json::to_string(&edit).unwrap(),
            r#"{"kind":"edit","title":"Edit","target":"src/a.rs","added":7,"removed":0}"#
        );
        // Without a step, as for everything that is said.
        let said = r#"{"seq":5,"at":1,"role":"agent","text":"Done.","done":true}"#;
        assert_eq!(
            serde_json::from_str::<ChatMessage>(said).unwrap().step,
            None
        );
    }

    #[test]
    fn a_context_is_as_full_as_its_tokens_are_of_its_window() {
        let filled = |tokens, window| ContextUse {
            tokens,
            window,
            compact: None,
        };
        for (tokens, window, percent) in [
            (84_000, Some(200_000), Some(42)),
            (0, Some(200_000), Some(0)),
            (199_999, Some(200_000), Some(100)),
            // An answer may go beyond it.
            (210_000, Some(200_000), Some(100)),
            (u64::MAX, Some(u64::MAX), Some(100)),
            (84_000, None, None),
            (84_000, Some(0), None),
        ] {
            assert_eq!(filled(tokens, window).percent(), percent, "{tokens}");
        }
        let told = r#"{"id":"3","name":"web","status":"idle","chat":true,"context":{"tokens":84000,"window":200000,"compact":"/compact"}}"#;
        let session: Session = serde_json::from_str(told).unwrap();
        let context = session.context.as_ref().unwrap();
        assert_eq!(context.compact.as_deref(), Some("/compact"));
        assert_eq!(serde_json::to_string(&session).unwrap(), told);
        // As an older hub says it.
        let older = r#"{"id":"3","name":"web","status":"idle"}"#;
        let older: Session = serde_json::from_str(older).unwrap();
        assert_eq!(older.context, None);
    }

    #[test]
    fn a_steps_detail_answers_its_request() {
        let asked: Request =
            serde_json::from_str(r#"{"id":4,"type":"step_detail","session":"3","seq":9}"#).unwrap();
        assert_eq!(
            asked.command,
            Command::StepDetail {
                session: "3".into(),
                seq: 9,
            }
        );
        let running = ServerMessage::StepDetail {
            id: 4,
            session: "3".into(),
            seq: 9,
            input: "make".into(),
            output: None,
            cut: false,
        };
        assert_eq!(running.reply_id(), Some(4));
        let json = serde_json::to_string(&running).unwrap();
        assert_eq!(
            json,
            r#"{"type":"step_detail","id":4,"session":"3","seq":9,"input":"make"}"#
        );
        assert_eq!(
            serde_json::from_str::<ServerMessage>(&json).unwrap(),
            running
        );
    }

    #[test]
    fn hunk_lines_are_numbered_on_both_sides() {
        let hunk = Hunk {
            old_start: 212,
            new_start: 212,
            context: "impl Call {".into(),
            lines: [" a", "-b", "+c", "+d", " e"].map(String::from).to_vec(),
        };
        let numbered: Vec<_> = hunk
            .numbered()
            .map(|l| (l.mark, l.old, l.new, l.text))
            .collect();
        assert_eq!(
            numbered,
            [
                (' ', Some(212), Some(212), "a"),
                ('-', Some(213), None, "b"),
                ('+', None, Some(213), "c"),
                ('+', None, Some(214), "d"),
                (' ', Some(214), Some(215), "e"),
            ]
        );
        assert_eq!(hunk.header(), "@@ -212,3 +212,4 @@ impl Call {");
    }

    #[test]
    fn file_bodies_say_why_they_are_not_text() {
        let large: FileBody = serde_json::from_str(r#"{"kind":"too_large"}"#).unwrap();
        assert_eq!(large, FileBody::TooLarge);
        let later: FileBody = serde_json::from_str(r#"{"kind":"secret"}"#).unwrap();
        assert_eq!(later, FileBody::Unknown);
    }
}
