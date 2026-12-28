//! The way to other machines: TCP, on a network both are on. That is the one
//! at home, or one that Tailscale or another VPN makes between them. What
//! runs inside is the session every way has (see [`crate::Connection`]), and
//! in its TLS the device proves its own key.
//!
//! A process has one [`Device`]. It opens nothing before there is something
//! to reach.

use std::collections::HashMap;
use std::io;
use std::net::SocketAddr;
use std::pin::pin;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::time::{Duration, SystemTime};

use aws_lc_rs::rand;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use futures_util::stream::FuturesUnordered;
use futures_util::{SinkExt, StreamExt};
use mphant_protocol::circle::{Entry, Fingerprint, Id, Joiner, Letter, LoginKey, MEMBER_PATH};
use mphant_protocol::login::{
    ALPN, Address, ENROLL_PATH, Enroll, Enrolling, Invitation, Login, Reach, is_tailscales, key_in,
};
use mphant_protocol::{DeviceKind, OLDEST_HUB, hex};
use rustls::client::AlwaysResolvesClientRawPublicKeys;
use rustls::crypto::aws_lc_rs::sign::any_eddsa_type;
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use rustls::sign::CertifiedKey;
use rustls::{ClientConfig, SignatureScheme};
use serde::Serialize;
use tokio::net::TcpStream;
use tokio::sync::watch;
use tokio::task::AbortHandle;
use tokio::time::{Instant, sleep, timeout, timeout_at};
use tokio_tungstenite::tungstenite::{Error as WsError, Message};
use zeroize::Zeroizing;

use crate::circle::of_login;
use crate::{Error, Result, Secured, introduce, pinned, secured, upgraded};

/// The time a machine has to answer, at whichever of its addresses, up to the
/// hub's first words.
pub(crate) const DIAL: Duration = Duration::from_secs(10);
/// How long an address is tried alone before the next is tried beside it: on
/// another network nothing ever answers at some of them.
const HEAD_START: Duration = Duration::from_millis(250);
/// How often to look whether the machine slept.
const LOOK: Duration = Duration::from_secs(5);
/// The time enrolling has, with every attempt.
const ENROLL: Duration = Duration::from_secs(45);
/// The least time that is left for another attempt at it.
const ANOTHER: Duration = Duration::from_secs(5);

/// What stands before the secret of an Ed25519 key in PKCS #8 (RFC 8410).
const PKCS8: [u8; 16] = [
    0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20,
];

/// What this device is known by to the hubs of other machines: an Ed25519 key.
/// The app keeps it where it keeps its logins, which are worth nothing without
/// it. Wiped from memory when dropped.
#[derive(Clone)]
pub struct DeviceKey(Zeroizing<[u8; 32]>);

impl DeviceKey {
    pub fn generate() -> Self {
        let mut key = Zeroizing::new([0; 32]);
        rand::fill(&mut key[..]).expect("the system has random numbers");
        Self(key)
    }

    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(Zeroizing::new(bytes))
    }

    pub fn to_bytes(&self) -> [u8; 32] {
        *self.0
    }

    /// What proves it in TLS, where the key itself stands in place of a
    /// certificate.
    fn credential(&self) -> CertifiedKey {
        let key = PrivatePkcs8KeyDer::from([&PKCS8[..], &self.0[..]].concat());
        let key = any_eddsa_type(&key).expect("any 32 bytes are such a key");
        let public = key.public_key().expect("such a key has one");
        CertifiedKey::new(vec![CertificateDer::from(public.to_vec())], key)
    }
}

/// Whether the device may use its connections, and how often something
/// happened to its network.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Pulse {
    pub asleep: bool,
    beat: u64,
}

/// This process as a device of other machines.
pub struct Device {
    credential: Arc<CertifiedKey>,
    pulse: watch::Sender<Pulse>,
    /// Where each hub answered last, by its certificate.
    answered: Mutex<HashMap<[u8; 32], SocketAddr>>,
    /// Looks whether this machine slept, from the first client on that is to
    /// hear of it.
    looking: OnceLock<AbortHandle>,
    /// What the codes it was paired with seal other machines with.
    pub(crate) shares: introduce::Shares,
    /// What it is among the user's devices, once its app keeps that.
    member: OnceLock<Weak<dyn Membership>>,
    /// The hub on this computer, or that there is none, once the app said it.
    pub(crate) own_hub: watch::Sender<Option<Option<String>>>,
}

/// What a device says of itself to be one of the user's.
pub(crate) trait Membership: Send + Sync {
    /// Its card, for the app whose code it came with.
    fn card(&self) -> Entry;
    /// A hub says that the id on it is out for good. That is only its word, but
    /// another id does no harm.
    fn renew(&self);
}

/// Comes back once this machine slept: time went on while processes did not.
/// Their connections may be long gone then, and nobody says so.
async fn slept() {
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
    /// A machine nearby wrote it, whose digits the user compared, and they say
    /// that it is their own. It gave a code of its app; before this device
    /// joins the user's others, they are asked.
    Nearby,
    /// Another machine wrote it. A key in it is that machine's own, and would
    /// let its hub add machines nobody asked for: it is left alone.
    Machine,
}

/// Where to look for a hub.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Place {
    At(SocketAddr),
    /// By what its machine is called on this network.
    Named(String, u16),
}

impl Place {
    fn on_tailscale(address: &Address) -> Vec<Self> {
        let ips = address.ips.iter().filter(|ip| is_tailscales(**ip));
        ips.map(|ip| Self::At(SocketAddr::new(*ip, address.port)))
            .collect()
    }

    /// All that `address` names, the name last: asking for it takes longer
    /// than any address does.
    fn all(address: &Address) -> Vec<Self> {
        let ips = address.ips.iter();
        let ips = ips.map(|ip| Self::At(SocketAddr::new(*ip, address.port)));
        let name = address.name.clone();
        let name = name.map(|name| Self::Named(name, address.port));
        ips.chain(name).collect()
    }

    async fn connect(&self) -> io::Result<TcpStream> {
        match self {
            Self::At(addr) => TcpStream::connect(addr).await,
            Self::Named(name, port) => TcpStream::connect((&**name, *port)).await,
        }
    }
}

/// A session with a hub on another machine, and where it answered.
pub(crate) struct Reached {
    pub session: Secured,
    pub at: SocketAddr,
}

impl Device {
    pub fn new(key: DeviceKey) -> Arc<Self> {
        Arc::new(Self {
            credential: Arc::new(key.credential()),
            pulse: watch::Sender::new(Pulse {
                asleep: false,
                beat: 0,
            }),
            answered: Mutex::default(),
            looking: OnceLock::new(),
            shares: Default::default(),
            member: OnceLock::new(),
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

    /// Has this device say who it is to the app of a code it comes with.
    pub(crate) fn be_member(&self, member: Weak<dyn Membership>) {
        let _ = self.member.set(member);
    }

    fn membership(&self) -> Option<Arc<dyn Membership>> {
        self.member.get()?.upgrade()
    }

    /// Whether its app keeps the user's devices.
    #[cfg(feature = "nearby")]
    pub(crate) fn joins(&self) -> bool {
        self.membership().is_some()
    }

    /// That `id` logs in with this device's key, for its card. Public for tests,
    /// which play devices of their own.
    #[doc(hidden)]
    pub fn sign_for(&self, id: &Id) -> String {
        let key = &self.credential.key;
        let signer = key.choose_scheme(&[SignatureScheme::ED25519]);
        let signer = signer.expect("it is such a key");
        STANDARD.encode(signer.sign(&of_login(id)).expect("it signs any text"))
    }

    /// What a hub knows this device by.
    pub fn id(&self) -> [u8; 32] {
        let shown = &self.credential.cert[0];
        key_in(shown).expect("it is what a device shows")
    }

    /// Closes every connection, e.g. as a phone puts the app to sleep. Clients
    /// wait, without trying, until [`wake`](Self::wake).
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

    /// Something happened to the device's network, or may have: checks every
    /// connection, and has clients that wait for their next attempt make it
    /// now.
    pub fn network_changed(&self) {
        self.pulse.send_modify(|pulse| pulse.beat += 1);
    }

    /// For a client to hear what happens to this device's network and sleep.
    pub(crate) fn pulse(self: &Arc<Self>) -> watch::Receiver<Pulse> {
        // A phone's app hears of both from the system, and each look at the
        // clock there costs battery.
        if !cfg!(any(target_os = "ios", target_os = "android")) {
            self.look_after();
        }
        self.pulse.subscribe()
    }

    /// Has [`network_changed`](Self::network_changed) called when this machine
    /// slept.
    fn look_after(self: &Arc<Self>) {
        self.looking.get_or_init(|| {
            let device = Arc::downgrade(self);
            let looking = tokio::spawn(async move {
                loop {
                    slept().await;
                    let Some(device) = device.upgrade() else {
                        return;
                    };
                    device.network_changed();
                }
            });
            looking.abort_handle()
        });
    }

    /// A TLS session for `alpn` with the hub that has the certificate `hub`,
    /// at whichever of `places` it answers first. The one where it answered
    /// last is tried before the others.
    pub(crate) async fn reach(
        self: &Arc<Self>,
        hub: [u8; 32],
        mut places: Vec<Place>,
        alpn: &[u8],
    ) -> Result<Reached> {
        if self.pulse.borrow().asleep {
            return Err(Error::Closed("this device sleeps".into()));
        }
        let answered = || self.answered.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(last) = answered().get(&hub).copied().map(Place::At)
            && let Some(at) = places.iter().position(|place| *place == last)
        {
            places[..=at].rotate_right(1);
        }
        let tls = Arc::new(self.tls(&hub, alpn));
        let mut places = places.into_iter();
        let mut trying = FuturesUnordered::new();
        let mut why = "it has no address".to_owned();
        let mut next = pin!(sleep(Duration::ZERO));
        loop {
            tokio::select! {
                () = &mut next, if places.len() > 0 => {
                    let place = places.next().expect("there is one");
                    let tls = tls.clone();
                    trying.push(async move {
                        let tcp = place.connect().await.map_err(|e| e.to_string())?;
                        let at = tcp.peer_addr().map_err(|e| e.to_string())?;
                        // Keys and what they bring to the screen are small
                        // and many.
                        let _ = tcp.set_nodelay(true);
                        match secured(Box::new(tcp), tls).await {
                            Ok(session) => Ok(Reached { session, at }),
                            // After a network gave that address away again.
                            Err(Error::Untrusted(_)) => Err(format!("another machine is at {}", at.ip())),
                            Err(Error::Unreachable(e)) => Err(e),
                            Err(e) => Err(e.to_string()),
                        }
                    });
                    next.as_mut().reset(Instant::now() + HEAD_START);
                }
                Some(tried) = trying.next() => match tried {
                    Ok(reached) => {
                        answered().insert(hub, reached.at);
                        return Ok(reached);
                    }
                    Err(e) => {
                        why = e;
                        next.as_mut().reset(Instant::now());
                    }
                },
                else => return Err(Error::Unreachable(why)),
            }
        }
    }

    fn tls(&self, hub: &[u8; 32], alpn: &[u8]) -> ClientConfig {
        let key = AlwaysResolvesClientRawPublicKeys::new(self.credential.clone());
        let mut tls = pinned(hub).with_client_cert_resolver(Arc::new(key));
        tls.alpn_protocols = vec![alpn.to_vec()];
        tls
    }

    /// The hub with the certificate `hub`, found at `address`.
    pub(crate) async fn reach_hub(
        self: &Arc<Self>,
        hub: [u8; 32],
        address: &Address,
    ) -> Result<Reached> {
        self.reach(hub, Place::all(address), ALPN).await
    }

    /// The same at its addresses on Tailscale alone. Where it answered last stays
    /// what it was: on its own network that way is the shorter one.
    pub(crate) async fn reach_on_tailscale(
        self: &Arc<Self>,
        hub: [u8; 32],
        address: &Address,
    ) -> Result<Reached> {
        let answered = || self.answered.lock().unwrap_or_else(PoisonError::into_inner);
        let before = answered().get(&hub).copied();
        let reached = self.reach(hub, Place::on_tailscale(address), ALPN).await;
        match before {
            Some(before) => answered().insert(hub, before),
            None => answered().remove(&hub),
        };
        reached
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
        let member = self.membership().filter(|_| from != LinkFrom::Machine);
        let (hub, address) = (invitation.fingerprint, &invitation.address);
        let mut renewed = false;
        let deadline = Instant::now() + ENROLL;
        loop {
            let joining = invitation
                .share
                .zip(member.as_ref())
                .map(|(share, member)| {
                    let joiner = Joiner {
                        name: name.to_owned(),
                        kind,
                        card: member.card(),
                    };
                    introduce::joining(&share, &hub, &LoginKey(self.id()), &joiner)
                });
            let enroll = Enroll {
                joining,
                ..Enroll::of(name, kind)
            };
            // The hub answers the same device again if its answer got lost.
            let authorization = invitation.authorization();
            let asked = self.ask_in(hub, address, ENROLL_PATH, &authorization, &enroll);
            match timeout_at(deadline, asked).await {
                Ok(Err(Error::Closed(_) | Error::Unreachable(_)))
                    if deadline > Instant::now() + ANOTHER =>
                {
                    sleep(Duration::from_millis(500)).await;
                }
                Ok(Ok(Enrolling::Refused { out: true, .. })) if !renewed => {
                    let Some(member) = &member else {
                        return Err(Error::Protocol("the hub refused what was not said".into()));
                    };
                    member.renew();
                    renewed = true;
                }
                Ok(answer) => {
                    let enrolled = Enrolled::read(answer?, hub, address)?;
                    if from != LinkFrom::Machine {
                        self.shares.keep(invitation, from == LinkFrom::Nearby);
                    }
                    return Ok(enrolled);
                }
                Err(_) => return Err(Error::Unreachable("timed out".into())),
            }
        }
    }

    /// Asks a hub that trusts the user's devices to let this one in. Public for
    /// tests, whose devices say what they like.
    #[doc(hidden)]
    pub async fn enter(
        self: &Arc<Self>,
        hub: Fingerprint,
        address: &Address,
        letter: &Letter,
    ) -> Result<Enrolling> {
        self.ask_in(hub.0, address, MEMBER_PATH, "Member", letter)
            .await
    }

    async fn ask_in(
        self: &Arc<Self>,
        hub: [u8; 32],
        address: &Address,
        path: &str,
        authorization: &str,
        what: &impl Serialize,
    ) -> Result<Enrolling> {
        let what = serde_json::to_string(what).expect("it is JSON");
        let asked = async {
            let reached = self.reach_hub(hub, address).await?;
            let stream = reached.session.stream;
            let mut hub = upgraded(stream, path, authorization, false).await?;
            let gone = |e: WsError| Error::Closed(e.to_string());
            hub.send(Message::text(what)).await.map_err(gone)?;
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
        let answer = timeout(DIAL, asked)
            .await
            .map_err(|_| Error::Unreachable("timed out".into()))??;
        serde_json::from_str(&answer).map_err(|e| Error::Protocol(e.to_string()))
    }
}

impl Enrolled {
    /// What the hub found at `address` answered.
    pub(crate) fn read(answer: Enrolling, hub: [u8; 32], address: &Address) -> Result<Self> {
        match answer {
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
                        reach: Reach::Peer(address.clone()),
                        fingerprint: hub,
                        secret,
                    },
                    machine,
                    name,
                    control,
                })
            }
            Enrolling::Refused { message, .. } => Err(Error::Protocol(message)),
        }
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        if let Some(looking) = self.looking.get() {
            looking.abort();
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The public half of iroh's keys is the same: a device that was paired
    /// over it is known by its key still (RFC 8032, 7.1, test 1).
    #[test]
    fn a_device_is_known_by_the_ed25519_key_of_its_secret() {
        let secret = "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60";
        let public = "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";
        let secret = hex::decode(secret).unwrap().try_into().unwrap();
        let device = Device::new(DeviceKey::from_bytes(secret));
        assert_eq!(hex::encode(&device.id()), public);
    }

    /// Each look at the clock wakes the processor.
    #[tokio::test]
    async fn the_clock_is_looked_at_only_once_a_client_is_to_hear_of_it() {
        let device = Device::new(DeviceKey::generate());
        let runtime = tokio::runtime::Handle::current().metrics();
        let running = || runtime.num_alive_tasks();
        assert!(device.reach([7; 32], Vec::new(), ALPN).await.is_err());
        assert_eq!(running(), 0);
        let _pulse = device.pulse();
        assert_eq!(running(), 1);
    }

    #[tokio::test]
    async fn why_a_hub_is_not_reached_is_said_once() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        tokio::spawn(async move { while listener.accept().await.is_ok() {} });
        let device = Device::new(DeviceKey::generate());
        let reached = device.reach([7; 32], vec![Place::At(at)], ALPN).await;
        let said = reached.err().unwrap().to_string();
        assert_eq!(said.matches("cannot reach the hub").count(), 1, "{said}");
    }

    #[test]
    fn a_hub_is_looked_for_at_its_addresses_before_its_name() {
        let address = Address {
            port: 4748,
            name: Some("studio.local".into()),
            ips: ["192.168.1.20", "fd7a:115c:a1e0::7"]
                .map(|ip| ip.parse().unwrap())
                .to_vec(),
        };
        let at = |text: &str| Place::At(text.parse().unwrap());
        assert_eq!(
            Place::all(&address),
            [
                at("192.168.1.20:4748"),
                at("[fd7a:115c:a1e0::7]:4748"),
                Place::Named("studio.local".into(), 4748)
            ]
        );
    }
}
