//! The model and effort an agent wrote down last, and how full its context is,
//! read out of its transcript without the conversation: also for sessions
//! nobody follows.

use std::fs::{self, File};
use std::io::{ErrorKind, Read as _, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Instant, UNIX_EPOCH};

use anyhow::Result;
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::Value;

use super::find::{codex_newer, locate};
use super::messages::millis;
use super::{
    FIRST_READ, Format, LOOK_AGAIN, Reference, Roots, Source, agy, grok as store, open_read_only,
    wire,
};
use crate::agents;

/// Beside Grok Build's store: the model, and the model with its effort in a
/// second line.
const GROK: [&str; 2] = ["grok-session-model", "grok-session-effort"];

/// What was said last of each, in the agent's words, and when, in
/// milliseconds since the Unix epoch. An empty effort is none.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Wrote {
    pub model: Option<(String, u64)>,
    pub effort: Option<(String, u64)>,
    /// What the context holds with the last answer, in tokens. None where that
    /// answer is not what the next one goes on from: after a compaction, a
    /// `/clear` or a rewind, until something tells it again.
    pub tokens: Option<u64>,
    /// How many the model above takes, where the transcript tells.
    pub window: Option<u64>,
    /// The entry the next one follows, where each names the one before it.
    latest: Option<String>,
}

/// Reads one conversation again and again, each time what is new.
pub(crate) struct Watch {
    pub reference: Reference,
    source: Option<Source>,
    /// The files it was read from last, as they were then.
    read: Stamps,
    /// Up to where its lines were read.
    at: u64,
    /// When a newer Codex rollout was last looked for.
    looked: Instant,
    pub wrote: Wrote,
}

type Stamps = [Option<agy::Stamp>; 4];

/// The files that change when `source` says something new, as they are now.
fn stamps(source: &Source) -> Stamps {
    match source {
        Source::File(_, path) => [agy::stamp(path), None, None, None],
        Source::Opencode { db, .. } | Source::Agy { db } => {
            [agy::stamp(db), agy::stamp(&agy::log(db)), None, None]
        }
        Source::Grok { db } => {
            let [model, effort] = GROK.map(|name| agy::stamp(&db.with_file_name(name)));
            [agy::stamp(db), agy::stamp(&agy::log(db)), model, effort]
        }
    }
}

impl Watch {
    pub fn new(reference: Reference) -> Self {
        Self {
            reference,
            source: None,
            read: Stamps::default(),
            at: 0,
            looked: Instant::now(),
            wrote: Wrote::default(),
        }
    }

    /// Reads what came since. A transcript that is not there yet, or cannot
    /// be read, says nothing.
    pub fn read(&mut self, roots: &Roots) {
        if self.source.is_none() {
            let session = self.reference.session.as_ref();
            let cwd = self.reference.cwd.as_deref();
            self.source = session.and_then(|session| locate(roots, session, cwd));
        }
        let Some(source) = &mut self.source else {
            return;
        };
        // Before it is read: what is written meanwhile is read the next time.
        let mut now = stamps(source);
        if now == self.read {
            // After a rewind Codex goes on in another file, and this one stays
            // as it is.
            let Source::File(Format::Codex, path) = source else {
                return;
            };
            if self.looked.elapsed() < LOOK_AGAIN {
                return;
            }
            self.looked = Instant::now();
            let Some(newer) = codex_newer(path) else {
                return;
            };
            *path = newer;
            self.at = 0;
            self.wrote.tokens = None;
            now = stamps(source);
        }
        self.read = now;
        let read = match source {
            Source::File(format, path) => lines(*format, path, &mut self.at, &mut self.wrote),
            Source::Opencode { db, session } => opencode(db, session, &mut self.wrote),
            Source::Grok { db } => grok(db, &mut self.wrote),
            Source::Agy { db } => agy::uses(db, &mut self.wrote),
        };
        if read.is_err() {
            // It is looked for anew.
            self.source = None;
            self.read = Stamps::default();
        }
    }
}

/// Reads the whole lines behind `at`: of many the last ones.
fn lines(format: Format, path: &Path, at: &mut u64, wrote: &mut Wrote) -> Result<()> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    if len < *at {
        *at = 0;
        (wrote.tokens, wrote.latest) = (None, None);
    }
    let from = (*at).max(len.saturating_sub(FIRST_READ));
    let mut bytes = Vec::with_capacity((len - from) as usize);
    file.seek(SeekFrom::Start(from))?;
    file.take(len - from).read_to_end(&mut bytes)?;
    // A line still being written waits for its end.
    let end = bytes
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(0, |end| end + 1);
    *at = from + end as u64;
    // Where the first is cut, it is no JSON and says nothing.
    for line in bytes[..end].split(|&b| b == b'\n') {
        let Ok(line) = std::str::from_utf8(line) else {
            continue;
        };
        match format {
            Format::Claude => claude(line, wrote),
            Format::Codex => codex(line, wrote),
            Format::Omp => omp(line, wrote),
        }
    }
    Ok(())
}

impl Wrote {
    fn model(&mut self, said: Option<&str>, at: u64) {
        if let Some(said) = said {
            self.model = Some((said.to_owned(), at));
        }
    }

    fn effort(&mut self, said: Option<&str>, at: u64) {
        if let Some(said) = said {
            self.effort = Some((said.to_owned(), at));
        }
    }

    /// An answer had these before it and in it. One that failed at once says 0.
    fn answered(&mut self, tokens: impl IntoIterator<Item = u64>) {
        let tokens = tokens.into_iter().fold(0, u64::saturating_add);
        if tokens > 0 {
            self.tokens = Some(tokens);
        }
    }

    /// An entry goes on from the one called `from`. Where that is not the
    /// latest, the last answer is not before it.
    fn follows(&mut self, from: Option<&str>) {
        if self.latest.is_some() && self.latest.as_deref() != from {
            self.tokens = None;
        }
    }
}

fn at(stamp: Option<&str>) -> u64 {
    millis(stamp)
        .and_then(|at| u64::try_from(at).ok())
        .unwrap_or(0)
}

/// Claude Code: every answer has both, what is put before a prompt names the
/// model, and `/model` and `/effort` leave what they said as the user's words.
fn claude(line: &str, wrote: &mut Wrote) {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Link {
        uuid: Option<String>,
        parent_uuid: Option<String>,
        #[serde(default)]
        is_sidechain: bool,
        tool_use_result: Option<IgnoredAny>,
    }
    #[derive(Deserialize)]
    struct Entry {
        timestamp: Option<String>,
        #[serde(default)]
        message: Value,
        effort: Option<String>,
        #[serde(default)]
        attachment: Value,
        /// With `[1m]` where that was asked for; the answer itself leaves it
        /// out.
        #[serde(default, rename = "requestedModel")]
        requested: Option<String>,
    }
    const SAYS: &str = "<local-command-stdout>";
    let Ok(link) = serde_json::from_str::<Link>(line) else {
        return;
    };
    if link.is_sidechain {
        return;
    }
    // Its bookkeeping has no id. The results of tools called at once each
    // follow their own call. A compaction follows nothing, and its own count is
    // without the system's prompt and the tools.
    if link.uuid.is_some() {
        if link.tool_use_result.is_none() {
            wrote.follows(link.parent_uuid.as_deref());
        }
        wrote.latest = link.uuid;
    }
    let answers = line.contains(r#""type":"assistant""#);
    let told = line.contains(r#""type":"model""#);
    let commands = line.contains(SAYS);
    if !(answers || told || commands) {
        return;
    }
    let Ok(entry) = serde_json::from_str::<Entry>(line) else {
        return;
    };
    let at = at(entry.timestamp.as_deref());
    let message = &entry.message;
    if message["role"] == "assistant" {
        // What Claude Code says itself is `<synthetic>`.
        let model = message["model"].as_str().filter(|m| !m.starts_with('<'));
        wrote.model(model, at);
        wrote.effort(entry.effort.as_deref().filter(|_| model.is_some()), at);
        if model.is_some() {
            let usage = &message["usage"];
            let parts = [
                "input_tokens",
                "cache_read_input_tokens",
                "cache_creation_input_tokens",
                "output_tokens",
            ];
            wrote.answered(parts.iter().filter_map(|part| usage[part].as_u64()));
            wrote.window = entry.requested.as_deref().and_then(agents::tagged_window);
        }
    } else if entry.attachment["type"] == "model" {
        wrote.model(entry.attachment["identity"]["modelId"].as_str(), at);
    } else if let Some(said) = message["content"]
        .as_str()
        .and_then(|c| c.strip_prefix(SAYS))
    {
        // Set model to `Opus 5.6 (default)` and saved as your default …
        let model = ["Set model to ", "Kept model as "];
        let model = model.iter().find_map(|says| said.strip_prefix(says));
        let model = model.and_then(|said| said.split('`').nth(1));
        wrote.model(model.map(|name| name.trim_end_matches(" (default)")), at);
        let effort = said.strip_prefix("Set effort level to ");
        wrote.effort(
            effort.and_then(|said| said.split([' ', ':', '<']).next()),
            at,
        );
    }
}

/// Codex: a `turn_context` as each turn begins, and a `token_count` after each
/// answer and each compaction.
fn codex(line: &str, wrote: &mut Wrote) {
    #[derive(Deserialize)]
    struct Entry {
        timestamp: Option<String>,
        #[serde(rename = "type")]
        kind: String,
        payload: Value,
    }
    const KINDS: [&str; 4] = [
        r#""turn_context""#,
        r#""token_count""#,
        r#""task_started""#,
        r#""thread_rolled_back""#,
    ];
    if !KINDS.iter().any(|kind| line.contains(kind)) {
        return;
    }
    let Ok(Entry {
        timestamp,
        kind,
        payload,
    }) = serde_json::from_str(line)
    else {
        return;
    };
    match (kind.as_str(), payload["type"].as_str()) {
        ("turn_context", _) => {
            let at = at(timestamp.as_deref());
            wrote.model(payload["model"].as_str(), at);
            wrote.effort(Some(payload["effort"].as_str().unwrap_or("")), at);
        }
        // Beside it stands the sum of all answers, which is not in the context.
        ("event_msg", Some("token_count")) if payload["info"].is_object() => {
            let info = &payload["info"];
            wrote.answered(info["last_token_usage"]["total_tokens"].as_u64());
            wrote.window = info["model_context_window"].as_u64();
        }
        // Right before the turn's model.
        ("event_msg", Some("task_started")) => {
            wrote.window = payload["model_context_window"].as_u64();
        }
        ("event_msg", Some("thread_rolled_back")) => wrote.tokens = None,
        _ => {}
    }
}

/// omp and pi: an entry for each change, once there is a file. Each names the
/// one it follows, as the conversation may go on from an earlier one.
fn omp(line: &str, wrote: &mut Wrote) {
    #[derive(Default, Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    struct Usage {
        input: u64,
        output: u64,
        cache_read: u64,
        cache_write: u64,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Message {
        role: Option<String>,
        stop_reason: Option<String>,
        usage: Option<Usage>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Entry {
        timestamp: Option<String>,
        #[serde(rename = "type")]
        kind: String,
        id: Option<String>,
        parent_id: Option<String>,
        /// Where the conversation goes on, of an entry that is not part of it.
        active_leaf_id: Option<String>,
        message: Option<Message>,
        /// What a compaction left, which only omp counts.
        tokens_after: Option<u64>,
        model: Option<Value>,
        /// pi has the two parts of its name apart.
        provider: Option<String>,
        model_id: Option<String>,
        thinking_level: Option<String>,
        /// What the user chose, where that is not the level itself.
        configured: Option<String>,
    }
    let Ok(entry) = serde_json::from_str::<Entry>(line) else {
        return;
    };
    if entry.id.is_some() {
        let leaf = entry.active_leaf_id;
        wrote.follows(leaf.as_deref().or(entry.parent_id.as_deref()));
        wrote.latest = leaf.or(entry.id);
    }
    let at = at(entry.timestamp.as_deref());
    match entry.kind.as_str() {
        "message" => {
            let answer = entry.message.filter(|message| {
                // One that was cut short may not have been counted.
                let whole = !matches!(message.stop_reason.as_deref(), Some("aborted" | "error"));
                message.role.as_deref() == Some("assistant") && whole
            });
            if let Some(usage) = answer.and_then(|answer| answer.usage) {
                let read = [usage.input, usage.cache_read, usage.cache_write];
                wrote.answered(read.into_iter().chain([usage.output]));
            }
        }
        "compaction" => wrote.tokens = entry.tokens_after,
        "reset_boundary" => wrote.tokens = None,
        "model_change" => {
            let parts = entry.provider.zip(entry.model_id);
            let named = parts.map(|(provider, id)| format!("{provider}/{id}"));
            let model = entry.model.as_ref().and_then(Value::as_str);
            wrote.model(named.as_deref().or(model), at);
        }
        "thinking_level_change" => {
            // `auto` comes to another level with each turn.
            let auto = entry.configured.filter(|configured| configured == "auto");
            let level = auto.or(entry.thinking_level);
            wrote.effort(Some(level.as_deref().unwrap_or("off")), at);
        }
        _ => {}
    }
}

/// opencode: each prompt has what it was sent with, and each answer its tokens.
fn opencode(db: &Path, session: &str, wrote: &mut Wrote) -> Result<()> {
    let db = open_read_only(db)?;
    // What `/undo` took back stays until the next prompt, and `revert` names
    // the first of it.
    let answer: Option<String> = db
        .query_row(
            "SELECT m.data FROM message m JOIN session s ON s.id = m.session_id
             WHERE m.session_id = ?1 AND json_extract(m.data, '$.role') = 'assistant'
             AND json_extract(m.data, '$.tokens.output') > 0
             AND (s.revert IS NULL OR m.id < json_extract(s.revert, '$.messageID'))
             ORDER BY m.time_created DESC, m.id DESC LIMIT 1",
            params![session],
            |row| row.get(0),
        )
        .optional()?;
    wrote.tokens = None;
    if let Some(answer) = answer {
        let answer: Value = serde_json::from_str(&answer)?;
        let tokens = &answer["tokens"];
        let parts = [
            &tokens["input"],
            &tokens["output"],
            &tokens["reasoning"],
            &tokens["cache"]["read"],
            &tokens["cache"]["write"],
        ];
        // The summary of a compaction read what is gone from the context now.
        if answer["summary"] != true {
            wrote.answered(parts.into_iter().filter_map(Value::as_u64));
        }
    }
    let last: Option<(i64, String)> = db
        .query_row(
            "SELECT time_created, data FROM message
             WHERE session_id = ?1 AND json_extract(data, '$.role') = 'user'
             ORDER BY time_created DESC, id DESC LIMIT 1",
            params![session],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((at, data)) = last else {
        return Ok(());
    };
    let model = &serde_json::from_str::<Value>(&data)?["model"];
    if let (Some(provider), Some(id)) = (model["providerID"].as_str(), model["modelID"].as_str()) {
        let at = u64::try_from(at).unwrap_or(0);
        wrote.model(Some(&format!("{provider}/{id}")), at);
        wrote.effort(Some(model["variant"].as_str().unwrap_or("")), at);
    }
    Ok(())
}

/// Grok Build: two small files beside the store, written with each change, and
/// the root of the conversation, which counts what is in it.
fn grok(db: &Path, wrote: &mut Wrote) -> Result<()> {
    const TOKENS: &[u64] = &[5, 1];
    const WINDOW: &[u64] = &[5, 2];
    let read = |name: &str| -> Result<Option<(String, u64)>> {
        let path: PathBuf = db.with_file_name(name);
        let text = match fs::read_to_string(&path) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            text => text?,
        };
        let written = fs::metadata(&path)?
            .modified()?
            .duration_since(UNIX_EPOCH)?;
        Ok(Some((text, written.as_millis() as u64)))
    };
    let [model, effort] = GROK;
    if let Some((text, at)) = read(model)? {
        wrote.model(Some(text.trim()).filter(|model| !model.is_empty()), at);
    }
    if let Some((text, at)) = read(effort)? {
        wrote.effort(Some(text.lines().nth(1).unwrap_or("").trim()), at);
    }
    let db = open_read_only(db)?;
    let root = match store::latest_root(&db)? {
        Some(root) => store::blob(&db, &root)?.unwrap_or_default(),
        None => Vec::new(),
    };
    wrote.tokens = wire::int(&root, TOKENS);
    wrote.window = wire::int(&root, WINDOW);
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use rusqlite::Connection;

    use super::super::find::reference;
    use super::super::tests::{agy::field, scratch};
    use super::*;

    fn wrote(model: &str, effort: &str) -> (Option<String>, Option<String>) {
        (Some(model.to_owned()), Some(effort.to_owned()))
    }

    fn said(wrote: &Wrote) -> (Option<String>, Option<String>) {
        let said = |one: &Option<(String, u64)>| one.as_ref().map(|(said, _)| said.clone());
        (said(&wrote.model), said(&wrote.effort))
    }

    #[test]
    fn each_transcript_tells_the_model_and_effort_of_the_last_change() {
        let cases: &[(Format, &[&str], &str, &str)] = &[
            (
                Format::Claude,
                &[
                    r#"{"type":"assistant","timestamp":"2026-12-26T10:00:00Z","effort":"high","message":{"role":"assistant","model":"claude-sonnet-5-6","content":[]}}"#,
                    r#"{"type":"assistant","timestamp":"2026-12-26T10:00:01Z","isSidechain":true,"effort":"low","message":{"role":"assistant","model":"claude-haiku-5-5","content":[]}}"#,
                    r#"{"type":"assistant","timestamp":"2026-12-26T10:00:02Z","message":{"role":"assistant","model":"<synthetic>","content":[]}}"#,
                ],
                "claude-sonnet-5-6",
                "high",
            ),
            (
                Format::Claude,
                &[
                    r#"{"type":"user","timestamp":"2026-12-26T10:00:03Z","message":{"role":"user","content":"<local-command-stdout>Set model to `Opus 5.6 (default)` and saved as your default for new sessions</local-command-stdout>"}}"#,
                    r#"{"type":"user","timestamp":"2026-12-26T10:00:04Z","message":{"role":"user","content":"<local-command-stdout>Set effort level to low (saved as your default for new sessions): Quick</local-command-stdout>"}}"#,
                ],
                "Opus 5.6",
                "low",
            ),
            (
                Format::Claude,
                &[
                    r#"{"type":"attachment","timestamp":"2026-12-26T10:00:05Z","attachment":{"type":"model","identity":{"modelId":"claude-haiku-5-5"}}}"#,
                ],
                "claude-haiku-5-5",
                "low",
            ),
            (
                Format::Codex,
                &[
                    r#"{"timestamp":"2026-12-26T10:00:00Z","type":"turn_context","payload":{"model":"gpt-6-luna","effort":"medium"}}"#,
                    r#"{"timestamp":"2026-12-26T10:00:01Z","type":"response_item","payload":{"type":"message","text":"\"turn_context\"","model":"none"}}"#,
                    r#"{"timestamp":"2026-12-26T10:00:02Z","type":"turn_context","payload":{"model":"gpt-6-sol","effort":"high"}}"#,
                ],
                "gpt-6-sol",
                "high",
            ),
            (
                Format::Omp,
                &[
                    r#"{"type":"model_change","id":"a","timestamp":"2026-12-26T10:00:00Z","model":"local/thinker","role":"temporary"}"#,
                    r#"{"type":"thinking_level_change","id":"b","timestamp":"2026-12-26T10:00:00Z","thinkingLevel":"low","configured":"auto"}"#,
                    r#"{"type":"message","id":"c","timestamp":"2026-12-26T10:00:01Z","message":{"role":"user","content":"a \"model_change\" of mine"}}"#,
                ],
                "local/thinker",
                "auto",
            ),
            (
                Format::Omp,
                &[
                    r#"{"type":"model_change","id":"p","timestamp":"2026-12-26T10:00:02Z","provider":"local","modelId":"a/thinker"}"#,
                    r#"{"type":"thinking_level_change","id":"q","timestamp":"2026-12-26T10:00:02Z","thinkingLevel":"high"}"#,
                ],
                "local/a/thinker",
                "high",
            ),
            (
                Format::Omp,
                &[
                    r#"{"type":"thinking_level_change","id":"d","timestamp":"2026-12-26T10:00:03Z","thinkingLevel":null,"configured":null}"#,
                ],
                "local/a/thinker",
                "off",
            ),
        ];
        let dir = scratch("uses");
        let mut before = None;
        let (mut at, mut last) = (0, Wrote::default());
        for (format, lines_of, model, effort) in cases {
            let path = dir.join("transcript.jsonl");
            // Another harness begins another file.
            if before.replace(*format) != Some(*format) {
                let _ = fs::remove_file(&path);
                (at, last) = (0, Wrote::default());
            }
            let mut file = File::options()
                .create(true)
                .append(true)
                .open(&path)
                .unwrap();
            for line in *lines_of {
                writeln!(file, "{line}").unwrap();
            }
            lines(*format, &path, &mut at, &mut last).unwrap();
            assert_eq!(said(&last), wrote(model, effort), "{format:?}");
            // A line still being written waits.
            let read = at;
            write!(file, "{{\"type\":").unwrap();
            lines(*format, &path, &mut at, &mut last).unwrap();
            assert_eq!(at, read);
            writeln!(file, "null}}").unwrap();
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_stores_of_opencode_and_grok_tell_them_too() {
        let home = scratch("uses-stores");
        let roots = Roots {
            opencode: home.join("opencode.db"),
            grok: home.join("grok"),
            agy: home.join("agy"),
            ..Roots::of(&home)
        };
        let read = |agent: &str, id: &str| {
            let mut watch = Watch::new(Reference {
                session: Some(reference(agent, "id", id)),
                cwd: None,
            });
            watch.read(&roots);
            said(&watch.wrote)
        };
        assert_eq!(read("opencode", "s1"), (None, None));
        let db = Connection::open(&roots.opencode).unwrap();
        db.execute_batch(
            r#"CREATE TABLE session (id TEXT, revert TEXT);
            CREATE TABLE message (id TEXT, session_id TEXT, time_created INTEGER, data TEXT);
            INSERT INTO message VALUES
            ('m1', 's1', 1, '{"role":"user","model":{"providerID":"a","modelID":"x"}}'),
            ('m2', 's1', 2, '{"role":"user","model":{"providerID":"a","modelID":"b/c","variant":"low"}}'),
            ('m3', 's1', 3, '{"role":"assistant","modelID":"z"}'),
            ('m4', 's2', 4, '{"role":"user","model":{"providerID":"a","modelID":"x"}}');"#,
        )
        .unwrap();
        assert_eq!(read("opencode", "s1"), wrote("a/b/c", "low"));
        assert_eq!(read("opencode", "s2"), wrote("a/x", ""));

        let session = roots.grok.join("g1");
        fs::create_dir_all(&session).unwrap();
        fs::write(session.join("session.sqlite"), "").unwrap();
        fs::write(session.join("grok-session-model"), "thinker").unwrap();
        fs::write(session.join("grok-session-effort"), "thinker\nlow\n").unwrap();
        assert_eq!(read("grok", "g1"), wrote("thinker", "low"));
        fs::write(session.join("grok-session-effort"), "scripted\n").unwrap();
        assert_eq!(read("grok", "g1").1.as_deref(), Some(""));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn what_a_database_says_next_is_read_while_its_harness_has_it_open() {
        let home = scratch("uses-goes-on");
        let roots = Roots {
            opencode: home.join("opencode.db"),
            ..Roots::of(&home)
        };
        let db = Connection::open(&roots.opencode).unwrap();
        db.execute_batch(
            "PRAGMA journal_mode=WAL;
            CREATE TABLE session (id TEXT, revert TEXT);
            CREATE TABLE message (id TEXT, session_id TEXT, time_created INTEGER, data TEXT);",
        )
        .unwrap();
        let mut watch = Watch::new(Reference {
            session: Some(reference("opencode", "id", "s1")),
            cwd: None,
        });
        for model in ["x", "y", "z"] {
            db.execute(
                r#"INSERT INTO message SELECT 'm', 's1', count(*),
                '{"role":"user","model":{"providerID":"a","modelID":"' || ?1 || '"}}' FROM message"#,
                [model],
            )
            .unwrap();
            for _ in 0..2 {
                watch.read(&roots);
                assert_eq!(said(&watch.wrote), wrote(&format!("a/{model}"), ""));
            }
        }
        drop(db);
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn codex_is_followed_into_the_rollout_it_goes_on_in() {
        let home = scratch("uses-rewind");
        let roots = Roots {
            codex: home.join("sessions"),
            ..Roots::of(&home)
        };
        let day = roots.codex.join("2026/12/26");
        fs::create_dir_all(&day).unwrap();
        let id = "00000000-0000-0000-0000-000000000001";
        let write = |time: &str, end: &str, model: &str| {
            let line = format!(
                r#"{{"timestamp":"2026-12-26T{time}Z","type":"turn_context","payload":{{"model":"{model}","effort":"low"}}}}"#
            );
            let name = format!(
                "rollout-2026-12-26T{}-{id}{end}.jsonl",
                time.replace(':', "-")
            );
            fs::write(day.join(name), line + "\n").unwrap();
        };
        write("10:00:00", "", "gpt-6-luna");
        let mut watch = Watch::new(Reference {
            session: Some(reference("codex", "id", id)),
            cwd: None,
        });
        watch.read(&roots);
        assert_eq!(said(&watch.wrote), wrote("gpt-6-luna", "low"));
        write("10:01:00", "_part", "gpt-6-sol");
        watch.looked -= LOOK_AGAIN;
        watch.wrote.tokens = Some(5000);
        watch.read(&roots);
        assert_eq!(said(&watch.wrote), wrote("gpt-6-sol", "low"));
        // That was counted with what the rewind took out.
        assert_eq!(watch.wrote.tokens, None);
        fs::remove_dir_all(home).unwrap();
    }

    /// The tokens and the window after each step, which is a few lines.
    fn fills(name: &str, format: Format, steps: &[(&[&str], Option<u64>, Option<u64>)]) {
        let dir = scratch(name);
        let path = dir.join("transcript.jsonl");
        let mut file = File::create(&path).unwrap();
        let (mut at, mut wrote) = (0, Wrote::default());
        for (said, tokens, window) in steps {
            for line in *said {
                writeln!(file, "{line}").unwrap();
            }
            lines(format, &path, &mut at, &mut wrote).unwrap();
            assert_eq!(
                (wrote.tokens, wrote.window),
                (*tokens, *window),
                "{said:#?}"
            );
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn claudes_context_is_what_its_last_answer_read_and_wrote() {
        let big = Some(1_000_000);
        fills(
            "fills-claude",
            Format::Claude,
            &[
                (
                    &[
                        r#"{"type":"user","uuid":"u1","parentUuid":null,"message":{"role":"user","content":"go"}}"#,
                    ],
                    None,
                    None,
                ),
                // One answer in two lines is counted once.
                (
                    &[
                        r#"{"type":"assistant","uuid":"a1","parentUuid":"u1","requestedModel":"claude-opus-4-6","message":{"id":"m1","role":"assistant","model":"claude-opus-4-6","usage":{"input_tokens":2,"cache_creation_input_tokens":9000,"cache_read_input_tokens":30000,"output_tokens":998}}}"#,
                        r#"{"type":"assistant","uuid":"a2","parentUuid":"a1","requestedModel":"claude-opus-4-6","message":{"id":"m1","role":"assistant","model":"claude-opus-4-6","usage":{"input_tokens":2,"cache_creation_input_tokens":9000,"cache_read_input_tokens":30000,"output_tokens":998}}}"#,
                        r#"{"type":"cost-state","modelUsage":{"claude-opus-4-6":{"inputTokens":7}}}"#,
                    ],
                    Some(40_000),
                    None,
                ),
                // The results of both calls, a subagent, and what Claude Code
                // says itself.
                (
                    &[
                        r#"{"type":"user","uuid":"t2","parentUuid":"a2","toolUseResult":{},"message":{"role":"user","content":[{"type":"tool_result"}]}}"#,
                        r#"{"type":"user","uuid":"t1","parentUuid":"a1","toolUseResult":"Error","message":{"role":"user","content":[{"type":"tool_result"}]}}"#,
                        r#"{"type":"assistant","uuid":"s1","parentUuid":"s0","isSidechain":true,"message":{"role":"assistant","model":"claude-haiku-5-5","usage":{"input_tokens":70000,"output_tokens":1}}}"#,
                        r#"{"type":"assistant","uuid":"e1","parentUuid":"t1","message":{"role":"assistant","model":"<synthetic>","usage":{"input_tokens":0,"output_tokens":0}}}"#,
                    ],
                    Some(40_000),
                    None,
                ),
                (
                    &[
                        r#"{"type":"assistant","uuid":"a3","parentUuid":"e1","requestedModel":"claude-opus-4-6[1m]","message":{"role":"assistant","model":"claude-opus-4-6","usage":{"input_tokens":50000,"output_tokens":100}}}"#,
                    ],
                    Some(50_100),
                    big,
                ),
                // A rewind shows with the next prompt.
                (
                    &[
                        r#"{"type":"user","uuid":"u2","parentUuid":"a2","message":{"role":"user","content":"go on"}}"#,
                    ],
                    None,
                    big,
                ),
                (
                    &[
                        r#"{"type":"assistant","uuid":"a4","parentUuid":"u2","requestedModel":"claude-opus-4-6[1m]","message":{"role":"assistant","model":"claude-opus-4-6","usage":{"input_tokens":41000,"output_tokens":100}}}"#,
                    ],
                    Some(41_100),
                    big,
                ),
                (
                    &[
                        r#"{"type":"system","subtype":"compact_boundary","uuid":"c1","parentUuid":null,"logicalParentUuid":"a4","compactMetadata":{"trigger":"manual","preTokens":41100,"postTokens":2677}}"#,
                        r#"{"type":"user","uuid":"c2","parentUuid":"c1","isCompactSummary":true,"message":{"role":"user","content":"It went on."}}"#,
                    ],
                    None,
                    big,
                ),
            ],
        );
    }

    #[test]
    fn codex_counts_its_context_and_what_a_compaction_left_of_it() {
        let count = |last: u64, all: u64, window: u64| {
            format!(
                r#"{{"type":"event_msg","payload":{{"type":"token_count","info":{{"total_token_usage":{{"total_tokens":{all}}},"last_token_usage":{{"input_tokens":1,"total_tokens":{last}}},"model_context_window":{window}}}}}}}"#
            )
        };
        let turn = |window: u64| {
            format!(
                r#"{{"type":"event_msg","payload":{{"type":"task_started","model_context_window":{window}}}}}"#
            )
        };
        let (small, large) = (Some(258_400), Some(475_000));
        fills(
            "fills-codex",
            Format::Codex,
            &[
                (&[&turn(258_400)], None, small),
                (&[&count(19_314, 19_314, 258_400)], Some(19_314), small),
                (&[&count(23_024, 42_338, 258_400)], Some(23_024), small),
                (
                    &[
                        r#"{"type":"event_msg","payload":{"type":"token_count","info":null}}"#,
                        r#"{"type":"response_item","payload":{"type":"message","text":"a \"token_count\" of mine"}}"#,
                    ],
                    Some(23_024),
                    small,
                ),
                // Another model, before its first answer.
                (&[&turn(475_000)], Some(23_024), large),
                (
                    &[
                        r#"{"type":"compacted","payload":{"message":"It went on."}}"#,
                        &count(15_971, 42_338, 475_000),
                    ],
                    Some(15_971),
                    large,
                ),
                (
                    &[
                        r#"{"type":"event_msg","payload":{"type":"thread_rolled_back","num_turns":1}}"#,
                    ],
                    None,
                    large,
                ),
            ],
        );
    }

    #[test]
    fn omps_and_pis_context_goes_with_the_branch_they_are_on() {
        fills(
            "fills-omp",
            Format::Omp,
            &[
                (
                    &[
                        r#"{"type":"session","id":"0199","cwd":"/work"}"#,
                        r#"{"type":"message","id":"1","parentId":null,"message":{"role":"user","content":"go"}}"#,
                        r#"{"type":"message","id":"2","parentId":"1","message":{"role":"assistant","stopReason":"toolUse","usage":{"input":4,"output":638,"cacheRead":0,"cacheWrite":22438,"totalTokens":23080}}}"#,
                    ],
                    Some(23_080),
                    None,
                ),
                // A title, made by another call beside the conversation, and an
                // answer that was cut short.
                (
                    &[
                        r#"{"type":"model_usage","id":"3","parentId":"1","activeLeafId":"2","usage":{"input":900,"output":9,"totalTokens":909}}"#,
                        r#"{"type":"title_change","id":"4","parentId":"2","title":"Go"}"#,
                        r#"{"type":"message","id":"5","parentId":"4","message":{"role":"assistant","stopReason":"aborted","usage":{"input":7,"output":0,"cacheRead":0,"cacheWrite":0}}}"#,
                    ],
                    Some(23_080),
                    None,
                ),
                (
                    &[
                        r#"{"type":"compaction","id":"6","parentId":"5","tokensBefore":23080,"tokensAfter":4000}"#,
                    ],
                    Some(4000),
                    None,
                ),
                // pi does not say how much it left.
                (
                    &[
                        r#"{"type":"compaction","id":"7","parentId":"6","tokensBefore":4000,"usage":{"input":10,"output":5}}"#,
                    ],
                    None,
                    None,
                ),
                (
                    &[
                        r#"{"type":"message","id":"8","parentId":"7","message":{"role":"assistant","stopReason":"stop","usage":{"input":5000,"output":10,"cacheRead":0,"cacheWrite":0}}}"#,
                    ],
                    Some(5010),
                    None,
                ),
                (
                    &[
                        r#"{"type":"message","id":"9","parentId":"1","message":{"role":"user","content":"instead"}}"#,
                    ],
                    None,
                    None,
                ),
                (
                    &[
                        r#"{"type":"message","id":"10","parentId":"9","message":{"role":"assistant","stopReason":"stop","usage":{"input":6000,"output":10,"cacheRead":0,"cacheWrite":0}}}"#,
                    ],
                    Some(6010),
                    None,
                ),
                (
                    &[r#"{"type":"reset_boundary","id":"11","parentId":"10"}"#],
                    None,
                    None,
                ),
            ],
        );
    }

    #[test]
    fn opencodes_context_is_that_of_the_last_answer_that_stands() {
        let dir = scratch("fills-opencode");
        let path = dir.join("opencode.db");
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TABLE session (id TEXT, revert TEXT);
            INSERT INTO session VALUES ('s1', NULL), ('s2', NULL);
            CREATE TABLE message (id TEXT, session_id TEXT, time_created INTEGER, data TEXT);",
        )
        .unwrap();
        let mut wrote = Wrote::default();
        let mut tokens = |change: &str| {
            db.execute_batch(change).unwrap();
            opencode(&path, "s1", &mut wrote).unwrap();
            wrote.tokens
        };
        assert_eq!(tokens(""), None);
        assert_eq!(
            tokens(
                r#"INSERT INTO message VALUES
                ('m1', 's1', 1, '{"role":"user"}'),
                ('m2', 's1', 2, '{"role":"assistant","tokens":{"input":66,"output":277,"reasoning":7,"cache":{"read":167680,"write":3}}}'),
                ('m3', 's2', 3, '{"role":"assistant","tokens":{"input":5,"output":5,"reasoning":0,"cache":{"read":0,"write":0}}}'),
                ('m4', 's1', 4, '{"role":"assistant","tokens":{"input":0,"output":0,"reasoning":0,"cache":{"read":0,"write":0}}}');"#
            ),
            // Of its subagent's session nothing, nor of the answer under way.
            Some(168_033)
        );
        let summary = r#"INSERT INTO message VALUES ('m5', 's1', 5,
            '{"role":"assistant","mode":"compaction","summary":true,"tokens":{"input":75407,"output":1368,"reasoning":0,"cache":{"read":0,"write":0}}}');"#;
        assert_eq!(tokens(summary), None);
        let next = r#"INSERT INTO message VALUES ('m6', 's1', 6,
            '{"role":"assistant","tokens":{"input":26000,"output":100,"reasoning":0,"cache":{"read":0,"write":0}}}');"#;
        assert_eq!(tokens(next), Some(26_100));
        let undo = |id: &str| {
            format!(r#"UPDATE session SET revert = '{{"messageID":"{id}"}}' WHERE id = 's1';"#)
        };
        assert_eq!(tokens(&undo("m3")), Some(168_033));
        assert_eq!(tokens(&undo("m1")), None);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn grok_counts_its_context_in_the_conversations_root() {
        let dir = scratch("fills-grok");
        let path = dir.join("session.sqlite");
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TABLE ItemTable (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB);
            CREATE TABLE cursorDiskKV (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB);",
        )
        .unwrap();
        let mut wrote = Wrote::default();
        let mut root = |hash: char, counts: &[(u64, u64)]| {
            let hash = hash.to_string().repeat(64);
            let counts: Vec<u8> = counts.iter().flat_map(|&(at, n)| int(at, n)).collect();
            db.execute(
                "INSERT INTO cursorDiskKV VALUES (?1, ?2)",
                params![format!("agentKv:blob:{hash}"), field(5, &counts)],
            )
            .unwrap();
            let manifest = format!(r#"{{"latestRootBlobIdHex":"{hash}"}}"#);
            db.execute(
                "INSERT INTO ItemTable VALUES ('agentHost:sessionManifest', ?1)",
                [manifest.into_bytes()],
            )
            .unwrap();
            grok(&path, &mut wrote).unwrap();
            (wrote.tokens, wrote.window)
        };
        assert_eq!(root('a', &[]), (None, None));
        let whole = Some(200_000);
        assert_eq!(
            root('b', &[(1, 111_195), (2, 200_000)]),
            (Some(111_195), whole)
        );
        // A compaction writes another root.
        assert_eq!(
            root('c', &[(1, 87_522), (2, 200_000)]),
            (Some(87_522), whole)
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn antigravity_counts_its_context_with_each_answer_until_it_is_compacted() {
        let dir = scratch("fills-agy");
        let path = dir.join("one.db");
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "CREATE TABLE steps (idx INTEGER PRIMARY KEY, step_type INTEGER, metadata BLOB);
            CREATE TABLE gen_metadata (idx INTEGER PRIMARY KEY, data BLOB);",
        )
        .unwrap();
        let step = |idx: i64, kind: i64| {
            db.execute("INSERT INTO steps VALUES (?1, ?2, NULL)", [idx, kind])
                .unwrap();
        };
        let answers = |idx: i64, steps: &[u8], usage: &[(u64, u64)]| {
            let usage: Vec<u8> = usage.iter().flat_map(|&(at, n)| int(at, n)).collect();
            let window = field(9, &field(10, &[int(1, 347_575), int(4, 512_000)].concat()));
            let answer = field(1, &[field(4, &usage), window].concat());
            db.execute(
                "INSERT INTO gen_metadata VALUES (?1, ?2)",
                params![idx, [field(2, steps), answer].concat()],
            )
            .unwrap();
        };
        let read = || {
            let mut wrote = Wrote::default();
            agy::uses(&path, &mut wrote).unwrap();
            (wrote.tokens, wrote.window)
        };
        let whole = Some(512_000);
        assert_eq!(read(), (None, None));
        for (idx, kind) in [(0, 14), (1, 15), (2, 132)] {
            step(idx, kind);
        }
        // The model's number is none of tokens.
        answers(0, &[1, 2], &[(1, 1535), (2, 3304), (3, 1084), (5, 337_521)]);
        assert_eq!(read(), (Some(341_909), whole));
        // The next one is under way.
        step(3, 15);
        answers(1, &[], &[(1, 1535)]);
        assert_eq!(read(), (Some(341_909), whole));
        step(4, 23);
        assert_eq!(read(), (None, whole));
        step(5, 15);
        answers(2, &[5], &[(2, 18_604)]);
        assert_eq!(read(), (Some(18_604), whole));
        // A rewind to before the compaction takes out the steps from there on.
        db.execute("DELETE FROM steps WHERE idx > 2", []).unwrap();
        assert_eq!(read(), (Some(341_909), whole));
        fs::remove_dir_all(dir).unwrap();
    }

    fn int(number: u64, value: u64) -> Vec<u8> {
        let mut bytes = vec![(number << 3) as u8];
        let mut rest = value;
        while rest > 0x7f {
            bytes.push(rest as u8 | 0x80);
            rest >>= 7;
        }
        bytes.push(rest as u8);
        bytes
    }
}
