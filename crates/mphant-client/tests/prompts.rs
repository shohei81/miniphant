//! Prompts sent while the hub is away, or lost on their way to it: each goes
//! out once, in order, or comes back to the user.

mod common;

use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use common::{Hub, WAIT, Ws, done, request, send};
use mphant_client::{
    Client, DeviceAdded, Machine, Notice, Observer, PromptSink, Route, Status, Unsent,
    WaitingPrompt, WantsIn,
};
use mphant_protocol::login::Login;
use mphant_protocol::{
    ChatMessage, Command, Introduced, MAX_MESSAGE_BYTES, MeantFor, ServerMessage, Session,
    SessionStatus, Why,
};
use tokio::sync::mpsc;
use tokio::time::timeout;

#[derive(Debug, PartialEq)]
enum Heard {
    /// The prompts that wait, and whether each went out.
    Waiting(Vec<(String, bool)>),
    Returned(Vec<String>, Unsent),
}

struct Sink(mpsc::UnboundedSender<Heard>);

impl PromptSink for Sink {
    fn waiting(&self, prompts: Vec<WaitingPrompt>) {
        let prompts = prompts.into_iter().map(|p| (p.text, p.sent)).collect();
        let _ = self.0.send(Heard::Waiting(prompts));
    }
    fn returned(&self, prompts: Vec<WaitingPrompt>, why: Unsent) {
        let texts = prompts.into_iter().map(|p| p.text).collect();
        let _ = self.0.send(Heard::Returned(texts, why));
    }
}

fn waiting(prompts: &[(&str, bool)]) -> Heard {
    Heard::Waiting(prompts.iter().map(|&(t, sent)| (t.into(), sent)).collect())
}

fn returned(prompts: &[&str], why: Unsent) -> Heard {
    Heard::Returned(prompts.iter().map(|&text| text.into()).collect(), why)
}

fn refused(reason: &str) -> Unsent {
    let reason = reason.into();
    Unsent::Refused { reason }
}

/// Hears when the client lost its connection.
struct Down(mpsc::UnboundedSender<()>);

impl Observer for Down {
    fn status_changed(&self, status: Status) {
        if matches!(status, Status::Retrying(_)) {
            let _ = self.0.send(());
        }
    }
    fn machine_changed(&self, _: Machine) {}
    fn notice(&self, _: Notice) {}
    fn session_chat_message(&self, _: String, _: ChatMessage) {}
    fn session_chat_cleared(&self, _: String) {}
    fn notices_seen(&self, _: Vec<u64>) {}
    fn route_changed(&self, _: Route) {}
    fn login_changed(&self, _: Login) {}
    fn device_added(&self, _: DeviceAdded) {}
    fn introduced(&self, _: Vec<Introduced>) {}
    fn asked(&self, _: Option<WantsIn>) {}
    fn let_back(&self, _: Introduced) {}
    fn visible(&self, _: Option<String>) {}
}

struct App {
    client: Client,
    downs: mpsc::UnboundedReceiver<()>,
}

impl App {
    fn start(login: Login) -> Self {
        let (events, downs) = mpsc::unbounded_channel();
        let client = Client::start(login, None, Arc::new(Down(events)));
        Self { client, downs }
    }

    /// The hub hangs up, and the client knows.
    async fn lose(&mut self, ws: Ws) {
        drop(ws);
        timeout(WAIT, self.downs.recv())
            .await
            .expect("the client never noticed")
            .unwrap();
    }
}

/// The composer of one session.
struct Composer {
    session: &'static str,
    sink: Arc<Sink>,
    heard: mpsc::UnboundedReceiver<Heard>,
}

impl Composer {
    fn of(session: &'static str) -> Self {
        let (events, heard) = mpsc::unbounded_channel();
        let sink = Arc::new(Sink(events));
        Self {
            session,
            sink,
            heard,
        }
    }

    fn send(&self, client: &Client, text: &str) -> u64 {
        client.send_prompt(self.session.into(), text.into(), self.sink.clone())
    }

    /// Waits until the sink hears this; what it hears before is skipped.
    async fn hears(&mut self, wanted: Heard) {
        let mut heard = Vec::new();
        let found = timeout(WAIT, async {
            loop {
                let next = self.heard.recv().await.unwrap();
                if next == wanted {
                    return;
                }
                heard.push(next);
            }
        });
        if found.await.is_err() {
            panic!("heard {heard:?} and never {wanted:?}");
        }
    }
}

/// A prompt as the hub got it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Got {
    session: String,
    text: String,
    key: u64,
}

/// The next request, which is a prompt.
async fn prompt(ws: &mut Ws) -> (u64, Got) {
    let asked = request(ws).await;
    let Command::Prompt { session, text, key } = asked.command else {
        panic!("{:?} instead of a prompt", asked.command);
    };
    let key = key.expect("it has a key");
    (asked.id, Got { session, text, key })
}

/// Takes the next prompt and submits it. Returns its text.
async fn submit(ws: &mut Ws) -> String {
    let (id, got) = prompt(ws).await;
    send(ws, &done(id)).await;
    got.text
}

/// Asks for something that has an answer at once, so what the client sent
/// before it is all there is.
async fn nothing_more(client: &Client, ws: &mut Ws) {
    let (stopped, asked) = tokio::join!(client.stop("9".into()), async {
        let asked = request(ws).await;
        send(ws, &done(asked.id)).await;
        asked.command
    });
    stopped.unwrap().unwrap();
    let session = "9".into();
    assert_eq!(asked, Command::Stop { session });
}

#[tokio::test]
async fn prompts_sent_while_the_hub_is_away_go_out_in_order_once_it_is_back() {
    let hub = Hub::start().await;
    let mut app = App::start(hub.login.clone());
    let (mut one, mut two) = (Composer::of("1"), Composer::of("2"));
    app.lose(hub.accept().await).await;
    one.send(&app.client, "first");
    one.send(&app.client, "second");
    two.send(&app.client, "other");
    one.hears(waiting(&[("first", false), ("second", false)]))
        .await;

    app.client.reconnect();
    let mut ws = hub.accept().await;
    // The sessions do not wait for each other, but the second prompt does for
    // the first.
    let (first, got) = prompt(&mut ws).await;
    assert_eq!((&*got.session, &*got.text), ("1", "first"));
    assert_eq!(submit(&mut ws).await, "other");
    two.hears(waiting(&[])).await;
    one.hears(waiting(&[("first", true), ("second", false)]))
        .await;
    nothing_more(&app.client, &mut ws).await;

    send(&mut ws, &done(first)).await;
    assert_eq!(submit(&mut ws).await, "second");
    one.hears(waiting(&[("second", true)])).await;
    one.hears(waiting(&[])).await;
}

/// What a hub does with the keys it gets: one is typed once.
#[derive(Default)]
struct Typist {
    keys: HashSet<u64>,
    typed: Vec<String>,
}

impl Typist {
    fn take(&mut self, got: Got) {
        if self.keys.insert(got.key) {
            self.typed.push(got.text);
        }
    }
}

#[tokio::test]
async fn a_prompt_whose_answer_is_lost_is_typed_once() {
    for arrives in [true, false] {
        let hub = Hub::start().await;
        let mut app = App::start(hub.login.clone());
        let mut composer = Composer::of("1");
        let mut typist = Typist::default();
        let mut ws = hub.accept().await;
        composer.send(&app.client, "first");
        composer.hears(waiting(&[("first", true)])).await;
        if arrives {
            typist.take(prompt(&mut ws).await.1);
        }
        app.lose(ws).await;
        composer.send(&app.client, "second");
        composer
            .hears(waiting(&[("first", true), ("second", false)]))
            .await;

        app.client.reconnect();
        let mut ws = hub.accept().await;
        for _ in 0..2 {
            let (id, got) = prompt(&mut ws).await;
            typist.take(got);
            send(&mut ws, &done(id)).await;
        }
        composer.hears(waiting(&[])).await;
        nothing_more(&app.client, &mut ws).await;
        assert_eq!(typist.typed, ["first", "second"], "it arrived: {arrives}");
    }
}

#[tokio::test]
async fn a_prompt_can_be_taken_back_until_it_goes_out() {
    let hub = Hub::start().await;
    let mut app = App::start(hub.login.clone());
    let mut composer = Composer::of("1");
    app.lose(hub.accept().await).await;
    let wrong = composer.send(&app.client, "wrong");
    let right = composer.send(&app.client, "right");
    assert!(app.client.cancel_prompt(wrong).await);
    composer.hears(waiting(&[("right", false)])).await;
    assert!(!app.client.cancel_prompt(wrong).await, "it was taken back");

    app.client.reconnect();
    let mut ws = hub.accept().await;
    let (_, got) = prompt(&mut ws).await;
    assert_eq!((got.key, &*got.text), (right, "right"));
    assert!(!app.client.cancel_prompt(right).await);
    // Nor when nobody knows whether it arrived.
    app.lose(ws).await;
    assert!(!app.client.cancel_prompt(right).await);

    app.client.reconnect();
    let mut ws = hub.accept().await;
    let (again, got) = prompt(&mut ws).await;
    assert_eq!(got.key, right);
    // One that waits behind it can.
    let behind = composer.send(&app.client, "behind");
    assert!(app.client.cancel_prompt(behind).await);
    send(&mut ws, &done(again)).await;
    composer.hears(waiting(&[])).await;
    nothing_more(&app.client, &mut ws).await;
}

#[tokio::test]
async fn a_refused_prompt_comes_back_with_those_behind_it() {
    let hub = Hub::start().await;
    let app = App::start(hub.login.clone());
    let (mut asks, mut works) = (Composer::of("1"), Composer::of("2"));
    let mut ws = hub.accept().await;
    asks.send(&app.client, "first");
    asks.send(&app.client, "second");
    works.send(&app.client, "other");
    let (id, _) = prompt(&mut ws).await;
    let no = ServerMessage::Failed {
        id,
        message: "it is asking something".into(),
        why: None,
    };
    send(&mut ws, &no).await;
    asks.hears(returned(
        &["first", "second"],
        refused("it is asking something"),
    ))
    .await;
    asks.hears(waiting(&[])).await;
    assert_eq!(submit(&mut ws).await, "other");
    works.hears(waiting(&[])).await;

    // What is sent then goes out as ever.
    asks.send(&app.client, "third");
    assert_eq!(submit(&mut ws).await, "third");
    asks.hears(waiting(&[])).await;
    nothing_more(&app.client, &mut ws).await;
}

#[tokio::test]
async fn a_prompt_that_waited_for_too_long_comes_back() {
    let hub = Hub::start().await;
    let mut app = App::start(hub.login.clone());
    let (mut late, mut lost) = (Composer::of("1"), Composer::of("2"));
    let mut ws = hub.accept().await;
    let soon = SystemTime::now() + Duration::from_secs(5);
    app.client
        .send_prompt_until("2".into(), "sent".into(), soon, lost.sink.clone());
    assert_eq!(prompt(&mut ws).await.1.text, "sent");
    app.lose(ws).await;
    lost.hears(waiting(&[("sent", true)])).await;

    let soon = SystemTime::now() + Duration::from_secs(5);
    app.client
        .send_prompt_until("1".into(), "old".into(), soon, late.sink.clone());
    late.send(&app.client, "after it");
    late.hears(waiting(&[("old", false), ("after it", false)]))
        .await;
    late.hears(returned(&["old", "after it"], Unsent::Late))
        .await;
    late.hears(waiting(&[])).await;
    // Of one that went out nobody knows what became of it.
    lost.hears(returned(&["sent"], Unsent::Unknown)).await;

    app.client.reconnect();
    let mut ws = hub.accept().await;
    nothing_more(&app.client, &mut ws).await;
}

#[tokio::test]
async fn an_older_hub_gets_nothing_twice() {
    let hub = Hub::start().await;
    let mut app = App::start(hub.login.clone());
    let mut composer = Composer::of("1");
    let mut ws = hub.accept_as(20).await;
    composer.send(&app.client, "first");
    assert_eq!(prompt(&mut ws).await.1.text, "first");
    composer.send(&app.client, "second");
    composer
        .hears(waiting(&[("first", true), ("second", false)]))
        .await;
    app.lose(ws).await;
    // It would type the first again; the second it never got.
    composer.hears(returned(&["first"], Unsent::Unknown)).await;
    composer.hears(waiting(&[("second", false)])).await;

    app.client.reconnect();
    let mut ws = hub.accept_as(20).await;
    assert_eq!(submit(&mut ws).await, "second");
    composer.hears(waiting(&[])).await;
    nothing_more(&app.client, &mut ws).await;
}

#[tokio::test]
async fn nothing_waits_for_a_hub_that_will_not_come() {
    let hub = Hub::start().await;
    let mut login = hub.login.clone();
    login.fingerprint = [7; 32];
    let app = App::start(login);
    let mut composer = Composer::of("1");
    composer.send(&app.client, "first");
    hub.not_trusted().await;
    let came_back = async {
        loop {
            if let Heard::Returned(texts, why) = composer.heard.recv().await.unwrap() {
                return (texts, why);
            }
        }
    };
    let (texts, why) = timeout(WAIT, came_back).await.expect("it still waits");
    assert_eq!(texts, ["first"]);
    assert!(matches!(why, Unsent::Refused { .. }), "{why:?}");
}

#[tokio::test]
async fn a_prompt_no_message_holds_comes_back_at_once() {
    let hub = Hub::start().await;
    let app = App::start(hub.login.clone());
    let mut composer = Composer::of("1");
    let mut ws = hub.accept().await;
    composer.send(&app.client, &"\n".repeat(MAX_MESSAGE_BYTES / 2));
    composer.hears(waiting(&[])).await;
    composer.send(&app.client, "short");
    assert_eq!(submit(&mut ws).await, "short");
    composer.hears(waiting(&[])).await;
}

/// Session 1 with this agent in it.
fn session(agent: Option<&MeantFor>) -> ServerMessage {
    let session = Session {
        id: "1".into(),
        agent: agent.map(|agent| agent.agent.clone()),
        run: agent.and_then(|agent| agent.run.clone()),
        conversation: agent.and_then(|agent| agent.conversation.clone()),
        name: "web".into(),
        status: SessionStatus::Idle,
        title: None,
        cwd: None,
        chat: agent.is_some(),
        repo: None,
        branch: None,
        active_at: None,
        changes: None,
        model: None,
        effort: None,
        pinned: false,
        worktree: false,
        program: None,
        subagents: 0,
        context: None,
    };
    ServerMessage::Sessions {
        machine: "studio".into(),
        sessions: vec![session],
    }
}

/// It would type them to the shell.
#[tokio::test]
async fn an_older_hub_gets_no_words_for_an_agent_that_ended() {
    let agent = MeantFor {
        agent: "claude".into(),
        run: None,
        conversation: Some("abc".into()),
    };
    let hub = Hub::start().await;
    let mut app = App::start(hub.login.clone());
    let mut composer = Composer::of("1");
    let mut ws = hub.accept_as(21).await;
    told(&app.client, &mut ws, Some(&agent)).await;
    app.lose(ws).await;
    composer.send(&app.client, "one");
    composer.send(&app.client, "two");
    app.client.reconnect();
    let mut ws = hub.accept_as(21).await;
    // Nothing goes out before the hub told who is there.
    nothing_more(&app.client, &mut ws).await;
    told(&app.client, &mut ws, None).await;
    let ended = |reason: &Unsent| matches!(reason, Unsent::Refused { reason } if reason.why == Some(Why::NoSession));
    let back = async {
        loop {
            if let Heard::Returned(texts, why) = composer.heard.recv().await.unwrap() {
                return (texts, why);
            }
        }
    };
    let (texts, why) = timeout(WAIT, back).await.expect("they still wait");
    assert_eq!(texts, ["one", "two"]);
    assert!(ended(&why), "{why:?}");
    let refused = app.client.prompt("1".into(), "three".into()).await;
    assert_eq!(refused.unwrap().unwrap_err().why, Some(Why::NoSession));

    // Those for whom somebody is there go out as ever.
    told(&app.client, &mut ws, Some(&agent)).await;
    composer.send(&app.client, "four");
    assert_eq!(submit(&mut ws).await, "four");
}

/// Tells the client of session 1, and waits until it heard.
async fn told(client: &Client, ws: &mut Ws, agent: Option<&MeantFor>) {
    send(ws, &session(agent)).await;
    nothing_more(client, ws).await;
}

#[tokio::test]
async fn a_prompt_is_for_the_agent_that_was_there_when_it_was_written() {
    let agent = |name: &str, run: &str, conversation: Option<&str>| MeantFor {
        agent: name.into(),
        run: Some(run.into()),
        conversation: conversation.map(str::to_owned),
    };
    let first = agent("claude", "7-1", Some("abc"));
    let other = agent("codex", "9-2", None);
    let hub = Hub::start().await;
    let mut app = App::start(hub.login.clone());
    let composer = Composer::of("1");
    let mut ws = hub.accept().await;
    told(&app.client, &mut ws, Some(&first)).await;
    app.lose(ws).await;
    composer.send(&app.client, "one");
    composer.send(&app.client, "two");

    // Another one is there when the hub is back.
    app.client.reconnect();
    let mut ws = hub.accept().await;
    send(&mut ws, &session(Some(&other))).await;
    for text in ["one", "two"] {
        let asked = request(&mut ws).await;
        let is_it = matches!(&asked.command, Command::Prompt { text: sent, .. } if sent == text);
        assert!(is_it, "{asked:?}");
        assert_eq!(asked.meant_for.as_ref(), Some(&first));
        send(&mut ws, &done(asked.id)).await;
    }

    // What is written from here on is for that one, also in the moment after it
    // ended. A key is for whatever is there.
    nothing_more(&app.client, &mut ws).await;
    for (now, stops) in [(Some(&other), Some(&other)), (None, None)] {
        told(&app.client, &mut ws, now).await;
        composer.send(&app.client, "three");
        let asked = request(&mut ws).await;
        assert_eq!(asked.meant_for.as_ref(), Some(&other));
        send(&mut ws, &done(asked.id)).await;
        let (stopped, asked) = tokio::join!(app.client.stop("1".into()), async {
            let asked = request(&mut ws).await;
            send(&mut ws, &done(asked.id)).await;
            asked
        });
        stopped.unwrap().unwrap();
        assert_eq!(asked.meant_for.as_ref(), stops);
    }
}
