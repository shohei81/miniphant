//! Checking that a paired device reaches its hub, from whatever network it
//! is on: one connection attempt as the client makes it, reported as the
//! route it took and the access the hub granted, or as what was in the way
//! and what is worth checking because of it.
//!
//! A hub reached is the paired hub: the session is pinned to its
//! certificate on every route. Nothing here suggests trusting another
//! certificate; a revoked device is told so, and where.

use std::time::Duration;

use mphant_protocol::login::{Login, Reach, RelayAt};

use crate::peer::RelayTrouble;
use crate::{Error, Route};

/// How long a check waits for a way that goes through no relay.
pub(crate) const SETTLE: Duration = Duration::from_secs(3);

/// What one connection attempt found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Checked {
    /// The paired hub welcomed this device.
    Reached {
        route: Route,
        /// Whether the device may type and start sessions; otherwise it is
        /// read-only.
        control: bool,
    },
    Unreached(Unreached),
}

/// What was in the way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unreached {
    pub miss: Miss,
    /// The relay the hub is reached through where there is no direct way;
    /// none without one.
    pub relay: Option<RelayAt>,
    /// The hub is on this machine.
    pub local: bool,
    /// The error as it was, for whoever wants the detail.
    pub detail: String,
}

/// Why the hub was not reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Miss {
    /// It did not answer, though its relay, if it has one, works.
    NoHub,
    /// Neither it nor its relay answered.
    NoRelay,
    /// The relay did not let this device in: it wants another token.
    RelayRefused,
    /// Something answered with another certificate than the pinned one.
    /// Nothing was sent to it.
    OtherHub,
    /// The hub does not know this device any more.
    Revoked,
    /// The hub answered, but is too old for this version.
    Outdated,
}

/// What is worth checking after a failed attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hint {
    /// The hub no longer knows this device: it was removed in the list of
    /// devices there (or with `mphd revoke`).
    Revoked,
    /// Miniphant on the hub's machine is too old for this version: update it
    /// there.
    Outdated,
    /// Something other than the paired hub answers; it was not trusted with
    /// anything.
    OtherHub,
    /// The machine may be asleep or off, or its hub not running.
    HubAwake,
    /// The hub uses no relay, so it is reached only where a direct way leads
    /// to it, as on its own network.
    NoRelay,
    /// This device may have no connection to the internet, or a network that
    /// lets nothing of this kind out.
    Offline,
    /// The user's own relay may be down, or this network may not reach it.
    RelayReachable,
    /// The user's own relay does not take the token it was given.
    NotAdmitted,
}

impl Unreached {
    pub(crate) fn new(login: &Login, error: &Error, trouble: Option<RelayTrouble>) -> Self {
        let (local, relay) = match &login.reach {
            Reach::Local(_) => (true, None),
            Reach::Peer { relay, .. } => (false, relay.clone()),
        };
        let miss = match (error, trouble.filter(|_| relay.is_some())) {
            (Error::Rejected, _) => Miss::Revoked,
            (Error::Outdated, _) => Miss::Outdated,
            (Error::Untrusted(_), _) => Miss::OtherHub,
            (_, Some(RelayTrouble::Refused(_))) => Miss::RelayRefused,
            (_, Some(RelayTrouble::Unreachable)) => Miss::NoRelay,
            (_, None) => Miss::NoHub,
        };
        Self {
            miss,
            relay,
            local,
            detail: match error {
                Error::Unreachable(e) => e.clone(),
                other => other.to_string(),
            },
        }
    }

    /// What to check, most likely first. What the hub itself said stands
    /// alone.
    pub fn hints(&self) -> Vec<Hint> {
        match (self.miss, &self.relay) {
            (Miss::Revoked, _) => vec![Hint::Revoked],
            (Miss::Outdated, _) => vec![Hint::Outdated],
            (Miss::OtherHub, _) => vec![Hint::OtherHub],
            (Miss::RelayRefused, _) => vec![Hint::NotAdmitted],
            (Miss::NoRelay, Some(RelayAt::Own { .. })) => {
                vec![Hint::RelayReachable, Hint::HubAwake]
            }
            (Miss::NoRelay, _) => vec![Hint::Offline, Hint::HubAwake],
            (Miss::NoHub, None) if !self.local => vec![Hint::HubAwake, Hint::NoRelay],
            (Miss::NoHub, _) => vec![Hint::HubAwake],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hints(relay: Option<RelayAt>, error: Error, trouble: Option<RelayTrouble>) -> Vec<Hint> {
        let login = Login {
            reach: Reach::Peer {
                id: [1; 32],
                relay,
                addrs: Vec::new(),
            },
            fingerprint: [2; 32],
            secret: [3; 32],
        };
        Unreached::new(&login, &error, trouble).hints()
    }

    fn silent() -> Error {
        Error::Unreachable("timed out".into())
    }

    const PUBLIC: Option<RelayAt> = Some(RelayAt::Public { near: None });

    fn own() -> Option<RelayAt> {
        Some(RelayAt::Own {
            url: "https://relay.example".into(),
            token: None,
        })
    }

    #[test]
    fn a_silent_hub_may_sleep_and_without_a_relay_be_out_of_reach() {
        assert_eq!(hints(PUBLIC, silent(), None), [Hint::HubAwake]);
        assert_eq!(hints(None, silent(), None), [Hint::HubAwake, Hint::NoRelay]);
        // What a relay of another machine does says nothing about this one.
        assert_eq!(
            hints(None, silent(), Some(RelayTrouble::Unreachable)),
            [Hint::HubAwake, Hint::NoRelay]
        );
        let local = Login {
            reach: Reach::Local("127.0.0.1:4747".parse().unwrap()),
            fingerprint: [2; 32],
            secret: [3; 32],
        };
        let here = Unreached::new(&local, &silent(), None);
        assert_eq!(here.hints(), [Hint::HubAwake]);
    }

    #[test]
    fn a_relay_that_does_not_answer_is_the_users_or_the_whole_internet() {
        let down = || Some(RelayTrouble::Unreachable);
        assert_eq!(
            hints(PUBLIC, silent(), down()),
            [Hint::Offline, Hint::HubAwake]
        );
        assert_eq!(
            hints(own(), silent(), down()),
            [Hint::RelayReachable, Hint::HubAwake]
        );
        let refused = Some(RelayTrouble::Refused("bad token".into()));
        assert_eq!(hints(own(), silent(), refused), [Hint::NotAdmitted]);
    }

    #[test]
    fn what_the_hub_said_stands_alone_whatever_the_relay_does() {
        let down = || Some(RelayTrouble::Unreachable);
        assert_eq!(hints(PUBLIC, Error::Rejected, down()), [Hint::Revoked]);
        assert_eq!(hints(PUBLIC, Error::Outdated, down()), [Hint::Outdated]);
        let other = Error::Untrusted("another certificate".into());
        assert_eq!(hints(PUBLIC, other, None), [Hint::OtherHub]);
    }
}
