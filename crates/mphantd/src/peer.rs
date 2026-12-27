//! The hub's end of the way from other machines: a port of its own for TCP, on
//! every network this machine is on, and Tailscale's and other VPNs' are among
//! them. A device that comes there proves its key in TLS, and then has the
//! session one on this machine has, secret included
//! ([`Hub::serve`](crate::serve)).
//!
//! The port is open only while there is a reason: a device of another machine
//! is paired or one of the user's, an invitation is open, or an app wants this machine seen by those
//! nearby. And whoever comes from the internet is not answered, only from the
//! networks ([`Networks::have`]).
//!
//! Only a paired device's key is let in. Others are while an invitation is
//! open, a few at a time and not for long.

use std::collections::HashMap;
use std::fs;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::os::fd::AsRawFd;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use if_addrs::{IfAddr, Interface};
use mphant_client::nearby;
use mphant_protocol::ask;
use mphant_protocol::circle::LoginKey;
use mphant_protocol::diagnostics::TroubleKind;
use mphant_protocol::login::{
    Address, Enroll, Invitation, Login, MAX_IPS, PORT, Reach, is_local_name, is_tailscales, key_in,
};
use sha2::{Digest, Sha256};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Semaphore, SemaphorePermit, watch};
use tokio::task::JoinSet;
use tokio::time::{sleep, timeout};
use tokio_rustls::TlsAcceptor;

use crate::devices::How;
use crate::serve::Origin;
use crate::{HANDSHAKE_TIMEOUT, Hub, devices, store};

/// How long an invitation counts.
const INVITED_FOR: Duration = Duration::from_secs(10 * 60);
/// Invitations open at once; one more closes the oldest.
const MAX_INVITATIONS: usize = 16;
/// Connections of one address at once that did not say yet who they are.
const MAX_FROM_ONE: usize = 8;
/// Conversations at once with machines nearby that ask to be let in.
const MAX_ASKING: usize = 8;
/// The most from one address that say they are the user's at once.
const MAX_ENTERING_FROM_ONE: usize = 2;
/// How long a new invitation waits for the port to be open.
pub(crate) const OPENING: Duration = Duration::from_secs(5);
/// How often to look at this machine's networks while the port is open, and to
/// try again to open one that could not be.
const LOOK: Duration = Duration::from_secs(5);
/// The longest text that is handed on sealed: all a device knows of the user's
/// others and machines.
const MAX_SEALED: usize = 768 * 1024;
/// Introductions kept at once; one more drops the oldest.
const MAX_INTRODUCTIONS: usize = 16;

/// The networks this machine is on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Networks(Vec<Interface>);

impl Networks {
    pub fn now() -> Self {
        // Nothing is reached where they cannot be read.
        let mut all = if_addrs::get_if_addrs().unwrap_or_default();
        all.retain(|one| one.is_oper_up());
        all.sort_by_key(|one| (one.index, one.ip()));
        Self(all)
    }

    /// Whether `from` is on one of them, or could be behind one: an address
    /// that nobody has on the internet. A VPN may lead to more than its own.
    fn have(&self, from: IpAddr) -> bool {
        let private = match from {
            IpAddr::V4(ip) => ip.is_private() || ip.is_loopback() || ip.is_link_local(),
            IpAddr::V6(ip) => {
                ip.is_unique_local() || ip.is_loopback() || ip.is_unicast_link_local()
            }
        };
        private
            || is_tailscales(from)
            || self.0.iter().any(|one| match (&one.addr, from) {
                (IfAddr::V4(at), IpAddr::V4(from)) => {
                    let mask = u32::from(at.netmask);
                    u32::from(at.ip) & mask == u32::from(from) & mask
                }
                (IfAddr::V6(at), IpAddr::V6(from)) => {
                    let mask = u128::from(at.netmask);
                    u128::from(at.ip) & mask == u128::from(from) & mask
                }
                _ => false,
            })
    }

    /// The addresses to tell devices, the likeliest first: that of the network
    /// it is on, Tailscale's, those of further networks, and one of IPv6.
    pub fn ips(&self) -> Vec<IpAddr> {
        // Containers and virtual machines on this one have them.
        let is_inside = |name: &str| {
            [
                "docker", "br-", "veth", "virbr", "vmnet", "bridge", "podman",
            ]
            .iter()
            .any(|inside| name.starts_with(inside))
        };
        let mut home = false;
        let mut six = false;
        let mut ranked: Vec<(u8, IpAddr)> = Vec::new();
        for one in &self.0 {
            let ip = one.ip();
            let rank = match ip {
                _ if ip.is_loopback() || is_inside(&one.name) => continue,
                IpAddr::V4(ip) if ip.is_link_local() => 4,
                IpAddr::V4(_) if is_tailscales(ip) => 1,
                IpAddr::V4(_) if !std::mem::replace(&mut home, true) => 0,
                IpAddr::V4(_) => 2,
                IpAddr::V6(at) if at.is_unicast_link_local() || is_tailscales(ip) => continue,
                IpAddr::V6(_) if std::mem::replace(&mut six, true) => continue,
                IpAddr::V6(_) => 3,
            };
            ranked.push((rank, ip));
        }
        ranked.sort();
        ranked.truncate(MAX_IPS);
        ranked.into_iter().map(|(_, ip)| ip).collect()
    }
}

/// The port for other machines as it was the last time, or is to be the first.
pub fn port(home: &Path) -> u16 {
    let kept = fs::read_to_string(home.join("peer-port")).ok();
    kept.and_then(|port| port.trim().parse().ok())
        .unwrap_or(PORT)
}

/// What this machine is called on its network, where systems tell each other
/// their names: macOS does, and Linux with Avahi.
pub async fn local_name(machine: &str) -> Option<String> {
    let mut name = machine.to_owned();
    if cfg!(target_os = "macos") {
        let asked = tokio::process::Command::new("/usr/sbin/scutil")
            .args(["--get", "LocalHostName"])
            .output();
        let said = asked.await.ok().filter(|said| said.status.success());
        if let Some(said) = said.and_then(|said| String::from_utf8(said.stdout).ok()) {
            said.trim().clone_into(&mut name);
        }
    }
    Some(format!("{name}.local")).filter(|name| is_local_name(name))
}

/// What the hub is announced as to machines nearby.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Announced {
    /// Its certificate's fingerprint.
    pub id: [u8; 32],
    pub port: u16,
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
    /// The key of that one, if it has one.
    by_login: Option<LoginKey>,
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
    /// `mphd pair` made it, or the device with the key `by`.
    pub by_mphd: bool,
    pub by: Option<LoginKey>,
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
        by_login: Option<LoginKey>,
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
            by_login,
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
            by_mphd: open.by.is_none(),
            by: open.by_login,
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
    /// Which has each device show its key.
    acceptor: TlsAcceptor,
    visible: watch::Sender<usize>,
    invitations: Mutex<Invitations>,
    /// Counts up when an invitation is opened or closed.
    invited: watch::Sender<u64>,
    introductions: Mutex<Vec<Introduction>>,
    /// The number of the last introduction.
    introduced: watch::Sender<u64>,
    /// Where the hub is found, while its port is open.
    address: watch::Sender<Option<Address>>,
    announced: watch::Sender<Option<Announced>>,
    asking: Semaphore,
    /// Those who say they are one of the user's devices.
    entering: Semaphore,
    entering_from: Sources,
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
    pub(crate) fn new(acceptor: TlsAcceptor) -> Self {
        Self {
            acceptor,
            visible: watch::Sender::new(0),
            invitations: Mutex::default(),
            invited: watch::Sender::new(0),
            introductions: Mutex::default(),
            introduced: watch::Sender::new(0),
            address: watch::Sender::new(None),
            announced: watch::Sender::new(None),
            asking: Semaphore::new(MAX_ASKING),
            entering: Semaphore::new(MAX_ASKING),
            entering_from: Sources::of(MAX_ENTERING_FROM_ONE),
        }
    }

    pub(crate) fn visible(&self) -> Visible {
        self.visible.send_modify(|visible| *visible += 1);
        Visible(self.visible.clone())
    }

    /// What to announce, while the hub is up and visible.
    pub(crate) fn announced(&self) -> watch::Receiver<Option<Announced>> {
        self.announced.subscribe()
    }

    /// Where the hub is found, for devices on other machines to keep up with.
    pub(crate) fn address(&self) -> watch::Receiver<Option<Address>> {
        self.address.subscribe()
    }

    fn invitations(&self) -> MutexGuard<'_, Invitations> {
        self.invitations
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// The invitations that still count, and the time now: read under the lock, as
    /// one that was made after it would look as if the clock was set back.
    fn current(&self) -> (MutexGuard<'_, Invitations>, SystemTime) {
        let mut invitations = self.invitations();
        let now = now();
        invitations.sweep(now);
        (invitations, now)
    }

    fn introductions(&self) -> MutexGuard<'_, Vec<Introduction>> {
        self.introductions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// The turn of one that says it is one of the user's devices. No address
    /// has all of them.
    pub(crate) fn entering(&self, from: IpAddr) -> Result<(SemaphorePermit<'_>, Source)> {
        let source = self.entering_from.enter(place(from));
        let source = source.context("too many at once from one address")?;
        Ok((self.entering.try_acquire()?, source))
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
        // Both held until the device is stored: nobody closes the invitation in
        // between, or removes the device that made it.
        let _held = devices::lock(home)?;
        let mut invitations = self.invitations();
        let paired = devices::paired(home)?;
        if !invitations.holds(admitted, peer, now(), |device| {
            paired.digests.contains(device)
        }) {
            return Ok(None);
        }
        let how = How {
            control: admitted.control,
            member: false,
            by_mphd: admitted.by_mphd,
            let_in_by: admitted.by,
        };
        let (device, secret) = devices::enroll_held(home, peer, asks, how)?;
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
        let (tickets, now): (Vec<u64>, _) = {
            let (invitations, now) = self.current();
            let its = invitations.used.iter().filter(|used| used.device == device);
            (its.map(|used| used.number).collect(), now)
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
    /// Opens an invitation. Comes back once the hub can be reached. It ends with
    /// the device `by`, whose user makes it.
    pub(crate) async fn invite(&self, control: bool, by: &str) -> Result<Invited> {
        let by_login = devices::list(&self.config.home)?
            .into_iter()
            .find(|device| device.token_sha256 == by)
            .and_then(|device| device.login());
        let mut ticket = [0; 16];
        getrandom::fill(&mut ticket).context("no system randomness")?;
        let peer = &self.peer;
        let by = (by != self.own.token_sha256).then(|| by.to_owned());
        let (number, until) = peer.invitations().add(ticket, control, by, by_login, now());
        peer.invited.send_modify(|changes| *changes += 1);

        let mut address = peer.address();
        let there = timeout(OPENING, address.wait_for(Option::is_some)).await;
        let there = there.ok().and_then(|now| now.ok()?.clone());
        let Some(address) = there.filter(|address| !address.ips.is_empty()) else {
            peer.close_invitation(number);
            bail!("this machine is on no network now where others could reach it");
        };
        let invitation = Invitation {
            fingerprint: self.fingerprint,
            ticket,
            address,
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
        let now = {
            let (invitations, now) = self.peer.current();
            if !invitations.used.iter().any(|used| used.number == ticket) {
                bail!("the device that used this code is not here any more");
            }
            now
        };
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

    /// Has a port open for other machines as long as there is a reason for one.
    pub(crate) async fn keep_reachable(self: Arc<Self>, connections: Arc<Semaphore>) {
        let mut paired = self.paired.subscribe();
        let mut visible = self.peer.visible.subscribe();
        let mut invited = self.peer.invited.subscribe();
        let mut circle = self.circle.subscribe();
        let mut open: Option<Door> = None;
        let mut failed = String::new();
        loop {
            let seen_nearby = *visible.borrow_and_update() > 0;
            invited.borrow_and_update();
            let has_members = self.has_members_elsewhere(&circle.borrow_and_update());
            let is_paired = !paired.borrow_and_update().peers.is_empty();
            let wanted = seen_nearby || is_paired || has_members || {
                let (invitations, _) = self.peer.current();
                !invitations.open.is_empty()
            };
            if !wanted {
                open = None;
            } else if open.is_none() {
                match self.open(&connections).await {
                    Ok(door) => {
                        failed.clear();
                        open = Some(door);
                    }
                    Err(e) => {
                        let why = format!("{e:#}");
                        if why != failed {
                            eprintln!("mphd: cannot be reached from other machines: {why}");
                            self.troubles.note(TroubleKind::Reach, None, &why);
                            failed = why;
                        }
                    }
                }
            }
            let address = open.as_ref().map(|door| door.address(self.config.nearby));
            let announced = open.as_ref().filter(|_| seen_nearby).map(|door| Announced {
                id: self.fingerprint,
                port: door.port,
            });
            replace(&self.peer.address, address);
            replace(&self.peer.announced, announced);
            tokio::select! {
                Ok(()) = paired.changed() => {}
                Ok(()) = visible.changed() => {}
                Ok(()) = invited.changed() => {}
                Ok(()) = circle.changed() => {}
                () = sleep(LOOK), if wanted => {}
            }
        }
    }

    async fn open(self: &Arc<Self>, connections: &Arc<Semaphore>) -> Result<Door> {
        let path = self.config.home.join("peer-port");
        let on_network = self.config.nearby == nearby::Reach::Network;
        let bind = async |port: u16| {
            // In tests nothing outside this machine may reach the hub, and no
            // firewall is to ask about it.
            if !on_network {
                return TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await;
            }
            // Of IPv4, too, where there is IPv6.
            match TcpListener::bind((Ipv6Addr::UNSPECIFIED, port)).await {
                Ok(listener) => Ok(listener),
                Err(_) => TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)).await,
            }
        };
        // The same port as the last time: devices look for the hub there.
        let kept = port(&self.config.home);
        let listener = match bind(kept).await {
            Err(_) => bind(0).await?,
            bound => bound?,
        };
        let port = listener.local_addr()?.port();
        if port != kept || !path.exists() {
            store::write_private(&path, port.to_string().as_bytes())?;
        }
        let mut accepting = JoinSet::new();
        accepting.spawn(self.clone().accept(listener, connections.clone()));
        Ok(Door {
            port,
            name: match on_network {
                true => local_name(&self.config.machine).await,
                false => None,
            },
            _accepting: accepting,
        })
    }

    async fn accept(self: Arc<Self>, listener: TcpListener, connections: Arc<Semaphore>) {
        let arriving = Sources::of(MAX_FROM_ONE);
        loop {
            let Ok((stream, from)) = listener.accept().await else {
                // Too many files are open, say: some will be closed.
                sleep(Duration::from_millis(100)).await;
                continue;
            };
            let from = SocketAddr::new(from.ip().to_canonical(), from.port());
            if !Networks::now().have(from.ip()) {
                let what = "it is on no network of this machine, so it was not heard";
                self.troubles.connection(from, what);
                continue;
            }
            let Some(source) = arriving.enter(place(from.ip())) else {
                eprintln!("mphd: too many at once from {}", from.ip());
                self.troubles.connection(from, "too many at once");
                continue;
            };
            let Ok(permit) = connections.clone().try_acquire_owned() else {
                eprintln!(
                    "mphd: too many connections; refusing one from {}",
                    from.ip()
                );
                self.troubles.connection(from, "too many connections");
                continue;
            };
            // Keys and what they bring to the screen are small and many.
            let _ = stream.set_nodelay(true);
            probe(&stream);
            let hub = self.clone();
            tokio::spawn(async move {
                let _permit = permit;
                if let Err(e) = hub.came(stream, from, source).await {
                    eprintln!("mphd: {from}: {e:#}");
                    hub.troubles.connection(from, format_args!("{e:#}"));
                }
            });
        }
    }

    /// Serves a machine that came from elsewhere, or hears it ask. `arriving` is
    /// held until it said who it is.
    async fn came(
        self: &Arc<Self>,
        stream: TcpStream,
        from: SocketAddr,
        arriving: Source,
    ) -> Result<()> {
        let accepted = timeout(HANDSHAKE_TIMEOUT, self.peer.acceptor.accept(stream)).await;
        let stream = accepted
            .context("handshake timed out")?
            .context("TLS handshake")?;
        let (_, session) = stream.get_ref();
        let shown = session.peer_certificates().and_then(|shown| shown.first());
        let id = shown.and_then(|key| key_in(key)).context("it has no key")?;
        if session.alpn_protocol() == Some(ask::ALPN) {
            // Also while this machine is not seen: it may have been until now.
            if *self.peer.visible.borrow() == 0 {
                return Ok(());
            }
            let _asking = self.peer.asking.try_acquire()?;
            return self.asked(stream, id).await;
        }
        self.converse(stream, Origin::Peer { id, from }, arriving)
            .await
    }
}

/// Has the system close the connection once the other machine is gone without a
/// word, which nobody notices while there is nothing to send: after ten quiet
/// minutes it asks once a minute, and gives up after five without an answer, a
/// quarter of an hour in all. The other system answers for an app that sleeps.
fn probe(stream: &TcpStream) {
    #[cfg(target_os = "macos")]
    use libc::TCP_KEEPALIVE as QUIET;
    #[cfg(not(target_os = "macos"))]
    use libc::TCP_KEEPIDLE as QUIET;

    for (level, option, value) in [
        (libc::IPPROTO_TCP, QUIET, 600),
        (libc::IPPROTO_TCP, libc::TCP_KEEPINTVL, 60),
        (libc::IPPROTO_TCP, libc::TCP_KEEPCNT, 5),
        (libc::SOL_SOCKET, libc::SO_KEEPALIVE, 1),
    ] {
        let value: libc::c_int = value;
        // SAFETY: the socket is open, and the system copies the number.
        unsafe {
            libc::setsockopt(
                stream.as_raw_fd(),
                level,
                option,
                (&raw const value).cast(),
                size_of_val(&value) as libc::socklen_t,
            );
        }
    }
}

/// Tells of `now` where it is something else.
fn replace<T: PartialEq>(what: &watch::Sender<T>, now: T) {
    what.send_if_modified(|before| {
        let changed = *before != now;
        *before = now;
        changed
    });
}

/// The port for other machines while it is open.
struct Door {
    port: u16,
    name: Option<String>,
    /// Ends with it.
    _accepting: JoinSet<()>,
}

impl Door {
    /// Where it is found on the networks this machine is on now.
    fn address(&self, reach: nearby::Reach) -> Address {
        Address {
            port: self.port,
            name: self.name.clone(),
            ips: match reach {
                nearby::Reach::Network => Networks::now().ips(),
                nearby::Reach::Machine { .. } => vec![Ipv4Addr::LOCALHOST.into()],
            },
        }
    }
}

/// Where a connection comes from: an address, of IPv6 the network.
fn place(from: IpAddr) -> String {
    match from {
        IpAddr::V4(ip) => ip.to_string(),
        IpAddr::V6(ip) => format!("{:x?}", &ip.segments()[..4]),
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
pub(crate) struct Source(Sources, String);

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

    fn peer(test: &str) -> Peer {
        let home = std::env::temp_dir().join(format!("mphantd-{test}-{}", std::process::id()));
        store::create_private_dir(&home).unwrap();
        let identity = crate::identity::Identity::load_or_create(&home).unwrap();
        let config = identity.server_config_for_peers().unwrap();
        std::fs::remove_dir_all(&home).unwrap();
        Peer::new(TlsAcceptor::from(config))
    }

    fn at(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(1_000_000 + seconds)
    }

    #[test]
    fn a_ticket_lets_one_device_in_and_that_one_again_until_it_arrived() {
        let mut open = Invitations::default();
        let (number, _) = open.add([7; 16], true, None, None, at(0));
        assert_eq!(open.take(&[8; 16], [1; 32], at(1)), None);
        let first = open.take(&[7; 16], [1; 32], at(1)).unwrap();
        assert_eq!((first.number, first.control), (number, true));
        assert_eq!(open.take(&[7; 16], [2; 32], at(1)), None);
        // Its answer got lost.
        assert!(open.take(&[7; 16], [1; 32], at(2)).is_some());
    }

    #[test]
    fn an_invitation_is_out_of_date_after_ten_minutes_also_when_the_clock_is_set_back() {
        let mut open = Invitations::default();
        open.add([7; 16], false, None, None, at(0));
        assert!(open.take(&[7; 16], [1; 32], at(599)).is_some());
        assert_eq!(open.take(&[7; 16], [1; 32], at(600)), None);
        open.add([8; 16], false, None, None, at(600));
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
        open.add([7; 16], true, None, None, at(0));
        let first = open.take(&[7; 16], [1; 32], at(1)).unwrap();
        open.stored(first.number, stored(), at(1));
        assert!(open.arrived(&[2; 32]));
        assert_eq!(open.take(&[7; 16], [1; 32], at(2)), None);

        // Removed before it ever came.
        open.add([8; 16], true, None, None, at(2));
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
        open.add([7; 16], true, Some("stolen".into()), None, at(0));
        open.add([8; 16], true, None, None, at(0));
        assert!(!open.forget(|_| true));
        assert!(open.forget(|device| device != "stolen"));
        assert_eq!(open.take(&[7; 16], [1; 32], at(1)), None);
        assert!(open.take(&[8; 16], [1; 32], at(1)).is_some());
    }

    #[test]
    fn a_ticket_closed_while_its_device_says_who_it_is_stores_nothing() {
        let mut open = Invitations::default();
        open.add([7; 16], true, None, None, at(0));
        let admitted = open.take(&[7; 16], [1; 32], at(1)).unwrap();
        assert!(open.holds(admitted, [1; 32], at(2), |_| true));
        open.open.clear();
        assert!(!open.holds(admitted, [1; 32], at(2), |_| true));
    }

    #[test]
    fn one_place_has_some_under_way_and_leaves_the_rest_to_others() {
        let from = |ip: &str| place(ip.parse().unwrap());
        let sources = Sources::of(MAX_FROM_ONE);
        let mut under_way: Vec<_> = (0..MAX_FROM_ONE)
            .map(|n| sources.enter(from(&format!("2001:db8:1:2::{n}"))).unwrap())
            .collect();
        assert!(sources.enter(from("2001:db8:1:2:3::")).is_none());
        assert!(sources.enter(from("2001:db8:1:3::1")).is_some());
        assert!(sources.enter(from("192.0.2.1")).is_some());
        under_way.pop();
        assert!(sources.enter(from("2001:db8:1:2::1")).is_some());
    }

    #[test]
    fn no_address_has_all_the_turns_of_those_that_say_they_are_the_users() {
        let peer = peer("entering");
        let (one, other) = ("192.0.2.1".parse().unwrap(), "192.0.2.2".parse().unwrap());
        let first = peer.entering(one).unwrap();
        let _second = peer.entering(one).unwrap();
        assert!(peer.entering(one).is_err());
        assert!(peer.entering(other).is_ok());
        drop(first);
        assert!(peer.entering(one).is_ok());
    }

    /// A device connects, and is to hear what is sealed for it, while an app has
    /// the hub make a code.
    #[test]
    fn a_code_stays_that_is_made_while_another_waits_to_look_at_them() {
        let peer = peer("codes");
        let mut held = peer.invitations();
        std::thread::scope(|threads| {
            threads.spawn(|| peer.sealed_for("a device", 0));
            // It stands before the lock by then.
            std::thread::sleep(Duration::from_millis(200));
            held.add([7; 16], true, None, None, now());
            drop(held);
        });
        assert!(peer.take(&[7; 16], [1; 32]).is_some());
    }

    #[test]
    fn more_invitations_than_anybody_needs_close_the_oldest() {
        let mut open = Invitations::default();
        for n in 0..=MAX_INVITATIONS as u8 {
            open.add([n; 16], false, None, None, at(0));
        }
        assert_eq!(open.take(&[0; 16], [1; 32], at(1)), None);
        assert!(open.take(&[1; 16], [1; 32], at(1)).is_some());
    }

    fn networks(all: &[(&str, &str, u8)]) -> Networks {
        let interface = |&(name, ip, prefix): &(&str, &str, u8)| Interface {
            name: name.into(),
            addr: match ip.parse().unwrap() {
                IpAddr::V4(ip) => IfAddr::V4(if_addrs::Ifv4Addr {
                    ip,
                    netmask: Ipv4Addr::from(u32::MAX << (32 - prefix)),
                    prefixlen: prefix,
                    broadcast: None,
                }),
                IpAddr::V6(ip) => IfAddr::V6(if_addrs::Ifv6Addr {
                    ip,
                    netmask: Ipv6Addr::from(u128::MAX << (128 - prefix)),
                    prefixlen: prefix,
                    broadcast: None,
                }),
            },
            index: None,
            oper_status: if_addrs::IfOperStatus::Up,
            is_p2p: false,
        };
        Networks(all.iter().map(interface).collect())
    }

    #[test]
    fn devices_hear_of_the_network_first_then_of_tailscale_and_not_of_what_is_inside() {
        let here = networks(&[
            ("lo0", "127.0.0.1", 8),
            ("en0", "fe80::1", 64),
            ("docker0", "172.17.0.1", 16),
            ("en0", "192.168.1.20", 24),
            ("en0", "2001:db8:1:2::7", 64),
            ("en0", "2001:db8:1:2::8", 64),
            ("en5", "10.0.0.7", 8),
            ("utun4", "100.101.102.103", 32),
            ("utun4", "fd7a:115c:a1e0::7", 48),
        ]);
        let ips: Vec<_> = here.ips().iter().map(IpAddr::to_string).collect();
        assert_eq!(
            ips,
            [
                "192.168.1.20",
                "100.101.102.103",
                "10.0.0.7",
                "2001:db8:1:2::7"
            ]
        );
        assert!(networks(&[("lo0", "127.0.0.1", 8)]).ips().is_empty());
    }

    #[test]
    fn nobody_is_heard_who_comes_from_the_internet() {
        let here = networks(&[
            ("en0", "192.168.1.20", 24),
            ("en0", "2001:db8:1:2::7", 64),
            ("en5", "198.51.100.7", 24),
        ]);
        let have = |ip: &str| here.have(ip.parse().unwrap());
        for near in [
            "192.168.1.30",
            "10.8.0.2",
            "100.101.102.103",
            "fd7a:115c:a1e0::7",
            "2001:db8:1:2:9::1",
            "198.51.100.200",
            "fe80::1",
        ] {
            assert!(have(near), "{near}");
        }
        for far in [
            "203.0.113.9",
            "198.51.101.1",
            "2001:db8:1:3::1",
            "100.128.0.1",
        ] {
            assert!(!have(far), "{far}");
        }
    }
}
