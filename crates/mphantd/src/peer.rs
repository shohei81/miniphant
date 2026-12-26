//! The hub's end of [iroh](https://iroh.computer), over which devices on
//! other machines reach it, wherever they are. iroh finds the way and proves
//! the keys at both ends; each stream a device opens then runs the session a
//! device on this machine has, TLS and secret included
//! ([`Hub::serve`](crate::serve)).
//!
//! The hub talks to nobody without a reason. It has an endpoint only while a
//! device of another machine is paired, an invitation is open, or an app
//! wants this machine seen by those nearby.
//!
//! Only a paired device's key is let in. Others are while an invitation is
//! open, a few at a time and not for long.

use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use iroh::address_lookup::PkarrPublisher;
use iroh::endpoint::{BindOpts, Builder, Connection, IncomingAddr, VarInt, presets};
use iroh::{Endpoint, RelayMap, RelayMode, SecretKey, Watcher};
use mphant_client::nearby;
use mphant_client::peer::{RelayTrouble, own_relay, slept, transport};
use mphant_protocol::login::{
    ALPN, Enroll, Invitation, Login, MAX_ADDRS, Reach, RelayAt, close, relay_url, valid_token,
};
use mphant_protocol::{ask, hex};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::{Semaphore, watch};
use tokio::task::JoinSet;
use tokio::time::{sleep, timeout};

use crate::serve::Origin;
use crate::{HANDSHAKE_TIMEOUT, Hub, MAX_PER_DEVICE, devices, store};

/// How long an invitation counts.
const INVITED_FOR: Duration = Duration::from_secs(10 * 60);
/// Invitations open at once; one more closes the oldest.
const MAX_INVITATIONS: usize = 16;
/// Handshakes under way at once, of whoever knows where the hub is.
const MAX_HANDSHAKES: usize = 32;
/// Of them, those from one place.
const MAX_FROM_ONE: usize = 8;
/// Of them, those kept for the keys of paired devices, which relays name:
/// other keys cost nothing, and could fill the rest.
const FOR_PAIRED: usize = 8;
/// Streams of one device at once, whether or not it said who it is on them:
/// some more than the connections it may have, to tell it so.
const MAX_STREAMS: usize = MAX_PER_DEVICE + 4;
/// Connections at once of devices that are not paired, with a code; and as
/// many of machines nearby that ask.
const MAX_STRANGERS: usize = 8;
/// How long a new invitation waits for a relay, so that its code says where
/// to find the hub at once.
const ONLINE: Duration = Duration::from_secs(5);
/// How long devices have to hear that the relay changed, before the old way
/// goes.
const MOVE_GRACE: Duration = Duration::from_secs(2);
/// How long an endpoint that was just opened may look for its relay before
/// that is a problem to speak of.
const LOOKING: Duration = Duration::from_secs(10);
/// How long saying goodbye to every device may take.
const GOODBYE: Duration = Duration::from_secs(2);
/// How often `relay.toml` is looked at for a change, and an endpoint tried
/// again that could not be opened.
const WATCH: Duration = Duration::from_secs(1);
/// The longest text that is handed on sealed: some hundred machines.
const MAX_SEALED: usize = 64 * 1024;
/// Introductions kept at once; one more drops the oldest.
const MAX_INTRODUCTIONS: usize = 16;

/// `relay.toml`.
#[derive(Default, Serialize, Deserialize)]
struct Settings {
    /// `public`, `off`, or the URL of a relay. What an older hub wrote, for
    /// another kind of relay, has no such key and counts as `public`.
    #[serde(default, rename = "use", skip_serializing_if = "Option::is_none")]
    relay: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    token: Option<String>,
}

const PUBLIC: &str = "public";
const OFF: &str = "off";

fn settings_path(home: &Path) -> PathBuf {
    home.join("relay.toml")
}

/// The relay this hub is to use; none when it uses none.
pub fn relay(home: &Path) -> Result<Option<RelayAt>> {
    let path = settings_path(home);
    let settings: Settings = match fs::read_to_string(&path) {
        Ok(text) => {
            toml::from_str(&text).with_context(|| format!("{} is not valid", path.display()))?
        }
        Err(e) if e.kind() == ErrorKind::NotFound => Settings::default(),
        Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
    };
    match settings.relay.as_deref() {
        None | Some(PUBLIC) => Ok(Some(RelayAt::Public { near: None })),
        Some(OFF) => Ok(None),
        Some(url) => own(url, settings.token)
            .with_context(|| format!("{} is not valid", path.display()))
            .map(Some),
    }
}

/// A relay of the user's as they typed it.
pub fn own(url: &str, token: Option<String>) -> Result<RelayAt> {
    let relay = relay_url(url).with_context(|| {
        format!("`{url}` is no relay; give its address, such as https://relay.example.org")
    })?;
    if token.as_deref().is_some_and(|token| !valid_token(token)) {
        bail!("a relay's token has letters, digits and signs only, and no more than 255");
    }
    Ok(RelayAt::Own { url: relay, token })
}

/// Has the hub use another relay, or none. A running one follows within a
/// second.
pub fn set_relay(home: &Path, relay: Option<&RelayAt>) -> Result<()> {
    let (relay, token) = match relay {
        None => (OFF, None),
        Some(RelayAt::Public { .. }) => (PUBLIC, None),
        Some(RelayAt::Own { url, token }) => (url.as_str(), token.clone()),
    };
    let text = toml::to_string(&Settings {
        relay: Some(relay.to_owned()),
        token,
    })?;
    store::write_private(&settings_path(home), text.as_bytes())
}

/// What the running hub last said of its relay.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RelayState {
    /// Where the relay is it is connected to, or tries to be.
    #[serde(default)]
    pub url: Option<String>,
    pub connected: bool,
    /// Why not, in a sentence. None while it only just looks for one.
    #[serde(default)]
    pub problem: Option<String>,
    /// Since when, in seconds since the Unix epoch.
    pub since: u64,
}

fn state_path(home: &Path) -> PathBuf {
    home.join("relay-state")
}

/// None while the hub needs no relay, or does not run.
pub fn relay_state(home: &Path) -> Option<RelayState> {
    serde_json::from_slice(&fs::read(state_path(home)).ok()?).ok()
}

/// The hub's key, made on first use. Devices know the hub by it, so it stays.
fn key(home: &Path) -> Result<SecretKey> {
    let path = home.join("peer-key");
    if !path.exists() {
        let key = SecretKey::generate();
        store::create_private(&path, hex::encode(&key.to_bytes()).as_bytes())?;
    }
    let text =
        fs::read_to_string(&path).with_context(|| format!("cannot read {}", path.display()))?;
    hex::decode(text.trim())
        .and_then(|bytes| <[u8; 32]>::try_from(bytes).ok())
        .map(|bytes| SecretKey::from_bytes(&bytes))
        .with_context(|| format!("{} is not valid", path.display()))
}

/// How the hub is reached from other machines now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Reached {
    pub relay: Option<RelayAt>,
    pub addrs: Vec<SocketAddr>,
}

/// What the hub is announced as to machines nearby.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Announced {
    pub id: [u8; 32],
    /// The UDP ports of its endpoint.
    pub v4: Option<u16>,
    pub v6: Option<u16>,
}

/// A code that pairs one device.
pub(crate) struct Invited {
    pub ticket: u64,
    pub link: String,
    /// In seconds since the Unix epoch.
    pub until: u64,
}

/// An invitation that counts still.
struct Open {
    number: u64,
    ticket: [u8; 16],
    control: bool,
    /// The device whose user made it, by the digest of its secret; none for
    /// the hub's own login.
    by: Option<String>,
    until: SystemTime,
    /// The key of the one device it lets in, once it came. That one may come
    /// again until it has its login: the hub's answer may have got lost.
    taken: Option<[u8; 32]>,
    /// That device as it is stored, once it is.
    stored: Option<Stored>,
}

/// A device that an invitation let in.
#[derive(Clone)]
struct Stored {
    /// The digest of its secret.
    device: String,
    keys: Vec<[u8; 32]>,
}

/// An invitation that was used, by which its device is introduced to others.
struct Used {
    number: u64,
    device: String,
    until: SystemTime,
}

/// What a ticket opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Admitted {
    pub number: u64,
    pub control: bool,
}

#[derive(Default)]
struct Invitations {
    last: u64,
    open: Vec<Open>,
    used: Vec<Used>,
}

impl Invitations {
    fn sweep(&mut self, now: SystemTime) {
        // Also when the clock was set back past the beginning of one.
        self.open.retain(|open| {
            let left = open.until.duration_since(now).unwrap_or_default();
            !left.is_zero() && left <= INVITED_FOR
        });
        self.used.retain(|used| used.until > now);
    }

    fn add(
        &mut self,
        ticket: [u8; 16],
        control: bool,
        by: Option<String>,
        now: SystemTime,
    ) -> (u64, SystemTime) {
        self.sweep(now);
        if self.open.len() >= MAX_INVITATIONS {
            self.open.remove(0);
        }
        self.last += 1;
        let until = now + INVITED_FOR;
        self.open.push(Open {
            number: self.last,
            ticket,
            control,
            by,
            until,
            taken: None,
            stored: None,
        });
        (self.last, until)
    }

    /// Lets `peer` in for a ticket, and from then on nobody else.
    fn take(&mut self, ticket: &[u8; 16], peer: [u8; 32], now: SystemTime) -> Option<Admitted> {
        self.sweep(now);
        let digest = |ticket: &[u8; 16]| Sha256::digest(ticket);
        let open = self
            .open
            .iter_mut()
            .find(|open| digest(&open.ticket) == digest(ticket))?;
        if *open.taken.get_or_insert(peer) != peer {
            return None;
        }
        Some(Admitted {
            number: open.number,
            control: open.control,
        })
    }

    /// Whether the invitation `admitted` still lets `peer` in, now that it is
    /// to be stored: it may have been closed since, or its device removed,
    /// which `there` tells of a secret's digest.
    fn holds(
        &mut self,
        admitted: Admitted,
        peer: [u8; 32],
        now: SystemTime,
        there: impl Fn(&str) -> bool,
    ) -> bool {
        self.sweep(now);
        self.forget(there);
        self.open
            .iter()
            .any(|open| open.number == admitted.number && open.taken == Some(peer))
    }

    /// The device that took the invitation is stored.
    fn stored(&mut self, number: u64, stored: Stored, now: SystemTime) {
        self.used.retain(|used| used.number != number);
        self.used.push(Used {
            number,
            device: stored.device.clone(),
            until: now + INVITED_FOR,
        });
        if let Some(open) = self.open.iter_mut().find(|open| open.number == number) {
            open.stored = Some(stored);
        }
    }

    /// Ends the invitations of devices that are gone: those that let them in,
    /// and those they made. True when there were
    /// any.
    fn forget(&mut self, there: impl Fn(&str) -> bool) -> bool {
        self.used.retain(|used| there(&used.device));
        let before = self.open.len();
        self.open.retain(|open| {
            let stored = open.stored.as_ref().map(|stored| &stored.device);
            [stored, open.by.as_ref()]
                .into_iter()
                .flatten()
                .all(|device| there(device))
        });
        self.open.len() != before
    }

    /// Ends the invitation of the device that comes with `peer`, any of its
    /// keys, as it has its login. True when there was one.
    fn arrived(&mut self, peer: &[u8; 32]) -> bool {
        let before = self.open.len();
        self.open.retain(|open| {
            let stored = open.stored.as_ref();
            open.taken != Some(*peer) && !stored.is_some_and(|stored| stored.keys.contains(peer))
        });
        self.open.len() != before
    }

    /// Whether `peer` could be let in for some ticket.
    fn expects(&mut self, peer: &[u8; 32], now: SystemTime) -> bool {
        self.sweep(now);
        self.open
            .iter()
            .any(|open| open.taken.is_none_or(|taken| taken == *peer))
    }
}

/// Machines a device is introduced to, sealed for it, until it surely heard.
struct Introduction {
    number: u64,
    /// The invitation it used.
    ticket: u64,
    until: SystemTime,
    sealed: String,
}

pub(crate) struct Peer {
    key: SecretKey,
    visible: watch::Sender<usize>,
    invitations: Mutex<Invitations>,
    /// Counts up when an invitation is opened or closed.
    invited: watch::Sender<u64>,
    introductions: Mutex<Vec<Introduction>>,
    /// The number of the last introduction.
    introduced: watch::Sender<u64>,
    /// Connections and streams of each device on other machines.
    links: Sources,
    streams: Sources,
    endpoint: watch::Sender<Option<Endpoint>>,
    reached: watch::Sender<Option<Reached>>,
    announced: watch::Sender<Option<Announced>>,
}

/// While one lives, machines nearby may reach the hub to ask to be let in.
pub(crate) struct Visible(watch::Sender<usize>);

impl Drop for Visible {
    fn drop(&mut self) {
        self.0.send_modify(|visible| *visible -= 1);
    }
}

fn now() -> SystemTime {
    SystemTime::now()
}

fn unix(at: SystemTime) -> u64 {
    at.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

impl Peer {
    pub(crate) fn new(home: &Path) -> Result<Self> {
        // Said by the hub before this one.
        let _ = fs::remove_file(state_path(home));
        Ok(Self {
            key: key(home)?,
            visible: watch::Sender::new(0),
            invitations: Mutex::default(),
            invited: watch::Sender::new(0),
            introductions: Mutex::default(),
            introduced: watch::Sender::new(0),
            links: Sources::of(MAX_PER_DEVICE),
            streams: Sources::of(MAX_STREAMS),
            endpoint: watch::Sender::new(None),
            reached: watch::Sender::new(None),
            announced: watch::Sender::new(None),
        })
    }

    /// What other machines know this hub by.
    pub(crate) fn id(&self) -> [u8; 32] {
        *self.key.public().as_bytes()
    }

    pub(crate) fn visible(&self) -> Visible {
        self.visible.send_modify(|visible| *visible += 1);
        Visible(self.visible.clone())
    }

    /// What to announce, while the hub is up and visible.
    pub(crate) fn announced(&self) -> watch::Receiver<Option<Announced>> {
        self.announced.subscribe()
    }

    /// How the hub is reached, for devices on other machines to keep up with.
    pub(crate) fn reached(&self) -> watch::Receiver<Option<Reached>> {
        self.reached.subscribe()
    }

    fn invitations(&self) -> MutexGuard<'_, Invitations> {
        self.invitations
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn introductions(&self) -> MutexGuard<'_, Vec<Introduction>> {
        self.introductions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Lets the device with the key `peer` enroll for a ticket, which nobody
    /// else can use from then on.
    pub(crate) fn take(&self, ticket: &[u8; 16], peer: [u8; 32]) -> Option<Admitted> {
        self.invitations().take(ticket, peer, now())
    }

    /// Stores the device that was `admitted` with `peer`, if its invitation
    /// still counts. None when it does not.
    fn redeem(
        &self,
        home: &Path,
        admitted: Admitted,
        peer: [u8; 32],
        asks: &Enroll,
    ) -> Result<Option<(devices::Device, String)>> {
        // Held until the device is stored: nobody closes it in between.
        let mut invitations = self.invitations();
        let paired = devices::paired(home)?;
        if !invitations.holds(admitted, peer, now(), |device| {
            paired.digests.contains(device)
        }) {
            return Ok(None);
        }
        let (device, secret) = devices::enroll(home, peer, asks, admitted.control)?;
        let stored = Stored {
            device: device.token_sha256.clone(),
            keys: device
                .keys
                .iter()
                .filter_map(|key| devices::key_of(key))
                .collect(),
        };
        invitations.stored(admitted.number, stored, now());
        Ok(Some((device, secret)))
    }

    /// Reads who is paired, and ends the invitations of those who are not any
    /// more.
    pub(crate) fn paired(&self, home: &Path) -> Result<devices::Paired> {
        let mut invitations = self.invitations();
        let paired = devices::paired(home)?;
        if invitations.forget(|device| paired.digests.contains(device)) {
            self.invited.send_modify(|changes| *changes += 1);
        }
        Ok(paired)
    }

    /// The device with this key has its login and used it: what let it in is
    /// of no more use to anybody.
    pub(crate) fn arrived(&self, peer: &[u8; 32]) {
        if self.invitations().arrived(peer) {
            self.invited.send_modify(|changes| *changes += 1);
        }
    }

    pub(crate) fn close_invitation(&self, number: u64) {
        self.invitations().open.retain(|open| open.number != number);
        self.invited.send_modify(|changes| *changes += 1);
    }

    /// Hears of every introduction.
    pub(crate) fn introduced(&self) -> watch::Receiver<u64> {
        self.introduced.subscribe()
    }

    /// What was sealed for the device with this digest since the introduction
    /// `heard`.
    pub(crate) fn sealed_for(&self, device: &str, heard: u64) -> Vec<String> {
        let now = now();
        let tickets: Vec<u64> = {
            let mut invitations = self.invitations();
            invitations.sweep(now);
            let its = invitations.used.iter().filter(|used| used.device == device);
            its.map(|used| used.number).collect()
        };
        let mut introductions = self.introductions();
        introductions.retain(|one| one.until > now);
        introductions
            .iter()
            .filter(|one| tickets.contains(&one.ticket) && one.number > heard)
            .map(|one| one.sealed.clone())
            .collect()
    }
}

impl Hub {
    /// Opens an invitation. Comes back once the hub is on its relay, or that
    /// takes too long, so that the code leads to it. It ends with the device
    /// `by`, whose user makes it.
    pub(crate) async fn invite(&self, control: bool, by: &str) -> Result<Invited> {
        let mut ticket = [0; 16];
        getrandom::fill(&mut ticket).context("no system randomness")?;
        let peer = &self.peer;
        let by = (by != self.own.token_sha256).then(|| by.to_owned());
        let (number, until) = peer.invitations().add(ticket, control, by, now());
        peer.invited.send_modify(|changes| *changes += 1);

        let mut endpoint = peer.endpoint.subscribe();
        let ready = async {
            let endpoint = endpoint.wait_for(Option::is_some).await?.clone();
            if let Some(endpoint) = endpoint
                && relay(&self.config.home).is_ok_and(|relay| relay.is_some())
            {
                endpoint.online().await;
            }
            Ok::<_, watch::error::RecvError>(())
        };
        let _ = timeout(ONLINE, ready).await;
        let mut reached = peer.reached();
        let there = timeout(ONLINE, reached.wait_for(Option::is_some)).await;
        let Some(Reached { relay, addrs }) = there.ok().and_then(|now| now.ok()?.clone()) else {
            peer.close_invitation(number);
            bail!("this machine cannot be reached from others now; `mphd doctor` may say why");
        };
        let invitation = Invitation {
            peer: peer.id(),
            fingerprint: self.fingerprint,
            ticket,
            relay,
            addrs,
            // Not the hub's to know.
            share: None,
        };
        Ok(Invited {
            ticket: number,
            link: invitation.to_string(),
            until: unix(until),
        })
    }

    /// Pairs the device that was `admitted` with `peer`: its entry and its
    /// secret, or none when its invitation does not count any more.
    pub(crate) fn redeem(
        &self,
        admitted: Admitted,
        peer: [u8; 32],
        asks: &Enroll,
    ) -> Result<Option<(devices::Device, String)>> {
        let enrolled = self.peer.redeem(&self.config.home, admitted, peer, asks)?;
        self.refresh_devices()?;
        Ok(enrolled)
    }

    /// Hands what is sealed to the device that used `ticket`, now or when it
    /// connects within ten minutes.
    pub(crate) fn introduce(&self, ticket: u64, sealed: String) -> Result<()> {
        if sealed.len() > MAX_SEALED {
            bail!("too many machines at once");
        }
        let now = now();
        {
            let mut invitations = self.peer.invitations();
            invitations.sweep(now);
            if !invitations.used.iter().any(|used| used.number == ticket) {
                bail!("the device that used this code is not here any more");
            }
        }
        self.peer.introduced.send_modify(|last| {
            *last += 1;
            let mut introductions = self.peer.introductions();
            introductions.retain(|one| one.until > now);
            if introductions.len() >= MAX_INTRODUCTIONS {
                introductions.remove(0);
            }
            introductions.push(Introduction {
                number: *last,
                ticket,
                until: now + INVITED_FOR,
                sealed,
            });
        });
        Ok(())
    }

    /// Has an endpoint as long as there is a reason for one, with the relay
    /// `relay.toml` names.
    pub(crate) async fn keep_reachable(self: Arc<Self>, connections: Arc<Semaphore>) {
        let home = self.config.home.clone();
        let modified = || {
            fs::metadata(settings_path(&home))
                .and_then(|m| m.modified())
                .ok()
        };
        let choice = || {
            relay(&home).unwrap_or_else(|e| {
                // Nobody is asked whom the user may not have chosen.
                eprintln!("mphd: {e:#}; no relay is used");
                None
            })
        };
        let (mut seen, mut chosen) = (modified(), choice());
        let mut paired = self.paired.subscribe();
        let mut visible = self.peer.visible.subscribe();
        let mut invited = self.peer.invited.subscribe();
        let mut up: Option<Up> = None;
        let mut failed = String::new();
        loop {
            let seen_nearby = *visible.borrow_and_update() > 0;
            let wanted = seen_nearby || !paired.borrow_and_update().peers.is_empty() || {
                invited.borrow_and_update();
                let mut invitations = self.peer.invitations();
                invitations.sweep(now());
                !invitations.open.is_empty()
            };
            match (&up, wanted) {
                (None, true) => match self.open(chosen.as_ref(), &connections).await {
                    Ok(opened) => {
                        failed.clear();
                        up = Some(opened);
                    }
                    Err(e) => {
                        let why = format!("{e:#}");
                        if why != failed {
                            eprintln!("mphd: cannot be reached from other machines: {why}");
                            failed = why;
                        }
                    }
                },
                (Some(_), false) => self.close(up.take()).await,
                _ => {}
            }
            if let Some(up) = &mut up {
                if up.takes_asks != seen_nearby {
                    let mut alpns = vec![ALPN.to_vec()];
                    alpns.extend(seen_nearby.then(|| ask::ALPN.to_vec()));
                    up.endpoint.set_alpns(alpns);
                    up.takes_asks = seen_nearby;
                }
                let announced = seen_nearby.then(|| {
                    let port = |v4: bool| {
                        let sockets = up.endpoint.bound_sockets();
                        let mut of = sockets.iter().filter(|addr| addr.is_ipv4() == v4);
                        of.next().map(SocketAddr::port)
                    };
                    Announced {
                        id: self.peer.id(),
                        v4: port(true),
                        v6: port(false),
                    }
                });
                self.peer.announced.send_if_modified(|now| {
                    let changed = *now != announced;
                    *now = announced;
                    changed
                });
            }
            tokio::select! {
                Ok(()) = paired.changed() => {}
                Ok(()) = visible.changed() => {}
                Ok(()) = invited.changed() => {}
                () = sleep(WATCH) => {}
            }
            let now = modified();
            if now == seen {
                continue;
            }
            seen = now;
            let before = std::mem::replace(&mut chosen, choice());
            if before == chosen {
                continue;
            }
            if up.is_some() {
                // Devices hear of it on the way they are on.
                self.peer.reached.send_modify(|reached| {
                    if let Some(reached) = reached {
                        reached.relay.clone_from(&chosen);
                    }
                });
                sleep(MOVE_GRACE).await;
                self.close(up.take()).await;
            }
        }
    }

    async fn open(
        self: &Arc<Self>,
        relay: Option<&RelayAt>,
        connections: &Arc<Semaphore>,
    ) -> Result<Up> {
        let home = &self.config.home;
        let builder = || -> Result<Builder> {
            let builder = Endpoint::builder(presets::Minimal)
                .secret_key(self.peer.key.clone())
                .transport_config(transport(1))
                .alpns(vec![ALPN.to_vec()])
                .clear_ip_transports();
            Ok(match relay {
                None => builder.relay_mode(RelayMode::Custom(RelayMap::empty())),
                // n0's lookup hears which of their relays the hub is on, and
                // no address of it.
                Some(RelayAt::Public { .. }) => builder
                    .relay_mode(RelayMode::Default)
                    .address_lookup(PkarrPublisher::n0_dns()),
                Some(RelayAt::Own { url, token }) => {
                    let relay = own_relay(url, token.as_deref()).context("the relay's address")?;
                    builder.relay_mode(RelayMode::Custom(RelayMap::from(relay)))
                }
            })
        };
        // The same port as the last time, if it is free: a device that knows
        // where the hub was finds it there without asking anybody.
        let path = home.join("peer-port");
        let port = fs::read_to_string(&path)
            .ok()
            .and_then(|port| port.trim().parse::<u16>().ok())
            .unwrap_or(0);
        let bind = async |port: u16| -> Result<Endpoint> {
            // In tests nothing outside this machine may reach the hub, and no
            // firewall is to ask about it.
            if self.config.nearby != nearby::Reach::Network {
                let builder = builder()?.bind_addr((Ipv4Addr::LOCALHOST, port))?;
                return Ok(builder.bind().await?);
            }
            let endpoint = builder()?
                .bind_addr((Ipv4Addr::UNSPECIFIED, port))?
                // Not every machine has IPv6.
                .bind_addr_with_opts(
                    (Ipv6Addr::UNSPECIFIED, port),
                    BindOpts::default().set_is_required(false),
                )?
                .bind()
                .await?;
            Ok(endpoint)
        };
        let endpoint = match bind(port).await {
            Err(_) if port != 0 => bind(0).await?,
            bound => bound?,
        };
        if let Some(addr) = endpoint.bound_sockets().iter().find(|addr| addr.is_ipv4())
            && addr.port() != port
        {
            store::write_private(&path, addr.port().to_string().as_bytes())?;
        }
        let mut tasks = JoinSet::new();
        tasks.spawn(self.clone().accept(endpoint.clone(), connections.clone()));
        tasks.spawn(self.clone().watch(endpoint.clone(), relay.cloned()));
        self.peer.endpoint.send_replace(Some(endpoint.clone()));
        Ok(Up {
            endpoint,
            takes_asks: false,
            _tasks: tasks,
        })
    }

    async fn close(&self, up: Option<Up>) {
        self.peer.endpoint.send_replace(None);
        self.peer.reached.send_replace(None);
        self.peer.announced.send_replace(None);
        if let Some(up) = up {
            let _ = timeout(GOODBYE, up.endpoint.close()).await;
        }
        let _ = fs::remove_file(state_path(&self.config.home));
    }

    /// Says goodbye to devices on other machines, as the hub stops: they
    /// connect again at once when the next one is there, rather than wait
    /// for this one's silence to tell.
    pub(crate) async fn say_goodbye(&self) {
        let endpoint = self.peer.endpoint.borrow().clone();
        if let Some(endpoint) = endpoint {
            let _ = timeout(GOODBYE, endpoint.close()).await;
        }
    }

    /// Follows where the endpoint is reached and how its relay does.
    async fn watch(self: Arc<Self>, endpoint: Endpoint, relay: Option<RelayAt>) {
        let mut addr = endpoint.watch_addr();
        let mut status = endpoint.home_relay_status();
        let mut asleep = pin!(slept());
        let mut looking = pin!(sleep(LOOKING));
        let mut said: Option<RelayState> = None;
        loop {
            let now = addr.get();
            let mut relay = relay.clone();
            if let Some(RelayAt::Public { near }) = &mut relay {
                *near = now
                    .relay_urls()
                    .next()
                    .and_then(|url| relay_url(url.as_str()));
            }
            let reached = Reached {
                relay,
                addrs: best(now.ip_addrs().copied()),
            };
            self.peer.reached.send_if_modified(|before| {
                let changed = before.as_ref() != Some(&reached);
                *before = Some(reached.clone());
                changed
            });
            if reached.relay.is_some() {
                let url = status.get().first().map(|relay| relay.url().to_string());
                let trouble = RelayTrouble::of(&endpoint);
                let state = RelayState {
                    url: url.map(|url| url.trim_end_matches(['/', '.']).to_owned()),
                    connected: trouble.is_none(),
                    problem: trouble.and_then(|trouble| match trouble {
                        RelayTrouble::Refused(why) => {
                            Some(format!("the relay does not let this machine in: {why}"))
                        }
                        RelayTrouble::Unreachable if !looking.is_elapsed() => None,
                        RelayTrouble::Unreachable => Some("the relay does not answer".to_owned()),
                    }),
                    since: unix(self::now()),
                };
                let same = |said: &RelayState| {
                    (&said.url, said.connected, &said.problem)
                        == (&state.url, state.connected, &state.problem)
                };
                if !said.as_ref().is_some_and(same) {
                    let json = serde_json::to_vec(&state).expect("it is JSON");
                    if let Err(e) = store::write_private(&state_path(&self.config.home), &json) {
                        eprintln!("mphd: {e:#}");
                    }
                    said = Some(state);
                }
            }
            tokio::select! {
                changed = addr.updated() => if changed.is_err() {
                    return;
                },
                changed = status.updated() => if changed.is_err() {
                    return;
                },
                () = &mut looking, if !looking.is_elapsed() => {}
                () = &mut asleep => {
                    asleep.set(slept());
                    endpoint.network_change().await;
                }
            }
        }
    }

    async fn accept(self: Arc<Self>, endpoint: Endpoint, connections: Arc<Semaphore>) {
        let handshakes = Arc::new(Semaphore::new(MAX_HANDSHAKES));
        let strangers = Arc::new(Strangers {
            invited: Arc::new(Semaphore::new(MAX_STRANGERS)),
            asking: Arc::new(Semaphore::new(MAX_STRANGERS)),
        });
        let unknown = Arc::new(Semaphore::new(MAX_HANDSHAKES - FOR_PAIRED));
        let sources = Sources::of(MAX_FROM_ONE);
        while let Some(incoming) = endpoint.accept().await {
            // Whoever pretends to be somewhere else does not get far once
            // there are many.
            if handshakes.available_permits() < MAX_HANDSHAKES / 2
                && !incoming.remote_addr_validated()
            {
                let _ = incoming.retry();
                continue;
            }
            // Only a relay says whose handshake it is.
            let from = incoming.remote_addr();
            let device = match &from {
                IncomingAddr::Relay { endpoint_id, .. } => self
                    .paired
                    .borrow()
                    .peers
                    .get(endpoint_id.as_bytes())
                    .cloned(),
                _ => None,
            };
            let free = match &device {
                Some(_) => Ok(None),
                None => unknown.clone().try_acquire_owned().map(Some),
            };
            let (Ok(free), Some(source)) =
                (free, sources.enter(device.unwrap_or_else(|| place(&from))))
            else {
                incoming.refuse();
                continue;
            };
            let Ok(permit) = handshakes.clone().try_acquire_owned() else {
                incoming.refuse();
                continue;
            };
            let (hub, connections) = (self.clone(), connections.clone());
            let strangers = strangers.clone();
            tokio::spawn(async move {
                let connected = timeout(HANDSHAKE_TIMEOUT, incoming).await;
                drop((permit, free, source));
                // What fails here was no device, or went away.
                if let Ok(Ok(connection)) = connected {
                    hub.peer_connected(connection, &strangers, &connections)
                        .await;
                }
            });
        }
    }

    /// Serves a machine's connection until it ends, or its device is not
    /// paired any more.
    async fn peer_connected(
        self: Arc<Self>,
        connection: Connection,
        strangers: &Strangers,
        connections: &Arc<Semaphore>,
    ) {
        let refuse = |code: u32, why: &str| connection.close(code.into(), why.as_bytes());
        if connection.alpn() == ask::ALPN {
            let Ok(_permit) = strangers.asking.clone().try_acquire_owned() else {
                return refuse(close::BUSY, "busy");
            };
            return self.asked(connection).await;
        }
        let id = *connection.remote_id().as_bytes();
        let mut paired = self.paired.subscribe();
        let mut unknown = None;
        if !paired.borrow_and_update().peers.contains_key(&id) {
            if !self.peer.invitations().expects(&id, now()) {
                return refuse(close::UNKNOWN, "not paired");
            }
            match strangers.invited.clone().try_acquire_owned() {
                Ok(permit) => unknown = Some(permit),
                Err(_) => return refuse(close::BUSY, "busy"),
            }
        }
        let many = VarInt::from_u32(MAX_STREAMS as u32);
        if unknown.is_none() {
            connection.set_max_concurrent_bi_streams(many);
        }
        // By device, not by key: one has several, and any number of
        // connections with each.
        let whose = |hub: &Self| {
            let paired = hub.paired.borrow();
            paired
                .peers
                .get(&id)
                .cloned()
                .unwrap_or_else(|| hex::encode(&id))
        };
        let Some(_link) = self.peer.links.enter(whose(&self)) else {
            return refuse(close::BUSY, "busy");
        };
        let mut patience = pin!(sleep(HANDSHAKE_TIMEOUT));
        loop {
            tokio::select! {
                biased;
                changed = paired.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    let known = paired.borrow_and_update().peers.contains_key(&id);
                    if known && unknown.take().is_some() {
                        connection.set_max_concurrent_bi_streams(many);
                    } else if !known && unknown.is_none() {
                        return refuse(close::UNKNOWN, "not paired");
                    }
                }
                () = &mut patience, if unknown.is_some() => {
                    return refuse(close::DONE, "too slow");
                }
                stream = connection.accept_bi() => {
                    let Ok((send, receive)) = stream else {
                        return;
                    };
                    let Some(counted) = self.peer.streams.enter(whose(&self)) else {
                        eprintln!("mphd: too many connections of one device");
                        continue;
                    };
                    let Ok(permit) = connections.clone().try_acquire_owned() else {
                        eprintln!("mphd: too many connections; refusing one from another machine");
                        continue;
                    };
                    let hub = self.clone();
                    tokio::spawn(async move {
                        let _held = (permit, counted);
                        let stream = tokio::io::join(receive, send);
                        if let Err(e) = hub.serve(stream, Origin::Peer(id)).await {
                            eprintln!("mphd: another machine: {e:#}");
                        }
                    });
                }
            }
        }
    }
}

/// Room for connections of devices that are not paired.
struct Strangers {
    invited: Arc<Semaphore>,
    asking: Arc<Semaphore>,
}

/// Where a handshake comes from: an address, of IPv6 the network, or a key
/// behind a relay.
fn place(from: &IncomingAddr) -> String {
    match from {
        IncomingAddr::Ip(addr) => match addr.ip().to_canonical() {
            IpAddr::V4(ip) => ip.to_string(),
            IpAddr::V6(ip) => format!("{:x?}", &ip.segments()[..4]),
        },
        IncomingAddr::Relay { endpoint_id, .. } => endpoint_id.to_string(),
        other => format!("{other:?}"),
    }
}

/// What is under way by where it comes from, and the most from one place, so
/// that it cannot keep every other out.
#[derive(Clone)]
struct Sources {
    under_way: Arc<Mutex<HashMap<String, usize>>>,
    most: usize,
}

impl Sources {
    fn of(most: usize) -> Self {
        Self {
            under_way: Arc::default(),
            most,
        }
    }

    fn enter(&self, place: String) -> Option<Source> {
        let mut under_way = self
            .under_way
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let count = under_way.entry(place.clone()).or_default();
        if *count >= self.most {
            return None;
        }
        *count += 1;
        Some(Source(self.clone(), place))
    }
}

/// One thing under way. Dropped, it is over.
struct Source(Sources, String);

impl Drop for Source {
    fn drop(&mut self) {
        let mut under_way = self
            .0
            .under_way
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(count) = under_way.get_mut(&self.1) {
            *count -= 1;
            if *count == 0 {
                under_way.remove(&self.1);
            }
        }
    }
}

/// The endpoint while there is one.
struct Up {
    endpoint: Endpoint,
    /// Whether machines nearby may connect to ask.
    takes_asks: bool,
    /// End with it.
    _tasks: JoinSet<()>,
}

/// The likeliest of the addresses a machine found out to be its own: those of
/// its networks, the one the internet sees, one of IPv6.
fn best(addrs: impl Iterator<Item = SocketAddr>) -> Vec<SocketAddr> {
    let rank = |addr: &SocketAddr| match addr.ip() {
        IpAddr::V4(ip) if ip.is_loopback() => 9,
        IpAddr::V4(ip) if ip.is_link_local() => 8,
        IpAddr::V4(ip) if ip.is_private() => 0,
        // As VPNs between a user's machines have them.
        IpAddr::V4(ip) if ip.octets()[0] == 100 && ip.octets()[1] & 0xc0 == 64 => 3,
        IpAddr::V4(_) => 1,
        IpAddr::V6(ip) if ip.is_loopback() => 9,
        IpAddr::V6(ip) if ip.is_unicast_link_local() => 10,
        IpAddr::V6(_) => 2,
    };
    let mut ranked: Vec<_> = addrs
        .map(|addr| (rank(&addr), addr))
        .filter(|(rank, _)| *rank < 10)
        .collect();
    ranked.sort();
    // Of IPv6 a machine has several for the same network.
    let mut sixes = 0;
    ranked.retain(|(_, addr)| {
        sixes += usize::from(addr.is_ipv6());
        addr.is_ipv4() || sixes <= 1
    });
    // This machine's own lead nowhere else, unless it has no other.
    if ranked.iter().any(|(rank, _)| *rank < 9) {
        ranked.retain(|(rank, _)| *rank < 9);
    }
    ranked.truncate(MAX_ADDRS);
    ranked.into_iter().map(|(_, addr)| addr).collect()
}

/// What `mphd pair` comes to the running hub with, as whoever owns this home
/// may: a login that is in no list, good only on this machine and as long as
/// this hub runs.
pub(crate) fn own_login(home: &Path, fingerprint: [u8; 32], addr: SocketAddr) -> Result<Login> {
    let mut secret = [0; 32];
    getrandom::fill(&mut secret).context("no system randomness")?;
    let login = Login {
        reach: Reach::Local(addr),
        fingerprint,
        secret,
    };
    store::write_private(&home.join("hub-login"), login.to_string().as_bytes())?;
    Ok(login)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(1_000_000 + seconds)
    }

    #[test]
    fn a_ticket_lets_one_device_in_and_that_one_again_until_it_arrived() {
        let mut open = Invitations::default();
        let (number, _) = open.add([7; 16], true, None, at(0));
        assert!(open.expects(&[1; 32], at(1)));
        assert_eq!(open.take(&[8; 16], [1; 32], at(1)), None);
        let first = open.take(&[7; 16], [1; 32], at(1)).unwrap();
        assert_eq!((first.number, first.control), (number, true));
        assert_eq!(open.take(&[7; 16], [2; 32], at(1)), None);
        assert!(!open.expects(&[2; 32], at(1)));
        // Its answer got lost.
        assert!(open.expects(&[1; 32], at(2)));
        assert!(open.take(&[7; 16], [1; 32], at(2)).is_some());
    }

    #[test]
    fn an_invitation_is_out_of_date_after_ten_minutes_also_when_the_clock_is_set_back() {
        let mut open = Invitations::default();
        open.add([7; 16], false, None, at(0));
        assert!(open.expects(&[1; 32], at(599)));
        assert_eq!(open.take(&[7; 16], [1; 32], at(600)), None);
        open.add([8; 16], false, None, at(600));
        assert_eq!(open.take(&[8; 16], [1; 32], at(100)), None);
    }

    /// The review's thief: it enrolls with one key, comes with another of its
    /// own, is removed, and tries the code again.
    #[test]
    fn a_ticket_ends_with_the_device_it_made_whichever_key_that_comes_with() {
        let stored = || Stored {
            device: "thief".into(),
            keys: vec![[1; 32], [2; 32]],
        };
        let mut open = Invitations::default();
        open.add([7; 16], true, None, at(0));
        let first = open.take(&[7; 16], [1; 32], at(1)).unwrap();
        open.stored(first.number, stored(), at(1));
        assert!(open.arrived(&[2; 32]));
        assert_eq!(open.take(&[7; 16], [1; 32], at(2)), None);

        // Removed before it ever came.
        open.add([8; 16], true, None, at(2));
        let second = open.take(&[8; 16], [1; 32], at(3)).unwrap();
        open.stored(second.number, stored(), at(3));
        assert!(open.holds(second, [1; 32], at(4), |_| true));
        assert!(!open.holds(second, [1; 32], at(4), |_| false));
        assert_eq!(open.take(&[8; 16], [1; 32], at(5)), None);
        assert!(open.used.is_empty());
    }

    #[test]
    fn an_invitation_ends_with_the_device_that_made_it_and_the_hubs_own_stays() {
        let mut open = Invitations::default();
        open.add([7; 16], true, Some("stolen".into()), at(0));
        open.add([8; 16], true, None, at(0));
        assert!(!open.forget(|_| true));
        assert!(open.forget(|device| device != "stolen"));
        assert_eq!(open.take(&[7; 16], [1; 32], at(1)), None);
        assert!(open.take(&[8; 16], [1; 32], at(1)).is_some());
    }

    #[test]
    fn a_ticket_closed_while_its_device_says_who_it_is_stores_nothing() {
        let mut open = Invitations::default();
        open.add([7; 16], true, None, at(0));
        let admitted = open.take(&[7; 16], [1; 32], at(1)).unwrap();
        assert!(open.holds(admitted, [1; 32], at(2), |_| true));
        open.open.clear();
        assert!(!open.holds(admitted, [1; 32], at(2), |_| true));
    }

    #[test]
    fn one_place_has_some_handshakes_under_way_and_leaves_the_rest_to_others() {
        let from = |addr: &str| place(&IncomingAddr::Ip(addr.parse().unwrap()));
        let sources = Sources::of(MAX_FROM_ONE);
        let mut under_way: Vec<_> = (0..MAX_FROM_ONE)
            .map(|n| {
                sources
                    .enter(from(&format!("[2001:db8:1:2::{n}]:9")))
                    .unwrap()
            })
            .collect();
        assert!(sources.enter(from("[2001:db8:1:2:3::]:9")).is_none());
        assert!(sources.enter(from("[2001:db8:1:3::1]:9")).is_some());
        assert!(sources.enter(from("192.0.2.1:9")).is_some());
        under_way.pop();
        assert!(sources.enter(from("[2001:db8:1:2::1]:9")).is_some());
    }

    #[test]
    fn more_invitations_than_anybody_needs_close_the_oldest() {
        let mut open = Invitations::default();
        for n in 0..=MAX_INVITATIONS as u8 {
            open.add([n; 16], false, None, at(0));
        }
        assert_eq!(open.take(&[0; 16], [1; 32], at(1)), None);
        assert!(open.take(&[1; 16], [1; 32], at(1)).is_some());
    }

    #[test]
    fn the_addresses_of_a_network_go_before_those_of_a_vpn_and_loopback_last() {
        let addrs = |all: &[&str]| {
            let addrs = all.iter().map(|addr| addr.parse().unwrap());
            let best = best(addrs);
            best.iter().map(SocketAddr::to_string).collect::<Vec<_>>()
        };
        assert_eq!(
            addrs(&[
                "[fe80::1]:1",
                "127.0.0.1:1",
                "100.101.1.2:1",
                "[2001:db8::2]:2",
                "[2001:db8::1]:2",
                "203.0.113.9:4001",
                "192.168.1.20:1",
            ]),
            [
                "192.168.1.20:1",
                "203.0.113.9:4001",
                "[2001:db8::1]:2",
                "100.101.1.2:1"
            ]
        );
        assert_eq!(addrs(&["127.0.0.1:1"]), ["127.0.0.1:1"]);
    }

    #[test]
    fn the_relay_is_public_until_the_user_says_otherwise() {
        let home = std::env::temp_dir().join(format!("mphantd-relay-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let public = Some(RelayAt::Public { near: None });
        assert_eq!(relay(&home).unwrap(), public);
        let own = own("Relay.example.org/", Some("s3cret".into())).unwrap();
        for choice in [None, Some(own), public.clone()] {
            set_relay(&home, choice.as_ref()).unwrap();
            assert_eq!(relay(&home).unwrap(), choice);
        }
        // From a hub that knew another kind of relay.
        fs::write(settings_path(&home), "host = \"relay.example\"\n").unwrap();
        assert_eq!(relay(&home).unwrap(), public);
        fs::write(settings_path(&home), "use = \"http://relay.example\"\n").unwrap();
        assert!(relay(&home).is_err());
        assert!(super::own("relay.example", Some("a b".into())).is_err());
        fs::remove_dir_all(&home).unwrap();
    }
}
