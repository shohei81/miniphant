//! How the macOS app is worked: the mirror of `mphant_desk`, whose
//! documentation is the one to read.

use std::sync::{Arc, Mutex, MutexGuard};

use mphant_client::{StepDetail, WaitingPrompt, WantsIn};
use mphant_desk::import::{self, Computer, Import, World};
use mphant_desk::palette::TerminalColors;
use mphant_protocol::ContextUse;
use mphant_protocol::{
    AgentAccount, AgentCommand, AgentField, Choice, ChoiceKind, Conversation, DeviceKind,
    FolderEntry, InputArea, KnownFolder, NewWorktree, Page, Question, QuestionKind, Role,
    SessionStatus, SetUpStep, StepKind, Subagent, SubagentStatus, TerminalState, Typing,
};

use crate::circle::{Circle, CircleDevice, Joining, Newcomer};
use crate::palette::ColorPalette;
use crate::prompts::Unsent;
use crate::session::{Harness, StartOptions, WorkingChanges};
use crate::words;

pub type DeskAccept = mphant_desk::Accept;
pub type DeskAskCard = mphant_desk::AskCard;
pub type DeskAttachment = mphant_desk::Attachment;
pub type DeskBlock = mphant_desk::Block;
pub type DeskCardChoice = mphant_desk::CardChoice;
pub type DeskCircleAct = mphant_desk::CircleAct;
pub type DeskCircleConfirm = mphant_desk::CircleConfirm;
pub type DeskCircleRow = mphant_desk::CircleRow;
pub type DeskClick = mphant_desk::Click;
pub type DeskCode = mphant_desk::key::Code;
pub type DeskColors = mphant_desk::config::Colors;
pub type DeskCommand = mphant_desk::CommandInfo;
pub type DeskContextShown = mphant_desk::ContextShown;
pub type DeskComposer = mphant_desk::Composer;
pub type DeskConnect = mphant_desk::Connect;
pub type DeskConnectAnswer = mphant_desk::ConnectAnswer;
pub type DeskConnectState = mphant_desk::ConnectState;
pub type DeskDivider = mphant_desk::Divider;
pub type DeskEffect = mphant_desk::Effect;
pub type DeskFound = mphant_desk::Found;
pub type DeskHarnessRow = mphant_desk::HarnessRow;
pub type DeskHead = mphant_desk::Head;
pub type DeskWayBack = mphant_desk::WayBack;
pub type DeskHeld = mphant_desk::Held;
pub type DeskHint = mphant_desk::Hint;
pub type DeskMomentKey = mphant_desk::MomentKey;
pub type DeskInviteQuestion = mphant_desk::InviteQuestion;
pub type DeskInviteSheet = mphant_desk::InviteSheet;
pub type DeskInviteState = mphant_desk::InviteState;
pub type DeskInvitedMachine = mphant_desk::InvitedMachine;
pub type DeskInvitedState = mphant_desk::InvitedState;
pub type DeskKey = mphant_desk::key::Key;
pub type DeskJoinAnswer = mphant_desk::JoinAnswer;
pub type DeskLetIn = mphant_desk::LetIn;
pub type DeskLine = mphant_desk::Line;
pub type DeskLineKind = mphant_desk::LineKind;
pub type DeskListed = mphant_desk::Listed;
pub type DeskLook = mphant_desk::Look;
pub type DeskMachine = mphant_desk::Machine;
pub type DeskMessage = mphant_desk::Message;
pub type DeskMode = mphant_desk::Mode;
pub type DeskMoreTabs = mphant_desk::MoreTabs;
pub type DeskNearby = mphant_desk::Nearby;
pub type DeskOffers = mphant_desk::Offers;
pub type DeskOptions = mphant_desk::config::Options;
pub type DeskOutgoing = mphant_desk::Outgoing;
pub type DeskPageAct = mphant_desk::PageAct;
pub type DeskPageAt = mphant_desk::PageAt;
pub type DeskPageSaid = mphant_desk::PageSaid;
pub type DeskPageShown = mphant_desk::PageShown;
pub type DeskPageSpan = mphant_desk::PageSpan;
pub type DeskPageTrouble = mphant_desk::PageTrouble;
pub type DeskPaint = mphant_desk::Paint;
pub type DeskPaintedSpan = mphant_desk::Span;
pub type DeskPart = mphant_desk::Part;
pub type DeskPicker = mphant_desk::Picker;
pub type DeskPickerRow = mphant_desk::PickerRow;
pub type DeskPopup = mphant_desk::Popup;
pub type DeskPosition = mphant_desk::Position;
pub type DeskPrompt = mphant_desk::Prompt;
pub type DeskQuestionCard = mphant_desk::QuestionCard;
pub type DeskRect = mphant_desk::Rect;
pub type DeskRequestCard = mphant_desk::RequestCard;
pub type DeskResponse = mphant_desk::Response;
pub type DeskRows = mphant_desk::Rows;
pub type DeskScroll = mphant_desk::Scroll;
pub type DeskScrollKeys = mphant_desk::ScrollKeys;
pub type DeskSession = mphant_desk::SessionInfo;
pub type DeskSessionRef = mphant_desk::SessionRef;
pub type DeskSetting = mphant_desk::Setting;
pub type DeskSettingChoice = mphant_desk::SettingChoice;
pub type DeskSettingGroup = mphant_desk::SettingGroup;
pub type DeskSettingKind = mphant_desk::SettingKind;
pub type DeskSettingPage = mphant_desk::SettingPage;
pub type DeskSettingValue = mphant_desk::SettingValue;
pub type DeskSettings = mphant_desk::Settings;
pub type DeskSheet = mphant_desk::Sheet;
pub type DeskSheetAction = mphant_desk::SheetAction;
pub type DeskShown = mphant_desk::Shown;
pub type DeskSidebar = mphant_desk::Sidebar;
pub type DeskSshHost = mphant_desk::SshHost;
pub type DeskStatusLine = mphant_desk::StatusLine;
pub type DeskStep = mphant_desk::Step;
pub type DeskStripItem = mphant_desk::StripItem;
pub type DeskStripPart = mphant_desk::StripPart;
pub type DeskSwatch = mphant_desk::Swatch;
pub type DeskTab = mphant_desk::Tab;
pub type DeskTarget = mphant_desk::Target;
pub type DeskOpacity = mphant_desk::config::Opacity;
pub type DeskText = mphant_desk::Text;
pub type DeskTextLine = mphant_desk::TextLine;
pub type DeskTheme = mphant_desk::config::Theme;
pub type DeskHints = mphant_desk::config::Hints;
pub type DeskKeyboard = mphant_desk::config::Keyboard;
pub type DeskCursor = mphant_desk::config::Cursor;
pub type DeskOptionAsAlt = mphant_desk::config::OptionAsAlt;
pub type DeskThemeChoice = mphant_desk::ThemeChoice;
pub type DeskThemeFile = mphant_desk::ThemeFile;
pub type DeskImportOffer = mphant_desk::ImportOffer;
pub type DeskImportRow = mphant_desk::ImportRow;
pub type DeskImportSheet = mphant_desk::ImportSheet;
pub type DeskPlaces = mphant_desk::import::Places;
pub type DeskView = mphant_desk::View;
pub type DeskWindow = mphant_desk::Window;

/// A type of the desk that is one of the hub's in all but name: the app has
/// only the hub's.
trait Same<Hub> {
    fn hub(self) -> Hub;
    fn desk(hub: Hub) -> Self;
}

macro_rules! same {
    ($desk:ident, $hub:ident) => {
        uniffi::custom_type!($desk, $hub, {
            remote,
            lower: |desk| desk.hub(),
            try_lift: |hub| Ok(<$desk>::desk(hub)),
        });
    };
    ($desk:ident, $hub:ident, { $($variant:ident),+ }) => {
        impl Same<$hub> for $desk {
            fn hub(self) -> $hub {
                match self { $(Self::$variant => $hub::$variant),+ }
            }
            fn desk(hub: $hub) -> Self {
                match hub { $($hub::$variant => Self::$variant),+ }
            }
        }
        same!($desk, $hub);
    };
    ($desk:ident, $hub:ident, ( $($field:ident),+ )) => {
        impl Same<$hub> for $desk {
            fn hub(self) -> $hub {
                $hub { $($field: self.$field),+ }
            }
            fn desk(hub: $hub) -> Self {
                Self { $($field: hub.$field),+ }
            }
        }
        same!($desk, $hub);
    };
}

pub type DeskStatus = mphant_desk::Status;
same!(DeskStatus, SessionStatus, { Working, Blocked, Done, Idle, Unknown });

pub type DeskTyping = mphant_desk::Typing;
same!(DeskTyping, Typing, { Shell, Plain, Insert, Normal, Program });

pub type DeskStepKind = mphant_desk::StepKind;
same!(DeskStepKind, StepKind, {
    Run, Read, Edit, Search, Web, Agent, Plan, Ask, Compact, Tool
});

pub type DeskSubagentStatus = mphant_desk::SubagentStatus;
same!(DeskSubagentStatus, SubagentStatus, { Working, Done, Failed, Unknown });

pub type DeskSetUpStep = mphant_desk::SetUpStep;
same!(DeskSetUpStep, SetUpStep, { Install, SignIn });

pub type DeskDeviceKind = mphant_desk::DeviceKind;
same!(DeskDeviceKind, DeviceKind, { Phone, Tablet, Computer });

pub type DeskJoinRequest = mphant_desk::JoinRequest;
same!(DeskJoinRequest, WantsIn);

impl Same<WantsIn> for DeskJoinRequest {
    fn hub(self) -> WantsIn {
        WantsIn {
            ask: self.id,
            name: self.name,
            kind: self.kind.hub(),
            number: self.number,
            both: self.both,
            joins: self.joins,
        }
    }

    fn desk(ask: WantsIn) -> Self {
        Self {
            id: ask.ask,
            name: ask.name,
            kind: DeskDeviceKind::desk(ask.kind),
            number: ask.number,
            both: ask.both,
            joins: ask.joins,
        }
    }
}

fn circle_device(device: CircleDevice) -> mphant_desk::CircleDevice {
    mphant_desk::CircleDevice {
        id: device.id,
        name: device.name,
        kind: DeskDeviceKind::desk(device.kind),
        this: device.this,
        since: device.since,
        machine: device.machine,
    }
}

pub type DeskQuestionKind = mphant_desk::QuestionKind;
same!(DeskQuestionKind, QuestionKind, { Approval, Question });

pub type DeskChoiceKind = mphant_desk::ChoiceKind;
same!(DeskChoiceKind, ChoiceKind, { Allow, AllowMore, Deny, Pick });

pub type DeskStepDetail = mphant_desk::StepDetail;
same!(DeskStepDetail, StepDetail, (input, output, cut));

pub type DeskChanges = mphant_desk::Changes;
same!(DeskChanges, WorkingChanges, (files, added, removed));

pub type DeskAgentCommand = mphant_desk::AgentCommand;
same!(DeskAgentCommand, AgentCommand, (name, detail));

pub type DeskContextUse = mphant_desk::ContextUse;
same!(DeskContextUse, ContextUse);

impl Same<ContextUse> for DeskContextUse {
    fn hub(self) -> ContextUse {
        ContextUse {
            tokens: self.tokens,
            window: self.window,
            compact: self.compact,
        }
    }

    fn desk(context: ContextUse) -> Self {
        Self {
            percent: context.percent().map(u32::from),
            tokens: context.tokens,
            window: context.window,
            compact: context.compact,
        }
    }
}

pub type DeskListedFolder = mphant_desk::ListedFolder;
same!(DeskListedFolder, FolderEntry, (name, repo));

pub type DeskNewWorktree = mphant_desk::NewWorktree;
same!(DeskNewWorktree, NewWorktree, (branch, again));

pub type DeskConversation = mphant_desk::Conversation;
same!(
    DeskConversation,
    Conversation,
    (agent, id, title, cwd, used_at, session)
);

pub type DeskTerminalInfo = mphant_desk::TerminalInfo;
same!(DeskTerminalInfo, TerminalState);

impl Same<TerminalState> for DeskTerminalInfo {
    fn hub(self) -> TerminalState {
        let cells = |n: u32| u16::try_from(n).unwrap_or(u16::MAX);
        TerminalState {
            cols: cells(self.cols),
            rows: cells(self.rows),
            typing: self.typing.hub(),
            input: self.input.map(|area| InputArea {
                top: cells(area.top),
                bottom: cells(area.bottom),
                open: area.open,
                dialog: area.dialog,
            }),
            agent: self.agent.map(|agent| AgentField {
                text: agent.text,
                about: agent.about,
                activity: agent.activity,
            }),
            starting: self.starting,
        }
    }

    fn desk(state: TerminalState) -> Self {
        Self {
            typing: DeskTyping::desk(state.typing),
            cols: state.cols.into(),
            rows: state.rows.into(),
            input: state.input.map(|area| mphant_desk::InputArea {
                top: area.top.into(),
                bottom: area.bottom.into(),
                open: area.open,
                dialog: area.dialog,
            }),
            agent: state.agent.map(|agent| mphant_desk::AgentField {
                rest: mphant_client::context::rest(agent.about.clone()),
                text: agent.text,
                about: agent.about,
                activity: agent.activity,
            }),
            starting: state.starting,
        }
    }
}

pub type DeskQuestion = mphant_desk::Question;
same!(DeskQuestion, Question);

impl Same<Question> for DeskQuestion {
    fn hub(self) -> Question {
        let choice = |choice: mphant_desk::Choice| Choice {
            label: choice.label,
            detail: choice.detail,
            kind: choice.kind.hub(),
            keys: choice.keys,
            writes: choice.writes,
        };
        Question {
            kind: self.kind.hub(),
            title: self.title,
            text: self.text,
            code: self.code,
            cut: self.cut,
            choices: self.choices.into_iter().map(choice).collect(),
            seen: self.seen,
        }
    }

    fn desk(question: Question) -> Self {
        let choice = |choice: Choice| mphant_desk::Choice {
            label: choice.label,
            detail: choice.detail,
            kind: DeskChoiceKind::desk(choice.kind),
            keys: choice.keys,
            writes: choice.writes,
        };
        Self {
            kind: DeskQuestionKind::desk(question.kind),
            title: question.title,
            text: question.text,
            code: question.code,
            cut: question.cut,
            choices: question.choices.into_iter().map(choice).collect(),
            seen: question.seen,
        }
    }
}

/// A key's character, as a string of that one; of a longer one the first
/// counts.
pub type DeskChar = char;

uniffi::custom_type!(DeskChar, String, {
    remote,
    lower: |char| char.to_string(),
    try_lift: |text| Ok(text.chars().next().unwrap_or('\0')),
});

/// Columns of a line, in characters: from `start` up to but not including
/// `end`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct DeskSpan {
    pub start: u32,
    pub end: u32,
}

pub type DeskColumns = (u32, u32);

uniffi::custom_type!(DeskColumns, DeskSpan, {
    remote,
    lower: |span| DeskSpan { start: span.0, end: span.1 },
    try_lift: |span| Ok((span.start, span.end)),
});

/// A session of a paired machine. `machine` is the app's own id for the
/// machine, `session` the hub's for the session.
#[uniffi::remote(Record)]
pub struct DeskSessionRef {
    pub machine: String,
    pub session: String,
}

/// What a window shows.
#[uniffi::remote(Enum)]
pub enum DeskView {
    /// Nothing yet: the app says which keys start something.
    Empty,
    /// A session. As a conversation (`chat`), its messages are drawn over
    /// the part of its terminal where the agent takes input; otherwise the
    /// terminal has the whole window.
    Session { session: DeskSessionRef, chat: bool },
    /// A folder in the session's working folder; empty for that one itself.
    Files {
        session: DeskSessionRef,
        path: String,
    },
    /// A file in the session's working folder.
    File {
        session: DeskSessionRef,
        path: String,
    },
    /// What changed there: against `HEAD`, or during a turn.
    Diff {
        session: DeskSessionRef,
        turn: Option<u32>,
    },
    /// Everything the agent did in this session: the steps of its
    /// conversation alone, always unfolded, the newest last.
    Execution { session: DeskSessionRef },
    /// The commands and their keys.
    Help,
    /// The sessions of all machines, in groups by what they do.
    Overview,
    /// What may be wrong with a machine and the way to it, as
    /// [`crate::Hub::diagnose`] tells it, also of one that is not connected. The
    /// window asks for it anew every few seconds while it is on show.
    Diagnosis { machine: String },
    /// The agents that a session's agent started, as a tree.
    Subagents { session: DeskSessionRef },
    /// The conversation of one of them, by its [`Subagent::id`]: to read, not
    /// to write to. It is followed as the session `<session>/<id>`.
    Subagent { session: DeskSessionRef, id: String },
    /// A page that a program serves on the session's machine, or an HTML file of
    /// its folder, in a web view: [`DeskWindow::page`]. Where it is changes as the
    /// user goes on in it.
    Page {
        session: DeskSessionRef,
        at: DeskPageAt,
    },
}

/// Where a page is.
#[uniffi::remote(Enum)]
pub enum DeskPageAt {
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
#[uniffi::remote(Enum)]
pub enum DeskMode {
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
#[uniffi::remote(Enum)]
pub enum DeskPart {
    /// The terminal or the web view.
    Terminal,
    /// The conversation or the text.
    Reading,
    /// The app's own field under a conversation, or the question in its
    /// place.
    Composer,
}

/// A paired machine, in the order the sidebar lists them.
#[uniffi::remote(Record)]
pub struct DeskMachine {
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
    pub sessions: Vec<DeskSession>,
    /// By what the user's other devices know it
    /// ([`crate::login_machine_id`]), once the app knows.
    #[uniffi(default = None)]
    pub machine_id: Option<String>,
    /// What the user has to do before it can be connected, in a sentence; none
    /// while the app goes on trying by itself.
    #[uniffi(default = None)]
    pub needs: Option<String>,
}

#[uniffi::remote(Record)]
pub struct DeskSession {
    /// The hub's number for it.
    pub id: String,
    /// The harness; none for a shell.
    pub agent: Option<String>,
    pub name: String,
    pub title: Option<String>,
    pub cwd: Option<String>,
    pub branch: Option<String>,
    pub status: DeskStatus,
    /// Whether it can be shown as a conversation.
    pub chat: bool,
    /// Of its working tree; none outside of a repository.
    pub changes: Option<DeskChanges>,
    /// When its status changed last, in seconds since the Unix epoch.
    #[uniffi(default = None)]
    pub active_at: Option<u64>,
    /// How many agents work for it that its agent started.
    #[uniffi(default = 0)]
    pub subagents: u32,
    /// What is said in it can be gone on with once it has ended.
    #[uniffi(default = None)]
    pub conversation: Option<String>,
    /// The [`DeskModel::id`] and the effort the agent uses now, as far as its
    /// hub can tell.
    #[uniffi(default = None)]
    pub model: Option<String>,
    #[uniffi(default = None)]
    pub effort: Option<String>,
    /// It stands before the others of its machine.
    #[uniffi(default = false)]
    pub pinned: bool,
    /// Its hub made the working tree it works in, and can take it away again.
    #[uniffi(default = false)]
    pub worktree: bool,
    /// What runs in a shell now, e.g. `vim`; none at its prompt.
    #[uniffi(default = None)]
    pub program: Option<String>,
    /// How full its agent's context is, once its hub knows.
    #[uniffi(default = None)]
    pub context: Option<DeskContextUse>,
}

/// A harness as the settings list it: whether a machine has it, and what for.
#[uniffi::remote(Record)]
pub struct DeskHarnessRow {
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
    pub set_up: Option<DeskSetUpStep>,
    pub action: Option<String>,
}

/// The text of a window that shows [`DeskView::Files`], [`DeskView::File`],
/// [`DeskView::Diff`] or a shell's frozen terminal. [`DeskView::Help`] and
/// [`DeskView::Overview`] and [`DeskView::Subagents`] the desk writes itself.
#[uniffi::remote(Record)]
pub struct DeskText {
    pub lines: Vec<DeskTextLine>,
    /// The line the cursor starts on, from 0; the last one when beyond it.
    pub line: u32,
}

#[uniffi::remote(Record)]
pub struct DeskTextLine {
    /// Without a line end. A tab reaches to the next fourth cell.
    pub text: String,
    /// What stands left of the text and is no part of it, e.g. its number.
    pub gutter: String,
    pub kind: DeskLineKind,
    /// What `<CR>` and `gf` open from here.
    pub target: Option<DeskTarget>,
    /// Quiet, at the right edge, and no part of the text, e.g. a file's size.
    pub detail: String,
    /// Lines a file's changes add and remove, for its heading; not in `text`.
    pub added: Option<u32>,
    pub removed: Option<u32>,
    /// Pieces of `text` in colours of their own, from left to right.
    #[uniffi(default = [])]
    pub spans: Vec<DeskPaintedSpan>,
}

#[uniffi::remote(Enum)]
pub enum DeskLineKind {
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
#[uniffi::remote(Enum)]
pub enum DeskTarget {
    Folder {
        path: String,
    },
    /// `line` from 1.
    File {
        path: String,
        line: Option<u32>,
    },
    Session {
        session: DeskSessionRef,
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
    /// Brings the file to this computer: [`DeskEffect::Save`].
    Save {
        path: String,
    },
}

/// A piece of a conversation the cursor stands on: a message, or the steps
/// an agent took in a row. The line that stands for folded steps is
/// [`DeskBlock::summary`].
#[uniffi::remote(Record)]
pub struct DeskBlock {
    /// The number of its first message; stays the same while it grows.
    pub seq: u64,
    /// What the user said: where `{` and `}` go.
    pub user: bool,
    /// What `y` copies and `/` looks in: Markdown as written. Empty for
    /// steps, which have their own.
    pub text: String,
    /// What the agent did, in order; none for a message.
    pub steps: Vec<DeskStep>,
    /// The steps can be folded, and are at first. Not those that run, wait for
    /// an answer or are the latest of a turn that runs: they are always on show.
    pub folds: bool,
    /// How long all of the steps took, when known.
    pub took_ms: Option<u64>,
    /// The code blocks in it, for `yc`.
    pub code: Vec<String>,
    /// The files sent with it.
    pub files: Vec<DeskAttachment>,
}

/// Something an agent did.
#[uniffi::remote(Record)]
pub struct DeskStep {
    /// The number of its message; no two in a conversation have the same.
    pub seq: u64,
    pub kind: DeskStepKind,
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
    /// tells: it has a button that leads to them, [`DeskClick::Follow`].
    #[uniffi(default = [])]
    pub subagents: Vec<String>,
}

/// A result of an [`DeskEffect::Find`].
#[uniffi::remote(Record)]
pub struct DeskFound {
    pub path: String,
    /// From 1; none for a file found by its name.
    pub line: Option<u32>,
    /// The line's text.
    pub text: String,
}

/// A machine on the same network that can be asked to let this one in.
#[uniffi::remote(Record)]
pub struct DeskNearby {
    /// Its [`crate::login_machine_id`], which [`DeskEffect::Ask`] names.
    pub peer: String,
    pub name: String,
    /// Of its Miniphant.
    pub version: String,
}

/// A host of the user's SSH configuration.
#[uniffi::remote(Record)]
pub struct DeskSshHost {
    /// As the configuration names it, which [`DeskEffect::SshAdd`] gives
    /// back.
    pub name: String,
    /// Quieter: user and address.
    pub detail: String,
}

/// Something the mouse did.
#[uniffi::remote(Enum)]
pub enum DeskClick {
    /// In a window: that part gets the keyboard.
    Window {
        window: u32,
        part: DeskPart,
    },
    /// On a character of a window's text, or dragging to one: selects as in
    /// Visual mode when `extend`.
    Text {
        window: u32,
        line: u32,
        /// In characters (grapheme clusters).
        column: u32,
        extend: bool,
    },
    /// What the pointer selected in a conversation, as plain text: a selection
    /// like that of Visual mode. The app draws it for as long as
    /// [`DeskWindow::selects`].
    Select {
        window: u32,
        /// The message or step it ends in, where the cursor goes.
        seq: u64,
        text: String,
    },
    /// On a block of a conversation; `fold` when on its fold line.
    Block {
        window: u32,
        seq: u64,
        fold: bool,
    },
    /// On a step of a conversation; `open` does what `<CR>` does there: shows
    /// its input and output, then all lines when there are more, then hides
    /// them.
    Step {
        window: u32,
        seq: u64,
        open: bool,
    },
    /// On the button of a step that started subagents: shows the conversation
    /// of the one, or the list.
    Follow {
        window: u32,
        seq: u64,
    },
    /// On [`DeskWindow::subagents`]: shows the list.
    Subagents {
        window: u32,
    },
    /// On a link in a conversation to a file of the session's working
    /// folder, `path` relative to it: opens it as `gf` does in a text.
    /// `line` from 1.
    File {
        window: u32,
        path: String,
        line: Option<u32>,
    },
    /// On a character of the composer while the native field is not editing;
    /// `at` in Unicode scalar values. Selects up to there when `extend`.
    Compose {
        window: u32,
        at: u32,
        extend: bool,
    },
    /// On an offer over the composer.
    Offer {
        window: u32,
        index: u32,
    },
    /// On an answer to the question.
    Choice {
        window: u32,
        index: u32,
    },
    /// On the composer's button: sends, or stops the agent while it works
    /// and the field is empty.
    Send {
        window: u32,
    },
    /// To choose files for the message.
    Attach {
        window: u32,
    },
    /// Takes a file away from it.
    Detach {
        window: u32,
        index: u32,
    },
    /// On a file of the composer or of a message, by its path: opens it in a
    /// window beside the conversation.
    Attachment {
        window: u32,
        path: String,
    },
    /// On any other link in what a window shows. One that leads to a page of the
    /// session's machine opens here, as `gx` does it; the others go to the
    /// browser.
    Link {
        window: u32,
        link: String,
    },
    /// On [`DeskWindow::served`]: opens the page, or the list of several.
    Served {
        window: u32,
    },
    /// On [`DeskPageTrouble::start`].
    StartPage {
        window: u32,
    },
    /// On the button of a message that waits for its machine, by
    /// [`DeskOutgoing::key`]: puts it back into the composer.
    TakeBack {
        window: u32,
        key: u64,
    },
    CloseWindow {
        window: u32,
    },
    /// On the button in a window's head: splits it, side by side.
    Split {
        window: u32,
    },
    /// On [`DeskHead::back`].
    Back {
        window: u32,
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
        session: DeskSessionRef,
        split: bool,
    },
    /// On the sidebar's ground.
    Sidebar,
    /// On a row of the picker.
    Pick {
        index: u32,
    },
    /// On a choice of [`DeskPicker::strip`]: lists what it can be instead, as
    /// its key does.
    Strip {
        part: DeskStripPart,
    },
    /// The same on [`DeskComposer::strip`].
    Run {
        window: u32,
        part: DeskStripPart,
    },
    /// On [`DeskComposer::context`], while there is a
    /// [`DeskContextShown::warning`].
    Compact {
        window: u32,
    },
    /// On [`DeskWindow::notice`].
    Screen {
        window: u32,
    },
    /// On the button of a session in the sidebar that ends it.
    End {
        session: DeskSessionRef,
    },
    /// In the menu of a session: pins it, or lets it go when it is pinned.
    Pin {
        session: DeskSessionRef,
    },
    /// Beside the picker or the sheet: closes it.
    Away,
    /// On a button of the sheet.
    Sheet {
        action: DeskSheetAction,
    },
    /// On the buttons of a picker that connects ([`DeskPicker::connect`]).
    /// One that goes on counts only once it has been on show for half a
    /// second, as `<CR>` does.
    Connect {
        answer: DeskConnectAnswer,
    },
    /// On an answer to [`DeskShown::request`], with what its card said when it
    /// was drawn: when another one has taken its place meanwhile, the click
    /// was not meant for that. Counts only once the card has been on show for
    /// half a second.
    Request {
        /// [`DeskRequestCard::hub`].
        hub: String,
        /// [`DeskRequestCard::id`].
        id: u64,
        answer: DeskJoinAnswer,
    },
    /// On an answer to [`DeskShown::asks`], from 0. Counts only once the card
    /// has been on show for half a second.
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

/// What the sheet with the code can do, and its key.
#[uniffi::remote(Enum)]
pub enum DeskSheetAction {
    /// `<Esc>`, `q`; `<CR>` once a device is connected.
    Close,
    /// `<CR>` while [`DeskInviteState::Connected`] has a question: says yes to
    /// it. Counts only once the question has been on show for half a second,
    /// so that the user has seen who came.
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
    /// `1` … and `<CR>`: this answer of [`DeskSheet::End`], from 0.
    Answer { index: u32 },
}

/// What the user says to a machine that is being added.
#[uniffi::remote(Enum)]
pub enum DeskConnectAnswer {
    /// `<Esc>`.
    Stop,
    /// `<CR>`.
    Go,
    /// `b`: also lets the other machine in to this computer. Only when it
    /// asks for that, [`DeskConnectState::Digits`] says so.
    GoBothWays,
    /// `o`: only opens its sessions, where `<CR>` says that it is the user's
    /// own: with `own` of [`DeskConnectState::Digits`].
    GoOneWay,
}

/// What the user says to a machine that wants in.
#[uniffi::remote(Enum)]
pub enum DeskJoinAnswer {
    Refuse,
    Allow,
    /// Also lets this machine in to the one that asks. Only with
    /// [`DeskRequestCard::both`].
    AllowBoth,
    /// It is the user's own: [`crate::Circle::lets_in`] in place of
    /// [`crate::Hub::answer_ask`]. Only with [`DeskRequestCard::joins`].
    Own,
}

/// What the user agrees to with a machine nearby.
#[uniffi::remote(Enum)]
pub enum DeskAccept {
    /// This app opens its sessions.
    OneWay,
    /// It gets into this computer, too.
    BothWays,
    /// It is the user's own: [`crate::Asking::accept_own`].
    Own,
}

/// What came of a key, a command or a click.
#[uniffi::remote(Record)]
pub struct DeskResponse {
    /// The key did its work here, or is held until it is known whose it is
    /// ([`DeskEffect::Pass`]). Otherwise it belongs to the terminal or the
    /// native field that has the keyboard.
    pub consumed: bool,
    /// To carry out in this order.
    pub effects: Vec<DeskEffect>,
    /// Call [`Desk::timeout`] when this many milliseconds passed. Every
    /// response takes the place of the one before it: its wait counts, and
    /// none means there is nothing to wait for.
    pub wait_ms: Option<u32>,
}

#[uniffi::remote(Enum)]
pub enum DeskEffect {
    /// Hands the key events held under these numbers ([`Desk::key`]) to the
    /// terminal of this window, in this order. Right after `<Esc>` it takes
    /// the hub a moment to tell that the agent is in Normal mode; keys typed
    /// in it wait here rather than reach the wrong reader.
    Pass { window: u32, events: Vec<u64> },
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
        window: u32,
        machine: String,
        cwd: String,
        harness: Option<String>,
        /// Start the harness's text field in its Vim mode.
        vim: bool,
        /// Of those the hub lists; none for the harness's own choice.
        model: Option<String>,
        effort: Option<String>,
        /// A conversation of the harness to go on with
        /// ([`crate::session::NewSession::resume`]).
        resume: Option<String>,
        /// It gets a working tree of its own of the repository `cwd` is in
        /// ([`crate::session::NewSession::worktree`]).
        worktree: Option<DeskNewWorktree>,
        /// The number of the session that goes on as this one, which it has again
        /// where its hub can do that ([`crate::session::NewSession::was`]).
        was: Option<String>,
    },
    /// Has a running agent go on with another model or effort; what is none
    /// stays ([`crate::Hub::set_model`]). Why it does not is said with
    /// [`Desk::say`].
    SetModel {
        session: DeskSessionRef,
        model: Option<String>,
        effort: Option<String>,
    },
    /// Writes the conversation of `session` into a file on its machine, for
    /// another agent to read ([`crate::Hub::write_conversation`]), then
    /// [`Desk::took_along`] with the same `draft`.
    TakeAlong { draft: u64, session: DeskSessionRef },
    /// Lists what the harnesses of a machine kept of earlier conversations
    /// ([`crate::Hub::conversations`]), then [`Desk::set_conversations`], with
    /// none when it cannot tell.
    ListConversations { machine: String },
    /// Searches for what was said in the earlier conversations of a machine
    /// ([`crate::Hub::find_conversations`]), then
    /// [`Desk::set_found_conversations`] with the same `ask`. One that comes
    /// back after a later one is ignored.
    FindConversations {
        ask: u32,
        machine: String,
        query: String,
    },
    /// Opens a session that installs a harness or signs the user in to it
    /// ([`crate::Hub::set_up_agent`]), then [`Desk::opened`] or
    /// [`Desk::failed`] with the same `window`.
    SetUpAgent {
        window: u32,
        machine: String,
        harness: String,
        step: DeskSetUpStep,
    },
    /// Ends the session. When that is refused: [`Desk::not_ended`].
    Close(DeskSessionRef),
    /// The same, and removes the working tree its hub made for it.
    CloseAndRemove(DeskSessionRef),
    Rename {
        session: DeskSessionRef,
        name: Option<String>,
    },
    /// Pins the session, or lets it go ([`crate::Hub::pin_session`]). It is
    /// shown so once [`Desk::set_machines`] says it.
    Pin { session: DeskSessionRef, on: bool },
    /// Loads what the window shows and hands it in with [`Desk::set_text`].
    /// Also asked for again by `r`.
    Load { window: u32, view: DeskView },
    /// Puts a copy of a file on the session's machine into the downloads of this
    /// computer, shows it there and says so with [`Desk::say`]. It is not opened:
    /// an agent may have written it.
    Save {
        session: DeskSessionRef,
        path: String,
    },
    /// Tries at once to connect to this machine: the user wants something there.
    Reconnect { machine: String },
    /// Hands in a shell's text, scrollback included, with
    /// [`Desk::set_text`]; the window shows it in place of the live terminal
    /// while [`DeskWindow::frozen`]. Every row of the screen is a line, empty
    /// ones at its end too, so that nothing jumps; [`DeskText::line`] is the
    /// row of the terminal's cursor.
    Freeze { window: u32 },
    /// Scrolls the conversation of a window; the place of every other text
    /// is in [`DeskWindow::top`].
    Scroll { window: u32, by: DeskScroll },
    /// Scrolls what [`DeskWindow::question`] is about, where it is too long to
    /// be on show at once; without a window that of the card in the middle, of
    /// [`DeskShown::request`], [`DeskShown::asks`] or [`DeskSheet::End`].
    ScrollCard { window: Option<u32>, by: DeskScroll },
    /// Brings a block of the conversation into view.
    Reveal { window: u32, seq: u64 },
    /// Lists the folders in `path` of the machine, then
    /// [`Desk::set_folders`].
    ListFolders { machine: String, path: String },
    /// Looks for folders of the machine ([`crate::Hub::find_folders`]), then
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
        session: DeskSessionRef,
        /// The files' text, not their names.
        text: bool,
        query: String,
    },
    /// Sends a message, a command or attachments' paths to the agent, in
    /// place of what stands in its own field: now, or once its machine is
    /// there again ([`crate::Hub::send_prompt`]). Then at once [`Desk::sent`]
    /// with the key it goes by, and [`Desk::set_prompts`] and
    /// [`Desk::returned`] with what becomes of it.
    Send {
        session: DeskSessionRef,
        text: String,
    },
    /// Takes back a message that waits for its machine, if it has not gone out
    /// by now ([`crate::Hub::cancel_prompt`]): [`Desk::set_prompts`] tells.
    TakeBack { session: DeskSessionRef, key: u64 },
    /// Stops what the agent does now.
    Stop(DeskSessionRef),
    /// Presses keys in the session's terminal, written as the protocol
    /// writes them, e.g. `shift+tab`.
    Press {
        session: DeskSessionRef,
        keys: Vec<String>,
    },
    /// Answers the question `seen` by pressing a choice's keys.
    Answer {
        session: DeskSessionRef,
        seen: String,
        keys: Vec<String>,
        /// The user's own words, typed after the keys.
        text: Option<String>,
    },
    /// Reads what went into a step and what came out, then
    /// [`Desk::set_step_detail`].
    LoadStep { session: DeskSessionRef, seq: u64 },
    /// Asks for the subagents of a session ([`crate::Hub::subagents`]), then
    /// [`Desk::set_subagents`].
    AskSubagents(DeskSessionRef),
    /// Asks for the agent's commands, then [`Desk::set_agent_commands`].
    AskCommands(DeskSessionRef),
    /// Asks what the agent wants to know, then [`Desk::set_question`], with
    /// none when there is no question or the hub cannot say.
    AskQuestion(DeskSessionRef),
    /// Lets the user choose files, uploads them to the machine of the
    /// window's session, then [`Desk::attached`] for each, with the
    /// [`DeskComposer::draft`] the window has now.
    Attach { window: u32 },
    /// Puts text on the system's clipboard.
    Copy(String),
    /// Opens an address of the web in the browser. Whoever wrote the text it
    /// stands in chose it.
    OpenLink(String),
    /// Has the web view of a page do something, by [`DeskPageShown::number`]. There is
    /// one for each of [`DeskShown::pages`], from the first [`DeskPageAct::Load`] on.
    Page { page: u64, act: DeskPageAct },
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
    WriteTheme(DeskThemeFile),
    /// Takes the file of the theme with this name away.
    RemoveTheme(String),
    /// Looks for what other terminals are set to with [`desk_find_imports`],
    /// then [`Desk::set_imports`].
    FindImports,
    /// Lets the user choose a theme or another terminal's configuration, then
    /// [`desk_open_import`] and [`Desk::offer_import`].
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
    /// used the invitation `ticket` of `machine` ([`crate::Hub::introduce`]).
    /// Then [`Desk::introduced`].
    Introduce {
        machine: String,
        ticket: u64,
        control: bool,
        machines: Vec<String>,
    },
    /// The user says that the device that used the invitation `ticket` of
    /// `machine` is theirs: [`crate::Circle::joins`]. Then [`Desk::joined`].
    LetJoin { machine: String, ticket: u64 },
    /// The user joins the devices of another: [`crate::Circle::join`].
    Join { number: u64 },
    /// They do not: [`crate::Circle::decline`].
    DeclineJoin { number: u64 },
    /// Gives a machine to the user's other devices: [`crate::Circle::share`].
    /// Why that did not work is said with [`Desk::say`].
    Share { machine_id: String },
    /// The user keeps it to this device: [`crate::Circle::keep_here`].
    KeepHere { machine_id: String },
    /// Has the hub on this computer trust the user's devices anew:
    /// [`crate::Circle::start_over`]. Why that did not work is said with
    /// [`Desk::say`].
    StartOver,
    /// The picker *Add a machine* has opened: look for machines nearby and
    /// read the SSH configuration, then [`Desk::set_nearby`] and
    /// [`Desk::set_ssh_hosts`], again when they change.
    FindMachines,
    /// Asks a machine nearby to let this one in. Of this, `SshAdd` and
    /// `Paste` tell with [`Desk::connecting`], and in the end with
    /// [`Desk::machine_added`], each with the same `ask`.
    Ask { ask: u32, peer: String },
    /// Adds the machine of a host of the SSH configuration, or of one the
    /// user typed, such as `user@box`, without asking the user anything.
    SshAdd { ask: u32, host: String },
    /// Adds the machine a link leads to; without one, the link on the
    /// system's clipboard.
    Paste { ask: u32, link: Option<String> },
    /// The user has compared the digits, and the other side allows it:
    /// finish what `Ask` began.
    AcceptAsk { ask: u32, how: DeskAccept },
    /// Gives up adding a machine.
    CancelAdd { ask: u32 },
    /// Opens the page of the system's settings that allows the app the local
    /// network.
    NetworkSettings,
    /// Starts a terminal on `machine`, this computer, that does what
    /// `SshAdd` could not without the user, or with `install` puts Miniphant
    /// on the host first. Then [`Desk::opened`] or [`Desk::failed`] with the
    /// same `window`, and later as after `SshAdd`.
    RunInTerminal {
        ask: u32,
        window: u32,
        machine: String,
        host: String,
        install: bool,
    },
    /// Answers a [`WantsIn`].
    AnswerAsk {
        machine: String,
        id: u64,
        answer: DeskJoinAnswer,
    },
    /// Leaves the app. Sessions go on.
    Quit,
}

/// What the web view of a page is to do.
#[uniffi::remote(Enum)]
pub enum DeskPageAct {
    /// Asks the machine's page door ([`crate::PageDoor`]) for the address that leads there from this
    /// device, tells it with [`Desk::page_leads`] and loads it. When nothing
    /// answers, or it is refused: [`Desk::page_failed`]. With `again` what is on
    /// show loads anew, at the place it is scrolled to.
    Load {
        session: DeskSessionRef,
        at: DeskPageAt,
        again: bool,
    },
    Back,
    Forward,
    Scroll(DeskScroll),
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
        session: DeskSessionRef,
    },
    /// Opens what it shows in the browser, by its address on this device.
    Browse,
}

/// What a web view has now.
#[uniffi::remote(Record)]
pub struct DeskPageSaid {
    /// On this device.
    pub address: String,
    pub title: String,
    /// There is something to go back to in it, and forward.
    pub back: bool,
    pub forward: bool,
}

/// A piece of a text that leads to a page, for the apps to draw as a link.
#[uniffi::remote(Record)]
pub struct DeskPageSpan {
    /// In characters (grapheme clusters).
    pub start: u32,
    /// Up to but not including.
    pub end: u32,
    /// For [`DeskClick::Link`], or the path of a file.
    pub link: String,
}

#[uniffi::remote(Enum)]
pub enum DeskScroll {
    /// Lines of text, down when positive.
    Lines(i32),
    /// Halves of what is on show, down when positive.
    HalfPages(i32),
    Top,
    Bottom,
}

#[uniffi::remote(Record)]
pub struct DeskShown {
    pub mode: DeskMode,
    /// All of them; drawn when there are two or more, those that are
    /// [`DeskTab::shown`].
    pub tabs: Vec<DeskTab>,
    /// Those there is no room for, on both sides: how many, to draw at the
    /// ends of the others. A click goes to the nearest of them.
    pub tabs_before: DeskMoreTabs,
    pub tabs_after: DeskMoreTabs,
    /// The current tab's windows, from the top left to the bottom right; the
    /// focused one alone while it is zoomed.
    pub windows: Vec<DeskWindow>,
    pub dividers: Vec<DeskDivider>,
    pub sidebar: DeskSidebar,
    pub status: DeskStatusLine,
    pub prompt: Option<DeskPrompt>,
    pub picker: Option<DeskPicker>,
    pub sheet: Option<DeskSheet>,
    /// Another machine wants in. Drawn over everything, with no answer
    /// chosen. The answers are numbered as they stand: that it is the user's
    /// own if [`DeskRequestCard::joins`], allow, allow both ways if
    /// [`DeskRequestCard::both`], refuse. `m`, `y`, `b` and `n` do the same.
    pub request: Option<DeskRequestCard>,
    /// What the user is asked or told about their devices. Drawn over
    /// everything like the request, which comes first: it came by itself, so
    /// the keyboard stays where it is, and its keys count after a pause in
    /// typing ([`Desk::card_key`]).
    pub asks: Option<DeskAskCard>,
    /// What may follow the keys typed so far. Empty until the user
    /// hesitates ([`DeskOptions::hint_ms`]).
    pub hints: Vec<DeskHint>,
    /// The pages whose web views the app keeps, on show or not, by
    /// [`DeskPageShown::number`]: those of the tabs the user was in lately. All others
    /// go, with whatever runs in them.
    pub pages: Vec<u64>,
}

#[uniffi::remote(Record)]
pub struct DeskTab {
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
    pub held: Vec<DeskHeld>,
}

/// Tabs there is no room for.
#[uniffi::remote(Record)]
pub struct DeskMoreTabs {
    pub count: u32,
    /// A session in one of them waits for the user.
    pub waiting: bool,
}

#[uniffi::remote(Record)]
pub struct DeskHeld {
    pub window: u32,
    pub session: DeskSessionRef,
}

/// In points, from the top left of the area given to [`Desk::set_area`].
#[uniffi::remote(Record)]
pub struct DeskRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[uniffi::remote(Record)]
pub struct DeskWindow {
    pub id: u32,
    /// Of what it shows, without its head.
    pub frame: DeskRect,
    /// The line on top of it, when its tab has two windows or more.
    pub head: Option<DeskHead>,
    pub view: DeskView,
    /// It has the keyboard, unless the sidebar, the prompt or the picker
    /// does.
    pub focused: bool,
    pub part: DeskPart,
    /// A session starts here ([`DeskEffect::Start`]).
    pub starting: bool,
    /// Why there is nothing to see: the session did not start or has ended,
    /// or the text could not be loaded.
    pub problem: Option<String>,
    /// The keys in that, as in [`DeskMessage::keys`].
    pub problem_keys: Vec<DeskColumns>,
    /// The block the cursor is on in a conversation, by its `seq`.
    pub block: Option<u64>,
    /// The step of that block the cursor is on, by its `seq`; none when it is
    /// on the block itself.
    pub step: Option<u64>,
    /// Whether to draw where the cursor is in a conversation: its messages have
    /// the keyboard, or something there was just copied.
    pub marked: bool,
    /// What [`DeskClick::Select`] told of is still selected.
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
    pub cursor: Option<DeskPosition>,
    /// What was sent and is not in the conversation yet, in order: drawn at its
    /// end.
    pub outgoing: Vec<DeskOutgoing>,
    /// The field under a conversation.
    pub composer: Option<DeskComposer>,
    /// Stands in the composer's place.
    pub question: Option<DeskQuestionCard>,
    /// What the agent does, while it works.
    pub activity: Option<String>,
    /// `3 subagents at work`, below that, on a button for
    /// [`DeskClick::Subagents`]: in the conversation of their session while
    /// there are any.
    pub subagents: Option<String>,
    /// The agent whose conversation or steps it shows is at work itself: its
    /// last turn is not over.
    pub works: bool,
    /// The agent's terminal over the conversation. Only the user opens it.
    pub popup: Option<DeskPopup>,
    /// The terminal takes the size of this window: it is on show. Else it is
    /// behind the conversation, and has the size for that whatever the window's
    /// is (`unseen_size`).
    pub follows: bool,
    /// The agent shows something of its own that is not here: a line over the
    /// composer. A click on it opens that: [`DeskClick::Screen`].
    pub notice: Option<DeskMessage>,
    /// With [`DeskView::Page`].
    pub page: Option<DeskPageShown>,
    /// In a conversation: what is served for its session and not on show beside it,
    /// by its title or address. A button for [`DeskClick::Served`].
    pub served: Option<String>,
}

/// A page in a window. Its head has buttons that run `page.reload`, `page.phone`,
/// `read.quote` and `read.link`, and in a menu the others of its commands.
#[uniffi::remote(Record)]
pub struct DeskPageShown {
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
    pub trouble: Option<DeskPageTrouble>,
}

/// Why there is no page to see, and what helps. It is tried again by itself while
/// nothing answers.
#[uniffi::remote(Record)]
pub struct DeskPageTrouble {
    pub text: String,
    /// What the button says that has the agent start its program,
    /// [`DeskClick::StartPage`], and its key in symbols; empty for none.
    pub start: Option<String>,
    pub start_key: String,
    /// The same of the one that runs `page.reload`.
    pub again: String,
    pub again_key: String,
}

/// A message on its way into a conversation, drawn like one that is in it.
#[uniffi::remote(Record)]
pub struct DeskOutgoing {
    /// Tells it from the others.
    pub key: u64,
    pub text: String,
    pub files: Vec<DeskAttachment>,
    /// It is sent once its machine is connected: says so, with a button that
    /// puts it back into the composer ([`DeskClick::TakeBack`]).
    pub waits: bool,
}

/// What a window shows, in one line.
#[uniffi::remote(Record)]
pub struct DeskHead {
    pub frame: DeskRect,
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
    /// [`DeskClick::Back`]. Never cut.
    pub back: Option<DeskWayBack>,
}

/// Where `q` leads.
#[uniffi::remote(Record)]
pub struct DeskWayBack {
    /// `1 miniphant`, `changes`: to draw after a `‹`.
    pub text: String,
    /// The key that does it, in symbols; empty for none.
    pub key: String,
}

/// The app's own text field for an agent. Offsets count Unicode scalar
/// values.
#[uniffi::remote(Record)]
pub struct DeskComposer {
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
    pub selected: Option<DeskColumns>,
    /// The native field has the keyboard; else draw a block cursor.
    pub insert: bool,
    pub placeholder: String,
    /// The files that go with the message.
    pub attachments: Vec<DeskAttachment>,
    /// The agent, its model and its effort, each with what lists its others:
    /// [`DeskClick::Run`]. Empty while a message waits for the agent.
    pub strip: Vec<DeskStripItem>,
    /// What else there is to say: that a message waits, or what the agent
    /// says of its mode.
    pub about: Vec<String>,
    /// How full the agent's context is, between the two.
    #[uniffi(default = None)]
    pub context: Option<DeskContextShown>,
    /// The agent works: the button stops it while the field is empty.
    pub working: bool,
    pub offers: Option<DeskOffers>,
}

/// How full an agent's context is, as it is drawn.
#[uniffi::remote(Record)]
pub struct DeskContextShown {
    /// `42 %`, or the tokens alone: `84k`.
    pub figure: String,
    /// `84k of 200k tokens`, for who points at it.
    pub detail: String,
    /// `Context 85 % full · /compact`: it is nearly full. Takes the place of
    /// the figure where there is room for it. Either has the colour of what
    /// wants attention then, and a click on it writes the command into the
    /// composer: [`DeskClick::Compact`].
    pub warning: Option<String>,
    /// The keys that do the same, in symbols; empty for none.
    pub key: String,
}

/// The agent's commands, or sessions and files, over the composer.
#[uniffi::remote(Record)]
pub struct DeskOffers {
    pub rows: Vec<DeskPickerRow>,
    pub chosen: u32,
}

#[uniffi::remote(Record)]
pub struct DeskQuestionCard {
    /// The title of the agent that asks, and its mark.
    pub agent: String,
    pub agent_icon: String,
    pub kind: DeskQuestionKind,
    pub icon: String,
    pub title: Option<String>,
    pub text: String,
    pub code: Option<String>,
    /// Not all of what it would do is here: over the answers stands the offer to
    /// show all of it, which does what `card.dialog` does.
    #[uniffi(default = false)]
    pub cut: bool,
    /// That offer is what is chosen, and none of the answers.
    #[uniffi(default = false)]
    pub whole: bool,
    pub choices: Vec<DeskCardChoice>,
    pub chosen: u32,
    /// The user writes his own words for the chosen answer:
    /// [`DeskWindow::composer`] is the field for them, below it.
    pub writing: bool,
    /// Which question it is, for [`Desk::set_card_view`].
    #[uniffi(default = "")]
    pub ask: String,
    pub scroll_keys: DeskScrollKeys,
}

/// The keys that lead through a card too long to be on show at once
/// ([`DeskEffect::ScrollCard`]), in symbols; empty for none.
#[uniffi::remote(Record)]
pub struct DeskScrollKeys {
    pub down: String,
    pub up: String,
    /// What reads on before it gives the chosen answer, while the end of it was
    /// not on show yet: this goes before the others. Empty once it was.
    #[uniffi(default = "")]
    pub on: String,
}

#[uniffi::remote(Record)]
pub struct DeskCardChoice {
    pub label: String,
    pub detail: Option<String>,
    pub kind: DeskChoiceKind,
    /// Choosing it opens a field for the user's own words.
    pub writes: bool,
}

/// Rows of a terminal, from 0, both ends included.
#[uniffi::remote(Record)]
pub struct DeskRows {
    pub top: u32,
    pub bottom: u32,
}

#[uniffi::remote(Record)]
pub struct DeskPopup {
    /// The agent's.
    pub title: String,
    pub rows: DeskRows,
    /// It takes the whole screen.
    pub whole: bool,
}

/// A place in a text: a line, and a column in characters (grapheme
/// clusters), both from 0.
#[uniffi::remote(Record)]
pub struct DeskPosition {
    pub line: u32,
    pub column: u32,
}

#[uniffi::remote(Record)]
pub struct DeskDivider {
    pub id: u32,
    /// The windows are side by side and the line is upright.
    pub upright: bool,
    /// The line itself.
    pub frame: DeskRect,
    /// The space the windows on both sides share.
    pub area: DeskRect,
}

#[uniffi::remote(Record)]
pub struct DeskSidebar {
    pub visible: bool,
    /// It stands at the right of the windows, mirrored.
    pub right: bool,
    pub focused: bool,
    /// The session the cursor is on; the focused window's while the sidebar
    /// does not have the keyboard.
    pub cursor: Option<DeskSessionRef>,
    /// Only what matches is listed; the prompt edits it.
    pub filter: String,
    pub listed: Vec<DeskListed>,
    /// No phone is paired yet: a row that runs `device.add`.
    pub add_phone: bool,
}

/// A row of the sidebar.
#[uniffi::remote(Record)]
pub struct DeskListed {
    pub session: DeskSessionRef,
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

#[uniffi::remote(Record)]
pub struct DeskStatusLine {
    /// `NORMAL`, `INSERT`, `SEARCH`, …; [`DeskShown::mode`] tells its colour.
    pub mode: String,
    /// Of the session of the focused window, as in its [`DeskHead`].
    pub agent: Option<String>,
    pub icon: Option<String>,
    /// See [`DeskHead::machine`].
    pub machine: Option<String>,
    pub name: String,
    /// See [`DeskHead::number`].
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
    /// left out from the end, but never one that is [`DeskMomentKey::back`].
    pub moment: Vec<DeskMomentKey>,
    pub message: Option<DeskMessage>,
}

/// A key of the moment: `shown` in a cap, `text` quietly behind it.
#[uniffi::remote(Record)]
pub struct DeskMomentKey {
    /// In symbols, e.g. `⌃k`.
    pub shown: String,
    /// What it does, in a word or two.
    pub text: String,
    /// The command a click on it runs; empty for what only a key can do.
    pub command: String,
    /// It leads back, or out of a program.
    pub back: bool,
}

#[uniffi::remote(Record)]
pub struct DeskMessage {
    pub text: String,
    /// The pieces of it that are keys, to draw in caps, in order: from, and up
    /// to but not including, in characters.
    pub keys: Vec<DeskColumns>,
    pub error: bool,
    /// The command a click on it runs, which is what it offers; empty for none.
    #[uniffi(default = "")]
    pub command: String,
}

/// One line typed at the bottom, in the app's native field: a search, the
/// sidebar's filter or a session's new name.
#[uniffi::remote(Record)]
pub struct DeskPrompt {
    /// `/`, `?`, or a word such as `Name`.
    pub label: String,
    /// What the field starts with; from then on the field has the text and
    /// [`Desk::typed`] tells of it.
    pub text: String,
}

#[uniffi::remote(Record)]
pub struct DeskPicker {
    /// It is for this window, which was just split off: drawn in it, and the
    /// window goes again when nothing is chosen.
    pub window: Option<u32>,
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
    pub rows: Vec<DeskPickerRow>,
    pub chosen: u32,
    /// Results are on their way.
    pub busy: bool,
    /// Drawn before the rows, under its group like them, but quiet and not to
    /// be chosen: that machines nearby are still looked for.
    pub looking: Option<DeskPickerRow>,
    /// A machine is being added. In [`DeskConnectState::Connecting`] the field
    /// and the rows stay, with a spinner in place of the icon of the `chosen`
    /// one; every other state is drawn instead of them.
    pub connect: Option<DeskConnect>,
    /// What a new session runs, to draw below the rows; empty in every other
    /// picker.
    pub strip: Vec<DeskStripItem>,
    /// Whether it gets a working tree of its own, and on which branch, to draw
    /// below that. Empty where there can be none.
    pub tree: Vec<DeskStripItem>,
    /// Quiet, below everything else; empty for none.
    pub footnote: String,
}

/// A machine that is being added.
#[uniffi::remote(Record)]
pub struct DeskConnect {
    /// The machine's name, or `Link`.
    pub name: String,
    pub icon: String,
    pub state: DeskConnectState,
    /// In [`DeskConnectState::NeedsTerminal`] and
    /// [`DeskConnectState::NotInstalled`] the chosen of the two answers: 0
    /// goes on, 1 is *Not now*. `<CR>` takes it, `1` and `2` take theirs.
    pub chosen: u32,
}

#[uniffi::remote(Enum)]
pub enum DeskConnectState {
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
        /// The other side says that this computer is its user's own
        /// ([`crate::Asking::is_own`]). Then `<CR>` says so here, too, `o` only
        /// opens its sessions, and `both` is not on offer.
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
    Failed {
        problem: String,
    },
}

/// Something of the app's own that stands over the windows.
#[uniffi::remote(Enum)]
pub enum DeskSheet {
    /// Add a phone or a computer.
    Invite(DeskInviteSheet),
    /// Whether sessions are to end, and what becomes of their working trees. Its
    /// answers are [`DeskSheetAction::Answer`]. The last one, chosen at first,
    /// ends nothing, as [`DeskSheetAction::Close`] does.
    End(DeskAskCard),
}

/// A question in the middle of the window.
#[uniffi::remote(Record)]
pub struct DeskAskCard {
    pub title: String,
    /// The mark of an agent, or another icon.
    pub icon: String,
    pub text: Option<String>,
    /// Its answers, numbered from 1; with one there is only something to say.
    pub choices: Vec<DeskCardChoice>,
    /// The one `<CR>` takes; none until the user has chosen one.
    pub chosen: Option<u32>,
    pub scroll_keys: DeskScrollKeys,
}

/// A code to scan. What its buttons do: [`DeskSheetAction`].
#[uniffi::remote(Record)]
pub struct DeskInviteSheet {
    /// The name of the machine the code leads to.
    pub machine: String,
    pub state: DeskInviteState,
    /// The device may type and start sessions, not only watch.
    pub control: bool,
    /// The one code on show is the app's page.
    pub app: bool,
}

#[uniffi::remote(Enum)]
pub enum DeskInviteState {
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
        kind: DeskDeviceKind,
        icon: String,
        /// The one the code leads to first, then those the user gave it.
        machines: Vec<DeskInvitedMachine>,
        /// Whether it gets more than that.
        question: Option<DeskInviteQuestion>,
    },
    OutOfDate,
    /// Why there is no code, in a sentence.
    Failed {
        problem: String,
    },
}

/// Whether a device that has come is the user's, or gets the other machines.
#[uniffi::remote(Record)]
pub struct DeskInviteQuestion {
    pub title: String,
    pub text: String,
    /// What [`DeskSheetAction::Give`] and [`DeskSheetAction::NotNow`] say.
    pub yes: String,
    pub no: String,
}

#[uniffi::remote(Record)]
pub struct DeskInvitedMachine {
    pub name: String,
    pub icon: String,
    /// It is the computer the app runs on.
    pub here: bool,
    pub state: DeskInvitedState,
}

#[uniffi::remote(Enum)]
pub enum DeskInvitedState {
    /// The device has it.
    Added,
    /// It is on its way.
    Coming,
    /// It could not be reached, and needs a code of its own.
    Missed,
}

/// See [`WantsIn`].
#[uniffi::remote(Record)]
pub struct DeskRequestCard {
    /// The hub that says so, by the app's own id, and its number there, for
    /// [`DeskClick::Request`].
    pub hub: String,
    pub id: u64,
    /// Who asks.
    pub name: String,
    pub kind: DeskDeviceKind,
    pub icon: String,
    /// In two groups of three.
    pub number: String,
    /// Whether [`DeskJoinAnswer::AllowBoth`] is on offer.
    pub both: bool,
    /// Whether [`DeskJoinAnswer::Own`] is, in its place.
    pub joins: bool,
    /// The name of the machine it wants in to.
    pub machine: String,
    /// How many more wait behind it.
    pub more: u32,
    pub scroll_keys: DeskScrollKeys,
}

/// What the user can do to a machine or a device for all of their devices.
#[uniffi::remote(Enum)]
pub enum DeskCircleAct {
    /// Gives this machine to the others: [`crate::Circle::share`].
    Share { machine_id: String },
    /// Takes it from all of them: [`crate::Circle::remove_machine`].
    RemoveMachine { machine_id: String },
    /// Takes every machine from a device: [`crate::Circle::remove_device`].
    RemoveDevice { id: String },
    /// This device goes its own way: [`crate::Circle::leave`].
    Leave,
}

/// A row with a button for one of these, in the settings.
#[uniffi::remote(Record)]
pub struct DeskCircleRow {
    pub act: DeskCircleAct,
    pub icon: String,
    pub title: String,
    pub detail: String,
    /// What the button says.
    pub button: String,
    /// It ends something: [`Desk::circle_confirm`] comes first.
    pub danger: bool,
}

/// What is asked before something ends on all of the user's devices.
#[uniffi::remote(Record)]
pub struct DeskCircleConfirm {
    pub title: String,
    pub text: String,
    /// What the button says that does it.
    pub button: String,
    /// Stands over `let_in`; empty without any.
    pub let_in_title: String,
    /// The devices that came in through the one that goes, each with a switch,
    /// on for one to keep, which it is at first.
    pub let_in: Vec<DeskLetIn>,
    /// What a switch says, on at first, for the machine the device runs on; none
    /// when there is no such machine.
    pub its_machine: Option<String>,
}

#[uniffi::remote(Record)]
pub struct DeskLetIn {
    /// [`crate::CircleDevice::id`]
    pub id: String,
    pub icon: String,
    pub name: String,
    /// When, in seconds since the Unix epoch.
    pub since: Option<u64>,
}

#[uniffi::remote(Record)]
pub struct DeskPickerRow {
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
    pub status: Option<DeskStatus>,
    pub icon: Option<String>,
    /// It is the choice in force, to mark with a tick.
    pub current: bool,
    /// Drawn quietly: an agent that cannot be used yet.
    pub quiet: bool,
    /// What `<CR>` does with it first, e.g. `Sign in`.
    pub action: Option<String>,
}

/// `shown` is drawn as [`DeskPaint::Key`], `text` as [`DeskPaint::Group`] when
/// more keys follow.
#[uniffi::remote(Record)]
pub struct DeskHint {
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
#[uniffi::remote(Record)]
pub struct DeskLine {
    pub text: String,
    pub gutter: String,
    pub kind: DeskLineKind,
    /// Selected characters: from, and up to but not including.
    pub selected: Option<DeskColumns>,
    /// What the search found in it, likewise.
    pub found: Vec<DeskColumns>,
    /// In a list of files or sessions, and at the heading of a file's changes.
    pub icon: Option<String>,
    /// See [`DeskTextLine::detail`].
    pub detail: String,
    /// See [`DeskTextLine::added`].
    pub added: Option<u32>,
    pub removed: Option<u32>,
    /// See [`DeskTextLine::spans`].
    #[uniffi(default = [])]
    pub spans: Vec<DeskPaintedSpan>,
}

/// A key press. A character has the shift already in it: `A`, not shift and
/// `a`. It is the key's character on a Latin layout, whatever input method
/// is on, so the app's keys work while the user writes Japanese.
#[uniffi::remote(Record)]
pub struct DeskKey {
    pub code: DeskCode,
    pub ctrl: bool,
    pub alt: bool,
    /// Only with keys that are no characters.
    pub shift: bool,
    /// Command on a Mac, Super elsewhere.
    pub cmd: bool,
}

#[uniffi::remote(Enum)]
pub enum DeskCode {
    Char(DeskChar),
    Enter,
    Esc,
    Tab,
    Backspace,
    Delete,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    /// `F1` to `F24`.
    F(u8),
}

/// What the file says, defaults filled in, apart from the keys.
#[uniffi::remote(Record)]
pub struct DeskOptions {
    /// How long the user hesitates before the hints show, in milliseconds.
    pub hint_ms: u32,
    /// Where the keys of the moment show.
    pub hints: DeskHints,
    pub keyboard: DeskKeyboard,
    /// Whether an agent opens as a conversation.
    pub chat: bool,
    /// Whether `<Esc>` at a shell's prompt gives the keyboard to the app.
    pub shell_esc: bool,
    /// Whether a long line of a text goes on below.
    pub text_wrap: bool,
    /// Whether lines of a text have their numbers.
    pub text_numbers: bool,
    /// Whether `<C-h>`, `<C-j>`, `<C-k>` and `<C-l>` change windows from a
    /// terminal, too.
    pub window_keys: bool,
    /// Files to play, as written, `~` included.
    pub sound_waiting: Option<String>,
    pub sound_done: Option<String>,
    pub colors: DeskColors,
    pub theme: DeskTheme,
    pub opacity: DeskOpacity,
    /// How far what is behind the ground is blurred; 0 for not at all.
    pub blur: u32,
    /// The family of everything monospaced, or several with commas between
    /// them: what the first lacks is drawn with the next. None as it is usual on
    /// the system, as for the size: [`Desk::look`] has what counts.
    pub font: Option<String>,
    /// In points.
    pub font_size: Option<f64>,
    /// The sidebar stands at the right.
    pub sidebar_right: bool,
    /// The cursor of terminals where a program asks for none of its own.
    pub cursor: DeskCursor,
    /// None as the program has it.
    pub cursor_blink: Option<bool>,
    /// Which ⌥ is Alt in terminals.
    pub option_as_alt: DeskOptionAsAlt,
    /// Of a line in terminals, times what the font has.
    pub line_height: f64,
    /// Of the terminals' font, as OpenType names them: `-calt`, `ss01`, `cv02=1`.
    pub font_features: Vec<String>,
    /// How many lines above the screen a terminal keeps; none for as many as is
    /// usual with what draws it.
    pub scrollback: Option<u32>,
}

#[uniffi::remote(Enum)]
pub enum DeskCursor {
    Block,
    Bar,
    Underline,
}

#[uniffi::remote(Enum)]
pub enum DeskOptionAsAlt {
    /// As the layout of the keyboard has it: on an American one ⌥ types nothing
    /// people look for.
    Auto,
    Left,
    Right,
    Both,
    Off,
}

#[uniffi::remote(Enum)]
pub enum DeskKeyboard {
    Vim,
    /// The keys any text field knows.
    Standard,
}

#[uniffi::remote(Enum)]
pub enum DeskHints {
    Always,
    /// Only on screens one went to and comes back from.
    Away,
    Off,
}

#[uniffi::remote(Enum)]
pub enum DeskTheme {
    /// As the system is.
    System,
    Light,
    Dark,
}

/// A file that goes with a message.
#[uniffi::remote(Record)]
pub struct DeskAttachment {
    pub name: String,
    /// On the machine of the session.
    pub path: String,
    /// It can be shown as a picture.
    pub picture: bool,
    /// In bytes, when known.
    pub size: Option<u64>,
}

/// One of the choices a session starts with, or goes on with.
#[uniffi::remote(Record)]
pub struct DeskStripItem {
    pub part: DeskStripPart,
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

#[uniffi::remote(Enum)]
pub enum DeskStripPart {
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

/// A piece of a line.
#[uniffi::remote(Record)]
pub struct DeskPaintedSpan {
    /// In characters (grapheme clusters).
    pub start: u32,
    /// Up to but not including.
    pub end: u32,
    pub paint: DeskPaint,
}

/// What a piece of a line is, which decides its colour.
#[uniffi::remote(Enum)]
pub enum DeskPaint {
    /// In bold.
    Heading,
    /// Keys to press: the accent.
    Key,
    /// A family of commands: the second hue, [`ColorPalette::magenta`].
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

/// All settings that are in the file.
#[uniffi::remote(Record)]
pub struct DeskSettings {
    /// Why nothing can be changed: the file cannot be read. The page says so,
    /// with a button that runs `app.config`.
    pub broken: Option<String>,
    /// In the order the pages are listed. The apps add what is no matter of
    /// the file: a page without groups is all theirs.
    pub pages: Vec<DeskSettingPage>,
}

#[uniffi::remote(Record)]
pub struct DeskSettingPage {
    /// `general`, `agents`, `appearance`, `keys`, `notifications`, `devices`,
    /// `permissions` or `about`.
    pub id: String,
    pub title: String,
    pub icon: String,
    pub groups: Vec<DeskSettingGroup>,
}

#[uniffi::remote(Record)]
pub struct DeskSettingGroup {
    pub title: String,
    pub rows: Vec<DeskSetting>,
}

#[uniffi::remote(Record)]
pub struct DeskSetting {
    /// Its section and name in the file, e.g. `appearance.opacity`. One may
    /// stand on two pages.
    pub key: String,
    pub icon: String,
    pub title: String,
    /// What it does, in a sentence; may be empty.
    pub detail: String,
    pub kind: DeskSettingKind,
    /// What counts now, wherever it comes from.
    pub value: DeskSettingValue,
    /// The same as a person reads it, e.g. `85%`.
    pub shown: String,
    /// What it is when the file does not set it.
    pub default: DeskSettingValue,
    /// The file sets it: only then can it be reset.
    pub set: bool,
    /// What is wrong with what the file says of it.
    pub problem: Option<String>,
}

#[uniffi::remote(Enum)]
pub enum DeskSettingKind {
    Switch,
    /// One of a few.
    Choice {
        choices: Vec<DeskSettingChoice>,
    },
    Slider {
        min: f64,
        max: f64,
        step: f64,
    },
    Number {
        min: f64,
        max: f64,
        step: f64,
    },
    /// The family of a monospaced font.
    Font,
    /// Colours: moving in the list previews them.
    Theme {
        choices: Vec<DeskThemeChoice>,
    },
    /// One key, as [`written_key`] writes itself.
    Key,
    /// The path of a sound file.
    Sound,
}

#[uniffi::remote(Record)]
pub struct DeskSettingChoice {
    pub value: String,
    pub title: String,
}

#[uniffi::remote(Enum)]
pub enum DeskSettingValue {
    /// Of a sound that is not played, or a font the system chooses.
    Nothing,
    Bool(bool),
    Number(f64),
    Text(String),
}

/// Something the setting `colors` can be, with a few colours to show it by.
#[uniffi::remote(Record)]
pub struct DeskThemeChoice {
    /// As the configuration file has it.
    pub value: String,
    /// To show.
    pub name: String,
    /// None when there is only a dark one, which then counts for both.
    pub light: Option<DeskSwatch>,
    pub dark: Option<DeskSwatch>,
    /// It begins another kind of them: a line before it.
    pub apart: bool,
}

/// A file of the folder with the user's themes.
#[uniffi::remote(Record)]
pub struct DeskThemeFile {
    /// Without its `.toml`.
    pub name: String,
    pub text: String,
}

#[uniffi::remote(Record)]
pub struct DeskSwatch {
    pub background: u32,
    pub foreground: u32,
    /// Red, yellow, green, cyan, blue and magenta.
    pub hues: Vec<u32>,
}

/// A row that leads to an import.
#[uniffi::remote(Record)]
pub struct DeskImportOffer {
    /// `Import from Ghostty`.
    pub title: String,
    /// `Tokyo Night · JetBrains Mono 13`, or the names of several.
    pub detail: String,
}

/// What an import would bring, to choose from.
#[uniffi::remote(Record)]
pub struct DeskImportSheet {
    /// `Import from Ghostty`.
    pub title: String,
    /// The file or the profile it was read from.
    pub from: String,
    pub rows: Vec<DeskImportRow>,
    /// What the app has nothing like, in one line; empty for none.
    pub stays: String,
    pub button: String,
}

/// Something with a tick.
#[uniffi::remote(Record)]
pub struct DeskImportRow {
    pub id: String,
    pub icon: String,
    pub title: String,
    pub detail: String,
    pub on: bool,
    /// Of colours: the light ones and the dark ones, those there are.
    pub swatches: Vec<DeskSwatch>,
}

/// Where the terminals of this computer have their files.
#[uniffi::remote(Record)]
pub struct DeskPlaces {
    /// The user's home folder.
    pub home: String,
    /// `~/.config`, or where the user has that.
    pub config: String,
    /// `~/.local/share`, or where the user has that.
    pub data: String,
    /// What comes with the system, such as `/usr/share`.
    pub shared: Vec<String>,
    /// More folders with themes as Ghostty has them.
    pub themes: Vec<String>,
    /// It is a Mac.
    pub mac: bool,
}

/// How solid the window's ground is, up to 1, while the app is light and while
/// it is dark.
#[uniffi::remote(Record)]
pub struct DeskOpacity {
    pub light: f64,
    pub dark: f64,
}

/// How the app looks now.
#[uniffi::remote(Record)]
pub struct DeskLook {
    /// Of the terminals.
    pub colors: TerminalColors,
    /// Of everything else, legible at this opacity.
    pub palette: ColorPalette,
    pub opacity: f64,
    pub blur: u32,
    /// None for the system's monospaced one.
    pub font: Option<String>,
    pub font_size: f64,
}

/// Which colours the apps and their terminals have.
#[uniffi::remote(Enum)]
pub enum DeskColors {
    /// Miniphant's own.
    Own,
    /// A family of themes by its name: one of the user's own, or one that ships
    /// with the apps.
    Family(String),
}

/// A command, for menus, settings and the palette.
#[uniffi::remote(Record)]
pub struct DeskCommand {
    pub name: String,
    pub title: String,
    /// The keys that run it now, as Vim writes them, the first one the one
    /// to show.
    pub keys: Vec<String>,
    /// The same in symbols, to draw.
    pub shown: Vec<String>,
    pub icon: Option<String>,
}

/// The files of the folder with the user's themes; none without it.
#[uniffi::export]
pub fn desk_theme_files(folder: String) -> Vec<DeskThemeFile> {
    mphant_desk::theme_files(folder.as_ref())
}

/// Implemented by the app, and called on the thread that looks for imports.
#[uniffi::export(with_foreign)]
pub trait FontsAndKeys: Send + Sync {
    /// The family of a font that is named in another way, such as
    /// `JetBrainsMono-Regular`; none for one that is not installed.
    fn family(&self, font: String) -> Option<String>;
    /// What the key that types this character types with Shift, on the user's
    /// keyboard.
    fn shifted(&self, key: String) -> Option<String>;
}

/// What other terminals are set to.
#[derive(uniffi::Object)]
pub struct DeskImports(Vec<Import>);

/// This computer as the readers see it.
fn computer(mac: Arc<dyn FontsAndKeys>) -> impl World {
    Computer {
        gsettings: |_: &[&str]| None,
        family: {
            let mac = mac.clone();
            move |font: &str| mac.family(font.into())
        },
        shifted: move |key: char| mac.shifted(key.into())?.chars().next(),
    }
}

/// What there is on this computer. Reads files: not on the main thread.
#[uniffi::export]
pub fn desk_find_imports(places: DeskPlaces, mac: Arc<dyn FontsAndKeys>) -> Arc<DeskImports> {
    Arc::new(DeskImports(import::find(&places, &computer(mac))))
}

/// What Ghostty is set to, for [`Desk::adopt`].
#[uniffi::export]
pub fn desk_ghostty_import(places: DeskPlaces, mac: Arc<dyn FontsAndKeys>) -> Arc<DeskImports> {
    let import = import::ghostty(&places, &computer(mac));
    Arc::new(DeskImports(import.into_iter().collect()))
}

/// What a file has that the user chose, for [`Desk::offer_import`].
#[uniffi::export]
pub fn desk_open_import(
    path: String,
    places: DeskPlaces,
    mac: Arc<dyn FontsAndKeys>,
) -> Arc<DeskImports> {
    let import = import::open(&path, &places, &computer(mac));
    Arc::new(DeskImports(import.into_iter().collect()))
}

/// The state of one app window, and what changes it: see
/// [`mphant_desk::Desk`]. Call it on the main thread.
#[derive(uniffi::Object)]
pub struct Desk(Mutex<mphant_desk::Desk>);

impl Desk {
    fn desk(&self) -> MutexGuard<'_, mphant_desk::Desk> {
        self.0.lock().expect("desk lock")
    }
}

#[uniffi::export]
impl Desk {
    /// With the tabs and windows [`save`](Self::save) wrote, or one empty
    /// window.
    #[uniffi::constructor]
    pub fn new(saved: Option<String>) -> Self {
        Self(Mutex::new(mphant_desk::Desk::new(saved.as_deref())))
    }

    /// Where the configuration file is, for an editor.
    pub fn set_config_file(&self, path: String) {
        self.desk().set_config_file(&path);
    }

    /// The tabs and windows, to open with the next time.
    pub fn save(&self) -> String {
        self.desk().save()
    }

    /// Takes the user's configuration file and says, a sentence each, what
    /// in it is wrong; that keeps its default, the rest counts.
    pub fn configure(&self, toml: String) -> Vec<String> {
        self.desk().configure(&toml)
    }

    /// To be called once the configuration file was read. Where the app never ran
    /// before, the keyboard is the standard one unless the user chooses another;
    /// who has it already, or a file for it, keeps the keys he has.
    pub fn first_start(&self) -> DeskResponse {
        self.desk().first_start()
    }

    /// Takes the files of the folder with the user's own themes, and the
    /// configuration file once more, which may name one of them. Says what is
    /// wrong then.
    pub fn set_themes(&self, files: Vec<DeskThemeFile>) -> Vec<String> {
        self.desk().set_themes(&files)
    }

    /// Answers [`DeskEffect::FindImports`]; the first start may do so unasked.
    pub fn set_imports(&self, imports: Arc<DeskImports>) -> DeskResponse {
        self.desk().set_imports(imports.0.clone())
    }

    /// Answers [`DeskEffect::ReadImport`] and [`DeskEffect::ChooseImport`].
    pub fn offer_import(&self, file: String, import: Arc<DeskImports>) -> DeskResponse {
        self.desk().offer_import(&file, import.0.first().cloned())
    }

    /// Once, where the app was used while it still wore what Ghostty was set to
    /// of itself: writes that down, as far as the file leaves it open. None
    /// while the file cannot be read, which is to be tried another time.
    pub fn adopt(&self, ghostty: Arc<DeskImports>) -> Option<DeskResponse> {
        self.desk().adopt(ghostty.0.first().cloned())
    }

    /// What the first start offers beside the colours; none when no other
    /// terminal is set to anything here.
    pub fn import_offer(&self) -> Option<DeskImportOffer> {
        self.desk().import_offer()
    }

    /// Goes on from that: to the sheet, or to the list first.
    pub fn take_import_offer(&self) -> DeskResponse {
        self.desk().take_import_offer()
    }

    /// What is on the sheet that [`DeskEffect::ShowImport`] opens; none once it
    /// is done or left.
    pub fn import_sheet(&self) -> Option<DeskImportSheet> {
        self.desk().import_sheet()
    }

    /// Ticks one of the rows, or takes its tick away.
    pub fn turn_import(&self, id: String, on: bool) {
        self.desk().turn_import(&id, on);
    }

    pub fn leave_import(&self) {
        self.desk().leave_import();
    }

    /// Brings what is ticked.
    pub fn take_import(&self) -> DeskResponse {
        self.desk().take_import()
    }

    /// Where the last import came from, for the button that takes it back; none
    /// when it cannot be any more.
    pub fn import_to_undo(&self) -> Option<String> {
        self.desk().import_to_undo()
    }

    pub fn take_import_back(&self) -> DeskResponse {
        self.desk().take_import_back()
    }

    /// What counts now: the file, and over it what is tried out.
    pub fn options(&self) -> DeskOptions {
        self.desk().options().clone()
    }

    /// The font of terminals and code while the user has chosen none, and its
    /// size in points. No family for one that has no name they could choose.
    pub fn set_usual_font(&self, family: Option<String>, size: f64) {
        self.desk().set_usual_font(family, size);
    }

    /// How the app looks on a light or dark desktop. A setting `theme` that
    /// is not `system` decides which of the two that is.
    pub fn look(&self, dark: bool) -> DeskLook {
        self.desk().look(dark)
    }

    /// All settings of the file, as they are now.
    pub fn settings(&self) -> DeskSettings {
        self.desk().settings()
    }

    /// Writes one setting into the file, by its [`DeskSetting::key`]. Hand in
    /// what the file says with [`configure`](Self::configure) before, if it
    /// may have changed since. It counts at once; [`DeskEffect::WriteConfig`]
    /// has the new text. Ends a preview.
    pub fn set_setting(&self, key: String, value: DeskSettingValue) -> DeskResponse {
        self.desk().set_setting(&key, value)
    }

    /// Goes `by` steps on from what a setting is now, for `h` and `l`: `1`
    /// turns a switch on and `-1` off, choices go round. Nothing happens with
    /// a font, a key and a sound.
    pub fn step_setting(&self, key: String, by: i32) -> DeskResponse {
        self.desk().step_setting(&key, by)
    }

    /// Takes a setting out of the file, so that its default counts.
    pub fn reset_setting(&self, key: String) -> DeskResponse {
        self.desk().reset_setting(&key)
    }

    /// Tries a setting out: [`options`](Self::options) and
    /// [`look`](Self::look) are as if the file had it, until it is set or
    /// [`end_preview`](Self::end_preview).
    pub fn preview_setting(&self, key: String, value: DeskSettingValue) {
        self.desk().preview_setting(&key, value);
    }

    /// Everything is again as the file has it.
    pub fn end_preview(&self) {
        self.desk().end_preview();
    }

    /// Keys are drawn with the symbols of a Mac.
    pub fn set_symbols(&self, mac: bool) {
        self.desk().set_symbols(mac);
    }

    /// Titles and messages in Japanese rather than English.
    pub fn set_japanese(&self, japanese: bool) {
        words::speak(japanese);
        self.desk().set_japanese(japanese);
    }

    /// The space for the windows, and a character's size in the terminals,
    /// in points: a window grows and shrinks by characters.
    pub fn set_area(&self, width: f64, height: f64, cell_width: f64, cell_height: f64) {
        self.desk().set_area(width, height, cell_width, cell_height);
    }

    /// The paired machines and their sessions, whenever something in them
    /// changed. Windows whose session has ended show what was there before,
    /// or become empty; texts of a machine that has just connected are asked
    /// for.
    pub fn set_machines(&self, machines: Vec<DeskMachine>) -> DeskResponse {
        self.desk().set_machines(machines)
    }

    /// What the machine's hub says ([`crate::Hub::start_options`]).
    pub fn set_start_options(&self, machine: String, options: StartOptions) {
        self.desk()
            .set_start_options(&machine, start_options(options));
    }

    /// Every harness Miniphant knows, as a machine has it: those that can be
    /// used first. Empty until the machine has said.
    pub fn harnesses(&self, machine: String) -> Vec<DeskHarnessRow> {
        self.desk().harnesses(&machine)
    }

    /// Answers [`DeskEffect::ListConversations`].
    pub fn set_conversations(&self, machine: String, conversations: Vec<DeskConversation>) {
        self.desk().set_conversations(&machine, conversations);
    }

    /// Answers [`DeskEffect::FindConversations`], with none when it failed.
    pub fn set_found_conversations(
        &self,
        ask: u32,
        machine: String,
        found: Option<mphant_client::FoundConversations>,
    ) {
        let found = found.map(|answer| mphant_desk::FoundConversations {
            found: answer
                .found
                .into_iter()
                .map(|one| mphant_desk::FoundConversation {
                    conversation: DeskConversation::desk(one.conversation),
                    text: one.text,
                    by_user: one.role == Role::User,
                })
                .collect(),
            truncated: answer.truncated,
        });
        self.desk().set_found_conversations(ask, &machine, found);
    }

    /// How many tabs the bar has room for, each wide enough to be read, with
    /// what stands at its ends when there are more.
    pub fn set_tabs_room(&self, count: u32) {
        self.desk().set_tabs_room(count);
    }

    /// Answers [`DeskEffect::ListFolders`]: the folders in `path`.
    pub fn set_folders(&self, machine: String, path: String, folders: Vec<DeskListedFolder>) {
        self.desk().set_folders(&machine, &path, folders);
    }

    /// Answers [`DeskEffect::FindFolders`], with none when it failed.
    pub fn set_found_folders(
        &self,
        ask: u32,
        found: Option<mphant_client::FoundFolders>,
    ) -> DeskResponse {
        let found = found.map(|found| mphant_desk::FoundFolders {
            folders: found.folders.into_iter().map(folder).collect(),
            more: found.more,
            closed: found.closed,
        });
        self.desk().set_found_folders(ask, found)
    }

    /// Answers [`DeskEffect::Find`].
    pub fn set_found(&self, ask: u32, found: Vec<DeskFound>) {
        self.desk().set_found(ask, found);
    }

    /// Where a window's text stands on the screen: the first line on show and
    /// how many whole lines fit. To be told after the window was laid out and
    /// after the wheel scrolled it; the cursor is taken along when it would
    /// leave the view. Until then a line counts as high as a terminal's.
    pub fn set_view(&self, window: u32, top: u32, rows: u32) {
        self.desk().set_view(window, top, rows);
    }

    /// Whether the end of what [`DeskWindow::question`] is about is on show, to
    /// be told whenever its card was laid out or scrolled, with its
    /// [`DeskQuestionCard::ask`]. Once it was, Return gives the chosen answer,
    /// and before it reads on. True when that changes what is drawn.
    pub fn set_card_view(&self, window: u32, ask: &str, ends: bool) -> bool {
        self.desk().set_card_view(window, ask, ends)
    }

    /// What the user said in the conversation of `session`, where the hub's own
    /// numbers name other sessions, with the numbers they have here.
    pub fn numbered(&self, session: DeskSessionRef, text: &str) -> String {
        self.desk().numbered(&session, text).into_owned()
    }

    /// What the hub says of a session's terminal changed.
    pub fn set_terminal(&self, session: DeskSessionRef, info: DeskTerminalInfo) -> DeskResponse {
        self.desk().set_terminal(&session, info)
    }

    /// Answers [`DeskEffect::AskSubagents`], with none when they could not be
    /// read.
    pub fn set_subagents(
        &self,
        session: DeskSessionRef,
        subagents: Option<Vec<Subagent>>,
    ) -> DeskResponse {
        let subagents = subagents.map(|all| all.into_iter().map(subagent).collect());
        self.desk().set_subagents(&session, subagents)
    }

    /// Answers [`DeskEffect::AskCommands`].
    pub fn set_agent_commands(&self, session: DeskSessionRef, commands: Vec<DeskAgentCommand>) {
        self.desk().set_agent_commands(&session, commands);
    }

    /// Answers [`DeskEffect::AskQuestion`]; none when it waits for nothing.
    pub fn set_question(&self, session: DeskSessionRef, question: Option<DeskQuestion>) {
        self.desk().set_question(&session, question);
    }

    /// The native field of the composer changed, by typing, an input method,
    /// the mouse or a paste. Offsets count Unicode scalar values.
    pub fn written(&self, window: u32, text: String, cursor: u32) -> DeskResponse {
        self.desk().written(window, &text, cursor)
    }

    /// A file the user pasted, dropped or chose is on the hub's machine, at
    /// `path` and `size` bytes long. `draft` is the
    /// [`DeskComposer::draft`] of the window when it was: the file goes
    /// along with that message, wherever it is now.
    pub fn attached(&self, draft: u64, name: String, path: String, size: u64) {
        self.desk().attached(draft, &name, &path, size);
    }

    /// The web view of a page is led to this address of this device, which it loads
    /// next: see [`DeskPageAct::Load`].
    pub fn page_leads(&self, page: u64, address: String) {
        self.desk().page_leads(page, &address);
    }

    /// The web view of a page has this now. To be told as soon as something of the
    /// page is there, and whenever this changes.
    pub fn page_said(&self, page: u64, said: DeskPageSaid) -> DeskResponse {
        self.desk().page_said(page, said)
    }

    /// Answers [`DeskPageAct::Load`], and tells of a page that broke off while it was
    /// loaded: nothing answers there, or it is refused for this reason.
    pub fn page_failed(&self, page: u64, why: Option<String>) -> DeskResponse {
        self.desk().page_failed(page, why.as_deref())
    }

    /// The web view is to go to a link that is not where its page is, `by_user` when
    /// he has just clicked or typed something: it is not to go there itself.
    pub fn page_goes(&self, page: u64, link: String, by_user: bool) -> DeskResponse {
        self.desk().page_goes(page, &link, by_user)
    }

    /// Answers [`DeskPageAct::Find`].
    pub fn page_found(&self, page: u64, found: bool) {
        self.desk().page_found(page, found);
    }

    /// Answers [`DeskPageAct::Tell`] with what is selected in the page.
    pub fn page_quoted(&self, draft: u64, quote: String) {
        self.desk().page_quoted(draft, &quote);
    }

    /// Answers [`DeskEffect::AskPages`], with none when the machine could not say.
    pub fn set_pages(&self, machine: String, session: Option<String>, pages: Vec<Page>) {
        self.desk().set_pages(&machine, session.as_deref(), pages);
    }

    /// Answers [`DeskEffect::TakeAlong`] with where the conversation is.
    pub fn took_along(&self, draft: u64, path: String) {
        self.desk().took_along(draft, &path);
    }

    /// The [`DeskEffect::Send`] to this session that was carried out just now
    /// goes by this key.
    pub fn sent(&self, session: DeskSessionRef, key: u64) {
        self.desk().sent(&session, key);
    }

    /// What [`crate::PromptListener::waiting`] says of a session.
    pub fn set_prompts(
        &self,
        session: DeskSessionRef,
        prompts: Vec<WaitingPrompt>,
    ) -> DeskResponse {
        let prompts: Vec<_> = prompts.iter().map(|one| (one.key, one.sent)).collect();
        self.desk().set_prompts(&session, &prompts)
    }

    /// What [`crate::PromptListener::returned`] says of a session, and of an
    /// [`DeskEffect::Send`] that got no key: the messages are in the composer
    /// again. No reason when only the app let go of the connection they waited
    /// for.
    pub fn returned(
        &self,
        session: DeskSessionRef,
        keys: Vec<u64>,
        why: Option<Unsent>,
    ) -> DeskResponse {
        let why = why.map(|why| match why {
            Unsent::Refused { reason } => mphant_desk::Unsent::Refused { reason },
            Unsent::Late => mphant_desk::Unsent::Late,
            Unsent::Unknown => mphant_desk::Unsent::Unknown,
        });
        self.desk().returned(&session, &keys, why)
    }

    /// Answers [`DeskEffect::Load`] and [`DeskEffect::Freeze`]. A window that
    /// got another view since has another number too, so that this comes to
    /// nothing then.
    pub fn set_text(&self, window: u32, text: DeskText) -> DeskResponse {
        self.desk().set_text(window, text)
    }

    /// The conversation of a session, whichever windows show it. The first
    /// `same` blocks are as they were handed in last, `blocks` all that
    /// follow: of a long conversation only the end changes.
    pub fn set_blocks(
        &self,
        session: DeskSessionRef,
        same: u32,
        blocks: Vec<DeskBlock>,
    ) -> DeskResponse {
        self.desk().set_blocks(&session, same, blocks)
    }

    /// What went into a step and came out, as [`DeskEffect::LoadStep`] asked;
    /// none when
    /// it could not be read.
    pub fn set_step_detail(
        &self,
        session: DeskSessionRef,
        seq: u64,
        detail: Option<DeskStepDetail>,
    ) {
        self.desk().set_step_detail(&session, seq, detail);
    }

    /// The input and output to draw below an opened step.
    pub fn step_detail(&self, session: DeskSessionRef, seq: u64) -> Option<DeskStepDetail> {
        self.desk().step_detail(&session, seq).cloned()
    }

    /// The block in the middle of the window's conversation, after the user
    /// or [`DeskEffect::Scroll`] scrolled it: the cursor follows.
    pub fn scrolled(&self, window: u32, seq: u64) {
        self.desk().scrolled(window, seq);
    }

    /// Answers [`DeskEffect::Start`]: the window shows the session now.
    pub fn opened(&self, window: u32, session: DeskSessionRef) {
        self.desk().opened(window, session);
    }

    /// The same when it did not start, and when what
    /// [`DeskEffect::Load`] asked for could not be loaded.
    pub fn failed(&self, window: u32, problem: String) -> DeskResponse {
        self.desk().failed(window, &problem)
    }

    /// Something for the agent of `session` was refused, `problem` says why: a
    /// model, keys or an answer.
    pub fn agent_refused(&self, session: DeskSessionRef, problem: String) {
        self.desk().agent_refused(&session, &problem);
    }

    /// An [`DeskEffect::Close`] or [`DeskEffect::CloseAndRemove`] was refused:
    /// the session goes on.
    pub fn not_ended(&self, session: DeskSessionRef, problem: String) {
        self.desk().not_ended(&session, &problem);
    }

    /// Answers [`DeskEffect::Invite`]; `until` in seconds since the Unix
    /// epoch.
    pub fn invited(
        &self,
        ask: u32,
        machine: String,
        ticket: u64,
        link: String,
        until: u64,
    ) -> DeskResponse {
        self.desk().invited(ask, &machine, ticket, &link, until)
    }

    /// The same when there is no invitation.
    pub fn invite_failed(&self, ask: u32, problem: String) {
        self.desk().invite_failed(ask, &problem);
    }

    /// A device was added to a machine, with the invitation `ticket` when it
    /// was one: for every one the hub tells of, also a second one with the
    /// same ticket. `newcomer` is what [`crate::Circle::asks`] says for the
    /// ticket; `known`, that the device is one of [`crate::Circle::devices`].
    pub fn device_added(
        &self,
        machine: String,
        name: String,
        kind: DeskDeviceKind,
        ticket: Option<u64>,
        newcomer: Option<Newcomer>,
        known: bool,
    ) -> DeskResponse {
        let newcomer = newcomer.map(|newcomer| mphant_desk::Newcomer {
            name: newcomer.name,
            kind: DeskDeviceKind::desk(newcomer.kind),
            machines: newcomer.machines,
        });
        let mut desk = self.desk();
        desk.device_added(&machine, &name, kind, ticket, newcomer, known)
    }

    /// Answers [`DeskEffect::LetJoin`], with the reason when it did not work:
    /// the user is asked again.
    pub fn joined(&self, machine: String, ticket: u64, problem: Option<String>) {
        self.desk().joined(&machine, ticket, problem.as_deref());
    }

    /// The user's devices are others now, or what this one can give them: after
    /// [`Circle::new`] and at every [`crate::CircleSink::changed`]. `machine_ids`
    /// are the machines of this app ([`crate::login_machine_id`]).
    pub fn set_circle(&self, circle: Arc<Circle>, machine_ids: Vec<String>) -> DeskResponse {
        let machines = circle.machines().into_iter();
        let offers = machine_ids.into_iter().filter_map(|machine_id| {
            let first = circle.sharing(machine_id.clone())?.first;
            Some(mphant_desk::Offer { machine_id, first })
        });
        let known = mphant_desk::Circle {
            devices: circle.devices().into_iter().map(circle_device).collect(),
            machines: machines
                .map(|machine| mphant_desk::CircleMachine {
                    machine_id: machine.machine_id,
                    name: machine.name,
                })
                .collect(),
            offers: offers.collect(),
        };
        self.desk().set_circle(known)
    }

    /// [`crate::CircleSink::asks_to_join`]
    pub fn asks_to_join(&self, join: Joining) -> DeskResponse {
        self.desk().asks_to_join(mphant_desk::Joining {
            number: join.number,
            machine_id: join.machine_id,
            from: join.from,
            devices: join.devices,
            machines: join.machines,
            our_devices: join.our_devices,
            our_machines: join.our_machines,
        })
    }

    /// [`crate::CircleSink::came`], once the app has the machine under this
    /// name: says so.
    pub fn came(&self, name: String, by: Option<String>) {
        self.desk().came(&name, by.as_deref());
    }

    /// [`crate::CircleSink::gone`], once the app has dropped the machines it
    /// had under these names: says so.
    pub fn gone(&self, names: Vec<String>) {
        self.desk().gone(&names);
    }

    /// [`crate::CircleSink::removed`]
    pub fn removed(&self, by: Option<String>) -> DeskResponse {
        self.desk().removed(by.as_deref())
    }

    /// [`crate::CircleSink::shut_out`]
    pub fn shut_out(&self, machine_id: String, by: Option<String>) -> DeskResponse {
        self.desk().shut_out(&machine_id, by.as_deref())
    }

    /// What the settings offer for a machine of this app, by its
    /// [`crate::login_machine_id`], and for one of the user's other devices, on
    /// the page of either or of a computer that is both; with none of them, for
    /// this device.
    pub fn circle_rows(
        &self,
        machine_id: Option<String>,
        device: Option<String>,
    ) -> Vec<DeskCircleRow> {
        self.desk()
            .circle_rows(machine_id.as_deref(), device.as_deref())
    }

    /// What to ask before `act` ends something; none for what does not.
    pub fn circle_confirm(
        &self,
        act: DeskCircleAct,
        circle: Arc<Circle>,
    ) -> Option<DeskCircleConfirm> {
        let let_in = match &act {
            DeskCircleAct::RemoveDevice { id } => circle.goes_with(id.clone()),
            _ => Vec::new(),
        };
        let let_in = let_in.into_iter().map(circle_device).collect();
        self.desk().circle_confirm(&act, let_in)
    }

    /// A key while something of the app's own that the desk knows nothing of
    /// has the keyboard, such as the settings: only [`DeskShown::request`] and
    /// [`DeskShown::asks`] may take it. None when they do not.
    pub fn card_key(&self, key: DeskKey) -> Option<DeskResponse> {
        self.desk().card_key(key)
    }

    /// Answers [`DeskEffect::Introduce`] with the ids of the machines the
    /// device got.
    pub fn introduced(&self, machine: String, ticket: u64, machines: Vec<String>) {
        self.desk().introduced(&machine, ticket, &machines);
    }

    /// The system opened the app with this link: the picker shows it and waits
    /// for the user. Nothing is added by itself.
    pub fn offer_link(&self, link: String) -> DeskResponse {
        self.desk().offer_link(&link)
    }

    /// The machines on this network that can be asked, without those this
    /// app has already.
    pub fn set_nearby(&self, nearby: Vec<DeskNearby>) {
        self.desk().set_nearby(nearby);
    }

    /// The hosts of the user's SSH configuration, likewise.
    pub fn set_ssh_hosts(&self, hosts: Vec<DeskSshHost>) {
        self.desk().set_ssh_hosts(hosts);
    }

    /// How far adding a machine has got.
    pub fn connecting(&self, ask: u32, state: DeskConnectState) -> DeskResponse {
        self.desk().connecting(ask, state)
    }

    /// The machine is there, and this app has it: its
    /// [`crate::login_machine_id`], and what it is called here. With `both` it
    /// may control this computer too. Once it can be given to the user's other
    /// devices they are asked.
    pub fn machine_added(&self, ask: u32, machine_id: String, name: String, both: bool) {
        self.desk().machine_added(ask, &machine_id, &name, both);
    }

    /// The machine that wants in to `machine`, or none once it was answered
    /// elsewhere, gave up or waited too long: what
    /// [`crate::HubObserver::asked`] says.
    pub fn set_join_request(&self, machine: String, request: Option<DeskJoinRequest>) {
        self.desk().set_join_request(&machine, request);
    }

    /// Says something in the status line, e.g. that a command to the hub
    /// failed.
    pub fn say(&self, text: String, error: bool) {
        self.desk().say(&text, error);
    }

    /// A key was pressed. `event` is the app's number for it, for
    /// [`DeskEffect::Pass`]. While an input method composes, its keys are
    /// its own and do not come here.
    pub fn key(&self, key: DeskKey, event: u64) -> DeskResponse {
        self.desk().key(key, event)
    }

    /// [`DeskResponse::wait_ms`] passed without another key.
    pub fn timeout(&self) -> DeskResponse {
        self.desk().timeout()
    }

    /// The text of the native field of the prompt or the picker changed.
    pub fn typed(&self, text: String) -> DeskResponse {
        self.desk().typed(&text)
    }

    /// Runs a command by its name, for menus and buttons.
    pub fn run(&self, command: String) -> DeskResponse {
        self.desk().run(&command)
    }

    /// `device.add` from the guide in the settings: closed, the sheet leads back
    /// there with [`DeskEffect::Settings`].
    pub fn add_phone_for_guide(&self) -> DeskResponse {
        self.desk().add_phone_for_guide()
    }

    pub fn click(&self, click: DeskClick) -> DeskResponse {
        self.desk().click(click)
    }

    /// Opens a session, e.g. from a notification: goes to the window that
    /// shows it, in whichever tab, or shows it in the focused one.
    pub fn open(&self, session: DeskSessionRef) -> DeskResponse {
        self.desk().open(session)
    }

    /// Shows what may be wrong with a machine, for a button of the settings;
    /// `machine.doctor` does so for the one the user works on.
    pub fn diagnose(&self, machine: String) -> DeskResponse {
        self.desk().diagnose(&machine)
    }

    pub fn shown(&self) -> DeskShown {
        self.desk().shown()
    }

    /// `count` lines from `first` of a window's text.
    pub fn lines(&self, window: u32, first: u32, count: u32) -> Vec<DeskLine> {
        self.desk().lines(window, first, count)
    }

    /// Every command with its keys, for menus and settings.
    pub fn commands(&self) -> Vec<DeskCommand> {
        self.desk().commands()
    }
}

fn subagent(one: Subagent) -> mphant_desk::Subagent {
    mphant_desk::Subagent {
        id: one.id,
        title: one.title,
        role: one.role,
        status: DeskSubagentStatus::desk(one.status),
        step: one.step.map(|step| DeskStep {
            kind: DeskStepKind::desk(step.kind),
            title: step.title,
            target: step.target,
            ..DeskStep::default()
        }),
        started_at: one.started_at,
        ended_at: one.ended_at,
        parent: one.parent,
        chat: one.chat,
    }
}

/// What the desk needs of a hub's options: only harnesses that can be used, or
/// that the hub can make so.
fn start_options(options: StartOptions) -> mphant_desk::StartOptions {
    let mut harnesses: Vec<_> = options.harnesses.into_iter().map(harness).collect();
    harnesses.sort_by_key(|harness| harness.state != mphant_desk::HarnessState::Ready);
    mphant_desk::StartOptions {
        home: options.home,
        harnesses,
        folders: options.folders.into_iter().map(folder).collect(),
        more: options.more,
    }
}

fn folder(folder: KnownFolder) -> mphant_desk::Folder {
    mphant_desk::Folder {
        path: folder.path,
        used_at: folder.used_at,
        repo: folder.repo,
    }
}

fn harness(harness: Harness) -> mphant_desk::Harness {
    use mphant_desk::HarnessState;
    let state = match (&harness.account, harness.installed) {
        (_, false) => HarnessState::NotInstalled,
        (AgentAccount::SignedOut, true) => HarnessState::SignedOut,
        (AgentAccount::SignedIn { .. } | AgentAccount::Unknown, true) => HarnessState::Ready,
    };
    let needs = match state {
        HarnessState::Ready => None,
        HarnessState::SignedOut => Some(SetUpStep::SignIn),
        HarnessState::NotInstalled => Some(SetUpStep::Install),
    };
    mphant_desk::Harness {
        name: harness.name,
        title: harness.title,
        state,
        version: harness.version,
        resumes: harness.resumes,
        switches: harness.switches,
        account: match harness.account {
            AgentAccount::SignedIn { with } if !with.is_empty() => Some(with),
            _ => None,
        },
        models: harness
            .models
            .into_iter()
            .map(|model| mphant_desk::Model {
                id: model.id,
                title: model.title,
                detail: model.detail.unwrap_or_default(),
                efforts: model.efforts,
                effort: model.default_effort,
            })
            .collect(),
        model: harness.default_model,
        effort: harness.default_effort,
        detail: harness.detail,
        set_up: needs
            .filter(|step| harness.steps.contains(step))
            .map(DeskSetUpStep::desk),
    }
}

/// The configuration file as it is made for a user who has none.
#[uniffi::export]
pub fn config_template() -> String {
    mphant_desk::config::TEMPLATE.to_owned()
}

/// What of a text leads to a page of the session's machine, to draw as links. An
/// HTML file only where the text is code: in a sentence its name is mostly just a
/// name.
#[uniffi::export]
pub fn desk_page_spans(text: String, code: bool) -> Vec<DeskPageSpan> {
    mphant_desk::page_spans(&text, code)
}

/// Reads keys as the configuration writes them (`<C-w>v`, `super+shift+d`);
/// none for what names no key.
#[uniffi::export]
pub fn parse_keys(text: String) -> Option<Vec<DeskKey>> {
    mphant_desk::key::parse(&text)
}

/// A key as the configuration writes it, for a [`DeskSettingKind::Key`].
#[uniffi::export]
pub fn written_key(key: DeskKey) -> String {
    key.to_string()
}

/// The line that stands for folded steps, e.g.
/// `Read 2 files, ran 3 commands · 18 s`.
#[uniffi::export]
pub fn desk_steps_summary(steps: Vec<DeskStep>, took_ms: Option<u64>, japanese: bool) -> String {
    mphant_desk::steps::summary(&steps, took_ms, japanese)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desk_hears_all_the_hub_says_of_a_terminal() {
        let state = TerminalState {
            cols: 100,
            rows: 30,
            typing: Typing::Normal,
            input: Some(InputArea {
                top: 24,
                bottom: 28,
                open: true,
                dialog: false,
            }),
            agent: Some(AgentField {
                text: "draft".into(),
                about: vec!["Opus 5.6".into()],
                activity: Some("Catapulting… 2s".into()),
            }),
            starting: true,
        };
        let info = DeskTerminalInfo::desk(state.clone());
        assert_eq!(info.hub(), state);
    }

    #[test]
    fn a_question_reaches_the_desk_whole() {
        let question = Question {
            kind: QuestionKind::Approval,
            title: Some("Bash command".into()),
            text: "Run this command?".into(),
            code: Some("rm -r build".into()),
            cut: true,
            choices: vec![
                Choice {
                    label: "Yes, always".into(),
                    detail: Some("In this folder".into()),
                    kind: ChoiceKind::AllowMore,
                    keys: vec!["down".into(), "enter".into()],
                    writes: false,
                },
                Choice {
                    label: "No, and say why".into(),
                    detail: None,
                    kind: ChoiceKind::Deny,
                    keys: vec!["3".into()],
                    writes: true,
                },
            ],
            seen: "s".into(),
        };
        assert_eq!(DeskQuestion::desk(question.clone()).hub(), question);
    }
}
