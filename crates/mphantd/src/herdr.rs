//! Client for herdr's local socket API: newline-delimited JSON over a Unix socket.

use std::collections::BTreeSet;
use std::fmt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::net::UnixStream;

pub type EventLines = Lines<BufReader<UnixStream>>;

/// Events after which the session list may differ. herdr reports a change
/// of an agent's status only to subscribers that name the pane, so those
/// subscriptions are added per pane in [`subscribe`].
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
    Err { error: Refused },
}

/// herdr understood the request and said no.
#[derive(Debug, Deserialize)]
pub struct Refused {
    pub code: String,
    pub message: String,
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "herdr: {} ({})", self.message, self.code)
    }
}

impl std::error::Error for Refused {}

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
    /// True once a started agent accepts prompts.
    pub interactive_ready: Option<bool>,
    /// The harness's own session, as its herdr integration reported it.
    #[serde(default)]
    pub agent_session: Option<AgentSession>,
}

/// Where a harness keeps the conversation of a pane: the path of its
/// transcript (`kind` `path`) or its session id (`kind` `id`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct AgentSession {
    pub agent: String,
    pub kind: String,
    pub value: String,
}

#[derive(Deserialize)]
struct WorkspaceCreated {
    root_pane: Pane,
}

/// A terminal, with or without an agent in it.
#[derive(Deserialize)]
pub struct Pane {
    pub pane_id: String,
    pub terminal_id: String,
    pub workspace_id: String,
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
        Reply::Err { error } => Err(error.into()),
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

/// Opens an event stream that also reports status changes of the agents in
/// `panes`. Each line is one event; events only signal that state changed
/// and must be followed by a fresh [`snapshot`]. When the set of agent panes
/// changes, subscribe again.
pub async fn subscribe(socket: &Path, panes: &BTreeSet<String>) -> Result<EventLines> {
    let subscriptions: Vec<Value> = SUBSCRIPTIONS
        .iter()
        .map(|kind| json!({ "type": kind }))
        .chain(
            panes
                .iter()
                .map(|pane| json!({ "type": "pane.agent_status_changed", "pane_id": pane })),
        )
        .collect();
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
///
/// herdr cannot scroll back in a full-screen program while its agent is
/// busy; then the answer is what is on screen right now, which is also what
/// someone deciding on a pending question needs to see.
pub async fn read(socket: &Path, pane: &str, lines: u32) -> Result<String> {
    let read = |source: &'static str| {
        let params = json!({ "target": pane, "source": source, "lines": lines });
        request::<ReadResult>(socket, "agent.read", params)
    };
    let result = match read("recent").await {
        Err(e)
            if e.downcast_ref::<Refused>()
                .is_some_and(|r| r.code == "agent_not_idle") =>
        {
            read("visible").await?
        }
        other => other?,
    };
    Ok(result.read.text)
}

/// Opens a workspace in `cwd` with one shell pane, brings it to the front
/// of herdr, and returns that pane.
pub async fn create_workspace(socket: &Path, cwd: &Path, label: &str) -> Result<Pane> {
    let params = json!({ "cwd": cwd, "label": label, "focus": true });
    let created: WorkspaceCreated = request(socket, "workspace.create", params).await?;
    Ok(created.root_pane)
}

pub async fn close_workspace(socket: &Path, workspace: &str) -> Result<()> {
    let params = json!({ "workspace_id": workspace });
    request::<Value>(socket, "workspace.close", params).await?;
    Ok(())
}

/// Opens a shell in a new pane to the right of `pane`, in `cwd` when it is
/// known, and focuses it.
pub async fn split_pane(socket: &Path, pane: &str, cwd: Option<&str>) -> Result<()> {
    let params = json!({
        "target_pane_id": pane, "direction": "right", "cwd": cwd, "focus": true,
    });
    request::<Value>(socket, "pane.split", params).await?;
    Ok(())
}

/// Launches the harness `kind` as the agent `name` in a pane that sits at
/// its shell prompt. herdr answers once the agent is ready for input, or
/// with `agent_not_ready` when it stopped on a question while starting.
pub async fn start_agent(socket: &Path, pane: &str, name: &str, kind: &str) -> Result<()> {
    let params = json!({ "name": name, "kind": kind, "pane_id": pane, "args": [] });
    request::<Value>(socket, "agent.start", params).await?;
    Ok(())
}
