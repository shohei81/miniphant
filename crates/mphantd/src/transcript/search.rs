//! Finds conversations by what was said in them.
//!
//! The bytes a harness wrote are searched before anything is parsed. What the
//! words are found in is parsed then, and counts if the user or the agent said
//! it: most of what a transcript holds is what tools put out.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::Instant;

use anyhow::{Result, bail};
use grep_matcher::Matcher;
use grep_regex::{RegexMatcher, RegexMatcherBuilder};
use mphant_protocol::{Conversation, FoundConversation, MAX_CONVERSATIONS, Role};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::find::codex_history;
use super::messages::{Event, Spot, Transcript, present, put, text_of};
use super::past::{Past, codex_store, open};
use super::reader::Reader;
use super::{Format, MAX_LINE, agy, grok, opencode};
use crate::search::cut;

/// Threads that search at once, at most: the hub has other things to do.
const MAX_THREADS: usize = 4;

/// Read of a file at once.
const PIECE: usize = 1 << 20;

/// What is looked for, as the harnesses write it down and as it was said.
struct Words {
    json: RegexMatcher,
    said: RegexMatcher,
}

impl Words {
    fn new(query: &str) -> Result<Self> {
        let any_case = !query.chars().any(char::is_uppercase);
        let matcher = |pattern: &str| {
            RegexMatcherBuilder::new()
                .case_insensitive(any_case)
                .build(pattern)
        };
        let mut json: String = query.chars().map(quoted).collect();
        if !query.is_ascii() {
            json.push('|');
            json.extend(query.chars().map(|c| match c {
                '\0'..='\x7f' => quoted(c),
                c => escaped(c, any_case),
            }));
        }
        Ok(Self {
            json: matcher(&json)?,
            said: matcher(&query.chars().map(literal).collect::<String>())?,
        })
    }
}

/// The pattern for the character itself.
fn literal(c: char) -> String {
    format!(r"\x{{{:x}}}", u32::from(c))
}

/// The pattern for a character in a JSON string.
fn quoted(c: char) -> String {
    match c {
        '"' | '\\' => format!(r"\\{}", literal(c)),
        '/' => r"\\?/".to_owned(),
        '\n' => r"\\n".to_owned(),
        '\r' => r"\\r".to_owned(),
        '\t' => r"\\t".to_owned(),
        c => literal(c),
    }
}

/// The pattern for a character that JSON has as `\uXXXX`, with `any_case` also
/// for its capital letter.
fn escaped(c: char, any_case: bool) -> String {
    let code = |c: char| -> String {
        let units = c.encode_utf16(&mut [0; 2]).to_vec();
        units.iter().map(|unit| format!(r"\\u{unit:04x}")).collect()
    };
    let mut capital = c.to_uppercase();
    match (capital.next(), capital.next()) {
        (Some(capital), None) if any_case && capital != c => {
            format!("(?i:{}|{})", code(c), code(capital))
        }
        _ => format!("(?i:{})", code(c)),
    }
}

/// What tells the lines of a transcript apart without parsing them. In what
/// somebody said the quotes are escaped.
struct Marks {
    /// Any line.
    line: RegexMatcher,
    /// Claude Code's of a tool's result, and those with a text in them.
    result: RegexMatcher,
    text: RegexMatcher,
    omp_result: RegexMatcher,
    /// Codex's of what was said, and of a rewind.
    item: RegexMatcher,
}

impl Marks {
    fn new() -> Result<Self> {
        Ok(Self {
            line: RegexMatcher::new(r"\{")?,
            result: RegexMatcher::new(r#""type":"tool_result""#)?,
            text: RegexMatcher::new(r#""type":"text""#)?,
            omp_result: RegexMatcher::new(r#""message":\{"role":"toolResult""#)?,
            item: RegexMatcher::new(r#""(item_completed|thread_rolled_back)""#)?,
        })
    }
}

/// Opens a database that holds one conversation. It is read from start to end
/// first: SQLite asks for one page after the other, which takes many times as
/// long while the system has none of them in memory.
fn open_whole(path: &Path) -> Result<Connection> {
    io::copy(&mut File::open(path)?, &mut io::sink())?;
    open(path)
}

/// What of a line of Claude Code's, omp's or pi's tells its place among the
/// others.
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Link {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    uuid: String,
    parent_uuid: Option<String>,
    #[serde(default)]
    is_sidechain: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    id: String,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    parent_id: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    active_leaf_id: Option<Option<String>>,
}

/// A search under way.
struct Search<'a> {
    words: Words,
    marks: Marks,
    given_up: &'a AtomicBool,
    until: Instant,
}

/// Where the words were said in a conversation.
struct Said {
    text: String,
    role: Role,
    messages: u32,
}

impl Past {
    /// The conversations in which the user or the agent said `query`, as
    /// [`mphant_protocol::Command::FindConversations`] says, as far as there is
    /// time for it, and whether there may be more. Blocks.
    pub fn search(
        &self,
        query: &str,
        limit: usize,
        until: Instant,
        given_up: &AtomicBool,
    ) -> Result<(Vec<FoundConversation>, bool)> {
        if query.is_empty() {
            return Ok((Vec::new(), false));
        }
        let search = Search {
            words: Words::new(query)?,
            marks: Marks::new()?,
            given_up,
            until,
        };
        let kept = self.kept(MAX_CONVERSATIONS as usize);
        // Threads take the conversations in order, so that those used last are
        // looked at when there is enough or no time is left.
        let next = AtomicUsize::new(0);
        let found = Mutex::new(Vec::new());
        let work = || {
            let mut buffer = Vec::new();
            while !search.over() && found.lock().expect("found lock").len() <= limit {
                let at = next.fetch_add(1, Ordering::Relaxed);
                let Some((conversation, path)) = kept.get(at) else {
                    break;
                };
                // One that cannot be read does not end the search.
                if let Ok(Some(said)) = search.look(self, conversation, path, &mut buffer) {
                    let one = FoundConversation {
                        conversation: conversation.clone(),
                        text: said.text,
                        role: said.role,
                        messages: said.messages,
                    };
                    found.lock().expect("found lock").push((at, one));
                }
            }
        };
        let threads = thread::available_parallelism().map_or(1, |n| n.get().div_ceil(2));
        thread::scope(|scope| {
            for _ in 0..threads.min(MAX_THREADS).min(kept.len()) {
                scope.spawn(work);
            }
        });
        if given_up.load(Ordering::Relaxed) {
            bail!("the search was cancelled");
        }
        let mut found = found.into_inner().expect("found lock");
        found.sort_unstable_by_key(|(at, _)| *at);
        let more = found.len() > limit || search.over();
        found.truncate(limit);
        Ok((found.into_iter().map(|(_, one)| one).collect(), more))
    }
}

impl Search<'_> {
    /// Nobody waits for it any more, or its time is up.
    fn over(&self) -> bool {
        self.given_up.load(Ordering::Relaxed) || Instant::now() >= self.until
    }

    /// Looks through one conversation, kept in the file `path`. Also none when
    /// the search is over before that is known.
    fn look(
        &self,
        past: &Past,
        one: &Conversation,
        path: &Path,
        buffer: &mut Vec<u8>,
    ) -> Result<Option<Said>> {
        match one.agent.as_str() {
            "claude" => self.file(Format::Claude, path, buffer),
            "omp" | "pi" => self.file(Format::Omp, path, buffer),
            "codex" if path.exists() => self.file(Format::Codex, path, buffer),
            "codex" => self.packed(past, &one.id),
            "opencode" => self.opencode(path, &one.id),
            "grok" => self.grok(path),
            "agy" => self.antigravity(path),
            _ => Ok(None),
        }
    }

    /// Whether somebody said the words in one of `events`.
    fn is_in(&self, events: &[Event]) -> bool {
        events.iter().any(|event| match event {
            Event::Put {
                role: Role::User | Role::Agent,
                text,
                ..
            } => self.words.said.is_match(text.as_bytes()).unwrap_or(false),
            _ => false,
        })
    }

    /// The last message with the words, and how many there are.
    fn told(&self, transcript: &Transcript) -> Option<Said> {
        let mut last = None;
        let mut messages = 0;
        for message in transcript.all() {
            if let Role::User | Role::Agent = message.role
                && let Ok(Some(at)) = self.words.said.find(message.text.as_bytes())
            {
                last = Some((message, at.start()));
                messages += 1;
            }
        }
        let (message, at) = last?;
        let from = message.text[..at].rfind('\n').map_or(0, |end| end + 1);
        let line = message.text[from..].split('\n').next()?;
        Some(Said {
            text: cut(line.as_bytes(), at - from),
            role: message.role,
            messages,
        })
    }

    /// A transcript of JSON lines.
    fn file(&self, format: Format, path: &Path, buffer: &mut Vec<u8>) -> Result<Option<Said>> {
        const NOWHERE: Spot = Spot::Line { at: 0, len: 0 };
        let mut parts = match format {
            Format::Codex => codex_history(path),
            _ => Vec::new(),
        };
        parts.push((path.to_owned(), u64::MAX));
        let has = |mark: &RegexMatcher, line: &[u8]| mark.is_match(line).unwrap_or(false);
        let marks = &self.marks;
        // What a tool put out, which only has a place in the conversation.
        let is_output = |line: &[u8]| match format {
            Format::Claude => has(&marks.result, line) && !has(&marks.text, line),
            Format::Codex => !has(&marks.item, line),
            Format::Omp => has(&marks.omp_result, line),
        };

        let mut events = Vec::new();
        let mut said = false;
        for (part, len) in &parts {
            let file = File::open(part)?.take(*len);
            said = said
                || self.lines(file, &self.words.json, buffer, |line| {
                    events.clear();
                    if !is_output(line) {
                        Reader::new(format).parse(line, &NOWHERE, &mut events);
                    }
                    self.is_in(&events)
                })?;
        }
        if !said {
            return Ok(None);
        }

        // Only the whole of it tells what a rewind took out.
        let mut transcript = Transcript::whole(None);
        let mut reader = Reader::new(format);
        if let Reader::Omp(tree) = &mut reader {
            tree.whole = true;
        }
        let mark = match format {
            Format::Codex => &marks.item,
            _ => &marks.line,
        };
        events.clear();
        for (part, len) in &parts {
            self.lines(File::open(part)?.take(*len), mark, buffer, |line| {
                if is_output(line)
                    && let Ok(link) = serde_json::from_slice::<Link>(line)
                    && let Ok(link) = serde_json::to_vec(&link)
                {
                    reader.parse(&link, &NOWHERE, &mut events);
                } else {
                    reader.parse(line, &NOWHERE, &mut events);
                }
                for event in events.drain(..) {
                    transcript.apply(event);
                }
                false
            })?;
        }
        if self.over() {
            return Ok(None);
        }
        Ok(self.told(&transcript))
    }

    /// Hands every line that `mark` is in to `is_it`, until it says so. A line too
    /// long to be shown is skipped, and so is one that is still written.
    fn lines(
        &self,
        mut file: impl Read,
        mark: &RegexMatcher,
        buffer: &mut Vec<u8>,
        mut is_it: impl FnMut(&[u8]) -> bool,
    ) -> Result<bool> {
        // How much of the buffer holds a line whose end was not read yet.
        let mut begun = 0;
        let mut skipping = false;
        loop {
            if self.over() {
                return Ok(false);
            }
            if buffer.len() < begun + PIECE {
                buffer.resize(begun + PIECE, 0);
            }
            let read = file.read(&mut buffer[begun..])?;
            if read == 0 {
                return Ok(false);
            }
            let end = begun + read;
            let is_end = |&b: &u8| b == b'\n';
            let Some(last) = buffer[begun..end].iter().rposition(is_end) else {
                begun = if skipping { 0 } else { end };
                if begun > MAX_LINE {
                    (begun, skipping) = (0, true);
                }
                continue;
            };
            let whole = begun + last + 1;
            let mut lines = &buffer[..whole];
            if std::mem::take(&mut skipping) {
                let first = lines.iter().position(is_end).unwrap_or_default();
                lines = &lines[first + 1..];
            }
            while let Some(at) = mark.find(lines)? {
                let from = lines[..at.start()].iter().rposition(is_end);
                let from = from.map_or(0, |end| end + 1);
                let rest = &lines[at.end()..];
                let len = rest.iter().position(is_end).unwrap_or(rest.len());
                if is_it(&lines[from..at.end() + len]) {
                    return Ok(true);
                }
                if self.over() {
                    return Ok(false);
                }
                lines = rest.get(len + 1..).unwrap_or_default();
            }
            buffer.copy_within(whole..end, 0);
            begun = end - whole;
        }
    }

    /// Of a thread whose rollout is packed Codex still has what was said in its
    /// own history, which it shows the thread from.
    fn packed(&self, past: &Past, id: &str) -> Result<Option<Said>> {
        let Some(db) = codex_store(&past.roots, "thread_history")? else {
            return Ok(None);
        };
        let mut query = db.prepare(
            "SELECT item_json, item_type IN ('userMessage', 'agentMessage'), rollout_ordinal
             FROM thread_items WHERE thread_id = ?1 ORDER BY rollout_ordinal",
        )?;
        let mut rows = query.query([id])?;
        let mut transcript = Transcript::whole(None);
        while let Some(row) = rows.next()? {
            let item = row.get_ref(0)?.as_bytes()?;
            if row.get(1)? && self.words.json.is_match(item)? {
                let item: Value = serde_json::from_slice(item)?;
                let key = row.get::<_, i64>(2)?.to_string();
                transcript.apply(match item["type"].as_str() {
                    Some("userMessage") => {
                        put(key, 0, Role::User, text_of(&item["content"], &["text"]))
                    }
                    _ => put(key, 0, Role::Agent, text_of(&item["text"], &[])),
                });
            }
            if self.over() {
                return Ok(None);
            }
        }
        Ok(self.told(&transcript))
    }

    fn opencode(&self, path: &Path, id: &str) -> Result<Option<Said>> {
        let db = open(path)?;
        let mut query = db.prepare(
            "SELECT p.data, p.id, json_extract(m.data, '$.role')
             FROM message m JOIN part p ON p.message_id = m.id
             WHERE m.session_id = ?1 ORDER BY m.time_created, m.id, p.id",
        )?;
        let mut rows = query.query([id])?;
        let mut transcript = Transcript::whole(None);
        while let Some(row) = rows.next()? {
            let part = row.get_ref(0)?.as_str()?;
            if self.words.json.is_match(part.as_bytes())? {
                let (id, role): (String, String) = (row.get(1)?, row.get(2)?);
                if let Some(event) = opencode::part_event(&id, 0, &role, part) {
                    transcript.apply(event);
                }
            }
            if self.over() {
                return Ok(None);
            }
        }
        Ok(self.told(&transcript))
    }

    /// The conversation is what the latest root lists: a rewind makes another
    /// one.
    fn grok(&self, path: &Path) -> Result<Option<Said>> {
        let db = open_whole(path)?;
        let Some(root) = grok::latest_root(&db)? else {
            return Ok(None);
        };
        let root = grok::blob(&db, &root)?.unwrap_or_default();
        let mut transcript = Transcript::whole(None);
        let mut events = Vec::new();
        for (at, hash) in grok::hashes(&root, 1).enumerate() {
            let message = grok::blob(&db, &hash)?.unwrap_or_default();
            if self.words.json.is_match(&message)? {
                let message = serde_json::from_slice(&message)?;
                grok::message_events(&at.to_string(), 0, &message, &mut events);
                for event in events.drain(..) {
                    transcript.apply(event);
                }
            }
            if self.over() {
                return Ok(None);
            }
        }
        Ok(self.told(&transcript))
    }

    /// Its tools' steps are of other kinds. A rewind takes steps out. The `+`
    /// keeps SQLite from the index of the kinds, which has them in no order: it
    /// would read all of them before the first.
    fn antigravity(&self, path: &Path) -> Result<Option<Said>> {
        let db = open_whole(path)?;
        let mut query = db.prepare(
            "SELECT step_payload, idx, step_type, status FROM steps
             WHERE +step_type IN (?1, ?2) AND length(step_payload) <= ?3 ORDER BY idx",
        )?;
        let mut rows = query.query(params![agy::PROMPT, agy::ANSWER, MAX_LINE as i64])?;
        let mut transcript = Transcript::whole(None);
        let mut events = Vec::new();
        while let Some(row) = rows.next()? {
            let step = row.get_ref(0)?.as_blob()?;
            // Protobuf has text as it is.
            if self.words.said.is_match(step)? {
                let kind = (row.get(2)?, row.get(3)?);
                agy::events(row.get(1)?, kind, step, &mut false, &mut events);
                for event in events.drain(..) {
                    transcript.apply(event);
                }
            }
            if self.over() {
                return Ok(None);
            }
        }
        Ok(self.told(&transcript))
    }
}
