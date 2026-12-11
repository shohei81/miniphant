//! Routines: work a bot starts by itself, on a schedule.
//!
//! A bot's routines live in `routines.toml` next to its other files. When
//! each one was last due is kept apart in `routines.state.json`, so the
//! definitions stay readable and editable by hand.
//!
//! A time of day and the weekdays are the user's, on the local clock. An
//! interval is time that passed, so it is measured between instants: it
//! keeps its length when the clocks change.

use std::collections::HashMap;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use anyhow::{Context, Result, bail};
use chrono::{
    DateTime, Datelike, FixedOffset, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeDelta,
    TimeZone, Weekday,
};
use mphant_protocol::Routine;
use serde::{Deserialize, Serialize};

use crate::bots::valid_name;
use crate::store;

const MAX_WHAT: usize = 4000;

#[derive(Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    routine: Vec<Routine>,
}

#[derive(Debug, PartialEq)]
enum Schedule {
    /// Once a day at `time`, on `days` (every day when empty).
    At {
        time: NaiveTime,
        days: Vec<Weekday>,
    },
    Every(TimeDelta),
}

/// A routine's schedule, checked and ready to evaluate.
#[derive(Debug, PartialEq)]
pub struct Plan {
    schedule: Schedule,
    until: Option<NaiveDate>,
}

fn interval(text: &str) -> Result<TimeDelta> {
    let (number, unit) = text.split_at(text.len().saturating_sub(1));
    let number: i64 = number
        .parse()
        .ok()
        .filter(|n| *n > 0)
        .with_context(|| format!("`{text}` is not an interval like `30m` or `2h`"))?;
    match unit {
        "m" => Ok(TimeDelta::minutes(number)),
        "h" => Ok(TimeDelta::hours(number)),
        _ => bail!("`{text}` is not an interval like `30m` or `2h`"),
    }
}

impl Plan {
    pub fn of(routine: &Routine) -> Result<Self> {
        if !valid_name(&routine.name) {
            bail!("routine names are 1 to 32 of a-z, 0-9 and `-`");
        }
        if routine.what.trim().is_empty() || routine.what.chars().count() > MAX_WHAT {
            bail!("a routine says what to do in 1 to {MAX_WHAT} characters");
        }
        let schedule = match (&routine.at, &routine.every) {
            (Some(at), None) => Schedule::At {
                time: NaiveTime::parse_from_str(at, "%H:%M")
                    .with_context(|| format!("`{at}` is not a time like `08:30`"))?,
                days: routine
                    .days
                    .iter()
                    .map(|day| {
                        day.parse::<Weekday>()
                            .ok()
                            .with_context(|| format!("`{day}` is not a weekday like `mon`"))
                    })
                    .collect::<Result<_>>()?,
            },
            (None, Some(every)) if routine.days.is_empty() => Schedule::Every(interval(every)?),
            (None, Some(_)) => bail!("weekdays only apply to routines with a time of day"),
            _ => bail!("a routine has either a time of day or an interval"),
        };
        let until = routine
            .until
            .as_deref()
            .map(|day| {
                NaiveDate::parse_from_str(day, "%Y-%m-%d")
                    .with_context(|| format!("`{day}` is not a date like `2027-01-31`"))
            })
            .transpose()?;
        Ok(Self { schedule, until })
    }

    /// Whether the routine should run at `now`, having last been due (or
    /// created) at `since`, each with the local clock's offset then.
    pub fn due(&self, since: Instant, now: Instant) -> bool {
        let (wall_since, wall) = (since.naive_local(), now.naive_local());
        if self.until.is_some_and(|last_day| wall.date() > last_day) {
            return false;
        }
        match &self.schedule {
            Schedule::At { time, days } => {
                let today = wall.date().and_time(*time);
                (days.is_empty() || days.contains(&wall.weekday()))
                    && wall_since < today
                    && today <= wall
            }
            Schedule::Every(interval) => now - since >= *interval,
        }
    }
}

/// What the bot is told when the routine fires.
pub fn prompt(routine: &Routine) -> String {
    if routine.report {
        format!(
            "Routine `{}` (report only: change nothing, then tell the user what you found with the notify command): {}",
            routine.name,
            routine.what.trim()
        )
    } else {
        format!("Routine `{}`: {}", routine.name, routine.what.trim())
    }
}

pub fn list(bot_dir: &Path) -> Result<Vec<Routine>> {
    let path = bot_dir.join("routines.toml");
    match fs::read_to_string(&path) {
        Ok(text) => Ok(toml::from_str::<File>(&text)
            .with_context(|| format!("{} is not valid", path.display()))?
            .routine),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
    }
}

fn save(bot_dir: &Path, routines: Vec<Routine>) -> Result<()> {
    let text = toml::to_string(&File { routine: routines })?;
    store::write_private(&bot_dir.join("routines.toml"), text.as_bytes())
}

/// A moment, with the local clock's offset at that moment.
pub type Instant = DateTime<FixedOffset>;

type State = HashMap<String, Instant>;

/// When a routine was last due, as kept in `routines.state.json`.
#[derive(Deserialize)]
#[serde(untagged)]
enum Stored {
    Instant(Instant),
    /// Kept by an earlier hub: the local clock's time, without its offset.
    Wall(NaiveDateTime),
}

fn load_state(bot_dir: &Path) -> State {
    let stored: HashMap<String, Stored> = fs::read(bot_dir.join("routines.state.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    stored
        .into_iter()
        .filter_map(|(name, at)| {
            let at = match at {
                Stored::Instant(at) => at,
                // A time the clocks skipped counts as never seen.
                Stored::Wall(at) => Local.from_local_datetime(&at).earliest()?.fixed_offset(),
            };
            Some((name, at))
        })
        .collect()
}

fn save_state(bot_dir: &Path, state: &State) -> Result<()> {
    store::write_private(
        &bot_dir.join("routines.state.json"),
        &serde_json::to_vec(state)?,
    )
}

/// Adds the routine, or replaces the one with its name. Its schedule counts
/// from `now`, so a time of day that already passed waits for tomorrow.
pub fn set(bot_dir: &Path, routine: Routine, now: Instant) -> Result<()> {
    Plan::of(&routine)?;
    let mut routines = list(bot_dir)?;
    let mut state = load_state(bot_dir);
    state.insert(routine.name.clone(), now);
    match routines.iter_mut().find(|r| r.name == routine.name) {
        Some(existing) => *existing = routine,
        None => routines.push(routine),
    }
    save(bot_dir, routines)?;
    save_state(bot_dir, &state)
}

/// Makes the routines in `text`, a `routines.toml` from elsewhere, the
/// bot's own. Each is checked like one set by hand and counts from `now`.
pub fn adopt(bot_dir: &Path, text: &str, now: Instant) -> Result<Vec<Routine>> {
    let routines = toml::from_str::<File>(text)
        .context("its routines.toml is not valid")?
        .routine;
    let mut state = State::new();
    for routine in &routines {
        Plan::of(routine).with_context(|| format!("its routine `{}`", routine.name))?;
        if state.insert(routine.name.clone(), now).is_some() {
            bail!("its routine `{}` is defined twice", routine.name);
        }
    }
    save(bot_dir, routines.clone())?;
    save_state(bot_dir, &state)?;
    Ok(routines)
}

pub fn remove(bot_dir: &Path, name: &str) -> Result<()> {
    let mut routines = list(bot_dir)?;
    let before = routines.len();
    routines.retain(|r| r.name != name);
    if routines.len() == before {
        bail!("no routine named `{name}`");
    }
    save(bot_dir, routines)?;
    let mut state = load_state(bot_dir);
    state.remove(name);
    save_state(bot_dir, &state)
}

/// Records that the routine ran, so it is not due again until its next time.
pub fn mark(bot_dir: &Path, name: &str, now: Instant) -> Result<()> {
    let mut state = load_state(bot_dir);
    state.insert(name.to_owned(), now);
    save_state(bot_dir, &state)
}

/// The routines that should run now. A routine seen for the first time,
/// e.g. one added by editing the file, starts counting from `now`; so does
/// one last due after `now`, as when the clock was set back, which would
/// otherwise wait out the time the clock went back as well.
pub fn due(bot_dir: &Path, routines: &[Routine], now: Instant) -> Result<Vec<Routine>> {
    let mut state = load_state(bot_dir);
    let mut changed = false;
    let mut due = Vec::new();
    for routine in routines {
        let since = match state.get(&routine.name) {
            Some(&since) if since <= now => since,
            _ => {
                state.insert(routine.name.clone(), now);
                changed = true;
                now
            }
        };
        if Plan::of(routine)?.due(since, now) {
            due.push(routine.clone());
        }
    }
    if changed {
        save_state(bot_dir, &state)?;
    }
    Ok(due)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn routine(at: Option<&str>, days: &[&str], every: Option<&str>) -> Routine {
        Routine {
            name: "brief".into(),
            what: "Summarize my inbox.".into(),
            at: at.map(str::to_owned),
            days: days.iter().map(|d| (*d).to_owned()).collect(),
            every: every.map(str::to_owned),
            report: false,
            until: None,
        }
    }

    /// 2026-12-07 is a Monday.
    fn at(day: u32, hour: u32, minute: u32) -> Instant {
        on(12, day, hour, minute, 0)
    }

    /// The local time in 2026 on a clock `offset` hours from UTC.
    fn on(month: u32, day: u32, hour: u32, minute: u32, offset: i32) -> Instant {
        FixedOffset::east_opt(offset * 3600)
            .unwrap()
            .with_ymd_and_hms(2026, month, day, hour, minute, 0)
            .unwrap()
    }

    #[test]
    fn an_interval_is_time_that_passed_whatever_the_clocks_say() {
        let plan = Plan::of(&routine(None, &[], Some("30m"))).unwrap();
        // New York, March 8: 01:50 EST, then 03:00 EDT is ten minutes on.
        assert!(!plan.due(on(3, 8, 1, 50, -5), on(3, 8, 3, 0, -4)));
        assert!(plan.due(on(3, 8, 1, 50, -5), on(3, 8, 3, 20, -4)));
        // November 1: the first 01:50 EDT, then 01:20 EST is thirty on.
        assert!(!plan.due(on(11, 1, 1, 50, -4), on(11, 1, 1, 19, -5)));
        assert!(plan.due(on(11, 1, 1, 50, -4), on(11, 1, 1, 20, -5)));
        // A machine taken to another time zone.
        assert!(!plan.due(on(12, 7, 8, 0, 1), on(12, 7, 7, 20, 0)));
        assert!(plan.due(on(12, 7, 8, 0, 1), on(12, 7, 7, 30, 0)));
        // A time of day stays the local clock's.
        let daily = Plan::of(&routine(Some("08:00"), &[], None)).unwrap();
        assert!(daily.due(on(3, 7, 9, 0, -5), on(3, 8, 8, 0, -4)));
    }

    #[test]
    fn a_clock_set_back_waits_one_interval_from_then() {
        let dir =
            std::env::temp_dir().join(format!("mphantd-routines-back-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let every = [routine(None, &[], Some("30m"))];
        mark(&dir, "brief", at(8, 12, 0)).unwrap();
        // The clock goes back a day: not due a day and a half later, but
        // thirty minutes after the clock went back.
        assert!(due(&dir, &every, at(7, 12, 0)).unwrap().is_empty());
        assert!(due(&dir, &every, at(7, 12, 29)).unwrap().is_empty());
        assert_eq!(due(&dir, &every, at(7, 12, 30)).unwrap(), every);
        // What an earlier hub kept, without an offset, still counts.
        fs::write(
            dir.join("routines.state.json"),
            r#"{"brief":"2020-01-01T00:00:00"}"#,
        )
        .unwrap();
        assert_eq!(due(&dir, &every, at(7, 12, 0)).unwrap(), every);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn daily_routine_runs_once_per_day_after_its_time() {
        let plan = Plan::of(&routine(Some("08:00"), &[], None)).unwrap();
        assert!(!plan.due(at(7, 7, 0), at(7, 7, 59)));
        assert!(plan.due(at(7, 7, 0), at(7, 8, 0)));
        // Ran at 08:00 today: not again today, but tomorrow.
        assert!(!plan.due(at(7, 8, 0), at(7, 23, 0)));
        assert!(plan.due(at(7, 8, 0), at(8, 8, 1)));
        // Created after today's time: waits for tomorrow.
        assert!(!plan.due(at(7, 10, 0), at(7, 10, 1)));
        // The hub was off at 08:00: it catches up the same day.
        assert!(plan.due(at(6, 9, 0), at(7, 15, 0)));
    }

    #[test]
    fn weekday_routine_skips_other_days() {
        let plan = Plan::of(&routine(Some("09:30"), &["mon", "wed"], None)).unwrap();
        assert!(plan.due(at(6, 12, 0), at(7, 9, 30)));
        assert!(!plan.due(at(7, 9, 30), at(8, 10, 0)));
        assert!(plan.due(at(7, 9, 30), at(9, 9, 30)));
    }

    #[test]
    fn interval_routine_runs_when_the_interval_has_passed() {
        let plan = Plan::of(&routine(None, &[], Some("30m"))).unwrap();
        assert!(!plan.due(at(7, 8, 0), at(7, 8, 29)));
        assert!(plan.due(at(7, 8, 0), at(7, 8, 30)));
        assert_eq!(
            Plan::of(&routine(None, &[], Some("2h"))).unwrap().schedule,
            Schedule::Every(TimeDelta::hours(2))
        );
    }

    #[test]
    fn routine_stops_after_its_last_day() {
        let mut limited = routine(Some("08:00"), &[], None);
        limited.until = Some("2026-12-07".into());
        let plan = Plan::of(&limited).unwrap();
        assert!(plan.due(at(6, 9, 0), at(7, 8, 0)));
        assert!(!plan.due(at(7, 8, 0), at(8, 8, 0)));
    }

    #[test]
    fn malformed_schedules_are_rejected() {
        for bad in [
            routine(None, &[], None),
            routine(Some("08:00"), &[], Some("30m")),
            routine(Some("8 o'clock"), &[], None),
            routine(Some("25:00"), &[], None),
            routine(Some("08:00"), &["someday"], None),
            routine(None, &["mon"], Some("30m")),
            routine(None, &[], Some("0m")),
            routine(None, &[], Some("30s")),
            routine(None, &[], Some("soon")),
        ] {
            assert!(Plan::of(&bad).is_err(), "{bad:?}");
        }
        let mut named = routine(Some("08:00"), &[], None);
        named.name = "../x".into();
        assert!(Plan::of(&named).is_err());
        let mut dated = routine(Some("08:00"), &[], None);
        dated.until = Some("next year".into());
        assert!(Plan::of(&dated).is_err());
    }
}
