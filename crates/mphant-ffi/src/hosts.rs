//! Machines a computer reaches through its own `ssh`, with the user's
//! configuration, keys and agent: see `mphant_client::hosts`.
//!
//! How an app adds one: [`ssh_add`] with a name of [`ssh_hosts`] or one the
//! user typed. When it ends with [`HostError::NeedsPerson`], the app runs the
//! command in a terminal window and calls again once it ended well; with
//! [`HostError::NoHub`] it asks, runs `install` there and calls again. It
//! keeps the login and the host's name, and connects with
//! [`Hub::connect_host`] from then on.

use std::convert::Infallible;
use std::fmt;
use std::sync::Arc;

use mphant_client::hosts::{self, Host};
use mphant_client::{Client, Connection, KeepAlive};
use mphant_protocol::login::Login;

use crate::desk::DeskSshHost;
use crate::device::Device;
use crate::hub::{Hub, HubError, HubObserver};
use crate::join::{SshJoinListener, SshJoined, steps};
use crate::{background, device, words};

/// Why a machine, or the hub on it, was not reached through `ssh`. Branch on
/// the variant; the `Display` text is English.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum HostError {
    /// Not the name of a host.
    NotAHost,
    /// `ssh` has something to ask: a password, a passphrase, whether a host
    /// key is right. Run `command` in a terminal window ([`shell_line`]), and
    /// try again once it ended with 0.
    NeedsPerson { command: Vec<String> },
    /// The machine shows another host key than the one `ssh` knows it by: it
    /// was set up anew, or something else answers in its place. What to do,
    /// `ssh` says in a terminal.
    HostKeyChanged,
    /// The machine hung up as `ssh` signed in: mostly it lets in some users
    /// only, as a Mac does with *Remote Login*.
    HungUp,
    /// Miniphant is not installed there. Ask; `install`, run in a terminal
    /// window, puts it there.
    NoHub { install: Vec<String> },
    /// Miniphant there is too old for this version: update it there.
    HubTooOld,
    /// The machine was reached, but its hub does not run. [`ssh_add`] starts
    /// it.
    HubStopped,
    /// The machine's SSH server forwards no connections (`AllowTcpForwarding`
    /// in its `sshd_config`), so its hub is out of reach.
    ForwardingOff,
    /// The hub does not know the login any more, or is another one than it
    /// was: [`ssh_add`] gets a new one.
    JoinAgain,
    /// The machine could not do what it was asked; `reason` is a sentence it
    /// said, in English.
    Failed { reason: String },
    /// The machine did not answer; `reason` is what `ssh` said.
    Unreachable { reason: String },
}

impl From<hosts::HostError> for HostError {
    fn from(error: hosts::HostError) -> Self {
        use hosts::HostError as E;
        match error {
            E::Invalid => Self::NotAHost,
            E::NeedsPerson { command } => Self::NeedsPerson { command },
            E::HostKeyChanged => Self::HostKeyChanged,
            E::HungUp => Self::HungUp,
            E::NoHub { install } => Self::NoHub { install },
            E::HubTooOld => Self::HubTooOld,
            E::HubStopped => Self::HubStopped,
            E::ForwardingOff => Self::ForwardingOff,
            E::Failed(said) => Self::Failed {
                reason: words::explain_failure(said),
            },
            E::Unreachable(said) => Self::Unreachable {
                reason: words::error(&mphant_client::Error::Unreachable(said)),
            },
        }
    }
}

impl From<mphant_client::Error> for HostError {
    fn from(error: mphant_client::Error) -> Self {
        use mphant_client::Error as E;
        match error {
            E::Host(error) => error.into(),
            E::Outdated => Self::HubTooOld,
            E::Rejected | E::Untrusted(_) => Self::JoinAgain,
            other => Self::Unreachable {
                reason: words::error(&other),
            },
        }
    }
}

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use hosts::HostError as E;
        match self {
            Self::NotAHost => E::Invalid.fmt(f),
            Self::NeedsPerson { .. } => {
                let command = Vec::new();
                E::NeedsPerson { command }.fmt(f)
            }
            Self::HostKeyChanged => E::HostKeyChanged.fmt(f),
            Self::HungUp => E::HungUp.fmt(f),
            Self::NoHub { .. } => {
                let install = Vec::new();
                E::NoHub { install }.fmt(f)
            }
            Self::HubTooOld => E::HubTooOld.fmt(f),
            Self::HubStopped => E::HubStopped.fmt(f),
            Self::ForwardingOff => E::ForwardingOff.fmt(f),
            Self::JoinAgain => f.write_str("the hub does not know this device any more"),
            Self::Failed { reason } => f.write_str(reason),
            Self::Unreachable { reason } => write!(f, "cannot reach the machine: {reason}"),
        }
    }
}

impl std::error::Error for HostError {}

/// The hosts the user's SSH configuration names, in its order, for
/// [`crate::Desk::set_ssh_hosts`]. Reads files: call it off the main thread.
#[uniffi::export]
pub fn ssh_hosts() -> Vec<DeskSshHost> {
    hosts::ssh_hosts()
        .into_iter()
        .map(|host| DeskSshHost {
            detail: match (host.user, host.address) {
                (Some(user), Some(address)) => format!("{user}@{address}"),
                (Some(user), None) => format!("{user}@"),
                (None, address) => address.unwrap_or_default(),
            },
            name: host.name,
        })
        .collect()
}

/// The address or name this computer itself connects to on the way to `host`,
/// as `ssh` reads its configuration: the machine's own, or that of the first
/// one it goes through. None when a command of the user's leads there.
#[uniffi::export]
pub async fn ssh_first_hop(host: String) -> Option<String> {
    let found = background(async move { Ok::<_, Infallible>(hosts::first_hop(&host).await) });
    let Ok(found) = found.await;
    found
}

/// `command` as one line for a shell.
#[uniffi::export]
pub fn shell_line(command: Vec<String>) -> String {
    hosts::command_line(&command)
}

/// Signs in to `host`, a name of [`ssh_hosts`] or what the user would type
/// after `ssh`, without asking him anything, has the machine start its hub
/// unless it runs, and gets a login for `device` there, in place of the one an
/// earlier call got.
#[uniffi::export]
pub async fn ssh_add(
    host: String,
    device: String,
    listener: Arc<dyn SshJoinListener>,
) -> Result<SshJoined, HostError> {
    background(async move { hosts::ssh_add(&host, &device, &steps(listener)).await })
        .await
        .map(Into::into)
        .map_err(Into::into)
}

/// Connects once to the hub of `login` as [`Hub::connect_host`] does, and says
/// whether this device may type and start sessions there, or what is in the
/// way.
#[uniffi::export]
pub async fn host_check(login: String, host: String) -> Result<bool, HostError> {
    let login: Login = login.parse().map_err(|_| HostError::JoinAgain)?;
    let host = Host::new(&host)?;
    background(async move {
        let hub = Connection::connect_host(&host, &login).await?;
        Ok::<_, HostError>(hub.control())
    })
    .await
}

#[uniffi::export]
impl Hub {
    /// Like [`Hub::connect`], through the system's `ssh` to `host`: `login` is
    /// what [`ssh_add`] gave. While `ssh` has something to ask, the status is
    /// [`crate::Status::NeedsPerson`].
    #[uniffi::constructor]
    pub fn connect_host(
        login: String,
        host: String,
        device: Arc<Device>,
        observer: Arc<dyn HubObserver>,
    ) -> Result<Arc<Self>, HubError> {
        let login = device::login(&login)?;
        let host = Host::new(&host).map_err(|e| HubError::Refused(e.to_string().into()))?;
        let (host, device) = (Arc::new(host), device.0.clone());
        Ok(Self::start(observer, |observer| {
            Client::start_host(login, host, Some(device), observer, KeepAlive::default())
        }))
    }
}
