//! A bot's Chromium, started by the hub with the DevTools protocol (CDP) on
//! a pipe only the hub holds. Two speak over that pipe: the hub itself, to
//! watch the page, put a person's input into it and ask it about elements,
//! and Playwright MCP, which drives it for the bot through [`Endpoint`], a
//! WebSocket on loopback with a secret path. Each sees only the answers and
//! events of its own sessions.

use std::collections::HashMap;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::net::unix::pipe;
use tokio::process::Command;
use tokio::sync::{broadcast, mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::StatusCode;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

use crate::family::Family;

/// How long the hub waits for the browser to answer it.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a browser gets to close and save its profile.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);
/// The largest message on the endpoint: screenshots are big.
const MAX_CDP_MESSAGE: usize = 256 << 20;
/// Events for the hub that may wait to be read.
const EVENT_BACKLOG: usize = 256;

/// Who a session or a request belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Owner {
    Hub,
    /// The client of the endpoint that connected as this generation.
    Client(u64),
}

enum Waiter {
    Hub(oneshot::Sender<Value>),
    Client { generation: u64, id: Value },
}

/// What travels over the pipe, and to whom.
struct Mux {
    out: mpsc::UnboundedSender<Vec<u8>>,
    next_id: AtomicU64,
    waiting: Mutex<HashMap<u64, Waiter>>,
    owners: Mutex<HashMap<String, Owner>>,
    /// The endpoint's client of the moment, and its generation.
    client: Mutex<Option<(u64, mpsc::UnboundedSender<String>)>>,
    generations: AtomicU64,
    events: broadcast::Sender<Arc<Value>>,
}

impl Mux {
    fn write(&self, mut message: Value, id: u64) -> Result<()> {
        message["id"] = id.into();
        let mut bytes = serde_json::to_vec(&message)?;
        bytes.push(0);
        self.out.send(bytes).ok().context("the browser is closed")
    }

    fn owner(&self, session: Option<&str>) -> Option<Owner> {
        match session {
            Some(session) => self
                .owners
                .lock()
                .expect("owners lock")
                .get(session)
                .copied(),
            // The pipe's own session is the client's; the hub has one of
            // its own, attached before any client came.
            None => self
                .client
                .lock()
                .expect("client lock")
                .as_ref()
                .map(|(g, _)| Owner::Client(*g)),
        }
    }

    /// Hands what the browser said to whom it is for.
    fn dispatch(&self, mut message: Value) {
        if let Some(id) = message.get("id").and_then(Value::as_u64) {
            let waiter = self.waiting.lock().expect("waiting lock").remove(&id);
            match waiter {
                Some(Waiter::Hub(answer)) => {
                    let _ = answer.send(message);
                }
                Some(Waiter::Client { generation, id }) => {
                    message["id"] = id;
                    self.to_client(generation, &message);
                }
                None => {}
            }
            return;
        }
        let session = message.get("sessionId").and_then(Value::as_str);
        let Some(owner) = self.owner(session) else {
            return;
        };
        // A session attached through another belongs to the same.
        let inner = message["params"]["sessionId"].as_str().map(str::to_owned);
        match (message["method"].as_str(), inner) {
            (Some("Target.attachedToTarget"), Some(inner)) => {
                self.owners
                    .lock()
                    .expect("owners lock")
                    .insert(inner, owner);
            }
            (Some("Target.detachedFromTarget"), Some(inner)) => {
                self.owners.lock().expect("owners lock").remove(&inner);
            }
            _ => {}
        }
        match owner {
            Owner::Hub => {
                let _ = self.events.send(Arc::new(message));
            }
            Owner::Client(generation) => self.to_client(generation, &message),
        }
    }

    fn to_client(&self, generation: u64, message: &Value) {
        let client = self.client.lock().expect("client lock");
        if let Some((current, client)) = client.as_ref()
            && *current == generation
        {
            let _ = client.send(message.to_string());
        }
    }

    /// Passes on a request of the endpoint's client. One for a session
    /// that is not the client's is answered here.
    fn pass_on(&self, generation: u64, text: &str) -> Option<String> {
        let Ok(mut message) = serde_json::from_str::<Value>(text) else {
            return None;
        };
        let id = message
            .get_mut("id")
            .map(Value::take)
            .unwrap_or(Value::Null);
        let session = message.get("sessionId").and_then(Value::as_str);
        let refuse = |why: &str| {
            Some(json!({ "id": id, "error": { "code": -32001, "message": why } }).to_string())
        };
        if let Some(session) = session
            && self.owner(Some(session)) != Some(Owner::Client(generation))
        {
            return refuse("Session with given id not found.");
        }
        let pipe_id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.waiting.lock().expect("waiting lock").insert(
            pipe_id,
            Waiter::Client {
                generation,
                id: id.clone(),
            },
        );
        match self.write(message, pipe_id) {
            Ok(()) => None,
            Err(_) => refuse("The browser is closed."),
        }
    }

    fn connect_client(&self) -> (u64, mpsc::UnboundedReceiver<String>) {
        let generation = self.generations.fetch_add(1, Ordering::Relaxed) + 1;
        let (sender, receiver) = mpsc::unbounded_channel();
        *self.client.lock().expect("client lock") = Some((generation, sender));
        (generation, receiver)
    }

    /// The client went away: what it attached to is detached, so a client
    /// that comes later starts clean.
    fn disconnect_client(&self, generation: u64) {
        let replaced = {
            let mut client = self.client.lock().expect("client lock");
            if client.as_ref().is_some_and(|(g, _)| *g == generation) {
                *client = None;
            }
            client.is_some()
        };
        let theirs: Vec<String> = {
            let mut owners = self.owners.lock().expect("owners lock");
            let theirs = owners
                .iter()
                .filter(|(_, o)| **o == Owner::Client(generation))
                .map(|(s, _)| s.clone())
                .collect();
            owners.retain(|_, o| *o != Owner::Client(generation));
            theirs
        };
        for session in theirs {
            let id = self.next_id.fetch_add(1, Ordering::Relaxed);
            let detach =
                json!({ "method": "Target.detachFromTarget", "params": { "sessionId": session } });
            let _ = self.write(detach, id);
        }
        // The pipe's own session is the next client's now.
        if replaced {
            return;
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let stop = json!({ "method": "Target.setAutoAttach",
            "params": { "autoAttach": false, "waitForDebuggerOnStart": false, "flatten": true } });
        let _ = self.write(stop, id);
    }
}

/// A Chromium the hub started.
pub(crate) struct Chrome {
    family: Mutex<Option<Family>>,
    mux: Arc<Mux>,
    /// The hub's own session with the whole browser.
    pub(crate) session: String,
    alive: watch::Receiver<bool>,
    reader: JoinHandle<()>,
    writer: JoinHandle<()>,
}

impl Drop for Chrome {
    fn drop(&mut self) {
        self.reader.abort();
        self.writer.abort();
    }
}

/// A pipe whose ends close on exec, moved to descriptors above 9 so they
/// cannot collide with the 3 and 4 the browser is given.
fn high_pipe() -> io::Result<(OwnedFd, OwnedFd)> {
    let mut fds = [0; 2];
    // SAFETY: `pipe` writes two descriptors into the array it is given.
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: both were just opened and are owned by nothing else.
    let (read, write) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
    let high = |fd: &OwnedFd| -> io::Result<OwnedFd> {
        // SAFETY: duplicating a valid descriptor; the copy is owned here.
        let copy = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 10) };
        if copy < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `copy` was just made and is owned by nothing else.
        Ok(unsafe { OwnedFd::from_raw_fd(copy) })
    };
    Ok((high(&read)?, high(&write)?))
}

/// What a bot's browser is started with: its own profile, nothing that
/// reaches the system keychain or phones home, no extensions.
fn flags(profile: &Path, headless: bool) -> Vec<String> {
    let mut flags = vec![
        "--remote-debugging-pipe".to_owned(),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-extensions".into(),
        "--disable-sync".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        "--disable-default-apps".into(),
        "--disable-features=Translate,MediaRouter,OptimizationHints".into(),
        "--metrics-recording-only".into(),
        "--password-store=basic".into(),
        "--use-mock-keychain".into(),
    ];
    if headless {
        flags.push("--headless=new".into());
        flags.push("--hide-scrollbars".into());
        flags.push("--window-size=1280,800".into());
    }
    flags.push("about:blank".into());
    flags
}

impl Chrome {
    /// Starts `program` on `profile`, owner-only and created if needed.
    pub(crate) async fn start(program: &Path, profile: &Path, headless: bool) -> Result<Arc<Self>> {
        crate::store::create_private_dir(profile)?;
        let (to_browser_read, to_browser_write) = high_pipe()?;
        let (from_browser_read, from_browser_write) = high_pipe()?;
        let mut command = Command::new(program);
        command
            .args(flags(profile, headless))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let (input, output) = (to_browser_read.as_raw_fd(), from_browser_write.as_raw_fd());
        // SAFETY: only `dup2` runs between fork and exec, which is
        // async-signal-safe; the descriptors stay open until spawn returns.
        unsafe {
            command.pre_exec(move || {
                if libc::dup2(input, 3) < 0 || libc::dup2(output, 4) < 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let family = Family::spawn(&mut command)
            .with_context(|| format!("cannot start the browser {}", program.display()))?;
        drop((to_browser_read, from_browser_write));
        let mut writer = pipe::Sender::from_owned_fd(to_browser_write)?;
        let mut reader = pipe::Receiver::from_owned_fd(from_browser_read)?;

        let (out, mut outbox) = mpsc::unbounded_channel::<Vec<u8>>();
        let (events, _) = broadcast::channel(EVENT_BACKLOG);
        let mux = Arc::new(Mux {
            out,
            next_id: AtomicU64::new(1),
            waiting: Mutex::new(HashMap::new()),
            owners: Mutex::new(HashMap::new()),
            client: Mutex::new(None),
            generations: AtomicU64::new(0),
            events,
        });
        let writer = tokio::spawn(async move {
            while let Some(bytes) = outbox.recv().await {
                if writer.write_all(&bytes).await.is_err() {
                    return;
                }
            }
        });
        let (alive_sender, alive) = watch::channel(true);
        let reader = tokio::spawn({
            let mux = mux.clone();
            async move {
                let mut buffer = Vec::new();
                let mut chunk = vec![0; 64 * 1024];
                loop {
                    let read = match reader.read(&mut chunk).await {
                        Ok(0) | Err(_) => break,
                        Ok(read) => read,
                    };
                    buffer.extend_from_slice(&chunk[..read]);
                    while let Some(end) = buffer.iter().position(|&b| b == 0) {
                        let message: Vec<u8> = buffer.drain(..=end).collect();
                        if let Ok(message) = serde_json::from_slice(&message[..end]) {
                            mux.dispatch(message);
                        }
                    }
                }
                // Whoever waits for an answer hears that none comes.
                mux.waiting.lock().expect("waiting lock").clear();
                *mux.client.lock().expect("client lock") = None;
                let _ = alive_sender.send(false);
            }
        });
        let mut chrome = Self {
            family: Mutex::new(Some(family)),
            mux,
            session: String::new(),
            alive,
            reader,
            writer,
        };
        let attached = chrome
            .send(None, "Target.attachToBrowserTarget", json!({}))
            .await
            .context("the browser did not answer on its pipe")?;
        chrome.session = attached["sessionId"]
            .as_str()
            .context("the browser gave the hub no session")?
            .to_owned();
        // The hub hears of every tab, to know which one the bot uses.
        let hub = chrome.session.clone();
        chrome
            .send(
                Some(&hub),
                "Target.setDiscoverTargets",
                json!({ "discover": true }),
            )
            .await?;
        Ok(Arc::new(chrome))
    }

    /// Sends a command as the hub, on `session` or the pipe's own, and
    /// returns its result.
    pub(crate) async fn send(
        &self,
        session: Option<&str>,
        method: &str,
        params: Value,
    ) -> Result<Value> {
        let id = self.mux.next_id.fetch_add(1, Ordering::Relaxed);
        let (answer, answered) = oneshot::channel();
        self.mux
            .waiting
            .lock()
            .expect("waiting lock")
            .insert(id, Waiter::Hub(answer));
        let mut message = json!({ "method": method, "params": params });
        if let Some(session) = session {
            message["sessionId"] = session.into();
        }
        self.mux.write(message, id)?;
        let reply = timeout(ANSWER_TIMEOUT, answered)
            .await
            .with_context(|| format!("the browser did not answer {method}"))?
            .context("the browser closed")?;
        if let Some(error) = reply.get("error") {
            bail!(
                "{method}: {}",
                error["message"].as_str().unwrap_or("failed")
            );
        }
        let result = reply.get("result").cloned().unwrap_or(Value::Null);
        // A session the hub attached is the hub's, whether or not the
        // browser announced it first.
        if let Some(attached) = result["sessionId"].as_str() {
            self.mux
                .owners
                .lock()
                .expect("owners lock")
                .insert(attached.to_owned(), Owner::Hub);
        }
        Ok(result)
    }

    /// Events of the hub's own sessions.
    pub(crate) fn events(&self) -> broadcast::Receiver<Arc<Value>> {
        self.mux.events.subscribe()
    }

    pub(crate) fn alive(&self) -> bool {
        *self.alive.borrow()
    }

    /// Resolves once the browser is gone.
    pub(crate) async fn closed(&self) {
        let mut alive = self.alive.clone();
        let _ = alive.wait_for(|alive| !alive).await;
    }

    /// Closes the browser so it saves its profile, and makes sure it is
    /// gone.
    pub(crate) async fn close(&self) {
        if self.alive() {
            let _ = timeout(CLOSE_TIMEOUT, async {
                let _ = self.send(None, "Browser.close", json!({})).await;
                self.closed().await;
            })
            .await;
        }
        self.family.lock().expect("family lock").take();
    }
}

/// Where Playwright MCP reaches a bot's browser:
/// `ws://127.0.0.1:<port>/<token>`, with 256 random bits in the path. Any
/// other path is refused, so a local user who finds the port cannot drive a
/// browser that is signed in to the user's sites.
pub(crate) struct Endpoint {
    pub(crate) url: String,
    chrome: watch::Sender<Option<Arc<Chrome>>>,
    task: JoinHandle<()>,
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Compares without telling by its timing how much was right.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

impl Endpoint {
    /// Listens on a random loopback port. Connections are refused until
    /// a browser is [attached](Self::attach).
    pub(crate) async fn bind() -> Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        let mut token = [0u8; 32];
        getrandom::fill(&mut token).map_err(|e| anyhow::anyhow!("no randomness: {e}"))?;
        let path = format!("/{}", mphant_protocol::hex::encode(&token));
        let url = format!("ws://127.0.0.1:{port}{path}");
        let (chrome, attached) = watch::channel(None::<Arc<Chrome>>);
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let path = path.clone();
                let attached = attached.clone();
                tokio::spawn(async move {
                    if let Err(e) = serve(stream, &path, attached).await {
                        eprintln!("mphd: browser endpoint: {e:#}");
                    }
                });
            }
        });
        Ok(Self { url, chrome, task })
    }

    pub(crate) fn attach(&self, chrome: Option<Arc<Chrome>>) {
        self.chrome.send_replace(chrome);
    }
}

async fn serve(
    stream: tokio::net::TcpStream,
    path: &str,
    attached: watch::Receiver<Option<Arc<Chrome>>>,
) -> Result<()> {
    let check = |request: &Request, response: Response| -> Result<Response, ErrorResponse> {
        if same(request.uri().path().as_bytes(), path.as_bytes()) {
            Ok(response)
        } else {
            let mut refused = ErrorResponse::new(None);
            *refused.status_mut() = StatusCode::NOT_FOUND;
            Err(refused)
        }
    };
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX_CDP_MESSAGE))
        .max_frame_size(Some(MAX_CDP_MESSAGE));
    let socket =
        tokio_tungstenite::accept_hdr_async_with_config(stream, check, Some(config)).await?;
    let Some(chrome) = attached.borrow().clone() else {
        bail!("a client came before the browser was started");
    };
    let (generation, mut from_browser) = chrome.mux.connect_client();
    let (mut sink, mut source) = socket.split();
    let ended = loop {
        tokio::select! {
            incoming = source.next() => match incoming {
                Some(Ok(Message::Text(text))) => {
                    if let Some(refusal) = chrome.mux.pass_on(generation, &text)
                        && let Err(e) = sink.send(Message::text(refusal)).await
                    {
                        break Err(e.into());
                    }
                }
                Some(Ok(Message::Close(_))) | None => break Ok(()),
                Some(Ok(_)) => {}
                Some(Err(e)) => break Err(e.into()),
            },
            outgoing = from_browser.recv() => match outgoing {
                Some(text) => {
                    if let Err(e) = sink.send(Message::text(text)).await {
                        break Err(e.into());
                    }
                }
                // Replaced by a newer client, or the browser closed.
                None => break Ok(()),
            },
        }
    };
    chrome.mux.disconnect_client(generation);
    ended
}
