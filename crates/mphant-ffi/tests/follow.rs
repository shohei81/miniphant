//! Following a session's conversation, as an app does that asks for one again
//! or gives up on it before the hub answered.

#[path = "../../mphant-client/tests/common/mod.rs"]
mod common;

use std::sync::Arc;
use std::thread;

use common::{WAIT, Ws, request, send};
use futures_util::poll;
use mphant_client::WantsIn;
use mphant_ffi::{
    Device, DeviceAdded, Hub, HubError, HubObserver, Machine, Notice, Route, SessionChatListener,
    Status, generate_device_key,
};
use mphant_protocol::{ChatMessage, Command, Introduced, Role, ServerMessage};
use tokio::sync::mpsc;
use tokio::time::timeout;

const SESSION: &str = "s1";

struct Deaf;

impl HubObserver for Deaf {
    fn status_changed(&self, _: Status) {}
    fn route_changed(&self, _: Route) {}
    fn machine_changed(&self, _: Machine) {}
    fn notice(&self, _: Notice) {}
    fn notices_seen(&self, _: Vec<u64>) {}
    fn login_changed(&self, _: String) {}
    fn device_added(&self, _: DeviceAdded) {}
    fn introduced(&self, _: Vec<Introduced>) {}
    fn let_back(&self, _: Introduced) {}
    fn asked(&self, _: Option<WantsIn>) {}
    fn visible(&self, _: Option<String>) {}
}

struct Listener(mpsc::UnboundedSender<String>);

impl SessionChatListener for Listener {
    fn message(&self, message: ChatMessage) {
        let _ = self.0.send(message.text);
    }
    fn cleared(&self) {}
}

/// What a listener hears, which ends once nothing can reach it any more.
struct Heard(mpsc::UnboundedReceiver<String>);

impl Heard {
    async fn next(&mut self) -> Option<String> {
        timeout(WAIT, self.0.recv()).await.expect("heard nothing")
    }
}

/// Follows the session with a listener of its own.
fn follow(
    hub: &Arc<Hub>,
) -> (
    impl Future<Output = Result<Vec<ChatMessage>, HubError>> + Send + 'static,
    Heard,
) {
    let (events, heard) = mpsc::unbounded_channel();
    let hub = hub.clone();
    let followed = async move {
        let listener = Arc::new(Listener(events));
        hub.follow_session(SESSION.into(), 10, listener).await
    };
    (followed, Heard(heard))
}

async fn connected() -> (Arc<Hub>, Ws) {
    let played = common::Hub::start().await;
    let device = Device::new(generate_device_key()).unwrap();
    let hub = Hub::connect(played.login.to_string(), device, Arc::new(Deaf)).unwrap();
    let ws = played.accept().await;
    (hub, ws)
}

/// The next request, which is to follow the session.
async fn asked(ws: &mut Ws) -> u64 {
    let asked = request(ws).await;
    let follow = Command::SessionChat {
        session: SESSION.into(),
        limit: 10,
    };
    assert_eq!(asked.command, follow);
    asked.id
}

fn history(id: u64) -> ServerMessage {
    ServerMessage::SessionHistory {
        id,
        session: SESSION.into(),
        messages: Vec::new(),
    }
}

fn said(text: &str) -> ServerMessage {
    ServerMessage::SessionChat {
        session: SESSION.into(),
        message: ChatMessage {
            seq: 1,
            at: 0,
            role: Role::Agent,
            text: text.into(),
            done: true,
            failed: false,
            step: None,
            files: Vec::new(),
        },
    }
}

#[tokio::test]
async fn a_follow_that_fails_takes_nothing_from_the_one_after_it() {
    let (hub, mut ws) = connected().await;
    let (older, _) = follow(&hub);
    let older = tokio::spawn(older);
    let refused = asked(&mut ws).await;
    let (newer, mut heard) = follow(&hub);
    let newer = tokio::spawn(newer);
    let taken = asked(&mut ws).await;

    send(&mut ws, &history(taken)).await;
    newer.await.unwrap().unwrap();
    let no = ServerMessage::Failed {
        id: refused,
        message: "no".into(),
        why: None,
    };
    send(&mut ws, &no).await;
    older.await.unwrap().unwrap_err();

    send(&mut ws, &said("still here")).await;
    assert_eq!(heard.next().await.as_deref(), Some("still here"));
    // Nor is the hub told to leave the session.
    tokio::spawn(async move { hub.seen(SESSION.into()).await });
    let seen = Command::Seen {
        session: SESSION.into(),
    };
    assert_eq!(request(&mut ws).await.command, seen);
}

#[tokio::test]
async fn a_follow_given_up_halfway_leaves_the_session() {
    let (hub, mut ws) = connected().await;
    let (given_up, mut unheard) = follow(&hub);
    let mut given_up = Box::pin(given_up);
    assert!(poll!(&mut given_up).is_pending());
    let late = asked(&mut ws).await;
    // As Kotlin lets go of it, on a thread that knows no runtime.
    thread::spawn(move || drop(given_up)).join().unwrap();
    let (anew, mut heard) = follow(&hub);
    let anew = tokio::spawn(anew);

    let leave = Command::LeaveSessionChat {
        session: SESSION.into(),
    };
    assert_eq!(request(&mut ws).await.command, leave);
    let taken = asked(&mut ws).await;
    send(&mut ws, &history(late)).await;
    send(&mut ws, &history(taken)).await;
    anew.await.unwrap().unwrap();
    send(&mut ws, &said("hello")).await;
    assert_eq!(heard.next().await.as_deref(), Some("hello"));
    assert_eq!(unheard.next().await, None);
}
