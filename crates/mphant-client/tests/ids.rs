//! A reply carries the id of the request it answers. One to a request this
//! connection already finished with is late and dropped; one to a request
//! it never sent ends the connection, rather than leave the caller waiting
//! for an answer that took another id.

mod common;

use common::{Hub, WAIT, done, request, send};
use mphant_client::{Connection, Error};
use mphant_protocol::Command;
use tokio::time::timeout;

#[tokio::test]
async fn a_late_reply_is_dropped_and_one_never_asked_for_fails() {
    let hub = Hub::start().await;
    let link = hub.link.clone();
    let device = tokio::spawn(async move {
        let mut connection = Connection::connect(&link.addr, &link.code).await.unwrap();
        let first = connection.call(Command::Apps).await.unwrap();
        let second = connection.call(Command::Apps).await.unwrap();
        let third = connection.call(Command::Apps).await;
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
    let link = hub.link.clone();
    let device = tokio::spawn(async move {
        let mut connection = Connection::connect(&link.addr, &link.code).await.unwrap();
        connection.call(Command::Apps).await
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
