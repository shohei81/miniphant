//! Miniphant client core: an authenticated, certificate-pinned connection to
//! a hub. The CLI and the native apps all connect through this crate.

pub mod check;
mod client;
pub mod pipe;
pub mod relay;
pub mod replies;
pub mod steps;
mod transfer;
pub mod turn;

pub use client::{Client, KeepAlive, Machine, Notice, Observer, Status};
pub use replies::{Answered, Changes, Created, FileText, Folder, Opened, SignIn};
pub use transfer::{ImportChoices, Imported, TransferError, Transport, export_bot, import_bot};

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use mphant_protocol::{
    BrowserFrame, Command, MAX_MESSAGE_BYTES, PairingCode, PairingLink, Request, ServerMessage,
};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{CertificateError, ClientConfig, DigitallySignedStruct, SignatureScheme};
use sha2::{Digest, Sha256};
use tokio::net::TcpStream;
use tokio::time::{Instant, sleep, timeout, timeout_at};
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::{StatusCode, header::AUTHORIZATION};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};

use crate::relay::Io;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone)]
pub enum Error {
    /// No hub answered at the address.
    Unreachable(String),
    /// Something answered, but not with the certificate from the pairing
    /// code. Either the hub's identity was reset or someone is in between.
    Untrusted(String),
    /// The hub does not know this device's secret, e.g. after a revoke.
    Rejected,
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
                "the hub's certificate does not match the pairing code: {e}"
            ),
            Self::Rejected => f.write_str("the hub rejected this device; pair again"),
            Self::Closed(reason) => write!(f, "the hub closed the connection: {reason}"),
            Self::Protocol(e) => write!(f, "unexpected data from the hub: {e}"),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Accepts exactly one certificate, identified by its SHA-256. Names,
/// validity dates and issuers are irrelevant: the pairing code is the trust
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

/// How long a link with both an address and a relay gives the direct
/// attempt before trying the relay too.
pub const RELAY_DELAY: Duration = Duration::from_millis(1500);

/// How a connection reaches its hub.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// Straight to the hub's address.
    Direct,
    /// Through the relay in the pairing link, with the same pinned session
    /// inside.
    Relay,
}

/// The more telling of two failed attempts. A refusal by the hub itself
/// and a certificate mismatch on the direct path keep their meaning.
fn either(direct: Error, relayed: Error) -> Error {
    match (direct, relayed) {
        (Error::Rejected, _) | (_, Error::Rejected) => Error::Rejected,
        (untrusted @ Error::Untrusted(_), _) => untrusted,
        (direct, relayed) => {
            Error::Unreachable(format!("{}; {}", detail(&direct), detail(&relayed)))
        }
    }
}

fn detail(error: &Error) -> String {
    match error {
        Error::Unreachable(e) => e.clone(),
        other => other.to_string(),
    }
}

/// Why a relayed attempt failed: the relay's own answer, or what came
/// after it let the device in.
enum RelayFailure {
    Dial(relay::DialError),
    Hub(Error),
}

impl RelayFailure {
    fn rejected(&self) -> bool {
        matches!(self, Self::Hub(Error::Rejected))
    }
}

impl From<Error> for RelayFailure {
    fn from(error: Error) -> Self {
        Self::Hub(error)
    }
}

impl From<RelayFailure> for Error {
    fn from(failure: RelayFailure) -> Self {
        match failure {
            RelayFailure::Dial(e) => Error::Unreachable(format!("through the relay: {e}")),
            RelayFailure::Hub(e) => e,
        }
    }
}

/// What kept each route [`Connection::open`] tried from the hub.
enum Failures {
    Direct(Error),
    Relay(RelayFailure),
    Both(Error, RelayFailure),
}

impl Failures {
    fn into_error(self) -> Error {
        match self {
            Self::Direct(e) => e,
            Self::Relay(r) => r.into(),
            Self::Both(e, r) => either(e, r.into()),
        }
    }

    fn into_unreached(self) -> check::Unreached {
        use check::Miss;
        let direct = |e: &Error| match e {
            Error::Rejected => Miss::Revoked,
            Error::Untrusted(_) => Miss::OtherHub,
            _ => Miss::NoHub,
        };
        let relayed = |r: &RelayFailure| match r {
            RelayFailure::Dial(relay::DialError::Refused(status)) => Miss::RelayRefused(*status),
            RelayFailure::Dial(relay::DialError::Failed(_)) => Miss::NoRelay,
            RelayFailure::Hub(Error::Rejected) => Miss::Revoked,
            RelayFailure::Hub(_) => Miss::NoHub,
        };
        let (direct, relay) = match &self {
            Self::Direct(e) => (Some(direct(e)), None),
            Self::Relay(r) => (None, Some(relayed(r))),
            Self::Both(e, r) => (Some(direct(e)), Some(relayed(r))),
        };
        check::Unreached {
            direct,
            relay,
            detail: detail(&self.into_error()),
        }
    }
}

/// What the hub sent.
pub enum Received {
    Message(ServerMessage),
    /// What the bot says on a voice call, as raw audio.
    Audio(Vec<u8>),
    /// A piece of an archive: the answer to the [`Command::Pull`] with
    /// this id.
    Chunk {
        id: u64,
        data: Vec<u8>,
    },
    /// A picture of a bot's browser this connection watches, and the JPEG.
    Frame {
        frame: BrowserFrame,
        jpeg: Vec<u8>,
    },
}

/// What the next binary message from the hub is.
enum Announced {
    /// The piece of an archive the request `id` asked for, `bytes` long.
    Chunk { id: u64, bytes: u32 },
    /// A frame's picture, `bytes` long. Boxed: it is rarer and larger.
    Frame {
        frame: Box<BrowserFrame>,
        bytes: u32,
    },
}

/// What a command was answered with, and the bytes that came with the
/// answer: a piece of an archive after [`ServerMessage::Chunk`], nothing
/// otherwise.
pub type Answer = (ServerMessage, Vec<u8>);

/// The refusal a command gets on this side when the hub is too old to
/// know it. Such a hub would close the connection on it.
pub(crate) fn unknown_to_hub() -> ServerMessage {
    ServerMessage::Failed {
        id: 0,
        message: "the hub on that machine is too old for this; update Miniphant there".into(),
        refusal: None,
    }
}

pub struct Connection {
    sink: SplitSink<Socket, Message>,
    source: SplitStream<Socket>,
    next_id: u64,
    control: bool,
    herdr_socket: String,
    protocol: u32,
    features: Vec<String>,
    route: Route,
    /// What the next binary message is, if the hub announced one.
    announced: Option<Announced>,
    /// When the hub last sent anything, a pong included.
    last_heard: Instant,
}

impl Connection {
    /// Connects to the hub at `addr` (`host:port`) as the device `code` was
    /// issued to.
    pub async fn connect(addr: &str, code: &PairingCode) -> Result<Self> {
        let direct = async {
            let tcp = TcpStream::connect(addr)
                .await
                .map_err(|e| Error::Unreachable(e.to_string()))?;
            let _ = tcp.set_nodelay(true);
            Ok(Box::new(tcp) as Box<dyn Io>)
        };
        Self::through(
            direct,
            addr,
            code,
            Route::Direct,
            Instant::now() + CONNECT_TIMEOUT,
        )
        .await
    }

    /// Connects to the hub of `code` through the relay `relay_host`.
    pub async fn connect_relay(relay_host: &str, code: &PairingCode) -> Result<Self> {
        Ok(Self::relayed(relay_host, code).await?)
    }

    /// Like [`connect_relay`](Self::connect_relay), keeping the relay's
    /// own refusal apart from what the hub did after it.
    async fn relayed(relay_host: &str, code: &PairingCode) -> Result<Self, RelayFailure> {
        // The relay and the session through it share the time an attempt has.
        let deadline = Instant::now() + CONNECT_TIMEOUT;
        let pipe = timeout_at(deadline, relay::connect(relay_host, code))
            .await
            .map_err(|_| RelayFailure::Dial(relay::DialError::Failed("timed out".into())))?
            .map_err(RelayFailure::Dial)?;
        let pipe = async { Ok(Box::new(pipe) as Box<dyn Io>) };
        Ok(Self::through(pipe, "mphantd", code, Route::Relay, deadline).await?)
    }

    /// Connects the way a pairing link says: directly when it has an
    /// address, and through its relay [`RELAY_DELAY`] later, or at once
    /// when there is no address or the direct attempt failed. The first to
    /// be welcomed by the hub wins; the other is dropped.
    pub async fn open(link: &PairingLink) -> Result<Self> {
        Self::race(link).await.map_err(Failures::into_error)
    }

    /// Connects once as [`open`](Self::open) does, from wherever the device
    /// is, and says how that went: the route and the access the hub
    /// granted, or what each route ran into. The connection is closed
    /// again.
    pub async fn check(link: &PairingLink) -> check::Checked {
        match Self::race(link).await {
            Ok(hub) => check::Checked::Reached {
                route: hub.route,
                control: hub.control,
            },
            Err(failures) => check::Checked::Unreached(failures.into_unreached()),
        }
    }

    async fn race(link: &PairingLink) -> Result<Self, Failures> {
        let code = &link.code;
        let Some(relay_host) = link.relay.as_deref() else {
            return Self::connect(&link.addr, code)
                .await
                .map_err(Failures::Direct);
        };
        if link.addr.is_empty() {
            return Self::relayed(relay_host, code)
                .await
                .map_err(Failures::Relay);
        }
        let direct = Self::connect(&link.addr, code);
        tokio::pin!(direct);
        let failed = tokio::select! {
            result = &mut direct => match result {
                Err(e) if !matches!(e, Error::Rejected) => e,
                done => return done.map_err(Failures::Direct),
            },
            () = sleep(RELAY_DELAY) => {
                let relayed = Self::relayed(relay_host, code);
                tokio::pin!(relayed);
                return tokio::select! {
                    result = &mut direct => match result {
                        Err(e) if !matches!(e, Error::Rejected) => {
                            relayed.await.map_err(|r| Failures::Both(e, r))
                        }
                        done => done.map_err(Failures::Direct),
                    },
                    result = &mut relayed => match result {
                        Err(r) if !r.rejected() => {
                            direct.await.map_err(|e| Failures::Both(e, r))
                        }
                        done => done.map_err(Failures::Relay),
                    },
                };
            }
        };
        Self::relayed(relay_host, code)
            .await
            .map_err(|r| Failures::Both(failed, r))
    }

    /// TLS pinned to the code's certificate over what `stream` opens, then
    /// the WebSocket upgrade with the device's secret, all by `deadline`.
    async fn through(
        stream: impl Future<Output = Result<Box<dyn Io>>>,
        host: &str,
        code: &PairingCode,
        route: Route,
        deadline: Instant,
    ) -> Result<Self> {
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let tls = ClientConfig::builder_with_provider(provider.clone())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(|e| Error::Protocol(e.to_string()))?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(Pinned {
                fingerprint: code.fingerprint,
                provider,
            }))
            .with_no_client_auth();

        let mut upgrade = format!("wss://{host}/")
            .into_client_request()
            .map_err(|e| Error::Unreachable(e.to_string()))?;
        let bearer = format!("Bearer {}", code.secret)
            .parse()
            .map_err(|_| Error::Protocol("pairing secret is not a header value".into()))?;
        upgrade.headers_mut().insert(AUTHORIZATION, bearer);
        let limits = WebSocketConfig::default()
            .max_message_size(Some(MAX_MESSAGE_BYTES))
            .max_frame_size(Some(MAX_MESSAGE_BYTES));

        let handshake = async {
            let stream = stream.await?;
            // The name is not checked; the verifier pins the certificate.
            let name = ServerName::try_from("mphantd").expect("static name is valid");
            let tls = TlsConnector::from(Arc::new(tls))
                .connect(name, stream)
                .await
                .map_err(|e| match route {
                    // Only TLS itself says the certificate is not the pinned
                    // one; a connection cut short says nothing about it.
                    Route::Direct
                        if e.get_ref().is_some_and(|inner| inner.is::<rustls::Error>()) =>
                    {
                        Error::Untrusted(e.to_string())
                    }
                    Route::Direct => Error::Unreachable(e.to_string()),
                    // A relay can always break the handshake; that must not
                    // make the app ask for a new pairing.
                    Route::Relay => Error::Unreachable(format!("through the relay: {e}")),
                })?;
            tokio_tungstenite::client_async_with_config(upgrade, tls, Some(limits))
                .await
                .map_err(|e| match e {
                    WsError::Http(r) if r.status() == StatusCode::UNAUTHORIZED => Error::Rejected,
                    e => Error::Protocol(e.to_string()),
                })
        };
        let (socket, _) = timeout_at(deadline, handshake)
            .await
            .map_err(|_| Error::Unreachable("timed out".into()))??;
        let (sink, source) = socket.split();
        let mut hub = Self {
            sink,
            source,
            next_id: 1,
            control: false,
            herdr_socket: String::new(),
            protocol: 0,
            features: Vec::new(),
            route,
            announced: None,
            last_heard: Instant::now(),
        };
        let welcome = timeout(CONNECT_TIMEOUT, hub.recv())
            .await
            .map_err(|_| Error::Unreachable("timed out".into()))??;
        let ServerMessage::Welcome {
            control,
            herdr_socket,
            protocol,
            features,
        } = welcome
        else {
            return Err(Error::Protocol("the hub did not introduce itself".into()));
        };
        hub.control = control;
        hub.herdr_socket = herdr_socket;
        hub.protocol = protocol;
        hub.features = features;
        Ok(hub)
    }

    /// How this connection reaches the hub.
    pub fn route(&self) -> Route {
        self.route
    }

    /// Whether the hub named `feature` when it welcomed this connection.
    pub fn has_feature(&self, feature: &str) -> bool {
        self.features.iter().any(|f| f == feature)
    }

    /// Whether this device may send prompts and keys and manage bots.
    pub fn control(&self) -> bool {
        self.control
    }

    /// The herdr socket the hub follows, as a path on the hub's machine.
    pub fn herdr_socket(&self) -> &str {
        &self.herdr_socket
    }

    /// Whether the hub knows this command. One it does not know must not
    /// be sent: the hub would close the connection.
    pub fn supports(&self, command: &Command) -> bool {
        command.since() <= self.protocol
    }

    /// The next thing from the hub: a message, what the bot says on a
    /// voice call, or a piece of an archive that was asked for.
    pub async fn receive(&mut self) -> Result<Received> {
        loop {
            let next = self.source.next().await;
            if matches!(next, Some(Ok(_))) {
                self.last_heard = Instant::now();
            }
            match next {
                None => return Err(Error::Closed("connection lost".into())),
                Some(Err(e)) => return Err(Error::Closed(e.to_string())),
                Some(Ok(Message::Close(frame))) => {
                    let reason = frame.map_or_else(String::new, |f| f.reason.to_string());
                    return Err(Error::Closed(reason));
                }
                Some(Ok(Message::Text(text))) => {
                    if self.announced.is_some() {
                        return Err(Error::Protocol(
                            "what the hub announced did not follow".into(),
                        ));
                    }
                    let message: ServerMessage =
                        serde_json::from_str(&text).map_err(|e| Error::Protocol(e.to_string()))?;
                    // Ids start at 1 and go up with each request: a reply
                    // to any other is to nothing this connection sent, and
                    // whoever waits for theirs would wait for ever.
                    if let Some(id) = message.reply_id()
                        && (id == 0 || id >= self.next_id)
                    {
                        return Err(Error::Protocol(format!(
                            "a reply to request {id}, which was never sent"
                        )));
                    }
                    match message {
                        // Kept here rather than awaited, so a caller that
                        // stops waiting in between loses nothing.
                        ServerMessage::Chunk { id, bytes } => {
                            self.announced = Some(Announced::Chunk { id, bytes });
                        }
                        ServerMessage::BrowserFrame { frame, bytes } => {
                            let frame = Box::new(frame);
                            self.announced = Some(Announced::Frame { frame, bytes });
                        }
                        message => return Ok(Received::Message(message)),
                    }
                }
                Some(Ok(Message::Binary(data))) => match self.announced.take() {
                    Some(Announced::Chunk { id, bytes }) if data.len() == bytes as usize => {
                        return Ok(Received::Chunk {
                            id,
                            data: data.into(),
                        });
                    }
                    Some(Announced::Frame { frame, bytes }) if data.len() == bytes as usize => {
                        return Ok(Received::Frame {
                            frame: *frame,
                            jpeg: data.into(),
                        });
                    }
                    Some(_) => {
                        return Err(Error::Protocol(
                            "what the hub announced has the wrong size".into(),
                        ));
                    }
                    None => return Ok(Received::Audio(data.into())),
                },
                Some(Ok(_)) => {}
            }
        }
    }

    /// The next message from the hub, skipping call audio. The first one is
    /// always the session list.
    pub async fn recv(&mut self) -> Result<ServerMessage> {
        loop {
            if let Received::Message(message) = self.receive().await? {
                return Ok(message);
            }
        }
    }

    /// When the hub last sent anything, a pong included.
    pub fn last_heard(&self) -> Instant {
        self.last_heard
    }

    /// Asks the hub for a sign of life; any message it sends next, a pong
    /// at least, is one.
    pub async fn ping(&mut self) -> Result<()> {
        self.sink
            .send(Message::Ping(Default::default()))
            .await
            .map_err(|e| Error::Closed(e.to_string()))
    }

    /// Sends what the microphone hears during a voice call: raw audio at
    /// [`mphant_protocol::CALL_SAMPLE_RATE`], mono, 16-bit little-endian.
    pub async fn send_audio(&mut self, audio: Vec<u8>) -> Result<()> {
        self.sink
            .send(Message::binary(audio))
            .await
            .map_err(|e| Error::Closed(e.to_string()))
    }

    /// Sends a command and returns the id its reply will carry.
    pub async fn send(&mut self, command: Command) -> Result<u64> {
        self.send_with(command, None).await
    }

    /// Sends a command and, right behind it, the bytes it speaks of: the
    /// piece of an archive for [`Command::Push`].
    pub async fn send_with(&mut self, command: Command, data: Option<Vec<u8>>) -> Result<u64> {
        let id = self.next_id;
        self.next_id += 1;
        let json = serde_json::to_string(&Request { id, command })
            .map_err(|e| Error::Protocol(e.to_string()))?;
        let closed = |e: WsError| Error::Closed(e.to_string());
        self.sink.send(Message::text(json)).await.map_err(closed)?;
        if let Some(data) = data {
            self.sink
                .send(Message::binary(data))
                .await
                .map_err(closed)?;
        }
        Ok(id)
    }

    /// Sends a command, with the bytes it speaks of if any, and waits for
    /// its answer, discarding what arrives in between. A command the hub
    /// is too old to know is answered here, with a refusal.
    pub async fn exchange(&mut self, command: Command, data: Option<Vec<u8>>) -> Result<Answer> {
        if !self.supports(&command) {
            return Ok((unknown_to_hub(), Vec::new()));
        }
        let sent = self.send_with(command, data).await?;
        loop {
            match self.receive().await? {
                Received::Message(message) if message.reply_id() == Some(sent) => {
                    return Ok((message, Vec::new()));
                }
                Received::Chunk { id, data } if id == sent => {
                    let bytes = data.len() as u32;
                    return Ok((ServerMessage::Chunk { id, bytes }, data));
                }
                _ => {}
            }
        }
    }

    /// Sends a command and waits for its reply, discarding session updates
    /// that arrive in between. Clients that display sessions should use
    /// [`send`](Self::send) and [`recv`](Self::recv) instead.
    pub async fn call(&mut self, command: Command) -> Result<ServerMessage> {
        Ok(self.exchange(command, None).await?.0)
    }
}
