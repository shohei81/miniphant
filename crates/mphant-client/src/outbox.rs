//! What a [`crate::Client`] has yet to send. Requests and typed bytes go
//! first; the bytes of files, and those for programs on the hub's machine, use
//! what room they leave, a piece at a time, so typing never waits for an upload.

use std::collections::VecDeque;
use std::pin::Pin;
use std::task::{Context, Poll, ready};

use bytes::Bytes;
use futures_util::Sink;
use futures_util::future::poll_fn;
use mphant_protocol::stream::{Frame, MAX_DATA};
use mphant_protocol::{Command, MeantFor, Request};
use tokio_tungstenite::tungstenite::{Error as WsError, Message};

use crate::Error;

pub(crate) struct Outbox<S> {
    sink: S,
    next_id: u64,
    urgent: VecDeque<Message>,
    /// What waits for room, by channel. Several of one channel stay in order.
    later: VecDeque<(u32, Later)>,
    /// The socket took everything handed to it.
    flushed: bool,
}

enum Later {
    /// What is left of a file.
    File(Bytes),
    Message(Vec<u8>),
}

impl<S: Sink<Message, Error = WsError> + Unpin> Outbox<S> {
    /// `next_id` is the id of the next request.
    pub fn new(sink: S, next_id: u64) -> Self {
        Self {
            sink,
            next_id,
            urgent: VecDeque::new(),
            later: VecDeque::new(),
            flushed: true,
        }
    }

    /// The id the next request will have; replies carry lower ones.
    pub fn next_id(&self) -> u64 {
        self.next_id
    }

    /// Queues a command and returns the id its reply will carry.
    pub fn request(&mut self, command: Command) -> u64 {
        self.request_for(None, command)
    }

    /// The same for what is meant for an agent.
    pub fn request_for(&mut self, meant_for: Option<MeantFor>, command: Command) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.urgent.push_back(message(id, meant_for, command));
        id
    }

    pub fn ping(&mut self) {
        self.urgent.push_back(Message::Ping(Bytes::new()));
    }

    /// Queues what was typed.
    pub fn typed(&mut self, channel: u32, bytes: &[u8]) {
        for bytes in bytes.chunks(MAX_DATA) {
            let frame = Frame::Data { channel, bytes };
            self.urgent.push_back(Message::binary(frame.write()));
        }
    }

    pub fn credit(&mut self, channel: u32, bytes: u32) {
        let frame = Frame::Credit { channel, bytes };
        self.urgent.push_back(Message::binary(frame.write()));
    }

    /// Queues a file's bytes, behind the request that announces it.
    pub fn file(&mut self, channel: u32, data: Vec<u8>) {
        if !data.is_empty() {
            self.later.push_back((channel, Later::File(data.into())));
        }
    }

    /// Queues a whole message of a piece at most, of `channel`.
    pub fn later(&mut self, channel: u32, message: Vec<u8>) {
        self.later.push_back((channel, Later::Message(message)));
    }

    /// Forgets what waits for room on a channel, such as the rest of a file.
    pub fn cancel(&mut self, channel: u32) {
        self.later.retain(|(waits, _)| *waits != channel);
    }

    /// Sends what is queued for as long as it is polled, and returns only
    /// when the connection fails. Nothing is lost when it is dropped before
    /// that, so it can stand in a `select!`.
    pub async fn drive(&mut self) -> Error {
        poll_fn(|cx| self.poll_drive(cx)).await
    }

    fn poll_drive(&mut self, cx: &mut Context<'_>) -> Poll<Error> {
        let failed = |e: WsError| Poll::Ready(Error::Closed(e.to_string()));
        loop {
            if !self.urgent.is_empty() {
                if let Err(e) = ready!(Pin::new(&mut self.sink).poll_ready(cx)) {
                    return failed(e);
                }
                let message = self.urgent.pop_front().expect("one is queued");
                self.flushed = false;
                if let Err(e) = Pin::new(&mut self.sink).start_send(message) {
                    return failed(e);
                }
                continue;
            }
            if !self.flushed {
                if let Err(e) = ready!(Pin::new(&mut self.sink).poll_flush(cx)) {
                    return failed(e);
                }
                self.flushed = true;
            }
            // Only once everything before it left, so that what is typed
            // meanwhile waits behind one piece at most.
            let Some((channel, next)) = self.later.pop_front() else {
                return Poll::Pending;
            };
            let message = match next {
                Later::Message(message) => message,
                Later::File(mut data) => {
                    let bytes = data.split_to(data.len().min(MAX_DATA));
                    if !data.is_empty() {
                        self.later.push_back((channel, Later::File(data)));
                    }
                    let bytes = &bytes;
                    Frame::Data { channel, bytes }.write()
                }
            };
            self.urgent.push_back(Message::binary(message));
        }
    }
}

/// A command as it goes over the connection.
pub(crate) fn message(id: u64, meant_for: Option<MeantFor>, command: Command) -> Message {
    let request = Request {
        id,
        meant_for,
        command,
    };
    let json = serde_json::to_string(&request).expect("a request is JSON");
    Message::text(json)
}
