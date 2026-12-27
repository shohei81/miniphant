//! Claude Code's transcripts.

use std::collections::{HashMap, HashSet, VecDeque};

use mphant_protocol::Role;
use serde::Deserialize;
use serde_json::Value;

use super::CHAIN_KEPT;
use super::messages::{
    Event, Spot, acted, compacted, ended, failure, is_narration, place, put, started, stopped, time,
};
use super::patch::{self, FilePatch};
use super::step::{self, Record, text};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    uuid: String,
    parent_uuid: Option<String>,
    /// A compaction's boundary has no parent; this names the entry it
    /// follows.
    logical_parent_uuid: Option<String>,
    timestamp: Option<String>,
    #[serde(default)]
    is_sidechain: bool,
    #[serde(default)]
    is_meta: bool,
    #[serde(default)]
    is_api_error_message: bool,
    #[serde(default)]
    is_compact_summary: bool,
    subtype: Option<String>,
    /// Who said it, where that is not the user.
    #[serde(default)]
    origin: Value,
    #[serde(default)]
    compact_metadata: Value,
    #[serde(default)]
    message: Value,
    /// What Claude Code keeps of a tool's result for itself. The model gets
    /// `message`.
    #[serde(default)]
    tool_use_result: Value,
}

/// What Claude Code puts into the user's turn by itself.
const CLAUDE_OWN: &[&str] = &[
    "<local-command-",
    "<system-reminder>",
    "<bash-",
    "<task-notification>",
    "<user-prompt-submit-hook>",
    "Caveat:",
];

/// A slash command as the user typed it: `/model haiku`.
fn slash_command(text: &str) -> Option<String> {
    let between = |open: &str, close: &str| {
        let start = text.find(open)? + open.len();
        let end = text[start..].find(close)? + start;
        Some(text[start..end].trim().to_owned())
    };
    let name = between("<command-name>", "</command-name>")?;
    let args = between("<command-args>", "</command-args>").unwrap_or_default();
    Some(if args.is_empty() {
        name
    } else {
        format!("{name} {args}")
    })
}

/// One entry of Claude Code's conversation, as far as the place of the
/// messages it made goes.
struct Link {
    /// The entry it follows.
    parent: Option<String>,
    /// Keys of the messages it made.
    keys: Vec<String>,
    /// Whether it holds what the user typed.
    prompt: bool,
}

/// Claude Code's entries form a tree: each names the one it follows
/// (`parentUuid`), and the conversation is the path to the latest. A
/// `/rewind` writes nothing; the next prompt follows an earlier entry,
/// and what came after that one is no longer the conversation.
#[derive(Default)]
pub(super) struct Chain {
    links: HashMap<String, Link>,
    /// Oldest first, to forget the oldest.
    order: VecDeque<String>,
    latest: Option<String>,
    /// It is a subagent's, whose entries are sidechains all.
    subagent: bool,
}

impl Chain {
    pub(super) fn of_subagent() -> Self {
        Self {
            subagent: true,
            ..Self::default()
        }
    }

    /// Adds an entry, and returns the keys of the messages it leaves
    /// behind when it goes on from an earlier entry than the latest.
    fn add(&mut self, uuid: String, link: Link, compaction: bool) -> Option<Vec<String>> {
        // Summarizing part of the conversation keeps what was shown.
        let gone = if compaction {
            None
        } else {
            self.left_behind(&link)
        };
        if self.links.insert(uuid.clone(), link).is_none() {
            self.order.push_back(uuid.clone());
        }
        while self.order.len() > CHAIN_KEPT {
            if let Some(oldest) = self.order.pop_front() {
                self.links.remove(&oldest);
            }
        }
        self.latest = Some(uuid);
        gone.filter(|keys| !keys.is_empty())
    }

    /// The keys of the messages of the entries between the latest and
    /// where `link` goes on from, if a prompt is among them. Without one
    /// it is a branch Claude Code makes by itself, as for the results of
    /// tool calls made at once. `None` too when the entries are not known
    /// well enough to tell.
    fn left_behind(&self, link: &Link) -> Option<Vec<String>> {
        let latest = self.latest.as_deref()?;
        // The entry it follows and those before it.
        let mut kept = HashSet::new();
        match link.parent.as_deref() {
            Some(parent) if parent == latest => return None,
            Some(parent) if !self.links.contains_key(parent) => return None,
            Some(parent) => {
                let mut at = Some(parent);
                while let Some(id) = at {
                    if !kept.insert(id) {
                        break;
                    }
                    at = self.links.get(id).and_then(|l| l.parent.as_deref());
                }
            }
            // A prompt that follows nothing starts the conversation over:
            // what an interrupted first prompt or a rewind to it leaves.
            None if link.prompt => {}
            None => return None,
        }
        let mut gone = Vec::new();
        let mut at = Some(latest);
        loop {
            match at {
                Some(id) if kept.contains(id) => break,
                Some(id) => {
                    let link = self.links.get(id)?;
                    if gone.len() > self.links.len() {
                        return None;
                    }
                    gone.push(link);
                    at = link.parent.as_deref();
                }
                None if link.parent.is_none() => break,
                // Two trees: nothing to tell.
                None => return None,
            }
        }
        gone.iter().any(|link| link.prompt).then(|| {
            gone.iter()
                .flat_map(|link| link.keys.iter().cloned())
                .collect()
        })
    }
}

/// Claude Code: `{"type":"user"|"assistant","uuid":…,"message":{…}}`, one
/// entry per content block. Subagents' entries (`isSidechain`) and Claude
/// Code's own notes (`isMeta`) are left out. A compaction writes a `system`
/// `compact_boundary` entry, shown as a step, and then the summary as the
/// user's turn (`isCompactSummary`), which the user did not write. A prompt
/// that follows an earlier entry than the latest takes out the messages
/// after it ([`Chain`]).
pub(super) fn parse(line: &[u8], spot: &Spot, events: &mut Vec<Event>, chain: &mut Chain) {
    let Ok(entry) = serde_json::from_slice::<Entry>(line) else {
        return;
    };
    if entry.is_sidechain != chain.subagent {
        return;
    }
    let start = events.len();
    messages(&entry, events);
    place(&mut events[start..], spot);
    if entry.uuid.is_empty() {
        return;
    }
    let compaction = entry.kind == "system" && entry.subtype.as_deref() == Some("compact_boundary");
    let made = &events[start..];
    let link = Link {
        parent: if compaction {
            entry.logical_parent_uuid.or(entry.parent_uuid)
        } else {
            entry.parent_uuid
        },
        keys: made
            .iter()
            .filter_map(|event| match event {
                Event::Put { key, .. } => Some(key.clone()),
                _ => None,
            })
            .collect(),
        prompt: made.iter().any(|event| {
            matches!(
                event,
                Event::Put {
                    role: Role::User,
                    ..
                }
            )
        }),
    };
    if let Some(keys) = chain.add(entry.uuid, link, compaction) {
        events.insert(start, Event::Rewind { keys });
    }
}

/// The paths in `[Image: source: /tmp/a.png]`, one a part.
fn pictures(content: &Value) -> Vec<String> {
    let parts = content.as_array().into_iter().flatten();
    parts
        .filter_map(|part| {
            let path = part["text"].as_str()?.strip_prefix("[Image: source: ")?;
            Some(path.strip_suffix(']')?.to_owned())
        })
        .collect()
}

/// What is between the words Claude Code puts around it.
fn coordinated(message: &str) -> Option<&str> {
    let (_, told) = message.split_once(":\n")?;
    let own = told.rsplit_once("\n\nAddress this before ");
    Some(own.map_or(told, |(told, _)| told).trim())
}

/// The messages one Claude Code entry makes.
fn messages(entry: &Entry, events: &mut Vec<Event>) {
    if entry.is_meta {
        // Beside a prompt with pictures: where each of them was.
        let paths = pictures(&entry.message["content"]);
        if !paths.is_empty() {
            let key = entry.uuid.clone();
            events.push(Event::Attach { key, paths });
        }
        // What a subagent is told to do next.
        let told = entry.message["content"].as_str();
        let told = told.filter(|_| entry.origin["kind"] == "coordinator");
        if let Some(told) = told.and_then(coordinated) {
            let at = time(entry.timestamp.as_deref());
            events.push(put(entry.uuid.clone(), at, Role::User, told.to_owned()));
        }
        return;
    }
    if entry.is_compact_summary {
        return;
    }
    let at = time(entry.timestamp.as_deref());
    if entry.kind == "system" {
        if entry.subtype.as_deref() == Some("compact_boundary") {
            let trigger = entry.compact_metadata["trigger"].as_str();
            events.push(compacted(entry.uuid.clone(), at, trigger));
        }
        return;
    }
    let id = entry.uuid.clone();
    let content = &entry.message["content"];
    let user_text = |key: String, text: &str, events: &mut Vec<Event>| {
        let text = text.trim();
        if text.starts_with("[Request interrupted by user") {
            events.push(stopped(key, at));
        } else if let Some(command) = slash_command(text) {
            events.push(put(key, at, Role::User, command));
        } else if !text.is_empty() && !CLAUDE_OWN.iter().any(|own| text.starts_with(own)) {
            events.push(put(key, at, Role::User, text.to_owned()));
        }
    };
    match (entry.kind.as_str(), content) {
        ("user", Value::String(text)) => user_text(id, text, events),
        ("user", Value::Array(parts)) => {
            for (i, part) in parts.iter().enumerate() {
                match part["type"].as_str() {
                    Some("text") => user_text(
                        format!("{id}:{i}"),
                        part["text"].as_str().unwrap_or_default(),
                        events,
                    ),
                    Some("tool_result") => {
                        if let Some(call) = part["tool_use_id"].as_str() {
                            let failed = part["is_error"].as_bool().unwrap_or(false);
                            let lines = patch::count(&changed(&entry.tool_use_result));
                            let stamp = entry.timestamp.as_deref();
                            events.push(ended(call, stamp, failed, None, lines));
                            events.extend(started(call, [&entry.tool_use_result["agentId"]]));
                        }
                    }
                    _ => {}
                }
            }
        }
        ("assistant", Value::Array(parts)) => {
            for (i, part) in parts.iter().enumerate() {
                let key = format!("{id}:{i}");
                match part["type"].as_str() {
                    Some("text") => {
                        let text = part["text"].as_str().unwrap_or_default();
                        if entry.is_api_error_message {
                            events.push(failure(key, at, text));
                        } else if !text.trim().is_empty() {
                            events.push(put(key, at, Role::Agent, text.to_owned()));
                        }
                    }
                    Some("thinking") if part["signature"].as_str().is_some_and(is_narration) => {
                        let text = part["thinking"].as_str().unwrap_or_default().trim_end();
                        if !text.is_empty() {
                            events.push(put(key, at, Role::Agent, text.to_owned()));
                        }
                    }
                    Some("tool_use") => {
                        let key = part["id"].as_str().map_or(key, str::to_owned);
                        let name = part["name"].as_str().unwrap_or_default();
                        let stamp = entry.timestamp.as_deref();
                        events.push(acted(key, stamp, name, &part["input"]));
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
}

/// What an edit changed, as its result says:
/// `{"type":"update","filePath":…,"structuredPatch":[…]}`, or for a new
/// file `{"type":"create","filePath":…,"content":…}`.
fn changed(result: &Value) -> Vec<FilePatch> {
    let Some(path) = text(result, &["filePath"]) else {
        return Vec::new();
    };
    if result["type"] == "create" {
        let content = result["content"].as_str().unwrap_or_default();
        return vec![FilePatch::created(path, content)];
    }
    let hunks = patch::structured(&result["structuredPatch"]);
    if hunks.is_empty() {
        return Vec::new();
    }
    vec![FilePatch::of(path, hunks)]
}

/// The step `key`, called in the entry `call`, its result in `result`.
pub(super) fn record(key: &str, call: &Value, result: Option<&Value>) -> Option<Record> {
    let parts = |entry: &Value| entry["message"]["content"].as_array().cloned();
    if call["uuid"] == key {
        let trigger = &call["compactMetadata"]["trigger"];
        return Some(Record {
            input: trigger.clone(),
            ..Record::default()
        });
    }
    let made = parts(call)?.into_iter().enumerate().find(|(i, part)| {
        part["type"] == "tool_use"
            && match part["id"].as_str() {
                Some(id) => id == key,
                None => key == format!("{}:{i}", call["uuid"].as_str().unwrap_or_default()),
            }
    });
    let (_, mut made) = made?;
    let mut record = Record {
        tool: made["name"].as_str().unwrap_or_default().to_owned(),
        input: made["input"].take(),
        ..Record::default()
    };
    if let Some(entry) = result
        && let Some(part) = parts(entry)?.iter().find(|part| part["tool_use_id"] == key)
    {
        let said = step::said(&part["content"]);
        let error = said
            .strip_prefix("<tool_use_error>")
            .and_then(|said| said.strip_suffix("</tool_use_error>"));
        record.said = Some(error.map_or(said.clone(), str::to_owned));
        record.changed = changed(&entry["toolUseResult"]);
    }
    Some(record)
}
