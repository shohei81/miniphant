//! What the hub knows of itself, for finding out why something does not work
//! ([`mphant_protocol::Command::Diagnostics`]). `mphd doctor` looks at the
//! machine instead, and needs no hub.
//!
//! Next to nothing is kept for it: numbers where something is counted, and the
//! latest troubles. The rest is read when somebody asks.

use std::collections::VecDeque;
use std::fmt::Display;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use anyhow::Result;
use mphant_protocol::circle::Fingerprint;
use mphant_protocol::diagnostics::{
    ConnectionReport, Diagnostics, MAX_TROUBLES, MemberReport, SessionReport, Trouble, TroubleKind,
    without_home,
};
use mphant_protocol::login::Address;
use mphant_protocol::{DeviceKind, PROTOCOL_VERSION};
use tokio::time::timeout;

use crate::terminals::{unix_now, unix_seconds};
use crate::transcript::{self, Reference};
use crate::{Hub, agents, circle, devices, files};

/// The most characters kept of one trouble.
const MAX_WHAT: usize = 300;

/// What went wrong lately, the oldest first.
#[derive(Default)]
pub(crate) struct Troubles(Mutex<VecDeque<Trouble>>);

impl Troubles {
    /// Keeps that `what` happened, in the place of the same before.
    pub fn note(&self, kind: TroubleKind, session: Option<&str>, what: impl Display) {
        let what: String = what.to_string().chars().take(MAX_WHAT).collect();
        let mut troubles = self.0.lock().expect("troubles lock");
        let same = troubles.iter().position(|known| {
            known.kind == kind && known.session.as_deref() == session && known.what == what
        });
        let before = same.and_then(|at| troubles.remove(at));
        if troubles.len() == MAX_TROUBLES {
            troubles.pop_front();
        }
        troubles.push_back(Trouble {
            kind,
            at: unix_now(),
            times: before.map_or(0, |before| before.times).saturating_add(1),
            session: session.map(str::to_owned),
            what,
        });
    }

    /// Keeps what went wrong with a connection from `from`. Its port says
    /// nothing, and is another one each time.
    pub fn connection(&self, from: SocketAddr, what: impl Display) {
        let ip = from.ip();
        let what = if ip.is_loopback() {
            format!("from this machine: {what}")
        } else {
            format!("from {ip}: {what}")
        };
        self.note(TroubleKind::Connection, None, what);
    }

    pub(crate) fn latest(&self) -> Vec<Trouble> {
        let troubles = self.0.lock().expect("troubles lock");
        troubles.iter().rev().cloned().collect()
    }
}

impl Hub {
    pub(crate) async fn diagnostics(self: &Arc<Self>) -> Result<Diagnostics> {
        /// How long the process that holds the terminals has to answer.
        const HOST: Duration = Duration::from_secs(2);
        let host = timeout(HOST, mphant_term::running(&self.config.home)).await;
        let host = host.ok().and_then(|running| running.ok()?);
        self.aside(move |hub| Ok(hub.report(host.map(|host| host.pid))))
            .await
    }

    fn report(&self, terminals_pid: Option<u32>) -> Diagnostics {
        let (sessions, terminals_problem) = self.terminals.report();
        let sessions = sessions.into_iter();
        let pid = std::process::id();
        // One that cannot be read refuses every device, which is a trouble.
        let paired = devices::paired(&self.config.home).unwrap_or_default();
        let mut report = Diagnostics {
            machine: self.config.machine.clone(),
            system: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            protocol: PROTOCOL_VERSION,
            now: unix_now(),
            started_at: self.started_at,
            pid,
            memory: agents::memory(pid),
            terminals_pid,
            terminals_problem,
            addresses: self.addresses(),
            paired: paired.peers.len() as u32,
            members: self.members(),
            connections: self.connections(),
            sessions: sessions
                .map(|(mut session, reference)| {
                    if let Some(reference) = reference {
                        self.look_up(&mut session, &reference);
                    }
                    session
                })
                .collect(),
            troubles: self.troubles.latest(),
        };
        let user = files::home();
        // The system has folders by their real paths, which may be longer.
        let homes = [user.canonicalize().ok(), Some(user)];
        let homes: Vec<PathBuf> = homes.into_iter().flatten().collect();
        for text in texts(&mut report) {
            for home in &homes {
                *text = without_home(text, &home.to_string_lossy());
            }
        }
        report
    }

    /// Where other machines find the hub, while its port for them is open.
    fn addresses(&self) -> Vec<String> {
        let address = self.peer.address();
        let Some(Address { port, name, ips }) = &*address.borrow() else {
            return Vec::new();
        };
        let ips = ips.iter().map(|ip| SocketAddr::new(*ip, *port).to_string());
        let name = name.as_ref().map(|name| format!("{name}:{port}"));
        ips.chain(name).collect()
    }

    /// The user's devices, by name.
    fn members(&self) -> Vec<MemberReport> {
        let book = self.circle.borrow().clone();
        let paired = devices::list(&self.config.home).unwrap_or_default();
        let logins: Vec<_> = paired.iter().filter_map(devices::Device::login).collect();
        let own = Some(Fingerprint(self.fingerprint));
        let mut members: Vec<MemberReport> = book
            .members()
            .map(|card| MemberReport {
                let_in_by: circle::let_in_by(&book, &card),
                paired: logins.contains(&card.login) || card.hub == own,
                name: card.name,
                kind: card.kind,
            })
            .collect();
        members.sort_by(|a, b| a.name.cmp(&b.name));
        members
    }

    /// Adds what is there of the session's conversation.
    fn look_up(&self, session: &mut SessionReport, reference: &Reference) {
        let Some(conversation) = &mut session.conversation else {
            return;
        };
        let file = transcript::file(reference, &self.config.transcripts);
        let about = file.and_then(|file| file.metadata().ok());
        if let Some(about) = about {
            conversation.bytes = Some(about.len());
            let written = about.modified().ok();
            conversation.written_at = written.map(unix_seconds);
        }
        let followers = self.followers.lock().expect("followers lock");
        let followed = followers.get(&session.id).and_then(Weak::upgrade);
        drop(followers);
        conversation.problem = followed.and_then(|followed| followed.complaint());
    }

    fn connections(&self) -> Vec<ConnectionReport> {
        // By the names the devices have by now.
        let devices = devices::list(&self.config.home).unwrap_or_default();
        let connected = self.connected.lock().expect("connected lock");
        let mut connections: Vec<ConnectionReport> = connected
            .iter()
            .flat_map(|(digest, of)| {
                let device = devices.iter().find(|one| one.token_sha256 == *digest);
                let device = device.unwrap_or(&self.own);
                of.connections.iter().map(|one| {
                    // Nothing but a computer is this machine.
                    let elsewhere = device.kind != DeviceKind::Computer;
                    let (way, address) = one.way(elsewhere);
                    ConnectionReport {
                        device: device.name.clone(),
                        kind: device.kind,
                        control: device.control,
                        way,
                        address,
                        since: one.since,
                        version: one.version.clone(),
                    }
                })
            })
            .collect();
        connections.sort_by(|a, b| (a.since, &a.device).cmp(&(b.since, &b.device)));
        connections
    }
}

/// What of a report may have a path in it.
fn texts(report: &mut Diagnostics) -> impl Iterator<Item = &mut String> {
    let sessions = report.sessions.iter_mut().flat_map(|session| {
        let conversation = session.conversation.as_mut();
        let problem = conversation.and_then(|conversation| conversation.problem.as_mut());
        session.cwd.iter_mut().chain(problem)
    });
    let troubles = report.troubles.iter_mut().map(|trouble| &mut trouble.what);
    let problem = report.terminals_problem.iter_mut();
    sessions.chain(troubles).chain(problem)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_trouble_is_kept_once_with_how_often_it_came() {
        let troubles = Troubles::default();
        let from = |port| SocketAddr::from(([192, 168, 1, 9], port));
        troubles.connection(from(1000), "refused");
        troubles.note(TroubleKind::Transcript, Some("3"), "refused");
        troubles.connection(from(2000), "refused");
        let kept: Vec<_> = troubles
            .latest()
            .into_iter()
            .map(|trouble| (trouble.what, trouble.times))
            .collect();
        let once = |what: &str, times| (what.to_owned(), times);
        assert_eq!(
            kept,
            [once("from 192.168.1.9: refused", 2), once("refused", 1)]
        );
    }

    #[test]
    fn only_the_latest_troubles_are_kept() {
        let troubles = Troubles::default();
        for number in 0..MAX_TROUBLES + 5 {
            troubles.note(TroubleKind::Reach, None, number);
        }
        let kept = troubles.latest();
        assert_eq!(kept.len(), MAX_TROUBLES);
        assert_eq!(kept[0].what, (MAX_TROUBLES + 4).to_string());
        assert_eq!(kept.last().unwrap().what, "5");
    }
}
