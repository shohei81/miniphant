//! How much of pages and files is under way to a device at once. On a slow line
//! what was sent and did not arrive yet stands in front of every key that a
//! terminal echoes, so there is to be just enough of it to keep the line busy.
//!
//! The hub sends a ping behind what it sends, and the device's answer tells what
//! arrived by then and how long that took. What it takes longer than the line
//! ever did is what stands in the way.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// The least that is under way, and the most.
const LEAST: u64 = 64 * 1024;
const MOST: u64 = 8 * 1024 * 1024;
const FIRST: u64 = 256 * 1024;
/// A ping goes behind this much.
const STEP: u64 = 16 * 1024;
/// How long it may stand in the way.
const DELAY: Duration = Duration::from_millis(80);
/// How long the shortest time counts: a device goes from one network to another.
const LASTS: Duration = Duration::from_secs(30);

pub(crate) struct Pace {
    /// In bytes, since the connection began.
    sent: u64,
    arrived: u64,
    /// How much may be under way.
    room: u64,
    /// The pings without an answer: how much was sent before each, and when.
    pings: VecDeque<(u64, Instant)>,
    pinged: u64,
    /// The shortest time to an answer, and when it was heard.
    line: Option<(Duration, Instant)>,
    /// When the room was last made smaller.
    cut: Option<Instant>,
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            sent: 0,
            arrived: 0,
            room: FIRST,
            pings: VecDeque::new(),
            pinged: 0,
            line: None,
            cut: None,
        }
    }
}

impl Pace {
    /// Whether more of a page or a file may go now.
    pub(crate) fn has_room(&self) -> bool {
        self.sent - self.arrived < self.room
    }

    pub(crate) fn sends(&mut self, bytes: usize) {
        self.sent += bytes as u64;
    }

    /// What a ping has to say that is due now.
    pub(crate) fn ping(&mut self, now: Instant) -> Option<[u8; 8]> {
        if self.sent - self.pinged < STEP {
            return None;
        }
        self.pinged = self.sent;
        self.pings.push_back((self.sent, now));
        Some(self.sent.to_be_bytes())
    }

    /// The device answered a ping.
    pub(crate) fn pong(&mut self, said: &[u8], now: Instant) {
        let Ok(said) = said.try_into().map(u64::from_be_bytes) else {
            return;
        };
        let Some(at) = self.pings.iter().position(|(sent, _)| *sent == said) else {
            return;
        };
        let (_, since) = self.pings[at];
        self.pings.drain(..=at);
        let took = now - since;
        let line = match self.line {
            Some((line, heard)) if line <= took && now - heard < LASTS => line,
            _ => {
                self.line = Some((took, now));
                took
            }
        };
        // More than one piece short of it, the room is not what holds it up.
        let is_full = self.sent - self.arrived + 2 * STEP >= self.room;
        let came = said - self.arrived;
        self.arrived = said;
        if took > line + DELAY {
            // Once for what was sent before it could show.
            if self.cut.is_none_or(|cut| since > cut) {
                let part = (line + DELAY / 2).as_secs_f64() / took.as_secs_f64();
                self.room = ((self.room as f64 * part) as u64).max(LEAST);
                self.cut = Some(now);
            }
        } else if is_full && took < line + DELAY / 2 {
            self.room = (self.room + came).min(MOST);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sends as much as may go for ten seconds, over a line that takes so many
    /// bytes a second and answers after `line`. Returns how long the last bytes
    /// waited behind others, and how many arrived in the last five seconds.
    fn over(rate: f64, line: Duration) -> (Duration, u64) {
        const PIECE: usize = 32 * 1024;
        let begin = Instant::now();
        let mut pace = Pace::default();
        let mut now = begin;
        // When the line has taken all it was given.
        let mut free = begin;
        let mut answers = VecDeque::new();
        let (mut waited, mut arrived) = (Duration::ZERO, 0);
        while now < begin + Duration::from_secs(10) {
            while pace.has_room() {
                waited = free.max(now) - now;
                free = free.max(now) + Duration::from_secs_f64(PIECE as f64 / rate);
                pace.sends(PIECE);
                if now > begin + Duration::from_secs(5) {
                    arrived += PIECE as u64;
                }
                if let Some(ping) = pace.ping(now) {
                    answers.push_back((free + line, ping));
                }
            }
            let (at, ping) = answers.pop_front().expect("nothing goes on");
            now = at;
            pace.pong(&ping, now);
        }
        (waited, arrived / 5)
    }

    #[test]
    fn a_line_is_kept_busy_and_a_key_waits_little() {
        for (rate, line) in [(1.25e6, 80), (4e6, 30), (40e6, 80), (125e6, 1)] {
            let (waited, arrived) = over(rate, Duration::from_millis(line));
            assert!(waited < Duration::from_millis(120), "{rate}: {waited:?}");
            assert!(arrived as f64 > rate * 0.7, "{rate}: {arrived} a second");
        }
    }

    #[test]
    fn an_answer_to_nothing_changes_nothing() {
        let mut pace = Pace::default();
        pace.pong(b"", Instant::now());
        pace.pong(&7u64.to_be_bytes(), Instant::now());
        pace.sends(10);
        assert_eq!(pace.ping(Instant::now()), None);
        assert!(pace.has_room());
    }
}
