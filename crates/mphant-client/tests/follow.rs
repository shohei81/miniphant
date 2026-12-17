//! The client follows its sessions again on each new connection; an app that
//! asks for them again there, as the apps do once connected, must not have
//! the hub read them twice (#59). A hub played here holds its answers, so
//! either order of the app's request and the hub's answer is certain.

use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use mphant_client::{Client, Machine, Notice, Observer, Status};
use mphant_protocol::{
    Approval, Bot, ChatMessage, Command, PROTOCOL_VERSION, PairingCode, PairingLink, Request, Role,
    ServerMessage,
};
use rustls::ServerConfig;
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use sha2::{Digest, Sha256};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::time::timeout;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;

const WAIT: Duration = Duration::from_secs(30);
const SESSION: &str = "s1";
const LIMIT: u32 = 10;

type Ws = WebSocketStream<TlsStream<TcpStream>>;

/// A hub that answers nothing by itself.
struct Hub {
    listener: TcpListener,
    tls: TlsAcceptor,
    link: PairingLink,
}

impl Hub {
    async fn start() -> Self {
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
    async fn accept(&self) -> Ws {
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

async fn send(ws: &mut Ws, message: &ServerMessage) {
    let text = serde_json::to_string(message).unwrap();
    ws.send(Message::text(text)).await.unwrap();
}

/// The next request from the device, the relay it may follow answered on
/// the way.
async fn request(ws: &mut Ws) -> Request {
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

fn follow() -> Command {
    Command::SessionChat {
        session: SESSION.into(),
        limit: LIMIT,
    }
}

/// Asked last, so the hub has seen everything the app asked before it.
fn fence() -> Command {
    Command::Notify {
        title: "t".into(),
        body: "b".into(),
    }
}

fn done(id: u64) -> ServerMessage {
    ServerMessage::Done { id, notice: None }
}

fn history(id: u64, messages: &[ChatMessage]) -> ServerMessage {
    ServerMessage::SessionHistory {
        id,
        session: SESSION.into(),
        messages: messages.to_vec(),
    }
}

fn conversation(answer: ServerMessage) -> Vec<ChatMessage> {
    let ServerMessage::SessionHistory { messages, .. } = answer else {
        panic!("answered with {answer:?} instead of the history");
    };
    messages
}

fn message(seq: u64, text: &str, done: bool) -> ChatMessage {
    ChatMessage {
        seq,
        at: 0,
        role: Role::Bot,
        text: text.into(),
        done,
        failed: false,
        problem: None,
        mark: None,
    }
}

#[derive(Debug, PartialEq)]
enum Seen {
    Connected,
    /// Connecting, or waiting to try again.
    Down,
    Message(ChatMessage),
    Cleared,
}

struct Recorder(mpsc::UnboundedSender<Seen>);

impl Observer for Recorder {
    fn status_changed(&self, status: Status) {
        let seen = match status {
            Status::Connected => Seen::Connected,
            _ => Seen::Down,
        };
        let _ = self.0.send(seen);
    }
    fn machine_changed(&self, _: Machine) {}
    fn bots_changed(&self, _: Vec<Bot>) {}
    fn approvals_changed(&self, _: Vec<Approval>) {}
    fn notice(&self, _: Notice) {}
    fn chat_message(&self, _: String, _: ChatMessage) {}
    fn chat_answered(&self, _: String, _: u64) {}
    fn chat_cleared(&self, _: String) {}
    fn session_chat_message(&self, _: String, message: ChatMessage) {
        let _ = self.0.send(Seen::Message(message));
    }
    fn session_chat_cleared(&self, _: String) {
        let _ = self.0.send(Seen::Cleared);
    }
    fn call_audio(&self, _: Vec<u8>) {}
    fn call_interrupted(&self) {}
    fn call_ended(&self, _: Option<String>) {}
}

/// What the observer heard about the session until the client was
/// connected again.
async fn reconnected(seen: &mut mpsc::UnboundedReceiver<Seen>) -> Vec<Seen> {
    let mut heard = Vec::new();
    timeout(WAIT, async {
        loop {
            match seen.recv().await.unwrap() {
                Seen::Connected => return,
                Seen::Down => {}
                other => heard.push(other),
            }
        }
    })
    .await
    .expect("never connected");
    heard
}

/// What the observer heard about the session so far.
fn heard(seen: &mut mpsc::UnboundedReceiver<Seen>) -> Vec<Seen> {
    std::iter::from_fn(|| seen.try_recv().ok())
        .filter(|s| !matches!(s, Seen::Connected | Seen::Down))
        .collect()
}

#[tokio::test]
async fn a_reconnect_has_a_followed_sessions_history_read_once() {
    let hub = Hub::start().await;
    let (events, mut seen) = mpsc::unbounded_channel();
    let client = Client::start(hub.link.clone(), Arc::new(Recorder(events)));

    // The app follows the session.
    let mut ws = hub.accept().await;
    reconnected(&mut seen).await;
    let first = [message(1, "one", true)];
    let (answer, ()) = tokio::join!(client.call(follow()), async {
        let asked = request(&mut ws).await;
        assert_eq!(asked.command, follow());
        send(&mut ws, &history(asked.id, &first)).await;
    });
    assert_eq!(conversation(answer.unwrap()), first);

    // The connection is lost; the client follows the session again on the
    // next one by itself, and the app asks again once connected, before the
    // hub has answered: the hub's one history answers the app, and nothing
    // reaches the observer.
    drop(ws);
    client.reconnect();
    let mut ws = hub.accept().await;
    reconnected(&mut seen).await;
    let resumed = request(&mut ws).await;
    assert_eq!(resumed.command, follow());
    let again = client.call(follow());
    tokio::pin!(again);
    assert!(futures_util::poll!(&mut again).is_pending());
    let second = [message(1, "one", true), message(2, "two", false)];
    let (fenced, ()) = tokio::join!(client.call(fence()), async {
        let next = request(&mut ws).await;
        assert_eq!(
            next.command,
            fence(),
            "the hub was asked for the session twice"
        );
        send(&mut ws, &history(resumed.id, &second)).await;
        send(&mut ws, &done(next.id)).await;
    });
    fenced.unwrap();
    assert_eq!(conversation(again.await.unwrap()), second);
    assert_eq!(heard(&mut seen), []);

    // Again, with the app asking after the hub answered and the conversation
    // went on: the observer has it as read anew, and the app is answered
    // with what it has become, without the hub.
    drop(ws);
    client.reconnect();
    let mut ws = hub.accept().await;
    assert_eq!(reconnected(&mut seen).await, []);
    let resumed = request(&mut ws).await;
    assert_eq!(resumed.command, follow());
    send(&mut ws, &history(resumed.id, &second)).await;
    let finished = message(2, "two", true);
    let update = ServerMessage::SessionChat {
        session: SESSION.into(),
        message: finished.clone(),
    };
    send(&mut ws, &update).await;
    let read_anew = [
        Seen::Cleared,
        Seen::Message(second[0].clone()),
        Seen::Message(second[1].clone()),
        Seen::Message(finished.clone()),
    ];
    let mut passed = Vec::new();
    timeout(WAIT, async {
        while passed.len() < read_anew.len() {
            match seen.recv().await.unwrap() {
                Seen::Connected | Seen::Down => {}
                other => passed.push(other),
            }
        }
    })
    .await
    .expect("the conversation was not passed on");
    assert_eq!(passed, read_anew);
    let answer = client.call(follow()).await.unwrap();
    assert_eq!(conversation(answer), [second[0].clone(), finished]);
    let (fenced, ()) = tokio::join!(client.call(fence()), async {
        let next = request(&mut ws).await;
        assert_eq!(
            next.command,
            fence(),
            "the hub was asked for the session twice"
        );
        send(&mut ws, &done(next.id)).await;
    });
    fenced.unwrap();
    assert_eq!(heard(&mut seen), []);
}
