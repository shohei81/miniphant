//! A hub connection that stays up: it reconnects with backoff and reports
//! what it sees to an observer. This is what the native apps hold.

use std::collections::{HashMap, HashSet};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mphant_protocol::relay::valid_host;
use mphant_protocol::{
    Approval, Bot, BrowserFrame, ChatMessage, Command, PairingLink, ServerMessage, Session,
};
use tokio::sync::{Notify, mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep};

use crate::{Answer, Connection, Error, Received, Result, Route, unknown_to_hub};

const FIRST_RETRY: Duration = Duration::from_secs(1);
const SLOWEST_RETRY: Duration = Duration::from_secs(30);

/// How a quiet connection is checked, so one that a NAT or a Wi-Fi network
/// dropped without a word is noticed and made again. After `after` without
/// a word from the hub the client pings it; if the hub has not answered
/// within `within`, the connection counts as lost. A connection that is
/// gone is thus noticed at most `after + within` after it last carried
/// anything. Hubs of every version answer pings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeepAlive {
    pub after: Duration,
    pub within: Duration,
}

impl Default for KeepAlive {
    /// 20 s and 10 s: a lost connection is noticed within half a minute,
    /// and the ping keeps a NAT's mapping alive, at one small message each
    /// way per 20 s of quiet.
    fn default() -> Self {
        Self {
            after: Duration::from_secs(20),
            within: Duration::from_secs(10),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Machine {
    pub name: String,
    /// Protocol version advertised by the hub in Welcome.
    pub protocol: u32,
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
    /// Names it in [`Command::SeenNotice`] and
    /// [`Observer::notices_seen`]; 0 from a hub that does not say what was
    /// seen.
    pub id: u64,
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
    /// A new message in the conversation of a session this connection
    /// follows ([`Command::SessionChat`]), or a newer version of the message
    /// with the same `seq`.
    fn session_chat_message(&self, session: String, message: ChatMessage);
    /// The followed session went on in another conversation, or the client
    /// read it anew on a new connection: forget its messages; the ones
    /// that follow are the conversation. The client follows its sessions
    /// again on each new connection itself; an app that asks for one again
    /// there gets the conversation without the hub reading it twice.
    fn session_chat_cleared(&self, session: String);
    /// What the bot says on the voice call, to be played in order: raw
    /// audio at the call's sample rate, mono, 16-bit little-endian.
    fn call_audio(&self, audio: Vec<u8>);
    /// The user spoke over the bot: drop the audio not played yet.
    fn call_interrupted(&self);
    /// The voice call is over, for `reason` unless the client ended it.
    fn call_ended(&self, reason: Option<String>);
    /// The conversation with `bot` was seen on some device down to the
    /// message `seq`: clear the notifications of its messages up to there.
    fn chat_seen(&self, bot: String, seq: u64) {
        let _ = (bot, seq);
    }
    /// These notices were seen on some device: clear their notifications.
    fn notices_seen(&self, notices: Vec<u64>) {
        let _ = notices;
    }
    /// The hub moved to another relay, or stopped using one: `link` is the
    /// pairing link with the relay it named. Store it in place of the
    /// link the client was started with, so the next start tries that
    /// relay. The client already uses it from its next connection on.
    fn relay_changed(&self, link: PairingLink) {
        let _ = link;
    }
    /// A picture of the bot's browser this connection watches
    /// ([`Command::WatchBrowser`]), as a JPEG. Show it, then send
    /// [`Command::FrameSeen`] with its `seq` for the next one.
    fn browser_frame(&self, frame: BrowserFrame, jpeg: Vec<u8>) {
        let _ = (frame, jpeg);
    }
    /// No more frames of the bot's browser come: it was closed, or the
    /// connection was lost. Watch again once connected, if it is still
    /// open ([`Bot::browser`]).
    fn browser_closed(&self, bot: String) {
        let _ = bot;
    }
}

type Reply = oneshot::Sender<Result<Answer>>;
/// A command, the bytes that go with it, and where its answer goes.
type Queued = (Command, Option<Vec<u8>>, Reply);

/// Pieces of microphone audio that may wait for the connection.
const AUDIO_BACKLOG: usize = 64;

pub struct Client {
    commands: mpsc::Sender<Queued>,
    audio: mpsc::Sender<Vec<u8>>,
    shared: Arc<Shared>,
    task: JoinHandle<()>,
}

/// What the client's handle and its background task both see.
#[derive(Default)]
struct Shared {
    retry_now: Notify,
    route: Mutex<Option<Route>>,
    /// The relay the user chose for this machine, over the one the hub
    /// names.
    relay: Mutex<Option<String>>,
}

impl Client {
    /// Starts connecting in the background. Must be called inside a Tokio
    /// runtime. Dropping the client closes the connection.
    pub fn start(link: PairingLink, observer: Arc<dyn Observer>) -> Self {
        Self::start_with(link, observer, KeepAlive::default())
    }

    /// Like [`start`](Self::start), checking a quiet connection as
    /// `keep_alive` says.
    pub fn start_with(
        link: PairingLink,
        observer: Arc<dyn Observer>,
        keep_alive: KeepAlive,
    ) -> Self {
        let (commands, queue) = mpsc::channel(16);
        let (audio, heard) = mpsc::channel(AUDIO_BACKLOG);
        let shared = Arc::new(Shared::default());
        let task = tokio::spawn(run(
            link,
            observer,
            queue,
            heard,
            keep_alive,
            shared.clone(),
        ));
        Self {
            commands,
            audio,
            shared,
            task,
        }
    }

    /// Ends the wait before the next connection attempt, e.g. when the
    /// device's network came back. While connected through the relay, tries
    /// the direct address instead and moves over when it answers, unless a
    /// call is on or a command is waiting for its answer. Asked while the
    /// client is between those, as just after connecting, it is kept for
    /// the next of them rather than lost.
    pub fn reconnect(&self) {
        self.shared.retry_now.notify_one();
    }

    /// Reaches the hub through the relay `host` from the next connection
    /// attempt on, whatever relay the link or the hub names; `None` goes
    /// back to those. For a hub whose relay moved while this device was
    /// away. Like the link's relay, the host is trusted with nothing but
    /// carrying the pinned session.
    pub fn set_relay(&self, host: Option<String>) {
        *self.shared.relay.lock().expect("relay lock") = host;
        self.reconnect();
    }

    /// How the client reaches the hub right now; `None` while not
    /// connected.
    pub fn route(&self) -> Option<Route> {
        *self.shared.route.lock().expect("route lock")
    }

    /// Sends a command and waits for its reply. Fails at once while
    /// disconnected instead of queueing: a prompt delivered minutes late is
    /// worse than one that visibly failed.
    pub async fn call(&self, command: Command) -> Result<ServerMessage> {
        Ok(self.exchange(command, None).await?.0)
    }

    /// Like [`call`](Self::call), for the commands that move an archive:
    /// `data` is the piece that goes with [`Command::Push`], and the answer
    /// to [`Command::Pull`] comes with its piece.
    pub async fn exchange(&self, command: Command, data: Option<Vec<u8>>) -> Result<Answer> {
        let (reply, answer) = oneshot::channel();
        let lost = || Error::Closed("connection lost".into());
        self.commands
            .send((command, data, reply))
            .await
            .map_err(|_| lost())?;
        answer.await.map_err(|_| lost())?
    }

    /// Shows a notice on every device connected to the hub, this one
    /// included, which hears it through [`Observer::notice`]. Answers with
    /// the notice's [`Notice::id`], which tells it from another device's
    /// notice with the same words; none from a hub too old to name it. The
    /// outer error is the connection's, the inner one the hub's refusal in
    /// its words.
    pub async fn notify(&self, title: String, body: String) -> Result<Result<Option<u64>, String>> {
        notice_shown(self.call(Command::Notify { title, body }).await?)
    }
}

/// The notice a [`Command::Notify`] showed, from the hub's answer to it.
fn notice_shown(answer: ServerMessage) -> Result<Result<Option<u64>, String>> {
    match answer {
        ServerMessage::Done { notice, .. } => Ok(Ok(notice)),
        ServerMessage::Failed { message, .. } => Ok(Err(message)),
        other => Err(Error::Protocol(format!("a notice answered with {other:?}"))),
    }
}

impl Client {
    /// Hands over what the microphone hears during a voice call. Never
    /// waits: audio the connection cannot take in time is dropped, which
    /// is better for a call than hearing it late.
    pub fn send_audio(&self, audio: Vec<u8>) {
        let _ = self.audio.try_send(audio);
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

/// The link to connect with: the one the client holds, through the relay
/// the user chose instead of its own if they chose one.
fn chosen(link: &PairingLink, shared: &Shared) -> PairingLink {
    let mut link = link.clone();
    if let Some(relay) = shared.relay.lock().expect("relay lock").clone() {
        link.relay = Some(relay);
    }
    link
}

async fn run(
    mut link: PairingLink,
    observer: Arc<dyn Observer>,
    mut queue: mpsc::Receiver<Queued>,
    mut heard: mpsc::Receiver<Vec<u8>>,
    keep_alive: KeepAlive,
    shared: Arc<Shared>,
) {
    let mut retry = FIRST_RETRY;
    // The sessions followed, with how many messages were asked for. A hub
    // follows them per connection, so each new one follows them again.
    let mut following = HashMap::new();
    // A direct connection found while on the relay, taken over at once.
    let mut moved = None;
    loop {
        let attempt = match moved.take() {
            Some(hub) => Ok(hub),
            None => {
                observer.status_changed(Status::Connecting);
                Connection::open(&chosen(&link, &shared)).await
            }
        };
        let error = match attempt {
            Ok(mut hub) => {
                *shared.route.lock().expect("route lock") = Some(hub.route());
                observer.status_changed(Status::Connected);
                retry = FIRST_RETRY;
                // Nothing recorded before this connection belongs on it.
                while heard.try_recv().is_ok() {}
                let ended = pump(
                    &mut hub,
                    &mut link,
                    &mut following,
                    &*observer,
                    &mut queue,
                    &mut heard,
                    &shared,
                    keep_alive,
                )
                .await;
                *shared.route.lock().expect("route lock") = None;
                match ended {
                    Ended::Moved(direct) => {
                        moved = Some(direct);
                        continue;
                    }
                    Ended::Lost(e) => e,
                }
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
                () = shared.retry_now.notified(), if !fatal => break true,
                queued = queue.recv() => match queued {
                    Some((_, _, reply)) => refuse(reply),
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

/// Puts a message of a followed session into its conversation as the hub
/// means it: a known `seq` replaced, a new one in its place, and the oldest
/// beyond `limit` dropped.
fn keep(messages: &mut Vec<ChatMessage>, message: ChatMessage, limit: u32) {
    match messages.binary_search_by_key(&message.seq, |m| m.seq) {
        Ok(at) => messages[at] = message,
        Err(at) => messages.insert(at, message),
    }
    let over = messages.len().saturating_sub(limit as usize);
    messages.drain(..over);
}

/// How a connection ended.
enum Ended {
    Lost(Error),
    /// The hub answered directly while this connection went through the
    /// relay; the direct connection replaces it.
    Moved(Connection),
}

type Probe = Pin<Box<dyn Future<Output = Result<Connection>> + Send>>;

/// Relays messages both ways until the connection fails.
#[allow(clippy::too_many_arguments)]
async fn pump(
    hub: &mut Connection,
    link: &mut PairingLink,
    following: &mut HashMap<String, u32>,
    observer: &dyn Observer,
    queue: &mut mpsc::Receiver<Queued>,
    heard: &mut mpsc::Receiver<Vec<u8>>,
    shared: &Shared,
    keep_alive: KeepAlive,
) -> Ended {
    // The relay a hub moves to reaches this device while it is connected
    // in any way; a hub too old to say keeps the link's.
    if hub.supports(&Command::FollowRelay)
        && let Err(e) = hub.send(Command::FollowRelay).await
    {
        return Ended::Lost(e);
    }
    // The sessions followed on an earlier connection, followed on this one
    // by the request with each id. A new connection may come without the
    // app noticing, as on a move from the relay to the direct address, so
    // the history that answers is passed on as the conversation read anew,
    // unless the app asked for the session meanwhile: then it answers that.
    let mut resumed: HashMap<u64, String> = HashMap::new();
    // The conversations passed on that way, as they have gone on since,
    // with the number of messages asked for, until the app asks for the
    // session on this connection too: what it is answered with instead of
    // a second history from the hub (#59).
    let mut passed: HashMap<String, (u32, Vec<ChatMessage>)> = HashMap::new();
    for (session, &limit) in following.iter() {
        let follow = Command::SessionChat {
            session: session.clone(),
            limit,
        };
        match hub.send(follow).await {
            Ok(id) => {
                resumed.insert(id, session.clone());
            }
            Err(e) => return Ended::Lost(e),
        }
    }
    // The app's requests to follow a session, by id, until answered.
    let mut asked: HashMap<u64, String> = HashMap::new();
    let mut waiting: HashMap<u64, Reply> = HashMap::new();
    // The request that asked for a call, and whether the call is on.
    let mut calling: Option<u64> = None;
    let mut in_call = false;
    // The bot whose browser this connection watches, and those it took
    // over: like a call, they live and end with the connection.
    let mut watching: Option<String> = None;
    let mut holding: HashSet<String> = HashSet::new();
    // When the hub is next to be pinged, or found silent; and when it was
    // pinged, while that ping is unanswered.
    let check = sleep(keep_alive.after);
    tokio::pin!(check);
    let mut pinged: Option<Instant> = None;
    // A try of the direct address while on the relay.
    let mut probe: Option<Probe> = None;
    let error = loop {
        tokio::select! {
            () = &mut check => {
                let heard = hub.last_heard();
                // Anything at all from the hub since the ping answers it.
                if pinged.is_some_and(|at| heard >= at) {
                    pinged = None;
                }
                let now = Instant::now();
                if pinged.is_some() {
                    break Error::Unreachable("the hub stopped answering".into());
                } else if now >= heard + keep_alive.after {
                    if let Err(e) = hub.ping().await {
                        break e;
                    }
                    pinged = Some(now);
                    check.as_mut().reset(now + keep_alive.within);
                } else {
                    check.as_mut().reset(heard + keep_alive.after);
                }
            }
            () = shared.retry_now.notified(), if hub.route() == Route::Relay && !link.addr.is_empty() && probe.is_none() => {
                let (addr, code) = (link.addr.clone(), link.code.clone());
                probe = Some(Box::pin(async move { Connection::connect(&addr, &code).await }));
            }
            tried = async { probe.as_mut().expect("probe is running").await }, if probe.is_some() => {
                probe = None;
                // Moving would end the call or lose an answer on the way.
                if let Ok(direct) = tried
                    && !in_call
                    && watching.is_none()
                    && holding.is_empty()
                    && calling.is_none()
                    && waiting.is_empty()
                {
                    return Ended::Moved(direct);
                }
            }
            received = hub.receive() => match received {
                Err(e) => break e,
                Ok(Received::Audio(audio)) => observer.call_audio(audio),
                Ok(Received::Frame { frame, jpeg }) => observer.browser_frame(frame, jpeg),
                Ok(Received::Chunk { id, data }) => {
                    if let Some(caller) = waiting.remove(&id) {
                        let bytes = data.len() as u32;
                        let _ = caller.send(Ok((ServerMessage::Chunk { id, bytes }, data)));
                    }
                }
                Ok(Received::Message(message)) => match message {
                    ServerMessage::CallInterrupted => observer.call_interrupted(),
                    ServerMessage::BrowserClosed { bot } => {
                        if watching.as_ref() == Some(&bot) {
                            watching = None;
                        }
                        observer.browser_closed(bot);
                    }
                    ServerMessage::CallEnded { reason } => {
                        in_call = false;
                        observer.call_ended(reason);
                    }
                    ServerMessage::Sessions { machine, online, sessions } => {
                        observer.machine_changed(Machine {
                            name: machine,
                            protocol: hub.protocol,
                            online,
                            control: hub.control(),
                            herdr_socket: hub.herdr_socket().to_owned(),
                            sessions,
                        });
                    }
                    ServerMessage::Bots { bots } => observer.bots_changed(bots),
                    ServerMessage::Approvals { approvals } => observer.approvals_changed(approvals),
                    ServerMessage::Notice { bot, title, body, id } => {
                        observer.notice(Notice { bot, title, body, id });
                    }
                    ServerMessage::Seen { bot, seq } => observer.chat_seen(bot, seq),
                    ServerMessage::NoticesSeen { notices } => observer.notices_seen(notices),
                    ServerMessage::Relay { host } => {
                        // A link must keep some way to the hub.
                        let usable = match &host {
                            Some(host) => valid_host(host),
                            None => !link.addr.is_empty(),
                        };
                        if usable && link.relay != host {
                            link.relay = host;
                            observer.relay_changed(link.clone());
                        }
                    }
                    ServerMessage::Chat { bot, message } => observer.chat_message(bot, message),
                    ServerMessage::Answered { bot, seq } => observer.chat_answered(bot, seq),
                    ServerMessage::Cleared { bot } => observer.chat_cleared(bot),
                    ServerMessage::SessionChat { session, message } => {
                        if let Some((limit, held)) = passed.get_mut(&session) {
                            keep(held, message.clone(), *limit);
                        }
                        observer.session_chat_message(session, message);
                    }
                    ServerMessage::SessionCleared { session } => {
                        if let Some((_, held)) = passed.get_mut(&session) {
                            held.clear();
                        }
                        observer.session_chat_cleared(session);
                    }
                    reply => {
                        let id = reply.reply_id();
                        // Answered as the app's own request if it took it over.
                        if let Some(session) = id.and_then(|id| resumed.remove(&id))
                            && !id.is_some_and(|id| asked.contains_key(&id))
                        {
                            match (reply, following.get(&session).copied()) {
                                // Unless the app left it meanwhile.
                                (ServerMessage::SessionHistory { messages, .. }, Some(limit)) => {
                                    observer.session_chat_cleared(session.clone());
                                    for message in &messages {
                                        observer.session_chat_message(session.clone(), message.clone());
                                    }
                                    passed.insert(session, (limit, messages));
                                }
                                (ServerMessage::SessionHistory { .. }, None) => {}
                                _ => {
                                    following.remove(&session);
                                }
                            }
                            continue;
                        }
                        if let Some(session) = id.and_then(|id| asked.remove(&id))
                            && !matches!(reply, ServerMessage::SessionHistory { .. })
                        {
                            following.remove(&session);
                        }
                        if id.is_some() && id == calling.take_if(|asked| Some(*asked) == id) {
                            in_call = matches!(reply, ServerMessage::Done { .. });
                        }
                        if let Some(caller) = id.and_then(|id| waiting.remove(&id)) {
                            let _ = caller.send(Ok((reply, Vec::new())));
                        }
                    }
                },
            },
            queued = queue.recv() => match queued {
                None => break Error::Closed("client stopped".into()),
                // Sending it would cost the connection.
                Some((command, _, reply)) if !hub.supports(&command) => {
                    let _ = reply.send(Ok((unknown_to_hub(), Vec::new())));
                }
                // The app asks for a session the client followed again on
                // this connection: the hub is not asked twice. Its history
                // answers the app if still on the way, else the
                // conversation as passed on.
                Some((Command::SessionChat { session, limit }, _, reply))
                    if following.get(&session) == Some(&limit)
                        && (passed.contains_key(&session)
                            || resumed.iter().any(|(id, s)| *s == session && !asked.contains_key(id))) =>
                {
                    if let Some((_, messages)) = passed.remove(&session) {
                        let history = ServerMessage::SessionHistory { id: 0, session, messages };
                        let _ = reply.send(Ok((history, Vec::new())));
                    } else if let Some(id) = resumed
                        .iter()
                        .find(|&(id, s)| *s == session && !asked.contains_key(id))
                        .map(|(&id, _)| id)
                    {
                        asked.insert(id, session);
                        waiting.insert(id, reply);
                    }
                }
                Some((command, data, reply)) => {
                    let starts = matches!(command, Command::StartCall { .. });
                    let follows = match &command {
                        Command::SessionChat { session, .. } => Some(session.clone()),
                        _ => None,
                    };
                    match &command {
                        Command::SessionChat { session, limit } => {
                            following.insert(session.clone(), *limit);
                            passed.remove(session);
                        }
                        Command::LeaveSessionChat { session } => {
                            following.remove(session);
                            passed.remove(session);
                        }
                        Command::EndCall => in_call = false,
                        Command::WatchBrowser { bot } => watching = Some(bot.clone()),
                        Command::LeaveBrowser { bot } if watching.as_ref() == Some(bot) => watching = None,
                        Command::TakeOver { bot } => {
                            holding.insert(bot.clone());
                        }
                        Command::HandBack { bot } => {
                            holding.remove(bot);
                        }
                        _ => {}
                    }
                    match hub.send_with(command, data).await {
                        Ok(id) => {
                            if starts {
                                calling = Some(id);
                            }
                            if let Some(session) = follows {
                                asked.insert(id, session);
                            }
                            waiting.insert(id, reply);
                        }
                        Err(e) => {
                            refuse(reply);
                            break e;
                        }
                    }
                }
            },
            Some(audio) = heard.recv() => {
                if let Err(e) = hub.send_audio(audio).await {
                    break e;
                }
            }
        }
    };
    // A call does not outlive its connection; say so rather than go silent.
    if in_call {
        observer.call_ended(Some("the connection to the machine was lost".into()));
    }
    if let Some(bot) = watching {
        observer.browser_closed(bot);
    }
    Ended::Lost(error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notify_answers_with_the_notice_it_showed() {
        let done = |notice| ServerMessage::Done { id: 3, notice };
        assert_eq!(notice_shown(done(Some(17))).unwrap(), Ok(Some(17)));
        // An older hub does not name it.
        assert_eq!(notice_shown(done(None)).unwrap(), Ok(None));
        let refusal = ServerMessage::Failed {
            id: 3,
            message: "no".into(),
            refusal: None,
        };
        assert_eq!(notice_shown(refusal).unwrap(), Err("no".to_owned()));
        let other = ServerMessage::Text {
            id: 3,
            text: "x".into(),
        };
        assert!(matches!(notice_shown(other), Err(Error::Protocol(_))));
    }
}
