//! One method per command of the protocol, whose answer the client reads for
//! the caller. Each returns the connection's error outside and the hub's
//! refusal, in its words, inside.
//!
//! The readings themselves are functions over the hub's answer, for a
//! caller that sends through a [`crate::Connection`]: each takes an
//! answer of another kind for [`Error::Protocol`].

use std::fmt;

use mphant_protocol::circle::{self, Entry, Id};
use mphant_protocol::diagnostics::Diagnostics;
use mphant_protocol::login::Address;
use mphant_protocol::{
    AgentCommand, Awake, AwakeWhen, ChatMessage, Command, Conversation, DeviceInfo, DiffTurn,
    FileBody, FileDiff, FileEntry, FolderEntry, FoundConversation, Harness, KnownFolder,
    NewSession, Page, Question, ServerMessage, SetUpStep, Subagent, TextMatch, Viewport, Why,
};

use crate::usage::UsageAnswer;
use crate::{Client, Error, Result, tunnel};

/// What sessions can be started with, from [`Client::start_options`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartOptions {
    /// The home folder of the hub's user, which `~` stands for.
    pub home: String,
    /// The harnesses the hub knows, the installed ones first.
    pub harnesses: Vec<Harness>,
    /// The folders sessions were last started in, the latest first, then
    /// those the hub knows from elsewhere, the likeliest first.
    pub folders: Vec<KnownFolder>,
    /// The harnesses are being asked now: ask again after a second.
    pub more: bool,
}

/// The folders in one of the hub's machine, from [`Client::folders`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folders {
    /// The folder listed, absolute.
    pub path: String,
    /// By name.
    pub folders: Vec<FolderEntry>,
    /// It held more than these.
    pub truncated: bool,
}

/// A session [`Client::new_session`] opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    pub session: String,
    /// Why the first message was not sent, when it was not.
    pub unsent: Option<Refusal>,
}

/// What became of [`Client::answer`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answered {
    /// The keys were pressed.
    Pressed,
    /// Nothing was pressed; the session asks this now, or nothing.
    Changed { question: Option<Question> },
}

/// One folder of a session's working folder, from [`Client::files`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    /// Relative to the working folder; empty for the folder itself.
    pub path: String,
    /// Folders first, then files, each by name.
    pub entries: Vec<FileEntry>,
    /// It held more than these.
    pub truncated: bool,
}

/// A file of a session's working folder, from [`Client::read_file`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileText {
    pub path: String,
    /// In bytes.
    pub size: u64,
    pub body: FileBody,
}

/// The folders [`Client::find_folders`] found, the best first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FoundFolders {
    pub folders: Vec<KnownFolder>,
    /// The machine still looks: ask again after a moment.
    pub more: bool,
    /// Where it did not look, absolute, as macOS would ask the user first.
    pub closed: Vec<String>,
}

/// The files [`Client::find_files`] found, the best first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundFiles {
    /// Relative to the working folder.
    pub files: Vec<String>,
    /// There are more.
    pub truncated: bool,
}

/// The lines [`Client::find_text`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundText {
    pub matches: Vec<TextMatch>,
    /// There are more.
    pub truncated: bool,
}

/// The conversations [`Client::find_conversations`] found, the one used last
/// first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundConversations {
    pub found: Vec<FoundConversation>,
    /// There are more, or there may be: the time was up.
    pub truncated: bool,
}

/// What went into a step of an agent and what came out, from
/// [`Client::step_detail`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepDetail {
    /// The command, or the arguments as a person reads them; a patch for an
    /// edit.
    pub input: String,
    /// None while the step runs, or when the transcript has none.
    pub output: Option<String>,
    /// `output` is only the end of it.
    pub cut: bool,
}

/// The changes [`Client::diff`] was asked for, and the turns there are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Changes {
    pub files: Vec<FileDiff>,
    /// Oldest first.
    pub turns: Vec<DiffTurn>,
}

/// A code that pairs one device, from [`Client::invite`].
#[derive(Clone, PartialEq, Eq)]
pub struct Invited {
    /// Names it to [`Client::close_invite`], and when it was used
    /// ([`crate::DeviceAdded::ticket`]).
    pub ticket: u64,
    /// For a QR code, or to paste on the other device
    /// ([`mphant_protocol::login::Invitation`]). Whoever has it can pair a
    /// device.
    pub link: String,
    /// When it is out of date, in seconds since the Unix epoch.
    pub until: u64,
}

impl std::fmt::Debug for Invited {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Invited({}, until {})", self.ticket, self.until)
    }
}

/// What a hub knows of the user's devices, as far as it tells this one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubBook {
    pub entries: Vec<Entry>,
    /// It trusts this device as one of them.
    pub member: bool,
    /// This device may have it trust its own.
    pub may_share: bool,
    /// Where it is found from other machines, when it is.
    pub address: Option<Address>,
    /// By what this device is out there, if it is.
    pub gone: Option<Entry>,
    /// The app of that machine is out there until its user starts over.
    pub out: bool,
}

impl HubBook {
    pub(crate) fn read(message: ServerMessage) -> Option<Self> {
        match message {
            ServerMessage::Book {
                entries,
                member,
                may_share,
                address,
                gone,
                out,
                ..
            } => Some(Self {
                entries,
                member,
                may_share,
                address: address.filter(Address::valid),
                gone,
                out,
            }),
            _ => None,
        }
    }
}

/// Why something was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// In a sentence in English.
    pub message: String,
    /// Its kind, from a hub that names it.
    pub why: Option<Why>,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl From<String> for Refusal {
    fn from(message: String) -> Self {
        Self { message, why: None }
    }
}

impl From<&str> for Refusal {
    fn from(message: &str) -> Self {
        message.to_owned().into()
    }
}

/// What the hub answered: the reading, or its refusal; the
/// error outside is the connection's, or [`Error::Protocol`] for an answer
/// of another kind.
pub type Reply<T> = Result<std::result::Result<T, Refusal>>;

/// The answer to a command that a hub of this `protocol` does not know yet,
/// in its place: it would take the command for a broken connection and end it.
/// So also for what it would only not see in one it knows.
pub(crate) fn too_old(protocol: u32, command: &Command) -> Option<ServerMessage> {
    let since = match command {
        Command::Pages { .. } => tunnel::SINCE,
        Command::Awake { .. } | Command::FindFolders { .. } => 23,
        Command::Diagnostics => 21,
        Command::Conversations { .. }
        | Command::SetModel { .. }
        | Command::WriteConversation { .. } => 19,
        // It would do the rest, and leave this out.
        Command::NewSession(NewSession {
            worktree: Some(_), ..
        })
        | Command::CloseSession {
            remove_worktree: true,
            ..
        } => 21,
        Command::Book { .. } | Command::Trust { .. } | Command::Distrust => circle::SINCE,
        Command::PinSession { .. } => 20,
        Command::FindConversations { .. } => 21,
        Command::Subagents { .. } => 21,
        _ => return None,
    };
    (protocol < since).then(|| ServerMessage::Failed {
        id: 0,
        message: Error::Outdated.to_string(),
        why: Some(Why::Outdated),
    })
}

impl Client {
    /// What sessions can be started with on the hub's machine.
    pub async fn start_options(&self) -> Reply<StartOptions> {
        start_options(self.call(Command::StartOptions).await?)
    }

    /// The folders in `path`, an absolute folder of the hub's machine or `~`.
    pub async fn folders(&self, path: String) -> Reply<Folders> {
        folders(self.call(Command::Folders { path }).await?)
    }

    /// Folders below the home folder, for a new session, by letters of their
    /// names: see [`Command::FindFolders`].
    pub async fn find_folders(&self, query: String, limit: u32) -> Reply<FoundFolders> {
        let command = Command::FindFolders { query, limit };
        found_folders(self.call(command).await?)
    }

    /// Opens a session: see [`Command::NewSession`].
    pub async fn new_session(&self, new: NewSession) -> Reply<Opened> {
        opened(self.call(Command::NewSession(new)).await?)
    }

    /// Opens a session that installs a harness or signs in to it: see
    /// [`Command::SetUpAgent`].
    pub async fn set_up_agent(
        &self,
        harness: String,
        step: SetUpStep,
        viewport: Option<Viewport>,
    ) -> Reply<Opened> {
        let command = Command::SetUpAgent {
            harness,
            step,
            viewport,
        };
        opened(self.call(command).await?)
    }

    /// What the harnesses on the hub's machine kept of earlier conversations:
    /// see [`Command::Conversations`].
    pub async fn conversations(&self, limit: u32) -> Reply<Vec<Conversation>> {
        conversations(self.call(Command::Conversations { limit }).await?)
    }

    /// Those of the earlier conversations in which `query` was said: see
    /// [`Command::FindConversations`].
    pub async fn find_conversations(&self, query: String, limit: u32) -> Reply<FoundConversations> {
        let command = Command::FindConversations { query, limit };
        found_conversations(self.call(command).await?)
    }

    /// Has the session's agent go on with another model or effort: see
    /// [`Command::SetModel`].
    pub async fn set_model(
        &self,
        session: String,
        model: Option<String>,
        effort: Option<String>,
    ) -> Reply<()> {
        let command = Command::SetModel {
            session,
            model,
            effort,
        };
        done(self.call(command).await?)
    }

    /// Writes the session's conversation into a file on the hub's machine,
    /// for another agent to read, and returns where that is: see
    /// [`Command::WriteConversation`].
    pub async fn write_conversation(&self, session: String) -> Reply<String> {
        uploaded(self.call(Command::WriteConversation { session }).await?)
    }

    /// Ends the session: its terminal and every program in it, and with
    /// `remove_worktree` the working tree the hub made for it: see
    /// [`Command::CloseSession`].
    pub async fn close_session(&self, session: String, remove_worktree: bool) -> Reply<()> {
        let command = Command::CloseSession {
            session,
            remove_worktree,
        };
        done(self.call(command).await?)
    }

    /// Gives the session a name, or takes it back.
    pub async fn rename_session(&self, session: String, name: Option<String>) -> Reply<()> {
        done(self.call(Command::RenameSession { session, name }).await?)
    }

    /// Pins the session, on every device, or lets it go again.
    pub async fn pin_session(&self, session: String, on: bool) -> Reply<()> {
        done(self.call(Command::PinSession { session, on }).await?)
    }

    /// Says the session was on screen here, with the app in front.
    pub async fn seen(&self, session: String) -> Reply<()> {
        done(self.call(Command::Seen { session }).await?)
    }

    /// Submits a prompt to the agent, or a command line to a shell, on the
    /// connection there is. [`Client::send_prompt`] waits for one.
    pub async fn prompt(&self, session: String, text: String) -> Reply<()> {
        let command = Command::Prompt {
            session,
            text,
            key: None,
        };
        done(self.call(command).await?)
    }

    /// Presses keys in the terminal, e.g. `enter`, `shift+tab`, `1`.
    pub async fn keys(&self, session: String, keys: Vec<String>) -> Reply<()> {
        done(self.call(Command::Keys { session, keys }).await?)
    }

    /// The slash commands the session's agent knows, as its own menu lists
    /// them. Empty when there is nothing to read now: ask again later.
    pub async fn agent_commands(&self, session: String) -> Reply<Vec<AgentCommand>> {
        agent_commands(self.call(Command::AgentCommands { session }).await?)
    }

    /// Stops what the session's agent does now.
    pub async fn stop(&self, session: String) -> Reply<()> {
        done(self.call(Command::Stop { session }).await?)
    }

    /// What a blocked session asks, read from its terminal now; `None`
    /// when it waits for nothing.
    pub async fn question(&self, session: String) -> Reply<Option<Question>> {
        asked(self.call(Command::Question { session }).await?)
    }

    /// Presses `keys` in the session's terminal if it still asks the
    /// question `seen` ([`Question::seen`]), then types `text` and sends it,
    /// for a choice that takes own words.
    pub async fn answer(
        &self,
        session: String,
        seen: String,
        keys: Vec<String>,
        text: Option<String>,
    ) -> Reply<Answered> {
        let command = Command::Answer {
            session,
            seen,
            keys,
            text,
        };
        answered(self.call(command).await?)
    }

    /// The last `lines` lines of the session's terminal.
    pub async fn read(&self, session: String, lines: u32) -> Reply<String> {
        said(self.call(Command::Read { session, lines }).await?)
    }

    /// The last `limit` messages of a session's conversation, oldest
    /// first; from then on the connection hears what changes, through
    /// [`crate::Observer`], until [`leave_session`](Self::leave_session).
    pub async fn follow_session(&self, session: String, limit: u32) -> Reply<Vec<ChatMessage>> {
        session_history(self.call(Command::SessionChat { session, limit }).await?)
    }

    /// The whole of a step in a session's conversation, by its message's
    /// [`ChatMessage::seq`].
    pub async fn step_detail(&self, session: String, seq: u64) -> Reply<StepDetail> {
        step_detail(self.call(Command::StepDetail { session, seq }).await?)
    }

    /// The agents that a session's agent started, the latest first: see
    /// [`Command::Subagents`].
    pub async fn subagents(&self, session: String) -> Reply<Vec<Subagent>> {
        subagents(self.call(Command::Subagents { session }).await?)
    }

    /// Stops following a session's conversation.
    pub async fn leave_session(&self, session: String) -> Reply<()> {
        done(self.call(Command::LeaveSessionChat { session }).await?)
    }

    /// One folder of the session's working folder, `path` relative to it.
    pub async fn files(&self, session: String, path: String) -> Reply<Folder> {
        folder(self.call(Command::Files { session, path }).await?)
    }

    /// A file of the session's working folder, `path` as in
    /// [`files`](Self::files).
    pub async fn read_file(&self, session: String, path: String) -> Reply<FileText> {
        file_text(self.call(Command::ReadFile { session, path }).await?)
    }

    /// The files of the session's working folder whose path matches
    /// `query` loosely.
    pub async fn find_files(
        &self,
        session: String,
        query: String,
        limit: u32,
    ) -> Reply<FoundFiles> {
        let command = Command::FindFiles {
            session,
            query,
            limit,
        };
        found_files(self.call(command).await?)
    }

    /// The lines in the files of the session's working folder that contain
    /// `query`.
    pub async fn find_text(&self, session: String, query: String, limit: u32) -> Reply<FoundText> {
        let command = Command::FindText {
            session,
            query,
            limit,
        };
        found_text(self.call(command).await?)
    }

    /// What changed in the session's working folder: the working tree
    /// against `HEAD` without `turn`, or during that turn.
    pub async fn diff(&self, session: String, turn: Option<u32>) -> Reply<Changes> {
        changes(self.call(Command::Diff { session, turn }).await?)
    }

    /// How much of the limits on the hub's machine is used, as the harnesses
    /// last recorded it, and what is paid by use there, today and this month as
    /// they began in `zone`, e.g. `Asia/Tokyo`. [`crate::usage::overview`]
    /// makes one of it and what other machines answer.
    pub async fn usage(&self, zone: Option<String>) -> Reply<UsageAnswer> {
        usage(self.call(Command::Usage { zone }).await?)
    }

    /// Shows a notice on every device connected to the hub, this one
    /// included, which hears it through [`crate::Observer::notice`].
    /// Answers with the notice's [`crate::Notice::id`], which tells it from
    /// another device's notice with the same words.
    pub async fn notify(
        &self,
        title: String,
        body: String,
        session: Option<String>,
    ) -> Reply<Option<u64>> {
        let command = Command::Notify {
            title,
            body,
            session,
        };
        notice_shown(self.call(command).await?)
    }

    /// Opens an invitation, as the hub words it ([`Client::invite`] is for
    /// apps).
    pub(crate) async fn invitation(&self, control: bool) -> Reply<Invited> {
        invited(self.call(Command::Invite { control }).await?)
    }

    /// Closes an invitation that is not on show any more.
    pub async fn close_invite(&self, ticket: u64) -> Reply<()> {
        done(self.call(Command::CloseInvite { ticket }).await?)
    }

    /// The devices paired with the hub.
    pub async fn devices(&self) -> Reply<Vec<DeviceInfo>> {
        devices(self.call(Command::Devices).await?)
    }

    /// What programs of the user serve as web pages on the hub's machine, all or
    /// for `session`: see [`Command::Pages`]. [`Client::page_door`] leads there.
    pub async fn pages(&self, session: Option<String>) -> Reply<Vec<Page>> {
        let known = false;
        pages(self.call(Command::Pages { session, known }).await?)
    }

    /// When the hub keeps its computer awake, from now on if `when` says so, and
    /// what it does now.
    pub async fn awake(&self, when: Option<AwakeWhen>) -> Reply<Awake> {
        let answer = self.call(Command::Awake { when }).await?;
        read(answer, "when it stays awake", |answer| match answer {
            ServerMessage::Awake { awake, .. } => Ok(awake),
            other => Err(Box::new(other)),
        })
    }

    /// Gives a device another name. Answers with the devices as they are
    /// then.
    pub async fn rename_device(&self, from: String, to: String) -> Reply<Vec<DeviceInfo>> {
        devices(self.call(Command::RenameDevice { from, to }).await?)
    }

    /// Ends a device's pairing with the hub, and its connections. Answers
    /// with the devices that are left.
    pub async fn revoke_device(&self, name: String) -> Reply<Vec<DeviceInfo>> {
        devices(self.call(Command::RevokeDevice { name }).await?)
    }

    /// Compares what the hub knows of the user's devices with this device's
    /// `digest`, and hands `entries` over: none when it is the same.
    pub(crate) async fn compare(
        &self,
        id: Option<Id>,
        digest: String,
        entries: Option<Vec<Entry>>,
    ) -> Reply<Option<HubBook>> {
        let command = Command::Book {
            device: id,
            digest,
            entries,
        };
        book(self.call(command).await?)
    }

    /// Has the hub trust the user's devices: see [`Command::Trust`].
    pub(crate) async fn trust(
        &self,
        id: Id,
        entries: Vec<Entry>,
        start_over: bool,
    ) -> Reply<Option<HubBook>> {
        book(
            self.call(Command::Trust {
                device: id,
                entries,
                start_over,
            })
            .await?,
        )
    }

    /// Has the hub trust none of them any more: see [`Command::Distrust`].
    pub async fn distrust(&self) -> Reply<()> {
        done(self.call(Command::Distrust).await?)
    }

    /// Hands the device that used `ticket` what is sealed for it
    /// ([`crate::introduce::introduce`]).
    pub(crate) async fn hand_over(&self, ticket: u64, sealed: String) -> Reply<()> {
        done(self.call(Command::Introduce { ticket, sealed }).await?)
    }

    /// Says the notice was seen on this device.
    pub async fn seen_notice(&self, notice: u64) -> Reply<()> {
        done(self.call(Command::SeenNotice { notice }).await?)
    }
}

/// The hub's answer to `command`: what `take` finds in it, the hub's
/// refusal, or a protocol error for an answer of another kind.
fn read<T>(
    answer: ServerMessage,
    command: &str,
    take: impl FnOnce(ServerMessage) -> std::result::Result<T, Box<ServerMessage>>,
) -> Reply<T> {
    match take(answer) {
        Ok(value) => Ok(Ok(value)),
        Err(other) => match *other {
            ServerMessage::Failed { message, why, .. } => Ok(Err(Refusal { message, why })),
            other => Err(Error::Protocol(format!(
                "{command} answered with {other:?}"
            ))),
        },
    }
}

/// The answer to a command that answers `Done` and nothing else.
pub fn done(answer: ServerMessage) -> Reply<()> {
    read(answer, "a command", |answer| match answer {
        ServerMessage::Done { .. } => Ok(()),
        other => Err(Box::new(other)),
    })
}

/// The answer to [`Command::Book`] and [`Command::Trust`]: none when both
/// knew the same.
pub fn book(answer: ServerMessage) -> Reply<Option<HubBook>> {
    read(answer, "a book", |answer| match answer {
        ServerMessage::Done { .. } => Ok(None),
        other @ ServerMessage::Book { .. } => Ok(HubBook::read(other)),
        other => Err(Box::new(other)),
    })
}

/// The answer to [`Command::Notify`]: the notice's id, as in
/// [`Client::notify`].
pub fn notice_shown(answer: ServerMessage) -> Reply<Option<u64>> {
    read(answer, "a notice", |answer| match answer {
        ServerMessage::Done { notice, .. } => Ok(notice),
        other => Err(Box::new(other)),
    })
}

/// The answer to [`Command::Invite`].
pub fn invited(answer: ServerMessage) -> Reply<Invited> {
    read(answer, "an invitation", |answer| match answer {
        ServerMessage::Invited {
            ticket,
            link,
            until,
            ..
        } => Ok(Invited {
            ticket,
            link,
            until,
        }),
        other => Err(Box::new(other)),
    })
}

/// The answer to [`Command::Diagnostics`].
pub fn diagnostics(answer: ServerMessage) -> Reply<Diagnostics> {
    read(answer, "diagnostics", |answer| match answer {
        ServerMessage::Diagnostics { report, .. } => Ok(*report),
        other => Err(Box::new(other)),
    })
}

/// The answer to [`Command::Devices`] and the commands that change them.
pub fn devices(answer: ServerMessage) -> Reply<Vec<DeviceInfo>> {
    read(answer, "the devices", |answer| match answer {
        ServerMessage::Devices { devices, .. } => Ok(devices),
        other => Err(Box::new(other)),
    })
}

/// The answer to [`Command::Pages`].
pub fn pages(answer: ServerMessage) -> Reply<Vec<Page>> {
    read(answer, "pages", |answer| match answer {
        ServerMessage::Pages { pages, .. } => Ok(pages),
        other => Err(Box::new(other)),
    })
}

/// The answer to [`Command::StartOptions`].
pub fn start_options(answer: ServerMessage) -> Reply<StartOptions> {
    read(answer, "what to start with", |answer| match answer {
        ServerMessage::StartOptions {
            home,
            harnesses,
            folders,
            more,
            ..
        } => Ok(StartOptions {
            home,
            harnesses,
            folders,
            more,
        }),
        other => Err(Box::new(other)),
    })
}

/// The answer to [`Command::Folders`].
pub fn folders(answer: ServerMessage) -> Reply<Folders> {
    read(answer, "the folders", |answer| match answer {
        ServerMessage::Folders {
            path,
            folders,
            truncated,
            ..
        } => Ok(Folders {
            path,
            folders,
            truncated,
        }),
        other => Err(Box::new(other)),
    })
}

/// The answer to [`Command::FindFolders`].
pub fn found_folders(answer: ServerMessage) -> Reply<FoundFolders> {
    read(answer, "the folders found", |answer| match answer {
        ServerMessage::FoundFolders {
            folders,
            more,
            closed,
            ..
        } => Ok(FoundFolders {
            folders,
            more,
            closed,
        }),
        other => Err(Box::new(other)),
    })
}

/// The answer to [`Command::NewSession`] and [`Command::SetUpAgent`].
pub fn opened(answer: ServerMessage) -> Reply<Opened> {
    read(answer, "a new session", |answer| match answer {
        ServerMessage::SessionOpened {
            session,
            unsent,
            unsent_why: why,
            ..
        } => Ok(Opened {
            session,
            unsent: unsent.map(|message| Refusal { message, why }),
        }),
        other => Err(Box::new(other)),
    })
}

/// The answer to [`Command::AgentCommands`].
pub fn agent_commands(answer: ServerMessage) -> Reply<Vec<AgentCommand>> {
    read(answer, "an agent's commands", |answer| match answer {
        ServerMessage::AgentCommands { commands, .. } => Ok(commands),
        other => Err(Box::new(other)),
    })
}

/// The answer to [`Command::Question`].
pub fn asked(answer: ServerMessage) -> Reply<Option<Question>> {
    read(answer, "a question", |answer| match answer {
        ServerMessage::Question { question, .. } => Ok(question),
        other => Err(Box::new(other)),
    })
}

/// The answer to [`Command::Answer`].
pub fn answered(answer: ServerMessage) -> Reply<Answered> {
    read(answer, "an answer", |answer| match answer {
        ServerMessage::Done { .. } => Ok(Answered::Pressed),
        ServerMessage::Question { question, .. } => Ok(Answered::Changed { question }),
        other => Err(Box::new(other)),
    })
}

/// The answer to [`Command::Read`].
pub fn said(answer: ServerMessage) -> Reply<String> {
    read(answer, "a reading", |answer| match answer {
        ServerMessage::Text { text, .. } => Ok(text),
        other => Err(Box::new(other)),
    })
}

/// The answer to [`Command::SessionChat`].
pub fn session_history(answer: ServerMessage) -> Reply<Vec<ChatMessage>> {
    read(answer, "a session's chat", |answer| match answer {
        ServerMessage::SessionHistory { messages, .. } => Ok(messages),
        other => Err(Box::new(other)),
    })
}

/// The answer to [`Command::StepDetail`].
pub fn step_detail(answer: ServerMessage) -> Reply<StepDetail> {
    read(answer, "a step", |answer| match answer {
        ServerMessage::StepDetail {
            input, output, cut, ..
        } => Ok(StepDetail { input, output, cut }),
        other => Err(Box::new(other)),
    })
}

/// The answer to [`Command::Subagents`].
pub fn subagents(answer: ServerMessage) -> Reply<Vec<Subagent>> {
    read(answer, "subagents", |answer| match answer {
        ServerMessage::Subagents { subagents, .. } => Ok(subagents),
        other => Err(Box::new(other)),
    })
}

/// The answer to [`Command::Files`].
pub fn folder(answer: ServerMessage) -> Reply<Folder> {
    read(answer, "a folder", |answer| match answer {
        ServerMessage::Files {
            path,
            entries,
            truncated,
            ..
        } => Ok(Folder {
            path,
            entries,
            truncated,
        }),
        other => Err(Box::new(other)),
    })
}

/// The answer to [`Command::ReadFile`].
pub fn file_text(answer: ServerMessage) -> Reply<FileText> {
    read(answer, "a file", |answer| match answer {
        ServerMessage::FileText {
            path, size, body, ..
        } => Ok(FileText { path, size, body }),
        other => Err(Box::new(other)),
    })
}

/// The answer to [`Command::FindFiles`].
pub fn found_files(answer: ServerMessage) -> Reply<FoundFiles> {
    read(answer, "a search for files", |answer| match answer {
        ServerMessage::FoundFiles {
            files, truncated, ..
        } => Ok(FoundFiles { files, truncated }),
        other => Err(Box::new(other)),
    })
}

/// The answer to [`Command::FindText`].
pub fn found_text(answer: ServerMessage) -> Reply<FoundText> {
    read(answer, "a search for text", |answer| match answer {
        ServerMessage::FoundText {
            matches, truncated, ..
        } => Ok(FoundText { matches, truncated }),
        other => Err(Box::new(other)),
    })
}

/// The answer to [`Command::Upload`]: where the file is on the hub's
/// machine.
pub fn uploaded(answer: ServerMessage) -> Reply<String> {
    read(answer, "an upload", |answer| match answer {
        ServerMessage::Uploaded { path, .. } => Ok(path),
        other => Err(Box::new(other)),
    })
}

/// The answer to [`Command::Conversations`].
pub fn conversations(answer: ServerMessage) -> Reply<Vec<Conversation>> {
    read(answer, "conversations", |answer| match answer {
        ServerMessage::Conversations { conversations, .. } => Ok(conversations),
        other => Err(Box::new(other)),
    })
}

/// The answer to [`Command::FindConversations`].
pub fn found_conversations(answer: ServerMessage) -> Reply<FoundConversations> {
    read(
        answer,
        "a search for conversations",
        |answer| match answer {
            ServerMessage::FoundConversations {
                found, truncated, ..
            } => Ok(FoundConversations { found, truncated }),
            other => Err(Box::new(other)),
        },
    )
}

/// The answer to [`Command::Diff`].
pub fn changes(answer: ServerMessage) -> Reply<Changes> {
    read(answer, "a diff", |answer| match answer {
        ServerMessage::Diff { files, turns, .. } => Ok(Changes { files, turns }),
        other => Err(Box::new(other)),
    })
}

/// The answer to [`Command::Usage`].
pub fn usage(answer: ServerMessage) -> Reply<UsageAnswer> {
    read(answer, "the usage", |answer| match answer {
        ServerMessage::Usage {
            engines,
            readings,
            spent,
            ..
        } => Ok(UsageAnswer {
            engines,
            readings,
            spent,
        }),
        other => Err(Box::new(other)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_is_the_hubs_own_words_and_another_answer_an_error() {
        let refusal = ServerMessage::Failed {
            id: 3,
            message: "no such session".into(),
            why: None,
        };
        assert_eq!(
            said(refusal.clone()).unwrap(),
            Err("no such session".into())
        );
        assert_eq!(done(refusal).unwrap(), Err("no such session".into()));

        let text = ServerMessage::Text {
            id: 3,
            text: "$ ls".into(),
        };
        assert_eq!(said(text.clone()).unwrap(), Ok("$ ls".into()));
        let Err(Error::Protocol(problem)) = usage(text) else {
            panic!("text answered the usage");
        };
        assert!(
            problem.starts_with("the usage answered with Text"),
            "{problem}"
        );
    }

    #[test]
    fn an_answer_tells_pressed_from_a_changed_question() {
        let done = ServerMessage::Done {
            id: 3,
            notice: None,
        };
        assert_eq!(answered(done).unwrap(), Ok(Answered::Pressed));
        let gone = ServerMessage::Question {
            id: 3,
            session: "1".into(),
            question: None,
        };
        assert_eq!(
            answered(gone).unwrap(),
            Ok(Answered::Changed { question: None })
        );
    }
}
