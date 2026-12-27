//! What waits to be sent to one device that shows a terminal.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::task::{Context, Poll, Waker};

use mphant_protocol::TerminalState;
use mphant_protocol::stream::{MAX_DATA, WINDOW};

use super::Shown;

/// The room a device must have given before a terminal it fell behind on is
/// drawn anew for it. Less, and one that prints without end would be drawn
/// again and again.
const ROOM: u64 = WINDOW as u64 / 2;

/// Output kept for a device that has no room for it, beyond a drawing of
/// the whole terminal that is on its way.
const KEPT: usize = WINDOW as usize;

/// A device's queue. The terminal fills it and never waits for the device;
/// a device that falls behind misses output and gets a new drawing instead.
#[derive(Default)]
pub(super) struct Window {
    queue: Mutex<Queue>,
}

#[derive(Default)]
struct Queue {
    /// The latest state, if the device did not hear it yet.
    state: Option<TerminalState>,
    /// Output in pieces, each with how much of it was sent.
    data: VecDeque<(Vec<u8>, usize)>,
    /// Bytes in `data` that were not.
    waiting: usize,
    /// How many of them, at the front, draw the whole terminal. They are
    /// all sent, or the device would be left with half a screen.
    drawing: usize,
    /// Bytes the device has room for.
    credit: u64,
    /// Output was left out since: the terminal must be drawn anew.
    behind: bool,
    /// It was just opened and hears nothing before its first drawing.
    waits: bool,
    ended: Option<Option<String>>,
    /// Wakes the connection that found nothing here.
    asks: Option<Waker>,
}

/// What [`Window::take`] found.
pub(super) enum Taken {
    Shown(Shown),
    /// The terminal must be drawn anew ([`Window::draw`]).
    Draw,
}

impl Window {
    pub fn new() -> Self {
        let window = Self::default();
        window.lock().credit = WINDOW.into();
        window
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Queue> {
        self.queue.lock().expect("window lock")
    }

    /// The terminal is drawn for the first time in a moment, when it has the
    /// size of this device.
    pub fn wait_for_drawing(&self) {
        self.lock().waits = true;
    }

    pub fn state(&self, state: TerminalState) {
        let mut queue = self.lock();
        queue.state = Some(state);
        queue.changed();
    }

    /// Output that follows what was queued so far.
    pub fn output(&self, bytes: &[u8]) {
        let mut queue = self.lock();
        if queue.behind || queue.waits || bytes.is_empty() {
            return;
        }
        if queue.waiting - queue.drawing + bytes.len() > KEPT {
            queue.fall_behind();
            return;
        }
        queue.push(bytes);
        queue.changed();
    }

    /// The whole terminal as it is now, in place of all that was queued.
    pub fn draw(&self, drawing: Vec<u8>) {
        let mut queue = self.lock();
        queue.data.clear();
        queue.waiting = drawing.len();
        queue.drawing = drawing.len();
        queue.data.push_back((drawing, 0));
        queue.behind = false;
        queue.waits = false;
        queue.changed();
    }

    /// Whether its first drawing, or a new one, is still on its way.
    pub fn undrawn(&self) -> bool {
        let queue = self.lock();
        queue.waits || queue.drawing > 0
    }

    pub fn end(&self, reason: Option<String>) {
        let mut queue = self.lock();
        queue.ended.get_or_insert(reason);
        queue.changed();
    }

    pub fn credit(&self, bytes: u32) {
        let mut queue = self.lock();
        queue.credit += u64::from(bytes);
        queue.changed();
    }

    /// The next thing for the device. The one connection that asks is woken
    /// once there may be something.
    pub fn take(&self, cx: &mut Context<'_>) -> Poll<Taken> {
        let mut queue = self.lock();
        let taken = queue.take();
        if taken.is_none() {
            queue.asks = Some(cx.waker().clone());
        }
        taken.map_or(Poll::Pending, Poll::Ready)
    }
}

impl Queue {
    fn changed(&mut self) {
        if let Some(asks) = self.asks.take() {
            asks.wake();
        }
    }

    fn take(&mut self) -> Option<Taken> {
        if self.waits && self.ended.is_none() {
            return None;
        }
        if let Some(state) = self.state.take() {
            return Some(Taken::Shown(Shown::State(state)));
        }
        if let Some(bytes) = self.pop() {
            return Some(Taken::Shown(Shown::Data(bytes)));
        }
        if let Some(reason) = &self.ended {
            return Some(Taken::Shown(Shown::Ended(reason.clone())));
        }
        let draws = self.behind && self.data.is_empty() && self.credit >= ROOM;
        draws.then_some(Taken::Draw)
    }

    fn push(&mut self, bytes: &[u8]) {
        self.waiting += bytes.len();
        match self.data.back_mut() {
            // Many small pieces go as one message.
            Some((last, _))
                if self.waiting > self.drawing + bytes.len()
                    && last.len() + bytes.len() <= MAX_DATA =>
            {
                last.extend_from_slice(bytes);
            }
            _ => self.data.push_back((bytes.to_vec(), 0)),
        }
    }

    /// Leaves out what is queued behind a drawing on its way.
    fn fall_behind(&mut self) {
        self.behind = true;
        // The drawing is one piece, and what follows it others.
        self.data.truncate(usize::from(self.drawing > 0));
        self.waiting = self.drawing;
    }

    /// The next bytes, as many as one message holds and the device has room
    /// for.
    fn pop(&mut self) -> Option<Vec<u8>> {
        let (first, sent) = self.data.front_mut()?;
        let room = usize::try_from(self.credit).unwrap_or(usize::MAX);
        let len = (first.len() - *sent).min(MAX_DATA).min(room);
        if len == 0 {
            return None;
        }
        let bytes = if len == first.len() {
            self.data.pop_front()?.0
        } else {
            // What is left of a long drawing stays where it is.
            let bytes = first[*sent..*sent + len].to_vec();
            *sent += len;
            if *sent == first.len() {
                self.data.pop_front();
            }
            bytes
        };
        self.waiting -= len;
        self.drawing = self.drawing.saturating_sub(len);
        self.credit -= len as u64;
        Some(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn take(window: &Window) -> Option<Taken> {
        match window.take(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(taken) => Some(taken),
            Poll::Pending => None,
        }
    }

    fn data(window: &Window) -> Option<Vec<u8>> {
        match take(window) {
            Some(Taken::Shown(Shown::Data(bytes))) => Some(bytes),
            _ => None,
        }
    }

    fn all(window: &Window) -> Vec<u8> {
        let mut all = Vec::new();
        while let Some(bytes) = data(window) {
            assert!(bytes.len() <= MAX_DATA);
            all.extend(bytes);
        }
        all
    }

    #[test]
    fn output_follows_the_drawing_in_order_and_within_the_credit() {
        let window = Window::new();
        let drawing: Vec<u8> = (0..300 * 1024_u32).map(|n| (n % 251) as u8).collect();
        window.draw(drawing.clone());
        window.output(b"one ");
        window.output(b"two");
        window.state(TerminalState::default());
        assert!(matches!(take(&window), Some(Taken::Shown(Shown::State(_)))));
        let mut shown = all(&window);
        assert_eq!(shown.len(), WINDOW as usize);
        assert!(take(&window).is_none());
        // Up to the middle of what follows it, to which more comes.
        window.credit(300 * 1024 - WINDOW + 5);
        shown.extend(all(&window));
        window.output(b" three");
        window.credit(64 * 1024);
        shown.extend(all(&window));
        assert!(shown == [&drawing[..], b"one two three"].concat());
    }

    #[test]
    fn a_device_that_falls_behind_gets_the_whole_drawing_then_a_new_one() {
        let window = Window::new();
        window.draw(vec![b'd'; WINDOW as usize + 1000]);
        for _ in 0..20 {
            window.output(&[b'x'; 32 * 1024]);
        }
        assert_eq!(all(&window), vec![b'd'; WINDOW as usize]);
        window.credit(64 * 1024);
        assert_eq!(all(&window), vec![b'd'; 1000]);
        // It is not drawn anew until there is room for more than a bit.
        assert!(take(&window).is_none());
        window.output(b"lost");
        window.credit(ROOM as u32);
        assert!(matches!(take(&window), Some(Taken::Draw)));
        window.draw(b"new".to_vec());
        window.output(b" and more");
        assert_eq!(all(&window), b"new and more");
        window.end(None);
        assert!(matches!(
            take(&window),
            Some(Taken::Shown(Shown::Ended(None)))
        ));
    }
}
