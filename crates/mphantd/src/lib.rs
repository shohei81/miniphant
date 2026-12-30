//! The Miniphant hub: keeps the terminals of one machine, the coding agents
//! and shells in them, and serves them to paired devices over TLS.

pub mod awake;
pub mod circle;
pub mod devices;
pub mod doctor;
pub mod identity;
pub mod join;
pub mod pair;
pub mod peer;
pub mod store;
pub mod transcript;

mod agents;
mod ask;
mod connect;
mod diagnostics;
mod dispatch;
mod files;
mod folders;
mod follow;
mod git;
mod nearby;
mod pace;
mod pages;
#[cfg(test)]
#[path = "../../mphant-client/tests/common/program.rs"]
mod program;
mod question;
mod refusal;
mod search;
mod seen;
mod serve;
mod start;
mod status;
mod terminals;
mod transfer;
mod trees;
mod typing;
mod usage;
mod worktree;
mod written;

pub use serve::run;
pub use terminals::{none_comes_back, on_their_way};

use std::collections::HashMap;
use std::ffi::OsString;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use anyhow::{Context, Result};
use tokio::sync::{Mutex as AsyncMutex, broadcast, watch};
use tokio::time::sleep;
use tokio_rustls::TlsAcceptor;

use identity::Identity;
use mphant_client::circle::Book;
use mphant_protocol::AwakeWhen;
use terminals::Terminals;

/// How quickly a revoked device loses its open connections.
const REVOCATION_POLL: Duration = Duration::from_secs(1);
/// Time a peer gets to finish TLS and the WebSocket upgrade.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// Connections at once on this machine, its apps' and those over SSH.
const MAX_CONNECTIONS: usize = 64;
/// Those of devices on other machines, which leave this one's alone.
const MAX_FROM_ELSEWHERE: usize = 48;
/// Those of one device, so that it leaves some to the others.
const MAX_PER_DEVICE: usize = 24;
/// Notices, and looks at conversations, a connection may fall behind by. One
/// that falls further is closed, so its client connects again and reads what
/// it missed.
const EVENT_BACKLOG: usize = 512;

pub struct Config {
    /// Private directory holding the TLS identity, the devices, and what the
    /// terminals leave behind.
    pub home: PathBuf,
    /// Name shown to clients for this machine.
    pub machine: String,
    /// The `mph` binary that agents' hooks run.
    pub cli: PathBuf,
    /// The command that runs the process holding the terminals
    /// ([`mphant_term::host::serve`]), started when none runs.
    pub host: Vec<OsString>,
    /// The network this machine is seen on by those nearby, when an app
    /// wants it.
    pub nearby: mphant_client::nearby::Reach,
    /// Where the harnesses of sessions keep their transcripts.
    pub transcripts: transcript::Roots,
}

struct Hub {
    config: Config,
    /// Where it listens for this machine.
    port: u16,
    /// In seconds since the Unix epoch.
    started_at: u64,
    /// What went wrong lately.
    troubles: Arc<diagnostics::Troubles>,
    fingerprint: [u8; 32],
    acceptor: TlsAcceptor,
    terminals: Terminals,
    /// The way other machines reach it.
    peer: peer::Peer,
    /// The device `mphd` itself is, on this machine ([`peer::own_login`]).
    own: devices::Device,
    /// What it knows of the user's devices ([`circle`]).
    circle: watch::Sender<Arc<Book>>,
    /// When this computer is kept awake, and what is done about it now
    /// ([`awake`]).
    awake_when: watch::Sender<AwakeWhen>,
    awake: watch::Sender<awake::Settled>,
    /// The devices that may be connected now.
    paired: watch::Sender<Arc<devices::Paired>>,
    /// The connections each device has, by the digest of its secret.
    connected: Mutex<HashMap<String, serve::Connected>>,
    /// Devices that were paired, serialized, for those with control.
    added: broadcast::Sender<Arc<str>>,
    /// Serialized notices and what was seen of them, for every connection.
    events: broadcast::Sender<Arc<str>>,
    /// Notices sent, and which of them were seen.
    notices: Mutex<seen::Notices>,
    /// Sessions whose transcript some connection follows, by session id.
    followers: Mutex<HashMap<String, Weak<follow::Followed>>>,
    /// Machines nearby that ask to be let in.
    asks: ask::Asks,
    /// The connections that want this machine seen by those nearby.
    wanted: nearby::Wanted,
    /// Ways to machines that were let in both ways, each for the app with
    /// this digest.
    let_back: broadcast::Sender<(String, mphant_protocol::Introduced)>,
    /// What was counted of what the harnesses use by key.
    spending: Arc<AsyncMutex<usage::Spending>>,
    /// Changes in followed sessions' conversations.
    session_events: broadcast::Sender<follow::SessionEvent>,
    /// What programs of the user were found to serve.
    served: pages::Served,
}

impl Hub {
    /// Reads anew who is paired, and when to stay awake, whenever another process
    /// changed that.
    async fn watch_devices(&self) {
        let home = &self.config.home;
        let modified = || {
            (
                devices::modified(home),
                circle::modified(home),
                awake::modified(home),
            )
        };
        let mut seen = modified();
        loop {
            sleep(REVOCATION_POLL).await;
            let now = modified();
            if now == seen {
                continue;
            }
            let refreshed = self
                .refresh_circle()
                .and_then(|()| self.refresh_devices())
                .and_then(|()| self.refresh_awake());
            match refreshed {
                Ok(()) => seen = now,
                Err(e) => eprintln!("mphd: {e:#}"),
            }
        }
    }

    fn refresh_awake(&self) -> Result<()> {
        let when = awake::read(&self.config.home)?;
        self.awake_when.send_if_modified(|before| {
            let is_new = *before != when;
            *before = when;
            is_new
        });
        Ok(())
    }

    /// Reads who is paired: connections of whoever is not any more end.
    fn refresh_devices(&self) -> Result<()> {
        let mut paired = self.peer.paired(&self.config.home)?;
        paired.digests.insert(self.own.token_sha256.clone());
        self.paired.send_if_modified(|before| {
            let changed = **before != paired;
            if changed {
                *before = Arc::new(paired);
            }
            changed
        });
        Ok(())
    }
}

/// What this machine is called.
pub async fn machine_name() -> Result<String> {
    let output = tokio::process::Command::new("hostname")
        .arg("-s")
        .output()
        .await
        .context("failed to run `hostname`")?;
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

/// SHA-256 of the hub's TLS certificate, creating the identity if needed.
pub fn fingerprint(home: &Path) -> Result<[u8; 32]> {
    Ok(Identity::load_or_create(home)?.fingerprint())
}

/// Where the hub listens for this machine: `MPHANT_LISTEN`, a port or an
/// address with one. Only a loopback address is listened at, whatever it
/// says: other machines have a port of their own ([`peer`]).
pub fn listen(text: &str) -> Result<SocketAddr> {
    let port = text.rsplit_once(':').map_or(text, |(_, port)| port);
    let port: u16 = port
        .parse()
        .with_context(|| format!("`{text}` is no port to listen on"))?;
    Ok(match text.parse::<SocketAddr>() {
        Ok(addr) if addr.ip().is_loopback() => addr,
        _ => (Ipv4Addr::LOCALHOST, port).into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hub_listens_on_this_machine_only_whatever_it_is_told() {
        for (told, listens) in [
            ("4747", "127.0.0.1:4747"),
            ("127.0.0.1:0", "127.0.0.1:0"),
            ("[::1]:4748", "[::1]:4748"),
            ("0.0.0.0:4749", "127.0.0.1:4749"),
            ("100.64.0.7:4747", "127.0.0.1:4747"),
            ("localhost:4747", "127.0.0.1:4747"),
        ] {
            assert_eq!(listen(told).unwrap().to_string(), listens, "{told}");
        }
        assert!(listen("studio").is_err());
    }
}
