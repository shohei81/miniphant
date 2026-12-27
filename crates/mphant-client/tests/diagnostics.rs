//! The client's half of the diagnostics: which way it goes, how long the hub
//! takes to answer, and the connections that were lost.

mod common;

use std::sync::Arc;

use common::{Deaf, Hub, WAIT, request, send};
use futures_util::StreamExt;
use mphant_client::Client;
use mphant_client::diagnostics::Diagnosis;
use mphant_protocol::diagnostics::{ConnectionWay, Diagnostics};
use mphant_protocol::{Command, PROTOCOL_VERSION, ServerMessage, Trouble, Why};
use tokio::time::timeout;

fn report() -> Diagnostics {
    serde_json::from_value(serde_json::json!({
        "machine": "studio", "system": "linux x86_64", "version": "0.1.11",
        "protocol": PROTOCOL_VERSION, "now": 1000, "started_at": 400, "pid": 7,
        "paired": 0, "connections": [], "sessions": [], "troubles": [],
    }))
    .unwrap()
}

async fn diagnose(client: &Client) -> Diagnosis {
    let diagnosed = timeout(WAIT, client.diagnose()).await;
    diagnosed.expect("it never came back")
}

/// Both halves, from a hub that answers on `ws`.
async fn answered(client: &Client, ws: &mut common::Ws) -> Diagnosis {
    let answers = async {
        let asked = request(ws).await;
        assert_eq!(asked.command, Command::Diagnostics);
        let answer = ServerMessage::Diagnostics {
            id: asked.id,
            report: Box::new(report()),
        };
        send(ws, &answer).await;
        // The connection stays, and is read from.
        while ws.next().await.is_some() {}
    };
    tokio::select! {
        diagnosis = diagnose(client) => diagnosis,
        () = answers => panic!("the client hung up"),
    }
}

#[tokio::test]
async fn it_says_the_way_the_ping_and_why_a_connection_was_lost() {
    let hub = Hub::start().await;
    let client = Client::start(hub.login.clone(), None, Arc::new(Deaf));
    let mut ws = hub.accept().await;

    let first = answered(&client, &mut ws).await;
    assert_eq!(first.hub, Some(report()));
    let link = &first.link;
    assert_eq!(link.way, Some(ConnectionWay::Here));
    assert!(link.address.as_ref().unwrap().starts_with("127.0.0.1:"));
    assert_eq!(link.hub_protocol, Some(PROTOCOL_VERSION));
    assert_eq!((link.connections, link.lost.len()), (1, 0));
    assert!(link.ping_us > Some(0), "{link:?}");
    assert_eq!(link.problem, None);

    // The hub goes away, and the next attempt comes to nothing.
    ws.close(None).await.unwrap();
    drop(ws);
    let attempt = hub.ignore().await;
    let (alone, ()) = tokio::join!(diagnose(&client), async { drop(attempt) });
    assert_eq!((alone.link.way, alone.link.ping_us), (None, None));
    assert_eq!(alone.link.lost.len(), 1);
    assert_eq!(alone.hub, None);
    assert!(alone.link.problem.is_some() && alone.refused.is_some());
    let why = &alone.link.lost[0].why;
    for (japanese, lost) in [(false, "  lost: "), (true, "  切断: ")] {
        let text = alone.text(japanese);
        let line = text.lines().find(|line| line.starts_with(lost));
        assert!(line.is_some_and(|line| line.ends_with(&why.said)), "{text}");
    }

    // It is made anew, and says so.
    let mut ws = hub.accept().await;
    let again = answered(&client, &mut ws).await;
    assert_eq!((again.link.connections, again.link.lost.len()), (2, 1));
    assert_eq!(again.link.problem, None);
}

#[tokio::test]
async fn a_hub_that_is_too_old_is_told_from_one_that_is_away() {
    let hub = Hub::start().await;
    let client = Client::start(hub.login.clone(), None, Arc::new(Deaf));
    let mut ws = hub.accept_as(20).await;
    let diagnosis = tokio::select! {
        diagnosis = diagnose(&client) => diagnosis,
        asked = request(&mut ws) => panic!("it was asked {asked:?}"),
    };
    assert_eq!(diagnosis.link.way, Some(ConnectionWay::Here));
    assert_eq!(diagnosis.link.hub_protocol, Some(20));
    assert!(diagnosis.link.ping_us.is_some());
    // What helps, in the app's words, and then what was said.
    for (japanese, sentence) in [
        (false, "  answer: Update Miniphant on that machine"),
        (true, "  応答: 相手のマシンのMiniphantを更新してください"),
    ] {
        let text = diagnosis.text(japanese);
        assert!(text.contains(sentence), "{text}");
    }
    let why = diagnosis.refused.unwrap();
    assert_eq!(why.trouble, Trouble::Refused(Some(Why::Outdated)));
}
