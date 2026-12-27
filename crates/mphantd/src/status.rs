//! What a session is doing, from its screen.

use std::time::{Duration, Instant};

use mphant_protocol::{AgentField, SessionStatus};

use crate::question;
use crate::typing::{Field, Look, UNCHECKED, agy_asks, claude_works};

/// What a screen shows that its program does at this moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Doing {
    Nothing,
    Working,
    /// It waits for the user's answer.
    Asks,
}

/// Whether a harness's screen can tell what it does. Of another one, only
/// that its screen changes by itself does.
pub(crate) fn tells(agent: &str) -> bool {
    matches!(
        agent,
        "claude" | "omp" | "codex" | "opencode" | "grok" | "pi" | "agy"
    )
}

/// What the harness `agent` does. `working` says whether it was in the
/// middle of a turn so far: choices are its question then, and not a picker
/// the user opened.
pub(crate) fn doing(agent: &str, look: &Look, field: &Field, working: bool) -> Doing {
    let (asks, works) = match agent {
        "claude" => claude(look, field),
        "omp" => omp(look, field),
        "codex" => codex(look, field),
        "opencode" => opencode(look, field),
        "grok" => grok(look),
        "pi" => pi(look, field, working),
        "agy" => agy(look, field),
        _ => (false, false),
    };
    if asks {
        Doing::Asks
    } else if works {
        Doing::Working
    } else if working
        && (field.has_dialog() || !tells(agent))
        && !resumes(dialog(look, field))
        && offers(agent, look, field)
    {
        Doing::Asks
    } else {
        Doing::Nothing
    }
}

fn offers(agent: &str, look: &Look, field: &Field) -> bool {
    question::read(agent, look, field).is_some_and(|asked| !asked.question.choices.is_empty())
}

/// Whether a dialog is the list of conversations to go on with, which only the
/// user opens, perhaps as the agent starts: `╭─ Resume Session (all) ─╮`.
fn resumes(dialog: &[String]) -> bool {
    let titled = |row: &String| {
        let row = row.trim_start_matches(|c: char| !c.is_alphabetic());
        row.starts_with("Resume ")
    };
    dialog.iter().take(3).any(titled)
}

fn dialog<'a>(look: &'a Look, field: &Field) -> &'a [String] {
    match field.area {
        Some(area) if field.has_dialog() => &look.rows[area.top.into()..=area.bottom.into()],
        _ => &[],
    }
}

fn any(rows: &[String], words: &[&str]) -> bool {
    rows.iter()
        .any(|row| words.iter().any(|word| row.contains(word)))
}

/// A sign that turns while something works, as many programs draw it.
fn spins(c: char) -> bool {
    ('\u{2801}'..='\u{28ff}').contains(&c)
}

fn claude(look: &Look, field: &Field) -> (bool, bool) {
    const ASKS: &[&str] = &[
        "  Ask · ",
        // Over several questions: `  Ask  Database   Region   Submit`
        "  Ask  ",
        "Do you want ",
        "Would you like ",
        "tab to amend",
        "enter to confirm",
        // What it asks of its own accord when it starts.
        "Not answered yet",
        UNCHECKED,
    ];
    let asks = any(dialog(look, field), ASKS);
    let title = look
        .title
        .starts_with(|c: char| matches!(c, '◐'..='◓') || spins(c));
    // `✻ Perusing… (2s · ↓ 11 tokens)` over the text field, perhaps with a
    // tip between them.
    let end = look.end().map_or(0, |end| end + 1);
    let top = field.area.map_or(end, |area| area.top.into());
    let works = title
        || look.rows[top.saturating_sub(6)..top]
            .iter()
            .any(|row| claude_works(row))
        || !field.has_dialog() && any(&look.rows[top..end], &["esc to interrupt"]);
    (asks, works)
}

fn omp(look: &Look, field: &Field) -> (bool, bool) {
    // `π > folder`, with a sign in between that says what it does.
    let sign = look
        .title
        .strip_prefix("π ")
        .and_then(|rest| rest.chars().next());
    let doing = |top: u16| {
        usize::from(top)
            .checked_sub(1)
            .is_some_and(|row| look.row(row).starts_with("  ⎋ "))
    };
    match sign {
        Some('!') => (true, false),
        Some(c) if spins(c) => (false, true),
        Some('>') => (false, false),
        _ => (false, field.area.is_some_and(|area| doing(area.top))),
    }
}

fn codex(look: &Look, field: &Field) -> (bool, bool) {
    let asks = look.title.contains("Action Required")
        || any(
            dialog(look, field),
            &[
                "Would you like ",
                "enter to confirm",
                "enter to continue",
                // Whether to update, before it starts.
                "enter continue",
            ],
        );
    let hints = look.end().map_or(0, |end| end.saturating_sub(1));
    let works = look.title.starts_with(spins)
        || any(
            look.rows.get(hints..).unwrap_or_default(),
            &["esc to interrupt", "esc twice to interrupt"],
        );
    (asks, works)
}

fn opencode(look: &Look, field: &Field) -> (bool, bool) {
    // A picker, which the user opens, is a panel, and no bar beside it.
    let asks = dialog(look, field)
        .last()
        .is_some_and(|row| row.trim_start().starts_with('┃'));
    let works = !field.has_dialog()
        && field.area.is_some_and(|area| {
            let row = look.row(area.bottom.into()).trim_start();
            let above = look
                .row(usize::from(area.bottom).saturating_sub(1))
                .trim_start();
            [row, above].iter().any(|row| row.starts_with(['⬝', '■']))
        });
    (asks, works)
}

fn grok(look: &Look) -> (bool, bool) {
    let title = &look.title;
    let asks = title.starts_with("⚠ ") || title.contains(" - Waiting for answers");
    (asks, title.starts_with(spins))
}

/// pi asks nothing itself but whether to trust a folder; its extensions do. A
/// dialog hides what pi says it does, so while one the user opened is there,
/// it goes on with what it did.
fn pi(look: &Look, field: &Field, working: bool) -> (bool, bool) {
    let asks = field.has_dialog() && question::pi_asks(dialog(look, field));
    let does = |field: &AgentField| field.activity.is_some();
    let works = field.agent.as_ref().is_some_and(does) || working && field.has_dialog();
    (asks, works)
}

/// Its title counts what other conversations of its ask, too.
fn agy(look: &Look, field: &Field) -> (bool, bool) {
    let asks = agy_asks(look, field);
    let does = |field: &AgentField| field.activity.is_some();
    (asks, field.agent.as_ref().is_some_and(does))
}

/// How long a change must last before it is told, so that a list does not
/// flicker.
fn hold(from: SessionStatus, to: Doing, shell: bool) -> Duration {
    Duration::from_millis(match (from, to) {
        // Most commands are over before anyone wants to know of them.
        (_, Doing::Working) if shell => 1000,
        // A turn pauses between its steps.
        (SessionStatus::Working, Doing::Nothing) if !shell => 700,
        _ => 200,
    })
}

/// A session's status as it is told, steady over what its screen shows from
/// one moment to the next.
#[derive(Debug, Default)]
pub(crate) struct Status {
    /// What its program itself does.
    own: SessionStatus,
    /// What it seems to do instead, and since when.
    next: Option<(Doing, Instant)>,
    /// Since when its program does nothing, steady or not.
    rests: Option<Instant>,
    /// Subagents work for it, or may do so.
    helped: bool,
}

impl Status {
    pub fn new(told: SessionStatus) -> Self {
        Self {
            own: told,
            ..Self::default()
        }
    }

    pub fn told(&self) -> SessionStatus {
        if self.helped && !in_turn(self.own) {
            SessionStatus::Working
        } else {
            self.own
        }
    }

    /// What its program itself does, whoever works for it.
    pub fn own(&self) -> SessionStatus {
        self.own
    }

    /// Whether its program is in the middle of a turn: at work, or waiting
    /// on a question within it. That it only seems so counts.
    pub fn in_turn(&self) -> bool {
        in_turn(self.own) || matches!(self.next, Some((Doing::Working | Doing::Asks, _)))
    }

    /// Since when its program does nothing.
    pub fn rests(&self) -> Option<Instant> {
        self.rests
    }

    pub fn helped(&self) -> bool {
        self.helped
    }

    /// Subagents are at work for it, or it is not known yet whether they are,
    /// or none is any more. What they did is news once they are done, also when
    /// their agent ended its turn long before.
    pub fn helps(&mut self, helped: bool) {
        if self.helped && !helped && self.own == SessionStatus::Idle {
            self.own = SessionStatus::Done;
        }
        self.helped = helped;
    }

    /// Its program does `doing` at `now`. Returns whether that is another
    /// status of its own.
    pub fn see(&mut self, doing: Doing, shell: bool, now: Instant) -> bool {
        self.rests = (doing == Doing::Nothing).then(|| self.rests.unwrap_or(now));
        let same = match doing {
            Doing::Working => self.own == SessionStatus::Working,
            Doing::Asks => self.own == SessionStatus::Blocked,
            Doing::Nothing => !in_turn(self.own),
        };
        if same {
            self.next = None;
            return false;
        }
        let since = match self.next {
            Some((next, since)) if next == doing => since,
            _ => now,
        };
        if now.duration_since(since) < hold(self.own, doing, shell) {
            self.next = Some((doing, since));
            return false;
        }
        self.next = None;
        self.own = match doing {
            Doing::Working => SessionStatus::Working,
            Doing::Asks => SessionStatus::Blocked,
            Doing::Nothing => SessionStatus::Done,
        };
        true
    }

    /// How long until [`Self::see`] would tell what it now waits to tell.
    pub fn wait(&self, shell: bool, now: Instant) -> Option<Duration> {
        let (doing, since) = self.next?;
        Some(hold(self.own, doing, shell).saturating_sub(now.duration_since(since)))
    }

    /// The user looked at it. Returns whether its status changed.
    pub fn seen(&mut self) -> bool {
        let done = self.told() == SessionStatus::Done;
        if done {
            self.own = SessionStatus::Idle;
        }
        done
    }
}

/// Whether a session with this status is in the middle of a turn.
pub(crate) fn in_turn(status: SessionStatus) -> bool {
    matches!(status, SessionStatus::Working | SessionStatus::Blocked)
}

/// Tells a program that works by its screen, which goes on changing without
/// anyone typing.
#[derive(Debug, Default)]
pub(crate) struct Changes {
    seen: Vec<String>,
    since: Option<Instant>,
    last: Option<Instant>,
}

/// How long a screen has to go on changing.
const BUSY: Duration = Duration::from_millis(1500);
/// How long it may pause meanwhile.
const PAUSE: Duration = Duration::from_millis(1500);
/// How long after a key a change may be the answer to it.
const ANSWER: Duration = Duration::from_millis(800);

impl Changes {
    /// The screen shows `rows` at `now`, and was last typed into at `typed`.
    pub fn see(&mut self, rows: &[String], typed: Option<Instant>, now: Instant) {
        if self.seen == rows {
            return;
        }
        self.seen.clear();
        self.seen.extend_from_slice(rows);
        if typed.is_some_and(|at| now.duration_since(at) < ANSWER) {
            return;
        }
        if self.last.is_none_or(|at| now.duration_since(at) > PAUSE) {
            self.since = Some(now);
        }
        self.last = Some(now);
    }

    pub fn doing(&self, now: Instant) -> Doing {
        let busy = self
            .since
            .is_some_and(|since| now.duration_since(since) >= BUSY)
            && self
                .last
                .is_some_and(|last| now.duration_since(last) <= PAUSE);
        if busy { Doing::Working } else { Doing::Nothing }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::typing::screens;

    #[test]
    fn every_recorded_screen_says_what_its_agent_does() {
        for (name, look) in screens::all() {
            let agent = screens::agent(&name);
            let field = crate::typing::read(agent, &look, screens::vim(&name));
            let state = name.rsplit('-').next().unwrap();
            let expected = match state {
                "permission" | "question" | "trust" => Doing::Asks,
                "working" => Doing::Working,
                "normal" if name.contains("working") => Doing::Working,
                // Grok's turn went on while its scrollback had the keyboard.
                "scrollback" => Doing::Working,
                _ => Doing::Nothing,
            };
            assert_eq!(doing(agent, &look, &field, false), expected, "{name}");
        }
    }

    #[test]
    fn the_conversations_to_resume_are_no_question_of_the_agents() {
        for (name, look) in screens::all() {
            if name.ends_with("-resume") {
                let agent = screens::agent(&name);
                let field = crate::typing::read(agent, &look, false);
                assert!(field.has_dialog(), "{name}");
                assert_ne!(doing(agent, &look, &field, true), Doing::Asks, "{name}");
            }
        }
    }

    #[test]
    fn a_status_is_told_once_it_lasts_and_work_that_ends_is_done_until_seen() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut status = Status::default();
        assert!(!status.see(Doing::Working, false, at(0)));
        assert_eq!(status.wait(false, at(50)), Some(Duration::from_millis(150)));
        assert!(status.see(Doing::Working, false, at(200)));
        assert_eq!(status.told(), SessionStatus::Working);

        // Between two steps of a turn it looks idle for a moment.
        assert!(!status.see(Doing::Nothing, false, at(1000)));
        assert!(!status.see(Doing::Nothing, false, at(1500)));
        assert!(!status.see(Doing::Working, false, at(1600)));
        assert!(!status.see(Doing::Nothing, false, at(1700)));
        assert!(!status.see(Doing::Nothing, false, at(2300)));
        assert!(status.see(Doing::Nothing, false, at(2400)));
        assert_eq!(status.told(), SessionStatus::Done);
        assert!(status.seen() && !status.seen());
        assert_eq!(status.told(), SessionStatus::Idle);

        // A command that is over at once is nobody's news.
        assert!(!status.see(Doing::Working, true, at(3000)));
        assert!(!status.see(Doing::Nothing, true, at(3400)));
        assert_eq!(status.told(), SessionStatus::Idle);
    }

    #[test]
    fn while_others_work_for_it_a_session_is_at_work() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut status = Status::new(SessionStatus::Working);
        status.helps(true);
        // Its own turn is over, and nobody is told yet, nor has seen it.
        status.see(Doing::Nothing, false, at(0));
        assert!(status.see(Doing::Nothing, false, at(700)));
        assert_eq!(status.told(), SessionStatus::Working);
        assert_eq!(
            (status.own(), status.in_turn()),
            (SessionStatus::Done, false)
        );
        assert!(!status.seen());

        // One of them asks something on its screen.
        status.see(Doing::Asks, false, at(1000));
        assert!(status.see(Doing::Asks, false, at(1500)));
        assert_eq!(status.told(), SessionStatus::Blocked);
        status.see(Doing::Nothing, false, at(2000));
        assert!(status.see(Doing::Nothing, false, at(2700)));
        assert_eq!(status.told(), SessionStatus::Working);

        status.helps(false);
        assert_eq!(status.told(), SessionStatus::Done);
        assert!(status.seen());
        // What was looked at is news again once others have worked for it.
        status.helps(true);
        assert_eq!(status.told(), SessionStatus::Working);
        status.helps(false);
        assert_eq!(status.told(), SessionStatus::Done);
    }

    #[test]
    fn a_screen_that_goes_on_changing_works_unless_someone_types() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let row = |n: u64| vec![format!("{n} s")];
        let mut changes = Changes::default();
        for n in 0..8 {
            changes.see(&row(n), None, at(n * 250));
        }
        assert_eq!(changes.doing(at(1750)), Doing::Working);
        assert_eq!(changes.doing(at(4000)), Doing::Nothing);

        let mut typed = Changes::default();
        for n in 0..8 {
            typed.see(&row(n), Some(at(n * 250)), at(n * 250 + 20));
        }
        assert_eq!(typed.doing(at(1800)), Doing::Nothing);
    }
}
