//! `mph mcp`: a bot's tools as an MCP server on the standard streams, for
//! the bot's harness, which the hub tells to start it (ACP `session/new`).
//!
//! It runs as the bot's own login, like any `mph` the harness runs, and
//! holds nothing of its own: each request goes to the hub, which lists the
//! tools the bot may use and judges every call exactly as it judges a
//! provider bot's. Reading runs at once; sending, sharing, posting and
//! deleting wait for the user; paying is refused.
//!
//! <https://modelcontextprotocol.io/specification/2025-06-18/basic/transports#stdio>

use std::collections::HashMap;
use std::time::Duration;

use anyhow::{Result, bail};
use mphant_protocol::Command;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc::{self, UnboundedSender};
use tokio::task::AbortHandle;
use tokio::time::{Instant, interval_at};

use crate::{call, connect};

/// How often a call that waits, for the user mostly, says it still does.
/// Harnesses give up on a tool call after 30 to 60 s without news; the
/// user may take minutes.
const PROGRESS_EVERY: Duration = Duration::from_secs(10);

/// The MCP revisions this server speaks, newest first. Its use of them is
/// the same in each: tools, without pagination or change notices.
const VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// JSON-RPC's error codes.
const PARSE_ERROR: i64 = -32700;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const INTERNAL_ERROR: i64 = -32603;

const INSTRUCTIONS: &str = "Miniphant's tools for this bot. Calls that send, share, post or \
    delete wait until the user approves them on one of their devices, which can take \
    minutes; wait for the result. A call that is denied or refused is final: do not try \
    to reach the same end another way.";

/// Sends `command` to the hub as this bot and returns what it answered.
async fn ask_hub(command: Command) -> Result<String> {
    let mut hub = connect().await?;
    if !hub.supports(&command) {
        bail!("the hub is older than `mph mcp`; update Miniphant on it");
    }
    Ok(call(&mut hub, command).await?.unwrap_or_default())
}

/// The answer to `tools/list`.
async fn list() -> Result<Value> {
    let tools: Value = serde_json::from_str(&ask_hub(Command::BotTools).await?)?;
    Ok(json!({ "tools": tools }))
}

/// The answer to `tools/call`. What the hub refuses, the user denies or
/// the app reports as failed is a result the model reads, not a protocol
/// error. While it waits, a client that gave a progress token is told so
/// every [`PROGRESS_EVERY`], which keeps it from giving up.
async fn run(
    name: String,
    arguments: Value,
    progress: Option<(Value, UnboundedSender<Value>)>,
) -> Value {
    let arguments = arguments.to_string();
    let call = ask_hub(Command::BotTool { name, arguments });
    tokio::pin!(call);
    let start = Instant::now() + PROGRESS_EVERY;
    let mut ticks = interval_at(start, PROGRESS_EVERY);
    let mut told = 0u64;
    let answer = loop {
        tokio::select! {
            answer = &mut call => break answer,
            _ = ticks.tick(), if progress.is_some() => {
                let Some((token, out)) = &progress else { continue };
                told += 1;
                let _ = out.send(json!({
                    "jsonrpc": "2.0",
                    "method": "notifications/progress",
                    "params": {
                        "progressToken": token,
                        "progress": told,
                        "message": "Waiting for Miniphant, or for the user's approval",
                    },
                }));
            }
        }
    };
    let (text, failed) = match answer {
        Ok(text) => (text, false),
        Err(e) => (format!("{e:#}"), true),
    };
    json!({ "content": [{ "type": "text", "text": text }], "isError": failed })
}

fn reply(id: Value, result: Result<Value>) -> Value {
    match result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err(e) => error(id, INTERNAL_ERROR, &format!("{e:#}")),
    }
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// The revision to speak: the client's if this server knows it, else the
/// newest this server knows, which the client may then refuse.
fn version(params: &Value) -> &'static str {
    let wanted = params["protocolVersion"].as_str();
    VERSIONS
        .iter()
        .find(|&&v| Some(v) == wanted)
        .unwrap_or(&VERSIONS[0])
}

/// Serves until the client closes the standard input.
pub async fn serve() -> Result<()> {
    let (out, mut outgoing) = mpsc::unbounded_channel::<Value>();
    let writer = tokio::spawn(async move {
        let mut stdout = tokio::io::stdout();
        while let Some(message) = outgoing.recv().await {
            let mut line = message.to_string();
            line.push('\n');
            if stdout.write_all(line.as_bytes()).await.is_err() || stdout.flush().await.is_err() {
                break;
            }
        }
    });
    // Requests that wait for the hub, by id, so the client can cancel one:
    // the connection it holds closes, and the hub withdraws what it asked
    // the user.
    let mut waiting: HashMap<String, AbortHandle> = HashMap::new();
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Some(line) = lines.next_line().await? {
        if line.trim().is_empty() {
            continue;
        }
        let Ok(Value::Object(mut message)) = serde_json::from_str::<Value>(&line) else {
            let _ = out.send(error(Value::Null, PARSE_ERROR, "not a JSON-RPC message"));
            continue;
        };
        let id = message.remove("id").unwrap_or_default();
        let mut params = message.remove("params").unwrap_or_default();
        // Answers to requests this server never makes have no method.
        let Some(method) = message.get("method").and_then(Value::as_str) else {
            continue;
        };
        if id.is_null() {
            if method == "notifications/cancelled"
                && let Some(handle) = waiting.remove(&params["requestId"].to_string())
            {
                handle.abort();
            }
            continue;
        }
        let answer = match method {
            "initialize" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": version(&params),
                    "capabilities": { "tools": {} },
                    "serverInfo": {
                        "name": "miniphant",
                        "title": "Miniphant",
                        "version": env!("CARGO_PKG_VERSION"),
                    },
                    "instructions": INSTRUCTIONS,
                },
            }),
            "ping" => json!({ "jsonrpc": "2.0", "id": id, "result": {} }),
            "tools/list" | "tools/call" => {
                let key = id.to_string();
                let out = out.clone();
                let task = match method {
                    "tools/list" => tokio::spawn(async move {
                        let _ = out.send(reply(id, list().await));
                    }),
                    _ => {
                        let Some(name) = params["name"].as_str().map(str::to_owned) else {
                            let _ = out.send(error(id, INVALID_PARAMS, "the tool has no name"));
                            continue;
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
                        let progress = token.map(|token| (token, out.clone()));
                        tokio::spawn(async move {
                            let answer = run(name, arguments, progress).await;
                            let _ = out.send(reply(id, Ok(answer)));
                        })
                    }
                };
                waiting.retain(|_, handle| !handle.is_finished());
                waiting.insert(key, task.abort_handle());
                continue;
            }
            _ => error(id, METHOD_NOT_FOUND, "not supported"),
        };
        let _ = out.send(answer);
    }
    for handle in waiting.into_values() {
        handle.abort();
    }
    drop(out);
    let _ = writer.await;
    Ok(())
}
