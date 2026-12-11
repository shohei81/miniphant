//! Client side of the Agent Client Protocol: JSON-RPC, one message per
//! line, on the standard streams of a harness. The hub speaks it to any
//! harness the same way, so a bot does not depend on one.
//!
//! <https://agentclientprotocol.com>

use std::io::ErrorKind;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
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

/// A harness may have to be downloaded on first use.
const START_TIMEOUT: Duration = Duration::from_secs(180);
const OPEN_TIMEOUT: Duration = Duration::from_secs(60);
const PROTOCOL_VERSION: u64 = 1;
/// JSON-RPC's "method not found".
const METHOD_NOT_FOUND: i64 = -32601;

/// What the agent sent.
pub enum Incoming {
    /// A `session/update` notification's `update`.
    Update(Value),
    /// The agent asks whether it may run a tool call. Answer with
    /// [`Agent::permit`].
    Permission { id: Value, params: Value },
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
}

impl Agent {
    /// Starts the harness and agrees on the protocol. Its error output
    /// goes to `log`.
    pub async fn start(
        command: &[String],
        cwd: &Path,
        env: &[(&str, &str)],
        log: &Path,
    ) -> Result<Self> {
        let (program, args) = command.split_first().context("the engine has no command")?;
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
        };
        // The hub offers the agent neither its files nor a terminal: a
        // harness has its own, and the hub's are not the bot's to use.
        let hello = json!({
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
        let reply = timeout(START_TIMEOUT, agent.request("initialize", hello))
            .await
            .with_context(|| format!("`{program}` did not start in time"))?
            .with_context(|| format!("`{program}` did not start as an ACP agent"))?;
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

    /// Continues the conversation `saved` if the agent can, otherwise
    /// starts a new one, with the MCP servers `servers` and the agent's own
    /// options `meta` (ACP `_meta`) either way. Returns the session id and
    /// whether it is new.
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
            match timeout(OPEN_TIMEOUT, self.request(method, params)).await {
                Ok(Ok(_)) => return Ok((saved.to_owned(), false)),
                // The harness may have forgotten it; start over below.
                Ok(Err(e)) => eprintln!("mphd: could not continue session {saved}: {e:#}"),
                Err(_) => bail!("the agent did not open its session in time"),
            }
        }
        let mut params = json!({"cwd": cwd, "mcpServers": servers});
        if let Some(meta) = meta {
            params["_meta"] = meta.clone();
        }
        let reply = timeout(OPEN_TIMEOUT, self.request("session/new", params))
            .await
            .context("the agent did not open a session in time")?
            // A harness that needs signing in says so here. That is between
            // the user and the harness; the hub never sees those credentials.
            .context("the harness did not open a session")?;
        let id = reply["sessionId"]
            .as_str()
            .context("the agent opened a session without an id")?;
        Ok((id.to_owned(), true))
    }

    /// Puts the session in the mode `mode` (`session/set_mode`). An agent
    /// that refuses it, or does not have it, fails here.
    pub async fn set_mode(&mut self, session: &str, mode: &str) -> Result<()> {
        let params = json!({"sessionId": session, "modeId": mode});
        timeout(OPEN_TIMEOUT, self.request("session/set_mode", params))
            .await
            .context("the agent did not change its mode in time")??;
        Ok(())
    }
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
}
