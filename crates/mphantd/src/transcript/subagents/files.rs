//! Subagents whose conversations are files of JSON lines: Claude Code's, omp's
//! and Codex's.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, ErrorKind, Read as _, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use serde::Deserialize;
use serde_json::Value;

use super::super::find::{claude_path, inside, plain_id, reference};
use super::super::messages::{Spot, millis, text_of};
use super::super::past::{codex_file, open};
use super::super::reader::Reader;
use super::super::step::line;
use super::super::{FIRST_READ, Format, MAX_LINE, Roots};
use super::{All, EARLIER, One, Stamps, is_since, stamps};

/// How much of the end of a transcript is read first. As long as that says
/// nothing of a step, more is.
const END: u64 = 64 << 10;

/// The end of a transcript, and then what is added.
struct Tail {
    format: Format,
    path: PathBuf,
    /// How long it was when it was read, and up to where its lines were.
    len: Option<u64>,
    at: u64,
    /// The harness closed it.
    left: bool,
}

/// What a line says of the turn it is in.
enum Turn {
    GoesOn,
    Over {
        failed: bool,
    },
    /// The harness closed the transcript.
    Left,
}

impl Turn {
    fn of(format: Format, line: &Value) -> Option<Self> {
        let over = |failed| Some(Self::Over { failed });
        let kind = line["type"].as_str()?;
        let message = &line["message"];
        match (format, kind) {
            (Format::Claude, "assistant") if line["isApiErrorMessage"] == true => over(true),
            (Format::Claude, "assistant") => match message["stop_reason"].as_str() {
                None | Some("tool_use" | "pause_turn") => Some(Self::GoesOn),
                Some(_) => over(false),
            },
            (Format::Claude, "user") => {
                let said = text_of(&message["content"], &["text"]);
                match said.starts_with("[Request interrupted by user") {
                    true => over(false),
                    false => Some(Self::GoesOn),
                }
            }
            (Format::Omp, "message") if message["role"] == "assistant" => {
                match message["stopReason"].as_str() {
                    None | Some("toolUse") => Some(Self::GoesOn),
                    Some(why) => over(why == "error"),
                }
            }
            (Format::Omp, "message" | "custom_message") => Some(Self::GoesOn),
            (Format::Omp, "custom") if line["customType"] == "session_exit" => Some(Self::Left),
            (Format::Codex, "event_msg") => match line["payload"]["type"].as_str()? {
                "task_started" => Some(Self::GoesOn),
                "task_complete" => over(!line["payload"]["error"].is_null()),
                "turn_aborted" => over(false),
                _ => None,
            },
            _ => None,
        }
    }
}

impl Tail {
    fn new(format: Format, path: PathBuf) -> Self {
        Self {
            format,
            path,
            len: None,
            at: 0,
            left: false,
        }
    }

    /// Reads what is new into `one`. Returns false, with nothing read, when it
    /// was last written before `since`.
    fn read(
        &mut self,
        one: &mut One,
        cwd: Option<&str>,
        since: Option<SystemTime>,
    ) -> Result<bool> {
        let meta = match fs::metadata(&self.path) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
            meta => meta?,
        };
        let wrote = meta.modified().ok();
        one.writes(wrote);
        if !is_since(wrote, since) {
            return Ok(false);
        }
        let len = meta.len();
        let before = self.len.replace(len);
        if before == Some(len) {
            return Ok(true);
        }
        let mut file = File::open(&self.path)?;
        if before.is_some_and(|before| len >= before) {
            self.lines(&mut file, self.at, len, one, cwd)?;
            return Ok(true);
        }
        let mut back = END;
        loop {
            let from = len.saturating_sub(back);
            one.over = None;
            one.steps = Default::default();
            self.lines(&mut file, from, len, one, cwd)?;
            if from == 0 || one.steps.now().is_some() || back >= FIRST_READ {
                return Ok(true);
            }
            back *= 4;
        }
    }

    /// Reads the whole lines from `from` to `to`.
    fn lines(
        &mut self,
        file: &mut File,
        from: u64,
        to: u64,
        one: &mut One,
        cwd: Option<&str>,
    ) -> Result<()> {
        let mut bytes = Vec::with_capacity((to - from) as usize);
        file.seek(SeekFrom::Start(from))?;
        file.take(to - from).read_to_end(&mut bytes)?;
        // A line still being written waits for its end.
        let end = bytes.iter().rposition(|&b| b == b'\n');
        let end = end.map_or(0, |end| end + 1);
        self.at = from + end as u64;
        // What stands before these lines does not matter to them.
        let mut reader = Reader::of(self.format, &self.path);
        let mut events = Vec::new();
        for bytes in bytes[..end].split(|&b| b == b'\n') {
            // Where the first is cut, it is no JSON and says nothing.
            let Ok(line) = serde_json::from_slice::<Value>(bytes) else {
                continue;
            };
            reader.parse(bytes, &Spot::Line { at: 0, len: 0 }, &mut events);
            for event in events.drain(..) {
                one.steps.take(event, cwd);
            }
            if line["type"] == "session_init" {
                one.role = line["agent"].as_str().map(str::to_owned);
            }
            let at = || millis(line["timestamp"].as_str());
            match Turn::of(self.format, &line) {
                Some(Turn::GoesOn) => (one.over, self.left) = (None, false),
                Some(Turn::Over { failed }) => one.ends(at(), failed),
                Some(Turn::Left) => {
                    self.left = true;
                    if one.over.is_none() {
                        one.ends(at(), false);
                    }
                }
                None => {}
            }
        }
        Ok(())
    }
}

/// The first `most` entries of the transcript at `path`.
fn head(path: &Path, most: usize) -> Vec<Value> {
    let Ok(file) = File::open(path) else {
        return Vec::new();
    };
    let lines = BufReader::new(file.take(MAX_LINE as u64)).split(b'\n');
    let lines = lines.map_while(|line| serde_json::from_slice(&line.ok()?).ok());
    lines.take(most).collect()
}

/// The names in `dir`, which need not be there, and which of them are folders.
fn names(dir: &Path) -> Result<Vec<(String, bool)>> {
    let entries = match fs::read_dir(dir) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };
    let entries = entries.flatten().filter_map(|entry| {
        let is_folder = entry.file_type().ok()?.is_dir();
        Some((entry.file_name().into_string().ok()?, is_folder))
    });
    Ok(entries.collect())
}

// ── Claude Code ────────────────────────────────────────────────────────

/// `<conversation>/subagents/agent-<id>.jsonl`, those of subagents beside the
/// others, and to each a small note `agent-<id>.meta.json`. After `/clear`
/// those at work go on in the folder of the new conversation: the note is there
/// at once, the transcript once something is written.
pub(super) struct Claude {
    dir: PathBuf,
    /// When each note was written, and whether it says that it ended.
    notes: HashMap<String, (Option<SystemTime>, bool)>,
    tails: HashMap<String, Tail>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Note {
    agent_type: Option<String>,
    description: Option<String>,
    /// Absent when the session's own agent started it.
    parent_agent_id: Option<String>,
    /// Taken away again when it is told to go on.
    #[serde(default)]
    finished: bool,
    #[serde(default)]
    stopped_by_user: bool,
}

impl Claude {
    pub(super) fn of(roots: &Roots, id: &str, cwd: Option<&str>) -> Option<Self> {
        let transcript = claude_path(&roots.claude, id, cwd)?;
        Some(Self {
            dir: transcript.with_extension("").join("subagents"),
            notes: HashMap::new(),
            tails: HashMap::new(),
        })
    }

    pub(super) fn read(
        &mut self,
        all: &mut All,
        cwd: Option<&str>,
        since: Option<SystemTime>,
    ) -> Result<()> {
        for (name, _) in names(&self.dir)? {
            let Some(name) = name.strip_prefix("agent-") else {
                continue;
            };
            if let Some(id) = name.strip_suffix(".meta.json").filter(|id| plain_id(id)) {
                self.note(id, all.entry(id.to_owned()).or_default())?;
            } else if let Some(id) = name.strip_suffix(".jsonl").filter(|id| plain_id(id)) {
                all.entry(id.to_owned()).or_default();
                self.tails.entry(id.to_owned()).or_insert_with(|| {
                    let path = self.dir.join(format!("agent-{id}.jsonl"));
                    Tail::new(Format::Claude, path)
                });
            }
        }
        for (id, one) in all {
            let note = self.notes.get(id);
            match self.tails.get_mut(id) {
                Some(tail) => {
                    if tail.read(one, cwd, since)? && one.began.is_none() {
                        let first = head(&tail.path, 1).pop().unwrap_or_default();
                        one.began = millis(first["timestamp"].as_str());
                        if one.title.is_empty() {
                            let task = text_of(&first["message"]["content"], &["text"]);
                            one.title = line(&task).unwrap_or_default();
                        }
                    }
                    if one.conversation.is_none() {
                        let path = tail.path.to_string_lossy();
                        one.conversation = Some(reference("claude", "path", &path));
                    }
                }
                None => one.writes(note.and_then(|(at, _)| *at)),
            }
            if note.is_some_and(|(_, over)| *over) && one.over.is_none() {
                one.ends(None, false);
            }
        }
        Ok(())
    }

    fn note(&mut self, id: &str, one: &mut One) -> Result<()> {
        let path = self.dir.join(format!("agent-{id}.meta.json"));
        let wrote = fs::metadata(&path)?.modified().ok();
        if self.notes.get(id).is_some_and(|(at, _)| *at == wrote) {
            return Ok(());
        }
        // It may be half written.
        let Ok(note) = serde_json::from_slice::<Note>(&fs::read(&path)?) else {
            return Ok(());
        };
        let over = note.finished || note.stopped_by_user;
        self.notes.insert(id.to_owned(), (wrote, over));
        if let Some(title) = note.description.as_deref().and_then(line) {
            one.title = title;
        }
        one.role = note.agent_type;
        one.parent = note.parent_agent_id;
        Ok(())
    }
}

// ── omp ────────────────────────────────────────────────────────────────

/// `<transcript without its ending>/<name>.jsonl`, and those `<name>` started in
/// `<name>/<name>.<other>.jsonl` there. Who started one gave it its name. Its
/// answer is in `<name>.md` beside it once it ended.
pub(super) struct Omp {
    dir: PathBuf,
    tails: HashMap<String, Tail>,
    /// Files that are something else.
    others: HashSet<String>,
}

impl Omp {
    pub(super) fn of(roots: &Roots, path: &str) -> Option<Self> {
        let path = inside(&roots.omp, Path::new(path))?;
        Some(Self {
            dir: path.with_extension(""),
            tails: HashMap::new(),
            others: HashSet::new(),
        })
    }

    pub(super) fn read(
        &mut self,
        all: &mut All,
        cwd: Option<&str>,
        since: Option<SystemTime>,
    ) -> Result<()> {
        self.folder(&self.dir.clone(), None, all)?;
        for (id, tail) in &mut self.tails {
            let one = all.get_mut(id).expect("it was found");
            let first = tail.len.is_none();
            if !tail.read(one, cwd, since)? {
                continue;
            }
            if first && one.role.is_none() {
                // The end does not say what stands among the first entries.
                let begin = head(&tail.path, 6);
                let begin = begin.iter().find(|entry| entry["type"] == "session_init");
                let role = begin.and_then(|begin| begin["agent"].as_str());
                one.role = role.map(str::to_owned);
            }
            // omp tries again after most errors, which may take minutes.
            one.tries_again = one.over.is_some_and(|over| {
                let answered = || {
                    let answer = fs::metadata(tail.path.with_extension("md")).ok()?;
                    let failed = UNIX_EPOCH + Duration::from_millis(u64::try_from(over.at?).ok()?);
                    Some(answer.modified().ok()? + EARLIER >= failed)
                };
                over.failed && !tail.left && answered() != Some(true)
            });
        }
        Ok(())
    }

    /// Finds those in `dir`, which `parent` started.
    fn folder(&mut self, dir: &Path, parent: Option<&str>, all: &mut All) -> Result<()> {
        let (folders, files): (Vec<_>, Vec<_>) = names(dir)?
            .into_iter()
            .partition(|(_, is_folder)| *is_folder);
        for (name, _) in files {
            let Some(id) = name.strip_suffix(".jsonl") else {
                continue;
            };
            let own = match parent {
                None => Some(id),
                Some(parent) => id.strip_prefix(parent).and_then(|id| id.strip_prefix('.')),
            };
            let Some(own) = own.filter(|own| plain_id(own)) else {
                continue;
            };
            if self.tails.contains_key(id) || self.others.contains(id) {
                continue;
            }
            let path = dir.join(&name);
            let begin = head(&path, 2);
            // The session is told in the first line or the second. A file that
            // was just made has none yet.
            let Some(session) = begin.iter().find(|entry| entry["type"] == "session") else {
                if begin.iter().any(|entry| entry["type"] != "title") {
                    self.others.insert(id.to_owned());
                }
                continue;
            };
            let one = One {
                title: own.to_owned(),
                parent: parent.map(str::to_owned),
                began: millis(session["timestamp"].as_str()),
                conversation: Some(reference("omp", "path", &path.to_string_lossy())),
                ..One::default()
            };
            all.insert(id.to_owned(), one);
            self.tails
                .insert(id.to_owned(), Tail::new(Format::Omp, path));
        }
        for (name, _) in folders {
            if self.tails.contains_key(&name) {
                self.folder(&dir.join(&name), Some(&name), all)?;
            }
        }
        Ok(())
    }
}

// ── Codex ──────────────────────────────────────────────────────────────

/// Threads of their own, which the table `thread_spawn_edges` in Codex's list
/// of threads ties to the one that started them.
pub(super) struct Codex {
    id: String,
    store: Option<PathBuf>,
    read: Stamps,
    tails: HashMap<String, Tail>,
}

impl Codex {
    pub(super) fn of(id: &str) -> Self {
        Self {
            id: id.to_owned(),
            store: None,
            read: Default::default(),
            tails: HashMap::new(),
        }
    }

    pub(super) fn read(
        &mut self,
        roots: &Roots,
        all: &mut All,
        cwd: Option<&str>,
        since: Option<SystemTime>,
    ) -> Result<()> {
        if self.store.is_none() {
            self.store = codex_file(roots, "state");
        }
        let Some(store) = &self.store else {
            return Ok(());
        };
        let now = stamps(store);
        if now != self.read {
            self.threads(&store.clone(), roots, all)?;
            self.read = now;
        }
        for (id, tail) in &mut self.tails {
            tail.read(all.get_mut(id).expect("it was found"), cwd, since)?;
        }
        Ok(())
    }

    fn threads(&mut self, store: &Path, roots: &Roots, all: &mut All) -> Result<()> {
        let db = open(store)?;
        let mut query = db.prepare(
            "WITH RECURSIVE mine(id, parent) AS (
               SELECT child_thread_id, parent_thread_id FROM thread_spawn_edges
                 WHERE parent_thread_id = ?1
               UNION SELECT e.child_thread_id, e.parent_thread_id
                 FROM thread_spawn_edges e JOIN mine ON e.parent_thread_id = mine.id)
             SELECT id, nullif(parent, ?1), agent_path, agent_role, preview, created_at,
                 rollout_path FROM mine JOIN threads USING (id)",
        )?;
        let mut rows = query.query([&self.id])?;
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            if !plain_id(&id) {
                continue;
            }
            let one = all.entry(id.clone()).or_default();
            one.parent = row.get(1)?;
            // `/root/fix_the_tests/look_at_one`: what each was to be called.
            let path: Option<String> = row.get(2)?;
            let name = path.as_deref().and_then(|path| path.rsplit('/').next());
            let begins: String = row.get(4)?;
            one.title = match name.filter(|name| !name.is_empty()) {
                Some(name) => name.replace('_', " "),
                None => line(&begins).unwrap_or_default(),
            };
            one.role = row.get(3)?;
            one.began = Some(row.get::<_, i64>(5)?.saturating_mul(1000));
            // One Codex packed cannot be followed.
            let rollout: String = row.get(6)?;
            if let Some(rollout) = inside(&roots.codex, Path::new(&rollout)) {
                one.conversation = Some(reference("codex", "id", &id));
                let tail = || Tail::new(Format::Codex, rollout);
                self.tails.entry(id).or_insert_with(tail);
            }
        }
        Ok(())
    }
}
