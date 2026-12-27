//! The conversations the harnesses kept, to list them and go on with one.
//!
//! Claude Code, omp and pi have a file for each, Grok Build a folder with a note
//! of it, Codex, opencode and Antigravity a row in a database. Of a file only
//! the start and the end are read, and only once as long as it stays the same.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read as _, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use jiff::Timestamp;
use mphant_protocol::{Conversation, Role};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, params};
use serde::Deserialize;
use serde_json::Value;

use super::find::{claude_folder, claude_path, omp_id, omp_path, pi_path, plain_id};
use super::messages::{Event, Spot};
use super::reader::Reader;
use super::step::shorten;
use super::{Format, MAX_LINE, MAX_TITLE, Roots, agy, attached, open_read_only};

/// How much of a transcript's start is read for how the user began, at most,
/// and how much of its end for its title and its time. Pictures the user began
/// with stand in the same line as the words.
const START: u64 = MAX_LINE as u64;
const END: u64 = 64 << 10;

/// The conversations the harnesses of this machine kept.
pub(crate) struct Past {
    pub(super) roots: Roots,
    /// What was read of each file.
    read: Mutex<HashMap<PathBuf, Seen>>,
}

/// A file as it was when it was read, and what was in it.
struct Seen {
    len: u64,
    written: SystemTime,
    kept: Option<Kept>,
}

#[derive(Debug, Clone)]
struct Kept {
    conversation: Conversation,
    /// It can be gone on with, but does not belong on a list: no user was
    /// there when the harness ran, or the user put it away.
    unlisted: bool,
}

/// A file that tells of one conversation.
struct Note {
    kind: Kind,
    path: PathBuf,
    len: u64,
    written: SystemTime,
}

#[derive(Clone, Copy)]
enum Kind {
    Claude,
    Omp,
    Pi,
    /// `meta.json` in the folder of a conversation.
    Grok,
}

impl Note {
    fn at(kind: Kind, path: PathBuf) -> Option<Self> {
        let meta = fs::metadata(&path).ok()?;
        Some(Self {
            kind,
            len: meta.len(),
            written: meta.modified().ok().filter(|_| meta.is_file())?,
            path,
        })
    }

    /// Where the conversation itself is.
    fn transcript(&self) -> PathBuf {
        match self.kind {
            Kind::Grok => self.path.with_file_name("session.sqlite"),
            _ => self.path.clone(),
        }
    }

    fn read(&self) -> Option<Kept> {
        match self.kind {
            Kind::Claude => transcript("claude", Format::Claude, self),
            Kind::Omp => transcript("omp", Format::Omp, self),
            Kind::Pi => transcript("pi", Format::Omp, self),
            Kind::Grok => grok(self),
        }
    }
}

impl Past {
    pub fn new(roots: Roots) -> Self {
        Self {
            roots,
            read: Mutex::default(),
        }
    }

    /// Those that can be gone on with, the one used last first, at most
    /// `limit`.
    pub fn list(&self, limit: usize) -> Vec<Conversation> {
        let kept = self.kept(limit).into_iter();
        kept.map(|(conversation, _)| conversation).collect()
    }

    /// Those that [`Self::list`] has, each with the file it is in. Codex may
    /// have packed that one.
    pub(super) fn kept(&self, limit: usize) -> Vec<(Conversation, PathBuf)> {
        let mut found = Vec::new();
        for (whose, rows) in [
            ("Codex", codex(&self.roots, limit)),
            ("opencode", opencode(&self.roots, limit)),
            ("Antigravity", antigravity(&self.roots, limit)),
        ] {
            match rows {
                Ok(rows) => found.extend(rows),
                Err(e) => eprintln!("mphd: {whose}'s conversations cannot be read: {e:#}"),
            }
        }
        let mut notes = self.notes();
        notes.sort_unstable_by_key(|note| Reverse(note.written));

        let mut read = self.read.lock().expect("past lock");
        // The times of the `limit` used last. Nothing is said in a file after
        // it was written, so those written before all of them need no look.
        let mut latest: BinaryHeap<Reverse<u64>> =
            found.iter().map(|(one, _)| Reverse(one.used_at)).collect();
        for note in &notes {
            while latest.len() > limit {
                latest.pop();
            }
            let oldest = latest.peek().map_or(u64::MAX, |oldest| oldest.0);
            if latest.len() == limit && seconds(note.written) < oldest {
                break;
            }
            if let Some(kept) = remembered(&mut read, note)
                && !kept.unlisted
            {
                latest.push(Reverse(kept.conversation.used_at));
                found.push((kept.conversation, note.transcript()));
            }
        }
        // What is gone is forgotten.
        let mut before = std::mem::take(&mut *read);
        *read = notes
            .into_iter()
            .filter_map(|note| before.remove_entry(&note.path))
            .collect();
        drop(read);

        found.sort_by(|(a, _), (b, _)| b.used_at.cmp(&a.used_at).then_with(|| a.id.cmp(&b.id)));
        found.truncate(limit);
        found
    }

    /// The conversation `agent` can go on with under `id`, if there is one with
    /// something of the user's in it.
    pub fn find(&self, agent: &str, id: &str) -> Option<Conversation> {
        if !plain_id(id) {
            return None;
        }
        let roots = &self.roots;
        let (kind, path) = match agent {
            "codex" => return codex_one(roots, id).ok()?,
            "opencode" => return opencode_one(roots, id).ok()?,
            "agy" => return antigravity_row(agy::one(&roots.agy, id).ok()??),
            "claude" => (Kind::Claude, claude_path(&roots.claude, id, None)?),
            "omp" => (Kind::Omp, omp_path(&roots.omp, id)?.into()),
            "pi" => (Kind::Pi, pi_path(&roots.pi, id)?),
            "grok" => (Kind::Grok, roots.grok.join(id).join("meta.json")),
            _ => return None,
        };
        let note = Note::at(kind, path)?;
        let mut read = self.read.lock().expect("past lock");
        Some(remembered(&mut read, &note)?.conversation)
    }

    /// Every file that may tell of a conversation. Transcripts of subagents
    /// lie deeper.
    fn notes(&self) -> Vec<Note> {
        let entries = |dir: &Path| {
            let entries = fs::read_dir(dir).into_iter().flatten().flatten();
            entries.map(|entry| entry.path())
        };
        let is_transcript = |path: &PathBuf| path.extension().is_some_and(|end| end == "jsonl");
        let transcripts = |kind, root: &Path| {
            entries(root)
                .flat_map(|folder| entries(&folder))
                .filter(is_transcript)
                .filter_map(move |path| Note::at(kind, path))
                .collect::<Vec<_>>()
        };
        let mut notes = transcripts(Kind::Claude, &self.roots.claude);
        notes.extend(transcripts(Kind::Omp, &self.roots.omp));
        notes.extend(transcripts(Kind::Pi, &self.roots.pi));
        // Where pi's settings name the place, they lie there side by side.
        let own = entries(&self.roots.pi).filter(is_transcript);
        notes.extend(own.filter_map(|path| Note::at(Kind::Pi, path)));
        notes.extend(
            entries(&self.roots.grok)
                .filter_map(|folder| Note::at(Kind::Grok, folder.join("meta.json"))),
        );
        notes
    }
}

/// What `note` tells, read only when it is not as it was the last time.
fn remembered(read: &mut HashMap<PathBuf, Seen>, note: &Note) -> Option<Kept> {
    if let Some(seen) = read.get(&note.path)
        && (seen.len, seen.written) == (note.len, note.written)
    {
        return seen.kept.clone();
    }
    let kept = note.read();
    let seen = Seen {
        len: note.len,
        written: note.written,
        kept: kept.clone(),
    };
    read.insert(note.path.clone(), seen);
    kept
}

fn seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// `text` as a title: in one line, without icons of a terminal's font, such
/// as omp puts in front, which no other font has.
fn title(text: &str) -> String {
    let is_icon = |c| matches!(c, '\u{e000}'..='\u{f8ff}' | '\u{f0000}'..);
    let words = text.split(|c: char| c.is_whitespace() || is_icon(c));
    let words: Vec<&str> = words.filter(|word| !word.is_empty()).collect();
    shorten(&words.join(" "), MAX_TITLE - 1)
}

/// How the user began, as a title: without the files sent along, and without
/// what a harness or an editor put in front of it. None when nothing is left.
fn words(text: &str) -> Option<String> {
    let told = attached::mentioned(text);
    let (mut rest, files) = attached::cut(&told, true);
    if rest.is_empty() {
        // Only a picture, whose mark says so.
        let name = files.first().map(|path| attached::file(path).name);
        return Some(name.unwrap_or_else(|| title(text))).filter(|title| !title.is_empty());
    }
    // `<ide_opened_file>…</ide_opened_file>`. What the user writes about
    // looks more like `<div>`.
    while let Some((tag, inside)) = rest.strip_prefix('<').and_then(|t| t.split_once('>'))
        && tag.contains(['_', '-'])
        && tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        && let Some((_, after)) = inside.split_once(&format!("</{tag}>"))
    {
        rest = after.trim_start();
    }
    // Codex's app and extension: `# Files mentioned by the user:`, then
    // `## My request for Codex:` and the words.
    if rest.starts_with("# ")
        && let Some((_, request)) = rest.split_once("\n## My request")
    {
        rest = request.split_once('\n').map_or("", |(_, words)| words);
    }
    Some(title(rest)).filter(|title| !title.is_empty())
}

/// The first of the titles that says something.
fn first_of<const N: usize>(titles: [Option<String>; N]) -> Option<String> {
    let mut titles = titles.into_iter().flatten().map(|text| title(&text));
    titles.find(|title| !title.is_empty())
}

// ── Claude Code, omp and pi ────────────────────────────────────────────

/// What a line of theirs tells beside what was said.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Line {
    #[serde(rename = "type")]
    kind: String,
    timestamp: Option<String>,
    cwd: Option<String>,
    /// Claude Code: how it was run, `cli` or, without a user, `sdk-cli`.
    entrypoint: Option<String>,
    /// Claude Code: the folder the conversation was moved to.
    relocated_cwd: Option<String>,
    custom_title: Option<String>,
    ai_title: Option<String>,
    summary: Option<String>,
    /// omp's, in the first line, which it writes again in its place.
    title: Option<String>,
    /// pi's, where the user gave it one; none takes it away again.
    name: Option<String>,
}

#[derive(Default)]
struct About {
    /// The latest of each kind.
    custom_title: Option<String>,
    ai_title: Option<String>,
    summary: Option<String>,
    title: Option<String>,
    /// The first folder it was in, and the latest that its place among the
    /// transcripts is named after: an agent may go elsewhere, and only from
    /// there it is found again.
    cwd: Option<String>,
    home: Option<String>,
    /// When something was last said, and when anything was last written.
    said: Option<Timestamp>,
    noted: Option<Timestamp>,
    attended: bool,
    unattended: bool,
}

impl About {
    fn note(&mut self, line: &[u8], folder: &str) {
        let Ok(line) = serde_json::from_slice::<Line>(line) else {
            return;
        };
        for cwd in [line.cwd, line.relocated_cwd].into_iter().flatten() {
            if self.home.as_ref() != Some(&cwd) && claude_folder(&cwd) == folder {
                self.home = Some(cwd.clone());
            }
            self.cwd.get_or_insert(cwd);
        }
        if let Some(at) = line.timestamp.and_then(|at| at.parse().ok()) {
            self.noted = Some(at);
            if matches!(line.kind.as_str(), "user" | "assistant" | "message") {
                self.said = Some(at);
            }
        }
        if let Some(entrypoint) = line.entrypoint {
            let alone = entrypoint.starts_with("sdk-");
            self.unattended |= alone;
            self.attended |= !alone;
        }
        for (title, is) in [
            (&mut self.custom_title, line.custom_title),
            (&mut self.ai_title, line.ai_title),
            // omp and pi keep one of what they left out, for the model.
            (
                &mut self.summary,
                line.summary.filter(|_| line.kind == "summary"),
            ),
        ] {
            if is.is_some() {
                *title = is;
            }
        }
        match line.kind.as_str() {
            "title" => self.title = line.title,
            "session_info" => self.title = line.name,
            _ => {}
        }
    }
}

/// How the user began, line by line.
struct Beginning {
    reader: Reader,
    events: Vec<Event>,
    /// A command of the user's that nobody answered yet.
    command: Option<String>,
}

impl Beginning {
    /// The first words of the user, if this line has them. A command such as
    /// `/review` counts once the agent answers it: `/model` is none of its
    /// business.
    fn see(&mut self, line: &[u8]) -> Option<String> {
        const NOWHERE: Spot = Spot::Line { at: 0, len: 0 };
        const COMMAND: &[u8] = b"<command-name>";
        self.reader.parse(line, &NOWHERE, &mut self.events);
        for event in self.events.drain(..) {
            let Event::Put { role, text, .. } = event else {
                continue;
            };
            match role {
                Role::User if line.windows(COMMAND.len()).any(|part| part == COMMAND) => {
                    self.command = words(&text);
                }
                Role::User => {
                    if let Some(words) = words(&text) {
                        return Some(words);
                    }
                }
                Role::Agent | Role::Action if self.command.is_some() => {
                    return self.command.take();
                }
                _ => {}
            }
        }
        None
    }
}

fn transcript(agent: &str, format: Format, note: &Note) -> Option<Kept> {
    let name = note.path.file_stem()?.to_str()?;
    let id = match format {
        Format::Claude => Some(name).filter(|id| plain_id(id))?,
        _ => omp_id(&note.path)?,
    };
    let folder = note.path.parent()?.file_name()?.to_str()?;
    let mut about = About::default();
    let mut file = File::open(&note.path).ok()?;

    let mut beginning = Beginning {
        reader: Reader::new(format),
        events: Vec::new(),
        command: None,
    };
    let mut start = BufReader::new((&file).take(START));
    let mut line = Vec::new();
    let mut at = 0;
    let words = loop {
        line.clear();
        let read = start.read_until(b'\n', &mut line).ok()?;
        if read == 0 {
            return None;
        }
        at += read as u64;
        about.note(&line, folder);
        if let Some(words) = beginning.see(&line) {
            break words;
        }
    };

    let from = note.len.saturating_sub(END);
    if matches!(note.kind, Kind::Pi) {
        // It notes a name where that was given, and not again at the end.
        const NAMED: &[u8] = br#"{"type":"session_info""#;
        start.get_mut().set_limit(note.len);
        while at < from {
            line.clear();
            match start.read_until(b'\n', &mut line).ok()? {
                0 => break,
                read => at += read as u64,
            }
            if line.starts_with(NAMED) {
                about.note(&line, folder);
            }
        }
    }
    file.seek(SeekFrom::Start(from)).ok()?;
    let mut end = Vec::new();
    file.take(END).read_to_end(&mut end).ok()?;
    // It may begin in the middle of a line, which then is no JSON.
    for line in end.split(|&b| b == b'\n') {
        about.note(line, folder);
    }

    let written = seconds(note.written);
    let used = about.said.or(about.noted);
    let used = used.and_then(|at| u64::try_from(at.as_second()).ok());
    Some(Kept {
        conversation: Conversation {
            agent: agent.to_owned(),
            id: id.to_owned(),
            title: first_of([about.custom_title, about.ai_title, about.title])
                .or_else(|| first_of([about.summary]))
                .unwrap_or(words),
            cwd: about.home.or(about.cwd)?,
            used_at: used.map_or(written, |used| used.min(written)),
            session: None,
        },
        unlisted: about.unattended && !about.attended,
    })
}

// ── Grok Build ─────────────────────────────────────────────────────────

/// Grok names a conversation after its first prompt at once, and better later:
/// one without a title is a subagent's, or nothing was said in it.
fn grok(note: &Note) -> Option<Kept> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Meta {
        title: Option<String>,
        updated_at_ms: Option<u64>,
        #[serde(default)]
        is_archived: bool,
        workspace_paths: Vec<String>,
    }
    let folder = note.path.parent()?;
    let id = folder.file_name()?.to_str().filter(|id| plain_id(id))?;
    let meta: Meta = serde_json::from_slice(&fs::read(&note.path).ok()?).ok()?;
    let written = seconds(note.written);
    Some(Kept {
        conversation: Conversation {
            agent: "grok".to_owned(),
            id: id.to_owned(),
            title: first_of([meta.title])?,
            cwd: meta.workspace_paths.into_iter().next()?,
            used_at: meta
                .updated_at_ms
                .map_or(written, |at| (at / 1000).min(written)),
            session: None,
        },
        // `grok -p` leaves a mark.
        unlisted: meta.is_archived || folder.join("grok-headless").exists(),
    })
}

// ── The databases ──────────────────────────────────────────────────────

/// Opens a harness's database to read it, whether or not the harness runs.
pub(super) fn open(path: &Path) -> Result<Connection> {
    let mut log = path.as_os_str().to_owned();
    log.push("-wal");
    if Path::new(&log).exists() {
        return open_read_only(path);
    }
    // Nobody has it open. SQLite would make files beside it to read it, unless
    // it is told that nothing changes.
    let mut uri = "file:".to_owned();
    for c in path.to_string_lossy().chars() {
        match c {
            '%' => uri.push_str("%25"),
            '?' => uri.push_str("%3f"),
            '#' => uri.push_str("%23"),
            c => uri.push(c),
        }
    }
    uri.push_str("?immutable=1");
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
        | OpenFlags::SQLITE_OPEN_NO_MUTEX
        | OpenFlags::SQLITE_OPEN_URI;
    Ok(Connection::open_with_flags(uri, flags)?)
}

/// A database Codex has beside the folder of its rollouts:
/// `<name>_<version>.sqlite`, the newest where there are several.
pub(super) fn codex_store(roots: &Roots, name: &str) -> Result<Option<Connection>> {
    let store = codex_file(roots, name);
    store.map(|path| open(&path)).transpose()
}

pub(super) fn codex_file(roots: &Roots, name: &str) -> Option<PathBuf> {
    let entries = roots.codex.parent().map(fs::read_dir);
    let version = |path: &PathBuf| -> Option<u32> {
        let file = path.file_name()?.to_str()?.strip_suffix(".sqlite")?;
        file.strip_prefix(name)?.strip_prefix('_')?.parse().ok()
    };
    entries
        .and_then(Result::ok)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| version(path).is_some())
        .max_by_key(version)
}

/// Codex's list of its threads. The rollouts tell the same, but Codex packs
/// those it did not use for a while.
fn codex_threads(roots: &Roots) -> Result<Option<Connection>> {
    codex_store(roots, "state")
}

/// What a thread is read from. `preview` is the user's first message, and
/// `recency_at` when the user last sent one: `updated_at` changes with more
/// than that.
const THREADS: &str = "SELECT id, coalesce(name, ''), preview, cwd, recency_at, rollout_path
     FROM threads WHERE archived = 0 AND preview <> ''";

/// None when there is nothing of the user's in it, or no rollout any more.
fn codex_row(row: &Row) -> rusqlite::Result<Option<(Conversation, PathBuf)>> {
    let (id, name, preview): (String, String, String) = (row.get(0)?, row.get(1)?, row.get(2)?);
    let rollout: String = row.get(5)?;
    let there = || Path::new(&rollout).exists() || Path::new(&format!("{rollout}.zst")).exists();
    let title = first_of([Some(name)]).or_else(|| words(&preview));
    let Some(title) = title.filter(|_| plain_id(&id) && there()) else {
        return Ok(None);
    };
    let conversation = Conversation {
        agent: "codex".to_owned(),
        id,
        title,
        cwd: row.get(3)?,
        used_at: u64::try_from(row.get::<_, i64>(4)?).unwrap_or_default(),
        session: None,
    };
    Ok(Some((conversation, rollout.into())))
}

/// The user's own threads, not those of `codex exec`, reviews and subagents.
fn codex(roots: &Roots, limit: usize) -> Result<Vec<(Conversation, PathBuf)>> {
    let Some(db) = codex_threads(roots)? else {
        return Ok(Vec::new());
    };
    let mut query = db.prepare(&format!(
        "{THREADS} AND source IN ('cli', 'vscode') ORDER BY recency_at DESC"
    ))?;
    let rows = query.query_map([], codex_row)?;
    let found = rows.filter_map(rusqlite::Result::transpose).take(limit);
    Ok(found.collect::<rusqlite::Result<_>>()?)
}

/// Those begun in the folder `cwd`.
pub(super) fn codex_in(roots: &Roots, cwd: &str) -> Result<Vec<Conversation>> {
    let Some(db) = codex_threads(roots)? else {
        return Ok(Vec::new());
    };
    let mut query = db.prepare(&format!(
        "{THREADS} AND source IN ('cli', 'vscode') AND cwd = ?1"
    ))?;
    let rows = query.query_map([cwd], codex_row)?;
    let found = rows.filter_map(rusqlite::Result::transpose);
    let found = found.map(|row| row.map(|(conversation, _)| conversation));
    Ok(found.collect::<rusqlite::Result<_>>()?)
}

fn codex_one(roots: &Roots, id: &str) -> Result<Option<Conversation>> {
    let Some(db) = codex_threads(roots)? else {
        return Ok(None);
    };
    let row = db.query_row(&format!("{THREADS} AND id = ?1"), [id], codex_row);
    Ok(row
        .optional()?
        .flatten()
        .map(|(conversation, _)| conversation))
}

/// None when there is nothing of the user's in it.
fn antigravity_row(row: agy::Listed) -> Option<Conversation> {
    Some(Conversation {
        agent: "agy".to_owned(),
        title: first_of([row.title]).or_else(|| words(&row.words))?,
        id: row.id,
        cwd: row.cwd,
        used_at: row.used_at,
        session: None,
    })
}

/// The user's own conversations, not those of subagents and `agy -p`.
fn antigravity(roots: &Roots, limit: usize) -> Result<Vec<(Conversation, PathBuf)>> {
    let rows = agy::all(&roots.agy, limit)?;
    let found = rows.into_iter().filter_map(antigravity_row);
    let placed = found.map(|one| {
        let path = agy::place(&roots.agy, &one.id);
        (one, path)
    });
    Ok(placed.collect())
}

/// opencode's conversations with when something was last said in them.
const SESSIONS: &str = "SELECT id, title, directory, permission,
     (SELECT max(time_created) FROM message WHERE session_id = session.id) AS said
     FROM session WHERE time_archived IS NULL AND said IS NOT NULL";

/// None when there is nothing of the user's in it.
fn opencode_row(db: &Connection, row: &Row) -> rusqlite::Result<Option<Kept>> {
    let id: String = row.get(0)?;
    let first: Option<String> = db
        .prepare_cached(
            "SELECT json_extract(p.data, '$.text')
             FROM message m JOIN part p ON p.message_id = m.id
             WHERE m.session_id = ?1 AND json_extract(m.data, '$.role') = 'user'
               AND json_extract(p.data, '$.type') = 'text'
               AND coalesce(json_extract(p.data, '$.synthetic'), 0) = 0
             ORDER BY m.time_created, m.id, p.id LIMIT 1",
        )?
        .query_row([&id], |row| row.get(0))
        .optional()?;
    let Some(words) = first.as_deref().and_then(words).filter(|_| plain_id(&id)) else {
        return Ok(None);
    };
    // Until a model named it: `New session - 2026-12-26T10:05:00.000Z`.
    let unnamed = |title: &String| {
        let made = title.strip_prefix("New session - ");
        made.is_some_and(|at| at.parse::<Timestamp>().is_ok())
    };
    let named: Option<String> = row.get(1)?;
    let permission: Option<String> = row.get(3)?;
    let said: i64 = row.get(4)?;
    Ok(Some(Kept {
        conversation: Conversation {
            agent: "opencode".to_owned(),
            title: first_of([named.filter(|title| !unnamed(title))]).unwrap_or(words),
            cwd: row.get(2)?,
            used_at: u64::try_from(said / 1000).unwrap_or_default(),
            id,
            session: None,
        },
        unlisted: permission.is_some_and(|rules| asks_nobody(&rules)),
    }))
}

/// Whether these are the rules `opencode run` begins a conversation with: the
/// agent may not ask the user anything.
fn asks_nobody(rules: &str) -> bool {
    let rules: Value = serde_json::from_str(rules).unwrap_or_default();
    let mut rules = rules.as_array().into_iter().flatten();
    rules.any(|rule| rule["permission"] == "question" && rule["action"] == "deny")
}

/// The user's own conversations, not those of subagents.
fn opencode(roots: &Roots, limit: usize) -> Result<Vec<(Conversation, PathBuf)>> {
    if !roots.opencode.is_file() {
        return Ok(Vec::new());
    }
    let db = open(&roots.opencode)?;
    let mut query = db.prepare(&format!(
        "{SESSIONS} AND parent_id IS NULL ORDER BY said DESC"
    ))?;
    let rows = query.query_map([], |row| opencode_row(&db, row))?;
    let found = rows
        .filter_map(rusqlite::Result::transpose)
        .filter(|kept| kept.as_ref().map_or(true, |kept| !kept.unlisted))
        .map(|kept| kept.map(|kept| (kept.conversation, roots.opencode.clone())))
        .take(limit);
    Ok(found.collect::<rusqlite::Result<_>>()?)
}

fn opencode_one(roots: &Roots, id: &str) -> Result<Option<Conversation>> {
    if !roots.opencode.is_file() {
        return Ok(None);
    }
    let db = open(&roots.opencode)?;
    let query = format!("{SESSIONS} AND id = ?1");
    let row = db.query_row(&query, params![id], |row| opencode_row(&db, row));
    Ok(row.optional()?.flatten().map(|kept| kept.conversation))
}
