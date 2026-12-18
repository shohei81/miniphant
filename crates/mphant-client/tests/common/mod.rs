//! A hub played by the tests: TLS 1.3 with a fresh certificate the pairing
//! code pins, the WebSocket upgrade and the welcome, and after that only
//! what a test sends itself.

// Each test crate that includes this module uses a part of it.
#![allow(dead_code)]

use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use mphant_protocol::{
    Command, PROTOCOL_VERSION, PairingCode, PairingLink, Request, ServerMessage,
};
use rustls::ServerConfig;
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use sha2::{Digest, Sha256};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;

pub const WAIT: Duration = Duration::from_secs(30);

pub type Ws = WebSocketStream<TlsStream<TcpStream>>;

/// A hub that answers nothing by itself.
pub struct Hub {
    listener: TcpListener,
    tls: TlsAcceptor,
    pub link: PairingLink,
}

impl Hub {
    pub async fn start() -> Self {
        let generated = rcgen::generate_simple_self_signed(vec!["mphantd".to_owned()]).unwrap();
        let certificate = CertificateDer::from(generated.cert.der().to_vec());
        let key = PrivatePkcs8KeyDer::from(generated.signing_key.serialize_der());
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![certificate.clone()], key.into())
            .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let link = PairingLink {
            addr: listener.local_addr().unwrap().to_string(),
            relay: None,
            code: PairingCode {
                fingerprint: Sha256::digest(&certificate).into(),
                secret: "0".repeat(64),
            },
        };
        Self {
            listener,
            tls: TlsAcceptor::from(Arc::new(config)),
            link,
        }
    }

    /// The client's next connection, welcomed.
    pub async fn accept(&self) -> Ws {
        let (tcp, _) = timeout(WAIT, self.listener.accept())
            .await
            .expect("the client never came back")
            .unwrap();
        let tls = self.tls.accept(tcp).await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(tls).await.unwrap();
        let welcome = ServerMessage::Welcome {
            control: true,
            herdr_socket: String::new(),
            protocol: PROTOCOL_VERSION,
            features: Vec::new(),
        };
        send(&mut ws, &welcome).await;
        ws
    }
}

pub async fn send(ws: &mut Ws, message: &ServerMessage) {
    let text = serde_json::to_string(message).unwrap();
    ws.send(Message::text(text)).await.unwrap();
}

/// The next request from the device, the relay it may follow answered on
/// the way.
pub async fn request(ws: &mut Ws) -> Request {
    timeout(WAIT, async {
        loop {
            let Message::Text(text) = ws.next().await.unwrap().unwrap() else {
                continue;
            };
            let request: Request = serde_json::from_str(&text).unwrap();
            if request.command != Command::FollowRelay {
                return request;
            }
            send(ws, &done(request.id)).await;
        }
    })
    .await
    .expect("the device sent nothing")
}

pub fn done(id: u64) -> ServerMessage {
    ServerMessage::Done { id, notice: None }
}
