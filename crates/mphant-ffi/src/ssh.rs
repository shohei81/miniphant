//! Machines reached over SSH, for the phones: getting a login on a machine's
//! hub without pairing, the hub through the same connection, and a shell on a
//! machine that has no hub.
//!
//! How an app adds a machine: [`ssh_join`] with an [`SshTarget`] that has no
//! `host_key` ends with [`SshError::HostKeyUnknown`]. The app shows the
//! fingerprint, and when the user says yes, puts the key into the target and
//! calls again. It keeps the target, the login and what the user signs in with,
//! the last two in the platform's secure storage, and connects with
//! [`Hub::new_ssh`] from then on.

use std::fmt;
use std::sync::Arc;

use mphant_client::ssh::{self, Auth, KeyError, Machine, ShellSink};
use mphant_client::{Client, Connection, KeepAlive, TerminalSink};
use mphant_desk::palette::TerminalColors;
use mphant_protocol::login::Login;
use mphant_protocol::{DeviceKind, TerminalState, Viewport};

use crate::device::Device;
use crate::hub::{Hub, HubError, HubObserver};
use crate::join::{SshJoinListener, SshJoined, steps};
use crate::screen::{Line, LiveScreen, LiveScreenListener, Sink};
use crate::size::ScreenSize;
use crate::{RUNTIME, background, device};

/// Who to sign in as, and where.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SshTarget {
    /// A name or an address.
    pub host: String,
    /// 22 unless the machine has another.
    pub port: u16,
    pub user: String,
    /// The key the machine is known by, as [`SshError::HostKeyUnknown`] gave
    /// it once the user said yes to its fingerprint; none before that. No
    /// other key is ever accepted.
    pub host_key: Option<String>,
}

impl SshTarget {
    /// A `host_key` that cannot be read vouches for nothing: the app is asked
    /// again.
    fn machine(self, auth: &SshAuth) -> Arc<Machine> {
        let target = ssh::Target {
            host: self.host,
            port: self.port,
            user: self.user,
            host_key: self.host_key.and_then(|key| key.parse().ok()),
        };
        Machine::shared(target, auth.0.clone())
    }
}

/// What the user signs in with. Kept outside the app's own memory, never
/// printed, and wiped when released; the text it was made from is the app's to
/// forget.
#[derive(uniffi::Object)]
pub struct SshAuth(Auth);

#[uniffi::export]
impl SshAuth {
    /// A private key: one of [`generate_ssh_key`], or the text of a file the
    /// user imported, as `ssh-keygen` or a cloud provider wrote it.
    #[uniffi::constructor]
    pub fn key(key: String) -> Result<Arc<Self>, SshKeyError> {
        Ok(Arc::new(Self(Auth::key(key, None)?)))
    }

    /// A private key locked with a passphrase. Opening it takes some tenths of
    /// a second: call it off the main thread.
    #[uniffi::constructor]
    pub fn locked_key(key: String, passphrase: String) -> Result<Arc<Self>, SshKeyError> {
        Ok(Arc::new(Self(Auth::key(key, Some(passphrase))?)))
    }

    #[uniffi::constructor]
    pub fn password(password: String) -> Arc<Self> {
        Arc::new(Self(Auth::password(password)))
    }
}

/// Why a private key cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Error)]
pub enum SshKeyError {
    /// The text is no private key.
    NotAKey,
    /// The key is locked: ask for its passphrase.
    Locked,
    WrongPassphrase,
    /// A key of a kind, or in a form, that is not read here.
    /// `ssh-keygen -p -f <file>` on a computer writes most of them anew in one
    /// that is.
    Unsupported,
}

impl From<KeyError> for SshKeyError {
    fn from(error: KeyError) -> Self {
        match error {
            KeyError::NotAKey => Self::NotAKey,
            KeyError::Locked => Self::Locked,
            KeyError::WrongPassphrase => Self::WrongPassphrase,
            KeyError::Unsupported => Self::Unsupported,
        }
    }
}

impl fmt::Display for SshKeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAKey => KeyError::NotAKey,
            Self::Locked => KeyError::Locked,
            Self::WrongPassphrase => KeyError::WrongPassphrase,
            Self::Unsupported => KeyError::Unsupported,
        }
        .fmt(f)
    }
}

impl std::error::Error for SshKeyError {}

/// Why a machine, or the hub on it, was not reached over SSH. Branch on the
/// variant; the `Display` text is English.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum SshError {
    /// The first contact: show the fingerprint and ask. When the user says
    /// yes, `host_key` goes into [`SshTarget::host_key`]. Nothing was sent to
    /// the machine yet.
    HostKeyUnknown {
        host_key: String,
        /// `SHA256:…`, as `ssh` and `ssh-keygen -l` show it.
        fingerprint: String,
    },
    /// The machine shows another key than the one the user said yes to: it was
    /// set up anew, or something else answers in its place. Nothing was sent
    /// to it. `known` is the fingerprint of the key it had.
    HostKeyChanged {
        host_key: String,
        fingerprint: String,
        known: String,
    },
    /// The machine did not take the key or the password. `methods`: what it
    /// would take (`publickey`, `password`, `keyboard-interactive`); empty
    /// when it did not say. A key alone: it is not in the machine's
    /// `authorized_keys` yet.
    SignInRefused { methods: Vec<String> },
    /// The machine hung up as the phone signed in, without a word: mostly it
    /// lets in some users only, as a Mac does with *Remote Login*.
    HungUp,
    /// Miniphant is not installed there. A shell can be opened all the same
    /// ([`ssh_terminal`]).
    NoHub,
    /// Miniphant there is too old for this version: update it there.
    HubTooOld,
    /// The machine was reached, but its hub does not run. [`ssh_join`] starts
    /// it.
    HubStopped,
    /// The machine's SSH server forwards no connections (`AllowTcpForwarding`
    /// in its `sshd_config`), so its hub is out of reach. A shell is not.
    ForwardingOff,
    /// The hub does not know the login any more, or is another one than it
    /// was: [`ssh_join`] gets a new one.
    JoinAgain,
    /// The machine could not do what it was asked; `reason` is a sentence it
    /// said, in English.
    Failed { reason: String },
    /// The machine did not answer, or the connection broke off.
    Unreachable { reason: String },
}

impl From<ssh::Error> for SshError {
    fn from(error: ssh::Error) -> Self {
        use ssh::Error as E;
        match error {
            E::HostKeyUnknown(key) => Self::HostKeyUnknown {
                host_key: key.to_string(),
                fingerprint: key.fingerprint(),
            },
            E::HostKeyChanged { trusted, shown } => Self::HostKeyChanged {
                host_key: shown.to_string(),
                fingerprint: shown.fingerprint(),
                known: trusted.fingerprint(),
            },
            E::Refused { methods } => Self::SignInRefused { methods },
            E::HungUp => Self::HungUp,
            E::NoHub => Self::NoHub,
            E::Outdated => Self::HubTooOld,
            E::HubStopped => Self::HubStopped,
            E::NoForwarding => Self::ForwardingOff,
            E::Failed(reason) => Self::Failed { reason },
            E::Unreachable(reason) => Self::Unreachable { reason },
        }
    }
}

impl From<mphant_client::Error> for SshError {
    fn from(error: mphant_client::Error) -> Self {
        use mphant_client::Error as E;
        match error {
            E::Ssh(error) => error.into(),
            E::Outdated => Self::HubTooOld,
            E::Rejected | E::Untrusted(_) => Self::JoinAgain,
            other => Self::Unreachable {
                reason: match other {
                    E::Unreachable(reason) | E::Closed(reason) | E::Protocol(reason) => reason,
                    other => other.to_string(),
                },
            },
        }
    }
}

impl fmt::Display for SshError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HostKeyUnknown { fingerprint, .. } => {
                write!(f, "the machine's SSH key is not known yet: {fingerprint}")
            }
            Self::HostKeyChanged {
                fingerprint, known, ..
            } => write!(
                f,
                "the machine shows the SSH key {fingerprint} instead of {known}"
            ),
            Self::SignInRefused { methods } => ssh::Error::Refused {
                methods: methods.clone(),
            }
            .fmt(f),
            Self::HungUp => ssh::Error::HungUp.fmt(f),
            Self::NoHub => ssh::Error::NoHub.fmt(f),
            Self::HubTooOld => ssh::Error::Outdated.fmt(f),
            Self::HubStopped => ssh::Error::HubStopped.fmt(f),
            Self::ForwardingOff => ssh::Error::NoForwarding.fmt(f),
            Self::JoinAgain => f.write_str("the hub does not know this device any more"),
            Self::Failed { reason } => f.write_str(reason),
            Self::Unreachable { reason } => write!(f, "cannot reach the machine: {reason}"),
        }
    }
}

impl std::error::Error for SshError {}

/// Makes an Ed25519 key and returns its private half, for [`SshAuth::key`] and
/// the platform's secure storage. `device`, this phone's name, tells it from
/// others on the machines that let it in.
#[uniffi::export]
pub fn generate_ssh_key(device: String) -> String {
    ssh::generate_key(&device).to_string()
}

/// The public half of a private key, the line that goes into a machine's
/// `~/.ssh/authorized_keys`. Not a secret. Also for a locked key, whose
/// passphrase [`SshAuth::locked_key`] checks.
#[uniffi::export]
pub fn ssh_public_key(key: String) -> Result<String, SshKeyError> {
    Ok(ssh::public_key(key)?)
}

/// What the user can run on a machine, in any shell, so that it lets the key
/// in whose public half ([`ssh_public_key`]) is given.
#[uniffi::export]
pub fn ssh_authorize_command(public_key: String) -> String {
    ssh::authorize_command(&public_key)
}

/// Has the machine let the key in whose public half is given, signed in some
/// other way: with a password that is needed this once.
#[uniffi::export]
pub async fn ssh_install_key(
    target: SshTarget,
    auth: Arc<SshAuth>,
    public_key: String,
) -> Result<(), SshError> {
    let machine = target.machine(&auth);
    background(async move { machine.authorize(&public_key, &|_| {}).await })
        .await
        .map_err(Into::into)
}

/// Signs in, has the machine start its hub unless it runs, and gets a login
/// for `device` there, in place of the one an earlier call got: connections
/// with that one end.
#[uniffi::export]
pub async fn ssh_join(
    target: SshTarget,
    auth: Arc<SshAuth>,
    device: String,
    kind: DeviceKind,
    listener: Arc<dyn SshJoinListener>,
) -> Result<SshJoined, SshError> {
    let machine = target.machine(&auth);
    background(async move { machine.join(&device, kind, &steps(listener)).await })
        .await
        .map(Into::into)
        .map_err(Into::into)
}

/// Connects once to the hub of `login` as [`Hub::new_ssh`] does, and says
/// whether this device may type and start sessions there, or what is in the
/// way. Independent of any [`Hub`], but on the same SSH connection.
#[uniffi::export]
pub async fn ssh_check(
    login: String,
    target: SshTarget,
    auth: Arc<SshAuth>,
) -> Result<bool, SshError> {
    let login: Login = login.parse().map_err(|_| SshError::JoinAgain)?;
    let machine = target.machine(&auth);
    background(async move {
        let hub = Connection::connect_ssh(&machine, &login).await?;
        Ok::<_, SshError>(hub.control())
    })
    .await
}

#[uniffi::export]
impl Hub {
    /// Like [`Hub::connect`], through an SSH connection to the hub's machine:
    /// `login` is what [`ssh_join`] gave. It ends with
    /// [`crate::Status::HostKeyChanged`] or [`crate::Status::SignInRefused`]
    /// when the machine is not to be trusted or does not let the device in,
    /// and tries again after everything else.
    #[uniffi::constructor]
    pub fn new_ssh(
        login: String,
        target: SshTarget,
        auth: Arc<SshAuth>,
        device: Arc<Device>,
        observer: Arc<dyn HubObserver>,
    ) -> Result<Arc<Self>, HubError> {
        let login = device::login(&login)?;
        let machine = target.machine(&auth);
        let device = device.0.clone();
        Ok(Self::start(observer, |observer| {
            Client::start_ssh(login, machine, Some(device), observer, KeepAlive::default())
        }))
    }
}

/// Opens a shell on a machine, with or without a hub there, on the connection
/// its hub uses if there is one. It is drawn and typed into like a session's
/// terminal, but does not outlive its connection: once that is lost,
/// [`LiveScreenListener::detached`] says so, and a new one can be opened.
/// `colors` as in [`Hub::live_screen`].
#[uniffi::export]
pub async fn ssh_terminal(
    target: SshTarget,
    auth: Arc<SshAuth>,
    size: ScreenSize,
    colors: TerminalColors,
    listener: Arc<dyn LiveScreenListener>,
) -> Result<Arc<LiveScreen>, SshError> {
    let machine = target.machine(&auth);
    let opened =
        background(async move { machine.shell(size.cols, size.rows, &|_| {}).await }).await?;
    let _runtime = RUNTIME.enter();
    Ok(LiveScreen::over(Some(size), colors, listener, |_, sink| {
        let sink = Arc::new(sink);
        sink.state(state(size.cols, size.rows));
        let shell = opened.show(Shown(sink.clone()));
        Box::new(Shell { shell, sink })
    }))
}

/// What there is to say of a terminal no hub looks at.
fn state(cols: u16, rows: u16) -> TerminalState {
    TerminalState {
        cols,
        rows,
        ..TerminalState::default()
    }
}

struct Shown(Arc<Sink>);

impl ShellSink for Shown {
    fn output(&self, bytes: &[u8]) -> Vec<u8> {
        self.0.feed(bytes)
    }

    fn ended(&self, reason: Option<String>) {
        self.0.detached(reason.map(Into::into));
    }
}

struct Shell {
    shell: ssh::Shell,
    sink: Arc<Sink>,
}

impl Line for Shell {
    fn write(&self, bytes: Vec<u8>) {
        self.shell.write(bytes);
    }

    fn resize(&self, viewport: Viewport) {
        self.sink.state(state(viewport.cols, viewport.rows));
        self.shell.resize(viewport.cols, viewport.rows);
    }

    /// No other device shows it, so it keeps the size it has.
    fn release(&self) {}
}
