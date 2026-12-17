//! Commands whose answer the client reads for the caller. Each returns the
//! connection's error outside and the hub's refusal, in its words, inside.
//!
//! The readings themselves are functions over the hub's answer, for a
//! caller that sends through a [`crate::Connection`]: each takes an
//! answer of another kind for [`Error::Protocol`].

use mphant_protocol::{
    BotRole, ChatMessage, Command, Connector, DiffTurn, EngineChoice, EngineUsage, FileBody,
    FileDiff, FileEntry, Question, ServerMessage, SkillInfo, VoiceSettings,
};

use crate::{Client, Error, Result};

/// A session [`Client::open_session`] opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    pub session: String,
    /// Why the first message was not sent, when it was not.
    pub unsent: Option<String>,
}

/// What became of [`Client::answer`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answered {
    /// The keys were pressed.
    Pressed,
    /// Nothing was pressed; the session asks this now, or nothing.
    Changed(Option<Question>),
}

/// One folder of a session's working folder, from [`Client::files`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    /// Relative to the working folder; empty for the folder itself.
    pub path: String,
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

/// The changes [`Client::diff`] was asked for, and the turns there are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Changes {
    pub files: Vec<FileDiff>,
    /// Oldest first.
    pub turns: Vec<DiffTurn>,
}

/// How to sign in to a connector, from [`Client::sign_in`]: see
/// [`ServerMessage::SignIn`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignIn {
    /// The page to open in a browser.
    pub url: String,
    /// The code the page asks for, when it asks for nothing else.
    pub code: Option<String>,
    /// Without a code: the address on the hub's machine the service sends
    /// the browser back to.
    pub redirect: Option<String>,
    /// Seconds until the hub gives up on this sign-in.
    pub expires: u32,
}

/// A bot [`Client::create_bot_from_role`] made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Created {
    /// Its name, which the hub chose when none was given.
    pub bot: String,
    /// Sentences the user should read.
    pub notes: Vec<String>,
}

/// What the hub answered: the reading, or its refusal in its words; the
/// error outside is the connection's, or [`Error::Protocol`] for an answer
/// of another kind.
pub type Reply<T> = Result<std::result::Result<T, String>>;

impl Client {
    /// Runs a command the hub answers with no more than a sentence: `None`
    /// when it is done, or what it says, e.g. a warning about the bot it
    /// made or changed.
    pub async fn run(&self, command: Command) -> Reply<Option<String>> {
        ran(self.call(command).await?)
    }

    /// The last `lines` lines of the session's terminal.
    pub async fn read(&self, session: String, lines: u32) -> Reply<String> {
        said(self.call(Command::Read { session, lines }).await?)
    }

    /// The last `limit` messages of a bot's conversation, oldest first.
    pub async fn history(&self, bot: String, limit: u32) -> Reply<Vec<ChatMessage>> {
        history(self.call(Command::History { bot, limit }).await?)
    }

    /// The last `limit` messages of a session's conversation, oldest
    /// first; from then on the connection hears what changes, through
    /// [`crate::Observer`], until [`Command::LeaveSessionChat`].
    pub async fn follow_session(&self, session: String, limit: u32) -> Reply<Vec<ChatMessage>> {
        session_history(self.call(Command::SessionChat { session, limit }).await?)
    }

    /// Has the bot answer again the message that ended in the problem
    /// `problem` (the latest without it). Answers with the `seq` of the
    /// message being answered.
    pub async fn retry(&self, bot: String, problem: Option<u64>) -> Reply<u64> {
        retrying(self.call(Command::Retry { bot, problem }).await?)
    }

    /// The technical detail the hub kept for a problem message, `problem`
    /// as in [`retry`](Self::retry).
    pub async fn problem_detail(&self, bot: String, problem: Option<u64>) -> Reply<String> {
        said(self.call(Command::ProblemDetail { bot, problem }).await?)
    }

    /// The bot's instructions.
    pub async fn instructions(&self, bot: String) -> Reply<String> {
        said(self.call(Command::Instructions { bot }).await?)
    }

    /// What the bot remembers: its `MEMORY.md`.
    pub async fn memory(&self, bot: String) -> Reply<String> {
        said(self.call(Command::Memory { bot }).await?)
    }

    /// What every bot on the hub is told about the user: its `USER.md`.
    pub async fn user_notes(&self) -> Reply<String> {
        said(self.call(Command::UserNotes).await?)
    }

    /// The engines a bot on the hub can have.
    pub async fn engines(&self) -> Reply<Vec<EngineChoice>> {
        engines(self.call(Command::Engines).await?)
    }

    /// How much of each engine's usage windows is used, as the engines
    /// last recorded it; only engines that recorded any.
    pub async fn usage(&self) -> Reply<Vec<EngineUsage>> {
        usage(self.call(Command::Usage).await?)
    }

    /// The speech-to-speech model the hub uses for calls, if one is
    /// chosen.
    pub async fn voice(&self) -> Reply<Option<VoiceSettings>> {
        voice(self.call(Command::Voice).await?)
    }

    /// The hub's catalogue of connectors, then the apps written by hand.
    pub async fn connectors(&self) -> Reply<Vec<Connector>> {
        connectors(self.call(Command::Connectors).await?)
    }

    /// Starts signing in to a connector in a browser.
    pub async fn sign_in(&self, connector: String) -> Reply<SignIn> {
        sign_in(self.call(Command::SignIn { connector }).await?)
    }

    /// The roles a new bot can start from, in the hub's order.
    pub async fn roles(&self) -> Reply<Vec<BotRole>> {
        roles(self.call(Command::Roles).await?)
    }

    /// Makes a bot from the role `role`; what is left out the hub chooses
    /// (see [`Command::CreateBotFromRole`]).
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
    ) -> Reply<Created> {
        let command = Command::CreateBotFromRole {
            role,
            name,
            title,
            engine,
            model,
            about,
            routines,
            start,
        };
        created(self.call(command).await?)
    }

    /// Shows a notice on every device connected to the hub, this one
    /// included, which hears it through [`crate::Observer::notice`].
    /// Answers with the notice's [`crate::Notice::id`], which tells it from
    /// another device's notice with the same words; none from a hub too old
    /// to name it.
    pub async fn notify(&self, title: String, body: String) -> Reply<Option<u64>> {
        notice_shown(self.call(Command::Notify { title, body }).await?)
    }

    /// Opens a session in herdr in `cwd`, running `harness` or a plain
    /// shell, and sends `text` to its harness as the first message.
    pub async fn open_session(
        &self,
        cwd: String,
        harness: Option<String>,
        text: Option<String>,
    ) -> Reply<Opened> {
        opened(
            self.call(Command::NewSession { cwd, harness, text })
                .await?,
        )
    }

    /// What a blocked session asks, read from its terminal now; `None`
    /// when it waits for nothing.
    pub async fn question(&self, session: String) -> Reply<Option<Question>> {
        asked(self.call(Command::Question { session }).await?)
    }

    /// Presses `keys` in the session's terminal if it still asks the
    /// question `seen` ([`Question::seen`]).
    pub async fn answer(
        &self,
        session: String,
        seen: String,
        keys: Vec<String>,
    ) -> Reply<Answered> {
        answered(
            self.call(Command::Answer {
                session,
                seen,
                keys,
            })
            .await?,
        )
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

    /// What changed in the session's working folder: the working tree
    /// against `HEAD` without `turn`, or during that turn.
    pub async fn diff(&self, session: String, turn: Option<u32>) -> Reply<Changes> {
        changes(self.call(Command::Diff { session, turn }).await?)
    }

    /// The skills on the hub.
    pub async fn skills(&self) -> Reply<Vec<SkillInfo>> {
        skills(self.call(Command::Skills).await?)
    }
}

/// The hub's answer to `command`: what `take` finds in it, the hub's
/// refusal, or a protocol error for an answer of another kind.
fn read<T>(
    answer: ServerMessage,
    command: &str,
    take: impl FnOnce(ServerMessage) -> std::result::Result<T, ServerMessage>,
) -> Reply<T> {
    match take(answer) {
        Ok(value) => Ok(Ok(value)),
        Err(ServerMessage::Failed { message, .. }) => Ok(Err(message)),
        Err(other) => Err(Error::Protocol(format!(
            "{command} answered with {other:?}"
        ))),
    }
}

/// The answer to a command that answers `Done` and nothing else.
pub fn done(answer: ServerMessage) -> Reply<()> {
    read(answer, "a command", |answer| match answer {
        ServerMessage::Done { .. } => Ok(()),
        other => Err(other),
    })
}

/// The answer to [`Command::Notify`]: the notice's id, as in
/// [`Client::notify`].
pub fn notice_shown(answer: ServerMessage) -> Reply<Option<u64>> {
    read(answer, "a notice", |answer| match answer {
        ServerMessage::Done { notice, .. } => Ok(notice),
        other => Err(other),
    })
}

/// The answer to [`Command::NewSession`].
pub fn opened(answer: ServerMessage) -> Reply<Opened> {
    read(answer, "a new session", |answer| match answer {
        ServerMessage::SessionOpened {
            session, unsent, ..
        } => Ok(Opened { session, unsent }),
        other => Err(other),
    })
}

/// The answer to [`Command::Question`].
pub fn asked(answer: ServerMessage) -> Reply<Option<Question>> {
    read(answer, "a question", |answer| match answer {
        ServerMessage::Question { question, .. } => Ok(question),
        other => Err(other),
    })
}

/// The answer to [`Command::Answer`].
pub fn answered(answer: ServerMessage) -> Reply<Answered> {
    read(answer, "an answer", |answer| match answer {
        ServerMessage::Done { .. } => Ok(Answered::Pressed),
        ServerMessage::Question { question, .. } => Ok(Answered::Changed(question)),
        other => Err(other),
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
        other => Err(other),
    })
}

/// The answer to [`Command::ReadFile`].
pub fn file_text(answer: ServerMessage) -> Reply<FileText> {
    read(answer, "a file", |answer| match answer {
        ServerMessage::FileText {
            path, size, body, ..
        } => Ok(FileText { path, size, body }),
        other => Err(other),
    })
}

/// The answer to [`Command::Diff`].
pub fn changes(answer: ServerMessage) -> Reply<Changes> {
    read(answer, "a diff", |answer| match answer {
        ServerMessage::Diff { files, turns, .. } => Ok(Changes { files, turns }),
        other => Err(other),
    })
}

/// The answer to [`Command::Skills`].
pub fn skills(answer: ServerMessage) -> Reply<Vec<SkillInfo>> {
    read(answer, "the skills", |answer| match answer {
        ServerMessage::Skills { skills, .. } => Ok(skills),
        other => Err(other),
    })
}

/// The answer to a command that answers `Done`, or the text it said, as
/// in [`Client::run`].
pub fn ran(answer: ServerMessage) -> Reply<Option<String>> {
    read(answer, "a command", |answer| match answer {
        ServerMessage::Done { .. } => Ok(None),
        ServerMessage::Text { text, .. } => Ok(Some(text)),
        other => Err(other),
    })
}

/// The answer to a reading that answers with text, such as
/// [`Command::Read`].
pub fn said(answer: ServerMessage) -> Reply<String> {
    read(answer, "a reading", |answer| match answer {
        ServerMessage::Text { text, .. } => Ok(text),
        other => Err(other),
    })
}

/// The answer to [`Command::History`].
pub fn history(answer: ServerMessage) -> Reply<Vec<ChatMessage>> {
    read(answer, "a bot's history", |answer| match answer {
        ServerMessage::History { messages, .. } => Ok(messages),
        other => Err(other),
    })
}

/// The answer to [`Command::SessionChat`].
pub fn session_history(answer: ServerMessage) -> Reply<Vec<ChatMessage>> {
    read(answer, "a session's chat", |answer| match answer {
        ServerMessage::SessionHistory { messages, .. } => Ok(messages),
        other => Err(other),
    })
}

/// The answer to [`Command::Retry`].
pub fn retrying(answer: ServerMessage) -> Reply<u64> {
    read(answer, "a retry", |answer| match answer {
        ServerMessage::Retrying { seq, .. } => Ok(seq),
        other => Err(other),
    })
}

/// The answer to [`Command::Engines`].
pub fn engines(answer: ServerMessage) -> Reply<Vec<EngineChoice>> {
    read(answer, "the engines", |answer| match answer {
        ServerMessage::Engines { engines, .. } => Ok(engines),
        other => Err(other),
    })
}

/// The answer to [`Command::Usage`].
pub fn usage(answer: ServerMessage) -> Reply<Vec<EngineUsage>> {
    read(answer, "the usage", |answer| match answer {
        ServerMessage::Usage { engines, .. } => Ok(engines),
        other => Err(other),
    })
}

/// The answer to [`Command::Voice`].
pub fn voice(answer: ServerMessage) -> Reply<Option<VoiceSettings>> {
    read(answer, "the voice", |answer| match answer {
        ServerMessage::Voice { voice, .. } => Ok(voice),
        other => Err(other),
    })
}

/// The answer to [`Command::Connectors`].
pub fn connectors(answer: ServerMessage) -> Reply<Vec<Connector>> {
    read(answer, "the connectors", |answer| match answer {
        ServerMessage::Connectors { connectors, .. } => Ok(connectors),
        other => Err(other),
    })
}

/// The answer to [`Command::SignIn`].
pub fn sign_in(answer: ServerMessage) -> Reply<SignIn> {
    read(answer, "a sign-in", |answer| match answer {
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
        other => Err(other),
    })
}

/// The answer to [`Command::Roles`].
pub fn roles(answer: ServerMessage) -> Reply<Vec<BotRole>> {
    read(answer, "the roles", |answer| match answer {
        ServerMessage::Roles { roles, .. } => Ok(roles),
        other => Err(other),
    })
}

/// The answer to [`Command::CreateBotFromRole`].
pub fn created(answer: ServerMessage) -> Reply<Created> {
    read(answer, "a bot from a role", |answer| match answer {
        ServerMessage::BotCreated { bot, notes, .. } => Ok(Created { bot, notes }),
        other => Err(other),
    })
}

#[cfg(test)]
mod tests {
    use mphant_protocol::{
        Capabilities, Choice, ConnectorState, EngineKind, FileKind, Role, UsageWindow,
    };

    use super::done as done_reading;
    use super::*;

    fn done() -> ServerMessage {
        ServerMessage::Done {
            id: 3,
            notice: None,
        }
    }

    fn refusal() -> ServerMessage {
        ServerMessage::Failed {
            id: 3,
            message: "no".into(),
            refusal: None,
        }
    }

    fn text() -> ServerMessage {
        ServerMessage::Text {
            id: 3,
            text: "x".into(),
        }
    }

    /// An answer no command has.
    fn stray() -> ServerMessage {
        ServerMessage::CallInterrupted
    }

    fn message(seq: u64) -> ChatMessage {
        ChatMessage {
            seq,
            at: 1_700_000_000,
            role: Role::Bot,
            text: "hi".into(),
            done: true,
            failed: false,
            problem: None,
            mark: None,
        }
    }

    fn question() -> Question {
        Question {
            text: "Run it?".into(),
            choices: vec![Choice {
                key: "1".into(),
                label: "Yes".into(),
            }],
            seen: "s".into(),
        }
    }

    /// Every reading passes the hub's refusal on in its words and takes an
    /// answer of another kind for a protocol error.
    fn refuses_and_rejects<T: std::fmt::Debug + PartialEq>(read: fn(ServerMessage) -> Reply<T>) {
        assert_eq!(read(refusal()).unwrap(), Err("no".to_owned()));
        assert!(matches!(read(stray()), Err(Error::Protocol(_))));
    }

    #[test]
    fn run_answers_done_or_what_the_hub_says() {
        assert_eq!(ran(done()).unwrap(), Ok(None));
        assert_eq!(ran(text()).unwrap(), Ok(Some("x".to_owned())));
        refuses_and_rejects(ran);
    }

    #[test]
    fn done_answers_done_only() {
        assert_eq!(done_reading(done()).unwrap(), Ok(()));
        // Text where nothing was to be said is another kind of answer.
        assert!(matches!(done_reading(text()), Err(Error::Protocol(_))));
        refuses_and_rejects(done_reading);
    }

    #[test]
    fn readings_answer_with_the_text() {
        assert_eq!(said(text()).unwrap(), Ok("x".to_owned()));
        // Done says nothing, where something was to be read.
        assert!(matches!(said(done()), Err(Error::Protocol(_))));
        refuses_and_rejects(said);
    }

    #[test]
    fn history_answers_with_the_bots_messages() {
        let answer = ServerMessage::History {
            id: 3,
            messages: vec![message(1), message(2)],
        };
        assert_eq!(history(answer).unwrap(), Ok(vec![message(1), message(2)]));
        // A session's chat answers another command.
        let session = ServerMessage::SessionHistory {
            id: 3,
            session: "w1:p2".into(),
            messages: vec![],
        };
        assert!(matches!(history(session), Err(Error::Protocol(_))));
        refuses_and_rejects(history);
    }

    #[test]
    fn follow_session_answers_with_the_sessions_messages() {
        let answer = ServerMessage::SessionHistory {
            id: 3,
            session: "w1:p2".into(),
            messages: vec![message(4)],
        };
        assert_eq!(session_history(answer).unwrap(), Ok(vec![message(4)]));
        let bots = ServerMessage::History {
            id: 3,
            messages: vec![],
        };
        assert!(matches!(session_history(bots), Err(Error::Protocol(_))));
        refuses_and_rejects(session_history);
    }

    #[test]
    fn retry_answers_with_the_message_being_answered() {
        let answer = ServerMessage::Retrying { id: 3, seq: 12 };
        assert_eq!(retrying(answer).unwrap(), Ok(12));
        assert!(matches!(retrying(done()), Err(Error::Protocol(_))));
        refuses_and_rejects(retrying);
    }

    #[test]
    fn engines_answer_with_the_choices() {
        let engine = EngineChoice {
            name: "openai".into(),
            kind: EngineKind::Provider,
            ready: true,
            capabilities: Capabilities {
                images: true,
                ..Capabilities::default()
            },
        };
        let answer = ServerMessage::Engines {
            id: 3,
            engines: vec![engine.clone()],
        };
        assert_eq!(engines(answer).unwrap(), Ok(vec![engine]));
        refuses_and_rejects(engines);
    }

    #[test]
    fn usage_answers_with_the_engines_windows() {
        let recorded = EngineUsage {
            engine: "claude".into(),
            as_of: 1_700_000_000,
            windows: vec![UsageWindow {
                minutes: 300,
                models: None,
                used_percent: 42,
                resets_at: Some(1_700_018_000),
            }],
        };
        let answer = ServerMessage::Usage {
            id: 3,
            engines: vec![recorded.clone()],
        };
        assert_eq!(usage(answer).unwrap(), Ok(vec![recorded]));
        refuses_and_rejects(usage);
    }

    #[test]
    fn voice_answers_with_the_model_or_none() {
        let settings = VoiceSettings {
            engine: "openai".into(),
            model: "gpt-realtime".into(),
            voice: "marin".into(),
        };
        let answer = |voice| ServerMessage::Voice { id: 3, voice };
        assert_eq!(
            voice(answer(Some(settings.clone()))).unwrap(),
            Ok(Some(settings))
        );
        assert_eq!(voice(answer(None)).unwrap(), Ok(None));
        refuses_and_rejects(voice);
    }

    #[test]
    fn connectors_answer_with_the_catalogue() {
        let connector = Connector {
            name: "gmail".into(),
            title: "Gmail".into(),
            description: String::new(),
            kind: "mail".into(),
            custom: false,
            state: ConnectorState::NeedsSignIn,
            problem: None,
            runs: "npx gmail-mcp".into(),
            requires: None,
            source: None,
            secrets: vec![],
            oauth: true,
            signed_in: false,
        };
        let answer = ServerMessage::Connectors {
            id: 3,
            connectors: vec![connector.clone()],
        };
        assert_eq!(connectors(answer).unwrap(), Ok(vec![connector]));
        refuses_and_rejects(connectors);
    }

    #[test]
    fn sign_in_answers_with_what_to_open() {
        let answer = ServerMessage::SignIn {
            id: 3,
            url: "https://accounts.example/auth".into(),
            code: None,
            redirect: Some("http://127.0.0.1:8976/callback".into()),
            expires: 600,
        };
        assert_eq!(
            sign_in(answer).unwrap(),
            Ok(SignIn {
                url: "https://accounts.example/auth".into(),
                code: None,
                redirect: Some("http://127.0.0.1:8976/callback".into()),
                expires: 600,
            })
        );
        assert!(matches!(sign_in(done()), Err(Error::Protocol(_))));
        refuses_and_rejects(sign_in);
    }

    #[test]
    fn roles_answer_in_the_hubs_order() {
        let role = |name: &str| BotRole {
            name: name.into(),
            title: name.into(),
            summary: String::new(),
            instructions: String::new(),
            connectors: vec![],
            routines: vec![],
            first: String::new(),
        };
        let answer = ServerMessage::Roles {
            id: 3,
            roles: vec![role("secretary"), role("analyst")],
        };
        assert_eq!(
            roles(answer).unwrap(),
            Ok(vec![role("secretary"), role("analyst")])
        );
        refuses_and_rejects(roles);
    }

    #[test]
    fn a_wrong_kind_of_answer_names_the_command_and_the_answer() {
        let Err(Error::Protocol(said)) = voice(done()) else {
            panic!("a Done answered the voice");
        };
        assert!(said.starts_with("the voice answered with Done"), "{said}");
    }

    #[test]
    fn create_bot_from_role_answers_with_the_bot_and_notes() {
        let answer = ServerMessage::BotCreated {
            id: 3,
            bot: "secretary-2".into(),
            notes: vec!["It acts without asking.".into()],
        };
        assert_eq!(
            created(answer).unwrap(),
            Ok(Created {
                bot: "secretary-2".into(),
                notes: vec!["It acts without asking.".into()],
            })
        );
        assert!(matches!(created(done()), Err(Error::Protocol(_))));
        refuses_and_rejects(created);
    }

    #[test]
    fn notify_answers_with_the_notice_it_showed() {
        let done = |notice| ServerMessage::Done { id: 3, notice };
        // Text is not a notice shown.
        assert!(matches!(notice_shown(text()), Err(Error::Protocol(_))));
        assert_eq!(notice_shown(done(Some(17))).unwrap(), Ok(Some(17)));
        // An older hub does not name it.
        assert_eq!(notice_shown(done(None)).unwrap(), Ok(None));
        refuses_and_rejects(notice_shown);
    }

    #[test]
    fn open_session_answers_with_the_session_and_what_was_not_sent() {
        let answer = ServerMessage::SessionOpened {
            id: 3,
            session: "w1:p2".into(),
            unsent: Some("it asks first".into()),
        };
        assert_eq!(
            opened(answer).unwrap(),
            Ok(Opened {
                session: "w1:p2".into(),
                unsent: Some("it asks first".into()),
            })
        );
        refuses_and_rejects(opened);
    }

    #[test]
    fn question_answers_with_what_the_session_asks() {
        let asks = |question| ServerMessage::Question {
            id: 3,
            session: "w1:p2".into(),
            question,
        };
        assert_eq!(asked(asks(Some(question()))).unwrap(), Ok(Some(question())));
        assert_eq!(asked(asks(None)).unwrap(), Ok(None));
        // Done answers a command that pressed keys, not a question.
        assert!(matches!(asked(done()), Err(Error::Protocol(_))));
        refuses_and_rejects(asked);
    }

    #[test]
    fn answer_tells_pressed_from_a_changed_question() {
        assert_eq!(answered(done()).unwrap(), Ok(Answered::Pressed));
        let now = ServerMessage::Question {
            id: 3,
            session: "w1:p2".into(),
            question: Some(question()),
        };
        assert_eq!(
            answered(now).unwrap(),
            Ok(Answered::Changed(Some(question())))
        );
        let gone = ServerMessage::Question {
            id: 3,
            session: "w1:p2".into(),
            question: None,
        };
        assert_eq!(answered(gone).unwrap(), Ok(Answered::Changed(None)));
        refuses_and_rejects(answered);
    }

    #[test]
    fn files_answer_with_the_folder() {
        let entry = FileEntry {
            name: "src".into(),
            kind: FileKind::Folder,
            size: None,
        };
        let answer = ServerMessage::Files {
            id: 3,
            path: "crates".into(),
            entries: vec![entry.clone()],
            truncated: true,
        };
        assert_eq!(
            folder(answer).unwrap(),
            Ok(Folder {
                path: "crates".into(),
                entries: vec![entry],
                truncated: true,
            })
        );
        refuses_and_rejects(folder);
    }

    #[test]
    fn read_file_answers_with_the_file() {
        let answer = ServerMessage::FileText {
            id: 3,
            path: "a.txt".into(),
            size: 2,
            body: FileBody::Text { text: "hi".into() },
        };
        assert_eq!(
            file_text(answer).unwrap(),
            Ok(FileText {
                path: "a.txt".into(),
                size: 2,
                body: FileBody::Text { text: "hi".into() },
            })
        );
        refuses_and_rejects(file_text);
    }

    #[test]
    fn diff_answers_with_the_changes_and_turns() {
        let turn = DiffTurn {
            number: 1,
            started_at: 1_700_000_000,
            files: Some(2),
        };
        let answer = ServerMessage::Diff {
            id: 3,
            files: vec![],
            turns: vec![turn.clone()],
        };
        assert_eq!(
            changes(answer).unwrap(),
            Ok(Changes {
                files: vec![],
                turns: vec![turn],
            })
        );
        refuses_and_rejects(changes);
    }

    #[test]
    fn skills_answer_with_the_hubs_skills() {
        let skill = SkillInfo {
            name: "inbox".into(),
            description: "Triage the inbox.".into(),
        };
        let answer = ServerMessage::Skills {
            id: 3,
            skills: vec![skill.clone()],
        };
        assert_eq!(skills(answer).unwrap(), Ok(vec![skill]));
        refuses_and_rejects(skills);
    }
}
