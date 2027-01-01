//! Serving devices: the TLS and WebSocket handshake, one device's
//! connection, and the hub's own startup and accept loop.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::fmt;
use std::future::poll_fn;
use std::io::ErrorKind;
use std::net::SocketAddr;
use std::ops::Bound::{Excluded, Included, Unbounded};
use std::pin::pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{self, Poll, ready};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use futures_util::{Sink, SinkExt, StreamExt};
use mphant_client::circle::Book;
use mphant_protocol::circle::{Id, Joiner, Letter, MAX_LETTER, MEMBER_PATH};
use mphant_protocol::diagnostics::{ConnectionWay, TroubleKind, read_user_agent};
use mphant_protocol::login::{
    Address, ENROLL_PATH, Enroll, Enrolling, Invitation, is_tailscales, ticket,
};
use mphant_protocol::stream::Frame;
use mphant_protocol::{
    Command, DeviceKind, MAX_FOUND, MAX_MESSAGE_BYTES, PROTOCOL_VERSION, Request, ServerMessage,
    Session, Why, hex,
};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpListener, TcpStream};
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{Semaphore, broadcast, mpsc, watch};
use tokio::task::{JoinSet, spawn_blocking};
use tokio::time::{Instant, timeout};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::error::ProtocolError;
use tokio_tungstenite::tungstenite::handshake::server::{
    ErrorResponse, Request as Upgrade, Response,
};
use tokio_tungstenite::tungstenite::http::StatusCode;
use tokio_tungstenite::tungstenite::http::header::{AUTHORIZATION, USER_AGENT};
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::protocol::{CloseFrame, Role, WebSocketConfig};
use tokio_tungstenite::tungstenite::{Bytes, Error as WsError, Message};

use crate::ask::Asks;
use crate::circle::Standing;
use crate::connect::{self, Tunnels};
use crate::devices::{self, Device, Revoker};
use crate::diagnostics::Troubles;
use crate::dispatch::{failed, permit, serialize};
use crate::follow::{Change, Followed, History, SessionEvent};
use crate::identity::Identity;
use crate::nearby::{Hold, Wanted};
use crate::pace::Pace;
use crate::peer::{self, Admitted, Peer};
use crate::refusal::refuse;
use crate::terminals::{Setup, Shown, Terminals, View, unix_now};
use crate::transcript::KEPT;
use crate::transfer::{self, Download, Upload};
use crate::worktree::Reader;
use crate::{
    Config, EVENT_BACKLOG, HANDSHAKE_TIMEOUT, Hub, MAX_CONNECTIONS, MAX_FROM_ELSEWHERE,
    MAX_PER_DEVICE, awake, circle, files, search, seen, store,
};

/// Sessions one connection may follow at once.
const MAX_FOLLOWED: usize = 32;
/// Terminals shown and files under way on one connection at once.
const MAX_CHANNELS: usize = 64;
/// Answers that may wait for the device to read them; it is not heard
/// further until it does.
const MAX_WAITING: usize = 64;
/// Requests of a connection worked on at once. Until some are done, nothing
/// more is read from it.
const MAX_UNDER_WAY: usize = 32;
/// How long a revoked device may take to hear so.
const GOODBYE: Duration = Duration::from_secs(5);

/// Where a connection comes from.
#[derive(Clone, Copy)]
pub(crate) enum Origin {
    /// This machine: its apps, `mph`, and what comes through SSH.
    Here(SocketAddr),
    /// Another machine, which proved the key `id`.
    Peer { id: [u8; 32], from: SocketAddr },
}

impl fmt::Display for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Here(addr) => addr.fmt(f),
            Self::Peer { from, .. } => from.fmt(f),
        }
    }
}

impl Origin {
    fn from(&self) -> SocketAddr {
        match self {
            Self::Here(from) | Self::Peer { from, .. } => *from,
        }
    }
}

/// Whom a connection is for.
enum Who {
    Device(Device),
    /// One that has an invitation, to be paired.
    New(Admitted, [u8; 32]),
    /// One with this key that says it is one of the user's devices.
    Member([u8; 32]),
}

/// A connection that was let in.
struct Came<S> {
    ws: WebSocketStream<TlsStream<S>>,
    who: Who,
    /// The version of Miniphant it is from, and whether it came over SSH, as
    /// it says.
    client: Option<(String, bool)>,
}

/// A connection that was not let in.
struct Refusal {
    status: StatusCode,
    /// What it hears.
    said: &'static str,
    /// What the user of this machine is told; none for `mphd join`, which only
    /// asks whether the hub is there.
    why: Option<String>,
}

/// Notes when a device was last connected, as it connects and as it leaves,
/// however its connection ends; and that it is connected meanwhile.
struct Presence {
    hub: Arc<Hub>,
    token_sha256: String,
    held: Arc<Semaphore>,
    tunnels: Arc<Semaphore>,
    /// Its [`One::number`].
    number: u64,
}

/// The connections of one device.
pub(crate) struct Connected {
    /// The oldest first.
    pub connections: Vec<One>,
    /// Room for files the device did not take yet, on all of them together.
    held: Arc<Semaphore>,
    /// Room for connections to programs, on all of them together.
    tunnels: Arc<Semaphore>,
}

/// One of them, for [`Command::Diagnostics`].
pub(crate) struct One {
    number: u64,
    origin: Origin,
    /// In seconds since the Unix epoch.
    pub since: u64,
    pub version: Option<String>,
    ssh: bool,
}

impl One {
    /// How it comes, and from which address of another machine. What comes
    /// through SSH looks as if it came from this one: the device says it, and
    /// one of an earlier version is there only if it is `elsewhere`.
    pub fn way(&self, elsewhere: bool) -> (ConnectionWay, Option<String>) {
        match self.origin {
            Origin::Here(_) if self.ssh || self.version.is_none() && elsewhere => {
                (ConnectionWay::Ssh, None)
            }
            Origin::Here(_) => (ConnectionWay::Here, None),
            Origin::Peer { from, .. } => {
                let way = match is_tailscales(from.ip()) {
                    true => ConnectionWay::Tailscale,
                    false => ConnectionWay::Network,
                };
                (way, Some(from.ip().to_string()))
            }
        }
    }
}

impl Presence {
    /// None when the device has too many connections already.
    fn new(
        hub: &Arc<Hub>,
        device: &Device,
        origin: Origin,
        client: Option<(String, bool)>,
    ) -> Option<Self> {
        let (held, tunnels, number) = {
            let mut connected = hub.connected.lock().expect("connected lock");
            let connections = connected
                .entry(device.token_sha256.clone())
                .or_insert_with(|| Connected {
                    connections: Vec::new(),
                    held: Arc::new(Semaphore::new(transfer::HELD)),
                    tunnels: Arc::new(Semaphore::new(connect::MOST)),
                });
            let all = &mut connections.connections;
            if all.len() >= MAX_PER_DEVICE {
                return None;
            }
            let number = all.last().map_or(0, |last| last.number + 1);
            let (version, ssh) = client.unzip();
            all.push(One {
                number,
                origin,
                since: unix_now(),
                version,
                ssh: ssh.unwrap_or(false),
            });
            let (held, tunnels) = (&connections.held, &connections.tunnels);
            (held.clone(), tunnels.clone(), number)
        };
        let presence = Self {
            hub: hub.clone(),
            token_sha256: device.token_sha256.clone(),
            held,
            tunnels,
            number,
        };
        presence.mark();
        if let Origin::Peer { from, .. } = origin
            && is_tailscales(from.ip())
        {
            let (hub, device) = (hub.clone(), presence.token_sha256.clone());
            spawn_blocking(move || {
                if let Err(e) = devices::mark_from_anywhere(&hub.config.home, &device) {
                    eprintln!("mphd: {e:#}");
                }
            });
        }
        Some(presence)
    }

    /// The connection does not wait for that.
    fn mark(&self) {
        let (hub, device) = (self.hub.clone(), self.token_sha256.clone());
        spawn_blocking(move || hub.mark_seen(&device));
    }
}

impl Drop for Presence {
    fn drop(&mut self) {
        let mut connected = self.hub.connected.lock().expect("connected lock");
        if let Some(connections) = connected.get_mut(&self.token_sha256) {
            let all = &mut connections.connections;
            all.retain(|one| one.number != self.number);
            if all.is_empty() {
                connected.remove(&self.token_sha256);
            }
        }
        drop(connected);
        self.mark();
    }
}

/// What waits to go to the device. Sending never holds up reading: a key
/// typed while a terminal floods the connection is still heard at once.
struct Outbox {
    queue: VecDeque<Message>,
    flushed: bool,
}

impl Outbox {
    fn push(&mut self, message: Message) {
        self.queue.push_back(message);
        self.flushed = false;
    }

    /// Whether everything is with the network, so that more may come.
    fn idle(&self) -> bool {
        self.flushed && self.queue.is_empty()
    }

    /// Sends what waits. Dropping the future loses nothing.
    async fn drain(
        &mut self,
        sink: &mut (impl Sink<Message, Error = WsError> + Unpin),
    ) -> Result<(), WsError> {
        poll_fn(|cx| {
            while !self.queue.is_empty() {
                ready!(sink.poll_ready_unpin(cx))?;
                if let Some(message) = self.queue.pop_front() {
                    sink.start_send_unpin(message)?;
                }
            }
            ready!(sink.poll_flush_unpin(cx))?;
            self.flushed = true;
            Poll::Ready(Ok(()))
        })
        .await
    }
}

/// What a channel of the connection carries.
enum Channel {
    Terminal(View),
    Upload(Upload),
    /// A file still being read, to go to the device.
    Reading,
    Download(Download),
}

#[derive(Default)]
struct Channels {
    open: BTreeMap<u32, Channel>,
    /// The channel that was served last: the ones after it come first, so
    /// that one busy terminal does not keep the others waiting.
    last: u32,
    /// Those to programs on this machine.
    tunnels: Tunnels,
    /// One of these was served last. They and all others take turns, so that a
    /// terminal waits for one of them at most, however many a page has.
    served_tunnel: bool,
    /// How much of them and of files goes at once, so that no terminal waits
    /// behind it.
    pace: Pace,
}

impl Channels {
    fn unused(&self, channel: u32) -> Result<()> {
        if self.open.contains_key(&channel) || self.tunnels.has(channel) {
            bail!("channel {channel} is in use");
        }
        Ok(())
    }

    fn vacant(&self, channel: u32) -> Result<()> {
        self.unused(channel)?;
        if self.open.len() >= MAX_CHANNELS {
            bail!("this connection shows {MAX_CHANNELS} terminals and files already");
        }
        Ok(())
    }

    /// The next thing a channel has for the device, once that takes more.
    /// Meanwhile programs still get what the device sent. Dropping the future
    /// loses nothing.
    async fn next(&mut self, takes_more: bool) -> Message {
        poll_fn(|cx| {
            self.tunnels.write(cx);
            match takes_more {
                true => self.poll_turn(cx),
                false => Poll::Pending,
            }
        })
        .await
    }

    fn poll_turn(&mut self, cx: &mut task::Context<'_>) -> Poll<Message> {
        for tunnel in [!self.served_tunnel, self.served_tunnel] {
            let next = match tunnel {
                true if !self.pace.has_room() => continue,
                true => self.tunnels.poll_next(cx),
                false => self.poll_next(cx),
            };
            if let Poll::Ready(message) = next {
                self.served_tunnel = tunnel;
                if tunnel {
                    self.pace.sends(message.len());
                }
                return Poll::Ready(message);
            }
        }
        Poll::Pending
    }

    fn poll_next(&mut self, cx: &mut task::Context<'_>) -> Poll<Message> {
        let last = self.last;
        for turn in [(Excluded(last), Unbounded), (Unbounded, Included(last))] {
            for (&number, channel) in self.open.range_mut(turn) {
                let is_file = matches!(channel, Channel::Download(_));
                if is_file && !self.pace.has_room() {
                    continue;
                }
                let Poll::Ready((message, over)) = channel.poll_next(number, cx) else {
                    continue;
                };
                if is_file {
                    self.pace.sends(message.len());
                }
                self.last = number;
                if over {
                    self.open.remove(&number);
                }
                return Poll::Ready(message);
            }
        }
        Poll::Pending
    }
}

impl Channel {
    /// The next thing to send on the channel, whose `number` this is, and
    /// whether it is the last.
    fn poll_next(&mut self, number: u32, cx: &mut task::Context<'_>) -> Poll<(Message, bool)> {
        match self {
            Self::Terminal(view) => {
                let shown = ready!(view.poll_next(cx));
                let over = matches!(shown, Shown::Ended(_));
                Poll::Ready((message(number, shown), over))
            }
            Self::Download(download) => {
                // Room is given through the connection, which asks anew
                // then.
                let Some(bytes) = download.next() else {
                    return Poll::Pending;
                };
                let frame = Frame::Data {
                    channel: number,
                    bytes,
                };
                let message = Message::binary(frame.write());
                Poll::Ready((message, download.done()))
            }
            Self::Upload(_) | Self::Reading => Poll::Pending,
        }
    }
}

fn message(channel: u32, shown: Shown) -> Message {
    let said = match shown {
        Shown::Data(bytes) => {
            let frame = Frame::Data {
                channel,
                bytes: &bytes,
            };
            return Message::binary(frame.write());
        }
        Shown::State(state) => ServerMessage::Terminal { channel, state },
        Shown::Ended(reason) => ServerMessage::Detached { channel, reason },
    };
    Message::text(serialize(&said))
}

/// A session whose conversation the connection follows.
enum Following {
    /// Its history is being read for the request `id`, the last one that asked
    /// for it. What changes meanwhile goes after it. Holds the reader the
    /// connection held before it asked anew.
    Reading {
        id: u64,
        held: Option<Arc<Followed>>,
    },
    /// It has heard the updates up to `rev` with the history.
    Open { followed: Arc<Followed>, rev: u64 },
}

/// Changes in the conversations a device follows that it has yet to hear, in
/// order. Of a message only the latest version waits, and of a conversation as
/// many messages as are kept of it, so that a slow connection skips what is out
/// of date instead of falling behind for good.
#[derive(Default)]
struct Unheard(VecDeque<(Arc<str>, Change)>);

impl Unheard {
    fn push(&mut self, session: &Arc<str>, change: Change) {
        if change.message.is_none() {
            self.forget(session);
        } else if let Some((_, known)) = self
            .0
            .iter_mut()
            .rfind(|(of, known)| known.message == change.message && of == session)
        {
            *known = change;
            return;
        }
        if let Some(oldest) = change.message.and_then(|new| new.checked_sub(KEPT as u64)) {
            self.0
                .retain(|(of, known)| of != session || known.message.is_none_or(|n| n > oldest));
        }
        self.0.push_back((session.clone(), change));
    }

    /// The device heard of a session's changes up to `rev` with its history.
    fn heard(&mut self, session: &str, rev: u64) {
        self.0
            .retain(|(of, change)| **of != *session || change.rev > rev);
    }

    fn forget(&mut self, session: &str) {
        self.0.retain(|(of, _)| **of != *session);
    }

    /// The next one, but for sessions whose history is to be heard before.
    fn next(&mut self, following: &HashMap<String, Following>) -> Option<Message> {
        let reads = |of: &str| matches!(following.get(of), Some(Following::Reading { .. }));
        let at = self.0.iter().position(|(of, _)| !reads(of))?;
        let (_, change) = self.0.remove(at)?;
        Some(Message::text(&*change.json))
    }
}

/// A search under way, given up when the connection searches again or
/// ends.
struct Search(Arc<AtomicBool>);

impl Drop for Search {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// What ran beside the connection.
enum Finished {
    Reply(ServerMessage),
    Read {
        id: u64,
        session: String,
        history: Result<History>,
    },
    Fetched {
        id: u64,
        channel: u32,
        download: Result<Download>,
    },
    Connected {
        id: u64,
        channel: u32,
        stream: Result<TcpStream>,
    },
}

/// One device's connection: what it shows, follows and waits for.
struct Connection {
    hub: Arc<Hub>,
    device: Device,
    out: Outbox,
    sessions: watch::Receiver<Arc<[Session]>>,
    channels: Channels,
    following: HashMap<String, Following>,
    unheard: Unheard,
    /// The search for files, for text, for conversations and for folders.
    finding: [Option<Search>; 4],
    /// Where the hub is found, for a device on another machine.
    address: Option<watch::Receiver<Option<Address>>>,
    /// Introductions to other machines, and the last this device heard of.
    introduced: watch::Receiver<u64>,
    heard: u64,
    /// What the hub knows of the user's devices, once the device spoke of it,
    /// and what it is among them. One of an earlier version would take a word of
    /// that for a broken connection.
    circle: Option<watch::Receiver<Arc<Book>>>,
    id: Option<Id>,
    /// Whether it heard last that it is one of them.
    member: bool,
    /// The machine that asks to be let in, for devices with control, and the
    /// one this device heard of last.
    asks: watch::Receiver<Option<(u64, ServerMessage)>>,
    asking: Option<u64>,
    /// The last notice of sessions that came back that went out here.
    noticed: Option<u64>,
    /// While the device wants this machine seen by those nearby.
    visible: Option<Hold>,
    /// It comes from this machine.
    here: bool,
    finished: mpsc::Sender<Finished>,
    /// Work that ends with the connection.
    beside: JoinSet<()>,
    /// Requests worked on there, not counting downloads and connections to
    /// programs: those wait for the device to take what it asked for before,
    /// which has to be heard, and these for programs that may never answer.
    under_way: usize,
    /// Room for files the device did not take yet, on any connection.
    held: Arc<Semaphore>,
    /// Room for its connections to programs, the same way.
    tunnels: Arc<Semaphore>,
    /// What the device may read by path.
    reader: Reader,
}

impl Connection {
    fn say(&mut self, message: &ServerMessage) {
        self.out.push(Message::text(serialize(message)));
    }

    /// Answers a command, after the list of sessions if that changed: the
    /// device whose command changed it hears it first
    /// ([`ServerMessage::Sessions`]).
    fn answer(&mut self, reply: &ServerMessage) {
        if self.sessions.has_changed().unwrap_or(false) {
            self.say_sessions();
        }
        self.say(reply);
    }

    fn say_sessions(&mut self) {
        let sessions = self.sessions.borrow_and_update().to_vec();
        self.say(&ServerMessage::Sessions {
            machine: self.hub.config.machine.clone(),
            sessions,
        });
    }

    /// Says what became of the sessions after a restart, and asks for a sign that it
    /// was heard: every client answers a ping once it has read what came before it.
    fn say_returned(&mut self, arrives: bool) {
        let device = &self.device.token_sha256;
        let notice = self.hub.standing_for(device, arrives, &mut self.noticed);
        if let Some((id, notice)) = notice {
            self.say(&notice);
            self.out
                .push(Message::Ping(id.to_be_bytes().to_vec().into()));
        }
    }

    fn say_address(&mut self) {
        let Some(address) = &mut self.address else {
            return;
        };
        let address = address.borrow_and_update().clone();
        // None as the port closes: there is no other then.
        if let Some(address) = address {
            self.say(&ServerMessage::Reach(address));
        }
    }

    /// Tells what the hub knows of the user's devices, or that this is none of
    /// them.
    fn say_book(&mut self, reply: Option<u64>) {
        let Some(circle) = &mut self.circle else {
            return;
        };
        let book = circle.borrow_and_update().clone();
        let standing = Standing::of(&book, &self.device, self.id);
        if reply.is_none() && !standing.hears && !self.member {
            return;
        }
        self.member = standing.member;
        let message = self.hub.book_for(&book, &self.device, self.id, reply);
        match reply {
            Some(_) => self.answer(&message),
            None => {
                // The client would close the connection over a longer one.
                let message = serialize(&message);
                if message.len() <= MAX_MESSAGE_BYTES {
                    self.out.push(Message::text(message));
                }
            }
        }
    }

    /// Hands on the machines this device was introduced to since it last
    /// heard.
    fn say_introduced(&mut self) {
        let last = *self.introduced.borrow_and_update();
        let peer = &self.hub.peer;
        let sealed = peer.sealed_for(&self.device.token_sha256, self.heard);
        self.heard = last;
        for sealed in sealed {
            self.say(&ServerMessage::Introduced { sealed });
        }
    }

    /// Tells who asks to be let in now, and that the last one does no more.
    fn say_ask(&mut self) {
        let now = self.asks.borrow_and_update().clone();
        let asks = now.as_ref().map(|(ask, _)| *ask);
        if asks == self.asking {
            return;
        }
        if let Some(ask) = std::mem::replace(&mut self.asking, asks) {
            self.say(&ServerMessage::AskEnded { ask });
        }
        if let Some((_, message)) = now {
            self.say(&message);
        }
    }

    /// Runs `work` beside the connection, so that keys, terminals and
    /// everything else keep flowing.
    fn spawn(&mut self, work: impl Future<Output = Finished> + Send + 'static) {
        self.under_way += 1;
        self.start(work);
    }

    fn start(&mut self, work: impl Future<Output = Finished> + Send + 'static) {
        // Those that are over.
        while self.beside.try_join_next().is_some() {}
        let finished = self.finished.clone();
        self.beside.spawn(async move {
            let _ = finished.send(work.await).await;
        });
    }

    async fn command(
        &mut self,
        Request {
            id,
            meant_for,
            command,
        }: Request,
    ) {
        if let Err(e) = permit(&self.device, &command) {
            return self.answer(&failed(id, &e));
        }
        match command {
            Command::Attach {
                session,
                channel,
                viewport,
            } => {
                let attached = self.channels.vacant(channel).and_then(|()| {
                    self.hub
                        .terminals
                        .attach(&session, viewport, self.device.control)
                });
                match attached {
                    Ok(view) => {
                        self.done(id);
                        self.channels.open.insert(channel, Channel::Terminal(view));
                    }
                    Err(e) => self.answer(&failed(id, &e)),
                }
            }
            Command::Resize { channel, viewport } => {
                let resized = match self.channels.open.get_mut(&channel) {
                    Some(Channel::Terminal(view)) => view.resize(viewport),
                    // The session may just have ended.
                    _ => Err(anyhow::anyhow!("channel {channel} shows no terminal")),
                };
                match resized {
                    Ok(()) => self.done(id),
                    Err(e) => self.answer(&failed(id, &e)),
                }
            }
            Command::Detach { channel } => {
                // What is still being read comes back to its channel.
                if !matches!(self.channels.open.get(&channel), Some(Channel::Reading)) {
                    self.channels.open.remove(&channel);
                }
                self.channels.tunnels.close(channel);
                self.done(id);
            }
            Command::Connect { port, channel } => {
                let room = self.channels.unused(channel).and_then(|()| {
                    if self.hub.is_own_port(port) {
                        refuse!(Why::NoPage, "port {port} is Miniphant's own");
                    }
                    let room = self.tunnels.clone().try_acquire_owned();
                    room.with_context(|| {
                        let most = connect::MOST;
                        format!("this device has {most} connections to pages already")
                    })
                });
                match room {
                    Ok(room) => self.channels.tunnels.opens(channel, id, room),
                    Err(e) => return self.answer(&failed(id, &e)),
                }
                self.start(async move {
                    Finished::Connected {
                        id,
                        channel,
                        stream: connect::reach(port).await,
                    }
                });
            }
            Command::Upload {
                name,
                size,
                channel,
            } => {
                let started = self
                    .channels
                    .vacant(channel)
                    .and_then(|()| Upload::start(&self.hub.config.home, id, &name, size));
                match started {
                    Ok(upload) => {
                        self.channels.open.insert(channel, Channel::Upload(upload));
                        self.uploaded(channel, &[]);
                    }
                    Err(e) => self.answer(&failed(id, &e)),
                }
            }
            Command::Download {
                session,
                path,
                channel,
                part,
                page,
            } => {
                let cwd = self
                    .channels
                    .vacant(channel)
                    .and_then(|()| self.hub.terminals.cwd(&session));
                let cwd = match cwd {
                    Ok(cwd) => cwd,
                    Err(e) => return self.answer(&failed(id, &e)),
                };
                self.channels.open.insert(channel, Channel::Reading);
                let (reader, held) = (self.reader.clone(), self.held.clone());
                self.start(async move {
                    let read = async {
                        let room = transfer::room(held, part).await?;
                        let read = spawn_blocking(move || {
                            transfer::read(&reader, &cwd, &path, part, page.as_deref())
                        });
                        let (bytes, whole) = read.await??;
                        Ok(Download::new(bytes, whole, room))
                    };
                    Finished::Fetched {
                        id,
                        channel,
                        download: read.await,
                    }
                });
            }
            Command::SessionChat { session, limit } => {
                // The answer has them.
                self.unheard.forget(&session);
                let held = match self.following.remove(&session) {
                    Some(Following::Open { followed, .. }) => Some(followed),
                    Some(Following::Reading { held, .. }) => held,
                    None if self.following.len() >= MAX_FOLLOWED => {
                        let e = anyhow::anyhow!(
                            "this connection follows {MAX_FOLLOWED} sessions already"
                        );
                        return self.answer(&failed(id, &e));
                    }
                    None => None,
                };
                self.following
                    .insert(session.clone(), Following::Reading { id, held });
                let hub = self.hub.clone();
                self.spawn(async move {
                    let history = hub.session_history(&session, limit).await;
                    Finished::Read {
                        id,
                        session,
                        history,
                    }
                });
            }
            Command::LeaveSessionChat { session } => {
                self.following.remove(&session);
                self.unheard.forget(&session);
                self.done(id);
            }
            Command::FindFiles {
                session,
                query,
                limit,
            } => self.find(id, 0, &session, move |reader, cwd, given_up| {
                let limit = limit.min(MAX_FOUND) as usize;
                let (files, truncated) = search::files(reader, cwd, &query, limit, given_up)?;
                Ok(ServerMessage::FoundFiles {
                    id,
                    files,
                    truncated,
                })
            }),
            Command::FindText {
                session,
                query,
                limit,
            } => self.find(id, 1, &session, move |reader, cwd, given_up| {
                let limit = limit.min(MAX_FOUND) as usize;
                let (matches, truncated) = search::text(reader, cwd, &query, limit, given_up)?;
                Ok(ServerMessage::FoundText {
                    id,
                    matches,
                    truncated,
                })
            }),
            Command::FindConversations { query, limit } => {
                let terminals = self.hub.terminals.clone();
                self.search(id, 2, move |given_up| {
                    let limit = limit.min(MAX_FOUND) as usize;
                    let (found, truncated) =
                        terminals.find_conversations(&query, limit, given_up)?;
                    Ok(ServerMessage::FoundConversations {
                        id,
                        found,
                        truncated,
                    })
                });
            }
            Command::FindFolders { query, limit } => {
                let finder = self.hub.terminals.finder();
                self.search(id, 3, move |given_up| {
                    let limit = limit.min(MAX_FOUND) as usize;
                    let found = finder.find(&query, limit, given_up);
                    Ok(ServerMessage::FoundFolders {
                        id,
                        folders: found.folders,
                        more: found.more,
                        closed: found.closed,
                    })
                });
            }
            // The port others come to may still have to be opened.
            Command::Invite { control } => {
                let hub = self.hub.clone();
                let by = self.device.token_sha256.clone();
                self.spawn(async move {
                    Finished::Reply(match hub.invite(control, &by).await {
                        Ok(invited) => ServerMessage::Invited {
                            id,
                            ticket: invited.ticket,
                            link: invited.link,
                            until: invited.until,
                        },
                        Err(e) => failed(id, &e),
                    })
                });
            }
            Command::CloseInvite { ticket } => {
                self.hub.peer.close_invitation(ticket);
                self.done(id);
            }
            Command::Devices => self.say_devices(id, |_| Ok(())).await,
            Command::RenameDevice { from, to } => {
                let rename = move |hub: &Hub| devices::rename(&hub.config.home, &from, &to);
                self.say_devices(id, rename).await;
            }
            Command::RevokeDevice { name } => {
                let by = self.device.login();
                let by = by.map_or(Revoker::Here, Revoker::Device);
                let remover = self.device.name.clone();
                let revoke = move |hub: &Hub| {
                    let lost = devices::revoke(&hub.config.home, &name, by)?;
                    eprintln!("mphd: {remover} removed {name} from the devices");
                    if !lost.is_empty() {
                        eprintln!("mphd: with {name}, these are out: {}", lost.join(", "));
                    }
                    hub.refresh_circle()?;
                    hub.refresh_devices()
                };
                self.say_devices(id, revoke).await;
            }
            Command::Introduce { ticket, sealed } => match self.hub.introduce(ticket, sealed) {
                Ok(()) => self.done(id),
                Err(e) => self.answer(&failed(id, &e)),
            },
            Command::Trust {
                device: own,
                entries,
                start_over,
            } => {
                let device = self.device.clone();
                let trust = move |hub: &Hub| hub.trust(&device, own, &entries, start_over);
                match self.hub.aside(trust).await {
                    Ok(taken) => {
                        self.hub.reachable().await;
                        self.id = Some(own);
                        let circle = self.circle.get_or_insert(self.hub.circle.subscribe());
                        if taken {
                            self.say_book(Some(id));
                        } else {
                            let book = circle.borrow_and_update().clone();
                            let mut said =
                                self.hub.book_for(&book, &self.device, self.id, Some(id));
                            // Its login may be out, and the id a new one.
                            if let ServerMessage::Book { out, .. } = &mut said {
                                *out = true;
                            }
                            self.answer(&said);
                        }
                    }
                    Err(e) => self.answer(&failed(id, &e)),
                }
            }
            Command::Book {
                device: own,
                digest,
                entries,
            } => {
                if let Some(entries) = entries {
                    let take = move |hub: &Hub| hub.take_in(&entries);
                    if let Err(e) = self.hub.aside(take).await {
                        return self.answer(&failed(id, &e));
                    }
                }
                self.id = own;
                let circle = self.circle.get_or_insert(self.hub.circle.subscribe());
                let book = circle.borrow_and_update().clone();
                let standing = Standing::of(&book, &self.device, own);
                if standing.member && book.digest() == digest {
                    self.member = true;
                    return self.done(id);
                }
                self.say_book(Some(id));
            }
            Command::Distrust => {
                let device = self.device.clone();
                let distrust = move |hub: &Hub| hub.distrust(&device);
                match self.hub.aside(distrust).await {
                    Ok(()) => self.done(id),
                    Err(e) => self.answer(&failed(id, &e)),
                }
            }
            Command::OwnHub { hub: own } => {
                let device = self.device.token_sha256.clone();
                let keep = move |hub: &Hub| devices::set_own_hub(&hub.config.home, &device, own);
                match self.hub.aside(keep).await {
                    Ok(()) => self.done(id),
                    Err(e) => self.answer(&failed(id, &e)),
                }
            }
            Command::Visible { on } => {
                // What comes through SSH looks like this machine too: there the
                // client takes no machine that is let in both ways.
                if on && !self.here {
                    let e = anyhow::anyhow!("only an app on this machine can have it seen nearby");
                    return self.answer(&failed(id, &e));
                }
                self.visible = on.then(|| self.hub.wanted.hold(&self.device.token_sha256));
                let peer = on.then(|| hex::encode(&self.hub.fingerprint));
                self.answer(&ServerMessage::Visible { id, peer });
            }
            Command::AnswerAsk { ask, answer, link } => {
                let hub = &self.hub;
                let device = &self.device.token_sha256;
                // Whoever else has control could hand the machine that asks a
                // code of its own, and so its own devices.
                let is_own_app = self.device.is_keyless() && self.visible.is_some();
                let leads_here = |link: &String| {
                    let code: Option<Invitation> = link.parse().ok();
                    code.is_some_and(|code| code.fingerprint == hub.fingerprint)
                };
                let answered = match &link {
                    Some(link) if !is_own_app || !leads_here(link) => Err(anyhow::anyhow!(
                        "only the app on this machine can say that it is the user's own"
                    )),
                    _ => hub.asks.answer(ask, answer, device, link),
                };
                match answered {
                    Ok(()) => self.done(id),
                    Err(e) => self.answer(&failed(id, &e)),
                }
            }
            // The agent may have to write down or show what it asks about.
            Command::Question { session } => {
                let terminals = self.hub.terminals.clone();
                let control = self.device.control;
                self.spawn(async move {
                    let question = terminals.question(&session, control).await;
                    Finished::Reply(match question {
                        Ok(question) => ServerMessage::Question {
                            id,
                            session,
                            question,
                        },
                        Err(e) => failed(id, &e),
                    })
                });
            }
            // Paging through an agent's menu takes a moment.
            Command::AgentCommands { session } => {
                let terminals = self.hub.terminals.clone();
                let control = self.device.control;
                self.spawn(async move {
                    let commands = terminals.agent_commands(&session, control).await;
                    Finished::Reply(match commands {
                        Ok(commands) => ServerMessage::AgentCommands {
                            id,
                            session,
                            commands,
                        },
                        Err(e) => failed(id, &e),
                    })
                });
            }
            // One with a key does not end with the connection: its device asks
            // for it again on the next one.
            Command::Prompt {
                session,
                text,
                key: Some(key),
            } => {
                let terminals = self.hub.terminals.clone();
                let device = self.device.token_sha256.clone();
                self.spawn(async move {
                    let typed = terminals
                        .prompt_once(session, text, meant_for, &device, key)
                        .await;
                    Finished::Reply(match typed {
                        Ok(()) => ServerMessage::Done { id, notice: None },
                        Err(e) => failed(id, &e),
                    })
                });
            }
            // In the order they came, and at once.
            Command::Keys { .. }
            | Command::Stop { .. }
            | Command::Answer { text: None, .. }
            | Command::Read { .. }
            | Command::RenameSession { .. }
            | Command::PinSession { .. }
            | Command::Seen { .. }
            | Command::SeenNotice { .. }
            | Command::Notify { .. } => {
                let reply = self
                    .hub
                    .reply(self.reader.clone(), id, command, meant_for)
                    .await;
                self.answer(&reply);
            }
            // Starting a harness, git and the disk take their time, and so
            // does an agent before it takes words.
            Command::StartOptions
            | Command::Diagnostics
            | Command::Awake { .. }
            | Command::Answer { text: Some(_), .. }
            | Command::Folders { .. }
            | Command::NewSession(_)
            | Command::Conversations { .. }
            | Command::SetModel { .. }
            | Command::WriteConversation { .. }
            | Command::SetUpAgent { .. }
            | Command::CloseSession { .. }
            | Command::Prompt { .. }
            | Command::Files { .. }
            | Command::ReadFile { .. }
            | Command::Diff { .. }
            | Command::StepDetail { .. }
            | Command::Subagents { .. }
            | Command::Pages { .. }
            | Command::Usage { .. } => {
                let (hub, reader) = (self.hub.clone(), self.reader.clone());
                self.spawn(async move {
                    Finished::Reply(hub.reply(reader, id, command, meant_for).await)
                });
            }
        }
    }

    /// Answers with the devices as they are after `change`, unless that goes
    /// wrong.
    async fn say_devices(
        &mut self,
        id: u64,
        change: impl FnOnce(&Hub) -> Result<()> + Send + 'static,
    ) {
        let own = self.device.token_sha256.clone();
        let list = move |hub: &Hub| {
            change(hub)?;
            let connected = hub.connected();
            devices::info(&hub.config.home, &own, |device| {
                connected.iter().any(|one| one == device)
            })
        };
        self.answer(&match self.hub.aside(list).await {
            Ok(devices) => ServerMessage::Devices { id, devices },
            Err(e) => failed(id, &e),
        });
    }

    fn done(&mut self, id: u64) {
        self.answer(&ServerMessage::Done { id, notice: None });
    }

    /// Searches a session's folder.
    fn find(
        &mut self,
        id: u64,
        kind: usize,
        session: &str,
        search: impl FnOnce(&Reader, &str, &AtomicBool) -> Result<ServerMessage> + Send + 'static,
    ) {
        let cwd = match self.hub.terminals.cwd(session) {
            Ok(cwd) => cwd,
            Err(e) => return self.answer(&failed(id, &e)),
        };
        let reader = self.reader.clone();
        self.search(id, kind, move |given_up| search(&reader, &cwd, given_up));
    }

    /// Searches in place of the last search of the same `kind`.
    fn search(
        &mut self,
        id: u64,
        kind: usize,
        search: impl FnOnce(&AtomicBool) -> Result<ServerMessage> + Send + 'static,
    ) {
        let given_up = Arc::new(AtomicBool::new(false));
        self.finding[kind] = Some(Search(given_up.clone()));
        self.spawn(async move {
            let found = spawn_blocking(move || {
                let found = search(&given_up)?;
                if given_up.load(Ordering::Relaxed) {
                    bail!("another search took its place");
                }
                Ok(found)
            });
            let found = found.await.map_err(Into::into).flatten();
            Finished::Reply(found.unwrap_or_else(|e| failed(id, &e)))
        });
    }

    fn finish(&mut self, finished: Finished) {
        if !matches!(
            finished,
            Finished::Fetched { .. } | Finished::Connected { .. }
        ) {
            self.under_way -= 1;
        }
        match finished {
            Finished::Reply(reply) => self.answer(&reply),
            Finished::Read {
                id,
                session,
                history,
            } => {
                let History {
                    followed,
                    rev,
                    messages,
                } = match history {
                    Ok(history) => history,
                    Err(e) => {
                        // One that was asked for since goes on.
                        let now = self.following.get(&session);
                        if matches!(now, Some(Following::Reading { id: by, .. }) if *by == id) {
                            self.following.remove(&session);
                            self.unheard.forget(&session);
                        }
                        return self.answer(&failed(id, &e));
                    }
                };
                self.answer(&ServerMessage::SessionHistory {
                    id,
                    session: session.clone(),
                    messages,
                });
                // Unless the device stopped following it meanwhile.
                if let Some(following) = self.following.get_mut(&session) {
                    *following = Following::Open { followed, rev };
                    self.unheard.heard(&session, rev);
                }
            }
            Finished::Fetched {
                id,
                channel,
                download,
            } => {
                self.channels.open.remove(&channel);
                match download {
                    Ok(download) => {
                        self.answer(&ServerMessage::Download {
                            id,
                            size: download.size(),
                            whole: download.whole,
                        });
                        if !download.done() {
                            self.channels
                                .open
                                .insert(channel, Channel::Download(download));
                        }
                    }
                    Err(e) => self.answer(&failed(id, &e)),
                }
            }
            Finished::Connected {
                id,
                channel,
                stream,
            } => match self.channels.tunnels.opened(channel, id, stream) {
                Ok(()) => self.done(id),
                Err(e) => self.answer(&failed(id, &e)),
            },
        }
    }

    /// Keeps what changed in a session's conversation for the device, if it
    /// follows it and has not heard it with the history.
    fn follow(&mut self, event: SessionEvent) {
        let heard = match self.following.get(&*event.session) {
            Some(Following::Open { rev, .. }) => *rev,
            Some(Following::Reading { .. }) => 0,
            None => return,
        };
        for change in event.changes.iter().filter(|change| change.rev > heard) {
            self.unheard.push(&event.session, change.clone());
        }
    }

    /// What the device sent on a channel. One that is not open is skipped:
    /// its session may just have ended, or its upload was refused.
    fn frame(&mut self, message: &Bytes) {
        let Some(frame) = Frame::read(message) else {
            return;
        };
        match frame {
            Frame::Data { channel, bytes } => match self.channels.open.get_mut(&channel) {
                Some(Channel::Terminal(view)) => {
                    // A read-only device types into nothing, and the end of
                    // the session is told by the view itself.
                    let _ = view.write(bytes);
                }
                Some(Channel::Upload(_)) => self.uploaded(channel, bytes),
                Some(_) => {}
                None => {
                    let bytes = message.slice_ref(bytes);
                    if let Some(closed) = self.channels.tunnels.take(channel, bytes) {
                        self.out.push(closed);
                    }
                }
            },
            Frame::Credit { channel, bytes } => match self.channels.open.get_mut(&channel) {
                Some(Channel::Terminal(view)) => view.credit(bytes),
                Some(Channel::Download(download)) => download.credit(bytes),
                Some(_) => {}
                None => self.channels.tunnels.credit(channel, bytes),
            },
            Frame::End { channel } => self.channels.tunnels.end(channel),
        }
    }

    /// The next bytes of an upload, which is answered once it is whole or
    /// failed.
    fn uploaded(&mut self, channel: u32, bytes: &[u8]) {
        let Some(Channel::Upload(mut upload)) = self.channels.open.remove(&channel) else {
            return;
        };
        let id = upload.id;
        let reply = match upload.take(bytes) {
            Ok(()) if !upload.whole() => {
                self.channels.open.insert(channel, Channel::Upload(upload));
                return;
            }
            Ok(()) => upload
                .finish()
                .map(|path| ServerMessage::Uploaded { id, path }),
            Err(e) => Err(e),
        };
        self.answer(&reply.unwrap_or_else(|e| failed(id, &e)));
    }
}

impl Hub {
    /// Does what waits for the disk or for another process where nobody else
    /// waits with it.
    pub(crate) async fn aside<T: Send + 'static>(
        self: &Arc<Self>,
        work: impl FnOnce(&Self) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let hub = self.clone();
        spawn_blocking(move || work(&hub)).await?
    }

    /// The devices that are connected, by the digests of their secrets.
    fn connected(&self) -> Vec<String> {
        let connected = self.connected.lock().expect("connected lock");
        connected.keys().cloned().collect()
    }

    /// Whether the hub itself listens on this port. A page would get from there
    /// what is for devices alone.
    pub(crate) fn is_own_port(&self, port: u16) -> bool {
        let for_others = self.peer.address().borrow().as_ref().map(|at| at.port);
        port == self.port || for_others == Some(port)
    }

    fn mark_seen(&self, device: &str) {
        if let Err(e) = devices::mark_seen(&self.config.home, device) {
            eprintln!("mphd: {e:#}");
        }
    }

    /// A WebSocket upgrade that only a paired device's secret or an invitation
    /// completes. None for `mphd join`, which only looks whether the hub is
    /// there.
    async fn upgrade<S>(&self, tls: TlsStream<S>, origin: Origin) -> Result<Option<Came<S>>>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        let (mut who, mut client, mut refused) = (None, None, None);
        let limits = WebSocketConfig::default()
            .max_message_size(Some(MAX_MESSAGE_BYTES))
            .max_frame_size(Some(MAX_MESSAGE_BYTES));
        let check = |upgrade: &Upgrade, response: Response| {
            let authorization = upgrade
                .headers()
                .get(AUTHORIZATION)
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default();
            let admitted = match upgrade.uri().path() {
                ENROLL_PATH => self.admit(authorization, origin),
                MEMBER_PATH => self.admit_member(origin),
                _ => self.authenticate(authorization, origin),
            };
            let agent = upgrade.headers().get(USER_AGENT);
            client = agent
                .and_then(|agent| read_user_agent(agent.to_str().ok()?))
                .map(|(version, ssh)| (version.to_owned(), ssh));
            match admitted {
                Ok(found) => {
                    who = Some(found);
                    Ok(response)
                }
                Err(Refusal { status, said, why }) => {
                    let mut refusal = ErrorResponse::new(Some(said.to_owned()));
                    *refusal.status_mut() = status;
                    refused = Some(why);
                    Err(refusal)
                }
            }
        };
        let upgraded = tokio_tungstenite::accept_hdr_async_with_config(tls, check, Some(limits));
        let ws = match (upgraded.await, refused) {
            (Ok(ws), _) => ws,
            (Err(_), Some(None)) => return Ok(None),
            (Err(_), Some(Some(why))) => bail!(why),
            (Err(e), None) => return Err(e).context("malformed upgrade"),
        };
        let who = who.context("upgrade accepted for nobody")?;
        Ok(Some(Came { ws, who, client }))
    }

    /// The device whose secret `authorization` holds. From another machine it
    /// must come with that device's key too.
    fn authenticate(&self, authorization: &str, origin: Origin) -> Result<Who, Refusal> {
        let unknown = |why: Option<String>| Refusal {
            status: StatusCode::UNAUTHORIZED,
            said: "unknown or missing token",
            why,
        };
        let secret = authorization
            .strip_prefix("Bearer ")
            .ok_or_else(|| unknown(Some("it came without a login".to_owned())))?;
        if matches!(origin, Origin::Here(_)) && devices::digest(secret) == self.own.token_sha256 {
            return Ok(Who::Device(self.own.clone()));
        }
        let device = devices::authenticate(&self.config.home, secret).map_err(|e| Refusal {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            said: "device registry unreadable",
            why: Some(format!("{e:#}")),
        })?;
        let Some(device) = device else {
            let nobodys = secret.bytes().all(|b| b == b'0');
            let why =
                "its login is not known here: the device was removed, or paired with another hub";
            return Err(unknown((!nobodys).then(|| why.to_owned())));
        };
        match origin {
            Origin::Peer { id, .. } if !device.keys.contains(&hex::encode(&id)) => {
                let why = format!("{} has another key than when it was paired", device.name);
                Err(unknown(Some(why)))
            }
            _ => Ok(Who::Device(device)),
        }
    }

    /// Lets a device in that has a ticket nobody else used.
    fn admit(&self, authorization: &str, origin: Origin) -> Result<Who, Refusal> {
        let refusal = |status, said| Refusal {
            status,
            said,
            why: Some(format!("it came with a code: {said}")),
        };
        let Origin::Peer { id, .. } = origin else {
            // It would have no key to come back with.
            return Err(refusal(StatusCode::FORBIDDEN, "only from another machine"));
        };
        let admitted = ticket(authorization).and_then(|ticket| self.peer.take(&ticket, id));
        admitted
            .map(|admitted| Who::New(admitted, id))
            .ok_or_else(|| refusal(StatusCode::GONE, "used or out of date"))
    }

    /// Hears one that says it is one of the user's devices, if there are any.
    fn admit_member(&self, origin: Origin) -> Result<Who, Refusal> {
        let has_members = self.circle.borrow().members().next().is_some();
        match origin {
            Origin::Peer { id, .. } if has_members => Ok(Who::Member(id)),
            _ => Err(Refusal {
                status: StatusCode::FORBIDDEN,
                said: "no device is trusted here",
                why: Some("it said it is one of the user's devices, of whom none is known".into()),
            }),
        }
    }

    /// Lets the device with the key `login` in if it is one of the user's, by
    /// what it brings. Of anybody else no more is read than that takes.
    async fn enter<S>(
        self: &Arc<Self>,
        ws: WebSocketStream<S>,
        login: [u8; 32],
        from: SocketAddr,
    ) -> Result<()>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        let _entering = self.peer.entering(from.ip())?;
        let limits = WebSocketConfig::default()
            .max_message_size(Some(MAX_LETTER))
            .max_frame_size(Some(MAX_LETTER));
        // Nothing came yet behind the upgrade, or it would have failed.
        let mut ws =
            WebSocketStream::from_raw_socket(ws.into_inner(), Role::Server, Some(limits)).await;
        let Some(Ok(Message::Text(text))) = timeout(HANDSHAKE_TIMEOUT, ws.next()).await? else {
            bail!("it did not say who it is");
        };
        let letter: Letter = serde_json::from_str(&text).context("malformed letter")?;
        let (answer, what) = self.aside(move |hub| hub.let_in(login, &letter)).await?;
        if matches!(answer, Enrolling::Refused { .. }) {
            eprintln!("mphd: {from}: {what}");
            self.troubles.connection(from, &what);
        }
        say_last(ws, &answer).await
    }

    /// Pairs the device with the key `id`, which has an invitation: hears
    /// who it is and gives it its secret.
    async fn enroll<S>(
        self: &Arc<Self>,
        mut ws: WebSocketStream<S>,
        admitted: Admitted,
        id: [u8; 32],
    ) -> Result<()>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        let Some(Ok(Message::Text(text))) = timeout(HANDSHAKE_TIMEOUT, ws.next()).await? else {
            bail!("it did not say who it is");
        };
        let asks: Enroll = serde_json::from_str(&text).context("malformed enrolling")?;
        let kind = asks.kind;
        let joining = asks.joining.clone();
        let joiner = joining
            .as_ref()
            .and_then(|joining| serde_json::from_str::<Joiner>(&joining.said).ok());
        if joiner.is_some_and(|joiner| self.is_out(&joiner.card)) {
            // Before the code is used: it comes again with another id.
            let answer = Enrolling::Refused {
                message: "this device was removed from the user's devices".to_owned(),
                out: true,
                gone: None,
            };
            return say_last(ws, &answer).await;
        }
        let redeem = move |hub: &Self| hub.redeem(admitted, id, &asks);
        let answer = match self.aside(redeem).await {
            Ok(None) => Enrolling::refused("this code was used, closed or is out of date"),
            // Also when it comes again for an answer that got lost: whoever
            // that is, the user hears of it.
            Ok(Some((device, secret))) => {
                let name = device.name;
                eprintln!("mphd: {name} was paired");
                let added = ServerMessage::DeviceAdded {
                    name: name.clone(),
                    kind,
                    ticket: Some(admitted.number),
                    joining,
                };
                let _ = self.added.send(serialize(&added).into());
                Enrolling::Enrolled {
                    secret,
                    name,
                    machine: self.config.machine.clone(),
                    control: admitted.control,
                    protocol: PROTOCOL_VERSION,
                }
            }
            Err(e) => Enrolling::refused(format!("{e:#}")),
        };
        say_last(ws, &answer).await
    }

    /// Serves a device on this machine, which came from `from`.
    async fn serve(self: &Arc<Self>, stream: TcpStream, from: SocketAddr) -> Result<()> {
        let accepted = timeout(HANDSHAKE_TIMEOUT, self.acceptor.accept(stream)).await;
        let stream = accepted
            .context("handshake timed out")?
            .context("TLS handshake")?;
        self.converse(stream, Origin::Here(from), ()).await
    }

    /// Serves the device at the other end of a TLS session. `arriving` is held
    /// until it said who it is.
    pub(crate) async fn converse<S>(
        self: &Arc<Self>,
        stream: TlsStream<S>,
        origin: Origin,
        arriving: impl Sized,
    ) -> Result<()>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        let came = timeout(HANDSHAKE_TIMEOUT, self.upgrade(stream, origin));
        let came = came.await.context("handshake timed out")??;
        let Some(Came {
            mut ws,
            who,
            client,
        }) = came
        else {
            return Ok(());
        };
        let device = match who {
            Who::Device(device) => device,
            Who::New(admitted, id) => return self.enroll(ws, admitted, id).await,
            Who::Member(login) => return self.enter(ws, login, origin.from()).await,
        };
        drop(arriving);
        eprintln!("mphd: {} connected from {origin}", device.name);
        let since = Instant::now();
        let address = match &origin {
            Origin::Here(_) => None,
            Origin::Peer { id, .. } => {
                self.peer.arrived(id);
                Some(self.peer.address())
            }
        };
        let Some(presence) = Presence::new(self, &device, origin, client) else {
            eprintln!("mphd: {} has too many connections", device.name);
            let what = format!("{} has too many connections", device.name);
            self.troubles.connection(origin.from(), what);
            let frame = CloseFrame {
                code: CloseCode::Again,
                reason: "this device has too many connections".into(),
            };
            let _ = timeout(GOODBYE, ws.send(Message::Close(Some(frame)))).await;
            return Ok(());
        };
        let (mut sink, mut source) = ws.split();
        let mut paired = self.paired.subscribe();
        if !paired
            .borrow_and_update()
            .digests
            .contains(&device.token_sha256)
        {
            // Paired since the hub last looked, and maybe removed again: a
            // list that is as it was then would tell nobody.
            self.refresh_devices()?;
            paired.mark_changed();
        }
        let mut found = self.peer.address();
        let mut events = self.events.subscribe();
        let mut session_events = self.session_events.subscribe();
        let mut stands = self.stands();
        let mut added = self.added.subscribe();
        let mut let_back = self.let_back.subscribe();
        let (finished, mut results) = mpsc::channel(8);
        let mut connection = Connection {
            hub: self.clone(),
            out: Outbox {
                queue: VecDeque::new(),
                flushed: true,
            },
            sessions: self.terminals.sessions(),
            channels: Channels::default(),
            following: HashMap::new(),
            unheard: Unheard::default(),
            finding: [None, None, None, None],
            address,
            introduced: self.peer.introduced(),
            heard: 0,
            circle: None,
            id: None,
            member: false,
            asks: self.asks.subscribe(),
            asking: None,
            noticed: None,
            here: matches!(origin, Origin::Here(_)),
            visible: None,
            finished,
            beside: JoinSet::new(),
            under_way: 0,
            held: presence.held.clone(),
            tunnels: presence.tunnels.clone(),
            reader: Reader::new(&self.config.home, &files::home(), device.control),
            device,
        };
        connection.say(&ServerMessage::Welcome {
            control: connection.device.control,
            protocol: PROTOCOL_VERSION,
            version: Some(env!("CARGO_PKG_VERSION").to_owned()),
        });
        connection.say_address();
        // Then the sessions, and what was seen on other devices before it
        // came.
        connection.say_sessions();
        if let Some(seen) = self.seen_so_far() {
            connection.say(&seen);
        }
        connection.say_returned(true);
        if connection.device.control {
            connection.say_ask();
        }
        connection.say_introduced();
        let left = loop {
            let idle = connection.out.idle();
            tokio::select! {
                // In this order, so a revoked device hears nothing more, and
                // what is typed goes to its terminal before that terminal's
                // output is read. Nothing new is picked up to be sent while
                // the network has not taken the last.
                biased;
                changed = paired.changed() => {
                    changed?;
                    if !paired.borrow_and_update().digests.contains(&connection.device.token_sha256) {
                        eprintln!("mphd: {} was revoked; closing {origin}", connection.device.name);
                        let what = format!("{} was removed from the devices here", connection.device.name);
                        self.troubles.connection(origin.from(), what);
                        // By whom, if it is one of the user's that was.
                        if connection.member {
                            let book = self.circle.borrow().clone();
                            let said = self.book_for(&book, &connection.device, connection.id, None);
                            let said = Message::text(serialize(&said));
                            let _ = timeout(GOODBYE, sink.send(said)).await;
                        }
                        let frame = CloseFrame { code: CloseCode::Policy, reason: "device revoked".into() };
                        let _ = timeout(GOODBYE, sink.send(Message::Close(Some(frame)))).await;
                        return Ok(());
                    }
                }
                sent = connection.out.drain(&mut sink), if !idle => if let Err(e) = sent {
                    break gone(e)?;
                },
                incoming = source.next(), if connection.out.queue.len() < MAX_WAITING
                    && connection.under_way < MAX_UNDER_WAY => match incoming {
                    None | Some(Ok(Message::Close(_))) => break HUNG_UP.to_owned(),
                    Some(Ok(Message::Binary(data))) => {
                        connection.frame(&data);
                    }
                    Some(Ok(Message::Text(text))) => {
                        let request = serde_json::from_str(&text).context("malformed request")?;
                        connection.command(request).await;
                    }
                    Some(Ok(Message::Pong(said))) => {
                        connection.channels.pace.pong(&said, Instant::now().into_std());
                        if let Ok(id) = said[..].try_into() {
                            let device = &connection.device.token_sha256;
                            self.heard_returned(device, u64::from_be_bytes(id));
                        }
                    }
                    Some(Err(e)) => break gone(e)?,
                    Some(Ok(_)) => {}
                },
                event = events.recv(), if idle => match event {
                    Ok(json) => connection.out.push(Message::text(&*json)),
                    // Notices were missed. The client reads everything again
                    // when it reconnects.
                    Err(RecvError::Lagged(_)) => bail!("{} fell too far behind", connection.device.name),
                    Err(RecvError::Closed) => return Ok(()),
                },
                Ok(()) = stands.changed(), if idle => connection.say_returned(false),
                event = session_events.recv() => match event {
                    Ok(event) => connection.follow(event),
                    Err(RecvError::Lagged(_)) if !connection.following.is_empty() => {
                        bail!("{} fell too far behind", connection.device.name);
                    }
                    Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => return Ok(()),
                },
                Some(change) = async { connection.unheard.next(&connection.following) }, if idle => {
                    connection.out.push(change);
                }
                changed = connection.sessions.changed(), if idle => {
                    changed?;
                    connection.say_sessions();
                }
                Some(changed) = async {
                    Some(connection.address.as_mut()?.changed().await)
                }, if idle => {
                    changed?;
                    connection.say_address();
                }
                // To an app on this machine nothing else says where it is found.
                Ok(()) = found.changed(), if idle && connection.here && connection.circle.is_some() => {
                    found.borrow_and_update();
                    connection.say_book(None);
                }
                Some(Ok(())) = async {
                    Some(connection.circle.as_mut()?.changed().await)
                }, if idle => connection.say_book(None),
                changed = connection.introduced.changed(), if idle => {
                    changed?;
                    connection.say_introduced();
                }
                json = added.recv(), if idle && connection.device.control => match json {
                    Ok(json) => connection.out.push(Message::text(&*json)),
                    Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => return Ok(()),
                },
                back = let_back.recv(), if idle => match back {
                    Ok((app, back)) if app == connection.device.token_sha256 && connection.visible.is_some() => {
                        connection.say(&ServerMessage::LetBack(back));
                    }
                    Ok(_) | Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => return Ok(()),
                },
                changed = connection.asks.changed(), if idle && connection.device.control => {
                    changed?;
                    connection.say_ask();
                }
                Some(finished) = results.recv(), if idle => connection.finish(finished),
                message = connection.channels.next(idle) => {
                    connection.out.push(message);
                    let ping = connection.channels.pace.ping(Instant::now().into_std());
                    if let Some(ping) = ping {
                        connection.out.push(Message::Ping(Bytes::copy_from_slice(&ping)));
                    }
                }
            }
        };
        let (name, lasted) = (&connection.device.name, since.elapsed().as_secs());
        eprintln!("mphd: {name} from {origin} left after {lasted} s: {left}");
        if left != HUNG_UP {
            let what = format!("the connection of {name} broke off: {left}");
            self.troubles.connection(origin.from(), what);
        }
        Ok(())
    }
}

/// What a device does that needs the connection no more.
const HUNG_UP: &str = "it hung up";

/// Why a device that just went away did (app killed, network gone), or the
/// error when that is another.
fn gone(error: WsError) -> Result<String, WsError> {
    match error {
        WsError::Io(e) if e.kind() != ErrorKind::UnexpectedEof => Ok(e.to_string()),
        WsError::Io(_)
        | WsError::ConnectionClosed
        | WsError::AlreadyClosed
        | WsError::Protocol(ProtocolError::ResetWithoutClosingHandshake) => Ok(HUNG_UP.to_owned()),
        other => Err(other),
    }
}

/// Says the last word, and waits until the other side hung up: it would be lost
/// if this one did.
async fn say_last<S>(mut ws: WebSocketStream<S>, answer: &Enrolling) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    ws.send(Message::text(serde_json::to_string(answer)?))
        .await?;
    let _ = timeout(GOODBYE, async {
        while let Some(Ok(_)) = ws.next().await {}
    })
    .await;
    Ok(())
}

/// Comes back when the hub is told to stop.
async fn told_to_stop() -> Result<()> {
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    tokio::select! {
        _ = terminate.recv() => {}
        _ = interrupt.recv() => {}
    }
    Ok(())
}

/// Serves on `listener` until it fails or the hub is told to stop.
pub async fn run(config: Config, listener: TcpListener) -> Result<()> {
    let identity = Identity::load_or_create(&config.home)?;
    let fingerprint = identity.fingerprint();
    let acceptor = TlsAcceptor::from(identity.server_config()?);
    let addr = listener.local_addr()?;
    let own = peer::own_login(&config.home, fingerprint, addr)?;
    let own = Device {
        name: config.machine.clone(),
        token_sha256: devices::digest(&hex::encode(&own.secret)),
        control: true,
        joined: false,
        kind: DeviceKind::Computer,
        platform: None,
        keys: Vec::new(),
        own_hub: None,
        member: false,
        by_mphd: false,
        here: true,
        let_in_by: BTreeSet::new(),
        despite: BTreeSet::new(),
    };
    let peer = Peer::new(TlsAcceptor::from(identity.server_config_for_peers()?));
    let troubles = Arc::<Troubles>::default();
    let terminals = Terminals::start(Setup {
        home: config.home.clone(),
        transcripts: config.transcripts.clone(),
        cli: config.cli.clone(),
        host: config.host.clone(),
        troubles: troubles.clone(),
    })
    .await?;
    let hub = Arc::new(Hub {
        config,
        port: addr.port(),
        started_at: unix_now(),
        troubles,
        fingerprint,
        acceptor,
        terminals,
        peer,
        own,
        circle: watch::Sender::default(),
        awake_when: watch::Sender::default(),
        awake: watch::Sender::default(),
        paired: watch::Sender::default(),
        connected: Mutex::default(),
        added: broadcast::Sender::new(EVENT_BACKLOG),
        events: broadcast::Sender::new(EVENT_BACKLOG),
        notices: Mutex::new(seen::Notices::new()),
        followers: Mutex::new(HashMap::new()),
        spending: Arc::default(),
        asks: Asks::new(),
        wanted: Wanted::new(),
        let_back: broadcast::Sender::new(16),
        session_events: broadcast::Sender::new(EVENT_BACKLOG),
        served: Default::default(),
    });
    // One that cannot be read trusts nobody, and is no reason to be away.
    let circle = circle::tidy(&hub.config.home).and_then(|()| hub.refresh_circle());
    if let Err(e) = circle {
        eprintln!("mphd: {e:#}");
        hub.troubles
            .note(TroubleKind::Connection, None, format_args!("{e:#}"));
    }
    hub.refresh_devices()?;
    // Other programs find the hub by this, once it knows who may connect.
    store::write_private(&hub.config.home.join("listen"), addr.to_string().as_bytes())?;

    tokio::spawn({
        let hub = hub.clone();
        async move { hub.watch_devices().await }
    });
    tokio::spawn({
        let hub = hub.clone();
        async move { hub.be_seen().await }
    });
    tokio::spawn(hub.clone().tell_returned());
    if let Err(e) = hub.refresh_awake() {
        eprintln!("mphd: {e:#}");
    }
    tokio::spawn(awake::keep(
        awake::Ways::of_this_system(),
        hub.terminals.sessions(),
        hub.awake_when.subscribe(),
        hub.awake.clone(),
        hub.troubles.clone(),
    ));
    tokio::spawn(transfer::sweep_forever(hub.config.home.clone()));

    let connections = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    tokio::spawn({
        let hub = hub.clone();
        let elsewhere = Arc::new(Semaphore::new(MAX_FROM_ELSEWHERE));
        async move { hub.keep_reachable(elsewhere).await }
    });
    let mut stop = pin!(told_to_stop());
    loop {
        let (stream, peer) = tokio::select! {
            accepted = listener.accept() => accepted?,
            told = &mut stop => {
                // What the connections note as they end now may come too late.
                for device in hub.connected() {
                    hub.mark_seen(&device);
                }
                hub.terminals.done().await;
                return told;
            }
        };
        // Keys and what they bring to the screen are small and many.
        let _ = stream.set_nodelay(true);
        let Ok(permit) = connections.clone().try_acquire_owned() else {
            eprintln!("mphd: too many connections; refusing {peer}");
            hub.troubles.connection(peer, "too many connections");
            continue;
        };
        let hub = hub.clone();
        tokio::spawn(async move {
            let _permit = permit;
            if let Err(e) = hub.serve(stream, peer).await {
                eprintln!("mphd: {peer}: {e:#}");
                hub.troubles.connection(peer, format_args!("{e:#}"));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use futures_util::FutureExt;
    use mphant_protocol::stream::MAX_DATA;

    use super::*;

    #[test]
    fn a_device_that_is_behind_hears_the_latest_of_each_message() {
        let mut unheard = Unheard::default();
        let (one, two): (Arc<str>, Arc<str>) = ("1".into(), "2".into());
        let change = |message, json: &str| Change {
            rev: 0,
            message,
            json: json.into(),
        };
        unheard.push(&one, change(Some(1), "before"));
        unheard.push(&two, change(Some(1), "another"));
        unheard.push(&one, change(None, "cleared"));
        unheard.push(&one, change(Some(1), "half"));
        unheard.push(&one, change(Some(2), "next"));
        unheard.push(&one, change(Some(1), "whole"));
        assert_eq!(
            heard(&mut unheard, &HashMap::new()),
            ["another", "cleared", "whole", "next"]
        );
    }

    fn heard(unheard: &mut Unheard, following: &HashMap<String, Following>) -> Vec<String> {
        std::iter::from_fn(|| unheard.next(following))
            .map(|message| message.into_text().unwrap().to_string())
            .collect()
    }

    #[test]
    fn channels_take_turns_and_one_without_room_leaves_its_own() {
        let held = Arc::new(Semaphore::new(4));
        let mut channels = Channels::default();
        for (number, pieces) in [(0, 3), (5, 1), (7, 9), (9, 2)] {
            let room = held.clone().try_acquire_owned().unwrap();
            let file = Download::new(vec![0; pieces * MAX_DATA], None, room);
            channels.open.insert(number, Channel::Download(file));
        }
        channels.open.insert(6, Channel::Reading);
        let served = |channels: &mut Channels| -> Vec<u32> {
            std::iter::from_fn(|| {
                // All of it arrives.
                channels.pace = Pace::default();
                let message = channels.next(true).now_or_never()?.into_data();
                let Some(Frame::Data { channel, .. }) = Frame::read(&message) else {
                    panic!("no data");
                };
                Some(channel)
            })
            .collect()
        };
        assert_eq!(
            served(&mut channels),
            [5, 7, 9, 0, 7, 9, 0, 7, 0, 7, 7, 7, 7, 7]
        );
        let Some(Channel::Download(file)) = channels.open.get_mut(&7) else {
            panic!("it has more to send");
        };
        file.credit(MAX_DATA as u32);
        assert_eq!(served(&mut channels), [7]);
        assert_eq!(channels.open.keys().collect::<Vec<_>>(), [&6]);
    }

    #[test]
    fn what_changes_while_a_history_is_read_waits_behind_it_once() {
        let mut unheard = Unheard::default();
        let (one, two): (Arc<str>, Arc<str>) = ("1".into(), "2".into());
        let change = |rev, message, json: String| Change {
            rev,
            message: Some(message),
            json: json.into(),
        };
        let reading = Following::Reading { id: 1, held: None };
        let mut following = HashMap::from([("1".to_owned(), reading)]);
        unheard.push(&one, change(1, 1, "in the history".into()));
        // An agent writes on for as long as the device does not read.
        for rev in 2..=1000 {
            unheard.push(&one, change(rev, 2, format!("version {rev}")));
        }
        unheard.push(&two, change(1, 1, "elsewhere".into()));
        assert_eq!(unheard.0.len(), 3);
        assert_eq!(heard(&mut unheard, &following), ["elsewhere"]);

        unheard.heard(&one, 1);
        following.clear();
        assert_eq!(heard(&mut unheard, &following), ["version 1000"]);
    }
}
