//! The model and effort an agent wrote down last, read out of its transcript
//! without the conversation: also for sessions nobody follows.

use std::fs::{self, File};
use std::io::{ErrorKind, Read as _, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Instant, UNIX_EPOCH};

use anyhow::Result;
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::Value;

use super::find::{codex_newer, locate};
use super::messages::millis;
use super::{FIRST_READ, Format, LOOK_AGAIN, Reference, Roots, Source, agy, open_read_only};

/// Beside Grok Build's store: the model, and the model with its effort in a
/// second line.
const GROK: [&str; 2] = ["grok-session-model", "grok-session-effort"];

/// What was said last of each, in the agent's words, and when, in
/// milliseconds since the Unix epoch. An empty effort is none.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Wrote {
    pub model: Option<(String, u64)>,
    pub effort: Option<(String, u64)>,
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

type Stamps = [Option<agy::Stamp>; 2];

/// The files that change when `source` says something new, as they are now.
fn stamps(source: &Source) -> Stamps {
    match source {
        Source::File(_, path) => [agy::stamp(path), None],
        Source::Opencode { db, .. } | Source::Agy { db } => {
            [agy::stamp(db), agy::stamp(&agy::log(db))]
        }
        Source::Grok { db } => GROK.map(|name| agy::stamp(&db.with_file_name(name))),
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
    struct Entry {
        timestamp: Option<String>,
        #[serde(default, rename = "isSidechain")]
        is_sidechain: bool,
        #[serde(default)]
        message: Value,
        effort: Option<String>,
        #[serde(default)]
        attachment: Value,
    }
    const SAYS: &str = "<local-command-stdout>";
    let answers = line.contains(r#""type":"assistant""#);
    let told = line.contains(r#""type":"model""#);
    let commands = line.contains(SAYS);
    if !(answers || told || commands) {
        return;
    }
    let Ok(entry) = serde_json::from_str::<Entry>(line) else {
        return;
    };
    if entry.is_sidechain {
        return;
    }
    let at = at(entry.timestamp.as_deref());
    let message = &entry.message;
    if message["role"] == "assistant" {
        // What Claude Code says itself is `<synthetic>`.
        let model = message["model"].as_str().filter(|m| !m.starts_with('<'));
        wrote.model(model, at);
        wrote.effort(entry.effort.as_deref().filter(|_| model.is_some()), at);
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

/// Codex: a `turn_context` as each turn begins.
fn codex(line: &str, wrote: &mut Wrote) {
    #[derive(Deserialize)]
    struct Entry {
        timestamp: Option<String>,
        #[serde(rename = "type")]
        kind: String,
        payload: Value,
    }
    if !line.contains(r#""turn_context""#) {
        return;
    }
    if let Ok(entry) = serde_json::from_str::<Entry>(line)
        && entry.kind == "turn_context"
    {
        let at = at(entry.timestamp.as_deref());
        wrote.model(entry.payload["model"].as_str(), at);
        wrote.effort(Some(entry.payload["effort"].as_str().unwrap_or("")), at);
    }
}

/// omp and pi: an entry for each change, once there is a file.
fn omp(line: &str, wrote: &mut Wrote) {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Entry {
        timestamp: Option<String>,
        #[serde(rename = "type")]
        kind: String,
        model: Option<Value>,
        /// pi has the two parts of its name apart.
        provider: Option<String>,
        model_id: Option<String>,
        thinking_level: Option<String>,
        /// What the user chose, where that is not the level itself.
        configured: Option<String>,
    }
    if !line.contains(r#""model_change""#) && !line.contains(r#""thinking_level_change""#) {
        return;
    }
    let Ok(entry) = serde_json::from_str::<Entry>(line) else {
        return;
    };
    let at = at(entry.timestamp.as_deref());
    match entry.kind.as_str() {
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

/// opencode: each prompt has what it was sent with.
fn opencode(db: &Path, session: &str, wrote: &mut Wrote) -> Result<()> {
    let last: Option<(i64, String)> = open_read_only(db)?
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

/// Grok Build: two small files beside the store, written with each change.
fn grok(db: &Path, wrote: &mut Wrote) -> Result<()> {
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
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use rusqlite::Connection;

    use super::super::find::reference;
    use super::super::tests::scratch;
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
            r#"CREATE TABLE message (id TEXT, session_id TEXT, time_created INTEGER, data TEXT);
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
        watch.read(&roots);
        assert_eq!(said(&watch.wrote), wrote("gpt-6-sol", "low"));
        fs::remove_dir_all(home).unwrap();
    }
}
