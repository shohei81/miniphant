//! How much of each engine's usage windows is used, from what the engines
//! recorded on this machine themselves. Nothing is asked of an engine to
//! learn it: the numbers are as old as the engine's last turn or read.
//!
//! - Claude Code keeps the last usage it read (what `/usage` shows) in its
//!   state file, `.claude.json`, under `cachedUsageUtilization`.
//! - Codex writes its rate limits into the session file with every
//!   `token_count` event.
//!
//! Only these numbers are read out of the files.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use mphant_protocol::{EngineUsage, UsageWindow};
use serde::Deserialize;

use crate::transcript::Roots;

/// Search a rollout backwards one block at a time. A rate-limit record is
/// about a kilobyte; unrelated tool output can be many megabytes per line.
const CODEX_BLOCK_BYTES: u64 = 1 << 20;

/// How many of the latest Codex session files are searched. Subagent and
/// ephemeral sessions write their own files, so the latest real rollout may
/// not be among the first few.
const CODEX_FILES: usize = 32;

/// Every engine that recorded its usage, as of `now` (Unix seconds).
pub(crate) fn read(roots: &Roots, now: u64) -> Vec<EngineUsage> {
    let mut engines = Vec::new();
    if let Some(usage) = claude(roots, now) {
        engines.push(usage);
    }
    if let Some(usage) = codex(&roots.codex, now) {
        engines.push(usage);
    }
    engines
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
}

#[derive(Deserialize)]
struct ClaudeUsage {
    #[serde(rename = "fetchedAtMs")]
    fetched_ms: u64,
    /// Windows by name, beside entries of other shapes, e.g. a list.
    utilization: serde_json::Map<String, serde_json::Value>,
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
fn claude(roots: &Roots, now: u64) -> Option<EngineUsage> {
    let mut paths = vec![roots.claude_state.clone()];
    if let Some(parent) = roots.claude.parent() {
        paths.push(parent.join(".claude.json"));
        if let Some(grandparent) = parent.parent() {
            paths.push(grandparent.join(".claude.json"));
        }
    }
    paths.iter().find_map(|path| claude_file(path, now))
}

fn claude_file(state: &Path, now: u64) -> Option<EngineUsage> {
    let text = fs::read(state).ok()?;
    let usage = serde_json::from_slice::<ClaudeState>(&text).ok()?.usage?;
    let mut windows: Vec<UsageWindow> = CLAUDE_WINDOWS
        .iter()
        .filter_map(|&(key, minutes, models)| {
            let found = ClaudeWindow::deserialize(usage.utilization.get(key)?).ok()?;
            let used = found.utilization.or(found.utilization_precise)?;
            let resets_at = found.resets_at.as_deref().and_then(unix);
            Some(window(minutes, models, used, resets_at, now))
        })
        .collect();
    if windows.is_empty() {
        windows = claude_limits(&usage, now);
    }
    (!windows.is_empty()).then(|| EngineUsage {
        engine: "claude".into(),
        as_of: usage.fetched_ms / 1000,
        windows,
    })
}

/// The `limits` array some versions keep beside the named windows: each
/// entry's `kind` (or `group`) names a window.
fn claude_limits(usage: &ClaudeUsage, now: u64) -> Vec<UsageWindow> {
    let Some(serde_json::Value::Array(items)) = usage.utilization.get("limits") else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let limit = ClaudeLimit::deserialize(item).ok()?;
            let kind = limit.kind.as_deref().or(limit.group.as_deref())?;
            let minutes = match kind {
                "session" | "five_hour" => 300,
                "weekly" | "seven_day" => 10_080,
                _ => return None,
            };
            let resets_at = limit.resets_at.as_deref().and_then(unix);
            Some(window(minutes, None, limit.percent?, resets_at, now))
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
    usage: EngineUsage,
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
/// record does not say.
fn codex_usage(limits: CodexLimits, as_of: u64, now: u64) -> Option<EngineUsage> {
    let mut windows: Vec<UsageWindow> = [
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
    windows.sort_by_key(|w| w.minutes);
    (!windows.is_empty()).then(|| EngineUsage {
        engine: "codex".into(),
        as_of,
        windows,
    })
}

fn codex(sessions: &Path, now: u64) -> Option<EngineUsage> {
    // The account's own limit is the one the user cares about; another
    // limit's reading is only used when there is no such reading at all.
    let (mut own, mut other) = (None::<EngineUsage>, None::<EngineUsage>);
    for (written, path) in codex_files(sessions) {
        // Nothing is said in a file after it was written, nor in the older
        // ones behind it.
        let written = written
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        if own.as_ref().is_some_and(|own| written <= own.as_of) {
            break;
        }
        let Some(CodexReading { usage, preferred }) = codex_file(&path, now) else {
            continue;
        };
        let last = if preferred { &mut own } else { &mut other };
        if last.as_ref().is_none_or(|last| last.as_of < usage.as_of) {
            *last = Some(usage);
        }
    }
    own.or(other)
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
        assert_eq!(usage.engine, "claude");
        assert_eq!(usage.as_of, 1_796_971_467);
        let five = &usage.windows[0];
        assert_eq!((five.minutes, five.used_percent), (300, 76));
        assert_eq!(five.resets_at, unix("2026-12-11T10:10:00Z"));
        let week = &usage.windows[1];
        assert_eq!((week.minutes, week.used_percent), (10_080, 72));
        assert_eq!(week.models, None);
        // A model's own week, and none for the windows that are null.
        let opus = &usage.windows[2];
        assert_eq!(
            (opus.models.as_deref(), opus.used_percent),
            (Some("Opus"), 40)
        );
        assert_eq!(usage.windows.len(), 3);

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
        assert_eq!(usage.engine, "codex");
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
