//! What the user's devices say of each other and of their machines, as it goes
//! through hubs that are not to add anything of their own: each [`Entry`] is
//! signed by the device that says it. Who believes what of them is the client
//! core's to decide (`mphant_client::circle`), for apps and hubs alike.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::{DeviceKind, hex};

/// The first version of the protocol that knows any of this. A hub before it
/// is never sent a command of it.
pub const SINCE: u32 = 22;

/// Where a member that has no login at a hub yet opens the WebSocket. It sends
/// a [`Letter`], the hub answers with an [`Enrolling`](crate::login::Enrolling).
pub const MEMBER_PATH: &str = "/member";

/// The longest [`Letter`].
pub const MAX_LETTER: usize = 256 * 1024;

/// 32 bytes with a meaning, in hex as text.
macro_rules! bytes {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(#[serde(with = "hex::bytes")] pub [u8; 32]);

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&hex::encode(&self.0))
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({})", stringify!($name), hex::encode(&self.0[..4]))
            }
        }

        impl std::str::FromStr for $name {
            type Err = ();

            fn from_str(text: &str) -> Result<Self, ()> {
                let bytes = hex::decode(text).and_then(|bytes| bytes.try_into().ok());
                bytes.map(Self).ok_or(())
            }
        }
    };
}

bytes! {
    /// A device among the user's devices: the public half of an Ed25519 key it
    /// made for that, and for nothing but signing entries. One that left or was
    /// removed never has it again.
    Id
}
bytes! {
    /// The key a device shows in TLS ([`crate::login::key_in`]), by which hubs
    /// know it.
    LoginKey
}
bytes! {
    /// A machine: the SHA-256 of its hub's certificate.
    Fingerprint
}

/// One signed statement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// JSON, exactly the bytes that were signed.
    pub said: String,
    pub by: Id,
    /// Base64.
    pub sig: String,
}

/// What a device that came with a code of the user's app says of itself, for
/// that app: it wants to be one of the user's devices.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Joining {
    /// A [`Joiner`] as JSON, exactly the bytes that were proven.
    pub said: String,
    /// That it read the code, and the hub changed nothing: a MAC with what is
    /// in the code and no hub knows ([`crate::login::Invitation::share`]).
    pub proof: String,
}

/// What stands in [`Joining::said`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Joiner {
    pub name: String,
    #[serde(default)]
    pub kind: DeviceKind,
    /// The device's word on itself: its id and the key it logs in with.
    pub card: Entry,
}

/// What a member sends a hub that is to let it in ([`MEMBER_PATH`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Letter {
    pub enroll: crate::login::Enroll,
    /// Its id, for a refusal to say what became of it.
    pub id: Id,
    /// Why it is to be let in.
    pub entries: Vec<Entry>,
}
