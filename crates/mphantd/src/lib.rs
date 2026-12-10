//! The Miniphant hub: follows one machine's herdr server and serves its
//! sessions and bots to paired devices over TLS.

pub mod apps;
pub mod bots;
pub mod devices;
pub mod herdr;
pub mod identity;
pub mod routines;
pub mod store;
pub mod vault;

mod acp;
mod chat;
mod family;
mod handover;
mod problem;
mod provider;
mod voice;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::convert::Infallible;
use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use futures_util::{SinkExt, StreamExt};
use mphant_protocol::{
    Approval, Bot, ChatMessage, Command, EngineChoice, MAX_MESSAGE_BYTES, PairingCode, PairingLink, Request,
    Role, ServerMessage, Session, VoiceSettings,
};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{Semaphore, broadcast, mpsc, oneshot, watch};
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep, timeout, timeout_at};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::error::ProtocolError;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request as Upgrade, Response};
use tokio_tungstenite::tungstenite::http::{StatusCode, header::AUTHORIZATION};
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::protocol::{CloseFrame, WebSocketConfig};

use apps::{App, Rule, Server};
use bots::Definition;
use chrono::Local;
use devices::Device;
use identity::Identity;
use serde_json::Value;
use vault::Vault;
use voice::CallOut;

/// herdr emits bursts of events (a spinner in a terminal title fires several
/// per second); one snapshot per window covers them all.
const DEBOUNCE: Duration = Duration::from_millis(150);
const RETRY: Duration = Duration::from_secs(1);
/// How quickly a revoked device loses its open connections.
const REVOCATION_POLL: Duration = Duration::from_secs(1);
/// Time a peer gets to finish TLS and the WebSocket upgrade.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_CONNECTIONS: usize = 64;
const MAX_READ_LINES: u32 = 2000;
const MAX_NOTICE_TITLE: usize = 120;
const MAX_NOTICE_BODY: usize = 4000;
/// Notices and chat updates a connection may fall behind by. One that falls
/// further is closed, so its client connects again and reads what it missed.
const EVENT_BACKLOG: usize = 512;
/// Pieces of call audio that may wait in either direction.
const CALL_BACKLOG: usize = 64;
/// How long a request waits for the user's decision before it fails.
const APPROVAL_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// Characters of a request's detail shown to the user.
const MAX_APPROVAL_DETAIL: usize = 2000;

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
}

/// What clients currently see.
struct Published {
    /// A serialized [`ServerMessage::Sessions`], shared by every connection.
    json: Arc<str>,
    online: bool,
    /// [`Session::id`] to herdr pane address.
    panes: HashMap<String, String>,
}

struct Hub {
    config: Config,
    /// Where bots on this machine reach the hub.
    addr: SocketAddr,
    fingerprint: [u8; 32],
    acceptor: TlsAcceptor,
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
    /// Bots that are answering right now.
    busy: Mutex<HashSet<String>>,
    /// Why bots were left out of the list, as last reported in the log.
    skipped: Mutex<Vec<String>>,
    /// Running app servers by app name. Each has its own lock, so a slow
    /// call to one app does not hold up another.
    apps: tokio::sync::Mutex<HashMap<String, Slot>>,
    /// App calls waiting for the user's decision.
    waiting: Mutex<BTreeMap<u64, Waiting>>,
    /// A serialized [`ServerMessage::Approvals`].
    approvals_json: watch::Sender<Arc<str>>,
    next_approval: AtomicU64,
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

/// What a command produced.
enum Outcome {
    Done,
    Text(String),
    History(Vec<ChatMessage>),
    Engines(Vec<EngineChoice>),
    Voice(Option<VoiceSettings>),
    Retrying(u64),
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

impl Hub {
    fn publish(&self, online: bool, sessions: Vec<Session>, panes: HashMap<String, String>) {
        let json = serde_json::to_string(&ServerMessage::Sessions {
            machine: self.config.machine.clone(),
            online,
            sessions,
        })
        .expect("session lists serialize");
        self.state.send_if_modified(|current| {
            let changed = *current.json != *json;
            if changed {
                *current = Arc::new(Published {
                    json: json.into(),
                    online,
                    panes,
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
                .map(|bot| Bot {
                    name: bot.name.clone(),
                    title: bot.title.clone(),
                    engine: bot.engine_name.clone(),
                    model: bot.model.clone(),
                    cwd: bot.cwd.as_ref().map(|p| p.display().to_string()),
                    busy: busy.contains(&bot.name),
                    routines: bot.routines.clone(),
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
    fn reload_bots(&self) -> Result<()> {
        let (bots, skipped) = bots::list(&self.config.home)?;
        *self.bots.lock().expect("bots lock") = bots;
        let mut reported = self.skipped.lock().expect("skipped lock");
        if *reported != skipped {
            for problem in &skipped {
                eprintln!("mphd: {problem}");
            }
            *reported = skipped;
        }
        drop(reported);
        self.publish_bots();
        Ok(())
    }

    /// Publishes herdr's current state and returns the panes that hold agents.
    async fn publish_snapshot(&self) -> Result<BTreeSet<String>> {
        let snapshot = herdr::snapshot(&self.config.herdr_socket).await?;
        let mut sessions = Vec::with_capacity(snapshot.agents.len());
        let mut panes = HashMap::with_capacity(snapshot.agents.len());
        for ws in &snapshot.workspaces {
            for a in snapshot
                .agents
                .iter()
                .filter(|a| a.workspace_id == ws.workspace_id)
            {
                panes.insert(a.terminal_id.clone(), a.pane_id.clone());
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
                });
            }
        }
        let agent_panes = panes.values().cloned().collect();
        self.publish(true, sessions, panes);
        Ok(agent_panes)
    }

    /// Runs until the herdr connection fails.
    async fn follow(&self) -> Result<Infallible> {
        let socket = &self.config.herdr_socket;
        // Subscribe before the first snapshot so no change falls in between.
        let mut watched = BTreeSet::new();
        let mut events = herdr::subscribe(socket, &watched).await?;
        loop {
            let agent_panes = self.publish_snapshot().await?;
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
            self.publish(false, Vec::new(), HashMap::new());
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
    async fn handshake(
        &self,
        stream: TcpStream,
    ) -> Result<(WebSocketStream<TlsStream<TcpStream>>, Device)> {
        let tls = self.acceptor.accept(stream).await.context("TLS handshake")?;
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
            let (status, reason) =
                match secret.map(|s| devices::authenticate(&self.config.home, s)) {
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

    fn notify(&self, bot: Option<&str>, title: &str, body: &str) -> Result<()> {
        let title = title.trim();
        if title.is_empty() || title.chars().count() > MAX_NOTICE_TITLE {
            bail!("a notice title has 1 to {MAX_NOTICE_TITLE} characters");
        }
        if body.chars().count() > MAX_NOTICE_BODY {
            bail!("a notice body has at most {MAX_NOTICE_BODY} characters");
        }
        let json = serde_json::to_string(&ServerMessage::Notice {
            bot: bot.map(str::to_owned),
            title: title.to_owned(),
            body: body.to_owned(),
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

    /// The app's configuration and the slot its server runs in.
    async fn app(&self, name: &str) -> Result<(App, Slot)> {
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

    /// The app's server, started now if it is not running, has exited, or
    /// was started from a configuration that has since changed.
    async fn server<'a>(&self, app: &App, running: &'a mut Option<Running>) -> Result<&'a mut Server> {
        if running
            .as_ref()
            .is_none_or(|r| r.app != *app || r.server.exited)
        {
            // Stop the old one first: two servers of one app may fight over
            // the same files or ports.
            *running = None;
            let server = Server::start(app, &self.vault())
                .await
                .with_context(|| format!("app `{}`", app.name))?;
            *running = Some(Running {
                app: app.clone(),
                server,
            });
        }
        Ok(&mut running.as_mut().expect("the server was just started").server)
    }

    async fn app_tool_list(&self, name: &str) -> Result<Vec<apps::Tool>> {
        let (app, slot) = self.app(name).await?;
        let mut running = slot.lock().await;
        let server = self.server(&app, &mut running).await?;
        Ok(server.tools.clone())
    }

    /// Puts a request in front of the user and waits for the answer.
    /// Abandoning the wait withdraws the request.
    async fn ask(self: &Arc<Self>, bot: Option<&str>, title: String, mut detail: String) -> Verdict {
        let id = self.next_approval.fetch_add(1, Ordering::Relaxed);
        if let Some((cut, _)) = detail.char_indices().nth(MAX_APPROVAL_DETAIL) {
            detail.truncate(cut);
            detail.push('…');
        }
        let (decide, decision) = oneshot::channel();
        let approval = Approval {
            id,
            bot: bot.map(str::to_owned),
            title,
            detail,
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
        let (app, slot) = self.app(name).await?;
        let rule = {
            let mut running = slot.lock().await;
            let server = self.server(&app, &mut running).await?;
            let known = server
                .tools
                .iter()
                .find(|t| t.name == tool)
                .with_context(|| format!("`{name}` has no tool `{tool}`; see `mph app tools {name}`"))?;
            app.rule(tool, known.destructive())
        };
        match rule {
            Rule::Allow => {}
            // The server is not held while the user thinks, so other calls
            // to the app go on.
            Rule::Ask => {
                let title = format!("{name}: {tool}");
                let detail = serde_json::to_string_pretty(&arguments)?;
                match self.ask(bot, title, detail).await {
                    Verdict::Allowed => {}
                    Verdict::Denied => bail!("the user denied this call"),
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
        let mut running = slot.lock().await;
        self.server(&app, &mut running)
            .await?
            .call(tool, arguments)
            .await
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
        let link = PairingLink {
            addr,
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
            let now = Local::now().naive_local();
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

    async fn execute(
        self: &Arc<Self>,
        device: &Device,
        command: Command,
    ) -> Result<Outcome> {
        let reads = matches!(
            command,
            Command::Read { .. }
                | Command::History { .. }
                | Command::Instructions { .. }
                | Command::ProblemDetail { .. }
                | Command::Engines
                | Command::Voice
        );
        if !device.control && !reads {
            bail!("this device is paired read-only");
        }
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
            Command::CreateBot {
                name,
                title,
                engine,
                model,
                cwd,
                instructions,
            } => {
                bots::create(
                    home,
                    &name,
                    &title,
                    &engine,
                    model.as_deref(),
                    cwd.as_deref(),
                    &instructions,
                )?;
                self.reload_bots()?;
            }
            Command::RemoveBot { bot } => self.remove_bot(&bot)?,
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
                // The chat says at once when another engine answers now.
                self.engine_edited(&bots::load(home, &bot)?)?;
            }
            Command::Instructions { bot } => {
                return bots::read_instructions(home, &bot).map(Outcome::Text);
            }
            Command::Engines => return Ok(Outcome::Engines(bots::engines(&self.vault()))),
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
            Command::Notify { title, body } => {
                self.notify(device.name.strip_prefix("bot:"), &title, &body)?;
            }
            Command::SetRoutine { bot, routine } => {
                let bot = bots::load(home, &bot)?;
                routines::set(&bot.dir, routine, Local::now().naive_local())?;
                self.reload_bots()?;
            }
            Command::RemoveRoutine { bot, routine } => {
                routines::remove(&bots::load(home, &bot)?.dir, &routine)?;
                self.reload_bots()?;
            }
            Command::Apps => {
                let names: Vec<String> = apps::load(home)?.into_iter().map(|a| a.name).collect();
                return Ok(Outcome::Text(names.join("\n")));
            }
            Command::AppTools { app } => {
                let tools = self.app_tool_list(&app).await?;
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
            Command::Decide { approval, allow } => self.decide(device, approval, allow)?,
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
            let reason = match voice::call(hub.clone(), bot.clone(), line, heard, said.clone()).await {
                Ok(reason) => reason,
                Err(e) => hub.call_problem(&bot, &subject, &e),
            };
            let reason = Some(reason).filter(|reason| !reason.is_empty());
            let _ = said.send(CallOut::Ended(reason)).await;
        });
        Ok(Call { mic, out, task })
    }

    /// Runs a command and serializes the one reply it gets.
    async fn reply(self: &Arc<Self>, id: u64, device: &Device, command: Command) -> String {
        let reply = match self.execute(device, command).await {
            Ok(Outcome::Done) => ServerMessage::Done { id },
            Ok(Outcome::Text(text)) => ServerMessage::Text { id, text },
            Ok(Outcome::History(messages)) => ServerMessage::History { id, messages },
            Ok(Outcome::Engines(engines)) => ServerMessage::Engines { id, engines },
            Ok(Outcome::Voice(voice)) => ServerMessage::Voice { id, voice },
            Ok(Outcome::Retrying(seq)) => ServerMessage::Retrying { id, seq },
            Err(e) => ServerMessage::Failed {
                id,
                message: format!("{e:#}"),
            },
        };
        serde_json::to_string(&reply).expect("replies serialize")
    }

    async fn serve(self: &Arc<Self>, stream: TcpStream, peer: SocketAddr) -> Result<()> {
        let (ws, device) = timeout(HANDSHAKE_TIMEOUT, self.handshake(stream))
            .await
            .context("handshake timed out")??;
        eprintln!("mphd: {} connected from {peer}", device.name);
        let (mut sink, mut source) = ws.split();
        let mut state = self.state.subscribe();
        let mut bots = self.bots_json.subscribe();
        let mut paired = self.paired.subscribe();
        let mut events = self.events.subscribe();
        let mut approvals = self.approvals_json.subscribe();
        let mut call: Option<Call> = None;
        let welcome = ServerMessage::Welcome {
            control: device.control,
            herdr_socket: self.config.herdr_socket.display().to_string(),
        };
        sink.send(Message::text(serde_json::to_string(&welcome)?)).await?;
        // Then a new connection always hears the sessions, the bots, and
        // what waits for approval, in that order.
        let sessions = state.borrow_and_update().json.clone();
        sink.send(Message::text(&*sessions)).await?;
        let roster = bots.borrow_and_update().clone();
        sink.send(Message::text(&*roster)).await?;
        let pending = approvals.borrow_and_update().clone();
        sink.send(Message::text(&*pending)).await?;
        let (answers, mut outbox) = mpsc::channel::<String>(8);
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
                changed = state.changed() => {
                    changed?;
                    let json = state.borrow_and_update().json.clone();
                    sink.send(Message::text(&*json)).await?;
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
                Some(reply) = outbox.recv() => sink.send(Message::text(reply)).await?,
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
                incoming = source.next() => match incoming {
                    None | Some(Ok(Message::Close(_))) => return Ok(()),
                    Some(Ok(Message::Text(text))) => {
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
                                    Err(e) => ServerMessage::Failed { id, message: format!("{e:#}") },
                                };
                                serde_json::to_string(&reply)?
                            }
                            Command::EndCall => {
                                call = None;
                                serde_json::to_string(&ServerMessage::Done { id })?
                            }
                            Command::AppCall { .. } => {
                                // An app call may wait minutes for the user. It
                                // runs beside the connection so everything else
                                // keeps flowing, and ends with the connection.
                                let hub = self.clone();
                                let device = device.clone();
                                let answers = answers.clone();
                                calls.spawn(async move {
                                    let reply = hub.reply(id, &device, command).await;
                                    let _ = answers.send(reply).await;
                                });
                                continue;
                            }
                            command => self.reply(id, &device, command).await,
                        };
                        sink.send(Message::text(reply)).await?;
                    }
                    Some(Ok(Message::Binary(heard))) => {
                        // What the microphone hears. Audio that arrives
                        // faster than the provider takes it is dropped
                        // rather than played late.
                        if let Some(call) = &call {
                            let _ = call.mic.try_send(heard.into());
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
    let identity = Identity::load_or_create(&config.home)?;
    let fingerprint = identity.fingerprint();
    let acceptor = TlsAcceptor::from(identity.server_config()?);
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
    let hub = Arc::new(Hub {
        config,
        addr,
        fingerprint,
        acceptor,
        state: watch::Sender::new(Arc::new(Published {
            json: offline.into(),
            online: false,
            panes: HashMap::new(),
        })),
        paired: watch::Sender::new(Arc::new(paired)),
        bots: Mutex::new(Vec::new()),
        bots_json: watch::Sender::new("".into()),
        events: broadcast::Sender::new(EVENT_BACKLOG),
        chats: Mutex::new(HashMap::new()),
        busy: Mutex::new(HashSet::new()),
        skipped: Mutex::new(Vec::new()),
        apps: tokio::sync::Mutex::new(HashMap::new()),
        waiting: Mutex::new(BTreeMap::new()),
        approvals_json: watch::Sender::new("".into()),
        next_approval: AtomicU64::new(1),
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

    let connections = Arc::new(Semaphore::new(MAX_CONNECTIONS));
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
