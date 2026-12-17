//! Checking that a paired device reaches its hub, from whatever network it
//! is on: one connection attempt as the client makes it, reported as the
//! route it took and the access the hub granted, or as what each route ran
//! into and what is worth checking because of it.
//!
//! A hub reached is the paired hub: the session is pinned to the
//! certificate in the pairing link on either route. Nothing here suggests
//! pairing again or trusting another certificate; a revoked device is told
//! so, and where.

use crate::Route;

/// What one connection attempt found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Checked {
    /// The paired hub welcomed this device.
    Reached {
        route: Route,
        /// Whether the device may send prompts and keys; otherwise it is
        /// read-only.
        control: bool,
    },
    Unreached(Unreached),
}

/// What kept each route from the hub.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unreached {
    /// `None` for a link without an address.
    pub direct: Option<Miss>,
    /// `None` for a link without a relay, or when the hub already refused
    /// the device on the direct route.
    pub relay: Option<Miss>,
    /// The errors as they were, for whoever wants the detail.
    pub detail: String,
}

/// Why one route did not reach the hub.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Miss {
    /// The hub did not answer: nothing at its address, or no session
    /// through a relay that did let the device in.
    NoHub,
    /// The relay could not be reached at all.
    NoRelay,
    /// The relay answered this HTTP status instead of a pipe to the hub:
    /// 503 when the hub is not connected to it, 403 when it does not admit
    /// the device, 429 over a limit.
    RelayRefused(u16),
    /// Something answered at the address with another certificate than
    /// the pinned one. Nothing was sent to it.
    OtherHub,
    /// The hub refused the device's secret: it was revoked.
    Revoked,
}

/// What is worth checking after a failed attempt, most likely first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hint {
    /// The hub no longer knows this device: it was revoked in the hub's
    /// Settings › Devices (or with `mphd revoke`).
    Revoked,
    /// Something other than the paired hub answers at the address; it was
    /// not trusted with anything.
    OtherHub,
    /// The machine may be asleep or off, or its hub not running.
    HubAwake,
    /// No relay is set, so away from the hub's network nothing leads to it.
    NoRelay,
    /// The relay's host may be wrong, the relay down, or this network may
    /// not reach it.
    RelayReachable,
    /// The relay is up but the hub is not connected to it: the hub may not
    /// have this relay set.
    HubOnRelay,
    /// The relay does not let this device through to the hub: check it is
    /// still listed in the hub's Settings › Devices.
    NotAdmitted,
    /// The relay's limits are reached for now.
    RelayBusy,
}

impl Unreached {
    /// What to check, most likely first, each once. A revoked device is
    /// told only that.
    pub fn hints(&self) -> Vec<Hint> {
        if self.direct == Some(Miss::Revoked) || self.relay == Some(Miss::Revoked) {
            return vec![Hint::Revoked];
        }
        let mut hints = Vec::new();
        match self.direct {
            Some(Miss::OtherHub) => hints.push(Hint::OtherHub),
            Some(_) => hints.push(Hint::HubAwake),
            None => {}
        }
        match self.relay {
            None => hints.push(Hint::NoRelay),
            Some(Miss::NoRelay) => hints.push(Hint::RelayReachable),
            Some(Miss::RelayRefused(503)) => hints.extend([Hint::HubAwake, Hint::HubOnRelay]),
            Some(Miss::RelayRefused(403)) => hints.push(Hint::NotAdmitted),
            Some(Miss::RelayRefused(429)) => hints.push(Hint::RelayBusy),
            Some(Miss::RelayRefused(_)) => hints.push(Hint::RelayReachable),
            Some(_) => hints.push(Hint::HubAwake),
        }
        // A hint both routes give comes out next to itself.
        hints.dedup();
        hints
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hints(direct: Option<Miss>, relay: Option<Miss>) -> Vec<Hint> {
        Unreached {
            direct,
            relay,
            detail: String::new(),
        }
        .hints()
    }

    #[test]
    fn an_address_that_does_not_answer_without_a_relay_names_the_hub_and_the_missing_relay() {
        assert_eq!(
            hints(Some(Miss::NoHub), None),
            [Hint::HubAwake, Hint::NoRelay]
        );
    }

    #[test]
    fn a_relay_that_is_down_is_named_after_the_hub() {
        assert_eq!(
            hints(Some(Miss::NoHub), Some(Miss::NoRelay)),
            [Hint::HubAwake, Hint::RelayReachable]
        );
        assert_eq!(hints(None, Some(Miss::NoRelay)), [Hint::RelayReachable]);
    }

    #[test]
    fn a_hub_missing_from_its_relay_is_asleep_or_not_set_up_for_it() {
        assert_eq!(
            hints(Some(Miss::NoHub), Some(Miss::RelayRefused(503))),
            [Hint::HubAwake, Hint::HubOnRelay]
        );
    }

    #[test]
    fn the_relays_own_refusals_say_what_they_mean() {
        assert_eq!(
            hints(None, Some(Miss::RelayRefused(403))),
            [Hint::NotAdmitted]
        );
        assert_eq!(
            hints(None, Some(Miss::RelayRefused(429))),
            [Hint::RelayBusy]
        );
        assert_eq!(
            hints(None, Some(Miss::RelayRefused(502))),
            [Hint::RelayReachable]
        );
    }

    #[test]
    fn a_revoked_device_is_told_only_that() {
        assert_eq!(hints(Some(Miss::Revoked), None), [Hint::Revoked]);
        assert_eq!(
            hints(Some(Miss::NoHub), Some(Miss::Revoked)),
            [Hint::Revoked]
        );
    }

    #[test]
    fn another_certificate_at_the_address_is_named_and_the_relay_still_judged() {
        assert_eq!(
            hints(Some(Miss::OtherHub), Some(Miss::NoRelay)),
            [Hint::OtherHub, Hint::RelayReachable]
        );
    }
}
