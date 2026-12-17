//! A harness that never answers while a session opens: the hub gives up on
//! it and says so. Its own test binary, because it shortens the hub's
//! timeouts through the environment (debug builds only), which every hub in
//! this process then shares.

#![allow(dead_code, unused_imports)]

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use mphant_client::{
    Client, Connection, Error, ImportChoices, Imported, KeepAlive, Machine, Notice, Observer,
    Status, TransferError,
};
use mphant_protocol::{
    Approval, Bot, ChatMessage, Command, Connector, ConnectorState, Fix, MAX_ARCHIVE_BYTES,
    MAX_NOTES_BYTES, Mark, PairingCode, PairingLink, Problem, ProblemKind, Refusal, Role, Routine,
    ServerMessage, Session,
};
use mphantd::transcript::Roots;
use mphantd::vault::{Backend, Vault};
use mphantd::{Config, devices};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, UnixListener};
use tokio::sync::{broadcast, mpsc};
use tokio::time::timeout;

mod fakes;
#[path = "common/hub.rs"]
mod support;
use support::*;

/// Gives a harness half a second to open a session, before any hub of
/// this process starts one.
fn open_soon() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    // SAFETY: set once, before any hub that reads it runs, and the same
    // for every test of this binary.
    ONCE.call_once(|| unsafe { std::env::set_var("MPHANTD_ACP_OPEN_MS", "500") });
}

/// Waits for the bot to finish answering, however it ended.
async fn answered(seen: &mut mpsc::UnboundedReceiver<Seen>) {
    loop {
        if let Seen::Answered(bot) = timeout(LONG_WAIT, seen.recv()).await.unwrap().unwrap()
            && bot == "pal"
        {
            return;
        }
    }
}

#[tokio::test]
async fn a_session_whose_resume_times_out_is_kept_and_reported_unavailable() {
    open_soon();
    let home = Home::new("resumestalled");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    create_fake_bot(&client, &home.0).await;
    client.call(say("hi")).await.unwrap();
    bot_says(&mut seen).await;
    let saved = home.0.join("bots/pal/session");
    assert_eq!(std::fs::read_to_string(&saved).unwrap(), "first-session");

    // The restarted harness never answers the request to load the session.
    point_at_fake_agent(&home.0, "stalled");
    client.call(say("still there?")).await.unwrap();
    answered(&mut seen).await;
    let (_, problem) = last_problem(&client).await;
    assert_eq!(problem.kind, ProblemKind::Unavailable);
    assert_eq!(std::fs::read_to_string(&saved).unwrap(), "first-session");
    let log = agent_log(&home.0);
    assert!(
        log.contains(&vec!["stalled".to_owned(), "first-session".to_owned()]),
        "{log:?}"
    );
    assert!(
        log.iter()
            .all(|entry| entry[0] != "new" || entry == &log[0]),
        "{log:?}"
    );
}

#[tokio::test]
async fn a_session_that_never_opens_is_reported_unavailable() {
    open_soon();
    let home = Home::new("newstalled");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    create_fake_bot(&client, &home.0).await;
    point_at_fake_agent(&home.0, "stalled-new");

    client.call(say("hi")).await.unwrap();
    answered(&mut seen).await;
    let (_, problem) = last_problem(&client).await;
    assert_eq!(problem.kind, ProblemKind::Unavailable);
    assert!(!home.0.join("bots/pal/session").exists());
    let log = agent_log(&home.0);
    assert!(log.iter().any(|entry| entry[0] == "stalled-new"), "{log:?}");
}
