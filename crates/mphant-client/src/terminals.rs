//! The terminals a [`crate::Client`] shows, on whichever connection it has.
//! Each is attached again on every new connection, and drawn anew there.

use std::collections::HashMap;
use std::mem;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;

use futures_util::Sink;
use mphant_protocol::stream::GRANT;
use mphant_protocol::{Command, TerminalState, Viewport};
use tokio::sync::mpsc::UnboundedSender;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};

use crate::client::Ask;
use crate::outbox::Outbox;
use crate::replies::Refusal;

/// Where a terminal is shown. Called in order on a thread of the terminal's
/// own, so a call may block, and only this terminal waits: the hub is
/// given room for more output as [`output`](Self::output) returns, and
/// skips what it has no room for.
pub trait TerminalSink: Send + Sync + 'static {
    /// What the terminal shows next, for an emulator to interpret. After a
    /// lost connection, and wherever something was skipped, it starts with a
    /// full reset and draws everything anew.
    fn output(&self, bytes: Vec<u8>);
    /// The terminal's size, and who reads what is typed; the first call,
    /// and whenever it changes. An emulator takes the size before the output
    /// that follows.
    fn state(&self, state: TerminalState);
    /// The session ended, or `reason` says why it is not shown. The last
    /// call. A lost connection is no reason: the client attaches again.
    fn detached(&self, reason: Option<Refusal>);
}

/// A session's terminal, shown and typed into. Dropping it stops showing
/// it; the session goes on.
pub struct Terminal {
    key: u64,
    asks: UnboundedSender<Ask>,
    dropped: Arc<AtomicBool>,
}

impl Terminal {
    /// Types into the terminal. What is typed while there is no connection
    /// is lost: keys that arrive minutes late do harm. The hub gives the
    /// terminal this device's size.
    pub fn write(&self, bytes: Vec<u8>) {
        self.ask(What::Write(bytes));
    }

    /// The device shows the terminal in `viewport` now, or claims that size
    /// back from another device.
    pub fn resize(&self, viewport: Viewport) {
        self.ask(What::Resize(viewport));
    }

    /// Gives this device's size up: the terminal is shown at the size it
    /// has, until the next [`resize`](Self::resize).
    pub fn release(&self) {
        self.ask(What::Release);
    }

    fn ask(&self, what: What) {
        // Fails when the client is gone, and the terminal's end with it.
        let _ = self.asks.send(Ask::Terminal(self.key, what));
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        self.dropped.store(true, Ordering::Release);
        self.ask(What::Close);
    }
}

pub(crate) enum What {
    Open(Shown),
    Write(Vec<u8>),
    Resize(Viewport),
    Release,
    Close,
    /// The sink took this many bytes of a channel.
    Taken(u32, u32),
}

enum Event {
    Output { channel: u32, bytes: Vec<u8> },
    State(TerminalState),
    Detached(Option<Refusal>),
}

pub(crate) struct Shown {
    session: String,
    viewport: Option<Viewport>,
    /// The terminal has this device's size, as far as is known: no other
    /// device took it.
    ours: bool,
    /// The hub knows `viewport` on this connection.
    told: bool,
    /// What it is on this connection, and the request that attached it.
    attached: Option<(u32, u64)>,
    events: mpsc::Sender<Event>,
}

/// Starts showing `session`: the handle, and what the client's task is
/// asked for with it.
pub(crate) fn open(
    key: u64,
    session: String,
    viewport: Option<Viewport>,
    sink: Arc<dyn TerminalSink>,
    asks: UnboundedSender<Ask>,
) -> Terminal {
    let (events, heard) = mpsc::channel();
    let dropped = Arc::new(AtomicBool::new(false));
    thread::Builder::new()
        .name("mphant-terminal".into())
        .spawn({
            let (asks, dropped) = (asks.clone(), dropped.clone());
            move || deliver(key, &heard, &*sink, &asks, &dropped)
        })
        .expect("a thread for the terminal starts");
    let terminal = Terminal { key, asks, dropped };
    terminal.ask(What::Open(Shown {
        session,
        viewport,
        ours: true,
        told: false,
        attached: None,
        events,
    }));
    terminal
}

/// Hands a terminal's events to its sink, and grants the hub what the sink
/// took.
fn deliver(
    key: u64,
    events: &mpsc::Receiver<Event>,
    sink: &dyn TerminalSink,
    asks: &UnboundedSender<Ask>,
    dropped: &AtomicBool,
) {
    let (mut on, mut taken) = (0, 0);
    for event in events {
        if dropped.load(Ordering::Acquire) {
            return;
        }
        match event {
            Event::Output { channel, bytes } => {
                if channel != on {
                    (on, taken) = (channel, 0);
                }
                taken += bytes.len() as u32;
                sink.output(bytes);
                if taken >= GRANT {
                    let what = What::Taken(channel, mem::take(&mut taken));
                    let _ = asks.send(Ask::Terminal(key, what));
                }
            }
            Event::State(state) => sink.state(state),
            Event::Detached(reason) => sink.detached(reason),
        }
    }
}

/// A connection, as far as terminals need it.
pub(crate) struct Line<'a, S> {
    pub out: &'a mut Outbox<S>,
    /// The device may type and resize.
    pub control: bool,
    pub next_channel: &'a mut u32,
}

/// The next number for a channel. One is never used twice, so nothing that
/// belongs to an earlier connection is taken for a later one's.
pub(crate) fn number(next: &mut u32) -> u32 {
    let number = *next;
    *next = next.wrapping_add(1);
    number
}

#[derive(Default)]
pub(crate) struct Terminals(HashMap<u64, Shown>);

impl Terminals {
    /// Shows every terminal on a new connection.
    pub fn connected<S>(&mut self, line: &mut Line<'_, S>)
    where
        S: Sink<Message, Error = WsError> + Unpin,
    {
        for shown in self.0.values_mut() {
            shown.attach(line);
        }
    }

    pub fn disconnected(&mut self) {
        for shown in self.0.values_mut() {
            shown.attached = None;
        }
    }

    /// Does what a [`Terminal`] asks; `line` is none while there is no
    /// connection.
    pub fn ask<S>(&mut self, key: u64, what: What, line: Option<&mut Line<'_, S>>)
    where
        S: Sink<Message, Error = WsError> + Unpin,
    {
        if let What::Open(mut shown) = what {
            if let Some(line) = line {
                shown.attach(line);
            }
            self.0.insert(key, shown);
            return;
        }
        let Some(shown) = self.0.get_mut(&key) else {
            return;
        };
        let line = line.zip(shown.attached.map(|(channel, _)| channel));
        match what {
            What::Open(_) => unreachable!("opened above"),
            What::Write(bytes) => {
                if let Some((line, channel)) = line
                    && line.control
                {
                    if !shown.told {
                        shown.resize(channel, line);
                    }
                    line.out.typed(channel, &bytes);
                }
            }
            What::Resize(viewport) => {
                shown.viewport = Some(viewport);
                shown.ours = true;
                if let Some((line, channel)) = line
                    && line.control
                {
                    shown.resize(channel, line);
                }
            }
            What::Release => {
                shown.viewport = None;
                if let Some((line, channel)) = line
                    && mem::take(&mut shown.told)
                {
                    line.out.request(Command::Detach { channel });
                    shown.attach(line);
                }
            }
            What::Close => {
                if let Some((line, channel)) = line {
                    line.out.request(Command::Detach { channel });
                }
                self.0.remove(&key);
            }
            What::Taken(of, bytes) => {
                if let Some((line, channel)) = line
                    && channel == of
                {
                    line.out.credit(channel, bytes);
                }
            }
        }
    }

    /// Passes a channel's output on; false when no terminal has it.
    pub fn output(&mut self, channel: u32, bytes: Vec<u8>) {
        if let Some((_, shown)) = self.on(channel) {
            let _ = shown.events.send(Event::Output { channel, bytes });
        }
    }

    pub fn state(&mut self, channel: u32, state: TerminalState) {
        if let Some((_, shown)) = self.on(channel) {
            shown.ours = shown
                .viewport
                .is_some_and(|v| (v.cols, v.rows) == (state.cols, state.rows));
            let _ = shown.events.send(Event::State(state));
        }
    }

    pub fn detached(&mut self, channel: u32, reason: Option<String>) {
        if let Some((&key, _)) = self.on(channel) {
            self.end(key, reason.map(Into::into));
        }
    }

    /// The hub refused the request `id`: a terminal it was to show is not
    /// shown.
    pub fn refused(&mut self, id: u64, refusal: Refusal) {
        let key = self.0.iter().find_map(|(&key, shown)| {
            (shown.attached.is_some_and(|(_, request)| request == id)).then_some(key)
        });
        if let Some(key) = key {
            self.end(key, Some(refusal));
        }
    }

    fn end(&mut self, key: u64, reason: Option<Refusal>) {
        if let Some(shown) = self.0.remove(&key) {
            let _ = shown.events.send(Event::Detached(reason));
        }
    }

    fn on(&mut self, channel: u32) -> Option<(&u64, &mut Shown)> {
        self.0
            .iter_mut()
            .find(|(_, shown)| shown.attached.is_some_and(|(on, _)| on == channel))
    }
}

impl Shown {
    /// Asks for the terminal on this connection: with this device's size,
    /// unless another device took it since. Coming back to a connection is
    /// no reason to take it from there; typing is.
    fn attach<S>(&mut self, line: &mut Line<'_, S>)
    where
        S: Sink<Message, Error = WsError> + Unpin,
    {
        let channel = number(line.next_channel);
        let viewport = self.viewport.filter(|_| line.control && self.ours);
        self.told = viewport.is_some();
        let id = line.out.request(Command::Attach {
            session: self.session.clone(),
            channel,
            viewport,
        });
        self.attached = Some((channel, id));
    }

    fn resize<S>(&mut self, channel: u32, line: &mut Line<'_, S>)
    where
        S: Sink<Message, Error = WsError> + Unpin,
    {
        if let Some(viewport) = self.viewport {
            self.told = true;
            line.out.request(Command::Resize { channel, viewport });
        }
    }
}
