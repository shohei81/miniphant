//! Client for herdr's local socket API: newline-delimited JSON over a Unix socket.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::net::UnixStream;

pub type EventLines = Lines<BufReader<UnixStream>>;

/// Events after which the session list may differ.
const SUBSCRIPTIONS: &[&str] = &[
    "workspace.created",
    "workspace.renamed",
    "workspace.updated",
    "workspace.closed",
    "pane.created",
    "pane.updated",
    "pane.moved",
    "pane.exited",
    "pane.closed",
    "pane.agent_detected",
];

#[derive(Deserialize)]
struct Reply<T> {
    result: T,
}

#[derive(Deserialize)]
struct SnapshotResult {
    snapshot: Snapshot,
}

#[derive(Deserialize)]
pub struct Snapshot {
    pub workspaces: Vec<Workspace>,
    pub agents: Vec<Agent>,
}

#[derive(Deserialize)]
pub struct Workspace {
    pub workspace_id: String,
    pub label: String,
}

#[derive(Deserialize)]
pub struct Agent {
    pub agent: String,
    pub agent_status: String,
    pub workspace_id: String,
    pub pane_id: String,
    pub terminal_id: String,
    pub terminal_title_stripped: Option<String>,
    pub cwd: Option<String>,
}

/// Same resolution herdr uses, minus named sessions.
pub fn socket_path() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("HERDR_SOCKET_PATH") {
        return Ok(path.into());
    }
    let home = std::env::var_os("HOME").context("HOME is not set")?;
    Ok(PathBuf::from(home).join(".config/herdr/herdr.sock"))
}

/// Sends one request and returns its reply line plus the still-open stream.
async fn call<T: for<'de> Deserialize<'de>>(
    socket: &Path,
    method: &str,
    params: Value,
) -> Result<(T, EventLines)> {
    let mut stream = BufReader::new(
        UnixStream::connect(socket)
            .await
            .with_context(|| format!("cannot connect to herdr at {}", socket.display()))?,
    );
    let request = json!({ "id": "mphantd", "method": method, "params": params });
    stream
        .get_mut()
        .write_all(format!("{request}\n").as_bytes())
        .await?;
    let mut lines = stream.lines();
    let line = lines
        .next_line()
        .await?
        .context("herdr closed the connection")?;
    let reply: Reply<T> = serde_json::from_str(&line)
        .with_context(|| format!("unexpected reply to {method}: {line}"))?;
    Ok((reply.result, lines))
}

pub async fn snapshot(socket: &Path) -> Result<Snapshot> {
    let (result, _) = call::<SnapshotResult>(socket, "session.snapshot", json!({})).await?;
    Ok(result.snapshot)
}

/// Opens an event stream. Each line is one event; events only signal that
/// state changed and must be followed by a fresh [`snapshot`].
pub async fn subscribe(socket: &Path) -> Result<EventLines> {
    let subscriptions: Vec<Value> = SUBSCRIPTIONS.iter().map(|t| json!({ "type": t })).collect();
    let (_, lines) = call::<Value>(
        socket,
        "events.subscribe",
        json!({ "subscriptions": subscriptions }),
    )
    .await?;
    Ok(lines)
}
