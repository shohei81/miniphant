//! The size a terminal has, and what is done when its program's drawing and
//! the hub's screen no longer agree.
//!
//! An app asks for several sizes in a row while it lays itself out or its
//! window is dragged. A program that draws only what changed can miss two
//! changes that cancel out, while a screen that went along lost rows: so a
//! size counts once it stands still ([`Settling`]). A drawing that is broken
//! all the same is asked for anew ([`Healing`]).

use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use mphant_term::{Host, Size};

use super::live::Live;
use super::meant::{To, Typed};
use super::window::Window;
use super::{SCROLLBACK, Terminals};
use crate::typing::Field;

/// How long a size has to stand still, and how long one that does not is
/// waited for.
pub(super) const STILL: Duration = Duration::from_millis(25);
pub(super) const MOVES: Duration = Duration::from_millis(60);

/// How long an agent's text field cannot be read, with nothing printed,
/// before its program is asked to draw itself anew.
const LOST: Duration = Duration::from_millis(700);
/// How long it is waited for while the program goes on printing.
const PRINTS: Duration = Duration::from_secs(3);
/// How long the program has the smaller size when it prints nothing.
const SMALLER: Duration = Duration::from_millis(120);
/// How long the drawing it then makes may take, and may pause.
const DRAWS: Duration = Duration::from_secs(1);
const DRAWN: Duration = Duration::from_millis(300);
/// How often it is asked at most.
const AGAIN: Duration = Duration::from_secs(10);

/// A size that devices gave the terminal and its program was not told yet.
pub(super) struct Settling {
    to: Size,
    first: Instant,
    last: Instant,
    /// What was typed meanwhile, for the program at its new size.
    typed: Vec<Typed>,
    /// The devices that asked, whose emulators went along.
    asked: Vec<Weak<Window>>,
    /// Something was printed meanwhile, for the size before.
    pub printed: bool,
}

impl Settling {
    fn new(to: Size, now: Instant) -> Self {
        Self {
            to,
            first: now,
            last: now,
            typed: Vec::new(),
            asked: Vec::new(),
            printed: false,
        }
    }

    pub fn due(&self) -> Instant {
        (self.last + STILL).min(self.first + MOVES)
    }

    fn asks(&mut self, to: Size, window: &Arc<Window>, now: Instant) {
        if self.to != to {
            self.to = to;
            self.last = now;
        }
        if !self.has_asked(window) {
            self.asked.push(Arc::downgrade(window));
        }
    }

    fn has_asked(&self, window: &Arc<Window>) -> bool {
        self.asked
            .iter()
            .any(|asked| std::ptr::eq(asked.as_ptr(), Arc::as_ptr(window)))
    }
}

impl Live {
    /// The device `window` wants the terminal at `size`. Returns whether that
    /// waits until it stands still.
    pub fn asks_size(&mut self, size: Size, window: &Arc<Window>, now: Instant) -> bool {
        if self.settling.is_none() && size == self.screen.size() {
            return false;
        }
        self.settling
            .get_or_insert_with(|| Settling::new(size, now))
            .asks(size, window, now);
        true
    }

    /// Writes to the program, after a size that is on its way to it.
    pub fn send(&mut self, host: &Host, id: u64, bytes: Vec<u8>, to: Option<&To>) {
        match &mut self.settling {
            Some(settling) => settling.typed.push(Typed {
                bytes,
                to: to.cloned(),
            }),
            None => host.write(id, bytes),
        }
    }
}

impl Terminals {
    /// Gives the terminal the size that was asked for once that stands
    /// still. Returns how long that is still to come.
    pub(super) fn settle(
        &self,
        host: &Host,
        id: u64,
        live: &mut Live,
        now: Instant,
    ) -> Option<Duration> {
        let left = live.settling.as_ref()?.due().saturating_duration_since(now);
        if !left.is_zero() {
            return Some(left);
        }
        let settled = live.settling.take()?;
        let changes = settled.to != live.screen.size();
        if changes {
            live.interrupt_reading();
            live.unfolded = None;
            live.screen.resize(settled.to);
            host.resize(id, settled.to);
            live.healing.resized();
            live.checkpoint_due = true;
        }
        live.shown = live.state();
        let owner = live.owner.as_ref().and_then(Weak::upgrade);
        let still = now.duration_since(settled.last) >= STILL;
        for window in &live.windows {
            // The device that has the size gave it to its emulator already,
            // which shows what an emulator makes of that by itself: enough
            // unless it went there and back, was sent what was printed for
            // the other size, or has nothing to go on from.
            let owns = owner.as_ref().is_some_and(|own| Arc::ptr_eq(own, window));
            let draws = match changes {
                true => !owns || window.undrawn() || still && settled.printed,
                false => settled.has_asked(window),
            };
            if changes || draws {
                window.state(live.shown.clone());
            }
            if draws {
                window.draw(live.screen.redraw(SCROLLBACK));
            }
        }
        for Typed { bytes, to } in settled.typed {
            if to.is_none_or(|to| live.reaches(&to).is_ok()) {
                host.write(id, bytes);
            }
        }
        None
    }
}

/// Has a program whose text field got lost draw itself anew, once.
#[derive(Default)]
pub(super) struct Healing {
    /// The field as it was, which is what devices go on hearing of.
    pub before: Field,
    /// Since when it cannot be read.
    lost: Option<Instant>,
    stage: Stage,
    /// When it was last tried, and the screen that came of it.
    tried: Option<Instant>,
    left: Vec<String>,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Stage {
    #[default]
    Whole,
    /// The program has a row less.
    Smaller(Instant),
    /// It has its size again.
    Back(Instant),
}

/// What is to be done about a lost field.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Heals {
    /// Devices are not told yet that it is lost.
    pub holds: bool,
    /// The program is given this size. The hub's screen keeps its own.
    pub size: Option<Size>,
    /// When to look again although nothing is printed.
    pub again: Option<Duration>,
}

impl Healing {
    /// The terminal has another size, which has the program draw anew.
    pub fn resized(&mut self) {
        self.lost = None;
        self.stage = Stage::Whole;
    }

    /// Another agent, or none, has the terminal.
    pub fn forget(&mut self) {
        self.before = Field::default();
        self.lost = None;
        self.left.clear();
    }

    /// The terminal has `size` and shows `rows`, and last printed at
    /// `printed`. `lost`: its agent's field should be there and is not.
    pub fn see(
        &mut self,
        lost: bool,
        size: Size,
        rows: &[String],
        printed: Option<Instant>,
        now: Instant,
    ) -> Heals {
        let since = |at: Instant| now.saturating_duration_since(at);
        let quiet = |from: Instant| since(printed.map_or(from, |at| at.max(from)));
        if let Stage::Smaller(at) = self.stage {
            let answered = printed.is_some_and(|printed| printed > at);
            if !answered && since(at) < SMALLER {
                return Heals {
                    holds: lost,
                    again: Some(SMALLER - since(at)),
                    ..Heals::default()
                };
            }
            self.stage = Stage::Back(now);
            return Heals {
                holds: lost,
                size: Some(size),
                again: Some(DRAWN),
            };
        }
        if !lost {
            self.lost = None;
            self.stage = Stage::Whole;
            return Heals::default();
        }
        let first = *self.lost.get_or_insert(now);
        if let Stage::Back(at) = self.stage {
            if since(at) < DRAWS && quiet(at) < DRAWN {
                return Heals {
                    holds: true,
                    again: Some(DRAWN - quiet(at)),
                    ..Heals::default()
                };
            }
            self.stage = Stage::Whole;
            self.left = rows.to_vec();
            return Heals::default();
        }
        let tried = self.left == rows || self.tried.is_some_and(|at| since(at) < AGAIN);
        if tried || size.rows < 3 {
            return Heals::default();
        }
        if quiet(first) < LOST {
            return Heals {
                holds: since(first) < PRINTS,
                again: Some(LOST - quiet(first)),
                ..Heals::default()
            };
        }
        self.stage = Stage::Smaller(now);
        self.tried = Some(now);
        Heals {
            holds: true,
            size: Some(Size {
                rows: size.rows - 1,
                ..size
            }),
            again: Some(SMALLER),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: Size = Size { cols: 84, rows: 42 };

    fn rows(text: &str) -> Vec<String> {
        vec![text.to_owned()]
    }

    #[test]
    fn a_size_counts_once_it_stands_still_or_after_a_while() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let window = Arc::new(Window::new());
        let mut settling = Settling::new(SIZE, at(0));
        assert_eq!(settling.due(), at(25));
        // A window that is dragged.
        for step in 1..=5 {
            let to = Size {
                cols: SIZE.cols + step,
                ..SIZE
            };
            settling.asks(to, &window, at(10 * u64::from(step)));
        }
        assert_eq!(settling.due(), at(60));
        assert_eq!(settling.to.cols, 89);
        let mut settling = Settling::new(SIZE, at(0));
        settling.asks(SIZE, &window, at(20));
        assert_eq!(settling.due(), at(25), "it is the same one");
    }

    #[test]
    fn a_lost_field_has_the_program_draw_anew_once() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut healing = Healing::default();
        let broken = rows("half");
        let mut see = |lost, rows: &[String], printed: u64, now: u64| {
            healing.see(lost, SIZE, rows, Some(at(printed)), at(now))
        };
        assert_eq!(see(false, &broken, 0, 0), Heals::default());
        // It prints now and then: that may be the field on its way.
        assert!(see(true, &broken, 1000, 1000).holds);
        assert_eq!(see(true, &broken, 1500, 1800).size, None);
        let asked = see(true, &broken, 1500, 2200);
        assert_eq!(asked.size.unwrap().rows, 41);
        assert!(asked.holds);
        // Its first output, or a moment without any, brings the size back.
        assert_eq!(see(true, &broken, 1500, 2250).size, None);
        let back = see(true, &broken, 2260, 2270);
        assert_eq!((back.size, back.holds), (Some(SIZE), true));
        assert!(see(true, &broken, 2300, 2400).holds);
        // It did not help: now it is told, and not tried again.
        assert_eq!(see(true, &broken, 2300, 2700), Heals::default());
        assert_eq!(see(true, &broken, 2300, 20_000), Heals::default());
        // Another screen is tried, but not at once.
        let other = rows("other");
        assert_eq!(see(true, &other, 3000, 4000), Heals::default());
        assert!(see(true, &other, 3000, 20_000).size.is_some());
        assert_eq!(see(true, &other, 3000, 20_120).size, Some(SIZE));
        assert_eq!(see(false, &other, 20_130, 20_140), Heals::default());
    }

    #[test]
    fn a_program_that_is_left_alone_gets_its_size_back_all_the_same() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut healing = Healing::default();
        healing.see(true, SIZE, &rows("x"), None, at(0));
        let smaller = healing.see(true, SIZE, &rows("x"), None, at(700));
        assert!(smaller.size.is_some());
        // The agent ended meanwhile.
        let back = healing.see(false, SIZE, &rows("$"), Some(at(710)), at(720));
        assert_eq!((back.size, back.holds), (Some(SIZE), false));
    }
}
