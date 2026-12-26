//! Grok Build's stores.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::Result;
use mphant_protocol::Role;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;

use super::messages::{
    Changes, Event, Place, Spot, Transcript, acted, ended, failure, now, place, put, stopped,
};
use super::reader::Read;
use super::step::{self, Lines, Record, text};
use super::{MAX_LINE, Source, open_read_only, patch};

/// One field of a protobuf message: a number, or bytes (a string, a nested
/// message or a hash).
pub(super) enum Wire<'a> {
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
pub(super) fn proto(mut bytes: &[u8]) -> Vec<(u64, Wire<'_>)> {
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
pub(super) fn hashes<'a>(
    fields: &'a [(u64, Wire<'_>)],
    number: u64,
) -> impl Iterator<Item = String> + 'a {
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
struct Turn {
    request: String,
    at: Option<i64>,
    end: Option<Event>,
}

/// A turn record: `{1: {3: request, 17: {3: started ms}, 1000: {5:
/// {2: outcome, 3: reason, 9: ended ms}}}}`, the outcome 1 when it
/// finished, 2 when it was cancelled and 3 on an error.
fn turn_record(blob: &[u8]) -> Option<Turn> {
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
    Some(Turn {
        request,
        at: started.or(ended).map(secs),
        end,
    })
}

/// The request a user's message in Grok Build's store starts.
fn request_of(message: &Value) -> Option<&str> {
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

/// Where Grok put the pictures of a prompt, as it tells the model in
/// `<image_files>`: `1. /home/me/.grok/…/image-….png`, a line each.
fn pictures(text: &str) -> impl Iterator<Item = String> {
    let listed = text.trim_start().strip_prefix("<image_files>");
    listed.into_iter().flat_map(str::lines).filter_map(|line| {
        let (number, path) = line.split_once(". ")?;
        let numbered = !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit());
        (numbered && path.starts_with('/')).then(|| path.to_owned())
    })
}

/// Whether a Grok Build tool message reports a step that failed, was
/// rejected or was declined.
fn failed(message: &Value) -> bool {
    let (result, outcome) = outcome(message);
    result["isError"].as_bool() == Some(true)
        || outcome
            .as_object()
            .is_some_and(|outcome| !outcome.contains_key("success"))
}

/// What Grok Build itself notes of a step's result, and in it how the step
/// ended: `{"success":{…}}`, `{"failure":{…}}`, `{"rejected":{…}}`.
fn outcome(message: &Value) -> (&Value, &Value) {
    let result = &message["providerOptions"]["cursor"]["highLevelToolCallResult"];
    let outcome = if result["outputDigest"].is_object() {
        &result["outputDigest"]
    } else {
        &result["output"]
    };
    (result, outcome)
}

/// How long a step ran, without the time the user took to allow it.
fn took(message: &Value) -> Option<u64> {
    let (_, outcome) = outcome(message);
    // Beside how it ended there is more, about the sandbox for one.
    let ended = outcome.as_object()?;
    ["localExecutionTimeMs", "executionTime", "durationMs"]
        .iter()
        .find_map(|name| ended.values().find_map(|ended| ended[*name].as_u64()))
}

/// What an edit changed, and in how many lines.
fn changed(message: &Value) -> (Vec<patch::FilePatch>, Option<Lines>) {
    let success = &outcome(message).1["success"];
    let files = text(success, &["path"])
        .zip(text(success, &["diffString", "diff"]))
        .and_then(|(path, diff)| patch::noted(path, diff))
        .unwrap_or_default();
    let number = |name: &str| u32::try_from(success[name].as_u64()?).ok();
    let lines = number("linesAdded")
        .zip(number("linesRemoved"))
        .or_else(|| patch::count(&files));
    (files, lines)
}

/// The step at `place` in the store at `path`.
pub(super) fn record(path: &Path, place: &Place) -> Result<Option<Record>> {
    let db = open_read_only(path)?;
    let message = |spot: &Option<Spot>| -> Result<Option<Value>> {
        let Some(Spot::Blob(hash)) = spot else {
            return Ok(None);
        };
        Ok(blob(&db, hash)?.and_then(|blob| serde_json::from_slice(&blob).ok()))
    };
    let key = place.key.as_str();
    let Some(call) = message(&place.call)? else {
        return Ok(None);
    };
    let made = call["content"].as_array().and_then(|parts| {
        parts.iter().enumerate().find(|(i, part)| {
            part["type"] == "tool-call"
                && match part["toolCallId"].as_str() {
                    Some(id) => id == key,
                    None => key.ends_with(&format!(":{i}")),
                }
        })
    });
    let Some((_, made)) = made else {
        return Ok(None);
    };
    let mut record = Record {
        tool: made["toolName"].as_str().unwrap_or_default().to_owned(),
        input: made["args"].clone(),
        ..Record::default()
    };
    if let Some(result) = message(&place.result)?
        && let Some(part) = result["content"]
            .as_array()
            .and_then(|parts| parts.iter().find(|part| part["toolCallId"] == key))
    {
        let content = &part["experimental_content"];
        record.said = Some(step::said(if content.is_array() {
            content
        } else {
            &part["result"]
        }));
        record.changed = changed(&result).0;
    }
    Ok(Some(record))
}

/// One message of the conversation Grok Build keeps, as the model sees it:
/// `{"role":"user"|"assistant"|"tool","content":[…]}`. The context and
/// reminders Grok adds to the user's turn are left out.
pub(super) fn message_events(key: &str, at: i64, message: &Value, events: &mut Vec<Event>) {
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
                let texts = parts.iter().filter_map(|part| part["text"].as_str());
                let paths: Vec<String> = texts.flat_map(pictures).collect();
                if !paths.is_empty() {
                    let key = key.to_owned();
                    events.push(Event::Attach { key, paths });
                }
            }
        }
        Some("assistant") => {
            for (i, part) in parts.iter().enumerate() {
                match part["type"].as_str() {
                    Some("text") => {
                        let text = part["text"].as_str().unwrap_or_default();
                        if !text.trim().is_empty() {
                            events.push(put(
                                format!("{key}:{i}"),
                                at,
                                Role::Agent,
                                text.to_owned(),
                            ));
                        }
                    }
                    Some("tool-call") => {
                        let call = part["toolCallId"]
                            .as_str()
                            .map_or_else(|| format!("{key}:{i}"), str::to_owned);
                        let name = part["toolName"].as_str().unwrap_or_default();
                        let mut event = acted(call, None, name, &part["args"]);
                        // Grok gives its messages no time of their own.
                        if let Event::Put { at: time, .. } = &mut event {
                            *time = at;
                        }
                        events.push(event);
                    }
                    _ => {}
                }
            }
        }
        Some("tool") => {
            let failed = failed(message);
            for part in parts {
                if let Some(call) = part["toolCallId"].as_str() {
                    let lines = changed(message).1;
                    events.push(ended(call, None, failed, took(message), lines));
                }
            }
        }
        _ => {}
    }
}

/// The root of the conversation a Grok Build store holds now.
fn latest_root(db: &Connection) -> Result<Option<String>> {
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
fn blob(db: &Connection, hash: &str) -> Result<Option<Vec<u8>>> {
    Ok(db
        .prepare_cached("SELECT value FROM cursorDiskKV WHERE key = ?1 AND length(value) <= ?2")?
        .query_row(
            params![format!("agentKv:blob:{hash}"), MAX_LINE as i64],
            |row| Ok(row.get_ref(0)?.as_bytes()?.to_vec()),
        )
        .optional()?)
}

/// Reads one session's store as it grows.
pub(super) struct Reading {
    path: PathBuf,
    db: Option<Connection>,
    /// The root of the conversation last read.
    root: String,
    /// Messages already read.
    seen: HashSet<String>,
    /// The request each user message already read started.
    requests: HashMap<String, String>,
    /// Turn records by blob, as the last root listed them.
    turns: HashMap<String, Option<Turn>>,
    /// The keys of the messages the last root listed, in order.
    listed: Vec<String>,
    /// The keys of what each message read made.
    made: HashMap<String, Vec<String>>,
}

impl Reading {
    pub(super) fn new(path: PathBuf) -> Self {
        Self {
            path,
            db: None,
            root: String::new(),
            seen: HashSet::new(),
            requests: HashMap::new(),
            turns: HashMap::new(),
            listed: Vec::new(),
            made: HashMap::new(),
        }
    }

    pub(super) fn source(&self) -> Source {
        Source::Grok {
            db: self.path.clone(),
        }
    }

    pub(super) fn read(&mut self, transcript: &mut Transcript) -> Result<Read> {
        let Self {
            path,
            db,
            root,
            seen,
            requests,
            turns,
            listed,
            made,
        } = self;
        let mut changes = Changes::default();
        let db = match db {
            Some(db) => db,
            None => db.insert(open_read_only(path)?),
        };
        // Grok writes a new root whenever the conversation changes.
        let Some(latest) = latest_root(db)?.filter(|latest| latest != root) else {
            return Ok(changes.read());
        };
        let Some(top) = blob(db, &latest)? else {
            return Ok(changes.read());
        };
        let fields = proto(&top);
        // The messages the root lists, by blob, each with its key:
        // the same message twice is two messages.
        let mut times: HashMap<String, usize> = HashMap::new();
        let keyed: Vec<(String, String)> = hashes(&fields, 1)
            .map(|hash| {
                let time = times.entry(hash.clone()).or_default();
                let key = match *time {
                    0 => hash.clone(),
                    n => format!("{hash}:{n}"),
                };
                *time += 1;
                (hash, key)
            })
            .collect();
        let mut events = Vec::new();
        // A rewind: the conversation goes back to before one of the
        // user's prompts and on with a new prompt. What the root
        // listed from that prompt on is gone.
        let kept = listed
            .iter()
            .zip(&keyed)
            .take_while(|(old, (_, new))| *old == new)
            .count();
        if kept < listed.len() && kept < keyed.len() && requests.contains_key(&listed[kept]) {
            let now: HashSet<&str> = keyed.iter().map(|(_, key)| key.as_str()).collect();
            let prompt = blob(db, &keyed[kept].0)?.is_some_and(|blob| {
                request_of(&serde_json::from_slice(&blob).unwrap_or_default()).is_some()
            });
            if prompt && listed[kept..].iter().all(|key| !now.contains(key.as_str())) {
                let mut keys = Vec::new();
                for key in listed.drain(kept..) {
                    seen.remove(&key);
                    requests.remove(&key);
                    keys.extend(made.remove(&key).unwrap_or_default());
                }
                events.push(Event::Rewind { keys });
            }
        }
        // A root that only lists less waits for what follows.
        if kept < keyed.len() || kept == listed.len() {
            *listed = keyed.iter().map(|(_, key)| key.clone()).collect();
        }
        let mut records = HashMap::new();
        for hash in hashes(&fields, 8) {
            let turn = match turns.remove(&hash) {
                Some(turn) => turn,
                None => blob(db, &hash)?.and_then(|blob| turn_record(&blob)),
            };
            records.insert(hash, turn);
        }
        *turns = records;
        let by_request: HashMap<&str, &Turn> = turns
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
        let mut request: Option<String> = None;
        for (hash, key) in keyed {
            if let Some(next) = requests.get(&key) {
                start(&mut request, next, &mut events);
                continue;
            }
            if seen.contains(&key) {
                continue;
            }
            let Some(blob) = blob(db, &hash)? else {
                continue;
            };
            seen.insert(key.clone());
            let message: Value = serde_json::from_slice(&blob).unwrap_or_default();
            if let Some(next) = request_of(&message) {
                start(&mut request, next, &mut events);
                requests.insert(key.clone(), next.to_owned());
            }
            let at = request
                .as_deref()
                .and_then(|r| by_request.get(r))
                .and_then(|turn| turn.at)
                .unwrap_or_else(now);
            let from = events.len();
            message_events(&key, at, &message, &mut events);
            place(&mut events[from..], &Spot::Blob(hash));
            let keys = events[from..]
                .iter()
                .filter_map(|event| match event {
                    Event::Put { key, .. } => Some(key.clone()),
                    _ => None,
                })
                .collect();
            made.insert(key, keys);
        }
        events.extend(end(&request));
        for event in events {
            changes.apply(transcript, event);
        }
        *root = latest;
        Ok(changes.read())
    }
}
