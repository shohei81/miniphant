//! Connections to programs on the hub's machine ([`Command::Connect`]), each a
//! stream like one of TCP. Its other end is the client's background task, which
//! has the connection to the hub.
//!
//! [`Command::Connect`]: mphant_protocol::Command::Connect

use std::collections::{HashMap, VecDeque};
use std::future::poll_fn;
use std::io::{self, ErrorKind};
use std::mem;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll, Waker};

use bytes::{Buf, Bytes};
use futures_util::Sink;
use mphant_protocol::stream::{Frame, GRANT, MAX_DATA, WINDOW};
use mphant_protocol::{Command, ServerMessage, Why};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};

use crate::client::Ask;
use crate::outbox::Outbox;
use crate::replies::Refusal;

/// The first hub that has them.
pub(crate) const SINCE: u32 = 24;

/// What both ends see of one.
struct Pipe(Mutex<State>);

struct State {
    /// What came from the hub and was not read yet.
    arrived: VecDeque<Bytes>,
    /// The hub answered that it is open.
    open: bool,
    /// The program sends no more.
    ended: bool,
    /// Why nothing goes either way any more.
    broken: Option<Refusal>,
    /// What the hub has room for.
    credit: u64,
    reader: Option<Waker>,
    writer: Option<Waker>,
}

impl Pipe {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().expect("pipe lock")
    }

    /// Changes something, for whoever waits to see.
    fn change(&self, change: impl FnOnce(&mut State)) {
        let wakers = {
            let mut state = self.state();
            change(&mut state);
            [state.reader.take(), state.writer.take()]
        };
        for waker in wakers.into_iter().flatten() {
            waker.wake();
        }
    }
}

/// The background task's end. Without it the stream is broken.
pub(crate) struct Far(Arc<Pipe>);

impl Far {
    fn fail(self, why: Refusal) {
        self.0.change(|state| state.broken = Some(why));
    }
}

impl Drop for Far {
    fn drop(&mut self) {
        self.0.change(|state| {
            let lost = || "the connection to the machine broke off".into();
            state.broken.get_or_insert_with(lost);
        });
    }
}

/// What a stream asks of the background task, by its channel.
pub(crate) enum Does {
    Opens {
        port: u16,
        far: Far,
    },
    /// The whole message.
    Sends(Vec<u8>),
    Ends,
    /// It read so much.
    Took(u32),
    /// Nobody has it any more.
    Closes,
}

/// A connection to a program on the hub's machine. Dropped, it is closed.
pub struct Tunnel {
    channel: u32,
    pipe: Arc<Pipe>,
    asks: mpsc::UnboundedSender<Ask>,
    /// What was read since the hub was last given room.
    ungranted: u32,
    ended: bool,
}

/// Opens one to `port` on `channel`, which no other had. It takes bytes at once;
/// whether it leads anywhere [`Tunnel::opened`] tells.
pub(crate) fn open(port: u16, channel: u32, asks: mpsc::UnboundedSender<Ask>) -> Tunnel {
    let pipe = Arc::new(Pipe(Mutex::new(State {
        arrived: VecDeque::new(),
        open: false,
        ended: false,
        broken: None,
        credit: WINDOW.into(),
        reader: None,
        writer: None,
    })));
    let far = Far(pipe.clone());
    let _ = asks.send(Ask::Tunnel(channel, Does::Opens { port, far }));
    Tunnel {
        channel,
        pipe,
        asks,
        ungranted: 0,
        ended: false,
    }
}

impl Tunnel {
    /// Waits until the program took the connection, or says why it did not.
    pub async fn opened(&mut self) -> Result<(), Refusal> {
        poll_fn(|cx| {
            let mut state = self.pipe.state();
            if state.open {
                return Poll::Ready(Ok(()));
            }
            if let Some(why) = &state.broken {
                return Poll::Ready(Err(why.clone()));
            }
            state.reader = Some(cx.waker().clone());
            Poll::Pending
        })
        .await
    }

    /// Why it broke off, if it did.
    pub fn broken(&self) -> Option<Refusal> {
        self.pipe.state().broken.clone()
    }

    fn does(&self, does: Does) {
        let _ = self.asks.send(Ask::Tunnel(self.channel, does));
    }
}

fn error(why: &Refusal) -> io::Error {
    io::Error::new(ErrorKind::ConnectionReset, why.message.clone())
}

impl AsyncRead for Tunnel {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.remaining();
        {
            let mut state = self.pipe.state();
            while let Some(bytes) = state.arrived.front_mut() {
                let take = bytes.len().min(buf.remaining());
                buf.put_slice(&bytes[..take]);
                bytes.advance(take);
                if !bytes.is_empty() {
                    break;
                }
                state.arrived.pop_front();
            }
            if buf.remaining() == before && before > 0 && !state.ended {
                if let Some(why) = &state.broken {
                    return Poll::Ready(Err(error(why)));
                }
                state.reader = Some(cx.waker().clone());
                return Poll::Pending;
            }
        }
        self.ungranted += (before - buf.remaining()) as u32;
        if self.ungranted >= GRANT {
            let took = mem::take(&mut self.ungranted);
            self.does(Does::Took(took));
        }
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for Tunnel {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let size = {
            let mut state = self.pipe.state();
            if let Some(why) = &state.broken {
                return Poll::Ready(Err(error(why)));
            }
            if state.credit == 0 {
                state.writer = Some(cx.waker().clone());
                return Poll::Pending;
            }
            let room = usize::try_from(state.credit).unwrap_or(MAX_DATA);
            let size = buf.len().min(MAX_DATA).min(room);
            state.credit -= size as u64;
            size
        };
        let frame = Frame::Data {
            channel: self.channel,
            bytes: &buf[..size],
        };
        self.does(Does::Sends(frame.write()));
        Poll::Ready(Ok(size))
    }

    /// The background task sends as soon as it can.
    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        if !mem::replace(&mut self.ended, true) {
            self.does(Does::Ends);
        }
        Poll::Ready(Ok(()))
    }
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        self.does(Does::Closes);
    }
}

/// Those open on one connection to the hub, by channel.
#[derive(Default)]
pub(crate) struct Tunnels {
    open: HashMap<u32, Near>,
    /// The requests that open some.
    asked: HashMap<u64, u32>,
}

struct Near {
    far: Far,
    /// What the hub may still send.
    room: u64,
    /// The device sends no more.
    ended: bool,
}

impl Tunnels {
    /// Does what a stream asks, on a connection to a hub of this `protocol`.
    pub(crate) fn ask<S>(&mut self, channel: u32, does: Does, protocol: u32, out: &mut Outbox<S>)
    where
        S: Sink<Message, Error = WsError> + Unpin,
    {
        if let Does::Opens { port, far } = does {
            if protocol < SINCE {
                return far.fail(outdated());
            }
            let request = out.request(Command::Connect { port, channel });
            self.asked.insert(request, channel);
            let near = Near {
                far,
                room: WINDOW.into(),
                ended: false,
            };
            self.open.insert(channel, near);
            return;
        }
        // The others may be about one that is gone.
        let Some(near) = self.open.get_mut(&channel) else {
            return;
        };
        match does {
            Does::Opens { .. } => unreachable!("done above"),
            Does::Sends(message) => out.later(channel, message),
            Does::Ends => {
                near.ended = true;
                out.later(channel, Frame::End { channel }.write());
                if near.far.0.state().ended {
                    self.open.remove(&channel);
                }
            }
            Does::Took(bytes) => {
                near.room += u64::from(bytes);
                out.credit(channel, bytes);
            }
            Does::Closes => {
                self.open.remove(&channel);
                out.cancel(channel);
                out.request(Command::Detach { channel });
            }
        }
    }

    pub(crate) fn has(&self, channel: u32) -> bool {
        self.open.contains_key(&channel)
    }

    /// Whether `reply` answers the request for one, which is then open or not.
    pub(crate) fn answered(&mut self, reply: &ServerMessage) -> bool {
        let Some(channel) = reply.reply_id().and_then(|id| self.asked.remove(&id)) else {
            return false;
        };
        match reply {
            ServerMessage::Failed { message, why, .. } => {
                if let Some(near) = self.open.remove(&channel) {
                    let (message, why) = (message.clone(), why.clone());
                    near.far.fail(Refusal { message, why });
                }
            }
            _ => {
                if let Some(near) = self.open.get(&channel) {
                    near.far.0.change(|state| state.open = true);
                }
            }
        }
        true
    }

    /// Bytes from the program. A hub that sends more than there is room for is
    /// not listened to.
    pub(crate) fn arrived<S>(&mut self, channel: u32, bytes: Vec<u8>, out: &mut Outbox<S>)
    where
        S: Sink<Message, Error = WsError> + Unpin,
    {
        let Some(near) = self.open.get_mut(&channel) else {
            return;
        };
        match near.room.checked_sub(bytes.len() as u64) {
            Some(room) => {
                near.room = room;
                near.far
                    .0
                    .change(|state| state.arrived.push_back(bytes.into()));
            }
            None => {
                out.request(Command::Detach { channel });
                self.broke_off(channel, Some("the machine sent more than it may".into()));
            }
        }
    }

    pub(crate) fn credit(&mut self, channel: u32, bytes: u32) {
        if let Some(near) = self.open.get(&channel) {
            let more = |state: &mut State| {
                state.credit = state.credit.saturating_add(bytes.into());
            };
            near.far.0.change(more);
        }
    }

    /// The program sends no more.
    pub(crate) fn ended(&mut self, channel: u32) {
        let Some(near) = self.open.get(&channel) else {
            return;
        };
        near.far.0.change(|state| state.ended = true);
        if near.ended {
            self.open.remove(&channel);
        }
    }

    pub(crate) fn broke_off(&mut self, channel: u32, reason: Option<String>) {
        if let Some(near) = self.open.remove(&channel) {
            let reason = reason.unwrap_or_else(|| "the program hung up".into());
            near.far.fail(reason.into());
        }
    }
}

/// What a hub is told that knows nothing of pages.
pub(crate) fn outdated() -> Refusal {
    Refusal {
        message: crate::Error::Outdated.to_string(),
        why: Some(Why::Outdated),
    }
}
