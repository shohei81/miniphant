//! Where the harnesses keep their transcripts, and which one is the
//! conversation of the agent in a terminal.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read as _, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use jiff::{Timestamp, ZonedDateTime};
use mphant_protocol::diagnostics::ConversationFrom;
use rusqlite::params;
use serde::Deserialize;
use serde_json::Value;

use super::{
    AgentSession, Format, MAX_LINE, MAX_PARTS, Roots, Source, agy, open_read_only, past, resumed,
};
use crate::agents;

/// A harness session id as harnesses make them: letters, digits, `-`, `_`.
pub(super) fn plain_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Whether the reference names a transcript of a kind the hub reads.
pub(super) fn readable(session: &AgentSession) -> bool {
    match (session.agent.as_str(), session.kind.as_str()) {
        ("claude" | "codex" | "opencode" | "grok" | "pi" | "agy", "id") => plain_id(&session.value),
        // A subagent's.
        ("claude", "path") | ("omp", "path") => {
            session.value.starts_with('/') && session.value.ends_with(".jsonl")
        }
        _ => false,
    }
}

/// `path` resolved, if it is a file inside `root`.
pub(super) fn inside(root: &Path, path: &Path) -> Option<PathBuf> {
    let root = root.canonicalize().ok()?;
    let path = path.canonicalize().ok()?;
    (path.starts_with(&root) && path.is_file()).then_some(path)
}

/// The directory entries of `dir`, newest name first.
pub(super) fn newest_first(dir: &Path) -> Vec<PathBuf> {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .collect();
    entries.sort_unstable_by(|a, b| b.cmp(a));
    entries
}

/// What Claude Code calls the folder `cwd` in its own.
pub(super) fn claude_folder(cwd: &str) -> String {
    cwd.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

/// Claude Code keeps `<projects>/<directory as a name>/<id>.jsonl`, the
/// directory being where the session started.
pub(super) fn claude_path(root: &Path, id: &str, cwd: Option<&str>) -> Option<PathBuf> {
    let name = format!("{id}.jsonl");
    let guess = cwd.map(|cwd| root.join(claude_folder(cwd)).join(&name));
    guess.and_then(|path| inside(root, &path)).or_else(|| {
        newest_first(root)
            .iter()
            .find_map(|dir| inside(root, &dir.join(&name)))
    })
}

/// The newest Codex rollout in `root` whose name `matches`, looking no
/// further back than the day directory `since` (`YYYY/MM/DD`).
fn codex_file(
    root: &Path,
    since: Option<&Path>,
    matches: impl Fn(&str) -> bool,
) -> Option<PathBuf> {
    for year in newest_first(root) {
        for month in newest_first(&year) {
            for day in newest_first(&month) {
                if since.is_some_and(|since| day.strip_prefix(root).is_ok_and(|d| d < since)) {
                    return None;
                }
                for file in newest_first(&day) {
                    let name = file
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or_default();
                    if name.starts_with("rollout-") && name.ends_with(".jsonl") && matches(name) {
                        return inside(root, &file);
                    }
                }
            }
        }
    }
    None
}

/// Whether a rollout's name is one of session `id`'s: Codex keeps
/// `<sessions>/YYYY/MM/DD/rollout-<time>-<id>.jsonl`, and after a rewind
/// goes on in `rollout-<time>-<id>_<part>.jsonl`.
fn codex_names(name: &str, id: &str) -> bool {
    name.ends_with(&format!("-{id}.jsonl")) || name.contains(&format!("-{id}_"))
}

/// The newest rollout of session `id`.
fn codex_path(root: &Path, id: &str) -> Option<PathBuf> {
    codex_file(root, None, |name| codex_names(name, id))
}

/// The session a rollout belongs to, from its name.
fn codex_session(path: &Path) -> Option<&str> {
    let name = path.file_name()?.to_str()?;
    let rest = name.strip_prefix("rollout-")?.strip_suffix(".jsonl")?;
    // `<time>-`, the time as `2026-12-18T04-47-57`.
    let id = rest.get(20..)?.split('_').next()?;
    plain_id(id).then_some(id)
}

/// A rollout of the same session newer than `path`: Codex started one
/// when the user rewound.
pub(super) fn codex_newer(path: &Path) -> Option<PathBuf> {
    let root = path.ancestors().nth(4)?;
    let since = path.parent()?.strip_prefix(root).ok()?;
    let id = codex_session(path)?;
    let newest = codex_file(root, Some(since), |name| codex_names(name, id))?;
    (newest != path).then_some(newest)
}

/// What a rollout goes on from, as its first line says:
/// `{"type":"session_meta","payload":{"history_base":{"thread_id":…,
/// "end_byte_offset":…}}}`, the first that many bytes of the rollout of
/// that thread.
fn codex_base(path: &Path) -> Option<(String, u64)> {
    let first = first_line(path)?;
    if first["type"] != "session_meta" {
        return None;
    }
    let base = &first["payload"]["history_base"];
    let thread = base["thread_id"].as_str().filter(|t| plain_id(t))?;
    Some((thread.to_owned(), base["end_byte_offset"].as_u64()?))
}

/// The entry on the first line of a transcript.
fn first_line(path: &Path) -> Option<Value> {
    let mut line = Vec::new();
    BufReader::new(File::open(path).ok()?.take(MAX_LINE as u64))
        .read_until(b'\n', &mut line)
        .ok()?;
    serde_json::from_slice(&line).ok()
}

/// The parts of earlier rollouts a rollout goes on from, oldest first:
/// each file and how many of its bytes are the conversation's.
pub(super) fn codex_history(path: &Path) -> Vec<(PathBuf, u64)> {
    let Some(root) = path.ancestors().nth(4) else {
        return Vec::new();
    };
    let mut parts: Vec<(PathBuf, u64)> = Vec::new();
    let mut next = path.to_path_buf();
    while parts.len() < MAX_PARTS {
        let Some((thread, end)) = codex_base(&next) else {
            break;
        };
        let Some(base) = codex_file(root, None, |name| {
            name.ends_with(&format!("-{thread}.jsonl"))
                || name.ends_with(&format!("_{thread}.jsonl"))
        }) else {
            break;
        };
        if base == path || parts.iter().any(|(part, _)| *part == base) {
            break;
        }
        let len = fs::metadata(&base).map_or(0, |meta| meta.len());
        parts.push((base.clone(), end.min(len)));
        next = base;
    }
    parts.reverse();
    parts
}

/// Finds the transcript the reference names. `None` while it is not
/// there (yet), or when it lies outside the harness's own directory.
pub(super) fn locate(roots: &Roots, session: &AgentSession, cwd: Option<&str>) -> Option<Source> {
    if !readable(session) {
        return None;
    }
    let value = session.value.as_str();
    match session.agent.as_str() {
        "omp" => inside(&roots.omp, Path::new(value)).map(|path| Source::File(Format::Omp, path)),
        "claude" => {
            let path = match session.kind.as_str() {
                "path" => inside(&roots.claude, Path::new(value)),
                _ => claude_path(&roots.claude, value, cwd),
            };
            path.map(|path| Source::File(Format::Claude, path))
        }
        "codex" => codex_path(&roots.codex, value).map(|path| Source::File(Format::Codex, path)),
        "pi" => pi_path(&roots.pi, value).map(|path| Source::File(Format::Omp, path)),
        "opencode" => roots.opencode.is_file().then(|| Source::Opencode {
            db: roots.opencode.clone(),
            session: value.to_owned(),
        }),
        "grok" => inside(&roots.grok, &roots.grok.join(value).join("session.sqlite"))
            .map(|db| Source::Grok { db }),
        "agy" => inside(&roots.agy, &agy::place(&roots.agy, value)).map(|db| Source::Agy { db }),
        _ => None,
    }
}

/// A transcript that may be the one a terminal's agent writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Candidate {
    pub session: AgentSession,
    /// When it was begun, and last written.
    pub born: SystemTime,
    pub written: SystemTime,
    /// What its harness calls the conversation, where it says so.
    pub title: Option<String>,
}

impl Candidate {
    /// The title of `writer`'s terminal is its name.
    fn is_named(&self, writer: &Writer) -> bool {
        let title = self.title.as_deref();
        title.is_some_and(|title| names(writer, title))
    }
}

/// How much earlier than the hub learns of it something may have been
/// written: an entry is there before its turn shows on the screen.
const EARLIER: Duration = Duration::from_secs(1);
/// How long after a prompt was sent its turn may show.
const LATER: Duration = Duration::from_secs(5);
/// How far a file's time may lie behind the clock: Linux takes the one of its
/// last tick, so that what was written after a prompt may seem to be from before.
const TICK: Duration = Duration::from_millis(10);

/// An agent whose transcript is looked for.
pub(crate) struct Writer<'a> {
    pub agent: &'a str,
    pub pid: u32,
    /// The folder it works in, as the system has it.
    pub cwd: &'a Path,
    pub started: SystemTime,
    /// Its terminal's name, e.g. `ttys003`.
    pub tty: Option<&'a str>,
    /// The id it was told to use.
    pub given: Option<&'a str>,
    /// When its latest turn showed, if the hub saw one.
    pub turn: Option<SystemTime>,
    /// When something was last sent to it with Enter.
    pub sent: Option<SystemTime>,
    /// Whether the hub saw it start: until its first turn it wrote nothing
    /// then.
    pub watched: bool,
    /// Its terminal's title, without what only names the agent and what it does.
    pub title: &'a str,
    /// What it shows of the conversation that it was just told to go on with,
    /// where nothing else says which one that is.
    pub resumed: &'a [String],
    /// What it calls the one it shows, or the beginning of that and `…`.
    pub named: Option<&'a str>,
    /// When it last showed that of the conversation found before.
    pub seen: Option<SystemTime>,
}

pub(super) fn reference(agent: &str, kind: &str, value: &str) -> AgentSession {
    AgentSession {
        agent: agent.to_owned(),
        kind: kind.to_owned(),
        value: value.to_owned(),
    }
}

fn since(time: SystemTime, earliest: SystemTime) -> bool {
    time + EARLIER >= earliest
}

/// Whether the title of `writer`'s terminal is the name `title` of a
/// conversation, of a long one perhaps only the beginning: `Please look at
/// every sin…`, or with three dots.
fn names(writer: &Writer, title: &str) -> bool {
    /// How much of it is left at least.
    const LEFT: usize = 20;
    let shown = match writer.agent {
        // `conversation | folder`
        "codex" => writer.title.rsplit_once(" | ").map_or("", |(name, _)| name),
        _ => writer.title,
    };
    // The title may have lost the signs it began with.
    let bare = |name| str::trim_start_matches(name, |c: char| !c.is_alphanumeric());
    let (shown, title) = (bare(shown), bare(title));
    let cut = shown
        .strip_suffix('…')
        .or_else(|| shown.strip_suffix("..."));
    let begins = |cut: &str| cut.chars().count() >= LEFT && title.starts_with(cut);
    !shown.is_empty() && (shown == title || cut.is_some_and(begins))
}

/// The conversation of an agent, as [`find`] found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Found {
    pub session: AgentSession,
    /// By what; none when nothing new speaks for the one found before.
    pub from: Option<ConversationFrom>,
}

/// Finds the conversation `writer` has now. `current` is the one found
/// before, `taken` are those of other terminals. What the harness itself
/// noted of its terminal or process counts first, then the one it shows that
/// it goes on with, then the id it was told to use, then what was written in
/// its folder while it worked.
pub(crate) fn find(
    roots: &Roots,
    writer: &Writer,
    current: Option<&AgentSession>,
    taken: &HashSet<String>,
) -> Option<Found> {
    let found = |session, from| Some(Found { session, from });
    if let Some(shown) = grok_named(roots, writer) {
        return found(shown, Some(ConversationFrom::Screen));
    }
    if let Some(noted) = noted(roots, writer, current) {
        return found(noted, Some(ConversationFrom::Note));
    }
    if !writer.resumed.is_empty()
        && let Some(shown) = resumed::find(&roots.pi, writer.resumed, taken)
    {
        return found(shown, Some(ConversationFrom::Screen));
    }
    let before = current;
    let current = current.cloned();
    let current = current.or_else(|| by_id(roots, writer.agent, writer.given?));
    let mut there = candidates(roots, writer);
    there.retain(|one| !taken.contains(&one.session.value));
    let titled: Vec<AgentSession> = there
        .iter()
        .filter(|one| one.is_named(writer))
        .map(|one| one.session.clone())
        .collect();
    let session = choose(writer, current.clone(), there)?;
    let from = match () {
        () if titled.contains(&session) => Some(ConversationFrom::Title),
        () if before == Some(&session) => None,
        () if current.as_ref() == Some(&session) => Some(ConversationFrom::Started),
        () => Some(ConversationFrom::Newest),
    };
    found(session, from)
}

/// The conversation that `agent` keeps under `id`.
pub(crate) fn by_id(roots: &Roots, agent: &str, id: &str) -> Option<AgentSession> {
    match agent {
        "omp" => omp_path(&roots.omp, id).map(|path| reference("omp", "path", &path)),
        agent => Some(reference(agent, "id", id)),
    }
}

/// Which of `found` is the conversation of `writer`.
pub(super) fn choose(
    writer: &Writer,
    current: Option<AgentSession>,
    mut found: Vec<Candidate>,
) -> Option<AgentSession> {
    // The one the terminal's title names is open, also before anything is said
    // in it.
    let named = found.iter().filter(|found| found.is_named(writer));
    if let Some(open) = named.max_by_key(|found| found.written) {
        return Some(open.session.clone());
    }
    // What it writes to now was written since then. A turn that is over at
    // once never shows, so what was sent may be all there is to go by.
    let sent = writer.sent.map(|sent| sent - TICK);
    let (from, works) = match (writer.turn, sent) {
        (Some(turn), Some(sent)) if turn >= sent && turn <= sent + LATER => (sent, true),
        (Some(turn), sent) if sent.is_none_or(|sent| turn >= sent) => (turn - EARLIER, true),
        (_, Some(sent)) => (sent, false),
        _ if current.is_some() || writer.watched => return current,
        _ => (writer.started, false),
    };
    found.retain(|found| found.written >= from);
    let begun = |found: &Candidate| found.born >= from;
    let goes_on = found
        .iter()
        .find(|found| Some(&found.session) == current.as_ref());
    if let Some(goes_on) = goes_on {
        // `/clear` writes a last word into the old one as the new one
        // begins.
        let left = |other: &Candidate| {
            Some(from) == sent
                && begun(other)
                && other.born <= from + TICK + EARLIER
                && other.written >= goes_on.written
                && other.session != goes_on.session
        };
        if !found.iter().any(left) {
            return current;
        }
    }
    if !works && current.is_some() {
        // Not every Enter is a prompt: only a conversation that began with
        // it is surely another one.
        found.retain(begun);
    }
    // One begun with this prompt is likelier than one that goes on, the
    // first one after it above all.
    found
        .into_iter()
        .max_by_key(|found| {
            let first = begun(found).then_some(std::cmp::Reverse(found.born));
            (first, found.written)
        })
        .map(|found| found.session)
        .or(current)
}

/// The conversation a harness noted for the terminal or the process it runs
/// in: Claude Code in `sessions/<process>.json`; omp in
/// `agent/terminal-sessions/<terminal>`, the folder and then the transcript a
/// line each; Grok Build in `active_sessions.json`; Codex and Antigravity by the
/// lock they hold.
fn noted(roots: &Roots, writer: &Writer, current: Option<&AgentSession>) -> Option<AgentSession> {
    match writer.agent {
        "claude" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Running {
                session_id: String,
            }
            let note = format!("sessions/{}.json", writer.pid);
            let note = roots.claude.parent()?.join(note);
            // Processes' numbers are used again.
            if !since(fs::metadata(&note).ok()?.modified().ok()?, writer.started) {
                return None;
            }
            let own: Running = serde_json::from_slice(&fs::read(note).ok()?).ok()?;
            Some(reference("claude", "id", &own.session_id)).filter(readable)
        }
        "omp" => {
            let note = roots
                .omp
                .parent()?
                .join("terminal-sessions")
                .join(writer.tty?);
            // Terminals' names are used again.
            if !since(fs::metadata(&note).ok()?.modified().ok()?, writer.started) {
                return None;
            }
            let text = fs::read_to_string(note).ok()?;
            let path = text.lines().nth(1)?;
            Some(reference("omp", "path", path)).filter(readable)
        }
        "grok" => {
            let own = grok_open(roots, writer)?;
            let (latest, last) = own.last()?;
            if own.len() == 1 {
                return Some(last.clone());
            }
            // The latest stands last, but it goes back to one that it has open
            // without a word here, and names that in its title only with the next
            // prompt.
            let log = roots.grok.parent()?.parent()?.join("logs/unified.jsonl");
            let went = grok_last(&log, writer.pid).filter(|went| went.at >= *latest);
            let own = own.iter().map(|(_, one)| one);
            // Its dashboard, and a narrow screen, name none: then it is still the
            // one that was named last.
            let seen = writer.seen.and_then(|at| Timestamp::try_from(at).ok());
            if let Some(seen) = seen.filter(|seen| seen >= latest)
                && went.as_ref().is_none_or(|went| went.at <= seen)
                && let Some(still) = own.clone().find(|one| Some(*one) == current)
            {
                return Some(still.clone());
            }
            let mut there = own.clone();
            let back = went.filter(|went| !went.said);
            let back = back.and_then(|back| there.find(|one| one.value == back.id));
            let named = |one: &&AgentSession| {
                let title = grok_title(&roots.grok, &one.value);
                title.is_some_and(|title| names(writer, &title))
            };
            let shown = back.or_else(|| own.rev().find(named));
            Some(shown.unwrap_or(last).clone())
        }
        "codex" => codex_noted(&roots.codex, writer.pid),
        "agy" => agy::noted(&roots.agy, writer.pid),
        _ => None,
    }
}

/// The sessions that the Grok Build of `writer` has open, and since when.
fn grok_open(roots: &Roots, writer: &Writer) -> Option<Vec<(Timestamp, AgentSession)>> {
    #[derive(Deserialize)]
    struct Active {
        session_id: String,
        pid: u32,
        opened_at: String,
    }
    let list = roots.grok.parent()?.parent()?.join("active_sessions.json");
    let list: Vec<Active> = serde_json::from_slice(&fs::read(list).ok()?).ok()?;
    let own = list.into_iter().filter(|active| active.pid == writer.pid);
    let own = own.filter_map(|active| {
        let opened: Timestamp = active.opened_at.parse().ok()?;
        let session = reference("grok", "id", &active.session_id);
        let is_own = since(opened.try_into().ok()?, writer.started) && readable(&session);
        is_own.then_some((opened, session))
    });
    Some(own.collect())
}

/// The one of its open sessions that Grok Build names on its screen, if it is
/// one alone.
fn grok_named(roots: &Roots, writer: &Writer) -> Option<AgentSession> {
    let name = writer.named?;
    let cut = name.strip_suffix('…');
    let mut fit = grok_open(roots, writer)?.into_iter().filter(|(_, one)| {
        let title = grok_title(&roots.grok, &one.value);
        title.is_some_and(|title| title == name || cut.is_some_and(|cut| title.starts_with(cut)))
    });
    let (_, shown) = fit.next()?;
    fit.next().is_none().then_some(shown)
}

/// What Grok Build did last of what its log tells.
struct Went {
    at: Timestamp,
    /// The session it was in.
    id: String,
    /// Something was said there; else `/resume` went to it.
    said: bool,
}

/// What the Grok Build with the process `pid` did last, as its `log` has it.
fn grok_last(log: &Path, pid: u32) -> Option<Went> {
    /// How much of the log's end is read.
    const END: u64 = 256 << 10;
    const WENT: &str = "session.resume.ended";
    const SAID: &str = "prompt.acp_send.start";
    #[derive(Deserialize)]
    struct Line {
        ts: String,
        pid: u32,
        msg: String,
        sid: Option<String>,
    }
    let mut file = File::open(log).ok()?;
    let from = file.metadata().ok()?.len().saturating_sub(END);
    file.seek(SeekFrom::Start(from)).ok()?;
    let mut end = Vec::new();
    file.take(END).read_to_end(&mut end).ok()?;
    let mut lines = end
        .rsplit(|&b| b == b'\n')
        .filter_map(|line| serde_json::from_slice::<Line>(line).ok())
        .filter(|line| line.pid == pid);
    let last = lines.find(|line| [WENT, SAID].contains(&line.msg.as_str()))?;
    Some(Went {
        at: last.ts.parse().ok()?,
        id: last.sid?,
        said: last.msg == SAID,
    })
}

/// What Grok Build calls its session `id`.
fn grok_title(root: &Path, id: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct Meta {
        title: String,
    }
    let meta = fs::read(root.join(id).join("meta.json")).ok()?;
    Some(serde_json::from_slice::<Meta>(&meta).ok()?.title)
}

/// The session Codex shows: it holds a lock `thread-writer-locks/<id>.lock` for
/// each that it has open, and takes it anew when it goes there. Its subagents
/// write sessions of their own, which name them as their source.
fn codex_noted(root: &Path, pid: u32) -> Option<AgentSession> {
    let locks = root
        .parent()?
        .join("thread-writer-locks")
        .canonicalize()
        .ok()?;
    let open = agents::open_files(pid);
    let lock = |file: &PathBuf| {
        let id = file.strip_prefix(&locks).ok()?.to_str()?;
        let id = id.strip_suffix(".lock").filter(|id| plain_id(id))?;
        Some((fs::metadata(file).ok()?.modified().ok()?, id.to_owned()))
    };
    let mut held: Vec<(SystemTime, String)> = open.iter().filter_map(lock).collect();
    held.sort_unstable();
    let is_users = |id: &str| {
        let rollout = open.iter().find(|file| codex_session(file) == Some(id));
        let first = rollout.and_then(|rollout| first_line(rollout));
        first.is_none_or(|first| !first["payload"]["source"].is_object())
    };
    let shown = held.iter().rev().find(|(_, id)| is_users(id));
    shown.map(|(_, id)| reference("codex", "id", id))
}

/// The id a harness goes on with a conversation by. omp's is in the name of
/// its transcript.
pub(crate) fn id_of(session: &AgentSession) -> Option<&str> {
    match session.kind.as_str() {
        "path" => omp_id(Path::new(&session.value)),
        _ => Some(&session.value),
    }
}

/// The id in the name of omp's or pi's transcript at `path`.
pub(super) fn omp_id(path: &Path) -> Option<&str> {
    let (_, id) = path.file_stem()?.to_str()?.split_once('_')?;
    plain_id(id).then_some(id)
}

/// The transcript omp keeps under `id`:
/// `<sessions>/<folder as a name>/<time>_<id>.jsonl`.
pub(super) fn omp_path(root: &Path, id: &str) -> Option<String> {
    let end = format!("_{id}.jsonl");
    let file = newest_first(root)
        .iter()
        .flat_map(|dir| newest_first(dir))
        .find(|file| file.to_string_lossy().ends_with(&end))?;
    Some(file.to_string_lossy().into_owned())
}

/// What pi calls the folder `cwd` in its own.
pub(super) fn pi_folder(cwd: &str) -> String {
    let cwd = cwd.strip_prefix('/').unwrap_or(cwd);
    format!("--{}--", cwd.replace(['/', ':', '\\'], "-"))
}

/// The transcript pi keeps under `id`, named like omp's. Where its settings
/// name the place, all lie there, without a folder for each folder worked in.
pub(super) fn pi_path(root: &Path, id: &str) -> Option<PathBuf> {
    let end = format!("_{id}.jsonl");
    let is = |file: &PathBuf| file.to_string_lossy().ends_with(&end);
    let entries = newest_first(root);
    let file = entries.iter().find(|file| is(file)).cloned();
    let file = file.or_else(|| {
        let mut files = entries.iter().flat_map(|dir| newest_first(dir));
        files.find(is)
    })?;
    inside(root, &file)
}

/// The transcripts written since `writer` started for conversations in its
/// folder, and those its terminal is named after.
fn candidates(roots: &Roots, writer: &Writer) -> Vec<Candidate> {
    let file = |path: &Path, session: AgentSession| {
        let meta = fs::metadata(path).ok()?;
        let written = meta.modified().ok()?;
        (meta.is_file() && since(written, writer.started)).then(|| Candidate {
            session,
            born: meta.created().unwrap_or(written),
            written,
            title: None,
        })
    };
    match writer.agent {
        "claude" => newest_first(
            &roots
                .claude
                .join(claude_folder(&writer.cwd.to_string_lossy())),
        )
        .iter()
        .filter_map(|path| {
            let id = path.file_name()?.to_str()?.strip_suffix(".jsonl")?;
            file(path, reference("claude", "id", id)).filter(|c| readable(&c.session))
        })
        .collect(),
        "codex" => {
            let written = codex_since(&roots.codex, writer.started);
            let written = written.iter().filter_map(|path| {
                let found = file(path, reference("codex", "id", codex_session(path)?))?;
                (codex_cwd(path)?.as_path() == writer.cwd).then_some(found)
            });
            // One that shares a server with others holds no lock itself.
            let threads = past::codex_in(roots, &writer.cwd.to_string_lossy());
            let threads = threads.unwrap_or_default().into_iter();
            let named = threads.filter(|thread| names(writer, &thread.title));
            let named = named.map(|thread| {
                let used = UNIX_EPOCH + Duration::from_secs(thread.used_at);
                Candidate {
                    session: reference("codex", "id", &thread.id),
                    born: used,
                    written: used,
                    title: Some(thread.title),
                }
            });
            written.chain(named).collect()
        }
        "pi" => {
            let folder = pi_folder(&writer.cwd.to_string_lossy());
            let mut files = newest_first(&roots.pi.join(folder));
            files.extend(newest_first(&roots.pi));
            let written = files.iter().filter_map(|path| {
                let found = file(path, reference("pi", "id", omp_id(path)?))?;
                let cwd = first_line(path)?["cwd"].as_str().map(PathBuf::from)?;
                let cwd = cwd.canonicalize().unwrap_or(cwd);
                (cwd == writer.cwd).then_some(found)
            });
            written.collect()
        }
        "opencode" => opencode_since(roots, writer).unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// The rollouts in the day folders from the day of `since` on.
fn codex_since(root: &Path, since: SystemTime) -> Vec<PathBuf> {
    // The folders go by local time; a day earlier for a clock that changed.
    let Ok(day) = ZonedDateTime::try_from(since).and_then(|at| at.yesterday()) else {
        return Vec::new();
    };
    let first = root.join(day.strftime("%Y/%m/%d").to_string());
    let day = |depth: usize| first.ancestors().nth(depth).map(Path::to_path_buf);
    let from = |dir: &Path, depth: usize| {
        let mut entries = newest_first(dir);
        entries.retain(|entry| Some(entry) >= day(depth).as_ref());
        entries
    };
    from(root, 2)
        .iter()
        .flat_map(|year| from(year, 1))
        .flat_map(|month| from(&month, 0))
        .flat_map(|day| newest_first(&day))
        .filter(|path| codex_session(path).is_some())
        .collect()
}

/// The folder a rollout's conversation is in, as its first line says.
fn codex_cwd(path: &Path) -> Option<PathBuf> {
    let first = first_line(path)?;
    let cwd = PathBuf::from(first["payload"]["cwd"].as_str()?);
    Some(cwd.canonicalize().unwrap_or(cwd))
}

/// The conversations in opencode's database: those that something happened in
/// since it was started, and those the terminal may be named after.
fn opencode_since(roots: &Roots, writer: &Writer) -> Result<Vec<Candidate>> {
    if !roots.opencode.is_file() {
        return Ok(Vec::new());
    }
    let millis = |time: SystemTime| {
        time.duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_millis() as i64)
    };
    let db = open_read_only(&roots.opencode)?;
    let mut query = db.prepare(
        "SELECT id, title, time_created, time_updated FROM session \
         WHERE directory = ?1 AND parent_id IS NULL \
         AND (time_updated >= ?2 OR ?3 <> '' AND substr(title, 1, length(?3)) = ?3)",
    )?;
    let earliest = millis(writer.started) - EARLIER.as_millis() as i64;
    let shown = writer.title.trim_end_matches('…');
    let cwd = writer.cwd.to_string_lossy();
    let rows = query.query_map(params![cwd, earliest, shown], |row| {
        let time = |at: i64| UNIX_EPOCH + Duration::from_millis(at.max(0) as u64);
        Ok(Candidate {
            session: reference("opencode", "id", &row.get::<_, String>(0)?),
            title: Some(row.get(1)?),
            born: time(row.get(2)?),
            written: time(row.get(3)?),
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
