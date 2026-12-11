//! One device connection carried through a relay: a byte stream cut into
//! frames, with credit-based flow control between the device and the hub.
//! The relay only forwards the frames; it cannot push back, so the two ends
//! never send more than the other has room for.
//!
//! A [`Pipe`] is the stream TLS runs on. Its [`End`] is held by whatever
//! moves frames to and from the relay's WebSocket: the device's single
//! socket, or the hub's socket shared by every relayed device.
//!
//! A relay that limits each pipe's rate cuts off a pipe that goes over it.
//! The hub's side of a pipe [paces](Pipe::pace) both directions to stay
//! under: what it writes, and the credit it grants, which is all the
//! device may send.

use std::collections::VecDeque;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use bytes::Bytes;
use mphant_protocol::relay::{CREDIT, DATA, GRANT, MAX_DATA, WINDOW};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::mpsc;
use tokio::time::{Instant, Sleep, sleep_until};

/// What a pipe hands to its driver, by connection id.
#[derive(Debug)]
pub enum Out {
    /// A finished frame for the relay. The driver reports it with
    /// [`End::sent`] once its socket has taken it.
    Frame(Vec<u8>),
    /// A [`CREDIT`] frame and the grant it carries, which the driver
    /// records with [`End::granted`] as it sends it.
    Credit(u32, Vec<u8>),
    /// The pipe's user is done with it.
    Close,
}

pub type Outbox = mpsc::UnboundedSender<(u32, Out)>;

/// The room the peer gave this side to send in, and what is written but
/// not yet taken by the socket to the relay. The second bounds what waits
/// in memory even when a relay hands out credit the peer never gave and
/// then stops reading.
struct Window {
    available: u64,
    unsent: u64,
    writer: Option<Waker>,
    closed: bool,
}

impl Window {
    fn wake(&mut self) {
        if let Some(writer) = self.writer.take() {
            writer.wake();
        }
    }
}

/// At most `budget` bytes in any `period`, in one direction of a pipe,
/// counted as a relay counts them: each frame without its connection id.
struct Pace {
    budget: u64,
    period: Duration,
    /// What went, when, within the last period; and its sum.
    spent: VecDeque<(Instant, u64)>,
    total: u64,
    /// Wakes whoever waits for room.
    timer: Option<Pin<Box<Sleep>>>,
}

impl Pace {
    fn new(budget: u64, period: Duration) -> Self {
        Self {
            budget,
            period,
            spent: VecDeque::new(),
            total: 0,
            timer: None,
        }
    }

    /// How many bytes may go now, if at least `wanted` may. If not, `cx`
    /// is woken once they may.
    fn room(&mut self, cx: &mut Context<'_>, wanted: u64) -> Option<u64> {
        loop {
            let now = Instant::now();
            while let Some(&(at, bytes)) = self.spent.front()
                && at + self.period <= now
            {
                self.spent.pop_front();
                self.total -= bytes;
            }
            let room = self.budget.saturating_sub(self.total);
            if room >= wanted {
                self.timer = None;
                return Some(room);
            }
            // When enough of what went has aged out of the period.
            let mut left = self.total;
            let mut free_at = now;
            for &(at, bytes) in &self.spent {
                left -= bytes;
                free_at = at + self.period;
                if self.budget.saturating_sub(left) >= wanted {
                    break;
                }
            }
            let timer = self
                .timer
                .get_or_insert_with(|| Box::pin(sleep_until(free_at)));
            timer.as_mut().reset(free_at);
            if timer.as_mut().poll(cx).is_pending() {
                return None;
            }
        }
    }

    fn spend(&mut self, bytes: u64) {
        self.spent.push_back((Instant::now(), bytes));
        self.total += bytes;
    }
}

/// The byte stream. Reading takes what the peer sent and grants it more
/// room as it goes; writing waits while the peer has given no room.
pub struct Pipe {
    id: u32,
    /// The bytes every frame from this side starts with: the connection id
    /// on the hub's side, nothing on the device's.
    header: Vec<u8>,
    inbound: mpsc::UnboundedReceiver<Bytes>,
    buffer: Bytes,
    consumed: u32,
    out: Outbox,
    window: Arc<Mutex<Window>>,
    closed: bool,
    /// What this side may write, and grant, in a relay's period.
    writing: Option<Pace>,
    granting: Option<Pace>,
}

/// The driver's side of a pipe.
pub struct End {
    inbound: Option<mpsc::UnboundedSender<Bytes>>,
    window: Arc<Mutex<Window>>,
    received: u64,
    allowed: u64,
}

/// The peer sent more than it was allowed to.
#[derive(Debug)]
pub struct Overrun;

/// A pipe for connection `id`. Frames carry the id when `tagged`, as they
/// do between the hub and the relay.
pub fn pipe(id: u32, tagged: bool, out: Outbox) -> (Pipe, End) {
    let (sender, inbound) = mpsc::unbounded_channel();
    let window = Arc::new(Mutex::new(Window {
        available: WINDOW.into(),
        unsent: 0,
        writer: None,
        closed: false,
    }));
    let pipe = Pipe {
        id,
        header: if tagged {
            id.to_be_bytes().to_vec()
        } else {
            Vec::new()
        },
        inbound,
        buffer: Bytes::new(),
        consumed: 0,
        out,
        window: window.clone(),
        closed: false,
        writing: None,
        granting: None,
    };
    let end = End {
        inbound: Some(sender),
        window,
        received: 0,
        allowed: WINDOW.into(),
    };
    (pipe, end)
}

impl Pipe {
    /// Keeps the pipe under a relay's limit of `budget` bytes in any
    /// `period` each way. The peer may send its first window without a
    /// grant, so the grants leave room for it.
    pub fn pace(&mut self, budget: u64, period: Duration) {
        self.writing = Some(Pace::new(budget, period));
        let granting = budget
            .saturating_sub(WINDOW.into())
            .max(2 * u64::from(GRANT));
        self.granting = Some(Pace::new(granting, period));
    }

    /// Grants the peer the room read since the last grant, once there is
    /// enough of it and the pace allows: all of it, or what the pace
    /// allows when that is less.
    fn grant(&mut self, cx: &mut Context<'_>) {
        if self.consumed < GRANT {
            return;
        }
        let mut grant = self.consumed;
        if let Some(pace) = &mut self.granting {
            let Some(room) = pace.room(cx, GRANT.into()) else {
                return;
            };
            grant = grant.min(u32::try_from(room).unwrap_or(u32::MAX));
            pace.spend(grant.into());
        }
        self.consumed -= grant;
        let frame = self.frame(CREDIT, &grant.to_be_bytes());
        if let Some(pace) = &mut self.writing {
            pace.spend((frame.len() - self.header.len()) as u64);
        }
        let _ = self.out.send((self.id, Out::Credit(grant, frame)));
    }

    fn frame(&self, kind: u8, payload: &[u8]) -> Vec<u8> {
        let mut frame = Vec::with_capacity(self.header.len() + 1 + payload.len());
        frame.extend_from_slice(&self.header);
        frame.push(kind);
        frame.extend_from_slice(payload);
        frame
    }

    fn close(&mut self) {
        if !self.closed {
            self.closed = true;
            let _ = self.out.send((self.id, Out::Close));
        }
    }
}

impl End {
    /// The payload of a [`DATA`] frame from the peer.
    pub fn data(&mut self, payload: Bytes) -> Result<(), Overrun> {
        self.received += payload.len() as u64;
        if self.received > self.allowed || payload.len() > MAX_DATA {
            return Err(Overrun);
        }
        if let Some(inbound) = &self.inbound {
            // A reader that went away needs nothing more.
            let _ = inbound.send(payload);
        }
        Ok(())
    }

    /// The payload of a [`CREDIT`] frame from the peer. Malformed ones
    /// are ignored.
    pub fn credit(&mut self, payload: &[u8]) {
        let Ok(grant) = <[u8; 4]>::try_from(payload) else {
            return;
        };
        let mut window = self.window.lock().expect("pipe window");
        window.available += u64::from(u32::from_be_bytes(grant));
        window.wake();
    }

    /// The driver's socket took a [`Out::Frame`] of `bytes`.
    pub fn sent(&mut self, bytes: usize) {
        let mut window = self.window.lock().expect("pipe window");
        window.unsent = window.unsent.saturating_sub(bytes as u64);
        window.wake();
    }

    /// A frame from the peer: its type and payload.
    pub fn frame(&mut self, frame: Bytes) -> Result<(), Overrun> {
        match frame.first() {
            Some(&DATA) => self.data(frame.slice(1..)),
            Some(&CREDIT) => {
                self.credit(&frame[1..]);
                Ok(())
            }
            // Types from a later version.
            _ => Ok(()),
        }
    }

    /// The pipe's reader granted the peer `bytes` more; called as the
    /// grant goes out.
    pub fn granted(&mut self, bytes: u32) {
        self.allowed += u64::from(bytes);
    }

    /// The peer is gone: reading ends, writing fails.
    pub fn close(&mut self) {
        self.inbound = None;
        let mut window = self.window.lock().expect("pipe window");
        window.closed = true;
        window.wake();
    }
}

impl Drop for End {
    fn drop(&mut self) {
        self.close();
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        self.close();
    }
}

impl AsyncRead for Pipe {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        // A grant the pace held back goes once it may, read or not.
        self.grant(cx);
        while self.buffer.is_empty() {
            match self.inbound.poll_recv(cx) {
                Poll::Ready(Some(bytes)) => self.buffer = bytes,
                Poll::Ready(None) => return Poll::Ready(Ok(())),
                Poll::Pending => return Poll::Pending,
            }
        }
        let n = buf.remaining().min(self.buffer.len());
        let taken = self.buffer.split_to(n);
        buf.put_slice(&taken);
        self.consumed += n as u32;
        self.grant(cx);
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for Pipe {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        if buf.is_empty() {
            return Poll::Ready(Ok(0));
        }
        // Each frame takes its type byte of the pace too.
        let paced = match &mut self.writing {
            Some(pace) => match pace.room(cx, 2) {
                Some(room) => room - 1,
                None => return Poll::Pending,
            },
            None => u64::MAX,
        };
        let mut window = self.window.lock().expect("pipe window");
        if window.closed || self.closed {
            return Poll::Ready(Err(io::ErrorKind::BrokenPipe.into()));
        }
        let room = window
            .available
            .min(u64::from(WINDOW).saturating_sub(window.unsent));
        if room == 0 {
            window.writer = Some(cx.waker().clone());
            return Poll::Pending;
        }
        let n = buf.len().min(MAX_DATA).min(room.min(paced) as usize);
        // One write is one frame: nothing is held back to merge writes,
        // so call audio is not delayed.
        let frame = self.frame(DATA, &buf[..n]);
        window.available -= n as u64;
        window.unsent += frame.len() as u64;
        drop(window);
        if let Some(pace) = &mut self.writing {
            pace.spend(n as u64 + 1);
        }
        self.out
            .send((self.id, Out::Frame(frame)))
            .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))?;
        Poll::Ready(Ok(n))
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.close();
        Poll::Ready(Ok(()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// The next frame a pipe hands its driver, recording grants as the
    /// driver does.
    async fn exchange(out: &mut mpsc::UnboundedReceiver<(u32, Out)>, end: &mut End) -> Vec<u8> {
        match out.recv().await.unwrap() {
            (_, Out::Frame(frame)) => {
                end.sent(frame.len());
                frame
            }
            (_, Out::Credit(grant, frame)) => {
                end.granted(grant);
                frame
            }
            (_, Out::Close) => Vec::new(),
        }
    }

    #[tokio::test]
    async fn a_writer_stops_at_the_window_and_goes_on_with_credit() {
        let (a_out, mut a_frames) = mpsc::unbounded_channel();
        let (b_out, mut b_frames) = mpsc::unbounded_channel();
        let (mut a, mut a_end) = pipe(7, true, a_out);
        let (mut b, mut b_end) = pipe(7, true, b_out);

        let total = 3 * WINDOW as usize;
        let sent: Vec<u8> = (0..total).map(|i| (i % 251) as u8).collect();
        let writer = tokio::spawn({
            let sent = sent.clone();
            async move {
                a.write_all(&sent).await.unwrap();
                a
            }
        });
        // Nothing reads at the other end: the writer gets exactly one
        // window out, in frames no larger than allowed, and waits.
        let mut outstanding = 0;
        while outstanding < WINDOW as usize {
            let frame = exchange(&mut a_frames, &mut a_end).await;
            assert_eq!(&frame[..5], &[0, 0, 0, 7, DATA]);
            assert!(frame.len() - 5 <= MAX_DATA);
            outstanding += frame.len() - 5;
            b_end.frame(Bytes::from(frame).slice(4..)).unwrap();
        }
        assert_eq!(outstanding, WINDOW as usize);
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(a_frames.try_recv().is_err(), "wrote past the window");
        assert!(!writer.is_finished());

        // Reading hands out credit, which lets the writer finish.
        let reader = tokio::spawn(async move {
            let mut got = vec![0; total];
            b.read_exact(&mut got).await.unwrap();
            (b, got)
        });
        let mut reader = reader;
        let mut delivered = outstanding;
        let (_b, got) = loop {
            tokio::select! {
                done = &mut reader => break done.unwrap(),
                frame = exchange(&mut b_frames, &mut b_end) => {
                    assert_eq!(frame[4], CREDIT);
                    a_end.frame(Bytes::from(frame).slice(4..)).unwrap();
                }
                frame = exchange(&mut a_frames, &mut a_end), if delivered < total => {
                    delivered += frame.len() - 5;
                    b_end.frame(Bytes::from(frame).slice(4..)).unwrap();
                }
            }
        };
        assert_eq!(got, sent);
        writer.await.unwrap();
    }

    #[tokio::test]
    async fn a_peer_that_ignores_the_window_is_cut_off_and_closing_ends_both_ways() {
        let (out, _frames) = mpsc::unbounded_channel();
        let (mut pipe, mut end) = pipe(0, false, out);
        let full = Bytes::from(vec![1; MAX_DATA]);
        for _ in 0..WINDOW as usize / MAX_DATA {
            end.data(full.clone()).unwrap();
        }
        assert!(end.data(Bytes::from_static(b"x")).is_err());
        // An oversized frame is refused even with room.
        let (out, _frames) = mpsc::unbounded_channel();
        let (_other, mut other) = super::pipe(0, false, out);
        assert!(other.data(Bytes::from(vec![0; MAX_DATA + 1])).is_err());

        drop(end);
        let mut rest = Vec::new();
        pipe.read_to_end(&mut rest).await.unwrap();
        assert_eq!(rest.len(), WINDOW as usize);
        assert!(pipe.write_all(b"late").await.is_err());
    }

    #[tokio::test]
    async fn credit_the_peer_never_gave_does_not_let_writes_pile_up() {
        let (out, mut frames) = mpsc::unbounded_channel();
        let (mut pipe, mut end) = pipe(0, false, out);
        // A relay forges endless credit and never takes what is written.
        end.credit(&u32::MAX.to_be_bytes());
        let writer = tokio::spawn(async move {
            let _ = pipe.write_all(&vec![0; 4 * WINDOW as usize]).await;
        });
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        let mut queued = 0;
        while let Ok((_, Out::Frame(frame))) = frames.try_recv() {
            queued += frame.len();
        }
        assert!(
            queued <= WINDOW as usize + 1 + MAX_DATA,
            "{queued} bytes waiting"
        );
        assert!(!writer.is_finished());
        writer.abort();
    }
}
