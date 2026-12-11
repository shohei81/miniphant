//! Miniphant client core: an authenticated, certificate-pinned connection to
//! a hub. The CLI and the native apps all connect through this crate.

mod client;
mod transfer;

pub use client::{Client, KeepAlive, Machine, Notice, Observer, Status};
pub use transfer::{ImportChoices, Imported, TransferError, Transport, export_bot, import_bot};

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use mphant_protocol::{Command, MAX_MESSAGE_BYTES, PairingCode, Request, ServerMessage};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{CertificateError, ClientConfig, DigitallySignedStruct, SignatureScheme};
use sha2::{Digest, Sha256};
use tokio::net::TcpStream;
use tokio::time::{Instant, timeout};
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::{StatusCode, header::AUTHORIZATION};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};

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

type Socket = WebSocketStream<TlsStream<TcpStream>>;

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
    }
}

pub struct Connection {
    sink: SplitSink<Socket, Message>,
    source: SplitStream<Socket>,
    next_id: u64,
    control: bool,
    herdr_socket: String,
    protocol: u32,
    /// The request whose piece of an archive is the next binary message,
    /// and how long the hub said it is.
    announced: Option<(u64, u32)>,
    /// When the hub last sent anything, a pong included.
    last_heard: Instant,
}

impl Connection {
    /// Connects to the hub at `addr` (`host:port`) as the device `code` was
    /// issued to.
    pub async fn connect(addr: &str, code: &PairingCode) -> Result<Self> {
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

        let mut upgrade = format!("wss://{addr}/")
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
            let tcp = TcpStream::connect(addr)
                .await
                .map_err(|e| Error::Unreachable(e.to_string()))?;
            // The name is not checked; the verifier pins the certificate.
            let name = ServerName::try_from("mphantd").expect("static name is valid");
            let tls = TlsConnector::from(Arc::new(tls))
                .connect(name, tcp)
                .await
                .map_err(|e| Error::Untrusted(e.to_string()))?;
            tokio_tungstenite::client_async_with_config(upgrade, tls, Some(limits))
                .await
                .map_err(|e| match e {
                    WsError::Http(r) if r.status() == StatusCode::UNAUTHORIZED => Error::Rejected,
                    e => Error::Protocol(e.to_string()),
                })
        };
        let (socket, _) = timeout(CONNECT_TIMEOUT, handshake)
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
        } = welcome
        else {
            return Err(Error::Protocol("the hub did not introduce itself".into()));
        };
        hub.control = control;
        hub.herdr_socket = herdr_socket;
        hub.protocol = protocol;
        Ok(hub)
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
                            "a piece of an archive did not follow".into(),
                        ));
                    }
                    match serde_json::from_str(&text).map_err(|e| Error::Protocol(e.to_string()))? {
                        // Kept here rather than awaited, so a caller that
                        // stops waiting in between loses nothing.
                        ServerMessage::Chunk { id, bytes } => self.announced = Some((id, bytes)),
                        message => return Ok(Received::Message(message)),
                    }
                }
                Some(Ok(Message::Binary(data))) => match self.announced.take() {
                    Some((id, bytes)) if data.len() == bytes as usize => {
                        return Ok(Received::Chunk {
                            id,
                            data: data.into(),
                        });
                    }
                    Some(_) => {
                        return Err(Error::Protocol(
                            "a piece of an archive has the wrong size".into(),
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
