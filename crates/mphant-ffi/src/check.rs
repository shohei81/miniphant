//! How a hub is reached, and what may be in the way.

use std::convert::Infallible;
use std::sync::Arc;

use mphant_client::check::{Checked, Hint, Miss};

use crate::background;
use crate::device::{Device, login as read};
use crate::hub::HubError;

/// How a hub is reached right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Route {
    /// It runs on this computer.
    Local,
    /// From one machine to the other: directly, or through a relay while
    /// there is no direct way. The relay carries what it cannot read.
    Peer { relayed: bool },
    /// Through an SSH connection to the hub's machine.
    Ssh,
}

impl From<mphant_client::Route> for Route {
    fn from(route: mphant_client::Route) -> Self {
        match route {
            mphant_client::Route::Local => Self::Local,
            mphant_client::Route::Peer { relayed } => Self::Peer { relayed },
            #[cfg(any(feature = "desktop", feature = "mobile"))]
            mphant_client::Route::Ssh => Self::Ssh,
        }
    }
}

/// What a connection check found ([`check_connection`]).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ConnectionCheck {
    /// The paired hub welcomed this device: the certificate was the one it
    /// was paired with.
    Reached {
        route: Route,
        /// May type and start sessions; otherwise read-only.
        control: bool,
    },
    /// The hub was not reached.
    Unreached {
        /// What to check, most likely first.
        hints: Vec<CheckHint>,
        /// Nothing but the network both machines are on leads there now, as
        /// no relay does. On systems that ask the user whether an app may use
        /// the local network, that may be what is in the way.
        only_direct: bool,
        /// The error as it was.
        detail: String,
    },
}

/// What is worth checking after a failed connection check. None of them
/// is "trust another certificate".
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CheckHint {
    /// The hub no longer knows this device: it was removed from the devices
    /// there. It has to be paired again.
    Revoked,
    /// Miniphant on the hub's machine is too old for this version: update it
    /// there.
    Outdated,
    /// Something other than the paired hub answers; it was trusted with
    /// nothing.
    OtherHub,
    /// The machine may be asleep or off, or its hub not running.
    HubAwake,
    /// The hub uses no relay, so it is reached only from its own network, or
    /// wherever a direct way leads to it.
    NoRelay,
    /// This device may have no connection to the internet, or a network that
    /// lets nothing of this kind out.
    Offline,
    /// The user's own relay may be down, or this network may not reach it.
    RelayReachable,
    /// The user's own relay does not take the token it was given: it was
    /// changed on the relay, or on the hub's machine.
    NotAdmitted,
}

impl From<Hint> for CheckHint {
    fn from(hint: Hint) -> Self {
        match hint {
            Hint::Revoked => Self::Revoked,
            Hint::Outdated => Self::Outdated,
            Hint::OtherHub => Self::OtherHub,
            Hint::HubAwake => Self::HubAwake,
            Hint::NoRelay => Self::NoRelay,
            Hint::Offline => Self::Offline,
            Hint::RelayReachable => Self::RelayReachable,
            Hint::NotAdmitted => Self::NotAdmitted,
        }
    }
}

/// Connects once to the hub of `login`, from whatever network the device is
/// on, the way [`crate::Hub::connect`] would, and says how it went.
/// Independent of any [`crate::Hub`]: call [`crate::Hub::reconnect`] after a
/// success, so that a connection waiting to retry does so at once.
#[uniffi::export]
pub async fn check_connection(
    login: String,
    device: Arc<Device>,
) -> Result<ConnectionCheck, HubError> {
    let login = read(&login)?;
    let device = device.0.clone();
    let checked = background(async move {
        Ok::<_, Infallible>(mphant_client::Connection::check(&login, Some(&device)).await)
    });
    let Ok(checked) = checked.await;
    Ok(match checked {
        Checked::Reached { route, control } => ConnectionCheck::Reached {
            route: route.into(),
            control,
        },
        Checked::Unreached(unreached) => ConnectionCheck::Unreached {
            hints: unreached.hints().into_iter().map(Into::into).collect(),
            only_direct: !unreached.local
                && match unreached.miss {
                    Miss::NoHub => unreached.relay.is_none(),
                    Miss::NoRelay => true,
                    _ => false,
                },
            detail: unreached.detail,
        },
    })
}
