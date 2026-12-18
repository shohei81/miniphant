//! `mph` against a fake hub whose traffic is broken: a welcome cut short
//! or of the wrong shape, a reply carrying another request's id, a frame
//! that is not JSON, a connection closed or dropped while a request waits.
//! Each must end `mph` with exit code 1 and an error saying what went
//! wrong, never leave it waiting.

mod common;

use common::{Home, Step, start_fake_hub, welcome};
use mphant_protocol::{Request, ServerMessage};

/// What `mph bot stop ghost` prints against a hub that greets with
/// `greeting` and answers with `answer`.
async fn stop_fails(
    test: &str,
    greeting: fn() -> Vec<Step>,
    answer: fn(Request) -> Vec<Step>,
) -> String {
    let home = Home::new("broken", test);
    start_fake_hub(&home, greeting, answer).await;
    home.failed(&["bot", "stop", "ghost"])
}

fn unreachable(request: Request) -> Vec<Step> {
    panic!("no request was meant to come before a welcome: {request:?}")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_truncated_welcome_fails() {
    let e = stop_fails(
        "truncated-welcome",
        || vec![Step::Send(r#"{"type":"welcome","control":tr"#.into())],
        unreachable,
    )
    .await;
    assert!(e.starts_with("mph: hub at 127.0.0.1:"), "{e}");
    assert!(e.contains("unexpected data from the hub: "), "{e}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_welcome_missing_its_fields_fails() {
    let e = stop_fails(
        "invalid-welcome",
        || vec![Step::Send(r#"{"type":"welcome","control":"yes"}"#.into())],
        unreachable,
    )
    .await;
    assert!(e.contains("unexpected data from the hub: "), "{e}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_greeting_other_than_a_welcome_fails() {
    let e = stop_fails(
        "no-welcome",
        || vec![Step::send(&ServerMessage::CallInterrupted)],
        unreachable,
    )
    .await;
    assert!(e.contains("the hub did not introduce itself"), "{e}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reply_before_any_request_fails() {
    let e = stop_fails(
        "early-reply",
        || {
            vec![Step::send(&ServerMessage::Done {
                id: 1,
                notice: None,
            })]
        },
        unreachable,
    )
    .await;
    assert!(
        e.contains("a reply to request 1, which was never sent"),
        "{e}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hub_closing_before_its_welcome_fails() {
    let e = stop_fails("closed-welcome", || vec![Step::HangUp], unreachable).await;
    assert!(e.contains("the hub closed the connection"), "{e}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reply_with_another_id_fails() {
    let e = stop_fails(
        "mismatched-id",
        || vec![welcome()],
        |Request { id, .. }| {
            vec![Step::send(&ServerMessage::Done {
                id: id + 1,
                notice: None,
            })]
        },
    )
    .await;
    assert!(e.starts_with("mph: unexpected data from the hub: "), "{e}");
    assert!(e.contains("which was never sent"), "{e}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_frame_that_is_not_json_fails() {
    let e = stop_fails(
        "not-json",
        || vec![welcome()],
        |_| vec![Step::Send("{not json".into())],
    )
    .await;
    assert!(e.starts_with("mph: unexpected data from the hub: "), "{e}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_frame_of_an_unknown_type_fails() {
    let e = stop_fails(
        "unknown-type",
        || vec![welcome()],
        |Request { id, .. }| vec![Step::Send(format!(r#"{{"type":"surprise","id":{id}}}"#))],
    )
    .await;
    assert!(e.starts_with("mph: unexpected data from the hub: "), "{e}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_close_while_a_request_waits_fails_with_its_reason() {
    let e = stop_fails(
        "closed",
        || vec![welcome()],
        |_| vec![Step::Close("hub shutting down")],
    )
    .await;
    assert!(e.starts_with("mph: the hub closed the connection: "), "{e}");
    assert!(e.contains("hub shutting down"), "{e}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dropped_connection_while_a_request_waits_fails() {
    let e = stop_fails("dropped", || vec![welcome()], |_| vec![Step::HangUp]).await;
    assert!(e.starts_with("mph: the hub closed the connection"), "{e}");
}
