//! Subagents whose conversations are in databases: opencode's, Grok Build's and
//! Antigravity's.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use jiff::Timestamp;
use mphant_protocol::Role;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::Value;

use super::super::agy;
use super::super::find::{plain_id, reference};
use super::super::grok::{blob, hashes, latest_root, message_events};
use super::super::messages::Event;
use super::super::opencode::part_event;
use super::super::past::open;
use super::super::step::line;
use super::super::{Roots, wire};
use super::{All, One, Over, Stamps, Steps, is_since, stamps};

fn written(stamps: &Stamps) -> Option<SystemTime> {
    stamps.iter().flatten().map(|(at, _)| *at).max()
}

fn from_millis(at: i64) -> Option<SystemTime> {
    Some(UNIX_EPOCH + Duration::from_millis(u64::try_from(at).ok()?))
}

// ── opencode ───────────────────────────────────────────────────────────

/// Sessions of their own, with the one that started them as their `parent_id`.
pub(super) struct Opencode {
    db: PathBuf,
    id: String,
    read: Stamps,
}

impl Opencode {
    pub(super) fn of(roots: &Roots, id: &str) -> Self {
        Self {
            db: roots.opencode.clone(),
            id: id.to_owned(),
            read: Default::default(),
        }
    }

    pub(super) fn read(&mut self, all: &mut All, cwd: Option<&str>) -> Result<()> {
        let now = stamps(&self.db);
        if now == self.read || now[0].is_none() {
            return Ok(());
        }
        let db = open(&self.db)?;
        let mut sessions = db.prepare(
            "WITH RECURSIVE mine(id, parent) AS (
               SELECT id, parent_id FROM session WHERE parent_id = ?1
               UNION SELECT s.id, s.parent_id
                 FROM session s JOIN mine ON s.parent_id = mine.id)
             SELECT id, nullif(parent, ?1), title, time_created FROM mine JOIN session USING (id)",
        )?;
        let mut rows = sessions.query([&self.id])?;
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            if !plain_id(&id) {
                continue;
            }
            let one = all.entry(id.clone()).or_default();
            one.parent = row.get(1)?;
            let title: String = row.get(2)?;
            // `Look at the parser (@explore subagent)`
            let own = title.strip_suffix(" subagent)");
            let (title, role) = match own.and_then(|own| own.rsplit_once(" (@")) {
                Some((title, role)) => (title, Some(role.to_owned())),
                None => (title.as_str(), None),
            };
            one.title = line(title).unwrap_or_default();
            one.role = role;
            one.began = Some(row.get(3)?);
            one.conversation = Some(reference("opencode", "id", &id));
            opencode_state(&db, &id, one, cwd)?;
        }
        self.read = now;
        Ok(())
    }
}

/// What the latest message of the session `id` and its latest step say.
fn opencode_state(db: &Connection, id: &str, one: &mut One, cwd: Option<&str>) -> Result<()> {
    /// In how many of the latest messages a step is looked for.
    const BACK: i64 = 5;
    let mut messages = db.prepare_cached(
        "SELECT id, time_updated, data FROM message WHERE session_id = ?1
         ORDER BY time_created DESC, id DESC LIMIT ?2",
    )?;
    let mut step = db.prepare_cached(
        "SELECT id, time_created, time_updated, data FROM part
         WHERE message_id = ?1 AND json_extract(data, '$.type') = 'tool'
         ORDER BY id DESC LIMIT 1",
    )?;
    let mut rows = messages.query(params![id, BACK])?;
    let mut latest = None;
    let mut wrote = None;
    let mut steps = Steps::default();
    while let Some(row) = rows.next()? {
        let (message, updated): (String, i64) = (row.get(0)?, row.get(1)?);
        wrote = wrote.max(Some(updated));
        if latest.is_none() {
            let data = row.get_ref(2)?.as_str()?;
            latest = Some(serde_json::from_str::<Value>(data).unwrap_or_default());
        }
        let found = step
            .query_row([&message], |row| {
                let event = part_event(&message, row.get(1)?, "", row.get_ref(3)?.as_str()?);
                Ok((event, row.get::<_, i64>(2)?))
            })
            .optional()?;
        if let Some((event, updated)) = found {
            wrote = wrote.max(Some(updated));
            event.into_iter().for_each(|event| steps.take(event, cwd));
            break;
        }
    }
    one.steps = steps;
    one.writes(wrote.and_then(from_millis));
    let latest = latest.unwrap_or_default();
    let error = &latest["error"];
    let ended = !error.is_null() || !matches!(latest["finish"].as_str(), None | Some("tool-calls"));
    match latest["time"]["completed"].as_i64().filter(|_| ended) {
        // The user stopped it.
        Some(at) => one.ends(
            Some(at),
            !error.is_null() && error["name"] != "MessageAbortedError",
        ),
        None => one.over = None,
    }
    Ok(())
}

// ── Grok Build ─────────────────────────────────────────────────────────

/// Sessions of their own. `data.sqlite` beside their folder names the one each
/// tool call made. A session's own store says when its turn ended, but not that
/// it failed: that is told to the one that started it.
pub(super) struct Grok {
    root: PathBuf,
    id: String,
    list: PathBuf,
    read: Stamps,
    /// By session, that of the conversation itself too.
    stores: HashMap<String, GrokStore>,
}

#[derive(Default)]
struct GrokStore {
    /// As it was read for what it does, and for what it started.
    read: Stamps,
    told: Stamps,
    /// The call that made it, in the store of the one that started it.
    call: String,
    /// The request its latest turn answers.
    request: String,
    /// What the one that started it heard of its end: the request that was the
    /// latest then, and whether it failed.
    heard: Option<(String, bool)>,
    /// The messages in it that were looked through for what it started.
    seen: HashSet<String>,
}

impl Grok {
    pub(super) fn of(roots: &Roots, id: &str) -> Self {
        Self {
            root: roots.grok.clone(),
            id: id.to_owned(),
            list: roots.grok.with_file_name("data.sqlite"),
            read: Default::default(),
            stores: HashMap::new(),
        }
    }

    pub(super) fn read(
        &mut self,
        all: &mut All,
        cwd: Option<&str>,
        since: Option<SystemTime>,
    ) -> Result<()> {
        let now = stamps(&self.list);
        if now[0].is_none() {
            return Ok(());
        }
        if now != self.read {
            self.listed(all)?;
            self.read = now;
        }
        let mut parents = HashSet::new();
        for (id, one) in all.iter_mut() {
            let store = self.stores.entry(id.clone()).or_default();
            let path = self.root.join(id).join("session.sqlite");
            let now = stamps(&path);
            one.writes(written(&now));
            if now[0].is_none() || !is_since(one.wrote, since) {
                continue;
            }
            parents.insert(one.parent.clone().unwrap_or_else(|| self.id.clone()));
            if now != store.read {
                store.turn(&open(&path)?, one, cwd)?;
                store.read = now;
            }
        }
        for id in parents {
            let path = self.root.join(&id).join("session.sqlite");
            let now = stamps(&path);
            let store = self.stores.entry(id.clone()).or_default();
            if now[0].is_none() || now == store.told {
                continue;
            }
            store.told = now;
            let mut seen = std::mem::take(&mut store.seen);
            let read = self.told(&open(&path)?, &mut seen, all);
            self.stores.get_mut(&id).expect("just there").seen = seen;
            read?;
        }
        for (id, one) in all.iter_mut() {
            let store = &self.stores[id];
            if let Some((request, failed)) = &store.heard
                && *request == store.request
                && one.over.is_none()
            {
                one.ends(None, *failed);
            }
        }
        Ok(())
    }

    /// Finds those that the conversation and its subagents started.
    fn listed(&mut self, all: &mut All) -> Result<()> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Config {
            subagent_type: Option<String>,
        }
        let db = open(&self.list)?;
        let mut children =
            db.prepare("SELECT key, value FROM ItemTable WHERE key >= ?1 AND key < ?2")?;
        let mut config = db.prepare("SELECT value FROM ItemTable WHERE key = ?1")?;
        let mut parents = vec![self.id.clone()];
        let mut asked = HashSet::new();
        while let Some(parent) = parents.pop() {
            if !asked.insert(parent.clone()) {
                continue;
            }
            let begins = format!("agentHostDaemon:subagentChild:{parent}:");
            // What follows the last of them.
            let end = format!("agentHostDaemon:subagentChild:{parent};");
            let mut rows = children.query([&begins, &end])?;
            while let Some(row) = rows.next()? {
                let child: String =
                    serde_json::from_slice(row.get_ref(1)?.as_bytes()?).unwrap_or_default();
                if !plain_id(&child) {
                    continue;
                }
                parents.push(child.clone());
                if all.contains_key(&child) {
                    continue;
                }
                let key: String = row.get(0)?;
                let store = self.stores.entry(child.clone()).or_default();
                store.call = key[begins.len()..].to_owned();
                let role = config
                    .query_row([format!("agentHostDaemon:execConfig:{child}")], |row| {
                        let config = row.get_ref(0)?.as_bytes()?;
                        Ok(serde_json::from_slice::<Config>(config).ok())
                    })
                    .optional()?;
                let one = One {
                    parent: Some(parent.clone()).filter(|parent| *parent != self.id),
                    role: role.flatten().and_then(|config| config.subagent_type),
                    conversation: Some(reference("grok", "id", &child)),
                    ..One::default()
                };
                all.insert(child, one);
            }
        }
        Ok(())
    }

    /// Reads in the store `db` of one that started others what it called them
    /// and what it heard of them. A call is there only once it has its result.
    fn told(&mut self, db: &Connection, seen: &mut HashSet<String>, all: &mut All) -> Result<()> {
        let Some(root) = latest_root(db)? else {
            return Ok(());
        };
        let root = blob(db, &root)?.unwrap_or_default();
        for hash in hashes(&root, 1) {
            if !seen.insert(hash.clone()) {
                continue;
            }
            let Some(message) = blob(db, &hash)? else {
                continue;
            };
            let has = |word: &[u8]| message.windows(word.len()).any(|part| part == word);
            if !has(b"\"Task\"") && !has(b"<system_notification>") {
                continue;
            }
            let message: Value = serde_json::from_slice(&message).unwrap_or_default();
            if let Some(notes) = message["content"].as_str() {
                for note in notes.split("<task>").skip(1) {
                    let says = |name: &str| {
                        let mut lines = note.lines();
                        lines.find_map(|line| line.strip_prefix(name)?.strip_prefix(": "))
                    };
                    if let Some(store) = says("task_id").and_then(|id| self.stores.get_mut(id)) {
                        let failed = says("status").is_some_and(|status| status == "error");
                        store.heard = Some((store.request.clone(), failed));
                    }
                }
            }
            for part in message["content"].as_array().into_iter().flatten() {
                let call = part["toolCallId"].as_str().unwrap_or_default();
                let made = |(_, store): &(&String, &mut GrokStore)| store.call == call;
                let Some((id, store)) = self.stores.iter_mut().find(made) else {
                    continue;
                };
                if part["type"] == "tool-call" {
                    let title = part["args"]["description"].as_str().and_then(line);
                    if let Some((title, one)) = title.zip(all.get_mut(id)) {
                        one.title = title;
                    }
                    continue;
                }
                let result = &message["providerOptions"]["cursor"]["highLevelToolCallResult"];
                let outcome = &result["outputDigest"];
                if outcome["success"]["isBackground"] != true {
                    let error = outcome["error"]["error"].as_str();
                    let failed = error.is_some_and(|error| error != "Aborted");
                    store.heard = Some((store.request.clone(), failed));
                }
            }
        }
        Ok(())
    }
}

impl GrokStore {
    /// Reads what the latest turn of `one` says, whose store is `db`.
    fn turn(&mut self, db: &Connection, one: &mut One, cwd: Option<&str>) -> Result<()> {
        /// How many of the latest messages are read for what it does.
        const BACK: usize = 6;
        let Some(root) = latest_root(db)? else {
            return Ok(());
        };
        let root = blob(db, &root)?.unwrap_or_default();
        let millis = |turn: &[u8], at: u64| {
            let at = wire::int(turn, &[1, 17, at])?;
            i64::try_from(at).ok()
        };
        let turns: Vec<String> = hashes(&root, 8).collect();
        if one.began.is_none()
            && let Some(first) = turns.first()
        {
            // Of the turn that goes on only the root itself has the time.
            let first = blob(db, first)?.unwrap_or_default();
            let now = || i64::try_from(wire::int(&root, &[52, 3])?).ok();
            one.began = millis(&first, 3).or_else(now);
        }
        if let Some(last) = turns.last() {
            let last = blob(db, last)?.unwrap_or_default();
            let request = wire::text(&last, &[1, 3]).unwrap_or_default();
            self.request = request.to_owned();
            one.over = millis(&last, 4).map(|at| Over {
                at: Some(at),
                failed: false,
            });
        }
        let messages: Vec<String> = hashes(&root, 1).collect();
        let mut events = Vec::new();
        // The task comes after what Grok tells the model.
        let begin = messages.iter().take(BACK).filter(|_| one.title.is_empty());
        for hash in begin {
            let message = blob(db, hash)?.unwrap_or_default();
            let message = serde_json::from_slice(&message).unwrap_or_default();
            message_events(hash, 0, &message, &mut events);
            let task = events.drain(..).find_map(|event| match event {
                Event::Put {
                    role: Role::User,
                    text,
                    ..
                } => line(&text),
                _ => None,
            });
            if let Some(task) = task {
                one.title = task;
                break;
            }
        }
        let mut steps = Steps::default();
        for hash in &messages[messages.len().saturating_sub(BACK)..] {
            let message = blob(db, hash)?.unwrap_or_default();
            let message = serde_json::from_slice(&message).unwrap_or_default();
            message_events(hash, 0, &message, &mut events);
            events.drain(..).for_each(|event| steps.take(event, cwd));
        }
        if one.over.is_some() {
            steps.end();
        }
        one.steps = steps;
        Ok(())
    }
}

// ── Antigravity ────────────────────────────────────────────────────────

/// Conversations of their own. The list of all conversations says who started
/// them and whether they are at work, their own database what they do.
pub(super) struct Agy {
    root: PathBuf,
    id: String,
    list: PathBuf,
    read: Stamps,
    /// The databases of the subagents as they were read.
    stores: HashMap<String, Stamps>,
}

impl Agy {
    pub(super) fn of(roots: &Roots, id: &str) -> Self {
        Self {
            root: roots.agy.clone(),
            id: id.to_owned(),
            list: roots.agy.join("conversation_summaries.db"),
            read: Default::default(),
            stores: HashMap::new(),
        }
    }

    pub(super) fn read(
        &mut self,
        all: &mut All,
        cwd: Option<&str>,
        since: Option<SystemTime>,
    ) -> Result<()> {
        let now = stamps(&self.list);
        if now[0].is_none() {
            return Ok(());
        }
        if now != self.read {
            self.listed(all)?;
            self.read = now;
        }
        for (id, one) in all.iter_mut() {
            let path = agy::place(&self.root, id);
            let now = stamps(&path);
            let there = one.conversation.is_some() || now[0].is_some();
            one.conversation = there.then(|| reference("agy", "id", id));
            one.writes(one.wrote.max(written(&now)));
            let store = self.stores.entry(id.clone()).or_default();
            if *store == now || !is_since(one.wrote, since) {
                continue;
            }
            let db = open(&path)?;
            if one.title.is_empty()
                && let Some((began, task)) = agy::task(&self.root, &db)?
            {
                one.began = began;
                one.title = line(&task).unwrap_or_default();
            }
            let (step, failed) = agy::doing(&db)?;
            one.steps = Steps::default();
            for event in step {
                one.steps.take(event, cwd);
            }
            if let Some(over) = &mut one.over {
                over.failed = failed;
                one.steps.end();
            }
            *store = now;
        }
        Ok(())
    }

    fn listed(&mut self, all: &mut All) -> Result<()> {
        let db = open(&self.list)?;
        let mut query = db.prepare(
            "WITH RECURSIVE mine(id, parent) AS (
               SELECT conversation_id, parent_conversation_id FROM conversation_summaries
                 WHERE parent_conversation_id = ?1
               UNION SELECT s.conversation_id, s.parent_conversation_id
                 FROM conversation_summaries s JOIN mine ON s.parent_conversation_id = mine.id)
             SELECT id, nullif(parent, ?1), agent_name, last_modified_time,
                 status IN ('CASCADE_RUN_STATUS_RUNNING', 'CASCADE_RUN_STATUS_BUSY',
                   'CASCADE_RUN_STATUS_CANCELING') OR not_fully_idle <> 0
             FROM mine JOIN conversation_summaries ON conversation_id = id",
        )?;
        let mut rows = query.query([&self.id])?;
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            if !plain_id(&id) {
                continue;
            }
            let one = all.entry(id.clone()).or_default();
            one.parent = row.get(1)?;
            one.role = Some(row.get(2)?).filter(|role: &String| !role.is_empty());
            let wrote: String = row.get(3)?;
            let wrote = wrote.parse::<Timestamp>().ok();
            one.writes(one.wrote.max(wrote.and_then(|at| at.try_into().ok())));
            let was = one.over.is_none();
            if row.get(4)? {
                one.over = None;
            } else if was {
                one.ends(wrote.map(|at| at.as_millisecond()), false);
            }
            if was != one.over.is_none() {
                // How it ended is in its own database.
                self.stores.remove(&id);
            }
        }
        Ok(())
    }
}
