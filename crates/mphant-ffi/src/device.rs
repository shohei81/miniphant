//! This device's own end of the way to other machines, and how it gets a
//! login there.
//!
//! An app makes one key ([`generate_device_key`]) the first time it runs,
//! keeps it in the platform's secure storage beside its logins, and makes one
//! [`Device`] with it when it starts. Every machine that let the device in
//! knows it by that key: without it the logins are worth nothing.

use std::convert::Infallible;
use std::fmt;
use std::sync::Arc;

use mphant_client::introduce::{self, Came};
use mphant_client::{DeviceKey, Error, LinkFrom, entry};
use mphant_protocol::login::{InvalidLink, Invitation, Login, Reach};
use mphant_protocol::{DeviceKind, Introduced, hex};

use crate::background;
use crate::hub::HubError;

/// A stored login, read.
pub(crate) fn login(login: &str) -> Result<Login, HubError> {
    login
        .parse()
        .map_err(|e: InvalidLink| HubError::InvalidLogin {
            message: e.to_string(),
        })
}

/// What a device is, for the picture and the words a list shows it with.
#[uniffi::remote(Enum)]
pub enum DeviceKind {
    Phone,
    Tablet,
    Computer,
}

/// Why a text is not the link it should be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Error)]
pub enum LinkError {
    /// No link of Miniphant's.
    Unknown,
    /// One from before machines found each other by themselves. It leads
    /// nowhere now: pair again, with a code the other machine shows after it
    /// was updated.
    Old,
    /// One of a later version: Miniphant has to be updated here.
    Newer,
    /// An invitation, where a login belongs.
    Invitation,
    /// The login of another device, where an invitation belongs.
    Login,
}

impl From<InvalidLink> for LinkError {
    fn from(error: InvalidLink) -> Self {
        match error {
            InvalidLink::Unknown => Self::Unknown,
            InvalidLink::Old => Self::Old,
            InvalidLink::Newer => Self::Newer,
            InvalidLink::Invitation => Self::Invitation,
            InvalidLink::Login => Self::Login,
        }
    }
}

impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown => InvalidLink::Unknown,
            Self::Old => InvalidLink::Old,
            Self::Newer => InvalidLink::Newer,
            Self::Invitation => InvalidLink::Invitation,
            Self::Login => InvalidLink::Login,
        }
        .fmt(f)
    }
}

impl std::error::Error for LinkError {}

/// Whether a scanned or pasted text is an invitation [`Device::enroll`]
/// takes, and to which machine: its [`Enrolled::machine_id`], the same as
/// [`login_machine_id`] gives for one the app has already.
#[uniffi::export]
pub fn invitation_machine_id(link: String) -> Result<String, LinkError> {
    let invitation: Invitation = link.parse().map_err(LinkError::from)?;
    Ok(hex::encode(&invitation.fingerprint))
}

/// What tells the machine of a stored login from every other, however it is
/// reached. A login from before machines found each other by themselves is
/// [`LinkError::Old`], unless its hub runs on this very computer.
#[uniffi::export]
pub fn login_machine_id(login: String) -> Result<String, LinkError> {
    let login: Login = login.parse().map_err(LinkError::from)?;
    Ok(hex::encode(&login.fingerprint))
}

/// Whether the login or invitation `new` leads to the same hub as `old`, what
/// an entry of the app keeps, a pairing link of an earlier version included.
/// Only then does a new login take that entry's place: by the hub's
/// certificate, never by a name, which any machine can give itself.
#[uniffi::export]
pub fn same_hub(old: String, new: String) -> bool {
    entry::same_hub(&old, &new)
}

/// The same as [`login_machine_id`], also for a login of an earlier version;
/// none for what cannot be read.
#[uniffi::export]
pub fn stored_machine_id(login: String) -> Option<String> {
    entry::hub_of(&login).map(|hub| hex::encode(&hub))
}

/// What to call a new entry whose machine calls itself `name`: with a number
/// behind it when one of `taken`, the names of the others, is the same.
#[uniffi::export]
pub fn free_machine_name(name: String, taken: Vec<String>) -> String {
    entry::free_name(&name, taken.iter().map(String::as_str))
}

/// Whether the login is for a hub on this computer, or for one reached over
/// SSH, which sees it so.
#[uniffi::export]
pub fn login_is_local(login: String) -> bool {
    login
        .parse()
        .is_ok_and(|login: Login| matches!(login.reach, Reach::Local(_)))
}

/// The key the machine of a login is known by on the local network
/// (`DeskNearby.peer` on computers), to leave out of the machines nearby those
/// the app has. None for a hub on this computer or reached over SSH.
#[uniffi::export]
pub fn login_peer(login: String) -> Option<String> {
    match login.parse::<Login>().ok()?.reach {
        Reach::Peer { id, .. } => Some(hex::encode(&id)),
        Reach::Local(_) => None,
    }
}

/// A relay's address as a person typed it, as the URL `mphd relay` takes, or
/// none when it is no such address.
#[uniffi::export]
pub fn relay_url(text: String) -> Option<String> {
    mphant_protocol::login::relay_url(&text)
}

/// Makes the key of this device, once in its life. A secret.
#[uniffi::export]
pub fn generate_device_key() -> Vec<u8> {
    DeviceKey::generate().to_bytes().to_vec()
}

/// What was stored is no key of [`generate_device_key`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Error)]
pub enum DeviceKeyError {
    NotAKey,
}

impl fmt::Display for DeviceKeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("this is no key of a device")
    }
}

impl std::error::Error for DeviceKeyError {}

/// Why a machine did not let this device in.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum EnrollError {
    /// The text is not an invitation; `link` says what it is.
    Link { link: LinkError },
    /// The invitation was used, or is out of date: show a new code there.
    Used,
    /// The machine did not answer: it may be asleep, or one of the two is
    /// offline.
    Unreachable { reason: String },
    /// Miniphant there is too old for this version: update it there.
    HubTooOld,
    /// Anything else; `reason` is a sentence in English.
    Failed { reason: String },
}

impl From<Error> for EnrollError {
    fn from(error: Error) -> Self {
        match error {
            Error::Used => Self::Used,
            Error::Outdated => Self::HubTooOld,
            Error::Unreachable(reason) | Error::Closed(reason) => Self::Unreachable { reason },
            other => Self::Failed {
                reason: other.to_string(),
            },
        }
    }
}

impl fmt::Display for EnrollError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Link { link } => link.fmt(f),
            Self::Used => Error::Used.fmt(f),
            Self::HubTooOld => Error::Outdated.fmt(f),
            Self::Unreachable { reason } => Error::Unreachable(reason.clone()).fmt(f),
            Self::Failed { reason } => f.write_str(reason),
        }
    }
}

impl std::error::Error for EnrollError {}

/// A machine that let this device in.
#[derive(Clone, uniffi::Record)]
pub struct Enrolled {
    /// For [`crate::Hub::connect`]. A credential: it belongs into the
    /// platform's secure storage.
    pub login: String,
    /// Tells the machine from every other. When the app has one with this id,
    /// the login takes the place of that one's.
    pub machine_id: String,
    /// What the machine is called.
    pub machine: String,
    /// What the machine calls this device: a name that was taken there has a
    /// number behind it.
    pub name: String,
    /// Whether this device may type and start sessions there.
    pub control: bool,
}

impl From<mphant_client::Enrolled> for Enrolled {
    fn from(enrolled: mphant_client::Enrolled) -> Self {
        Self {
            machine_id: hex::encode(&enrolled.login.fingerprint),
            login: enrolled.login.to_string(),
            machine: enrolled.machine,
            name: enrolled.name,
            control: enrolled.control,
        }
    }
}

/// What came of one of the machines this device was introduced to
/// ([`Device::enroll_with_all`]).
#[derive(Clone, uniffi::Enum)]
pub enum CameAlong {
    Enrolled {
        enrolled: Enrolled,
    },
    /// Not this one: it has to be paired by itself.
    Missed {
        machine: String,
        reason: EnrollError,
    },
}

/// This device's own end of the way to other machines. One for the whole app,
/// made when it starts, and handed to every [`crate::Hub`]. It opens nothing
/// until a machine is to be reached.
///
/// On a phone it sleeps with the app: [`sleep`](Self::sleep) when the app
/// goes to the background and does not keep its connections there,
/// [`wake`](Self::wake) when it is back. It has to hear of every change of
/// the network ([`network_changed`](Self::network_changed)).
#[derive(uniffi::Object)]
pub struct Device(pub(crate) Arc<mphant_client::Device>);

#[uniffi::export]
impl Device {
    /// With the key [`generate_device_key`] made.
    #[uniffi::constructor]
    pub fn new(key: Vec<u8>) -> Result<Arc<Self>, DeviceKeyError> {
        let key = <[u8; 32]>::try_from(key).map_err(|_| DeviceKeyError::NotAKey)?;
        let _runtime = crate::RUNTIME.enter();
        let key = DeviceKey::from_bytes(key);
        #[cfg(feature = "desktop")]
        if crate::nearby::port().is_some() {
            return Ok(Arc::new(Self(mphant_client::Device::on_this_machine(key))));
        }
        Ok(Arc::new(Self(mphant_client::Device::new(key))))
    }

    /// Says goodbye to every machine and closes everything. Connections wait,
    /// without trying, until [`wake`](Self::wake).
    pub fn sleep(&self) {
        let _runtime = crate::RUNTIME.enter();
        self.0.sleep();
    }

    /// Has every connection made again at once.
    pub fn wake(&self) {
        let _runtime = crate::RUNTIME.enter();
        self.0.wake();
    }

    /// The device came to another network, or its network came back:
    /// connections are looked after at once instead of when they are found
    /// dead. Calling it once too often does no harm.
    pub fn network_changed(&self) {
        let _runtime = crate::RUNTIME.enter();
        self.0.network_changed();
    }

    /// Says which hub runs on this computer, by its
    /// [`login_machine_id`], or that none does: when the app starts, and
    /// whenever that changes. Every machine this device is connected to hears
    /// it, and names it in its [`crate::devices::DeviceInfo::machine`].
    pub fn set_machine(&self, id: Option<String>) {
        self.0.set_machine(id);
    }

    /// Gets a login with an invitation: what a scanned code holds, or a link
    /// that was pasted or opened; for links other machines wrote there is
    /// [`enroll_with_all`](Self::enroll_with_all). `name` is what the machine is to call this
    /// device, e.g. `Shohei's iPhone`. An invitation works once.
    pub async fn enroll(
        &self,
        link: String,
        name: String,
        kind: DeviceKind,
    ) -> Result<Enrolled, EnrollError> {
        let invitation: Invitation = link.parse().map_err(|link: InvalidLink| {
            let link = link.into();
            EnrollError::Link { link }
        })?;
        let device = self.0.clone();
        background(async move {
            device
                .enroll(&invitation, LinkFrom::User, &name, kind)
                .await
        })
        .await
        .map(Into::into)
        .map_err(Into::into)
    }

    /// Enrolls with every machine this device was introduced to
    /// ([`crate::HubObserver::introduced`], or the one of
    /// [`crate::HubObserver::let_back`]), `name` and `kind` as in
    /// [`enroll`](Self::enroll), and says what came of each. The same
    /// invitations may arrive more than once: those taken already are left
    /// out, so the list may be empty; no more than 32 are taken from one list.
    /// Name those that came to the user, who may not know of them. `known` are the ids of the machines the
    /// app has ([`login_machine_id`]).
    pub async fn enroll_with_all(
        &self,
        machines: Vec<Introduced>,
        known: Vec<String>,
        name: String,
        kind: DeviceKind,
    ) -> Vec<CameAlong> {
        let known: Vec<[u8; 32]> = known
            .iter()
            .filter_map(|id| hex::decode(id)?.try_into().ok())
            .collect();
        let device = self.0.clone();
        let came = background(async move {
            Ok::<_, Infallible>(
                introduce::enroll_with_all(&device, machines, &known, &name, kind).await,
            )
        });
        let Ok(came) = came.await;
        came.into_iter()
            .map(|Came { machine, enrolled }| match enrolled {
                Ok(enrolled) => CameAlong::Enrolled {
                    enrolled: enrolled.into(),
                },
                Err(error) => CameAlong::Missed {
                    machine,
                    reason: error.into(),
                },
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use mphant_protocol::login::RelayAt;

    use super::*;

    #[test]
    fn a_machine_is_the_same_one_however_it_is_reached() {
        let fingerprint = [7; 32];
        let invitation = Invitation {
            peer: [1; 32],
            fingerprint,
            ticket: [2; 16],
            relay: Some(RelayAt::Public { near: None }),
            addrs: Vec::new(),
            share: None,
        };
        let login = |reach| Login {
            reach,
            fingerprint,
            secret: [3; 32],
        };
        let far = login(Reach::Peer {
            id: [1; 32],
            relay: None,
            addrs: Vec::new(),
        });
        let near = login(Reach::Local("127.0.0.1:4747".parse().unwrap()));
        let id = invitation_machine_id(invitation.to_string()).unwrap();
        assert_eq!(login_machine_id(far.to_string()), Ok(id.clone()));
        assert_eq!(login_machine_id(near.to_string()), Ok(id));
        assert_eq!(login_peer(far.to_string()), Some("01".repeat(32)));
        assert_eq!(login_peer(near.to_string()), None);
    }

    #[test]
    fn a_pairing_from_before_says_so() {
        let code = format!("mph1.{}.{}", "0".repeat(64), "1".repeat(64));
        let old = format!("mphant://studio.example:4747/{code}?relay=relay.example");
        assert_eq!(login_machine_id(old), Err(LinkError::Old));
        // The hub on this computer is still where it was.
        assert!(login_machine_id(format!("mphant://127.0.0.1:4747/{code}")).is_ok());
    }
}
