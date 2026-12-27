//! What transcripts say, entry by entry, and the conversation the hub keeps
//! of it.

use std::collections::{HashMap, VecDeque};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use jiff::Timestamp;
use mphant_protocol::{ChatMessage, Role};
use serde::Deserialize;
use serde_json::Value;

use super::attached;
use super::reader::Read;
use super::step::{self, Call, Lines, shorten};
use super::{KEPT, MAX_TEXT, MAX_TITLE};

/// Where in its transcript an entry is, to read it again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Spot {
    /// A line of a file: where it starts, the parts read before the file
    /// counted, and its length.
    Line { at: u64, len: usize },
    /// A blob by its hash.
    Blob(String),
}

/// What one transcript entry says, before the hub numbers it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Event {
    /// A message, or a newer version of the one with the same key.
    Put {
        key: String,
        at: i64,
        role: Role,
        text: String,
        done: bool,
        failed: bool,
        /// What the agent did, for an action.
        call: Option<Box<Call>>,
        /// Where an action stands, for a transcript read by place.
        spot: Option<Spot>,
    },
    /// The tool step `key` ended.
    Finish {
        key: String,
        failed: bool,
        /// When, in milliseconds since the Unix epoch.
        at: Option<i64>,
        /// How long it took, where the transcript says it itself.
        took_ms: Option<u64>,
        /// Lines the edit added and removed, where the result says.
        lines: Option<Lines>,
        spot: Option<Spot>,
    },
    /// The step `key` started these subagents.
    Started { key: String, subagents: Vec<String> },
    /// The harness asks the user whether the step `key` may go on, or does not
    /// any more.
    Asks { key: String, on: bool },
    /// Pictures of the user's latest message, which its text only has marks
    /// for. `key` stands for this entry, which may be read more than once.
    Attach { key: String, paths: Vec<String> },
    /// The harness went back to before the earliest of the messages these
    /// keys made: that one and every later one are gone.
    Rewind { keys: Vec<String> },
    /// The conversation starts over: every message is gone, including
    /// those whose keys were already forgotten.
    Clear,
}

pub(super) fn put(key: String, at: i64, role: Role, text: String) -> Event {
    Event::Put {
        key,
        at,
        role,
        text,
        done: true,
        failed: false,
        call: None,
        spot: None,
    }
}

/// The agent calls `tool`, which goes on until [`Event::Finish`].
pub(super) fn acted(key: String, stamp: Option<&str>, tool: &str, input: &Value) -> Event {
    Event::Put {
        key,
        at: time(stamp),
        role: Role::Action,
        text: step::title(tool, input),
        done: false,
        failed: false,
        call: Some(Box::new(Call::new(tool, input, millis(stamp)))),
        spot: None,
    }
}

/// The step `key` ended at `stamp`.
pub(super) fn ended(
    key: &str,
    stamp: Option<&str>,
    failed: bool,
    took_ms: Option<u64>,
    lines: Option<Lines>,
) -> Event {
    Event::Finish {
        key: key.to_owned(),
        failed,
        at: millis(stamp),
        took_ms,
        lines,
        spot: None,
    }
}

/// The step `key` started the subagents `ids`, as far as those are any.
pub(super) fn started<'a>(key: &str, ids: impl IntoIterator<Item = &'a Value>) -> Option<Event> {
    let ids = ids.into_iter().filter_map(Value::as_str);
    let subagents: Vec<String> = ids.map(str::to_owned).collect();
    (!subagents.is_empty()).then(|| Event::Started {
        key: key.to_owned(),
        subagents,
    })
}

/// Notes where the entry is that made `events`.
pub(super) fn place(events: &mut [Event], entry: &Spot) {
    for event in events {
        if let Event::Put {
            call: Some(_),
            spot,
            ..
        }
        | Event::Finish { spot, .. } = event
        {
            *spot = Some(entry.clone());
        }
    }
}

pub(super) fn stopped(key: String, at: i64) -> Event {
    put(key, at, Role::Stopped, "Stopped.".to_owned())
}

/// The harness compacted its context: a finished step, `compact` or
/// `compact: auto` with what started it, in place of the summary it wrote.
pub(super) fn compacted(key: String, at: i64, trigger: Option<&str>) -> Event {
    let trigger = trigger.filter(|trigger| !trigger.is_empty());
    let text = match trigger {
        Some(trigger) => format!("compact: {}", shorten(trigger, MAX_TITLE)),
        None => "compact".to_owned(),
    };
    summarized(key, at, text, Call::compaction("compact", trigger))
}

/// A finished step the harness took by itself to shorten its context.
pub(super) fn summarized(key: String, at: i64, text: String, call: Call) -> Event {
    Event::Put {
        key,
        at,
        role: Role::Action,
        text,
        done: true,
        failed: false,
        call: Some(Box::new(call)),
        spot: None,
    }
}

/// An error a harness wrote into its transcript, in its own words.
pub(super) fn failure(key: String, at: i64, said: &str) -> Event {
    put(key, at, Role::Problem, said.trim().to_owned())
}

pub(super) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// A time as transcripts write it, in milliseconds since the Unix epoch.
pub(super) fn millis(stamp: Option<&str>) -> Option<i64> {
    let time: Timestamp = stamp?.parse().ok()?;
    Some(time.as_millisecond())
}

pub(super) fn time(stamp: Option<&str>) -> i64 {
    stamp
        .and_then(|s| s.parse::<Timestamp>().ok())
        .map_or_else(now, |t| t.as_second())
}

/// The text parts of a message's content, or the content itself if it is
/// text, joined.
pub(super) fn text_of(content: &Value, kinds: &[&str]) -> String {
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

/// Whether the thought with this `signature` is a narration: what a Claude
/// model told the user between two steps, which its API gives among the
/// thoughts. The signature is a protobuf message in base64, whose head has the
/// kind in a field 8.
pub(super) fn is_narration(signature: &str) -> bool {
    const KIND: &[u8] = b"\x42\x09narration";
    // Four characters are three bytes; the kind is among the first 30.
    let head = signature.get(..64).unwrap_or(signature);
    STANDARD
        .decode(head)
        .is_ok_and(|head| head.windows(KIND.len()).any(|field| field == KIND))
}

/// A field that can be left out or `null`: `None` when left out,
/// `Some(None)` when `null`.
pub(super) fn present<'de, D, T>(field: D) -> std::result::Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(field).map(Some)
}

/// A session's messages as the hub numbered them.
#[derive(Default)]
pub(super) struct Transcript {
    /// The folder its session works in, which paths are shown from.
    cwd: Option<String>,
    /// Oldest first.
    messages: VecDeque<Kept>,
    /// All of it is kept, and not only the end as for a device.
    whole: bool,
    seqs: HashMap<String, u64>,
    next: u64,
}

/// A message with what it came from.
struct Kept {
    message: ChatMessage,
    place: Place,
    /// When a step began, in milliseconds since the Unix epoch.
    began: Option<i64>,
    /// What the transcript has for a message of the user, files and all.
    said: String,
    /// The entries that told of its pictures.
    attached: Vec<String>,
    /// Its harness asks the user about it.
    asked: bool,
}

/// A step that has not ended.
pub(super) struct Open {
    pub place: Place,
    /// When it was called, in milliseconds since the Unix epoch.
    pub began: Option<i64>,
    /// Its harness wrote down that it asks the user about it.
    pub asked: bool,
}

/// Where a step is in its transcript.
#[derive(Clone)]
pub(super) struct Place {
    /// What the transcript calls it.
    pub key: String,
    /// The entries that made the call and that hold its result, in a
    /// transcript read by place.
    pub call: Option<Spot>,
    pub result: Option<Spot>,
}

/// What one entry changed.
pub(super) enum Change {
    /// A message that is new or changed.
    Message(ChatMessage),
    /// Messages were taken out.
    Removed,
}

impl Transcript {
    /// Of a conversation in `cwd` that is read once, from its start.
    pub(super) fn whole(cwd: Option<&str>) -> Self {
        Self {
            cwd: cwd.map(str::to_owned),
            whole: true,
            ..Self::default()
        }
    }

    pub(super) fn is_whole(&self) -> bool {
        self.whole
    }

    /// How many messages are kept.
    pub(super) fn most(&self) -> usize {
        if self.whole { usize::MAX } else { KEPT }
    }

    /// Forgets every message, for a conversation in `cwd`. Numbers go on, so
    /// that none ever stands for another message.
    pub(super) fn restart(&mut self, cwd: Option<String>) {
        self.messages.clear();
        self.seqs.clear();
        self.cwd = cwd;
    }

    /// Applies what an entry said and returns what it changed.
    pub(super) fn apply(&mut self, event: Event) -> Option<Change> {
        match event {
            Event::Put {
                key,
                at,
                role,
                text,
                done,
                failed,
                call,
                spot,
            } => {
                let longest = if self.whole { usize::MAX } else { MAX_TEXT };
                let mut said = String::new();
                let mut files = Vec::new();
                let text = if role == Role::User {
                    // Read again, it would lose its pictures.
                    if self.find(&key).is_some_and(|kept| kept.said == text) {
                        return None;
                    }
                    let told = attached::mentioned(&text);
                    let (rest, paths) = attached::cut(&told, false);
                    files.extend(paths.into_iter().map(attached::file));
                    let rest = shorten(rest, longest);
                    said = text;
                    rest
                } else {
                    shorten(&text, longest)
                };
                let began = call.as_ref().and_then(|call| call.began);
                let step = call.map(|call| call.shown(self.cwd.as_deref()));
                if let Some(kept) = self.find(&key) {
                    let message = &mut kept.message;
                    let before = message.clone();
                    message.text = text;
                    message.files = files;
                    kept.said = said;
                    kept.attached.clear();
                    // A call read again after its end tells nothing new.
                    if done || !message.done || role != Role::Action {
                        message.step = step;
                        kept.began = began;
                    }
                    message.done = done || (message.done && role == Role::Action);
                    message.failed = failed || message.failed;
                    kept.place.call = spot.or(kept.place.call.take());
                    return (*message != before).then(|| Change::Message(message.clone()));
                }
                self.next += 1;
                let message = ChatMessage {
                    seq: self.next,
                    at,
                    role,
                    text,
                    done,
                    failed,
                    step,
                    files,
                };
                self.seqs.insert(key.clone(), message.seq);
                self.messages.push_back(Kept {
                    message: message.clone(),
                    place: Place {
                        key,
                        call: spot,
                        result: None,
                    },
                    began,
                    said,
                    attached: Vec::new(),
                    asked: false,
                });
                if self.messages.len() > self.most()
                    && let Some(oldest) = self.messages.pop_front()
                {
                    self.seqs.remove(&oldest.place.key);
                }
                Some(Change::Message(message))
            }
            Event::Finish {
                key,
                failed,
                at,
                took_ms,
                lines,
                spot,
            } => {
                let kept = self.find(&key)?;
                let message = &mut kept.message;
                if message.done && message.failed == failed {
                    return None;
                }
                message.done = true;
                message.failed = failed;
                if let Some(step) = &mut message.step {
                    let took_ms = took_ms.or_else(|| u64::try_from(at? - kept.began?).ok());
                    step::end(step, failed, took_ms, lines);
                }
                kept.place.result = spot;
                Some(Change::Message(message.clone()))
            }
            Event::Started { key, subagents } => {
                let message = &mut self.find(&key)?.message;
                let step = message.step.as_mut()?;
                let before = step.subagents.len();
                for id in subagents {
                    if !step.subagents.contains(&id) {
                        step.subagents.push(id);
                    }
                }
                (step.subagents.len() > before).then(|| Change::Message(message.clone()))
            }
            Event::Asks { key, on } => {
                self.find(&key)?.asked = on;
                None
            }
            Event::Attach { key, paths } => {
                if self
                    .messages
                    .iter()
                    .any(|kept| kept.attached.contains(&key))
                {
                    return None;
                }
                let mut messages = self.messages.iter_mut().rev();
                let kept = messages.find(|kept| kept.message.role == Role::User)?;
                kept.attached.push(key);
                let message = &mut kept.message;
                let (rest, more) = attached::cut(&message.text, true);
                let paths = paths.iter().map(String::as_str).chain(more);
                message.files.extend(paths.map(attached::file));
                message.text = rest.to_owned();
                Some(Change::Message(message.clone()))
            }
            Event::Clear => {
                if self.messages.is_empty() {
                    return None;
                }
                self.messages.clear();
                self.seqs.clear();
                Some(Change::Removed)
            }
            Event::Rewind { keys } => {
                let from = keys
                    .iter()
                    .filter_map(|key| self.seqs.get(key))
                    .min()
                    .copied()?;
                while let Some(gone) = self.messages.pop_back_if(|kept| kept.message.seq >= from) {
                    self.seqs.remove(&gone.place.key);
                }
                Some(Change::Removed)
            }
        }
    }

    fn find(&mut self, key: &str) -> Option<&mut Kept> {
        let at = self.position(*self.seqs.get(key)?)?;
        self.messages.get_mut(at)
    }

    fn position(&self, seq: u64) -> Option<usize> {
        self.messages
            .binary_search_by_key(&seq, |kept| kept.message.seq)
            .ok()
    }

    /// Where the step `seq` is in its transcript. None for a message that
    /// is no step or not in the conversation any more.
    pub(super) fn place(&self, seq: u64) -> Option<Place> {
        let kept = self.messages.get(self.position(seq)?)?;
        kept.message.step.as_ref()?;
        Some(kept.place.clone())
    }

    /// The steps since the user last said something that have not ended. What
    /// an earlier turn left open was given up with it.
    pub(super) fn open(&self) -> Vec<Open> {
        let said = |kept: &Kept| kept.message.role == Role::User;
        let from = self.messages.iter().rposition(said).unwrap_or(0);
        let steps = self.messages.range(from..);
        let open = steps.filter(|kept| kept.message.role == Role::Action && !kept.message.done);
        open.map(|kept| Open {
            place: kept.place.clone(),
            // To the second, where the harness only says that.
            began: kept.began.or(Some(kept.message.at * 1000)),
            asked: kept.asked,
        })
        .collect()
    }

    /// The folder paths are shown from.
    pub(super) fn cwd(&self) -> Option<&str> {
        self.cwd.as_deref()
    }

    /// The number the next message will have.
    pub(super) fn next_seq(&self) -> u64 {
        self.next + 1
    }

    /// What the user last said, the messages since and `earlier` ones before
    /// it. Nothing when it is not known what that was.
    pub(super) fn turn(&self, earlier: usize) -> impl Iterator<Item = &ChatMessage> {
        let said = |kept: &Kept| kept.message.role == Role::User;
        let last = self.messages.iter().rposition(said);
        let from = last.map_or(self.messages.len(), |at| at.saturating_sub(earlier));
        self.messages.range(from..).map(|kept| &kept.message)
    }

    /// Every message that is kept, oldest first.
    pub(super) fn all(&self) -> impl Iterator<Item = &ChatMessage> {
        self.messages.iter().map(|kept| &kept.message)
    }

    /// The last `limit` messages, oldest first.
    pub(super) fn last(&self, limit: usize) -> Vec<ChatMessage> {
        let skip = self.messages.len().saturating_sub(limit);
        self.messages
            .iter()
            .skip(skip)
            .map(|kept| kept.message.clone())
            .collect()
    }
}

/// Collects what reading changed.
#[derive(Default)]
pub(super) struct Changes {
    messages: Vec<ChatMessage>,
    removed: bool,
}

impl Changes {
    /// Applies an event, keeping only the latest version of a message that
    /// changed twice in a row. Once messages were taken out, the whole
    /// transcript goes out again, so changes are no longer collected.
    pub(super) fn apply(&mut self, transcript: &mut Transcript, event: Event) {
        match transcript.apply(event) {
            Some(Change::Removed) => {
                self.removed = true;
                self.messages.clear();
            }
            Some(Change::Message(_)) if self.removed => {}
            Some(Change::Message(message)) => match self.messages.last_mut() {
                Some(last) if last.seq == message.seq => *last = message,
                _ => self.messages.push(message),
            },
            None => {}
        }
    }

    pub(super) fn read(self) -> Read {
        if self.removed {
            Read::Replaced
        } else {
            Read::Changed(self.messages)
        }
    }
}
