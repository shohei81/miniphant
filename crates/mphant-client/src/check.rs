//! Checking that a paired device reaches its hub, from whatever network it
//! is on: one connection attempt as the client makes it, reported as the
//! route it took and the access the hub granted, or as what was in the way
//! and what is worth checking because of it.
//!
//! A hub reached is the paired hub: the session is pinned to its
//! certificate on every route. Nothing here suggests trusting another
//! certificate; a revoked device is told so, and where.

use mphant_protocol::login::{Login, Reach};

use crate::{Error, Route};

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
    /// What to check, most likely first. What the hub itself said stands
    /// alone.
    pub hints: Vec<Hint>,
    /// The error as it was, for whoever wants the detail.
    pub detail: String,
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
    /// The machine was on Tailscale when this device last heard from it: away
    /// from its network, Tailscale has to be on there and here.
    TailscaleOn,
    /// The machine was not on Tailscale when this device last heard from it:
    /// it is reached on its own network only.
    SameNetwork,
}

impl Unreached {
    pub(crate) fn new(login: &Login, error: &Error) -> Self {
        let hints = match (error, &login.reach) {
            (Error::Rejected, _) => vec![Hint::Revoked],
            (Error::Outdated, _) => vec![Hint::Outdated],
            (Error::Untrusted(_), _) => vec![Hint::OtherHub],
            (_, Reach::Local(_)) => vec![Hint::HubAwake],
            (_, Reach::Peer(address)) if address.on_tailscale() => {
                vec![Hint::HubAwake, Hint::TailscaleOn]
            }
            (_, Reach::Peer(_)) => vec![Hint::HubAwake, Hint::SameNetwork],
        };
        Self {
            hints,
            detail: match error {
                Error::Unreachable(e) => e.clone(),
                other => other.to_string(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use mphant_protocol::login::Address;

    use super::*;

    fn hints(reach: Reach, error: Error) -> Vec<Hint> {
        let login = Login {
            reach,
            fingerprint: [2; 32],
            secret: [3; 32],
        };
        Unreached::new(&login, &error).hints
    }

    fn at(ip: &str) -> Reach {
        Reach::Peer(Address {
            port: 4748,
            name: None,
            ips: vec![ip.parse().unwrap()],
        })
    }

    #[test]
    fn a_silent_hub_may_sleep_or_be_on_another_network() {
        let silent = || Error::Unreachable("timed out".into());
        let home = hints(at("192.168.1.20"), silent());
        assert_eq!(home, [Hint::HubAwake, Hint::SameNetwork]);
        let anywhere = hints(at("100.101.102.103"), silent());
        assert_eq!(anywhere, [Hint::HubAwake, Hint::TailscaleOn]);
        let here = hints(Reach::Local("127.0.0.1:4747".parse().unwrap()), silent());
        assert_eq!(here, [Hint::HubAwake]);
    }

    #[test]
    fn what_the_hub_said_stands_alone() {
        let home = || at("192.168.1.20");
        assert_eq!(hints(home(), Error::Rejected), [Hint::Revoked]);
        assert_eq!(hints(home(), Error::Outdated), [Hint::Outdated]);
        let other = Error::Untrusted("another certificate".into());
        assert_eq!(hints(home(), other), [Hint::OtherHub]);
    }
}
