//! The Miniphant hub: follows one machine's herdr server and serves its
//! sessions to paired devices over TLS.

pub mod devices;
pub mod herdr;
pub mod identity;
pub mod store;

use std::collections::{HashMap, HashSet};
use std::convert::Infallible;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use futures_util::{SinkExt, StreamExt};
use mphant_protocol::{Command, MAX_MESSAGE_BYTES, Request, ServerMessage, Session};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Semaphore, watch};
use tokio::time::{Instant, sleep, timeout, timeout_at};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request as Upgrade, Response};
use tokio_tungstenite::tungstenite::http::{StatusCode, header::AUTHORIZATION};
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::protocol::{CloseFrame, WebSocketConfig};

use devices::Device;
use identity::Identity;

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

pub struct Config {
    /// Private directory holding the TLS identity and the device registry.
    pub home: PathBuf,
    pub herdr_socket: PathBuf,
    /// Name shown to clients for this machine.
    pub machine: String,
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
    acceptor: TlsAcceptor,
    state: watch::Sender<Arc<Published>>,
    /// Token digests of the currently paired devices.
    paired: watch::Sender<Arc<HashSet<String>>>,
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

    async fn publish_snapshot(&self) -> Result<()> {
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
        self.publish(true, sessions, panes);
        Ok(())
    }

    /// Runs until the herdr connection fails.
    async fn follow(&self) -> Result<Infallible> {
        // Subscribe before the first snapshot so no change falls in between.
        let mut events = herdr::subscribe(&self.config.herdr_socket).await?;
        loop {
            self.publish_snapshot().await?;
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
                eprintln!("mphantd: {e:#}; retrying");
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
                Err(e) => eprintln!("mphantd: {e:#}"),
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
                        eprintln!("mphantd: {e:#}");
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

    async fn execute(&self, device: &Device, command: Command) -> Result<Option<String>> {
        let (session, needs_control) = match &command {
            Command::Prompt { session, .. } | Command::Keys { session, .. } => (session, true),
            Command::Read { session, .. } => (session, false),
        };
        if needs_control && !device.control {
            bail!("this device is paired read-only");
        }
        let pane = self
            .state
            .borrow()
            .panes
            .get(session)
            .cloned()
            .context("no such session")?;
        let socket = &self.config.herdr_socket;
        match command {
            Command::Prompt { text, .. } => herdr::prompt(socket, &pane, &text).await.map(|()| None),
            Command::Keys { keys, .. } => herdr::send_keys(socket, &pane, &keys).await.map(|()| None),
            Command::Read { lines, .. } => herdr::read(socket, &pane, lines.min(MAX_READ_LINES))
                .await
                .map(Some),
        }
    }

    async fn serve(&self, stream: TcpStream, peer: SocketAddr) -> Result<()> {
        let (ws, device) = timeout(HANDSHAKE_TIMEOUT, self.handshake(stream))
            .await
            .context("handshake timed out")??;
        eprintln!("mphantd: {} connected from {peer}", device.name);
        let (mut sink, mut source) = ws.split();
        let mut state = self.state.subscribe();
        let mut paired = self.paired.subscribe();
        state.mark_changed();
        loop {
            tokio::select! {
                changed = state.changed() => {
                    changed?;
                    let json = state.borrow_and_update().json.clone();
                    sink.send(Message::text(&*json)).await?;
                }
                changed = paired.changed() => {
                    changed?;
                    if !paired.borrow_and_update().contains(&device.token_sha256) {
                        eprintln!("mphantd: {} was revoked; closing {peer}", device.name);
                        let frame = CloseFrame { code: CloseCode::Policy, reason: "device revoked".into() };
                        sink.send(Message::Close(Some(frame))).await?;
                        return Ok(());
                    }
                }
                incoming = source.next() => match incoming {
                    None | Some(Ok(Message::Close(_))) => return Ok(()),
                    Some(Ok(Message::Text(text))) => {
                        let Request { id, command } =
                            serde_json::from_str(&text).context("malformed request")?;
                        let reply = match self.execute(&device, command).await {
                            Ok(None) => ServerMessage::Done { id },
                            Ok(Some(text)) => ServerMessage::Screen { id, text },
                            Err(e) => ServerMessage::Failed { id, message: format!("{e:#}") },
                        };
                        sink.send(Message::text(serde_json::to_string(&reply)?)).await?;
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
    let acceptor = TlsAcceptor::from(Identity::load_or_create(&config.home)?.server_config()?);
    let paired = devices::digests(&config.home)?;
    let offline = serde_json::to_string(&ServerMessage::Sessions {
        machine: config.machine.clone(),
        online: false,
        sessions: Vec::new(),
    })?;
    let hub = Arc::new(Hub {
        config,
        acceptor,
        state: watch::Sender::new(Arc::new(Published {
            json: offline.into(),
            online: false,
            panes: HashMap::new(),
        })),
        paired: watch::Sender::new(Arc::new(paired)),
    });

    tokio::spawn({
        let hub = hub.clone();
        async move { hub.follow_forever().await }
    });
    tokio::spawn({
        let hub = hub.clone();
        async move { hub.watch_devices().await }
    });

    let connections = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    loop {
        let (stream, peer) = listener.accept().await?;
        let Ok(permit) = connections.clone().try_acquire_owned() else {
            eprintln!("mphantd: too many connections; refusing {peer}");
            continue;
        };
        let hub = hub.clone();
        tokio::spawn(async move {
            let _permit = permit;
            if let Err(e) = hub.serve(stream, peer).await {
                eprintln!("mphantd: {peer}: {e:#}");
            }
        });
    }
}
