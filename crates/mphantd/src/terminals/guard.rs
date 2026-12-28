//! Keys that were on their way when an agent asked something, or that are held
//! down since before that: they answer nothing. The hub sees the question before
//! any device can, and so keeps them from it.

use std::time::{Duration, Instant};

use super::live::Live;
use crate::status::Doing;

/// How long a question has to stand, and for how long no key may have come,
/// before the next one is meant for it.
const PAUSE: Duration = Duration::from_millis(500);

/// The question on the screen, as far as someone may answer it.
#[derive(Debug, Default)]
pub(super) struct Guard {
    /// What it says, without which of its answers are ticked.
    sign: Option<String>,
    since: Option<Instant>,
    /// Somebody has paused since it came up.
    open: bool,
}

/// What a key can do to a question.
#[derive(Debug, PartialEq, Eq)]
enum Does {
    /// It moves the mark, or to another part.
    Moves,
    Answers,
    /// It refuses or stops, or is none: what a terminal says of its mouse.
    Nothing,
}

fn does(bytes: &[u8]) -> Does {
    if matches!(bytes, b"\x1b" | b"\x03") {
        return Does::Nothing;
    }
    if let Some(rest) = bytes.strip_prefix(b"\x1b[") {
        // The kitty protocol has numbers: 27 is Escape, and `c` with Control.
        let refuses = [&b"27u"[..], b"27;", b"99;5"];
        if refuses.iter().any(|key| rest.starts_with(key)) {
            return Does::Nothing;
        }
    }
    let moves = bytes
        .strip_prefix(b"\x1b[")
        .or(bytes.strip_prefix(b"\x1bO"))
        .and_then(|rest| rest.split_last())
        .is_some_and(|(end, rest)| {
            matches!(end, b'A'..=b'D' | b'F' | b'H' | b'Z' | b'~')
                && rest
                    .iter()
                    .all(|byte| byte.is_ascii_digit() || *byte == b';')
        });
    match bytes {
        _ if moves => Does::Moves,
        b"\t" => Does::Moves,
        _ if super::asked::answers(bytes) => Does::Answers,
        _ => Does::Nothing,
    }
}

impl Guard {
    /// The agent asks what `sign` says at `now`, or nothing.
    pub fn sees(&mut self, sign: Option<String>, now: Instant) {
        if self.sign != sign {
            self.since = sign.is_some().then_some(now);
            self.open = false;
            self.sign = sign;
        }
    }

    /// Whether `bytes`, typed at `now` after others at `before`, are kept from the
    /// question. `ticks`: an answer only ticks one of several.
    fn keeps(&mut self, bytes: &[u8], before: Option<Instant>, now: Instant, ticks: bool) -> bool {
        let Some(since) = self.since else {
            return false;
        };
        let does = does(bytes);
        let stood = now.saturating_duration_since(since) >= PAUSE;
        let paused = before.is_none_or(|at| now.saturating_duration_since(at) >= PAUSE);
        self.open |= stood && paused;
        match does {
            Does::Nothing => false,
            Does::Moves => !stood,
            Does::Answers => {
                let keeps = !self.open;
                // The next one may say the same.
                self.open &= ticks;
                keeps
            }
        }
    }
}

impl Live {
    /// Whether what a device types now was not meant for what the agent asks. It
    /// is looked at anew, as that may have come up this very moment.
    pub fn keeps_back(&mut self, bytes: &[u8]) -> bool {
        // While all of a question is read, it is another one only to look at.
        if self.agent.is_none() || self.takes_words() {
            return false;
        }
        let now = Instant::now();
        if self.reading.is_none() {
            self.guards(now);
        }
        let ticks = self.asked().is_some_and(|asked| asked.ticks());
        let before = self.typed();
        self.guard.keeps(bytes, before, now, ticks)
    }

    /// Notes what the agent asks at `now`.
    pub fn guards(&mut self, now: Instant) {
        // Told as soon as it stands there, before the status has settled.
        let asks = self.agent.is_some() && self.does() == Doing::Asks;
        let sign = asks.then(|| self.asked()).flatten();
        self.guard
            .sees(sign.map(|asked| asked.sign_unticked()), now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_from_before_a_question_is_kept_from_it() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        for key in [&b"\r"[..], b"1", b"y", b" ", b"\x1b[13u", b"\x1b[B", b"\t"] {
            let mut guard = Guard::default();
            assert!(!guard.keeps(key, None, at(0), false), "nothing is asked");
            guard.sees(Some("one".into()), at(100));
            assert!(guard.keeps(key, Some(at(0)), at(300), false), "{key:?}");
            assert!(!guard.keeps(key, Some(at(300)), at(900), false), "{key:?}");
            // Another one is new, however soon it comes.
            guard.sees(Some("two".into()), at(1000));
            assert!(guard.keeps(key, Some(at(0)), at(1300), false), "{key:?}");
        }
    }

    #[test]
    fn a_key_that_is_held_answers_nothing() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut guard = Guard::default();
        guard.sees(Some("one".into()), at(0));
        for ms in 1..50 {
            let before = Some(at(ms * 30 - 30));
            assert!(guard.keeps(b"\r", before, at(ms * 30), false));
        }
        assert!(!guard.keeps(b"\r", Some(at(1470)), at(2000), false));
        // The same words may be asked again.
        assert!(guard.keeps(b"\r", Some(at(2000)), at(2300), false));
    }

    #[test]
    fn what_refuses_or_stops_goes_through_and_ticks_follow_each_other() {
        let now = Instant::now();
        let mut guard = Guard::default();
        guard.sees(Some("one".into()), now);
        for key in [
            &b"\x1b"[..],
            b"\x03",
            b"\x1b[27u",
            b"\x1b[99;5u",
            b"\x1b[I",
            b"\x1b[<0;3;4M",
        ] {
            assert!(!guard.keeps(key, Some(now), now, false), "{key:?}");
        }
        let later = |ms| now + Duration::from_millis(ms);
        assert!(!guard.keeps(b"1", Some(now), later(600), true));
        assert!(!guard.keeps(b"2", Some(later(600)), later(700), true));
    }
}
