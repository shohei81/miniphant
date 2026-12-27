//! `mph usage`: how much of each agent's usage windows is used, as the
//! agents last recorded it on the hub's machine.

use anyhow::Result;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use mphant_client::replies;
use mphant_protocol::{Command, EngineUsage, UsageWindow};
use serde_json::{Value, json};

use crate::{connect, reply};

pub async fn run(as_json: bool) -> Result<()> {
    let answer = connect().await?.call(Command::Usage { zone: None }).await?;
    let engines = reply(replies::usage(answer))?.engines;
    if as_json {
        println!("{}", usage_json(&engines));
    } else if engines.is_empty() {
        println!("No agent has recorded its usage yet.");
    } else {
        print!("{}", text(&engines));
    }
    Ok(())
}

fn usage_json(engines: &[EngineUsage]) -> Value {
    let engines: Vec<Value> = engines
        .iter()
        .map(|e| {
            let windows: Vec<Value> = e
                .windows
                .iter()
                .map(|w| {
                    json!({
                        "minutes": w.minutes,
                        "models": w.models,
                        "used_percent": w.used_percent,
                        "resets_at": w.resets_at,
                    })
                })
                .collect();
            json!({ "agent": e.engine, "as_of": e.as_of, "windows": windows })
        })
        .collect();
    json!({ "usage": engines })
}

fn text(engines: &[EngineUsage]) -> String {
    let mut out = String::new();
    for engine in engines {
        out.push_str(&format!(
            "{} (as of {})\n",
            engine.engine,
            time(engine.as_of)
        ));
        for window in &engine.windows {
            out.push_str(&format!("  {:>3}%  {}", window.used_percent, name(window)));
            if let Some(at) = window.resets_at {
                out.push_str(&format!(", starts over {}", time(at)));
            }
            out.push('\n');
        }
    }
    out
}

/// What people call the window: `5 hours`, `7 days, Opus`.
fn name(window: &UsageWindow) -> String {
    let (count, unit) = match window.minutes {
        m if m > 0 && m % (24 * 60) == 0 => (m / (24 * 60), "day"),
        m if m > 0 && m % 60 == 0 => (m / 60, "hour"),
        m => (m, "minute"),
    };
    let plural = if count == 1 { "" } else { "s" };
    match &window.models {
        Some(models) => format!("{count} {unit}{plural}, {models}"),
        None => format!("{count} {unit}{plural}"),
    }
}

fn time(seconds: u64) -> String {
    i64::try_from(seconds)
        .ok()
        .and_then(|s| Timestamp::from_second(s).ok())
        .map(|at| {
            at.to_zoned_datetime(TimeZone::system())
                .strftime("%b %-d %H:%M")
                .to_string()
        })
        .unwrap_or_else(|| "an unknown time".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_are_named_as_people_call_them() {
        let window = |minutes, models: Option<&str>| UsageWindow {
            minutes,
            models: models.map(str::to_owned),
            used_percent: 42,
            resets_at: None,
        };
        assert_eq!(name(&window(300, None)), "5 hours");
        assert_eq!(name(&window(10080, Some("Opus"))), "7 days, Opus");
        assert_eq!(name(&window(1440, None)), "1 day");
        assert_eq!(name(&window(90, None)), "90 minutes");
        let engine = EngineUsage {
            engine: "claude".into(),
            as_of: 0,
            windows: vec![window(300, None)],
        };
        assert!(text(&[engine]).ends_with(")\n   42%  5 hours\n"));
    }
}
