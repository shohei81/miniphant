//! What goes over the connection as it is, in binary messages: a session's
//! terminal after [`Command::Attach`], the bytes of a file after
//! [`Command::Download`] and [`Command::Upload`], and those between a page and
//! the program that serves it after [`Command::Connect`]. Each message is one
//! kind byte, the channel the device chose (`u32`, big-endian) and the payload.
//!
//! A terminal's [`DATA`] from the hub is what it shows, for an emulator
//! to interpret. The first of it, and whatever follows a gap, starts with a
//! full reset and draws the terminal anew, so an emulator needs no other
//! word to be right again. From the device, [`DATA`] is what was typed.
//!
//! The hub sends at most [`WINDOW`] bytes a channel beyond what the device
//! granted with [`CREDIT`]. A terminal that prints faster than the device
//! reads is not queued without end: the hub skips what does not fit and
//! draws the terminal anew once there is room. A file just waits. What the
//! device sends to a terminal or as a file is not limited: it is what a person
//! types, or a file of the size it announced.
//!
//! On a channel of [`Command::Connect`] both sides send by the same rule, as
//! either may send without end: at most [`WINDOW`] bytes beyond what the other
//! granted. One that has no more to send says [`END`], and still hears the
//! other. The channel is free once both said so, after
//! [`ServerMessage::Detached`], and after [`Command::Detach`].
//!
//! [`Command::Attach`]: crate::Command::Attach
//! [`Command::Connect`]: crate::Command::Connect
//! [`Command::Detach`]: crate::Command::Detach
//! [`Command::Download`]: crate::Command::Download
//! [`Command::Upload`]: crate::Command::Upload
//! [`ServerMessage::Detached`]: crate::ServerMessage::Detached

/// Payload: bytes of the terminal, the file or the connection.
pub const DATA: u8 = 0;
/// Payload: a `u32`, big-endian: the bytes the other side may now send on top
/// of what it was allowed so far.
pub const CREDIT: u8 = 1;
/// No payload: this side sends no more on the channel. From
/// [`PROTOCOL_VERSION`](crate::PROTOCOL_VERSION) 24 on, for
/// [`Command::Connect`](crate::Command::Connect) alone.
pub const END: u8 = 2;

/// The most bytes in one [`DATA`] message.
pub const MAX_DATA: usize = 32 * 1024;
/// What may be sent on a channel before the first [`CREDIT`].
pub const WINDOW: u32 = 256 * 1024;
/// More is granted once this much was taken in.
pub const GRANT: u32 = 64 * 1024;

const HEAD: usize = 5;

/// One binary message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Frame<'a> {
    Data { channel: u32, bytes: &'a [u8] },
    Credit { channel: u32, bytes: u32 },
    End { channel: u32 },
}

impl<'a> Frame<'a> {
    /// Reads a message; `None` for one that is no frame, or of a kind added
    /// after this version, which is skipped.
    pub fn read(message: &'a [u8]) -> Option<Self> {
        let (head, payload) = message.split_first_chunk::<HEAD>()?;
        let [kind, channel @ ..] = *head;
        let channel = u32::from_be_bytes(channel);
        match kind {
            DATA => Some(Self::Data {
                channel,
                bytes: payload,
            }),
            CREDIT => Some(Self::Credit {
                channel,
                bytes: u32::from_be_bytes(payload.try_into().ok()?),
            }),
            END => Some(Self::End { channel }),
            _ => None,
        }
    }

    pub fn write(&self) -> Vec<u8> {
        let (kind, channel, payload) = match self {
            Self::Data { channel, bytes } => (DATA, channel, *bytes),
            Self::Credit { channel, bytes } => (CREDIT, channel, &bytes.to_be_bytes()[..]),
            Self::End { channel } => (END, channel, &[][..]),
        };
        let mut message = Vec::with_capacity(HEAD + payload.len());
        message.push(kind);
        message.extend_from_slice(&channel.to_be_bytes());
        message.extend_from_slice(payload);
        message
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip_and_odd_ones_are_skipped() {
        for frame in [
            Frame::Data {
                channel: 7,
                bytes: b"\x1b[1mhi",
            },
            Frame::Data {
                channel: u32::MAX,
                bytes: b"",
            },
            Frame::Credit {
                channel: 7,
                bytes: GRANT,
            },
            Frame::End { channel: 7 },
        ] {
            assert_eq!(Frame::read(&frame.write()), Some(frame));
        }
        assert_eq!(Frame::read(b"\0\0\0\0"), None, "cut short");
        assert_eq!(Frame::read(b"\x01\0\0\0\x07\0\0"), None, "no whole number");
        assert_eq!(Frame::read(b"\x09\0\0\0\x07later"), None, "a later kind");
    }
}
