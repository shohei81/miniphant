//! `mph` against a fake hub that answers a command with a reply of a kind
//! that command never gets. `mph` must fail with exit code 1, naming what
//! came, rather than take it for an answer.

mod common;

use common::{Home, Step, start_fake_hub, welcome};
use mphant_protocol::{Command, Request, ServerMessage};

fn answer(Request { id, command, .. }: Request) -> Vec<Step> {
    let reply = match command {
        Command::Usage { .. } => ServerMessage::Usage {
            id,
            engines: vec![],
            readings: vec![],
            spent: vec![],
        },
        Command::Notify { title, .. } if title == "read" => ServerMessage::Text {
            id,
            text: "shown".into(),
        },
        // A command that opens something answered as if it had only run.
        Command::NewSession(_) => ServerMessage::Done { id, notice: None },
        other => panic!("the fake hub was not meant to get {other:?}"),
    };
    vec![Step::send(&reply)]
}

#[tokio::test(flavor = "multi_thread")]
async fn an_answer_of_another_kind_fails_with_exit_code_1_naming_it() {
    let home = Home::new("stray", "kind");
    start_fake_hub(&home, || vec![welcome()], answer).await;

    // The fake hub is one `mph` reaches and believes.
    assert_eq!(
        home.ok(&["usage"]),
        "The usage shows here once an agent has worked.\n"
    );

    let e = home.failed(&["notify", "read"]);
    assert!(e.starts_with("mph: unexpected data from the hub: "), "{e}");
    assert!(e.contains("answered with Text"), "{e}");

    let e = home.failed(&["new"]);
    assert!(e.contains("answered with Done"), "{e}");
}
