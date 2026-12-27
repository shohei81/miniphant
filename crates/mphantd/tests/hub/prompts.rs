//! Prompts with a key: a device that did not hear the answer sends one again,
//! and the hub types it once.

use std::fs;
use std::path::Path;
use std::time::Duration;

use mphant_client::Connection;
use mphant_protocol::login::Login;
use mphant_protocol::{ChatMessage, Command, NewSession, Role, ServerMessage, Why};
use tokio::time::{sleep, timeout};

use crate::common::{Home, Hub, WAIT, at, pair};

/// The connection of a device to the hub that runs now.
async fn connect(hub: &Hub, login: &Login) -> Connection {
    let login = at(&hub.addr, login.clone());
    Connection::open(&login, None).await.unwrap()
}

async fn ask(device: &mut Connection, command: Command) -> ServerMessage {
    let asked = format!("{command:?}");
    timeout(WAIT, device.call(command))
        .await
        .unwrap_or_else(|_| panic!("no answer to {asked}"))
        .unwrap()
}

async fn open(device: &mut Connection, folder: &Path, harness: Option<&str>) -> String {
    let open = Command::NewSession(NewSession {
        cwd: folder.to_str().unwrap().into(),
        harness: harness.map(str::to_owned),
        ..NewSession::default()
    });
    match ask(device, open).await {
        ServerMessage::SessionOpened { session, .. } => session,
        answer => panic!("{answer:?}"),
    }
}

fn prompt(session: &str, text: &str, key: u64) -> Command {
    Command::Prompt {
        session: session.into(),
        text: text.into(),
        key: Some(key),
    }
}

async fn typed(device: &mut Connection, prompt: Command) {
    let answer = ask(device, prompt).await;
    assert!(matches!(answer, ServerMessage::Done { .. }), "{answer:?}");
}

async fn refused(device: &mut Connection, prompt: Command) -> (String, Option<Why>) {
    match ask(device, prompt).await {
        ServerMessage::Failed { message, why, .. } => (message, why),
        answer => panic!("{answer:?}"),
    }
}

/// The lines of the file once `last` is among them.
async fn lines(file: &Path, last: &str) -> Vec<String> {
    let written = async {
        loop {
            let text = fs::read_to_string(file).unwrap_or_default();
            if text.lines().any(|line| line == last) {
                return text.lines().map(str::to_owned).collect();
            }
            sleep(Duration::from_millis(20)).await;
        }
    };
    let Ok(lines) = timeout(WAIT, written).await else {
        panic!("{last:?} is not in {:?}", fs::read_to_string(file));
    };
    lines
}

/// What the user said in the conversation, once `last` is among it.
async fn said(device: &mut Connection, session: &str, last: &str) -> Vec<String> {
    let asked = async {
        loop {
            let chat = Command::SessionChat {
                session: session.into(),
                limit: 100,
            };
            if let ServerMessage::SessionHistory { messages, .. } = ask(device, chat).await {
                let user = |message: &ChatMessage| message.role == Role::User;
                let said = messages.into_iter().filter(user);
                let said: Vec<_> = said.map(|message| message.text).collect();
                if said.iter().any(|text| text == last) {
                    return said;
                }
            }
            sleep(Duration::from_millis(50)).await;
        }
    };
    timeout(WAIT, asked)
        .await
        .unwrap_or_else(|_| panic!("nobody said {last:?}"))
}

#[tokio::test]
async fn one_key_of_a_device_is_typed_once() {
    let home = Home::new("once");
    let hub = Hub::start(&home).await;
    let laptop = pair(&home.0, "laptop", true);
    let phone = pair(&home.0, "phone", true);
    let mut first = connect(&hub, &laptop).await;
    let mut second = connect(&hub, &laptop).await;
    let mut other = connect(&hub, &phone).await;
    let session = open(&mut first, &home.project(), None).await;

    // Both ask before the first has its answer, as after a connection that
    // broke meanwhile.
    let once = prompt(&session, "echo once >>typed", 7);
    tokio::join!(
        typed(&mut first, once.clone()),
        typed(&mut second, once.clone())
    );
    typed(&mut first, once).await;
    // Another device may make up the same number.
    typed(&mut other, prompt(&session, "echo other >>typed", 7)).await;
    typed(&mut first, prompt(&session, "echo end >>typed", 8)).await;
    let typed = home.project().join("typed");
    assert_eq!(lines(&typed, "end").await, ["once", "other", "end"]);
}

#[tokio::test]
async fn a_prompt_with_a_key_does_not_end_with_its_connection() {
    let home = Home::new("prompt-goes-on");
    let hub = Hub::start(&home).await;
    let laptop = pair(&home.0, "laptop", true);
    let mut device = connect(&hub, &laptop).await;
    let session = open(&mut device, &home.project(), Some("claude")).await;
    let hello = prompt(&session, "hello", 7);
    device.send(hello.clone()).await.unwrap();
    // Answered at once, so the hub is at the prompt by then.
    let question = Command::Question {
        session: session.clone(),
    };
    ask(&mut device, question).await;
    drop(device);

    let mut device = connect(&hub, &laptop).await;
    assert_eq!(said(&mut device, &session, "hello").await, ["hello"]);
    typed(&mut device, hello.clone()).await;
    typed(&mut device, prompt(&session, "more", 8)).await;
    let all = said(&mut device, &session, "more").await;
    assert_eq!(all, ["hello", "more"]);

    // Nor is it typed again by the next hub, which finds the session as it is.
    drop(hub);
    let hub = Hub::start(&home).await;
    let mut device = connect(&hub, &laptop).await;
    typed(&mut device, hello).await;
    typed(&mut device, prompt(&session, "end", 9)).await;
    let all = said(&mut device, &session, "end").await;
    assert_eq!(all, ["hello", "more", "end"]);
}

#[tokio::test]
async fn a_refused_prompt_is_refused_again_by_its_key_alone() {
    let home = Home::new("prompt-refused");
    let hub = Hub::start(&home).await;
    let laptop = pair(&home.0, "laptop", true);
    let mut device = connect(&hub, &laptop).await;
    let session = open(&mut device, &home.project(), Some("claude")).await;
    typed(&mut device, prompt(&session, "first", 0)).await;
    typed(&mut device, prompt(&session, "permit", 1)).await;
    let asks = async {
        let question = || Command::Question {
            session: session.clone(),
        };
        while !matches!(
            ask(&mut device, question()).await,
            ServerMessage::Question {
                question: Some(_),
                ..
            }
        ) {
            sleep(Duration::from_millis(50)).await;
        }
    };
    timeout(WAIT, asks).await.expect("it never asked");

    let hello = prompt(&session, "hello", 2);
    let why = refused(&mut device, hello.clone()).await;
    assert_eq!(why.1, Some(Why::Asks));
    let press = Command::Keys {
        session: session.clone(),
        keys: vec!["2".into()],
    };
    typed(&mut device, press).await;
    // The user has it back by now, and may have sent it again.
    assert_eq!(refused(&mut device, hello).await, why);
    typed(&mut device, prompt(&session, "hello", 3)).await;
    let all = said(&mut device, &session, "hello").await;
    assert_eq!(all, ["first", "hello"]);
}
