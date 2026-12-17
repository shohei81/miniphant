//! Client side of the Agent Client Protocol: JSON-RPC, one message per
//! line, on the standard streams of a harness. The hub speaks it to any
//! harness the same way, so a bot does not depend on one.
//!
//! <https://agentclientprotocol.com>

use std::io::ErrorKind;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use mphant_protocol::ProblemKind;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{ChildStdin, ChildStdout, Command};
use tokio::time::timeout;

use crate::family::Family;
use crate::problem::{self, Cause};

const PROTOCOL_VERSION: u64 = 1;
/// JSON-RPC's "method not found".
const METHOD_NOT_FOUND: i64 = -32601;
/// How much of the end of a harness's error output explains its failure.
const SAID_BYTES: u64 = 4096;
const SAID_LINES: usize = 6;

/// How long the agent has to answer before the hub gives up on it.
#[derive(Clone, Copy, Debug)]
pub struct Timeouts {
    /// For `initialize`.
    pub start: Duration,
    /// For opening a session (new, resumed or loaded).
    pub open: Duration,
    /// For changing a session's mode, which the agent answers at once.
    pub mode: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            // A harness may have to be downloaded on first use.
            start: Duration::from_secs(180),
            open: Duration::from_secs(60),
            mode: Duration::from_secs(15),
        }
    }
}

#[cfg(debug_assertions)]
impl Timeouts {
    /// The defaults, each overridden in milliseconds by
    /// `MPHANTD_ACP_START_MS`, `MPHANTD_ACP_OPEN_MS` or `MPHANTD_ACP_MODE_MS`
    /// so tests can wait them out quickly. Release builds always use the
    /// defaults.
    pub fn from_env() -> Self {
        let read = |name: &str, default: Duration| match std::env::var(name) {
            Ok(ms) => Duration::from_millis(
                ms.parse()
                    .unwrap_or_else(|_| panic!("{name} is not a number of milliseconds: {ms:?}")),
            ),
            Err(_) => default,
        };
        let default = Self::default();
        Self {
            start: read("MPHANTD_ACP_START_MS", default.start),
            open: read("MPHANTD_ACP_OPEN_MS", default.open),
            mode: read("MPHANTD_ACP_MODE_MS", default.mode),
        }
    }
}

/// What the agent sent.
pub enum Incoming {
    /// A `session/update` notification's `update`.
    Update(Value),
    /// The agent asks whether it may run a tool call. Answer with
    /// [`Agent::permit`].
    Permission { id: Value, params: Value },
    /// The agent asks whether it may act in a form (`elicitation/create`)
    /// rather than a permission request, as omp does for its own `write`
    /// and `edit`. Answer with [`Agent::approve`].
    Approval { id: Value, form: Form },
    /// The answer to the request with this id.
    Reply { id: u64, result: Result<Value> },
    /// Something this client has no use for.
    Other,
}

pub struct Agent {
    /// Killed, with what it started, when the agent is dropped.
    _family: Family,
    stdin: ChildStdin,
    lines: Lines<BufReader<ChildStdout>>,
    next_id: u64,
    can_load: bool,
    can_resume: bool,
    /// Where the harness's error output goes.
    log: PathBuf,
    open_timeout: Duration,
    mode_timeout: Duration,
}

impl Agent {
    /// Starts the harness and agrees on the protocol, giving the agent
    /// `timeouts` to answer. Its error output goes to `log`. With `forms`
    /// the agent is told it may ask in a form (ACP's unstable
    /// `elicitation`), which only an approval may use.
    pub async fn start_within(
        command: &[String],
        cwd: &Path,
        env: &[(&str, &str)],
        log: &Path,
        forms: bool,
        timeouts: Timeouts,
    ) -> Result<Self> {
        let (program, args) = command.split_first().context("the engine has no command")?;
        let log_path = log;
        // What a harness prints may quote the conversation.
        let log = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(log)
            .with_context(|| format!("cannot write {}", log.display()))?;
        let mut child = Command::new(program);
        child
            .args(args)
            .current_dir(cwd)
            .envs(env.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(log);
        // A missing directory fails the same way as a missing program.
        if !cwd.is_dir() {
            bail!("the working directory {} does not exist", cwd.display());
        }
        let mut family = Family::spawn(&mut child).map_err(|e| {
            let missing = matches!(e.kind(), ErrorKind::NotFound | ErrorKind::PermissionDenied);
            let error = anyhow::Error::new(e).context(format!("cannot run `{program}`"));
            match missing {
                true => error.context(Cause(ProblemKind::NotInstalled)),
                false => error,
            }
        })?;
        let stdin = family.child.stdin.take().expect("stdin is piped");
        let stdout = family.child.stdout.take().expect("stdout is piped");
        let mut agent = Self {
            _family: family,
            stdin,
            lines: BufReader::new(stdout).lines(),
            next_id: 0,
            can_load: false,
            can_resume: false,
            log: log_path.to_owned(),
            open_timeout: timeouts.open,
            mode_timeout: timeouts.mode,
        };
        // The hub offers the agent neither its files nor a terminal: a
        // harness has its own, and the hub's are not the bot's to use.
        let mut hello = json!({
            "protocolVersion": PROTOCOL_VERSION,
            "clientCapabilities": {
                "fs": { "readTextFile": false, "writeTextFile": false },
                "terminal": false,
            },
            "clientInfo": {
                "name": "miniphant",
                "title": "Miniphant",
                "version": env!("CARGO_PKG_VERSION"),
            },
        });
        if forms {
            hello["clientCapabilities"]["elicitation"] = json!({ "form": {} });
        }
        let reply = match timeout(timeouts.start, agent.request("initialize", hello)).await {
            Ok(Ok(reply)) => reply,
            Ok(Err(e)) => {
                let e = e.context(format!("`{program}` did not start as an ACP agent"));
                return Err(explained(e, log_path));
            }
            Err(_) => {
                let e = anyhow!(
                    "`{program}` did not start within {}",
                    spoken(timeouts.start)
                );
                return Err(timed_out(e, log_path));
            }
        };
        if reply["protocolVersion"].as_u64() != Some(PROTOCOL_VERSION) {
            bail!("`{program}` speaks another version of ACP");
        }
        let able = &reply["agentCapabilities"];
        agent.can_load = able["loadSession"].as_bool() == Some(true);
        agent.can_resume = able["sessionCapabilities"]["resume"].is_object();
        Ok(agent)
    }

    async fn write(&mut self, message: Value) -> Result<()> {
        let mut line = message.to_string();
        line.push('\n');
        self.stdin
            .write_all(line.as_bytes())
            .await
            .context("the agent closed its input")?;
        self.stdin.flush().await?;
        Ok(())
    }

    /// Sends a request without waiting; its [`Incoming::Reply`] carries
    /// the returned id.
    pub async fn send(&mut self, method: &str, params: Value) -> Result<u64> {
        self.next_id += 1;
        let id = self.next_id;
        self.write(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .await?;
        Ok(id)
    }

    pub async fn notify(&mut self, method: &str, params: Value) -> Result<()> {
        self.write(json!({"jsonrpc": "2.0", "method": method, "params": params}))
            .await
    }

    /// The next message. Safe to abandon while it waits.
    pub async fn read(&mut self) -> Result<Incoming> {
        loop {
            let line = self.lines.next_line().await?.context("the agent exited")?;
            // Some harnesses print other things on the same stream.
            let Ok(mut message) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            let id = message["id"].take();
            let Some(method) = message["method"].as_str() else {
                let Some(id) = id.as_u64() else { continue };
                let result = match message.get("error").filter(|e| !e.is_null()) {
                    Some(error) => Err(reported(error)),
                    None => Ok(message["result"].take()),
                };
                return Ok(Incoming::Reply { id, result });
            };
            return Ok(match (method, id.is_null()) {
                ("session/update", true) => Incoming::Update(message["params"]["update"].take()),
                ("session/request_permission", false) => Incoming::Permission {
                    id,
                    params: message["params"].take(),
                },
                ("elicitation/create", false) => match Form::approval(&message["params"]) {
                    Some(form) => Incoming::Approval { id, form },
                    // The hub has nowhere to show any other form.
                    None => {
                        let declined = json!({"action": "decline"});
                        self.write(json!({"jsonrpc": "2.0", "id": id, "result": declined}))
                            .await?;
                        Incoming::Other
                    }
                },
                (_, true) => Incoming::Other,
                (_, false) => {
                    let error = json!({"code": METHOD_NOT_FOUND, "message": "not supported"});
                    self.write(json!({"jsonrpc": "2.0", "id": id, "error": error}))
                        .await?;
                    Incoming::Other
                }
            });
        }
    }

    /// Sends a request and waits for its answer, ignoring what else the
    /// agent says and refusing what it asks meanwhile.
    async fn request(&mut self, method: &str, params: Value) -> Result<Value> {
        let sent = self.send(method, params).await?;
        loop {
            match self.read().await? {
                Incoming::Reply { id, result } if id == sent => return result,
                Incoming::Permission { id, .. } => self.permit(&id, None).await?,
                Incoming::Approval { id, form } => self.approve(&id, &form, None).await?,
                _ => {}
            }
        }
    }

    /// Answers a permission request with one of its options, or with
    /// "cancelled" when there is none.
    pub async fn permit(&mut self, id: &Value, option: Option<&str>) -> Result<()> {
        let outcome = match option {
            Some(option) => json!({"outcome": "selected", "optionId": option}),
            None => json!({"outcome": "cancelled"}),
        };
        self.write(json!({"jsonrpc": "2.0", "id": id, "result": {"outcome": outcome}}))
            .await
    }

    /// Answers an approval form: allowed or denied this once, or cancelled
    /// when `allow` is `None`.
    pub async fn approve(&mut self, id: &Value, form: &Form, allow: Option<bool>) -> Result<()> {
        let result = form.answer(allow);
        self.write(json!({"jsonrpc": "2.0", "id": id, "result": result}))
            .await
    }

    /// Continues the conversation `saved` if the agent can, otherwise
    /// starts a new one, with the MCP servers `servers` and the agent's own
    /// options `meta` (ACP `_meta`) either way. Returns the session id and
    /// whether it is new.
    ///
    /// A conversation the agent cannot continue for a reason that is not
    /// the conversation's own (signing in, the network, the account or
    /// provider) is not started over: the error, with its kind, is
    /// returned, and `saved` may be continued once that is put right.
    pub async fn open(
        &mut self,
        saved: Option<&str>,
        cwd: &Path,
        servers: &Value,
        meta: Option<&Value>,
    ) -> Result<(String, bool)> {
        let cwd = cwd.to_str().context("the working directory is not UTF-8")?;
        let method = match saved {
            // Resuming is preferred: loading replays the whole conversation.
            Some(_) if self.can_resume => Some("session/resume"),
            Some(_) if self.can_load => Some("session/load"),
            _ => None,
        };
        if let (Some(method), Some(saved)) = (method, saved) {
            let mut params = json!({"sessionId": saved, "cwd": cwd, "mcpServers": servers});
            if let Some(meta) = meta {
                params["_meta"] = meta.clone();
            }
            match timeout(self.open_timeout, self.request(method, params)).await {
                Ok(Ok(_)) => return Ok((saved.to_owned(), false)),
                Ok(Err(e)) => {
                    let e = explained(e, &self.log);
                    if beyond_the_session(problem::Trouble::of(&e).kind) {
                        return Err(e.context("the harness did not continue its session"));
                    }
                    // The harness may have forgotten it; start over below.
                    eprintln!("mphd: could not continue session {saved}: {e:#}");
                }
                Err(_) => {
                    let e = anyhow!(
                        "the harness did not continue its session within {}",
                        spoken(self.open_timeout)
                    );
                    return Err(timed_out(e, &self.log));
                }
            }
        }
        let mut params = json!({"cwd": cwd, "mcpServers": servers});
        if let Some(meta) = meta {
            params["_meta"] = meta.clone();
        }
        let reply = match timeout(self.open_timeout, self.request("session/new", params)).await {
            Ok(Ok(reply)) => reply,
            // A harness that needs signing in says so here. That is between
            // the user and the harness; the hub never sees those credentials.
            Ok(Err(e)) => {
                let e = e.context("the harness did not open a session");
                return Err(explained(e, &self.log));
            }
            Err(_) => {
                let e = anyhow!(
                    "the harness did not open a session within {}",
                    spoken(self.open_timeout)
                );
                return Err(timed_out(e, &self.log));
            }
        };
        let id = reply["sessionId"]
            .as_str()
            .context("the agent opened a session without an id")?;
        Ok((id.to_owned(), true))
    }

    /// Puts the session in the mode `mode` (`session/set_mode`). An agent
    /// that refuses it, or does not have it, fails here.
    pub async fn set_mode(&mut self, session: &str, mode: &str) -> Result<()> {
        let params = json!({"sessionId": session, "modeId": mode});
        match timeout(self.mode_timeout, self.request("session/set_mode", params)).await {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(e)) => Err(explained(e, &self.log)),
            Err(_) => {
                let e = anyhow!(
                    "the harness did not change its mode within {}",
                    spoken(self.mode_timeout)
                );
                Err(timed_out(e, &self.log))
            }
        }
    }
}

/// `wait` as a person would say it: whole seconds, or minutes when even.
fn spoken(wait: Duration) -> String {
    let secs = wait.as_secs().max(1);
    if secs.is_multiple_of(60) {
        let minutes = secs / 60;
        format!("{minutes} minute{}", if minutes == 1 { "" } else { "s" })
    } else {
        format!("{secs} second{}", if secs == 1 { "" } else { "s" })
    }
}

/// Whether a failure of this kind to continue a session would fail a new
/// one as well, so that starting over would only lose the conversation.
fn beyond_the_session(kind: ProblemKind) -> bool {
    matches!(
        kind,
        ProblemKind::SignIn
            | ProblemKind::KeyMissing
            | ProblemKind::KeyRefused
            | ProblemKind::Quota
            | ProblemKind::RateLimited
            | ProblemKind::Network
            | ProblemKind::Unavailable
    )
}

/// The last lines a harness printed to its error output `log`, if any: a
/// harness that cannot start usually says why there (not signed in, a
/// download that failed, a bad flag).
fn said(log: &Path) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(log).ok()?;
    let len = file.metadata().ok()?.len();
    let start = len.saturating_sub(SAID_BYTES);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let mut lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    // The first line may have been cut by the window.
    if start > 0 && !lines.is_empty() {
        lines.remove(0);
    }
    lines.retain(|line| !line.trim().is_empty());
    let kept = &lines[lines.len().saturating_sub(SAID_LINES)..];
    // The error is shown and kept; a harness may print a key or token.
    (!kept.is_empty()).then(|| problem::redact(&kept.join("\n"), None))
}

/// `error` with what the harness printed to `log` attached, and marked
/// with the kind of problem those words name unless it already has one.
fn explained(error: anyhow::Error, log: &Path) -> anyhow::Error {
    let Some(said) = said(log) else {
        return error;
    };
    let marked = error.downcast_ref::<Cause>().is_some();
    let error = error.context(format!("it said:\n{said}"));
    match problem::of_agent(None, &said).filter(|_| !marked) {
        Some(kind) => error.context(Cause(kind)),
        None => error,
    }
}

/// [`explained`] for an agent that did not answer in time: unless what it
/// printed names a cause, the harness is taken to be unavailable.
fn timed_out(error: anyhow::Error, log: &Path) -> anyhow::Error {
    let error = explained(error, log);
    if error.downcast_ref::<Cause>().is_some() {
        return error;
    }
    error.context(Cause(ProblemKind::Unavailable))
}

/// The session mode a `session/update` says the agent is in now, from a
/// `current_mode_update` or a change of its `mode` config option.
pub fn mode_of(update: &Value) -> Option<&str> {
    match update["sessionUpdate"].as_str()? {
        "current_mode_update" => update["currentModeId"].as_str(),
        "config_option_update" => update["configOptions"]
            .as_array()?
            .iter()
            .find(|option| option["id"] == "mode" || option["category"] == "mode")?["currentValue"]
            .as_str(),
        _ => None,
    }
}

/// The status of the step a `tool_call` or `tool_call_update` reports.
/// OpenCode 1.19.6 and Grok Build 2.0.21 report a command that exits
/// non-zero as `completed`, with the exit code only in `rawOutput`: such a
/// step is `failed`. A missing, null, zero or non-numeric code changes
/// nothing.
pub fn step_status(update: &Value) -> Option<&str> {
    let status = update["status"].as_str()?;
    let output = &update["rawOutput"];
    // Grok Build's `{"type": "Bash", "exit_code": 1, …}` (its other tools'
    // results may carry an `exit_code` of their own, such as a search that
    // found nothing); OpenCode's `{"output": …, "metadata": {"exit": 1, …}}`.
    let code = match output["type"].as_str() {
        Some("Bash") => output["exit_code"].as_i64(),
        _ => output["metadata"]["exit"].as_i64(),
    };
    match code {
        Some(code) if status == "completed" && code != 0 => Some("failed"),
        _ => Some(status),
    }
}

/// An error the agent answered a request with, marked with its kind where
/// the agent's code or words give one.
fn reported(error: &Value) -> anyhow::Error {
    let message = error["message"]
        .as_str()
        .unwrap_or("the agent reported an error");
    let failure = match error["data"].as_str().filter(|data| !data.is_empty()) {
        Some(data) => anyhow!("{message}: {data}"),
        None => anyhow!("{message}"),
    };
    match problem::of_agent(error["code"].as_i64(), message) {
        Some(kind) => failure.context(Cause(kind)),
        None => failure,
    }
}

/// Picks the option that allows or rejects once, or failing that for good.
pub fn option(params: &Value, allow: bool) -> Option<&str> {
    let kinds = if allow {
        ["allow_once", "allow_always"]
    } else {
        ["reject_once", "reject_always"]
    };
    let options = params["options"].as_array()?;
    kinds.iter().find_map(|kind| {
        options
            .iter()
            .find(|o| o["kind"].as_str() == Some(kind))
            .and_then(|o| o["optionId"].as_str())
    })
}

/// The answers an approval form must offer. omp 19.4.11 asks with
/// "Approve", "Approve `<tool>` for this session" and "Deny"; the hub picks
/// only the first or the last, so the user is asked every time.
const APPROVE: &str = "Approve";
const DENY: &str = "Deny";

/// A form (`elicitation/create`) asking the user to approve an action: one
/// field, a choice with [`APPROVE`] and [`DENY`] among its answers.
pub struct Form {
    /// What it asks to do, from the first line of the form's message
    /// (omp: "Allow tool: write").
    pub title: String,
    /// The rest of the message: what the action is given.
    pub detail: String,
    field: String,
}

impl Form {
    /// The approval `params` ask for, if that is what they ask for.
    fn approval(params: &Value) -> Option<Self> {
        if params.get("mode").is_some_and(|mode| mode != "form") {
            return None;
        }
        let mut fields = params["requestedSchema"]["properties"].as_object()?.iter();
        let (Some((field, choice)), None) = (fields.next(), fields.next()) else {
            return None;
        };
        let answers = choice["enum"].as_array()?;
        let offered = |answer: &str| answers.iter().any(|a| a == answer);
        if !offered(APPROVE) || !offered(DENY) {
            return None;
        }
        let message = params["message"].as_str().unwrap_or_default();
        let (first, rest) = message.split_once('\n').unwrap_or((message, ""));
        let first = first.strip_prefix("Allow tool: ").unwrap_or(first).trim();
        Some(Self {
            title: if first.is_empty() {
                "Use a tool"
            } else {
                first
            }
            .to_owned(),
            detail: rest.trim().to_owned(),
            field: field.clone(),
        })
    }

    /// The result that allows or denies once, or cancels with `None`.
    fn answer(&self, allow: Option<bool>) -> Value {
        let Some(allow) = allow else {
            return json!({"action": "cancel"});
        };
        let mut content = serde_json::Map::new();
        let answer = if allow { APPROVE } else { DENY };
        content.insert(self.field.clone(), answer.into());
        json!({"action": "accept", "content": content})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_narrowest_matching_option_is_chosen() {
        let params = json!({"options": [
            {"optionId": "always", "kind": "allow_always"},
            {"optionId": "once", "kind": "allow_once"},
            {"optionId": "never", "kind": "reject_always"},
        ]});
        assert_eq!(option(&params, true), Some("once"));
        assert_eq!(option(&params, false), Some("never"));
        assert_eq!(option(&json!({"options": []}), true), None);
    }

    #[test]
    fn only_a_form_choosing_approve_or_deny_is_an_approval() {
        // As omp 19.4.11 asks before its `write` tool.
        let asked = json!({"mode": "form", "sessionId": "s", "message": "Allow tool: write\nPath: hello.txt\nContent:\nhi",
            "requestedSchema": {"type": "object", "properties": {"value": {"type": "string",
                "enum": ["Approve", "Approve write for this session", "Deny"]}}, "required": ["value"]}});
        let form = Form::approval(&asked).unwrap();
        assert_eq!(form.title, "write");
        assert_eq!(form.detail, "Path: hello.txt\nContent:\nhi");
        assert_eq!(
            form.answer(Some(true)),
            json!({"action": "accept", "content": {"value": "Approve"}})
        );
        assert_eq!(
            form.answer(Some(false)),
            json!({"action": "accept", "content": {"value": "Deny"}})
        );
        assert_eq!(form.answer(None), json!({"action": "cancel"}));

        // A question for the user, a second field, a link: not approvals.
        let question = json!({"mode": "form", "message": "Which colour?", "requestedSchema": {
            "type": "object", "properties": {"value": {"type": "string", "enum": ["Red", "Blue"]}}}});
        assert!(Form::approval(&question).is_none());
        let mut two = asked.clone();
        two["requestedSchema"]["properties"]["why"] = json!({"type": "string"});
        assert!(Form::approval(&two).is_none());
        let mut link = asked.clone();
        link["mode"] = json!("url");
        assert!(Form::approval(&link).is_none());
    }

    fn scratch(test: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("mphantd-acp-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn start(dir: &Path, script: &str) -> impl Future<Output = Result<Agent>> {
        start_within(dir, script, Timeouts::default())
    }

    fn start_within(
        dir: &Path,
        script: &str,
        timeouts: Timeouts,
    ) -> impl Future<Output = Result<Agent>> {
        let command = vec!["sh".to_owned(), "-c".to_owned(), script.to_owned()];
        let (dir, log) = (dir.to_owned(), dir.join("agent.log"));
        async move { Agent::start_within(&command, &dir, &[], &log, false, timeouts).await }
    }

    /// Short enough for a test.
    const SOON: Timeouts = Timeouts {
        start: Duration::from_secs(1),
        open: Duration::from_secs(1),
        mode: Duration::from_secs(1),
    };
    /// An agent that reads a request and never answers it, for far longer
    /// than [`SOON`].
    const SILENT: &str = "read line; sleep 30";

    #[test]
    fn only_the_last_lines_printed_are_kept() {
        let dir = scratch("said");
        let log = dir.join("log");
        assert_eq!(said(&log), None);
        std::fs::write(&log, "\n  \n").unwrap();
        assert_eq!(said(&log), None);
        let many: String = (1..=10).map(|n| format!("line {n}\n\n")).collect();
        std::fs::write(&log, &many).unwrap();
        assert_eq!(
            said(&log).unwrap(),
            "line 5\nline 6\nline 7\nline 8\nline 9\nline 10"
        );
        // A long log is read from its end; a line the window cuts is dropped.
        let long = format!("{}\ncut short\nlast\n", "x".repeat(10_000));
        std::fs::write(&log, long).unwrap();
        assert_eq!(said(&log).unwrap(), "cut short\nlast");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn a_harness_that_exits_at_start_says_why() {
        let dir = scratch("exits");
        let error = start(
            &dir,
            "echo starting >&2; echo 'Error: not logged in. Run `x login`.' >&2; exit 1",
        )
        .await
        .err()
        .unwrap();
        let text = format!("{error:#}");
        assert!(text.contains("did not start as an ACP agent"), "{text}");
        assert!(text.contains("starting\nError: not logged in"), "{text}");
        assert_eq!(problem::Trouble::of(&error).kind, ProblemKind::SignIn);

        // Nothing printed: the error is as before, its kind unknown.
        let error = start(&dir, "exit 1").await.err().unwrap();
        assert!(!format!("{error:#}").contains("it said"), "{error:#}");
        assert_eq!(problem::Trouble::of(&error).kind, ProblemKind::Unknown);

        // Words that name no kind are still shown.
        let error = start(&dir, "echo 'unknown flag --acp' >&2; exit 2")
            .await
            .err()
            .unwrap();
        assert!(
            format!("{error:#}").contains("unknown flag --acp"),
            "{error:#}"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn a_kind_the_agent_reported_is_kept() {
        // Answers `initialize` with ACP's auth_required while printing
        // network trouble: the agent's own code wins.
        let dir = scratch("kept");
        let script = r#"read line; echo 'connection reset' >&2; echo '{"jsonrpc":"2.0","id":1,"error":{"code":-32000,"message":"Authentication required"}}'; sleep 1"#;
        let error = start(&dir, script).await.err().unwrap();
        assert!(
            format!("{error:#}").contains("connection reset"),
            "{error:#}"
        );
        assert_eq!(problem::Trouble::of(&error).kind, ProblemKind::SignIn);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// A fake agent that starts (advertising resume when `resume`), then
    /// runs `then` for its later requests.
    fn opening(resume: bool, then: &str) -> String {
        let able = if resume {
            r#"{"sessionCapabilities":{"resume":{}}}"#
        } else {
            "{}"
        };
        able_to(able, then)
    }

    /// A fake agent that starts with the capabilities `able`, then runs
    /// `then` for its later requests.
    fn able_to(able: &str, then: &str) -> String {
        format!(
            r#"read line; echo '{{"jsonrpc":"2.0","id":1,"result":{{"protocolVersion":1,"agentCapabilities":{able}}}}}'; {then}"#
        )
    }

    async fn open(dir: &Path, script: &str, saved: Option<&str>) -> Result<(String, bool)> {
        open_within(dir, script, saved, Timeouts::default()).await
    }

    async fn open_within(
        dir: &Path,
        script: &str,
        saved: Option<&str>,
        timeouts: Timeouts,
    ) -> Result<(String, bool)> {
        let mut agent = start_within(dir, script, timeouts).await?;
        agent.open(saved, dir, &json!([]), None).await
    }

    const LOADS: &str = r#"{"loadSession":true}"#;

    #[test]
    fn waits_are_spoken_plainly() {
        assert_eq!(spoken(Duration::from_secs(1)), "1 second");
        assert_eq!(spoken(Duration::from_millis(200)), "1 second");
        assert_eq!(spoken(Duration::from_secs(90)), "90 seconds");
        assert_eq!(spoken(Duration::from_secs(60)), "1 minute");
        assert_eq!(spoken(Duration::from_secs(180)), "3 minutes");
    }

    #[tokio::test]
    async fn an_agent_that_does_not_answer_in_time_says_why() {
        let dir = scratch("timeouts");
        let began = std::time::Instant::now();
        let error = start_within(&dir, &format!("echo 'downloading' >&2; {SILENT}"), SOON)
            .await
            .err()
            .unwrap();
        let text = format!("{error:#}");
        assert!(text.contains("did not start within 1 second"), "{text}");
        assert!(text.contains("downloading"), "{text}");
        // Words that name no cause: the harness is unavailable.
        assert_eq!(problem::Trouble::of(&error).kind, ProblemKind::Unavailable);

        // Words that name a cause keep it.
        let error = start_within(&dir, &format!("echo 'not logged in' >&2; {SILENT}"), SOON)
            .await
            .err()
            .unwrap();
        assert_eq!(problem::Trouble::of(&error).kind, ProblemKind::SignIn);

        // A new session.
        let script = opening(false, &format!("echo 'fetching models' >&2; {SILENT}"));
        let error = open_within(&dir, &script, None, SOON).await.err().unwrap();
        let text = format!("{error:#}");
        assert!(
            text.contains("did not open a session within 1 second"),
            "{text}"
        );
        assert!(text.contains("fetching models"), "{text}");
        assert_eq!(problem::Trouble::of(&error).kind, ProblemKind::Unavailable);
        let script = opening(false, &format!("echo 'not logged in' >&2; {SILENT}"));
        let error = open_within(&dir, &script, None, SOON).await.err().unwrap();
        assert_eq!(problem::Trouble::of(&error).kind, ProblemKind::SignIn);

        // Resuming or loading one: the saved session is not started over.
        for able in [r#"{"sessionCapabilities":{"resume":{}}}"#, LOADS] {
            let script = able_to(able, SILENT);
            let error = open_within(&dir, &script, Some("old"), SOON)
                .await
                .err()
                .unwrap();
            let text = format!("{error:#}");
            assert!(
                text.contains("did not continue its session within 1 second"),
                "{text}"
            );
            assert_eq!(problem::Trouble::of(&error).kind, ProblemKind::Unavailable);
        }

        // Changing the mode of an open session.
        let opened = r#"read line; echo '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"s"}}'"#;
        let script = opening(false, &format!("{opened}; echo 'thinking' >&2; {SILENT}"));
        let mut agent = start_within(&dir, &script, SOON).await.unwrap();
        let (session, _) = agent.open(None, &dir, &json!([]), None).await.unwrap();
        let error = agent.set_mode(&session, "plan").await.err().unwrap();
        let text = format!("{error:#}");
        assert!(
            text.contains("did not change its mode within 1 second"),
            "{text}"
        );
        assert!(text.contains("thinking"), "{text}");
        assert_eq!(problem::Trouble::of(&error).kind, ProblemKind::Unavailable);
        let script = opening(
            false,
            &format!("{opened}; echo 'not logged in' >&2; {SILENT}"),
        );
        let mut agent = start_within(&dir, &script, SOON).await.unwrap();
        let (session, _) = agent.open(None, &dir, &json!([]), None).await.unwrap();
        let error = agent.set_mode(&session, "plan").await.err().unwrap();
        assert_eq!(problem::Trouble::of(&error).kind, ProblemKind::SignIn);
        // Every wait above ended at its timeout, not the agent's silence.
        assert!(
            began.elapsed() < Duration::from_secs(20),
            "{:?}",
            began.elapsed()
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn a_session_not_continued_for_want_of_sign_in_or_network_is_kept() {
        let dir = scratch("resume-kind");
        // Would open "fresh" if asked; it must not be.
        let fresh =
            r#"read line; echo '{"jsonrpc":"2.0","id":3,"result":{"sessionId":"fresh"}}'; sleep 1"#;
        for (able, said, kind) in [
            (
                r#"{"sessionCapabilities":{"resume":{}}}"#,
                "Error: not logged in",
                ProblemKind::SignIn,
            ),
            (
                LOADS,
                "connection refused by api.example.com",
                ProblemKind::Network,
            ),
        ] {
            let script = able_to(
                able,
                &format!(
                    "read line; echo '{said}' >&2; {}; {fresh}",
                    REFUSED.replace("ID", "2")
                ),
            );
            let error = open(&dir, &script, Some("old")).await.err().unwrap();
            let text = format!("{error:#}");
            assert!(text.contains("did not continue its session"), "{text}");
            assert!(text.contains(said), "{text}");
            assert_eq!(problem::Trouble::of(&error).kind, kind);
        }

        // A kind the agent reported is kept as well.
        let script = opening(
            true,
            &format!(
                r#"read line; echo '{{"jsonrpc":"2.0","id":2,"error":{{"code":-32000,"message":"Authentication required"}}}}'; {fresh}"#
            ),
        );
        let error = open(&dir, &script, Some("old")).await.err().unwrap();
        assert_eq!(problem::Trouble::of(&error).kind, ProblemKind::SignIn);

        // Loading that fails for no named reason starts over, as resuming does.
        let script = able_to(
            LOADS,
            &format!("read line; {}; {fresh}", REFUSED.replace("ID", "2")),
        );
        let opened = open(&dir, &script, Some("old")).await.unwrap();
        assert_eq!(opened, ("fresh".to_owned(), true));
        std::fs::remove_dir_all(dir).unwrap();
    }

    const REFUSED: &str =
        r#"echo '{"jsonrpc":"2.0","id":ID,"error":{"code":-32603,"message":"Internal error"}}'"#;

    #[tokio::test]
    async fn a_session_that_fails_to_open_says_why() {
        let dir = scratch("open");
        let script = opening(
            false,
            &format!(
                "read line; echo 'fetching models' >&2; echo 'Error: please log in again' >&2; {}; sleep 1",
                REFUSED.replace("ID", "2")
            ),
        );
        let error = open(&dir, &script, None).await.err().unwrap();
        let text = format!("{error:#}");
        assert!(text.contains("did not open a session"), "{text}");
        assert!(
            text.contains("fetching models\nError: please log in again"),
            "{text}"
        );
        assert_eq!(problem::Trouble::of(&error).kind, ProblemKind::SignIn);

        // Network words name the network.
        let script = opening(
            false,
            &format!(
                "read line; echo 'connection refused by api.example.com' >&2; {}; sleep 1",
                REFUSED.replace("ID", "2")
            ),
        );
        let error = open(&dir, &script, None).await.err().unwrap();
        assert!(
            format!("{error:#}").contains("connection refused"),
            "{error:#}"
        );
        assert_eq!(problem::Trouble::of(&error).kind, ProblemKind::Network);

        // Nothing printed: no quote, kind unknown.
        let script = opening(
            false,
            &format!("read line; {}; sleep 1", REFUSED.replace("ID", "2")),
        );
        let error = open(&dir, &script, None).await.err().unwrap();
        assert!(!format!("{error:#}").contains("it said"), "{error:#}");
        assert_eq!(problem::Trouble::of(&error).kind, ProblemKind::Unknown);

        // An agent that exits instead of answering.
        let script = opening(
            false,
            "read line; echo 'fatal: token expired, sign in' >&2; exit 1",
        );
        let error = open(&dir, &script, None).await.err().unwrap();
        assert!(format!("{error:#}").contains("token expired"), "{error:#}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn a_kind_the_agent_reported_on_opening_is_kept() {
        let dir = scratch("open-kept");
        let script = opening(
            false,
            r#"read line; echo 'connection reset by peer' >&2; echo '{"jsonrpc":"2.0","id":2,"error":{"code":-32000,"message":"Authentication required"}}'; sleep 1"#,
        );
        let error = open(&dir, &script, None).await.err().unwrap();
        assert!(
            format!("{error:#}").contains("connection reset"),
            "{error:#}"
        );
        assert_eq!(problem::Trouble::of(&error).kind, ProblemKind::SignIn);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn what_the_harness_printed_is_redacted_and_cut() {
        let dir = scratch("open-long");
        // Far more than the window, ending in a key and a bearer token.
        let script = opening(
            false,
            &format!(
                "read line; i=0; while [ $i -lt 2000 ]; do echo \"noise line $i\" >&2; i=$((i+1)); done; \
                 echo 'api_key=sk-ant-abcdefghijklmnop0123456789' >&2; \
                 echo 'Authorization: Bearer abcdef0123456789xyz' >&2; {}; sleep 1",
                REFUSED.replace("ID", "2")
            ),
        );
        let error = open(&dir, &script, None).await.err().unwrap();
        let text = format!("{error:#}");
        assert!(
            !text.contains("sk-ant-abcdefghijklmnop0123456789"),
            "{text}"
        );
        assert!(!text.contains("abcdef0123456789xyz"), "{text}");
        assert!(text.contains("noise line 1999"), "{text}");
        assert!(!text.contains("noise line 1994"), "{text}");
        let said = text.split("it said:\n").nth(1).unwrap();
        assert!(said.lines().count() <= SAID_LINES, "{text}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn a_session_that_cannot_be_resumed_is_started_over() {
        let dir = scratch("resume");
        let script = opening(
            true,
            &format!(
                r#"read line; echo 'session gone' >&2; {}; read line; echo '{{"jsonrpc":"2.0","id":3,"result":{{"sessionId":"fresh"}}}}'; sleep 1"#,
                REFUSED.replace("ID", "2")
            ),
        );
        let opened = open(&dir, &script, Some("old")).await.unwrap();
        assert_eq!(opened, ("fresh".to_owned(), true));

        // Both fail: the new session's failure quotes the agent.
        let script = opening(
            true,
            &format!(
                "read line; {}; read line; echo 'not authenticated' >&2; {}; sleep 1",
                REFUSED.replace("ID", "2"),
                REFUSED.replace("ID", "3")
            ),
        );
        let error = open(&dir, &script, Some("old")).await.err().unwrap();
        assert!(
            format!("{error:#}").contains("not authenticated"),
            "{error:#}"
        );
        assert_eq!(problem::Trouble::of(&error).kind, ProblemKind::SignIn);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_mode_is_read_from_either_kind_of_update() {
        let current = json!({"sessionUpdate": "current_mode_update", "currentModeId": "auto"});
        assert_eq!(mode_of(&current), Some("auto"));
        let options = json!({"sessionUpdate": "config_option_update", "configOptions": [
            {"id": "model", "category": "model", "currentValue": "gpt"},
            {"id": "mode", "category": "mode", "currentValue": "agent"},
        ]});
        assert_eq!(mode_of(&options), Some("agent"));
        let text = json!({"sessionUpdate": "agent_message_chunk", "currentModeId": "x"});
        assert_eq!(mode_of(&text), None);
    }

    #[test]
    fn a_completed_step_that_exited_non_zero_failed() {
        // As Grok Build 2.0.21 reports `ls no-such-file`.
        let grok = |code: Value| {
            json!({"sessionUpdate": "tool_call", "toolCallId": "c", "kind": "execute",
                "status": "completed", "rawOutput": {"type": "Bash", "output": [108, 115],
                "output_for_prompt": "ls: no-such-file: No such file or directory\n",
                "exit_code": code, "command": "ls no-such-file"}})
        };
        // As OpenCode 1.19.6 does.
        let opencode = |code: Value| {
            json!({"sessionUpdate": "tool_call_update", "toolCallId": "c", "status": "completed",
                "rawOutput": {"output": "ls: no-such-file\n",
                "metadata": {"output": "ls: no-such-file\n", "exit": code, "truncated": false}}})
        };
        for update in [grok(json!(1)), opencode(json!(1)), opencode(json!(-1))] {
            assert_eq!(step_status(&update), Some("failed"), "{update}");
        }
        for code in [json!(0), json!(null), json!("1"), json!(true)] {
            assert_eq!(step_status(&grok(code.clone())), Some("completed"));
            assert_eq!(step_status(&opencode(code)), Some("completed"));
        }
        let mut grep = grok(json!(1));
        grep["rawOutput"]["type"] = json!("Grep");
        assert_eq!(step_status(&grep), Some("completed"));
        let mut missing = opencode(json!(1));
        missing["rawOutput"] = json!({"output": "fine"});
        assert_eq!(step_status(&missing), Some("completed"));
        missing.as_object_mut().unwrap().remove("rawOutput");
        assert_eq!(step_status(&missing), Some("completed"));

        // A step still running, or one already failed, is left as it is.
        let mut running = grok(json!(1));
        running["status"] = json!("in_progress");
        assert_eq!(step_status(&running), Some("in_progress"));
        let mut failed = opencode(json!(0));
        failed["status"] = json!("failed");
        assert_eq!(step_status(&failed), Some("failed"));
        running.as_object_mut().unwrap().remove("status");
        assert_eq!(step_status(&running), None);
    }
}
