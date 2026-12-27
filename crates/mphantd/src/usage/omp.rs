//! What omp knows of the limits of every provider it is signed in to, in its
//! `agent.db`: the last report of each account in `cache`, which it drops
//! after a day, and what it noted by the hour in `usage_history`.
//!
//! The logins themselves are in the same file, and omp writes to it all the
//! time. Only the columns named here are read, all at once, and the file is
//! let go of before anything is made of them.

use std::path::Path;
use std::time::Duration;

use mphant_protocol::{ExtraKind, UsageAccount, UsageExtra, UsageReading, UsageWindow};
use rusqlite::{Connection, Row, params};
use serde::Deserialize;
use serde_json::Value;

use super::spent::Logins;
use super::{id, in_order, lenient, millionths, plan, window};
use crate::transcript::open;

/// No window is longer, so nothing older says anything of now.
const HISTORY_SECS: u64 = 31 * 24 * 60 * 60;
/// How long omp may keep the file to itself before it is left alone.
pub(super) const PATIENCE: Duration = Duration::from_millis(200);

pub(super) fn omp(db: &Path, now: u64) -> Vec<UsageReading> {
    if !db.exists() {
        return Vec::new();
    }
    let Ok((reports, notes)) = kept(db, now) else {
        return Vec::new();
    };
    let mut readings = Vec::new();
    let mut reported = Vec::new();
    for (key, report) in &reports {
        if let Some(reading) = reading(report, now) {
            reported.push(key.as_str());
            readings.push(reading);
        }
    }
    let is_reported = |note: &Note| {
        let of = format!(":{}", note.account_key);
        reported.iter().any(|key| key.ends_with(&of))
    };
    let left: Vec<Note> = notes
        .into_iter()
        .filter(|note| !is_reported(note))
        .collect();
    // Limits that were noted at another time are another reading.
    readings.extend(
        left.chunk_by(|a, b| a.of() == b.of())
            .filter_map(|notes| noted(notes, now)),
    );
    readings
}

/// What omp calls the provider, as other programs do.
pub(super) fn provider(omp: &str) -> &str {
    match omp {
        "openai-codex" => "openai",
        other => other,
    }
}

/// Which of omp's logins are keys: their numbers, providers and kinds, never
/// the column with the key.
pub(super) fn logins(db: &Path) -> Option<Logins> {
    if !db.exists() {
        return None;
    }
    let db = open(db).ok()?;
    db.busy_timeout(PATIENCE).ok()?;
    let mut rows = db
        .prepare("SELECT id, provider, credential_type FROM auth_credentials")
        .ok()?;
    let rows = rows.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)));
    Logins::new(rows.ok()?.collect::<Result<_, _>>().ok()?, "api_key")
}

/// One limit as `usage_history` has it.
struct Note {
    recorded_ms: u64,
    provider: String,
    account_key: String,
    email: Option<String>,
    account_id: Option<String>,
    label: String,
    window_label: Option<String>,
    used: Option<f64>,
    resets_ms: Option<u64>,
}

impl Note {
    fn read(row: &Row) -> rusqlite::Result<Self> {
        let resets_ms: Option<f64> = row.get(8)?;
        Ok(Self {
            recorded_ms: row.get::<_, f64>(0)? as u64,
            provider: row.get(1)?,
            account_key: row.get(2)?,
            email: row.get(3)?,
            account_id: row.get(4)?,
            label: row.get(5)?,
            window_label: row.get(6)?,
            used: row.get(7)?,
            resets_ms: resets_ms.map(|ms| ms as u64),
        })
    }

    fn of(&self) -> (&str, &str, u64) {
        (&self.provider, &self.account_key, self.recorded_ms)
    }
}

type Kept = (Vec<(String, String)>, Vec<Note>);

/// The reports, each by its key, and the latest note of each limit. A version of
/// omp that keeps one of the two in another way may still have the other.
fn kept(db: &Path, now: u64) -> rusqlite::Result<Kept> {
    let db = open(db).map_err(|_| rusqlite::Error::InvalidQuery)?;
    db.busy_timeout(PATIENCE)?;
    Ok((
        reports(&db).unwrap_or_default(),
        notes(&db, now).unwrap_or_default(),
    ))
}

fn reports(db: &Connection) -> rusqlite::Result<Vec<(String, String)>> {
    // `;` follows `:`.
    let mut rows = db.prepare(
        "SELECT key, value FROM cache
         WHERE (key > 'usage_cache:report:' AND key < 'usage_cache:report;')
            OR (key > 'usage_cache:guarded-report:' AND key < 'usage_cache:guarded-report;')",
    )?;
    let rows = rows.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    rows.collect()
}

fn notes(db: &Connection, now: u64) -> rusqlite::Result<Vec<Note>> {
    let mut rows = db.prepare(
        "SELECT max(recorded_at), provider, account_key, email, account_id, label,
                window_label, used_fraction, resets_at
         FROM usage_history WHERE recorded_at > ?1
         GROUP BY provider, account_key, limit_id
         ORDER BY provider, account_key, 1",
    )?;
    let since = now.saturating_sub(HISTORY_SECS) as f64 * 1000.0;
    let rows = rows.query_map(params![since], Note::read)?;
    rows.collect()
}

#[derive(Deserialize)]
struct Cached {
    value: Option<Report>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Report {
    provider: String,
    fetched_at: f64,
    limits: Vec<Value>,
    metadata: Option<Value>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Metadata {
    account_id: Option<String>,
    email: Option<String>,
    org_id: Option<String>,
    org_name: Option<String>,
    subscription_plan: Option<String>,
    plan_type: Option<String>,
}

#[derive(Deserialize)]
struct Limit {
    label: String,
    scope: Option<Scope>,
    window: Option<Window>,
    amount: Amount,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Scope {
    model_id: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Window {
    id: Option<String>,
    label: Option<String>,
    duration_ms: Option<f64>,
    resets_at: Option<f64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Amount {
    used: Option<f64>,
    limit: Option<f64>,
    remaining: Option<f64>,
    used_fraction: Option<f64>,
    remaining_fraction: Option<f64>,
    unit: String,
}

impl Amount {
    fn share(&self) -> Option<f64> {
        let of_limit = || Some(self.used? / self.limit.filter(|&limit| limit > 0.0)?);
        let percent = || self.used.filter(|_| self.unit == "percent");
        self.used_fraction
            .or_else(of_limit)
            .or_else(|| Some(percent()? / 100.0))
            .or_else(|| Some(1.0 - self.remaining_fraction?))
    }

    fn money(&self) -> Option<UsageExtra> {
        let unit = match self.unit.as_str() {
            "usd" => "USD",
            "credits" => "credits",
            _ => return None,
        };
        let used = self.used.and_then(millionths);
        let left = self.remaining.and_then(millionths);
        Some(match used {
            Some(_) => UsageExtra {
                kind: ExtraKind::Extra,
                used,
                limit: self.limit.and_then(millionths),
                left: None,
                unit: unit.to_owned(),
            },
            None => UsageExtra {
                kind: ExtraKind::Credits,
                used: None,
                limit: None,
                left: Some(left?),
                unit: unit.to_owned(),
            },
        })
    }
}

fn reading(cached: &str, now: u64) -> Option<UsageReading> {
    let report = serde_json::from_str::<Cached>(cached).ok()?.value?;
    let mut windows = Vec::new();
    let mut extra = Vec::new();
    let limits = report.limits.into_iter();
    for limit in limits.filter_map(|limit| Limit::deserialize(limit).ok()) {
        let within = limit.window.unwrap_or_default();
        let minutes = within
            .duration_ms
            .map(|ms| (ms / 60_000.0).round() as u32)
            .or_else(|| minutes(within.id.as_deref()?))
            .or_else(|| minutes(within.label.as_deref()?));
        if let (Some(minutes), Some(share)) = (minutes, limit.amount.share()) {
            let model = limit.scope.and_then(|scope| scope.model_id);
            let models = models(&limit.label).or(model);
            let resets_at = within.resets_at.map(|ms| ms as u64 / 1000);
            let window = window(minutes, models.as_deref(), share * 100.0, resets_at, now);
            windows.push((limit.label, window));
        } else {
            extra.extend(limit.amount.money());
        }
    }
    let metadata: Metadata = lenient(report.metadata).unwrap_or_default();
    let provider = provider(&report.provider);
    let mut account = account(
        provider,
        metadata.account_id.as_deref(),
        metadata.org_id.as_deref(),
        metadata.email.as_deref(),
    );
    // For ChatGPT it has the plan there.
    let organization = metadata.org_name;
    account.organization = organization.filter(|name| Some(name) != metadata.plan_type.as_ref());
    account.plan = [metadata.subscription_plan, metadata.plan_type]
        .into_iter()
        .flatten()
        .find_map(|name| plan(&name));
    let as_of = report.fetched_at as u64 / 1000;
    made(provider, account, as_of, windows, extra)
}

/// What was noted of one account at one time.
fn noted(notes: &[Note], now: u64) -> Option<UsageReading> {
    let first = &notes[0];
    let windows = notes.iter().filter_map(|note| {
        let minutes = minutes(note.window_label.as_deref()?)?;
        let models = models(&note.label);
        let resets_at = note.resets_ms.map(|ms| ms / 1000);
        let window = window(
            minutes,
            models.as_deref(),
            note.used? * 100.0,
            resets_at,
            now,
        );
        Some((note.label.clone(), window))
    });
    let provider = provider(&first.provider);
    let mut parts = first.account_key.split('|');
    let org = parts.find_map(|part| part.strip_prefix("org:"));
    let account = account(
        provider,
        first.account_id.as_deref(),
        org,
        first.email.as_deref(),
    );
    let as_of = first.recorded_ms / 1000;
    made(provider, account, as_of, windows.collect(), Vec::new())
}

fn account(
    provider: &str,
    account: Option<&str>,
    org: Option<&str>,
    email: Option<&str>,
) -> UsageAccount {
    // The account of ChatGPT is the workspace, not the user.
    let (user, org) = match provider {
        "openai" => (None, account.or(org)),
        _ => (account, org),
    };
    UsageAccount {
        user: user.map(|user| id(provider, user)),
        org: org.map(|org| id(provider, org)),
        email: email.map(|email| id(provider, email)),
        name: email.map(str::to_owned),
        ..UsageAccount::default()
    }
}

fn made(
    provider: &str,
    account: UsageAccount,
    as_of: u64,
    windows: Vec<(String, UsageWindow)>,
    extra: Vec<UsageExtra>,
) -> Option<UsageReading> {
    // Several of one length that count all models count something else each.
    let alike = |window: &UsageWindow| {
        let same = |other: &&(String, UsageWindow)| {
            other.1.minutes == window.minutes && other.1.models == window.models
        };
        windows.iter().filter(same).count() > 1
    };
    let named = windows.iter().map(|(label, window)| UsageWindow {
        models: window
            .models
            .clone()
            .or_else(|| alike(window).then(|| label.clone())),
        ..window.clone()
    });
    let windows = in_order(named.collect());
    (!windows.is_empty() || !extra.is_empty()).then(|| UsageReading {
        harness: "omp".to_owned(),
        provider: provider.to_owned(),
        account: Some(account).filter(|account| *account != UsageAccount::default()),
        as_of,
        windows,
        extra,
    })
}

/// The length in `5h`, `7 days`, `30d` or `Monthly`.
fn minutes(window: &str) -> Option<u32> {
    const DAY: u32 = 24 * 60;
    let window = window.trim().to_lowercase();
    let digits = window.len()
        - window
            .trim_start_matches(|c: char| c.is_ascii_digit())
            .len();
    let (count, unit) = window.split_at(digits);
    let unit = unit.trim_start();
    let count = match count {
        "" => match unit {
            "hourly" => return Some(60),
            "daily" => return Some(DAY),
            "weekly" => return Some(7 * DAY),
            "monthly" => return Some(30 * DAY),
            _ => return None,
        },
        count => count.parse::<u32>().ok()?,
    };
    let unit = match unit {
        unit if unit.starts_with("mo") => 30 * DAY,
        unit if unit.starts_with('m') => 1,
        unit if unit.starts_with('h') => 60,
        unit if unit.starts_with('d') => DAY,
        unit if unit.starts_with('w') => 7 * DAY,
        _ => return None,
    };
    count.checked_mul(unit)
}

/// The models a limit alone counts, by its label: `Claude 7 Day (Fable)`,
/// `Grok Build (Weekly)`.
fn models(label: &str) -> Option<String> {
    let (before, within) = label.strip_suffix(')')?.rsplit_once('(')?;
    let models = if minutes(within).is_some() {
        before
    } else {
        within
    };
    Some(models.trim().to_owned()).filter(|models| !models.is_empty())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::time::Instant;

    use super::*;

    const NOW: u64 = 1_800_000_000;
    const TABLES: &str = "CREATE TABLE cache (key TEXT PRIMARY KEY, value TEXT NOT NULL, expires_at INTEGER NOT NULL);
        CREATE TABLE usage_history (id INTEGER PRIMARY KEY AUTOINCREMENT, recorded_at INTEGER NOT NULL,
            provider TEXT NOT NULL, account_key TEXT NOT NULL, email TEXT, account_id TEXT, limit_id TEXT NOT NULL,
            label TEXT NOT NULL, window_label TEXT, used_fraction REAL, status TEXT, resets_at INTEGER);";

    /// omp's database, which it has open.
    struct Omp {
        folder: PathBuf,
        db: Connection,
    }

    impl Omp {
        fn new(name: &str, tables: &str) -> Self {
            let folder = std::env::temp_dir()
                .join(format!("mphantd-usage-omp-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            let db = Connection::open(folder.join("agent.db")).unwrap();
            db.pragma_update(None, "journal_mode", "wal").unwrap();
            db.execute_batch(tables).unwrap();
            Self { folder, db }
        }

        fn path(&self) -> PathBuf {
            self.folder.join("agent.db")
        }

        fn cache(&self, key: &str, value: &str) {
            let insert = "INSERT INTO cache VALUES (?1, ?2, 0)";
            self.db.execute(insert, [key, value]).unwrap();
        }

        /// A limit of Claude noted `ago` seconds ago.
        fn note(&self, ago: u64, key: &str, label: &str, window: &str, used: f64) {
            self.db
                .execute(
                    "INSERT INTO usage_history (recorded_at, provider, account_key, email,
                         account_id, limit_id, label, window_label, used_fraction, resets_at)
                     VALUES (?1, 'anthropic', ?2, 'ann@example.com', 'ann', ?3, ?3, ?4, ?5, ?6)",
                    params![
                        ((NOW - ago) * 1000) as i64,
                        key,
                        label,
                        window,
                        used,
                        ((NOW + 3600) * 1000) as i64
                    ],
                )
                .unwrap();
        }

        fn read(&self) -> Vec<UsageReading> {
            omp(&self.path(), NOW)
        }
    }

    impl Drop for Omp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.folder);
        }
    }

    fn windows(reading: &UsageReading) -> Vec<(u32, Option<&str>, u8)> {
        let windows = reading.windows.iter();
        windows
            .map(|w| (w.minutes, w.models.as_deref(), w.used_percent))
            .collect()
    }

    const CLAUDE_KEY: &str = "oauth|account:ann|email:ann@example.com|org:acme";

    fn claude_report() -> String {
        format!(
            r#"{{"value":{{"provider":"anthropic","fetchedAt":{0},"limits":[
                {{"id":"anthropic:7d:fable","label":"Claude 7 Day (Fable)","scope":{{"provider":"anthropic","tier":"fable"}},
                  "window":{{"id":"7d","label":"7 Day","durationMs":604800000,"resetsAt":{1}}},
                  "amount":{{"used":7,"limit":100,"usedFraction":0.07,"unit":"percent"}}}},
                {{"id":"anthropic:5h","label":"Claude 5 Hour","scope":{{"provider":"anthropic"}},
                  "window":{{"id":"5h","label":"5 Hour","durationMs":18000000,"resetsAt":{1}}},
                  "amount":{{"used":41,"limit":100,"usedFraction":0.41,"unit":"percent"}}}},
                {{"id":"anthropic:extra","label":"Claude Extra Usage","scope":{{"provider":"anthropic","windowId":"extra"}},
                  "amount":{{"used":12.4,"limit":50,"usedFraction":0.248,"unit":"usd"}}}},
                {{"label":"of a later omp"}}],
              "metadata":{{"accountId":"ann","email":"Ann@example.com","orgId":"acme","orgName":"Acme","subscriptionPlan":"Max 20x"}}}},
              "expiresAt":1.5}}"#,
            NOW * 1000 - 34_000,
            (NOW + 3600) * 1000
        )
    }

    #[test]
    fn the_last_report_of_each_account_is_read() {
        let omp = Omp::new("reports", TABLES);
        omp.cache(
            &format!("usage_cache:report:3:anthropic:default:{CLAUDE_KEY}"),
            &claude_report(),
        );
        omp.cache(
            "usage_cache:report:1:openai-codex:https://chatgpt.com:oauth|account:work|org:work",
            &format!(
                r#"{{"value":{{"provider":"openai-codex","fetchedAt":{},"limits":[
                    {{"label":"7 days","window":{{"id":"7d","label":"7 days"}},"amount":{{"used":3,"unit":"percent"}}}}],
                  "metadata":{{"planType":"plus","accountId":"work","email":"ann@example.com","orgId":"work","orgName":"plus"}}}}}}"#,
                NOW * 1000
            ),
        );
        omp.cache(
            "usage_cache:usage-throttle:3:anthropic",
            r#"{"value":null}"#,
        );
        // What it noted before of an account that has a report says nothing new.
        omp.note(7200, CLAUDE_KEY, "Claude 5 Hour", "5 Hour", 0.9);

        let readings = omp.read();
        assert_eq!(readings.len(), 2);
        let claude = &readings[1];
        assert_eq!((&*claude.harness, &*claude.provider), ("omp", "anthropic"));
        assert_eq!(claude.as_of, NOW - 34);
        assert_eq!(
            windows(claude),
            [(300, None, 41), (10_080, Some("Fable"), 7)]
        );
        let extra = &claude.extra[0];
        assert_eq!(
            (extra.used, extra.limit),
            (Some(12_400_000), Some(50_000_000))
        );
        let account = claude.account.as_ref().unwrap();
        // As Claude Code's own reading has it.
        assert_eq!(account.user, Some(id("anthropic", "ann")));
        assert_eq!(account.org, Some(id("anthropic", "acme")));
        assert_eq!(account.email, Some(id("anthropic", "ann@example.com")));
        assert_eq!(account.plan.as_deref(), Some("Max 20x"));

        let codex = &readings[0];
        assert_eq!(
            (&*codex.provider, windows(codex)),
            ("openai", vec![(10_080, None, 3)])
        );
        let account = codex.account.as_ref().unwrap();
        // It names the workspace, as Codex does, and no user.
        assert_eq!(
            (&account.user, &account.org),
            (&None, &Some(id("openai", "work")))
        );
        assert_eq!(account.organization, None);
    }

    #[test]
    fn without_a_report_the_last_notes_count() {
        let omp = Omp::new("notes", TABLES);
        omp.note(7200, CLAUDE_KEY, "Claude 5 Hour", "5 Hour", 0.1);
        omp.note(3600, CLAUDE_KEY, "Claude 5 Hour", "5 Hour", 0.2);
        omp.note(3600, CLAUDE_KEY, "Claude 7 Day", "7 Day", 0.3);
        omp.note(9000, CLAUDE_KEY, "Claude 7 Day (Fable)", "7 Day", 0.4);
        omp.note(
            40 * 86_400,
            "oauth|account:gone",
            "Claude 7 Day",
            "7 Day",
            1.0,
        );
        // A report cut short is none.
        let report = claude_report();
        omp.cache(
            &format!("usage_cache:report:3:anthropic:default:{CLAUDE_KEY}"),
            &report[..report.len() / 2],
        );
        let readings = omp.read();
        let read: Vec<_> = readings
            .iter()
            .map(|r| (NOW - r.as_of, windows(r)))
            .collect();
        assert_eq!(
            read,
            [
                (9000, vec![(10_080, Some("Fable"), 40)]),
                (3600, vec![(300, None, 20), (10_080, None, 30)]),
            ]
        );
        let account = readings[0].account.as_ref().unwrap();
        assert_eq!(account.org, Some(id("anthropic", "acme")));
    }

    #[test]
    fn a_database_that_is_not_as_expected_says_nothing() {
        let missing = std::env::temp_dir().join("mphantd-usage-omp-none/agent.db");
        assert!(omp(&missing, NOW).is_empty());

        let (cache, history) = TABLES.split_once(';').unwrap();
        // Before omp noted its limits by the hour.
        let older = Omp::new("older", cache);
        let key = format!("usage_cache:report:anthropic:default:{CLAUDE_KEY}");
        older.cache(&key, &claude_report());
        assert_eq!(older.read().len(), 1);
        // Reports kept elsewhere, or of another shape.
        let newer = Omp::new("newer", history);
        newer.note(60, CLAUDE_KEY, "Claude 5 Hour", "5 Hour", 0.1);
        assert_eq!(newer.read().len(), 1);
        let other = Omp::new("other", TABLES);
        other.cache(&key, r#"{"value":{"provider":7,"limits":{}}}"#);
        assert!(other.read().is_empty());

        fs::write(other.folder.join("text.db"), "no database").unwrap();
        assert!(omp(&other.folder.join("text.db"), NOW).is_empty());
    }

    #[test]
    fn omp_is_neither_waited_for_nor_kept_waiting() {
        let omp = Omp::new("busy", TABLES);
        omp.cache(
            &format!("usage_cache:report:3:anthropic:default:{CLAUDE_KEY}"),
            &claude_report(),
        );
        omp.db.busy_timeout(Duration::ZERO).unwrap();
        let files = || {
            ["agent.db", "agent.db-wal"].map(|name| {
                let path = omp.folder.join(name);
                let written = fs::metadata(&path).unwrap().modified().unwrap();
                (fs::read(path).unwrap(), written)
            })
        };

        // In the middle of something omp writes.
        let before = files();
        omp.db.execute_batch("BEGIN IMMEDIATE").unwrap();
        assert_eq!(omp.read().len(), 1);
        omp.db.execute_batch("COMMIT").unwrap();
        assert_eq!(files(), before);

        // Nothing is held on to: the log can be emptied, which takes the file
        // for oneself.
        let busy: i64 = omp
            .db
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))
            .unwrap();
        assert_eq!(busy, 0);

        // While omp has it to itself there is nothing to read, soon.
        omp.db
            .pragma_update(None, "journal_mode", "delete")
            .unwrap();
        omp.db.execute_batch("BEGIN EXCLUSIVE").unwrap();
        let asked = Instant::now();
        // The log is what tells that somebody has it open.
        fs::write(omp.folder.join("agent.db-wal"), "").unwrap();
        assert!(omp.read().is_empty());
        assert!(asked.elapsed() < PATIENCE + Duration::from_secs(4));
        fs::remove_file(omp.folder.join("agent.db-wal")).unwrap();
        omp.db.execute_batch("COMMIT").unwrap();
        // It is left as it was: no file beside it.
        assert_eq!(omp.read().len(), 1);
        assert_eq!(fs::read_dir(&omp.folder).unwrap().count(), 1);
    }

    #[test]
    fn windows_are_as_long_as_they_are_called() {
        for (name, long) in [
            ("5h", Some(300)),
            ("5 hours", Some(300)),
            ("7 Day", Some(10_080)),
            ("7d · regen 2%/tick", Some(10_080)),
            ("Weekly", Some(10_080)),
            ("30d", Some(43_200)),
            ("Monthly", Some(43_200)),
            ("15 Minute", Some(15)),
            ("spend-cap", None),
            ("retry-after", None),
            ("", None),
        ] {
            assert_eq!(minutes(name), long, "{name}");
        }
    }

    #[test]
    fn limits_of_one_length_are_told_apart() {
        let omp = Omp::new("alike", TABLES);
        let limit = |label: &str| {
            format!(
                r#"{{"label":"{label}","window":{{"id":"billing","label":"Monthly"}},"amount":{{"remainingFraction":0.75,"unit":"usd"}}}}"#
            )
        };
        omp.cache(
            "usage_cache:guarded-report:cursor:default:oauth|email:ann@example.com",
            &format!(
                r#"{{"value":{{"provider":"cursor","fetchedAt":{},"limits":[{},{}]}}}}"#,
                NOW * 1000,
                limit("Other Models"),
                limit("Cursor Models")
            ),
        );
        let readings = omp.read();
        assert_eq!(
            windows(&readings[0]),
            [
                (43_200, Some("Cursor Models"), 25),
                (43_200, Some("Other Models"), 25)
            ]
        );
        assert_eq!(readings[0].account, None);
    }
}
