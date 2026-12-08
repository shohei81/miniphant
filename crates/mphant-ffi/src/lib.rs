//! Swift and Kotlin bindings for the Miniphant client core.
//!
//! The apps hold one [`Hub`] per machine. It keeps the connection alive on a
//! background runtime and reports to a [`HubObserver`] implemented in the
//! app's own language.

use std::fmt;
use std::sync::{Arc, LazyLock};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use mphant_client::{Client, Observer};
use mphant_protocol::{Command, PairingLink, ServerMessage};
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

/// Something a bot or another device wants the user to see now.
#[derive(uniffi::Record)]
pub struct Notice {
    /// The bot that sent it, when a bot did.
    pub bot: Option<String>,
    pub title: String,
    pub body: String,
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
}

#[derive(uniffi::Enum)]
pub enum ChatRole {
    User,
    /// An instruction from one of the bot's routines.
    Routine,
    Bot,
    /// Something the bot did, e.g. a command it ran; one short line.
    Action,
    /// Why the bot could not answer.
    Problem,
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
        }
    }
}

/// A speech-to-text model behind a provider's API.
#[derive(uniffi::Record)]
pub struct Listener {
    /// A provider name from `engines()` (those with `provider` set).
    pub engine: String,
    pub model: String,
    /// The language spoken, as an ISO 639-1 code such as `ja`; detected
    /// when absent.
    pub language: Option<String>,
}

/// A text-to-speech model behind a provider's API.
#[derive(uniffi::Record)]
pub struct Speaker {
    pub engine: String,
    pub model: String,
    /// The provider's name for the voice, e.g. `alloy`.
    pub voice: String,
}

#[derive(uniffi::Record)]
pub struct VoiceSettings {
    pub listen: Option<Listener>,
    pub speak: Option<Speaker>,
}

/// Speech made by the hub's speaker.
#[derive(uniffi::Record)]
pub struct Speech {
    pub audio: Vec<u8>,
    /// The file type of `audio`: `mp3` unless the provider chose `wav`,
    /// `aac`, `ogg` or `flac`.
    pub format: String,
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
}

#[derive(uniffi::Record)]
pub struct Machine {
    pub name: String,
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
    Retrying { reason: String },
    /// The hub no longer knows this device, e.g. after a revoke. It must be
    /// paired again.
    Rejected,
    /// The hub's certificate is not the one from the pairing link: its
    /// identity was reset, or something sits in between. Pair again only
    /// after checking the hub.
    Untrusted { reason: String },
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
}

struct Bridge(Arc<dyn HubObserver>);

impl Observer for Bridge {
    fn status_changed(&self, status: mphant_client::Status) {
        use mphant_client::Status as S;
        self.0.status_changed(match status {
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
        self.0.machine_changed(Machine {
            name: machine.name,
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
                })
                .collect(),
        });
    }

    fn bots_changed(&self, bots: Vec<mphant_protocol::Bot>) {
        self.0.bots_changed(
            bots.into_iter()
                .map(|b| Bot {
                    name: b.name,
                    title: b.title,
                    engine: b.engine,
                    model: b.model,
                    cwd: b.cwd,
                    busy: b.busy,
                    routines: b
                        .routines
                        .into_iter()
                        .map(|r| Routine {
                            schedule: r.schedule(),
                            name: r.name,
                            what: r.what,
                            at: r.at,
                            days: r.days,
                            every: r.every,
                            report: r.report,
                            until: r.until,
                        })
                        .collect(),
                })
                .collect(),
        );
    }

    fn approvals_changed(&self, approvals: Vec<mphant_protocol::Approval>) {
        self.0.approvals_changed(
            approvals
                .into_iter()
                .map(|a| Approval {
                    id: a.id,
                    bot: a.bot,
                    title: a.title,
                    detail: a.detail,
                })
                .collect(),
        );
    }

    fn notice(&self, notice: mphant_client::Notice) {
        self.0.notice(Notice {
            bot: notice.bot,
            title: notice.title,
            body: notice.body,
        });
    }

    fn chat_message(&self, bot: String, message: mphant_protocol::ChatMessage) {
        self.0.chat_message(bot, message.into());
    }

    fn chat_answered(&self, bot: String, seq: u64) {
        self.0.chat_answered(bot, seq);
    }

    fn chat_cleared(&self, bot: String) {
        self.0.chat_cleared(bot);
    }
}

/// The hub address inside a pairing link, for showing which machine a
/// scanned code belongs to before saving it.
#[uniffi::export]
pub fn pairing_link_address(link: String) -> Result<String, HubError> {
    let link: PairingLink = link.parse().map_err(|_| HubError::InvalidLink)?;
    Ok(link.addr)
}

/// A live connection to one machine's hub.
#[derive(uniffi::Object)]
pub struct Hub {
    client: Client,
}

impl Hub {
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
    /// Starts connecting with a pairing link (`mphant://host:port/code`) and
    /// keeps reconnecting until the object is released. Store the link in the
    /// platform's secure storage; it is a credential.
    #[uniffi::constructor]
    pub fn connect(link: String, observer: Arc<dyn HubObserver>) -> Result<Arc<Self>, HubError> {
        let link: PairingLink = link.parse().map_err(|_| HubError::InvalidLink)?;
        let _runtime = RUNTIME.enter();
        Ok(Arc::new(Self {
            client: Client::start(link.addr, link.code, Arc::new(Bridge(observer))),
        }))
    }

    /// Retries a failed connection now instead of after the backoff, e.g.
    /// when the device's network came back. Does nothing while connected.
    pub fn reconnect(&self) {
        self.client.reconnect();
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

    /// The last `lines` lines of the session's terminal.
    pub async fn read(&self, session: String, lines: u32) -> Result<String, HubError> {
        Ok(self
            .call(Command::Read { session, lines })
            .await?
            .unwrap_or_default())
    }

    /// Defines a bot on the hub's machine. `engine` is a harness
    /// (`opencode`, `codex`, `claude`, `gemini`, `omp`, `hermes`) or a model
    /// provider (`openai`, `anthropic`, `google`, `xai`, `openrouter`,
    /// `groq`, `ollama`); a provider needs `model`. `cwd`, if given, is an
    /// existing absolute directory there. Empty `instructions` get a
    /// one-line default.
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
    /// answers it after what it is doing. Pass `spoken` on a voice call:
    /// the bot then answers briefly, in words meant to be heard.
    pub async fn say(&self, bot: String, text: String, spoken: bool) -> Result<(), HubError> {
        self.call(Command::Say { bot, text, spoken }).await?;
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

    /// Replaces a bot's title, engine, model, working directory and
    /// instructions; pass the current values for what should stay. Its
    /// memory, routines and conversation are kept. A changed engine answers
    /// from the next message on.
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
                    provider: e.kind == mphant_protocol::EngineKind::Provider,
                    ready: e.ready,
                })
                .collect()),
            ServerMessage::Failed { message, .. } => Err(HubError::Refused { message }),
            _ => Ok(Vec::new()),
        }
    }

    /// Stores a secret in the hub's vault. A provider's API key is the
    /// secret named like the provider, e.g. `openai`. It cannot be read
    /// back; do not keep a copy.
    pub async fn set_secret(&self, name: String, secret: String) -> Result<(), HubError> {
        self.call(Command::SetSecret { name, secret }).await?;
        Ok(())
    }

    /// Which models this hub uses for voice calls. Where `listen` or
    /// `speak` is absent, the device does that part with what the platform
    /// offers.
    pub async fn voice(&self) -> Result<VoiceSettings, HubError> {
        match self.client.call(Command::Voice).await? {
            ServerMessage::Voice { voice, .. } => Ok(VoiceSettings {
                listen: voice.listen.map(|l| Listener {
                    engine: l.engine,
                    model: l.model,
                    language: l.language,
                }),
                speak: voice.speak.map(|s| Speaker {
                    engine: s.engine,
                    model: s.model,
                    voice: s.voice,
                }),
            }),
            ServerMessage::Failed { message, .. } => Err(HubError::Refused { message }),
            _ => Ok(VoiceSettings { listen: None, speak: None }),
        }
    }

    /// Replaces the voice settings. The provider's API key is the secret
    /// named like its engine; store it with `set_secret` first.
    pub async fn set_voice(&self, voice: VoiceSettings) -> Result<(), HubError> {
        let voice = mphant_protocol::VoiceSettings {
            listen: voice.listen.map(|l| mphant_protocol::Listener {
                engine: l.engine,
                model: l.model,
                language: l.language,
            }),
            speak: voice.speak.map(|s| mphant_protocol::Speaker {
                engine: s.engine,
                model: s.model,
                voice: s.voice,
            }),
        };
        self.call(Command::SetVoice { voice }).await?;
        Ok(())
    }

    /// Turns one recorded utterance into text with the hub's listener.
    /// `format` names the file type of `audio`: `m4a`, `mp3`, `wav`, `webm`,
    /// `ogg` or `flac`. At most 700 000 bytes, so record compressed speech
    /// (AAC or Opus, mono), not raw samples. Refused when the hub has no
    /// listener.
    pub async fn transcribe(&self, audio: Vec<u8>, format: String) -> Result<String, HubError> {
        let audio = BASE64.encode(audio);
        Ok(self
            .call(Command::Transcribe { audio, format })
            .await?
            .unwrap_or_default())
    }

    /// Turns up to 1500 characters into speech with the hub's speaker.
    /// Speak a long reply sentence by sentence, starting while the bot is
    /// still writing. Refused when the hub has no speaker.
    pub async fn speak(&self, text: String) -> Result<Speech, HubError> {
        match self.client.call(Command::Speak { text }).await? {
            ServerMessage::Audio { audio, format, .. } => Ok(Speech {
                audio: BASE64.decode(audio).map_err(|_| HubError::Refused {
                    message: "the hub sent audio that cannot be read".into(),
                })?,
                format,
            }),
            ServerMessage::Failed { message, .. } => Err(HubError::Refused { message }),
            _ => Err(HubError::Refused {
                message: "the hub sent no audio".into(),
            }),
        }
    }

    /// Shows a notice on every device connected to this hub.
    pub async fn notify(&self, title: String, body: String) -> Result<(), HubError> {
        self.call(Command::Notify { title, body }).await?;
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
}
