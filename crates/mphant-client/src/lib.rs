//! Miniphant client core: an authenticated, certificate-pinned connection to
//! a hub. The CLI and the native apps all connect through this crate.

pub mod check;
mod client;
pub mod entry;
#[cfg(all(unix, feature = "openssh"))]
pub mod hosts;
pub mod introduce;
#[cfg(any(feature = "ssh", feature = "openssh"))]
mod join;
#[cfg(feature = "nearby")]
pub mod nearby;
mod outbox;
pub mod peer;
pub mod replies;
#[cfg(feature = "ssh")]
pub mod ssh;
pub mod steps;
#[cfg(all(unix, feature = "tty"))]
pub mod surface;
mod terminals;
#[cfg(all(unix, feature = "tty"))]
pub mod tty;

pub use client::{Client, DeviceAdded, KeepAlive, Machine, Notice, Observer, Status, WantsIn};
#[cfg(any(feature = "ssh", feature = "openssh"))]
pub use join::{Joined, Step};
pub use peer::{Device, DeviceKey, Enrolled, LinkFrom};
pub use replies::{
    Answered, Changes, FileText, Folder, Folders, FoundFiles, FoundText, Invited, Opened,
    StartOptions, StepDetail,
};
pub use terminals::{Terminal, TerminalSink};

use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::task::{Context, Poll};
use std::time::Duration;
use std::{fmt, io};

use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use mphant_protocol::login::{Login, MAX_ADDRS, Reach, RelayAt};
use mphant_protocol::stream::Frame;
use mphant_protocol::{Command, MAX_MESSAGE_BYTES, OLDEST_HUB, ServerMessage};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{CertificateError, ClientConfig, DigitallySignedStruct, SignatureScheme};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio::time::{Instant, timeout, timeout_at};
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::{StatusCode, header::AUTHORIZATION};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};

use crate::peer::{ANSWER, DIAL, Link};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// A way to a hub, whatever it leads through.
pub(crate) trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

#[derive(Debug, Clone)]
pub enum Error {
    /// No hub answered.
    Unreachable(String),
    /// Something answered, but not with the certificate from the login.
    /// Either the hub's identity was reset or someone is in between.
    Untrusted(String),
    /// The hub does not know this device's secret, e.g. after a revoke.
    Rejected,
    /// The invitation was used by another device, or is out of date.
    Used,
    /// The hub is older than [`OLDEST_HUB`]: it speaks another protocol.
    Outdated,
    /// The machine the hub runs on, reached over SSH, did not lead to it.
    #[cfg(feature = "ssh")]
    Ssh(ssh::Error),
    /// The same, reached through the system's `ssh`.
    #[cfg(all(unix, feature = "openssh"))]
    Host(hosts::HostError),
    /// The hub closed the connection.
    Closed(String),
    /// The peer did not speak the Miniphant protocol.
    Protocol(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable(e) => write!(f, "cannot reach the hub: {e}"),
            Self::Untrusted(e) => write!(
                f,
                "the hub's certificate is not the one from when this device was paired: {e}"
            ),
            Self::Rejected => f.write_str("the hub rejected this device; pair again"),
            Self::Used => {
                f.write_str("this code was used already or is out of date; make a new one")
            }
            Self::Outdated => f.write_str(
                "Miniphant on that machine is too old for this version; update Miniphant there",
            ),
            #[cfg(feature = "ssh")]
            Self::Ssh(e) => e.fmt(f),
            #[cfg(all(unix, feature = "openssh"))]
            Self::Host(e) => e.fmt(f),
            Self::Closed(reason) => write!(f, "the hub closed the connection: {reason}"),
            Self::Protocol(e) => write!(f, "unexpected data from the hub: {e}"),
        }
    }
}

impl std::error::Error for Error {}

impl Error {
    /// Whether the hub itself turned the device away: another connection
    /// leads to the same answer.
    fn said_by_hub(&self) -> bool {
        matches!(self, Self::Rejected | Self::Used | Self::Outdated)
    }

    /// Whether trying again cannot help: the device has to be paired anew,
    /// or over SSH, its user has to look into it.
    fn is_final(&self) -> bool {
        match self {
            Self::Rejected | Self::Untrusted(_) => true,
            #[cfg(feature = "ssh")]
            Self::Ssh(e) => e.is_final(),
            #[cfg(all(unix, feature = "openssh"))]
            Self::Host(e) => matches!(e, hosts::HostError::HostKeyChanged),
            _ => false,
        }
    }

    /// Whether nothing changes until someone changes the hub's machine, so
    /// that trying now and then is enough.
    fn is_lasting(&self) -> bool {
        match self {
            Self::Outdated => true,
            #[cfg(feature = "ssh")]
            Self::Ssh(ssh::Error::NoForwarding) => true,
            #[cfg(all(unix, feature = "openssh"))]
            Self::Host(hosts::HostError::ForwardingOff) => true,
            _ => false,
        }
    }

    /// Whether to try again only when asked to: a person has to do something
    /// first, and trying on would look like an attack.
    fn needs_person(&self) -> bool {
        match self {
            #[cfg(all(unix, feature = "openssh"))]
            Self::Host(hosts::HostError::NeedsPerson { .. }) => true,
            _ => false,
        }
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Accepts exactly one certificate, identified by its SHA-256. Names,
/// validity dates and issuers are irrelevant: the invitation is the trust
/// anchor. Handshake signatures are still verified, which proves the peer
/// holds the certificate's private key.
#[derive(Debug)]
struct Pinned {
    fingerprint: [u8; 32],
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if Sha256::digest(end_entity)[..] == self.fingerprint {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::InvalidCertificate(
                CertificateError::ApplicationVerificationFailure,
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

type Socket = WebSocketStream<TlsStream<Box<dyn Io>>>;
type Sink = SplitSink<Socket, Message>;

/// When the hub last sent anything, down to a part of a message: a long one
/// takes its time on a slow line, and nothing else arrives before its end.
struct Heard {
    since: Instant,
    /// Nanoseconds after that.
    last: AtomicU64,
}

impl Heard {
    fn now(&self) {
        let last = self.since.elapsed().as_nanos() as u64;
        self.last.store(last, Ordering::Relaxed);
    }

    fn last(&self) -> Instant {
        self.since + Duration::from_nanos(self.last.load(Ordering::Relaxed))
    }
}

/// The way to a hub, which notes when something comes.
struct Listening {
    io: Box<dyn Io>,
    heard: Arc<Heard>,
}

impl AsyncRead for Listening {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let read = Pin::new(&mut self.io).poll_read(cx, buf);
        if buf.filled().len() > before {
            self.heard.now();
        }
        read
    }
}

impl AsyncWrite for Listening {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.io).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_shutdown(cx)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bufs: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.io).poll_write_vectored(cx, bufs)
    }

    fn is_write_vectored(&self) -> bool {
        self.io.is_write_vectored()
    }
}

/// How a connection reaches its hub. The same pinned session runs in each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// The hub is on this machine.
    Local,
    /// To another machine: straight, or `relayed`, which can change while
    /// the connection goes on.
    Peer { relayed: bool },
    /// Through an SSH connection to the hub's machine.
    #[cfg(any(feature = "ssh", feature = "openssh"))]
    Ssh,
}

/// What the hub sent.
pub enum Received {
    Message(ServerMessage),
    /// Bytes on a channel: of the terminal shown as it, or of a file.
    Data {
        channel: u32,
        bytes: Vec<u8>,
    },
}

/// The receiving half of a connection.
struct Incoming {
    source: SplitStream<Socket>,
    heard: Arc<Heard>,
}

impl Incoming {
    /// The next thing from the hub. `next_id` is the id the next request
    /// will have.
    async fn next(&mut self, next_id: u64) -> Result<Received> {
        loop {
            match self.source.next().await {
                None => return Err(Error::Closed("connection lost".into())),
                Some(Err(e)) => return Err(Error::Closed(e.to_string())),
                Some(Ok(Message::Close(frame))) => {
                    let reason = frame.map_or_else(String::new, |f| f.reason.to_string());
                    return Err(Error::Closed(reason));
                }
                Some(Ok(Message::Text(text))) => {
                    let message: ServerMessage =
                        serde_json::from_str(&text).map_err(|e| Error::Protocol(e.to_string()))?;
                    // Ids start at 1 and go up with each request: a reply
                    // to any other is to nothing this connection sent, and
                    // whoever waits for theirs would wait for ever.
                    if let Some(id) = message.reply_id()
                        && (id == 0 || id >= next_id)
                    {
                        return Err(Error::Protocol(format!(
                            "a reply to request {id}, which was never sent"
                        )));
                    }
                    return Ok(Received::Message(message));
                }
                Some(Ok(Message::Binary(message))) => {
                    if let Some(Frame::Data { channel, bytes }) = Frame::read(&message) {
                        let bytes = bytes.to_vec();
                        return Ok(Received::Data { channel, bytes });
                    }
                }
                Some(Ok(_)) => {}
            }
        }
    }

    /// The next message, skipping the bytes of channels.
    async fn message(&mut self, next_id: u64) -> Result<ServerMessage> {
        loop {
            if let Received::Message(message) = self.next(next_id).await? {
                return Ok(message);
            }
        }
    }
}

pub struct Connection {
    sink: Sink,
    incoming: Incoming,
    next_id: u64,
    control: bool,
    protocol: u32,
    route: Route,
    /// The way to another machine, when the hub is on one.
    link: Option<Arc<Link>>,
    login: Login,
}

/// Takes over what a hub says of where it is found from now on, as a link
/// would be taken: with a relay nobody can have chosen, it is found as
/// before. True when the login is another now.
fn moved(login: &mut Login, now: Option<RelayAt>, mut found: Vec<SocketAddr>) -> bool {
    let Reach::Peer { relay, addrs, .. } = &mut login.reach else {
        return false;
    };
    if !now.as_ref().is_none_or(RelayAt::valid) {
        return false;
    }
    found.truncate(MAX_ADDRS);
    let changed = (&*relay, &*addrs) != (&now, &found);
    (*relay, *addrs) = (now, found);
    changed
}

impl Connection {
    /// Connects to the hub of `login`. One on another machine is reached with
    /// the key of `device`, which it was paired with.
    pub async fn open(login: &Login, device: Option<&Arc<Device>>) -> Result<Self> {
        let (id, relay, addrs) = match &login.reach {
            Reach::Local(addr) => {
                let stream = async {
                    let tcp = TcpStream::connect(addr)
                        .await
                        .map_err(|e| Error::Unreachable(e.to_string()))?;
                    let _ = tcp.set_nodelay(true);
                    Ok(Box::new(tcp) as Box<dyn Io>)
                };
                let deadline = Instant::now() + CONNECT_TIMEOUT;
                return Self::through(stream, login, Route::Local, deadline).await;
            }
            Reach::Peer { id, relay, addrs } => (*id, relay.as_ref(), addrs),
        };
        let device = device.ok_or_else(|| {
            Error::Unreachable("it is on another machine, and this device has no key".into())
        })?;
        loop {
            let (link, made) = device.link(id, relay, addrs).await?;
            let stream = async { Ok(Box::new(link.clone().open().await?) as Box<dyn Io>) };
            let deadline = Instant::now() + if made { DIAL } else { ANSWER };
            let route = Route::Peer { relayed: false };
            let error = match Self::through(stream, login, route, deadline).await {
                Ok(mut hub) => {
                    hub.link = Some(link);
                    return Ok(hub);
                }
                Err(e) => link.verdict().unwrap_or(e),
            };
            link.give_up();
            // One that was there before may just have been dead.
            if made || error.said_by_hub() {
                return Err(error);
            }
        }
    }

    /// Connects once as [`open`](Self::open) does, from wherever the device
    /// is, and says how that went: the route and the access the hub
    /// granted, or what was in the way. The connection is closed again.
    pub async fn check(login: &Login, device: Option<&Arc<Device>>) -> check::Checked {
        match Self::open(login, device).await {
            Ok(hub) => {
                // It begins through the relay, and finds a straighter way
                // within a moment if there is one.
                if let Some(link) = &hub.link {
                    let mut relayed = link.relayed.clone();
                    let _ = timeout(check::SETTLE, relayed.wait_for(|relayed| !relayed)).await;
                }
                check::Checked::Reached {
                    route: hub.route(),
                    control: hub.control,
                }
            }
            Err(error) => {
                let trouble = match device {
                    Some(device) => device.relay_trouble().await,
                    None => None,
                };
                check::Checked::Unreached(check::Unreached::new(login, &error, trouble))
            }
        }
    }

    /// Connects to the hub of `login` through SSH, at its address as its own
    /// machine reaches it.
    #[cfg(feature = "ssh")]
    pub async fn connect_ssh(machine: &ssh::Machine, login: &Login) -> Result<Self> {
        let addr = far_side(login)?;
        let stream = async { Ok(machine.tunnel(&addr).await?) };
        let deadline = Instant::now() + ssh::SIGN_IN + CONNECT_TIMEOUT;
        Self::through(stream, login, Route::Ssh, deadline).await
    }

    /// Like [`connect_ssh`](Self::connect_ssh), through the system's `ssh`.
    #[cfg(all(unix, feature = "openssh"))]
    pub async fn connect_host(host: &hosts::Host, login: &Login) -> Result<Self> {
        let (tunnel, trouble) = host.tunnel(&far_side(login)?)?;
        let stream = async { Ok(Box::new(tunnel) as Box<dyn Io>) };
        let deadline = Instant::now() + 3 * CONNECT_TIMEOUT;
        match Self::through(stream, login, Route::Ssh, deadline).await {
            Err(error @ (Error::Unreachable(_) | Error::Closed(_))) => {
                Err(trouble.explain().await.map_or(error, Error::from))
            }
            done => done,
        }
    }

    /// The session over what `stream` opens, up to the hub's welcome, all by
    /// `deadline`.
    async fn through(
        stream: impl Future<Output = Result<Box<dyn Io>>>,
        login: &Login,
        route: Route,
        deadline: Instant,
    ) -> Result<Self> {
        let opened = async {
            let heard = Arc::new(Heard {
                since: Instant::now(),
                last: AtomicU64::new(0),
            });
            let stream = Box::new(Listening {
                io: stream.await?,
                heard: heard.clone(),
            });
            let socket = session(stream, &login.fingerprint, "/", &login.authorization()).await?;
            let (sink, source) = socket.split();
            let mut hub = Self {
                sink,
                incoming: Incoming { source, heard },
                next_id: 1,
                control: false,
                protocol: 0,
                route,
                link: None,
                login: login.clone(),
            };
            let ServerMessage::Welcome {
                control, protocol, ..
            } = hub.incoming.message(1).await?
            else {
                return Err(Error::Protocol("the hub did not introduce itself".into()));
            };
            if protocol < OLDEST_HUB {
                return Err(Error::Outdated);
            }
            hub.control = control;
            hub.protocol = protocol;
            // From another machine, how it is reached comes next.
            if matches!(route, Route::Peer { .. }) {
                let ServerMessage::Reach { relay, addrs } = hub.incoming.message(1).await? else {
                    return Err(Error::Protocol(
                        "the hub did not say how it is reached".into(),
                    ));
                };
                moved(&mut hub.login, relay, addrs);
            }
            Ok(hub)
        };
        timeout_at(deadline, opened)
            .await
            .map_err(|_| Error::Unreachable("timed out".into()))?
    }

    /// How this connection reaches the hub now.
    pub fn route(&self) -> Route {
        match &self.link {
            Some(link) => Route::Peer {
                relayed: *link.relayed.borrow(),
            },
            None => self.route,
        }
    }

    /// The login to come again with: the hub may be reached another way by
    /// now than the one that was given says.
    pub fn login(&self) -> &Login {
        &self.login
    }

    /// The version of the protocol the hub speaks.
    pub fn protocol(&self) -> u32 {
        self.protocol
    }

    /// Whether this device may type and start sessions there; otherwise it
    /// only watches.
    pub fn control(&self) -> bool {
        self.control
    }

    /// The next thing from the hub.
    pub async fn receive(&mut self) -> Result<Received> {
        self.incoming.next(self.next_id).await
    }

    /// The next message from the hub, skipping the bytes of channels. The
    /// first one is always the session list.
    pub async fn recv(&mut self) -> Result<ServerMessage> {
        self.incoming.message(self.next_id).await
    }

    /// Sends a command and returns the id its reply will carry.
    pub async fn send(&mut self, command: Command) -> Result<u64> {
        let id = self.next_id;
        self.next_id += 1;
        self.sink
            .send(outbox::message(id, command))
            .await
            .map_err(|e| Error::Closed(e.to_string()))?;
        Ok(id)
    }

    /// Sends bytes on a channel, or gives the hub room for more on it.
    pub async fn send_frame(&mut self, frame: Frame<'_>) -> Result<()> {
        self.sink
            .send(Message::binary(frame.write()))
            .await
            .map_err(|e| Error::Closed(e.to_string()))
    }

    /// Sends a command and waits for its reply, discarding what arrives in
    /// between. Clients that display sessions should use
    /// [`send`](Self::send) and [`recv`](Self::recv) instead.
    pub async fn call(&mut self, command: Command) -> Result<ServerMessage> {
        if let Some(refused) = replies::too_old(self.protocol, &command) {
            return Ok(refused);
        }
        let sent = self.send(command).await?;
        loop {
            let message = self.recv().await?;
            if message.reply_id() == Some(sent) {
                return Ok(message);
            }
        }
    }
}

/// Where the hub of `login` is for its own machine.
#[cfg(any(feature = "ssh", all(unix, feature = "openssh")))]
fn far_side(login: &Login) -> Result<String> {
    match login.reach {
        Reach::Local(addr) => Ok(addr.to_string()),
        Reach::Peer { .. } => Err(Error::Protocol("this login is not for SSH".into())),
    }
}

/// TLS over `stream`, pinned to the certificate with `fingerprint`, then the
/// WebSocket at `path`.
async fn session(
    stream: Box<dyn Io>,
    fingerprint: &[u8; 32],
    path: &str,
    authorization: &str,
) -> Result<Socket> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let tls = ClientConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| Error::Protocol(e.to_string()))?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Pinned {
            fingerprint: *fingerprint,
            provider,
        }))
        .with_no_client_auth();
    // The name is not checked; the verifier pins the certificate.
    let name = ServerName::try_from("mphantd").expect("static name is valid");
    let tls = TlsConnector::from(Arc::new(tls))
        .connect(name, stream)
        .await
        .map_err(|e| {
            // Only TLS itself says the certificate is not the pinned one; a
            // connection cut short says nothing about it.
            if e.get_ref().is_some_and(|inner| inner.is::<rustls::Error>()) {
                Error::Untrusted(e.to_string())
            } else {
                Error::Unreachable(e.to_string())
            }
        })?;
    let mut upgrade = format!("wss://mphantd{path}")
        .into_client_request()
        .map_err(|e| Error::Protocol(e.to_string()))?;
    let authorization = authorization
        .parse()
        .map_err(|_| Error::Protocol("the login is no header value".into()))?;
    upgrade.headers_mut().insert(AUTHORIZATION, authorization);
    let limits = WebSocketConfig::default()
        .max_message_size(Some(MAX_MESSAGE_BYTES))
        .max_frame_size(Some(MAX_MESSAGE_BYTES));
    let (socket, _) = tokio_tungstenite::client_async_with_config(upgrade, tls, Some(limits))
        .await
        .map_err(|e| match e {
            WsError::Http(r) if r.status() == StatusCode::UNAUTHORIZED => Error::Rejected,
            WsError::Http(r) if r.status() == StatusCode::GONE => Error::Used,
            WsError::Io(e) => Error::Unreachable(e.to_string()),
            e => Error::Protocol(e.to_string()),
        })?;
    Ok(socket)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hub_moves_a_device_only_to_a_relay_a_person_could_have_chosen() {
        let own = |url: &str, token: Option<&str>| {
            Some(RelayAt::Own {
                url: url.into(),
                token: token.map(Into::into),
            })
        };
        let mut login = Login {
            reach: Reach::Peer {
                id: [1; 32],
                relay: own("https://relay.example.org", None),
                addrs: Vec::new(),
            },
            fingerprint: [2; 32],
            secret: [3; 32],
        };
        let before = login.clone();
        let addrs = vec!["192.0.2.1:9".parse().unwrap(); MAX_ADDRS + 1];
        for relay in [
            own("http://192.168.1.1", None),
            own("https://user@relay.example.org/path", None),
            own("https://relay.example.org", Some("a b\r\n")),
            Some(RelayAt::Public {
                near: Some("http://printer.local".into()),
            }),
        ] {
            assert!(!moved(&mut login, relay.clone(), addrs.clone()));
            assert_eq!(login, before, "{relay:?}");
        }
        assert!(moved(
            &mut login,
            own("https://new.example.org", Some("t0ken")),
            addrs
        ));
        // And what it stores then can be read again.
        assert_eq!(login.to_string().parse(), Ok(login));
    }
}
