//! `mph` against a fake hub that answers a command with a reply of a kind
//! that command never gets. `mph` must fail with exit code 1, naming what
//! came, rather than take it for an answer.

mod common;

use common::{Home, Step, start_fake_hub, welcome};
use mphant_protocol::{Command, Request, ServerMessage};

/// What the fake hub answers to each command: right for `bot stop fine`,
/// and of a kind the command never gets for the others.
fn answer(Request { id, command }: Request) -> Vec<Step> {
    let reply = match command {
        Command::Stop { bot } if bot == "fine" => ServerMessage::Done { id, notice: None },
        Command::Stop { .. } => ServerMessage::Voice { id, voice: None },
        Command::RemoveBot { .. } => ServerMessage::History {
            id,
            messages: vec![],
        },
        // A reading answered as if it had been a change.
        Command::Apps => ServerMessage::Done { id, notice: None },
        other => panic!("the fake hub was not meant to get {other:?}"),
    };
    vec![Step::send(&reply)]
}

#[tokio::test(flavor = "multi_thread")]
async fn an_answer_of_another_kind_fails_with_exit_code_1_naming_it() {
    let home = Home::new("stray", "kind");
    start_fake_hub(&home, || vec![welcome()], answer).await;

    // The fake hub is one `mph` reaches and believes.
    let out = home.mph(&["bot", "stop", "fine"]);
    assert!(out.status.success(), "{out:?}");
    assert!(out.stdout.is_empty() && out.stderr.is_empty(), "{out:?}");

    let e = home.failed(&["bot", "stop", "ghost"]);
    assert!(e.starts_with("mph: unexpected data from the hub: "), "{e}");
    assert!(e.contains("a command answered with Voice"), "{e}");

    let e = home.failed(&["bot", "remove", "ghost"]);
    assert!(e.contains("a command answered with History"), "{e}");

    // A reading takes nothing but its text: `Done` is not an empty list.
    let e = home.failed(&["apps"]);
    assert!(e.contains("a reading answered with Done"), "{e}");
}
