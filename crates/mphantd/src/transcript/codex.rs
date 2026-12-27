//! Codex's rollouts.

use std::collections::VecDeque;

use mphant_protocol::Role;
use serde::Deserialize;
use serde_json::Value;

use super::KEPT;
use super::messages::{
    Event, Spot, acted, compacted, ended, failure, place, put, started, stopped, text_of, time,
};
use super::step::{self, Record};

#[derive(Deserialize)]
struct CodexLine {
    timestamp: Option<String>,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    payload: Value,
    #[serde(default)]
    metadata: Value,
}

/// Whether a Codex tool output reports a command that failed.
fn exited_badly(output: &Value) -> bool {
    let text = match output {
        Value::String(text) => text.clone(),
        other => text_of(other, &["input_text", "output_text", "text"]),
    };
    let code = |marker: &str| {
        let start = text.find(marker)? + marker.len();
        let digits: String = text[start..]
            .trim_start()
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '-')
            .collect();
        digits.parse::<i64>().ok()
    };
    code("\"exit_code\":")
        .or_else(|| code("Exit code:"))
        .or_else(|| code("Process exited with code"))
        .is_some_and(|code| code != 0)
}

/// Codex rollouts: `{"type":…,"payload":{…}}`. Messages come from the
/// `item_completed` events, which hold what the user typed and what the
/// agent said and nothing Codex adds itself; tool steps from the model's
/// calls and their outputs, so a call that waits for approval shows. A
/// `ContextCompaction` item shows as a step; the `compacted` line with the
/// summary is the model's, not the chat's. `thread_rolled_back` takes the
/// last `num_turns` of the user's turns out, with all that came after.
pub(super) fn parse(line: &[u8], spot: &Spot, events: &mut Vec<Event>, turns: &mut Turns) {
    let start = events.len();
    messages(line, events, turns);
    place(&mut events[start..], spot);
}

fn messages(line: &[u8], events: &mut Vec<Event>, turns: &mut Turns) {
    let Ok(entry) = serde_json::from_slice::<CodexLine>(line) else {
        return;
    };
    // What a subagent was given of the conversation it comes from.
    if entry.metadata["inherited_user_message"] == true {
        return;
    }
    let stamp = entry.timestamp.as_deref();
    let at = time(stamp);
    let payload = &entry.payload;
    let field = |name: &str| payload[name].as_str().unwrap_or_default().to_owned();
    match (
        entry.kind.as_str(),
        payload["type"].as_str().unwrap_or_default(),
    ) {
        ("event_msg", "item_completed") => {
            let item = &payload["item"];
            let key = item["id"].as_str().unwrap_or_default().to_owned();
            let role = match item["type"].as_str() {
                Some("UserMessage") => {
                    turns.said.push_back(key.clone());
                    if turns.said.len() > KEPT {
                        turns.said.pop_front();
                    }
                    Role::User
                }
                Some("AgentMessage") => Role::Agent,
                Some("ContextCompaction") => return events.push(compacted(key, at, None)),
                Some("SubAgentActivity") if item["kind"] == "started" => {
                    return events.extend(started(&key, [&item["agent_thread_id"]]));
                }
                Some("CollabAgentToolCall") if item["tool"] == "spawn_agent" => {
                    let ids = item["receiver_thread_ids"].as_array();
                    return events.extend(started(&key, ids.into_iter().flatten()));
                }
                _ => return,
            };
            let text = text_of(&item["content"], &["text", "Text"]);
            let parts = item["content"].as_array().into_iter().flatten();
            let paths: Vec<String> = parts
                .filter(|part| part["type"] == "local_image")
                .filter_map(|part| Some(part["path"].as_str()?.to_owned()))
                .collect();
            if !text.trim().is_empty() || !paths.is_empty() {
                events.push(put(key.clone(), at, role, text));
            }
            if !paths.is_empty() {
                events.push(Event::Attach { key, paths });
            }
        }
        ("event_msg", "thread_rolled_back") => {
            let back = payload["num_turns"].as_u64().unwrap_or_default();
            let keep = turns
                .said
                .len()
                .saturating_sub(usize::try_from(back).unwrap_or(usize::MAX));
            let keys: Vec<String> = turns.said.drain(keep..).collect();
            if !keys.is_empty() {
                events.push(Event::Rewind { keys });
            }
        }
        ("event_msg", "turn_aborted") => {
            events.push(stopped(format!("aborted:{}", field("turn_id")), at))
        }
        ("event_msg", "error") => {
            events.push(failure(format!("error:{at}"), at, &field("message")))
        }
        ("event_msg", "task_complete") => {
            if let Some(said) = payload["error"]["message"].as_str() {
                events.push(failure(format!("error:{}", field("turn_id")), at, said));
            }
        }
        ("response_item", "function_call_output" | "custom_tool_call_output") => {
            let failed = exited_badly(&payload["output"]);
            events.push(ended(&field("call_id"), stamp, failed, None, None));
        }
        ("response_item", _) => {
            if let Some((tool, input)) = call(payload) {
                events.push(acted(field("call_id"), stamp, tool, &input));
            }
        }
        _ => {}
    }
}

/// The tool a `response_item` calls, and its arguments.
fn call(payload: &Value) -> Option<(&str, Value)> {
    let name = payload["name"].as_str().unwrap_or_default();
    match payload["type"].as_str()? {
        "function_call" => {
            let arguments = payload["arguments"].as_str().unwrap_or_default();
            Some((name, serde_json::from_str(arguments).unwrap_or_default()))
        }
        "custom_tool_call" => Some((name, payload["input"].clone())),
        "local_shell_call" => Some(("shell", payload["action"].clone())),
        _ => None,
    }
}

/// The step `key`, called in the entry `made`, its result in `result`.
pub(super) fn record(key: &str, made: &Value, result: Option<&Value>) -> Option<Record> {
    let payload = &made["payload"];
    if payload["item"]["id"] == key {
        // A compaction: Codex keeps no words of its own about it.
        return Some(Record::default());
    }
    let (tool, input) = call(payload).filter(|_| payload["call_id"] == key)?;
    let said = result
        .map(|entry| &entry["payload"])
        .filter(|payload| payload["call_id"] == key)
        .map(|payload| said(&payload["output"]));
    Some(Record {
        tool: tool.to_owned(),
        input,
        said,
        changed: Vec::new(),
    })
}

/// What a tool said, without what Codex tells the model about the run: a
/// few lines up to `Output:`, or JSON around it.
fn said(output: &Value) -> String {
    let inner = |text: &str| {
        let own = ["Script ", "Exit code:", "Chunk ID:", "Wall time"];
        let text = match text.split_once("Output:\n") {
            Some((head, rest))
                if own.iter().any(|own| head.starts_with(own)) && head.lines().count() < 8 =>
            {
                rest
            }
            _ => text,
        };
        match serde_json::from_str::<Value>(text) {
            Ok(Value::Object(chunk)) if chunk.contains_key("exit_code") => chunk
                .get("output")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            _ => text.to_owned(),
        }
    };
    match output {
        Value::String(text) => inner(text),
        Value::Array(parts) => {
            let parts: Vec<String> = parts
                .iter()
                .filter_map(|part| match part["text"].as_str() {
                    Some(text) => Some(inner(text)),
                    None => step::picture(part),
                })
                .filter(|text| !text.is_empty())
                .collect();
            parts.join("\n")
        }
        other => step::said(other),
    }
}

/// The keys of what the user said in a Codex rollout, oldest first.
#[derive(Default)]
pub(super) struct Turns {
    said: VecDeque<String>,
}
