//! Reaching a machine over SSH: its hub, without pairing and without a port of
//! its own, and a shell on it when it has no hub.
//!
//! One SSH connection to a machine carries all of it. The hub is reached at
//! its loopback address through a forwarded channel (`direct-tcpip`), and the
//! session inside is the one every other route has: TLS pinned to the hub's
//! certificate, then the device's own secret. SSH only opens the way there.
//!
//! What a machine is trusted for hangs on its host key. Nothing here takes one
//! the app gave no word for ([`Error::HostKeyUnknown`]), and one that differs
//! from the one it gave its word for is an error of its own.
//!
//! Keys and passwords are wiped from memory when they are dropped, and no type
//! here prints them. Out of reach are what the app's own language holds, and
//! the copies russh makes of a password as it sends it.

mod keys;
mod shell;

pub use keys::{Auth, HostKey, KeyError, authorize_command, generate_key, public_key};
pub use shell::{Opened, Shell, ShellSink};

use std::fmt;
use std::io::{self, ErrorKind};
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::task::{Context, Poll};
use std::time::Duration;

use mphant_protocol::{DeviceKind, Trouble};
use russh::client::{self, AuthResult, KeyboardInteractiveAuthResponse, Msg};
use russh::keys::{Algorithm, HashAlg, PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use russh::{Channel, ChannelMsg, ChannelOpenFailure, ChannelStream, MethodKind, Preferred};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio::time::timeout;

use crate::Io;
use crate::join::{self, JoinError, Joined, Output, Step};
use crate::{Connection, KeepAlive};

/// The time a machine has to show its key and let the device in.
pub(crate) const SIGN_IN: Duration = Duration::from_secs(20);
/// The time it has to open a channel, and to start a shell on it. A connection
/// that was there before and opens none in that time is taken for dead, and
/// another made.
const ANSWER: Duration = Duration::from_secs(5);
/// The time a command has: a login shell's start-up files, and a hub that is
/// started.
const COMMAND: Duration = Duration::from_secs(60);
/// The most read of what a command prints.
const MAX_OUTPUT: usize = 64 * 1024;

/// Who to sign in as, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// A name or an address, an IPv6 one with or without brackets.
    pub host: String,
    pub port: u16,
    pub user: String,
    /// The key the app gave its word for. Without one the first connection
    /// ends with [`Error::HostKeyUnknown`], which holds the key to ask about.
    pub host_key: Option<HostKey>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Nobody gave their word for this host key yet. Nothing was sent to the
    /// machine that showed it.
    HostKeyUnknown(HostKey),
    /// The machine shows another key than the trusted one: it was set up
    /// anew, or something else answers in its place. Nothing was sent to it.
    HostKeyChanged { trusted: HostKey, shown: HostKey },
    /// The machine did not take the key or the password. `methods`: what it
    /// would take, in SSH's names (`publickey`, `password`,
    /// `keyboard-interactive`), as far as it said.
    Refused { methods: Vec<String> },
    /// The machine hung up as this device signed in, without a word: mostly it
    /// lets in some users only, as a Mac does with *Remote Login*.
    HungUp,
    /// There is no Miniphant on the machine.
    NoHub,
    /// The Miniphant there is too old for this version.
    Outdated,
    /// The machine was reached, but its hub does not run.
    HubStopped,
    /// The SSH server forwards no connections, so its hub is out of reach.
    NoForwarding,
    /// The machine could not do what it was asked; a sentence that says why.
    Failed(String),
    /// The machine did not answer, or the connection broke off.
    Unreachable(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HostKeyUnknown(key) => {
                write!(
                    f,
                    "the machine's SSH key is not known yet: {}",
                    key.fingerprint()
                )
            }
            Self::HostKeyChanged { trusted, shown } => write!(
                f,
                "the machine shows another SSH key than before ({} instead of {}): it was set up \
                 anew, or something else answers in its place",
                shown.fingerprint(),
                trusted.fingerprint()
            ),
            Self::Refused { methods } if methods.is_empty() => {
                f.write_str("the machine refused the sign-in")
            }
            Self::Refused { methods } => write!(
                f,
                "the machine refused the sign-in; it takes {}",
                methods.join(", ")
            ),
            Self::HungUp => f.write_str(
                "the machine hung up as this device signed in; \
                 it may let in other users only",
            ),
            Self::NoHub => JoinError::NoHub.fmt(f),
            Self::Outdated => crate::Error::Outdated.fmt(f),
            Self::HubStopped => f.write_str("Miniphant's hub is not running on that machine"),
            Self::NoForwarding => f.write_str(
                "the machine's SSH server forwards no connections; \
                 set AllowTcpForwarding yes in its sshd_config",
            ),
            Self::Failed(why) => f.write_str(why),
            Self::Unreachable(why) => write!(f, "cannot reach the machine: {why}"),
        }
    }
}

impl std::error::Error for Error {}

impl Error {
    /// Its kind, for an app that says it in its own language.
    pub(crate) fn trouble(&self) -> Trouble {
        match self {
            Self::HostKeyUnknown(_) | Self::HostKeyChanged { .. } => Trouble::HostKey,
            Self::Refused { .. } => Trouble::SignIn,
            Self::HungUp => Trouble::HungUp,
            Self::NoHub => Trouble::NoHub,
            Self::Outdated => Trouble::Outdated,
            Self::HubStopped => Trouble::HubStopped,
            Self::NoForwarding => Trouble::ForwardingOff,
            Self::Failed(_) => Trouble::Other,
            Self::Unreachable(_) => Trouble::Away,
        }
    }

    /// Whether another attempt ends the same way until the user does
    /// something about it.
    pub(crate) fn is_final(&self) -> bool {
        matches!(
            self,
            Self::HostKeyUnknown(_) | Self::HostKeyChanged { .. } | Self::Refused { .. }
        )
    }
}

impl From<JoinError> for Error {
    fn from(error: JoinError) -> Self {
        match error {
            JoinError::NoHub => Self::NoHub,
            JoinError::Outdated => Self::Outdated,
            JoinError::Failed(why) => Self::Failed(why),
        }
    }
}

impl From<Error> for crate::Error {
    fn from(error: Error) -> Self {
        match error {
            Error::Unreachable(why) => Self::Unreachable(why),
            Error::Outdated => Self::Outdated,
            error => Self::Ssh(error),
        }
    }
}

fn unreachable(error: impl fmt::Display) -> Error {
    Error::Unreachable(error.to_string())
}

/// A machine reached over SSH. While anything uses its connection, everything
/// does; the last one to let go of it closes it.
pub struct Machine {
    target: Target,
    auth: Auth,
    config: Arc<client::Config>,
    /// Locked while a connection is made, so that whoever asks meanwhile waits
    /// for that one.
    session: tokio::sync::Mutex<Weak<Session>>,
}

/// The machines in use, so that a hub and the shells beside it share one.
static IN_USE: Mutex<Vec<Weak<Machine>>> = Mutex::new(Vec::new());

impl Machine {
    pub fn new(target: Target, auth: Auth, keep_alive: KeepAlive) -> Self {
        let config = Arc::new(config(target.host_key.as_ref(), keep_alive));
        Self {
            target,
            auth,
            config,
            session: tokio::sync::Mutex::new(Weak::new()),
        }
    }

    /// The machine as something in this process uses it already, signed in the
    /// same way, or a new one.
    pub fn shared(target: Target, auth: Auth) -> Arc<Self> {
        let mut machines = IN_USE.lock().unwrap_or_else(PoisonError::into_inner);
        machines.retain(|machine| machine.strong_count() > 0);
        if let Some(machine) = machines
            .iter()
            .filter_map(Weak::upgrade)
            .find(|machine| machine.target == target && machine.auth.same(&auth))
        {
            return machine;
        }
        let machine = Arc::new(Self::new(target, auth, KeepAlive::default()));
        machines.push(Arc::downgrade(&machine));
        machine
    }

    /// Signs in, has the machine make sure that its hub runs, and gets a login
    /// for `device` there, in place of the one an earlier call got. The login
    /// is proven: a hub with that certificate took it, on this connection.
    pub async fn join(
        &self,
        device: &str,
        kind: DeviceKind,
        step: &(dyn Fn(Step) + Send + Sync),
    ) -> Result<Joined, Error> {
        let (_session, channel) = self.open(Open::Session, step).await?;
        step(Step::Joining);
        let output = run(channel, join::join(device, kind)).await?;
        let joined = join::joined(&output)?;
        // The machine may say anything. That the hub is there which it names,
        // and knows this login, only the hub itself can show.
        match Connection::connect_ssh(self, &joined.login).await {
            Ok(_) => Ok(joined),
            Err(crate::Error::Ssh(error)) => Err(error),
            Err(crate::Error::Outdated) => Err(Error::Outdated),
            Err(crate::Error::Unreachable(why)) => Err(Error::Unreachable(why)),
            Err(error) => Err(Error::Failed(error.to_string())),
        }
    }

    /// Has the machine let the key in from now on whose public half is
    /// `line` ([`public_key`]).
    pub async fn authorize(
        &self,
        line: &str,
        step: &(dyn Fn(Step) + Send + Sync),
    ) -> Result<(), Error> {
        let (_session, channel) = self.open(Open::Session, step).await?;
        let output = run(channel, join::authorize(line)).await?;
        match output.status {
            Some(0) => Ok(()),
            _ => Err(Error::Failed(format!(
                "the machine could not write ~/.ssh/authorized_keys: {}",
                output.complaint()
            ))),
        }
    }

    /// A stream to `addr` as the machine itself reaches it.
    pub(crate) async fn tunnel(&self, addr: &str) -> Result<Box<dyn Io>, Error> {
        let (host, port) = addr
            .rsplit_once(':')
            .and_then(|(host, port)| Some((unbracketed(host), port.parse().ok()?)))
            .ok_or_else(|| Error::Failed(format!("`{addr}` is no address of a hub")))?;
        let (session, channel) = self.open(Open::Tcp(host, port), &|_| {}).await?;
        Ok(Box::new(Tunnel {
            stream: channel.into_stream(),
            _session: session,
        }))
    }

    /// Opens a channel, over a new connection if there is none or the one
    /// there is turns out to be dead: a phone that slept or changed networks
    /// hears of that only when it asks something.
    async fn open(
        &self,
        what: Open<'_>,
        step: &(dyn Fn(Step) + Send + Sync),
    ) -> Result<(Arc<Session>, Channel<Msg>), Error> {
        loop {
            let (session, made) = self.session(step).await?;
            let failure = match timeout(ANSWER, session.channel(what)).await {
                Ok(Ok(channel)) => return Ok((session, channel)),
                Ok(Err(russh::Error::ChannelOpenFailure(refusal))) => {
                    return Err(what.refused(&refusal));
                }
                Ok(Err(error)) => unreachable(error),
                Err(_) => Error::Unreachable("it stopped answering".into()),
            };
            if made {
                return Err(failure);
            }
            let mut current = self.session.lock().await;
            if current.as_ptr() == Arc::as_ptr(&session) {
                *current = Weak::new();
            }
        }
    }

    /// The connection there is, or a new one; true when it was made for this
    /// call.
    async fn session(
        &self,
        step: &(dyn Fn(Step) + Send + Sync),
    ) -> Result<(Arc<Session>, bool), Error> {
        let mut current = self.session.lock().await;
        if let Some(session) = current.upgrade()
            && !session.0.is_closed()
        {
            return Ok((session, false));
        }
        let made = timeout(SIGN_IN, self.sign_in(step))
            .await
            .map_err(|_| Error::Unreachable("timed out".into()))??;
        let session = Arc::new(made);
        *current = Arc::downgrade(&session);
        Ok((session, true))
    }

    async fn sign_in(&self, step: &(dyn Fn(Step) + Send + Sync)) -> Result<Session, Error> {
        step(Step::Connecting);
        let target = &self.target;
        let tcp = TcpStream::connect((unbracketed(target.host.trim()), target.port))
            .await
            .map_err(unreachable)?;
        // Keys and what they bring to the screen are small and many.
        let _ = tcp.set_nodelay(true);
        let farewell = Arc::default();
        let watch = Watch {
            trusted: target.host_key.clone(),
            farewell: Arc::clone(&farewell),
        };
        let mut handle = client::connect_stream(self.config.clone(), tcp, watch)
            .await
            .map_err(|failure| match failure {
                Failure::HostKey(error) => error,
                Failure::Ssh(error) => unreachable(error),
            })?;
        step(Step::SigningIn);
        let signing_in = async {
            Ok(match &self.auth {
                Auth::Key(key) => {
                    let hash = match key.algorithm() {
                        // Never with SHA-1, whatever the machine would take.
                        Algorithm::Rsa { .. } => handle
                            .best_supported_rsa_hash()
                            .await
                            .map_err(unreachable)?
                            .flatten()
                            .or(Some(HashAlg::Sha512)),
                        _ => None,
                    };
                    let key = PrivateKeyWithHashAlg::new(key.clone(), hash);
                    let result = handle.authenticate_publickey(&target.user, key).await;
                    refusal(result.map_err(unreachable)?)
                }
                Auth::Password(password) => {
                    let result = handle
                        .authenticate_password(&target.user, password.as_str())
                        .await;
                    match refusal(result.map_err(unreachable)?) {
                        // Many systems take a password only in this form.
                        Some(methods)
                            if methods.contains(&MethodKind::KeyboardInteractive)
                                && !methods.contains(&MethodKind::Password) =>
                        {
                            answer_prompt(&mut handle, &target.user, password).await?
                        }
                        refused => refused,
                    }
                }
            })
        };
        let refused = signing_in.await;
        // Without a word about what it would take, the connection ended.
        let ended = *farewell.lock().unwrap_or_else(PoisonError::into_inner);
        match (refused, ended) {
            (Ok(None), _) => Ok(Session(handle)),
            (Err(_), Farewell::HungUp) => Err(Error::HungUp),
            (Err(error), _) => Err(error),
            (Ok(Some(methods)), Farewell::HungUp) if methods.is_empty() => Err(Error::HungUp),
            (Ok(Some(methods)), Farewell::None) if methods.is_empty() => {
                Err(Error::Unreachable("the connection broke off".into()))
            }
            // Also after too many attempts, which it says.
            (Ok(Some(methods)), _) => Err(Error::Refused {
                methods: methods.iter().map(String::from).collect(),
            }),
        }
    }
}

/// What a machine that did not let the device in would take instead; none when
/// it did.
fn refusal(result: AuthResult) -> Option<Vec<MethodKind>> {
    match result {
        AuthResult::Success => None,
        AuthResult::Failure {
            remaining_methods, ..
        } => Some(remaining_methods.to_vec()),
    }
}

/// Answers the one question a machine asks for a password this way. Anything
/// else it asks, such as a one-time code, is refused as far as this goes.
async fn answer_prompt(
    handle: &mut client::Handle<Watch>,
    user: &str,
    password: &str,
) -> Result<Option<Vec<MethodKind>>, Error> {
    let mut asked = handle
        .authenticate_keyboard_interactive_start(user, None::<String>)
        .await
        .map_err(unreachable)?;
    let mut answered = false;
    loop {
        let answers = match asked {
            KeyboardInteractiveAuthResponse::Success => return Ok(None),
            KeyboardInteractiveAuthResponse::Failure {
                remaining_methods, ..
            } => return Ok(Some(remaining_methods.to_vec())),
            KeyboardInteractiveAuthResponse::InfoRequest { prompts, .. } => match &prompts[..] {
                [] => Vec::new(),
                [prompt] if !prompt.echo && !answered => {
                    answered = true;
                    vec![password.to_owned()]
                }
                _ => return Ok(Some(vec![MethodKind::KeyboardInteractive])),
            },
        };
        asked = handle
            .authenticate_keyboard_interactive_respond(answers)
            .await
            .map_err(unreachable)?;
    }
}

fn config(trusted: Option<&HostKey>, keep_alive: KeepAlive) -> client::Config {
    let mut preferred = Preferred::DEFAULT;
    let keys = preferred.key.to_mut();
    // Signatures with SHA-1 can be forged.
    keys.retain(|algorithm| *algorithm != Algorithm::Rsa { hash: None });
    // A machine with several keys shows the one that is known, not another
    // that would look like a change.
    if let Some(trusted) = trusted {
        keys.sort_by_key(|algorithm| !trusted.is_of(algorithm));
    }
    // A hub's connection checks itself, and that keeps this one busy. Only a
    // shell alone on it is checked from here, a little later.
    let interval = keep_alive.after + keep_alive.within / 2;
    let mut config = client::Config::default();
    config.preferred = preferred;
    config.keepalive_interval = Some(interval);
    config.keepalive_max = 1;
    // Also ends one that is stuck in the middle of sending.
    config.inactivity_timeout = Some(interval * 2);
    config
}

fn unbracketed(host: &str) -> &str {
    host.strip_prefix('[')
        .and_then(|host| host.strip_suffix(']'))
        .unwrap_or(host)
}

/// What to open a channel for.
#[derive(Clone, Copy)]
enum Open<'a> {
    /// A command or a shell.
    Session,
    /// A connection from the machine to this host and port.
    Tcp(&'a str, u16),
}

impl Open<'_> {
    fn refused(self, refusal: &ChannelOpenFailure) -> Error {
        match (self, refusal) {
            (Self::Tcp(..), ChannelOpenFailure::ConnectFailed) => Error::HubStopped,
            (Self::Tcp(..), ChannelOpenFailure::AdministrativelyProhibited) => Error::NoForwarding,
            _ => Error::Failed("the machine opens nothing more on this connection".into()),
        }
    }
}

/// A connection that is signed in. Dropped, it ends once no channel of it is
/// left.
struct Session(client::Handle<Watch>);

impl Session {
    async fn channel(&self, what: Open<'_>) -> Result<Channel<Msg>, russh::Error> {
        match what {
            Open::Session => self.0.channel_open_session().await,
            Open::Tcp(host, port) => {
                // Where it comes from is only for the machine's log.
                self.0
                    .channel_open_direct_tcpip(host, port.into(), "127.0.0.1", 0)
                    .await
            }
        }
    }
}

/// How the machine ended the connection.
#[derive(Clone, Copy, Default)]
enum Farewell {
    /// It did not: the connection broke, or is there.
    #[default]
    None,
    /// It said that it would.
    Said,
    /// It hung up without a word.
    HungUp,
}

/// Checks the host key, and hears why the machine hangs up.
struct Watch {
    trusted: Option<HostKey>,
    farewell: Arc<Mutex<Farewell>>,
}

#[derive(Debug)]
enum Failure {
    HostKey(Error),
    Ssh(russh::Error),
}

impl From<russh::Error> for Failure {
    fn from(error: russh::Error) -> Self {
        Self::Ssh(error)
    }
}

impl client::Handler for Watch {
    type Error = Failure;

    async fn check_server_key(&mut self, key: &PublicKeyOrCertificate) -> Result<bool, Failure> {
        let shown = HostKey::from(key.public_key());
        match &self.trusted {
            Some(trusted) if *trusted == shown => Ok(true),
            Some(trusted) => Err(Failure::HostKey(Error::HostKeyChanged {
                trusted: trusted.clone(),
                shown,
            })),
            None => Err(Failure::HostKey(Error::HostKeyUnknown(shown))),
        }
    }

    async fn disconnected(
        &mut self,
        reason: client::DisconnectReason<Failure>,
    ) -> Result<(), Failure> {
        use client::DisconnectReason::{Error, ReceivedDisconnect};
        let farewell = match reason {
            ReceivedDisconnect(_) => Farewell::Said,
            Error(Failure::Ssh(russh::Error::Disconnect)) => Farewell::HungUp,
            // What was sent to it was not read any more.
            Error(Failure::Ssh(russh::Error::IO(error)))
                if matches!(
                    error.kind(),
                    ErrorKind::ConnectionReset | ErrorKind::UnexpectedEof
                ) =>
            {
                Farewell::HungUp
            }
            Error(_) => Farewell::None,
        };
        *self.farewell.lock().unwrap_or_else(PoisonError::into_inner) = farewell;
        Ok(())
    }
}

/// Runs a command as `sshd` runs one: through the user's shell.
async fn run(mut channel: Channel<Msg>, command: String) -> Result<Output, Error> {
    let ran = async {
        channel.exec(true, command).await.map_err(unreachable)?;
        let (mut stdout, mut stderr, mut status) = (Vec::new(), Vec::new(), None);
        loop {
            match channel.wait().await {
                Some(ChannelMsg::Data { data }) => keep(&mut stdout, &data),
                Some(ChannelMsg::ExtendedData { data, .. }) => keep(&mut stderr, &data),
                Some(ChannelMsg::ExitStatus { exit_status }) => status = Some(exit_status),
                Some(ChannelMsg::Failure) => {
                    return Err(Error::Failed(
                        "the machine runs no commands for this login".into(),
                    ));
                }
                Some(ChannelMsg::Close) => break,
                Some(_) => {}
                None => return Err(Error::Unreachable("the connection broke off".into())),
            }
        }
        let text = |bytes: Vec<u8>| String::from_utf8_lossy(&bytes).into_owned();
        Ok(Output {
            status,
            stdout: text(stdout),
            stderr: text(stderr),
        })
    };
    timeout(COMMAND, ran)
        .await
        .map_err(|_| Error::Failed("the machine did not finish in time".into()))?
}

fn keep(output: &mut Vec<u8>, bytes: &[u8]) {
    let room = MAX_OUTPUT - output.len();
    output.extend_from_slice(&bytes[..bytes.len().min(room)]);
}

/// A connection through the machine, which keeps the one to it alive.
struct Tunnel {
    stream: ChannelStream<Msg>,
    _session: Arc<Session>,
}

impl AsyncRead for Tunnel {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(cx, buf)
    }
}

impl AsyncWrite for Tunnel {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}
