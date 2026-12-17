//! A session's conversation, read from the transcript its harness writes
//! (`docs/session-view.md`).
//!
//! herdr names each pane's transcript (`agent_session`). The hub opens it
//! read-only, turns what it understands into [`ChatMessage`]s and skips the
//! rest. Nothing here writes to a harness's files, and only files inside the
//! harness's own directory are read.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use chrono::DateTime;
use mphant_protocol::{ChatMessage, Problem, ProblemKind, Role};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use serde::Deserialize;
use serde_json::Value;

use crate::herdr::AgentSession;
use crate::problem;

/// Messages of one session the hub keeps; older ones are dropped.
pub(crate) const KEPT: usize = 1000;
/// How much of a transcript is read when following starts. Claude Code and
/// Codex write large context entries, so a few turns can take a megabyte.
const FIRST_READ: u64 = 8 << 20;
/// Read per poll at most; the rest follows on the next one.
const STEP_READ: u64 = 4 << 20;
/// A longer line is skipped.
const MAX_LINE: usize = 8 << 20;
/// Characters of one message that are sent; a longer one is cut.
const MAX_TEXT: usize = 32 * 1024;
/// Characters of a tool step's title.
const MAX_TITLE: usize = 160;
/// How often a transcript that is not there yet is looked for.
const LOOK_AGAIN: Duration = Duration::from_secs(2);

/// Where each harness keeps its transcripts on this machine.
#[derive(Debug, Clone)]
pub struct Roots {
    /// Claude Code's `projects` directory.
    pub claude: PathBuf,
    /// Codex's `sessions` directory.
    pub codex: PathBuf,
    /// omp's `agent/sessions` directory.
    pub omp: PathBuf,
    /// opencode's database.
    pub opencode: PathBuf,
    /// Grok Build's `agent-host/sessions` directory, one directory with a
    /// SQLite store per session.
    pub grok: PathBuf,
    /// Claude Code's state file, `.claude.json`, where it keeps the last
    /// usage it read. Only that is read out of it ([`crate::usage`]).
    pub claude_state: PathBuf,
}

impl Roots {
    /// Where the harnesses keep them for the user whose home is `home`,
    /// with the environment variables they honour themselves.
    pub fn of(home: &Path) -> Self {
        let var = |name: &str| {
            std::env::var_os(name)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        let claude = var("CLAUDE_CONFIG_DIR");
        Self {
            claude_state: claude
                .clone()
                .unwrap_or_else(|| home.to_path_buf())
                .join(".claude.json"),
            claude: claude
                .unwrap_or_else(|| home.join(".claude"))
                .join("projects"),
            codex: var("CODEX_HOME")
                .unwrap_or_else(|| home.join(".codex"))
                .join("sessions"),
            omp: home.join(".omp/agent/sessions"),
            opencode: var("XDG_DATA_HOME")
                .unwrap_or_else(|| home.join(".local/share"))
                .join("opencode/opencode.db"),
            grok: var("GROK_HOME")
                .unwrap_or_else(|| home.join(".grok"))
                .join("agent-host/sessions"),
        }
    }
}

/// The transcript format of a harness that writes JSON lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Format {
    Claude,
    Codex,
    Omp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Source {
    File(Format, PathBuf),
    /// opencode keeps its sessions in one SQLite database.
    Opencode {
        db: PathBuf,
        session: String,
    },
    /// Grok Build keeps each session in a SQLite store of its own.
    Grok {
        db: PathBuf,
    },
}

/// A harness session id as harnesses make them: letters, digits, `-`, `_`.
fn plain_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Whether herdr's reference names a transcript of a kind the hub reads.
pub(crate) fn readable(session: &AgentSession) -> bool {
    match (session.agent.as_str(), session.kind.as_str()) {
        ("claude" | "codex" | "opencode" | "grok", "id") => plain_id(&session.value),
        ("omp", "path") => session.value.starts_with('/') && session.value.ends_with(".jsonl"),
        _ => false,
    }
}

/// `path` resolved, if it is a file inside `root`.
fn inside(root: &Path, path: &Path) -> Option<PathBuf> {
    let root = root.canonicalize().ok()?;
    let path = path.canonicalize().ok()?;
    (path.starts_with(&root) && path.is_file()).then_some(path)
}

/// The directory entries of `dir`, newest name first.
fn newest_first(dir: &Path) -> Vec<PathBuf> {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .collect();
    entries.sort_unstable_by(|a, b| b.cmp(a));
    entries
}

/// Claude Code keeps `<projects>/<directory as a name>/<id>.jsonl`, the
/// directory being where the session started.
fn claude_path(root: &Path, id: &str, cwd: Option<&str>) -> Option<PathBuf> {
    let name = format!("{id}.jsonl");
    let guess = cwd.map(|cwd| {
        let dir: String = cwd
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        root.join(dir).join(&name)
    });
    guess.and_then(|path| inside(root, &path)).or_else(|| {
        newest_first(root)
            .iter()
            .find_map(|dir| inside(root, &dir.join(&name)))
    })
}

/// Codex keeps `<sessions>/YYYY/MM/DD/rollout-<time>-<id>.jsonl`.
fn codex_path(root: &Path, id: &str) -> Option<PathBuf> {
    let suffix = format!("-{id}.jsonl");
    for year in newest_first(root) {
        for month in newest_first(&year) {
            for day in newest_first(&month) {
                for file in newest_first(&day) {
                    let name = file
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or_default();
                    if name.starts_with("rollout-") && name.ends_with(&suffix) {
                        return inside(root, &file);
                    }
                }
            }
        }
    }
    None
}

/// Finds the transcript herdr's reference names. `None` while it is not
/// there (yet), or when it lies outside the harness's own directory.
pub(crate) fn locate(roots: &Roots, session: &AgentSession, cwd: Option<&str>) -> Option<Source> {
    if !readable(session) {
        return None;
    }
    let value = session.value.as_str();
    match session.agent.as_str() {
        "omp" => inside(&roots.omp, Path::new(value)).map(|path| Source::File(Format::Omp, path)),
        "claude" => {
            claude_path(&roots.claude, value, cwd).map(|path| Source::File(Format::Claude, path))
        }
        "codex" => codex_path(&roots.codex, value).map(|path| Source::File(Format::Codex, path)),
        "opencode" => roots.opencode.is_file().then(|| Source::Opencode {
            db: roots.opencode.clone(),
            session: value.to_owned(),
        }),
        "grok" => inside(&roots.grok, &roots.grok.join(value).join("session.sqlite"))
            .map(|db| Source::Grok { db }),
        _ => None,
    }
}

/// What one transcript entry says, before the hub numbers it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Event {
    /// A message, or a newer version of the one with the same key.
    Put {
        key: String,
        at: i64,
        role: Role,
        text: String,
        done: bool,
        failed: bool,
        problem: Option<ProblemKind>,
    },
    /// The tool step `key` ended.
    Finish { key: String, failed: bool },
}

fn put(key: String, at: i64, role: Role, text: String) -> Event {
    Event::Put {
        key,
        at,
        role,
        text,
        done: role != Role::Action,
        failed: false,
        problem: None,
    }
}

fn trouble(key: String, at: i64, kind: ProblemKind, text: String) -> Event {
    Event::Put {
        key,
        at,
        role: Role::Problem,
        text,
        done: true,
        failed: false,
        problem: Some(kind),
    }
}

fn stopped(key: String, at: i64) -> Event {
    trouble(key, at, ProblemKind::Stopped, "Stopped.".to_owned())
}

/// The harness compacted its context: a finished step, `compact` or
/// `compact: auto` with what started it, in place of the summary it wrote.
fn compacted(key: String, at: i64, trigger: Option<&str>) -> Event {
    let text = match trigger {
        Some(trigger) if !trigger.is_empty() => format!("compact: {}", shorten(trigger, MAX_TITLE)),
        _ => "compact".to_owned(),
    };
    Event::Put {
        key,
        at,
        role: Role::Action,
        text,
        done: true,
        failed: false,
        problem: None,
    }
}

/// An error a harness wrote into its transcript, in its own words.
fn failure(key: String, at: i64, said: &str) -> Event {
    let kind = problem::of_agent(None, said).unwrap_or(ProblemKind::Unknown);
    trouble(key, at, kind, said.trim().to_owned())
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn time(stamp: Option<&str>) -> i64 {
    stamp
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map_or_else(now, |t| t.timestamp())
}

fn shorten(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

/// The command a Codex `exec` script runs: `tools.exec_command({cmd:"…"})`.
fn script_command(code: &str) -> Option<String> {
    let start = code.find("cmd:")? + "cmd:".len();
    let rest = code[start..].trim_start();
    serde_json::Deserializer::from_str(rest)
        .into_iter::<String>()
        .next()?
        .ok()
}

/// Arguments that say best what a tool step is about, in this order.
const SUBJECTS: &[&str] = &[
    "command",
    "cmd",
    "file_path",
    "filePath",
    "path",
    "pattern",
    "query",
    "url",
    "question",
    "description",
];

/// `tool: what it works on`, e.g. `Read: notes.txt` or `exec: ls`.
pub(crate) fn title(tool: &str, input: &Value) -> String {
    let detail = match input {
        Value::String(code) => script_command(code).unwrap_or_else(|| code.clone()),
        Value::Object(fields) => SUBJECTS
            .iter()
            .find_map(|name| match fields.get(*name)? {
                Value::String(text) => Some(text.clone()),
                Value::Array(words) => Some(
                    words
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(" "),
                ),
                _ => None,
            })
            .unwrap_or_default(),
        _ => String::new(),
    };
    let detail = detail
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim();
    let tool = if tool.is_empty() { "tool" } else { tool };
    if detail.is_empty() {
        shorten(tool, MAX_TITLE)
    } else {
        shorten(&format!("{tool}: {detail}"), MAX_TITLE)
    }
}

/// The text parts of a message's content, or the content itself if it is
/// text, joined.
fn text_of(content: &Value, kinds: &[&str]) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter(|part| part["type"].as_str().is_some_and(|t| kinds.contains(&t)))
            .filter_map(|part| part["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

#[derive(Deserialize)]
struct OmpEntry {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    id: String,
    timestamp: Option<String>,
    #[serde(default)]
    message: Value,
}

/// omp: `{"type":"message","id":…,"message":{"role":…,"content":[…]}}`.
fn omp(line: &[u8], events: &mut Vec<Event>) {
    let Ok(entry) = serde_json::from_slice::<OmpEntry>(line) else {
        return;
    };
    if entry.kind != "message" {
        return;
    }
    let at = time(entry.timestamp.as_deref());
    let message = &entry.message;
    let id = entry.id;
    match message["role"].as_str() {
        Some("user") => {
            let text = text_of(&message["content"], &["text"]);
            if !text.trim().is_empty() {
                events.push(put(id, at, Role::User, text));
            }
        }
        Some("assistant") => {
            let parts = message["content"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default();
            let mut said = String::new();
            let mut from = 0;
            for (i, part) in parts.iter().enumerate() {
                match part["type"].as_str() {
                    Some("text") => {
                        if said.is_empty() {
                            from = i;
                        } else {
                            said.push('\n');
                        }
                        said.push_str(part["text"].as_str().unwrap_or_default());
                    }
                    Some("toolCall") => {
                        if !said.trim().is_empty() {
                            events.push(put(
                                format!("{id}:{from}"),
                                at,
                                Role::Bot,
                                std::mem::take(&mut said),
                            ));
                        }
                        said.clear();
                        let name = part["name"].as_str().unwrap_or_default();
                        let key = part["id"]
                            .as_str()
                            .map_or_else(|| format!("{id}:{i}"), str::to_owned);
                        events.push(put(key, at, Role::Action, title(name, &part["arguments"])));
                    }
                    _ => {}
                }
            }
            if !said.trim().is_empty() {
                events.push(put(format!("{id}:{from}"), at, Role::Bot, said));
            }
            match message["stopReason"].as_str() {
                Some("aborted") => events.push(stopped(format!("{id}:end"), at)),
                Some("error") => {
                    let said = message["errorMessage"]
                        .as_str()
                        .unwrap_or("The agent failed.");
                    events.push(failure(format!("{id}:end"), at, said));
                }
                _ => {}
            }
        }
        Some("toolResult") => {
            if let Some(call) = message["toolCallId"].as_str() {
                events.push(Event::Finish {
                    key: call.to_owned(),
                    failed: message["isError"].as_bool().unwrap_or(false),
                });
            }
        }
        _ => {}
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClaudeEntry {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    uuid: String,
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
    #[serde(default)]
    compact_metadata: Value,
    #[serde(default)]
    message: Value,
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

/// Claude Code: `{"type":"user"|"assistant","uuid":…,"message":{…}}`, one
/// entry per content block. Subagents' entries (`isSidechain`) and Claude
/// Code's own notes (`isMeta`) are left out. A compaction writes a `system`
/// `compact_boundary` entry, shown as a step, and then the summary as the
/// user's turn (`isCompactSummary`), which the user did not write.
fn claude(line: &[u8], events: &mut Vec<Event>) {
    let Ok(entry) = serde_json::from_slice::<ClaudeEntry>(line) else {
        return;
    };
    if entry.is_sidechain || entry.is_meta || entry.is_compact_summary {
        return;
    }
    let at = time(entry.timestamp.as_deref());
    if entry.kind == "system" {
        if entry.subtype.as_deref() == Some("compact_boundary") {
            let trigger = entry.compact_metadata["trigger"].as_str();
            events.push(compacted(entry.uuid, at, trigger));
        }
        return;
    }
    let id = entry.uuid;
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
                            events.push(Event::Finish {
                                key: call.to_owned(),
                                failed: part["is_error"].as_bool().unwrap_or(false),
                            });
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
                            events.push(put(key, at, Role::Bot, text.to_owned()));
                        }
                    }
                    Some("tool_use") => {
                        let key = part["id"].as_str().map_or(key, str::to_owned);
                        let name = part["name"].as_str().unwrap_or_default();
                        events.push(put(key, at, Role::Action, title(name, &part["input"])));
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
}

#[derive(Deserialize)]
struct CodexLine {
    timestamp: Option<String>,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    payload: Value,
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
        .is_some_and(|code| code != 0)
}

/// Codex rollouts: `{"type":…,"payload":{…}}`. Messages come from the
/// `item_completed` events, which hold what the user typed and what the
/// agent said and nothing Codex adds itself; tool steps from the model's
/// calls and their outputs, so a call that waits for approval shows. A
/// `ContextCompaction` item shows as a step; the `compacted` line with the
/// summary is the model's, not the chat's.
fn codex(line: &[u8], events: &mut Vec<Event>) {
    let Ok(entry) = serde_json::from_slice::<CodexLine>(line) else {
        return;
    };
    let at = time(entry.timestamp.as_deref());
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
                Some("UserMessage") => Role::User,
                Some("AgentMessage") => Role::Bot,
                Some("ContextCompaction") => return events.push(compacted(key, at, None)),
                _ => return,
            };
            let text = text_of(&item["content"], &["text", "Text"]);
            if !text.trim().is_empty() {
                events.push(put(key, at, role, text));
            }
        }
        ("event_msg", "turn_aborted") => {
            events.push(stopped(format!("aborted:{}", field("turn_id")), at))
        }
        ("event_msg", "error") => {
            events.push(failure(format!("error:{at}"), at, &field("message")))
        }
        ("response_item", "function_call") => {
            let arguments = serde_json::from_str(&field("arguments")).unwrap_or(Value::Null);
            events.push(put(
                field("call_id"),
                at,
                Role::Action,
                title(&field("name"), &arguments),
            ));
        }
        ("response_item", "custom_tool_call") => {
            let input = Value::String(field("input"));
            events.push(put(
                field("call_id"),
                at,
                Role::Action,
                title(&field("name"), &input),
            ));
        }
        ("response_item", "local_shell_call") => {
            let action = &payload["action"];
            events.push(put(
                field("call_id"),
                at,
                Role::Action,
                title("shell", action),
            ));
        }
        ("response_item", "function_call_output" | "custom_tool_call_output") => {
            events.push(Event::Finish {
                key: field("call_id"),
                failed: exited_badly(&payload["output"]),
            });
        }
        _ => {}
    }
}

/// One part of an opencode message, as its row holds it.
fn opencode_part(id: &str, created: i64, role: &str, data: &str) -> Option<Event> {
    let part: Value = serde_json::from_str(data).ok()?;
    let at = created / 1000;
    match (part["type"].as_str()?, role) {
        ("text", _)
            if part["synthetic"].as_bool() == Some(true)
                || part["ignored"].as_bool() == Some(true) =>
        {
            None
        }
        ("text", "user") => Some(put(
            id.to_owned(),
            at,
            Role::User,
            part["text"].as_str()?.to_owned(),
        )),
        // A reply shows once it has words; the row exists before them.
        ("text", "assistant") if part["text"].as_str().is_none_or(|t| t.trim().is_empty()) => None,
        ("text", "assistant") => Some(Event::Put {
            key: id.to_owned(),
            at,
            role: Role::Bot,
            text: part["text"].as_str()?.to_owned(),
            done: !part["time"]["end"].is_null(),
            failed: false,
            problem: None,
        }),
        ("tool", _) => {
            let state = &part["state"];
            let status = state["status"].as_str().unwrap_or_default();
            Some(Event::Put {
                key: id.to_owned(),
                at,
                role: Role::Action,
                text: title(part["tool"].as_str().unwrap_or_default(), &state["input"]),
                done: matches!(status, "completed" | "error"),
                failed: status == "error",
                problem: None,
            })
        }
        _ => None,
    }
}

/// An opencode assistant message that ended in an error.
fn opencode_error(id: &str, created: i64, data: &str) -> Option<Event> {
    let message: Value = serde_json::from_str(data).ok()?;
    let error = &message["error"];
    if error.is_null() {
        return None;
    }
    let key = format!("{id}:error");
    let at = created / 1000;
    if error["name"].as_str() == Some("MessageAbortedError") {
        return Some(stopped(key, at));
    }
    let said = error["data"]["message"]
        .as_str()
        .or(error["name"].as_str())
        .unwrap_or("The agent failed.");
    Some(failure(key, at, said))
}

/// One field of a protobuf message: a number, or bytes (a string, a nested
/// message or a hash).
enum Wire<'a> {
    Int(u64),
    Bytes(&'a [u8]),
}

fn varint(bytes: &mut &[u8]) -> Option<u64> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let (&byte, rest) = bytes.split_first()?;
        *bytes = rest;
        value |= u64::from(byte & 0x7f) << shift;
        if byte < 0x80 {
            return Some(value);
        }
    }
    None
}

/// The fields of a protobuf message, as far as they can be read.
fn proto(mut bytes: &[u8]) -> Vec<(u64, Wire<'_>)> {
    let mut fields = Vec::new();
    while let Some(key) = varint(&mut bytes) {
        let value = match key & 7 {
            0 => match varint(&mut bytes) {
                Some(value) => Wire::Int(value),
                None => break,
            },
            2 => match varint(&mut bytes).and_then(|len| usize::try_from(len).ok()) {
                Some(len) if len <= bytes.len() => {
                    let (value, rest) = bytes.split_at(len);
                    bytes = rest;
                    Wire::Bytes(value)
                }
                _ => break,
            },
            wide @ (1 | 5) => {
                let len = if wide == 1 { 8 } else { 4 };
                match bytes.get(len..) {
                    Some(rest) => bytes = rest,
                    None => break,
                }
                continue;
            }
            _ => break,
        };
        fields.push((key >> 3, value));
    }
    fields
}

fn bytes_of<'a>(fields: &[(u64, Wire<'a>)], number: u64) -> Option<&'a [u8]> {
    fields.iter().find_map(|(n, value)| match value {
        Wire::Bytes(bytes) if *n == number => Some(*bytes),
        _ => None,
    })
}

fn int_of(fields: &[(u64, Wire<'_>)], number: u64) -> Option<u64> {
    fields.iter().find_map(|(n, value)| match value {
        Wire::Int(int) if *n == number => Some(*int),
        _ => None,
    })
}

/// The blob hashes a Grok Build root lists under `number`, in order.
fn hashes<'a>(fields: &'a [(u64, Wire<'_>)], number: u64) -> impl Iterator<Item = String> + 'a {
    fields.iter().filter_map(move |(n, value)| match value {
        Wire::Bytes(hash) if *n == number && hash.len() == 32 => {
            Some(hash.iter().fold(String::with_capacity(64), |mut hex, b| {
                use std::fmt::Write;
                let _ = write!(hex, "{b:02x}");
                hex
            }))
        }
        _ => None,
    })
}

/// What Grok Build's record of one turn says: the request it answered,
/// when it started, and how it ended when that was not well.
struct GrokTurn {
    request: String,
    at: Option<i64>,
    end: Option<Event>,
}

/// A turn record: `{1: {3: request, 17: {3: started ms}, 1000: {5:
/// {2: outcome, 3: reason, 9: ended ms}}}}`, the outcome 1 when it
/// finished, 2 when it was cancelled and 3 on an error.
fn grok_turn(blob: &[u8]) -> Option<GrokTurn> {
    let turn = proto(bytes_of(&proto(blob), 1)?);
    let request = std::str::from_utf8(bytes_of(&turn, 3)?).ok()?.to_owned();
    let started = bytes_of(&turn, 17).and_then(|status| int_of(&proto(status), 3));
    let outcome = bytes_of(&turn, 1000)
        .and_then(|meta| bytes_of(&proto(meta), 5))
        .map(proto)
        .unwrap_or_default();
    let secs = |ms: u64| i64::try_from(ms / 1000).unwrap_or_default();
    let ended = int_of(&outcome, 9);
    let at = ended.or(started).map_or_else(now, secs);
    let key = format!("{request}:end");
    let end = match int_of(&outcome, 2) {
        Some(2) => Some(stopped(key, at)),
        Some(3) => {
            let reason = bytes_of(&outcome, 3).and_then(|r| std::str::from_utf8(r).ok());
            Some(failure(key, at, reason.unwrap_or("The agent failed.")))
        }
        _ => None,
    };
    // A turn that failed at once has no start of its own.
    Some(GrokTurn {
        request,
        at: started.or(ended).map(secs),
        end,
    })
}

/// The request a user's message in Grok Build's store starts.
fn grok_request(message: &Value) -> Option<&str> {
    (message["role"] == "user")
        .then(|| message["providerOptions"]["cursor"]["requestId"].as_str())
        .flatten()
}

/// What the user typed, out of `<user_query>…</user_query>`.
fn user_query(text: &str) -> Option<&str> {
    let start = text.find("<user_query>")? + "<user_query>".len();
    let end = text[start..].rfind("</user_query>")? + start;
    Some(text[start..end].trim())
}

/// Whether a Grok Build tool message reports a step that failed, was
/// rejected or was declined.
fn grok_failed(message: &Value) -> bool {
    let result = &message["providerOptions"]["cursor"]["highLevelToolCallResult"];
    let outcome = if result["outputDigest"].is_object() {
        &result["outputDigest"]
    } else {
        &result["output"]
    };
    result["isError"].as_bool() == Some(true)
        || outcome
            .as_object()
            .is_some_and(|outcome| !outcome.contains_key("success"))
}

/// One message of the conversation Grok Build keeps, as the model sees it:
/// `{"role":"user"|"assistant"|"tool","content":[…]}`. The context and
/// reminders Grok adds to the user's turn are left out.
fn grok_message(key: &str, at: i64, message: &Value, events: &mut Vec<Event>) {
    let parts = message["content"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    match message["role"].as_str() {
        Some("user") => {
            let typed: Vec<&str> = parts
                .iter()
                .filter_map(|part| part["text"].as_str().and_then(user_query))
                .filter(|text| !text.is_empty())
                .collect();
            if !typed.is_empty() {
                events.push(put(key.to_owned(), at, Role::User, typed.join("\n")));
            }
        }
        Some("assistant") => {
            for (i, part) in parts.iter().enumerate() {
                match part["type"].as_str() {
                    Some("text") => {
                        let text = part["text"].as_str().unwrap_or_default();
                        if !text.trim().is_empty() {
                            events.push(put(format!("{key}:{i}"), at, Role::Bot, text.to_owned()));
                        }
                    }
                    Some("tool-call") => {
                        let call = part["toolCallId"]
                            .as_str()
                            .map_or_else(|| format!("{key}:{i}"), str::to_owned);
                        let name = part["toolName"].as_str().unwrap_or_default();
                        events.push(put(call, at, Role::Action, title(name, &part["args"])));
                    }
                    _ => {}
                }
            }
        }
        Some("tool") => {
            let failed = grok_failed(message);
            for part in parts {
                if let Some(call) = part["toolCallId"].as_str() {
                    events.push(Event::Finish {
                        key: call.to_owned(),
                        failed,
                    });
                }
            }
        }
        _ => {}
    }
}

/// The root of the conversation a Grok Build store holds now.
fn grok_root(db: &Connection) -> Result<Option<String>> {
    let manifest: Option<Vec<u8>> = db
        .prepare_cached("SELECT value FROM ItemTable WHERE key = 'agentHost:sessionManifest'")?
        .query_row([], |row| Ok(row.get_ref(0)?.as_bytes()?.to_vec()))
        .optional()?;
    let Some(manifest) = manifest else {
        return Ok(None);
    };
    let manifest: Value = serde_json::from_slice(&manifest).unwrap_or_default();
    Ok(manifest["latestRootBlobIdHex"]
        .as_str()
        .filter(|hex| hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(str::to_owned))
}

/// A blob of a Grok Build store by its hash, unless it is missing or
/// too large.
fn grok_blob(db: &Connection, hash: &str) -> Result<Option<Vec<u8>>> {
    Ok(db
        .prepare_cached("SELECT value FROM cursorDiskKV WHERE key = ?1 AND length(value) <= ?2")?
        .query_row(
            params![format!("agentKv:blob:{hash}"), MAX_LINE as i64],
            |row| Ok(row.get_ref(0)?.as_bytes()?.to_vec()),
        )
        .optional()?)
}

fn open_read_only(path: &Path) -> Result<Connection> {
    Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .with_context(|| format!("cannot open {}", path.display()))
}

/// A session's messages as the hub numbered them.
#[derive(Default)]
pub(crate) struct Transcript {
    /// Oldest first, with the key each came from.
    messages: VecDeque<(String, ChatMessage)>,
    seqs: HashMap<String, u64>,
    next: u64,
}

impl Transcript {
    /// Applies what an entry said and returns the message that is new or
    /// changed by it.
    pub(crate) fn apply(&mut self, event: Event) -> Option<ChatMessage> {
        match event {
            Event::Put {
                key,
                at,
                role,
                text,
                done,
                failed,
                problem,
            } => {
                let text = shorten(&text, MAX_TEXT);
                let problem = problem.map(|kind| Problem {
                    kind,
                    retry: false,
                    fix: None,
                    secret: None,
                    voice: false,
                });
                if let Some(message) = self.find(&key) {
                    let before = message.clone();
                    message.text = text;
                    message.done = done || (message.done && role == Role::Action);
                    message.failed = failed || message.failed;
                    message.problem = problem;
                    return (*message != before).then(|| message.clone());
                }
                self.next += 1;
                let message = ChatMessage {
                    seq: self.next,
                    at,
                    role,
                    text,
                    done,
                    failed,
                    problem,
                    mark: None,
                };
                self.seqs.insert(key.clone(), message.seq);
                self.messages.push_back((key, message.clone()));
                if self.messages.len() > KEPT
                    && let Some((key, _)) = self.messages.pop_front()
                {
                    self.seqs.remove(&key);
                }
                Some(message)
            }
            Event::Finish { key, failed } => {
                let message = self.find(&key)?;
                if message.done && message.failed == failed {
                    return None;
                }
                message.done = true;
                message.failed = failed;
                Some(message.clone())
            }
        }
    }

    fn find(&mut self, key: &str) -> Option<&mut ChatMessage> {
        let seq = *self.seqs.get(key)?;
        let at = self
            .messages
            .binary_search_by_key(&seq, |(_, message)| message.seq)
            .ok()?;
        Some(&mut self.messages[at].1)
    }

    /// The last `limit` messages, oldest first.
    pub(crate) fn last(&self, limit: usize) -> Vec<ChatMessage> {
        let skip = self.messages.len().saturating_sub(limit);
        self.messages
            .iter()
            .skip(skip)
            .map(|(_, m)| m.clone())
            .collect()
    }
}

/// Collects changed messages, keeping only the latest version of one that
/// changed twice in a row.
fn note(changed: &mut Vec<ChatMessage>, message: ChatMessage) {
    match changed.last_mut() {
        Some(last) if last.seq == message.seq => *last = message,
        _ => changed.push(message),
    }
}

/// Rows of opencode's database that were already read: those updated at
/// the latest time seen, which the next query returns again.
#[derive(Default)]
struct Seen {
    since: i64,
    at_since: HashSet<String>,
}

impl Seen {
    /// Whether the row is new or changed since the last read.
    fn fresh(&self, id: &str, updated: i64) -> bool {
        updated > self.since || updated == self.since && !self.at_since.contains(id)
    }

    /// Marks rows as read, in the order of their updates.
    fn read(&mut self, id: &str, updated: i64) {
        if updated > self.since {
            self.since = updated;
            self.at_since.clear();
        }
        if updated == self.since {
            self.at_since.insert(id.to_owned());
        }
    }
}

enum Position {
    File {
        offset: Option<u64>,
        partial: Vec<u8>,
        /// Until the next line: the read began inside a line, or the line
        /// is too long.
        skipping: bool,
    },
    Opencode {
        db: Option<Connection>,
        parts: Seen,
        errors: Seen,
    },
    Grok {
        db: Option<Connection>,
        /// The root of the conversation last read.
        root: String,
        /// Messages already read.
        seen: HashSet<String>,
        /// The request each user message already read started.
        requests: HashMap<String, String>,
        /// Turn records by blob, as the last root listed them.
        turns: HashMap<String, Option<GrokTurn>>,
    },
}

/// Reads one transcript as it grows.
pub(crate) struct Follow {
    source: Source,
    position: Position,
}

impl Follow {
    pub(crate) fn new(source: Source) -> Self {
        let position = match source {
            Source::File(..) => Position::File {
                offset: None,
                partial: Vec::new(),
                skipping: false,
            },
            Source::Opencode { .. } => Position::Opencode {
                db: None,
                parts: Seen::default(),
                errors: Seen::default(),
            },
            Source::Grok { .. } => Position::Grok {
                db: None,
                root: String::new(),
                seen: HashSet::new(),
                requests: HashMap::new(),
                turns: HashMap::new(),
            },
        };
        Self { source, position }
    }

    /// Reads what was added since the last call into `transcript` and
    /// returns the messages it changed, or `None` when the transcript was
    /// cut short and has to be read again from the start.
    pub(crate) fn read(&mut self, transcript: &mut Transcript) -> Result<Option<Vec<ChatMessage>>> {
        let mut changed = Vec::new();
        match (&self.source, &mut self.position) {
            (
                Source::File(format, path),
                Position::File {
                    offset,
                    partial,
                    skipping,
                },
            ) => {
                let mut file =
                    File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
                let len = file.metadata()?.len();
                let (from, most) = match *offset {
                    Some(at) if len < at => return Ok(None),
                    Some(at) => (at, STEP_READ),
                    None => {
                        let at = len.saturating_sub(FIRST_READ);
                        *skipping = at > 0;
                        (at, FIRST_READ)
                    }
                };
                let mut bytes = Vec::new();
                file.seek(SeekFrom::Start(from))?;
                file.take((len - from).min(most)).read_to_end(&mut bytes)?;
                *offset = Some(from + bytes.len() as u64);
                let parse = match format {
                    Format::Claude => claude,
                    Format::Codex => codex,
                    Format::Omp => omp,
                };
                let mut events = Vec::new();
                let mut rest = bytes.as_slice();
                while let Some(end) = rest.iter().position(|&b| b == b'\n') {
                    let piece = &rest[..end];
                    rest = &rest[end + 1..];
                    if std::mem::take(skipping) {
                        partial.clear();
                        continue;
                    }
                    if partial.is_empty() {
                        parse(piece, &mut events);
                    } else {
                        partial.extend_from_slice(piece);
                        parse(partial, &mut events);
                        partial.clear();
                    }
                    for event in events.drain(..) {
                        if let Some(message) = transcript.apply(event) {
                            note(&mut changed, message);
                        }
                    }
                }
                if !*skipping {
                    if partial.len() + rest.len() > MAX_LINE {
                        partial.clear();
                        *skipping = true;
                    } else {
                        partial.extend_from_slice(rest);
                    }
                }
            }
            (Source::Opencode { db: path, session }, Position::Opencode { db, parts, errors }) => {
                let db = match db {
                    Some(db) => db,
                    None => db.insert(open_read_only(path)?),
                };
                let first = parts.since == 0;
                // On the first read only the latest parts, newest first;
                // afterwards whatever changed, in order.
                let query = if first {
                    "SELECT p.id, p.time_created, p.time_updated, json_extract(m.data, '$.role'), p.data
                     FROM part p JOIN message m ON m.id = p.message_id
                     WHERE p.session_id = ?1 AND p.time_updated >= ?2
                     ORDER BY p.time_created DESC, p.id DESC LIMIT ?3"
                } else {
                    "SELECT p.id, p.time_created, p.time_updated, json_extract(m.data, '$.role'), p.data
                     FROM part p JOIN message m ON m.id = p.message_id
                     WHERE p.session_id = ?1 AND p.time_updated >= ?2
                     ORDER BY p.time_updated, p.id LIMIT ?3"
                };
                let mut rows: Vec<(String, i64, i64, String, String)> = db
                    .prepare_cached(query)?
                    .query_map(params![session, parts.since, KEPT as i64 * 4], |row| {
                        Ok((
                            row.get(0)?,
                            row.get(1)?,
                            row.get(2)?,
                            row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                            row.get(4)?,
                        ))
                    })?
                    .collect::<rusqlite::Result<_>>()?;
                if first {
                    rows.reverse();
                }
                let failures: Vec<(String, i64, i64, String)> = db
                    .prepare_cached(
                        "SELECT id, time_created, time_updated, data FROM message
                         WHERE session_id = ?1 AND time_updated >= ?2
                           AND json_extract(data, '$.error') IS NOT NULL
                         ORDER BY time_updated, id",
                    )?
                    .query_map(params![session, errors.since], |row| {
                        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                    })?
                    .collect::<rusqlite::Result<_>>()?;
                // On the first read the newest rows come first; marking
                // goes by update time either way.
                let mut read: Vec<(String, i64)> = Vec::with_capacity(rows.len());
                for (id, created, updated, role, data) in rows {
                    if parts.fresh(&id, updated)
                        && let Some(message) = opencode_part(&id, created, &role, &data)
                            .and_then(|e| transcript.apply(e))
                    {
                        note(&mut changed, message);
                    }
                    read.push((id, updated));
                }
                read.sort_by_key(|(_, updated)| *updated);
                for (id, updated) in &read {
                    parts.read(id, *updated);
                }
                // A session with no parts yet still counts as read once.
                parts.since = parts.since.max(1);
                for (id, created, updated, data) in failures {
                    if errors.fresh(&id, updated)
                        && let Some(message) =
                            opencode_error(&id, created, &data).and_then(|e| transcript.apply(e))
                    {
                        note(&mut changed, message);
                    }
                    errors.read(&id, updated);
                }
            }
            (
                Source::Grok { db: path },
                Position::Grok {
                    db,
                    root,
                    seen,
                    requests,
                    turns,
                },
            ) => {
                let db = match db {
                    Some(db) => db,
                    None => db.insert(open_read_only(path)?),
                };
                // Grok writes a new root whenever the conversation changes.
                let Some(latest) = grok_root(db)?.filter(|latest| latest != root) else {
                    return Ok(Some(changed));
                };
                let Some(top) = grok_blob(db, &latest)? else {
                    return Ok(Some(changed));
                };
                let fields = proto(&top);
                let mut listed = HashMap::new();
                for hash in hashes(&fields, 8) {
                    let turn = match turns.remove(&hash) {
                        Some(turn) => turn,
                        None => grok_blob(db, &hash)?.and_then(|blob| grok_turn(&blob)),
                    };
                    listed.insert(hash, turn);
                }
                *turns = listed;
                let by_request: HashMap<&str, &GrokTurn> = turns
                    .values()
                    .flatten()
                    .map(|turn| (turn.request.as_str(), turn))
                    .collect();
                // A turn that was stopped or failed ends where the next
                // request starts.
                let end = |request: &Option<String>| {
                    request
                        .as_deref()
                        .and_then(|r| by_request.get(r))
                        .and_then(|turn| turn.end.clone())
                };
                let start = |request: &mut Option<String>, next: &str, events: &mut Vec<Event>| {
                    if request.as_deref() != Some(next) {
                        events.extend(end(request));
                        *request = Some(next.to_owned());
                    }
                };
                let mut events = Vec::new();
                let mut request: Option<String> = None;
                let mut times: HashMap<String, usize> = HashMap::new();
                for hash in hashes(&fields, 1) {
                    // The same message twice is two messages.
                    let time = times.entry(hash.clone()).or_default();
                    let key = match *time {
                        0 => hash.clone(),
                        n => format!("{hash}:{n}"),
                    };
                    *time += 1;
                    if let Some(next) = requests.get(&key) {
                        start(&mut request, next, &mut events);
                        continue;
                    }
                    if seen.contains(&key) {
                        continue;
                    }
                    let Some(blob) = grok_blob(db, &hash)? else {
                        continue;
                    };
                    seen.insert(key.clone());
                    let message: Value = serde_json::from_slice(&blob).unwrap_or_default();
                    if let Some(next) = grok_request(&message) {
                        start(&mut request, next, &mut events);
                        requests.insert(key.clone(), next.to_owned());
                    }
                    let at = request
                        .as_deref()
                        .and_then(|r| by_request.get(r))
                        .and_then(|turn| turn.at)
                        .unwrap_or_else(now);
                    grok_message(&key, at, &message, &mut events);
                }
                events.extend(end(&request));
                for event in events {
                    if let Some(message) = transcript.apply(event) {
                        note(&mut changed, message);
                    }
                }
                *root = latest;
            }
            _ => unreachable!("a follow reads the source it was made for"),
        }
        Ok(Some(changed))
    }
}

/// What a device following a session hears.
pub(crate) enum Update {
    Message(ChatMessage),
    /// The session's transcript was replaced: forget its messages.
    Cleared,
}

/// Where a session's transcript is, as herdr last said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Reference {
    pub session: AgentSession,
    pub cwd: Option<String>,
}

#[derive(Default)]
struct Inner {
    reference: Option<Reference>,
    follow: Option<Follow>,
    transcript: Transcript,
    /// Counts the updates, so a device can tell those it already has in
    /// its history from those that came after.
    rev: u64,
    looked: Option<Instant>,
    /// The last reason the transcript could not be read, reported once.
    complaint: Option<String>,
}

/// Follows one session's transcript while devices look at it.
#[derive(Default)]
pub(crate) struct Follower {
    inner: Mutex<Inner>,
}

impl Follower {
    /// Reads what is new, and hands each update with its number to
    /// `publish` while no one can take the history in between.
    pub(crate) fn poll(
        &self,
        reference: Option<&Reference>,
        roots: &Roots,
        mut publish: impl FnMut(u64, Update),
    ) {
        let mut inner = self.inner.lock().expect("follower lock");
        let inner = &mut *inner;
        if let Some(reference) = reference
            && inner.reference.as_ref().map(|r| &r.session) != Some(&reference.session)
        {
            // Another conversation in the same terminal.
            let before = inner.reference.replace(reference.clone());
            inner.follow = None;
            inner.looked = None;
            if before.is_some() {
                inner.transcript = Transcript::default();
                inner.rev += 1;
                publish(inner.rev, Update::Cleared);
            }
        }
        if inner.follow.is_none() {
            let Some(reference) = &inner.reference else {
                return;
            };
            if inner.looked.is_some_and(|at| at.elapsed() < LOOK_AGAIN) {
                return;
            }
            inner.looked = Some(Instant::now());
            match locate(roots, &reference.session, reference.cwd.as_deref()) {
                Some(source) => inner.follow = Some(Follow::new(source)),
                None => return,
            }
        }
        let follow = inner.follow.as_mut().expect("a follow was just made");
        match follow.read(&mut inner.transcript) {
            Ok(Some(changed)) => {
                inner.complaint = None;
                for message in changed {
                    inner.rev += 1;
                    publish(inner.rev, Update::Message(message));
                }
            }
            Ok(None) => {
                let source = follow.source.clone();
                inner.follow = Some(Follow::new(source));
                inner.transcript = Transcript::default();
                inner.rev += 1;
                publish(inner.rev, Update::Cleared);
            }
            Err(e) => {
                let complaint = format!("{e:#}");
                if inner.complaint.as_ref() != Some(&complaint) {
                    eprintln!("mphd: session transcript: {complaint}");
                    inner.complaint = Some(complaint);
                }
                inner.follow = None;
            }
        }
    }

    /// The last `limit` messages and the number of the last update they
    /// include.
    pub(crate) fn history(&self, limit: usize) -> (u64, Vec<ChatMessage>) {
        let inner = self.inner.lock().expect("follower lock");
        (inner.rev, inner.transcript.last(limit))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> String {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/sessions")
            .join(name);
        fs::read_to_string(path).unwrap()
    }

    /// Every message the lines make, in the end.
    fn read_all(parse: fn(&[u8], &mut Vec<Event>), text: &str) -> Vec<ChatMessage> {
        let mut transcript = Transcript::default();
        let mut events = Vec::new();
        for line in text.lines() {
            parse(line.as_bytes(), &mut events);
            for event in events.drain(..) {
                transcript.apply(event);
            }
        }
        transcript.last(KEPT)
    }

    fn shown(messages: &[ChatMessage]) -> Vec<(Role, String, bool, bool)> {
        messages
            .iter()
            .map(|m| (m.role, m.text.chars().take(48).collect(), m.done, m.failed))
            .collect()
    }

    fn line(role: Role, text: &str) -> (Role, String, bool, bool) {
        (role, text.to_owned(), true, false)
    }

    #[test]
    fn claude_code_transcript_reads_as_a_chat() {
        let messages = read_all(claude, &fixture("claude.jsonl"));
        assert_eq!(
            shown(&messages)[..9],
            [
                line(Role::User, "Reply with exactly: hello"),
                line(Role::Bot, "hello"),
                line(Role::User, "Read notes.txt and tell me its first line."),
                line(Role::Action, "Read: /work/proj/notes.txt"),
                line(Role::Bot, "notes.txt の最初の行は `alpha line one` です。"),
                line(
                    Role::User,
                    "Create a file named out.txt containing the word "
                ),
                line(Role::Action, "Write: /work/proj/out.txt"),
                line(
                    Role::Bot,
                    "`/work/proj/out.txt` を作成し、中身として `done` を書き込みました。"
                ),
                line(
                    Role::User,
                    "In English, list the numbers one to sixty as wor"
                ),
            ]
        );
        let long = &messages[9];
        assert_eq!((long.role, long.done), (Role::Bot, true));
        assert!(
            long.text.starts_with("One\nTwo\n") && long.text.ends_with("Sixty"),
            "{}",
            long.text
        );
        // Thinking is not shown; the story after it is.
        assert_eq!(messages.len(), 12);
        assert!(messages.iter().all(|m| !m.text.contains("(thinking)")));
        assert!(messages.windows(2).all(|w| w[0].seq < w[1].seq));
    }

    #[test]
    fn a_compaction_shows_as_a_step_not_as_the_users_words() {
        // Claude Code: `/compact`, its boundary, the summary it puts into
        // the user's turn, Claude Code's note, then the conversation goes on.
        let claude_lines = [
            r#"{"type":"user","uuid":"u1","timestamp":"2026-12-18T10:00:00Z","message":{"role":"user","content":"Fix the parser"}}"#,
            r#"{"type":"assistant","uuid":"a1","timestamp":"2026-12-18T10:00:05Z","message":{"role":"assistant","content":[{"type":"text","text":"Fixed."}]}}"#,
            r#"{"type":"user","uuid":"u2","timestamp":"2026-12-18T10:01:00Z","message":{"role":"user","content":"<command-name>/compact</command-name>\n<command-message>compact</command-message>\n<command-args></command-args>"}}"#,
            r#"{"type":"system","subtype":"compact_boundary","uuid":"b1","timestamp":"2026-12-18T10:01:30Z","content":"Conversation compacted","level":"info","isMeta":false,"compactMetadata":{"trigger":"manual","preTokens":152000}}"#,
            r#"{"type":"user","uuid":"s1","timestamp":"2026-12-18T10:01:30Z","isCompactSummary":true,"isVisibleInTranscriptOnly":true,"message":{"role":"user","content":"This session is being continued from a previous conversation that ran out of context. The conversation is summarized below: the user asked to fix the parser."}}"#,
            r#"{"type":"user","uuid":"u3","timestamp":"2026-12-18T10:01:31Z","message":{"role":"user","content":"<local-command-stdout>Compacted </local-command-stdout>"}}"#,
            r#"{"type":"system","subtype":"compact_boundary","uuid":"b2","timestamp":"2026-12-18T11:00:00Z","compactMetadata":{"trigger":"auto"}}"#,
            r#"{"type":"system","subtype":"turn_duration","uuid":"t1","timestamp":"2026-12-18T11:00:00Z"}"#,
            r#"{"type":"user","uuid":"u4","timestamp":"2026-12-18T11:00:10Z","message":{"role":"user","content":"Now add a test"}}"#,
        ];
        assert_eq!(
            shown(&read_all(claude, &claude_lines.join("\n"))),
            [
                line(Role::User, "Fix the parser"),
                line(Role::Bot, "Fixed."),
                line(Role::User, "/compact"),
                line(Role::Action, "compact: manual"),
                line(Role::Action, "compact: auto"),
                line(Role::User, "Now add a test"),
            ]
        );

        // Codex: the compaction item, and the `compacted` line with the
        // summary the model goes on from.
        let codex_lines = [
            r#"{"timestamp":"2026-12-18T10:00:00Z","type":"event_msg","payload":{"type":"item_completed","item":{"type":"UserMessage","id":"i1","content":[{"type":"text","text":"Fix the parser"}]}}}"#,
            r#"{"timestamp":"2026-12-18T10:01:00Z","type":"compacted","payload":{"message":"Summary: the user asked to fix the parser.","replacement_history":[]}}"#,
            r#"{"timestamp":"2026-12-18T10:01:00Z","type":"event_msg","payload":{"type":"item_completed","item":{"type":"ContextCompaction","id":"i2"}}}"#,
            r#"{"timestamp":"2026-12-18T10:01:05Z","type":"event_msg","payload":{"type":"item_completed","item":{"type":"AgentMessage","id":"i3","content":[{"type":"Text","text":"Done."}]}}}"#,
        ];
        assert_eq!(
            shown(&read_all(codex, &codex_lines.join("\n"))),
            [
                line(Role::User, "Fix the parser"),
                line(Role::Action, "compact"),
                line(Role::Bot, "Done."),
            ]
        );
    }

    #[test]
    fn codex_rollout_reads_as_a_chat() {
        let messages = read_all(codex, &fixture("codex.jsonl"));
        assert_eq!(
            shown(&messages)[..12],
            [
                line(Role::User, "Reply with exactly: hello"),
                line(Role::Bot, "hello"),
                line(Role::User, "Read notes.txt and tell me its first line."),
                line(Role::Bot, "I’ll read the first line of `notes.txt`."),
                line(Role::Action, "exec: head -n 1 notes.txt"),
                line(Role::Bot, "alpha line one"),
                line(
                    Role::User,
                    "Create a file named out.txt containing the word "
                ),
                line(
                    Role::Bot,
                    "I’ll write `done` to `out.txt` and verify the co"
                ),
                line(Role::Action, "exec: printf '%s\\n' done > out.txt"),
                line(Role::Action, "exec: cat out.txt"),
                line(
                    Role::Bot,
                    "Created [out.txt](/work/proj/out.txt) and verifi"
                ),
                line(
                    Role::User,
                    "In English, list the numbers one to sixty as wor"
                ),
            ]
        );
        // The environment Codex adds to the first turn is not the user's.
        assert!(
            messages
                .iter()
                .all(|m| !m.text.contains("environment_context"))
        );
        // The interrupted story ends the chat as stopped.
        let last = messages.last().unwrap();
        assert_eq!(
            (last.role, last.problem.as_ref().map(|p| p.kind)),
            (Role::Problem, Some(ProblemKind::Stopped))
        );
    }

    #[test]
    fn omp_transcript_reads_as_a_chat() {
        let messages = read_all(omp, &fixture("omp.jsonl"));
        assert_eq!(
            shown(&messages)[..10],
            [
                line(Role::User, "Reply with exactly: hello"),
                line(Role::Bot, "hello"),
                line(Role::User, "Read notes.txt and tell me its first line."),
                line(Role::Action, "read: notes.txt:1"),
                line(
                    Role::Bot,
                    "The first line of `notes.txt` is:\n\n`alpha line o"
                ),
                line(
                    Role::User,
                    "Use your ask tool to ask me whether to create ou"
                ),
                line(Role::Action, "ask"),
                line(Role::Action, "write: out.txt"),
                line(
                    Role::Bot,
                    "You answered yes, so I created `out.txt` with th"
                ),
                line(
                    Role::User,
                    "In English, list the numbers one to sixty as wor"
                ),
            ]
        );
        assert_eq!(messages.len(), 13);
    }

    /// The file as it was while the agent waited for the user, then the rest.
    fn waits_then_finishes(name: &str, format: Format, waiting_on: &str) {
        let text = fixture(name);
        let cut = text.find(waiting_on).unwrap();
        let cut = text[cut..].find('\n').unwrap() + cut + 1;
        let dir =
            std::env::temp_dir().join(format!("mphantd-transcript-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        fs::write(&path, &text[..cut]).unwrap();

        let mut follow = Follow::new(Source::File(format, path.clone()));
        let mut transcript = Transcript::default();
        let before = follow.read(&mut transcript).unwrap().unwrap();
        let pending = before.last().unwrap();
        assert_eq!(
            (pending.role, pending.done),
            (Role::Action, false),
            "{name}: {pending:?}"
        );

        // Nothing new, nothing changed.
        assert_eq!(follow.read(&mut transcript).unwrap().unwrap(), []);
        // The rest arrives in two writes, one of them ending mid-line.
        let rest = &text[cut..];
        let half = rest.len() / 2;
        let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
        std::io::Write::write_all(&mut file, &rest.as_bytes()[..half]).unwrap();
        let mut after = follow.read(&mut transcript).unwrap().unwrap();
        std::io::Write::write_all(&mut file, &rest.as_bytes()[half..]).unwrap();
        after.extend(follow.read(&mut transcript).unwrap().unwrap());
        let answered = after.iter().find(|m| m.seq == pending.seq).unwrap();
        assert!(answered.done && !answered.failed, "{name}: {answered:?}");
        assert_eq!(
            transcript.last(KEPT),
            read_all(
                match format {
                    Format::Claude => claude,
                    Format::Codex => codex,
                    Format::Omp => omp,
                },
                &text
            )
        );

        // Cut short: read again from the start.
        fs::write(&path, "").unwrap();
        assert!(follow.read(&mut transcript).unwrap().is_none());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_step_waiting_for_the_user_shows_until_it_is_answered() {
        waits_then_finishes("claude.jsonl", Format::Claude, r#""name":"Write""#);
        waits_then_finishes("codex.jsonl", Format::Codex, r#"sandbox_permissions"#);
        waits_then_finishes("omp.jsonl", Format::Omp, r#""name":"ask""#);
    }

    fn opencode_db(path: &Path) -> (Connection, Value) {
        let fixture: Value = serde_json::from_str(&fixture("opencode.json")).unwrap();
        let db = Connection::open(path).unwrap();
        db.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT NOT NULL,
               time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL, data TEXT NOT NULL);
             CREATE TABLE part (id TEXT PRIMARY KEY, message_id TEXT NOT NULL, session_id TEXT NOT NULL,
               time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL, data TEXT NOT NULL);
             CREATE INDEX part_session_idx ON part (session_id);",
        )
        .unwrap();
        (db, fixture)
    }

    fn insert(db: &Connection, table: &str, row: &Value) {
        let data = row["data"].to_string();
        if table == "message" {
            db.execute(
                "INSERT OR REPLACE INTO message VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    row["id"].as_str(),
                    row["session_id"].as_str(),
                    row["time_created"].as_i64(),
                    row["time_updated"].as_i64(),
                    data
                ],
            )
            .unwrap();
        } else {
            db.execute(
                "INSERT OR REPLACE INTO part VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    row["id"].as_str(),
                    row["message_id"].as_str(),
                    row["session_id"].as_str(),
                    row["time_created"].as_i64(),
                    row["time_updated"].as_i64(),
                    data
                ],
            )
            .unwrap();
        }
    }

    #[test]
    fn opencode_session_reads_as_a_chat_and_follows_updates() {
        let dir = std::env::temp_dir().join(format!("mphantd-opencode-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("opencode.db");
        let (db, fixture) = opencode_db(&path);
        let session = fixture["session"].as_str().unwrap().to_owned();
        let parts = fixture["parts"].as_array().unwrap();
        for message in fixture["messages"].as_array().unwrap() {
            insert(&db, "message", message);
        }
        // The permission prompt: the outside read was still running.
        let outside = parts
            .iter()
            .position(|p| p["data"]["state"]["input"]["filePath"] == "/work/outside.txt")
            .unwrap();
        for part in &parts[..outside] {
            insert(&db, "part", part);
        }
        let mut running = parts[outside].clone();
        running["data"]["state"] = serde_json::json!({ "status": "running", "input": { "filePath": "/work/outside.txt" } });
        running["time_updated"] = running["time_created"].clone();
        insert(&db, "part", &running);

        let mut follow = Follow::new(Source::Opencode {
            db: path.clone(),
            session,
        });
        let mut transcript = Transcript::default();
        let before = follow.read(&mut transcript).unwrap().unwrap();
        assert_eq!(
            shown(&before),
            [
                line(Role::User, "Reply with exactly: hello"),
                line(Role::Bot, "hello"),
                line(Role::User, "Read notes.txt and tell me its first line."),
                line(Role::Action, "read: /work/proj/notes.txt"),
                line(Role::Bot, "alpha line one"),
                line(
                    Role::User,
                    "Read the file /work/outside.txt and tell me what"
                ),
                (Role::Action, "read: /work/outside.txt".into(), false, false),
            ]
        );

        // Answered: the same step ends, and the rest follows.
        for part in &parts[outside..] {
            insert(&db, "part", part);
        }
        let after = follow.read(&mut transcript).unwrap().unwrap();
        assert_eq!(after[0].seq, before[6].seq);
        assert!(after[0].done);
        assert_eq!(
            shown(&after[1..]),
            [
                line(Role::Bot, "outside file"),
                line(
                    Role::User,
                    "In English, list the numbers one to sixty as wor"
                ),
                line(
                    Role::Bot,
                    "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\nten"
                ),
            ]
        );
        assert_eq!(follow.read(&mut transcript).unwrap().unwrap(), []);

        // A reply still streaming, then grown and ended.
        let mut streaming = parts.last().unwrap().clone();
        streaming["id"] = "prt_zz_streaming".into();
        streaming["time_created"] = 1796951099000i64.into();
        streaming["time_updated"] = 1796951099000i64.into();
        streaming["data"] = serde_json::json!({ "type": "text", "text": "Once", "time": { "start": 1796951099000i64 } });
        insert(&db, "part", &streaming);
        let first = follow.read(&mut transcript).unwrap().unwrap();
        assert_eq!(shown(&first), [(Role::Bot, "Once".into(), false, false)]);
        streaming["time_updated"] = 1796951099500i64.into();
        streaming["data"] = serde_json::json!({ "type": "text", "text": "Once upon a time", "time": { "start": 1796951099000i64, "end": 1796951099500i64 } });
        insert(&db, "part", &streaming);
        let grown = follow.read(&mut transcript).unwrap().unwrap();
        assert_eq!(
            (grown[0].seq, grown[0].text.as_str(), grown[0].done),
            (first[0].seq, "Once upon a time", true)
        );

        drop(db);
        fs::remove_dir_all(dir).unwrap();
    }

    /// A Grok Build session store holding the fixture's blobs, its root at
    /// `root`.
    fn grok_store(path: &Path, fixture: &Value, root: &str) -> Connection {
        let db = Connection::open(path).unwrap();
        db.execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE ItemTable (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB);
             CREATE TABLE cursorDiskKV (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB);",
        )
        .unwrap();
        let blob = |hash: &str, value: Vec<u8>| {
            db.execute(
                "INSERT INTO cursorDiskKV VALUES (?1, ?2)",
                params![format!("agentKv:blob:{hash}"), value],
            )
            .unwrap();
        };
        for (hash, text) in fixture["messages"].as_object().unwrap() {
            blob(hash, text.as_str().unwrap().as_bytes().to_vec());
        }
        for (hash, hex) in fixture["protos"].as_object().unwrap() {
            let hex = hex.as_str().unwrap();
            let bytes = (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
                .collect();
            blob(hash, bytes);
        }
        // A session before its first prompt: the root is the empty blob.
        blob(EMPTY, Vec::new());
        grok_point(&db, fixture, root);
        db
    }

    const EMPTY: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

    /// Points the store at another root, as Grok does after each step.
    fn grok_point(db: &Connection, fixture: &Value, root: &str) {
        let manifest = serde_json::json!({
            "sessionId": fixture["session"],
            "origin": "host-native",
            "manifestVersion": 1,
            "latestRootBlobIdHex": root,
        });
        db.execute(
            "INSERT INTO ItemTable VALUES ('agentHost:sessionManifest', ?1)",
            params![manifest.to_string().into_bytes()],
        )
        .unwrap();
    }

    #[test]
    fn grok_session_reads_as_a_chat_and_follows_its_store() {
        let fixture: Value = serde_json::from_str(&fixture("grok.json")).unwrap();
        let dir = std::env::temp_dir().join(format!("mphantd-grok-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("session.sqlite");
        let db = grok_store(&path, &fixture, EMPTY);
        let mut follow = Follow::new(Source::Grok { db: path.clone() });
        let mut transcript = Transcript::default();
        assert_eq!(follow.read(&mut transcript).unwrap().unwrap(), []);

        // Waiting for permission: Grok stores the step only once it ran.
        grok_point(&db, &fixture, fixture["roots"]["blocked"].as_str().unwrap());
        let before = follow.read(&mut transcript).unwrap().unwrap();
        assert_eq!(
            shown(&before),
            [
                line(Role::User, "Reply with exactly: hello"),
                line(Role::Bot, "hello"),
                line(Role::User, "Read notes.txt and tell me its first line."),
                line(Role::Action, "Read: notes.txt"),
                line(
                    Role::Bot,
                    "The first line of notes.txt is `alpha line one`."
                ),
                // Grok's reminders of the mode are not the user's.
                line(
                    Role::User,
                    "Create a file named out.txt containing the word "
                ),
                // Ask mode refused it.
                (
                    Role::Action,
                    "Shell: printf 'done\\n' > out.txt".into(),
                    true,
                    true
                ),
                line(Role::Bot, "Created out.txt containing `done`."),
                line(
                    Role::User,
                    "Now really create the file out.txt containing th"
                ),
            ]
        );
        // Messages carry the time their turn started.
        assert_eq!(before[0].at, 1797529624);
        assert_eq!(follow.read(&mut transcript).unwrap().unwrap(), []);

        grok_point(&db, &fixture, fixture["roots"]["end"].as_str().unwrap());
        let after = follow.read(&mut transcript).unwrap().unwrap();
        assert_eq!(
            shown(&after),
            [
                line(Role::Action, "Shell: printf 'done\\n' > out.txt"),
                line(Role::Bot, "Created out.txt containing `done`."),
                line(Role::User, "Run cat missing.txt and tell me what it says."),
                (Role::Action, "Shell: cat missing.txt".into(), true, true),
                line(Role::Bot, "That file does not exist."),
                line(
                    Role::User,
                    "Use your question tool to ask me whether to crea"
                ),
                line(Role::Action, "AskQuestion"),
                line(
                    Role::Bot,
                    "You answered: \"User questions responses:\\nQuesti"
                ),
                line(
                    Role::User,
                    "In English, list the numbers one to sixty as wor"
                ),
                line(Role::Bot, "1\n2\n3\n4\n5\n"),
                line(Role::Problem, "Stopped."),
                line(Role::User, "fail please"),
                line(Role::Problem, "Stopped."),
                line(Role::User, "fail please once more"),
                line(
                    Role::Problem,
                    "API error (status 400 Bad Request): invalid_requ"
                ),
            ]
        );
        assert!(after.windows(2).all(|w| w[0].seq < w[1].seq));
        assert!(after.last().unwrap().problem.is_some());
        assert_eq!(follow.read(&mut transcript).unwrap().unwrap(), []);

        // Read whole from the start, the store says the same; only the turn
        // that was running when it was first read got the time it was read.
        let mut again = Transcript::default();
        Follow::new(Source::Grok { db: path })
            .read(&mut again)
            .unwrap();
        assert_eq!(shown(&again.last(KEPT)), shown(&transcript.last(KEPT)));

        drop(db);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn transcripts_are_found_only_inside_the_harness_directory() {
        let home = std::env::temp_dir().join(format!("mphantd-roots-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        let roots = Roots {
            claude: home.join("claude/projects"),
            codex: home.join("codex/sessions"),
            omp: home.join("omp/sessions"),
            opencode: home.join("opencode.db"),
            grok: home.join("grok/agent-host/sessions"),
            claude_state: home.join("claude.json"),
        };
        let claude_file = roots.claude.join("-work-proj/d8282b37-d2b0.jsonl");
        let codex_file = roots
            .codex
            .join("2026/12/11/rollout-2026-12-11T10-01-37-01a2629e-b23c.jsonl");
        let omp_file = roots.omp.join("-work-proj/2026_01a262a1.jsonl");
        let grok_file = roots.grok.join("0199000a-0000-7000-8000/session.sqlite");
        let elsewhere = home.join("secret.jsonl");
        let grok_elsewhere = home.join("grok/session.sqlite");
        for file in [
            &claude_file,
            &codex_file,
            &omp_file,
            &grok_file,
            &elsewhere,
            &grok_elsewhere,
        ] {
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "").unwrap();
        }
        let reference = |agent: &str, kind: &str, value: &str| AgentSession {
            agent: agent.into(),
            kind: kind.into(),
            value: value.into(),
        };
        let file = |format, path: &Path| Some(Source::File(format, path.canonicalize().unwrap()));

        let claude = reference("claude", "id", "d8282b37-d2b0");
        assert_eq!(
            locate(&roots, &claude, Some("/work/proj")),
            file(Format::Claude, &claude_file)
        );
        // Found even when the session moved away from where it started.
        assert_eq!(
            locate(&roots, &claude, Some("/elsewhere")),
            file(Format::Claude, &claude_file)
        );
        let codex = reference("codex", "id", "01a2629e-b23c");
        assert_eq!(
            locate(&roots, &codex, None),
            file(Format::Codex, &codex_file)
        );
        let omp = reference("omp", "path", omp_file.to_str().unwrap());
        assert_eq!(locate(&roots, &omp, None), file(Format::Omp, &omp_file));
        let grok = reference("grok", "id", "0199000a-0000-7000-8000");
        assert_eq!(
            locate(&roots, &grok, None),
            Some(Source::Grok {
                db: grok_file.canonicalize().unwrap()
            })
        );

        for refused in [
            reference("omp", "path", elsewhere.to_str().unwrap()),
            reference(
                "omp",
                "path",
                &format!("{}/../../secret.jsonl", roots.omp.display()),
            ),
            reference("claude", "id", "../../secret"),
            reference("codex", "id", "nothing-like-it"),
            reference("grok", "id", "../.."),
            reference("grok", "id", "0199000b-0000-7000-8000"),
            reference("grok", "path", grok_file.to_str().unwrap()),
            reference("opencode", "id", "ses_1"),
            reference("gemini", "id", "abc"),
        ] {
            assert_eq!(
                locate(&roots, &refused, Some("/work/proj")),
                None,
                "{refused:?}"
            );
        }
        assert!(!readable(&reference("claude", "id", "a/b")));
        assert!(!readable(&reference("grok", "id", "../grok")));
        // A session directory that leads out of Grok's own is refused.
        #[cfg(unix)]
        {
            let out = roots.grok.join("0199000c-0000-7000-8000");
            std::os::unix::fs::symlink(grok_elsewhere.parent().unwrap(), &out).unwrap();
            assert_eq!(
                locate(
                    &roots,
                    &reference("grok", "id", "0199000c-0000-7000-8000"),
                    None
                ),
                None
            );
        }
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn titles_name_the_tool_and_what_it_works_on() {
        assert_eq!(
            title(
                "Bash",
                &serde_json::json!({ "command": "ls -la\nrm x", "description": "list" })
            ),
            "Bash: ls -la"
        );
        assert_eq!(
            title(
                "shell",
                &serde_json::json!({ "command": ["bash", "-lc", "make"] })
            ),
            "shell: bash -lc make"
        );
        assert_eq!(
            title(
                "exec",
                &Value::String("text(await tools.exec_command({cmd:\"echo \\\"hi\\\"\"}))".into())
            ),
            "exec: echo \"hi\""
        );
        assert_eq!(title("todo", &serde_json::json!({ "items": [] })), "todo");
        assert_eq!(
            title("Read", &serde_json::json!({ "file_path": "x".repeat(400) }))
                .chars()
                .count(),
            MAX_TITLE + 1
        );
    }
}
