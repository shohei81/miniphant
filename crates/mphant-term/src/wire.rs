//! What goes over the socket between the host and the hub.
//!
//! Both sides first say who they are. That part never changes, nor does what
//! [`Role::Stop`] means, so that a hub can always tell what it met and end
//! it. After it come frames: a `u32` with the length of the rest, a byte for
//! the kind, and the body. Numbers are big-endian. What has parts that may
//! grow is JSON, and a kind that is not known is skipped, so most additions
//! need no new [`VERSION`].

use std::collections::BTreeMap;
use std::io::{self, ErrorKind, Read};
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt};

use crate::{Held, HostEvent, Size};

pub(crate) const VERSION: u32 = 1;

const MAGIC: [u8; 8] = *b"mph-term";
/// The most bytes in a frame: a replay, and room for what goes with it.
const LONGEST: usize = 16 << 20;

/// What a connection is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
    /// Ends all terminals and the host. The connection closes when it is
    /// gone. Understood by every version.
    Stop = 0,
    /// The hub's, for [`Order`]s one way and [`HostEvent`]s the other.
    Link = 1,
    /// For one [`Request`] and its [`Reply`].
    Ask = 2,
}

pub(crate) const GREETING: usize = MAGIC.len() + 5;
pub(crate) const WELCOME: usize = MAGIC.len() + 8;

/// Said by who connects.
pub(crate) fn greeting(role: Role) -> [u8; GREETING] {
    let mut bytes = [0; GREETING];
    bytes[..8].copy_from_slice(&MAGIC);
    bytes[8..12].copy_from_slice(&VERSION.to_be_bytes());
    bytes[12] = role as u8;
    bytes
}

/// None for what is no greeting, or none this version can serve.
pub(crate) fn read_greeting(bytes: &[u8; GREETING]) -> Option<Role> {
    let (magic, rest) = bytes.split_first_chunk::<8>()?;
    let (version, role) = rest.split_first_chunk::<4>()?;
    match (*magic, u32::from_be_bytes(*version), role) {
        (MAGIC, _, [0]) => Some(Role::Stop),
        (MAGIC, VERSION, [1]) => Some(Role::Link),
        (MAGIC, VERSION, [2]) => Some(Role::Ask),
        _ => None,
    }
}

/// Said by the host in return, whatever it was told.
pub(crate) fn welcome() -> [u8; WELCOME] {
    let mut bytes = [0; WELCOME];
    bytes[..8].copy_from_slice(&MAGIC);
    bytes[8..12].copy_from_slice(&VERSION.to_be_bytes());
    bytes[12..].copy_from_slice(&std::process::id().to_be_bytes());
    bytes
}

/// The host's version and process.
pub(crate) fn read_welcome(bytes: &[u8; WELCOME]) -> Result<(u32, u32)> {
    let Some(mut rest) = bytes.strip_prefix(&MAGIC) else {
        bail!("what answers is no terminal host");
    };
    Ok((take(&mut rest)?, take(&mut rest)?))
}

/// What the hub tells the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Order {
    Write {
        id: u64,
        bytes: Vec<u8>,
    },
    Resize {
        id: u64,
        size: Size,
    },
    Close {
        id: u64,
    },
    Label(Label),
    Checkpoint {
        id: u64,
        offset: u64,
        state: Vec<u8>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Label {
    pub(crate) id: u64,
    pub(crate) key: String,
    #[serde(default)]
    pub(crate) value: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Request {
    Open {
        argv: Vec<String>,
        env: Vec<(String, String)>,
        cwd: PathBuf,
        size: Size,
        labels: BTreeMap<String, String>,
        #[serde(default)]
        again: Option<u64>,
    },
    Report(Label),
    Terminals,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Reply {
    Opened(u64),
    Reported,
    Terminals(Vec<u64>),
    Failed(String),
}

/// All of [`Held`] but its replay, which follows it.
#[derive(Serialize, Deserialize)]
struct HeldHead {
    id: u64,
    pid: u32,
    size: Size,
    labels: BTreeMap<String, String>,
    started_at: u64,
    fresh: usize,
    offset: u64,
}

const WRITE: u8 = 1;
const RESIZE: u8 = 2;
const CLOSE: u8 = 3;
const LABEL: u8 = 4;
const CHECKPOINT: u8 = 5;

const HELD: u8 = 1;
const READY: u8 = 2;
const OUTPUT: u8 = 3;
const FOREGROUND: u8 = 4;
const LABELLED: u8 = 5;
const EXITED: u8 = 6;

/// The kind of a [`Request`] and a [`Reply`].
const MESSAGE: u8 = 0;

/// A frame as it was read: the kind, and the body behind it.
pub(crate) type Frame = Vec<u8>;

fn frame(kind: u8, parts: &[&[u8]]) -> Vec<u8> {
    let length = 1 + parts.iter().map(|part| part.len()).sum::<usize>();
    let mut bytes = Vec::with_capacity(4 + length);
    // What is too long for the number is far too long for the other side.
    bytes.extend_from_slice(&u32::try_from(length).unwrap_or(u32::MAX).to_be_bytes());
    bytes.push(kind);
    for part in parts {
        bytes.extend_from_slice(part);
    }
    bytes
}

fn json(value: &impl Serialize) -> Result<Vec<u8>> {
    serde_json::to_vec(value).context("cannot be written as JSON")
}

pub(crate) fn message(value: &impl Serialize) -> Result<Vec<u8>> {
    let message = frame(MESSAGE, &[&json(value)?]);
    if message.len() > LONGEST {
        bail!("it is too long");
    }
    Ok(message)
}

pub(crate) fn read_message<T: for<'a> Deserialize<'a>>(frame: Option<Frame>) -> Result<T> {
    let frame = frame.context("the connection closed")?;
    serde_json::from_slice(&frame[1..]).context("not understood")
}

impl Order {
    pub(crate) fn frame(&self) -> Result<Vec<u8>> {
        Ok(match self {
            Self::Write { id, bytes } => frame(WRITE, &[&id.to_be_bytes(), bytes]),
            Self::Resize { id, size } => frame(
                RESIZE,
                &[
                    &id.to_be_bytes(),
                    &size.cols.to_be_bytes(),
                    &size.rows.to_be_bytes(),
                ],
            ),
            Self::Close { id } => frame(CLOSE, &[&id.to_be_bytes()]),
            Self::Label(label) => frame(LABEL, &[&json(label)?]),
            Self::Checkpoint { id, offset, state } => frame(
                CHECKPOINT,
                &[&id.to_be_bytes(), &offset.to_be_bytes(), state],
            ),
        })
    }

    /// None for a kind added after this version.
    pub(crate) fn read(frame: Frame) -> Result<Option<Self>> {
        let mut body = &frame[1..];
        Ok(Some(match frame[0] {
            WRITE => Self::Write {
                id: take(&mut body)?,
                bytes: last(body.len(), frame),
            },
            RESIZE => Self::Resize {
                id: take(&mut body)?,
                size: Size {
                    cols: take(&mut body)?,
                    rows: take(&mut body)?,
                },
            },
            CLOSE => Self::Close {
                id: take(&mut body)?,
            },
            LABEL => Self::Label(serde_json::from_slice(body)?),
            CHECKPOINT => Self::Checkpoint {
                id: take(&mut body)?,
                offset: take(&mut body)?,
                state: last(body.len(), frame),
            },
            _ => return Ok(None),
        }))
    }
}

/// None for [`HostEvent::Gone`], which nobody says: it happens.
pub(crate) fn event_frame(event: &HostEvent) -> Result<Option<Vec<u8>>> {
    Ok(Some(match event {
        HostEvent::Held(held) => {
            let head = json(&HeldHead {
                id: held.id,
                pid: held.pid,
                size: held.size,
                labels: held.labels.clone(),
                started_at: held.started_at,
                fresh: held.fresh,
                offset: held.offset,
            })?;
            let length = u32::try_from(head.len())?.to_be_bytes();
            frame(HELD, &[&length, &head, &held.replay])
        }
        HostEvent::Ready => frame(READY, &[]),
        HostEvent::Output { id, offset, bytes } => {
            frame(OUTPUT, &[&id.to_be_bytes(), &offset.to_be_bytes(), bytes])
        }
        HostEvent::Foreground { id, pid } => {
            frame(FOREGROUND, &[&id.to_be_bytes(), &pid.to_be_bytes()])
        }
        HostEvent::Labelled { id, key, value } => frame(
            LABELLED,
            &[&json(&Label {
                id: *id,
                key: key.clone(),
                value: Some(value.clone()),
            })?],
        ),
        HostEvent::Exited { id } => frame(EXITED, &[&id.to_be_bytes()]),
        HostEvent::Gone => return Ok(None),
    }))
}

/// None for a kind added after this version.
pub(crate) fn read_event(frame: Frame) -> Result<Option<HostEvent>> {
    let mut body = &frame[1..];
    Ok(Some(match frame[0] {
        HELD => {
            let length = take::<4, u32>(&mut body)? as usize;
            let (head, replay) = body.split_at_checked(length).context(CUT)?;
            let head: HeldHead = serde_json::from_slice(head)?;
            HostEvent::Held(Held {
                id: head.id,
                pid: head.pid,
                size: head.size,
                labels: head.labels,
                started_at: head.started_at,
                fresh: head.fresh.min(replay.len()),
                replay: last(replay.len(), frame),
                offset: head.offset,
            })
        }
        READY => HostEvent::Ready,
        OUTPUT => HostEvent::Output {
            id: take(&mut body)?,
            offset: take(&mut body)?,
            bytes: last(body.len(), frame),
        },
        FOREGROUND => HostEvent::Foreground {
            id: take(&mut body)?,
            pid: take(&mut body)?,
        },
        LABELLED => {
            let label: Label = serde_json::from_slice(body)?;
            HostEvent::Labelled {
                id: label.id,
                key: label.key,
                value: label.value.unwrap_or_default(),
            }
        }
        EXITED => HostEvent::Exited {
            id: take(&mut body)?,
        },
        _ => return Ok(None),
    }))
}

trait Number<const N: usize>: Sized {
    fn from_bytes(bytes: [u8; N]) -> Self;
}

macro_rules! numbers {
    ($($kind:ty: $size:literal),*) => {
        $(impl Number<$size> for $kind {
            fn from_bytes(bytes: [u8; $size]) -> Self {
                Self::from_be_bytes(bytes)
            }
        })*
    };
}

numbers!(u16: 2, u32: 4, u64: 8);

const CUT: &str = "a frame is cut short";

/// Takes a number from the front.
fn take<const N: usize, T: Number<N>>(body: &mut &[u8]) -> Result<T> {
    let (first, rest) = body.split_first_chunk().context(CUT)?;
    *body = rest;
    Ok(T::from_bytes(*first))
}

/// The last bytes of a frame, which may be megabytes: they move only here.
fn last(length: usize, mut frame: Frame) -> Vec<u8> {
    frame.drain(..frame.len() - length);
    frame
}

/// How long the rest of a frame is, which has a kind at least.
fn length(head: [u8; 4]) -> io::Result<usize> {
    let length = u32::from_be_bytes(head) as usize;
    if length == 0 || length > LONGEST {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            format!("a frame of {length} bytes"),
        ));
    }
    Ok(length)
}

/// The next frame, or None when the other side closed the connection.
pub(crate) async fn read_frame(from: &mut (impl AsyncRead + Unpin)) -> io::Result<Option<Frame>> {
    let mut head = [0; 4];
    match from.read_exact(&mut head).await {
        Ok(_) => {}
        Err(error) if error.kind() == ErrorKind::UnexpectedEof => return Ok(None),
        Err(error) => return Err(error),
    }
    let mut frame = vec![0; length(head)?];
    from.read_exact(&mut frame).await?;
    Ok(Some(frame))
}

/// [`read_frame`] for a program without a runtime.
pub(crate) fn read_frame_blocking(from: &mut impl Read) -> io::Result<Option<Frame>> {
    let mut head = [0; 4];
    match from.read_exact(&mut head) {
        Ok(()) => {}
        Err(error) if error.kind() == ErrorKind::UnexpectedEof => return Ok(None),
        Err(error) => return Err(error),
    }
    let mut frame = vec![0; length(head)?];
    from.read_exact(&mut frame)?;
    Ok(Some(frame))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: Size = Size { cols: 80, rows: 24 };

    fn reread(bytes: &[u8]) -> Frame {
        let mut from = bytes;
        let frame = read_frame_blocking(&mut from).unwrap().unwrap();
        assert!(from.is_empty());
        frame
    }

    #[test]
    fn orders_and_events_arrive_as_they_were_sent() {
        for order in [
            Order::Write {
                id: 1,
                bytes: b"\x03".to_vec(),
            },
            Order::Resize { id: 2, size: SIZE },
            Order::Close { id: u64::MAX },
            Order::Label(Label {
                id: 3,
                key: "名".into(),
                value: None,
            }),
            Order::Checkpoint {
                id: 4,
                offset: 1 << 40,
                state: vec![0; 100],
            },
        ] {
            assert_eq!(
                Order::read(reread(&order.frame().unwrap())).unwrap(),
                Some(order)
            );
        }
        for event in [
            HostEvent::Held(Held {
                id: 7,
                pid: 99,
                size: SIZE,
                labels: [("name".to_owned(), "x".to_owned())].into(),
                started_at: 5,
                replay: b"{replay}".to_vec(),
                fresh: 3,
                offset: 1234,
            }),
            HostEvent::Ready,
            HostEvent::Output {
                id: 7,
                offset: 1,
                bytes: b"hi".to_vec(),
            },
            HostEvent::Foreground { id: 7, pid: 12 },
            HostEvent::Labelled {
                id: 7,
                key: "a".into(),
                value: String::new(),
            },
            HostEvent::Exited { id: 7 },
        ] {
            let frame = event_frame(&event).unwrap().unwrap();
            assert_eq!(read_event(reread(&frame)).unwrap(), Some(event));
        }
    }

    #[test]
    fn frames_that_make_no_sense_are_refused_and_new_ones_skipped() {
        let read = |bytes: &[u8]| read_frame_blocking(&mut &bytes[..]);
        assert!(read(&u32::MAX.to_be_bytes()).is_err(), "endless");
        assert!(read(&[0; 4]).is_err(), "without a kind");
        assert!(read(&[0, 0, 0, 9, 1]).is_err(), "cut short");
        assert!(read(b"").unwrap().is_none());
        assert_eq!(Order::read(vec![99, 1]).unwrap(), None);
        assert!(read_event(vec![99, 1]).unwrap().is_none());
        assert!(Order::read(vec![WRITE, 1]).is_err());
        assert!(read_event(vec![HELD, 0, 0, 1, 0, b'{']).is_err());
    }

    #[test]
    fn another_version_can_only_be_stopped() {
        let mut other = greeting(Role::Link);
        assert_eq!(read_greeting(&other), Some(Role::Link));
        other[11] = 99;
        assert_eq!(read_greeting(&other), None);
        other[12] = Role::Stop as u8;
        assert_eq!(read_greeting(&other), Some(Role::Stop));
        assert_eq!(
            read_welcome(&welcome()).unwrap(),
            (VERSION, std::process::id())
        );
    }
}
