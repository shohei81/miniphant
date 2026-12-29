//! Connections of a device to programs on this machine's own loopback, for the
//! pages they serve there ([`Command::Connect`]). Each is a channel of the
//! device's connection, whose bytes go both ways as [`stream`] data. Neither
//! side holds more than a [`WINDOW`] of it that the other does not take.
//!
//! [`Command::Connect`]: mphant_protocol::Command::Connect
//! [`stream`]: mphant_protocol::stream

use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::mem;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::ops::Bound::{Excluded, Included, Unbounded};
use std::pin::Pin;
use std::task::{Context, Poll, ready};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use mphant_protocol::stream::{Frame, GRANT, MAX_DATA, WINDOW};
use mphant_protocol::{ServerMessage, Why};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio::sync::OwnedSemaphorePermit;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::{Bytes, Message};

use crate::dispatch::serialize;
use crate::refusal::refuse;

/// How many a device has at once, on all its connections together: a browser
/// opens six for each address of a page, and one for each websocket.
pub(crate) const MOST: usize = 256;

/// How long a program may take to accept one.
const OPENS: Duration = Duration::from_secs(10);

/// Opens a connection to `port`: where IPv4 has nobody, IPv6 may.
pub(crate) async fn reach(port: u16) -> Result<TcpStream> {
    let open = async {
        match TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await {
            Err(_) => TcpStream::connect((Ipv6Addr::LOCALHOST, port)).await,
            open => open,
        }
    };
    let Ok(open) = timeout(OPENS, open).await else {
        refuse!(Why::NoPage, "what listens on port {port} does not answer");
    };
    let stream = match open {
        Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => {
            refuse!(Why::NoPage, "nothing listens on port {port}")
        }
        open => open.with_context(|| format!("cannot connect to port {port}"))?,
    };
    let _ = stream.set_nodelay(true);
    Ok(stream)
}

/// Those of one connection, by channel.
#[derive(Default)]
pub(crate) struct Tunnels {
    open: BTreeMap<u32, Tunnel>,
    /// The channel that was served last.
    last: u32,
    /// What is read of a program goes through here.
    buffer: Vec<u8>,
}

struct Tunnel {
    /// The request that opens it.
    request: u64,
    /// None until it is open.
    stream: Option<TcpStream>,
    /// What the device sent and the program did not take yet.
    waiting: VecDeque<Bytes>,
    held: usize,
    /// What the program took since the device was last given room.
    ungranted: u32,
    device: Side,
    /// What the device has room for.
    credit: u64,
    /// The program sends no more, and the device knows.
    ended: bool,
    _room: OwnedSemaphorePermit,
}

/// What the program is still to hear of the device.
#[derive(PartialEq)]
enum Side {
    Sends,
    /// The device sends no more, which the program is told after the rest.
    Ends,
    Ended,
    /// The program hears nobody any more. It may still have an answer.
    Unheard,
}

impl Tunnels {
    pub(crate) fn has(&self, channel: u32) -> bool {
        self.open.contains_key(&channel)
    }

    /// Keeps what the device sends on `channel` until `request` opened it.
    pub(crate) fn opens(&mut self, channel: u32, request: u64, room: OwnedSemaphorePermit) {
        let tunnel = Tunnel {
            request,
            stream: None,
            waiting: VecDeque::new(),
            held: 0,
            ungranted: 0,
            device: Side::Sends,
            credit: WINDOW.into(),
            ended: false,
            _room: room,
        };
        self.open.insert(channel, tunnel);
    }

    /// `request` came to this. An error is for the device to hear.
    pub(crate) fn opened(
        &mut self,
        channel: u32,
        request: u64,
        stream: Result<TcpStream>,
    ) -> Result<()> {
        let is_it = |tunnel: &&mut Tunnel| tunnel.request == request;
        let Some(tunnel) = self.open.get_mut(&channel).filter(is_it) else {
            bail!("the device gave it up");
        };
        match stream {
            Ok(stream) => tunnel.stream = Some(stream),
            Err(e) => {
                self.open.remove(&channel);
                return Err(e);
            }
        }
        Ok(())
    }

    pub(crate) fn close(&mut self, channel: u32) {
        self.open.remove(&channel);
    }

    pub(crate) fn credit(&mut self, channel: u32, bytes: u32) {
        if let Some(tunnel) = self.open.get_mut(&channel) {
            tunnel.credit = tunnel.credit.saturating_add(bytes.into());
        }
    }

    /// Takes what the device sent. Returns why the channel is closed when it was
    /// more than it had room for.
    pub(crate) fn take(&mut self, channel: u32, bytes: Bytes) -> Option<Message> {
        let tunnel = self.open.get_mut(&channel)?;
        if tunnel.held + tunnel.ungranted as usize + bytes.len() > WINDOW as usize {
            self.open.remove(&channel);
            return Some(broke_off(channel, "the device sent more than it may"));
        }
        match tunnel.device {
            Side::Sends if !bytes.is_empty() => {
                tunnel.held += bytes.len();
                tunnel.waiting.push_back(bytes);
            }
            Side::Unheard => tunnel.ungranted += bytes.len() as u32,
            _ => {}
        }
        None
    }

    /// The device sends no more on the channel.
    pub(crate) fn end(&mut self, channel: u32) {
        let Some(tunnel) = self.open.get_mut(&channel) else {
            return;
        };
        match tunnel.device {
            Side::Sends => tunnel.device = Side::Ends,
            Side::Unheard => tunnel.device = Side::Ended,
            Side::Ends | Side::Ended => {}
        }
        if tunnel.is_over() {
            self.open.remove(&channel);
        }
    }

    /// Gives the programs what the device sent, as far as they take it.
    pub(crate) fn write(&mut self, cx: &mut Context<'_>) {
        self.open.retain(|_, tunnel| {
            tunnel.write(cx);
            !tunnel.is_over()
        });
    }

    /// The next thing for the device. Dropping the future loses nothing.
    pub(crate) fn poll_next(&mut self, cx: &mut Context<'_>) -> Poll<Message> {
        if self.open.is_empty() {
            return Poll::Pending;
        }
        self.buffer.resize(MAX_DATA, 0);
        let last = self.last;
        for turn in [(Excluded(last), Unbounded), (Unbounded, Included(last))] {
            for (&channel, tunnel) in self.open.range_mut(turn) {
                let Poll::Ready(next) = tunnel.poll_next(channel, &mut self.buffer, cx) else {
                    continue;
                };
                self.last = channel;
                let message = match next {
                    Ok(frame) => Message::binary(frame.write()),
                    Err(e) => {
                        self.open.remove(&channel);
                        return Poll::Ready(broke_off(channel, &e.to_string()));
                    }
                };
                if tunnel.is_over() {
                    self.open.remove(&channel);
                }
                return Poll::Ready(message);
            }
        }
        Poll::Pending
    }
}

impl Tunnel {
    fn is_over(&self) -> bool {
        self.ended && self.device == Side::Ended
    }

    fn write(&mut self, cx: &mut Context<'_>) {
        if let Poll::Ready(Err(_)) = self.poll_write(cx) {
            // What it said before it hung up is still read.
            self.ungranted += mem::take(&mut self.held) as u32;
            self.waiting.clear();
            self.device = match self.device {
                Side::Sends => Side::Unheard,
                _ => Side::Ended,
            };
        }
    }

    fn poll_write(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let Some(stream) = &mut self.stream else {
            return Poll::Pending;
        };
        while let Some(bytes) = self.waiting.front_mut() {
            let written = ready!(Pin::new(&mut *stream).poll_write(cx, bytes))?;
            self.held -= written;
            self.ungranted += written as u32;
            if written == bytes.len() {
                self.waiting.pop_front();
            } else {
                *bytes = bytes.slice(written..);
            }
        }
        if self.device == Side::Ends {
            ready!(Pin::new(stream).poll_shutdown(cx))?;
            self.device = Side::Ended;
        }
        Poll::Ready(Ok(()))
    }

    fn poll_next<'a>(
        &mut self,
        channel: u32,
        buffer: &'a mut [u8],
        cx: &mut Context<'_>,
    ) -> Poll<io::Result<Frame<'a>>> {
        if self.ungranted >= GRANT && matches!(self.device, Side::Sends | Side::Unheard) {
            let bytes = mem::take(&mut self.ungranted);
            return Poll::Ready(Ok(Frame::Credit { channel, bytes }));
        }
        let room = buffer.len().min(self.credit.try_into().unwrap_or(MAX_DATA));
        let Some(stream) = &mut self.stream else {
            return Poll::Pending;
        };
        if self.ended || room == 0 {
            return Poll::Pending;
        }
        let mut read = ReadBuf::new(&mut buffer[..room]);
        ready!(Pin::new(stream).poll_read(cx, &mut read))?;
        let size = read.filled().len();
        let bytes = &buffer[..size];
        if bytes.is_empty() {
            self.ended = true;
            return Poll::Ready(Ok(Frame::End { channel }));
        }
        self.credit -= bytes.len() as u64;
        Poll::Ready(Ok(Frame::Data { channel, bytes }))
    }
}

fn broke_off(channel: u32, reason: &str) -> Message {
    Message::text(serialize(&ServerMessage::Detached {
        channel,
        reason: Some(reason.to_owned()),
    }))
}
