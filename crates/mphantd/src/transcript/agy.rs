//! Antigravity's databases: one for each conversation, with a row for each
//! step of it, and one that lists them all.
//!
//! What a step says is a protobuf message, `gemini_coder.Step` in
//! Antigravity's own descriptors, from which the numbers here are taken.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::Result;
use jiff::Timestamp;
use mphant_protocol::{Hunk, Role};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::{Map, Value};

use super::find::{plain_id, reference};
use super::messages::{Changes, Event, Transcript, compacted, failure, now, put, stopped};
use super::past::open;
use super::patch::FilePatch;
use super::reader::Read;
use super::step::{self, Call, Lines, Record};
use super::uses::Wrote;
use super::{AgentSession, MAX_LINE, Source, wire};
use crate::agents;

// ── What a step says ───────────────────────────────────────────────────

/// `CortexStepType`, as far as it matters.
pub(super) const PROMPT: i64 = 14;
pub(super) const ANSWER: i64 = 15;
const ERROR: i64 = 17;
const CHECKPOINT: i64 = 23;
const MESSAGE: i64 = 101;
const TOOL_CALL: i64 = 132;

/// `CortexStepStatus`: of what goes on, and of what did not go well.
const GOES_ON: &[i64] = &[
    1, // pending
    2, // running
    8, // generating
    WAITS, 11, // queued
];
/// It waits for the user.
const WAITS: i64 = 9;
const FAILED: &[i64] = &[
    6,  // canceled
    7,  // error
    12, // interrupted
];

/// `ExecutorTerminationReason`: the user stopped the turn, or refused what the
/// agent wanted to do, which ends it as well.
const CANCELED: u64 = 2;

/// Where things are in a step: `metadata`, and in it when the step was made,
/// was started and ended, the execution it belongs to, and the tool call.
const METADATA: u64 = 5;
const MADE: u64 = 1;
const STARTED: u64 = 32;
const ENDED: u64 = 8;
const EXECUTION: u64 = 12;
const TOOL: &[u64] = &[METADATA, 4, 2];
const ARGUMENTS: &[u64] = &[METADATA, 4, 3];
/// What a tool made: `generic.result`, and in it the message of the tool's
/// own, `exa.cortex.core.tools.RunCommand` or `FileEdit`.
const RESULT: &[u64] = &[140, 2];
const OWN: &[u64] = &[6, 2];
/// What one agent tells another, in a message.
const TOLD: &[u64] = &[114, 2, 10, 1];
/// `error`: in short, and what the user is told.
const FAILURE: u64 = 31;

/// A time in milliseconds since the Unix epoch.
fn millis(message: &[u8], number: u64) -> Option<i64> {
    let time = wire::bytes(message, &[number])?;
    let seconds = i64::try_from(wire::int(time, &[1])?).ok()?;
    let nanos = wire::int(time, &[2]).unwrap_or(0);
    seconds
        .checked_mul(1000)?
        .checked_add(i64::try_from(nanos / 1_000_000).ok()?)
}

/// The arguments of a tool under the names other harnesses have for them:
/// `CommandLine` is `command`.
fn arguments(tool: &str, json: Option<&str>) -> Value {
    fn renamed(value: Value, edits: bool) -> Value {
        match value {
            Value::Array(items) => {
                let items = items.into_iter().map(|item| renamed(item, edits));
                Value::Array(items.collect())
            }
            Value::Object(fields) => {
                let mut named = Map::with_capacity(fields.len());
                for (name, value) in fields {
                    let name = match name.as_str() {
                        "CommandLine" => "command".to_owned(),
                        "Target" if edits => "old_string".to_owned(),
                        "Replacement" if edits => "new_string".to_owned(),
                        name => {
                            let mut plain = String::with_capacity(name.len() + 2);
                            for c in name.chars() {
                                if c.is_ascii_uppercase() && !plain.is_empty() {
                                    plain.push('_');
                                }
                                plain.push(c.to_ascii_lowercase());
                            }
                            plain
                        }
                    };
                    named.insert(name, renamed(value, edits));
                }
                Value::Object(named)
            }
            value => value,
        }
    }
    let given = json.and_then(|json| serde_json::from_str(json).ok());
    renamed(given.unwrap_or_default(), tool == "edit_file")
}

/// A line of a file an edit changed: whether it is new, gone or as it was.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    New,
    Gone,
    Same,
}

/// The whole file as an edit left it, with the lines it took out.
fn sides(own: &[u8]) -> impl Iterator<Item = (Side, &str)> {
    const LINES: &[u64] = &[3, 3];
    let lines = wire::bytes(own, LINES).unwrap_or_default();
    let mut lines = wire::each(lines, 3).peekable();
    std::iter::from_fn(move || {
        let line = lines.next()?;
        let text = wire::text(line, &[1]).unwrap_or_default();
        // The end of the last line counts as one more.
        if text.is_empty() && lines.peek().is_none() {
            return None;
        }
        let side = match wire::int(line, &[2]) {
            Some(1) => Side::New,
            Some(2) => Side::Gone,
            _ => Side::Same,
        };
        Some((side, text))
    })
}

fn count(own: &[u8]) -> Option<Lines> {
    let mut lines = sides(own).peekable();
    lines.peek()?;
    Some(lines.fold((0, 0), |(new, gone), (side, _)| match side {
        Side::New => (new + 1, gone),
        Side::Gone => (new, gone + 1),
        Side::Same => (new, gone),
    }))
}

/// What an edit changed.
fn changed(own: &[u8]) -> Vec<FilePatch> {
    const CONTEXT: usize = 3;
    const CREATED: u64 = 1;
    let Some(path) = wire::text(own, &[2]) else {
        return Vec::new();
    };
    let lines: Vec<(Side, &str)> = sides(own).collect();
    let mut hunks: Vec<Hunk> = Vec::new();
    // The numbers of the next line in the old file and in the new one, and up
    // to where lines are in a hunk already.
    let (mut old, mut new) = (1u32, 1u32);
    let mut shown = 0;
    for (at, (side, _)) in lines.iter().enumerate() {
        if *side != Side::Same {
            let from = at.saturating_sub(CONTEXT).max(shown);
            if hunks.is_empty() || from > shown {
                let before = (at - from) as u32;
                hunks.push(Hunk {
                    old_start: old - before,
                    new_start: new - before,
                    context: String::new(),
                    lines: Vec::new(),
                });
            }
            let hunk = hunks.last_mut().expect("just made");
            // What is the same behind a change goes with it, as far as it does
            // not reach the next one.
            let after = lines[at + 1..].iter().take(CONTEXT);
            let after = after.take_while(|(side, _)| *side == Side::Same).count();
            for (side, text) in &lines[from..=at + after] {
                let mark = match side {
                    Side::New => '+',
                    Side::Gone => '-',
                    Side::Same => ' ',
                };
                hunk.lines.push(format!("{mark}{text}"));
            }
            shown = at + after + 1;
        }
        old += u32::from(*side != Side::New);
        new += u32::from(*side != Side::Gone);
    }
    if hunks.is_empty() {
        return Vec::new();
    }
    let created = wire::int(own, &[1]) == Some(CREATED);
    if created {
        // A side without lines starts at 0.
        hunks[0].old_start = 0;
    }
    vec![FilePatch {
        from: (!created).then(|| path.to_owned()),
        ..FilePatch::of(path, hunks)
    }]
}

/// The tool a step called.
fn tool(step: &[u8]) -> Option<&str> {
    wire::text(step, TOOL)
}

/// The step `idx`, of the kind and with the status its row says. `asked`: the
/// user's last words were `/compact`.
pub(super) fn events(
    idx: i64,
    (kind, status): (i64, i64),
    step: &[u8],
    asked: &mut bool,
    events: &mut Vec<Event>,
) {
    let key = idx.to_string();
    let metadata = wire::bytes(step, &[METADATA]).unwrap_or_default();
    let at = millis(metadata, MADE).map_or_else(now, |at| at / 1000);
    let done = !GOES_ON.contains(&status);
    if let Some(tool) = tool(step) {
        let input = arguments(tool, wire::text(step, ARGUMENTS));
        let result = wire::bytes(step, RESULT).unwrap_or_default();
        let own = wire::bytes(result, OWN).unwrap_or_default();
        let is = |tool: &str| {
            let name = wire::text(result, &[6, 1]).unwrap_or_default();
            name.rsplit('.').next() == Some(tool)
        };
        // A command's exit code, or that it took too long.
        let badly = || [1, 2].iter().any(|&at| wire::int(own, &[at]).is_some());
        let failed = FAILED.contains(&status) || is("RunCommand") && badly();
        let began = millis(metadata, STARTED);
        let mut call = Call::new(tool, &input, began);
        if is("InvokeSubagent") {
            let started = wire::each(own, 2).filter_map(|one| wire::text(one, &[1]));
            call = call.starting(started.map(str::to_owned).collect());
        }
        if done {
            let took = millis(metadata, ENDED).zip(began);
            let took = took.and_then(|(end, begin)| u64::try_from(end - begin).ok());
            let lines = is("FileEdit").then(|| count(own)).flatten();
            call = call.ended(failed, took, lines);
        }
        events.push(Event::Put {
            key: key.clone(),
            at,
            role: Role::Action,
            text: step::title(tool, &input),
            done,
            failed,
            call: Some(Box::new(call)),
            spot: None,
        });
        let on = status == WAITS;
        events.push(Event::Asks { key, on });
        return;
    }
    match kind {
        PROMPT => {
            let prompt = wire::bytes(step, &[19]).unwrap_or_default();
            // Of a step Antigravity cleared only the second is left.
            let said = wire::text(prompt, &[2]).map(str::to_owned);
            let said = said.unwrap_or_else(|| {
                let items = wire::each(prompt, 3);
                items.filter_map(|item| wire::text(item, &[1])).collect()
            });
            *asked = said.split_whitespace().next() == Some("/compact");
            let files: Vec<String> = wire::each(prompt, 9)
                .filter_map(|media| wire::text(media, &[5]))
                .map(from_uri)
                .collect();
            if said.trim().is_empty() && files.is_empty() {
                return;
            }
            events.push(put(key.clone(), at, Role::User, said));
            if !files.is_empty() {
                events.push(Event::Attach { key, paths: files });
            }
        }
        ANSWER => {
            let answer = wire::bytes(step, &[20]).unwrap_or_default();
            let said = wire::text(answer, &[8]).or_else(|| wire::text(answer, &[1]));
            let Some(said) = said.filter(|said| !said.trim().is_empty()) else {
                return;
            };
            events.push(Event::Put {
                key,
                at,
                role: Role::Agent,
                text: said.to_owned(),
                done,
                failed: false,
                call: None,
                spot: None,
            });
        }
        // What a subagent is to do.
        MESSAGE if wire::text(step, &[114, 2, 1]) == Some("Message from Parent Agent") => {
            let said = wire::text(step, TOLD).unwrap_or_default();
            events.push(put(key, at, Role::User, said.to_owned()));
        }
        // Some it only keeps for itself, before it tries again.
        ERROR if wire::int(step, &[24, 5]) == Some(1) => {
            let error = wire::bytes(step, &[24, 3]).unwrap_or_default();
            events.push(failure(key, at, said_of(error)));
        }
        CHECKPOINT if done => {
            let trigger = if std::mem::take(asked) {
                "manual"
            } else {
                "auto"
            };
            events.push(compacted(key, at, Some(trigger)));
        }
        _ => {}
    }
}

/// What a `CortexErrorDetails` says, in short.
fn said_of(error: &[u8]) -> &str {
    let said = [2, 1].iter().find_map(|&at| wire::text(error, &[at]));
    said.unwrap_or("The agent failed.")
}

/// `file:///a%20b` as a path. What is no such address stays as it is.
fn from_uri(uri: &str) -> String {
    let Some(path) = uri.strip_prefix("file://") else {
        return uri.to_owned();
    };
    let mut plain = Vec::with_capacity(path.len());
    let mut rest = path.as_bytes();
    while let Some((&byte, after)) = rest.split_first() {
        rest = after;
        let code = after.get(..2).filter(|_| byte == b'%');
        let code = code.and_then(|code| std::str::from_utf8(code).ok());
        match code.and_then(|code| u8::from_str_radix(code, 16).ok()) {
            Some(code) => {
                plain.push(code);
                rest = &after[2..];
            }
            None => plain.push(byte),
        }
    }
    String::from_utf8(plain).unwrap_or_else(|_| path.to_owned())
}

// ── Following a conversation ───────────────────────────────────────────

/// Where what is new in the database at `path` is written first.
pub(super) fn log(path: &Path) -> PathBuf {
    let mut log = path.as_os_str().to_owned();
    log.push("-wal");
    log.into()
}

/// Whether another program has the database at `path` open, or left it so.
fn is_open(path: &Path) -> bool {
    log(path).exists()
}

/// When a file was written, and its size.
pub(super) type Stamp = (SystemTime, u64);

pub(super) fn stamp(path: &Path) -> Option<Stamp> {
    let meta = fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// The database, and up to which change it was read.
struct Store {
    db: Connection,
    /// SQLite's count of what others changed.
    version: Option<i64>,
    /// Nobody had it open, so that it was opened as one that does not change:
    /// as it was then.
    fixed: Option<Stamp>,
}

/// A step that was read.
struct Seen {
    /// Its kind and when it was made: another one in its place has others.
    made: (i64, Option<i64>),
    /// It may still change.
    goes_on: bool,
    /// The messages it made.
    keys: Vec<String>,
}

fn made(row: &Row) -> rusqlite::Result<(i64, Option<i64>)> {
    let metadata = row.get_ref(1)?.as_blob_or_null()?;
    Ok((row.get(0)?, metadata.and_then(|bytes| millis(bytes, MADE))))
}

/// Reads one conversation as it grows.
pub(super) struct Reading {
    path: PathBuf,
    store: Option<Store>,
    steps: BTreeMap<i64, Seen>,
    /// The user's last words were `/compact`.
    asked: bool,
}

impl Reading {
    pub(super) fn new(path: PathBuf) -> Self {
        Self {
            path,
            store: None,
            steps: BTreeMap::new(),
            asked: false,
        }
    }

    pub(super) fn source(&self) -> Source {
        Source::Agy {
            db: self.path.clone(),
        }
    }

    /// Opens the database, if it is not or somebody has begun to write to it.
    /// Returns whether there is anything new in it.
    fn renew(&mut self) -> Result<bool> {
        let path = &self.path;
        let stale = |store: &Store| {
            let fixed = store.fixed.as_ref();
            fixed.is_some_and(|fixed| is_open(path) || stamp(path).as_ref() != Some(fixed))
        };
        if self.store.as_ref().is_none_or(stale) {
            let fixed = (!is_open(path)).then(|| stamp(path)).flatten();
            self.store = Some(Store {
                db: open(path)?,
                version: None,
                fixed,
            });
        }
        let store = self.store.as_mut().expect("just opened");
        let version = store
            .db
            .query_row("PRAGMA data_version", [], |row| row.get(0))?;
        Ok(store.version.replace(version) != Some(version))
    }

    pub(super) fn read(&mut self, transcript: &mut Transcript) -> Result<Read> {
        let mut changes = Changes::default();
        if !self.renew()? {
            return Ok(changes.read());
        }
        let read = self.changes(transcript, &mut changes);
        if read.is_err() {
            // What was not read is read again.
            self.store = None;
        }
        Ok(match read? {
            true => changes.read(),
            false => Read::Again,
        })
    }

    /// Reads what is new. Returns false when nothing is left of what was read
    /// before.
    fn changes(&mut self, transcript: &mut Transcript, changes: &mut Changes) -> Result<bool> {
        let Self {
            store,
            steps,
            asked,
            ..
        } = self;
        let db = &store.as_ref().expect("it was opened").db;

        // A rewind takes out steps from the end, and the next ones get their
        // numbers.
        let mut there =
            db.prepare_cached("SELECT step_type, metadata FROM steps WHERE idx = ?1")?;
        let mut keys = Vec::new();
        let knew = !steps.is_empty();
        while let Some(last) = steps.last_entry() {
            let now = there.query_row([last.key()], made).optional()?;
            if now == Some(last.get().made) {
                break;
            }
            keys.extend(last.remove().keys);
        }
        if knew && steps.is_empty() {
            return Ok(false);
        }
        if !keys.is_empty() {
            changes.apply(transcript, Event::Rewind { keys });
        }

        const STEP: &str = "SELECT step_type, metadata, idx, status, step_payload FROM steps
             WHERE coalesce(length(step_payload), 0) <= ?2 AND idx";
        let most = MAX_LINE as i64;
        let mut one = db.prepare_cached(&format!("{STEP} = ?1"))?;
        let open: Vec<i64> = (steps.iter())
            .filter(|(_, seen)| seen.goes_on)
            .map(|(idx, _)| *idx)
            .collect();
        for idx in open {
            let mut rows = one.query(params![idx, most])?;
            while let Some(row) = rows.next()? {
                take(row, steps, asked, transcript, changes)?;
            }
        }

        // Of a long conversation only the end is read. Not every step makes a
        // message.
        let first = match steps.last_key_value() {
            Some((last, _)) => last + 1,
            None => {
                let end: Option<i64> =
                    db.query_row("SELECT max(idx) FROM steps", [], |row| row.get(0))?;
                let most = i64::try_from(transcript.most().saturating_mul(4)).unwrap_or(i64::MAX);
                end.map_or(0, |end| end.saturating_sub(most))
            }
        };
        let mut stops = stops(db)?.into_iter().peekable();
        // The turn whose last step was `last` was stopped, if that was not said.
        let stop = |last: i64, steps: &mut BTreeMap<i64, Seen>| {
            let seen = steps.get_mut(&last)?;
            let key = format!("{last}:stopped");
            if seen.keys.contains(&key) {
                return None;
            }
            seen.keys.push(key.clone());
            Some(stopped(key, seen.made.1.map_or_else(now, |at| at / 1000)))
        };
        let mut new = db.prepare_cached(&format!("{STEP} >= ?1 ORDER BY idx"))?;
        let mut rows = new.query(params![first, most])?;
        while let Some(row) = rows.next()? {
            let idx: i64 = row.get(2)?;
            while let Some(last) = stops.next_if(|last| *last < idx) {
                if let Some(event) = stop(last, steps) {
                    changes.apply(transcript, event);
                }
            }
            take(row, steps, asked, transcript, changes)?;
        }
        for event in stops.filter_map(|last| stop(last, steps)) {
            changes.apply(transcript, event);
        }
        Ok(true)
    }
}

/// Reads the step in `row`, and keeps what it made.
fn take(
    row: &Row,
    steps: &mut BTreeMap<i64, Seen>,
    asked: &mut bool,
    transcript: &mut Transcript,
    changes: &mut Changes,
) -> Result<()> {
    let made = made(row)?;
    let (idx, status): (i64, i64) = (row.get(2)?, row.get(3)?);
    let step = row.get_ref(4)?.as_blob_or_null()?.unwrap_or_default();
    let mut said = Vec::new();
    events(idx, (made.0, status), step, asked, &mut said);
    let seen = steps.entry(idx).or_insert_with(|| Seen {
        made,
        goes_on: true,
        keys: Vec::new(),
    });
    seen.goes_on = GOES_ON.contains(&status);
    for event in said {
        if let Event::Put { key, .. } = &event
            && !seen.keys.contains(key)
        {
            seen.keys.push(key.clone());
        }
        changes.apply(transcript, event);
    }
    Ok(())
}

/// The last steps of the turns the user stopped, in order.
fn stops(db: &Connection) -> Result<Vec<i64>> {
    // The rest of a row is all that was set for the turn.
    let mut turns =
        db.prepare_cached("SELECT substr(data, 1, 1024) FROM executor_metadata ORDER BY idx")?;
    let mut turns = turns.query([])?;
    let mut step = db.prepare_cached("SELECT metadata FROM steps WHERE idx = ?1")?;
    let mut stops = Vec::new();
    while let Some(row) = turns.next()? {
        let turn = row.get_ref(0)?.as_blob_or_null()?.unwrap_or_default();
        if wire::int(turn, &[1]) != Some(CANCELED) {
            continue;
        }
        let Ok(last) = i64::try_from(wire::int(turn, &[3]).unwrap_or(0)) else {
            continue;
        };
        // After a rewind another turn may have a step of that number.
        let metadata: Option<Option<Vec<u8>>> =
            step.query_row([last], |row| row.get(0)).optional()?;
        let metadata = metadata.flatten().unwrap_or_default();
        if wire::text(turn, &[9]) == wire::text(&metadata, &[EXECUTION]) {
            stops.push(last);
        }
    }
    stops.sort_unstable();
    Ok(stops)
}

/// The step `key` in the database at `path`.
pub(super) fn record(path: &Path, key: &str) -> Result<Option<Record>> {
    let Ok(idx) = key.parse::<i64>() else {
        return Ok(None);
    };
    let row: Option<(i64, Option<Vec<u8>>)> = open(path)?
        .query_row(
            "SELECT status, step_payload FROM steps WHERE idx = ?1",
            [idx],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((status, Some(step))) = row else {
        return Ok(None);
    };
    let Some(tool) = tool(&step) else {
        // What it kept when it made room is not shown.
        return Ok(Some(Record::default()));
    };
    let result = wire::bytes(&step, RESULT).unwrap_or_default();
    let mut said: Vec<String> = Vec::new();
    said.extend(wire::text(result, &[1]).map(str::to_owned));
    if let Some(error) = wire::bytes(&step, &[FAILURE]) {
        said.push(said_of(error).to_owned());
    }
    said.extend(wire::each(result, 4).map(|media| {
        let kind = wire::text(media, &[1]).unwrap_or("file");
        format!("[{kind}]")
    }));
    Ok(Some(Record {
        input: arguments(tool, wire::text(&step, ARGUMENTS)),
        tool: tool.to_owned(),
        said: (!GOES_ON.contains(&status)).then(|| said.join("\n")),
        changed: wire::bytes(result, OWN).map(changed).unwrap_or_default(),
    }))
}

/// The model and effort of the last answer, `Gemini 4 Neon (High)`, and how
/// full the context is.
pub(super) fn uses(path: &Path, wrote: &mut Wrote) -> Result<()> {
    const MODEL: &[u64] = &[1, 21];
    let db = open(path)?;
    let blob = |query: &str| -> Result<Option<Vec<u8>>> {
        let row = db.query_row(query, [], |row| row.get::<_, Option<Vec<u8>>>(0));
        Ok(row.optional()?.flatten())
    };
    let made = blob("SELECT data FROM gen_metadata ORDER BY idx DESC LIMIT 1")?;
    let said = made.as_deref().and_then(|made| wire::text(made, MODEL));
    let answer = blob("SELECT metadata FROM steps WHERE step_type = 15 ORDER BY idx DESC LIMIT 1")?;
    let at = answer.and_then(|answer| millis(&answer, MADE));
    if let Some((said, at)) = said.zip(at) {
        let at = u64::try_from(at).unwrap_or(0);
        // The list has the effort apart, and so has the screen.
        let (model, effort) = agents::with_effort(said).unwrap_or((said, ""));
        wrote.model = Some((model.to_owned(), at));
        wrote.effort = Some((effort.to_owned(), at));
    }
    (wrote.tokens, wrote.window) = filled(&db)?;
    Ok(())
}

/// The tokens the last answer left in the context, none once that was
/// compacted, and how many its model takes.
fn filled(db: &Connection) -> Result<(Option<u64>, Option<u64>)> {
    /// The steps an answer made, in one field.
    const STEPS: &[u64] = &[2];
    const USAGE: &[u64] = &[1, 4];
    /// Read anew, written, kept by the model and read from there.
    const PARTS: [u64; 4] = [2, 3, 4, 5];
    const WINDOW: &[u64] = &[1, 9, 10, 4];
    let last: Option<i64> = db.query_row("SELECT max(idx) FROM steps", [], |row| row.get(0))?;
    let mut answers = db.prepare("SELECT data FROM gen_metadata ORDER BY idx DESC")?;
    let mut answers = answers.query([])?;
    while let Some(row) = answers.next()? {
        let answer = row.get_ref(0)?.as_blob_or_null()?.unwrap_or_default();
        let usage = wire::bytes(answer, USAGE).unwrap_or_default();
        let tokens: u64 = PARTS.iter().filter_map(|&at| wire::int(usage, &[at])).sum();
        let step = wire::bytes(answer, STEPS).and_then(|steps| wire::numbers(steps).last());
        let step = step.and_then(|step| i64::try_from(step).ok());
        // One that is not done yet or failed has none of it, and a rewind took
        // the steps out of others.
        let Some(step) = step.filter(|step| tokens > 0 && Some(*step) <= last) else {
            continue;
        };
        let compacted: bool = db.query_row(
            "SELECT EXISTS (SELECT 1 FROM steps WHERE step_type = ?1 AND idx > ?2)",
            params![CHECKPOINT, step],
            |row| row.get(0),
        )?;
        return Ok((
            (!compacted).then_some(tokens),
            wire::int(answer, WINDOW).filter(|window| *window > 0),
        ));
    }
    Ok((None, None))
}

// ── A subagent ─────────────────────────────────────────────────────────

/// When the conversation in `db` was begun and what for, if an agent began it:
/// its first step names the conversation and the step of it that did.
pub(super) fn task(root: &Path, db: &Connection) -> Result<Option<(Option<i64>, String)>> {
    const BEGUN_BY: u64 = 40;
    let step = |db: &Connection, idx: i64| -> Result<Option<Vec<u8>>> {
        let row = db.query_row(
            "SELECT step_payload FROM steps WHERE idx = ?1",
            [idx],
            |row| row.get::<_, Option<Vec<u8>>>(0),
        );
        Ok(row.optional()?.flatten())
    };
    let Some(first) = step(db, 0)? else {
        return Ok(None);
    };
    let metadata = wire::bytes(&first, &[METADATA]).unwrap_or_default();
    let parent = wire::text(metadata, &[BEGUN_BY, 1]).filter(|id| plain_id(id));
    let path = parent.map(|parent| place(root, parent));
    let call = match path.filter(|path| path.is_file()) {
        Some(path) => {
            let idx = wire::int(metadata, &[BEGUN_BY, 2]).unwrap_or(0);
            step(&open(&path)?, i64::try_from(idx).unwrap_or(-1))?
        }
        None => None,
    };
    let given = call.as_deref().and_then(|call| {
        let given = arguments(tool(call)?, wire::text(call, ARGUMENTS));
        step::text(&given, &["role"]).map(str::to_owned)
    });
    let told = || wire::text(&first, TOLD).map(str::to_owned);
    let task = given.or_else(told).unwrap_or_default();
    Ok(Some((millis(metadata, MADE), task)))
}

/// The latest step of the conversation in `db` that is a tool's, and whether the
/// conversation ends with an error.
pub(super) fn doing(db: &Connection) -> Result<(Vec<Event>, bool)> {
    let last = db.query_row(
        "SELECT step_type FROM steps ORDER BY idx DESC LIMIT 1",
        [],
        |row| row.get::<_, i64>(0),
    );
    let failed = last.optional()? == Some(ERROR);
    let mut said = Vec::new();
    db.query_row(
        "SELECT idx, status, step_payload FROM steps WHERE step_type = ?1
         ORDER BY idx DESC LIMIT 1",
        [TOOL_CALL],
        |row| {
            let step = row.get_ref(2)?.as_blob_or_null()?.unwrap_or_default();
            events(
                row.get(0)?,
                (TOOL_CALL, row.get(1)?),
                step,
                &mut false,
                &mut said,
            );
            Ok(())
        },
    )
    .optional()?;
    Ok((said, failed))
}

// ── Finding one ────────────────────────────────────────────────────────

/// Where the conversation `id` is kept in Antigravity's folder.
pub(super) fn place(root: &Path, id: &str) -> PathBuf {
    root.join("conversations").join(format!("{id}.db"))
}

/// The conversation the agent `pid` shows: it holds a lock for that one, a
/// file `presence/<id>.lock`, and lets go of it for another.
pub(super) fn noted(root: &Path, pid: u32) -> Option<AgentSession> {
    let locks = root.join("presence").canonicalize().ok()?;
    agents::open_files(pid).into_iter().find_map(|file| {
        let id = file.strip_prefix(&locks).ok()?.to_str()?;
        let id = id.strip_suffix(".lock").filter(|id| plain_id(id))?;
        Some(reference("agy", "id", id))
    })
}

/// One row of the list of conversations.
pub(super) struct Listed {
    pub id: String,
    /// What it is called, by the user or by a model; else none.
    pub title: Option<String>,
    /// How the user began.
    pub words: String,
    pub cwd: String,
    /// When something was last said, in seconds since the Unix epoch.
    pub used_at: u64,
    /// It is a subagent's or one of `agy -p`, or the user put it away.
    pub unlisted: bool,
}

const LIST: &str = "SELECT conversation_id, title, preview, workspace_uris, last_modified_time,
     non_top_level <> 0 OR parent_conversation_id <> '', raw_summary
     FROM conversation_summaries WHERE step_count > 0";

/// None when it has no folder, or is not kept here: the list has those of
/// other programs, too.
fn listed(root: &Path, row: &Row) -> rusqlite::Result<Option<Listed>> {
    let id: String = row.get(0)?;
    let folders: String = row.get(3)?;
    let folders: Vec<String> = serde_json::from_str(&folders).unwrap_or_default();
    let Some(folder) = folders.first().filter(|_| plain_id(&id)) else {
        return Ok(None);
    };
    if !place(root, &id).is_file() {
        return Ok(None);
    }
    let used: String = row.get(4)?;
    let used = used.parse::<Timestamp>().ok();
    // `CascadeTrajectorySummary.annotations.archived`
    let about = row.get_ref(6)?.as_blob_or_null()?.unwrap_or_default();
    let archived = wire::int(about, &[15, 4]) == Some(1);
    Ok(Some(Listed {
        title: Some(row.get(1)?).filter(|title: &String| !title.is_empty()),
        words: row.get(2)?,
        cwd: from_uri(folder),
        used_at: used.map_or(0, |at| u64::try_from(at.as_second()).unwrap_or(0)),
        unlisted: archived || row.get(5)?,
        id,
    }))
}

fn list(root: &Path) -> Result<Option<Connection>> {
    let path = root.join("conversation_summaries.db");
    path.is_file().then(|| open(&path)).transpose()
}

/// The user's conversations, the one used last first, at most `limit`.
pub(super) fn all(root: &Path, limit: usize) -> Result<Vec<Listed>> {
    let Some(db) = list(root)? else {
        return Ok(Vec::new());
    };
    let mut query = db.prepare(&format!("{LIST} ORDER BY last_modified_time DESC"))?;
    let rows = query.query_map([], |row| listed(root, row))?;
    let found = rows
        .filter_map(rusqlite::Result::transpose)
        .filter(|one| one.as_ref().map_or(true, |one| !one.unlisted))
        .take(limit);
    Ok(found.collect::<rusqlite::Result<_>>()?)
}

pub(super) fn one(root: &Path, id: &str) -> Result<Option<Listed>> {
    let Some(db) = list(root)? else {
        return Ok(None);
    };
    let query = format!("{LIST} AND conversation_id = ?1");
    let row = db.query_row(&query, [id], |row| listed(root, row));
    Ok(row.optional()?.flatten())
}
