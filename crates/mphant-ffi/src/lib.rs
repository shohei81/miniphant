//! Swift and Kotlin bindings for the Miniphant client core.
//!
//! The apps hold one [`Hub`] per machine. It keeps the connection alive on a
//! background runtime and reports to a [`HubObserver`] implemented in the
//! app's own language.

mod turn;
mod worktree;

pub use turn::{
    ChatBlock, StepLine, TurnChoices, chat_blocks, effort_command, model_command, turn_choices,
};
pub use worktree::{
    Changes, DiffHunk, DiffLine, DiffTurn, FileBody, FileDiff, FileEntry, FileKind, FileText,
    Folder, LineKind,
};

use std::collections::HashMap;
use std::fmt;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use mphant_client::{Client, ImportChoices, Imported, Observer, TransferError};
use mphant_protocol::{Command, MAX_NOTES_BYTES, PairingLink, ServerMessage};
use tokio::runtime::Runtime;

uniffi::setup_scaffolding!();

static RUNTIME: LazyLock<Runtime> = LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("mphant")
        .enable_all()
        .build()
        .expect("the Tokio runtime starts")
});

#[derive(uniffi::Record)]
pub struct Session {
    /// Stable for the lifetime of the terminal; pass it to [`Hub`] methods.
    pub id: String,
    /// herdr pane address, e.g. `w1:p2`.
    pub pane_id: String,
    pub workspace: String,
    /// Harness name, e.g. `claude` or `codex`.
    pub agent: String,
    /// `working`, `blocked`, `idle`, `done` or `unknown`.
    pub status: String,
    pub title: Option<String>,
    pub cwd: Option<String>,
    /// Whether [`Hub::follow_session`] shows this session's conversation as
    /// messages. When false, show its terminal (`read`, `keys`).
    pub chat: bool,
    /// The git repository the session works in, by name, and its branch,
    /// as the hub reads them; absent outside a repository.
    pub repo: Option<String>,
    pub branch: Option<String>,
    /// When it last did something, in seconds since the Unix epoch; absent
    /// from hubs that do not say.
    pub active_at: Option<u64>,
}

/// A named assistant that keeps its instructions, memory and conversation
/// whichever engine answers for it.
#[derive(uniffi::Record)]
pub struct Bot {
    /// Identifier: 1 to 32 of `a-z`, `0-9` and `-`.
    pub name: String,
    pub title: String,
    /// What answers for the bot: a harness such as `opencode`, or a model
    /// provider such as `openai`.
    pub engine: String,
    pub model: Option<String>,
    /// Where the bot works; its own directory when absent.
    pub cwd: Option<String>,
    /// Whether the bot is working on something right now.
    pub busy: bool,
    pub routines: Vec<Routine>,
    /// The connectors and apps the bot may use, by name; every one the hub
    /// has, now and later, when absent.
    pub connectors: Option<Vec<String>>,
    /// The skills the bot may use, by [`SkillInfo::name`]; every one the
    /// hub has, now and later, when absent (always so before protocol 16).
    pub skills: Option<Vec<String>>,
    /// The `BotRole::name` the bot was made from; absent for a bot made
    /// otherwise.
    pub role: Option<String>,
    /// Whether the bot's browser is open: offer to watch it
    /// ([`Hub::watch_browser`]).
    pub browser: bool,
    /// The permission modes the composer's switch offers
    /// ([`Hub::set_bot_mode`]): each one in which the harness still asks
    /// before it acts, and only when there are two or more. Empty for
    /// every other engine: no switch.
    pub modes: Vec<BotMode>,
    /// The [`BotMode::id`] the bot is in; set when `modes` is.
    pub mode: Option<String>,
    /// When it last did something, in seconds since the Unix epoch; absent
    /// from hubs that do not say.
    pub active_at: Option<u64>,
}

impl From<mphant_protocol::Bot> for Bot {
    fn from(b: mphant_protocol::Bot) -> Self {
        Self {
            name: b.name,
            title: b.title,
            engine: b.engine,
            model: b.model,
            cwd: b.cwd,
            busy: b.busy,
            connectors: b.connectors,
            skills: b.skills,
            role: b.role,
            browser: b.browser,
            routines: b.routines.into_iter().map(Routine::from).collect(),
            modes: b
                .modes
                .into_iter()
                .map(|m| BotMode {
                    id: m.id,
                    name: m.name,
                })
                .collect(),
            mode: b.mode,
            active_at: b.active_at,
        }
    }
}

/// A skill on the hub: a named procedure its bots may follow.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SkillInfo {
    /// Names it in [`Bot::skills`] and [`Hub::set_bot_skills`].
    pub name: String,
    /// When it applies, as a bot is told it.
    pub description: String,
}

impl From<mphant_protocol::SkillInfo> for SkillInfo {
    fn from(s: mphant_protocol::SkillInfo) -> Self {
        Self {
            name: s.name,
            description: s.description,
        }
    }
}

/// A permission mode of a bot's harness.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BotMode {
    /// The harness's own id, e.g. `plan`.
    pub id: String,
    /// What the harness calls it, e.g. `Plan`.
    pub name: String,
}

/// One picture of a bot's browser, delivered to a [`BrowserListener`].
#[derive(uniffi::Record)]
pub struct BrowserFrame {
    pub bot: String,
    /// Pass it to [`Hub::frame_seen`] once the picture is shown.
    pub seq: u64,
    /// The picture's size in pixels; [`BrowserInput`] uses these
    /// coordinates.
    pub width: u32,
    pub height: u32,
    /// The page shown.
    pub url: String,
    pub title: String,
}

/// What a pointer did.
#[derive(uniffi::Enum)]
pub enum PointerAction {
    Down,
    Up,
    Move,
}

/// Which button a pointer used.
#[derive(uniffi::Enum)]
pub enum PointerButton {
    Left,
    Middle,
    Right,
    /// A move with no button held.
    None,
}

/// Input into a bot's browser the user took over, in the pixels of the
/// latest [`BrowserFrame`].
#[derive(uniffi::Enum)]
pub enum BrowserInput {
    /// `clicks` is 2 on the second press of a double click, else 1.
    Pointer {
        action: PointerAction,
        x: i32,
        y: i32,
        button: PointerButton,
        clicks: u32,
    },
    Wheel {
        x: i32,
        y: i32,
        dx: i32,
        dy: i32,
    },
    /// A key named as the web's `KeyboardEvent.key`: `Enter`, `Backspace`,
    /// `Tab`, `Escape`, `ArrowLeft`, `a`, …
    Key {
        key: String,
    },
    /// Text typed where the focus is.
    Text {
        text: String,
    },
    /// Opens an `https://` or `http://` address in the tab shown.
    Navigate {
        url: String,
    },
}

impl From<BrowserInput> for mphant_protocol::BrowserInput {
    fn from(input: BrowserInput) -> Self {
        use mphant_protocol::{PointerAction as A, PointerButton as B};
        match input {
            BrowserInput::Pointer {
                action,
                x,
                y,
                button,
                clicks,
            } => Self::Pointer {
                action: match action {
                    PointerAction::Down => A::Down,
                    PointerAction::Up => A::Up,
                    PointerAction::Move => A::Move,
                },
                x,
                y,
                button: match button {
                    PointerButton::Left => B::Left,
                    PointerButton::Middle => B::Middle,
                    PointerButton::Right => B::Right,
                    PointerButton::None => B::None,
                },
                clicks,
            },
            BrowserInput::Wheel { x, y, dx, dy } => Self::Wheel { x, y, dx, dy },
            BrowserInput::Key { key } => Self::Key { key },
            BrowserInput::Text { text } => Self::Text { text },
            BrowserInput::Navigate { url } => Self::Navigate { url },
        }
    }
}

/// A template for a new bot: what it is for, its instructions, the
/// connectors and routines it suggests, and the first thing it does.
#[derive(uniffi::Record)]
pub struct BotRole {
    /// Identifier, e.g. `secretary`; pass it to `create_bot_from_role`.
    pub name: String,
    /// What the role is called, e.g. `Secretary`; the new bot's title.
    pub title: String,
    /// One line saying what it helps with.
    pub summary: String,
    /// The bot's instructions, in the user's words to the bot.
    pub instructions: String,
    /// The connectors (`Connector::name`) a bot of this role may use.
    pub connectors: Vec<String>,
    /// The routines it suggests, all report-only.
    pub routines: Vec<Routine>,
    /// What the bot does first when made with `start`, as this hub would
    /// have it now.
    pub first: String,
}

/// A bot made from a role.
#[derive(uniffi::Record)]
pub struct CreatedBot {
    /// Its name, which the hub chose when none was given.
    pub bot: String,
    /// Sentences the user should read, e.g. that its engine acts without
    /// asking.
    pub notes: Vec<String>,
}

/// Where a connector stands on a hub.
#[derive(uniffi::Enum)]
pub enum ConnectorState {
    /// In the catalogue, and not used on this hub.
    NotAdded,
    /// Added; a key is missing (`ConnectorSecret::set`) or it has to be
    /// signed in to (`Connector::signed_in`).
    NeedsSignIn,
    Ready,
    /// Added, and the last attempt to use it failed; `Connector::problem`
    /// says why, in a sentence to show as it is.
    Failing,
    /// A state this app does not know yet.
    Unknown,
}

/// Something the user types in once for a connector. It is kept in the
/// hub's vault and never sent back.
#[derive(uniffi::Record)]
pub struct ConnectorSecret {
    /// Pass it to [`Hub::set_connector_secret`].
    pub key: String,
    /// What to call the field, e.g. `API key`.
    pub label: String,
    /// Where the user gets it.
    pub help: String,
    pub link: Option<String>,
    pub optional: bool,
    /// Whether the hub holds one.
    pub set: bool,
}

/// A service bots can reach: one of the hub's catalogue, or an app written
/// by hand into the hub's `apps.toml` (`custom`), which is changed there.
#[derive(uniffi::Record)]
pub struct Connector {
    pub name: String,
    pub title: String,
    pub description: String,
    /// `mail`, `calendar`, `notes`, `files`, `tasks`, `search`, `code`, or
    /// anything else.
    pub kind: String,
    pub custom: bool,
    pub state: ConnectorState,
    pub problem: Option<String>,
    /// What runs for it: a command on the hub's machine or an address.
    pub runs: String,
    /// What has to be installed on the hub's machine for it.
    pub requires: Option<String>,
    /// The server's project or documentation page.
    pub source: Option<String>,
    /// What to ask the user for, in this order.
    pub secrets: Vec<ConnectorSecret>,
    /// It is signed in to in a browser: [`Hub::sign_in`], once every
    /// secret that is not optional is set.
    pub oauth: bool,
    pub signed_in: bool,
}

/// What to do to sign in, from [`Hub::sign_in`].
#[derive(uniffi::Record)]
pub struct SignIn {
    /// The page to open in a browser.
    pub url: String,
    /// With a code: show it, the page asks for it. Nothing else is needed.
    pub code: Option<String>,
    /// Without a code: the address on the hub's machine the service sends
    /// the browser back to. On that machine the browser delivers it by
    /// itself. Anywhere else, hand the whole address the browser ended on
    /// to [`Hub::finish_sign_in`]: listen on the same port while the
    /// browser is open, or have the user paste it from the page that did
    /// not load.
    pub redirect: Option<String>,
    /// Seconds until the hub gives up on this sign-in.
    pub expires: u32,
}

/// Work a bot starts by itself. Set exactly one of `at` and `every`.
#[derive(uniffi::Record)]
pub struct Routine {
    /// Identifier within the bot: 1 to 32 of `a-z`, `0-9` and `-`.
    pub name: String,
    /// The instruction, in the user's words.
    pub what: String,
    /// Time of day on the hub's machine, `HH:MM`.
    pub at: Option<String>,
    /// Weekdays `at` applies to, `mon` to `sun`. Every day when empty.
    pub days: Vec<String>,
    /// Interval such as `30m` or `2h`.
    pub every: Option<String>,
    /// The bot changes nothing and only tells the user what it found.
    pub report: bool,
    /// Last day it runs, `YYYY-MM-DD`.
    pub until: Option<String>,
    /// The schedule as people read it, e.g. `08:00 mon,fri`. Ignored when
    /// sending a routine to the hub.
    pub schedule: String,
}

impl From<mphant_protocol::Routine> for Routine {
    fn from(r: mphant_protocol::Routine) -> Self {
        Routine {
            schedule: r.schedule(),
            name: r.name,
            what: r.what,
            at: r.at,
            days: r.days,
            every: r.every,
            report: r.report,
            until: r.until,
        }
    }
}

/// Something a bot or another device wants the user to see now.
#[derive(uniffi::Record)]
pub struct Notice {
    /// The bot that sent it, when a bot did.
    pub bot: Option<String>,
    pub title: String,
    pub body: String,
    /// Names it in [`Hub::seen_notice`] and [`HubObserver::notices_seen`];
    /// 0 from a hub too old to say what was seen.
    pub id: u64,
}

/// Something a bot wants to do that waits for the user's decision.
#[derive(uniffi::Record)]
pub struct Approval {
    /// Pass it to [`Hub::decide`].
    pub id: u64,
    /// The bot that asked, when a bot did.
    pub bot: Option<String>,
    /// What would be done, e.g. `mail: send_mail` or the command a harness
    /// wants to run.
    pub title: String,
    /// The exact arguments or input, shortened if very long; may be empty.
    /// Show it: it is what the user approves.
    pub detail: String,
    /// Where it would act: the app's server, the page the browser is on,
    /// or the folder a harness works in. Absent from hubs that do not say.
    pub destination: Option<String>,
    /// When it last did something, in seconds since the Unix epoch; absent
    /// from hubs that do not say.
    pub active_at: Option<u64>,
    /// What it would act on, with that already marked in it, e.g. the bot's
    /// browser page; absent when the hub shows nothing or sent a picture
    /// that could not be read.
    pub picture: Option<ApprovalPicture>,
}

impl From<mphant_protocol::Approval> for Approval {
    fn from(a: mphant_protocol::Approval) -> Self {
        Self {
            id: a.id,
            bot: a.bot,
            title: a.title,
            detail: a.detail,
            destination: a.destination,
            active_at: a.active_at,
            picture: a.picture.and_then(ApprovalPicture::decode),
        }
    }
}

/// A picture on an [`Approval`].
#[derive(Clone, PartialEq, Eq, uniffi::Record)]
pub struct ApprovalPicture {
    /// The JPEG itself.
    pub jpeg: Vec<u8>,
    /// Its size in pixels.
    pub width: u32,
    pub height: u32,
}

impl ApprovalPicture {
    /// The picture as sent, or `None` when its JPEG is not base64 or empty.
    fn decode(picture: mphant_protocol::ApprovalPicture) -> Option<Self> {
        use base64::Engine as _;
        let jpeg = base64::engine::general_purpose::STANDARD
            .decode(picture.jpeg)
            .ok()
            .filter(|jpeg| !jpeg.is_empty())?;
        Some(Self {
            jpeg,
            width: picture.width,
            height: picture.height,
        })
    }
}

impl fmt::Debug for ApprovalPicture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ApprovalPicture")
            .field("jpeg", &format_args!("<{} bytes>", self.jpeg.len()))
            .field("width", &self.width)
            .field("height", &self.height)
            .finish()
    }
}

/// A session [`Hub::open_session`] opened.
#[derive(uniffi::Record)]
pub struct OpenedSession {
    pub session: String,
    /// When the first message was not sent: why, a sentence to show beside
    /// it, e.g. that the harness asks something first. Put the message back
    /// in the session's composer.
    pub unsent: Option<String>,
}

/// What a blocked session asks, as its terminal shows it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Question {
    /// The question and what it is about, e.g. the command it would run;
    /// the end of the screen when it cannot be told apart. Monospace.
    pub text: String,
    /// The answers the screen offers, in order; may be empty.
    pub choices: Vec<Choice>,
    /// Pass it to [`Hub::answer`].
    pub seen: String,
}

/// One answer a [`Question`] offers.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Choice {
    /// The key that picks it, e.g. `1` or `y`.
    pub key: String,
    /// What the screen calls it.
    pub label: String,
}

impl From<mphant_protocol::Question> for Question {
    fn from(q: mphant_protocol::Question) -> Self {
        Self {
            text: q.text,
            choices: q
                .choices
                .into_iter()
                .map(|c| Choice {
                    key: c.key,
                    label: c.label,
                })
                .collect(),
            seen: q.seen,
        }
    }
}

/// What became of an [`Hub::answer`].
#[derive(Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Answered {
    /// The keys were pressed.
    Pressed,
    /// Nothing was pressed: the question changed, was answered elsewhere or
    /// could not be read again. Show this one instead; `None` when the
    /// session waits for nothing now, or cannot be read.
    Changed { question: Option<Question> },
}

#[derive(uniffi::Enum)]
pub enum ChatRole {
    User,
    /// An instruction from one of the bot's routines.
    Routine,
    Bot,
    /// Something the bot did, e.g. a command it ran; one short line.
    Action,
    /// Why the bot could not answer: `text` is a plain sentence to show as
    /// it is, and `problem` says what to offer with it.
    Problem,
}

/// What kind of trouble kept a bot from answering.
#[derive(uniffi::Enum)]
pub enum ProblemKind {
    /// The harness is not installed on the hub's machine.
    NotInstalled,
    /// The harness needs the user to sign in to it.
    SignIn,
    /// No API key for the provider is stored.
    KeyMissing,
    /// The provider did not accept the API key.
    KeyRefused,
    /// The account is out of credit or over its plan's usage limit.
    Quota,
    /// Too many requests for the moment.
    RateLimited,
    /// The engine could not be reached, or the connection broke.
    Network,
    /// The provider failed or is overloaded on its side.
    Unavailable,
    /// The provider does not know the model the bot is set to use.
    UnknownModel,
    /// The model declined to answer.
    Refused,
    /// The reply ran into a length or step limit.
    CutShort,
    /// Something the bot tried to do failed and it gave no answer.
    Tool,
    /// The bot was stopped before it finished.
    Stopped,
    /// Anything else, including kinds a newer hub knows and this app does
    /// not.
    Unknown,
}

/// What the user can do about a problem besides trying again.
#[derive(uniffi::Enum)]
pub enum ProblemFix {
    /// Install the harness on the hub's machine. Nothing an app can do;
    /// the sentence says so.
    Install,
    /// Sign in to the harness on the hub's machine, in a terminal there.
    SignIn,
    /// Ask for the API key and store it with `set_secret` under the
    /// problem's `secret`.
    AddKey,
    /// Open the bot's settings to choose another engine or model; for a
    /// problem on a voice call, the voice settings.
    ChangeEngine,
}

/// What to offer with a `Problem` message.
#[derive(uniffi::Record)]
pub struct Problem {
    pub kind: ProblemKind,
    /// Whether sending the same message again, with nothing changed, can
    /// work: show "Try again" (`Hub::retry`) as the first choice. `retry`
    /// works either way, so offer it again once the fix was applied.
    pub retry: bool,
    pub fix: Option<ProblemFix>,
    /// With `AddKey`: the name to store the key under.
    pub secret: Option<String>,
    /// True when the problem ended a voice call rather than a chat turn:
    /// there is no message to send again, and the fix is in the voice
    /// settings. False from a hub that does not say.
    pub voice: bool,
}

/// One entry of a bot's conversation.
#[derive(uniffi::Record)]
pub struct ChatMessage {
    /// Position in the conversation. A message with a known `seq` replaces
    /// the earlier version.
    pub seq: u64,
    /// Seconds since the Unix epoch.
    pub at: i64,
    pub role: ChatRole,
    /// Markdown when the role is `Bot`, plain text otherwise.
    pub text: String,
    /// False while the bot is still writing or the action still runs.
    pub done: bool,
    /// The action did not succeed; only set on `Action` messages.
    pub failed: bool,
    /// Set on `Problem` messages from hubs that classify them; an older
    /// hub sends the words only.
    pub problem: Option<Problem>,
    /// The line was written by Miniphant, not by the bot: another engine or
    /// model answers from here on, and `text` says which. Its role is
    /// `Action`. Show it quietly, like a divider; the conversation goes on.
    pub engine_changed: bool,
}

impl From<mphant_protocol::Problem> for Problem {
    fn from(problem: mphant_protocol::Problem) -> Self {
        use mphant_protocol::{Fix, ProblemKind as K};
        Self {
            kind: match problem.kind {
                K::NotInstalled => ProblemKind::NotInstalled,
                K::SignIn => ProblemKind::SignIn,
                K::KeyMissing => ProblemKind::KeyMissing,
                K::KeyRefused => ProblemKind::KeyRefused,
                K::Quota => ProblemKind::Quota,
                K::RateLimited => ProblemKind::RateLimited,
                K::Network => ProblemKind::Network,
                K::Unavailable => ProblemKind::Unavailable,
                K::UnknownModel => ProblemKind::UnknownModel,
                K::Refused => ProblemKind::Refused,
                K::CutShort => ProblemKind::CutShort,
                K::Tool => ProblemKind::Tool,
                K::Stopped => ProblemKind::Stopped,
                K::Unknown => ProblemKind::Unknown,
            },
            retry: problem.retry,
            fix: match problem.fix {
                Some(Fix::Install) => Some(ProblemFix::Install),
                Some(Fix::SignIn) => Some(ProblemFix::SignIn),
                Some(Fix::AddKey) => Some(ProblemFix::AddKey),
                Some(Fix::ChangeEngine) => Some(ProblemFix::ChangeEngine),
                // A fix this app does not know is not offered.
                Some(Fix::Other) | None => None,
            },
            secret: problem.secret,
            voice: problem.voice,
        }
    }
}

impl From<mphant_protocol::ChatMessage> for ChatMessage {
    fn from(message: mphant_protocol::ChatMessage) -> Self {
        use mphant_protocol::Role;
        Self {
            seq: message.seq,
            at: message.at,
            role: match message.role {
                Role::User => ChatRole::User,
                Role::Routine => ChatRole::Routine,
                Role::Bot => ChatRole::Bot,
                Role::Action => ChatRole::Action,
                Role::Problem => ChatRole::Problem,
            },
            text: message.text,
            done: message.done,
            failed: message.failed,
            engine_changed: message.mark == Some(mphant_protocol::Mark::EngineChanged),
            problem: message.problem.map(Problem::from),
        }
    }
}

/// The speech-to-speech model a hub uses for voice calls.
#[derive(uniffi::Record)]
pub struct VoiceSettings {
    /// A provider with a realtime voice API: `openai` or `xai`.
    pub engine: String,
    pub model: String,
    /// The provider's name for the voice, e.g. `marin` or `eve`.
    pub voice: String,
}

/// An engine a bot can be given.
#[derive(uniffi::Record)]
pub struct EngineChoice {
    pub name: String,
    /// True for a model provider, which needs a model name and an API key
    /// in the vault; false for a harness, which brings its own.
    pub provider: bool,
    /// Whether it can answer right now: the harness is installed on the
    /// hub's machine, or the provider's key is stored.
    pub ready: bool,
    /// What a bot on it can do; show it instead of guessing from the name.
    pub capabilities: Capabilities,
}

/// One usage window of an engine's account, as the engine last recorded it
/// on the hub's machine.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct UsageWindow {
    /// How long the window runs: 300 for five hours, 10080 for a week.
    pub minutes: u32,
    /// The models it alone counts, e.g. `Opus`; none when it counts all.
    pub models: Option<String>,
    /// How much of it is used, in percent from 0 to 100.
    pub used_percent: u8,
    /// Unix seconds when it starts over, when known.
    pub resets_at: Option<u64>,
}

/// What an engine last recorded of its account's usage windows.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EngineUsage {
    /// As in [`EngineChoice::name`] and a session's agent: `claude`,
    /// `codex`.
    pub engine: String,
    /// Unix seconds when the engine recorded these numbers.
    pub as_of: u64,
    /// Shortest window first.
    pub windows: Vec<UsageWindow>,
}

/// What an engine can do for a bot. All false from hubs that do not say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct Capabilities {
    /// Runs commands on the hub's machine.
    pub shell: bool,
    /// Reads and writes files in the bot's working directory.
    pub files: bool,
    /// Brings tools of its own beyond the hub's.
    pub own_tools: bool,
    /// Keeps its own session across turns.
    pub resumes: bool,
    /// Takes images in a message.
    pub images: bool,
    /// Uses a computer's screen, pointer and keyboard.
    pub computer_use: bool,
    /// Asks the user through the hub before it runs a command, changes or
    /// deletes a file, or reaches the network. When false, say so where
    /// the engine is chosen: what the bot does will not wait for approval.
    pub asks_before_acting: bool,
}

impl From<mphant_protocol::Capabilities> for Capabilities {
    fn from(c: mphant_protocol::Capabilities) -> Self {
        Self {
            shell: c.shell,
            files: c.files,
            own_tools: c.own_tools,
            resumes: c.resumes,
            images: c.images,
            computer_use: c.computer_use,
            asks_before_acting: c.asks_before_acting,
        }
    }
}

#[derive(uniffi::Record)]
pub struct Machine {
    pub name: String,
    /// Protocol version advertised by the hub in Welcome.
    pub protocol: u32,
    /// False while the hub cannot reach herdr; `sessions` is then empty.
    pub online: bool,
    /// Whether this device may send prompts and keys and manage bots.
    /// When false, disable those controls instead of waiting for a refusal.
    pub control: bool,
    /// The herdr socket the hub follows, as a path on the hub's machine. To
    /// attach to an agent on this machine, run `herdr agent attach` with
    /// `HERDR_SOCKET_PATH` set to it.
    pub herdr_socket: String,
    pub sessions: Vec<Session>,
}

/// Crosses the boundary as its variant plus one message, the `Display` text
/// below. Show the message; branch on the variant.
#[derive(Debug, uniffi::Error)]
#[uniffi(flat_error)]
pub enum HubError {
    /// No hub answered at the address.
    Unreachable { message: String },
    /// The hub's certificate is not the one from the pairing link.
    Untrusted { message: String },
    /// The hub does not know this device, e.g. after a revoke.
    Rejected,
    /// The connection is down.
    Closed { message: String },
    /// The peer did not speak the Miniphant protocol.
    Protocol { message: String },
    /// The text is not a pairing link.
    InvalidLink,
    /// The hub received the command and refused it; `message` says why.
    Refused { message: String },
}

/// How much of a blocked session's screen is read for its question, where
/// the hub is too old to read it.
const QUESTION_LINES: u32 = 40;

/// The error for an answer that is not the one asked for.
fn refused(answer: ServerMessage) -> HubError {
    match answer {
        ServerMessage::Failed { message, .. } => HubError::Refused { message },
        other => HubError::Refused {
            message: format!("unexpected answer: {other:?}"),
        },
    }
}

/// The notice a [`Command::Notify`] showed, from its answer.
fn notice_shown(answer: ServerMessage) -> Result<Option<u64>, HubError> {
    match answer {
        ServerMessage::Done { notice, .. } => Ok(notice),
        other => Err(refused(other)),
    }
}

impl fmt::Display for HubError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable { message } => write!(f, "cannot reach the hub: {message}"),
            Self::Untrusted { message } => {
                write!(f, "the hub's certificate does not match: {message}")
            }
            Self::Rejected => f.write_str("the hub rejected this device"),
            Self::Closed { message } => write!(f, "not connected: {message}"),
            Self::Protocol { message } => write!(f, "unexpected data from the hub: {message}"),
            Self::InvalidLink => f.write_str("not a Miniphant pairing link"),
            Self::Refused { message } => f.write_str(message),
        }
    }
}

impl From<mphant_client::Error> for HubError {
    fn from(error: mphant_client::Error) -> Self {
        use mphant_client::Error;
        match error {
            Error::Unreachable(message) => Self::Unreachable { message },
            Error::Untrusted(message) => Self::Untrusted { message },
            Error::Rejected => Self::Rejected,
            Error::Closed(message) => Self::Closed { message },
            Error::Protocol(message) => Self::Protocol { message },
        }
    }
}

#[derive(uniffi::Enum)]
pub enum Status {
    Connecting,
    Connected,
    /// The connection failed and is being retried; `reason` says why.
    /// [`Hub::reconnect`] retries at once.
    Retrying {
        reason: String,
    },
    /// The hub no longer knows this device, e.g. after a revoke. It must be
    /// paired again.
    Rejected,
    /// The hub's certificate is not the one from the pairing link: its
    /// identity was reset, or something sits in between. Pair again only
    /// after checking the hub.
    Untrusted {
        reason: String,
    },
}

/// Implemented by the app. Called on a background thread; hop to the UI
/// thread before touching views.
#[uniffi::export(with_foreign)]
pub trait HubObserver: Send + Sync {
    fn status_changed(&self, status: Status);
    fn machine_changed(&self, machine: Machine);
    fn bots_changed(&self, bots: Vec<Bot>);
    /// The complete list of what waits for the user's decision, on connect
    /// and whenever it changes. Notify the user about ids not seen before;
    /// an id that is gone was answered, withdrawn or timed out.
    fn approvals_changed(&self, approvals: Vec<Approval>);
    /// Show it as a notification; notices are not sent again.
    fn notice(&self, notice: Notice);
    /// A message in a bot's conversation: new, or replacing the one with
    /// the same `seq` while the bot is still writing it.
    fn chat_message(&self, bot: String, message: ChatMessage);
    /// The bot finished answering the message `seq`, successfully or not;
    /// everything it said has arrived. Tell the user when they are not
    /// looking at this chat.
    fn chat_answered(&self, bot: String, seq: u64);
    /// The bot's conversation was started over; drop its messages.
    fn chat_cleared(&self, bot: String);
    /// What the bot says on the voice call: raw audio at
    /// `call_sample_rate()`, mono, 16-bit little-endian. Queue the pieces
    /// and play them in order without gaps.
    fn call_audio(&self, audio: Vec<u8>);
    /// The user started speaking over the bot: stop playing and drop
    /// everything queued.
    fn call_interrupted(&self);
    /// The call is over without the app having ended it; `reason` is for
    /// the user to read.
    fn call_ended(&self, reason: Option<String>);
    /// The conversation with `bot` was seen on some device, this one
    /// included, down to the message `seq`: remove the notifications of its
    /// replies and routine results up to there. On connect for every bot
    /// whose conversation was seen, and whenever that grows.
    fn chat_seen(&self, bot: String, seq: u64);
    /// These notices ([`Notice::id`]) were seen on some device: remove
    /// their notifications. On connect for the notices seen most recently,
    /// so ids the app does not know are to be ignored.
    fn notices_seen(&self, notices: Vec<u64>);
    /// The hub moved to another relay, or stopped using one. `link` is the
    /// pairing link with the relay it named: store it in place of the
    /// machine's link (it is as much a credential), so the next start
    /// tries that relay. The connection already uses it.
    fn relay_changed(&self, link: String);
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

/// Implemented by the app for the bot's browser it shows, passed to
/// [`Hub::watch_browser`]. Called on a background thread.
#[uniffi::export(with_foreign)]
pub trait BrowserListener: Send + Sync {
    /// A new picture of the browser, as a JPEG. Show it, then call
    /// [`Hub::frame_seen`] for the next.
    fn frame(&self, frame: BrowserFrame, jpeg: Vec<u8>);
    /// No more pictures come: the browser was closed, or the connection was
    /// lost. Watch again once connected if [`Bot::browser`] is still true.
    fn closed(&self);
}

/// The listener of each session this connection follows.
type Listeners = Arc<Mutex<HashMap<String, Arc<dyn SessionChatListener>>>>;

/// The bot whose browser this connection shows, and who shows it.
type Watcher = Arc<Mutex<Option<(String, Arc<dyn BrowserListener>)>>>;

struct Bridge {
    observer: Arc<dyn HubObserver>,
    listeners: Listeners,
    watcher: Watcher,
    /// The hub's protocol version as it last said, shared with [`Hub`].
    protocol: Arc<AtomicU32>,
}

impl Bridge {
    fn listener(&self, session: &str) -> Option<Arc<dyn SessionChatListener>> {
        self.listeners
            .lock()
            .expect("listeners lock")
            .get(session)
            .cloned()
    }
}

impl Observer for Bridge {
    fn status_changed(&self, status: mphant_client::Status) {
        use mphant_client::Status as S;
        self.observer.status_changed(match status {
            S::Connecting => Status::Connecting,
            S::Connected => Status::Connected,
            S::Retrying(e) => Status::Retrying {
                reason: e.to_string(),
            },
            S::Stopped(mphant_client::Error::Rejected) => Status::Rejected,
            S::Stopped(e) => Status::Untrusted {
                reason: e.to_string(),
            },
        });
    }

    fn machine_changed(&self, machine: mphant_client::Machine) {
        self.protocol.store(machine.protocol, Ordering::Relaxed);
        self.observer.machine_changed(Machine {
            name: machine.name,
            protocol: machine.protocol,
            online: machine.online,
            control: machine.control,
            herdr_socket: machine.herdr_socket,
            sessions: machine
                .sessions
                .into_iter()
                .map(|s| Session {
                    id: s.id,
                    pane_id: s.pane_id,
                    workspace: s.workspace,
                    agent: s.agent,
                    status: s.status,
                    title: s.title,
                    cwd: s.cwd,
                    chat: s.chat,
                    repo: s.repo,
                    branch: s.branch,
                    active_at: s.active_at,
                })
                .collect(),
        });
    }

    fn bots_changed(&self, bots: Vec<mphant_protocol::Bot>) {
        self.observer
            .bots_changed(bots.into_iter().map(Bot::from).collect());
    }

    fn approvals_changed(&self, approvals: Vec<mphant_protocol::Approval>) {
        self.observer
            .approvals_changed(approvals.into_iter().map(Approval::from).collect());
    }

    fn notice(&self, notice: mphant_client::Notice) {
        self.observer.notice(Notice {
            bot: notice.bot,
            title: notice.title,
            body: notice.body,
            id: notice.id,
        });
    }

    fn chat_seen(&self, bot: String, seq: u64) {
        self.observer.chat_seen(bot, seq);
    }

    fn notices_seen(&self, notices: Vec<u64>) {
        self.observer.notices_seen(notices);
    }

    fn relay_changed(&self, link: PairingLink) {
        self.observer.relay_changed(link.to_string());
    }

    fn chat_message(&self, bot: String, message: mphant_protocol::ChatMessage) {
        self.observer.chat_message(bot, message.into());
    }

    fn chat_answered(&self, bot: String, seq: u64) {
        self.observer.chat_answered(bot, seq);
    }

    fn chat_cleared(&self, bot: String) {
        self.observer.chat_cleared(bot);
    }

    fn session_chat_message(&self, session: String, message: mphant_protocol::ChatMessage) {
        if let Some(listener) = self.listener(&session) {
            listener.message(message.into());
        }
    }

    fn session_chat_cleared(&self, session: String) {
        if let Some(listener) = self.listener(&session) {
            listener.cleared();
        }
    }

    fn call_audio(&self, audio: Vec<u8>) {
        self.observer.call_audio(audio);
    }

    fn call_interrupted(&self) {
        self.observer.call_interrupted();
    }

    fn call_ended(&self, reason: Option<String>) {
        self.observer.call_ended(reason);
    }

    fn browser_frame(&self, frame: mphant_protocol::BrowserFrame, jpeg: Vec<u8>) {
        let watcher = self.watcher.lock().expect("watcher lock").clone();
        if let Some((bot, listener)) = watcher
            && bot == frame.bot
        {
            listener.frame(
                BrowserFrame {
                    bot: frame.bot,
                    seq: frame.seq,
                    width: frame.width,
                    height: frame.height,
                    url: frame.url,
                    title: frame.title,
                },
                jpeg,
            );
        }
    }

    fn browser_closed(&self, bot: String) {
        let mut watcher = self.watcher.lock().expect("watcher lock");
        if watcher.as_ref().is_some_and(|(watched, _)| *watched == bot)
            && let Some((_, listener)) = watcher.take()
        {
            drop(watcher);
            listener.closed();
        }
    }
}

/// Samples per second of call audio, in both directions.
#[uniffi::export]
pub fn call_sample_rate() -> u32 {
    mphant_protocol::CALL_SAMPLE_RATE
}

/// The hub address inside a pairing link, for showing which machine a
/// scanned code belongs to before saving it. For a link that reaches the
/// hub through a relay only, the relay's host.
#[uniffi::export]
pub fn pairing_link_address(link: String) -> Result<String, HubError> {
    let link: PairingLink = link.parse().map_err(|_| HubError::InvalidLink)?;
    match link.relay {
        Some(relay) if link.addr.is_empty() => Ok(relay),
        _ => Ok(link.addr),
    }
}

/// The relay a pairing link names (`?relay=`), if any.
#[uniffi::export]
pub fn pairing_link_relay(link: String) -> Result<Option<String>, HubError> {
    let link: PairingLink = link.parse().map_err(|_| HubError::InvalidLink)?;
    Ok(link.relay)
}

/// A relay host as the user typed it, cleaned up (`wss://`, `https://` and
/// a trailing `/` dropped), or `None` when it is not one.
#[uniffi::export]
pub fn relay_host(text: String) -> Option<String> {
    mphant_protocol::relay::host(&text)
}

/// How a hub is reached right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Route {
    /// Not connected.
    None,
    /// Straight to the hub's address.
    Direct,
    /// Through the relay in the pairing link; the session inside is the
    /// same pinned one.
    Relay,
}

impl From<mphant_client::Route> for Route {
    fn from(route: mphant_client::Route) -> Self {
        match route {
            mphant_client::Route::Direct => Self::Direct,
            mphant_client::Route::Relay => Self::Relay,
        }
    }
}

/// What a connection check found ([`check_connection`]).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ConnectionCheck {
    /// The paired hub welcomed this device: the certificate was the one
    /// pinned at pairing, on either route.
    Reached {
        /// [`Route::Direct`] or [`Route::Relay`].
        route: Route,
        /// May send prompts and keys; otherwise read-only.
        control: bool,
    },
    /// Neither route reached the hub.
    Unreached {
        /// What to check, most likely first.
        hints: Vec<CheckHint>,
        /// The address was tried and did not answer, which on Android may
        /// be the local-network permission.
        direct_unanswered: bool,
        /// The errors as they were.
        detail: String,
    },
}

/// What is worth checking after a failed connection check. None of them
/// is "pair again" or "trust another certificate".
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CheckHint {
    /// The hub no longer knows this device: it was revoked in the hub's
    /// Settings › Devices.
    Revoked,
    /// Something other than the paired hub answers at the address; it was
    /// trusted with nothing.
    OtherHub,
    /// The machine may be asleep or off, or its hub not running.
    HubAwake,
    /// No relay is set, so away from the hub's network nothing leads to it.
    NoRelay,
    /// The relay's host may be wrong, the relay down, or this network may
    /// not reach it.
    RelayReachable,
    /// The relay is up but the hub is not connected to it.
    HubOnRelay,
    /// The relay does not let this device through to the hub.
    NotAdmitted,
    /// The relay's limits are reached for now.
    RelayBusy,
}

impl From<mphant_client::check::Hint> for CheckHint {
    fn from(hint: mphant_client::check::Hint) -> Self {
        use mphant_client::check::Hint as H;
        match hint {
            H::Revoked => Self::Revoked,
            H::OtherHub => Self::OtherHub,
            H::HubAwake => Self::HubAwake,
            H::NoRelay => Self::NoRelay,
            H::RelayReachable => Self::RelayReachable,
            H::HubOnRelay => Self::HubOnRelay,
            H::NotAdmitted => Self::NotAdmitted,
            H::RelayBusy => Self::RelayBusy,
        }
    }
}

/// Connects once to the hub of `link`, from whatever network the device is
/// on, the way [`Hub::connect`] would (through `relay` if the user chose
/// one for the machine, see [`Hub::set_relay`]), and says how it went.
/// Independent of any [`Hub`]: call [`Hub::reconnect`] after a success so
/// a connection waiting to retry uses the way just found.
#[uniffi::export]
pub async fn check_connection(
    link: String,
    relay: Option<String>,
) -> Result<ConnectionCheck, HubError> {
    let mut link: PairingLink = link.parse().map_err(|_| HubError::InvalidLink)?;
    if let Some(relay) = relay.as_deref().and_then(mphant_protocol::relay::host) {
        link.relay = Some(relay);
    }
    let checked = RUNTIME
        .spawn(async move { mphant_client::Connection::check(&link).await })
        .await
        .map_err(|e| HubError::Closed {
            message: e.to_string(),
        })?;
    Ok(match checked {
        mphant_client::check::Checked::Reached { route, control } => ConnectionCheck::Reached {
            route: route.into(),
            control,
        },
        mphant_client::check::Checked::Unreached(unreached) => ConnectionCheck::Unreached {
            hints: unreached.hints().into_iter().map(Into::into).collect(),
            direct_unanswered: unreached.direct == Some(mphant_client::check::Miss::NoHub),
            detail: unreached.detail,
        },
    })
}

/// A live connection to one machine's hub.
#[derive(uniffi::Object)]
pub struct Hub {
    client: Client,
    listeners: Listeners,
    watcher: Watcher,
    protocol: Arc<AtomicU32>,
}

impl Hub {
    /// Whether the hub knows `command`, as far as it last said.
    fn knows(&self, command: &Command) -> bool {
        command.since() <= self.protocol.load(Ordering::Relaxed)
    }

    /// What the session asks, read from its screen here: for a hub too old
    /// to read it itself.
    async fn question_read_here(&self, session: &str) -> Result<Option<Question>, HubError> {
        let screen = self
            .call(Command::Read {
                session: session.to_owned(),
                lines: QUESTION_LINES,
            })
            .await?
            .unwrap_or_default();
        Ok(mphant_protocol::question::read(&screen).map(Into::into))
    }

    async fn call(&self, command: Command) -> Result<Option<String>, HubError> {
        match self.client.call(command).await? {
            ServerMessage::Text { text, .. } => Ok(Some(text)),
            ServerMessage::Failed { message, .. } => Err(HubError::Refused { message }),
            _ => Ok(None),
        }
    }
}

#[uniffi::export]
impl Hub {
    /// Starts connecting with a pairing link (`mphant://host:port/code`,
    /// possibly with `?relay=host`, or with the relay only) and keeps
    /// reconnecting until the object is released. Store the link in the
    /// platform's secure storage; it is a credential.
    #[uniffi::constructor]
    pub fn connect(link: String, observer: Arc<dyn HubObserver>) -> Result<Arc<Self>, HubError> {
        let link: PairingLink = link.parse().map_err(|_| HubError::InvalidLink)?;
        let _runtime = RUNTIME.enter();
        let listeners = Listeners::default();
        let watcher = Watcher::default();
        let protocol = Arc::new(AtomicU32::new(0));
        let bridge = Bridge {
            observer,
            listeners: listeners.clone(),
            watcher: watcher.clone(),
            protocol: protocol.clone(),
        };
        Ok(Arc::new(Self {
            client: Client::start(link, Arc::new(bridge)),
            listeners,
            watcher,
            protocol,
        }))
    }

    /// Retries a failed connection now instead of after the backoff, e.g.
    /// when the device's network came back. While connected through the
    /// relay, tries the direct address and moves over when it answers and
    /// no call is on; otherwise does nothing while connected.
    pub fn reconnect(&self) {
        self.client.reconnect();
    }

    /// How the hub is reached right now. Read it again when the status
    /// changes.
    pub fn route(&self) -> Route {
        self.client.route().map_or(Route::None, Into::into)
    }

    /// Reaches the hub through the relay `host` (see [`relay_host`]) from
    /// the next attempt on, instead of the one the link or the hub names;
    /// `None` goes back to those. For a hub that moved to another relay
    /// while this device could not hear it. Store the choice beside the
    /// machine and set it again after every [`Hub::connect`]. The relay
    /// only ever carries the pinned session.
    pub fn set_relay(&self, host: Option<String>) -> Result<(), HubError> {
        let host = match host {
            Some(text) => {
                Some(
                    mphant_protocol::relay::host(&text).ok_or_else(|| HubError::Refused {
                        message: format!("`{text}` is not a relay host"),
                    })?,
                )
            }
            None => None,
        };
        self.client.set_relay(host);
        Ok(())
    }

    /// Submits a prompt to the session's agent.
    pub async fn prompt(&self, session: String, text: String) -> Result<(), HubError> {
        self.call(Command::Prompt { session, text }).await?;
        Ok(())
    }

    /// Presses keys in the session's terminal, e.g. `enter`, `esc`, `1`.
    pub async fn keys(&self, session: String, keys: Vec<String>) -> Result<(), HubError> {
        self.call(Command::Keys { session, keys }).await?;
        Ok(())
    }

    /// Opens a session in herdr on the hub's machine, in `cwd`, running
    /// `harness` (`claude`, `codex`, `opencode`, `omp`, ...) or a plain
    /// shell without one, and sends `text` to its harness as the first
    /// message. Once the session is open this returns it, also when the
    /// message could not be sent, e.g. because the harness asks something
    /// first: select it, and put `text` back in its composer with
    /// `unsent`. Needs a hub of protocol 10.
    pub async fn open_session(
        &self,
        cwd: String,
        harness: Option<String>,
        text: Option<String>,
    ) -> Result<OpenedSession, HubError> {
        let text = text.filter(|_| harness.is_some());
        let whole = Command::NewSession {
            cwd: cwd.clone(),
            harness: harness.clone(),
            text: text.clone(),
        };
        // A hub that would drop the message gets it as a prompt after.
        let (command, prompt) = match self.knows(&whole) {
            true => (whole, None),
            false => (
                Command::NewSession {
                    cwd,
                    harness,
                    text: None,
                },
                text,
            ),
        };
        let (session, unsent) = match self.client.call(command).await? {
            ServerMessage::SessionOpened {
                session, unsent, ..
            } => (session, unsent),
            other => return Err(refused(other)),
        };
        let unsent = match prompt {
            Some(text) => match self.prompt(session.clone(), text).await {
                Ok(()) => None,
                Err(e) => Some(e.to_string()),
            },
            None => unsent,
        };
        Ok(OpenedSession { session, unsent })
    }

    /// What a blocked session asks, read from its terminal now: the
    /// question, and the answers it offers. `None` when it waits for
    /// nothing.
    pub async fn question(&self, session: String) -> Result<Option<Question>, HubError> {
        let command = Command::Question {
            session: session.clone(),
        };
        if !self.knows(&command) {
            return self.question_read_here(&session).await;
        }
        match self.client.call(command).await? {
            ServerMessage::Question { question, .. } => Ok(question.map(Into::into)),
            other => Err(refused(other)),
        }
    }

    /// Presses `keys` in the session's terminal if it still asks the
    /// question `seen` ([`Question::seen`]), which the hub reads again
    /// first. Otherwise nothing is pressed, and the answer is what it asks
    /// now.
    pub async fn answer(
        &self,
        session: String,
        seen: String,
        keys: Vec<String>,
    ) -> Result<Answered, HubError> {
        let command = Command::Answer {
            session: session.clone(),
            seen: seen.clone(),
            keys: keys.clone(),
        };
        if self.knows(&command) {
            return match self.client.call(command).await? {
                ServerMessage::Done { .. } => Ok(Answered::Pressed),
                ServerMessage::Question { question, .. } => Ok(Answered::Changed {
                    question: question.map(Into::into),
                }),
                other => Err(refused(other)),
            };
        }
        // An older hub cannot check; this side does, just before.
        let now = self.question_read_here(&session).await.unwrap_or(None);
        match now {
            Some(question) if question.seen == seen => {
                self.keys(session, keys).await?;
                Ok(Answered::Pressed)
            }
            question => Ok(Answered::Changed { question }),
        }
    }

    /// Opens a shell in a new herdr pane beside the session's, in its
    /// folder, in front of herdr on the hub's machine. Needs a hub of
    /// protocol 12.
    pub async fn open_pane(&self, session: String) -> Result<(), HubError> {
        self.call(Command::OpenPane { session }).await?;
        Ok(())
    }

    /// One folder of the session's working folder, `path` relative to it
    /// (empty for the folder itself). What git ignores is left out. Needs a
    /// hub of protocol 14.
    pub async fn files(&self, session: String, path: String) -> Result<Folder, HubError> {
        match self.client.call(Command::Files { session, path }).await? {
            ServerMessage::Files {
                path,
                entries,
                truncated,
                ..
            } => Ok(Folder {
                path,
                entries: entries.into_iter().map(Into::into).collect(),
                truncated,
            }),
            other => Err(refused(other)),
        }
    }

    /// A file of the session's working folder, `path` as in `files`.
    /// Needs a hub of protocol 14.
    pub async fn read_file(&self, session: String, path: String) -> Result<FileText, HubError> {
        match self
            .client
            .call(Command::ReadFile { session, path })
            .await?
        {
            ServerMessage::FileText {
                path, size, body, ..
            } => Ok(FileText {
                path,
                size,
                body: body.into(),
            }),
            other => Err(refused(other)),
        }
    }

    /// What changed in the session's working folder: the working tree
    /// against `HEAD` without `turn`, or during that turn. Needs a hub of
    /// protocol 14.
    pub async fn diff(&self, session: String, turn: Option<u32>) -> Result<Changes, HubError> {
        match self.client.call(Command::Diff { session, turn }).await? {
            ServerMessage::Diff { files, turns, .. } => Ok(Changes {
                files: files.into_iter().map(Into::into).collect(),
                turns: turns.into_iter().map(Into::into).collect(),
            }),
            other => Err(refused(other)),
        }
    }

    /// The last `lines` lines of the session's terminal.
    pub async fn read(&self, session: String, lines: u32) -> Result<String, HubError> {
        Ok(self
            .call(Command::Read { session, lines })
            .await?
            .unwrap_or_default())
    }

    /// Defines a bot on the hub's machine. `engine` is one of the names
    /// `engines()` lists: a harness (`opencode`, `codex`, `claude`, `kimi`,
    /// ...) or a model provider (`openai`, `anthropic`, `deepseek`, `zhipu`,
    /// `moonshot`, `ollama`, ...); a provider needs `model`. `cwd`, if
    /// given, is an existing absolute directory there. Empty `instructions`
    /// get a one-line default.
    pub async fn create_bot(
        &self,
        name: String,
        title: String,
        engine: String,
        model: Option<String>,
        cwd: Option<String>,
        instructions: String,
    ) -> Result<(), HubError> {
        self.call(Command::CreateBot {
            name,
            title,
            engine,
            model,
            cwd,
            instructions,
        })
        .await?;
        Ok(())
    }

    /// Deletes a bot's definition, memory and conversation.
    pub async fn remove_bot(&self, bot: String) -> Result<(), HubError> {
        self.call(Command::RemoveBot { bot }).await?;
        Ok(())
    }

    /// Says something to a bot. Returns once the hub has taken the message;
    /// it and the bot's reply arrive through `chat_message`. A busy bot
    /// answers it after what it is doing.
    pub async fn say(&self, bot: String, text: String) -> Result<(), HubError> {
        self.call(Command::Say { bot, text }).await?;
        Ok(())
    }

    /// The last `limit` messages of a bot's conversation, oldest first,
    /// including ones still being written. Call it when a chat is opened
    /// and again whenever the status returns to connected, then apply
    /// `chat_message` on top: a message replaces the one with its `seq`.
    pub async fn history(&self, bot: String, limit: u32) -> Result<Vec<ChatMessage>, HubError> {
        match self.client.call(Command::History { bot, limit }).await? {
            ServerMessage::History { messages, .. } => {
                Ok(messages.into_iter().map(ChatMessage::from).collect())
            }
            ServerMessage::Failed { message, .. } => Err(HubError::Refused { message }),
            _ => Ok(Vec::new()),
        }
    }

    /// The last `limit` messages of a session's conversation, oldest first,
    /// read from its harness's transcript, for a session whose `chat` is
    /// true. From then on `listener` hears what changes, until
    /// `leave_session`. On each new connection the client follows it again
    /// by itself: `listener` hears `cleared` and the conversation anew, or,
    /// when this is called again there first, the call returns it; a call
    /// after that returns the conversation as it stands, read once either
    /// way. Replace the messages with what it returns (numbers start over
    /// with each call). A message that is
    /// not `done` is a step still running, or one waiting for the user while
    /// the session's status is `blocked`: offer the terminal's answer keys
    /// then. Fails with "the hub is too old" before protocol 2.
    pub async fn follow_session(
        &self,
        session: String,
        limit: u32,
        listener: Arc<dyn SessionChatListener>,
    ) -> Result<Vec<ChatMessage>, HubError> {
        self.listeners
            .lock()
            .expect("listeners lock")
            .insert(session.clone(), listener);
        let answer = self
            .client
            .call(Command::SessionChat {
                session: session.clone(),
                limit,
            })
            .await;
        let refused = |message| {
            self.listeners
                .lock()
                .expect("listeners lock")
                .remove(&session);
            Err(HubError::Refused { message })
        };
        match answer {
            Ok(ServerMessage::SessionHistory { messages, .. }) => {
                Ok(messages.into_iter().map(ChatMessage::from).collect())
            }
            Ok(ServerMessage::Failed { message, .. }) => refused(message),
            Ok(_) => refused("unexpected answer".into()),
            Err(e) => {
                self.listeners
                    .lock()
                    .expect("listeners lock")
                    .remove(&session);
                Err(e.into())
            }
        }
    }

    /// Stops following a session's conversation.
    pub async fn leave_session(&self, session: String) -> Result<(), HubError> {
        self.listeners
            .lock()
            .expect("listeners lock")
            .remove(&session);
        self.call(Command::LeaveSessionChat { session }).await?;
        Ok(())
    }

    /// Interrupts what the bot is doing right now.
    pub async fn stop(&self, bot: String) -> Result<(), HubError> {
        self.call(Command::Stop { bot }).await?;
        Ok(())
    }

    /// Starts the bot's conversation over; `chat_cleared` follows. The bot
    /// keeps what it remembered.
    pub async fn new_chat(&self, bot: String) -> Result<(), HubError> {
        self.call(Command::NewChat { bot }).await?;
        Ok(())
    }

    /// Has the bot answer again the message that ended in a problem, for a
    /// "Try again" button: the user does not type it again. `problem` is the
    /// `seq` of the `Problem` message, or absent for the latest one. Returns
    /// the `seq` of the message being answered; `chat_answered` with it
    /// follows. While the problem is still the last message, the answer
    /// simply follows it. If more was said since, the hub first repeats the
    /// original message at the end of the conversation. A problem from a
    /// voice call has nothing to send again and is refused.
    pub async fn retry(&self, bot: String, problem: Option<u64>) -> Result<u64, HubError> {
        match self.client.call(Command::Retry { bot, problem }).await? {
            ServerMessage::Retrying { seq, .. } => Ok(seq),
            ServerMessage::Failed { message, .. } => Err(HubError::Refused { message }),
            _ => Err(HubError::Protocol {
                message: "the hub did not say what it is answering".into(),
            }),
        }
    }

    /// The technical detail the hub kept for a `Problem` message, for a
    /// "Details" view: the error as the hub saw it, with keys and tokens
    /// removed. `problem` is the message's `seq`, or absent for the latest.
    /// Never shown by default; a hub that kept nothing refuses.
    pub async fn problem_detail(
        &self,
        bot: String,
        problem: Option<u64>,
    ) -> Result<String, HubError> {
        Ok(self
            .call(Command::ProblemDetail { bot, problem })
            .await?
            .unwrap_or_default())
    }

    /// Replaces a bot's title, engine, model, working directory and
    /// instructions; pass the current values for what should stay. Its
    /// memory, routines and conversation are kept. A changed engine or model
    /// answers from the next message on and is given the conversation so
    /// far; the chat gets one line saying so (`engine_changed`).
    pub async fn edit_bot(
        &self,
        bot: String,
        title: String,
        engine: String,
        model: Option<String>,
        cwd: Option<String>,
        instructions: String,
    ) -> Result<(), HubError> {
        self.call(Command::EditBot {
            bot,
            title,
            engine,
            model,
            cwd,
            instructions,
        })
        .await?;
        Ok(())
    }

    /// The bot's instructions, for showing and editing.
    pub async fn instructions(&self, bot: String) -> Result<String, HubError> {
        Ok(self
            .call(Command::Instructions { bot })
            .await?
            .unwrap_or_default())
    }

    /// The engines a bot on this hub can have. Ask each time the list is
    /// shown: `ready` changes when a harness is installed or a key stored.
    pub async fn engines(&self) -> Result<Vec<EngineChoice>, HubError> {
        match self.client.call(Command::Engines).await? {
            ServerMessage::Engines { engines, .. } => Ok(engines
                .into_iter()
                .map(|e| EngineChoice {
                    name: e.name,
                    // A remote agent made from a device needs a model and a
                    // key as a provider does.
                    provider: e.kind != mphant_protocol::EngineKind::Harness,
                    ready: e.ready,
                    capabilities: e.capabilities.into(),
                })
                .collect()),
            ServerMessage::Failed { message, .. } => Err(HubError::Refused { message }),
            _ => Ok(Vec::new()),
        }
    }

    /// How much of each engine's usage windows is used, as the engines
    /// last recorded it on the hub's machine; only engines that recorded
    /// any. Nothing is asked of them, so it is cheap to ask again, e.g.
    /// every minute while it is shown. Needs a hub of protocol 11.
    pub async fn usage(&self) -> Result<Vec<EngineUsage>, HubError> {
        match self.client.call(Command::Usage).await? {
            ServerMessage::Usage { engines, .. } => Ok(engines
                .into_iter()
                .map(|e| EngineUsage {
                    engine: e.engine,
                    as_of: e.as_of,
                    windows: e
                        .windows
                        .into_iter()
                        .map(|w| UsageWindow {
                            minutes: w.minutes,
                            models: w.models,
                            used_percent: w.used_percent,
                            resets_at: w.resets_at,
                        })
                        .collect(),
                })
                .collect()),
            ServerMessage::Failed { message, .. } => Err(HubError::Refused { message }),
            other => Err(HubError::Refused {
                message: format!("unexpected answer: {other:?}"),
            }),
        }
    }

    /// Stores a secret in the hub's vault. A provider's API key is the
    /// secret named like the provider, e.g. `openai`. It cannot be read
    /// back; do not keep a copy.
    pub async fn set_secret(&self, name: String, secret: String) -> Result<(), HubError> {
        self.call(Command::SetSecret { name, secret }).await?;
        Ok(())
    }

    /// The speech-to-speech model this hub uses for calls, if one is
    /// chosen. Without one, calls cannot be placed.
    pub async fn voice(&self) -> Result<Option<VoiceSettings>, HubError> {
        match self.client.call(Command::Voice).await? {
            ServerMessage::Voice { voice, .. } => Ok(voice.map(|v| VoiceSettings {
                engine: v.engine,
                model: v.model,
                voice: v.voice,
            })),
            ServerMessage::Failed { message, .. } => Err(HubError::Refused { message }),
            _ => Ok(None),
        }
    }

    /// Chooses the voice model, or none. The provider's API key is the
    /// secret named like its engine; store it with `set_secret` first.
    pub async fn set_voice(&self, voice: Option<VoiceSettings>) -> Result<(), HubError> {
        let voice = voice.map(|v| mphant_protocol::VoiceSettings {
            engine: v.engine,
            model: v.model,
            voice: v.voice,
        });
        self.call(Command::SetVoice { voice }).await?;
        Ok(())
    }

    /// The hub's catalogue of connectors with where each stands, then the
    /// apps written by hand. Read-only devices may ask.
    pub async fn connectors(&self) -> Result<Vec<Connector>, HubError> {
        use mphant_protocol::ConnectorState as State;
        match self.client.call(Command::Connectors).await? {
            ServerMessage::Connectors { connectors, .. } => Ok(connectors
                .into_iter()
                .map(|c| Connector {
                    name: c.name,
                    title: c.title,
                    description: c.description,
                    kind: c.kind,
                    custom: c.custom,
                    state: match c.state {
                        State::NotAdded => ConnectorState::NotAdded,
                        State::NeedsSignIn => ConnectorState::NeedsSignIn,
                        State::Ready => ConnectorState::Ready,
                        State::Failing => ConnectorState::Failing,
                        State::Unknown => ConnectorState::Unknown,
                    },
                    problem: c.problem,
                    runs: c.runs,
                    requires: c.requires,
                    source: c.source,
                    secrets: c
                        .secrets
                        .into_iter()
                        .map(|s| ConnectorSecret {
                            key: s.key,
                            label: s.label,
                            help: s.help,
                            link: s.link,
                            optional: s.optional,
                            set: s.set,
                        })
                        .collect(),
                    oauth: c.oauth,
                    signed_in: c.signed_in,
                })
                .collect()),
            ServerMessage::Failed { message, .. } => Err(HubError::Refused { message }),
            _ => Ok(Vec::new()),
        }
    }

    /// Starts using a connector of the catalogue.
    pub async fn add_connector(&self, connector: String) -> Result<(), HubError> {
        self.call(Command::AddConnector { connector }).await?;
        Ok(())
    }

    /// Stops a connector; with `forget`, its keys and sign-in leave the
    /// vault too.
    pub async fn remove_connector(&self, connector: String, forget: bool) -> Result<(), HubError> {
        self.call(Command::RemoveConnector { connector, forget })
            .await?;
        Ok(())
    }

    /// Stores what the user typed for one of the connector's secrets. It
    /// cannot be read back; do not keep a copy.
    pub async fn set_connector_secret(
        &self,
        connector: String,
        key: String,
        secret: String,
    ) -> Result<(), HubError> {
        self.call(Command::SetConnectorSecret {
            connector,
            key,
            secret,
        })
        .await?;
        Ok(())
    }

    /// Starts signing in to a connector in a browser. Then call
    /// [`Hub::await_sign_in`] to learn how it ended.
    pub async fn sign_in(&self, connector: String) -> Result<SignIn, HubError> {
        match self.client.call(Command::SignIn { connector }).await? {
            ServerMessage::SignIn {
                url,
                code,
                redirect,
                expires,
                ..
            } => Ok(SignIn {
                url,
                code,
                redirect,
                expires,
            }),
            ServerMessage::Failed { message, .. } => Err(HubError::Refused { message }),
            _ => Err(HubError::Protocol {
                message: "the hub answered a sign-in with something else".into(),
            }),
        }
    }

    /// Hands the hub the address the browser was sent back to, for a
    /// browser that is not on the hub's machine.
    pub async fn finish_sign_in(
        &self,
        connector: String,
        redirect: String,
    ) -> Result<(), HubError> {
        self.call(Command::FinishSignIn {
            connector,
            redirect,
        })
        .await?;
        Ok(())
    }

    /// Waits until the sign-in under way ends; an error says why it did
    /// not work. Can take as long as the user takes.
    pub async fn await_sign_in(&self, connector: String) -> Result<(), HubError> {
        self.call(Command::AwaitSignIn { connector }).await?;
        Ok(())
    }

    /// Starts the connector and asks it for its tools; an error is a
    /// sentence to show. The first time may take minutes.
    pub async fn check_connector(&self, connector: String) -> Result<(), HubError> {
        self.call(Command::CheckConnector { connector }).await?;
        Ok(())
    }

    /// Chooses the connectors and apps a bot may use; `None` for all.
    pub async fn set_bot_connectors(
        &self,
        bot: String,
        connectors: Option<Vec<String>>,
    ) -> Result<(), HubError> {
        self.call(Command::SetBotConnectors { bot, connectors })
            .await?;
        Ok(())
    }

    /// The skills on the hub, by name. Read-only devices may ask. Needs a
    /// hub of protocol 16.
    pub async fn skills(&self) -> Result<Vec<SkillInfo>, HubError> {
        match self.client.call(Command::Skills).await? {
            ServerMessage::Skills { skills, .. } => {
                Ok(skills.into_iter().map(Into::into).collect())
            }
            other => Err(refused(other)),
        }
    }

    /// Chooses the skills a bot may use, by name; `None` for every one the
    /// hub has, now and later, and an empty list for none. Needs a hub of
    /// protocol 16.
    pub async fn set_bot_skills(
        &self,
        bot: String,
        skills: Option<Vec<String>>,
    ) -> Result<(), HubError> {
        self.call(Command::SetBotSkills { bot, skills }).await?;
        Ok(())
    }

    /// The roles a new bot can start from, in the hub's order. Read-only
    /// devices may ask. Needs a hub of protocol 5.
    pub async fn roles(&self) -> Result<Vec<BotRole>, HubError> {
        match self.client.call(Command::Roles).await? {
            ServerMessage::Roles { roles, .. } => Ok(roles
                .into_iter()
                .map(|r| BotRole {
                    name: r.name,
                    title: r.title,
                    summary: r.summary,
                    instructions: r.instructions,
                    connectors: r.connectors,
                    routines: r.routines.into_iter().map(Routine::from).collect(),
                    first: r.first,
                })
                .collect()),
            ServerMessage::Failed { message, .. } => Err(HubError::Refused { message }),
            _ => Ok(Vec::new()),
        }
    }

    /// Makes a bot from the role `role` and returns its name and sentences
    /// for the user to read. Everything else may be left to the hub:
    /// `name` (the role's, then `-2`, `-3`, …), `title` (the role's), the
    /// engine (what the hub's bots have, or an installed harness that asks
    /// before acting; it fails when there is none) and `routines` (all of
    /// the role's when `None`). `about` is what the user wants help with in
    /// their own words. With `start` the bot does `BotRole::first` at once;
    /// it shows in the chat. Needs a hub of protocol 5.
    #[allow(clippy::too_many_arguments)]
    pub async fn create_bot_from_role(
        &self,
        role: String,
        name: Option<String>,
        title: Option<String>,
        engine: Option<String>,
        model: Option<String>,
        about: Option<String>,
        routines: Option<Vec<String>>,
        start: bool,
    ) -> Result<CreatedBot, HubError> {
        let create = Command::CreateBotFromRole {
            role,
            name,
            title,
            engine,
            model,
            about,
            routines,
            start,
        };
        match self.client.call(create).await? {
            ServerMessage::BotCreated { bot, notes, .. } => Ok(CreatedBot { bot, notes }),
            ServerMessage::Failed { message, .. } => Err(HubError::Refused { message }),
            other => Err(HubError::Refused {
                message: format!("unexpected answer: {other:?}"),
            }),
        }
    }

    /// Starts a voice call with a bot. One call at a time per hub. Once it
    /// returns, feed the microphone to `send_call_audio` and play what
    /// `call_audio` delivers. The call ends with `end_call`, with
    /// `call_ended`, or when the hub object is released.
    pub async fn start_call(&self, bot: String) -> Result<(), HubError> {
        self.call(Command::StartCall { bot }).await?;
        Ok(())
    }

    /// Hangs up. `call_ended` is not reported for a call ended this way.
    pub async fn end_call(&self) -> Result<(), HubError> {
        self.call(Command::EndCall).await?;
        Ok(())
    }

    /// Hands over what the microphone hears: raw audio at
    /// `call_sample_rate()`, mono, 16-bit little-endian, in pieces of 20 to
    /// 100 ms, with echo cancellation applied so the bot does not hear
    /// itself. Returns at once; call it from the audio thread's handoff, not
    /// from an async context. To mute, stop calling it.
    pub fn send_call_audio(&self, audio: Vec<u8>) {
        self.client.send_audio(audio);
    }

    /// Shows the bot's open browser: `listener` gets its pictures, one at a
    /// time, the next after [`frame_seen`](Self::frame_seen), until
    /// [`leave_browser`](Self::leave_browser), until the browser closes or
    /// the connection is lost ([`BrowserListener::closed`]). One browser at
    /// a time per hub; read-only devices may watch. Fails with "the hub is
    /// too old" before protocol 9.
    pub async fn watch_browser(
        &self,
        bot: String,
        listener: Arc<dyn BrowserListener>,
    ) -> Result<(), HubError> {
        *self.watcher.lock().expect("watcher lock") = Some((bot.clone(), listener));
        let watched = self.call(Command::WatchBrowser { bot: bot.clone() }).await;
        if watched.is_err() {
            let mut watcher = self.watcher.lock().expect("watcher lock");
            if watcher.as_ref().is_some_and(|(b, _)| *b == bot) {
                *watcher = None;
            }
        }
        watched.map(|_| ())
    }

    /// Stops the pictures of the bot's browser.
    pub async fn leave_browser(&self, bot: String) -> Result<(), HubError> {
        {
            let mut watcher = self.watcher.lock().expect("watcher lock");
            if watcher.as_ref().is_some_and(|(b, _)| *b == bot) {
                *watcher = None;
            }
        }
        self.call(Command::LeaveBrowser { bot }).await?;
        Ok(())
    }

    /// The picture `seq` was shown; the next may come.
    pub async fn frame_seen(&self, bot: String, seq: u64) -> Result<(), HubError> {
        self.call(Command::FrameSeen { bot, seq }).await?;
        Ok(())
    }

    /// Takes the bot's browser over, opening it if it is closed: the bot
    /// waits until [`hand_back`](Self::hand_back), until the connection is
    /// lost, or for at most 15 minutes. For signing in to a site for the
    /// bot, typing a card number, solving a captcha. Watch it to see what
    /// you do.
    pub async fn take_over(&self, bot: String) -> Result<(), HubError> {
        self.call(Command::TakeOver { bot }).await?;
        Ok(())
    }

    /// Puts what the user does into the browser they took over.
    pub async fn browser_input(&self, bot: String, input: BrowserInput) -> Result<(), HubError> {
        self.call(Command::BrowserInput {
            bot,
            input: input.into(),
        })
        .await?;
        Ok(())
    }

    /// Gives the browser back to the bot.
    pub async fn hand_back(&self, bot: String) -> Result<(), HubError> {
        self.call(Command::HandBack { bot }).await?;
        Ok(())
    }

    /// Closes the bot's browser and deletes its profile: the sites it was
    /// signed in to forget it.
    pub async fn forget_browser(&self, bot: String) -> Result<(), HubError> {
        self.call(Command::ForgetBrowser { bot }).await?;
        Ok(())
    }

    /// Puts the bot's harness in one of its [`Bot::modes`] from its next
    /// turn on.
    pub async fn set_bot_mode(&self, bot: String, mode: String) -> Result<(), HubError> {
        self.call(Command::SetBotMode { bot, mode }).await?;
        Ok(())
    }

    /// Shows a notice on every device connected to this hub, this one
    /// included. Returns the notice's [`Notice::id`], which tells it from
    /// another device's notice with the same words; none from a hub too
    /// old to name it.
    pub async fn notify(&self, title: String, body: String) -> Result<Option<u64>, HubError> {
        notice_shown(self.client.call(Command::Notify { title, body }).await?)
    }

    /// Says the conversation with `bot` is seen on this device down to its
    /// message `seq`: it is on screen, scrolled to its end, and the app is
    /// in front. Call when that becomes true and whenever a message arrives
    /// while it stays true. Every device then hears
    /// [`HubObserver::chat_seen`], and [`HubObserver::notices_seen`] for
    /// the bot's notices so far. A hub older than protocol 4 refuses it;
    /// that refusal can be ignored.
    pub async fn seen(&self, bot: String, seq: u64) -> Result<(), HubError> {
        self.call(Command::Seen { bot, seq }).await?;
        Ok(())
    }

    /// Says the notice `notice` ([`Notice::id`]) was seen on this device:
    /// its notification was opened, or the app showed it while in front.
    /// Every device then hears [`HubObserver::notices_seen`]. Refused like
    /// [`seen`](Self::seen) by an older hub.
    pub async fn seen_notice(&self, notice: u64) -> Result<(), HubError> {
        self.call(Command::SeenNotice { notice }).await?;
        Ok(())
    }

    /// Adds a routine to a bot, replacing the one with the same name. A time
    /// of day that already passed today first runs tomorrow.
    pub async fn set_routine(&self, bot: String, routine: Routine) -> Result<(), HubError> {
        let routine = mphant_protocol::Routine {
            name: routine.name,
            what: routine.what,
            at: routine.at,
            days: routine.days,
            every: routine.every,
            report: routine.report,
            until: routine.until,
        };
        self.call(Command::SetRoutine { bot, routine }).await?;
        Ok(())
    }

    pub async fn remove_routine(&self, bot: String, routine: String) -> Result<(), HubError> {
        self.call(Command::RemoveRoutine { bot, routine }).await?;
        Ok(())
    }

    /// Answers a pending approval: `allow` lets it happen, otherwise the
    /// bot is told the user denied it.
    pub async fn decide(&self, approval: u64, allow: bool) -> Result<(), HubError> {
        self.call(Command::Decide { approval, allow }).await?;
        Ok(())
    }

    /// What the bot remembers: its `MEMORY.md`, which the bot writes and
    /// the user may read and correct. A device paired read-only can read
    /// it.
    pub async fn memory(&self, bot: String) -> Result<String, HubError> {
        Ok(self
            .call(Command::Memory { bot })
            .await?
            .unwrap_or_default())
    }

    /// Replaces what the bot remembers; at most `max_notes_bytes()` of
    /// UTF-8. A harness learns of it when its next conversation starts, a
    /// provider's model with the next message. Read it again right before
    /// editing: the bot may have added to it.
    pub async fn set_memory(&self, bot: String, text: String) -> Result<(), HubError> {
        fits(&text)?;
        self.call(Command::SetMemory { bot, text }).await?;
        Ok(())
    }

    /// What every bot on this hub is told about the user: the hub's
    /// `USER.md`.
    pub async fn user_notes(&self) -> Result<String, HubError> {
        Ok(self.call(Command::UserNotes).await?.unwrap_or_default())
    }

    /// Replaces what every bot on this hub is told about the user; at most
    /// `max_notes_bytes()` of UTF-8.
    pub async fn set_user_notes(&self, text: String) -> Result<(), HubError> {
        fits(&text)?;
        self.call(Command::SetUserNotes { text }).await?;
        Ok(())
    }

    /// Has the hub pack the bot into one zip archive of plain files and
    /// writes it to `path` on this device, replacing what is there once all
    /// of it has arrived; until then the data is in `path` + `.part`, which
    /// is removed if the export fails or is cancelled. The directory must
    /// exist and be writable. The archive is streamed in pieces of 256 KiB
    /// and never held in memory; `observer` hears after each piece. Returns
    /// the archive's size in bytes. A device paired read-only may export.
    ///
    /// The archive holds the bot's private conversation and memory: write
    /// it inside the app's own storage and let the user choose where it
    /// goes from there.
    pub async fn export_bot(
        &self,
        bot: String,
        path: String,
        observer: Arc<dyn TransferObserver>,
    ) -> Result<u64, ArchiveError> {
        let mut hub = &self.client;
        let mut progress = |done, total| observer.progress(done, total);
        Ok(mphant_client::export_bot(&mut hub, &bot, Path::new(&path), &mut progress).await?)
    }

    /// Sends the archive at `path` on this device to the hub, at most 256
    /// MiB, and has it make a bot from it. `name` renames the bot; without
    /// it the bot keeps the name in the archive. `replace` lets it take the
    /// place of a bot with that name, which is deleted: ask the user first.
    /// `observer` hears how much of the file the hub has.
    ///
    /// Pass `trust: false` first. If the outcome is `NeedsTrust`, nothing
    /// was imported: show the user its reasons, and only if they agree call
    /// again with `trust: true`.
    ///
    /// The outcome is `NameTaken` when the hub has a bot with that name and
    /// `replace` is false. Hubs before protocol 6 refuse with the sentence
    /// ``a bot named `<name>` already exists`` instead.
    pub async fn import_bot(
        &self,
        path: String,
        name: Option<String>,
        replace: bool,
        trust: bool,
        observer: Arc<dyn TransferObserver>,
    ) -> Result<ImportOutcome, ArchiveError> {
        let mut hub = &self.client;
        let mut progress = |done, total| observer.progress(done, total);
        let choices = ImportChoices {
            name,
            replace,
            trust,
        };
        let imported =
            mphant_client::import_bot(&mut hub, Path::new(&path), choices, &mut progress).await;
        Ok(match imported {
            Ok(Imported::Bot { name, notes }) => ImportOutcome::Imported { bot: name, notes },
            Ok(Imported::Untrusted { reasons }) => ImportOutcome::NeedsTrust { reasons },
            Err(TransferError::NameTaken { name, .. }) => ImportOutcome::NameTaken { name },
            Err(e) => return Err(e.into()),
        })
    }
}

/// The hub refuses more; say so before the text is sent.
fn fits(text: &str) -> Result<(), HubError> {
    if text.len() > MAX_NOTES_BYTES {
        return Err(HubError::Refused {
            message: format!("that is more than {} KiB", MAX_NOTES_BYTES / 1024),
        });
    }
    Ok(())
}

/// The most UTF-8 bytes `set_memory` and `set_user_notes` take.
#[uniffi::export]
pub fn max_notes_bytes() -> u64 {
    MAX_NOTES_BYTES as u64
}

/// Implemented by the app to follow an export or import. Called on a
/// background thread, once at the start and after each piece of 256 KiB.
#[uniffi::export(with_foreign)]
pub trait TransferObserver: Send + Sync {
    /// `done` of `total` bytes of the archive have been moved.
    fn progress(&self, done: u64, total: u64);
}

/// How `Hub::import_bot` ended when nothing failed.
#[derive(uniffi::Enum)]
pub enum ImportOutcome {
    /// The bot exists on the hub now and is in the next `bots_changed`.
    /// `notes` are sentences for the user: what the bot is, which routines
    /// it will start by itself, what it still needs before it can answer.
    Imported { bot: String, notes: Vec<String> },
    /// Nothing was imported. The archive asks for what `reasons` say, one
    /// sentence each, and only the user can vouch for that: a program to
    /// run as the bot's engine, an address to send the conversation to,
    /// files for a harness to work among. Importing again with `trust`
    /// accepts them.
    NeedsTrust { reasons: Vec<String> },
    /// Nothing was imported: the hub has a bot named `name`. Offer another
    /// name, or replacing that bot, and import again with the choice.
    NameTaken { name: String },
}

/// Why an export or import did not happen. Crosses the boundary as its
/// variant plus one message; show the message.
#[derive(Debug, uniffi::Error)]
#[uniffi(flat_error)]
pub enum ArchiveError {
    /// The connection to the hub failed or is down. Try again when the
    /// status is connected.
    Connection { message: String },
    /// The hub refused; `message` says why, e.g. that no such bot exists,
    /// that a bot with the name exists already (from hubs before protocol
    /// 6; newer ones answer `ImportOutcome::NameTaken`), or what is wrong
    /// with the archive.
    Refused { message: String },
    /// The file on this device could not be read or written.
    File { message: String },
}

impl fmt::Display for ArchiveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Connection { message } | Self::Refused { message } | Self::File { message } => {
                f.write_str(message)
            }
        }
    }
}

impl From<TransferError> for ArchiveError {
    fn from(error: TransferError) -> Self {
        match error {
            TransferError::Hub(e) => Self::Connection {
                message: e.to_string(),
            },
            TransferError::Refused(message) | TransferError::NameTaken { message, .. } => {
                Self::Refused { message }
            }
            TransferError::File(message) => Self::File { message },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approval(picture: Option<serde_json::Value>) -> mphant_protocol::Approval {
        let mut json = serde_json::json!({
            "id": 4, "bot": "shop", "title": "browser: Submit", "detail": "d",
        });
        if let Some(picture) = picture {
            json["picture"] = picture;
        }
        serde_json::from_value(json).unwrap()
    }

    #[test]
    fn approval_pictures_arrive_as_jpeg_bytes() {
        let approval = Approval::from(approval(Some(
            serde_json::json!({"jpeg": "/9j/2Q==", "width": 800, "height": 450}),
        )));
        assert_eq!(
            approval.picture,
            Some(ApprovalPicture {
                jpeg: vec![0xff, 0xd8, 0xff, 0xd9],
                width: 800,
                height: 450,
            })
        );
        assert_eq!(approval.title, "browser: Submit");
    }

    #[test]
    fn unreadable_approval_pictures_are_left_out() {
        assert_eq!(Approval::from(approval(None)).picture, None);
        for jpeg in ["not base64!", "/9j_2Q", ""] {
            let approval = Approval::from(approval(Some(
                serde_json::json!({"jpeg": jpeg, "width": 1, "height": 1}),
            )));
            assert_eq!(approval.picture, None, "{jpeg:?}");
            assert_eq!(approval.id, 4);
        }
    }

    #[test]
    fn bots_keep_their_skills_and_old_hubs_mean_all() {
        let bot = |skills: &str| -> Bot {
            serde_json::from_str::<mphant_protocol::Bot>(&format!(
                r#"{{"name":"pal","title":"Pal","engine":"opencode","model":null,"cwd":null,"busy":false,"routines":[]{skills}}}"#
            ))
            .unwrap()
            .into()
        };
        assert_eq!(bot("").skills, None);
        assert_eq!(bot(r#","skills":[]"#).skills, Some(vec![]));
        assert_eq!(
            bot(r#","skills":["inbox"]"#).skills,
            Some(vec!["inbox".to_owned()])
        );
    }

    #[test]
    fn notify_answers_with_the_notice_it_showed() {
        let done = |notice| ServerMessage::Done { id: 3, notice };
        assert_eq!(notice_shown(done(Some(17))).unwrap(), Some(17));
        // An older hub does not name it.
        assert_eq!(notice_shown(done(None)).unwrap(), None);
        let refusal = ServerMessage::Failed {
            id: 3,
            message: "no".into(),
            refusal: None,
        };
        assert!(matches!(
            notice_shown(refusal),
            Err(HubError::Refused { message }) if message == "no"
        ));
        let other = ServerMessage::Text {
            id: 3,
            text: "x".into(),
        };
        assert!(matches!(notice_shown(other), Err(HubError::Refused { .. })));
    }

    #[test]
    fn skills_keep_their_descriptions() {
        let skill = SkillInfo::from(mphant_protocol::SkillInfo {
            name: "inbox".into(),
            description: "Triage the inbox.".into(),
        });
        assert_eq!(
            skill,
            SkillInfo {
                name: "inbox".into(),
                description: "Triage the inbox.".into(),
            }
        );
    }
}
