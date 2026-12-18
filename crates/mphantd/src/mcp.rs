//! One bot's tools for remote agents, over MCP Streamable HTTP
//! (`docs/remote-mcp.md`). Served two ways, both off by default: on a
//! loopback address given with `MPHANT_MCP_LISTEN`, and through the hub's
//! own relay once the owner turns it on there (`mphd relay mcp on`, see
//! `relay.rs`), which terminates TLS and passes each request on over the
//! hub's link. Both end in [`exchange`].
//!
//! Each client holds a bearer token of its own, made with
//! `mphd mcp token new`, or signs in with OAuth as a client registered with
//! `mphd mcp oauth new` (`oauth_server.rs`, served for the loopback
//! listener's URL and for the relay's public one, each its own resource);
//! the hub keeps only digests, with the one bot
//! the client acts as and the tools it may call. A call is carried out as
//! the bot's own (`Hub::bot_tool`, as `mph mcp` has it done): reading runs
//! at once, sending, sharing, posting and deleting wait for the user on
//! their devices, paying is refused.
//!
//! The server keeps no session: each POST is one JSON-RPC message, a
//! `tools/call` answered as a server-sent event stream that says every
//! [`KEEP_ALIVE`] that the call still waits, so a client does not give up
//! while the user decides. A client that closes the stream cancels the call,
//! and the hub withdraws what it asked the user.
//!
//! <https://modelcontextprotocol.io/specification/2025-11-25/basic/transports#streamable-http>

use std::fs;
use std::io::ErrorKind;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use mphant_protocol::hex;
use mphant_protocol::mcp::{
    INSTRUCTIONS, INVALID_PARAMS, INVALID_REQUEST, METHOD_NOT_FOUND, PARSE_ERROR, SERVER_NAME,
    SERVER_TITLE, VERSIONS, WAITING, version,
};
use mphant_protocol::relay::{Control, MCP_CHUNK};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Semaphore, mpsc};
use tokio::time::{interval_at, timeout};

use crate::bots::{self, Definition};
use crate::oauth_server::{self, ErrorCode, Site};
use crate::{Hub, store, unix_now};

pub use crate::oauth_server::OAuthClient;

/// Connections served at once; more are turned away with 503. As many
/// requests again may come through the relay.
pub(crate) const MAX_CONNECTIONS: usize = 16;

/// The request line and headers.
const MAX_HEAD_BYTES: usize = 16 << 10;

/// One JSON-RPC message, as the hub's own protocol caps a message.
const MAX_BODY_BYTES: usize = mphant_protocol::MAX_MESSAGE_BYTES;

/// How long a client has to send its whole request.
const READ_TIMEOUT: Duration = Duration::from_secs(10);

/// How often a call that waits, for the user mostly, says it still does.
const KEEP_ALIVE: Duration = Duration::from_secs(10);

/// The path MCP is answered on; OAuth's are beside and under it.
pub(crate) const ENDPOINT: &str = "/mcp";

/// Where the address the server listens on is written, for the owner and
/// for tests that bind port 0.
const LISTEN_FILE: &str = "mcp-listen";

const TOKEN_PREFIX: &str = "mphmcp_";

tokio::task_local! {
    /// The remote client a call is carried out for, named in what the user
    /// is asked to approve.
    pub(crate) static CLIENT: String;
}

/// A remote agent allowed to call some of one bot's tools.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Client {
    pub name: String,
    pub bot: String,
    /// The incarnation of the bot it was made for (`bots::incarnation`):
    /// a bot made again under the name is another, and refuses it. Absent
    /// for a client made before clients were bound to one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_incarnation: Option<String>,
    /// The tools it may list and call, by the names `mph mcp` gives them.
    pub tools: Vec<String>,
    pub token_sha256: String,
    /// When the token was made, in seconds since the Unix epoch.
    pub created: u64,
}

fn path(home: &Path) -> PathBuf {
    home.join("mcp-clients.json")
}

fn digest(token: &str) -> String {
    hex::encode(&Sha256::digest(token.as_bytes()))
}

pub fn list(home: &Path) -> Result<Vec<Client>> {
    let path = path(home);
    match fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .with_context(|| format!("{} is not valid", path.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
    }
}

fn save(home: &Path, clients: &[Client]) -> Result<()> {
    store::write_private(&path(home), &serde_json::to_vec_pretty(clients)?)
}

fn lock(home: &Path) -> Result<fs::File> {
    store::lock(&home.join("mcp-clients.lock"))
}

/// A client name is shown to the user in every approval it causes.
fn check_name(name: &str) -> Result<()> {
    let fine = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-');
    if name.is_empty() || name.len() > 64 || name.starts_with('-') || !name.bytes().all(fine) {
        bail!("a client name is 1 to 64 of A-Z, a-z, 0-9, `.`, `_` and `-`, not starting with `-`");
    }
    Ok(())
}

/// Checks a new client of either kind: its name, its bot, and its tools,
/// returned without repeats.
fn check_client(home: &Path, name: &str, bot: &str, tools: &[String]) -> Result<Vec<String>> {
    check_name(name)?;
    if !bots::dir(home, bot)?.join("bot.toml").is_file() {
        bail!("no bot named `{bot}`");
    }
    let mut allowed: Vec<String> = Vec::new();
    for tool in tools {
        let fine = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-');
        if tool.is_empty() || !tool.bytes().all(fine) {
            bail!("`{tool}` is not a tool name");
        }
        if !allowed.contains(tool) {
            allowed.push(tool.clone());
        }
    }
    if allowed.is_empty() {
        bail!(
            "name the tools the client may call with --tools, e.g. --tools remember,mail__read_note"
        );
    }
    Ok(allowed)
}

/// Registers `name` as a client of `bot`'s `tools` and returns its token,
/// which cannot be shown again.
pub fn new_token(home: &Path, name: &str, bot: &str, tools: &[String]) -> Result<String> {
    let allowed = check_client(home, name, bot, tools)?;
    let incarnation = bots::incarnation(home, bot)?;
    let _held = lock(home)?;
    let _oauth = oauth_server::lock(home)?;
    let mut clients = list(home)?;
    if clients.iter().any(|c| c.name == name) || oauth_server::named(home, name)? {
        bail!("a client named `{name}` already exists; revoke it first");
    }
    let mut secret = [0u8; 32];
    getrandom::fill(&mut secret).context("no system randomness")?;
    let token = format!("{TOKEN_PREFIX}{}", hex::encode(&secret));
    clients.push(Client {
        name: name.to_owned(),
        bot: bot.to_owned(),
        bot_incarnation: Some(incarnation),
        tools: allowed,
        token_sha256: digest(&token),
        created: unix_now(),
    });
    save(home, &clients)?;
    Ok(token)
}

/// Registers `name` as an OAuth client of `bot`'s `tools`, sent back to
/// `redirect_uris` only. Returns its client id and, given `with_secret`, its
/// secret, which cannot be shown again.
pub fn new_oauth_client(
    home: &Path,
    name: &str,
    bot: &str,
    tools: &[String],
    redirect_uris: &[String],
    with_secret: bool,
) -> Result<(String, Option<String>)> {
    let allowed = check_client(home, name, bot, tools)?;
    let incarnation = bots::incarnation(home, bot)?;
    let (client, secret) = OAuthClient::register(
        name,
        bot,
        &incarnation,
        &allowed,
        redirect_uris,
        with_secret,
        unix_now(),
    )?;
    let _held = lock(home)?;
    let _oauth = oauth_server::lock(home)?;
    if list(home)?.iter().any(|c| c.name == name) || oauth_server::named(home, name)? {
        bail!("a client named `{name}` already exists; revoke it first");
    }
    let mut kept = oauth_server::load(home)?;
    let id = client.client_id.clone();
    kept.clients.push(client);
    oauth_server::save(home, &kept)?;
    Ok((id, secret))
}

/// The OAuth clients, each with how many grants it holds now.
pub fn oauth_clients(home: &Path) -> Result<Vec<(OAuthClient, usize)>> {
    let mut kept = oauth_server::load(home)?;
    oauth_server::expire(&mut kept.grants, unix_now());
    Ok(kept
        .clients
        .into_iter()
        .map(|c| {
            let grants = kept.grants.iter().filter(|g| g.client_id == c.client_id);
            let count = grants.count();
            (c, count)
        })
        .collect())
}

/// Takes a client away, whichever kind: its token, or its OAuth
/// registration with every grant. Its calls already running finish; the
/// next request is refused.
pub fn revoke(home: &Path, name: &str) -> Result<()> {
    let _held = lock(home)?;
    let _oauth = oauth_server::lock(home)?;
    let mut clients = list(home)?;
    if let Some(index) = clients.iter().position(|c| c.name == name) {
        clients.remove(index);
        return save(home, &clients);
    }
    let mut kept = oauth_server::load(home)?;
    let Some(index) = kept.clients.iter().position(|c| c.name == name) else {
        bail!("no client named `{name}`");
    };
    let gone = kept.clients.remove(index);
    kept.grants.retain(|g| g.client_id != gone.client_id);
    oauth_server::save(home, &kept)
}

/// Takes away every client of the bot `bot`, of either kind and whichever
/// incarnation it was bound to, with every OAuth grant: for a bot that is
/// removed or replaced.
pub fn forget_bot(home: &Path, bot: &str) -> Result<()> {
    let _held = lock(home)?;
    let _oauth = oauth_server::lock(home)?;
    let mut clients = list(home)?;
    let before = clients.len();
    clients.retain(|c| c.bot != bot);
    if clients.len() != before {
        save(home, &clients)?;
    }
    let mut kept = oauth_server::load(home)?;
    let gone: Vec<String> = kept
        .clients
        .iter()
        .filter(|c| c.bot == bot)
        .map(|c| c.client_id.clone())
        .collect();
    if !gone.is_empty() {
        kept.clients.retain(|c| c.bot != bot);
        kept.grants.retain(|g| !gone.contains(&g.client_id));
        oauth_server::save(home, &kept)?;
    }
    Ok(())
}

/// Whether the bot a client of `kind` (`token` or `oauth`) was made for is
/// still the bot of its name. When not, the hub's log says why, and how the
/// owner makes the client again for the bot there now (`check`).
pub(crate) fn bound(
    home: &Path,
    kind: &str,
    name: &str,
    bot: &str,
    incarnation: Option<&str>,
    created: u64,
) -> bool {
    check(home, kind, name, bot, incarnation, created)
        .map_err(|line| eprintln!("{line}"))
        .is_ok()
}

/// The hub's log line refusing the client named `name`, or `Ok` when its
/// bot is still its own.
pub(crate) fn check(
    home: &Path,
    kind: &str,
    name: &str,
    bot: &str,
    incarnation: Option<&str>,
    created: u64,
) -> Result<(), String> {
    match refusal(home, kind, name, bot, incarnation, created) {
        Some(why) => Err(format!("mphd: {why}")),
        None => Ok(()),
    }
}

/// Why a client is refused, and the commands that make it again for the
/// bot there now: the hub's log and doctor say it in these same words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub name: String,
    pub bot: String,
    /// Why, as `bots::bound` says.
    pub reason: String,
    pub revoke: String,
    pub remake: String,
    /// Whether the bot is gone, so it must be made before the client.
    pub gone: bool,
}

impl Refusal {
    /// How the owner lets it in again, to follow "to ".
    pub fn fix(&self) -> String {
        self.fix_then("")
    }

    /// `fix`, with `then` right after the command that makes the client
    /// again, never after the revoke-only way out.
    pub(crate) fn fix_then(&self, then: &str) -> String {
        if self.gone {
            return format!(
                "remove it if the bot `{bot}` is not coming back: `{revoke}`; or, to bring the bot back, make the bot `{bot}` again, then make the client again: `{revoke}`, then `{remake}`{then}",
                bot = self.bot,
                revoke = self.revoke,
                remake = self.remake
            );
        }
        format!(
            "let it use the bot `{}` there now, make it again: `{}`, then `{}`{then}",
            self.bot, self.revoke, self.remake
        )
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "MCP client `{}` refused: {}. To {}",
            self.name,
            self.reason,
            self.fix()
        )
    }
}

/// Why the client named `name` is refused, with the commands that make it
/// again for the bot there now, or `None` when its bot is still its own.
/// Only on refusal is its registry read again, for what to make again.
pub(crate) fn refusal(
    home: &Path,
    kind: &str,
    name: &str,
    bot: &str,
    incarnation: Option<&str>,
    created: u64,
) -> Option<Refusal> {
    let reason = format!("{:#}", bots::bound(home, bot, incarnation, created).err()?);
    let (tools, redirects, secret) = if kind == "oauth" {
        oauth_server::load(home)
            .ok()
            .and_then(|kept| kept.clients.into_iter().find(|c| c.name == name))
            .map(|c| (c.tools, c.redirect_uris, c.secret_sha256.is_some()))
    } else {
        list(home)
            .ok()
            .and_then(|clients| clients.into_iter().find(|c| c.name == name))
            .map(|c| (c.tools, Vec::new(), false))
    }
    .unwrap_or_default();
    Some(refused(
        home,
        &Registration {
            kind,
            name,
            bot,
            tools: &tools,
            redirects: &redirects,
            secret,
        },
        reason,
    ))
}

/// A client's registration as at hand: what makes it again as it was.
pub struct Registration<'a> {
    /// `token` or `oauth`.
    pub kind: &'a str,
    pub name: &'a str,
    pub bot: &'a str,
    pub tools: &'a [String],
    pub redirects: &'a [String],
    pub secret: bool,
}

/// The refusal of a client whose registration is at hand, for `reason`.
pub fn refused(home: &Path, registration: &Registration, reason: String) -> Refusal {
    let &Registration {
        kind,
        name,
        bot,
        tools,
        redirects,
        secret,
    } = registration;
    Refusal {
        name: name.to_owned(),
        bot: bot.to_owned(),
        reason,
        revoke: revoke_command(kind, name),
        remake: new_command(kind, name, bot, tools, redirects, secret),
        gone: !bots::dir(home, bot).is_ok_and(|dir| dir.join("bot.toml").is_file()),
    }
}

/// The command that revokes the client of `kind` named `name`.
pub(crate) fn revoke_command(kind: &str, name: &str) -> String {
    format!("mphd mcp {kind} revoke {}", shell_word(name))
}

/// The command that makes the client of `kind` named `name` again, as it
/// was, for `bot`.
pub(crate) fn new_command(
    kind: &str,
    name: &str,
    bot: &str,
    tools: &[String],
    redirects: &[String],
    secret: bool,
) -> String {
    let mut command = format!(
        "mphd mcp {kind} new {} --bot {} --tools {}",
        shell_word(name),
        shell_word(bot),
        shell_word(&tools.join(","))
    );
    for uri in redirects {
        command.push_str(" --redirect ");
        command.push_str(&shell_word(uri));
    }
    if secret {
        command.push_str(" --secret");
    }
    command
}

/// `word` as one word to a POSIX shell: as it is when nothing in it is
/// special, else single-quoted.
pub(crate) fn shell_word(word: &str) -> String {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"_-.,/:@%+=".contains(&b);
    if !word.is_empty() && word.bytes().all(plain) {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}

/// The client whose token `authorization` carries: a phase 1 token, or,
/// where OAuth is served (`site`), an access token issued for its resource.
/// The registries are read on every request, so a revoked token stops
/// working at once.
fn client(home: &Path, authorization: Option<&str>, site: Option<&Site>) -> Option<Client> {
    let token = authorization?.strip_prefix("Bearer ")?.trim();
    let found = if token.starts_with(TOKEN_PREFIX) {
        let digest = digest(token);
        list(home).map(|clients| {
            clients
                .into_iter()
                .find(|c| c.token_sha256 == digest)
                .filter(|c| {
                    let incarnation = c.bot_incarnation.as_deref();
                    bound(home, "token", &c.name, &c.bot, incarnation, c.created)
                })
        })
    } else {
        let site = site?;
        oauth_server::load(home).map(|kept| {
            let grant =
                oauth_server::authenticate(&kept.grants, token, site.resource(), unix_now())?;
            let client = kept
                .clients
                .into_iter()
                .find(|c| c.client_id == grant.client_id)
                .filter(|c| c.bound(home))?;
            Some(Client {
                name: client.name,
                bot: client.bot,
                bot_incarnation: client.bot_incarnation,
                tools: client.tools,
                token_sha256: String::new(),
                created: client.created,
            })
        })
    };
    found.unwrap_or_else(|e| {
        eprintln!("mphd: {e:#}");
        None
    })
}

/// Binds the server's address, which must be loopback, and notes it.
pub(crate) async fn bind(home: &Path, addr: SocketAddr) -> Result<TcpListener> {
    if !addr.ip().is_loopback() {
        bail!(
            "MCP is served on loopback only, such as 127.0.0.1:4748, not {addr}; remote agents \
             are to reach it through the relay"
        );
    }
    let listener = TcpListener::bind(addr)
        .await
        .with_context(|| format!("cannot listen for MCP on {addr}"))?;
    let addr = listener.local_addr()?;
    store::write_private(&home.join(LISTEN_FILE), addr.to_string().as_bytes())?;
    eprintln!("mphd: MCP for remote agents at http://{addr}{ENDPOINT}");
    Ok(listener)
}

/// Forgets the address of a server this hub no longer runs.
pub(crate) fn unbound(home: &Path) {
    let _ = fs::remove_file(home.join(LISTEN_FILE));
}

pub(crate) async fn serve(hub: Arc<Hub>, listener: TcpListener) {
    let connections = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    // The resource OAuth tokens on this listener are bound to.
    let site = match listener.local_addr() {
        Ok(addr) => match Site::new(&format!("http://{addr}{ENDPOINT}")) {
            Ok(site) => Some(Arc::new(site)),
            Err(e) => {
                eprintln!("mphd: MCP OAuth: {e:#}");
                None
            }
        },
        Err(_) => None,
    };
    loop {
        let (mut stream, peer) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(e) => {
                // Out of descriptors, mostly: give the others time to end.
                eprintln!("mphd: MCP: {e}");
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let hub = hub.clone();
        let site = site.clone();
        let Ok(permit) = connections.clone().try_acquire_owned() else {
            tokio::spawn(async move {
                let _ = respond(&mut stream, "503 Service Unavailable", &[], None).await;
            });
            continue;
        };
        tokio::spawn(async move {
            let _permit = permit;
            if let Err(e) = handle(&hub, site.as_ref(), &mut stream).await {
                eprintln!("mphd: MCP {peer}: {e:#}");
            }
            let _ = stream.shutdown().await;
        });
    }
}

/// One request to the endpoint, however it came.
pub(crate) struct Request {
    pub(crate) method: String,
    pub(crate) path: String,
    /// What follows `?`, still encoded.
    pub(crate) query: String,
    /// Names in lower case.
    headers: Vec<(String, String)>,
    pub(crate) body: Vec<u8>,
}

impl Request {
    /// A request the relay passed on from `/mcp/<hub id>`, or, given
    /// `path`, from one of OAuth's routes beside it. The path goes where
    /// the loopback listener has it (`/authorize` as `/mcp/authorize`, the
    /// metadata as `/.well-known/…/mcp`), so both are answered alike.
    pub(crate) fn relayed(
        method: String,
        path: Option<String>,
        query: Option<String>,
        headers: impl IntoIterator<Item = (String, String)>,
        body: String,
    ) -> Self {
        let path = match path {
            None => ENDPOINT.to_owned(),
            Some(path) if path.starts_with("/.well-known/") => format!("{path}{ENDPOINT}"),
            Some(path) => format!("{ENDPOINT}{path}"),
        };
        Self {
            method,
            path,
            query: query.unwrap_or_default(),
            headers: headers
                .into_iter()
                .map(|(name, value)| (name.to_ascii_lowercase(), value))
                .collect(),
            body: body.into_bytes(),
        }
    }

    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }
}

/// How a request reached the endpoint.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Via {
    /// The loopback listener (`MPHANT_MCP_LISTEN`).
    Loopback,
    /// The hub's own relay, which terminated the client's TLS.
    Relay,
}

/// Whether `path` is a sign-in page, which a browser opens by navigating
/// to it and so with an `Origin` of its own.
fn navigated(path: &str) -> bool {
    matches!(
        path.strip_prefix(ENDPOINT),
        Some("/authorize" | "/authorize/wait")
    )
}

/// What the endpoint answers, in order.
pub(crate) enum Reply {
    /// A complete answer: its status line such as `200 OK`, headers of its
    /// own, and a JSON body if it has one.
    Whole {
        status: &'static str,
        headers: Vec<(&'static str, String)>,
        body: Option<Value>,
    },
    /// A complete answer whose body is not JSON: an OAuth sign-in page.
    Page {
        status: &'static str,
        headers: Vec<(&'static str, String)>,
        content_type: &'static str,
        body: String,
    },
    /// The head of a `text/event-stream` answer; its events follow.
    Stream,
    /// One event of the stream, as written on the wire.
    Event(String),
}

const STREAM_HEAD: &str = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\
                           Cache-Control: no-store\r\nX-Accel-Buffering: no\r\nConnection: close\r\n\r\n";

/// The messages that carry `reply`, the answer to request `r`, back to the
/// relay: a head, then the body in pieces of at most [`MCP_CHUNK`] bytes.
/// The answer's end is [`Control::McpEnd`], sent by whoever ran it.
pub(crate) fn relayed(r: u32, reply: Reply) -> Vec<Control> {
    let mut messages = Vec::new();
    let mut head = |status: &str, content: Option<&str>, extra: Vec<(&str, String)>| {
        let mut headers = std::collections::BTreeMap::new();
        headers.insert("cache-control".to_owned(), "no-store".to_owned());
        if let Some(content) = content {
            headers.insert("content-type".to_owned(), content.to_owned());
        }
        for (name, value) in extra {
            headers.insert(name.to_ascii_lowercase(), value);
        }
        let status = status
            .split(' ')
            .next()
            .and_then(|code| code.parse().ok())
            .unwrap_or(500);
        messages.push(Control::McpHead { r, status, headers });
    };
    let text = match reply {
        Reply::Whole {
            status,
            headers,
            body,
        } => {
            let content = body.as_ref().map(|_| "application/json");
            head(status, content, headers);
            body.map(|body| body.to_string()).unwrap_or_default()
        }
        Reply::Page {
            status,
            headers,
            content_type,
            body,
        } => {
            head(status, Some(content_type), headers);
            body
        }
        Reply::Stream => {
            head("200", Some("text/event-stream"), Vec::new());
            String::new()
        }
        Reply::Event(event) => event,
    };
    let mut rest = text.as_str();
    while !rest.is_empty() {
        let mut cut = rest.len().min(MCP_CHUNK);
        while !rest.is_char_boundary(cut) {
            cut -= 1;
        }
        let (piece, after) = rest.split_at(cut);
        messages.push(Control::McpData {
            r,
            data: piece.to_owned(),
        });
        rest = after;
    }
    messages
}

/// Reads one HTTP/1.1 request, or says with which status it is refused.
async fn read_request(stream: &mut TcpStream) -> Result<Request, &'static str> {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    let end = loop {
        if let Some(at) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
            break at;
        }
        if buffer.len() > MAX_HEAD_BYTES {
            return Err("431 Request Header Fields Too Large");
        }
        match stream.read(&mut chunk).await {
            Ok(0) | Err(_) => return Err("400 Bad Request"),
            Ok(read) => buffer.extend_from_slice(&chunk[..read]),
        }
    };
    let head = std::str::from_utf8(&buffer[..end]).map_err(|_| "400 Bad Request")?;
    let mut lines = head.split("\r\n");
    let mut words = lines.next().unwrap_or_default().split(' ');
    let (Some(method), Some(target), Some("HTTP/1.1")) = (words.next(), words.next(), words.next())
    else {
        return Err("400 Bad Request");
    };
    let mut headers = Vec::new();
    for line in lines {
        let (name, value) = line.split_once(':').ok_or("400 Bad Request")?;
        headers.push((name.trim().to_ascii_lowercase(), value.trim().to_owned()));
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mut request = Request {
        method: method.to_owned(),
        path: path.to_owned(),
        query: query.to_owned(),
        headers,
        body: buffer[end + 4..].to_vec(),
    };
    if request.header("transfer-encoding").is_some() {
        return Err("411 Length Required");
    }
    let length = match request.header("content-length") {
        None => 0,
        Some(length) => length.parse::<usize>().map_err(|_| "400 Bad Request")?,
    };
    if length > MAX_BODY_BYTES {
        return Err("413 Content Too Large");
    }
    if length > request.body.len()
        && request
            .header("expect")
            .is_some_and(|e| e.eq_ignore_ascii_case("100-continue"))
    {
        let _ = stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").await;
    }
    while request.body.len() < length {
        match stream.read(&mut chunk).await {
            Ok(0) | Err(_) => return Err("400 Bad Request"),
            Ok(read) => request.body.extend_from_slice(&chunk[..read]),
        }
    }
    request.body.truncate(length);
    Ok(request)
}

/// Writes a whole answer; `body` is its content type and text.
async fn respond(
    stream: &mut (impl AsyncWrite + Unpin),
    status: &str,
    headers: &[(&str, String)],
    body: Option<(&str, &str)>,
) -> std::io::Result<()> {
    let (content, body) = body.unwrap_or_default();
    let mut response =
        format!("HTTP/1.1 {status}\r\nCache-Control: no-store\r\nConnection: close\r\n");
    for (name, value) in headers {
        response.push_str(&format!("{name}: {value}\r\n"));
    }
    if !body.is_empty() {
        response.push_str(&format!("Content-Type: {content}\r\n"));
    }
    response.push_str(&format!("Content-Length: {}\r\n\r\n{body}", body.len()));
    stream.write_all(response.as_bytes()).await
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// Whether `host`, a `Host` header or the authority of an `Origin`, names
/// this machine's loopback. Anything else is a page that rebound a name of
/// its own to 127.0.0.1, or a proxy that should not be there.
fn loopback(host: &str) -> bool {
    let name = match host.strip_prefix('[') {
        Some(rest) => rest.split(']').next().unwrap_or_default(),
        None => host.split(':').next().unwrap_or_default(),
    };
    matches!(name, "127.0.0.1" | "localhost" | "::1")
}

async fn handle(hub: &Arc<Hub>, site: Option<&Arc<Site>>, stream: &mut TcpStream) -> Result<()> {
    let request = match timeout(READ_TIMEOUT, read_request(stream)).await {
        Ok(Ok(request)) => request,
        Ok(Err(status)) => return Ok(respond(stream, status, &[], None).await?),
        Err(_) => return Ok(respond(stream, "408 Request Timeout", &[], None).await?),
    };
    let (mut reader, mut writer) = stream.split();
    let (out, mut replies) = mpsc::unbounded_channel();
    // Nothing more is to come from the client: its end closing is its
    // going away.
    let gone = async move {
        let mut byte = [0u8; 1];
        while matches!(reader.read(&mut byte).await, Ok(n) if n > 0) {}
    };
    let write = async {
        while let Some(reply) = replies.recv().await {
            match reply {
                Reply::Whole {
                    status,
                    headers,
                    body,
                } => {
                    let body = body.map(|body| body.to_string());
                    let body = body.as_deref().map(|b| ("application/json", b));
                    respond(&mut writer, status, &headers, body).await?
                }
                Reply::Page {
                    status,
                    headers,
                    content_type,
                    body,
                } => respond(&mut writer, status, &headers, Some((content_type, &body))).await?,
                Reply::Stream => writer.write_all(STREAM_HEAD.as_bytes()).await?,
                Reply::Event(event) => writer.write_all(event.as_bytes()).await?,
            }
        }
        std::io::Result::Ok(())
    };
    let answered = exchange(hub, request, Via::Loopback, site, out, gone);
    let ((), written) = tokio::join!(answered, write);
    Ok(written?)
}

/// Answers one request to the endpoint, through `out`, however it came:
/// the same checks of the token and the client's tools, the same calls,
/// the same approvals, and OAuth served for `site`, the URL the request
/// was made to, when it is given. `gone` resolves when the client went
/// away, which drops a call still running.
pub(crate) async fn exchange(
    hub: &Arc<Hub>,
    request: Request,
    via: Via,
    site: Option<&Arc<Site>>,
    out: mpsc::UnboundedSender<Reply>,
    gone: impl Future<Output = ()>,
) {
    let whole =
        |status: &'static str, headers: Vec<(&'static str, String)>, body: Option<Value>| {
            let _ = out.send(Reply::Whole {
                status,
                headers,
                body,
            });
        };
    let trusted = match via {
        Via::Loopback => {
            let origin = request.header("origin").map(|origin| {
                origin
                    .strip_prefix("http://")
                    .or_else(|| origin.strip_prefix("https://"))
                    .is_some_and(loopback)
            });
            request.header("host").is_some_and(loopback) && origin != Some(false)
        }
        // A remote agent's servers send no `Origin`; one that does is a web
        // page, which has no business here, except on the sign-in pages a
        // browser navigates to. The relay names itself in `Host`, and only
        // the hub's own relay passes requests on.
        Via::Relay => request.header("origin").is_none() || navigated(&request.path),
    };
    if !trusted {
        return whole("403 Forbidden", Vec::new(), None);
    }
    if request.body.len() > MAX_BODY_BYTES {
        return whole("413 Content Too Large", Vec::new(), None);
    }
    if let Some(site) = site
        && let Some(reply) = site.route(hub, &request).await
    {
        let _ = out.send(reply);
        return;
    }
    if request.path != ENDPOINT {
        return whole("404 Not Found", Vec::new(), None);
    }
    let home = &hub.config.home;
    let authorization = request.header("authorization");
    let Some(client) = client(home, authorization, site.map(|s| &**s)) else {
        eprintln!("mphd: MCP request refused: no token, or one not issued, expired or revoked");
        // Where OAuth is served, the client is told where to sign in.
        let oauth = site.filter(|_| oauth_server::active(home));
        let error = authorization.map(|_| ErrorCode::InvalidToken);
        let challenge = match (oauth, error) {
            (Some(site), error) => site.endpoints.challenge(error),
            (None, None) => r#"Bearer realm="miniphant""#.to_owned(),
            (None, Some(_)) => r#"Bearer realm="miniphant", error="invalid_token""#.to_owned(),
        };
        let headers = vec![("WWW-Authenticate", challenge)];
        return whole("401 Unauthorized", headers, None);
    };
    // No stream of its own for the server to talk on, and no session to
    // end: every exchange is one POST.
    if request.method != "POST" {
        let headers = vec![("Allow", "POST".to_owned())];
        return whole("405 Method Not Allowed", headers, None);
    }
    if let Some(wanted) = request.header("mcp-protocol-version")
        && !VERSIONS.contains(&wanted)
    {
        let refusal = json!({
            "jsonrpc": "2.0",
            "error": {
                "code": INVALID_REQUEST,
                "message": format!("unsupported MCP-Protocol-Version {wanted}"),
                "data": { "supported": VERSIONS },
            },
        });
        return whole("400 Bad Request", Vec::new(), Some(refusal));
    }
    let Ok(Value::Object(mut message)) = serde_json::from_slice::<Value>(&request.body) else {
        let refusal = error(Value::Null, PARSE_ERROR, "not one JSON-RPC message");
        return whole("400 Bad Request", Vec::new(), Some(refusal));
    };
    let id = message.remove("id").unwrap_or_default();
    let mut params = message.remove("params").unwrap_or_default();
    // Notifications, and answers to requests this server never makes.
    let method = match message.get("method").and_then(Value::as_str) {
        Some(method) if !id.is_null() => method,
        _ => return whole("202 Accepted", Vec::new(), None),
    };
    let ok = |result: Value| json!({ "jsonrpc": "2.0", "id": id, "result": result });
    let answer = match method {
        "initialize" => ok(json!({
            "protocolVersion": version(params["protocolVersion"].as_str()),
            "capabilities": { "tools": {} },
            "serverInfo": {
                "name": SERVER_NAME,
                "title": SERVER_TITLE,
                "version": env!("CARGO_PKG_VERSION"),
            },
            "instructions": INSTRUCTIONS,
        })),
        "ping" => ok(json!({})),
        "tools/list" => match bot(hub, &client) {
            Ok(bot) => {
                let tools: Vec<Value> = hub
                    .tools_for_mcp(&bot)
                    .await
                    .into_iter()
                    .filter(|tool| tool["name"].as_str().is_some_and(|n| allowed(&client, n)))
                    .collect();
                ok(json!({ "tools": tools }))
            }
            Err(e) => error(id, INVALID_REQUEST, &format!("{e:#}")),
        },
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or_default().to_owned();
            // Not told apart from a tool that does not exist.
            if !allowed(&client, &name) {
                eprintln!("mphd: MCP client `{}` refused {name:?}", client.name);
                let refusal = error(id, INVALID_PARAMS, &format!("Unknown tool: {name}"));
                return whole("200 OK", Vec::new(), Some(refusal));
            }
            let bot = match bot(hub, &client) {
                Ok(bot) => bot,
                Err(e) => {
                    let refusal = error(id, INVALID_REQUEST, &format!("{e:#}"));
                    return whole("200 OK", Vec::new(), Some(refusal));
                }
            };
            let arguments = match params.get_mut("arguments").map(Value::take) {
                None | Some(Value::Null) => json!({}),
                Some(given) => given,
            };
            let token = params
                .get_mut("_meta")
                .and_then(|meta| meta.get_mut("progressToken"))
                .map(Value::take)
                .filter(|token| !token.is_null());
            let streams = request
                .header("accept")
                .is_some_and(|accept| accept.contains("text/event-stream"));
            let through = match via {
                Via::Loopback => "",
                Via::Relay => " through the relay",
            };
            eprintln!("mphd: MCP client `{}` calls {name}{through}", client.name);
            let call = CLIENT.scope(client.name.clone(), async {
                hub.bot_tool(&bot, &name, &arguments.to_string()).await
            });
            return call_tool(&out, id, call, streams.then_some(token), gone).await;
        }
        _ => error(id, METHOD_NOT_FOUND, "not supported"),
    };
    whole("200 OK", Vec::new(), Some(answer));
}

fn allowed(client: &Client, tool: &str) -> bool {
    client.tools.iter().any(|t| t == tool)
}

/// The bot the client acts as, while the hub still has it.
fn bot(hub: &Hub, client: &Client) -> Result<Definition> {
    hub.bot_named(&client.bot)
}

/// Answers a `tools/call` with what `call` comes to. Given `events` (the
/// client takes an event stream, and maybe gave a progress token), the
/// answer is a stream that says every [`KEEP_ALIVE`] that the call still
/// waits. A client that goes away drops the call.
async fn call_tool(
    out: &mpsc::UnboundedSender<Reply>,
    id: Value,
    call: impl Future<Output = Result<String>>,
    events: Option<Option<Value>>,
    gone: impl Future<Output = ()>,
) {
    if events.is_some() {
        let _ = out.send(Reply::Stream);
    }
    let answer = {
        let mut ticks = interval_at(tokio::time::Instant::now() + KEEP_ALIVE, KEEP_ALIVE);
        let mut told = 0u64;
        tokio::pin!(call);
        tokio::pin!(gone);
        loop {
            tokio::select! {
                answer = &mut call => break answer,
                () = &mut gone => {
                    eprintln!("mphd: MCP client went away; its call is dropped");
                    return;
                }
                _ = ticks.tick(), if events.is_some() => {
                    let event = match &events {
                        Some(Some(token)) => {
                            told += 1;
                            let progress = json!({
                                "jsonrpc": "2.0",
                                "method": "notifications/progress",
                                "params": { "progressToken": token, "progress": told, "message": WAITING },
                            });
                            format!("event: message\ndata: {progress}\n\n")
                        }
                        _ => ": waiting\n\n".to_owned(),
                    };
                    let _ = out.send(Reply::Event(event));
                }
            }
        }
    };
    // What the hub refuses, the user denies or the app reports as failed is
    // a result the model reads, not a protocol error.
    let (text, failed) = match answer {
        Ok(text) => (text, false),
        Err(e) => (format!("{e:#}"), true),
    };
    let result = json!({ "content": [{ "type": "text", "text": text }], "isError": failed });
    let answer = json!({ "jsonrpc": "2.0", "id": id, "result": result });
    let _ = out.send(match events {
        Some(_) => Reply::Event(format!("event: message\ndata: {answer}\n\n")),
        None => Reply::Whole {
            status: "200 OK",
            headers: Vec::new(),
            body: Some(answer),
        },
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Home(PathBuf);

    impl Home {
        fn new(test: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("mphd-mcp-{test}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(dir.join("bots/pal")).unwrap();
            fs::write(dir.join("bots/pal/bot.toml"), "engine = \"opencode\"\n").unwrap();
            Self(dir)
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn tools(names: &[&str]) -> Vec<String> {
        names.iter().map(|&n| n.to_owned()).collect()
    }

    #[test]
    fn a_token_is_kept_only_as_its_digest_and_stops_working_when_revoked() {
        let home = Home::new("tokens");
        let token = new_token(&home.0, "grok", "pal", &tools(&["remember", "remember"])).unwrap();
        assert!(token.starts_with(TOKEN_PREFIX), "{token}");
        let stored = fs::read_to_string(path(&home.0)).unwrap();
        assert!(!stored.contains(&token[TOKEN_PREFIX.len()..]), "{stored}");

        let bearer = format!("Bearer {token}");
        let found = client(&home.0, Some(&bearer), None).unwrap();
        assert_eq!((found.name.as_str(), found.bot.as_str()), ("grok", "pal"));
        assert_eq!(found.tools, ["remember"]);
        assert!(client(&home.0, Some(&token), None).is_none());
        assert!(client(&home.0, None, None).is_none());

        revoke(&home.0, "grok").unwrap();
        assert!(client(&home.0, Some(&bearer), None).is_none());
        assert!(revoke(&home.0, "grok").is_err());
    }

    #[test]
    fn a_token_names_a_bot_that_exists_tools_and_a_name_of_its_own() {
        let home = Home::new("refused");
        let refused = |name: &str, bot: &str, names: &[&str]| {
            format!(
                "{:#}",
                new_token(&home.0, name, bot, &tools(names)).unwrap_err()
            )
        };
        assert_eq!(
            refused("grok", "nobody", &["remember"]),
            "no bot named `nobody`"
        );
        assert!(refused("grok", "pal", &[]).contains("--tools"));
        assert!(refused("grok", "pal", &["a b"]).contains("not a tool name"));
        assert!(refused("--help", "pal", &["remember"]).contains("client name"));
        new_token(&home.0, "grok", "pal", &tools(&["remember"])).unwrap();
        assert!(refused("grok", "pal", &["remember"]).contains("already exists"));
    }

    #[test]
    fn oauth_clients_share_names_with_tokens_and_leave_with_their_grants() {
        let home = Home::new("oauthclients");
        let redirect = ["https://vendor.example/cb".to_owned()];
        let remember = tools(&["remember"]);
        new_token(&home.0, "grok", "pal", &remember).unwrap();
        let taken = new_oauth_client(&home.0, "grok", "pal", &remember, &redirect, false);
        assert!(format!("{:#}", taken.unwrap_err()).contains("already exists"));
        let bad = ["http://vendor.example/cb".to_owned()];
        assert!(new_oauth_client(&home.0, "gpt", "pal", &remember, &bad, false).is_err());
        assert!(new_oauth_client(&home.0, "gpt", "pal", &remember, &[], false).is_err());

        let (id, secret) =
            new_oauth_client(&home.0, "gpt", "pal", &remember, &redirect, true).unwrap();
        assert!(id.starts_with("mphc_"), "{id}");
        let secret = secret.unwrap();
        assert!(secret.starts_with("mphcs_"), "{secret}");
        let stored = fs::read_to_string(home.0.join("mcp-oauth.json")).unwrap();
        assert!(!stored.contains(&secret["mphcs_".len()..]), "{stored}");
        assert!(new_token(&home.0, "gpt", "pal", &remember).is_err());
        let listed = oauth_clients(&home.0).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!((listed[0].0.name.as_str(), listed[0].1), ("gpt", 0));

        revoke(&home.0, "gpt").unwrap();
        assert!(oauth_clients(&home.0).unwrap().is_empty());
        assert!(!oauth_server::active(&home.0));
        assert!(revoke(&home.0, "gpt").is_err());
        // The token client is untouched.
        assert_eq!(list(&home.0).unwrap().len(), 1);
    }

    fn grant(client_id: &str) -> oauth_server::Grant {
        oauth_server::Grant {
            id: format!("grant-of-{client_id}"),
            client: String::new(),
            client_id: client_id.to_owned(),
            resource: "http://127.0.0.1:4748/mcp".to_owned(),
            scope: "mcp".to_owned(),
            created: 0,
            expires: u64::MAX,
            access_sha256: String::new(),
            access_expires: u64::MAX,
            refresh_sha256: String::new(),
            refresh_expires: u64::MAX,
            previous_refresh_sha256: None,
            refreshed: 0,
        }
    }

    #[test]
    fn removing_a_bot_takes_every_client_of_it_and_no_other() {
        let home = Home::new("forget");
        fs::create_dir_all(home.0.join("bots/mate")).unwrap();
        fs::write(home.0.join("bots/mate/bot.toml"), "engine = \"opencode\"\n").unwrap();
        let remember = tools(&["remember"]);
        let redirect = ["https://vendor.example/cb".to_owned()];
        let token = new_token(&home.0, "grok", "pal", &remember).unwrap();
        new_token(&home.0, "kept", "mate", &remember).unwrap();
        let (pals, _) =
            new_oauth_client(&home.0, "gpt", "pal", &remember, &redirect, false).unwrap();
        let (mates, _) =
            new_oauth_client(&home.0, "other", "mate", &remember, &redirect, false).unwrap();
        let mut kept = oauth_server::load(&home.0).unwrap();
        kept.grants = vec![grant(&pals), grant(&mates)];
        oauth_server::save(&home.0, &kept).unwrap();

        bots::remove(&home.0, "pal").unwrap();
        let names: Vec<String> = list(&home.0).unwrap().into_iter().map(|c| c.name).collect();
        assert_eq!(names, ["kept"]);
        let kept = oauth_server::load(&home.0).unwrap();
        let names: Vec<&str> = kept.clients.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["other"]);
        let grants: Vec<&str> = kept.grants.iter().map(|g| g.client_id.as_str()).collect();
        assert_eq!(grants, [mates.as_str()]);

        // A bot made again under the name is not open to the old token.
        fs::create_dir_all(home.0.join("bots/pal")).unwrap();
        fs::write(home.0.join("bots/pal/bot.toml"), "engine = \"opencode\"\n").unwrap();
        assert!(client(&home.0, Some(&format!("Bearer {token}")), None).is_none());
    }

    #[test]
    fn a_token_is_refused_once_its_bot_is_replaced_behind_the_hubs_back() {
        let home = Home::new("replaced");
        let token = new_token(&home.0, "grok", "pal", &tools(&["remember"])).unwrap();
        let bearer = format!("Bearer {token}");
        assert!(client(&home.0, Some(&bearer), None).is_some());
        // Deleted by hand, or put aside by an import, and made again: the
        // client is still listed, but its bot is gone.
        fs::remove_dir_all(home.0.join("bots/pal")).unwrap();
        assert!(client(&home.0, Some(&bearer), None).is_none());
        fs::create_dir_all(home.0.join("bots/pal")).unwrap();
        fs::write(home.0.join("bots/pal/bot.toml"), "engine = \"opencode\"\n").unwrap();
        assert!(client(&home.0, Some(&bearer), None).is_none());
        assert_eq!(list(&home.0).unwrap().len(), 1);
    }

    #[test]
    fn a_token_from_before_incarnations_keeps_only_a_bot_that_was_there_for_it() {
        let home = Home::new("legacy");
        let token = format!("{TOKEN_PREFIX}{}", "ab".repeat(32));
        let made = fs::metadata(home.0.join("bots/pal"))
            .and_then(|m| m.created())
            .ok()
            .and_then(|made| made.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|made| made.as_secs());
        let legacy = |created: u64| {
            let client = json!([{
                "name": "grok", "bot": "pal", "tools": ["remember"],
                "token_sha256": digest(&token), "created": created,
            }]);
            fs::write(path(&home.0), client.to_string()).unwrap();
            client_of(&home.0, &token)
        };
        // Made before the bot: a bot of that name it was not made for.
        assert!(!legacy(0));
        // Made after the bot: the bot it was made for, where the file
        // system says when that was, and refused where it does not.
        assert_eq!(legacy(unix_now() + 60), made.is_some());
    }

    #[test]
    fn a_refused_client_is_told_the_commands_that_make_it_again() {
        let home = Home::new("hints");
        let remember = tools(&["remember", "share"]);
        let redirects = [
            "https://vendor.example/cb".to_owned(),
            "https://x.example/cb?a=1&b=it's".to_owned(),
        ];
        new_token(&home.0, "grok", "pal", &remember).unwrap();
        new_oauth_client(&home.0, "gpt", "pal", &remember, &redirects, true).unwrap();
        new_oauth_client(&home.0, "web", "pal", &remember, &redirects[..1], false).unwrap();
        let token_hint = (
            "mphd mcp token revoke grok",
            "mphd mcp token new grok --bot pal --tools remember,share",
        );
        let gpt_hint = (
            "mphd mcp oauth revoke gpt",
            "mphd mcp oauth new gpt --bot pal --tools remember,share \
             --redirect https://vendor.example/cb \
             --redirect 'https://x.example/cb?a=1&b=it'\\''s' --secret",
        );
        let web_hint = (
            "mphd mcp oauth revoke web",
            "mphd mcp oauth new web --bot pal --tools remember,share \
             --redirect https://vendor.example/cb",
        );
        let incarnation = bots::incarnation(&home.0, "pal").unwrap();
        // The wording is `fix_says_both_ways_for_a_deleted_bot`'s; here,
        // what fills it, and that `check` says the refusal.
        let refused = |kind: &str, name: &str, incarnation: Option<&str>, created: u64| {
            let said = check(&home.0, kind, name, "pal", incarnation, created).err();
            let refusal = refusal(&home.0, kind, name, "pal", incarnation, created);
            assert_eq!(said, refusal.as_ref().map(|r| format!("mphd: {r}")));
            refusal
        };
        let expect_as = |gone: bool| {
            move |name: &str, why: &str, (revoke, remake): (&str, &str)| {
                Some(Refusal {
                    name: name.to_owned(),
                    bot: "pal".to_owned(),
                    reason: why.to_owned(),
                    revoke: revoke.to_owned(),
                    remake: remake.to_owned(),
                    gone,
                })
            }
        };
        let expect = expect_as(false);
        let expect_gone = expect_as(true);
        let now = unix_now();
        assert_eq!(refused("token", "grok", Some(&incarnation), now), None);

        // Replaced: the bot of the name is another.
        let replaced =
            "its bot `pal` was removed or replaced since, and the bot of that name now is another";
        assert_eq!(
            refused("token", "grok", Some("other"), now),
            expect("grok", replaced, token_hint)
        );
        assert_eq!(
            refused("oauth", "gpt", Some("other"), now),
            expect("gpt", replaced, gpt_hint)
        );
        assert_eq!(
            refused("oauth", "web", Some("other"), now),
            expect("web", replaced, web_hint)
        );

        // Legacy: made before incarnations, and before the bot there now.
        let legacy = format!("{:#}", bots::bound(&home.0, "pal", None, 0).unwrap_err());
        assert_eq!(
            refused("token", "grok", None, 0),
            expect("grok", &legacy, token_hint)
        );
        assert_eq!(
            refused("oauth", "gpt", None, 0),
            expect("gpt", &legacy, gpt_hint)
        );

        // Deleted: the bot is gone.
        fs::remove_dir_all(home.0.join("bots/pal")).unwrap();
        let deleted = "its bot `pal` no longer exists";
        assert_eq!(
            refused("token", "grok", Some(&incarnation), now),
            expect_gone("grok", deleted, token_hint)
        );
        assert_eq!(
            refused("oauth", "gpt", Some(&incarnation), now),
            expect_gone("gpt", deleted, gpt_hint)
        );
        assert_eq!(
            refused("oauth", "web", None, 0),
            expect_gone("web", deleted, web_hint)
        );
    }

    #[test]
    fn shell_words_are_quoted_only_when_they_must_be() {
        assert_eq!(shell_word("remember,share"), "remember,share");
        assert_eq!(shell_word("https://x.example/cb"), "https://x.example/cb");
        assert_eq!(shell_word(""), "''");
        assert_eq!(shell_word("a b"), "'a b'");
        assert_eq!(shell_word("it's"), r"'it'\''s'");
        assert_eq!(shell_word("$(x)"), "'$(x)'");
    }

    fn client_of(home: &Path, token: &str) -> bool {
        client(home, Some(&format!("Bearer {token}")), None).is_some()
    }

    #[test]
    fn only_loopback_names_are_this_machine() {
        for host in ["127.0.0.1:4748", "localhost", "[::1]:4748", "localhost:80"] {
            assert!(loopback(host), "{host}");
        }
        for host in ["evil.example:4748", "127.0.0.1.evil.example", "[::2]:1", ""] {
            assert!(!loopback(host), "{host}");
        }
    }

    #[test]
    fn fix_says_both_ways_for_a_deleted_bot() {
        let mut refusal = Refusal {
            name: "grok".into(),
            bot: "pal".into(),
            reason: "its bot `pal` no longer exists".into(),
            revoke: revoke_command("token", "grok"),
            remake: "mphd mcp token new grok --bot pal --tools remember".into(),
            gone: true,
        };
        assert_eq!(
            refusal.to_string(),
            "MCP client `grok` refused: its bot `pal` no longer exists. To remove it if the bot `pal` is not coming back: `mphd mcp token revoke grok`; or, to bring the bot back, make the bot `pal` again, then make the client again: `mphd mcp token revoke grok`, then `mphd mcp token new grok --bot pal --tools remember`"
        );
        assert_eq!(
            refusal.fix_then(", and give the agent its new token"),
            "remove it if the bot `pal` is not coming back: `mphd mcp token revoke grok`; or, to bring the bot back, make the bot `pal` again, then make the client again: `mphd mcp token revoke grok`, then `mphd mcp token new grok --bot pal --tools remember`, and give the agent its new token"
        );
        refusal.gone = false;
        assert_eq!(
            refusal.fix_then(", and give the agent its new token"),
            "let it use the bot `pal` there now, make it again: `mphd mcp token revoke grok`, then `mphd mcp token new grok --bot pal --tools remember`, and give the agent its new token"
        );
        assert_eq!(
            refusal.fix(),
            "let it use the bot `pal` there now, make it again: `mphd mcp token revoke grok`, then `mphd mcp token new grok --bot pal --tools remember`"
        );
    }
}
