//! A hub connection that stays up: it reconnects with backoff and reports
//! what it sees to an observer. This is what the native apps hold.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use mphant_protocol::{Approval, Bot, ChatMessage, Command, PairingCode, ServerMessage, Session};
use tokio::sync::{Notify, mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::sleep;

use crate::{Connection, Error, Result};

const FIRST_RETRY: Duration = Duration::from_secs(1);
const SLOWEST_RETRY: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Machine {
    pub name: String,
    /// False while the hub cannot reach herdr.
    pub online: bool,
    /// Whether this device may send prompts and keys and manage bots.
    pub control: bool,
    /// The herdr socket the hub follows, as a path on the hub's machine.
    pub herdr_socket: String,
    pub sessions: Vec<Session>,
}

#[derive(Debug, Clone)]
pub enum Status {
    Connecting,
    Connected,
    /// The connection failed and will be tried again.
    Retrying(Error),
    /// The hub refused this device or failed the certificate check. Retrying
    /// cannot help; the device must be paired again.
    Stopped(Error),
}

/// Something a bot or another device wants the user to see now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    /// The bot that sent it, when a bot did.
    pub bot: Option<String>,
    pub title: String,
    pub body: String,
}

/// Called from the client's background task; implementations must not block.
pub trait Observer: Send + Sync + 'static {
    fn status_changed(&self, status: Status);
    fn machine_changed(&self, machine: Machine);
    fn bots_changed(&self, bots: Vec<Bot>);
    /// Everything that waits for the user's decision right now.
    fn approvals_changed(&self, approvals: Vec<Approval>);
    fn notice(&self, notice: Notice);
    /// A new message in a bot's conversation, or a newer version of the
    /// message with the same `seq`.
    fn chat_message(&self, bot: String, message: ChatMessage);
    /// The bot finished answering the message `seq`, successfully or not.
    fn chat_answered(&self, bot: String, seq: u64);
    /// The bot's conversation was started over.
    fn chat_cleared(&self, bot: String);
}

type Reply = oneshot::Sender<Result<ServerMessage>>;

pub struct Client {
    commands: mpsc::Sender<(Command, Reply)>,
    retry_now: Arc<Notify>,
    task: JoinHandle<()>,
}

impl Client {
    /// Starts connecting in the background. Must be called inside a Tokio
    /// runtime. Dropping the client closes the connection.
    pub fn start(addr: String, code: PairingCode, observer: Arc<dyn Observer>) -> Self {
        let (commands, queue) = mpsc::channel(16);
        let retry_now = Arc::new(Notify::new());
        let task = tokio::spawn(run(addr, code, observer, queue, retry_now.clone()));
        Self {
            commands,
            retry_now,
            task,
        }
    }

    /// Ends the wait before the next connection attempt, e.g. when the
    /// device's network came back. Does nothing while connected.
    pub fn reconnect(&self) {
        self.retry_now.notify_waiters();
    }

    /// Sends a command and waits for its reply. Fails at once while
    /// disconnected instead of queueing: a prompt delivered minutes late is
    /// worse than one that visibly failed.
    pub async fn call(&self, command: Command) -> Result<ServerMessage> {
        let (reply, answer) = oneshot::channel();
        let lost = || Error::Closed("connection lost".into());
        self.commands
            .send((command, reply))
            .await
            .map_err(|_| lost())?;
        answer.await.map_err(|_| lost())?
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn refuse(reply: Reply) {
    let _ = reply.send(Err(Error::Closed("not connected".into())));
}

async fn run(
    addr: String,
    code: PairingCode,
    observer: Arc<dyn Observer>,
    mut queue: mpsc::Receiver<(Command, Reply)>,
    retry_now: Arc<Notify>,
) {
    let mut retry = FIRST_RETRY;
    loop {
        observer.status_changed(Status::Connecting);
        let error = match Connection::connect(&addr, &code).await {
            Ok(mut hub) => {
                observer.status_changed(Status::Connected);
                retry = FIRST_RETRY;
                pump(&mut hub, &*observer, &mut queue).await
            }
            Err(e) => e,
        };
        let fatal = matches!(error, Error::Rejected | Error::Untrusted(_));
        if fatal {
            observer.status_changed(Status::Stopped(error));
        } else {
            observer.status_changed(Status::Retrying(error));
        }
        let wait = sleep(retry);
        tokio::pin!(wait);
        let hurried = loop {
            tokio::select! {
                () = &mut wait, if !fatal => break false,
                () = retry_now.notified(), if !fatal => break true,
                queued = queue.recv() => match queued {
                    Some((_, reply)) => refuse(reply),
                    None => return,
                },
            }
        };
        retry = if hurried {
            FIRST_RETRY
        } else {
            (retry * 2).min(SLOWEST_RETRY)
        };
    }
}

/// Relays messages both ways until the connection fails.
async fn pump(
    hub: &mut Connection,
    observer: &dyn Observer,
    queue: &mut mpsc::Receiver<(Command, Reply)>,
) -> Error {
    let mut waiting: HashMap<u64, Reply> = HashMap::new();
    loop {
        tokio::select! {
            message = hub.recv() => match message {
                Err(e) => return e,
                Ok(ServerMessage::Sessions { machine, online, sessions }) => {
                    observer.machine_changed(Machine {
                        name: machine,
                        online,
                        control: hub.control(),
                        herdr_socket: hub.herdr_socket().to_owned(),
                        sessions,
                    });
                }
                Ok(ServerMessage::Bots { bots }) => observer.bots_changed(bots),
                Ok(ServerMessage::Approvals { approvals }) => {
                    observer.approvals_changed(approvals);
                }
                Ok(ServerMessage::Notice { bot, title, body }) => {
                    observer.notice(Notice { bot, title, body });
                }
                Ok(ServerMessage::Chat { bot, message }) => observer.chat_message(bot, message),
                Ok(ServerMessage::Answered { bot, seq }) => observer.chat_answered(bot, seq),
                Ok(ServerMessage::Cleared { bot }) => observer.chat_cleared(bot),
                Ok(reply) => {
                    if let Some(caller) = reply.reply_id().and_then(|id| waiting.remove(&id)) {
                        let _ = caller.send(Ok(reply));
                    }
                }
            },
            queued = queue.recv() => match queued {
                None => return Error::Closed("client stopped".into()),
                Some((command, reply)) => match hub.send(command).await {
                    Ok(id) => {
                        waiting.insert(id, reply);
                    }
                    Err(e) => {
                        refuse(reply);
                        return e;
                    }
                },
            },
        }
    }
}
