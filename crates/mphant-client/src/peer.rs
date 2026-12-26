//! The way to other machines. [iroh](https://iroh.computer) finds it from
//! this device's key to a hub's: straight, through whatever routers are in
//! between, or through a relay. It is trusted with nothing else; what runs
//! inside is the session every way has (see [`crate::Connection`]).
//!
//! A process has one [`Device`]. It opens nothing before there is something
//! to reach, makes one iroh connection to each machine, whatever number of
//! our connections run in it, and closes again when nobody uses it. It talks
//! to the relays of the machines it reaches and to no other.

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::pin::{Pin, pin};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::task::{Context, Poll};
use std::time::{Duration, SystemTime};

use futures_util::{SinkExt, StreamExt};
use iroh::address_lookup::{AddressLookupBuilder, DnsAddressLookup, PkarrResolver};
use iroh::endpoint::{
    Connection, ConnectionError, QuicTransportConfig, RecvStream, SendStream, VarInt, presets,
};
use iroh::{
    Endpoint, EndpointAddr, EndpointId, RelayConfig, RelayMap, RelayMode, RelayUrl, SecretKey,
    TransportAddr, Watcher,
};
use mphant_protocol::login::{
    ALPN, ENROLL_PATH, Enroll, Enrolling, Invitation, Login, MAX_KEYS, Reach, RelayAt, close,
};
use mphant_protocol::{DeviceKind, OLDEST_HUB, hex};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::watch;
use tokio::time::{Instant, sleep, timeout, timeout_at};
use tokio_tungstenite::tungstenite::{Error as WsError, Message};

use crate::{Error, Io, Result, introduce, session};

/// The time a machine has to answer from anywhere: looking up its relay,
/// reaching that, and the first words.
pub(crate) const DIAL: Duration = Duration::from_secs(20);
/// The time it has on a connection that was there before. One that does not
/// answer in that time is taken for dead, and another made.
pub(crate) const ANSWER: Duration = Duration::from_secs(5);
/// How long the endpoint stays after its last use: the next one is often
/// close behind.
const LINGER: Duration = Duration::from_secs(30);
/// How long saying goodbye may take.
const GOODBYE: Duration = Duration::from_secs(1);
/// How often to look whether the machine slept.
const LOOK: Duration = Duration::from_secs(5);
/// The time enrolling has, with every attempt.
const ENROLL: Duration = Duration::from_secs(45);

/// What this device is known by to hubs' machines. The app keeps it where it
/// keeps its logins, which are worth nothing without it. Wiped from memory
/// when dropped.
#[derive(Clone)]
pub struct DeviceKey(SecretKey);

impl DeviceKey {
    pub fn generate() -> Self {
        Self(SecretKey::generate())
    }

    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(SecretKey::from_bytes(&bytes))
    }

    pub fn to_bytes(&self) -> [u8; 32] {
        self.0.to_bytes()
    }

    /// The `n`th of a family of keys, the first of which is this one.
    fn nth(&self, n: usize) -> Self {
        if n == 0 {
            return self.clone();
        }
        let mut hash = Sha256::new();
        hash.update(b"mphant-device-key-v1\0");
        hash.update(self.0.to_bytes());
        hash.update([n as u8]);
        Self::from_bytes(hash.finalize().into())
    }

    /// What a hub knows the others of the `n`th one's family by, in hex.
    fn family(&self, n: usize) -> Vec<String> {
        let others = (0..MAX_KEYS).filter(|&other| other != n);
        others
            .map(|other| hex::encode(&self.nth(other).id()))
            .collect()
    }

    fn id(&self) -> [u8; 32] {
        *self.0.public().as_bytes()
    }
}

/// Whether the device may use its connections, and how often something
/// happened to its network.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Pulse {
    pub asleep: bool,
    beat: u64,
}

/// This process's end of every connection to another machine.
pub struct Device {
    key: DeviceKey,
    /// The other keys of its family, hex.
    family: Vec<String>,
    /// Whether it tries ways other than through a relay.
    ways: Ways,
    up: tokio::sync::Mutex<Option<Up>>,
    holds: Arc<Holds>,
    links: Mutex<HashMap<EndpointId, Arc<tokio::sync::Mutex<Weak<Link>>>>>,
    pulse: watch::Sender<Pulse>,
    /// What the codes it was paired with seal other machines with.
    pub(crate) shares: introduce::Shares,
    /// The hub on this computer, or that there is none, once the app said it.
    pub(crate) own_hub: watch::Sender<Option<Option<String>>>,
}

/// Where an endpoint sends and hears.
#[derive(Clone, Copy)]
enum Ways {
    All,
    Relay,
    ThisMachine,
}

/// The endpoint while there is one, with what it was told of relays.
struct Up {
    endpoint: Endpoint,
    relays: BTreeMap<RelayUrl, Arc<RelayConfig>>,
    /// It asks n0 where machines are.
    lookup: bool,
}

/// What uses the endpoint, with the relay it needs.
struct Holds {
    held: Mutex<HashMap<u64, Option<RelayAt>>>,
    next: AtomicU64,
    count: watch::Sender<usize>,
}

struct Hold {
    holds: Arc<Holds>,
    number: u64,
}

impl Holds {
    fn hold(self: &Arc<Self>, relay: Option<RelayAt>) -> Hold {
        let number = self.next.fetch_add(1, Ordering::Relaxed);
        self.change(|held| {
            held.insert(number, relay);
        });
        Hold {
            holds: self.clone(),
            number,
        }
    }

    fn change(&self, change: impl FnOnce(&mut HashMap<u64, Option<RelayAt>>)) {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        change(&mut held);
        self.count.send_replace(held.len());
    }

    /// The relays that are needed now, and whether n0's lookup is.
    fn relays(&self) -> (BTreeMap<RelayUrl, Arc<RelayConfig>>, bool) {
        let held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut relays, mut public) = (BTreeMap::new(), false);
        for relay in held.values().flatten() {
            match relay {
                RelayAt::Public { .. } => public = true,
                RelayAt::Own { url, token } => {
                    let Some(relay) = own_relay(url, token.as_deref()) else {
                        continue;
                    };
                    relays.insert(relay.url.clone(), Arc::new(relay));
                }
            }
        }
        if public {
            for relay in RelayMode::Default.relay_map().relays::<Vec<_>>() {
                relays.insert(relay.url.clone(), relay);
            }
        }
        (relays, public)
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        self.holds.change(|held| {
            held.remove(&self.number);
        });
    }
}

/// A relay of the user's as iroh takes it.
pub fn own_relay(url: &str, token: Option<&str>) -> Option<RelayConfig> {
    let url: RelayUrl = url.parse().ok()?;
    // One without TLS is on this machine, for trying it, and tells nobody
    // their address.
    let mut relay = match url.scheme() {
        "http" => RelayConfig::new(url, None),
        _ => RelayConfig::from(url),
    };
    if let Some(token) = token {
        relay = relay.with_auth_token(token);
    }
    Some(relay)
}

/// What kept a relay from being of use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RelayTrouble {
    /// It does not let this machine in, in its words: it wants a token, or
    /// another one.
    Refused(String),
    /// It could not be reached.
    Unreachable,
}

impl RelayTrouble {
    /// What is wrong with the relays `endpoint` uses, unless one of them
    /// works.
    pub fn of(endpoint: &Endpoint) -> Option<Self> {
        let relays = endpoint.home_relay_status().get();
        if relays.iter().any(|relay| relay.is_connected()) {
            return None;
        }
        let refused = relays.iter().find_map(|relay| relay.auth_denied_reason());
        Some(refused.map_or(Self::Unreachable, |why| Self::Refused(why.to_owned())))
    }
}

/// How iroh's connections are to behave, at both ends: only streams the
/// device opens, `streams` of them at once.
pub fn transport(streams: u32) -> QuicTransportConfig {
    QuicTransportConfig::builder()
        .max_concurrent_bidi_streams(streams.into())
        .max_concurrent_uni_streams(0u32.into())
        .datagram_receive_buffer_size(None)
        .build()
}

/// Comes back once this machine slept: time went on while processes did not.
/// Their connections may be long gone then, and nobody says so.
pub async fn slept() {
    let mut last = (Instant::now(), SystemTime::now());
    loop {
        sleep(LOOK).await;
        let now = (Instant::now(), SystemTime::now());
        let ran = now.0 - last.0;
        if now.1.duration_since(last.1).unwrap_or_default() > ran + LOOK {
            return;
        }
        last = now;
    }
}

/// Who brought a link to this device. Only the user's word counts for the key
/// in it ([`Invitation::share`]), with which more machines can come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkFrom {
    /// The user scanned, pasted or opened it.
    User,
    /// Another machine wrote it. A key in it is that machine's own, and would
    /// let its hub add machines nobody asked for: it is left alone.
    Machine,
}

impl Device {
    pub fn new(key: DeviceKey) -> Arc<Self> {
        Self::with(key, Vec::new(), Ways::All)
    }

    /// One of several processes that share a key and run at the same time,
    /// such as `mph` in two terminals: the `n`th below [`MAX_KEYS`]. A relay
    /// delivers to one connection per key, so each needs its own; the hub
    /// learns all of them when one enrolls.
    pub fn nth(key: &DeviceKey, n: usize) -> Arc<Self> {
        Self::with(key.nth(n), key.family(n), Ways::All)
    }

    /// [`nth`](Self::nth) [`on_this_machine`](Self::on_this_machine).
    #[doc(hidden)]
    pub fn nth_on_this_machine(key: &DeviceKey, n: usize) -> Arc<Self> {
        Self::with(key.nth(n), key.family(n), Ways::ThisMachine)
    }

    /// As on a network that lets nothing directly through, for tests.
    #[doc(hidden)]
    pub fn behind_a_wall(key: DeviceKey) -> Arc<Self> {
        Self::with(key, Vec::new(), Ways::Relay)
    }

    /// Which reaches and is reached by this machine only, for tests: a
    /// firewall would ask its user about every other program.
    #[doc(hidden)]
    pub fn on_this_machine(key: DeviceKey) -> Arc<Self> {
        Self::with(key, Vec::new(), Ways::ThisMachine)
    }

    fn with(key: DeviceKey, family: Vec<String>, ways: Ways) -> Arc<Self> {
        Arc::new(Self {
            key,
            family,
            ways,
            up: tokio::sync::Mutex::new(None),
            holds: Arc::new(Holds {
                held: Mutex::default(),
                next: AtomicU64::new(0),
                count: watch::Sender::new(0),
            }),
            links: Mutex::default(),
            pulse: watch::Sender::new(Pulse {
                asleep: false,
                beat: 0,
            }),
            shares: Default::default(),
            own_hub: watch::Sender::new(None),
        })
    }

    /// Says which hub runs on this computer, by its certificate's fingerprint
    /// in hex, or that none does. Every machine this device is connected to
    /// hears it, now and later, and shows the two as one
    /// ([`mphant_protocol::DeviceInfo::machine`]).
    pub fn set_machine(&self, hub: Option<String>) {
        self.own_hub.send_if_modified(|said| {
            let news = said.as_ref() != Some(&hub);
            *said = Some(hub);
            news
        });
    }

    /// What a hub knows this device by.
    pub fn id(&self) -> [u8; 32] {
        self.key.id()
    }

    /// Says goodbye to every machine and closes everything, e.g. as a phone
    /// puts the app to sleep. Clients wait, without trying, until
    /// [`wake`](Self::wake).
    pub fn sleep(&self) {
        self.pulse.send_if_modified(|pulse| {
            let awake = !pulse.asleep;
            pulse.asleep = true;
            awake
        });
    }

    /// Has clients connect again at once.
    pub fn wake(&self) {
        self.pulse.send_modify(|pulse| {
            pulse.asleep = false;
            pulse.beat += 1;
        });
    }

    /// Something happened to the device's network, or may have: looks at it
    /// anew, checks every connection, and has clients that wait for their
    /// next attempt make it now. Where the system tells programs of such
    /// changes, which Android and iOS do not, this happens by itself.
    pub fn network_changed(&self) {
        self.pulse.send_modify(|pulse| pulse.beat += 1);
    }

    pub(crate) fn pulse(&self) -> watch::Receiver<Pulse> {
        self.pulse.subscribe()
    }

    /// Says goodbye before the process ends, which would leave machines
    /// waiting for a word from it.
    pub async fn close(&self) {
        self.sleep();
        let up = self.up.lock().await.take();
        if let Some(up) = up {
            let _ = timeout(GOODBYE, up.endpoint.close()).await;
        }
    }

    /// The endpoint, started if there is none, held up and ready for `relay`
    /// as long as the hold lasts.
    async fn hold(self: &Arc<Self>, relay: Option<&RelayAt>) -> Result<(Endpoint, Hold)> {
        let mut up = self.up.lock().await;
        if self.pulse.borrow().asleep {
            return Err(Error::Closed("this device sleeps".into()));
        }
        let hold = self.holds.hold(relay.cloned());
        if up.as_ref().is_none_or(|up| up.endpoint.is_closed()) {
            let endpoint = self
                .bind()
                .await
                .map_err(|e| Error::Unreachable(format!("cannot open a socket: {e}")))?;
            tokio::spawn(keep(
                Arc::downgrade(self),
                endpoint.clone(),
                self.pulse.subscribe(),
                self.holds.count.subscribe(),
            ));
            *up = Some(Up {
                endpoint,
                relays: BTreeMap::new(),
                lookup: false,
            });
        }
        let up = up.as_mut().expect("just made");
        up.follow(self.holds.relays()).await;
        Ok((up.endpoint.clone(), hold))
    }

    async fn bind(&self) -> Result<Endpoint, iroh::endpoint::BindError> {
        // It is told which relays to use as they are needed.
        let mut builder = Endpoint::builder(presets::Minimal)
            .secret_key(self.key.0.clone())
            .transport_config(transport(0))
            .relay_mode(RelayMode::Custom(RelayMap::empty()));
        match self.ways {
            Ways::All => {}
            Ways::Relay => builder = builder.clear_ip_transports(),
            Ways::ThisMachine => {
                builder = builder
                    .clear_ip_transports()
                    .bind_addr((Ipv4Addr::LOCALHOST, 0))
                    .expect("a loopback address is valid");
            }
        }
        builder.bind().await
    }

    /// What is wrong with the relays of this device now, if anything.
    pub(crate) async fn relay_trouble(&self) -> Option<RelayTrouble> {
        let up = self.up.lock().await;
        up.as_ref().and_then(|up| RelayTrouble::of(&up.endpoint))
    }

    /// The connection to the machine `id`, or a new one; true when it was
    /// made for this call. Whoever asks while one is being made waits for
    /// that one.
    pub(crate) async fn link(
        self: &Arc<Self>,
        id: [u8; 32],
        relay: Option<&RelayAt>,
        addrs: &[SocketAddr],
    ) -> Result<(Arc<Link>, bool)> {
        let id = machine(id)?;
        let slot = {
            let mut links = self.links.lock().unwrap_or_else(PoisonError::into_inner);
            links.entry(id).or_default().clone()
        };
        let mut slot = slot.lock().await;
        if let Some(link) = slot.upgrade()
            && link.lives()
        {
            return Ok((link, false));
        }
        let link = Arc::new(self.dial(id, relay, addrs, ALPN).await?);
        *slot = Arc::downgrade(&link);
        Ok((link, true))
    }

    async fn dial(
        self: &Arc<Self>,
        id: EndpointId,
        relay: Option<&RelayAt>,
        addrs: &[SocketAddr],
        alpn: &[u8],
    ) -> Result<Link> {
        let deadline = Instant::now() + DIAL;
        let (endpoint, hold) = self.hold(relay).await?;
        let near = match relay {
            None => None,
            Some(RelayAt::Public { near }) => near.as_deref(),
            Some(RelayAt::Own { url, .. }) => Some(url.as_str()),
        };
        let to = EndpointAddr::from_parts(
            id,
            addrs.iter().copied().map(TransportAddr::Ip).chain(
                near.and_then(|url| url.parse().ok())
                    .map(TransportAddr::Relay),
            ),
        );
        let connection = match timeout_at(deadline, endpoint.connect(to, alpn)).await {
            Ok(Ok(connection)) => connection,
            failed => {
                let trouble = relay.and_then(|_| RelayTrouble::of(&endpoint));
                return Err(Error::Unreachable(match (trouble, failed) {
                    (Some(RelayTrouble::Refused(why)), _) => {
                        format!("the relay does not let this device in: {why}")
                    }
                    (Some(RelayTrouble::Unreachable), _) => {
                        "neither the machine nor the relay answers".into()
                    }
                    (None, Ok(Err(e))) => format!("the machine does not answer: {e}"),
                    (None, _) => "the machine does not answer".into(),
                }));
            }
        };
        let relayed = watch::Sender::new(relayed(&connection));
        let route = relayed.subscribe();
        // Told whenever the way changes, until the connection ends. It does
        // not keep it open.
        let mut events = connection.path_events();
        let weak = connection.weak_handle();
        tokio::spawn(async move {
            while events.next().await.is_some()
                && let Some(connection) = weak.upgrade()
            {
                let now = self::relayed(&connection);
                relayed.send_if_modified(|was| std::mem::replace(was, now) != now);
            }
        });
        Ok(Link {
            connection,
            relayed: route,
            given_up: AtomicBool::new(false),
            _hold: hold,
        })
    }

    /// Opens a stream to the machine `id` at `addrs`, on the local network,
    /// on a connection of its own, for a conversation other than a session.
    pub async fn connect(
        self: &Arc<Self>,
        id: [u8; 32],
        addrs: &[SocketAddr],
        alpn: &[u8],
    ) -> Result<Stream> {
        let link = self.dial(machine(id)?, None, addrs, alpn).await?;
        Arc::new(link).open().await
    }

    /// Pairs this device with the machine that gave `invitation`, as `name`.
    /// `from` says how the link came here.
    pub async fn enroll(
        self: &Arc<Self>,
        invitation: &Invitation,
        from: LinkFrom,
        name: &str,
        kind: DeviceKind,
    ) -> Result<Enrolled> {
        let enroll = Enroll {
            name: name.to_owned(),
            kind,
            platform: platform(),
            keys: self.family.clone(),
        };
        let enroll = serde_json::to_string(&enroll).expect("it is JSON");
        let deadline = Instant::now() + ENROLL;
        loop {
            // The hub answers the same device again if its answer got lost.
            let asked = timeout_at(deadline, self.ask_in(invitation, &enroll)).await;
            match asked {
                Ok(Err(Error::Closed(_) | Error::Unreachable(_)))
                    if deadline > Instant::now() + ANSWER =>
                {
                    sleep(Duration::from_millis(500)).await;
                }
                Ok(asked) => {
                    if asked.is_ok() && from == LinkFrom::User {
                        self.shares.keep(invitation);
                    }
                    return asked;
                }
                Err(_) => return Err(Error::Unreachable("timed out".into())),
            }
        }
    }

    async fn ask_in(self: &Arc<Self>, invitation: &Invitation, enroll: &str) -> Result<Enrolled> {
        let Invitation {
            peer,
            fingerprint,
            relay,
            addrs,
            ..
        } = invitation;
        let (link, _) = self.link(*peer, relay.as_ref(), addrs).await?;
        let asked = async {
            let stream = Box::new(link.clone().open().await?) as Box<dyn Io>;
            let mut hub = session(
                stream,
                fingerprint,
                ENROLL_PATH,
                &invitation.authorization(),
            )
            .await?;
            let gone = |e: WsError| Error::Closed(e.to_string());
            hub.send(Message::text(enroll)).await.map_err(gone)?;
            loop {
                match hub.next().await {
                    Some(Ok(Message::Text(answer))) => return Ok(answer),
                    Some(Ok(Message::Close(_))) | None => {
                        return Err(Error::Closed("the hub did not answer".into()));
                    }
                    Some(Ok(_)) => {}
                    Some(Err(e)) => return Err(gone(e)),
                }
            }
        };
        let answer = match timeout(DIAL, asked).await {
            Ok(Ok(answer)) => answer,
            failed => {
                // The next attempt gets a connection of its own.
                link.give_up();
                let failed = match failed {
                    Ok(failed) => failed.map(drop).unwrap_err(),
                    Err(_) => Error::Unreachable("timed out".into()),
                };
                return Err(match link.verdict().unwrap_or(failed) {
                    // Nobody is let in who has no invitation that counts.
                    Error::Rejected => Error::Used,
                    e => e,
                });
            }
        };
        match serde_json::from_str(&answer).map_err(|e| Error::Protocol(e.to_string()))? {
            Enrolling::Enrolled { protocol, .. } if protocol < OLDEST_HUB => Err(Error::Outdated),
            Enrolling::Enrolled {
                secret,
                name,
                machine,
                control,
                ..
            } => {
                let secret = hex::decode(&secret)
                    .and_then(|secret| secret.try_into().ok())
                    .ok_or_else(|| Error::Protocol("the hub gave no secret".into()))?;
                Ok(Enrolled {
                    login: Login {
                        reach: Reach::Peer {
                            id: *peer,
                            relay: relay.clone(),
                            addrs: addrs.clone(),
                        },
                        fingerprint: *fingerprint,
                        secret,
                    },
                    machine,
                    name,
                    control,
                })
            }
            Enrolling::Refused { message } => Err(Error::Protocol(message)),
        }
    }
}

/// What a device gets when it is paired.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Enrolled {
    /// To be stored: it is not given again.
    pub login: Login,
    /// What the machine is called.
    pub machine: String,
    /// What the machine calls this device, with a number behind the name when
    /// that was taken.
    pub name: String,
    /// Whether this device may do more there than watch and read.
    pub control: bool,
}

fn machine(id: [u8; 32]) -> Result<EndpointId> {
    EndpointId::from_bytes(&id).map_err(|_| Error::Protocol("that is no machine's key".into()))
}

/// This system, for the list of devices at the hub.
fn platform() -> Option<String> {
    let name = match std::env::consts::OS {
        "macos" => "macOS",
        "ios" => "iOS",
        "android" => "Android",
        "linux" => "Linux",
        _ => return None,
    };
    Some(name.to_owned())
}

impl Up {
    /// Has the endpoint use `relays` and no other, and ask n0 for machines'
    /// relays when `lookup` says so.
    async fn follow(&mut self, (relays, lookup): (BTreeMap<RelayUrl, Arc<RelayConfig>>, bool)) {
        for (url, relay) in &relays {
            if self.relays.get(url) != Some(relay) {
                self.endpoint.insert_relay(url.clone(), relay.clone()).await;
            }
        }
        for url in self.relays.keys() {
            if !relays.contains_key(url) {
                self.endpoint.remove_relay(url).await;
            }
        }
        self.relays = relays;
        let Ok(lookups) = self.endpoint.address_lookup() else {
            return;
        };
        if lookup && !self.lookup {
            if let Ok(lookup) = PkarrResolver::n0_dns().into_address_lookup(&self.endpoint) {
                lookups.add(lookup);
            }
            if let Ok(lookup) = DnsAddressLookup::n0_dns().into_address_lookup(&self.endpoint) {
                lookups.add(lookup);
            }
        } else if !lookup && self.lookup {
            lookups.clear();
        }
        self.lookup = lookup;
    }
}

/// Looks after an endpoint: tells it when something happened to the network,
/// and closes it once it is not used any more or the device goes to sleep.
async fn keep(
    device: Weak<Device>,
    endpoint: Endpoint,
    mut pulse: watch::Receiver<Pulse>,
    mut uses: watch::Receiver<usize>,
) {
    let mut asleep = pin!(slept());
    loop {
        let idle = *uses.borrow_and_update() == 0;
        let over = tokio::select! {
            changed = pulse.changed() => {
                if changed.is_ok() && !pulse.borrow_and_update().asleep {
                    endpoint.network_change().await;
                    continue;
                }
                true
            }
            () = &mut asleep => {
                asleep.set(slept());
                if let Some(device) = device.upgrade() {
                    device.network_changed();
                }
                continue;
            }
            changed = uses.changed() => changed.is_err(),
            () = sleep(LINGER), if idle => true,
        };
        if !over {
            continue;
        }
        let Some(device) = device.upgrade() else {
            break;
        };
        let mut up = device.up.lock().await;
        // Unless somebody began to use it just now.
        if *uses.borrow() == 0 || pulse.borrow().asleep {
            if up
                .as_ref()
                .is_some_and(|up| up.endpoint.id() == endpoint.id())
            {
                *up = None;
            }
            break;
        }
    }
    let _ = timeout(GOODBYE, endpoint.close()).await;
}

/// Whether what is sent now goes through a relay.
fn relayed(connection: &Connection) -> bool {
    let paths = connection.paths();
    match paths.iter().find(|path| path.is_selected()) {
        Some(path) => path.is_relay(),
        None => !paths.iter().any(|path| path.is_ip()),
    }
}

/// An iroh connection to a machine, closed when nothing uses it any more.
pub(crate) struct Link {
    connection: Connection,
    /// Whether it goes through a relay, as that changes.
    pub relayed: watch::Receiver<bool>,
    /// It did not answer: the next one to ask gets another.
    given_up: AtomicBool,
    _hold: Hold,
}

impl Link {
    fn lives(&self) -> bool {
        !self.given_up.load(Ordering::Relaxed) && self.connection.close_reason().is_none()
    }

    pub fn give_up(&self) {
        self.given_up.store(true, Ordering::Relaxed);
    }

    pub async fn open(self: Arc<Self>) -> Result<Stream> {
        match self.connection.open_bi().await {
            Ok((send, receive)) => Ok(Stream {
                send,
                receive,
                _link: self,
            }),
            Err(e) => Err(self
                .verdict()
                .unwrap_or_else(|| Error::Unreachable(e.to_string()))),
        }
    }

    /// What the machine said as it closed the connection, if that was more
    /// than goodbye.
    pub fn verdict(&self) -> Option<Error> {
        let Some(ConnectionError::ApplicationClosed(said)) = self.connection.close_reason() else {
            return None;
        };
        match said.error_code.into_inner() {
            code if code == u64::from(close::UNKNOWN) => Some(Error::Rejected),
            code if code == u64::from(close::BUSY) => {
                Some(Error::Unreachable("the machine is busy; try again".into()))
            }
            _ => None,
        }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.connection.close(VarInt::from_u32(close::DONE), b"");
    }
}

/// A stream of bytes to another machine, which keeps the connection to it.
pub struct Stream {
    send: SendStream,
    receive: RecvStream,
    _link: Arc<Link>,
}

impl AsyncRead for Stream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        AsyncRead::poll_read(Pin::new(&mut self.receive), cx, buf)
    }
}

impl AsyncWrite for Stream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        AsyncWrite::poll_write(Pin::new(&mut self.send), cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        AsyncWrite::poll_flush(Pin::new(&mut self.send), cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        AsyncWrite::poll_shutdown(Pin::new(&mut self.send), cx)
    }
}

/// The class `dev.miniphant.app.Native` declares
/// `external fun attach(context: Context)` and calls it once with the
/// application's context, before anything else of this library. Android tells
/// which name servers to ask only through Java; without this, public ones are
/// asked instead of the network's own.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_miniphant_app_Native_attach(
    env: *mut jni_sys::JNIEnv,
    _class: jni_sys::jclass,
    context: jni_sys::jobject,
) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let mut vm = std::ptr::null_mut();
        // SAFETY: the JVM calls this with its own environment and a live
        // reference; the global one made of it is never given back, so both
        // stay valid until the process ends.
        unsafe {
            let jni = &(**env).v1_2;
            if (jni.GetJavaVM)(env, &mut vm) != jni_sys::JNI_OK {
                return;
            }
            let context = (jni.NewGlobalRef)(env, context);
            iroh::dns::install_android_jni_context(vm.cast(), context.cast());
        }
    });
}
