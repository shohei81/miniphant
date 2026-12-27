//! How much of each account's limits is used, from what the harnesses recorded
//! on this machine themselves. Nothing is asked of a harness or a provider to
//! learn it: the numbers are as old as the harness's last turn or read.
//!
//! - Claude Code keeps the last usage it read (what `/usage` shows) in its
//!   state file, `.claude.json`, under `cachedUsageUtilization`, and who is
//!   signed in under `oauthAccount`.
//! - Codex writes its rate limits into the session file with every
//!   `token_count` event, and who began the session into its first line.
//! - omp keeps what it read of every provider in its database ([`omp`]).
//!
//! Only these numbers and whose they are is read out of the files. Devices get
//! hashes of the ids, by which they know the same account on two machines, and
//! names only with control access.
//!
//! What is paid by use is in [`spent`].

mod omp;
mod spent;

pub(crate) use spent::Spending;

use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use mphant_protocol::{
    EngineUsage, ExtraKind, UsageAccount, UsageExtra, UsageReading, UsageWindow, hex,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::transcript::Roots;

/// Search a rollout backwards one block at a time. A rate-limit record is
/// about a kilobyte; unrelated tool output can be many megabytes per line.
const CODEX_BLOCK_BYTES: u64 = 1 << 20;

/// How many of the latest Codex session files are searched. Subagent and
/// ephemeral sessions write their own files, so the latest real rollout may
/// not be among the first few.
const CODEX_FILES: usize = 32;

/// The most of a rollout's first line that is read: the system's prompt stands
/// in it, too.
const CODEX_FIRST_LINE: u64 = 1 << 20;

/// What every harness recorded of its accounts' limits, as of `now` (Unix
/// seconds).
pub(crate) fn read(roots: &Roots, now: u64) -> Vec<UsageReading> {
    let omp = roots.omp.with_file_name("agent.db");
    let mut readings = Vec::from_iter(claude(roots, now));
    readings.extend(codex(&roots.codex, now));
    readings.extend(omp::omp(&omp, now));
    readings
}

/// What devices that know no accounts are told.
pub(crate) fn engines(readings: &[UsageReading]) -> Vec<EngineUsage> {
    let own = |reading: &&UsageReading| {
        ["claude", "codex"].contains(&reading.harness.as_str()) && !reading.windows.is_empty()
    };
    let engine = |reading: &UsageReading| EngineUsage {
        engine: reading.harness.clone(),
        as_of: reading.as_of,
        windows: reading.windows.clone(),
    };
    readings.iter().filter(own).map(engine).collect()
}

/// For a device that only looks: whose the numbers are is not its business.
pub(crate) fn leave_out_names(readings: &mut [UsageReading]) {
    for account in readings.iter_mut().filter_map(|r| r.account.as_mut()) {
        account.name = None;
        account.organization = None;
        account.plan = None;
    }
}

/// An id of `provider`, or an e-mail address there, as devices get it.
fn id(provider: &str, id: &str) -> String {
    let id = id.trim().to_lowercase();
    let hash = Sha256::digest(format!("miniphant usage\n{provider}\n{id}"));
    hex::encode(&hash[..16])
}

/// The plan in the words a harness has for it, e.g. `claude_max` and
/// `default_claude_max_5x`, as people call it; none for one not known here.
fn plan(words: &str) -> Option<String> {
    const PLANS: [&str; 9] = [
        "Free",
        "Go",
        "Plus",
        "Pro",
        "Max",
        "Team",
        "Business",
        "Enterprise",
        "Edu",
    ];
    let mut parts = words.split(|c: char| !c.is_ascii_alphanumeric());
    let plan = parts.find_map(|part| {
        let same = |plan: &&&str| plan.eq_ignore_ascii_case(part);
        PLANS.iter().find(same).copied()
    })?;
    let times = |part: &&str| {
        let count = part.strip_suffix(['x', 'X']);
        count.is_some_and(|n| n.parse::<u32>().is_ok())
    };
    Some(match parts.find(times) {
        Some(times) if plan == "Max" => format!("{plan} {}", times.to_lowercase()),
        _ => plan.to_owned(),
    })
}

/// A part of a file whose shape may change without the rest of it.
fn lenient<T: DeserializeOwned>(part: Option<Value>) -> Option<T> {
    T::deserialize(part?).ok()
}

fn millionths(amount: f64) -> Option<u64> {
    (amount.is_finite() && amount >= 0.0).then(|| (amount * 1e6).round() as u64)
}

/// Those that count all models first, the shortest first.
fn in_order(mut windows: Vec<UsageWindow>) -> Vec<UsageWindow> {
    windows.sort_by(|a, b| {
        let key = |w: &UsageWindow| (w.models.is_some(), w.minutes);
        key(a).cmp(&key(b)).then_with(|| a.models.cmp(&b.models))
    });
    windows
}

/// A window as of `now`: one that started over since reads as unused.
fn window(
    minutes: u32,
    models: Option<&str>,
    used: f64,
    resets_at: Option<u64>,
    now: u64,
) -> UsageWindow {
    let over = resets_at.is_some_and(|at| at <= now);
    UsageWindow {
        minutes,
        models: models.map(str::to_owned),
        // Rounded as the engines show it, within 0 to 100.
        used_percent: if over {
            0
        } else {
            used.clamp(0.0, 100.0).round() as u8
        },
        resets_at: resets_at.filter(|_| !over),
    }
}

fn unix(text: &str) -> Option<u64> {
    let time: jiff::Timestamp = text.parse().ok()?;
    u64::try_from(time.as_second()).ok()
}

#[derive(Deserialize)]
struct ClaudeState {
    #[serde(rename = "cachedUsageUtilization")]
    usage: Option<ClaudeUsage>,
    #[serde(rename = "oauthAccount")]
    login: Option<Value>,
}

/// Who is signed in now.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClaudeLogin {
    account_uuid: String,
    organization_uuid: Option<String>,
    email_address: Option<String>,
    organization_name: Option<String>,
    organization_type: Option<String>,
    user_rate_limit_tier: Option<String>,
    organization_rate_limit_tier: Option<String>,
}

#[derive(Deserialize)]
struct ClaudeUsage {
    #[serde(rename = "fetchedAtMs")]
    fetched_ms: u64,
    /// Whose numbers these are; another may have signed in since.
    #[serde(rename = "accountUuid")]
    account: Option<String>,
    /// Windows by name, beside entries of other shapes, e.g. a list.
    utilization: serde_json::Map<String, Value>,
}

#[derive(Deserialize)]
struct ClaudeWindow {
    utilization: Option<f64>,
    /// What some versions record instead of `utilization`.
    utilization_precise: Option<f64>,
    resets_at: Option<String>,
}

#[derive(Deserialize)]
struct ClaudeLimit {
    kind: Option<String>,
    group: Option<String>,
    percent: Option<f64>,
    resets_at: Option<String>,
    scope: Option<ClaudeScope>,
}

#[derive(Deserialize)]
struct ClaudeScope {
    model: Option<ClaudeModel>,
}

#[derive(Deserialize)]
struct ClaudeModel {
    display_name: Option<String>,
}

/// What is paid on top of the plan.
#[derive(Deserialize)]
struct ClaudeSpend {
    enabled: bool,
    used: ClaudeMoney,
    limit: Option<ClaudeMoney>,
}

#[derive(Deserialize)]
struct ClaudeMoney {
    amount_minor: f64,
    currency: String,
    exponent: i32,
}

/// The same in versions without `spend`.
#[derive(Deserialize)]
struct ClaudeExtra {
    is_enabled: bool,
    used_credits: f64,
    monthly_limit: Option<f64>,
    currency: Option<String>,
    decimal_places: Option<i32>,
}

/// Claude Code's windows, in the order `/usage` shows them. The others it
/// lists are not for Claude Code, or have no name yet.
const CLAUDE_WINDOWS: [(&str, u32, Option<&str>); 4] = [
    ("five_hour", 300, None),
    ("seven_day", 10_080, None),
    ("seven_day_opus", 10_080, Some("Opus")),
    ("seven_day_sonnet", 10_080, Some("Sonnet")),
];

/// Claude Code's last read, from its state file or the fallbacks beside it:
/// some installs keep `.claude.json` one or two levels up from the projects
/// directory.
fn claude(roots: &Roots, now: u64) -> Option<UsageReading> {
    let mut paths = vec![roots.claude_state.clone()];
    if let Some(parent) = roots.claude.parent() {
        paths.push(parent.join(".claude.json"));
        if let Some(grandparent) = parent.parent() {
            paths.push(grandparent.join(".claude.json"));
        }
    }
    paths.iter().find_map(|path| claude_file(path, now))
}

fn claude_file(state: &Path, now: u64) -> Option<UsageReading> {
    let text = fs::read(state).ok()?;
    let state = serde_json::from_slice::<ClaudeState>(&text).ok()?;
    let usage = state.usage?;
    let mut windows: Vec<UsageWindow> = CLAUDE_WINDOWS
        .iter()
        .filter_map(|&(key, minutes, models)| {
            let found = ClaudeWindow::deserialize(usage.utilization.get(key)?).ok()?;
            let used = found.utilization.or(found.utilization_precise)?;
            let resets_at = found.resets_at.as_deref().and_then(unix);
            Some(window(minutes, models, used, resets_at, now))
        })
        .collect();
    for limit in claude_limits(&usage, now) {
        let same = |w: &UsageWindow| w.minutes == limit.minutes && w.models == limit.models;
        if !windows.iter().any(same) {
            windows.push(limit);
        }
    }
    let extra = Vec::from_iter(claude_extra(&usage));
    (!windows.is_empty() || !extra.is_empty()).then(|| UsageReading {
        harness: "claude".into(),
        provider: "anthropic".into(),
        account: usage
            .account
            .map(|account| claude_account(&account, lenient(state.login))),
        as_of: usage.fetched_ms / 1000,
        windows: in_order(windows),
        extra,
    })
}

/// Of who is signed in now only what is about `account`, whose the numbers
/// are.
fn claude_account(account: &str, login: Option<ClaudeLogin>) -> UsageAccount {
    let hashed = |part: &str| id("anthropic", part);
    let known = UsageAccount {
        user: Some(hashed(account)),
        ..UsageAccount::default()
    };
    let Some(login) = login.filter(|login| login.account_uuid == account) else {
        return known;
    };
    let tier = login
        .user_rate_limit_tier
        .or(login.organization_rate_limit_tier);
    let kind = login.organization_type.unwrap_or_default();
    UsageAccount {
        org: login.organization_uuid.as_deref().map(hashed),
        email: login.email_address.as_deref().map(hashed),
        name: login.email_address,
        organization: login.organization_name,
        plan: plan(&format!("{kind} {}", tier.unwrap_or_default())),
        ..known
    }
}

fn claude_extra(usage: &ClaudeUsage) -> Option<UsageExtra> {
    let part = |name| usage.utilization.get(name).filter(|part| !part.is_null());
    let (used, limit, currency, digits) = if let Some(spend) = part("spend") {
        let spend = ClaudeSpend::deserialize(spend).ok()?;
        let limit = spend.limit.map(|limit| limit.amount_minor);
        let ClaudeMoney {
            amount_minor,
            currency,
            exponent,
        } = spend.used;
        (
            spend.enabled.then_some(amount_minor)?,
            limit,
            currency,
            exponent,
        )
    } else {
        let extra = ClaudeExtra::deserialize(part("extra_usage")?).ok()?;
        let currency = extra.currency.unwrap_or_else(|| "USD".to_owned());
        let used = extra.is_enabled.then_some(extra.used_credits)?;
        (
            used,
            extra.monthly_limit,
            currency,
            extra.decimal_places.unwrap_or(2),
        )
    };
    let whole = |minor: f64| millionths(minor / 10f64.powi(digits));
    Some(UsageExtra {
        kind: ExtraKind::Extra,
        used: Some(whole(used)?),
        limit: limit.and_then(whole),
        left: None,
        unit: currency,
    })
}

/// The `limits` array beside the named windows: each entry's `kind` (or
/// `group`) names a window. That of a single model may only stand here.
fn claude_limits(usage: &ClaudeUsage, now: u64) -> Vec<UsageWindow> {
    let Some(Value::Array(items)) = usage.utilization.get("limits") else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let limit = ClaudeLimit::deserialize(item).ok()?;
            let kind = limit.kind.as_deref().or(limit.group.as_deref())?;
            let minutes = match kind {
                "session" | "five_hour" => 300,
                "weekly" | "weekly_all" | "weekly_scoped" | "seven_day" => 10_080,
                _ => return None,
            };
            let models = limit.scope.and_then(|scope| scope.model?.display_name);
            if kind == "weekly_scoped" && models.is_none() {
                return None;
            }
            let resets_at = limit.resets_at.as_deref().and_then(unix);
            let models = models.as_deref();
            Some(window(minutes, models, limit.percent?, resets_at, now))
        })
        .collect()
}

#[derive(Deserialize)]
struct CodexLine {
    timestamp: String,
    payload: CodexPayload,
}

#[derive(Deserialize)]
struct CodexPayload {
    rate_limits: Option<CodexLimits>,
}

#[derive(Deserialize)]
struct CodexLimits {
    /// Absent from Codex before it had more than one; `codex` is the
    /// account's own.
    limit_id: Option<String>,
    primary: Option<CodexWindow>,
    secondary: Option<CodexWindow>,
    credits: Option<Value>,
    individual_limit: Option<Value>,
    plan_type: Option<Value>,
}

#[derive(Deserialize)]
struct CodexCredits {
    has_credits: bool,
    unlimited: bool,
    balance: Option<String>,
}

/// What the workspace lets one of its members spend.
#[derive(Deserialize)]
struct CodexCap {
    /// `usd`, or credits without it.
    unit: Option<String>,
    limit: String,
    used: String,
}

/// The first line of a rollout.
#[derive(Deserialize)]
struct CodexStart {
    payload: CodexMeta,
}

#[derive(Default, Deserialize)]
struct CodexMeta {
    creator_user_id: Option<String>,
    /// The workspace.
    creator_account_id: Option<String>,
}

#[derive(Deserialize)]
struct CodexWindow {
    used_percent: f64,
    window_minutes: Option<u32>,
    resets_at: Option<u64>,
    /// Instead of `resets_at` in Codex before 0.40.
    resets_in_seconds: Option<u64>,
}

/// The newest Codex session files with when they were last written, the latest
/// first.
fn codex_files(sessions: &Path) -> Vec<(SystemTime, PathBuf)> {
    let mut files: Vec<(SystemTime, PathBuf)> = Vec::new();
    let mut dirs = vec![sessions.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if kind.is_dir() {
                dirs.push(path);
            } else if kind.is_file() && path.extension().is_some_and(|e| e == "jsonl") {
                let written = entry.metadata().and_then(|m| m.modified());
                files.push((written.unwrap_or(UNIX_EPOCH), path));
            }
        }
    }
    files.sort_by_key(|file| std::cmp::Reverse(file.0));
    files.truncate(CODEX_FILES);
    files
}

/// A rate-limit reading, and whether it is the account's own (`codex` or
/// unnamed) rather than another limit's.
struct CodexReading {
    usage: UsageReading,
    preferred: bool,
}

/// Find the last reading, not just the last one still in the tail. Keep
/// memory bounded even when a single intervening tool result is enormous.
fn codex_file(path: &Path, now: u64) -> Option<CodexReading> {
    let mut file = File::open(path).ok()?;
    let mut end = file.metadata().ok()?.len();
    let mut block = vec![0; end.min(CODEX_BLOCK_BYTES) as usize];
    let mut cut_line = false;
    let mut fallback = None;
    while end > 0 {
        let start = end.saturating_sub(CODEX_BLOCK_BYTES);
        let bytes = &mut block[..(end - start) as usize];
        file.seek(SeekFrom::Start(start)).ok()?;
        file.read_exact(bytes).ok()?;
        let first = if start == 0 {
            0
        } else if let Some(newline) = bytes.iter().position(|&b| b == b'\n') {
            newline + 1
        } else {
            // No complete line in this block. Skip the rest of the
            // oversized entry, too; a fragment is not a quota record.
            cut_line = true;
            end = start;
            continue;
        };
        let last = if cut_line {
            bytes.iter().rposition(|&b| b == b'\n').unwrap_or(0)
        } else {
            bytes.len()
        };
        if first < last
            && let Some(reading) = codex_in(&String::from_utf8_lossy(&bytes[first..last]), now)
        {
            if reading.preferred {
                return Some(reading);
            }
            fallback.get_or_insert(reading);
        }
        // The first newline ends the partial line to read in the preceding
        // block. Exclude the newline itself so every iteration advances.
        end = (start + first as u64).saturating_sub(1);
        cut_line = false;
    }
    fallback
}

/// The last rate limits in a session's lines: the account's own when it has
/// one, else the latest of another limit so a file with only those still
/// reports something.
fn codex_in(text: &str, now: u64) -> Option<CodexReading> {
    let mut fallback = None;
    for line in text
        .lines()
        .rev()
        .filter(|line| line.contains("\"rate_limits\""))
    {
        let Ok(line) = serde_json::from_str::<CodexLine>(line) else {
            continue;
        };
        let Some(limits) = line.payload.rate_limits else {
            continue;
        };
        let Some(as_of) = unix(&line.timestamp) else {
            continue;
        };
        let preferred = limits.limit_id.is_none() || limits.limit_id.as_deref() == Some("codex");
        let Some(usage) = codex_usage(limits, as_of, now) else {
            continue;
        };
        if preferred {
            return Some(CodexReading {
                usage,
                preferred: true,
            });
        }
        fallback.get_or_insert(CodexReading {
            usage,
            preferred: false,
        });
    }
    fallback
}

/// One reading's windows, each defaulting to its usual length when the
/// record does not say. Whose it is stands elsewhere, but for the plan.
fn codex_usage(limits: CodexLimits, as_of: u64, now: u64) -> Option<UsageReading> {
    let extra = codex_extra(&limits);
    let plan = lenient::<String>(limits.plan_type).and_then(|name| plan(&name));
    let windows: Vec<UsageWindow> = [
        limits.primary.map(|w| (w, 300)),
        limits.secondary.map(|w| (w, 10_080)),
    ]
    .into_iter()
    .flatten()
    .map(|(w, default_minutes)| {
        let resets_at = w
            .resets_at
            .or_else(|| w.resets_in_seconds.map(|s| as_of + s));
        window(
            w.window_minutes.unwrap_or(default_minutes),
            None,
            w.used_percent,
            resets_at,
            now,
        )
    })
    .collect();
    (!windows.is_empty() || !extra.is_empty()).then(|| UsageReading {
        harness: "codex".into(),
        provider: "openai".into(),
        account: plan.map(|plan| UsageAccount {
            plan: Some(plan),
            ..UsageAccount::default()
        }),
        as_of,
        windows: in_order(windows),
        extra,
    })
}

fn codex_extra(limits: &CodexLimits) -> Vec<UsageExtra> {
    let amount = |text: &str| text.parse().ok().and_then(millionths);
    let credits: Option<CodexCredits> = lenient(limits.credits.clone());
    let left = credits
        .filter(|credits| credits.has_credits && !credits.unlimited)
        .and_then(|credits| amount(&credits.balance?));
    let credits = left.map(|left| UsageExtra {
        kind: ExtraKind::Credits,
        used: None,
        limit: None,
        left: Some(left),
        unit: "credits".to_owned(),
    });
    let cap: Option<CodexCap> = lenient(limits.individual_limit.clone());
    let cap = cap.and_then(|cap| {
        Some(UsageExtra {
            kind: ExtraKind::Extra,
            used: Some(amount(&cap.used)?),
            limit: Some(amount(&cap.limit)?),
            left: None,
            unit: match cap.unit.as_deref() {
                Some("usd") => "USD",
                _ => "credits",
            }
            .to_owned(),
        })
    });
    credits.into_iter().chain(cap).collect()
}

/// Who began the session of a rollout.
fn codex_meta(path: &Path) -> Option<CodexMeta> {
    let mut line = Vec::new();
    let start = File::open(path).ok()?.take(CODEX_FIRST_LINE);
    BufReader::new(start).read_until(b'\n', &mut line).ok()?;
    let start: CodexStart = serde_json::from_slice(&line).ok()?;
    Some(start.payload)
}

fn codex(sessions: &Path, now: u64) -> Option<UsageReading> {
    // The account's own limit is the one the user cares about; another
    // limit's reading is only used when there is no such reading at all.
    let (mut own, mut other) = (None::<(UsageReading, PathBuf)>, None);
    for (written, path) in codex_files(sessions) {
        // Nothing is said in a file after it was written, nor in the older
        // ones behind it.
        let written = written
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        if own.as_ref().is_some_and(|(own, _)| written <= own.as_of) {
            break;
        }
        let Some(CodexReading { usage, preferred }) = codex_file(&path, now) else {
            continue;
        };
        let last = if preferred { &mut own } else { &mut other };
        if last
            .as_ref()
            .is_none_or(|(last, _)| last.as_of < usage.as_of)
        {
            *last = Some((usage, path));
        }
    }
    let (mut usage, path) = own.or(other)?;
    let CodexMeta {
        creator_user_id: user,
        creator_account_id: org,
    } = codex_meta(&path).unwrap_or_default();
    if user.is_some() || org.is_some() {
        let account = usage.account.get_or_insert_default();
        account.user = user.map(|user| id("openai", &user));
        account.org = org.map(|org| id("openai", &org));
    }
    Some(usage)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixtures() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/usage")
    }

    /// 2026-12-11T09:00:00Z: after the fixtures were written, before any
    /// window in them starts over.
    const NOW: u64 = 1_796_979_600;

    #[test]
    fn claude_codes_last_read_usage_is_its_windows() {
        let usage = claude_file(&fixtures().join("claude.json"), NOW).unwrap();
        assert_eq!((&*usage.harness, &*usage.provider), ("claude", "anthropic"));
        assert_eq!(usage.as_of, 1_796_971_467);
        let five = &usage.windows[0];
        assert_eq!((five.minutes, five.used_percent), (300, 76));
        assert_eq!(five.resets_at, unix("2026-12-11T10:10:00Z"));
        let week = &usage.windows[1];
        assert_eq!((week.minutes, week.used_percent), (10_080, 72));
        assert_eq!(week.models, None);
        // A model's own week, by its name or only in the list, and none for the
        // windows that are null or for no model.
        let own: Vec<_> = usage.windows[2..]
            .iter()
            .map(|w| (w.minutes, w.models.as_deref(), w.used_percent))
            .collect();
        assert_eq!(
            own,
            [(10_080, Some("Fable"), 9), (10_080, Some("Opus"), 40)]
        );

        // Once a window starts over, what was used of it is gone.
        let later = claude_file(
            &fixtures().join("claude.json"),
            unix("2026-12-12T00:00:00Z").unwrap(),
        )
        .unwrap();
        assert_eq!(
            (later.windows[0].used_percent, later.windows[0].resets_at),
            (0, None)
        );
        assert_eq!(later.windows[1].used_percent, 72);
    }

    #[test]
    fn claude_code_says_whose_its_numbers_are() {
        let read = |change: fn(&mut Value)| {
            let text = fs::read(fixtures().join("claude.json")).unwrap();
            let mut state: Value = serde_json::from_slice(&text).unwrap();
            change(&mut state);
            let path =
                std::env::temp_dir().join(format!("mphantd-usage-whose-{}", std::process::id()));
            fs::write(&path, state.to_string()).unwrap();
            let usage = claude_file(&path, NOW).unwrap();
            fs::remove_file(&path).unwrap();
            usage
        };
        let mut known = vec![read(|_| ())];
        let account = known[0].account.clone().unwrap();
        assert_eq!(account.name.as_deref(), Some("ann@example.com"));
        assert_eq!(account.organization.as_deref(), Some("Acme"));
        assert_eq!(account.plan.as_deref(), Some("Max 5x"));
        // No id leaves the machine as it is.
        let sent = serde_json::to_string(&known).unwrap();
        assert!(!sent.contains("0000-0000"), "{sent}");

        leave_out_names(&mut known);
        let nameless = known[0].account.as_ref().unwrap();
        assert_eq!(
            (&nameless.user, &nameless.org),
            (&account.user, &account.org)
        );
        let sent = serde_json::to_string(&known).unwrap();
        for name in ["ann", "Acme", "Max"] {
            assert!(!sent.contains(name), "{sent}");
        }

        // Another signed in after the numbers were read.
        let other = read(|state| state["oauthAccount"]["accountUuid"] = "another".into());
        let only_user = UsageAccount {
            user: account.user.clone(),
            ..UsageAccount::default()
        };
        assert_eq!(other.account, Some(only_user));
        // Nothing says whose they are.
        let nobody = read(|state| state["cachedUsageUtilization"]["accountUuid"] = Value::Null);
        assert_eq!(nobody.account, None);
        // A login of another shape does not hide the numbers.
        let odd = read(|state| state["oauthAccount"]["emailAddress"] = 3.into());
        assert_eq!(odd.windows, known[0].windows);
    }

    #[test]
    fn claude_code_says_what_is_paid_on_top_of_the_plan() {
        let read = |utilization: &str| {
            let usage = format!(r#"{{"fetchedAtMs":1,"utilization":{utilization}}}"#);
            claude_extra(&serde_json::from_str(&usage).unwrap())
        };
        let extra = |used, limit, unit: &str| UsageExtra {
            kind: ExtraKind::Extra,
            used: Some(used),
            limit,
            left: None,
            unit: unit.into(),
        };
        let spend = |enabled, limit| {
            read(&format!(
                r#"{{"spend":{{"used":{{"amount_minor":1240,"currency":"EUR","exponent":2}},"limit":{limit},"enabled":{enabled}}},"extra_usage":{{"is_enabled":true,"used_credits":5.0}}}}"#
            ))
        };
        let fifty = r#"{"amount_minor":5000,"currency":"EUR","exponent":2}"#;
        assert_eq!(
            spend(true, fifty),
            Some(extra(12_400_000, Some(50_000_000), "EUR"))
        );
        assert_eq!(spend(true, "null"), Some(extra(12_400_000, None, "EUR")));
        assert_eq!(spend(false, fifty), None);
        // Before there was `spend`.
        let older = r#"{"spend":null,"extra_usage":{"is_enabled":true,"monthly_limit":5000,"used_credits":310.0,"utilization":6.2,"currency":"USD","decimal_places":2}}"#;
        assert_eq!(read(older), Some(extra(3_100_000, Some(50_000_000), "USD")));
        assert_eq!(read(r#"{"extra_usage":{"is_enabled":false}}"#), None);
    }

    #[test]
    fn plans_have_the_names_people_know() {
        for (words, name) in [
            ("claude_max default_claude_max_20x", Some("Max 20x")),
            (
                "claude_enterprise default_claude_max_5x",
                Some("Enterprise"),
            ),
            ("Enterprise 5x", Some("Enterprise")),
            ("claude_pro default_claude_ai", Some("Pro")),
            ("plus", Some("Plus")),
            ("self_serve_business_usage_based", Some("Business")),
            ("claude_raven", None),
            ("prolite", None),
        ] {
            assert_eq!(plan(words).as_deref(), name, "{words}");
        }
    }

    #[test]
    fn claude_code_without_a_usage_read_has_none() {
        let home = std::env::temp_dir().join(format!("mphantd-usage-{}", std::process::id()));
        fs::create_dir_all(&home).unwrap();
        let state = home.join(".claude.json");
        fs::write(&state, r#"{"numStartups":3,"cachedUsageUtilization":null}"#).unwrap();
        assert!(claude_file(&state, NOW).is_none());
        assert!(claude_file(&home.join("missing.json"), NOW).is_none());
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn claude_falls_back_to_precise_utilization_and_the_limits_array() {
        let home =
            std::env::temp_dir().join(format!("mphantd-usage-limits-{}", std::process::id()));
        fs::create_dir_all(&home).unwrap();
        let state = home.join(".claude.json");

        // A named window that only records the precise number.
        fs::write(
            &state,
            r#"{"cachedUsageUtilization":{"fetchedAtMs":1796971467787,"utilization":{"five_hour":{"utilization_precise":42.4,"resets_at":null}}}}"#,
        )
        .unwrap();
        let precise = claude_file(&state, NOW).unwrap();
        assert_eq!(precise.windows.len(), 1);
        assert_eq!(
            (precise.windows[0].minutes, precise.windows[0].used_percent),
            (300, 42)
        );

        // No named windows at all: the `limits` array names them instead.
        fs::write(
            &state,
            r#"{"cachedUsageUtilization":{"fetchedAtMs":1796971467787,"utilization":{"limits":[{"kind":"session","percent":55.6,"resets_at":"2026-12-11T10:10:00Z"},{"kind":"weekly","percent":12.2}]}}}"#,
        )
        .unwrap();
        let limits = claude_file(&state, NOW).unwrap();
        let windows: Vec<_> = limits
            .windows
            .iter()
            .map(|w| (w.minutes, w.used_percent))
            .collect();
        assert_eq!(windows, [(300, 56), (10_080, 12)]);
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn codex_reports_the_last_rate_limits_of_its_latest_session() {
        let usage = codex(&fixtures().join("codex"), NOW).unwrap();
        assert_eq!((&*usage.harness, &*usage.provider), ("codex", "openai"));
        // The later of the two events with limits; the one after has none.
        assert_eq!(Some(usage.as_of), unix("2026-12-11T06:45:51.141Z"));
        let expected = vec![
            UsageWindow {
                minutes: 300,
                models: None,
                used_percent: 12,
                resets_at: Some(1_796_986_571),
            },
            UsageWindow {
                minutes: 10_080,
                models: None,
                used_percent: 5,
                resets_at: Some(1_797_555_367),
            },
        ];
        assert_eq!(usage.windows, expected);
    }

    #[test]
    fn codex_opens_no_session_written_before_the_reading_it_has() {
        let sessions =
            std::env::temp_dir().join(format!("mphantd-usage-older-{}", std::process::id()));
        fs::create_dir_all(&sessions).unwrap();
        let at = |time: &str| unix(&format!("2026-12-11T{time}Z")).unwrap();
        let write = |name: &str, written: &str, says: &str, used: u8| {
            let path = sessions.join(name);
            let line = format!(
                r#"{{"timestamp":"2026-12-11T{says}Z","payload":{{"rate_limits":{{"primary":{{"used_percent":{used}}}}}}}}}"#
            );
            fs::write(&path, line).unwrap();
            let file = File::options().write(true).open(&path).unwrap();
            file.set_modified(UNIX_EPOCH + std::time::Duration::from_secs(at(written)))
                .unwrap();
        };
        let used = || codex(&sessions, NOW).unwrap().windows[0].used_percent;
        // Tools went on in the latest one after its last reading, while
        // another session had a later one.
        write("latest.jsonl", "08:00:00", "07:00:00", 1);
        write("beside.jsonl", "07:30:00", "07:30:00", 2);
        assert_eq!(used(), 2);
        // With a time later than its own, this one would win if it was read.
        write("older.jsonl", "07:29:00", "08:30:00", 3);
        assert_eq!(used(), 2);
        fs::remove_dir_all(&sessions).unwrap();
    }

    #[test]
    fn codex_says_whose_its_limits_are_and_which_credits_are_left() {
        let sessions =
            std::env::temp_dir().join(format!("mphantd-usage-creator-{}", std::process::id()));
        fs::create_dir_all(&sessions).unwrap();
        let start = format!(
            r#"{{"type":"session_meta","payload":{{"creator_user_id":"user-1","creator_account_id":"work-1","base_instructions":"{}"}}}}"#,
            "x".repeat(40_000)
        );
        let limits = r#"{"timestamp":"2026-12-11T06:45:51Z","payload":{"rate_limits":{"limit_id":"codex","primary":{"used_percent":12.0,"window_minutes":300},"credits":{"has_credits":true,"unlimited":false,"balance":"1234.5"},"individual_limit":{"limit":"500","used":"20","remaining_percent":96,"resets_at":1},"plan_type":"team"}}}"#;
        fs::write(sessions.join("a.jsonl"), format!("{start}\n{limits}\n")).unwrap();
        let usage = codex(&sessions, NOW).unwrap();
        fs::remove_dir_all(&sessions).unwrap();
        assert_eq!(
            usage.account,
            Some(UsageAccount {
                user: Some(id("openai", "user-1")),
                org: Some(id("openai", "work-1")),
                plan: Some("Team".into()),
                ..UsageAccount::default()
            })
        );
        let money: Vec<_> = usage
            .extra
            .iter()
            .map(|e| (e.kind, e.used, e.limit, e.left, e.unit.as_str()))
            .collect();
        assert_eq!(
            money,
            [
                (
                    ExtraKind::Credits,
                    None,
                    None,
                    Some(1_234_500_000),
                    "credits"
                ),
                (
                    ExtraKind::Extra,
                    Some(20_000_000),
                    Some(500_000_000),
                    None,
                    "credits"
                ),
            ]
        );
    }

    #[test]
    fn older_codex_says_when_its_windows_reset_in_seconds() {
        let line = r#"{"timestamp":"2025-09-01T10:00:00Z","type":"event_msg","payload":{"type":"token_count","info":null,"rate_limits":{"primary":{"used_percent":33.5,"window_minutes":300,"resets_in_seconds":600},"secondary":null}}}"#;
        let at = unix("2025-09-01T10:00:00Z").unwrap();
        let usage = codex_in(line, at).unwrap().usage;
        assert_eq!(usage.windows.len(), 1);
        assert_eq!(usage.windows[0].used_percent, 34);
        assert_eq!(usage.windows[0].resets_at, Some(at + 600));
    }

    #[test]
    fn codex_reads_spaced_json_and_defaults_missing_window_lengths() {
        let line = r#"{"timestamp":"2025-09-01T10:00:00Z","type":"event_msg","payload":{"type":"token_count","rate_limits": {"limit_id":"codex","primary":{"used_percent":10.0},"secondary":{"used_percent":20.0,"resets_in_seconds":60}}}}"#;
        let at = unix("2025-09-01T10:00:00Z").unwrap();
        let usage = codex_in(line, at).unwrap().usage;
        let windows: Vec<_> = usage
            .windows
            .iter()
            .map(|w| (w.minutes, w.used_percent))
            .collect();
        assert_eq!(windows, [(300, 10), (10_080, 20)]);
    }

    #[test]
    fn codex_falls_back_to_another_limit_but_prefers_its_own() {
        let other = r#"{"timestamp":"2025-09-01T11:00:00Z","type":"event_msg","payload":{"rate_limits":{"limit_id":"codex_pro","primary":{"used_percent":30.0,"window_minutes":300}}}}"#;
        let own = r#"{"timestamp":"2025-09-01T10:00:00Z","type":"event_msg","payload":{"rate_limits":{"limit_id":"codex","primary":{"used_percent":10.0,"window_minutes":300}}}}"#;
        let at = unix("2025-09-01T11:00:00Z").unwrap();

        // A file with only another limit still reports it.
        let only_other = codex_in(other, at).unwrap();
        assert!(!only_other.preferred);
        assert_eq!(only_other.usage.windows[0].used_percent, 30);

        // A newer other limit does not hide the account's own reading.
        let both = format!("{own}\n{other}");
        let chosen = codex_in(&both, at).unwrap();
        assert!(chosen.preferred);
        assert_eq!(chosen.usage.as_of, unix("2025-09-01T10:00:00Z").unwrap());
        assert_eq!(chosen.usage.windows[0].used_percent, 10);
    }
}
