//! omp's transcripts.

use std::collections::{HashMap, HashSet, VecDeque};

use mphant_protocol::Role;
use serde::Deserialize;
use serde_json::Value;

use super::messages::{
    Event, Spot, acted, compacted, ended, failure, place, present, put, stopped, summarized,
    text_of, time,
};
use super::step::{self, Call, Record, text};
use super::{CHAIN_KEPT, MAX_TEXT, patch};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    id: String,
    /// The entry it follows, `null` for a root.
    #[serde(default, deserialize_with = "present")]
    parent_id: Option<Option<String>>,
    /// Set on an entry omp wrote off the user's branch: the leaf the user
    /// was on, `null` for none.
    #[serde(default, deserialize_with = "present")]
    active_leaf_id: Option<Option<String>>,
    timestamp: Option<String>,
    #[serde(default)]
    message: Value,
}

/// omp: a `title` line, the `session` header, then entries such as
/// `{"type":"message","id":…,"parentId":…,"message":{"role":…,"content":[…]}}`.
/// Only the branch omp is on is the conversation ([`Tree`]), from after
/// the latest `/clear` on it.
pub(super) fn parse(line: &[u8], spot: &Spot, events: &mut Vec<Event>, tree: &mut Tree) {
    let Ok(entry) = serde_json::from_slice::<Entry>(line) else {
        return;
    };
    if matches!(entry.kind.as_str(), "title" | "session") {
        return;
    }
    if entry.id.is_empty() {
        // Without ids (version 1) the file is one straight line.
        let start = events.len();
        messages(&entry, events);
        return place(&mut events[start..], spot);
    }
    let mut made = Vec::new();
    messages(&entry, &mut made);
    place(&mut made, spot);
    tree.add(entry, made, events);
}

/// One omp entry, as far as the conversation goes.
struct Node {
    /// The entry it follows.
    parent: Option<String>,
    /// What it says, said again when its branch is the conversation again.
    made: Vec<Event>,
    /// A `/clear` (`reset_boundary`): what comes before it on its branch
    /// is out of the conversation.
    reset: bool,
}

/// omp's entries form a tree: each names the one it follows (`parentId`,
/// `null` for a root), and the conversation is the path from the root to
/// the leaf. The leaf is the latest entry, or the one the latest names
/// (`activeLeafId`) when omp wrote it off the user's branch, as it does
/// for a late model call; if that one is not known, the latest entry that
/// names none. Going on from an entry off the path (`/tree`, a branch
/// summary) switches branches: what only the old path held is taken out,
/// and what the new one holds after where they part is said again. What
/// the path holds up to its latest `/clear` is not said; a path with
/// another latest `/clear` takes out all that was said and says what it
/// shows from the start. An entry whose parent was not read (a line
/// skipped, or before the first read) follows the leaf; one whose id was
/// read already is left out.
#[derive(Default)]
pub(super) struct Tree {
    nodes: HashMap<String, Node>,
    /// Oldest first, to forget the oldest.
    order: VecDeque<String>,
    /// The conversation's entries, root first; the last is the leaf.
    path: VecDeque<String>,
    /// Where each entry of `path` is, counted from the first it ever held.
    places: HashMap<String, usize>,
    /// The place of the first entry of `path`.
    first: usize,
    /// The latest entry that is the leaf by itself.
    latest: Option<String>,
    /// The place after the latest `/clear` on `path`, where what is said
    /// starts; at most `first` without one.
    cleared: usize,
    /// The texts are kept as long as they are.
    pub whole: bool,
}

impl Tree {
    /// Adds an entry and what it says, and puts into `events` what that
    /// changes in the conversation.
    fn add(&mut self, entry: Entry, mut made: Vec<Event>, events: &mut Vec<Event>) {
        let Entry {
            kind,
            id,
            parent_id,
            active_leaf_id: leaf,
            ..
        } = entry;
        let reset = kind == "reset_boundary";
        if self.nodes.contains_key(&id) {
            return;
        }
        let parent = match parent_id {
            Some(None) => None,
            Some(Some(parent)) if self.nodes.contains_key(&parent) => Some(parent),
            _ => self.path.back().cloned(),
        };
        // Kept as long as the hub keeps a message.
        for event in &mut made {
            if !self.whole
                && let Event::Put { text, .. } = event
                && let Some((end, _)) = text.char_indices().nth(MAX_TEXT)
            {
                text.truncate(end);
                text.push('…');
            }
        }
        self.nodes.insert(
            id.clone(),
            Node {
                parent,
                made,
                reset,
            },
        );
        self.order.push_back(id.clone());
        if leaf.as_ref().is_none_or(|leaf| leaf.as_ref() == Some(&id)) {
            self.latest = Some(id.clone());
        }
        let leaf = match leaf {
            None => Some(id),
            Some(Some(leaf)) if self.nodes.contains_key(&leaf) => Some(leaf),
            Some(Some(_)) => self.latest.clone(),
            Some(None) => None,
        };
        while self.order.len() > CHAIN_KEPT {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.nodes.remove(&oldest);
            // Entries before it on the path were added before it.
            if self.places.contains_key(&oldest) {
                while let Some(front) = self.path.pop_front() {
                    self.places.remove(&front);
                    self.first += 1;
                    if front == oldest {
                        break;
                    }
                }
            }
        }
        self.select(leaf, events);
    }

    /// Makes the conversation the path to `leaf`.
    fn select(&mut self, leaf: Option<String>, events: &mut Vec<Event>) {
        if leaf.as_ref() == self.path.back() {
            return;
        }
        // The entries from the leaf back to where it meets the path, newest
        // first, and how much of the path that keeps.
        let mut new = Vec::new();
        let mut kept = self.first;
        let mut at = leaf;
        while let Some(id) = at {
            if let Some(&place) = self.places.get(&id) {
                kept = place + 1;
                break;
            }
            let Some(node) = self.nodes.get(&id) else {
                break;
            };
            at = node.parent.clone();
            new.push(id);
        }
        // A tool call on the kept path whose result only the old path held
        // is said again, to show it unfinished.
        let mut from = kept;
        {
            let node = |id: &String| self.nodes.get(id).map(|node| node.made.as_slice());
            let mut results: HashSet<&str> = self
                .path
                .range(kept - self.first..)
                .filter_map(node)
                .flatten()
                .filter_map(|event| match event {
                    Event::Finish { key, .. } => Some(key.as_str()),
                    _ => None,
                })
                .collect();
            let mut place = kept;
            while !results.is_empty() && place > self.first {
                place -= 1;
                for event in node(&self.path[place - self.first]).unwrap_or_default() {
                    if let Event::Put { key, .. } = event
                        && results.remove(key.as_str())
                    {
                        from = place;
                    }
                }
            }
        }
        // Where what is said starts, on the old path and on the new one.
        let reset = |id: &String| self.nodes.get(id).is_some_and(|node| node.reset);
        let was = self.cleared.max(self.first);
        let mut cleared = if was <= kept {
            was
        } else {
            (self.first..kept)
                .rev()
                .find(|&place| reset(&self.path[place - self.first]))
                .map_or(self.first, |place| place + 1)
        };
        if let Some(newest) = new.iter().position(reset) {
            cleared = kept + new.len() - newest;
        }
        // The same `/clear`: only what changed after where the paths part
        // is taken out and said again. Another: all of it, also what the
        // tree no longer knows.
        let start = if cleared == was {
            let gone: Vec<String> = self
                .path
                .range(from.max(was) - self.first..)
                .filter_map(|id| self.nodes.get(id))
                .flat_map(|node| &node.made)
                .filter_map(|event| match event {
                    Event::Put { key, .. } => Some(key.clone()),
                    _ => None,
                })
                .collect();
            if !gone.is_empty() {
                events.push(Event::Rewind { keys: gone });
            }
            from
        } else {
            events.push(Event::Clear);
            self.first
        };
        let old: Vec<String> = self.path.drain(from - self.first..).collect();
        for id in &old {
            self.places.remove(id);
        }
        let again = old.into_iter().take(kept - from);
        for id in again.chain(new.into_iter().rev()) {
            self.places.insert(id.clone(), self.first + self.path.len());
            self.path.push_back(id);
        }
        self.cleared = cleared;
        for id in self.path.range(start.max(cleared) - self.first..) {
            if let Some(node) = self.nodes.get(id) {
                events.extend(node.made.iter().cloned());
            }
        }
    }
}

/// The messages one omp entry makes. A compaction and the summary of a
/// branch left by `/tree` show as steps, in place of the summary omp wrote.
fn messages(entry: &Entry, events: &mut Vec<Event>) {
    let stamp = entry.timestamp.as_deref();
    let at = time(stamp);
    match entry.kind.as_str() {
        "message" => {}
        "compaction" => return events.push(compacted(entry.id.clone(), at, None)),
        "branch_summary" => {
            const TITLE: &str = "branch summary";
            let call = Call::compaction(TITLE, None);
            return events.push(summarized(entry.id.clone(), at, TITLE.to_owned(), call));
        }
        _ => return,
    }
    let message = &entry.message;
    let id = entry.id.clone();
    match message["role"].as_str() {
        Some("user") => {
            let text = text_of(&message["content"], &["text"]);
            // The picture itself is in `content`; where it was is only here.
            let shown = message["richText"].as_array().into_iter().flatten();
            let paths: Vec<String> = shown
                .filter(|part| part["type"] == "image")
                .filter_map(|part| Some(part["link"].as_str()?.to_owned()))
                .collect();
            if !text.trim().is_empty() || !paths.is_empty() {
                events.push(put(id.clone(), at, Role::User, text));
            }
            if !paths.is_empty() {
                events.push(Event::Attach { key: id, paths });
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
                let says = match part["type"].as_str() {
                    Some("text") => part["text"].as_str(),
                    // What a Claude model told the user between two steps is
                    // among its thoughts, and omp marks it.
                    Some("thinking") if part["narration"] == true => {
                        part["thinking"].as_str().map(str::trim_end)
                    }
                    Some("toolCall") => {
                        if !said.trim().is_empty() {
                            events.push(put(
                                format!("{id}:{from}"),
                                at,
                                Role::Agent,
                                std::mem::take(&mut said),
                            ));
                        }
                        said.clear();
                        let name = part["name"].as_str().unwrap_or_default();
                        let key = part["id"]
                            .as_str()
                            .map_or_else(|| format!("{id}:{i}"), str::to_owned);
                        events.push(acted(key, stamp, name, &part["arguments"]));
                        None
                    }
                    _ => None,
                };
                if let Some(text) = says {
                    if said.is_empty() {
                        from = i;
                    } else {
                        said.push('\n');
                    }
                    said.push_str(text);
                }
            }
            if !said.trim().is_empty() {
                events.push(put(format!("{id}:{from}"), at, Role::Agent, said));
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
                let details = &message["details"];
                let failed = message["isError"].as_bool().unwrap_or(false);
                let took_ms = details["wallTimeMs"].as_f64().map(|ms| ms as u64);
                let lines = patch::count(&patch::of_details(details, Some("")));
                events.push(ended(call, stamp, failed, took_ms, lines));
            }
        }
        _ => {}
    }
}

/// The step `key`, called in the entry `call`, its result in `result`.
pub(super) fn record(key: &str, call: &Value, result: Option<&Value>) -> Option<Record> {
    if matches!(call["type"].as_str(), Some("compaction" | "branch_summary")) {
        return (call["id"] == key).then(|| Record {
            said: text(call, &["summary"]).map(str::to_owned),
            ..Record::default()
        });
    }
    let parts = call["message"]["content"].as_array()?;
    let (_, made) = parts.iter().enumerate().find(|(i, part)| {
        part["type"] == "toolCall"
            && match part["id"].as_str() {
                Some(id) => id == key,
                None => key == format!("{}:{i}", call["id"].as_str().unwrap_or_default()),
            }
    })?;
    let mut input = made["arguments"].clone();
    if let Some(fields) = input.as_object_mut() {
        // What the model says it is about, for omp's own list.
        fields.remove("i");
    }
    let mut record = Record {
        tool: made["name"].as_str().unwrap_or_default().to_owned(),
        ..Record::default()
    };
    if let Some(message) = result
        .map(|entry| &entry["message"])
        .filter(|message| message["toolCallId"] == key)
    {
        let path = text(&input, &["path"]);
        record.said = Some(step::said(&message["content"]));
        record.changed = patch::of_details(&message["details"], path);
    }
    record.input = input;
    Some(record)
}
