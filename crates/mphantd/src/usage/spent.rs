//! What the harnesses used by key this month, as they wrote it down with their
//! conversations, a cost where they work one out.
//!
//! Only what a login that is a key paid counts, and nothing is read when a
//! harness has none. The conversations can be gigabytes: what was read of a file
//! once is not read again while the hub runs.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{self, File};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use mphant_protocol::{UsageSpent, UsageSum};
use rusqlite::params;
use serde::Deserialize;
use serde::de::IgnoredAny;

use super::{millionths, omp, unix};
use crate::transcript::{Roots, open};

/// What is counted at once, in seconds: a day begins at one of these in every
/// time zone.
const SLOT: u64 = 15 * 60;
/// No month began longer ago, wherever the device is.
const KEPT: u64 = 32 * 24 * 60 * 60;

#[derive(Default)]
pub(crate) struct Spending {
    omp: Counted<Logins>,
    pi: Counted<Logins>,
    claude: Counted<()>,
    codex: Counted<()>,
    opencode: Option<Opencode>,
}

impl Spending {
    /// Reads what is new, and says what was spent since today and this month
    /// began in `zone`.
    pub(crate) fn read(&mut self, roots: &Roots, now: u64, zone: Option<&str>) -> Vec<UsageSpent> {
        let since = now.saturating_sub(KEPT);
        let logins = omp::logins(&roots.omp.with_file_name("agent.db"));
        self.omp.read(&roots.omp, logins, since, omp_line);
        let logins = kinds(&roots.pi.with_file_name("auth.json"), "api_key");
        self.pi.read(&roots.pi, logins, since, omp_line);
        let key = claude_has_key(&roots.claude_state).then_some(());
        self.claude.read(&roots.claude, key, since, claude_line);
        let key = codex_has_key(&roots.codex.with_file_name("auth.json")).then_some(());
        self.codex.read(&roots.codex, key, since, codex_line);
        let logins = kinds(&roots.opencode.with_file_name("auth.json"), "api");
        self.opencode = opencode(&roots.opencode, logins, since, self.opencode.take());

        let (day, month) = began(now, zone);
        let none = Slots::new();
        let opencode = self.opencode.as_ref().map_or(&none, |read| &read.slots);
        [
            ("claude", &self.claude.slots),
            ("codex", &self.codex.slots),
            ("omp", &self.omp.slots),
            ("pi", &self.pi.slots),
            ("opencode", opencode),
        ]
        .into_iter()
        .flat_map(|(harness, slots)| sums(harness, slots, day, month))
        .collect()
    }
}

/// What was used in each [`SLOT`] of each provider.
type Slots = BTreeMap<(String, u64), UsageSum>;

fn sums(harness: &str, slots: &Slots, day: u64, month: u64) -> Vec<UsageSpent> {
    let mut spent: Vec<UsageSpent> = Vec::new();
    for ((provider, slot), sum) in slots.iter().filter(|((_, slot), _)| *slot >= month) {
        if spent.last().is_none_or(|last| last.provider != *provider) {
            spent.push(UsageSpent {
                harness: harness.to_owned(),
                provider: provider.clone(),
                today: UsageSum::default(),
                month: UsageSum::default(),
            });
        }
        let last = spent.last_mut().expect("just added");
        add(&mut last.month, sum);
        if *slot >= day {
            add(&mut last.today, sum);
        }
    }
    spent
}

fn add(to: &mut UsageSum, sum: &UsageSum) {
    if let Some(cost) = sum.cost {
        *to.cost.get_or_insert(0) += cost;
    }
    to.tokens += sum.tokens;
    to.unpriced += sum.unpriced;
}

/// When the day and the month of `now` began in `zone`, or where the hub is.
fn began(now: u64, zone: Option<&str>) -> (u64, u64) {
    let zone = zone.and_then(|zone| TimeZone::get(zone).ok());
    let zone = zone.unwrap_or_else(TimeZone::system);
    let began = || {
        let now = Timestamp::from_second(now.try_into().ok()?).ok()?;
        let today = now.to_zoned_datetime(zone.clone()).date();
        let start = |day: Date| {
            let midnight = day.to_zoned_datetime(zone.clone()).ok()?;
            u64::try_from(midnight.timestamp().as_second()).ok()
        };
        Some((start(today)?, start(today.first_of_month())?))
    };
    began().unwrap_or((now, now))
}

// ── The logins ─────────────────────────────────────────────────────────

/// Which of a harness's logins are keys. Whatever else it says is unknown and
/// does not count.
#[derive(PartialEq)]
pub(super) struct Logins {
    /// By omp's number of each.
    keys: HashSet<i64>,
    /// The providers with nothing but keys.
    providers: HashSet<String>,
    /// Every provider with a key, as its name stands in a line.
    quoted: Vec<String>,
}

impl Logins {
    /// Of the number, the provider and the kind of each; none without a key.
    pub(super) fn new(logins: Vec<(i64, String, String)>, key: &str) -> Option<Self> {
        let (keys, others): (Vec<_>, Vec<_>) =
            logins.into_iter().partition(|(_, _, kind)| kind == key);
        let named: BTreeSet<String> = keys.iter().map(|(_, name, _)| name.clone()).collect();
        let only = |name: &&String| !others.iter().any(|(_, other, _)| other == *name);
        (!keys.is_empty()).then(|| Self {
            keys: keys.iter().map(|(number, ..)| *number).collect(),
            providers: named.iter().filter(only).cloned().collect(),
            quoted: named.iter().map(|name| format!("\"{name}\"")).collect(),
        })
    }

    fn is_key(&self, login: Option<i64>, provider: &str) -> bool {
        login.map_or_else(
            || self.providers.contains(provider),
            |login| self.keys.contains(&login),
        )
    }
}

/// The kinds in an `auth.json`, by provider. The keys beside them are skipped.
fn kinds(auth: &Path, key: &str) -> Option<Logins> {
    #[derive(Deserialize)]
    struct Login {
        #[serde(rename = "type")]
        kind: String,
    }
    let logins: HashMap<String, Login> = serde_json::from_slice(&fs::read(auth).ok()?).ok()?;
    let logins = logins
        .into_iter()
        .map(|(name, login)| (0, name, login.kind));
    Logins::new(logins.collect(), key)
}

fn claude_has_key(state: &Path) -> bool {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct State {
        oauth_account: Option<IgnoredAny>,
        primary_api_key: Option<IgnoredAny>,
        /// To keys that stood in the environment.
        custom_api_key_responses: Option<Responses>,
    }
    #[derive(Deserialize)]
    struct Responses {
        #[serde(default)]
        approved: Vec<IgnoredAny>,
    }
    let read = || serde_json::from_slice::<State>(&fs::read(state).ok()?).ok();
    read().is_some_and(|state| {
        let approved = state.custom_api_key_responses;
        state.primary_api_key.is_some()
            || state.oauth_account.is_none() && approved.is_some_and(|r| !r.approved.is_empty())
    })
}

fn codex_has_key(auth: &Path) -> bool {
    #[derive(Deserialize)]
    struct Auth {
        #[serde(rename = "OPENAI_API_KEY")]
        key: Option<IgnoredAny>,
        /// Of ChatGPT.
        tokens: Option<IgnoredAny>,
    }
    let read = || serde_json::from_slice::<Auth>(&fs::read(auth).ok()?).ok();
    read().is_some_and(|auth| auth.key.is_some() && auth.tokens.is_none())
}

// ── Conversations in files ─────────────────────────────────────────────

/// What was counted of a harness's conversations.
struct Counted<L> {
    /// Those it was counted with; others count anew.
    logins: Option<L>,
    files: HashMap<PathBuf, Tail>,
    slots: Slots,
    /// What was counted, by its time: a conversation that branches off another
    /// begins with the same entries.
    known: BTreeSet<(u64, u64)>,
}

impl<L> Default for Counted<L> {
    fn default() -> Self {
        Self {
            logins: None,
            files: HashMap::new(),
            slots: Slots::new(),
            known: BTreeSet::new(),
        }
    }
}

/// Where a file was left, and what the next line in it goes on from.
#[derive(Default)]
struct Tail {
    read: u64,
    /// The time of the last entry, for one without its own.
    at: u64,
    /// The last sum a conversation wrote down: Claude Code's cost, Codex's
    /// tokens.
    total: u64,
    /// The last answer of Claude Code: each part of one has a line of its own.
    answer: u64,
    /// Tokens whose cost Claude Code has not written down yet, by slot.
    unpriced: Vec<(u64, u64)>,
    /// It is a conversation with a subscription.
    by_plan: bool,
}

/// What one answer used.
struct Used {
    /// Tells it from every other.
    key: u64,
    at: u64,
    provider: String,
    cost: Option<u64>,
    tokens: u64,
}

impl<L: PartialEq> Counted<L> {
    fn read(
        &mut self,
        folder: &Path,
        logins: Option<L>,
        since: u64,
        line: fn(&str, &L, &mut Tail, &mut Count),
    ) {
        if self.logins != logins {
            *self = Self {
                logins,
                ..Self::default()
            };
        }
        let Some(logins) = &self.logins else {
            return;
        };
        self.slots
            .retain(|(_, slot), _| *slot >= since - since % SLOT);
        self.known = self.known.split_off(&(since, 0));
        let mut count = Count {
            since,
            slots: &mut self.slots,
            known: &mut self.known,
        };
        let mut files = HashMap::new();
        for (path, long) in written(folder, since) {
            let mut tail = self.files.remove(&path).unwrap_or_default();
            if long < tail.read {
                tail = Tail::default();
            }
            if long > tail.read {
                let _ = lines(&path, &mut tail, |text, tail| {
                    line(text, logins, tail, &mut count)
                });
            }
            files.insert(path, tail);
        }
        self.files = files;
    }
}

struct Count<'a> {
    since: u64,
    slots: &'a mut Slots,
    known: &'a mut BTreeSet<(u64, u64)>,
}

impl Count<'_> {
    /// False for what is nothing, too old or was counted before.
    fn add(&mut self, used: Used) -> bool {
        let priced = used.cost.is_some_and(|cost| cost > 0);
        // An answer that failed or was cut short used nothing.
        let nothing = used.tokens == 0 && !priced;
        if nothing || used.at < self.since || !self.known.insert((used.at, used.key)) {
            return false;
        }
        let sum = UsageSum {
            cost: used.cost.filter(|_| priced),
            tokens: used.tokens,
            unpriced: if priced { 0 } else { used.tokens },
        };
        let slot = used.at - used.at % SLOT;
        add(self.slots.entry((used.provider, slot)).or_default(), &sum);
        true
    }
}

/// The conversations written to since then, with how long they are.
fn written(folder: &Path, since: u64) -> Vec<(PathBuf, u64)> {
    let mut files = Vec::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if kind.is_dir() {
                folders.push(path);
            } else if kind.is_file()
                && path.extension().is_some_and(|e| e == "jsonl")
                && let Ok(meta) = entry.metadata()
                && meta.modified().is_ok_and(|at| seconds(at) >= since)
            {
                files.push((path, meta.len()));
            }
        }
    }
    files
}

fn seconds(at: SystemTime) -> u64 {
    at.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Hands each line that is complete to `take`, from where the file was left.
fn lines(
    path: &Path,
    tail: &mut Tail,
    mut take: impl FnMut(&str, &mut Tail),
) -> std::io::Result<()> {
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(tail.read))?;
    let mut file = BufReader::with_capacity(1 << 20, file);
    let mut line = Vec::new();
    loop {
        line.clear();
        let long = file.read_until(b'\n', &mut line)?;
        if line.last() != Some(&b'\n') {
            return Ok(());
        }
        if let Ok(text) = str::from_utf8(&line) {
            take(text, tail);
        }
        tail.read += long as u64;
    }
}

fn hash(parts: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    parts.hash(&mut hasher);
    hasher.finish()
}

/// omp's, and pi's, which omp comes from.
fn omp_line(line: &str, logins: &Logins, _: &mut Tail, count: &mut Count) {
    #[derive(Deserialize)]
    struct Line {
        id: String,
        timestamp: String,
        message: Option<Answer>,
        // Of a call beside the conversation.
        provider: Option<String>,
        usage: Option<Usage>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Answer {
        provider: String,
        credential_id: Option<i64>,
        usage: Usage,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Usage {
        #[serde(default)]
        input: u64,
        #[serde(default)]
        output: u64,
        #[serde(default)]
        cache_read: u64,
        #[serde(default)]
        cache_write: u64,
        cost: Option<Cost>,
    }
    #[derive(Deserialize)]
    struct Cost {
        total: f64,
    }
    if !line.contains("\"usage\"") || !logins.quoted.iter().any(|name| line.contains(name)) {
        return;
    }
    let Ok(line) = serde_json::from_str::<Line>(line) else {
        return;
    };
    let beside = line.provider.zip(line.usage);
    let beside = beside.map(|(provider, usage)| Answer {
        provider,
        credential_id: None,
        usage,
    });
    let Some((answer, at)) = line.message.or(beside).zip(unix(&line.timestamp)) else {
        return;
    };
    if logins.is_key(answer.credential_id, &answer.provider) {
        let usage = answer.usage;
        count.add(Used {
            key: hash((line.id, line.timestamp)),
            at,
            provider: provider(&answer.provider).to_owned(),
            cost: usage.cost.and_then(|cost| millionths(cost.total)),
            tokens: usage.input + usage.output + usage.cache_read + usage.cache_write,
        });
    }
}

/// A provider as every harness is to call it.
fn provider(name: &str) -> &str {
    match name {
        "opencode" => "opencode-zen",
        other => omp::provider(other),
    }
}

/// Each answer has its tokens; what all answers cost so far stands behind them
/// now and then.
fn claude_line(line: &str, (): &(), tail: &mut Tail, count: &mut Count) {
    #[derive(Deserialize)]
    #[serde(tag = "type", rename_all = "kebab-case")]
    enum Line {
        Assistant {
            timestamp: String,
            message: Message,
        },
        #[serde(rename_all = "camelCase")]
        CostState {
            session_id: String,
            #[serde(rename = "totalCostUSD")]
            total: f64,
            #[serde(default)]
            has_unknown_model_cost: bool,
        },
    }
    #[derive(Deserialize)]
    struct Message {
        id: String,
        usage: Usage,
    }
    #[derive(Deserialize)]
    struct Usage {
        #[serde(default)]
        input_tokens: u64,
        #[serde(default)]
        output_tokens: u64,
        #[serde(default)]
        cache_read_input_tokens: u64,
        #[serde(default)]
        cache_creation_input_tokens: u64,
    }
    if !line.contains("\"usage\"") && !line.contains("\"cost-state\"") {
        return;
    }
    let anthropic = || "anthropic".to_owned();
    match serde_json::from_str(line) {
        Ok(Line::Assistant { timestamp, message }) => {
            let Some(at) = unix(&timestamp) else {
                return;
            };
            let usage = message.usage;
            let tokens = usage.input_tokens
                + usage.output_tokens
                + usage.cache_read_input_tokens
                + usage.cache_creation_input_tokens;
            tail.at = at;
            let key = hash(&message.id);
            if tail.answer == key {
                return;
            }
            tail.answer = key;
            let used = Used {
                key,
                at,
                provider: anthropic(),
                cost: None,
                tokens,
            };
            if count.add(used) {
                tail.unpriced.push((at - at % SLOT, tokens));
            }
        }
        Ok(Line::CostState {
            session_id,
            total,
            has_unknown_model_cost,
        }) => {
            let total = millionths(total).unwrap_or(0);
            // It begins anew where a conversation does.
            let cost = total.checked_sub(tail.total).unwrap_or(total);
            tail.total = total;
            let used = Used {
                key: hash((session_id, total)),
                at: tail.at,
                provider: anthropic(),
                cost: Some(cost),
                tokens: 0,
            };
            if cost > 0 && count.add(used) && !has_unknown_model_cost {
                for (slot, tokens) in tail.unpriced.drain(..) {
                    if let Some(sum) = count.slots.get_mut(&(anthropic(), slot)) {
                        sum.unpriced -= tokens;
                    }
                }
            }
        }
        Err(_) => {}
    }
}

/// Codex works out no cost.
fn codex_line(line: &str, (): &(), tail: &mut Tail, count: &mut Count) {
    #[derive(Deserialize)]
    struct Line {
        timestamp: String,
        payload: Payload,
    }
    #[derive(Deserialize)]
    struct Payload {
        creator_account_id: Option<IgnoredAny>,
        info: Option<Info>,
        rate_limits: Option<Limits>,
    }
    #[derive(Deserialize)]
    struct Info {
        total_token_usage: Tokens,
        last_token_usage: Tokens,
    }
    #[derive(Deserialize)]
    struct Tokens {
        total_tokens: u64,
    }
    #[derive(Deserialize)]
    struct Limits {
        plan_type: Option<IgnoredAny>,
    }
    if !line.contains("\"session_meta\"") && !line.contains("\"token_count\"") {
        return;
    }
    let Ok(Line { timestamp, payload }) = serde_json::from_str(line) else {
        return;
    };
    let plan = payload.rate_limits.and_then(|limits| limits.plan_type);
    tail.by_plan |= payload.creator_account_id.is_some() || plan.is_some();
    let Some((info, at)) = payload.info.zip(unix(&timestamp)) else {
        return;
    };
    // The same is said again when only the limits changed.
    let total = info.total_token_usage.total_tokens;
    if !tail.by_plan && total != tail.total {
        count.add(Used {
            key: hash((timestamp, total)),
            at,
            provider: "openai".to_owned(),
            cost: None,
            tokens: info.last_token_usage.total_tokens,
        });
    }
    tail.total = total;
}

// ── OpenCode's database ────────────────────────────────────────────────

/// What was read of OpenCode's database, and when it was written then.
struct Opencode {
    logins: Logins,
    written: Written,
    slots: Slots,
}

/// The database and its log, by size and time.
type Written = [Option<(u64, SystemTime)>; 2];

fn opencode(
    path: &Path,
    logins: Option<Logins>,
    since: u64,
    before: Option<Opencode>,
) -> Option<Opencode> {
    let logins = logins?;
    let mut log = path.as_os_str().to_owned();
    log.push("-wal");
    let written = [path, Path::new(&log)].map(|file| {
        let meta = fs::metadata(file).ok()?;
        Some((meta.len(), meta.modified().ok()?))
    });
    if let Some(before) = before
        && before.logins == logins
        && before.written == written
    {
        return Some(before);
    }
    Some(Opencode {
        slots: opencode_slots(path, &logins, since).unwrap_or_default(),
        logins,
        written,
    })
}

fn opencode_slots(path: &Path, logins: &Logins, since: u64) -> anyhow::Result<Slots> {
    let db = open(path)?;
    db.busy_timeout(omp::PATIENCE)?;
    // The messages have an index by session only.
    let mut rows = db.prepare(
        "SELECT json_extract(m.data, '$.providerID'), m.time_created / 1000,
                json_extract(m.data, '$.cost'),
                coalesce(json_extract(m.data, '$.tokens.input'), 0)
                  + coalesce(json_extract(m.data, '$.tokens.output'), 0)
                  + coalesce(json_extract(m.data, '$.tokens.reasoning'), 0)
                  + coalesce(json_extract(m.data, '$.tokens.cache.read'), 0)
                  + coalesce(json_extract(m.data, '$.tokens.cache.write'), 0)
         FROM session s CROSS JOIN message m
           ON m.session_id = s.id AND m.time_created >= ?1
         WHERE s.time_updated >= ?1 AND json_extract(m.data, '$.role') = 'assistant'",
    )?;
    let mut rows = rows.query(params![since as i64 * 1000])?;
    let mut slots = Slots::new();
    let mut known = BTreeSet::new();
    let mut count = Count {
        since,
        slots: &mut slots,
        known: &mut known,
    };
    let mut row_number = 0;
    while let Some(row) = rows.next()? {
        let Some(name) = row.get::<_, Option<String>>(0)? else {
            continue;
        };
        row_number += 1;
        if logins.is_key(None, &name) {
            count.add(Used {
                key: row_number,
                at: row.get::<_, i64>(1)?.try_into().unwrap_or(0),
                provider: provider(&name).to_owned(),
                cost: row.get::<_, Option<f64>>(2)?.and_then(millionths),
                tokens: row.get::<_, f64>(3)? as u64,
            });
        }
    }
    Ok(slots)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use rusqlite::Connection;

    use super::*;

    /// 2026-12-27T08:00:00Z, five in the afternoon in Tokyo.
    const NOW: u64 = 1_798_358_400;

    /// A home folder of its own, whose harnesses keep everything there.
    struct Home {
        roots: Roots,
        folder: PathBuf,
        spending: Spending,
    }

    impl Home {
        fn new(name: &str) -> Self {
            let folder =
                std::env::temp_dir().join(format!("mphantd-spent-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&folder);
            let roots = Roots {
                claude: folder.join("claude/projects"),
                claude_state: folder.join("claude.json"),
                codex: folder.join("codex/sessions"),
                omp: folder.join("omp/sessions"),
                pi: folder.join("pi/sessions"),
                opencode: folder.join("opencode/opencode.db"),
                ..Roots::of(&folder)
            };
            for sessions in [&roots.claude, &roots.codex, &roots.omp, &roots.pi] {
                fs::create_dir_all(sessions).unwrap();
            }
            fs::create_dir_all(folder.join("opencode")).unwrap();
            Self {
                roots,
                folder,
                spending: Spending::default(),
            }
        }

        fn omp_logins(&self, rows: &str) {
            let db = Connection::open(self.folder.join("omp/agent.db")).unwrap();
            db.execute_batch(&format!(
                "CREATE TABLE IF NOT EXISTS auth_credentials (id INTEGER PRIMARY KEY, provider TEXT,
                     credential_type TEXT, data TEXT);
                 INSERT INTO auth_credentials VALUES {rows};"
            ))
            .unwrap();
        }

        fn write(&self, file: &str, lines: &[String]) {
            let path = self.folder.join(file);
            let mut file = File::options()
                .create(true)
                .append(true)
                .open(path)
                .unwrap();
            for line in lines {
                writeln!(file, "{line}").unwrap();
            }
            let at = UNIX_EPOCH + std::time::Duration::from_secs(NOW);
            file.set_modified(at).unwrap();
        }

        /// Harness, provider, and cost, tokens and tokens without a price of
        /// today and of this month in Tokyo.
        fn read(&mut self) -> Vec<(String, String, [Sum; 2])> {
            let spent = self.spending.read(&self.roots, NOW, Some("Asia/Tokyo"));
            let sum = |sum: UsageSum| (sum.cost, sum.tokens, sum.unpriced);
            spent
                .into_iter()
                .map(|s| (s.harness, s.provider, [sum(s.today), sum(s.month)]))
                .collect()
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.folder);
        }
    }

    type Sum = (Option<u64>, u64, u64);

    fn spent(harness: &str, provider: &str, sums: [Sum; 2]) -> (String, String, [Sum; 2]) {
        (harness.to_owned(), provider.to_owned(), sums)
    }

    /// An answer in a conversation of omp or pi, of ten tokens.
    fn answer(id: &str, at: &str, provider: &str, login: Option<i64>, cost: f64) -> String {
        let login = login.map_or_else(String::new, |id| format!(r#""credentialId":{id},"#));
        format!(
            r#"{{"type":"message","id":"{id}","timestamp":"{at}","message":{{"role":"assistant","provider":"{provider}",{login}"usage":{{"input":4,"output":3,"cacheRead":2,"cacheWrite":1,"cost":{{"total":{cost}}}}}}}}}"#
        )
    }

    const TODAY: &str = "2026-12-27T07:00:00.000Z";
    /// The day before in Tokyo, by a quarter of an hour.
    const YESTERDAY: &str = "2026-12-26T14:45:00.000Z";
    const NOVEMBER: &str = "2026-11-30T14:59:59.000Z";

    #[test]
    fn only_what_a_key_paid_counts() {
        let mut home = Home::new("omp");
        home.omp_logins(
            "(1, 'anthropic', 'oauth', ''), (2, 'anthropic', 'api_key', ''),
             (3, 'deepseek', 'api_key', '')",
        );
        let beside = r#"{"type":"model_usage","id":"b1","timestamp":"2026-12-27T07:00:00Z","provider":"PROVIDER","usage":{"input":10,"output":0,"cost":{"total":0.5}}}"#;
        home.write(
            "omp/sessions/a.jsonl",
            &[
                answer("a1", TODAY, "anthropic", Some(1), 9.0),
                answer("a2", TODAY, "anthropic", Some(2), 0.25),
                answer("a3", YESTERDAY, "anthropic", Some(2), 1.0),
                answer("a4", NOVEMBER, "anthropic", Some(2), 7.0),
                // By a login that is gone, and by one of two.
                answer("a5", TODAY, "anthropic", Some(8), 9.0),
                beside.replace("PROVIDER", "anthropic"),
                beside.replace("PROVIDER", "deepseek"),
                // Nothing says that it is free of charge.
                answer("a6", TODAY, "deepseek", Some(3), 0.0),
                r#"{"type":"message","id":"a7","message":{"role":"user","usage":"deepseek"}}"#
                    .into(),
            ],
        );
        assert_eq!(
            home.read(),
            [
                spent(
                    "omp",
                    "anthropic",
                    [(Some(250_000), 10, 0), (Some(1_250_000), 20, 0)]
                ),
                spent(
                    "omp",
                    "deepseek",
                    [(Some(500_000), 20, 10), (Some(500_000), 20, 10)]
                ),
            ]
        );
    }

    #[test]
    fn a_file_is_read_on_from_where_it_was_left() {
        let mut home = Home::new("tail");
        home.omp_logins("(1, 'deepseek', 'api_key', '')");
        let of = |id: &str| answer(id, TODAY, "deepseek", Some(1), 1.0);
        let dollars = |home: &mut Home| home.read()[0].2[0].0.unwrap() / 1_000_000;
        home.write("omp/sessions/a.jsonl", &[of("a1"), of("a2")]);
        assert_eq!(dollars(&mut home), 2);

        // What was read is not looked at again.
        let path = home.folder.join("omp/sessions/a.jsonl");
        let first = fs::read(&path).unwrap();
        fs::write(&path, vec![b' '; first.len()]).unwrap();
        home.write("omp/sessions/a.jsonl", &[of("a3")]);
        assert_eq!(dollars(&mut home), 3);

        // A line counts once it is whole.
        let line = of("a4") + "\n";
        let (start, end) = line.split_at(line.len() / 2);
        let more = |part: &str| {
            let mut file = File::options().append(true).open(&path).unwrap();
            file.write_all(part.as_bytes()).unwrap();
        };
        more(start);
        assert_eq!(dollars(&mut home), 3);
        more(end);
        assert_eq!(dollars(&mut home), 4);

        // Another conversation that goes on from the same answers, and one that
        // was written anew.
        home.write("omp/sessions/b.jsonl", &[of("a1"), of("a2"), of("b1")]);
        assert_eq!(dollars(&mut home), 5);
        fs::write(&path, of("a1") + "\n").unwrap();
        assert_eq!(dollars(&mut home), 5);
    }

    #[test]
    fn nothing_is_read_without_a_key() {
        let mut home = Home::new("none");
        home.omp_logins("(1, 'anthropic', 'oauth', '')");
        fs::write(&home.roots.claude_state, r#"{"oauthAccount":{}}"#).unwrap();
        home.write(
            "omp/sessions/a.jsonl",
            &[answer("a1", TODAY, "anthropic", Some(1), 1.0)],
        );
        assert_eq!(home.read(), []);
        assert!(home.spending.omp.files.is_empty());

        // A key from now on counts what it paid.
        home.omp_logins("(2, 'anthropic', 'api_key', '')");
        home.write(
            "omp/sessions/a.jsonl",
            &[answer("a2", TODAY, "anthropic", Some(2), 2.0)],
        );
        let sum = (Some(2_000_000), 10, 0);
        assert_eq!(home.read(), [spent("omp", "anthropic", [sum, sum])]);
    }

    #[test]
    fn pi_says_the_kind_of_a_login_beside_its_conversations() {
        let mut home = Home::new("pi");
        let auth = r#"{"anthropic":{"type":"oauth","access":"x"},"openrouter":{"type":"api_key","key":"x"}}"#;
        fs::write(home.folder.join("pi/auth.json"), auth).unwrap();
        home.write(
            "pi/sessions/a.jsonl",
            &[
                answer("a1", TODAY, "anthropic", None, 1.0),
                answer("a2", TODAY, "openrouter", None, 0.125),
            ],
        );
        let sum = (Some(125_000), 10, 0);
        assert_eq!(home.read(), [spent("pi", "openrouter", [sum, sum])]);
    }

    #[test]
    fn claude_code_writes_the_cost_behind_its_answers() {
        let mut home = Home::new("claude");
        let key = r#"{"customApiKeyResponses":{"approved":["x"],"rejected":[]}}"#;
        fs::write(&home.roots.claude_state, key).unwrap();
        let answer = |id: &str, at: &str| {
            format!(
                r#"{{"type":"assistant","timestamp":"{at}","message":{{"id":"{id}","usage":{{"input_tokens":2,"output_tokens":3,"cache_read_input_tokens":4,"cache_creation_input_tokens":1}}}}}}"#
            )
        };
        let cost = |total: f64| {
            format!(
                r#"{{"type":"cost-state","sessionId":"s","totalCostUSD":{total},"modelUsage":{{}},"hasUnknownModelCost":false}}"#
            )
        };
        // An answer of two parts, then one whose cost is not known yet.
        home.write(
            "claude/projects/a.jsonl",
            &[
                answer("m1", YESTERDAY),
                answer("m1", "2026-12-26T14:45:09.000Z"),
                cost(0.5),
                answer("m2", TODAY),
            ],
        );
        assert_eq!(
            home.read(),
            [spent(
                "claude",
                "anthropic",
                [(None, 10, 10), (Some(500_000), 20, 10)]
            )]
        );
        home.write("claude/projects/a.jsonl", &[cost(0.75), cost(0.75)]);
        assert_eq!(
            home.read(),
            [spent(
                "claude",
                "anthropic",
                [(Some(250_000), 10, 0), (Some(750_000), 20, 0)]
            )]
        );
        // With a subscription it is nobody's bill.
        fs::write(
            &home.roots.claude_state,
            r#"{"oauthAccount":{},"customApiKeyResponses":{"approved":["x"]}}"#,
        )
        .unwrap();
        assert_eq!(home.read(), []);
    }

    #[test]
    fn codex_with_a_key_has_tokens_and_no_cost() {
        let mut home = Home::new("codex");
        let auth = home.folder.join("codex/auth.json");
        fs::write(&auth, r#"{"OPENAI_API_KEY":"x","tokens":null}"#).unwrap();
        let count = |total: u64, last: u64, limits: &str| {
            format!(
                r#"{{"timestamp":"{TODAY}","type":"event_msg","payload":{{"type":"token_count","info":{{"total_token_usage":{{"total_tokens":{total}}},"last_token_usage":{{"total_tokens":{last}}}}},"rate_limits":{limits}}}}}"#
            )
        };
        let start = |payload: &str| {
            format!(r#"{{"timestamp":"{TODAY}","type":"session_meta","payload":{payload}}}"#)
        };
        home.write(
            "codex/sessions/key.jsonl",
            &[
                start(r#"{"id":"1"}"#),
                count(100, 100, "null"),
                count(100, 100, "null"),
                count(150, 50, "null"),
            ],
        );
        // From before the key.
        let plan = r#"{"plan_type":"plus"}"#;
        home.write(
            "codex/sessions/old.jsonl",
            &[start("{}"), count(70, 70, plan)],
        );
        let creator = start(r#"{"creator_account_id":"work"}"#);
        home.write(
            "codex/sessions/new.jsonl",
            &[creator, count(80, 80, "null")],
        );
        let sum = (None, 150, 150);
        assert_eq!(home.read(), [spent("codex", "openai", [sum, sum])]);

        fs::write(&auth, r#"{"OPENAI_API_KEY":null,"tokens":{}}"#).unwrap();
        assert_eq!(home.read(), []);
    }

    #[test]
    fn opencode_has_the_cost_in_its_database() {
        let mut home = Home::new("opencode");
        let auth = r#"{"opencode":{"type":"api","key":"x"},"anthropic":{"type":"oauth"}}"#;
        fs::write(home.folder.join("opencode/auth.json"), auth).unwrap();
        let db = Connection::open(&home.roots.opencode).unwrap();
        db.execute_batch(
            "CREATE TABLE session (id TEXT PRIMARY KEY, time_updated INTEGER);
             CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT, time_created INTEGER, data TEXT);",
        )
        .unwrap();
        let session = db.prepare("INSERT INTO session VALUES ('s', ?1)");
        session.unwrap().execute([NOW as i64 * 1000]).unwrap();
        let add = |id: &str, provider: &str, cost: f64| {
            let data = format!(
                r#"{{"role":"assistant","providerID":"{provider}","cost":{cost},"tokens":{{"input":1,"output":2,"reasoning":3,"cache":{{"read":4,"write":5}}}}}}"#
            );
            let at = (NOW as i64 - 600) * 1000;
            let row = params![id, at, data];
            db.execute("INSERT INTO message VALUES (?1, 's', ?2, ?3)", row)
                .unwrap();
        };
        add("m1", "opencode", 0.5);
        add("m2", "anthropic", 0.5);
        let sum = (Some(500_000), 15, 0);
        // As omp calls the same provider.
        let one = [spent("opencode", "opencode-zen", [sum, sum])];
        assert_eq!(home.read(), one);
        assert_eq!(home.read(), one);
        add("m3", "opencode", 0.25);
        let sum = (Some(750_000), 30, 0);
        assert_eq!(home.read(), [spent("opencode", "opencode-zen", [sum, sum])]);
    }

    #[test]
    fn a_day_begins_where_the_device_is() {
        let at = |text: &str| unix(text).unwrap();
        for (zone, day, month) in [
            ("Asia/Tokyo", "2026-12-26T15:00:00Z", "2026-11-30T15:00:00Z"),
            (
                "Asia/Kolkata",
                "2026-12-26T18:30:00Z",
                "2026-11-30T18:30:00Z",
            ),
            (
                "America/Los_Angeles",
                "2026-12-27T08:00:00Z",
                "2026-12-01T08:00:00Z",
            ),
        ] {
            assert_eq!(began(NOW, Some(zone)), (at(day), at(month)), "{zone}");
        }
        assert_eq!(began(NOW, Some("Nowhere/At_All")), began(NOW, None));
    }
}
