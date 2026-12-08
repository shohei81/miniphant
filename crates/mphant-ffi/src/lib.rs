//! Swift and Kotlin bindings for the Miniphant client core.
//!
//! The apps hold one [`Hub`] per machine. It keeps the connection alive on a
//! background runtime and reports to a [`HubObserver`] implemented in the
//! app's own language.

use std::fmt;
use std::sync::{Arc, LazyLock};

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
    /// Name of the bot this session belongs to, if a bot started it.
    pub bot: Option<String>,
}

/// A named agent definition that keeps its instructions and memory across
/// sessions and harnesses.
#[derive(uniffi::Record)]
pub struct Bot {
    /// Identifier: 1 to 32 of `a-z`, `0-9` and `-`.
    pub name: String,
    pub title: String,
    pub harness: String,
    /// Where the bot works; its own directory when absent.
    pub cwd: Option<String>,
    /// [`Session::id`] of the bot's running session, if any.
    pub session: Option<String>,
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

/// A bot's request to use an app that waits for the user's decision.
#[derive(uniffi::Record)]
pub struct Approval {
    /// Pass it to [`Hub::decide`].
    pub id: u64,
    /// The bot that asked, when a bot did.
    pub bot: Option<String>,
    pub app: String,
    pub tool: String,
    /// The tool's arguments as indented JSON, shortened if very long. Show
    /// them: they are what the user approves.
    pub arguments: String,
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
    /// The complete list of app calls waiting for the user's decision, on
    /// connect and whenever it changes. Notify the user about ids not seen
    /// before; an id that is gone was answered, withdrawn or timed out.
    fn approvals_changed(&self, approvals: Vec<Approval>);
    /// Show it as a notification; notices are not sent again.
    fn notice(&self, notice: Notice);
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
                    bot: s.bot,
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
                    harness: b.harness,
                    cwd: b.cwd,
                    session: b.session,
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
                    app: a.app,
                    tool: a.tool,
                    arguments: a.arguments,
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

    /// Defines a bot on the hub's machine. `harness` is a herdr agent kind
    /// such as `claude` or `codex`; `cwd`, if given, is an existing absolute
    /// directory there. Empty `instructions` get a one-line default.
    pub async fn create_bot(
        &self,
        name: String,
        title: String,
        harness: String,
        cwd: Option<String>,
        instructions: String,
    ) -> Result<(), HubError> {
        self.call(Command::CreateBot {
            name,
            title,
            harness,
            cwd,
            instructions,
        })
        .await?;
        Ok(())
    }

    /// Deletes a bot's definition and memory. Its session, if running,
    /// continues as an ordinary session.
    pub async fn remove_bot(&self, bot: String) -> Result<(), HubError> {
        self.call(Command::RemoveBot { bot }).await?;
        Ok(())
    }

    /// Makes sure the bot's session is running. The session appears in the
    /// next `machine_changed`, and `bots_changed` reports its id.
    pub async fn start_bot(&self, bot: String) -> Result<(), HubError> {
        self.call(Command::StartBot { bot }).await?;
        Ok(())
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

    /// Answers a pending approval: `allow` lets the app call run, otherwise
    /// the bot is told the user denied it.
    pub async fn decide(&self, approval: u64, allow: bool) -> Result<(), HubError> {
        self.call(Command::Decide { approval, allow }).await?;
        Ok(())
    }
}
