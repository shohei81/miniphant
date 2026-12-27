//! The client follows its sessions again on each new connection; an app that
//! asks for them again there, as the apps do once connected, must not have
//! the hub read them twice (#59). A hub played here holds its answers, so
//! either order of the app's request and the hub's answer is certain.

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::{Hub, WAIT, done, request, send};
use futures_util::FutureExt;
use mphant_client::{Client, DeviceAdded, KeepAlive, Machine, Notice, Observer, Route, Status};
use mphant_protocol::login::Login;
use mphant_protocol::{ChatMessage, Command, Introduced, Role, ServerMessage};
use tokio::sync::mpsc;
use tokio::time::timeout;

const SESSION: &str = "s1";
const LIMIT: u32 = 10;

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
        session: None,
    }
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
        role: Role::Agent,
        text: text.into(),
        done,
        failed: false,
        step: None,
        files: Vec::new(),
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
    fn notice(&self, _: Notice) {}
    fn session_chat_message(&self, _: String, message: ChatMessage) {
        let _ = self.0.send(Seen::Message(message));
    }
    fn session_chat_cleared(&self, _: String) {
        let _ = self.0.send(Seen::Cleared);
    }
    fn notices_seen(&self, _: Vec<u64>) {}
    fn route_changed(&self, _: Route) {}
    fn login_changed(&self, _: Login) {}
    fn device_added(&self, _: DeviceAdded) {}
    fn introduced(&self, _: Vec<Introduced>) {}
    fn asked(&self, _: Option<mphant_client::WantsIn>) {}
    fn let_back(&self, _: mphant_protocol::Introduced) {}
    fn visible(&self, _: Option<String>) {}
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
async fn a_conversation_nobody_asks_for_again_is_not_kept() {
    let hub = Hub::start().await;
    let (events, mut seen) = mpsc::unbounded_channel();
    let after = Duration::from_secs(1);
    let keep_alive = KeepAlive {
        after,
        ..KeepAlive::default()
    };
    let observer = Arc::new(Recorder(events));
    let client = Client::start_with(hub.login.clone(), None, observer, keep_alive);
    let mut ws = hub.accept().await;
    let messages = [message(1, "one", true)];
    let (answer, ()) = tokio::join!(client.call(follow()), async {
        let asked = request(&mut ws).await;
        send(&mut ws, &history(asked.id, &messages)).await;
    });
    answer.unwrap();

    // The app takes the conversation from what it observes, and does not ask
    // on the new connection.
    drop(ws);
    client.reconnect();
    let mut ws = hub.accept().await;
    let resumed = request(&mut ws).await;
    send(&mut ws, &history(resumed.id, &messages)).await;
    timeout(WAIT, async {
        while seen.recv().await != Some(Seen::Message(messages[0].clone())) {}
    })
    .await
    .expect("the conversation was not passed on");
    tokio::time::sleep(after * 3 / 2).await;

    // When it asks after all, the hub reads it.
    let read = [message(1, "one", true), message(2, "two", true)];
    let (answer, ()) = tokio::join!(client.call(follow()), async {
        let asked = request(&mut ws).await;
        assert_eq!(asked.command, follow());
        send(&mut ws, &history(asked.id, &read)).await;
    });
    assert_eq!(conversation(answer.unwrap()), read);
}

#[tokio::test]
async fn a_session_left_and_followed_again_has_the_later_history() {
    let hub = Hub::start().await;
    let (events, mut seen) = mpsc::unbounded_channel();
    let client = Client::start(hub.login.clone(), None, Arc::new(Recorder(events)));
    let mut ws = hub.accept().await;
    let (answer, ()) = tokio::join!(client.call(follow()), async {
        let asked = request(&mut ws).await;
        send(&mut ws, &history(asked.id, &[])).await;
    });
    answer.unwrap();
    drop(ws);
    client.reconnect();
    let mut ws = hub.accept().await;
    reconnected(&mut seen).await;
    let resumed = request(&mut ws).await;

    // Before the hub has answered the client, the app leaves the session and
    // comes back to it: the hub numbers its messages anew.
    let leave = Command::LeaveSessionChat {
        session: SESSION.into(),
    };
    let mut left = Box::pin(client.call(leave.clone()));
    assert!((&mut left).now_or_never().is_none());
    let mut again = Box::pin(client.call(follow()));
    assert!((&mut again).now_or_never().is_none());
    let earlier = [message(1, "one", true), message(2, "two", true)];
    send(&mut ws, &history(resumed.id, &earlier)).await;
    let asked = request(&mut ws).await;
    assert_eq!(asked.command, leave);
    send(&mut ws, &done(asked.id)).await;
    let asked = request(&mut ws).await;
    assert_eq!(asked.command, follow());
    let later = [message(1, "two", true)];
    send(&mut ws, &history(asked.id, &later)).await;
    left.await.unwrap();
    assert_eq!(conversation(again.await.unwrap()), later);
    assert_eq!(heard(&mut seen), []);
}

#[tokio::test]
async fn a_reconnect_has_a_followed_sessions_history_read_once() {
    let hub = Hub::start().await;
    let (events, mut seen) = mpsc::unbounded_channel();
    let client = Client::start(hub.login.clone(), None, Arc::new(Recorder(events)));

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

#[tokio::test]
async fn a_late_refusal_of_an_earlier_request_does_not_end_the_later_one() {
    let hub = Hub::start().await;
    let (events, _seen) = mpsc::unbounded_channel();
    let client = Client::start(hub.login.clone(), None, Arc::new(Recorder(events)));
    let mut ws = hub.accept().await;
    let mut earlier = Box::pin(client.call(follow()));
    assert!((&mut earlier).now_or_never().is_none());
    let (later, ()) = tokio::join!(client.call(follow()), async {
        let refused = request(&mut ws).await;
        let answered = request(&mut ws).await;
        send(&mut ws, &history(answered.id, &[])).await;
        let failed = ServerMessage::Failed {
            id: refused.id,
            message: "it could not be read".into(),
            why: None,
        };
        send(&mut ws, &failed).await;
    });
    assert_eq!(conversation(later.unwrap()), []);
    let refused = earlier.await.unwrap();
    assert!(
        matches!(refused, ServerMessage::Failed { .. }),
        "{refused:?}"
    );

    drop(ws);
    client.reconnect();
    let mut ws = hub.accept().await;
    let mut fenced = Box::pin(client.call(fence()));
    assert!((&mut fenced).now_or_never().is_none());
    let next = request(&mut ws).await;
    assert_eq!(next.command, follow(), "it is not followed any more");
}

#[tokio::test]
async fn a_session_left_while_the_connection_is_down_is_not_followed_again() {
    let hub = Hub::start().await;
    let (events, mut seen) = mpsc::unbounded_channel();
    let client = Client::start(hub.login.clone(), None, Arc::new(Recorder(events)));
    let mut ws = hub.accept().await;
    reconnected(&mut seen).await;
    let (answer, ()) = tokio::join!(client.call(follow()), async {
        let asked = request(&mut ws).await;
        send(&mut ws, &history(asked.id, &[])).await;
    });
    answer.unwrap();

    drop(ws);
    let down = timeout(WAIT, seen.recv()).await.unwrap();
    assert_eq!(down, Some(Seen::Down));
    let leave = Command::LeaveSessionChat {
        session: SESSION.into(),
    };
    client.call(leave).await.unwrap_err();
    client.reconnect();
    let mut ws = hub.accept().await;
    let (fenced, ()) = tokio::join!(client.call(fence()), async {
        let next = request(&mut ws).await;
        assert_eq!(next.command, fence(), "the session is followed again");
        send(&mut ws, &done(next.id)).await;
    });
    fenced.unwrap();
}
