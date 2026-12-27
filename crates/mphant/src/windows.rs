//! `mph usage`: how much is left of each account's limits, and what is paid by
//! use, as the agents recorded it on the hub's machine.

use anyhow::Result;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use mphant_client::replies;
use mphant_client::usage::{
    MachineUsage, Quota, QuotaExtra, Spent, SpentSum, UsageOverview, UsageSeen, overview,
};
use mphant_protocol::{Command, EngineUsage, ExtraKind};
use serde_json::{Value, json};

use crate::{connect, reply};

pub async fn run(as_json: bool) -> Result<()> {
    let zone = TimeZone::system().iana_name().map(str::to_owned);
    let answer = connect().await?.call(Command::Usage { zone }).await?;
    let now = Timestamp::now().as_second().try_into().unwrap_or(0);
    let machine = MachineUsage {
        // Only one is asked.
        machine: String::new(),
        answer: reply(replies::usage(answer))?,
        received_at: now,
    };
    let told = overview(std::slice::from_ref(&machine), now);
    if as_json {
        println!("{}", usage_json(&machine.answer.engines, &told));
    } else if told == UsageOverview::default() {
        println!("The usage shows here once an agent has worked.");
    } else {
        print!("{}", text(&told));
    }
    Ok(())
}

fn usage_json(engines: &[EngineUsage], told: &UsageOverview) -> Value {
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
    let quotas: Vec<Value> = told.quotas.iter().map(quota_json).collect();
    let spent: Vec<Value> = told.spent.iter().map(spent_json).collect();
    json!({ "usage": engines, "quotas": quotas, "spent": spent })
}

fn quota_json(quota: &Quota) -> Value {
    let windows: Vec<Value> = quota
        .windows
        .iter()
        .map(|w| {
            json!({
                "minutes": w.minutes,
                "models": w.models,
                "left_percent": w.left_percent,
                "resets_at": w.resets_at,
                "as_of": w.as_of,
            })
        })
        .collect();
    let extra: Vec<Value> = quota
        .extra
        .iter()
        .map(|e| {
            json!({
                "kind": e.kind,
                "used": e.used,
                "limit": e.limit,
                "left": e.left,
                "unit": e.unit,
            })
        })
        .collect();
    let seen: Vec<Value> = quota
        .seen
        .iter()
        .map(|seen| json!({ "agent": seen.harness, "as_of": seen.as_of }))
        .collect();
    json!({
        "provider": quota.provider,
        "name": quota.name,
        "account": quota.account,
        "plan": quota.plan,
        "as_of": quota.as_of,
        "windows": windows,
        "extra": extra,
        "seen": seen,
    })
}

fn spent_json(spent: &Spent) -> Value {
    let sum = |sum: &SpentSum| json!({ "cost": sum.cost, "tokens": sum.tokens, "unpriced": sum.unpriced });
    json!({
        "provider": spent.provider,
        "name": spent.name,
        "today": sum(&spent.today),
        "month": sum(&spent.month),
        "agents": spent.seen.iter().map(|seen| &seen.harness).collect::<Vec<_>>(),
    })
}

fn text(told: &UsageOverview) -> String {
    let mut out = String::new();
    for quota in &told.quotas {
        let about = [&quota.plan, &quota.account].into_iter().flatten();
        out.push_str(&quota.name);
        for part in about {
            out.push_str(&format!(", {part}"));
        }
        out.push_str(&format!(
            " (as of {}, by {})\n",
            time(quota.as_of),
            agents(&quota.seen)
        ));
        for window in &quota.windows {
            let name = name(window.minutes, window.models.as_deref());
            out.push_str(&format!("  {:>3}% left  {name}", window.left_percent));
            if let Some(at) = window.resets_at {
                out.push_str(&format!(", starts over {}", time(at)));
            }
            out.push('\n');
        }
        for extra in quota.extra.iter().filter_map(extra) {
            out.push_str(&format!("  {extra}\n"));
        }
    }
    for spent in &told.spent {
        out.push_str(&format!(
            "{}: {} today, {} this month (from list prices, by {})\n",
            spent.name,
            sum(&spent.today),
            sum(&spent.month),
            agents(&spent.seen)
        ));
    }
    out
}

fn agents(seen: &[UsageSeen]) -> String {
    let agents: Vec<&str> = seen.iter().map(|seen| seen.harness.as_str()).collect();
    agents.join(", ")
}

fn extra(extra: &QuotaExtra) -> Option<String> {
    let amount = |amount: f64| match extra.unit.as_str() {
        "USD" => format!("${amount:.2}"),
        "credits" => format!("{amount} credits"),
        unit => format!("{amount:.2} {unit}"),
    };
    match extra.kind {
        ExtraKind::Extra => Some(match extra.limit {
            Some(limit) => format!("{} of {} extra usage", amount(extra.used?), amount(limit)),
            None => format!("{} extra usage", amount(extra.used?)),
        }),
        ExtraKind::Credits => Some(format!("{} left", amount(extra.left?))),
        ExtraKind::Unknown => None,
    }
}

/// What was paid, and the tokens nothing gives a price for.
fn sum(sum: &SpentSum) -> String {
    match sum.cost {
        None => format!("{} tokens", sum.tokens),
        Some(cost) if sum.unpriced == 0 => format!("${cost:.2}"),
        Some(cost) => format!("${cost:.2} and {} tokens without a price", sum.unpriced),
    }
}

/// What people call the window: `5 hours`, `7 days, Opus`.
fn name(minutes: u32, models: Option<&str>) -> String {
    let (count, unit) = match minutes {
        m if m > 0 && m % (24 * 60) == 0 => (m / (24 * 60), "day"),
        m if m > 0 && m % 60 == 0 => (m / 60, "hour"),
        m => (m, "minute"),
    };
    let plural = if count == 1 { "" } else { "s" };
    match models {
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
        assert_eq!(name(300, None), "5 hours");
        assert_eq!(name(10080, Some("Opus")), "7 days, Opus");
        assert_eq!(name(1440, None), "1 day");
        assert_eq!(name(90, None), "90 minutes");
    }

    #[test]
    fn money_is_told_with_its_unit() {
        let of = |kind, used, limit, left, unit: &str| {
            extra(&QuotaExtra {
                kind,
                used,
                limit,
                left,
                unit: unit.into(),
            })
        };
        let (paid, bought) = (ExtraKind::Extra, ExtraKind::Credits);
        for (told, words) in [
            (
                of(paid, Some(12.4), Some(50.0), None, "USD"),
                "$12.40 of $50.00 extra usage",
            ),
            (
                of(paid, Some(3.0), None, None, "EUR"),
                "3.00 EUR extra usage",
            ),
            (
                of(bought, None, None, Some(1234.5), "credits"),
                "1234.5 credits left",
            ),
        ] {
            assert_eq!(told.as_deref(), Some(words));
        }
        let all = |cost, unpriced| {
            sum(&SpentSum {
                cost,
                tokens: 900,
                unpriced,
            })
        };
        assert_eq!(all(Some(3.2), 0), "$3.20");
        assert_eq!(all(Some(3.2), 40), "$3.20 and 40 tokens without a price");
        assert_eq!(all(None, 900), "900 tokens");
    }
}
