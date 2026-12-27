//! A reply carries the id of the request it answers. One to a request this
//! connection already finished with is late and dropped; one to a request
//! it never sent ends the connection, rather than leave the caller waiting
//! for an answer that took another id.

mod common;

use std::sync::Arc;

use common::{Deaf, Hub, WAIT, done, request, send};
use mphant_client::{Answered, Client, Connection, Error, StepDetail};
use mphant_protocol::{AgentCommand, Command, NewSession, NewWorktree, ServerMessage};
use tokio::time::timeout;

#[tokio::test]
async fn a_late_reply_is_dropped_and_one_never_asked_for_fails() {
    let hub = Hub::start().await;
    let login = hub.login.clone();
    let device = tokio::spawn(async move {
        let mut connection = Connection::open(&login, None).await.unwrap();
        let first = connection
            .call(Command::Usage { zone: None })
            .await
            .unwrap();
        let second = connection
            .call(Command::Usage { zone: None })
            .await
            .unwrap();
        let third = connection.call(Command::Usage { zone: None }).await;
        (first, second, third)
    });
    let mut ws = hub.accept().await;

    let first = request(&mut ws).await;
    send(&mut ws, &done(first.id)).await;
    let second = request(&mut ws).await;
    // The first again, late: dropped, and the second still answered.
    send(&mut ws, &done(first.id)).await;
    send(&mut ws, &done(second.id)).await;
    let third = request(&mut ws).await;
    send(&mut ws, &done(third.id + 1)).await;

    let (a, b, c) = timeout(WAIT, device)
        .await
        .expect("the device hung")
        .unwrap();
    assert_eq!(a, done(first.id));
    assert_eq!(b, done(second.id));
    match c {
        Err(Error::Protocol(e)) => assert!(e.contains("never sent"), "{e}"),
        other => panic!("expected a protocol error, got {other:?}"),
    }
}

#[tokio::test]
async fn a_reply_to_request_zero_fails() {
    let hub = Hub::start().await;
    let login = hub.login.clone();
    let device = tokio::spawn(async move {
        let mut connection = Connection::open(&login, None).await.unwrap();
        connection.call(Command::Usage { zone: None }).await
    });
    let mut ws = hub.accept().await;
    request(&mut ws).await;
    send(&mut ws, &done(0)).await;
    let reply = timeout(WAIT, device)
        .await
        .expect("the device hung")
        .unwrap();
    assert!(matches!(reply, Err(Error::Protocol(_))), "{reply:?}");
}

/// A hub that does not know a command takes it for a broken connection.
#[tokio::test]
async fn a_hub_is_not_sent_what_it_is_too_old_for() {
    let old = |answer: Result<(), mphant_client::Refusal>| {
        let why = answer.unwrap_err();
        assert!(why.message.contains("update Miniphant on"), "{why}");
    };
    let hub = Hub::start().await;
    let client = Client::start(hub.login.clone(), None, Arc::new(Deaf));
    let mut ws = hub.accept_as(18).await;
    let asked = async {
        old(client.conversations(9).await.unwrap().map(|_| ()));
        let model = Some("opus".to_owned());
        old(client.set_model("3".into(), model, None).await.unwrap());
        let written = client.write_conversation("3".into()).await;
        old(written.unwrap().map(|_| ()));
        let found = client.find_conversations("login".into(), 9).await;
        old(found.unwrap().map(|_| ()));
        // It would open one in the folder itself, and leave the tree there.
        let apart = NewSession {
            worktree: Some(NewWorktree::default()),
            ..NewSession::default()
        };
        old(client.new_session(apart).await.unwrap().map(|_| ()));
        old(client.close_session("3".into(), true).await.unwrap());
        // The connection is there as before.
        client.stop("3".into()).await.unwrap().unwrap();
    };
    let ((), ()) = tokio::join!(asked, async {
        let first = request(&mut ws).await;
        let session = "3".to_owned();
        assert_eq!(first.command, Command::Stop { session });
        send(&mut ws, &done(first.id)).await;
    });

    let login = hub.login.clone();
    let (connection, mut ws) = tokio::join!(Connection::open(&login, None), hub.accept_as(18));
    let mut connection = connection.unwrap();
    let kept = connection.call(Command::Conversations { limit: 9 }).await;
    let kept = mphant_client::replies::conversations(kept.unwrap());
    old(kept.unwrap().map(|_| ()));
    let (used, ()) = tokio::join!(connection.call(Command::Usage { zone: None }), async {
        let first = request(&mut ws).await;
        assert_eq!(first.command, Command::Usage { zone: None });
        send(&mut ws, &done(first.id)).await;
    });
    used.unwrap();
}

#[tokio::test]
async fn an_agents_commands_are_read_and_its_work_is_stopped() {
    let hub = Hub::start().await;
    let client = Client::start(hub.login.clone(), None, Arc::new(Deaf));
    let mut ws = hub.accept().await;
    let model = AgentCommand {
        name: "/model".into(),
        detail: "Switch the model".into(),
    };
    let session = "3".to_owned();
    let (commands, ()) = tokio::join!(client.agent_commands(session.clone()), async {
        let asked = request(&mut ws).await;
        let session = session.clone();
        assert_eq!(asked.command, Command::AgentCommands { session });
        let answer = ServerMessage::AgentCommands {
            id: asked.id,
            session: "3".into(),
            commands: vec![model.clone()],
        };
        send(&mut ws, &answer).await;
    });
    assert_eq!(commands.unwrap(), Ok(vec![model]));
    let (stopped, ()) = tokio::join!(client.stop(session.clone()), async {
        let asked = request(&mut ws).await;
        let session = session.clone();
        assert_eq!(asked.command, Command::Stop { session });
        send(&mut ws, &done(asked.id)).await;
    });
    assert_eq!(stopped.unwrap(), Ok(()));
}

#[tokio::test]
async fn own_words_go_with_an_answer_and_a_step_is_read_whole() {
    let hub = Hub::start().await;
    let client = Client::start(hub.login.clone(), None, Arc::new(Deaf));
    let mut ws = hub.accept().await;
    let (keys, text) = (vec!["4".to_owned()], Some("Only the tests".to_owned()));
    let answer = client.answer("3".into(), "s".into(), keys.clone(), text.clone());
    let (answered, ()) = tokio::join!(answer, async {
        let asked = request(&mut ws).await;
        let answer = Command::Answer {
            session: "3".into(),
            seen: "s".into(),
            keys,
            text,
        };
        assert_eq!(asked.command, answer);
        send(&mut ws, &done(asked.id)).await;
    });
    assert_eq!(answered.unwrap(), Ok(Answered::Pressed));

    let (detail, ()) = tokio::join!(client.step_detail("3".into(), 7), async {
        let asked = request(&mut ws).await;
        let step = Command::StepDetail {
            session: "3".into(),
            seq: 7,
        };
        assert_eq!(asked.command, step);
        let answer = ServerMessage::StepDetail {
            id: asked.id,
            session: "3".into(),
            seq: 7,
            input: "cargo test".into(),
            output: Some("ok".into()),
            cut: true,
        };
        send(&mut ws, &answer).await;
    });
    let expected = StepDetail {
        input: "cargo test".into(),
        output: Some("ok".into()),
        cut: true,
    };
    assert_eq!(detail.unwrap(), Ok(expected));
}
