//! A hub played by the tests: TLS 1.3 with a fresh certificate the pairing
//! code pins, the WebSocket upgrade and the welcome, and after that only
//! what a test sends itself.

// Each test crate that includes this module uses a part of it.
#![allow(dead_code)]

use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use mphant_client::{DeviceAdded, Machine, Notice, Observer, Route, Status};
use mphant_protocol::login::{Address, Login, Reach};
use mphant_protocol::stream::Frame;
use mphant_protocol::{ChatMessage, Introduced, PROTOCOL_VERSION, Request, ServerMessage};
use rustls::client::danger::HandshakeSignatureValid;
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer, UnixTime};
use rustls::server::WebPkiClientVerifier;
use rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use rustls::{DigitallySignedStruct, DistinguishedName, ServerConfig, SignatureScheme};
use sha2::{Digest, Sha256};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;

pub const WAIT: Duration = Duration::from_secs(30);

pub type Ws = WebSocketStream<TlsStream<TcpStream>>;

/// Takes whatever key a device shows.
#[derive(Debug)]
struct AnyKey;

impl ClientCertVerifier for AnyKey {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: UnixTime,
    ) -> Result<ClientCertVerified, rustls::Error> {
        Ok(ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![SignatureScheme::ED25519]
    }

    fn requires_raw_public_keys(&self) -> bool {
        true
    }
}

/// A hub that answers nothing by itself.
pub struct Hub {
    listener: TcpListener,
    tls: TlsAcceptor,
    pub login: Login,
}

impl Hub {
    pub async fn start() -> Self {
        Self::with(WebPkiClientVerifier::no_client_auth()).await
    }

    /// One for devices on other machines, which show their keys:
    /// [`Hub::login_from_afar`].
    pub async fn for_others() -> Self {
        Self::with(Arc::new(AnyKey)).await
    }

    async fn with(devices: Arc<dyn ClientCertVerifier>) -> Self {
        let generated = rcgen::generate_simple_self_signed(vec!["mphantd".to_owned()]).unwrap();
        let certificate = CertificateDer::from(generated.cert.der().to_vec());
        let key = PrivatePkcs8KeyDer::from(generated.signing_key.serialize_der());
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])
            .unwrap()
            .with_client_cert_verifier(devices)
            .with_single_cert(vec![certificate.clone()], key.into())
            .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let login = Login {
            reach: Reach::Local(listener.local_addr().unwrap()),
            fingerprint: Sha256::digest(&certificate).into(),
            secret: [0; 32],
        };
        Self {
            listener,
            tls: TlsAcceptor::from(Arc::new(config)),
            login,
        }
    }

    /// The client's next connection, welcomed.
    pub async fn accept(&self) -> Ws {
        self.accept_as(PROTOCOL_VERSION).await
    }

    /// The same, by a hub of another version.
    pub async fn accept_as(&self, protocol: u32) -> Ws {
        let comes = async {
            loop {
                let (tcp, _) = self.listener.accept().await.unwrap();
                // One that the client gave up since is none.
                if let Ok(tls) = self.tls.accept(tcp).await
                    && let Ok(ws) = tokio_tungstenite::accept_async(tls).await
                {
                    return ws;
                }
            }
        };
        let comes = timeout(WAIT, comes).await;
        let mut ws = comes.expect("the client never came back");
        let welcome = ServerMessage::Welcome {
            control: true,
            protocol,
            version: None,
        };
        send(&mut ws, &welcome).await;
        ws
    }

    /// The login of a device on another machine, as far as this one plays it:
    /// up to its first words.
    pub fn login_from_afar(&self) -> Login {
        let addr = self.listener.local_addr().unwrap();
        let address = Address {
            port: addr.port(),
            name: None,
            ips: vec![addr.ip()],
        };
        Login {
            reach: Reach::Peer(address),
            ..self.login.clone()
        }
    }

    /// The client's next connection, which it ends over the certificate.
    pub async fn not_trusted(&self) {
        let tcp = self.ignore().await;
        assert!(self.tls.accept(tcp).await.is_err(), "it was trusted");
    }

    /// The client's next connection, left without an answer.
    pub async fn ignore(&self) -> TcpStream {
        let (tcp, _) = timeout(WAIT, self.listener.accept())
            .await
            .expect("the client never came")
            .unwrap();
        tcp
    }
}

pub async fn send(ws: &mut Ws, message: &ServerMessage) {
    let text = serde_json::to_string(message).unwrap();
    ws.send(Message::text(text)).await.unwrap();
}

/// Sends a terminal's or a file's bytes.
pub async fn send_data(ws: &mut Ws, channel: u32, bytes: &[u8]) {
    let frame = Frame::Data { channel, bytes };
    ws.send(Message::binary(frame.write())).await.unwrap();
}

/// What the device sent.
#[derive(Debug, PartialEq)]
pub enum Sent {
    Request(Box<Request>),
    Data(u32, Vec<u8>),
    Credit(u32, u32),
    End(u32),
}

/// The next thing from the device.
pub async fn sent(ws: &mut Ws) -> Sent {
    timeout(WAIT, async {
        loop {
            match ws.next().await.unwrap().unwrap() {
                Message::Text(text) => {
                    return Sent::Request(Box::new(serde_json::from_str(&text).unwrap()));
                }
                Message::Binary(message) => match Frame::read(&message).unwrap() {
                    Frame::Data { channel, bytes } => return Sent::Data(channel, bytes.to_vec()),
                    Frame::Credit { channel, bytes } => return Sent::Credit(channel, bytes),
                    Frame::End { channel } => return Sent::End(channel),
                },
                _ => {}
            }
        }
    })
    .await
    .expect("the device sent nothing")
}

/// The next thing from the device, which is a request.
pub async fn request(ws: &mut Ws) -> Request {
    match sent(ws).await {
        Sent::Request(request) => *request,
        other => panic!("{other:?} instead of a request"),
    }
}

pub fn done(id: u64) -> ServerMessage {
    ServerMessage::Done { id, notice: None }
}

/// An observer that hears nothing.
pub struct Deaf;

impl Observer for Deaf {
    fn status_changed(&self, _: Status) {}
    fn machine_changed(&self, _: Machine) {}
    fn notice(&self, _: Notice) {}
    fn session_chat_message(&self, _: String, _: ChatMessage) {}
    fn session_chat_cleared(&self, _: String) {}
    fn notices_seen(&self, _: Vec<u64>) {}
    fn route_changed(&self, _: Route) {}
    fn login_changed(&self, _: Login) {}
    fn device_added(&self, _: DeviceAdded) {}
    fn introduced(&self, _: Vec<Introduced>) {}
    fn asked(&self, _: Option<mphant_client::WantsIn>) {}
    fn let_back(&self, _: mphant_protocol::Introduced) {}
    fn visible(&self, _: Option<String>) {}
}
