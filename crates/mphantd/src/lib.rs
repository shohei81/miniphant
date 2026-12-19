//! The Miniphant hub: follows one machine's herdr server and serves its
//! sessions and bots to paired devices over TLS.

pub mod apps;
pub mod bots;
pub mod connectors;
pub mod devices;
pub mod doctor;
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
mod dispatch;
mod engines;
mod family;
mod git;
mod grokbot;
mod handover;
mod oauth_server;
mod problem;
mod provider;
mod remote;
mod screen;
mod seen;
mod serve;
mod skills;
mod transfer;
mod usage;
mod voice;
mod worktree;
mod zip;

use dispatch::permit;
pub use serve::run;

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
    Approval, ApprovalPicture, Bot, BotRole, BrowserFrame, ChatMessage, Command, Connector,
    DiffTurn, EngineChoice, EngineUsage, FEATURE_RELAY, FileBody, FileDiff, FileEntry,
    MAX_ARCHIVE_BYTES, MAX_MESSAGE_BYTES, PROTOCOL_VERSION, PairingCode, PairingLink, Question,
    Refusal, Request, Role, ServerMessage, Session, SkillInfo, VoiceSettings,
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
/// Base64 characters of pictures in one list of requests: the oldest
/// requests keep theirs, the rest go without, so the list always fits in
/// a message.
const MAX_APPROVAL_PICTURES: usize = MAX_MESSAGE_BYTES / 2;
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
    /// When `transcript` was last looked for.
    looked: Option<std::time::Instant>,
    status: String,
    changed: u64,
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// How often a Codex session's transcript is looked for again: after a
/// rewind Codex goes on in a new rollout file.
const CODEX_LOOK_AGAIN: std::time::Duration = std::time::Duration::from_secs(2);

impl Activity {
    /// The transcript the session's last activity is read from. Found once
    /// for most harnesses, whose transcript stays where it is; looked for
    /// again now and then for Codex, which switches rollouts on a rewind.
    fn transcript(
        &mut self,
        roots: &transcript::Roots,
        session: Option<&herdr::AgentSession>,
        cwd: Option<&str>,
        now: std::time::Instant,
    ) -> Option<&Path> {
        let again = self.transcript.is_none()
            || session.is_some_and(|s| s.agent == "codex")
                && self
                    .looked
                    .is_none_or(|at| now.duration_since(at) >= CODEX_LOOK_AGAIN);
        if again {
            self.looked = Some(now);
            let found =
                session.and_then(|session| match transcript::locate(roots, session, cwd)? {
                    transcript::Source::File(_, path) => Some(path),
                    _ => None,
                });
            // A rollout not seen this time is still the last one known.
            if found.is_some() {
                self.transcript = found;
            }
        }
        self.transcript.as_deref()
    }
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
    /// The notice [`Command::Notify`] showed, by id.
    Noticed(u64),
    Text(String),
    History(Vec<ChatMessage>),
    Engines(Vec<EngineChoice>),
    Usage(Vec<EngineUsage>),
    Voice(Option<VoiceSettings>),
    Retrying(u64),
    Connectors(Vec<Connector>),
    Roles(Vec<BotRole>),
    Skills(Vec<SkillInfo>),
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

fn done(id: u64) -> String {
    let reply = ServerMessage::Done { id, notice: None };
    serde_json::to_string(&reply).expect("replies serialize")
}

fn failed(id: u64, error: impl std::fmt::Display) -> String {
    let reply = ServerMessage::Failed {
        id,
        message: error.to_string(),
        refusal: None,
    };
    serde_json::to_string(&reply).expect("replies serialize")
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
                        skills: bot.skills.clone(),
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
                // A blank working folder is no folder at all.
                let cwd = a.cwd.as_deref().map(str::trim).filter(|s| !s.is_empty());
                if let Some(cwd) = cwd {
                    cwds.insert(a.terminal_id.clone(), cwd.to_owned());
                }
                let chat = a.agent_session.as_ref().filter(|s| transcript::readable(s));
                if let Some(session) = chat {
                    let reference = transcript::Reference {
                        session: session.clone(),
                        cwd: cwd.map(str::to_owned),
                    };
                    chats.insert(a.terminal_id.clone(), reference);
                }
                let place = cwd.and_then(|cwd| places.get(cwd));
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
                let active_at = seen
                    .transcript(
                        &self.config.transcripts,
                        chat,
                        a.cwd.as_deref(),
                        std::time::Instant::now(),
                    )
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
                    cwd: cwd.map(str::to_owned),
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

    /// Shows a notice on every connected device and returns its id.
    fn notify(&self, bot: Option<&str>, title: &str, body: &str) -> Result<u64> {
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
        Ok(id)
    }

    fn publish_approvals(&self) {
        let mut room = MAX_APPROVAL_PICTURES;
        let approvals = self
            .waiting
            .lock()
            .expect("approvals lock")
            .values()
            .map(|w| {
                let mut approval = w.approval.clone();
                if let Some(picture) = &approval.picture {
                    match room.checked_sub(picture.jpeg.len()) {
                        Some(left) => room = left,
                        None => approval.picture = None,
                    }
                }
                approval
            })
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
        detail: String,
        destination: Option<String>,
    ) -> Verdict {
        self.ask_with_picture(bot, title, detail, destination, None)
            .await
    }

    /// [`Hub::ask`] with a picture of what would be acted on.
    async fn ask_with_picture(
        self: &Arc<Self>,
        bot: Option<&str>,
        title: String,
        mut detail: String,
        destination: Option<String>,
        picture: Option<ApprovalPicture>,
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
            picture,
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
            mcp::forget_bot(home, &name)?;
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
                Ok(Step::Reply(ServerMessage::Done { id, notice: None }))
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
}

/// SHA-256 of the hub's TLS certificate, creating the identity if needed.
pub fn fingerprint(home: &Path) -> Result<[u8; 32]> {
    Ok(Identity::load_or_create(home)?.fingerprint())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_activity_follows_the_rollout_a_rewind_goes_on_in() {
        let home = std::env::temp_dir().join(format!("mphantd-activity-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(&home).unwrap();
        let home = home.canonicalize().unwrap();
        // Built here, not from the environment: nothing outside `home` is read.
        let roots = transcript::Roots {
            claude: home.join("claude"),
            codex: home.join("codex"),
            omp: home.join("omp"),
            opencode: home.join("opencode.db"),
            grok: home.join("grok"),
            claude_state: home.join("claude-state"),
        };
        let day = roots.codex.join("2026/12/18");
        fs::create_dir_all(&day).unwrap();
        let id = "01a2858c-0cdf-7af2-b6d9-d4b5e414db6b";
        let first = day.join(format!("rollout-2026-12-18T04-47-57-{id}.jsonl"));
        fs::write(&first, "{}\n").unwrap();
        let session = herdr::AgentSession {
            agent: "codex".into(),
            kind: "id".into(),
            value: id.into(),
        };
        let mut activity = Activity::default();
        let start = std::time::Instant::now();
        let found = |a: &mut Activity, at| {
            a.transcript(&roots, Some(&session), None, at)
                .map(Path::to_path_buf)
        };
        assert_eq!(found(&mut activity, start), Some(first.clone()));

        // The user rewound: Codex goes on in a newer rollout.
        let second = day.join(format!("rollout-2026-12-18T04-50-12-{id}_1.jsonl"));
        fs::write(&second, "{}\n").unwrap();
        assert_eq!(
            found(&mut activity, start),
            Some(first.clone()),
            "not looked again yet"
        );
        assert_eq!(
            found(&mut activity, start + CODEX_LOOK_AGAIN),
            Some(second.clone())
        );

        // A rollout gone for a moment keeps the last one known.
        fs::remove_file(&second).unwrap();
        fs::remove_file(&first).unwrap();
        assert_eq!(
            found(&mut activity, start + CODEX_LOOK_AGAIN * 2),
            Some(second)
        );
        fs::remove_dir_all(&home).unwrap();
    }
}
