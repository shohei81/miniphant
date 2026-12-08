//! Client for herdr's local socket API: newline-delimited JSON over a Unix socket.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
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
#[serde(untagged)]
enum Reply<T> {
    Ok { result: T },
    Err { error: Refusal },
}

#[derive(Deserialize)]
struct Refusal {
    code: String,
    message: String,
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
    /// Detected harness. Absent while an agent is still launching.
    pub agent: Option<String>,
    /// Name given when the agent was started through herdr.
    pub name: Option<String>,
    pub agent_status: String,
    pub workspace_id: String,
    pub pane_id: String,
    pub terminal_id: String,
    pub terminal_title_stripped: Option<String>,
    pub cwd: Option<String>,
}

#[derive(Deserialize)]
struct ReadResult {
    read: Read,
}

#[derive(Deserialize)]
struct Read {
    text: String,
}

/// Same resolution herdr uses, minus named sessions.
pub fn default_socket() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("HERDR_SOCKET_PATH") {
        return Ok(path.into());
    }
    let home = std::env::var_os("HOME").context("HOME is not set")?;
    Ok(PathBuf::from(home).join(".config/herdr/herdr.sock"))
}

/// Sends one request and returns its result plus the still-open stream.
async fn open<T: for<'de> Deserialize<'de>>(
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
    match serde_json::from_str(&line)
        .with_context(|| format!("unexpected reply to {method}: {line}"))?
    {
        Reply::Ok { result } => Ok((result, lines)),
        Reply::Err { error } => bail!("herdr: {} ({})", error.message, error.code),
    }
}

/// Sends one request on its own connection.
async fn request<T: for<'de> Deserialize<'de>>(
    socket: &Path,
    method: &str,
    params: Value,
) -> Result<T> {
    Ok(open(socket, method, params).await?.0)
}

pub async fn snapshot(socket: &Path) -> Result<Snapshot> {
    let result: SnapshotResult = request(socket, "session.snapshot", json!({})).await?;
    Ok(result.snapshot)
}

/// Opens an event stream. Each line is one event; events only signal that
/// state changed and must be followed by a fresh [`snapshot`].
pub async fn subscribe(socket: &Path) -> Result<EventLines> {
    let subscriptions: Vec<Value> = SUBSCRIPTIONS.iter().map(|t| json!({ "type": t })).collect();
    let params = json!({ "subscriptions": subscriptions });
    let (_, lines) = open::<Value>(socket, "events.subscribe", params).await?;
    Ok(lines)
}

/// Submits a prompt. herdr refuses while the agent is blocked on a question;
/// answer that with [`send_keys`] first.
pub async fn prompt(socket: &Path, pane: &str, text: &str) -> Result<()> {
    let params = json!({ "target": pane, "text": text });
    request::<Value>(socket, "agent.prompt", params).await?;
    Ok(())
}

pub async fn send_keys(socket: &Path, pane: &str, keys: &[String]) -> Result<()> {
    let params = json!({ "target": pane, "keys": keys });
    request::<Value>(socket, "agent.send_keys", params).await?;
    Ok(())
}

/// The last `lines` lines of the agent's terminal, without escape sequences.
pub async fn read(socket: &Path, pane: &str, lines: u32) -> Result<String> {
    let params = json!({ "target": pane, "source": "recent", "lines": lines });
    let result: ReadResult = request(socket, "agent.read", params).await?;
    Ok(result.read.text)
}
