//! What reaching a machine over SSH has in common on phones, which bring an
//! SSH of their own, and on computers, which use the system's.

use std::sync::Arc;

use mphant_client::Step;

/// How far getting a login over SSH has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SshStep {
    Connecting,
    /// Not told apart from connecting on computers.
    SigningIn,
    /// The machine looks for its hub, and starts it if need be.
    StartingHub,
}

/// Implemented by the app. Called on a background thread.
#[uniffi::export(with_foreign)]
pub trait SshJoinListener: Send + Sync {
    fn step(&self, step: SshStep);
}

/// A login on a machine's hub, got over SSH.
#[derive(Clone, uniffi::Record)]
pub struct SshJoined {
    /// For [`crate::Hub::new_ssh`] on phones, [`crate::Hub::connect_host`] on
    /// computers. A credential.
    pub login: String,
    /// Tells the machine from every other, as [`crate::Enrolled::machine_id`]
    /// does.
    pub machine_id: String,
    /// What the machine is called.
    pub machine: String,
    /// The version of Miniphant there.
    pub version: String,
}

impl From<mphant_client::Joined> for SshJoined {
    fn from(joined: mphant_client::Joined) -> Self {
        Self {
            machine_id: mphant_protocol::hex::encode(&joined.login.fingerprint),
            login: joined.login.to_string(),
            machine: joined.machine,
            version: joined.version,
        }
    }
}

pub(crate) fn steps(listener: Arc<dyn SshJoinListener>) -> impl Fn(Step) + Send + Sync {
    move |step| {
        listener.step(match step {
            Step::Connecting => SshStep::Connecting,
            Step::SigningIn => SshStep::SigningIn,
            Step::Joining => SshStep::StartingHub,
        });
    }
}
