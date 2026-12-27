//! All of what an agent asks to do, read from its own screen.
//!
//! For a moment the terminal has so many rows that a long command fits, and
//! where that is not enough the hub presses the key with which the agent shows
//! more. The devices see nothing of it: they are sent what is printed only once
//! all is as it was, and what is typed meanwhile puts an end to it.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::Result;
use mphant_term::{Host, Size};
use tokio::sync::Notify;
use tokio::time::sleep;

use super::commands::{Reading, let_go};
use super::live::Live;
use super::meant::To;
use super::{SCROLLBACK, Terminal, Terminals};
use crate::question::{self, Asked, More};

/// The size the terminal has meanwhile, at least.
const TALL: Size = Size {
    cols: 200,
    rows: 500,
};
/// How long an agent may take to draw all of it, and to answer a key.
const DRAWS: Duration = Duration::from_millis(1500);
/// How long it may take to draw itself as it was.
const RETURNS: Duration = Duration::from_secs(1);
/// How long what is read has to stay the same, as half a drawing may look whole,
/// and how often it is read.
const STAYS: Duration = Duration::from_millis(60);
const PAUSE: Duration = Duration::from_millis(15);

impl Terminals {
    /// Has the agent in `terminal` show all of what it asks about, and keeps
    /// that for the question.
    pub(super) async fn unfold(&self, terminal: &Arc<Terminal>) -> Result<()> {
        let host = self.host()?;
        let _turn = terminal.submitting.lock().await;
        let interrupted = Arc::new(Notify::new());
        let (before, number, more, to) = {
            let mut live = terminal.live();
            let Some((before, number)) = live.may_unfold() else {
                return Ok(());
            };
            let to = live.addressed(None)?;
            let size = live.screen.size();
            live.reading = Some(Reading {
                before: live.field.clone(),
                held: VecDeque::new(),
                interrupted: interrupted.clone(),
            });
            live.unfolded = Some(size);
            let tall = Size {
                cols: size.cols.max(TALL.cols),
                rows: size.rows.max(TALL.rows),
            };
            live.screen.resize(tall);
            host.resize(terminal.id, tall);
            (before, number, question::more(live.agent_name()), to)
        };
        let reader = Reader {
            host: &host,
            terminal,
            to,
            more,
            pressed: AtomicBool::new(false),
        };
        let whole = tokio::select! {
            whole = reader.read(&before) => whole,
            () = interrupted.notified() => None,
        };
        let same = reader.leave(&before).await;
        if let Some(whole) = whole.filter(|_| same) {
            terminal.live().questions.unfolded(number, whole);
        }
        let_go(&host, terminal).await;
        // What the devices see is the screen again.
        let _ = self.0.look.send(terminal.id);
        Ok(())
    }
}

struct Reader<'a> {
    host: &'a Host,
    terminal: &'a Terminal,
    to: To,
    more: Option<More>,
    pressed: AtomicBool,
}

impl Reader<'_> {
    /// What `read` makes of the terminal once that stays the same.
    async fn steady<T: PartialEq>(
        &self,
        limit: Duration,
        read: impl Fn(&Live) -> Option<T>,
    ) -> Option<T> {
        let begun = Instant::now();
        let mut last: Option<(T, Instant)> = None;
        while begun.elapsed() < limit {
            sleep(PAUSE).await;
            let live = self.terminal.live();
            let now = read(&live).filter(|_| !live.screen.updating());
            drop(live);
            last = match (now, last) {
                (Some(now), Some((then, at))) if now == then => {
                    if at.elapsed() >= STAYS {
                        return Some(now);
                    }
                    Some((then, at))
                }
                (Some(now), _) => Some((now, Instant::now())),
                (None, _) => None,
            };
        }
        None
    }

    fn press(&self, name: &str) {
        let key = self.terminal.key(name);
        let live = self.terminal.live();
        if live.reaches(&self.to).is_ok() {
            self.host.write(self.terminal.id, key);
        }
    }

    async fn read(&self, before: &Asked) -> Option<Asked> {
        let resized = Instant::now();
        let whole = |live: &Live| live.asked_whole(before);
        let Some(more) = &self.more else {
            return self.steady(DRAWS, whole).await;
        };
        // Its new drawing may show all of it already, or that there is a key.
        let drawn = |live: &Live| {
            let drawn = live.last_printed().is_some_and(|at| at > resized);
            let is_whole = whole(live).is_some();
            (is_whole || drawn && live.shows_hint(more.shut)).then_some(is_whole)
        };
        if !self.steady(DRAWS, drawn).await? {
            self.pressed.store(true, Ordering::Relaxed);
            self.press(more.key);
        }
        // Open, it may show no more than another part.
        let opened = |live: &Live| {
            let whole = whole(live);
            (whole.is_some() || live.shows_hint(more.open)).then_some(whole)
        };
        self.steady(DRAWS, opened).await?
    }

    /// Puts everything back. Returns whether the question stands there as it was
    /// `before`.
    async fn leave(&self, before: &Asked) -> bool {
        if let Some(more) = self
            .more
            .as_ref()
            .filter(|_| self.pressed.load(Ordering::Relaxed))
        {
            // Pressed when nothing is open, the key would open it, or say no.
            let hint = |hint: &'static str| move |live: &Live| live.shows_hint(hint).then_some(());
            if self.steady(DRAWS, hint(more.open)).await.is_some() {
                self.press(more.back);
                self.steady(RETURNS, hint(more.shut)).await;
            }
        }
        let resized = {
            let mut live = self.terminal.live();
            // A device may have given it another size meanwhile.
            let size = live.unfolded.filter(|size| *size != live.screen.size());
            if let Some(size) = size {
                live.screen.resize(size);
                self.host.resize(self.terminal.id, size);
            }
            size.is_some()
        };
        let same = |live: &Live| live.asked().filter(|now| now == before);
        let same = self.steady(RETURNS, same).await.is_some();
        let mut live = self.terminal.live();
        live.unfolded = None;
        live.checkpoint_due |= resized;
        live.healing.resized();
        for window in &live.windows {
            window.state(live.shown.clone());
            window.draw(live.screen.redraw(SCROLLBACK));
        }
        same
    }
}
