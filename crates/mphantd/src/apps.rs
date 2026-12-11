//! Apps: third-party services that bots use through MCP servers run by the
//! hub. The bot asks the hub to call a tool; the hub holds the credentials,
//! decides whether the user has to approve the call first, and makes it.
//!
//! Apps are configured in `<home>/apps.toml`:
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
//! ```

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{ChildStdin, ChildStdout, Command};
use tokio::time::timeout;

use crate::bots::valid_name;
use crate::family::Family;
use crate::vault::Vault;

/// A server may have to be downloaded on first use.
const START_TIMEOUT: Duration = Duration::from_secs(180);
const CALL_TIMEOUT: Duration = Duration::from_secs(300);
/// The MCP revision this client speaks.
const PROTOCOL_VERSION: &str = "2025-06-18";

/// Tool names that move money. Those calls are never made for a bot.
const PAYING: &[&str] = &["*pay*", "*purchase*", "*buy*", "*checkout*", "*transfer*"];
/// Tool names that send something out or destroy something. Those calls
/// wait for the user unless the app's configuration says otherwise.
const OUTWARD: &[&str] = &[
    "*send*",
    "*share*",
    "*post*",
    "*publish*",
    "*delete*",
    "*remove*",
];

#[derive(Default, Deserialize)]
struct File {
    #[serde(default)]
    app: Vec<App>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct App {
    pub name: String,
    /// Program and arguments of the MCP server, speaking MCP on stdio.
    pub command: Vec<String>,
    /// Environment of the server. A value `vault:<name>` is replaced by
    /// that secret.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub allow: Vec<String>,
    #[serde(default)]
    pub ask: Vec<String>,
    #[serde(default)]
    pub refuse: Vec<String>,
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
    /// What happens when a bot calls `tool`. `destructive` is the tool's own
    /// declaration (MCP `destructiveHint`), if it made one.
    ///
    /// Paying is always refused. Then the app's own lists apply, the
    /// strictest match winning. A tool none of them mentions waits for the
    /// user if its name or its declaration says it sends something out or
    /// destroys something, and runs otherwise.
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
}

pub fn load(home: &Path) -> Result<Vec<App>> {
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
        if !valid_name(&app.name) {
            bail!(
                "app names are 1 to 32 of a-z, 0-9 and `-`, not `{}`",
                app.name
            );
        }
        if app.command.is_empty() {
            bail!("app `{}` has no command", app.name);
        }
    }
    Ok(apps)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tool {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, rename = "inputSchema")]
    pub input_schema: Value,
    #[serde(default, skip_serializing)]
    annotations: Annotations,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Annotations {
    #[serde(default, rename = "destructiveHint")]
    destructive: Option<bool>,
}

impl Tool {
    pub fn destructive(&self) -> Option<bool> {
        self.annotations.destructive
    }
}

/// A running MCP server and the connection to it.
pub struct Server {
    // Held so the process and what it started die with the server.
    _family: Family,
    stdin: ChildStdin,
    stdout: Lines<BufReader<ChildStdout>>,
    next_id: u64,
    /// Set once the process is gone; the server must then be started again.
    pub exited: bool,
    pub tools: Vec<Tool>,
}

impl Server {
    /// Starts the app's server, with secrets from the vault in its
    /// environment, and asks it for its tools.
    pub async fn start(app: &App, vault: &Vault) -> Result<Self> {
        let mut command = Command::new(&app.command[0]);
        command
            .args(&app.command[1..])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        for (key, value) in &app.env {
            match value.strip_prefix("vault:") {
                Some(secret) => command.env(key, vault.get(secret)?),
                None => command.env(key, value),
            };
        }
        let mut family = Family::spawn(&mut command)
            .with_context(|| format!("cannot start `{}`", app.command[0]))?;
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
        let mut server = Self {
            _family: family,
            stdin,
            stdout: BufReader::new(stdout).lines(),
            next_id: 1,
            exited: false,
            tools: Vec::new(),
        };
        timeout(START_TIMEOUT, server.handshake())
            .await
            .context("the server did not start in time")??;
        Ok(server)
    }

    async fn send(&mut self, message: Value) -> Result<()> {
        let written = self
            .stdin
            .write_all(format!("{message}\n").as_bytes())
            .await;
        if written.is_err() {
            self.exited = true;
        }
        written.context("the server closed its input")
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
                bail!("the server exited");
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

    async fn handshake(&mut self) -> Result<()> {
        self.request(
            "initialize",
            json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {},
                "clientInfo": { "name": "miniphant", "version": env!("CARGO_PKG_VERSION") },
            }),
        )
        .await?;
        self.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))
            .await?;
        let mut cursor: Option<String> = None;
        loop {
            let params = match &cursor {
                Some(cursor) => json!({ "cursor": cursor }),
                None => json!({}),
            };
            let page = self.request("tools/list", params).await?;
            let tools = page.get("tools").cloned().unwrap_or_else(|| json!([]));
            self.tools.extend(
                serde_json::from_value::<Vec<Tool>>(tools)
                    .context("the server's tool list is malformed")?,
            );
            cursor = page
                .get("nextCursor")
                .and_then(Value::as_str)
                .map(str::to_owned);
            if cursor.is_none() {
                return Ok(());
            }
        }
    }

    /// Calls a tool and returns the text of its result.
    pub async fn call(&mut self, tool: &str, arguments: Value) -> Result<String> {
        let params = json!({ "name": tool, "arguments": arguments });
        let result = timeout(CALL_TIMEOUT, self.request("tools/call", params))
            .await
            .context("the app did not answer in time")??;
        let text = result
            .get("content")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|item| match item.get("text").and_then(Value::as_str) {
                Some(text) => text.to_owned(),
                None => format!(
                    "[{}]",
                    item.get("type")
                        .and_then(Value::as_str)
                        .unwrap_or("content")
                ),
            })
            .collect::<Vec<_>>()
            .join("\n");
        if result.get("isError").and_then(Value::as_bool) == Some(true) {
            bail!("{text}");
        }
        Ok(text)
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
            env: BTreeMap::new(),
            allow: list(allow),
            ask: list(ask),
            refuse: list(refuse),
        }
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
    fn outward_and_destructive_tools_wait_for_the_user_by_default() {
        let plain = app(&[], &[], &[]);
        assert_eq!(plain.rule("list_messages", None), Rule::Allow);
        assert_eq!(plain.rule("create_draft", Some(false)), Rule::Allow);
        for tool in [
            "send_mail",
            "share_file",
            "post_message",
            "delete_event",
            "removeLabel",
        ] {
            assert_eq!(plain.rule(tool, None), Rule::Ask, "{tool}");
        }
        assert_eq!(plain.rule("archive_thread", Some(true)), Rule::Ask);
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
