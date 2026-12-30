//! A hub connection that stays up: it reconnects with backoff and reports
//! what it sees to an observer. This is what the native apps hold.

use std::collections::{HashMap, VecDeque};
use std::future::poll_fn;
use std::mem;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::task::{Context, Poll};
use std::time::{Duration, SystemTime};

use aws_lc_rs::rand;
use futures_util::FutureExt;
use mphant_protocol::login::{Address, Login, Reach};
use mphant_protocol::stream::GRANT;
use mphant_protocol::{
    AskAnswer, ChatMessage, Command, DeviceKind, Introduced, MAX_TRANSFER_BYTES, MeantFor,
    PROMPT_KEY_LASTS, Part, Returned, ServerMessage, Session, Viewport, Why,
};
use tokio::sync::{Notify, broadcast, mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep, timeout};

use crate::diagnostics::HubLink;
#[cfg(all(unix, feature = "openssh"))]
use crate::hosts;
use crate::introduce::Handed;
use crate::outbox::Outbox;
use crate::pages::{DoorWay, PageDoor};
use crate::peer::{Device, Pulse};
use crate::prompts::{self, New, PromptSink, Prompts};
use crate::replies::{HubBook, Refusal, Reply};
#[cfg(feature = "ssh")]
use crate::ssh;
use crate::terminals::{self, Line, Terminal, TerminalSink, Terminals, What, number};
use crate::tunnel::{self, Tunnel, Tunnels};
use crate::{Connection, Error, Received, Result, Route, Sink, introduce, moved};

const FIRST_RETRY: Duration = Duration::from_secs(1);
const SLOWEST_RETRY: Duration = Duration::from_secs(30);
/// The same for a machine on a network both are on, which an attempt costs
/// little: it may just have woken, and is to be back soon after.
const SLOWEST_TO_PEER: Duration = Duration::from_secs(10);
/// A connection that ends sooner is one of those that do not last: the wait
/// after it grows with each in a row.
const STEADY: Duration = Duration::from_secs(30);

/// How a quiet connection is checked, so one that a NAT or a Wi-Fi network
/// dropped without a word is noticed and made again. After `after` without
/// a word from the hub the client pings it; if the hub has not answered
/// within `within`, the connection counts as lost. A connection that is
/// gone is thus noticed at most `after + within` after it last carried
/// anything.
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
    /// The version of Miniphant the hub comes from. None from one older than
    /// 0.1.11.
    pub version: Option<String>,
    /// Whether this device may type and start sessions there.
    pub control: bool,
    /// By number.
    pub sessions: Vec<Session>,
}

#[derive(Debug, Clone)]
pub enum Status {
    /// The first attempt, or one that was asked for ([`Client::reconnect`],
    /// a device that woke). Those the client makes by itself after a failure
    /// are not told: until one succeeds, `Retrying` stands.
    Connecting,
    Connected,
    /// The connection failed and will be tried again; for a hub that is
    /// [`Error::Outdated`] only now and then, until it was updated. One where `ssh` has
    /// something to ask waits for [`Client::reconnect`].
    Retrying(Error),
    /// The hub refused this device or failed the certificate check: the
    /// device must be paired again. Or, over SSH, its machine did not let
    /// the device in or showed another key. Retrying cannot help.
    Stopped(Error),
}

/// Something an agent or another device wants the user to see now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    /// Names it in [`Command::SeenNotice`] and
    /// [`Observer::notices_seen`].
    pub id: u64,
    /// The session it is about, when there is one.
    pub session: Option<String>,
    pub title: String,
    pub body: String,
    /// The hub itself says that sessions came back, for an app to say in its own
    /// language. It is about all of them, and the hub tells when it was seen.
    pub returned: Option<Returned>,
}

/// A device that was paired with the hub just now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceAdded {
    /// What the hub calls it.
    pub name: String,
    pub kind: DeviceKind,
    /// The [`crate::Invited::ticket`] it used, if it used one.
    pub ticket: Option<u64>,
}

/// Another machine that asks the hub's user to be let in there
/// ([`mphant_protocol::ServerMessage::Asks`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WantsIn {
    /// For [`Client::answer_ask`].
    pub ask: u64,
    /// What it calls itself, on one line. Nothing proves it but the number.
    pub name: String,
    pub kind: DeviceKind,
    /// Six digits, to be shown in two groups of three. The machine is the
    /// one it says it is only if its screen shows the same.
    pub number: String,
    /// It can let the hub's machine in too: `AllowBoth` is offered.
    pub both: bool,
    /// Its app can be one of the user's devices, and this one is on the machine
    /// it asks: [`crate::circle::Circle::lets_in`] is offered.
    pub joins: bool,
}

/// Called from the client's background task; implementations must not block.
pub trait Observer: Send + Sync + 'static {
    fn status_changed(&self, status: Status);
    fn machine_changed(&self, machine: Machine);
    fn notice(&self, notice: Notice);
    /// A new message in the conversation of a session this connection
    /// follows ([`Command::SessionChat`]), or a newer version of the message
    /// with the same `seq`.
    fn session_chat_message(&self, session: String, message: ChatMessage);
    /// The followed session went on in another conversation, or the client
    /// read it anew on a new connection: forget its messages; the ones
    /// that follow are the conversation. The client follows its sessions
    /// again on each new connection itself; an app that asks for one again
    /// there soon after gets the conversation without the hub reading it
    /// twice.
    fn session_chat_cleared(&self, session: String);
    /// These notices were seen on some device: clear their notifications.
    fn notices_seen(&self, notices: Vec<u64>);
    /// How the client reaches the hub, whenever it connected.
    fn route_changed(&self, route: Route);
    /// The hub is found elsewhere from now on. Store `login` in place of the
    /// one the client was started with. The client uses it itself from its
    /// next connection on.
    fn login_changed(&self, login: Login);
    /// A device was paired with the hub. Only devices with control hear it.
    fn device_added(&self, device: DeviceAdded);
    /// Invitations to other machines of the user's, for this device
    /// ([`crate::introduce::enroll_with_all`]).
    fn introduced(&self, machines: Vec<Introduced>);
    /// The machine that asks to be let in now, for a card over everything;
    /// none when it asks no more, was answered on another device, or the
    /// connection is gone. Only devices with control hear it.
    fn asked(&self, ask: Option<WantsIn>);
    /// The way to the machine that was let in both ways, for the app to enroll
    /// with: both users said yes. It comes only from the hub on this
    /// computer that the app wants visible; another's is dropped.
    fn let_back(&self, back: Introduced);
    /// The fingerprint the hub is announced with on the local network, in hex,
    /// after [`Client::set_visible`] and on each connection from then on:
    /// the app leaves that machine out of those it finds. None once it is
    /// no longer visible because of this device.
    fn visible(&self, peer: Option<String>);
}

type Answer = oneshot::Sender<Result<ServerMessage>>;
type Downloaded = oneshot::Sender<Reply<FilePart>>;

/// A file from the hub's machine, or a part of one.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct FilePart {
    pub bytes: Vec<u8>,
    /// How long the whole file is.
    pub whole: u64,
}

/// What the client's handles ask of its background task.
pub(crate) enum Ask {
    /// With the agent it is meant for, if it types.
    Command(Command, Option<MeantFor>, Answer),
    Upload {
        name: String,
        data: Vec<u8>,
        answer: Answer,
    },
    Download {
        session: String,
        path: String,
        part: Option<Part>,
        page: Option<String>,
        answer: Downloaded,
    },
    /// Of the connection to a program on this channel.
    Tunnel(u32, tunnel::Does),
    /// Whether the hub is to be visible because of this device.
    Visible(bool),
    Prompt(prompts::What),
    /// Of the terminal with this key.
    Terminal(u64, What),
    /// How long the hub takes to answer. Answered once [`Shared::link`] has it;
    /// dropped while there is no connection.
    Ping(oneshot::Sender<()>),
    LookAt(Address),
}

pub struct Client {
    asks: mpsc::UnboundedSender<Ask>,
    shared: Arc<Shared>,
    next_terminal: AtomicU64,
    /// The channels of connections to programs have the upper half of the
    /// numbers to themselves, as they are given here.
    next_tunnel: AtomicU32,
    /// The ways to the machine's pages that somebody has, by [`DoorWay`].
    doors: Mutex<HashMap<DoorWay, Weak<PageDoor>>>,
    /// The certificate it accepts of its hub.
    fingerprint: [u8; 32],
    task: JoinHandle<()>,
}

/// What the client's handle and its background task both see.
struct Shared {
    retry_now: Notify,
    route: Mutex<Option<Route>>,
    /// The hub, while there is a connection.
    up: watch::Sender<Option<Up>>,
    /// The connection there is, and those there were.
    link: Mutex<HubLink>,
    /// The tickets devices were paired with.
    tickets: broadcast::Sender<u64>,
    /// The codes it shows.
    shown: introduce::Shown,
    /// What the user's devices are kept in step by.
    news: Mutex<Newsroom>,
    agents: Mutex<Agents>,
}

/// A hub that is connected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Up {
    pub protocol: u32,
    pub control: bool,
    pub route: Route,
}

/// What happens on the connection to a hub that concerns the user's devices.
#[derive(Debug)]
pub(crate) enum News {
    Here(Here),
    Away,
    /// The hub does not know this device.
    Rejected,
    /// Where the hub is found now.
    Address(Address),
    /// The hub knows something else now.
    Book(HubBook),
    /// The app whose code this device came with has it join, once its user was
    /// asked if the second says so.
    Handed(Handed, bool),
}

/// A connection there is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Here {
    pub protocol: u32,
    pub control: bool,
    /// The hub is on this computer.
    pub local: bool,
    /// Where it is found from other machines, if this device comes from one.
    pub address: Option<Address>,
    /// What its machine is called, once it said so.
    pub machine: String,
}

/// Hands news on, or keeps what cannot be had again until there is somebody to
/// hear it.
#[derive(Debug, Default)]
struct Newsroom {
    here: Option<Here>,
    unheard: Vec<News>,
    to: Option<mpsc::UnboundedSender<News>>,
}

impl Newsroom {
    fn tell(&mut self, news: News) {
        match (&mut self.here, &news) {
            (here, News::Here(now)) => *here = Some(now.clone()),
            (here, News::Away | News::Rejected) => *here = None,
            (Some(here), News::Address(address)) => here.address = Some(address.clone()),
            _ => {}
        }
        let left = match &self.to {
            Some(to) => to.send(news).err().map(|unheard| unheard.0),
            None => Some(news),
        };
        if let Some(news @ (News::Handed(..) | News::Rejected)) = left {
            self.unheard.push(news);
        }
    }
}

/// The agent each session has or had last, as far as this client heard, and
/// whether it is there now.
#[derive(Default)]
struct Agents(HashMap<String, (MeantFor, bool)>);

impl Agents {
    fn heard(&mut self, sessions: &[Session]) {
        for (_, is_there) in self.0.values_mut() {
            *is_there = false;
        }
        for session in sessions {
            if let Some(agent) = MeantFor::in_session(session) {
                self.0.insert(session.id.clone(), (agent, true));
            }
        }
    }

    /// The agent that words for this session are for, also when its end was
    /// heard of a moment ago.
    fn last(&self, session: &str) -> Option<MeantFor> {
        Some(self.0.get(session)?.0.clone())
    }

    /// Whether the session has such an agent now.
    fn has(&self, session: &str, meant: &MeantFor) -> bool {
        let now = self.0.get(session);
        now.is_some_and(|(agent, is_there)| *is_there && agent.agent == meant.agent)
    }

    /// Whom `command` is meant for when it is given now.
    /// Keys are for the program one sees there, which need not be an agent.
    fn meant_by(&self, command: &Command) -> Option<MeantFor> {
        match command {
            Command::Prompt { session, .. }
            | Command::Answer { session, .. }
            | Command::SetModel { session, .. } => self.last(session),
            Command::Keys { session, .. } | Command::Stop { session } => {
                let (agent, is_there) = self.0.get(session)?;
                is_there.then(|| agent.clone())
            }
            _ => None,
        }
    }
}

impl Shared {
    fn agents(&self) -> MutexGuard<'_, Agents> {
        self.agents.lock().expect("agents lock")
    }

    fn link(&self) -> MutexGuard<'_, HubLink> {
        self.link.lock().expect("link lock")
    }

    fn tell(&self, news: News) {
        self.news.lock().expect("news lock").tell(news);
    }

    /// What the machine is called, if that is news.
    fn is_called(&self, machine: &str) {
        let mut news = self.news.lock().expect("news lock");
        if let Some(here) = news.here.as_mut().filter(|here| here.machine != machine) {
            machine.clone_into(&mut here.machine);
            let here = here.clone();
            news.tell(News::Here(here));
        }
    }
}

impl Client {
    /// Starts connecting in the background. Must be called inside a Tokio
    /// runtime. Dropping the client closes the connection. A hub on another
    /// machine is reached with the key of `device`, which it was paired with.
    pub fn start(login: Login, device: Option<Arc<Device>>, observer: Arc<dyn Observer>) -> Self {
        Self::start_with(login, device, observer, KeepAlive::default())
    }

    /// Like [`start`](Self::start), checking a quiet connection as
    /// `keep_alive` says.
    pub fn start_with(
        login: Login,
        device: Option<Arc<Device>>,
        observer: Arc<dyn Observer>,
        keep_alive: KeepAlive,
    ) -> Self {
        Self::start_on(Way::Login(device), login, observer, keep_alive)
    }

    /// Like [`start_with`](Self::start_with), over SSH: `login` is what the
    /// machine gave ([`crate::Joined`]). The hub asks for no key of `device`,
    /// which only tells when it sleeps and when its network changes.
    #[cfg(feature = "ssh")]
    pub fn start_ssh(
        login: Login,
        machine: Arc<ssh::Machine>,
        device: Option<Arc<Device>>,
        observer: Arc<dyn Observer>,
        keep_alive: KeepAlive,
    ) -> Self {
        Self::start_on(Way::Ssh(machine, device), login, observer, keep_alive)
    }

    /// The same, through the system's `ssh`.
    #[cfg(all(unix, feature = "openssh"))]
    pub fn start_host(
        login: Login,
        host: Arc<hosts::Host>,
        device: Option<Arc<Device>>,
        observer: Arc<dyn Observer>,
        keep_alive: KeepAlive,
    ) -> Self {
        Self::start_on(Way::Host(host, device), login, observer, keep_alive)
    }

    fn start_on(
        way: Way,
        login: Login,
        observer: Arc<dyn Observer>,
        keep_alive: KeepAlive,
    ) -> Self {
        let (asks, queue) = mpsc::unbounded_channel();
        let shared = Arc::new(Shared {
            retry_now: Notify::new(),
            route: Mutex::new(None),
            up: watch::Sender::new(None),
            link: Mutex::default(),
            tickets: broadcast::Sender::new(32),
            shown: Default::default(),
            news: Mutex::default(),
            agents: Mutex::default(),
        });
        let fingerprint = login.fingerprint;
        let lasting = Lasting {
            way,
            login,
            following: HashMap::new(),
            terminals: Terminals::default(),
            prompts: Prompts::default(),
            visible: false,
            asked: false,
            next_channel: 1,
        };
        let task = tokio::spawn(run(lasting, observer, queue, keep_alive, shared.clone()));
        Self {
            asks,
            shared,
            next_terminal: AtomicU64::new(0),
            next_tunnel: AtomicU32::new(0),
            doors: Mutex::default(),
            fingerprint,
            task,
        }
    }

    /// Connects now, e.g. when the device's network came back: ends the wait
    /// before the next attempt, or makes the one under way anew. While
    /// connected, checks at once whether the hub still answers. Asked while
    /// the client is between those, as just after connecting, it is kept for
    /// the next of them rather than lost.
    pub fn reconnect(&self) {
        self.shared.retry_now.notify_one();
    }

    /// The fingerprint of its hub's certificate.
    pub(crate) fn hub(&self) -> [u8; 32] {
        self.fingerprint
    }

    /// The codes it shows.
    pub(crate) fn shown(&self) -> &introduce::Shown {
        &self.shared.shown
    }

    /// What happens from now on that concerns the user's devices, what is so now
    /// first.
    pub(crate) fn news(&self) -> mpsc::UnboundedReceiver<News> {
        let (to, news) = mpsc::unbounded_channel();
        let mut room = self.shared.news.lock().expect("news lock");
        let now = room.here.clone().map(News::Here);
        let kept = std::mem::take(&mut room.unheard);
        for one in now.into_iter().chain(kept) {
            let _ = to.send(one);
        }
        room.to = Some(to);
        news
    }

    /// Another member says that the hub is found there now: for the next
    /// attempt, if there is no connection.
    pub(crate) fn look_at(&self, address: Address) {
        let _ = self.asks.send(Ask::LookAt(address));
    }

    /// Hears the ticket of every invitation a device used
    /// ([`Observer::device_added`]).
    pub(crate) fn tickets_used(&self) -> broadcast::Receiver<u64> {
        self.shared.tickets.subscribe()
    }

    /// How the client reaches the hub right now; `None` while not
    /// connected.
    pub fn route(&self) -> Option<Route> {
        *self.shared.route.lock().expect("route lock")
    }

    /// How the connection is now, and was.
    pub(crate) fn link(&self) -> HubLink {
        self.shared.link().clone()
    }

    /// Comes back once [`link`](Self::link) says how long the hub takes to
    /// answer now, or when there is no connection.
    pub(crate) async fn ping(&self) {
        let (answer, answered) = oneshot::channel();
        let _ = self.asks.send(Ask::Ping(answer));
        let _ = answered.await;
    }

    /// Sends a command and waits for its reply. Fails at once between two
    /// attempts to connect, and with an attempt that fails, instead of
    /// queueing: what was meant for a session as it was then may do harm
    /// minutes later. Only prompts wait, where the user sees them and can take
    /// them back: [`send_prompt`](Self::send_prompt). The commands that name a
    /// channel have methods of their own: [`attach`](Self::attach),
    /// [`upload`](Self::upload), [`download`](Self::download) and
    /// [`tunnel`](Self::tunnel).
    pub async fn call(&self, command: Command) -> Result<ServerMessage> {
        let meant_for = self.shared.agents().meant_by(&command);
        self.ask(|answer| Ask::Command(command, meant_for, answer))
            .await
    }

    /// Submits a prompt as [`Command::Prompt`] does, now or once the hub is
    /// there again, and returns the key that names it. Those to one session go
    /// out in order, each once the one before it was submitted. `sink` hears of
    /// all prompts to the session from now on.
    ///
    /// It is submitted once: when the connection breaks before the hub's
    /// answer, the client asks again on the next one. What is refused, or did
    /// not get out within [`PROMPT_KEY_LASTS`], comes back through the sink.
    /// What waits when the client is dropped is gone, and the sink hears no
    /// more.
    pub fn send_prompt(&self, session: String, text: String, sink: Arc<dyn PromptSink>) -> u64 {
        self.send_prompt_until(session, text, SystemTime::now() + PROMPT_KEY_LASTS, sink)
    }

    /// The same, to be sent by itself only `until` then, which is no later
    /// than that.
    pub fn send_prompt_until(
        &self,
        session: String,
        text: String,
        until: SystemTime,
        sink: Arc<dyn PromptSink>,
    ) -> u64 {
        let mut key = [0; 8];
        rand::fill(&mut key).expect("the system has random numbers");
        let key = u64::from_ne_bytes(key);
        // It waits for that one, whoever is there when it goes out.
        let meant_for = self.shared.agents().last(&session);
        // Fails only when the client is gone.
        let _ = self.asks.send(Ask::Prompt(prompts::What::Send(New {
            session,
            key,
            text,
            meant_for,
            until,
            sink,
        })));
        key
    }

    /// Takes the prompt with this key back, and returns whether it did: false
    /// once it went out ([`crate::WaitingPrompt::sent`]).
    pub async fn cancel_prompt(&self, key: u64) -> bool {
        let (answer, answered) = oneshot::channel();
        let _ = self
            .asks
            .send(Ask::Prompt(prompts::What::Cancel(key, answer)));
        answered.await.unwrap_or(false)
    }

    /// Shows a session's terminal in `sink`, now or once connected, and
    /// again on every connection after that, until the [`Terminal`] is
    /// dropped. With a `viewport` the terminal takes that size; without one
    /// it is shown at the size it has.
    pub fn attach(
        &self,
        session: String,
        viewport: Option<Viewport>,
        sink: Arc<dyn TerminalSink>,
    ) -> Terminal {
        let key = self.next_terminal.fetch_add(1, Ordering::Relaxed);
        terminals::open(key, session, viewport, sink, self.asks.clone())
    }

    /// Puts a file of this device on the hub's machine, for an agent to
    /// read, and returns where it is there. `name` says what it is called
    /// here; at most [`MAX_TRANSFER_BYTES`]. Dropping the future takes the
    /// file back: no more of it is sent, and the hub deletes what it has.
    pub async fn upload(&self, name: String, data: Vec<u8>) -> Reply<String> {
        if data.len() as u64 > MAX_TRANSFER_BYTES {
            let message = format!("{name} is larger than {} MB", MAX_TRANSFER_BYTES >> 20);
            let why = Some(Why::TooLarge);
            return Ok(Err(Refusal { message, why }));
        }
        let answer = self.ask(|answer| Ask::Upload { name, data, answer });
        crate::replies::uploaded(answer.await?)
    }

    /// Reads a file of the session's working folder as it is, `path`
    /// relative to it or, with control access, absolute.
    pub async fn download(&self, session: String, path: String) -> Reply<Vec<u8>> {
        let whole = self.ask(|answer| Ask::Download {
            session,
            path,
            part: None,
            page: None,
            answer,
        });
        Ok(whole.await?.map(|file| file.bytes))
    }

    /// Reads a part of such a file, which may be of any size, for a page that was
    /// opened from the folder `page`: see [`Command::Download`].
    pub(crate) async fn download_for_page(
        &self,
        session: String,
        path: String,
        part: Part,
        page: String,
    ) -> Reply<FilePart> {
        self.ask(|answer| Ask::Download {
            session,
            path,
            part: Some(part),
            page: Some(page),
            answer,
        })
        .await
    }

    /// Connects to a program on the hub's machine that listens on `port` of its
    /// loopback: see [`Command::Connect`].
    pub fn tunnel(&self, port: u16) -> Tunnel {
        let next = self.next_tunnel.fetch_add(1, Ordering::Relaxed);
        tunnel::open(port, next | 1 << 31, self.asks.clone())
    }

    /// Leads a web view of this device to the machine's pages. All that ask for
    /// the same way share one; it closes when the last one lets it go. Must be
    /// called inside a Tokio runtime.
    ///
    /// The web view needs a store of its own for each hub, for cookies, for what
    /// pages keep and for their service workers: `http://localhost:5173` is another
    /// page on another machine, and would else be served by what this one left.
    pub fn page_door(self: &Arc<Self>, way: DoorWay) -> Arc<PageDoor> {
        let mut doors = self.doors.lock().expect("doors lock");
        if let Some(door) = doors.get(&way).and_then(Weak::upgrade) {
            return door;
        }
        let door = Arc::new(PageDoor::new(self, way));
        doors.insert(way, Arc::downgrade(&door));
        door
    }

    /// The hub once there is a connection, now or soon.
    pub(crate) async fn up(&self) -> Result<Up> {
        const SOON: Duration = Duration::from_secs(10);
        let mut up = self.shared.up.subscribe();
        let there = timeout(SOON, up.wait_for(Option::is_some)).await;
        let there = there.ok().and_then(|there| *there.ok()?);
        there.ok_or_else(|| Error::Closed("try again once it is back".into()))
    }

    /// Comes back once this client is gone. Does not keep it.
    pub(crate) fn gone(&self) -> impl Future<Output = ()> + Send + use<> {
        let asks = self.asks.clone();
        async move { asks.closed().await }
    }

    /// Lets other machines on the local network see the hub's and ask to be
    /// let in, now and on every connection from now on. For the hub on the
    /// app's own machine, while the app is open and the user did not turn it
    /// off. [`Observer::visible`] tells when it is.
    pub fn set_visible(&self, on: bool) {
        let _ = self.asks.send(Ask::Visible(on));
    }

    /// Answers the machine of [`Observer::asked`].
    pub async fn answer_ask(&self, ask: u64, answer: AskAnswer) -> Reply<()> {
        let link = None;
        let answer = Command::AnswerAsk { ask, answer, link };
        crate::replies::done(self.call(answer).await?)
    }

    /// Lets the machine of [`Observer::asked`] in as one of the user's own,
    /// with a code of this app's: once its app proved that it has it,
    /// [`Observer::device_added`] says so. Only on the hub's own machine.
    pub(crate) async fn answer_ask_own(&self, ask: u64) -> Reply<u64> {
        let invited = match self.invite(true).await? {
            Ok(invited) => invited,
            Err(refused) => return Ok(Err(refused)),
        };
        let answer = Command::AnswerAsk {
            ask,
            answer: AskAnswer::Allow,
            link: Some(invited.link),
        };
        let answered = crate::replies::done(self.call(answer).await?)?;
        Ok(answered.map(|()| invited.ticket))
    }

    async fn ask<T>(&self, ask: impl FnOnce(oneshot::Sender<Result<T>>) -> Ask) -> Result<T> {
        let (answer, answered) = oneshot::channel();
        let lost = || Error::Closed("connection lost".into());
        self.asks.send(ask(answer)).map_err(|_| lost())?;
        answered.await.map_err(|_| lost())?
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Answers what is asked while there is no connection. Terminals are shown and
/// prompts sent once there is one, and a session that is left is not followed
/// on it.
fn refuse(ask: Ask, lasting: &mut Lasting, observer: &dyn Observer) {
    let error = || Error::Closed("try again once it is back".into());
    match ask {
        Ask::Command(command, _, answer) => {
            // Or the next connection would follow it again.
            if let Command::LeaveSessionChat { session } = &command {
                lasting.following.remove(session);
            }
            let _ = answer.send(Err(error()));
        }
        Ask::Upload { answer, .. } => {
            let _ = answer.send(Err(error()));
        }
        Ask::Download { answer, .. } => {
            let _ = answer.send(Err(error()));
        }
        Ask::Visible(on) => lasting.visible = on,
        Ask::Prompt(what) => lasting.prompts.ask(what),
        Ask::Terminal(key, what) => lasting.terminals.ask::<Sink>(key, what, None),
        // Dropped, it is broken.
        Ask::Tunnel(..) | Ask::Ping(_) => {}
        Ask::LookAt(address) => {
            if moved(&mut lasting.login, address) {
                observer.login_changed(lasting.login.clone());
            }
        }
    }
}

/// How the hub is reached.
enum Way {
    /// As its login says, from this device.
    Login(Option<Arc<Device>>),
    #[cfg(feature = "ssh")]
    Ssh(Arc<ssh::Machine>, Option<Arc<Device>>),
    #[cfg(all(unix, feature = "openssh"))]
    Host(Arc<hosts::Host>, Option<Arc<Device>>),
}

impl Way {
    async fn open(&self, login: &Login) -> Result<Connection> {
        match self {
            Self::Login(device) => Connection::open(login, device.as_ref()).await,
            #[cfg(feature = "ssh")]
            Self::Ssh(machine, _) => Connection::connect_ssh(machine, login).await,
            #[cfg(all(unix, feature = "openssh"))]
            Self::Host(host, _) => Connection::connect_host(host, login).await,
        }
    }

    /// The device's, when the hub is on another machine.
    fn pulse(&self, login: &Login) -> Option<watch::Receiver<Pulse>> {
        let device = match self {
            Self::Login(_) if matches!(login.reach, Reach::Local(_)) => &None,
            Self::Login(device) => device,
            #[cfg(feature = "ssh")]
            Self::Ssh(_, device) => device,
            #[cfg(all(unix, feature = "openssh"))]
            Self::Host(_, device) => device,
        };
        device.as_ref().map(Device::pulse)
    }
}

/// Comes back when something happened to the device's network or its sleep;
/// never without a device.
async fn beat(pulse: &mut Option<watch::Receiver<Pulse>>) -> Pulse {
    if let Some(pulse) = pulse
        && pulse.changed().await.is_ok()
    {
        return *pulse.borrow_and_update();
    }
    std::future::pending().await
}

fn asleep(pulse: &Option<watch::Receiver<Pulse>>) -> bool {
    pulse.as_ref().is_some_and(|pulse| pulse.borrow().asleep)
}

fn sleeps() -> Error {
    Error::Closed("this device sleeps".into())
}

/// What goes on from one connection to the next.
struct Lasting {
    way: Way,
    login: Login,
    /// The sessions followed, with how many messages were asked for. A hub
    /// follows them per connection, so each new one follows them again.
    following: HashMap<String, u32>,
    terminals: Terminals,
    prompts: Prompts,
    /// Whether each connection is to make the hub visible.
    visible: bool,
    /// Whether the app heard of a machine that asks and not of its end.
    asked: bool,
    next_channel: u32,
}

async fn run(
    mut lasting: Lasting,
    observer: Arc<dyn Observer>,
    mut queue: mpsc::UnboundedReceiver<Ask>,
    keep_alive: KeepAlive,
    shared: Arc<Shared>,
) {
    let mut retry = FIRST_RETRY;
    // The wait after a connection that does not last.
    let mut unsteady = FIRST_RETRY;
    let slowest = match lasting.login.reach {
        Reach::Peer(_) => SLOWEST_TO_PEER,
        Reach::Local(_) => SLOWEST_RETRY,
    };
    let mut pulse = lasting.way.pulse(&lasting.login);
    // Commands asked for while a connection was being made: it answers them.
    let mut early = VecDeque::new();
    let mut hurried = true;
    loop {
        // What happened until now, the attempt takes into account.
        if let Some(pulse) = &mut pulse {
            pulse.mark_unchanged();
        }
        let _ = shared.retry_now.notified().now_or_never();
        if hurried {
            observer.status_changed(Status::Connecting);
        }
        let attempt = {
            let open = lasting.way.open(&lasting.login);
            tokio::pin!(open);
            loop {
                lasting.prompts.tell();
                // A device that sleeps opens nothing.
                if asleep(&pulse) {
                    break Some(Err(sleeps()));
                }
                tokio::select! {
                    opened = &mut open => break Some(opened),
                    // It may wait for an answer on a network that is gone.
                    () = shared.retry_now.notified() => break None,
                    pulse = beat(&mut pulse) => {
                        if !pulse.asleep {
                            break None;
                        }
                    }
                    () = lasting.prompts.late() => {}
                    ask = queue.recv() => match ask {
                        // Keys do not wait: they would arrive late.
                        Some(Ask::Terminal(key, what)) => {
                            lasting.terminals.ask::<Sink>(key, what, None);
                        }
                        Some(Ask::Prompt(what)) => lasting.prompts.ask(what),
                        Some(ask) => early.push_back(ask),
                        None => return,
                    },
                }
            }
        };
        let Some(attempt) = attempt else {
            hurried = true;
            (retry, unsteady) = (FIRST_RETRY, FIRST_RETRY);
            continue;
        };
        let error = match attempt {
            Ok(hub) => {
                // Before, so that an app that hears it is connected can ask how.
                *shared.route.lock().expect("route lock") = Some(hub.route());
                shared.up.send_replace(Some(Up {
                    protocol: hub.protocol(),
                    control: hub.control(),
                    route: hub.route(),
                }));
                shared.link().connected(&hub);
                observer.route_changed(hub.route());
                observer.status_changed(Status::Connected);
                let since = Instant::now();
                let ended = pump(
                    hub,
                    &mut lasting,
                    &*observer,
                    &mut early,
                    &mut queue,
                    &shared,
                    &mut pulse,
                    keep_alive,
                )
                .await;
                if since.elapsed() >= STEADY {
                    unsteady = FIRST_RETRY;
                }
                retry = unsteady;
                unsteady = (unsteady * 2).min(slowest);
                lasting.terminals.disconnected();
                lasting.prompts.disconnected();
                if std::mem::take(&mut lasting.asked) {
                    observer.asked(None);
                }
                *shared.route.lock().expect("route lock") = None;
                shared.up.send_replace(None);
                shared.tell(News::Away);
                ended
            }
            Err(e) => e,
        };
        shared.link().ended(&error);
        let fatal = error.is_final();
        if error.is_lasting() {
            retry = slowest;
        }
        if matches!(error, Error::Rejected) {
            shared.tell(News::Rejected);
        }
        let on_request = error.needs_person();
        let over = fatal.then(|| error.to_string());
        if fatal {
            observer.status_changed(Status::Stopped(error));
        } else {
            observer.status_changed(Status::Retrying(error));
        }
        for ask in early.drain(..) {
            refuse(ask, &mut lasting, &*observer);
        }
        let wait = sleep(retry);
        tokio::pin!(wait);
        hurried = loop {
            if let Some(reason) = &over {
                lasting.prompts.give_up(reason);
            }
            lasting.prompts.tell();
            let awake = !asleep(&pulse);
            tokio::select! {
                () = &mut wait, if !fatal && !on_request && awake => break false,
                () = shared.retry_now.notified(), if !fatal && awake => break true,
                pulse = beat(&mut pulse), if !fatal => {
                    if !pulse.asleep && !on_request {
                        break true;
                    }
                }
                () = lasting.prompts.late() => {}
                ask = queue.recv() => match ask {
                    // Another place to look at is worth an attempt.
                    Some(Ask::LookAt(address)) => {
                        if moved(&mut lasting.login, address) {
                            observer.login_changed(lasting.login.clone());
                            if !fatal && !on_request && awake {
                                break true;
                            }
                        }
                    }
                    Some(ask) => refuse(ask, &mut lasting, &*observer),
                    None => return,
                },
            }
        };
        retry = if hurried {
            unsteady = FIRST_RETRY;
            FIRST_RETRY
        } else {
            (retry * 2).min(slowest)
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

/// The files on their way to the hub on one connection, by request: the
/// channel of each, and who waits for it.
#[derive(Default)]
struct Uploads(HashMap<u64, (u32, Answer)>);

impl Uploads {
    /// Comes back with the channel of one that nobody waits for any more.
    fn poll_given_up(&mut self, cx: &mut Context<'_>) -> Poll<u32> {
        for (&id, &mut (channel, ref mut answer)) in &mut self.0 {
            if answer.poll_closed(cx).is_ready() {
                self.0.remove(&id);
                return Poll::Ready(channel);
            }
        }
        Poll::Pending
    }
}

/// A file on its way from the hub, by its channel.
struct Download {
    request: u64,
    answer: Downloaded,
    /// How much of it comes, once the hub said.
    size: Option<u64>,
    /// How long the file is, when that is only a part of it.
    whole: Option<u64>,
    data: Vec<u8>,
    /// What came since the hub was last given room.
    ungranted: u32,
}

/// The files on their way from the hub on one connection.
#[derive(Default)]
struct Downloads(HashMap<u32, Download>);

impl Downloads {
    /// The answer to the request for one, if `reply` is that: how long the
    /// file is, or why it does not come.
    fn answered(&mut self, reply: &ServerMessage, out: &mut Outbox<Sink>) -> bool {
        let id = reply.reply_id();
        let Some(channel) = self
            .0
            .iter()
            .find_map(|(&channel, file)| (Some(file.request) == id).then_some(channel))
        else {
            return false;
        };
        match reply {
            ServerMessage::Download { size, whole, .. } if *size <= MAX_TRANSFER_BYTES => {
                let file = self.0.get_mut(&channel).expect("found above");
                file.size = Some(*size);
                file.whole = *whole;
                let missing = (*size as usize).saturating_sub(file.data.len());
                file.data.reserve_exact(missing);
                self.arrived(channel, &[], out);
            }
            ServerMessage::Download { .. } => {
                out.request(Command::Detach { channel });
                let refusal = Refusal {
                    message: "the file is too large".into(),
                    why: Some(Why::TooLarge),
                };
                self.end(channel, Ok(Err(refusal)));
            }
            ServerMessage::Failed { message, why, .. } => {
                let (message, why) = (message.clone(), why.clone());
                self.end(channel, Ok(Err(Refusal { message, why })));
            }
            other => {
                let error = Error::Protocol(format!("a download answered with {other:?}"));
                self.end(channel, Err(error));
            }
        }
        true
    }

    /// Bytes on a channel that is no terminal's. The hub says how long a file
    /// is before it sends any of it, and then sends no more than that: so at
    /// most [`MAX_TRANSFER_BYTES`] are held for one.
    fn arrived(&mut self, channel: u32, bytes: &[u8], out: &mut Outbox<Sink>) {
        let Some(file) = self.0.get_mut(&channel) else {
            return;
        };
        if file.answer.is_closed() {
            // Nobody waits for it any more.
            out.request(Command::Detach { channel });
            self.0.remove(&channel);
            return;
        }
        let come = (file.data.len() + bytes.len()) as u64;
        let Some(left) = file.size.and_then(|size| size.checked_sub(come)) else {
            out.request(Command::Detach { channel });
            let error = Error::Protocol("more of a file than the hub announced".into());
            self.end(channel, Err(error));
            return;
        };
        file.data.extend_from_slice(bytes);
        if left == 0 {
            let bytes = mem::take(&mut file.data);
            let whole = file.whole.unwrap_or(come);
            self.end(channel, Ok(Ok(FilePart { bytes, whole })));
            return;
        }
        file.ungranted += bytes.len() as u32;
        if file.ungranted >= GRANT {
            out.credit(channel, mem::take(&mut file.ungranted));
        }
    }

    fn end(&mut self, channel: u32, result: Reply<FilePart>) {
        if let Some(file) = self.0.remove(&channel) {
            let _ = file.answer.send(result);
        }
    }
}

/// Relays messages both ways until the connection fails, and says why it
/// did. What was asked `early` comes before what is in the `queue`.
#[allow(clippy::too_many_arguments)]
async fn pump(
    hub: Connection,
    lasting: &mut Lasting,
    observer: &dyn Observer,
    early: &mut VecDeque<Ask>,
    queue: &mut mpsc::UnboundedReceiver<Ask>,
    shared: &Shared,
    pulse: &mut Option<watch::Receiver<Pulse>>,
    keep_alive: KeepAlive,
) -> Error {
    let Lasting {
        way,
        login,
        following,
        terminals,
        prompts,
        visible,
        asked: machine_asks,
        next_channel,
    } = lasting;
    let (control, protocol) = (hub.control(), hub.protocol);
    let local = hub.route() == Route::Local;
    let shares = match way {
        Way::Login(device) => device.as_ref(),
        #[cfg(any(feature = "ssh", all(unix, feature = "openssh")))]
        _ => None,
    };
    if *login != hub.login {
        *login = hub.login;
        observer.login_changed(login.clone());
    }
    let address = match &login.reach {
        Reach::Peer(address) => Some(address.clone()),
        Reach::Local(_) => None,
    };
    shared.tell(News::Here(Here {
        protocol,
        control,
        local,
        address,
        machine: String::new(),
    }));
    let version = hub.version;
    let mut incoming = hub.incoming;
    let mut out = Outbox::new(hub.sink, hub.next_id);
    // An older hub would take it for a broken connection.
    let mut own_hub = shares
        .filter(|_| protocol >= 18)
        .map(|device| device.own_hub.subscribe());
    if let Some(own_hub) = &mut own_hub
        && let Some(hub) = own_hub.borrow_and_update().clone()
    {
        out.request(Command::OwnHub { hub });
    }
    // What to say to the app once the hub answered.
    let mut making_visible: Option<u64> =
        visible.then(|| out.request(Command::Visible { on: true }));
    // The sessions followed on an earlier connection, followed on this one
    // by the request with each id. The history that answers is passed on as
    // the conversation read anew, unless the app asked for the session
    // meanwhile: then it answers that.
    let mut resumed: HashMap<u64, String> = HashMap::new();
    // The conversations passed on that way, as they have gone on since,
    // with the number of messages asked for, until the app asks for the
    // session on this connection too: what it is answered with instead of
    // a second history from the hub (#59). Kept only until the connection is
    // next checked, as not every app asks.
    let mut passed: HashMap<String, (u32, Vec<ChatMessage>)> = HashMap::new();
    for (session, &limit) in following.iter() {
        let id = out.request(Command::SessionChat {
            session: session.clone(),
            limit,
        });
        resumed.insert(id, session.clone());
    }
    terminals.connected(&mut Line {
        out: &mut out,
        control,
        next_channel,
    });
    prompts.connected(protocol);
    // An older hub types what is meant for an agent to whoever is there: whether
    // that one is still there is looked at here, once the hub told.
    let aims = protocol >= 22;
    let mut listed = false;
    // The app's last request to follow each session, by id, until answered.
    let mut asked: HashMap<u64, String> = HashMap::new();
    let mut waiting: HashMap<u64, Answer> = HashMap::new();
    let mut uploads = Uploads::default();
    let mut downloads = Downloads::default();
    let mut tunnels = Tunnels::default();
    // When the hub is next to be pinged, or found silent; and when it was
    // pinged, while that ping is unanswered.
    let check = sleep(keep_alive.after);
    tokio::pin!(check);
    let mut pinged: Option<Instant> = None;
    // When the first ping was sent that the hub's next pong answers, and who
    // waits for that.
    let mut timed: Option<Instant> = None;
    let mut timing: Vec<oneshot::Sender<()>> = Vec::new();
    loop {
        // What was asked for before a prompt, such as another model, counts
        // for it.
        if early.is_empty() {
            prompts.send(
                |session, meant| match aims || listed {
                    true => Some(aims || shared.agents().has(session, meant)),
                    false => None,
                },
                |meant_for, command| out.request_for(meant_for, command),
            );
        }
        prompts.tell();
        let sent = out.next_id();
        tokio::select! {
            error = out.drive() => return error,
            () = &mut check => {
                // An app that asks for its sessions again has done so by now.
                passed.clear();
                let heard = incoming.heard.last();
                // Anything at all from the hub since the ping answers it.
                if pinged.is_some_and(|at| heard >= at) {
                    pinged = None;
                }
                let now = Instant::now();
                if pinged.is_some() {
                    return Error::Unreachable("the hub stopped answering".into());
                } else if now >= heard + keep_alive.after {
                    out.ping();
                    timed.get_or_insert(now);
                    pinged = Some(now);
                    check.as_mut().reset(now + keep_alive.within);
                } else {
                    check.as_mut().reset(heard + keep_alive.after);
                }
            }
            asleep = async {
                tokio::select! {
                    () = shared.retry_now.notified() => false,
                    pulse = beat(pulse) => pulse.asleep,
                }
            } => {
                if asleep {
                    return sleeps();
                }
                // Whether it still answers is asked now rather than later.
                if pinged.is_none() {
                    let now = Instant::now();
                    out.ping();
                    timed.get_or_insert(now);
                    pinged = Some(now);
                    check.as_mut().reset(now + keep_alive.within);
                }
            }
            channel = poll_fn(|cx| uploads.poll_given_up(cx)) => {
                out.cancel(channel);
                out.request(Command::Detach { channel });
            }
            Some(hub) = async {
                let own_hub = own_hub.as_mut()?;
                own_hub.changed().await.ok()?;
                own_hub.borrow_and_update().clone()
            } => {
                out.request(Command::OwnHub { hub });
            }
            received = incoming.arrive(sent) => match received {
                Err(e) => return e,
                Ok(None) => {
                    if let Some(at) = timed.take() {
                        shared.link().pinged(at.elapsed());
                    }
                    for one in timing.drain(..) {
                        let _ = one.send(());
                    }
                }
                Ok(Some(Received::Data { channel, bytes })) => {
                    if downloads.0.contains_key(&channel) {
                        downloads.arrived(channel, &bytes, &mut out);
                    } else if tunnels.has(channel) {
                        tunnels.arrived(channel, bytes, &mut out);
                    } else {
                        terminals.output(channel, bytes);
                    }
                }
                Ok(Some(Received::Credit { channel, bytes })) => tunnels.credit(channel, bytes),
                Ok(Some(Received::End { channel })) => tunnels.ended(channel),
                Ok(Some(Received::Message(message))) => match message {
                    ServerMessage::Sessions { machine, sessions } => {
                        shared.is_called(&machine);
                        shared.agents().heard(&sessions);
                        listed = true;
                        observer.machine_changed(Machine {
                            name: machine,
                            protocol,
                            version: version.clone(),
                            control,
                            sessions,
                        });
                    }
                    ServerMessage::Terminal { channel, state } => terminals.state(channel, state),
                    ServerMessage::Detached { channel, reason } => {
                        if downloads.0.contains_key(&channel) {
                            let reason = reason.unwrap_or_else(|| "the file broke off".into());
                            downloads.end(channel, Ok(Err(reason.into())));
                        } else if tunnels.has(channel) {
                            tunnels.broke_off(channel, reason);
                        } else {
                            terminals.detached(channel, reason);
                        }
                    }
                    ServerMessage::Notice { id, session, title, body, returned } => {
                        observer.notice(Notice { id, session, title, body, returned });
                    }
                    ServerMessage::NoticesSeen { notices } => observer.notices_seen(notices),
                    ServerMessage::Reach(address) => {
                        if address.valid() {
                            shared.tell(News::Address(address.clone()));
                        }
                        if moved(login, address) {
                            observer.login_changed(login.clone());
                        }
                    }
                    ServerMessage::Book { id: None, .. } => {
                        if let Some(book) = HubBook::read(message) {
                            shared.tell(News::Book(book));
                        }
                    }
                    ServerMessage::DeviceAdded { name, kind, ticket, joining } => {
                        if let Some(ticket) = ticket {
                            if let Some(joining) = joining {
                                shared.shown.came(ticket, &login.fingerprint, &joining);
                            }
                            // Nobody may wait for it.
                            let _ = shared.tickets.send(ticket);
                        }
                        observer.device_added(DeviceAdded { name, kind, ticket });
                    }
                    // What does not open is of the hub's own making.
                    ServerMessage::Introduced { sealed } => {
                        if let Some(machines) = shares.and_then(|device| {
                            device.shares.open(&login.fingerprint, &sealed)
                        }) {
                            observer.introduced(machines);
                        } else if let Some((handed, ask)) = shares.and_then(|device| {
                            device.shares.take_book(&login.fingerprint, &sealed)
                        }) {
                            shared.tell(News::Handed(handed, ask));
                        }
                    }
                    ServerMessage::LetBack(Introduced { machine, link }) => {
                        if *visible
                            && local
                            && let Some(invitation) = crate::introduce::from_a_machine(&link)
                        {
                            let link = invitation.to_string();
                            observer.let_back(Introduced { machine, link });
                        }
                    }
                    ServerMessage::Asks { ask, name, kind, number, both, joins } => {
                        *machine_asks = true;
                        let joins = joins && local && *visible;
                        observer.asked(Some(WantsIn { ask, name, kind, number, both, joins }));
                    }
                    ServerMessage::AskEnded { .. } => {
                        *machine_asks = false;
                        observer.asked(None);
                    }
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
                        let Some(id) = reply.reply_id() else {
                            continue;
                        };
                        if making_visible == Some(id) {
                            making_visible = None;
                            if let ServerMessage::Visible { peer, .. } = reply {
                                observer.visible(peer);
                            }
                            continue;
                        }
                        // Answered as the app's own request if it took it over.
                        if let Some(session) = resumed.remove(&id)
                            && !asked.contains_key(&id)
                        {
                            if let ServerMessage::SessionHistory { messages, .. } = reply {
                                observer.session_chat_cleared(session.clone());
                                for message in &messages {
                                    observer.session_chat_message(session.clone(), message.clone());
                                }
                                let limit = following[&session];
                                passed.insert(session, (limit, messages));
                            } else {
                                following.remove(&session);
                            }
                            continue;
                        }
                        if let Some(session) = asked.remove(&id)
                            && !matches!(reply, ServerMessage::SessionHistory { .. })
                        {
                            following.remove(&session);
                        }
                        if let ServerMessage::Failed { message, why, .. } = &reply {
                            let (message, why) = (message.clone(), why.clone());
                            terminals.refused(id, Refusal { message, why });
                        }
                        if let Some((channel, answer)) = uploads.0.remove(&id) {
                            // Answered before all of it went: refused.
                            out.cancel(channel);
                            let _ = answer.send(Ok(reply));
                            continue;
                        }
                        if downloads.answered(&reply, &mut out)
                            || tunnels.answered(&reply)
                            || prompts.answered(&reply)
                        {
                            continue;
                        }
                        if let Some(answer) = waiting.remove(&id) {
                            let _ = answer.send(Ok(reply));
                        }
                    }
                },
            },
            ask = async {
                match early.pop_front() {
                    Some(ask) => Some(ask),
                    None => queue.recv().await,
                }
            } => match ask {
                None => return Error::Closed("client stopped".into()),
                Some(Ask::Terminal(key, what)) => {
                    let mut line = Line { out: &mut out, control, next_channel };
                    terminals.ask(key, what, Some(&mut line));
                }
                Some(Ask::Ping(answer)) => {
                    if timed.is_none() {
                        out.ping();
                        timed = Some(Instant::now());
                    }
                    timing.push(answer);
                }
                // The hub said itself where it is.
                Some(Ask::LookAt(_)) => {}
                Some(Ask::Visible(on)) => {
                    if std::mem::replace(visible, on) != on {
                        making_visible = Some(out.request(Command::Visible { on }));
                    }
                }
                Some(Ask::Prompt(what)) => prompts.ask(what),
                Some(Ask::Upload { name, data, answer }) => {
                    let channel = number(next_channel);
                    let size = data.len() as u64;
                    let id = out.request(Command::Upload { name, size, channel });
                    out.file(channel, data);
                    uploads.0.insert(id, (channel, answer));
                }
                Some(Ask::Tunnel(channel, does)) => {
                    tunnels.ask(channel, does, protocol, &mut out);
                }
                Some(Ask::Download { session, path, part, page, answer }) => {
                    let channel = number(next_channel);
                    let request = out.request(Command::Download { session, path, channel, part, page });
                    downloads.0.insert(channel, Download {
                        request,
                        answer,
                        size: None,
                        whole: None,
                        data: Vec::new(),
                        ungranted: 0,
                    });
                }
                // The app asks for a session the client followed again on
                // this connection: the hub is not asked twice. Its history
                // answers the app if still on the way, else the
                // conversation as passed on.
                Some(Ask::Command(Command::SessionChat { session, limit }, _, answer))
                    if following.get(&session) == Some(&limit)
                        && (passed.contains_key(&session)
                            || resumed.iter().any(|(id, s)| *s == session && !asked.contains_key(id))) =>
                {
                    if let Some((_, messages)) = passed.remove(&session) {
                        let history = ServerMessage::SessionHistory { id: 0, session, messages };
                        let _ = answer.send(Ok(history));
                    } else if let Some(id) = resumed
                        .iter()
                        .find(|&(id, s)| *s == session && !asked.contains_key(id))
                        .map(|(&id, _)| id)
                    {
                        asked.insert(id, session);
                        waiting.insert(id, answer);
                    }
                }
                Some(Ask::Command(command, meant_for, answer)) => {
                    if let Some(refused) = crate::replies::too_old(protocol, &command) {
                        let _ = answer.send(Ok(refused));
                        continue;
                    }
                    if let Command::Prompt { session, .. } = &command
                        && let Some(meant) = &meant_for
                        && !aims
                        && !shared.agents().has(session, meant)
                    {
                        let Refusal { message, why } = prompts::has_ended();
                        let _ = answer.send(Ok(ServerMessage::Failed { id: 0, message, why }));
                        continue;
                    }
                    let mut follows = None;
                    if let Command::SessionChat { session, .. }
                    | Command::LeaveSessionChat { session } = &command
                    {
                        // The hub numbers the messages anew: a history that
                        // is still on its way is out of date, and so is a
                        // refusal.
                        passed.remove(session);
                        resumed.retain(|_, resumed| resumed != session);
                        asked.retain(|_, asked| asked != session);
                    }
                    match &command {
                        Command::SessionChat { session, limit } => {
                            following.insert(session.clone(), *limit);
                            follows = Some(session.clone());
                        }
                        Command::LeaveSessionChat { session } => {
                            following.remove(session);
                        }
                        _ => {}
                    }
                    let id = out.request_for(meant_for, command);
                    if let Some(session) = follows {
                        asked.insert(id, session);
                    }
                    waiting.insert(id, answer);
                }
            },
        }
    }
}
