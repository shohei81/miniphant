//! opencode's database.

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use anyhow::Result;
use mphant_protocol::Role;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;

use super::messages::{Changes, Event, Transcript, failure, put, stopped};
use super::reader::Read;
use super::step::{self, Call, Lines, Record, text};
use super::{Source, open_read_only, patch};

/// One part of an opencode message, as its row holds it.
pub(super) fn part_event(id: &str, created: i64, role: &str, data: &str) -> Option<Event> {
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
        ("file", "user") => Some(Event::Attach {
            key: id.to_owned(),
            paths: vec![part["source"]["path"].as_str()?.to_owned()],
        }),
        // A reply shows once it has words; the row exists before them.
        ("text", "assistant") if part["text"].as_str().is_none_or(|t| t.trim().is_empty()) => None,
        ("text", "assistant") => Some(Event::Put {
            key: id.to_owned(),
            at,
            role: Role::Agent,
            text: part["text"].as_str()?.to_owned(),
            done: !part["time"]["end"].is_null(),
            failed: false,
            call: None,
            spot: None,
        }),
        ("tool", _) => {
            let state = &part["state"];
            let status = state["status"].as_str().unwrap_or_default();
            let tool = part["tool"].as_str().unwrap_or_default();
            // A command that ended badly is a completed step to opencode.
            let failed = status == "error"
                || state["metadata"]["exit"]
                    .as_i64()
                    .is_some_and(|code| code != 0);
            let time = |name: &str| state["time"][name].as_i64();
            let took_ms = time("end")
                .zip(time("start"))
                .and_then(|(end, start)| u64::try_from(end - start).ok());
            let child = state["metadata"]["sessionId"].as_str();
            let child = child.filter(|_| tool == "task").map(str::to_owned);
            let call = Call::new(tool, &state["input"], None).starting(Vec::from_iter(child));
            Some(Event::Put {
                key: id.to_owned(),
                at,
                role: Role::Action,
                text: step::title(tool, &state["input"]),
                done: matches!(status, "completed" | "error"),
                failed,
                call: Some(Box::new(call.ended(failed, took_ms, lines(state)))),
                spot: None,
            })
        }
        _ => None,
    }
}

/// What an edit changed, as opencode notes it in `metadata`.
fn changed(state: &Value) -> Vec<patch::FilePatch> {
    let noted = &state["metadata"];
    let path = text(&noted["filediff"], &["file"])
        .or_else(|| text(&state["input"], &["filePath"]))
        .unwrap_or_default();
    noted["diff"]
        .as_str()
        .and_then(|diff| patch::noted(path, diff))
        .unwrap_or_default()
}

fn lines(state: &Value) -> Option<Lines> {
    let file = &state["metadata"]["filediff"];
    let number = |name: &str| u32::try_from(file[name].as_u64()?).ok();
    number("additions")
        .zip(number("deletions"))
        .or_else(|| patch::count(&changed(state)))
}

/// The step in the part `id`.
pub(super) fn record(path: &Path, session: &str, id: &str) -> Result<Option<Record>> {
    let data: Option<String> = open_read_only(path)?
        .query_row(
            "SELECT data FROM part WHERE id = ?1 AND session_id = ?2",
            params![id, session],
            |row| row.get(0),
        )
        .optional()?;
    let Some(mut part) = data.and_then(|data| serde_json::from_str::<Value>(&data).ok()) else {
        return Ok(None);
    };
    let state = &mut part["state"];
    let said = match state["status"].as_str() {
        Some("completed") => {
            let mut said = step::said(&state["output"]);
            for file in state["attachments"].as_array().into_iter().flatten() {
                if let Some(picture) = step::picture(file) {
                    said.push('\n');
                    said.push_str(&picture);
                }
            }
            Some(said)
        }
        Some("error") => Some(step::said(&state["error"])),
        _ => None,
    };
    let changed = changed(state);
    let input = state["input"].take();
    Ok(Some(Record {
        tool: part["tool"].as_str().unwrap_or_default().to_owned(),
        input,
        said,
        changed,
    }))
}

/// An opencode assistant message that ended in an error.
fn error_event(id: &str, created: i64, data: &str) -> Option<Event> {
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

/// Where a part stands in an opencode conversation, as opencode itself
/// orders them: by its message's creation, the message, and its own id.
type Place = (i64, String, String);

/// A part as its row holds it.
struct PartRow {
    place: Place,
    created: i64,
    updated: i64,
    role: String,
    data: String,
}

impl PartRow {
    /// What a query for parts selects, in the order [`Self::read`] takes it.
    const COLUMNS: &str = "SELECT m.time_created, m.id, p.id, p.time_created, p.time_updated,
         json_extract(m.data, '$.role'), p.data
         FROM part p JOIN message m ON m.id = p.message_id";

    fn read(row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            place: (row.get(0)?, row.get(1)?, row.get(2)?),
            created: row.get(3)?,
            updated: row.get(4)?,
            role: row.get::<_, Option<String>>(5)?.unwrap_or_default(),
            data: row.get(6)?,
        })
    }

    fn event(&self) -> Option<Event> {
        part_event(&self.place.2, self.created, &self.role, &self.data)
    }
}

/// Reads one session as it grows.
pub(super) struct Reading {
    path: PathBuf,
    session: String,
    db: Option<Connection>,
    /// SQLite's count of what others changed, as of the last read.
    version: Option<i64>,
    parts: Seen,
    errors: Seen,
    /// The parts that made a message, as many as are kept.
    shown: BTreeSet<Place>,
}

impl Reading {
    pub(super) fn new(path: PathBuf, session: String) -> Self {
        Self {
            path,
            session,
            db: None,
            version: None,
            parts: Seen::default(),
            errors: Seen::default(),
            shown: BTreeSet::new(),
        }
    }

    pub(super) fn source(&self) -> Source {
        Source::Opencode {
            db: self.path.clone(),
            session: self.session.clone(),
        }
    }

    pub(super) fn read(&mut self, transcript: &mut Transcript) -> Result<Read> {
        let Self {
            path,
            session,
            db,
            version,
            parts,
            errors,
            shown,
        } = self;
        let session = session.as_str();
        let most = transcript.most();
        let mut changes = Changes::default();
        let db = match db {
            Some(db) => db,
            None => db.insert(open_read_only(path)?),
        };
        // It tells of every session's changes, but costs no search for them.
        let now: i64 = db
            .prepare_cached("PRAGMA data_version")?
            .query_row([], |row| row.get(0))?;
        if *version == Some(now) {
            return Ok(changes.read());
        }
        // On the first read only the latest parts; afterwards
        // whatever changed.
        let latest = if parts.since == 0 {
            "m.time_created DESC, m.id DESC, p.id DESC"
        } else {
            "p.time_updated, p.id"
        };
        let at_once = most.saturating_mul(4);
        let mut rows = db
            .prepare_cached(&format!(
                "{} WHERE p.session_id = ?1 AND p.time_updated >= ?2
                 ORDER BY {latest} LIMIT ?3",
                PartRow::COLUMNS
            ))?
            .query_map(
                params![
                    session,
                    parts.since,
                    i64::try_from(at_once).unwrap_or(i64::MAX)
                ],
                PartRow::read,
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        // The next read has more, though nothing changes meanwhile.
        let is_behind = rows.len() == at_once;
        rows.sort_by(|a, b| a.place.cmp(&b.place));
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
        // opencode writes a text once it is whole, which may be after
        // the step that follows it. Such a late part takes out what
        // stands after it, which is then said again behind it.
        let late = rows
            .iter()
            .filter(|row| parts.fresh(&row.place.2, row.updated))
            .filter(|row| !shown.contains(&row.place) && row.event().is_some())
            .map(|row| &row.place)
            .find(|place| {
                shown.last().is_some_and(|last| *place < last)
                    // Older than all that is kept, it is not missed.
                    && (shown.len() < most || shown.first() < Some(*place))
            })
            .cloned();
        if let Some(late) = late {
            let after = shown.split_off(&late);
            let keys = after.into_iter().map(|(_, _, id)| id).collect();
            changes.apply(transcript, Event::Rewind { keys });
            let again = db
                .prepare_cached(&format!(
                    "{} WHERE p.session_id = ?1 AND (m.time_created, m.id, p.id) >= (?2, ?3, ?4)
                     ORDER BY m.time_created, m.id, p.id",
                    PartRow::COLUMNS
                ))?
                .query_map(params![session, late.0, late.1, late.2], PartRow::read)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            for row in again {
                if let Some(event) = row.event() {
                    changes.apply(transcript, event);
                    shown.insert(row.place);
                }
            }
        }
        // Marking goes by update time.
        let mut read: Vec<(String, i64)> = Vec::with_capacity(rows.len());
        for row in rows {
            let kept = shown.len() < most || shown.first() < Some(&row.place);
            if kept
                && parts.fresh(&row.place.2, row.updated)
                && let Some(event) = row.event()
            {
                changes.apply(transcript, event);
                shown.insert(row.place.clone());
            }
            read.push((row.place.2, row.updated));
        }
        while shown.len() > most {
            shown.pop_first();
        }
        read.sort_by_key(|(_, updated)| *updated);
        for (id, updated) in &read {
            parts.read(id, *updated);
        }
        // A session with no parts yet still counts as read once.
        parts.since = parts.since.max(1);
        for (id, created, updated, data) in failures {
            if errors.fresh(&id, updated)
                && let Some(event) = error_event(&id, created, &data)
            {
                changes.apply(transcript, event);
            }
            errors.read(&id, updated);
        }
        *version = (!is_behind).then_some(now);
        Ok(changes.read())
    }
}

#[cfg(test)]
mod tests {
    use rusqlite::ffi;

    use super::super::tests::scratch;
    use super::*;

    /// How many pages of the database were looked at so far.
    fn pages(reading: &Reading) -> i32 {
        let db = reading.db.as_ref().unwrap();
        let (mut now, mut most) = (0, 0);
        // SAFETY: the connection is open, and only this thread has it.
        let told = unsafe {
            let hits = ffi::SQLITE_DBSTATUS_CACHE_HIT;
            ffi::sqlite3_db_status(db.handle(), hits, &mut now, &mut most, 0)
        };
        assert_eq!(told, ffi::SQLITE_OK);
        now
    }

    #[test]
    fn a_conversation_is_searched_only_once_something_changed() {
        let dir = scratch("opencode-idle");
        let path = dir.join("opencode.db");
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            r#"PRAGMA journal_mode=WAL;
            CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT, time_created INTEGER,
              time_updated INTEGER, data TEXT);
            CREATE TABLE part (id TEXT PRIMARY KEY, message_id TEXT, session_id TEXT,
              time_created INTEGER, time_updated INTEGER, data TEXT);
            INSERT INTO message VALUES ('m', 's', 1, 1, '{"role":"assistant"}');"#,
        )
        .unwrap();
        let mut reading = Reading::new(path, "s".to_owned());
        let mut transcript = Transcript::default();
        let mut read = || {
            let Read::Changed(messages) = reading.read(&mut transcript).unwrap() else {
                panic!("nothing was taken out");
            };
            let texts: Vec<String> = messages.into_iter().map(|message| message.text).collect();
            (texts, pages(&reading))
        };
        let (_, mut before) = read();
        for id in 1..=3 {
            db.execute(
                r#"INSERT INTO part VALUES (?1, 'm', 's', 2, 2, '{"type":"text","text":"said"}')"#,
                [id],
            )
            .unwrap();
            let (texts, now) = read();
            assert_eq!(texts, ["said"]);
            let searched = now - before;
            let (texts, after) = read();
            assert!(texts.is_empty());
            // The first page has the count of changes.
            assert!(
                searched > 1 && after - now <= 1,
                "{searched}, {}",
                after - now
            );
            before = after;
        }
        drop(db);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
