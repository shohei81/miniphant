//! How a hub is reached, and what may be in the way.

use std::convert::Infallible;
use std::sync::Arc;

use mphant_client::check::{Checked, Hint, Unreached};

use crate::background;
use crate::device::{Device, login as read};
use crate::hub::HubError;

/// How a hub is reached right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Route {
    /// It runs on this computer.
    Local,
    /// It runs on another machine: on the network this one is on, or over
    /// Tailscale.
    Peer { tailscale: bool },
    /// Through an SSH connection to the hub's machine.
    Ssh,
}

impl From<mphant_client::Route> for Route {
    fn from(route: mphant_client::Route) -> Self {
        match route {
            mphant_client::Route::Local => Self::Local,
            mphant_client::Route::Peer { tailscale } => Self::Peer { tailscale },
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
    /// The machine was on Tailscale when this device last heard from it: away
    /// from its network, Tailscale has to be on there and here. On systems that
    /// ask the user whether an app may use the local network, that may be in
    /// the way at home.
    TailscaleOn,
    /// The machine was not on Tailscale when this device last heard from it: it
    /// is reached on its own network only, which the system may keep the app
    /// from as above.
    SameNetwork,
}

impl From<Hint> for CheckHint {
    fn from(hint: Hint) -> Self {
        match hint {
            Hint::Revoked => Self::Revoked,
            Hint::Outdated => Self::Outdated,
            Hint::OtherHub => Self::OtherHub,
            Hint::HubAwake => Self::HubAwake,
            Hint::TailscaleOn => Self::TailscaleOn,
            Hint::SameNetwork => Self::SameNetwork,
        }
    }
}

/// Whether the hub of `login` is reached over Tailscale from here, and so from
/// anywhere: connects once that way alone, also at home, with which the hub
/// knows it, too. For the guide that sets it up, while its other steps are done.
#[uniffi::export]
pub async fn reaches_from_anywhere(login: String, device: Arc<Device>) -> bool {
    let Ok(login) = read(&login) else {
        return false;
    };
    let device = device.0.clone();
    let Ok(reaches) = background(async move {
        Ok::<_, Infallible>(mphant_client::Connection::reaches_from_anywhere(&login, &device).await)
    })
    .await;
    reaches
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
        Checked::Unreached(Unreached { hints, detail }) => ConnectionCheck::Unreached {
            hints: hints.into_iter().map(Into::into).collect(),
            detail,
        },
    })
}
