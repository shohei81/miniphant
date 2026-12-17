//! The Miniphant hub: follows one machine's herdr server and serves its
//! sessions and bots to paired devices over TLS.

pub mod apps;
pub mod bots;
pub mod connectors;
pub mod devices;
pub mod herdr;
pub mod identity;
pub mod mcp;
pub mod oauth;
pub mod relay;
pub mod roles;
pub mod routines;
pub mod store;
pub mod transcript;
pub mod vault;

mod acp;
mod archive;
mod browser;
mod cdp;
mod chat;
mod family;
mod git;
mod grokbot;
mod handover;
mod problem;
mod provider;
mod remote;
mod screen;
mod seen;
mod transfer;
mod usage;
mod voice;
mod worktree;
mod zip;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::convert::Infallible;
use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use futures_util::{SinkExt, StreamExt};
use mphant_protocol::{
    Approval, Bot, BotRole, BrowserFrame, ChatMessage, Command, Connector, DiffTurn, EngineChoice,
    EngineUsage, FEATURE_RELAY, FileBody, FileDiff, FileEntry, MAX_ARCHIVE_BYTES,
    MAX_MESSAGE_BYTES, PROTOCOL_VERSION, PairingCode, PairingLink, Question, Refusal, Request,
    Role, ServerMessage, Session, VoiceSettings,
};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpListener;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{Semaphore, broadcast, mpsc, oneshot, watch};
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep, timeout, timeout_at};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::error::ProtocolError;
use tokio_tungstenite::tungstenite::handshake::server::{
    ErrorResponse, Request as Upgrade, Response,
};
use tokio_tungstenite::tungstenite::http::{StatusCode, header::AUTHORIZATION};
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::protocol::{CloseFrame, WebSocketConfig};
use tokio_tungstenite::tungstenite::{Error as WsError, Message};

use apps::{App, Fault, Rule, Server};
use archive::Unpacked;
use bots::Definition;
use chrono::Local;
use devices::Device;
use identity::Identity;
use serde_json::Value;
use transfer::Transfer;
use vault::Vault;
use voice::CallOut;

/// herdr emits bursts of events (a spinner in a terminal title fires several
/// per second); one snapshot per window covers them all.
const DEBOUNCE: Duration = Duration::from_millis(150);
const RETRY: Duration = Duration::from_secs(1);
/// How long a new session's opening waits for its harness to start up, so
/// that a first message sent right after reaches it.
const STARTUP_WAIT: Duration = Duration::from_secs(15);
/// How quickly a revoked device loses its open connections.
const REVOCATION_POLL: Duration = Duration::from_secs(1);
/// Time a peer gets to finish TLS and the WebSocket upgrade.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_CONNECTIONS: usize = 64;
const MAX_READ_LINES: u32 = 2000;

/// How much of a blocked session's screen is read for its question.
const QUESTION_LINES: u32 = 40;

/// Why a new session's first message was not sent when its harness asks
/// something first, such as whether to trust the folder.
const ASKS_FIRST: &str = "It is asking something first. Answer it, then send.";
const MAX_NOTICE_TITLE: usize = 120;
const MAX_NOTICE_BODY: usize = 4000;
/// Notices and chat updates a connection may fall behind by. One that falls
/// further is closed, so its client connects again and reads what it missed.
const EVENT_BACKLOG: usize = 512;
/// Pieces of call audio that may wait in either direction.
const CALL_BACKLOG: usize = 64;
/// How long a request waits for the user's decision before it fails.
pub(crate) const APPROVAL_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// Characters of a request's detail shown to the user.
const MAX_APPROVAL_DETAIL: usize = 2000;
/// How often a followed session's transcript is read.
const SESSION_POLL: Duration = Duration::from_millis(300);
/// Sessions one connection may follow at once.
const MAX_FOLLOWED: usize = 8;

pub struct Config {
    /// Private directory holding the TLS identity, devices and bots.
    pub home: PathBuf,
    pub herdr_socket: PathBuf,
    /// Name shown to clients for this machine.
    pub machine: String,
    /// The `mph` binary that bots are told to run.
    pub cli: PathBuf,
    /// How often due routines are looked for; also how late one may start.
    pub routine_tick: Duration,
    /// Where app secrets are kept.
    pub vault: vault::Backend,
    /// Where the harnesses of sessions keep their transcripts.
    pub transcripts: transcript::Roots,
    /// The program bots' browsers run: Chrome, Edge or Chromium. Looked for
    /// on the machine when absent.
    pub browser: Option<PathBuf>,
    /// Where to serve bots' tools to remote agents over MCP; a loopback
    /// address or nothing. Off when absent (`docs/remote-mcp.md`).
    pub mcp_listen: Option<SocketAddr>,
}

/// What clients currently see.
struct Published {
    /// A serialized [`ServerMessage::Sessions`], shared by every connection.
    json: Arc<str>,
    online: bool,
    /// [`Session::id`] to herdr pane address.
    panes: HashMap<String, String>,
    /// [`Session::id`] to the transcript of a session the hub can read.
    chats: HashMap<String, transcript::Reference>,
    /// [`Session::id`] to its working folder, where it says one.
    cwds: HashMap<String, String>,
    /// Sessions whose harness herdr has made out, or that take prompts: a
    /// first message can go to them, or they ask something of the user.
    ready: HashSet<String>,
}

/// A change in a followed session's conversation, for the connections that
/// follow it.
#[derive(Clone)]
struct SessionEvent {
    session: Arc<str>,
    /// The follower's count of updates; see [`transcript::Follower::poll`].
    rev: u64,
    json: Arc<str>,
}

struct Hub {
    config: Config,
    /// Where bots on this machine reach the hub.
    addr: SocketAddr,
    fingerprint: [u8; 32],
    identity: Identity,
    acceptor: TlsAcceptor,
    /// The relay the hub is registered at or trying to be, from
    /// `relay.toml`. Devices that follow it ([`Command::FollowRelay`]) hear
    /// every change.
    relay: watch::Sender<Option<String>>,
    state: watch::Sender<Arc<Published>>,
    /// Token digests of the currently paired devices.
    paired: watch::Sender<Arc<HashSet<String>>>,
    /// Bot definitions as last read from disk.
    bots: Mutex<Vec<Definition>>,
    /// A serialized [`ServerMessage::Bots`].
    bots_json: watch::Sender<Arc<str>>,
    /// Serialized notices and chat messages, fanned out to every connection.
    events: broadcast::Sender<Arc<str>>,
    /// Bot conversations that were used since the hub started.
    chats: chat::Chats,
    /// Sessions whose transcript some connection follows, by session id.
    followers: Mutex<HashMap<String, Weak<transcript::Follower>>>,
    /// Changes in followed sessions' conversations.
    session_events: broadcast::Sender<SessionEvent>,
    /// Bots that are answering right now.
    busy: Mutex<HashSet<String>>,
    /// Held while the bots are reread, so two rereads never interleave;
    /// holds why bots were left out or kept, as last reported in the log.
    rereading: Mutex<Vec<String>>,
    /// Running app servers by app name. Each has its own lock, so a slow
    /// call to one app does not hold up another.
    apps: tokio::sync::Mutex<HashMap<String, Slot>>,
    /// Reaches the services of apps and signs in to them.
    http: reqwest::Client,
    /// Sign-ins the user is in the middle of, by app.
    signins: oauth::SignIns,
    /// App calls waiting for the user's decision.
    waiting: Mutex<BTreeMap<u64, Waiting>>,
    /// A serialized [`ServerMessage::Approvals`].
    approvals_json: watch::Sender<Arc<str>>,
    next_approval: AtomicU64,
    next_transfer: AtomicU64,
    /// Notices sent, and which of them were seen.
    notices: Mutex<seen::Notices>,
    /// Each bot's browser.
    browsers: browser::Browsers,
    /// When each session last did something, by session id.
    activity: Mutex<HashMap<String, Activity>>,
    /// The turns each session took while the hub watched, by session id.
    turns: Arc<Mutex<HashMap<String, worktree::Turns>>>,
}

/// What tells when a session last did something: its transcript's last
/// write, which outlasts the hub, or else the last change of status the
/// hub saw.
#[derive(Default)]
struct Activity {
    transcript: Option<PathBuf>,
    status: String,
    changed: u64,
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// When `path` was last written, in seconds since the Unix epoch.
fn modified(path: &Path) -> Option<u64> {
    let at = fs::metadata(path).ok()?.modified().ok()?;
    Some(at.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs())
}

struct Running {
    app: App,
    server: Server,
}

type Slot = Arc<tokio::sync::Mutex<Option<Running>>>;

struct Waiting {
    approval: Approval,
    decide: oneshot::Sender<bool>,
}

/// Takes an approval off the list when the wait for it ends.
struct Withdraw {
    hub: Arc<Hub>,
    id: u64,
}

impl Drop for Withdraw {
    fn drop(&mut self) {
        let removed = self
            .hub
            .waiting
            .lock()
            .expect("approvals lock")
            .remove(&self.id);
        if removed.is_some() {
            self.hub.publish_approvals();
        }
    }
}

/// How a request for the user's approval ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Allowed,
    Denied,
    Unanswered,
}

/// The error of something a bot wanted to do that the user denied: the
/// user's decision, not a failure.
#[derive(Debug)]
pub(crate) struct Denied;

impl std::fmt::Display for Denied {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the user denied this call")
    }
}

impl std::error::Error for Denied {}

/// What a command produced.
enum Outcome {
    Done,
    Text(String),
    History(Vec<ChatMessage>),
    Engines(Vec<EngineChoice>),
    Usage(Vec<EngineUsage>),
    Voice(Option<VoiceSettings>),
    Retrying(u64),
    Connectors(Vec<Connector>),
    Roles(Vec<BotRole>),
    BotCreated {
        bot: String,
        notes: Vec<String>,
    },
    SessionOpened {
        session: String,
        unsent: Option<String>,
    },
    Question {
        session: String,
        question: Option<Question>,
    },
    SignIn(oauth::Started),
    Files {
        path: String,
        entries: Vec<FileEntry>,
        truncated: bool,
    },
    FileText {
        path: String,
        size: u64,
        body: FileBody,
    },
    Diff {
        files: Vec<FileDiff>,
        turns: Vec<DiffTurn>,
    },
}

/// The answer to a command that ran beside its connection, and the
/// transfer it made for that connection, if it made one.
struct Finished {
    reply: String,
    transfer: Option<Transfer>,
}

/// What a command about a connection's transfer leads to.
enum Step {
    Reply(ServerMessage),
    /// The reply, and the piece of the archive that follows it.
    Piece(ServerMessage, Vec<u8>),
    /// Nothing yet: the piece this command announced comes first.
    Wait,
    /// Work that runs beside the connection and answers when it is done.
    Later(Pin<Box<dyn Future<Output = Finished> + Send>>),
}

fn failed(id: u64, error: impl std::fmt::Display) -> String {
    let reply = ServerMessage::Failed {
        id,
        message: error.to_string(),
        refusal: None,
    };
    serde_json::to_string(&reply).expect("replies serialize")
}

/// Whether the device may send the command at all. A device paired
/// read-only reads, a bot's archive included; it changes nothing and makes
/// no bot act.
fn permit(device: &Device, command: &Command) -> Result<()> {
    let reads = matches!(
        command,
        Command::Read { .. }
            | Command::Question { .. }
            | Command::SessionChat { .. }
            | Command::LeaveSessionChat { .. }
            | Command::History { .. }
            | Command::Instructions { .. }
            | Command::ProblemDetail { .. }
            | Command::Engines
            | Command::Usage
            | Command::Files { .. }
            | Command::ReadFile { .. }
            | Command::Diff { .. }
            | Command::Voice
            | Command::Memory { .. }
            | Command::UserNotes
            | Command::Connectors
            | Command::Roles
            | Command::ExportBot { .. }
            | Command::Pull { .. }
            | Command::EndTransfer { .. }
            | Command::Seen { .. }
            | Command::SeenNotice { .. }
            | Command::WatchBrowser { .. }
            | Command::LeaveBrowser { .. }
            | Command::FrameSeen { .. }
    );
    if !device.control && !reads {
        bail!("this device is paired read-only");
    }
    Ok(())
}

/// How many agents of one harness [`Command::NewSession`] names before it
/// gives up on finding a free name.
const MAX_AGENT_NAMES: u32 = 100;

/// Refuses what only a person may do: a bot's own login cannot.
fn no_bot(device: &Device, what: &str) -> Result<()> {
    if device.name.starts_with("bot:") {
        bail!("bots cannot {what}");
    }
    Ok(())
}

/// The connection's transfer, if it is the one a command names.
fn named(slot: &mut Option<Transfer>, wanted: u64) -> Result<&mut Transfer> {
    slot.as_mut()
        .filter(|transfer| transfer.id == wanted)
        .context("there is no such transfer on this connection")
}

/// A voice call in progress on one connection. Dropping it hangs up.
struct Call {
    /// What the device's microphone hears.
    mic: mpsc::Sender<Vec<u8>>,
    /// What the device is to play and to know.
    out: mpsc::Receiver<CallOut>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Call {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Notes when a device was last connected: as it connects, and as it
/// leaves, however its connection ends.
struct Presence {
    home: PathBuf,
    token_sha256: String,
}

impl Presence {
    fn new(home: &Path, device: &Device) -> Self {
        let presence = Self {
            home: home.to_owned(),
            token_sha256: device.token_sha256.clone(),
        };
        presence.mark();
        presence
    }

    fn mark(&self) {
        if let Err(e) = devices::mark_seen(&self.home, &self.token_sha256) {
            eprintln!("mphd: {e:#}");
        }
    }
}

impl Drop for Presence {
    fn drop(&mut self) {
        self.mark();
    }
}

impl Hub {
    fn publish(
        &self,
        online: bool,
        sessions: Vec<Session>,
        panes: HashMap<String, String>,
        chats: HashMap<String, transcript::Reference>,
        cwds: HashMap<String, String>,
        ready: HashSet<String>,
    ) {
        let json = serde_json::to_string(&ServerMessage::Sessions {
            machine: self.config.machine.clone(),
            online,
            sessions,
        })
        .expect("session lists serialize");
        self.state.send_if_modified(|current| {
            let changed =
                *current.json != *json || current.chats != chats || current.ready != ready;
            if changed {
                *current = Arc::new(Published {
                    json: json.into(),
                    online,
                    panes,
                    chats,
                    cwds,
                    ready,
                });
            }
            changed
        });
    }

    /// Sends the bot list if it differs from what clients last saw.
    fn publish_bots(&self) {
        let bots: Vec<Bot> = {
            let defined = self.bots.lock().expect("bots lock");
            let busy = self.busy.lock().expect("busy lock");
            defined
                .iter()
                .map(|bot| {
                    let modes = bot.modes();
                    Bot {
                        name: bot.name.clone(),
                        title: bot.title.clone(),
                        engine: bot.engine_name.clone(),
                        model: bot.model.clone(),
                        cwd: bot.cwd.as_ref().map(|p| p.display().to_string()),
                        busy: busy.contains(&bot.name),
                        routines: bot.routines.clone(),
                        connectors: bot.connectors.clone(),
                        role: bot.role.clone(),
                        browser: self.browsers.open(&bot.name),
                        mode: bot.mode().filter(|_| !modes.is_empty()).map(str::to_owned),
                        modes,
                        active_at: modified(&chat::log_path(&bot.dir)),
                    }
                })
                .collect()
        };
        let json =
            serde_json::to_string(&ServerMessage::Bots { bots }).expect("bot lists serialize");
        self.bots_json.send_if_modified(|current| {
            let changed = **current != *json;
            if changed {
                *current = json.into();
            }
            changed
        });
    }

    /// Rereads bot definitions from disk and reports each broken one once.
    /// A bot that was read before keeps that definition while its files
    /// cannot be read, as while an editor or `echo … > bot.toml` is writing
    /// them in place, so it does not drop out of the list for a moment.
    fn reload_bots(&self) -> Result<()> {
        let mut reported = self.rereading.lock().expect("rereading lock");
        let (mut bots, skipped) = bots::list(&self.config.home)?;
        let mut defined = self.bots.lock().expect("bots lock");
        let problems: Vec<String> = skipped
            .into_iter()
            .map(
                |(name, problem)| match defined.iter().find(|b| b.name == name) {
                    Some(last) => {
                        bots.push(last.clone());
                        format!("bot `{name}` keeps its last good definition: {problem}")
                    }
                    None => format!("skipping bot `{name}`: {problem}"),
                },
            )
            .collect();
        bots.sort_by(|a, b| a.name.cmp(&b.name));
        *defined = bots;
        drop(defined);
        if *reported != problems {
            for problem in &problems {
                eprintln!("mphd: {problem}");
            }
            *reported = problems;
        }
        drop(reported);
        self.publish_bots();
        Ok(())
    }

    /// Publishes herdr's current state and returns the panes that hold agents.
    async fn publish_snapshot(&self, places: &mut git::Places) -> Result<BTreeSet<String>> {
        let snapshot = herdr::snapshot(&self.config.herdr_socket).await?;
        places
            .refresh(snapshot.agents.iter().filter_map(|a| a.cwd.as_deref()))
            .await;
        let mut sessions = Vec::with_capacity(snapshot.agents.len());
        let mut panes = HashMap::with_capacity(snapshot.agents.len());
        let mut chats = HashMap::new();
        let mut cwds = HashMap::new();
        let mut ready = HashSet::new();
        let now = unix_now();
        let mut activity = self.activity.lock().expect("activity lock");
        activity.retain(|id, _| snapshot.agents.iter().any(|a| &a.terminal_id == id));
        let mut turns = self.turns.lock().expect("turns lock");
        turns.retain(|id, _| snapshot.agents.iter().any(|a| &a.terminal_id == id));
        // Turns that began or ended, to read the folder at.
        let mut boundaries = Vec::new();
        for ws in &snapshot.workspaces {
            for a in snapshot
                .agents
                .iter()
                .filter(|a| a.workspace_id == ws.workspace_id)
            {
                panes.insert(a.terminal_id.clone(), a.pane_id.clone());
                if a.interactive_ready == Some(true) || a.agent_status != "unknown" {
                    ready.insert(a.terminal_id.clone());
                }
                if let Some(cwd) = &a.cwd {
                    cwds.insert(a.terminal_id.clone(), cwd.clone());
                }
                let chat = a.agent_session.as_ref().filter(|s| transcript::readable(s));
                if let Some(session) = chat {
                    let reference = transcript::Reference {
                        session: session.clone(),
                        cwd: a.cwd.clone(),
                    };
                    chats.insert(a.terminal_id.clone(), reference);
                }
                let place = a.cwd.as_deref().and_then(|cwd| places.get(cwd));
                let seen = activity.entry(a.terminal_id.clone()).or_default();
                if seen.status != a.agent_status {
                    // A status first seen says nothing of when its turn began.
                    if !seen.status.is_empty()
                        && let Some(cwd) = &a.cwd
                    {
                        let was = worktree::in_turn(&seen.status);
                        let is = worktree::in_turn(&a.agent_status);
                        let session = turns.entry(a.terminal_id.clone()).or_default();
                        let turn = match (was, is) {
                            (false, true) => Some((session.begin(now), true)),
                            (true, false) => session.end().map(|n| (n, false)),
                            _ => None,
                        };
                        if let Some((number, start)) = turn {
                            boundaries.push((a.terminal_id.clone(), cwd.clone(), number, start));
                        }
                    }
                    seen.status.clone_from(&a.agent_status);
                    seen.changed = now;
                }
                if seen.transcript.is_none() {
                    // Found once: a harness's transcript stays where it is.
                    seen.transcript = chat.and_then(|session| {
                        match transcript::locate(
                            &self.config.transcripts,
                            session,
                            a.cwd.as_deref(),
                        )? {
                            transcript::Source::File(_, path) => Some(path),
                            _ => None,
                        }
                    });
                }
                let active_at = seen
                    .transcript
                    .as_deref()
                    .and_then(modified)
                    .unwrap_or(seen.changed);
                sessions.push(Session {
                    id: a.terminal_id.clone(),
                    pane_id: a.pane_id.clone(),
                    workspace: ws.label.clone(),
                    agent: a
                        .agent
                        .clone()
                        .or_else(|| a.name.clone())
                        .unwrap_or_else(|| "agent".to_owned()),
                    status: a.agent_status.clone(),
                    title: a.terminal_title_stripped.clone(),
                    cwd: a.cwd.clone(),
                    chat: chat.is_some(),
                    repo: place.map(|p| p.repo.clone()),
                    branch: place.and_then(|p| p.branch.clone()),
                    active_at: Some(active_at),
                });
            }
        }
        drop(activity);
        drop(turns);
        for (session, cwd, number, start) in boundaries {
            let turns = self.turns.clone();
            tokio::task::spawn_blocking(move || {
                // Outside a repository there is nothing to compare.
                if let Ok(tree) = worktree::snapshot(&cwd)
                    && let Some(turns) = turns.lock().expect("turns lock").get_mut(&session)
                {
                    turns.record(number, start, tree);
                }
            });
        }
        let agent_panes = panes.values().cloned().collect();
        self.publish(true, sessions, panes, chats, cwds, ready);
        Ok(agent_panes)
    }

    /// The working folder of a session the hub knows.
    fn cwd(&self, session: &str) -> Result<String> {
        let state = self.state.borrow();
        if !state.panes.contains_key(session) {
            bail!("no such session");
        }
        state
            .cwds
            .get(session)
            .cloned()
            .context("this session has no working folder")
    }

    /// What changed in a session's folder: in its working tree against
    /// `HEAD`, or during one of its turns; and the turns there are.
    async fn diff(&self, session: &str, turn: Option<u32>) -> Result<Outcome> {
        let cwd = self.cwd(session)?;
        let trees = match turn {
            Some(number) => Some(
                self.turns
                    .lock()
                    .expect("turns lock")
                    .get(session)
                    .context("no such turn")?
                    .trees(number)?,
            ),
            None => None,
        };
        let uncounted = self
            .turns
            .lock()
            .expect("turns lock")
            .get(session)
            .map(worktree::Turns::uncounted)
            .unwrap_or_default();
        let (files, counts) = tokio::task::spawn_blocking(move || -> Result<_> {
            let (from, to) = match trees {
                Some((start, Some(end))) => (start, end),
                // A turn that goes on: up to now.
                Some((start, None)) => (start, worktree::snapshot(&cwd)?),
                None => (worktree::head(&cwd)?, worktree::snapshot(&cwd)?),
            };
            let files = worktree::diff(&cwd, &from, &to)?;
            let counts: Vec<(u32, u32)> = uncounted
                .into_iter()
                .filter_map(|(n, start, end)| Some((n, worktree::count(&cwd, &start, &end).ok()?)))
                .collect();
            Ok((files, counts))
        })
        .await??;
        let mut all = self.turns.lock().expect("turns lock");
        let turns = all.get_mut(session).map_or_else(Vec::new, |turns| {
            for (number, files) in counts {
                turns.counted(number, files);
            }
            turns.list()
        });
        Ok(Outcome::Diff { files, turns })
    }

    /// Runs until the herdr connection fails.
    async fn follow(&self) -> Result<Infallible> {
        let socket = &self.config.herdr_socket;
        // Subscribe before the first snapshot so no change falls in between.
        let mut watched = BTreeSet::new();
        let mut events = herdr::subscribe(socket, &watched).await?;
        let mut places = git::Places::default();
        loop {
            let agent_panes = self.publish_snapshot(&mut places).await?;
            if agent_panes != watched {
                // Status changes are only reported for panes named in the
                // subscription. Open the new one, then look again for what
                // changed while neither was listening.
                events = herdr::subscribe(socket, &agent_panes).await?;
                watched = agent_panes;
                continue;
            }
            let closed = || "herdr closed the event stream";
            events.next_line().await?.with_context(closed)?;
            let deadline = Instant::now() + DEBOUNCE;
            while let Ok(line) = timeout_at(deadline, events.next_line()).await {
                line?.with_context(closed)?;
            }
        }
    }

    /// Keeps following herdr across its restarts, reporting each outage once.
    async fn follow_forever(&self) {
        let mut reported = false;
        loop {
            let Err(e) = self.follow().await;
            if self.state.borrow().online || !reported {
                eprintln!("mphd: {e:#}; retrying");
                reported = true;
            }
            self.publish(
                false,
                Vec::new(),
                HashMap::new(),
                HashMap::new(),
                HashMap::new(),
                HashSet::new(),
            );
            sleep(RETRY).await;
        }
    }

    /// Republishes the paired set whenever the registry file changes.
    async fn watch_devices(&self) {
        let mut seen = devices::modified(&self.config.home);
        loop {
            sleep(REVOCATION_POLL).await;
            let now = devices::modified(&self.config.home);
            if now == seen {
                continue;
            }
            match devices::digests(&self.config.home) {
                Ok(digests) => {
                    seen = now;
                    self.paired.send_replace(Arc::new(digests));
                }
                Err(e) => eprintln!("mphd: {e:#}"),
            }
        }
    }

    /// TLS, then a WebSocket upgrade that only a paired device's bearer
    /// secret completes.
    async fn handshake<S>(&self, stream: S) -> Result<(WebSocketStream<TlsStream<S>>, Device)>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        let tls = self
            .acceptor
            .accept(stream)
            .await
            .context("TLS handshake")?;
        let mut device = None;
        let limits = WebSocketConfig::default()
            .max_message_size(Some(MAX_MESSAGE_BYTES))
            .max_frame_size(Some(MAX_MESSAGE_BYTES));
        let check = |upgrade: &Upgrade, response: Response| {
            let secret = upgrade
                .headers()
                .get(AUTHORIZATION)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.strip_prefix("Bearer "));
            let (status, reason) = match secret.map(|s| devices::authenticate(&self.config.home, s))
            {
                Some(Ok(Some(found))) => {
                    device = Some(found);
                    return Ok(response);
                }
                Some(Err(e)) => {
                    eprintln!("mphd: {e:#}");
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "device registry unreadable",
                    )
                }
                _ => (StatusCode::UNAUTHORIZED, "unknown or missing token"),
            };
            let mut refusal = ErrorResponse::new(Some(reason.to_owned()));
            *refusal.status_mut() = status;
            Err(refusal)
        };
        let ws = tokio_tungstenite::accept_hdr_async_with_config(tls, check, Some(limits))
            .await
            .context("unauthorized or malformed upgrade")?;
        Ok((ws, device.context("upgrade accepted without a device")?))
    }

    fn vault(&self) -> Vault {
        Vault {
            home: self.config.home.clone(),
            backend: self.config.vault,
        }
    }

    fn pane(&self, session: &str) -> Result<String> {
        self.state
            .borrow()
            .panes
            .get(session)
            .cloned()
            .context("no such session")
    }

    /// Opens a workspace in `cwd` and starts `harness` in it, as
    /// [`Command::NewSession`] says, and submits `text` to it. Returns its
    /// terminal, and why `text` was not sent when it was not.
    async fn new_session(
        &self,
        cwd: &str,
        harness: Option<&str>,
        text: Option<&str>,
    ) -> Result<(String, Option<String>)> {
        let dir = Path::new(cwd);
        if !dir.is_absolute() || !dir.is_dir() {
            bail!("`{cwd}` is not a folder on this machine");
        }
        let socket = &self.config.herdr_socket;
        let label = dir.file_name().map_or_else(
            || cwd.to_owned(),
            |name| name.to_string_lossy().into_owned(),
        );
        let pane = herdr::create_workspace(socket, dir, &label).await?;
        let Some(kind) = harness else {
            return Ok((pane.terminal_id, None));
        };
        // herdr names every agent it starts, uniquely among the live ones:
        // the harness's name, or the first of `<kind>-2`, `<kind>-3`, … free.
        let refused = |e: &anyhow::Error, code: &str| {
            e.downcast_ref::<herdr::Refused>()
                .is_some_and(|r| r.code == code)
        };
        let mut started = Ok(());
        for n in 1..=MAX_AGENT_NAMES {
            let name = match n {
                1 => kind.to_owned(),
                n => format!("{kind}-{n}"),
            };
            started = herdr::start_agent(socket, &pane.pane_id, &name, kind).await;
            match &started {
                Err(e) if refused(e, "agent_name_taken") => continue,
                _ => break,
            }
        }
        match started {
            // It started, or it asks something first, such as whether to
            // trust the folder: the user answers that in the session.
            Ok(()) => {}
            Err(e) if refused(&e, "agent_not_ready") => {}
            Err(e) => {
                // Not left behind as a stray shell.
                let _ = herdr::close_workspace(socket, &pane.workspace_id).await;
                return Err(e);
            }
        }
        // herdr lists the agent with a later snapshot, and takes prompts
        // once the harness is up. Until then a first message would not reach
        // it: wait for that, or for it to ask something, as long as a
        // harness reasonably takes to start.
        let mut state = self.state.subscribe();
        let _ = timeout(
            STARTUP_WAIT,
            state.wait_for(|s| s.ready.contains(&pane.terminal_id)),
        )
        .await;
        // The session is open whatever becomes of the first message, so the
        // answer names it either way: asked again, the client would open a
        // second one.
        let unsent = match text {
            None => None,
            Some(text) => match herdr::prompt(socket, &pane.pane_id, text).await {
                Ok(()) => None,
                Err(e) if refused(&e, "agent_blocked") || refused(&e, "agent_not_ready") => {
                    Some(ASKS_FIRST.to_owned())
                }
                Err(e) => Some(format!("{e:#}")),
            },
        };
        Ok((pane.terminal_id, unsent))
    }

    /// What the session asks now, read afresh from herdr, and its pane:
    /// `None` unless herdr says it is blocked.
    async fn question(&self, session: &str) -> Result<(String, Option<Question>)> {
        let socket = &self.config.herdr_socket;
        let snapshot = herdr::snapshot(socket).await?;
        let agent = snapshot
            .agents
            .into_iter()
            .find(|a| a.terminal_id == session)
            .context("no such session")?;
        if agent.agent_status != "blocked" {
            return Ok((agent.pane_id, None));
        }
        let screen = herdr::read(socket, &agent.pane_id, QUESTION_LINES).await?;
        Ok((agent.pane_id, mphant_protocol::question::read(&screen)))
    }

    fn notify(&self, bot: Option<&str>, title: &str, body: &str) -> Result<()> {
        let title = title.trim();
        if title.is_empty() || title.chars().count() > MAX_NOTICE_TITLE {
            bail!("a notice title has 1 to {MAX_NOTICE_TITLE} characters");
        }
        if body.chars().count() > MAX_NOTICE_BODY {
            bail!("a notice body has at most {MAX_NOTICE_BODY} characters");
        }
        let id = self.notices.lock().expect("notices lock").issue(bot);
        let json = serde_json::to_string(&ServerMessage::Notice {
            bot: bot.map(str::to_owned),
            title: title.to_owned(),
            body: body.to_owned(),
            id,
        })?;
        // No receivers only means no device is connected right now.
        let _ = self.events.send(json.into());
        Ok(())
    }

    fn publish_approvals(&self) {
        let approvals = self
            .waiting
            .lock()
            .expect("approvals lock")
            .values()
            .map(|w| w.approval.clone())
            .collect();
        let json = serde_json::to_string(&ServerMessage::Approvals { approvals })
            .expect("approvals serialize");
        self.approvals_json.send_replace(json.into());
    }

    /// The app's configuration and the slot its server runs in. A bot gets
    /// only the apps chosen for it.
    async fn app(&self, bot: Option<&str>, name: &str) -> Result<(App, Slot)> {
        if let Some(bot) = bot
            && !self.may_use(bot, name)
        {
            bail!("`{name}` is not one of the apps this bot may use");
        }
        let app = apps::load(&self.config.home)?
            .into_iter()
            .find(|a| a.name == name)
            .with_context(|| format!("no app named `{name}`; see `mph apps`"))?;
        let slot = self
            .apps
            .lock()
            .await
            .entry(name.to_owned())
            .or_default()
            .clone();
        Ok((app, slot))
    }

    /// Stops the app's server, if it runs; the next use starts it again.
    async fn stop_app(&self, name: &str) {
        if name == browser::NAME {
            return self.close_browsers().await;
        }
        let slot = self.apps.lock().await.remove(name);
        if let Some(slot) = slot {
            *slot.lock().await = None;
        }
    }

    /// Whether the bot may use the app, by the bot's definition.
    fn may_use(&self, bot: &str, app: &str) -> bool {
        let bots = self.bots.lock().expect("bots lock");
        bots.iter()
            .find(|b| b.name == bot)
            .is_some_and(|b| b.may_use(app))
    }

    /// The app `name`, which is signed in to in a browser, once everything
    /// the user has to type in for that is there.
    fn signed_in_app(&self, name: &str) -> Result<App> {
        let home = &self.config.home;
        let app = apps::load(home)?
            .into_iter()
            .find(|a| a.name == name)
            .with_context(|| format!("`{name}` is not added; add it first"))?;
        let oauth = app
            .oauth
            .as_ref()
            .with_context(|| format!("`{name}` is not signed in to in a browser"))?;
        let vault = self.vault();
        if oauth.secrets().any(|secret| !vault.has(secret)) {
            bail!("type in what `{name}` asks for first; see `mph connectors`");
        }
        Ok(app)
    }

    /// After a sign-in: the app starts again with it, and is worth a try.
    async fn signed_in(&self, name: &str) -> Result<()> {
        self.stop_app(name).await;
        connectors::note(&self.config.home, name, None)
    }

    /// What people call the app: its title in the catalogue, or its name.
    fn app_title(&self, name: &str) -> String {
        connectors::entry(&self.config.home, name)
            .map_or_else(|_| name.to_owned(), |entry| entry.title)
    }

    /// The app's server, started now if it is not running, has exited, or
    /// was started from a configuration that has since changed. Whether it
    /// started is noted for the list of connectors.
    async fn server<'a>(
        &self,
        app: &App,
        running: &'a mut Option<Running>,
    ) -> Result<&'a mut Server> {
        let now = chrono::Utc::now().timestamp();
        if running
            .as_ref()
            .is_none_or(|r| r.app != *app || r.server.spent(now))
        {
            // Stop the old one first: two servers of one app may fight over
            // the same files or ports.
            *running = None;
            let home = &self.config.home;
            let server = match Server::start(app, &self.vault(), &self.http).await {
                Ok(server) => {
                    connectors::note(home, &app.name, None)?;
                    server
                }
                Err(e) => {
                    // Missing a key or a sign-in is a state of its own.
                    if Fault::of(&e) != Some(&Fault::SignIn) {
                        let sentence = Fault::sentence(&self.app_title(&app.name), &e);
                        connectors::note(home, &app.name, Some(sentence))?;
                    }
                    return Err(e.context(format!("app `{}`", app.name)));
                }
            };
            *running = Some(Running {
                app: app.clone(),
                server,
            });
        }
        Ok(&mut running
            .as_mut()
            .expect("the server was just started")
            .server)
    }

    async fn app_tool_list(&self, bot: Option<&str>, name: &str) -> Result<Vec<apps::Tool>> {
        let (app, slot) = self.app(bot, name).await?;
        if name == browser::NAME {
            return self.browser_tools(bot, &app).await;
        }
        if app.hub {
            return self.grok_bot_tools(&app);
        }
        let mut running = slot.lock().await;
        let server = self.server(&app, &mut running).await?;
        Ok(server.tools.clone())
    }

    /// Puts a request in front of the user and waits for the answer.
    /// Abandoning the wait withdraws the request.
    async fn ask(
        self: &Arc<Self>,
        bot: Option<&str>,
        title: String,
        mut detail: String,
        destination: Option<String>,
    ) -> Verdict {
        let id = self.next_approval.fetch_add(1, Ordering::Relaxed);
        if let Some((cut, _)) = detail.char_indices().nth(MAX_APPROVAL_DETAIL) {
            detail.truncate(cut);
            detail.push('…');
        }
        // A remote agent's call says whose it is.
        let title = mcp::CLIENT
            .try_with(|client| format!("{title} (for {client}, over MCP)"))
            .unwrap_or(title);
        let (decide, decision) = oneshot::channel();
        let approval = Approval {
            id,
            bot: bot.map(str::to_owned),
            title,
            detail,
            destination,
            active_at: Some(unix_now()),
        };
        self.waiting
            .lock()
            .expect("approvals lock")
            .insert(id, Waiting { approval, decide });
        self.publish_approvals();
        // Whatever ends the wait, the request leaves the list.
        let _withdraw = Withdraw {
            hub: self.clone(),
            id,
        };
        match timeout(APPROVAL_TIMEOUT, decision).await {
            Ok(Ok(true)) => Verdict::Allowed,
            Ok(Ok(false)) => Verdict::Denied,
            Ok(Err(_)) | Err(_) => Verdict::Unanswered,
        }
    }

    async fn app_call(
        self: &Arc<Self>,
        bot: Option<&str>,
        name: &str,
        tool: &str,
        arguments: &str,
    ) -> Result<String> {
        let arguments: Value = serde_json::from_str(arguments)
            .ok()
            .filter(Value::is_object)
            .context("the arguments must be a JSON object")?;
        let (app, slot) = self.app(bot, name).await?;
        if name == browser::NAME {
            return self.browser_call(bot, &app, tool, &arguments).await;
        }
        if app.hub {
            return self.grok_bot_call(bot, &app, tool, &arguments).await;
        }
        let rule = {
            let mut running = slot.lock().await;
            let server = self.server(&app, &mut running).await?;
            let known = server
                .tools
                .iter()
                .find(|t| t.name == tool)
                .with_context(|| {
                    format!("`{name}` has no tool `{tool}`; see `mph app tools {name}`")
                })?;
            app.rule(tool, known.destructive())
        };
        match rule {
            Rule::Allow => {}
            // The server is not held while the user thinks, so other calls
            // to the app go on.
            Rule::Ask => {
                let title = format!("{name}: {tool}");
                let detail = serde_json::to_string_pretty(&arguments)?;
                match self.ask(bot, title, detail, app.destination()).await {
                    Verdict::Allowed => {}
                    Verdict::Denied => return Err(Denied.into()),
                    Verdict::Unanswered => bail!(
                        "the user did not answer within {} minutes",
                        APPROVAL_TIMEOUT.as_secs() / 60
                    ),
                }
            }
            Rule::Refuse => {
                bail!("`{tool}` is never done for a bot; ask the user to do it themselves")
            }
        }
        let mut answer = None;
        loop {
            let outcome = {
                let mut running = slot.lock().await;
                self.server(&app, &mut running)
                    .await?
                    .call(tool, &arguments, answer.as_ref())
                    .await?
            };
            let confirm = match outcome {
                apps::Outcome::Text(text) => return Ok(text),
                apps::Outcome::Confirm(_) if answer.is_some() => {
                    bail!("`{name}` asked again after it had its answer; the call was not made")
                }
                apps::Outcome::Confirm(confirm) => confirm,
            };
            // The service asks before it acts. Where the user already
            // approved this very call, that is their answer; otherwise they
            // are asked now, in the service's words.
            let allow = match rule {
                Rule::Ask => true,
                _ => {
                    let title = format!("{name}: {tool}");
                    let detail = match confirm.question.is_empty() {
                        true => confirm.message.clone(),
                        false => format!("{}\n\n{}", confirm.message, confirm.question),
                    };
                    self.ask(bot, title, detail, app.destination()).await == Verdict::Allowed
                }
            };
            answer = Some(confirm.answer(allow));
        }
    }

    fn decide(&self, device: &Device, id: u64, allow: bool) -> Result<()> {
        if device.name.starts_with("bot:") {
            bail!("bots cannot answer approvals");
        }
        let waiting = self
            .waiting
            .lock()
            .expect("approvals lock")
            .remove(&id)
            .context("no such approval; it may have been answered already")?;
        self.publish_approvals();
        // The requester may have gone away in the meantime.
        let _ = waiting.decide.send(allow);
        Ok(())
    }

    /// The bot whose own login `device` is.
    fn own_bot(&self, device: &Device) -> Result<Definition> {
        let name = device
            .name
            .strip_prefix("bot:")
            .context("only a bot's own login has a bot's tools")?;
        self.bot_named(name)
    }

    fn bot_named(&self, name: &str) -> Result<Definition> {
        self.bots
            .lock()
            .expect("bots lock")
            .iter()
            .find(|b| b.name == name)
            .cloned()
            .with_context(|| format!("no bot named `{name}`"))
    }

    /// Makes sure the bot's pairing link exists and is still accepted, so
    /// `mph` run by the bot connects as the device `bot:<name>`.
    fn ensure_login(&self, bot: &Definition) -> Result<()> {
        let home = &self.config.home;
        let addr = self.addr.to_string();
        let path = bot.login_path();
        let saved = fs::read_to_string(&path)
            .ok()
            .and_then(|text| text.parse::<PairingLink>().ok())
            .filter(|link| link.addr == addr);
        if let Some(link) = saved
            && devices::authenticate(home, &link.code.secret)?.is_some()
        {
            return Ok(());
        }
        let device = bot.device();
        if devices::list(home)?.iter().any(|d| d.name == device) {
            devices::revoke(home, &device)?;
        }
        // Bots run on this machine and never go through a relay.
        let link = PairingLink {
            addr,
            relay: None,
            code: PairingCode {
                fingerprint: self.fingerprint,
                secret: devices::pair(home, &device, true)?,
            },
        };
        store::write_private(&path, link.to_string().as_bytes())
    }

    fn remove_bot(&self, name: &str) -> Result<()> {
        let home = &self.config.home;
        let device = bots::load(home, name)?.device();
        // Its engine stops before its files go.
        self.drop_chat(name);
        bots::remove(home, name)?;
        if devices::list(home)?.iter().any(|d| d.name == device) {
            devices::revoke(home, &device)?;
        }
        self.reload_bots()
    }

    /// Packs the bot into an archive for a device to fetch.
    async fn export(&self, bot: Definition) -> Result<Transfer> {
        let home = self.config.home.clone();
        let machine = self.config.machine.clone();
        let id = self.next_transfer.fetch_add(1, Ordering::Relaxed);
        // Compressing a large directory takes a while.
        tokio::task::spawn_blocking(move || {
            let mut made = Transfer::outgoing(&home, id)?;
            archive::pack(&bot, &machine, Local::now(), made.file())?;
            made.seal()?;
            Ok(made)
        })
        .await?
    }

    /// Makes a bot from an uploaded archive and returns its name and what
    /// the user should know about it. The inner error is what the archive
    /// asks for that only the user can vouch for; nothing was imported then.
    async fn import(
        &self,
        mut upload: Transfer,
        choices: archive::Choices,
    ) -> Result<Result<(String, Vec<String>), Vec<String>>> {
        let home = self.config.home.clone();
        let replace = choices.replace;
        let unpacked = tokio::task::spawn_blocking(move || {
            let staging = upload.beside("bot");
            let now = Local::now().fixed_offset();
            archive::unpack(&home, upload.file(), &staging, &choices, now)
        })
        .await??;
        let mut staged = match unpacked {
            Unpacked::Staged(staged) => staged,
            Unpacked::Untrusted(asks) => return Ok(Err(asks)),
        };
        let home = &self.config.home;
        let name = staged.name.clone();
        let dir = bots::dir(home, &name)?;
        store::create_private_dir(&home.join("bots"))?;
        // A bot that is replaced stops, and steps aside until the new one
        // is in its place.
        let aside = staged.dir.with_extension("old");
        let replaced = replace && fs::symlink_metadata(&dir).is_ok();
        if replaced {
            self.drop_chat(&name);
        }
        // Rereading the bots waits until the new one is in its place, so the
        // bot is never found missing in between.
        let rereading = self.rereading.lock().expect("rereading lock");
        if replaced {
            fs::rename(&dir, &aside)?;
        }
        if let Err(e) = fs::rename(&staged.dir, &dir) {
            if replaced {
                fs::rename(&aside, &dir)?;
            }
            return Err(e).with_context(|| format!("cannot put `{name}` in its place"));
        }
        drop(rereading);
        if replaced {
            let _ = fs::remove_dir_all(&aside);
            // Neither does the bot that comes get the browser of the one
            // that was there.
            self.forget_browser(&name).await?;
            // The login of the bot that was there went with its files.
            let device = format!("bot:{name}");
            if devices::list(home)?.iter().any(|d| d.name == device) {
                devices::revoke(home, &device)?;
            }
        }
        store::create_private(&home.join("USER.md"), b"")?;
        self.reload_bots()?;
        let mut notes = std::mem::take(&mut staged.notes);
        let bot = bots::load(home, &name)?;
        if let Some(missing) = bots::missing(&bot, &self.vault()) {
            notes.push(format!("It cannot answer yet: {missing}."));
        }
        notes.extend(bots::unasked(&bot));
        Ok(Ok((name, notes)))
    }

    /// Carries out a command about the connection's transfer, which is in
    /// `slot`. A piece that a command announces is expected in `pushing`.
    fn transfer_step(
        self: &Arc<Self>,
        id: u64,
        device: &Device,
        command: Command,
        slot: &mut Option<Transfer>,
        pushing: &mut Option<(u64, u64)>,
    ) -> Result<Step> {
        // The piece follows whatever is wrong with its announcement, so
        // that is judged when the piece is here.
        if let Command::Push { transfer } = command {
            *pushing = Some((id, transfer));
            return Ok(Step::Wait);
        }
        permit(device, &command)?;
        let home = &self.config.home;
        match command {
            Command::ExportBot { bot } => {
                let bot = bots::load(home, &bot)?;
                let hub = self.clone();
                Ok(Step::Later(Box::pin(async move {
                    match hub.export(bot).await {
                        Ok(made) => {
                            let reply = ServerMessage::Transfer {
                                id,
                                transfer: made.id,
                                bytes: made.bytes,
                            };
                            Finished {
                                reply: serde_json::to_string(&reply).expect("replies serialize"),
                                transfer: Some(made),
                            }
                        }
                        Err(e) => Finished {
                            reply: failed(id, format!("{e:#}")),
                            transfer: None,
                        },
                    }
                })))
            }
            Command::Pull { transfer, offset } => {
                let piece = named(slot, transfer)?.piece(offset)?;
                let bytes = piece.len() as u32;
                Ok(Step::Piece(ServerMessage::Chunk { id, bytes }, piece))
            }
            Command::Upload { bytes } => {
                if bytes == 0 || bytes > MAX_ARCHIVE_BYTES {
                    bail!(
                        "a bot's archive has at most {} MiB",
                        MAX_ARCHIVE_BYTES >> 20
                    );
                }
                let transfer = self.next_transfer.fetch_add(1, Ordering::Relaxed);
                *slot = Some(Transfer::incoming(home, transfer, bytes)?);
                Ok(Step::Reply(ServerMessage::Transfer {
                    id,
                    transfer,
                    bytes,
                }))
            }
            Command::ImportBot {
                transfer,
                name,
                replace,
                trust,
            } => {
                // Vouching is a decision, like an approval.
                if trust && device.name.starts_with("bot:") {
                    bail!("bots cannot vouch for an archive");
                }
                named(slot, transfer)?.whole()?;
                let upload = slot.take().context("the upload is gone")?;
                let choices = archive::Choices {
                    name,
                    replace,
                    trust,
                };
                let hub = self.clone();
                Ok(Step::Later(Box::pin(async move {
                    let reply = match hub.import(upload, choices).await {
                        Ok(Ok((bot, notes))) => ServerMessage::Imported { id, bot, notes },
                        Ok(Err(reasons)) => ServerMessage::Untrusted { id, reasons },
                        Err(e) => ServerMessage::Failed {
                            id,
                            message: format!("{e:#}"),
                            refusal: e.downcast_ref::<archive::NameTaken>().map(|taken| {
                                Refusal::NameTaken {
                                    name: taken.0.clone(),
                                }
                            }),
                        },
                    };
                    Finished {
                        reply: serde_json::to_string(&reply).expect("replies serialize"),
                        transfer: None,
                    }
                })))
            }
            Command::EndTransfer { transfer } => {
                if slot.as_ref().is_some_and(|held| held.id == transfer) {
                    *slot = None;
                }
                Ok(Step::Reply(ServerMessage::Done { id }))
            }
            _ => bail!("that is not about a transfer"),
        }
    }

    /// Fires routines when they are due: the routine's instruction is said
    /// in the bot's conversation. A routine that cannot run yet stays due
    /// and is tried on every tick; the reason is logged once.
    async fn run_routines(self: &Arc<Self>) {
        let mut waiting: HashSet<(String, String)> = HashSet::new();
        loop {
            sleep(self.config.routine_tick).await;
            // The user may have edited a bot's files by hand.
            if let Err(e) = self.reload_bots() {
                eprintln!("mphd: {e:#}");
            }
            let now = Local::now().fixed_offset();
            let bots = self.bots.lock().expect("bots lock").clone();
            for bot in bots {
                // So does a `bot.toml` that now names another engine.
                if chat::engine_differs(&bot)
                    && let Err(e) = self.engine_edited(&bot)
                {
                    eprintln!("mphd: bot `{}`: {e:#}", bot.name);
                }
                let due = match routines::due(&bot.dir, &bot.routines, now) {
                    Ok(due) => due,
                    Err(e) => {
                        if waiting.insert((bot.name.clone(), String::new())) {
                            eprintln!("mphd: routines of `{}`: {e:#}", bot.name);
                        }
                        continue;
                    }
                };
                for routine in due {
                    let key = (bot.name.clone(), routine.name.clone());
                    // A bot that is still at work gets the routine when it
                    // is free, instead of a growing queue of them.
                    let ran = if self.is_busy(&bot.name) {
                        Err(anyhow::anyhow!("the bot is busy"))
                    } else {
                        // The chat shows the user's words; the bot is also
                        // told that a routine is asking.
                        let prompt = routines::prompt(&routine);
                        self.say(&bot.name, Role::Routine, &routine.what, Some(&prompt))
                            .and_then(|()| routines::mark(&bot.dir, &routine.name, now))
                    };
                    match ran {
                        Ok(()) => {
                            waiting.remove(&key);
                        }
                        Err(e) => {
                            if waiting.insert(key) {
                                eprintln!(
                                    "mphd: routine `{}` of `{}` is waiting: {e:#}",
                                    routine.name, bot.name
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    async fn execute(self: &Arc<Self>, device: &Device, command: Command) -> Result<Outcome> {
        permit(device, &command)?;
        let home = &self.config.home;
        let socket = &self.config.herdr_socket;
        match command {
            Command::Read { session, lines } => {
                let lines = lines.min(MAX_READ_LINES);
                return herdr::read(socket, &self.pane(&session)?, lines)
                    .await
                    .map(Outcome::Text);
            }
            Command::Prompt { session, text } => {
                herdr::prompt(socket, &self.pane(&session)?, &text).await?;
            }
            Command::Keys { session, keys } => {
                herdr::send_keys(socket, &self.pane(&session)?, &keys).await?;
            }
            Command::Question { session } => {
                let (_, question) = self.question(&session).await?;
                return Ok(Outcome::Question { session, question });
            }
            Command::Answer {
                session,
                seen,
                keys,
            } => {
                // Keys meant for one question never reach another: what
                // cannot be read again counts as changed.
                match self.question(&session).await {
                    Ok((pane, Some(question))) if question.seen == seen => {
                        herdr::send_keys(socket, &pane, &keys).await?;
                    }
                    Ok((_, question)) => return Ok(Outcome::Question { session, question }),
                    Err(e) => {
                        eprintln!("mphd: cannot read what `{session}` asks: {e:#}");
                        return Ok(Outcome::Question {
                            session,
                            question: None,
                        });
                    }
                }
            }
            Command::OpenPane { session } => {
                no_bot(device, "open panes")?;
                // Fresh from herdr: the pane as it is now, and where it works.
                let snapshot = herdr::snapshot(socket).await?;
                let agent = snapshot
                    .agents
                    .iter()
                    .find(|a| a.terminal_id == session)
                    .context("no such session")?;
                herdr::split_pane(socket, &agent.pane_id, agent.cwd.as_deref()).await?;
            }
            Command::Files { session, path } => {
                let cwd = self.cwd(&session)?;
                let listed = tokio::task::spawn_blocking(move || {
                    worktree::list(&cwd, &path).map(|(entries, truncated)| Outcome::Files {
                        path,
                        entries,
                        truncated,
                    })
                });
                return listed.await?;
            }
            Command::ReadFile { session, path } => {
                let cwd = self.cwd(&session)?;
                let read = tokio::task::spawn_blocking(move || {
                    worktree::read(&cwd, &path).map(|(size, body)| Outcome::FileText {
                        path,
                        size,
                        body,
                    })
                });
                return read.await?;
            }
            Command::Diff { session, turn } => return self.diff(&session, turn).await,
            Command::NewSession { cwd, harness, text } => {
                no_bot(device, "open sessions")?;
                let (session, unsent) = self
                    .new_session(&cwd, harness.as_deref(), text.as_deref())
                    .await?;
                return Ok(Outcome::SessionOpened { session, unsent });
            }
            Command::CreateBot {
                name,
                title,
                engine,
                model,
                cwd,
                instructions,
            } => {
                let bot = bots::create(
                    home,
                    &name,
                    &title,
                    &engine,
                    model.as_deref(),
                    cwd.as_deref(),
                    &instructions,
                )?;
                self.reload_bots()?;
                // Whoever chose an engine that acts without asking hears so.
                if let Some(warning) = bots::unasked(&bot) {
                    return Ok(Outcome::Text(warning));
                }
            }
            Command::RemoveBot { bot } => {
                self.remove_bot(&bot)?;
                // Sites it was signed in to are not handed to a later bot of
                // the same name.
                self.forget_browser(&bot).await?;
            }
            Command::Say { bot, text } => self.say(&bot, Role::User, &text, None)?,
            Command::History { bot, limit } => {
                return self.history(&bot, limit as usize).map(Outcome::History);
            }
            Command::Stop { bot } => self.stop_bot(&bot)?,
            Command::NewChat { bot } => self.new_chat(&bot)?,
            Command::Retry { bot, problem } => {
                return self.retry(&bot, problem).map(Outcome::Retrying);
            }
            Command::ProblemDetail { bot, problem } => {
                return self.problem_detail(&bot, problem).map(Outcome::Text);
            }
            Command::EditBot {
                bot,
                title,
                engine,
                model,
                cwd,
                instructions,
            } => {
                bots::edit(
                    home,
                    &bot,
                    &title,
                    &engine,
                    model.as_deref(),
                    cwd.as_deref(),
                    &instructions,
                )?;
                self.reload_bots()?;
                let edited = bots::load(home, &bot)?;
                // The chat says at once when another engine answers now.
                self.engine_edited(&edited)?;
                if let Some(warning) = bots::unasked(&edited) {
                    return Ok(Outcome::Text(warning));
                }
            }
            Command::Instructions { bot } => {
                return bots::read_instructions(home, &bot).map(Outcome::Text);
            }
            Command::Engines => return Ok(Outcome::Engines(bots::engines(&self.vault()))),
            Command::Usage => {
                let roots = self.config.transcripts.clone();
                let now = chrono::Utc::now().timestamp().try_into().unwrap_or(0);
                let read = tokio::task::spawn_blocking(move || usage::read(&roots, now));
                return Ok(Outcome::Usage(read.await?));
            }
            Command::SetSecret { name, secret } => {
                // A bot that could change a key could point an app at an
                // account of its choosing.
                if device.name.starts_with("bot:") {
                    bail!("bots cannot change secrets");
                }
                self.vault().set(&name, &secret)?;
            }
            Command::Voice => return voice::settings(home).map(Outcome::Voice),
            Command::SetVoice { voice } => {
                // Whoever chooses the provider chooses who hears the calls.
                if device.name.starts_with("bot:") {
                    bail!("bots cannot change the voice settings");
                }
                voice::set(home, voice)?;
            }
            Command::StartCall { .. } | Command::EndCall => {
                bail!("a call belongs to the connection it was started on");
            }
            Command::SessionChat { .. } | Command::LeaveSessionChat { .. } => {
                bail!("a session chat belongs to the connection that follows it");
            }
            Command::Notify { title, body } => {
                self.notify(device.name.strip_prefix("bot:"), &title, &body)?;
            }
            Command::SetRoutine { bot, routine } => {
                let bot = bots::load(home, &bot)?;
                routines::set(&bot.dir, routine, Local::now().fixed_offset())?;
                self.reload_bots()?;
            }
            Command::RemoveRoutine { bot, routine } => {
                routines::remove(&bots::load(home, &bot)?.dir, &routine)?;
                self.reload_bots()?;
            }
            Command::Apps => {
                let bot = device.name.strip_prefix("bot:");
                let names: Vec<String> = apps::load(home)?
                    .into_iter()
                    .map(|a| a.name)
                    .filter(|name| bot.is_none_or(|bot| self.may_use(bot, name)))
                    .collect();
                return Ok(Outcome::Text(names.join("\n")));
            }
            Command::AppTools { app } => {
                let tools = self
                    .app_tool_list(device.name.strip_prefix("bot:"), &app)
                    .await?;
                return Ok(Outcome::Text(serde_json::to_string_pretty(&tools)?));
            }
            Command::AppCall {
                app,
                tool,
                arguments,
            } => {
                let bot = device.name.strip_prefix("bot:");
                return self
                    .app_call(bot, &app, &tool, &arguments)
                    .await
                    .map(Outcome::Text);
            }
            Command::BotTools => {
                let bot = self.own_bot(device)?;
                let tools = self.tools_for_mcp(&bot).await;
                return Ok(Outcome::Text(serde_json::to_string(&tools)?));
            }
            Command::BotTool { name, arguments } => {
                let bot = self.own_bot(device)?;
                return self
                    .bot_tool(&bot, &name, &arguments)
                    .await
                    .map(Outcome::Text);
            }
            Command::Decide { approval, allow } => self.decide(device, approval, allow)?,
            Command::Connectors => {
                return connectors::list(home, &self.vault()).map(Outcome::Connectors);
            }
            Command::AddConnector { connector } => {
                no_bot(device, "add connectors")?;
                connectors::add(home, &connector)?;
            }
            Command::RemoveConnector { connector, forget } => {
                no_bot(device, "remove connectors")?;
                oauth::cancel(&self.signins, &connector);
                connectors::remove(home, &self.vault(), &connector, forget)?;
                self.stop_app(&connector).await;
            }
            Command::SetConnectorSecret {
                connector,
                key,
                secret,
            } => {
                // A bot that could change a key could point a connector at
                // an account of its choosing.
                no_bot(device, "change secrets")?;
                connectors::set_secret(home, &self.vault(), &connector, &key, &secret)?;
                self.stop_app(&connector).await;
            }
            Command::SignIn { connector } => {
                no_bot(device, "sign in")?;
                let app = self.signed_in_app(&connector)?;
                return oauth::start(&self.http, &self.vault(), &app, &self.signins)
                    .await
                    .map(Outcome::SignIn);
            }
            Command::FinishSignIn {
                connector,
                redirect,
            } => {
                no_bot(device, "sign in")?;
                oauth::finish(
                    &self.http,
                    &self.vault(),
                    &self.signins,
                    &connector,
                    &redirect,
                )
                .await?;
                self.signed_in(&connector).await?;
            }
            Command::AwaitSignIn { connector } => {
                no_bot(device, "sign in")?;
                oauth::wait(&self.vault(), &self.signins, &connector).await?;
                self.signed_in(&connector).await?;
            }
            Command::CheckConnector { connector } => {
                no_bot(device, "check connectors")?;
                self.stop_app(&connector).await;
                if let Err(e) = self.app_tool_list(None, &connector).await {
                    bail!(Fault::sentence(&self.app_title(&connector), &e));
                }
            }
            Command::SetBotConnectors { bot, connectors } => {
                no_bot(device, "choose connectors")?;
                if let Some(chosen) = &connectors {
                    let known: Vec<String> = connectors::catalogue(home)?
                        .into_iter()
                        .map(|entry| entry.name().to_owned())
                        .chain(apps::written(home)?.into_iter().map(|app| app.name))
                        .collect();
                    if let Some(unknown) = chosen.iter().find(|name| !known.contains(name)) {
                        bail!("there is no connector or app `{unknown}`");
                    }
                }
                bots::set_connectors(home, &bot, connectors)?;
                self.reload_bots()?;
            }
            Command::Roles => return roles::list(home, &self.vault()).map(Outcome::Roles),
            Command::CreateBotFromRole {
                role,
                name,
                title,
                engine,
                model,
                about,
                routines,
                start,
            } => {
                let request = roles::Request {
                    role,
                    name,
                    title,
                    engine,
                    model,
                    about,
                    routines,
                };
                let made =
                    roles::create(home, &self.vault(), request, Local::now().fixed_offset())?;
                self.reload_bots()?;
                // Whoever is given an engine that acts without asking hears so.
                let notes: Vec<String> = bots::unasked(&made.bot).into_iter().collect();
                if start {
                    self.say(&made.bot.name, Role::User, &made.first, None)?;
                }
                return Ok(Outcome::BotCreated {
                    bot: made.bot.name,
                    notes,
                });
            }
            Command::Memory { bot } => return bots::read_memory(home, &bot).map(Outcome::Text),
            Command::SetMemory { bot, text } => bots::write_memory(home, &bot, &text)?,
            Command::UserNotes => return bots::read_user_notes(home).map(Outcome::Text),
            Command::SetUserNotes { text } => bots::write_user_notes(home, &text)?,
            Command::Seen { bot, seq } => self.seen(device, &bot, seq)?,
            Command::SeenNotice { notice } => self.seen_notice(device, notice)?,
            Command::FollowRelay => bail!("following the relay belongs to a connection"),
            Command::WatchBrowser { .. }
            | Command::LeaveBrowser { .. }
            | Command::FrameSeen { .. }
            | Command::TakeOver { .. }
            | Command::BrowserInput { .. }
            | Command::HandBack { .. } => {
                bail!("a browser is watched and taken over on a connection");
            }
            Command::ForgetBrowser { bot } => {
                no_bot(device, "forget a browser")?;
                bots::load(home, &bot)?;
                self.forget_browser(&bot).await?;
            }
            Command::SetBotMode { bot, mode } => {
                no_bot(device, "switch a bot's permission mode")?;
                bots::load(home, &bot)?.set_mode(&mode)?;
                self.publish_bots();
            }
            Command::ExportBot { .. }
            | Command::Pull { .. }
            | Command::Upload { .. }
            | Command::Push { .. }
            | Command::ImportBot { .. }
            | Command::EndTransfer { .. } => {
                bail!("a transfer belongs to the connection it was started on");
            }
        }
        Ok(Outcome::Done)
    }

    /// Places a voice call for `device` with the bot. The call ends when
    /// what is returned is dropped.
    fn start_call(self: &Arc<Self>, device: &Device, bot: &str) -> Result<Call> {
        if !device.control {
            bail!("this device is paired read-only");
        }
        // A call costs money by the minute, and is for a person.
        if device.name.starts_with("bot:") {
            bail!("bots cannot place calls");
        }
        let bot = bots::load(&self.config.home, bot)?;
        // Why a call cannot be placed or fails is told in plain words, here
        // and in the bot's conversation, like a turn that fails.
        let subject = voice::subject(&self.config.home)?;
        let line = match voice::line(&self.config.home, &self.vault()) {
            Ok(line) => line,
            Err(e) => bail!(self.call_problem(&bot, &subject, &e)),
        };
        let (mic, heard) = mpsc::channel(CALL_BACKLOG);
        let (said, out) = mpsc::channel(CALL_BACKLOG);
        let hub = self.clone();
        let task = tokio::spawn(async move {
            let subject = line.subject().clone();
            let reason =
                match voice::call(hub.clone(), bot.clone(), line, heard, said.clone()).await {
                    Ok(reason) => reason,
                    Err(e) => hub.call_problem(&bot, &subject, &e),
                };
            let reason = Some(reason).filter(|reason| !reason.is_empty());
            let _ = said.send(CallOut::Ended(reason)).await;
        });
        Ok(Call { mic, out, task })
    }

    /// The follower of a session's transcript, started if no connection
    /// follows it yet. It stops once no connection holds it.
    fn follower(self: &Arc<Self>, session: &str) -> Result<Arc<transcript::Follower>> {
        if !self.state.borrow().chats.contains_key(session) {
            if self.state.borrow().panes.contains_key(session) {
                bail!("this session's conversation cannot be read; read its terminal instead");
            }
            bail!("no such session");
        }
        let mut followers = self.followers.lock().expect("followers lock");
        if let Some(follower) = followers.get(session).and_then(Weak::upgrade) {
            return Ok(follower);
        }
        followers.retain(|_, follower| follower.strong_count() > 0);
        let follower = Arc::new(transcript::Follower::default());
        followers.insert(session.to_owned(), Arc::downgrade(&follower));
        let (hub, held, session) = (self.clone(), Arc::downgrade(&follower), session.to_owned());
        tokio::spawn(async move {
            loop {
                sleep(SESSION_POLL).await;
                let Some(follower) = held.upgrade() else {
                    return;
                };
                hub.poll_session(&session, follower).await;
            }
        });
        Ok(follower)
    }

    /// Reads what is new in a session's transcript and tells the
    /// connections that follow it.
    async fn poll_session(self: &Arc<Self>, session: &str, follower: Arc<transcript::Follower>) {
        let reference = self.state.borrow().chats.get(session).cloned();
        let hub = self.clone();
        let session: Arc<str> = session.into();
        let polled = tokio::task::spawn_blocking(move || {
            follower.poll(
                reference.as_ref(),
                &hub.config.transcripts,
                |rev, update| {
                    let message = match update {
                        transcript::Update::Message(message) => ServerMessage::SessionChat {
                            session: session.to_string(),
                            message,
                        },
                        transcript::Update::Cleared => ServerMessage::SessionCleared {
                            session: session.to_string(),
                        },
                    };
                    let json = serde_json::to_string(&message).expect("session updates serialize");
                    let _ = hub.session_events.send(SessionEvent {
                        session: session.clone(),
                        rev,
                        json: json.into(),
                    });
                },
            );
        });
        if let Err(e) = polled.await {
            eprintln!("mphd: following a session failed: {e}");
        }
    }

    /// Starts following a session and returns its follower, the number of
    /// the last update its history includes, and the history: at most
    /// `limit` messages, fewer if more would not fit into one message.
    async fn session_history(
        self: &Arc<Self>,
        session: &str,
        limit: u32,
    ) -> Result<(Arc<transcript::Follower>, u64, Vec<ChatMessage>)> {
        let follower = self.follower(session)?;
        self.poll_session(session, follower.clone()).await;
        let (rev, mut messages) = follower.history((limit as usize).min(transcript::KEPT));
        // Newest first, as many as fit beside the envelope.
        let mut room = MAX_MESSAGE_BYTES - 4096;
        let mut fit = 0;
        for message in messages.iter().rev() {
            let size = serde_json::to_string(message).map_or(usize::MAX, |json| json.len() + 1);
            let Some(left) = room.checked_sub(size) else {
                break;
            };
            room = left;
            fit += 1;
        }
        messages.drain(..messages.len() - fit);
        Ok((follower, rev, messages))
    }

    /// Runs a command and serializes the one reply it gets.
    async fn reply(self: &Arc<Self>, id: u64, device: &Device, command: Command) -> String {
        let reply = match self.execute(device, command).await {
            Ok(Outcome::Done) => ServerMessage::Done { id },
            Ok(Outcome::Text(text)) => ServerMessage::Text { id, text },
            Ok(Outcome::History(messages)) => ServerMessage::History { id, messages },
            Ok(Outcome::Engines(engines)) => ServerMessage::Engines { id, engines },
            Ok(Outcome::Usage(engines)) => ServerMessage::Usage { id, engines },
            Ok(Outcome::Voice(voice)) => ServerMessage::Voice { id, voice },
            Ok(Outcome::Retrying(seq)) => ServerMessage::Retrying { id, seq },
            Ok(Outcome::Connectors(connectors)) => ServerMessage::Connectors { id, connectors },
            Ok(Outcome::Roles(roles)) => ServerMessage::Roles { id, roles },
            Ok(Outcome::BotCreated { bot, notes }) => ServerMessage::BotCreated { id, bot, notes },
            Ok(Outcome::SessionOpened { session, unsent }) => ServerMessage::SessionOpened {
                id,
                session,
                unsent,
            },
            Ok(Outcome::Question { session, question }) => ServerMessage::Question {
                id,
                session,
                question,
            },
            Ok(Outcome::Files {
                path,
                entries,
                truncated,
            }) => ServerMessage::Files {
                id,
                path,
                entries,
                truncated,
            },
            Ok(Outcome::FileText { path, size, body }) => ServerMessage::FileText {
                id,
                path,
                size,
                body,
            },
            Ok(Outcome::Diff { files, turns }) => ServerMessage::Diff { id, files, turns },
            Ok(Outcome::SignIn(started)) => ServerMessage::SignIn {
                id,
                url: started.url,
                code: started.code,
                redirect: started.redirect,
                expires: started.expires,
            },
            Err(e) => ServerMessage::Failed {
                id,
                message: format!("{e:#}"),
                refusal: e
                    .downcast_ref::<archive::NameTaken>()
                    .map(|taken| Refusal::NameTaken {
                        name: taken.0.clone(),
                    }),
            },
        };
        let json = serde_json::to_string(&reply).expect("replies serialize");
        if json.len() > MAX_MESSAGE_BYTES {
            // The client would close the connection over it.
            return failed(id, "the answer is too large to send");
        }
        json
    }

    /// Serves one device on `stream`: a TCP connection, or a pipe through
    /// the relay.
    async fn serve<S>(self: &Arc<Self>, stream: S, peer: impl std::fmt::Display) -> Result<()>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        let (ws, device) = timeout(HANDSHAKE_TIMEOUT, self.handshake(stream))
            .await
            .context("handshake timed out")??;
        eprintln!("mphd: {} connected from {peer}", device.name);
        // A bot's own device comes and goes with every call it makes, and
        // is not listed among the user's devices.
        let _presence =
            (!device.name.starts_with("bot:")).then(|| Presence::new(&self.config.home, &device));
        let (mut sink, mut source) = ws.split();
        let mut state = self.state.subscribe();
        let mut bots = self.bots_json.subscribe();
        let mut paired = self.paired.subscribe();
        let mut events = self.events.subscribe();
        let mut approvals = self.approvals_json.subscribe();
        let mut session_events = self.session_events.subscribe();
        let mut relay = self.relay.subscribe();
        // Whether this device asked to hear which relay the hub uses.
        let mut follows_relay = false;
        // The sessions this connection follows, each with the number of
        // the last update its history already held.
        let mut following: HashMap<String, (Arc<transcript::Follower>, u64)> = HashMap::new();
        let mut call: Option<Call> = None;
        // The archive this connection is fetching or sending, and the
        // request and transfer of a piece that was announced.
        let mut transfer: Option<Transfer> = None;
        let mut pushing: Option<(u64, u64)> = None;
        // The bot's browser this connection watches, and those it took over.
        let connection = self.browsers.connection();
        let mut watching: Option<browser::Watching> = None;
        let mut holding: HashMap<String, browser::Hold> = HashMap::new();
        let welcome = ServerMessage::Welcome {
            control: device.control,
            herdr_socket: self.config.herdr_socket.display().to_string(),
            protocol: PROTOCOL_VERSION,
            features: self
                .relay
                .borrow()
                .iter()
                .map(|_| FEATURE_RELAY.to_owned())
                .collect(),
        };
        sink.send(Message::text(serde_json::to_string(&welcome)?))
            .await?;
        // Then a new connection always hears the sessions, the bots, and
        // what waits for approval, in that order.
        let sessions = state.borrow_and_update().json.clone();
        sink.send(Message::text(&*sessions)).await?;
        let roster = bots.borrow_and_update().clone();
        sink.send(Message::text(&*roster)).await?;
        let pending = approvals.borrow_and_update().clone();
        sink.send(Message::text(&*pending)).await?;
        // And what was seen on other devices before it came.
        for seen in self.seen_so_far() {
            sink.send(Message::text(seen)).await?;
        }
        let (answers, mut outbox) = mpsc::channel::<Finished>(8);
        let mut calls = JoinSet::new();
        loop {
            tokio::select! {
                // In this order, so a revoked device hears nothing more, and
                // a bot's last message arrives before the news that it is
                // done.
                biased;
                changed = paired.changed() => {
                    changed?;
                    if !paired.borrow_and_update().contains(&device.token_sha256) {
                        eprintln!("mphd: {} was revoked; closing {peer}", device.name);
                        let frame = CloseFrame { code: CloseCode::Policy, reason: "device revoked".into() };
                        sink.send(Message::Close(Some(frame))).await?;
                        return Ok(());
                    }
                }
                event = events.recv() => match event {
                    Ok(json) => sink.send(Message::text(&*json)).await?,
                    // Chat messages were missed. The client reads them
                    // again when it reconnects.
                    Err(RecvError::Lagged(_)) => bail!("{} fell too far behind", device.name),
                    Err(RecvError::Closed) => return Ok(()),
                },
                event = session_events.recv() => match event {
                    Ok(event) => {
                        if following.get(&*event.session).is_some_and(|(_, rev)| event.rev > *rev) {
                            sink.send(Message::text(&*event.json)).await?;
                        }
                    }
                    Err(RecvError::Lagged(_)) if !following.is_empty() => {
                        bail!("{} fell too far behind", device.name);
                    }
                    Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => return Ok(()),
                },
                changed = state.changed() => {
                    changed?;
                    let json = state.borrow_and_update().json.clone();
                    sink.send(Message::text(&*json)).await?;
                }
                changed = relay.changed(), if follows_relay => {
                    changed?;
                    let host = relay.borrow_and_update().clone();
                    let json = serde_json::to_string(&ServerMessage::Relay { host })?;
                    sink.send(Message::text(json)).await?;
                }
                changed = bots.changed() => {
                    changed?;
                    let json = bots.borrow_and_update().clone();
                    sink.send(Message::text(&*json)).await?;
                }
                changed = approvals.changed() => {
                    changed?;
                    let json = approvals.borrow_and_update().clone();
                    sink.send(Message::text(&*json)).await?;
                }
                Some(finished) = outbox.recv() => {
                    // A new transfer takes the place of the one before.
                    if finished.transfer.is_some() {
                        transfer = finished.transfer;
                    }
                    sink.send(Message::text(finished.reply)).await?;
                }
                out = async {
                    match &mut call {
                        Some(call) => call.out.recv().await,
                        None => std::future::pending().await,
                    }
                } => match out {
                    Some(CallOut::Audio(said)) => sink.send(Message::binary(said)).await?,
                    Some(CallOut::Interrupted) => {
                        let json = serde_json::to_string(&ServerMessage::CallInterrupted)?;
                        sink.send(Message::text(json)).await?;
                    }
                    ended => {
                        call = None;
                        let reason = match ended {
                            Some(CallOut::Ended(reason)) => reason,
                            _ => None,
                        };
                        let json = serde_json::to_string(&ServerMessage::CallEnded { reason })?;
                        sink.send(Message::text(json)).await?;
                    }
                },
                changed = async {
                    match &mut watching {
                        Some(watched) => watched.screen.changed().await,
                        None => std::future::pending().await,
                    }
                } => {
                    let watched = watching.as_mut().expect("a browser is watched");
                    match changed.ok().and_then(|()| watched.next()) {
                        None => {
                            let bot = watched.bot.clone();
                            watching = None;
                            let json = serde_json::to_string(&ServerMessage::BrowserClosed { bot })?;
                            sink.send(Message::text(json)).await?;
                        }
                        // The newest frame goes once the last was seen.
                        Some(None) => {}
                        Some(Some(shot)) if watched.unseen.is_some() || shot.seq <= watched.sent => {}
                        Some(Some(shot)) => {
                            let frame = ServerMessage::BrowserFrame {
                                frame: BrowserFrame {
                                    bot: watched.bot.clone(),
                                    seq: shot.seq,
                                    width: shot.width,
                                    height: shot.height,
                                    url: shot.url.clone(),
                                    title: shot.title.clone(),
                                },
                                bytes: shot.jpeg.len() as u32,
                            };
                            watched.unseen = Some(shot.seq);
                            watched.sent = shot.seq;
                            // Back to back: nothing else is sent in between.
                            sink.send(Message::text(serde_json::to_string(&frame)?)).await?;
                            sink.send(Message::binary(shot.jpeg.clone())).await?;
                        }
                    }
                }
                incoming = source.next() => match incoming {
                    None | Some(Ok(Message::Close(_))) => return Ok(()),
                    Some(Ok(Message::Text(text))) => {
                        if let Some((announced, _)) = pushing.take() {
                            let reply = failed(announced, "the piece did not follow its announcement");
                            sink.send(Message::text(reply)).await?;
                        }
                        let Request { id, command } =
                            serde_json::from_str(&text).context("malformed request")?;
                        let reply = match command {
                            // A call lives and ends with this connection.
                            Command::StartCall { bot } => {
                                let reply = match self.start_call(&device, &bot) {
                                    Ok(started) => {
                                        call = Some(started);
                                        ServerMessage::Done { id }
                                    }
                                    Err(e) => ServerMessage::Failed { id, message: format!("{e:#}"), refusal: None },
                                };
                                serde_json::to_string(&reply)?
                            }
                            Command::EndCall => {
                                call = None;
                                serde_json::to_string(&ServerMessage::Done { id })?
                            }
                            Command::SessionChat { session, limit } => {
                                let opened = match permit(&device, &Command::SessionChat { session: session.clone(), limit }) {
                                    Err(e) => Err(e),
                                    Ok(()) if !following.contains_key(&session) && following.len() >= MAX_FOLLOWED => {
                                        Err(anyhow::anyhow!("this connection follows {MAX_FOLLOWED} sessions already"))
                                    }
                                    Ok(()) => self.session_history(&session, limit).await,
                                };
                                match opened {
                                    Ok((follower, rev, messages)) => {
                                        following.insert(session.clone(), (follower, rev));
                                        serde_json::to_string(&ServerMessage::SessionHistory { id, session, messages })?
                                    }
                                    Err(e) => failed(id, format!("{e:#}")),
                                }
                            }
                            Command::LeaveSessionChat { session } => {
                                following.remove(&session);
                                serde_json::to_string(&ServerMessage::Done { id })?
                            }
                            Command::FollowRelay => {
                                follows_relay = true;
                                let host = relay.borrow_and_update().clone();
                                let done = serde_json::to_string(&ServerMessage::Done { id })?;
                                sink.send(Message::text(done)).await?;
                                serde_json::to_string(&ServerMessage::Relay { host })?
                            }
                            Command::WatchBrowser { bot } => match self.watch_browser(&device, &bot) {
                                Ok(started) => {
                                    watching = Some(started);
                                    serde_json::to_string(&ServerMessage::Done { id })?
                                }
                                Err(e) => failed(id, format!("{e:#}")),
                            },
                            Command::LeaveBrowser { bot } => {
                                if watching.as_ref().is_some_and(|w| w.bot == bot) {
                                    watching = None;
                                }
                                serde_json::to_string(&ServerMessage::Done { id })?
                            }
                            Command::FrameSeen { bot, seq } => {
                                if let Some(watched) = watching.as_mut().filter(|w| w.bot == bot && w.unseen == Some(seq)) {
                                    watched.unseen = None;
                                    // A newer frame may be waiting.
                                    watched.screen.mark_changed();
                                }
                                serde_json::to_string(&ServerMessage::Done { id })?
                            }
                            Command::TakeOver { bot } => match self.take_over(&device, connection, &bot).await {
                                Ok(hold) => {
                                    holding.insert(bot, hold);
                                    serde_json::to_string(&ServerMessage::Done { id })?
                                }
                                Err(e) => failed(id, format!("{e:#}")),
                            },
                            Command::BrowserInput { bot, input } => {
                                let put = match holding.get(&bot) {
                                    Some(hold) => self.browser_input(hold, input).await,
                                    None => Err(anyhow::anyhow!("this device has not taken over the browser of `{bot}`")),
                                };
                                match put {
                                    Ok(()) => serde_json::to_string(&ServerMessage::Done { id })?,
                                    Err(e) => failed(id, format!("{e:#}")),
                                }
                            }
                            Command::HandBack { bot } => {
                                holding.remove(&bot);
                                serde_json::to_string(&ServerMessage::Done { id })?
                            }
                            Command::NewSession { .. }
                            | Command::AppCall { .. }
                            | Command::BotTools
                            | Command::BotTool { .. }
                            | Command::SignIn { .. }
                            | Command::FinishSignIn { .. }
                            | Command::AwaitSignIn { .. }
                            | Command::CheckConnector { .. } => {
                                // An app call may wait minutes for the user,
                                // and listing a bot's tools starts its apps.
                                // They run beside the connection so everything
                                // else keeps flowing, and end with the connection.
                                let hub = self.clone();
                                let device = device.clone();
                                let answers = answers.clone();
                                calls.spawn(async move {
                                    let reply = hub.reply(id, &device, command).await;
                                    let _ = answers.send(Finished { reply, transfer: None }).await;
                                });
                                continue;
                            }
                            Command::ExportBot { .. }
                            | Command::Pull { .. }
                            | Command::Upload { .. }
                            | Command::Push { .. }
                            | Command::ImportBot { .. }
                            | Command::EndTransfer { .. } => {
                                match self.transfer_step(id, &device, command, &mut transfer, &mut pushing) {
                                    Ok(Step::Reply(reply)) => serde_json::to_string(&reply)?,
                                    Ok(Step::Piece(reply, piece)) => {
                                        // Back to back: nothing else is
                                        // sent from here in between.
                                        sink.send(Message::text(serde_json::to_string(&reply)?)).await?;
                                        sink.send(Message::binary(piece)).await?;
                                        continue;
                                    }
                                    Ok(Step::Wait) => continue,
                                    // Packing and unpacking take a while;
                                    // like an app call they run beside the
                                    // connection and end with it.
                                    Ok(Step::Later(work)) => {
                                        let answers = answers.clone();
                                        calls.spawn(async move {
                                            let _ = answers.send(work.await).await;
                                        });
                                        continue;
                                    }
                                    Err(e) => failed(id, format!("{e:#}")),
                                }
                            }
                            command => self.reply(id, &device, command).await,
                        };
                        sink.send(Message::text(reply)).await?;
                    }
                    Some(Ok(Message::Binary(data))) => {
                        if let Some((id, wanted)) = pushing.take() {
                            let push = Command::Push { transfer: wanted };
                            let taken = permit(&device, &push)
                                .and_then(|()| named(&mut transfer, wanted)?.take(&data));
                            let reply = match taken {
                                Ok(()) => serde_json::to_string(&ServerMessage::Done { id })?,
                                Err(e) => failed(id, format!("{e:#}")),
                            };
                            sink.send(Message::text(reply)).await?;
                        } else if let Some(call) = &call {
                            // What the microphone hears. Audio that arrives
                            // faster than the provider takes it is dropped
                            // rather than played late.
                            let _ = call.mic.try_send(data.into());
                        }
                    }
                    // A client that just went away (app killed, network gone)
                    // is an ordinary disconnect, not a failure to report.
                    Some(Err(WsError::Io(_) | WsError::ConnectionClosed | WsError::AlreadyClosed))
                    | Some(Err(WsError::Protocol(ProtocolError::ResetWithoutClosingHandshake))) => {
                        return Ok(());
                    }
                    Some(other) => {
                        other?;
                    }
                },
            }
        }
    }
}

/// SHA-256 of the hub's TLS certificate, creating the identity if needed.
pub fn fingerprint(home: &Path) -> Result<[u8; 32]> {
    Ok(Identity::load_or_create(home)?.fingerprint())
}

/// Serves on `listener` until it fails.
pub async fn run(config: Config, listener: TcpListener) -> Result<()> {
    let mcp = match config.mcp_listen {
        Some(addr) => Some(mcp::bind(&config.home, addr).await?),
        None => {
            mcp::unbound(&config.home);
            None
        }
    };
    let identity = Identity::load_or_create(&config.home)?;
    let fingerprint = identity.fingerprint();
    let acceptor = TlsAcceptor::from(identity.server_config()?);
    let relay = relay::configured(&config.home)?;
    // Bots run on this machine; a hub bound to every interface is reached
    // over loopback.
    let mut addr = listener.local_addr()?;
    // `mphd pair` runs as a separate process and puts this in its links.
    store::write_private(&config.home.join("listen"), addr.to_string().as_bytes())?;
    if addr.ip().is_unspecified() {
        addr.set_ip(match addr {
            SocketAddr::V4(_) => std::net::Ipv4Addr::LOCALHOST.into(),
            SocketAddr::V6(_) => std::net::Ipv6Addr::LOCALHOST.into(),
        });
    }
    let paired = devices::digests(&config.home)?;
    let offline = serde_json::to_string(&ServerMessage::Sessions {
        machine: config.machine.clone(),
        online: false,
        sessions: Vec::new(),
    })?;
    transfer::sweep(&config.home);
    let hub = Arc::new(Hub {
        config,
        addr,
        fingerprint,
        identity,
        acceptor,
        relay: watch::Sender::new(relay),
        state: watch::Sender::new(Arc::new(Published {
            json: offline.into(),
            online: false,
            panes: HashMap::new(),
            chats: HashMap::new(),
            cwds: HashMap::new(),
            ready: HashSet::new(),
        })),
        paired: watch::Sender::new(Arc::new(paired)),
        bots: Mutex::new(Vec::new()),
        bots_json: watch::Sender::new("".into()),
        events: broadcast::Sender::new(EVENT_BACKLOG),
        chats: Mutex::new(HashMap::new()),
        followers: Mutex::new(HashMap::new()),
        session_events: broadcast::Sender::new(EVENT_BACKLOG),
        busy: Mutex::new(HashSet::new()),
        rereading: Mutex::new(Vec::new()),
        apps: tokio::sync::Mutex::new(HashMap::new()),
        // A sign-in is not sent on to another address: what was posted
        // there is for that one.
        http: reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .context("cannot set up HTTP")?,
        signins: Mutex::new(HashMap::new()),
        waiting: Mutex::new(BTreeMap::new()),
        approvals_json: watch::Sender::new("".into()),
        next_approval: AtomicU64::new(1),
        next_transfer: AtomicU64::new(1),
        notices: Mutex::new(seen::Notices::new()),
        browsers: browser::Browsers::default(),
        activity: Mutex::default(),
        turns: Arc::default(),
    });
    hub.reload_bots()?;
    hub.publish_approvals();

    tokio::spawn({
        let hub = hub.clone();
        async move { hub.follow_forever().await }
    });
    tokio::spawn({
        let hub = hub.clone();
        async move { hub.watch_devices().await }
    });
    tokio::spawn({
        let hub = hub.clone();
        async move { hub.run_routines().await }
    });
    tokio::spawn({
        let hub = hub.clone();
        async move { hub.close_idle_browsers().await }
    });
    if let Some(listener) = mcp {
        tokio::spawn(mcp::serve(hub.clone(), listener));
    }

    let connections = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    tokio::spawn({
        let hub = hub.clone();
        let connections = connections.clone();
        async move { hub.follow_relay(connections).await }
    });
    loop {
        let (stream, peer) = listener.accept().await?;
        let Ok(permit) = connections.clone().try_acquire_owned() else {
            eprintln!("mphd: too many connections; refusing {peer}");
            continue;
        };
        let hub = hub.clone();
        tokio::spawn(async move {
            let _permit = permit;
            if let Err(e) = hub.serve(stream, peer).await {
                eprintln!("mphd: {peer}: {e:#}");
            }
        });
    }
}
