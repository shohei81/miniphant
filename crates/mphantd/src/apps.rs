//! Apps: third-party services that bots use through MCP servers. The bot
//! asks the hub to call a tool; the hub holds the credentials, decides
//! whether the user has to approve the call first, and makes it.
//!
//! An app is a connector added from the hub's catalogue (see
//! [`crate::connectors`]), or one written by hand into `<home>/apps.toml`:
//!
//! ```toml
//! [[app]]
//! name = "mail"
//! command = ["npx", "-y", "some-mail-mcp-server"]
//! ask = ["archive_*"]            # also ask before these
//! allow = ["send_read_receipt"]  # never ask for these
//! refuse = ["empty_trash"]       # never do these
//! [app.env]
//! MAIL_TOKEN = "vault:mail"      # filled from the vault
//!
//! [[app]]
//! name = "tracker"
//! url = "https://mcp.tracker.example/mcp"   # a server reached over HTTP
//! [app.headers]
//! Authorization = "Bearer vault:tracker"    # may end in a vault secret
//! ```
//!
//! A server is reached in one of two ways. A `command` is started by the
//! hub and speaks MCP on its standard streams. A `url` is a server that
//! speaks MCP over HTTP (Streamable HTTP): the stateless revision
//! 2026-07-28 where the server knows it, the `initialize` handshake of the
//! revisions before where it does not.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{ChildStdin, ChildStdout, Command};
use tokio::time::timeout;

use crate::bots::{encrypted_or_local, valid_name};
use crate::family::Family;
use crate::oauth::{self, OAuth};
use crate::vault::Vault;

/// A server may have to be downloaded on first use.
const START_TIMEOUT: Duration = Duration::from_secs(180);
const CALL_TIMEOUT: Duration = Duration::from_secs(300);
/// A server reached over HTTP is running already.
const REMOTE_START_TIMEOUT: Duration = Duration::from_secs(30);
/// The MCP revision spoken with a server that wants the `initialize`
/// handshake.
const PROTOCOL_VERSION: &str = "2025-06-18";
/// The MCP revision spoken with a server that takes each request by itself.
const STATELESS_VERSION: &str = "2026-07-28";
/// The most a server reached over HTTP may answer one request with.
const MAX_RESPONSE_BYTES: usize = 16 << 20;
/// What stands where a secret would have shown.
const HIDDEN: &str = "[hidden]";

/// JSON-RPC errors only a server of the stateless revisions sends.
const HEADER_MISMATCH: i64 = -32020;
const MISSING_CAPABILITY: i64 = -32021;
const UNSUPPORTED_VERSION: i64 = -32022;

/// Tool names that move money. Those calls are never made for a bot.
const PAYING: &[&str] = &["*pay*", "*purchase*", "*buy*", "*checkout*", "*transfer*"];
/// Tool names that send something out, destroy something, or create or
/// write something. Those calls wait for the user unless the app's
/// configuration says otherwise.
const OUTWARD: &[&str] = &[
    "create_*",
    "add_*",
    "new_*",
    "insert_*",
    "upload_*",
    "*_write*",
    "*send*",
    "*share*",
    "*post*",
    "*publish*",
    "*delete*",
    "*remove*",
    "*reply*",
    "*forward*",
];

#[derive(Default, Deserialize)]
struct File {
    #[serde(default)]
    app: Vec<App>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct App {
    pub name: String,
    /// Program and arguments of the MCP server, speaking MCP on stdio.
    #[serde(default)]
    pub command: Vec<String>,
    /// Instead of a command: the address of a server speaking MCP over
    /// HTTP.
    #[serde(default)]
    pub url: Option<String>,
    /// Environment of the command. A value `vault:<name>` is replaced by
    /// that secret.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    /// Headers sent to `url`. A value may end in `vault:<name>`, which is
    /// replaced by that secret: `Bearer vault:tracker`.
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    /// The service is signed in to in a browser, and the hub keeps the
    /// sign-in.
    #[serde(default)]
    pub oauth: Option<OAuth>,
    /// Some services ask the user themselves before they act (MCP form
    /// elicitation with one choice to make). This is the choice that lets
    /// the one call happen and nothing more, e.g. `ALLOW_ONCE`. The hub
    /// gives it only after the user allowed that very call, and never
    /// picks another. Without it the hub says it cannot be asked, and such
    /// calls fail.
    #[serde(default)]
    pub confirm: Option<String>,
    #[serde(default)]
    pub allow: Vec<String>,
    #[serde(default)]
    pub ask: Vec<String>,
    #[serde(default)]
    pub refuse: Vec<String>,
    /// Where a command runs; where the hub runs when absent. Not read from
    /// a file: the hub sets it for servers it starts in a place of their
    /// own.
    #[serde(skip)]
    pub cwd: Option<std::path::PathBuf>,
    /// The hub serves the app's tools itself (Grok Bot's webhook, see
    /// [`crate::grokbot`]): there is no command or url, and `env` names the
    /// vault secrets the hub reads for it.
    #[serde(default)]
    pub hub: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Rule {
    Allow,
    /// The user decides each time.
    Ask,
    Refuse,
}

/// Case-insensitive match where `*` stands for any run of characters.
fn matches(pattern: &str, name: &str) -> bool {
    let (pattern, name) = (pattern.to_lowercase(), name.to_lowercase());
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(mut rest) = name.strip_prefix(first) else {
        return false;
    };
    let mut last = first;
    let mut wildcard = false;
    for part in parts {
        wildcard = true;
        last = part;
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    // Without a `*` the whole name must match; with one, the text after the
    // last `*` must end the name.
    if wildcard {
        last.is_empty() || name.ends_with(last)
    } else {
        rest.is_empty()
    }
}

fn any(patterns: &[impl AsRef<str>], tool: &str) -> bool {
    patterns.iter().any(|p| matches(p.as_ref(), tool))
}

impl App {
    /// Where its calls go, for the user to read: the server's address, or
    /// the program that serves it.
    pub fn destination(&self) -> Option<String> {
        self.url.clone().or_else(|| self.command.first().cloned())
    }

    /// A vault secret named in `env` as `var`, read for an app the hub
    /// serves itself.
    pub fn secret(&self, var: &str, vault: &crate::vault::Vault) -> Result<String> {
        let name = self
            .env
            .get(var)
            .and_then(|value| value.strip_prefix("vault:"));
        let name = name.with_context(|| format!("app `{}` names no `{var}`", self.name))?;
        vault.get(name).context(Fault::SignIn)
    }

    /// What happens when a bot calls `tool`. `destructive` is the tool's own
    /// declaration (MCP `destructiveHint`), if it made one.
    ///
    /// Paying is always refused. Then the app's own lists apply, the
    /// strictest match winning. A tool none of them mentions waits for the
    /// user if its name or its declaration says it sends something out,
    /// destroys something, or creates or writes something, and runs
    /// otherwise.
    pub fn rule(&self, tool: &str, destructive: Option<bool>) -> Rule {
        if any(PAYING, tool) || any(&self.refuse, tool) {
            Rule::Refuse
        } else if any(&self.ask, tool) {
            Rule::Ask
        } else if any(&self.allow, tool) {
            Rule::Allow
        } else if any(OUTWARD, tool) || destructive == Some(true) {
            Rule::Ask
        } else {
            Rule::Allow
        }
    }

    /// Whether the app is described well enough to be started.
    pub fn check(&self) -> Result<()> {
        let name = &self.name;
        if !valid_name(name) {
            bail!("app names are 1 to 32 of a-z, 0-9 and `-`, not `{name}`");
        }
        if self.hub {
            if name != crate::grokbot::NAME {
                bail!("the hub serves only `{}` itself", crate::grokbot::NAME);
            }
            if self.url.is_some() || !self.command.is_empty() || !self.headers.is_empty() {
                bail!("app `{name}` is served by the hub; it takes only `env`");
            }
            return Ok(());
        }
        match (&self.url, self.command.is_empty()) {
            (None, true) => bail!("app `{name}` has no command"),
            (Some(_), false) => bail!("app `{name}` has both a command and a url; give one"),
            (Some(url), true) => {
                if !encrypted_or_local(url) {
                    bail!(
                        "the url of app `{name}` is not encrypted; use https, or http only for this machine"
                    );
                }
                if !self.env.is_empty() {
                    bail!("app `{name}` has a url, which takes `headers`, not `env`");
                }
                for header in self.headers.keys() {
                    HeaderName::from_bytes(header.as_bytes())
                        .ok()
                        .with_context(|| {
                            format!("`{header}` in app `{name}` is not a header name")
                        })?;
                }
            }
            (None, false) => {
                if !self.headers.is_empty() {
                    bail!("app `{name}` has a command, which takes `env`, not `headers`");
                }
            }
        }
        if let Some(oauth) = &self.oauth {
            oauth
                .check(self)
                .with_context(|| format!("in the oauth settings of app `{name}`"))?;
        }
        Ok(())
    }

    /// What runs for the app, as people read it.
    pub fn runs(&self) -> String {
        match &self.url {
            Some(url) => url.clone(),
            None if self.hub => "the hub itself".to_owned(),
            None => self.command.join(" "),
        }
    }

    /// The vault secrets the app is started with, by name.
    pub fn secrets(&self) -> Vec<&str> {
        let env = self
            .env
            .values()
            .filter_map(|value| value.strip_prefix("vault:"));
        let headers = self
            .headers
            .values()
            .filter_map(|value| value.rsplit_once("vault:").map(|(_, name)| name));
        env.chain(headers).collect()
    }
}

/// Every app of this hub: the connectors added from the catalogue, then
/// the apps written by hand.
pub fn load(home: &Path) -> Result<Vec<App>> {
    let mut apps = crate::connectors::added(home)?;
    apps.extend(written(home)?);
    Ok(apps)
}

/// Apps written by hand into `apps.toml`.
pub fn written(home: &Path) -> Result<Vec<App>> {
    let path = home.join("apps.toml");
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
    };
    let apps = toml::from_str::<File>(&text)
        .with_context(|| format!("{} is not valid", path.display()))?
        .app;
    for app in &apps {
        app.check()?;
    }
    Ok(apps)
}

/// Why an app's server cannot be used, where the hub can tell. It is found
/// in an error's chain with [`Fault::of`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fault {
    /// The program that runs the server is not on this machine.
    NotInstalled(String),
    /// The server took too long to start or to answer.
    Slow,
    /// The server stopped.
    Exited,
    /// Nothing answered at the server's address.
    Unreachable,
    /// The service did not accept the key or the sign-in it was shown.
    Unauthorized,
    /// A key is missing, or the user has to sign in (again).
    SignIn,
    /// No browser to run a bot's browser with is on this machine.
    NoBrowser,
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotInstalled(program) => {
                write!(f, "`{program}` is not installed on this machine")
            }
            Self::Slow => f.write_str("the server did not answer in time"),
            Self::Exited => f.write_str("the server exited"),
            Self::Unreachable => f.write_str("the server could not be reached"),
            Self::Unauthorized => f.write_str("the service did not accept the key or sign-in"),
            Self::SignIn => f.write_str("the service has to be signed in to first"),
            Self::NoBrowser => f.write_str("Chrome, Edge or Chromium is not installed"),
        }
    }
}

impl std::error::Error for Fault {}

impl Fault {
    /// The fault behind `error`, if the hub recognised one.
    pub fn of(error: &anyhow::Error) -> Option<&Self> {
        error.downcast_ref()
    }

    /// Why the app called `title` does not work, in a sentence for the
    /// user. Nothing technical and nothing the server said is in it.
    pub fn sentence(title: &str, error: &anyhow::Error) -> String {
        match Self::of(error) {
            Some(Self::NotInstalled(program)) => format!(
                "{title} needs `{program}`, which is not installed on the machine Miniphant runs on."
            ),
            Some(Self::Slow) => format!("{title} did not answer in time."),
            Some(Self::Exited) => {
                format!("The program behind {title} stopped right after it was started.")
            }
            Some(Self::Unreachable) => {
                format!("{title} could not be reached. Is that machine online?")
            }
            Some(Self::Unauthorized) => {
                format!("{title} did not accept the key or sign-in it was given.")
            }
            Some(Self::SignIn) => format!("{title} has to be signed in to again."),
            Some(Self::NoBrowser) => format!(
                "{title} needs Chrome, Edge or Chromium on the machine Miniphant runs on. Install one there, or run `npx playwright install chromium`."
            ),
            None => format!("{title} did not start. The hub's log says more."),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tool {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, rename = "inputSchema")]
    pub input_schema: Value,
    /// MCP tool annotations, as the server gave them; null for none.
    #[serde(default, skip_serializing)]
    pub annotations: Value,
}

impl Tool {
    pub fn destructive(&self) -> Option<bool> {
        self.annotations.get("destructiveHint")?.as_bool()
    }
}

/// Something a service wants the user to decide before it carries out a
/// call it was asked for.
#[derive(Debug, Clone)]
pub struct Confirm {
    /// What would be done, in the service's words (Markdown).
    pub message: String,
    /// The service's question, if it has one apart from the message.
    pub question: String,
    /// The request and the field of its form that takes the choice.
    request: String,
    field: String,
    /// The choice that lets the one call happen.
    once: String,
    /// What the service wants back with the answer.
    state: Value,
}

impl Confirm {
    /// What goes back to the service with the user's decision.
    pub fn answer(&self, allow: bool) -> Answer {
        let response = match allow {
            true => json!({ "action": "accept", "content": { &self.field: &self.once } }),
            false => json!({ "action": "decline" }),
        };
        Answer {
            state: self.state.clone(),
            responses: json!({ &self.request: response }),
        }
    }
}

/// The user's decision on a [`Confirm`], as the service takes it.
#[derive(Debug, Clone)]
pub struct Answer {
    state: Value,
    responses: Value,
}

/// How a call to a tool ended.
#[derive(Debug)]
pub enum Outcome {
    /// The text of the tool's result.
    Text(String),
    /// Nothing was done yet: the service wants the user's word first. The
    /// same call with [`Confirm::answer`] carries it out or drops it.
    Confirm(Confirm),
}

/// The text of a tool's result, or its failure. An embedded resource gives
/// its text, as a file read from GitHub comes back.
fn result_text(result: &Value) -> Result<String> {
    let text = result
        .get("content")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|item| {
            let text = item
                .get("text")
                .or_else(|| item.get("resource").and_then(|r| r.get("text")));
            match text.and_then(Value::as_str) {
                Some(text) => text.to_owned(),
                None => format!(
                    "[{}]",
                    item.get("type")
                        .and_then(Value::as_str)
                        .unwrap_or("content")
                ),
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    if result.get("isError").and_then(Value::as_bool) == Some(true) {
        bail!("{text}");
    }
    Ok(text)
}

/// A server started by the hub, speaking MCP on its standard streams.
struct Local {
    // Held so the process and what it started die with the server.
    _family: Family,
    stdin: ChildStdin,
    stdout: Lines<BufReader<ChildStdout>>,
    next_id: u64,
    /// Set once the process is gone; the server must then be started again.
    exited: bool,
}

impl Local {
    async fn send(&mut self, message: Value) -> Result<()> {
        let written = self
            .stdin
            .write_all(format!("{message}\n").as_bytes())
            .await;
        if written.is_err() {
            self.exited = true;
        }
        written.context(Fault::Exited)
    }

    /// Sends a request and returns its result. Meanwhile the server may ask
    /// things of its own: pings are answered, everything else is declined,
    /// since this client offers no capabilities.
    async fn request(&mut self, method: &str, params: Value) -> Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
            .await?;
        loop {
            let Ok(Some(line)) = self.stdout.next_line().await else {
                self.exited = true;
                return Err(Fault::Exited.into());
            };
            // Servers sometimes print log lines on stdout; skip what is not JSON.
            let Ok(message) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if let Some(asked) = message.get("method").and_then(Value::as_str) {
                let Some(their_id) = message.get("id") else {
                    continue;
                };
                let reply = if asked == "ping" {
                    json!({ "jsonrpc": "2.0", "id": their_id, "result": {} })
                } else {
                    json!({ "jsonrpc": "2.0", "id": their_id,
                            "error": { "code": -32601, "message": "not supported" } })
                };
                self.send(reply).await?;
                continue;
            }
            if message.get("id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            if let Some(error) = message.get("error") {
                let text = error.get("message").and_then(Value::as_str);
                bail!("{}", text.unwrap_or("the server reported an error"));
            }
            return Ok(message.get("result").cloned().unwrap_or(Value::Null));
        }
    }

    async fn handshake(&mut self) -> Result<Vec<Tool>> {
        self.request(
            "initialize",
            json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {},
                "clientInfo": client_info(),
            }),
        )
        .await?;
        self.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))
            .await?;
        let mut tools = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let params = match &cursor {
                Some(cursor) => json!({ "cursor": cursor }),
                None => json!({}),
            };
            let page = self.request("tools/list", params).await?;
            cursor = take_page(&page, &mut tools)?;
            if cursor.is_none() {
                return Ok(tools);
            }
        }
    }
}

fn client_info() -> Value {
    json!({ "name": "miniphant", "version": env!("CARGO_PKG_VERSION") })
}

/// Adds a page of `tools/list` to `tools` and returns where the next one
/// starts, if there is one.
fn take_page(page: &Value, tools: &mut Vec<Tool>) -> Result<Option<String>> {
    let listed = page.get("tools").cloned().unwrap_or_else(|| json!([]));
    tools.extend(
        serde_json::from_value::<Vec<Tool>>(listed)
            .context("the server's tool list is malformed")?,
    );
    Ok(page
        .get("nextCursor")
        .and_then(Value::as_str)
        .filter(|cursor| !cursor.is_empty())
        .map(str::to_owned))
}

/// How a server reached over HTTP takes requests.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Era {
    /// Not spoken to yet.
    Unknown,
    /// Each request by itself, with who asks inside it (2026-07-28).
    Stateless,
    /// After an `initialize` handshake, in the session it may have named.
    Session { version: String, id: Option<String> },
}

/// A request the server turned down with an HTTP status.
#[derive(Debug)]
struct Refusal {
    status: u16,
    /// The JSON-RPC error in the body, if there was one.
    code: Option<i64>,
    message: Option<String>,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.message {
            Some(message) => f.write_str(message),
            None => write!(f, "the server answered with HTTP status {}", self.status),
        }
    }
}

impl std::error::Error for Refusal {}

/// A header value for a name or an argument: as it is where that is plain,
/// visible ASCII, and otherwise in the Base64 form MCP defines for it.
fn mirrored(value: &str) -> String {
    let plain = !value.is_empty()
        && value.bytes().all(|b| (0x20..0x7f).contains(&b))
        && value.trim() == value
        && !(value.starts_with("=?base64?") && value.ends_with("?="));
    match plain {
        true => value.to_owned(),
        false => format!("=?base64?{}?=", STANDARD.encode(value)),
    }
}

/// Whether `name` can be the last part of an `Mcp-Param-` header.
fn header_token(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}

/// The arguments a tool wants repeated as headers (`x-mcp-header` in its
/// input schema): the header's name and where the argument is found. An
/// error if the schema asks for it in a way MCP does not allow; such a
/// tool is not offered.
fn param_headers(schema: &Value) -> Result<Vec<(String, Vec<String>)>> {
    fn walk(
        schema: &Value,
        path: &mut Vec<String>,
        found: &mut Vec<(String, Vec<String>)>,
    ) -> Result<()> {
        let Some(properties) = schema.get("properties").and_then(Value::as_object) else {
            return Ok(());
        };
        for (name, property) in properties {
            path.push(name.clone());
            if let Some(header) = property.get("x-mcp-header") {
                let header = header
                    .as_str()
                    .filter(|h| header_token(h))
                    .context("a header name is not valid")?;
                let kind = property.get("type").and_then(Value::as_str);
                if !matches!(kind, Some("string" | "integer" | "boolean")) {
                    bail!("only text, whole numbers and yes/no can be sent as headers");
                }
                if found
                    .iter()
                    .any(|(known, _)| known.eq_ignore_ascii_case(header))
                {
                    bail!("two arguments share one header");
                }
                found.push((header.to_owned(), path.clone()));
            }
            walk(property, path, found)?;
            path.pop();
        }
        Ok(())
    }
    let mut found = Vec::new();
    walk(schema, &mut Vec::new(), &mut found)?;
    Ok(found)
}

/// A server that speaks MCP over HTTP.
struct Remote {
    http: reqwest::Client,
    url: String,
    /// Sent with every request: the app's headers, secrets filled in.
    headers: HeaderMap,
    /// The app, when the hub keeps a sign-in for it; the access token is
    /// then asked for with every request, so a renewed one is used at once.
    signed_in: Option<App>,
    vault: Vault,
    /// The app's choice for a question of the service's own, if it has one.
    confirm: Option<String>,
    era: Era,
    next_id: u64,
    /// Access tokens sent so far, which must not come back out.
    sent: Vec<String>,
}

impl Remote {
    fn capabilities(&self) -> Value {
        match self.confirm {
            Some(_) => json!({ "elicitation": { "form": {} } }),
            None => json!({}),
        }
    }

    /// One POST to the server and the JSON-RPC message it answers with;
    /// nothing for a notification.
    async fn post(
        &mut self,
        message: &Value,
        name: Option<&str>,
        extra: &[(String, String)],
    ) -> Result<Option<Value>> {
        let method = message["method"].as_str().unwrap_or_default();
        let mut request = self
            .http
            .post(&self.url)
            .headers(self.headers.clone())
            .header(CONTENT_TYPE, "application/json")
            .header(ACCEPT, "application/json, text/event-stream");
        match &self.era {
            Era::Session { version, id } => {
                if method != "initialize" {
                    request = request.header("MCP-Protocol-Version", version);
                }
                if let Some(id) = id {
                    request = request.header("Mcp-Session-Id", id);
                }
            }
            Era::Unknown | Era::Stateless => {
                request = request
                    .header("MCP-Protocol-Version", STATELESS_VERSION)
                    .header("Mcp-Method", method);
                if let Some(name) = name {
                    request = request.header("Mcp-Name", mirrored(name));
                }
                for (header, value) in extra {
                    request = request.header(format!("Mcp-Param-{header}"), mirrored(value));
                }
            }
        }
        if let Some(app) = &self.signed_in {
            let token = oauth::bearer(&self.http, &self.vault, app).await?;
            let mut value = HeaderValue::from_str(&format!("Bearer {token}"))
                .ok()
                .context("the stored sign-in cannot be sent")?;
            value.set_sensitive(true);
            request = request.header(AUTHORIZATION, value);
            if !self.sent.contains(&token) {
                self.sent.push(token);
            }
        }
        let mut response = request
            .body(message.to_string())
            .send()
            .await
            .map_err(|e| {
                anyhow::Error::new(Fault::Unreachable).context(e.without_url().to_string())
            })?;
        let status = response.status();
        let session = response
            .headers()
            .get("Mcp-Session-Id")
            .and_then(|id| id.to_str().ok())
            .map(str::to_owned);
        let stream = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|kind| kind.to_str().ok())
            .is_some_and(|kind| kind.starts_with("text/event-stream"));
        if status.as_u16() == 401 {
            return Err(Fault::Unauthorized.into());
        }
        if status.as_u16() == 202 || message.get("id").is_none() && status.is_success() {
            return Ok(None);
        }
        let wanted = message.get("id").and_then(Value::as_u64);
        let mut body: Vec<u8> = Vec::new();
        let mut answer = None;
        while let Some(chunk) = response.chunk().await.context(Fault::Unreachable)? {
            body.extend_from_slice(&chunk);
            if body.len() > MAX_RESPONSE_BYTES {
                bail!("the server's answer is too large");
            }
            // An event stream may stay open after the answer.
            if stream && status.is_success() {
                answer = answer_in_events(&body, wanted);
                if answer.is_some() {
                    break;
                }
            }
        }
        if !status.is_success() {
            let error = serde_json::from_slice::<Value>(&body)
                .ok()
                .and_then(|body| body.get("error").cloned());
            let field = |name: &str| error.as_ref().and_then(|e| e.get(name).cloned());
            return Err(Refusal {
                status: status.as_u16(),
                code: field("code").and_then(|code| code.as_i64()),
                message: field("message").and_then(|m| m.as_str().map(str::to_owned)),
            }
            .into());
        }
        if method == "initialize"
            && let Era::Session { id, .. } = &mut self.era
        {
            *id = session;
        }
        let answer = match stream {
            true => answer.context("the server closed its answer before giving one")?,
            false => serde_json::from_slice(&body).context("the server's answer is not JSON")?,
        };
        Ok(Some(answer))
    }

    /// The `initialize` handshake of the revisions before 2026-07-28.
    async fn open_session(&mut self) -> Result<()> {
        self.era = Era::Session {
            version: PROTOCOL_VERSION.to_owned(),
            id: None,
        };
        let id = self.next_id;
        self.next_id += 1;
        let hello = json!({
            "jsonrpc": "2.0", "id": id, "method": "initialize",
            "params": {
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {},
                "clientInfo": client_info(),
            },
        });
        let answer = self
            .post(&hello, None, &[])
            .await?
            .context("the server did not answer")?;
        if let Some(error) = answer.get("error") {
            let text = error.get("message").and_then(Value::as_str);
            bail!("{}", text.unwrap_or("the server reported an error"));
        }
        if let Some(agreed) = answer["result"]["protocolVersion"].as_str()
            && let Era::Session { version, .. } = &mut self.era
        {
            *version = agreed.to_owned();
        }
        let ready = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        self.post(&ready, None, &[]).await?;
        Ok(())
    }

    /// Sends a request and returns its result.
    async fn request(
        &mut self,
        method: &str,
        mut params: Value,
        name: Option<&str>,
        extra: &[(String, String)],
    ) -> Result<Value> {
        // A session the server has forgotten is opened once more.
        for attempt in 0..2 {
            let id = self.next_id;
            self.next_id += 1;
            if !matches!(self.era, Era::Session { .. }) {
                params["_meta"] = json!({
                    "io.modelcontextprotocol/protocolVersion": STATELESS_VERSION,
                    "io.modelcontextprotocol/clientInfo": client_info(),
                    "io.modelcontextprotocol/clientCapabilities": self.capabilities(),
                });
            }
            let message = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
            let answer = match self.post(&message, name, extra).await {
                Ok(answer) => answer.context("the server did not answer")?,
                Err(e) => {
                    let Some(refusal) = e.downcast_ref::<Refusal>() else {
                        return Err(e);
                    };
                    let modern = matches!(
                        refusal.code,
                        Some(HEADER_MISMATCH | MISSING_CAPABILITY | UNSUPPORTED_VERSION)
                    );
                    let again = match &self.era {
                        // A server of the revisions before answers a
                        // request outside a session with an error of its
                        // own; one of this revision says what is wrong in
                        // words this revision defines.
                        Era::Unknown => matches!(refusal.status, 400 | 404 | 405) && !modern,
                        Era::Session { id, .. } => refusal.status == 404 && id.is_some(),
                        Era::Stateless => false,
                    };
                    if attempt == 0 && again {
                        if let Some(object) = params.as_object_mut() {
                            object.remove("_meta");
                        }
                        self.open_session().await?;
                        continue;
                    }
                    return Err(e);
                }
            };
            if self.era == Era::Unknown {
                self.era = Era::Stateless;
            }
            if let Some(error) = answer.get("error") {
                if error["code"].as_i64() == Some(MISSING_CAPABILITY) {
                    bail!(
                        "the service wants the user to confirm this itself, which Miniphant cannot arrange for this app"
                    );
                }
                let text = error.get("message").and_then(Value::as_str);
                bail!("{}", text.unwrap_or("the server reported an error"));
            }
            return Ok(answer.get("result").cloned().unwrap_or(Value::Null));
        }
        bail!("the server keeps forgetting its session")
    }

    async fn list(&mut self) -> Result<Vec<Tool>> {
        let mut tools = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let params = match &cursor {
                Some(cursor) => json!({ "cursor": cursor }),
                None => json!({}),
            };
            let page = self.request("tools/list", params, None, &[]).await?;
            cursor = take_page(&page, &mut tools)?;
            if cursor.is_none() {
                break;
            }
        }
        // A tool whose schema asks for headers it may not ask for is not
        // offered, as MCP wants; the others are.
        tools.retain(|tool| match param_headers(&tool.input_schema) {
            Ok(_) => true,
            Err(e) => {
                eprintln!("mphd: leaving out the tool `{}`: {e:#}", tool.name);
                false
            }
        });
        Ok(tools)
    }

    async fn call(
        &mut self,
        tool: &Tool,
        arguments: &Value,
        answer: Option<&Answer>,
    ) -> Result<Outcome> {
        let mut params = json!({ "name": tool.name, "arguments": arguments });
        if let Some(answer) = answer {
            params["requestState"] = answer.state.clone();
            params["inputResponses"] = answer.responses.clone();
        }
        let extra: Vec<(String, String)> = param_headers(&tool.input_schema)?
            .into_iter()
            .filter_map(|(header, path)| {
                let value = path.iter().try_fold(arguments, |at, key| at.get(key))?;
                let text = match value {
                    Value::String(text) => text.clone(),
                    Value::Bool(_) | Value::Number(_) => value.to_string(),
                    _ => return None,
                };
                Some((header, text))
            })
            .collect();
        let result = self
            .request("tools/call", params, Some(&tool.name), &extra)
            .await?;
        if result["resultType"] != "input_required" {
            return result_text(&result).map(Outcome::Text);
        }
        self.question(&result).map(Outcome::Confirm)
    }

    /// What the service asks before it acts, if it is the one thing the
    /// hub knows how to put to the user: allow this call, or not.
    fn question(&self, result: &Value) -> Result<Confirm> {
        let unknown = "the service asked something Miniphant cannot put to the user";
        let once = self.confirm.clone().context(unknown)?;
        let requests = result["inputRequests"]
            .as_object()
            .filter(|r| r.len() == 1)
            .context(unknown)?;
        let (request, asked) = requests.iter().next().context(unknown)?;
        let params = &asked["params"];
        if asked["method"] != "elicitation/create"
            || !matches!(params["mode"].as_str(), None | Some("form"))
        {
            bail!(unknown);
        }
        let fields = params["requestedSchema"]["properties"]
            .as_object()
            .filter(|f| f.len() == 1)
            .context(unknown)?;
        let (field, schema) = fields.iter().next().context(unknown)?;
        let offered = schema["enum"].as_array().context(unknown)?;
        if !offered.iter().any(|choice| choice.as_str() == Some(&once)) {
            bail!(unknown);
        }
        Ok(Confirm {
            message: params["message"].as_str().unwrap_or_default().to_owned(),
            question: schema["title"].as_str().unwrap_or_default().to_owned(),
            request: request.clone(),
            field: field.clone(),
            once,
            state: result["requestState"].clone(),
        })
    }
}

/// The answer to the request `wanted` among the events received so far.
fn answer_in_events(body: &[u8], wanted: Option<u64>) -> Option<Value> {
    let text = String::from_utf8_lossy(body).replace("\r\n", "\n");
    // Only events that are complete: each ends in an empty line.
    let (whole, _) = text.rsplit_once("\n\n")?;
    whole.split("\n\n").find_map(|event| {
        let data: Vec<&str> = event
            .lines()
            .filter_map(|line| line.strip_prefix("data:"))
            .map(|data| data.strip_prefix(' ').unwrap_or(data))
            .collect();
        let message: Value = serde_json::from_str(&data.join("\n")).ok()?;
        let answers = message.get("result").is_some() || message.get("error").is_some();
        (answers && message.get("id").and_then(Value::as_u64) == wanted).then_some(message)
    })
}

/// `text` with every one of `secrets` taken out.
fn without(text: &str, secrets: &[String]) -> String {
    let mut clean = text.to_owned();
    // Anything shorter would also be found where it is no secret.
    for secret in secrets.iter().filter(|secret| secret.len() >= 4) {
        if clean.contains(secret.as_str()) {
            clean = clean.replace(secret.as_str(), HIDDEN);
        }
    }
    clean
}

/// `error` without any of `secrets` in its words. A fault the hub
/// recognised stays recognisable; the rest of the words are the server's
/// and may repeat what it was handed.
fn cleaned(error: anyhow::Error, secrets: &[String]) -> anyhow::Error {
    match Fault::of(&error).cloned() {
        Some(fault) => fault.into(),
        None => anyhow::anyhow!("{}", without(&format!("{error:#}"), secrets)),
    }
}

// One per app; boxing either side saves nothing worth an allocation.
#[allow(clippy::large_enum_variant)]
enum Transport {
    Local(Local),
    Remote(Remote),
}

/// An app's MCP server and the connection to it.
pub struct Server {
    transport: Transport,
    pub tools: Vec<Tool>,
    /// What the server was handed and must not hand on.
    secrets: Vec<String>,
    /// When what it was started with runs out and it has to be started
    /// again: a sign-in handed to a command. Seconds since the Unix epoch.
    stale_at: Option<i64>,
}

impl Server {
    /// Starts the app's server, or reaches it, with what the vault holds
    /// for it, and asks it for its tools.
    pub async fn start(app: &App, vault: &Vault, http: &reqwest::Client) -> Result<Self> {
        let mut secrets = Vec::new();
        let started = Self::open(app, vault, http, &mut secrets).await;
        match started {
            Ok((transport, tools, stale_at)) => Ok(Self {
                transport,
                tools,
                secrets,
                stale_at,
            }),
            Err(e) => Err(cleaned(e, &secrets)),
        }
    }

    /// Does the work of [`start`](Self::start), noting in `secrets` what
    /// the server is handed.
    async fn open(
        app: &App,
        vault: &Vault,
        http: &reqwest::Client,
        secrets: &mut Vec<String>,
    ) -> Result<(Transport, Vec<Tool>, Option<i64>)> {
        let mut held = |name: &str| -> Result<String> {
            let secret = vault.get(name).context(Fault::SignIn)?;
            secrets.push(secret.clone());
            Ok(secret)
        };
        let Some(url) = &app.url else {
            let mut command = Command::new(&app.command[0]);
            if let Some(dir) = &app.cwd {
                command.current_dir(dir);
            }
            command
                .args(&app.command[1..])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::inherit());
            for (key, value) in &app.env {
                match value.strip_prefix("vault:") {
                    Some(secret) => command.env(key, held(secret)?),
                    None => command.env(key, value),
                };
            }
            let mut stale_at = None;
            if let Some(variable) = app.oauth.as_ref().and_then(|oauth| oauth.env.as_ref()) {
                let token = oauth::bearer(http, vault, app).await?;
                stale_at = oauth::expires_at(vault, &app.name);
                command.env(variable, &token);
                secrets.push(token);
            }
            let mut family = Family::spawn(&mut command).map_err(|e| match e.kind() {
                ErrorKind::NotFound => {
                    anyhow::Error::new(Fault::NotInstalled(app.command[0].clone()))
                }
                _ => anyhow::Error::new(e).context(format!("cannot start `{}`", app.command[0])),
            })?;
            let stdin = family
                .child
                .stdin
                .take()
                .context("the server has no stdin")?;
            let stdout = family
                .child
                .stdout
                .take()
                .context("the server has no stdout")?;
            let mut local = Local {
                _family: family,
                stdin,
                stdout: BufReader::new(stdout).lines(),
                next_id: 1,
                exited: false,
            };
            let tools = timeout(START_TIMEOUT, local.handshake())
                .await
                .map_err(|_| Fault::Slow)??;
            return Ok((Transport::Local(local), tools, stale_at));
        };
        let mut headers = HeaderMap::new();
        for (key, value) in &app.headers {
            let value = match value.rsplit_once("vault:") {
                Some((before, name)) => format!("{before}{}", held(name)?),
                None => value.clone(),
            };
            let mut value = HeaderValue::from_str(&value)
                .ok()
                .with_context(|| format!("the value of the header `{key}` cannot be sent"))?;
            value.set_sensitive(true);
            headers.insert(HeaderName::from_bytes(key.as_bytes())?, value);
        }
        let mut remote = Remote {
            http: http.clone(),
            url: url.clone(),
            headers,
            signed_in: app.oauth.is_some().then(|| app.clone()),
            vault: vault.clone(),
            confirm: app.confirm.clone(),
            era: Era::Unknown,
            next_id: 1,
            sent: Vec::new(),
        };
        let listed = timeout(REMOTE_START_TIMEOUT, remote.list()).await;
        // What was sent to sign in must not come back in an error either.
        secrets.extend(remote.sent.iter().cloned());
        let tools = listed.map_err(|_| Fault::Slow)??;
        Ok((Transport::Remote(remote), tools, None))
    }

    /// Whether the server has to be started again before it is used: its
    /// process is gone, or what it was started with has run out.
    pub fn spent(&self, now: i64) -> bool {
        let exited = matches!(&self.transport, Transport::Local(local) if local.exited);
        exited || self.stale_at.is_some_and(|at| at <= now)
    }

    /// `text` without anything the server was handed in confidence. A
    /// server that repeats its key in a result or an error does not get it
    /// to a bot or a device that way.
    pub fn scrub(&self, text: &str) -> String {
        let sent = match &self.transport {
            Transport::Remote(remote) => remote.sent.as_slice(),
            Transport::Local(_) => &[],
        };
        without(&without(text, &self.secrets), sent)
    }

    /// Calls a tool. `answer` is the user's decision on what the service
    /// asked when the same call was made before.
    pub async fn call(
        &mut self,
        tool: &str,
        arguments: &Value,
        answer: Option<&Answer>,
    ) -> Result<Outcome> {
        let called = match &mut self.transport {
            Transport::Local(local) => {
                let params = json!({ "name": tool, "arguments": arguments });
                timeout(CALL_TIMEOUT, local.request("tools/call", params))
                    .await
                    .map_err(|_| anyhow::Error::new(Fault::Slow))
                    .flatten()
                    .and_then(|result| result_text(&result))
                    .map(Outcome::Text)
            }
            Transport::Remote(remote) => {
                let known = self
                    .tools
                    .iter()
                    .find(|known| known.name == tool)
                    .with_context(|| format!("there is no tool `{tool}`"))?;
                timeout(CALL_TIMEOUT, remote.call(known, arguments, answer))
                    .await
                    .map_err(|_| anyhow::Error::new(Fault::Slow))
                    .flatten()
            }
        };
        match called {
            Ok(Outcome::Text(text)) => Ok(Outcome::Text(self.scrub(&text))),
            Ok(Outcome::Confirm(mut confirm)) => {
                confirm.message = self.scrub(&confirm.message);
                confirm.question = self.scrub(&confirm.question);
                Ok(Outcome::Confirm(confirm))
            }
            Err(e) => {
                let sent = match &self.transport {
                    Transport::Remote(remote) => remote.sent.as_slice(),
                    Transport::Local(_) => &[],
                };
                Err(cleaned(cleaned(e, &self.secrets), sent))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(allow: &[&str], ask: &[&str], refuse: &[&str]) -> App {
        let list = |items: &[&str]| items.iter().map(|s| (*s).to_owned()).collect();
        App {
            name: "mail".into(),
            command: vec!["server".into()],
            allow: list(allow),
            ask: list(ask),
            refuse: list(refuse),
            ..App::default()
        }
    }

    #[test]
    fn a_result_keeps_the_text_of_an_embedded_resource() {
        let result = serde_json::json!({"content": [
            {"type": "text", "text": "downloaded README.md"},
            {"type": "resource", "resource": {"uri": "repo://o/r/contents/README.md", "mimeType": "text/plain", "text": "# Hello"}},
            {"type": "image", "data": "AAAA", "mimeType": "image/png"},
        ]});
        assert_eq!(
            result_text(&result).unwrap(),
            "downloaded README.md\n# Hello\n[image]"
        );
    }

    #[test]
    fn patterns_match_whole_names_with_wildcards() {
        assert!(matches("send_mail", "send_mail"));
        assert!(matches("SEND_*", "send_mail"));
        assert!(matches("*delete*", "bulk_delete_all"));
        assert!(matches("*_draft", "create_draft"));
        assert!(matches("a*b*c", "a-b-b-c"));
        assert!(!matches("send", "send_mail"));
        assert!(!matches("send_*", "resend_mail"));
        assert!(!matches("*_draft", "draft_list"));
        assert!(!matches("a*b*c", "a-c-b"));
    }

    #[test]
    fn outward_creating_and_destructive_tools_wait_for_the_user_by_default() {
        let plain = app(&[], &[], &[]);
        assert_eq!(plain.rule("list_messages", None), Rule::Allow);
        assert_eq!(plain.rule("get_file", Some(false)), Rule::Allow);
        for tool in [
            "create_draft",
            "Add_label",
            "new_page",
            "insert_row",
            "upload_file",
            "file_write",
            "batch_write_cells",
            "send_mail",
            "share_file",
            "post_message",
            "delete_event",
            "removeLabel",
        ] {
            assert_eq!(plain.rule(tool, None), Rule::Ask, "{tool}");
        }
        assert_eq!(plain.rule("archive_thread", Some(true)), Rule::Ask);
        for tool in ["list_drafts", "readdress", "renew", "overwrite_check"] {
            assert_eq!(plain.rule(tool, None), Rule::Allow, "{tool}");
        }
        let tuned = app(&["create_*"], &[], &[]);
        assert_eq!(tuned.rule("create_draft", None), Rule::Allow);
    }

    #[test]
    fn app_lists_override_defaults_and_the_strictest_wins() {
        let tuned = app(
            &["send_read_receipt", "archive_*"],
            &["archive_*"],
            &["empty_trash"],
        );
        assert_eq!(tuned.rule("send_read_receipt", None), Rule::Allow);
        assert_eq!(tuned.rule("send_mail", None), Rule::Ask);
        assert_eq!(tuned.rule("archive_thread", None), Rule::Ask);
        assert_eq!(tuned.rule("empty_trash", None), Rule::Refuse);
    }

    #[test]
    fn paying_is_refused_whatever_the_app_allows() {
        let generous = app(&["*"], &[], &[]);
        for tool in [
            "pay_invoice",
            "create_purchase",
            "buy_now",
            "transfer_funds",
        ] {
            assert_eq!(generous.rule(tool, None), Rule::Refuse, "{tool}");
        }
        assert_eq!(generous.rule("delete_everything", Some(true)), Rule::Allow);
    }
}
