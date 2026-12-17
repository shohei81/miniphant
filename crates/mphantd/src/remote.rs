//! Remote agents (#72): an engine the vendor runs, with the agent's session
//! kept there. The hub sends the user's message and shows what the session
//! streams back. The one known by name is OpenAI's Agents API (beta), as
//! documented at <https://developers.openai.com/api/docs/guides/agents-api>
//! (read 2026-12-17):
//!
//! - Every request carries the API key as a bearer token and the header
//!   `OpenAI-Beta: agents=v1`.
//! - A new conversation is `POST /agents/sessions` with `agent_id` (a saved
//!   agent) or `agent` (`model`, `tools`), `environment`, the first `input`
//!   and `stream: true`; the events come back as server-sent events, the
//!   first `agent.session.created` with the session's id, which the hub
//!   keeps in the bot's `session` file.
//! - A later message is `POST /agents/sessions/{id}/events` with an
//!   `agent.session.input.message`, sent once the hub follows
//!   `GET /agents/sessions/{id}/events?stream=true`, which does not replay
//!   what it missed. The session continues after the hub restarts; one the
//!   vendor no longer has (`404`) is replaced by a new one, told the
//!   conversation so far.
//! - Words arrive as `agent.session.turn.output_text.delta` (and `.done`),
//!   steps as `agent.session.turn.item.added` / `.done`, and the root turn
//!   (`turn.subagent_id` null) ends in `agent.session.turn.completed`,
//!   `.failed` or `.cancelled`. Stopping sends `agent.session.input.cancel`.
//! - `agent.session.requires_action` lists what the session waits for in
//!   `session.required_actions`: a `function_call` the hub runs as the
//!   bot's own tool and answers with `agent.session.input.tool_result`; an
//!   `mcp_approval_request` the hub puts to the user and answers with
//!   `agent.session.input.mcp_approval_request_result`. Computer-use
//!   approvals (a browser's sign-in or a new origin) are declined: the hub
//!   gives no remote agent a screen. An environment to connect cannot be
//!   given, and ends the turn.
//!
//! What the managed harness does in an environment (commands, file changes,
//! network access) is not handed back for approval: with `review` left at
//! `none` it "executes directly". So the hub opens every session without an
//! environment. A bot made from a model gets the hub's tools as functions
//! and nothing else, and asks before acting as a provider bot does. A saved
//! agent (`agent_id`) keeps the tools it was saved with, since giving it
//! the hub's would replace them, and its own MCP tools ask only where their
//! approval rules say so: that bot counts as acting without asking.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use mphant_protocol::ProblemKind;
use serde_json::{Value, json};
use tokio::time::{sleep, timeout};

use crate::bots::{self, Definition, Engine};
use crate::chat::{FLUSH, Reply};
use crate::problem::{self, Kind, Trouble, failure};
use crate::provider::{for_model, title};
use crate::{Denied, Hub, Verdict};

const BETA: (&str, &str) = ("OpenAI-Beta", "agents=v1");
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
/// How long the session may send nothing before the turn is given up. The
/// agent may work for a while between events.
const SILENCE: Duration = Duration::from_secs(600);
/// Characters of a refusal kept for the details.
const MAX_ERROR_CHARS: usize = 1000;

/// A bot's connection to its remote agent.
pub(crate) struct Agent {
    http: reqwest::Client,
}

/// The address, key and client for one bot's requests.
struct Api<'a> {
    http: &'a reqwest::Client,
    base_url: &'a str,
    key: String,
}

impl Api<'_> {
    fn request(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        self.http
            .request(method, format!("{}{path}", self.base_url))
            .bearer_auth(&self.key)
            .header(BETA.0, BETA.1)
    }

    /// Sends the request; anything but a success is an error of its kind.
    async fn send(&self, request: reqwest::RequestBuilder) -> Result<reqwest::Response> {
        let response = match request.send().await {
            Ok(response) => response,
            Err(e) => {
                let e = e.without_url();
                return Err(anyhow::Error::new(e)
                    .context(format!("cannot reach {}", self.base_url))
                    .context(problem::Cause(ProblemKind::Network)));
            }
        };
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }
        let body = response.text().await.unwrap_or_default();
        let said: String = body.chars().take(MAX_ERROR_CHARS).collect();
        let said = problem::redact(&said, Some(&self.key));
        let error = failure(
            problem::of_status(status.as_u16(), &body),
            format!("the agent's API answered {status}: {said}"),
        );
        Err(match status == reqwest::StatusCode::NOT_FOUND {
            true => error.context(Gone),
            false => error,
        })
    }

    async fn post_events(&self, session: &str, events: Value) -> Result<()> {
        let path = format!("/agents/sessions/{session}/events");
        let request = self
            .request(reqwest::Method::POST, &path)
            .json(&json!({ "events": events }));
        self.send(request).await.map(drop)
    }
}

/// The session, or what the request named, is not there.
#[derive(Debug)]
struct Gone;

impl std::fmt::Display for Gone {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("not found")
    }
}

fn gone(e: &anyhow::Error) -> bool {
    e.downcast_ref::<Gone>().is_some()
}

/// The user's words as session input.
fn message(parts: &[&str]) -> Value {
    let content: Vec<Value> = parts
        .iter()
        .map(|text| json!({"type": "input_text", "text": text}))
        .collect();
    json!([{"role": "user", "content": content}])
}

/// Server-sent events, one JSON object each.
struct Events {
    response: reqwest::Response,
    buffer: Vec<u8>,
    data: String,
}

impl Events {
    fn new(response: reqwest::Response) -> Self {
        Self {
            response,
            buffer: Vec::new(),
            data: String::new(),
        }
    }

    /// The next event; `None` once the stream ends. Words already shown
    /// are flushed while the agent takes its time.
    async fn next(&mut self, reply: &mut Reply<'_>) -> Result<Option<Value>> {
        loop {
            while let Some(end) = self.buffer.iter().position(|&b| b == b'\n') {
                let line: Vec<u8> = self.buffer.drain(..=end).collect();
                let line = String::from_utf8_lossy(&line);
                let line = line.trim_end_matches(['\r', '\n']);
                if line.is_empty() {
                    let data = std::mem::take(&mut self.data);
                    if let Ok(event) = serde_json::from_str::<Value>(&data) {
                        return Ok(Some(event));
                    }
                } else if let Some(data) = line.strip_prefix("data:") {
                    if !self.data.is_empty() {
                        self.data.push('\n');
                    }
                    self.data.push_str(data.strip_prefix(' ').unwrap_or(data));
                }
            }
            let waited = loop {
                tokio::select! {
                    chunk = timeout(SILENCE, self.response.chunk()) => break chunk,
                    () = sleep(FLUSH), if reply.dirty() => reply.flush(),
                }
            };
            let chunk = waited
                .context("the agent sent nothing for too long")
                .kind(ProblemKind::Network)?
                .context("the connection to the agent broke")
                .kind(ProblemKind::Network)?;
            match chunk {
                Some(chunk) => self.buffer.extend_from_slice(&chunk),
                None => return Ok(None),
            }
        }
    }
}

/// What an event about the root turn (not a subagent's) says about it.
fn root(event: &Value) -> bool {
    event["turn"]["subagent_id"].is_null()
}

/// Whether text of the turn `turn` belongs to the root turn, once that is
/// known: a subagent's words are its own.
fn of_root(root_turn: &Option<String>, turn: &Value) -> bool {
    root_turn.is_none() || turn.is_null() || turn.as_str() == root_turn.as_deref()
}

/// An error the session reported, as a failure of its kind.
fn reported(error: &Value, key: &str) -> anyhow::Error {
    let said = match error {
        Value::Null => "no reason given".to_owned(),
        Value::String(text) => text.clone(),
        other => other["message"]
            .as_str()
            .map_or_else(|| other.to_string(), str::to_owned),
    };
    // Its code and type say exactly what it is; else its words.
    let kind = match error {
        Value::String(text) => problem::guess(text),
        error => problem::guess(&error.to_string()),
    };
    let kind = kind.unwrap_or(ProblemKind::Unknown);
    let said = problem::redact(&said, Some(key));
    failure(kind, format!("the agent reported: {said}"))
}

impl Agent {
    pub(crate) fn new() -> Result<Self> {
        let http = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            // The key is for the configured address and nobody else.
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self { http })
    }

    fn api<'a>(&'a self, hub: &Hub, bot: &'a Definition) -> Result<Api<'a>> {
        let Engine::Remote { base_url, key, .. } = &bot.engine else {
            bail!("the bot is not answered by a remote agent");
        };
        let key = hub
            .vault()
            .get(key)
            .with_context(|| format!("the vault has no usable secret `{key}`"))
            .kind(ProblemKind::KeyMissing)?;
        Ok(Api {
            http: &self.http,
            base_url,
            key,
        })
    }

    /// Answers the user's message in the bot's session, opening one when
    /// it has none or the agent's API no longer has it. `told` is the
    /// message, with the conversation so far in front of it when asked
    /// (for a session that starts without it).
    pub(crate) async fn turn(
        &self,
        hub: &Arc<Hub>,
        bot: &Definition,
        told: &(dyn Fn(bool) -> Result<String> + Sync),
        reply: &mut Reply<'_>,
    ) -> Result<Option<Trouble>> {
        let api = self.api(hub, bot)?;
        if let Some(session) = bot.session() {
            match self.continued(&api, &session, &told(false)?).await {
                Ok(events) => return follow(hub, bot, &api, Some(session), events, reply).await,
                Err(e) if gone(&e) => bot.unbind()?,
                Err(e) => return Err(e),
            }
        }
        let Engine::Remote {
            agent_id, model, ..
        } = &bot.engine
        else {
            unreachable!("checked by `api`");
        };
        let who = bots::instructions(&hub.config.home, bot, None)?;
        let mut body = json!({
            "environment": {"type": "none"},
            "input": message(&[&who, &told(true)?]),
            "metadata": {"miniphant_bot": bot.name},
            "stream": true,
        });
        match agent_id {
            Some(agent_id) => body["agent_id"] = agent_id.as_str().into(),
            None => {
                body["agent"] = json!({
                    "model": model,
                    "tools": hub.tools_for_agents(bot).await,
                });
            }
        }
        let request = api
            .request(reqwest::Method::POST, "/agents/sessions")
            .json(&body);
        let events = Events::new(api.send(request).await?);
        follow(hub, bot, &api, None, events, reply).await
    }

    /// Follows the saved session and gives it the message.
    async fn continued(&self, api: &Api<'_>, session: &str, text: &str) -> Result<Events> {
        let path = format!("/agents/sessions/{session}/events?stream=true");
        let request = api
            .request(reqwest::Method::GET, &path)
            .header(reqwest::header::ACCEPT, "text/event-stream");
        let events = Events::new(api.send(request).await?);
        let input = json!([{"type": "agent.session.input.message", "input": message(&[text])}]);
        api.post_events(session, input).await?;
        Ok(events)
    }

    /// Asks the agent to stop the turn it is on, without waiting.
    pub(crate) fn cancel(&self, hub: &Hub, bot: &Definition) {
        let (Some(session), Ok(api)) = (bot.session(), self.api(hub, bot)) else {
            return;
        };
        let (http, base_url, key) = (api.http.clone(), api.base_url.to_owned(), api.key.clone());
        tokio::spawn(async move {
            let api = Api {
                http: &http,
                base_url: &base_url,
                key,
            };
            let cancel = json!([{"type": "agent.session.input.cancel"}]);
            if let Err(e) = api.post_events(&session, cancel).await {
                eprintln!("mphd: cannot stop the remote agent's turn: {e:#}");
            }
        });
    }
}

/// Shows what the session streams until its root turn ends, answering
/// what it waits for.
async fn follow(
    hub: &Arc<Hub>,
    bot: &Definition,
    api: &Api<'_>,
    mut session: Option<String>,
    mut events: Events,
    reply: &mut Reply<'_>,
) -> Result<Option<Trouble>> {
    let key = api.key.as_str();
    let mut root_turn: Option<String> = None;
    // Text parts that came as deltas, by item; their `done` adds nothing.
    let mut streamed: HashSet<String> = HashSet::new();
    // Required actions already answered, by their id.
    let mut answered: HashSet<String> = HashSet::new();
    // Steps the user denied this turn, by title.
    let mut denied: Vec<String> = Vec::new();
    while let Some(event) = events.next(reply).await? {
        match event["type"].as_str().unwrap_or_default() {
            "agent.session.created" => {
                if let Some(id) = event["session"]["id"].as_str() {
                    bot.bind(id)?;
                    session = Some(id.to_owned());
                }
            }
            "agent.session.turn.created" if root(&event) && root_turn.is_none() => {
                root_turn = event["turn"]["id"].as_str().map(str::to_owned);
            }
            "agent.session.turn.output_text.delta" if of_root(&root_turn, &event["turn_id"]) => {
                if let Some(item) = event["item_id"].as_str() {
                    streamed.insert(item.to_owned());
                }
                reply.text(event["delta"].as_str().unwrap_or_default());
            }
            "agent.session.turn.output_text.done" if of_root(&root_turn, &event["turn_id"]) => {
                let item = event["item_id"].as_str().unwrap_or_default();
                if !streamed.contains(item) {
                    reply.text(event["text"].as_str().unwrap_or_default());
                }
            }
            kind @ ("agent.session.turn.item.added" | "agent.session.turn.item.done") => {
                let item = &event["item"];
                if item["type"] == "message" {
                    if kind.ends_with("done") {
                        reply.close_text();
                    }
                    continue;
                }
                let Some((id, title)) = step(item) else {
                    continue;
                };
                if denied.contains(&title) {
                    continue;
                }
                let status = match kind.ends_with("done") {
                    false => "in_progress",
                    true if step_failed(item) => "failed",
                    true => "completed",
                };
                reply.action(&id, Some(&title), Some(status));
            }
            "agent.session.requires_action" => {
                let session = session.clone().context("the agent named no session")?;
                let actions = event["session"]["required_actions"].as_array();
                for action in actions.into_iter().flatten() {
                    let id = action["call_id"]
                        .as_str()
                        .or_else(|| action["request_id"].as_str())
                        .unwrap_or_default()
                        .to_owned();
                    if !answered.insert(id.clone()) {
                        continue;
                    }
                    let answer = match action["type"].as_str().unwrap_or_default() {
                        "function_call" => run_function(hub, bot, action, &id, reply).await,
                        "mcp_approval_request" => {
                            approve_mcp(hub, bot, action, &id, &mut denied, reply).await
                        }
                        "computer_use_approval_request" => decline_computer_use(action, &id),
                        "environment_connection" => {
                            return Err(failure(
                                ProblemKind::Unavailable,
                                "the agent waits for an environment to be connected, which \
                                 Miniphant does not run",
                            ));
                        }
                        other => {
                            bail!("the agent waits for `{other}`, which Miniphant cannot give")
                        }
                    };
                    api.post_events(&session, json!([answer])).await?;
                }
            }
            "agent.session.turn.completed" if root(&event) => return Ok(None),
            "agent.session.turn.failed" if root(&event) => {
                return Err(reported(&event["turn"]["error"], key));
            }
            "agent.session.turn.cancelled" if root(&event) => {
                return Ok(Some(Trouble::new(
                    ProblemKind::Stopped,
                    "the agent's turn was cancelled",
                )));
            }
            "agent.session.failed" | "agent.session.expired" => {
                // The next message starts a session that is told the
                // conversation.
                bot.unbind()?;
                let error = &event["session"]["error"];
                return Err(match error.is_null() {
                    true => failure(
                        ProblemKind::Unavailable,
                        format!("the agent's session ended: {}", event["type"]),
                    ),
                    false => reported(error, key),
                });
            }
            "agent.session.environment.failed" => {
                return Err(failure(
                    ProblemKind::Unavailable,
                    "the agent's environment failed",
                ));
            }
            "error" => return Err(reported(&event["error"], key)),
            _ => {}
        }
    }
    Err(failure(
        ProblemKind::Network,
        "the agent's stream closed before the turn ended",
    ))
}

/// The line a step of the agent's own gets, by its id; `None` for what is
/// not shown as a step (a function call is shown when the hub runs it).
fn step(item: &Value) -> Option<(String, String)> {
    let id = item["id"].as_str()?.to_owned();
    let title = match item["type"].as_str()? {
        "mcp_call" => format!(
            "{}: {}",
            item["server_label"].as_str().unwrap_or("mcp"),
            item["name"].as_str().unwrap_or_default()
        ),
        "command_execution" => item["command"].as_str()?.to_owned(),
        "web_search_call" => "Search the web".to_owned(),
        _ => return None,
    };
    Some((id, title))
}

fn step_failed(item: &Value) -> bool {
    let status = item["status"].as_str().unwrap_or_default();
    matches!(status, "failed" | "incomplete" | "interrupted")
        || !item["error"].is_null()
        || item["exit_code"].as_i64().is_some_and(|code| code != 0)
}

/// Runs a function the agent called, which is one of the bot's tools,
/// exactly as a provider bot's call; the answer to send back.
async fn run_function(
    hub: &Arc<Hub>,
    bot: &Definition,
    action: &Value,
    id: &str,
    reply: &mut Reply<'_>,
) -> Value {
    let name = action["name"].as_str().unwrap_or_default();
    let arguments = match &action["arguments"] {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    };
    let title = title(name);
    reply.action(id, Some(&title), Some("in_progress"));
    let outcome = hub.bot_tool(bot, name, &arguments).await;
    let mut answer = json!({
        "type": "agent.session.input.tool_result",
        "turn_id": action["turn_id"],
        "call_id": id,
    });
    match outcome {
        Ok(result) => {
            reply.action(id, None, Some("completed"));
            answer["success"] = true.into();
            answer["output"] = for_model(result).into();
        }
        // The agent is told, so it can explain or try otherwise.
        Err(e) => {
            match e.is::<Denied>() {
                true => reply.deny(id, &title),
                false => reply.action(id, None, Some("failed")),
            }
            answer["success"] = false.into();
            answer["error"] = format!("{e:#}").into();
        }
    }
    answer
}

/// Puts an MCP call the agent's approval rules hold back to the user; the
/// answer to send back.
async fn approve_mcp(
    hub: &Arc<Hub>,
    bot: &Definition,
    action: &Value,
    id: &str,
    denied: &mut Vec<String>,
    reply: &mut Reply<'_>,
) -> Value {
    let request = &action["request"];
    let server = request["server_label"].as_str().unwrap_or("mcp");
    let title = format!("{server}: {}", request["name"].as_str().unwrap_or("a tool"));
    let mut detail = request["message"].as_str().unwrap_or_default().to_owned();
    if !request["arguments"].is_null() {
        let arguments = serde_json::to_string_pretty(&request["arguments"]).unwrap_or_default();
        detail = format!("{detail}\n\n{arguments}").trim().to_owned();
    }
    let verdict = hub
        .ask(
            Some(&bot.name),
            title.clone(),
            detail,
            Some(server.to_owned()),
        )
        .await;
    let decision = match verdict {
        Verdict::Allowed => "approve",
        Verdict::Denied => {
            // The step's own line, if the agent showed it, says so.
            let line = reply.open_call(&title).map_or(id.to_owned(), |(at, _)| at);
            reply.deny(&line, &title);
            denied.push(title);
            "deny"
        }
        Verdict::Unanswered => "cancel",
    };
    json!({
        "type": "agent.session.input.mcp_approval_request_result",
        "request_id": id,
        "response": {"type": "mcp_tool_call", "decision": decision},
    })
}

/// Declines what a computer-use tool asks: the hub gives no remote agent a
/// screen, nor a sign-in to type into one.
fn decline_computer_use(action: &Value, id: &str) -> Value {
    let response = match action["request"]["type"].as_str() {
        Some("browser_authentication") => {
            json!({"type": "browser_authentication", "action": "cancel"})
        }
        _ => json!({"type": "browser_origin_access", "decision": "deny"}),
    };
    json!({
        "type": "agent.session.input.computer_use_approval_request_result",
        "request_id": id,
        "response": response,
    })
}
