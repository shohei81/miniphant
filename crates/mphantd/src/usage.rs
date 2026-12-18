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
use std::time::SystemTime;

use mphant_protocol::{EngineUsage, UsageWindow};
use serde::Deserialize;

use crate::transcript::Roots;

/// Search a rollout backwards one block at a time. A rate-limit record is
/// about a kilobyte; unrelated tool output can be many megabytes per line.
const CODEX_BLOCK_BYTES: u64 = 1 << 20;

/// How many of the latest Codex session files are searched.
const CODEX_FILES: usize = 8;

/// Every engine that recorded its usage, as of `now` (Unix seconds).
pub(crate) fn read(roots: &Roots, now: u64) -> Vec<EngineUsage> {
    let mut engines = Vec::new();
    if let Some(usage) = claude(&roots.claude_state, now) {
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
    let time = chrono::DateTime::parse_from_rfc3339(text).ok()?;
    u64::try_from(time.timestamp()).ok()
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

fn claude(state: &Path, now: u64) -> Option<EngineUsage> {
    let text = fs::read(state).ok()?;
    let usage = serde_json::from_slice::<ClaudeState>(&text).ok()?.usage?;
    let windows: Vec<UsageWindow> = CLAUDE_WINDOWS
        .iter()
        .filter_map(|&(key, minutes, models)| {
            let found = ClaudeWindow::deserialize(usage.utilization.get(key)?).ok()?;
            let resets_at = found.resets_at.as_deref().and_then(unix);
            Some(window(minutes, models, found.utilization?, resets_at, now))
        })
        .collect();
    (!windows.is_empty()).then(|| EngineUsage {
        engine: "claude".into(),
        as_of: usage.fetched_ms / 1000,
        windows,
    })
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

/// The newest Codex session files, by when they were last written.
fn codex_files(sessions: &Path) -> Vec<PathBuf> {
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
                files.push((written.unwrap_or(SystemTime::UNIX_EPOCH), path));
            }
        }
    }
    files.sort_by_key(|file| std::cmp::Reverse(file.0));
    files.truncate(CODEX_FILES);
    files.into_iter().map(|(_, path)| path).collect()
}

/// Find the last reading, not just the last one still in the tail. Keep
/// memory bounded even when a single intervening tool result is enormous.
fn codex_file(path: &Path, now: u64) -> Option<EngineUsage> {
    let mut file = File::open(path).ok()?;
    let mut end = file.metadata().ok()?.len();
    let mut block = vec![0; end.min(CODEX_BLOCK_BYTES) as usize];
    let mut cut_line = false;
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
            && let Some(usage) = codex_in(&String::from_utf8_lossy(&bytes[first..last]), now)
        {
            return Some(usage);
        }
        // The first newline ends the partial line to read in the preceding
        // block. Exclude the newline itself so every iteration advances.
        end = (start + first as u64).saturating_sub(1);
        cut_line = false;
    }
    None
}

/// The last rate limits in a session's lines.
fn codex_in(text: &str, now: u64) -> Option<EngineUsage> {
    text.lines()
        .rev()
        .filter(|line| line.contains("\"rate_limits\":{"))
        .find_map(|line| {
            let line: CodexLine = serde_json::from_str(line).ok()?;
            let limits = line.payload.rate_limits?;
            if limits.limit_id.as_deref().is_some_and(|id| id != "codex") {
                return None;
            }
            let as_of = unix(&line.timestamp)?;
            let mut windows: Vec<UsageWindow> = [limits.primary, limits.secondary]
                .into_iter()
                .flatten()
                .filter_map(|w| {
                    let resets_at = w
                        .resets_at
                        .or_else(|| w.resets_in_seconds.map(|s| as_of + s));
                    Some(window(
                        w.window_minutes?,
                        None,
                        w.used_percent,
                        resets_at,
                        now,
                    ))
                })
                .collect();
            windows.sort_by_key(|w| w.minutes);
            (!windows.is_empty()).then(|| EngineUsage {
                engine: "codex".into(),
                as_of,
                windows,
            })
        })
}

fn codex(sessions: &Path, now: u64) -> Option<EngineUsage> {
    codex_files(sessions)
        .iter()
        .filter_map(|file| codex_file(file, now))
        .max_by_key(|usage| usage.as_of)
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
        let usage = claude(&fixtures().join("claude.json"), NOW).unwrap();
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
        let later = claude(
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
        assert!(claude(&state, NOW).is_none());
        assert!(claude(&home.join("missing.json"), NOW).is_none());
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
    fn older_codex_says_when_its_windows_reset_in_seconds() {
        let line = r#"{"timestamp":"2025-09-01T10:00:00Z","type":"event_msg","payload":{"type":"token_count","info":null,"rate_limits":{"primary":{"used_percent":33.5,"window_minutes":300,"resets_in_seconds":600},"secondary":null}}}"#;
        let at = unix("2025-09-01T10:00:00Z").unwrap();
        let usage = codex_in(line, at).unwrap();
        assert_eq!(usage.windows.len(), 1);
        assert_eq!(usage.windows[0].used_percent, 34);
        assert_eq!(usage.windows[0].resets_at, Some(at + 600));
    }
}
