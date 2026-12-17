//! Bots answered by a model called directly, through any API that follows
//! OpenAI's chat completions. The hub runs the loop itself: it sends the
//! conversation, carries out the tool calls the model asks for, and sends
//! the results back until the model answers in words.
//!
//! Such a bot has no shell and no files. It can only do what the tools
//! below do, so the approval rules cannot be walked around.

use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use chrono::Local;
use mphant_protocol::{ProblemKind, Routine, ServerMessage};
use serde_json::{Map, Value, json};
use tokio::time::{sleep, timeout};

use crate::apps::Rule;
use crate::bots::{self, Definition, Engine};
use crate::chat::{FLUSH, Reply};
use crate::problem::{self, Kind, Trouble, failure};
use crate::{Denied, Hub, MAX_READ_LINES, Verdict, apps, herdr, routines, skills, store};

/// Model calls in one turn before the hub gives up on it.
const MAX_STEPS: usize = 24;
/// Messages the model is shown again on the next turn.
const MAX_CONTEXT: usize = 60;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
/// A stream that sends nothing for this long is taken for dead.
const SILENCE: Duration = Duration::from_secs(180);
const MAX_PARALLEL_CALLS: usize = 32;
const MAX_FACT_CHARS: usize = 500;
/// Characters of a provider's refusal kept for the details.
const MAX_ERROR_CHARS: usize = 1000;
/// Bytes of one tool result handed to a model; the rest is left out.
const MAX_TOOL_RESULT: usize = 64 * 1024;

/// Cuts a tool result to what a model is handed, on a character boundary,
/// saying how much was left out.
pub(crate) fn for_model(mut result: String) -> String {
    if result.len() <= MAX_TOOL_RESULT {
        return result;
    }
    let cut = result.floor_char_boundary(MAX_TOOL_RESULT);
    let left = result.len() - cut;
    result.truncate(cut);
    result.push_str(&format!(
        "\n\n[The result was cut here: {left} more bytes were left out.]"
    ));
    result
}

/// A tool call as the model streamed it.
#[derive(Default)]
struct Call {
    id: String,
    name: String,
    arguments: String,
}

#[derive(Default)]
struct Answer {
    text: String,
    /// What the model thought before answering, where the provider sends
    /// that apart from the answer (DeepSeek, GLM, Kimi). Never shown.
    reasoning: String,
    calls: Vec<Call>,
    /// Why the provider says the reply ended, e.g. `stop` or `length`.
    finish: Option<String>,
}

/// The model's message as it goes back into the conversation. Providers
/// that send their reasoning apart want it back with the message it led to:
/// DeepSeek refuses the next request without it once tools are offered, and
/// Kimi and GLM reason on from it between tool calls. It only ever returns
/// to the provider it came from.
fn assistant(text: String, reasoning: String, calls: Option<Vec<Value>>) -> Value {
    let mut message = json!({"role": "assistant"});
    message["content"] = match (text.is_empty(), &calls) {
        (true, Some(_)) => Value::Null,
        _ => text.into(),
    };
    if !reasoning.is_empty() {
        message["reasoning_content"] = reasoning.into();
    }
    if let Some(calls) = calls {
        message["tool_calls"] = calls.into();
    }
    message
}

pub(crate) struct Model {
    http: reqwest::Client,
    /// The conversation as the model sees it, without the instructions.
    context: Vec<Value>,
}

fn context_path(bot: &Definition) -> PathBuf {
    bot.dir.join("context.json")
}

/// Makes the model start from nothing on its next turn.
pub(crate) fn forget(bot: &Definition) -> Result<()> {
    match fs::remove_file(context_path(bot)) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// One tool a bot may call, whatever calls it: a model through the hub, or
/// a harness through `mph mcp`.
pub(crate) struct Spec {
    name: String,
    description: String,
    parameters: Value,
    /// MCP tool annotations, from [`hints`].
    annotations: Value,
}

impl Spec {
    /// As OpenAI's chat completions take it.
    fn function(self) -> Value {
        json!({
            "type": "function",
            "function": {
                "name": self.name,
                "description": self.description,
                "parameters": self.parameters,
            },
        })
    }

    /// As a function tool of OpenAI's Agents API.
    fn agent(self) -> Value {
        json!({
            "type": "function",
            "name": self.name,
            "description": self.description,
            "parameters": self.parameters,
        })
    }

    /// As an MCP server lists it.
    fn mcp(self) -> Value {
        json!({
            "name": self.name,
            "description": self.description,
            "inputSchema": self.parameters,
            "annotations": self.annotations,
        })
    }
}

/// The MCP tool annotations of a tool the hub judges by `rule`, over the
/// app's own `given`. The hub is the gate, so a call it never puts to the
/// user (one it runs at once, or refuses) is `readOnlyHint`: a harness that
/// asks by annotations (Codex runs `readOnlyHint` tools unasked) does not
/// ask for it either. One the hub asks about is not, and is destructive and
/// open-world unless the app says otherwise, so such a harness asks too:
/// sending is open-world, and MCP reads a missing hint as `true` anyway.
fn hints(rule: &Rule, given: Value) -> Value {
    let mut hints = match given {
        Value::Object(given) => given,
        _ => Map::new(),
    };
    match rule {
        Rule::Allow | Rule::Refuse => {
            hints.insert("readOnlyHint".into(), Value::Bool(true));
        }
        Rule::Ask => {
            hints.insert("readOnlyHint".into(), Value::Bool(false));
            hints.entry("destructiveHint").or_insert(Value::Bool(true));
            hints.entry("openWorldHint").or_insert(Value::Bool(true));
        }
    }
    Value::Object(hints)
}

/// One of the hub's own tools, which it runs at once.
fn spec(name: &str, description: &str, parameters: Value) -> Spec {
    Spec {
        name: name.to_owned(),
        description: description.to_owned(),
        parameters,
        annotations: hints(&Rule::Allow, Value::Null),
    }
}

fn object(properties: Value, required: &[&str]) -> Value {
    json!({"type": "object", "properties": properties, "required": required})
}

/// The tools every bot has, whatever apps are connected.
fn own_tools() -> Vec<Spec> {
    let text = json!({"type": "string"});
    vec![
        spec(
            "remember",
            "Keep one lasting fact about the user or your job. It is shown to you in every future conversation.",
            object(json!({"fact": text}), &["fact"]),
        ),
        spec(
            "notify",
            "Send a notification to the user's devices.",
            object(json!({"title": text, "body": text}), &["title"]),
        ),
        spec(
            "routine_set",
            "Make yourself start some work on a schedule, or replace the routine with the same name. Give either `at` or `every`.",
            object(
                json!({
                    "name": {"type": "string", "description": "1 to 32 of a-z, 0-9 and -"},
                    "what": {"type": "string", "description": "The instruction you will be given"},
                    "at": {"type": "string", "description": "Time of day, HH:MM"},
                    "days": {
                        "type": "array",
                        "items": {"type": "string", "enum": ["mon", "tue", "wed", "thu", "fri", "sat", "sun"]},
                        "description": "Weekdays `at` applies to; every day when omitted",
                    },
                    "every": {"type": "string", "description": "Interval such as 30m or 2h"},
                    "report": {"type": "boolean", "description": "Only look and tell the user; change nothing"},
                    "until": {"type": "string", "description": "Last day, YYYY-MM-DD"},
                }),
                &["name", "what"],
            ),
        ),
        spec(
            "routine_remove",
            "Stop one of your routines.",
            object(json!({"name": text}), &["name"]),
        ),
        spec(
            "routine_list",
            "List your routines.",
            object(json!({}), &[]),
        ),
        spec(
            "session_list",
            "List the coding agents running on this machine.",
            object(json!({}), &[]),
        ),
        spec(
            "session_read",
            "Read the end of a coding agent's terminal.",
            object(
                json!({"session": text, "lines": {"type": "integer", "minimum": 1}}),
                &["session"],
            ),
        ),
        Spec {
            // Typing into a coding agent is as good as a shell; the user
            // decides each time.
            annotations: hints(&Rule::Ask, Value::Null),
            ..spec(
                "session_prompt",
                "Give a coding agent an instruction. The user is asked to approve it first.",
                object(json!({"session": text, "text": text}), &["session", "text"]),
            )
        },
    ]
}

/// The tool a bot reads its skills with, offered when it has any.
fn skill_tool() -> Spec {
    spec(
        "skill_read",
        "Read one of your skills, a procedure the user keeps, by its name.",
        object(json!({"name": {"type": "string"}}), &["name"]),
    )
}

/// Names a model may call: OpenAI's rule for function names.
fn callable(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// What an action is called in the chat.
pub(crate) fn title(tool: &str) -> String {
    match tool {
        "remember" => "Remember a fact".to_owned(),
        "notify" => "Send a notification".to_owned(),
        "routine_set" => "Set a routine".to_owned(),
        "routine_remove" => "Remove a routine".to_owned(),
        "routine_list" => "Look at its routines".to_owned(),
        "session_list" => "Look at the coding agents".to_owned(),
        "session_read" => "Read a coding agent's terminal".to_owned(),
        "session_prompt" => "Instruct a coding agent".to_owned(),
        "skill_read" => "Read a skill".to_owned(),
        other => match other.split_once("__") {
            Some((app, tool)) => format!("{app}: {tool}"),
            None => other.to_owned(),
        },
    }
}

impl Model {
    pub(crate) fn load(bot: &Definition) -> Result<Self> {
        let context = fs::read(context_path(bot))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let http = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            // The key is for the configured address and nobody else.
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self { http, context })
    }

    /// Whether the model has nothing of the conversation to look back on.
    pub(crate) fn blank(&self) -> bool {
        self.context.is_empty()
    }

    /// Answers `text`. Abandoning the call leaves the context untouched, and
    /// so does failing. Trouble that comes back without an error is told to
    /// the user after an answer that still counts.
    pub(crate) async fn turn(
        &mut self,
        hub: &Arc<Hub>,
        bot: &Definition,
        text: &str,
        reply: &mut Reply<'_>,
    ) -> Result<Option<Trouble>> {
        let Engine::Provider {
            base_url,
            key,
            model,
        } = &bot.engine
        else {
            bail!("the bot is not answered by a model provider");
        };
        let home = &hub.config.home;
        let key = match key {
            Some(name) => Some(
                hub.vault()
                    .get(name)
                    .with_context(|| format!("the vault has no usable secret `{name}`"))
                    .kind(ProblemKind::KeyMissing)?,
            ),
            None => None,
        };
        let system = json!({"role": "system", "content": bots::instructions(home, bot, None)?});
        let tools = hub.tools_for_models(bot).await;
        let url = format!("{base_url}/chat/completions");

        let mut context = self.context.clone();
        context.push(json!({"role": "user", "content": text}));
        for step in 0..MAX_STEPS {
            let messages: Vec<&Value> = std::iter::once(&system).chain(&context).collect();
            let body =
                json!({"model": model, "messages": messages, "tools": tools, "stream": true});
            let mut answer = self.complete(&url, key.as_deref(), &body, reply).await?;
            reply.close_text();
            let finish = answer.finish.take().unwrap_or_default();
            let ended = format!("the provider ended the reply with the finish reason `{finish}`");
            match finish.as_str() {
                // What was said so far is not kept: it is not an answer.
                "content_filter" | "sensitive" => return Err(failure(ProblemKind::Refused, ended)),
                "network_error" => return Err(failure(ProblemKind::Unavailable, ended)),
                // Half a tool call cannot be carried out.
                "length" if !answer.calls.is_empty() => {
                    return Err(failure(ProblemKind::CutShort, ended));
                }
                _ => {}
            }
            if answer.calls.is_empty() {
                context.push(assistant(answer.text, answer.reasoning, None));
                // Keep the newest messages, starting at something the user said.
                let surplus = context.len().saturating_sub(MAX_CONTEXT);
                let start = (surplus..context.len())
                    .find(|&i| context[i]["role"] == "user")
                    .unwrap_or(0);
                context.drain(..start);
                store::write_private(&context_path(bot), &serde_json::to_vec(&context)?)?;
                self.context = context;
                let cut = finish == "length";
                return Ok(cut.then(|| Trouble::new(ProblemKind::CutShort, ended)));
            }
            for (index, call) in answer.calls.iter_mut().enumerate() {
                if call.id.is_empty() {
                    call.id = format!("call-{step}-{index}");
                }
            }
            let requested: Vec<Value> = answer
                .calls
                .iter()
                .map(|c| {
                    json!({
                        "id": c.id,
                        "type": "function",
                        "function": {"name": c.name, "arguments": c.arguments},
                    })
                })
                .collect();
            context.push(assistant(answer.text, answer.reasoning, Some(requested)));
            for call in answer.calls {
                let title = title(&call.name);
                reply.action(&call.id, Some(&title), Some("in_progress"));
                let result = match hub.bot_tool(bot, &call.name, &call.arguments).await {
                    Ok(result) => {
                        reply.action(&call.id, None, Some("completed"));
                        result
                    }
                    // The model is told, so it can explain or try otherwise.
                    Err(e) => {
                        match e.is::<Denied>() {
                            true => reply.deny(&call.id, &title),
                            false => reply.action(&call.id, None, Some("failed")),
                        }
                        format!("error: {e:#}")
                    }
                };
                context.push(
                    json!({"role": "tool", "tool_call_id": call.id, "content": for_model(result)}),
                );
            }
        }
        Err(failure(
            ProblemKind::CutShort,
            format!("the model did not finish within {MAX_STEPS} steps"),
        ))
    }

    /// One streamed model call. Text is shown as it arrives.
    async fn complete(
        &self,
        url: &str,
        key: Option<&str>,
        body: &Value,
        reply: &mut Reply<'_>,
    ) -> Result<Answer> {
        let mut request = self.http.post(url).json(body);
        if let Some(key) = key {
            request = request.bearer_auth(key);
        }
        let mut response = match request.send().await {
            Ok(response) => response,
            // Anything but a request that could not be made is the network.
            Err(e) => {
                let unreachable = !e.is_builder();
                let error = anyhow::Error::new(e).context(format!("cannot reach {url}"));
                return Err(match unreachable {
                    true => error.context(problem::Cause(ProblemKind::Network)),
                    false => error,
                });
            }
        };
        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            let kind = problem::of_status(status.as_u16(), &body);
            // A provider may quote the key it refused.
            let said: String = body.chars().take(MAX_ERROR_CHARS).collect();
            let said = problem::redact(&said, key);
            return Err(failure(
                kind,
                format!("the provider answered {status}: {said}"),
            ));
        }
        let mut answer = Answer::default();
        let mut buffer: Vec<u8> = Vec::new();
        loop {
            // Words that came are shown while the provider takes its time
            // with the next ones.
            let waited = loop {
                tokio::select! {
                    chunk = timeout(SILENCE, response.chunk()) => break chunk,
                    () = sleep(FLUSH), if reply.dirty() => reply.flush(),
                }
            };
            let chunk = waited
                .context("the provider stopped sending")
                .kind(ProblemKind::Network)?
                .context("the connection to the provider broke")
                .kind(ProblemKind::Network)?;
            let Some(chunk) = chunk else {
                return Ok(answer);
            };
            buffer.extend_from_slice(&chunk);
            while let Some(end) = buffer.iter().position(|&b| b == b'\n') {
                let line: Vec<u8> = buffer.drain(..=end).collect();
                let line = String::from_utf8_lossy(&line);
                let Some(data) = line.trim().strip_prefix("data:").map(str::trim) else {
                    continue;
                };
                if data == "[DONE]" {
                    return Ok(answer);
                }
                let Ok(event) = serde_json::from_str::<Value>(data) else {
                    continue;
                };
                if !event["error"].is_null() {
                    let said = event["error"].to_string();
                    let kind = problem::guess(&said).unwrap_or(ProblemKind::Unknown);
                    let said = problem::redact(&said, key);
                    return Err(failure(kind, format!("the provider reported: {said}")));
                }
                let choice = &event["choices"][0];
                if let Some(finish) = choice["finish_reason"].as_str() {
                    answer.finish = Some(finish.to_owned());
                }
                let delta = &choice["delta"];
                if let Some(thought) = delta["reasoning_content"].as_str() {
                    answer.reasoning.push_str(thought);
                }
                if let Some(text) = delta["content"].as_str() {
                    answer.text.push_str(text);
                    reply.text(text);
                }
                for part in delta["tool_calls"].as_array().into_iter().flatten() {
                    let index = part["index"].as_u64().unwrap_or(0) as usize;
                    if index >= MAX_PARALLEL_CALLS {
                        let many = "the model asked for too many tool calls at once";
                        return Err(failure(ProblemKind::Tool, many));
                    }
                    if answer.calls.len() <= index {
                        answer.calls.resize_with(index + 1, Call::default);
                    }
                    let call = &mut answer.calls[index];
                    if let Some(id) = part["id"].as_str().filter(|id| !id.is_empty()) {
                        call.id = id.to_owned();
                    }
                    let function = &part["function"];
                    if let Some(name) = function["name"].as_str() {
                        call.name.push_str(name);
                    }
                    if let Some(arguments) = function["arguments"].as_str() {
                        call.arguments.push_str(arguments);
                    }
                }
            }
        }
    }
}

impl Hub {
    /// Every tool a model may call as `bot`, as chat completions take them.
    pub(crate) async fn tools_for_models(&self, bot: &Definition) -> Vec<Value> {
        let tools = self.bot_tools(bot).await;
        tools.into_iter().map(Spec::function).collect()
    }

    /// Every tool a remote agent may call as `bot`, as function tools of
    /// OpenAI's Agents API.
    pub(crate) async fn tools_for_agents(&self, bot: &Definition) -> Vec<Value> {
        let tools = self.bot_tools(bot).await;
        tools.into_iter().map(Spec::agent).collect()
    }

    /// Every tool a harness may call as `bot` through `mph mcp`, as an MCP
    /// server lists them.
    pub(crate) async fn tools_for_mcp(&self, bot: &Definition) -> Vec<Value> {
        let tools = self.bot_tools(bot).await;
        tools.into_iter().map(Spec::mcp).collect()
    }

    /// Every tool `bot` may call: its own and those of the apps it may use.
    /// An app that does not start is left out and reported in the log.
    async fn bot_tools(&self, bot: &Definition) -> Vec<Spec> {
        let mut tools = own_tools();
        if !skills::list(&self.config.home, bot.skills.as_deref()).is_empty() {
            tools.push(skill_tool());
        }
        let apps = match apps::load(&self.config.home) {
            Ok(apps) => apps,
            Err(e) => {
                eprintln!("mphd: {e:#}");
                return tools;
            }
        };
        for app in apps.into_iter().filter(|app| bot.may_use(&app.name)) {
            let listed = match self.app_tool_list(Some(&bot.name), &app.name).await {
                Ok(listed) => listed,
                Err(e) => {
                    eprintln!("mphd: {e:#}");
                    continue;
                }
            };
            for tool in listed {
                let name = format!("{}__{}", app.name, tool.name);
                if !callable(&name) {
                    continue;
                }
                let rule = app.rule(&tool.name, tool.destructive());
                let parameters = match tool.input_schema {
                    Value::Object(schema) => Value::Object(schema),
                    _ => object(json!({}), &[]),
                };
                tools.push(Spec {
                    name,
                    description: tool.description.unwrap_or_default(),
                    parameters,
                    annotations: hints(&rule, tool.annotations),
                });
            }
        }
        tools
    }

    /// Carries out a tool call a model made as `bot`.
    pub(crate) async fn bot_tool(
        self: &Arc<Self>,
        bot: &Definition,
        name: &str,
        arguments: &str,
    ) -> Result<String> {
        let arguments = match arguments.trim() {
            "" => "{}",
            given => given,
        };
        let args: Value = serde_json::from_str(arguments)
            .ok()
            .filter(Value::is_object)
            .context("the arguments must be a JSON object")?;
        let text = |key: &str| {
            args[key]
                .as_str()
                .with_context(|| format!("`{key}` is missing"))
        };
        let socket = &self.config.herdr_socket;
        match name {
            "remember" => {
                let fact: String = text("fact")?
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .take(MAX_FACT_CHARS)
                    .collect();
                if fact.is_empty() {
                    bail!("`fact` is empty");
                }
                let path = bots::memory_path(bot);
                let mut memory = fs::read_to_string(&path).unwrap_or_default();
                if !memory.is_empty() && !memory.ends_with('\n') {
                    memory.push('\n');
                }
                memory.push_str(&format!("- {fact}\n"));
                store::write_private(&path, memory.as_bytes())?;
                Ok("Remembered.".to_owned())
            }
            "notify" => {
                let body = args["body"].as_str().unwrap_or_default();
                self.notify(Some(&bot.name), text("title")?, body)?;
                Ok("Sent.".to_owned())
            }
            "routine_set" => {
                let routine: Routine =
                    serde_json::from_value(args.clone()).context("that is not a routine")?;
                routines::set(&bot.dir, routine, Local::now().fixed_offset())?;
                self.reload_bots()?;
                Ok("Saved.".to_owned())
            }
            "routine_remove" => {
                routines::remove(&bot.dir, text("name")?)?;
                self.reload_bots()?;
                Ok("Removed.".to_owned())
            }
            "routine_list" => {
                let lines: Vec<String> = routines::list(&bot.dir)?
                    .iter()
                    .map(|r| format!("{} ({}): {}", r.name, r.schedule(), r.what))
                    .collect();
                Ok(match lines.is_empty() {
                    true => "You have no routines.".to_owned(),
                    false => lines.join("\n"),
                })
            }
            "session_list" => {
                let published = self.state.borrow().json.clone();
                let Ok(ServerMessage::Sessions { sessions, .. }) = serde_json::from_str(&published)
                else {
                    bail!("the session list is unavailable");
                };
                let lines: Vec<String> = sessions
                    .iter()
                    .map(|s| {
                        format!(
                            "session={} agent={} status={} workspace={} title={}",
                            s.id,
                            s.agent,
                            s.status,
                            s.workspace,
                            s.title.as_deref().unwrap_or("-"),
                        )
                    })
                    .collect();
                Ok(match lines.is_empty() {
                    true => "No coding agents are running.".to_owned(),
                    false => lines.join("\n"),
                })
            }
            "skill_read" => skills::read(&self.config.home, text("name")?, bot.skills.as_deref()),
            "session_read" => {
                let lines = args["lines"]
                    .as_u64()
                    .unwrap_or(40)
                    .min(MAX_READ_LINES.into());
                herdr::read(socket, &self.pane(text("session")?)?, lines as u32).await
            }
            "session_prompt" => {
                let session = text("session")?;
                let pane = self.pane(session)?;
                let folder = self.cwd(session).ok();
                let instruction = text("text")?;
                // Typing into a coding agent is as good as a shell, which
                // this bot does not have. The user decides each time.
                let asked = format!("Instruct the coding agent in {pane}");
                match self
                    .ask(Some(&bot.name), asked, instruction.to_owned(), folder)
                    .await
                {
                    Verdict::Allowed => {}
                    Verdict::Denied => return Err(Denied.into()),
                    Verdict::Unanswered => bail!("the user did not answer in time"),
                }
                herdr::prompt(socket, &pane, instruction).await?;
                Ok("Sent.".to_owned())
            }
            other => {
                let (app, tool) = other
                    .split_once("__")
                    .with_context(|| format!("there is no tool `{other}`"))?;
                self.app_call(Some(&bot.name), app, tool, arguments).await
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_names_a_model_can_call_are_offered() {
        assert!(callable("mail__send_mail"));
        assert!(callable("notes__read-file"));
        assert!(!callable("mail__send mail"));
        assert!(!callable("mail__send.mail"));
        assert!(!callable(&"a".repeat(65)));
    }

    #[test]
    fn reasoning_goes_back_with_the_message_it_led_to_and_nowhere_else() {
        let plain = assistant("Hi".into(), String::new(), None);
        assert_eq!(plain, json!({"role": "assistant", "content": "Hi"}));
        let thought = assistant("Hi".into(), "They greeted me.".into(), None);
        assert_eq!(thought["reasoning_content"], "They greeted me.");
        let calls = vec![json!({"id": "c1"})];
        let calling = assistant(String::new(), "I need the note.".into(), Some(calls));
        assert_eq!(calling["content"], Value::Null);
        assert_eq!(calling["reasoning_content"], "I need the note.");
        assert_eq!(calling["tool_calls"][0]["id"], "c1");
    }

    #[test]
    fn every_own_tool_has_a_callable_name_and_a_title() {
        for tool in own_tools().into_iter().chain([skill_tool()]) {
            let name = tool.name.as_str();
            assert!(callable(name), "{name}");
            assert_ne!(title(name), name, "{name} has no title");
        }
        assert_eq!(title("mail__send_mail"), "mail: send_mail");
    }
}
