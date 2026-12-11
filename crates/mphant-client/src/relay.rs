//! Reaching a relay: the outer WebSocket, which the hub and devices both
//! open, and a device's single pipe over it.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use mphant_protocol::relay::{self, MAX_DATA};
use mphant_protocol::{MAX_MESSAGE_BYTES, PairingCode, hex};
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, RootCertStore};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::time::{Instant, interval};
use tokio_rustls::TlsConnector;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::header::AUTHORIZATION;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};

use crate::pipe::{self, End, Out, Pipe};

/// How often each end pings the relay, which answers without waking up.
pub const PING: Duration = Duration::from_secs(30);
/// Silence after which the link to the relay counts as dead.
pub const DEAD: Duration = Duration::from_secs(70);

pub trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

/// A WebSocket to a relay.
pub type Outer = WebSocketStream<Box<dyn Io>>;

/// Why the relay could not be used.
#[derive(Debug, Clone)]
pub enum DialError {
    /// The relay answered with this HTTP status instead of a WebSocket.
    Refused(u16),
    /// Nothing usable answered.
    Failed(String),
}

impl fmt::Display for DialError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(403) => f.write_str("the relay does not admit this device"),
            Self::Refused(503) => f.write_str("the machine is not connected to the relay"),
            Self::Refused(429) => f.write_str("the relay's limits are reached"),
            Self::Refused(status) => write!(f, "the relay answered {status}"),
            Self::Failed(e) => f.write_str(e),
        }
    }
}

fn web_roots() -> Arc<ClientConfig> {
    let roots = RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("the provider supports the default versions")
        .with_root_certificates(roots)
        .with_no_client_auth();
    Arc::new(config)
}

/// Opens a WebSocket to `url` (see [`relay::url`]), with `authorization`
/// as the `Authorization` header. TLS to the relay is checked against the
/// web's root certificates compiled in here, so no platform store is
/// needed.
pub async fn dial(url: &str, authorization: Option<&str>) -> Result<Outer, DialError> {
    let failed = |e: &dyn fmt::Display| DialError::Failed(e.to_string());
    let mut request = url.into_client_request().map_err(|e| failed(&e))?;
    if let Some(value) = authorization {
        let value = value
            .parse()
            .map_err(|_| DialError::Failed("bad authorization".into()))?;
        request.headers_mut().insert(AUTHORIZATION, value);
    }
    let uri = request.uri();
    let secure = uri.scheme_str() == Some("wss");
    let host = uri
        .host()
        .ok_or_else(|| DialError::Failed("the relay has no host".into()))?
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_owned();
    let port = uri.port_u16().unwrap_or(if secure { 443 } else { 80 });
    let tcp = TcpStream::connect((host.as_str(), port))
        .await
        .map_err(|e| failed(&e))?;
    let _ = tcp.set_nodelay(true);
    let stream: Box<dyn Io> = if secure {
        let name = ServerName::try_from(host).map_err(|e| failed(&e))?;
        let tls = TlsConnector::from(web_roots())
            .connect(name, tcp)
            .await
            .map_err(|e| DialError::Failed(format!("the relay's certificate: {e}")))?;
        Box::new(tls)
    } else {
        Box::new(tcp)
    };
    let limits = WebSocketConfig::default()
        .max_message_size(Some(MAX_MESSAGE_BYTES))
        .max_frame_size(Some(MAX_MESSAGE_BYTES));
    let (socket, _) = tokio_tungstenite::client_async_with_config(request, stream, Some(limits))
        .await
        .map_err(|e| match e {
            WsError::Http(response) => DialError::Refused(response.status().as_u16()),
            e => failed(&e),
        })?;
    Ok(socket)
}

/// Asks the relay for a pipe to the hub of `code`, presenting the
/// admission value of the device's secret.
pub(crate) async fn connect(relay_host: &str, code: &PairingCode) -> Result<Pipe, DialError> {
    let url = relay::url(
        relay_host,
        &format!("hub/{}/connect", hex::encode(&code.fingerprint)),
    );
    let socket = dial(&url, Some(&relay::bearer(&code.secret))).await?;
    let (out, frames) = mpsc::unbounded_channel();
    let (pipe, end) = pipe::pipe(0, false, out);
    tokio::spawn(drive(socket, end, frames));
    Ok(pipe)
}

/// Moves a device's frames between its pipe and the relay until either
/// side ends.
async fn drive(socket: Outer, mut end: End, mut frames: mpsc::UnboundedReceiver<(u32, Out)>) {
    let (mut sink, mut source) = socket.split();
    let mut ping = interval(PING);
    ping.tick().await;
    let mut heard = Instant::now();
    loop {
        tokio::select! {
            message = source.next() => match message {
                Some(Ok(Message::Binary(frame))) => {
                    heard = Instant::now();
                    if frame.len() > 1 + MAX_DATA || end.frame(frame).is_err() {
                        break;
                    }
                }
                Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                Some(Ok(_)) => heard = Instant::now(),
            },
            frame = frames.recv() => {
                let message = match frame {
                    Some((_, Out::Frame(frame))) => {
                        let bytes = frame.len();
                        if sink.send(Message::binary(frame)).await.is_err() {
                            break;
                        }
                        end.sent(bytes);
                        continue;
                    }
                    Some((_, Out::Credit(grant, frame))) => {
                        end.granted(grant);
                        Message::binary(frame)
                    }
                    Some((_, Out::Close)) | None => {
                        let _ = sink.send(Message::Close(None)).await;
                        break;
                    }
                };
                if sink.send(message).await.is_err() {
                    break;
                }
            }
            _ = ping.tick() => {
                if heard.elapsed() > DEAD || sink.send(Message::Ping(Default::default())).await.is_err() {
                    break;
                }
            }
        }
    }
    end.close();
}
