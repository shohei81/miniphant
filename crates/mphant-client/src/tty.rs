//! This process's terminal as a window onto a session, for `mph attach`,
//! and onto a socket an app serves ([`crate::surface`]).

use std::fmt;
use std::io::{self, IsTerminal, Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::{self, Arc, Mutex, PoisonError};
use std::thread;

use mphant_protocol::login::Login;
use mphant_protocol::{ChatMessage, Introduced, TerminalState, Viewport};
use rustix::termios::{OptionalActions, Termios, tcgetattr, tcgetwinsize, tcsetattr};
use tokio::signal::unix::{Signal, SignalKind, signal};
use tokio::sync::{mpsc, oneshot};

use crate::surface::Frame;
use crate::{
    Client, Device, DeviceAdded, Error, Machine, Notice, Observer, Refusal, Route, Status,
    TerminalSink, WantsIn,
};

/// Undoes what a session may have set: the kitty keyboard flags on both
/// screens, the alternate screen, the mouse, focus events, bracketed paste,
/// application keys, the scroll region, colours, wrapping, and the cursor's
/// looks. Leaves the cursor on a line of its own below everything.
const RESTORE: &[u8] = b"\x1b[<99u\x1b[?1049l\x1b[<99u\x1b[=0u\
\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1006l\x1b[?1004l\x1b[?2004l\
\x1b[?1l\x1b>\x1b[r\x1b[0m\x1b[?7h\x1b[?25h\x1b[0 q\x1b[999;1H\r\n";

/// The terminal this process runs in, raw for as long as this lives. As it
/// is dropped, after a panic too, the terminal is as it was.
pub struct Tty {
    before: Termios,
}

impl Tty {
    /// Fails when standard input or output is no terminal.
    pub fn open() -> io::Result<Self> {
        if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
            return Err(io::Error::other("this needs a terminal"));
        }
        let before = tcgetattr(rustix::stdio::stdin())?;
        let mut raw = before.clone();
        raw.make_raw();
        tcsetattr(rustix::stdio::stdin(), OptionalActions::Now, &raw)?;
        Ok(Self { before })
    }

    pub fn viewport(&self) -> Viewport {
        let (cols, rows) = tcgetwinsize(rustix::stdio::stdout())
            .map(|size| (size.ws_col, size.ws_row))
            .ok()
            .filter(|&(cols, rows)| cols > 0 && rows > 0)
            .unwrap_or((80, 24));
        Viewport {
            cols,
            rows,
            dark: dark(std::env::var("COLORFGBG").ok().as_deref()),
        }
    }
}

impl Drop for Tty {
    fn drop(&mut self) {
        let mut out = io::stdout().lock();
        let _ = out.write_all(RESTORE).and_then(|()| out.flush());
        let _ = tcsetattr(rustix::stdio::stdin(), OptionalActions::Now, &self.before);
    }
}

/// Whether the terminal is light on dark, by the variable some terminals
/// say it in (`15;0`: text, background); most are.
fn dark(colorfgbg: Option<&str>) -> bool {
    colorfgbg
        .and_then(|colors| colors.rsplit(';').next()?.parse::<u8>().ok())
        .is_none_or(|background| background != 7 && background != 15)
}

/// Why a session is not shown any more.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ended {
    /// The user left it with `Ctrl-\ Ctrl-n`, or this process was told to
    /// stop. The session goes on.
    Detached,
    /// The session ended, or the reason says why it is not shown.
    Closed(Option<String>),
}

/// Why a session cannot be shown here.
#[derive(Debug)]
pub enum AttachError {
    Hub(Error),
    /// This process has no terminal to show it in.
    Terminal(io::Error),
}

impl fmt::Display for AttachError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Hub(e) => e.fmt(f),
            Self::Terminal(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for AttachError {}

impl From<Error> for AttachError {
    fn from(error: Error) -> Self {
        Self::Hub(error)
    }
}

impl From<io::Error> for AttachError {
    fn from(error: io::Error) -> Self {
        Self::Terminal(error)
    }
}

/// Shows the session in this process's terminal until the user leaves it
/// with `Ctrl-\ Ctrl-n` or it ends. Fails when the hub cannot be reached at
/// first; a connection lost after that is made again, and the terminal says
/// so meanwhile. `store` is given the login anew when the hub is reached
/// another way from now on. The process is to end after this: a thread goes
/// on reading its standard input.
pub async fn attach(
    login: Login,
    device: Option<Arc<Device>>,
    session: String,
    store: impl Fn(Login) + Send + Sync + 'static,
) -> Result<Ended, AttachError> {
    let (statuses, mut status) = mpsc::unbounded_channel();
    let client = Client::start(login, device, Arc::new(Watch(statuses, store)));
    loop {
        match status.recv().await {
            Some(Status::Connected) => break,
            Some(Status::Connecting) => {}
            Some(Status::Retrying(e) | Status::Stopped(e)) => return Err(e.into()),
            None => return Err(Error::Closed("connection lost".into()).into()),
        }
    }
    let tty = Tty::open()?;
    let mut resized = signal(SignalKind::window_change())?;
    let mut stops = Stops::new()?;
    // Dropped before the terminal is restored: nothing is drawn after that.
    let paper = Paper::default();
    let (ends, mut end) = mpsc::unbounded_channel();
    let sink = Arc::new(Drawn {
        paper: paper.0.clone(),
        ended: ends,
    });
    let terminal = client.attach(session, Some(tty.viewport()), sink);
    let mut keys = typed();
    let mut leave = Leave::default();
    loop {
        tokio::select! {
            bytes = keys.recv() => {
                let Some(pass) = bytes.and_then(|bytes| leave.read(&bytes)) else {
                    return Ok(Ended::Detached);
                };
                if !pass.is_empty() {
                    terminal.write(pass);
                }
            }
            _ = resized.recv() => terminal.resize(tty.viewport()),
            () = stops.next() => return Ok(Ended::Detached),
            reason = end.recv() => return Ok(Ended::Closed(reason.flatten())),
            status = status.recv() => match status {
                Some(Status::Retrying(_)) => {
                    // Gone with what the next connection draws.
                    paper.draw(
                        b"\x1b7\x1b[999;1H\x1b[0;7m connection lost, trying again; \
                        Ctrl-\\ Ctrl-n leaves \x1b[0m\x1b[K\x1b8",
                    );
                }
                Some(Status::Stopped(e)) => return Err(e.into()),
                _ => {}
            }
        }
    }
}

/// Shows in this process's terminal what the app serves at `path`, until
/// the app closes it. The process is to end after this, as after
/// [`attach`].
pub async fn pipe(path: &Path) -> io::Result<()> {
    let mut output = UnixStream::connect(path)?;
    let tty = Tty::open()?;
    let mut resized = signal(SignalKind::window_change())?;
    let mut stops = Stops::new()?;
    let (socket, mut input) = (output.try_clone()?, output.try_clone()?);
    let (says, said) = sync::mpsc::channel();
    let size = |tty: &Tty| {
        let Viewport { cols, rows, .. } = tty.viewport();
        says.send(Frame::Size { cols, rows }.bytes())
    };
    let _ = size(&tty);
    let (done, ended) = oneshot::channel();
    // On threads, as each of the two may block: typing must not wait behind
    // output, nor a signal behind what the app does not read.
    thread::spawn(move || {
        for frame in said {
            if input.write_all(&frame).is_err() {
                break;
            }
        }
    });
    thread::spawn(move || {
        let mut buffer = vec![0; 64 * 1024];
        while let Ok(n @ 1..) = output.read(&mut buffer) {
            let mut out = io::stdout().lock();
            if out
                .write_all(&buffer[..n])
                .and_then(|()| out.flush())
                .is_err()
            {
                break;
            }
        }
        let _ = done.send(());
    });
    let mut keys = typed();
    tokio::pin!(ended);
    loop {
        tokio::select! {
            _ = &mut ended => break,
            () = stops.next() => break,
            bytes = keys.recv() => match bytes {
                Some(bytes) if says.send(Frame::Keys(&bytes).bytes()).is_ok() => {}
                _ => break,
            },
            _ = resized.recv() => if size(&tty).is_err() {
                break;
            },
        }
    }
    let _ = socket.shutdown(Shutdown::Both);
    Ok(())
}

/// The signals that end this process, each of which would otherwise leave
/// its terminal raw.
struct Stops([Signal; 4]);

impl Stops {
    fn new() -> io::Result<Self> {
        Ok(Self([
            signal(SignalKind::terminate())?,
            signal(SignalKind::hangup())?,
            signal(SignalKind::interrupt())?,
            signal(SignalKind::quit())?,
        ]))
    }

    async fn next(&mut self) {
        let [terminate, hangup, interrupt, quit] = &mut self.0;
        tokio::select! {
            _ = terminate.recv() => {}
            _ = hangup.recv() => {}
            _ = interrupt.recv() => {}
            _ = quit.recv() => {}
        }
    }
}

/// What is typed into this process's terminal, as it comes.
fn typed() -> mpsc::UnboundedReceiver<Vec<u8>> {
    let (keys, heard) = mpsc::unbounded_channel();
    // A thread rather than Tokio's standard input, which a runtime waits for
    // as it shuts down.
    thread::spawn(move || {
        let mut buffer = [0; 4096];
        loop {
            match rustix::io::read(rustix::stdio::stdin(), &mut buffer) {
                Ok(n @ 1..) => {
                    if keys.send(buffer[..n].to_vec()).is_err() {
                        return;
                    }
                }
                Err(rustix::io::Errno::INTR) => {}
                _ => return,
            }
        }
    });
    heard
}

/// Finds `Ctrl-\ Ctrl-n` in what is typed, as Vim leaves its terminals.
#[derive(Default)]
struct Leave {
    /// The `Ctrl-\` that was typed last, held back until the next key.
    held: Vec<u8>,
}

impl Leave {
    /// What to pass on of `bytes`, or `None` to leave.
    fn read(&mut self, bytes: &[u8]) -> Option<Vec<u8>> {
        let mut pass = Vec::with_capacity(bytes.len());
        let mut rest = bytes;
        while !rest.is_empty() {
            let key = Key::read(rest);
            let (bytes, after) = rest.split_at(key.len);
            rest = after;
            if key.released && !self.held.is_empty() {
                // The kitty protocol may report that `Ctrl-\` came up.
                self.held.extend_from_slice(bytes);
                continue;
            }
            if !self.held.is_empty() {
                if key.ctrl == Some('n') {
                    return None;
                }
                pass.append(&mut self.held);
            }
            if key.ctrl == Some('\\') && !key.released {
                self.held = bytes.to_vec();
            } else {
                pass.extend_from_slice(bytes);
            }
        }
        Some(pass)
    }
}

/// A key as a terminal sends it, as far as [`Leave`] needs to know it.
struct Key {
    len: usize,
    /// The character pressed with Ctrl alone.
    ctrl: Option<char>,
    released: bool,
}

impl Key {
    fn read(bytes: &[u8]) -> Self {
        let plain = |ctrl| Self {
            len: 1,
            ctrl,
            released: false,
        };
        match bytes {
            [0x1c, ..] => return plain(Some('\\')),
            [0x0e, ..] => return plain(Some('n')),
            [0x1b, b'[', ..] => {}
            _ => return plain(None),
        }
        // `CSI 92;5u` with the kitty protocol, where each number may carry
        // more behind a colon (`92:124;5:1u`), and `CSI 27;5;92~` with
        // xterm's modifyOtherKeys.
        let Some(end) = bytes[2..].iter().position(|b| (0x40..=0x7e).contains(b)) else {
            return plain(None);
        };
        let numbers: Vec<Vec<u32>> = String::from_utf8_lossy(&bytes[2..2 + end])
            .split(';')
            .map(|field| field.split(':').map(|n| n.parse().unwrap_or(0)).collect())
            .collect();
        let field = |i: usize, j: usize| {
            numbers
                .get(i)
                .and_then(|field| field.get(j))
                .copied()
                .unwrap_or(0)
        };
        let (code, modifiers, event) = match bytes[2 + end] {
            b'u' => (field(0, 0), field(1, 0), field(1, 1)),
            b'~' if field(0, 0) == 27 => (field(2, 0), field(1, 0), 0),
            _ => (0, 0, 0),
        };
        // One more than a sum of 1 shift, 2 alt, 4 ctrl, 8 super, 16 hyper,
        // 32 meta, and 64 and 128 for caps lock and num lock.
        let ctrl = modifiers.saturating_sub(1) & 0b11_1111 == 4;
        Self {
            len: 3 + end,
            ctrl: char::from_u32(code).filter(|_| ctrl),
            released: event == 3,
        }
    }
}

/// The screen of this process's terminal while something may be drawn on it.
struct Paper(Arc<Mutex<bool>>);

impl Default for Paper {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(true)))
    }
}

impl Paper {
    fn draw(&self, bytes: &[u8]) {
        draw(&self.0, bytes);
    }
}

impl Drop for Paper {
    fn drop(&mut self) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = false;
    }
}

fn draw(paper: &Mutex<bool>, bytes: &[u8]) {
    let open = paper.lock().unwrap_or_else(PoisonError::into_inner);
    if *open {
        let mut out = io::stdout().lock();
        let _ = out.write_all(bytes).and_then(|()| out.flush());
    }
}

struct Drawn {
    paper: Arc<Mutex<bool>>,
    ended: mpsc::UnboundedSender<Option<String>>,
}

impl TerminalSink for Drawn {
    fn output(&self, bytes: Vec<u8>) {
        draw(&self.paper, &bytes);
    }

    // Another device's size is not this terminal's to take.
    fn state(&self, _: TerminalState) {}

    fn detached(&self, reason: Option<Refusal>) {
        let _ = self.ended.send(reason.map(|refusal| refusal.message));
    }
}

/// Passes the connection's status on, and what is to be stored; the rest is
/// no concern of a terminal.
struct Watch<S>(mpsc::UnboundedSender<Status>, S);

impl<S: Fn(Login) + Send + Sync + 'static> Observer for Watch<S> {
    fn status_changed(&self, status: Status) {
        let _ = self.0.send(status);
    }
    fn machine_changed(&self, _: Machine) {}
    fn notice(&self, _: Notice) {}
    fn session_chat_message(&self, _: String, _: ChatMessage) {}
    fn session_chat_cleared(&self, _: String) {}
    fn notices_seen(&self, _: Vec<u64>) {}
    fn route_changed(&self, _: Route) {}
    fn login_changed(&self, login: Login) {
        (self.1)(login);
    }
    fn device_added(&self, _: DeviceAdded) {}
    fn introduced(&self, _: Vec<Introduced>) {}
    fn asked(&self, _: Option<WantsIn>) {}
    fn let_back(&self, _: mphant_protocol::Introduced) {}
    fn visible(&self, _: Option<String>) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is passed on of keys typed one after another, or that they leave.
    fn passed(keys: &[&[u8]]) -> Option<Vec<u8>> {
        let mut leave = Leave::default();
        let mut all = Vec::new();
        for key in keys {
            all.extend(leave.read(key)?);
        }
        Some(all)
    }

    #[test]
    fn ctrl_backslash_ctrl_n_leaves_however_the_terminal_sends_it() {
        assert_eq!(passed(&[b"ls", b"\x1c", b"\x0e"]), None);
        assert_eq!(passed(&[b"ls\x1c\x0e"]), None, "in one read");
        assert_eq!(passed(&[b"\x1b[92;5u", b"\x1b[110;5u"]), None);
        // Key releases, other layouts' keys and num lock reported too.
        let kitty: [&[u8]; 3] = [b"\x1b[92:124;133:1u", b"\x1b[92;133:3u", b"\x1b[110;133:1u"];
        assert_eq!(passed(&kitty), None);
        assert_eq!(passed(&[b"\x1b[27;5;92~", b"\x1b[27;5;110~"]), None);
    }

    #[test]
    fn any_other_key_after_ctrl_backslash_sends_both() {
        assert_eq!(passed(&[b"\x1c", b"x"]).unwrap(), b"\x1cx");
        assert_eq!(passed(&[b"\x1c", b"\x1c", b"q"]).unwrap(), b"\x1c\x1cq");
        assert_eq!(
            passed(&[b"\x1b[92;5u", b"\x1b[A"]).unwrap(),
            b"\x1b[92;5u\x1b[A"
        );
        // Ctrl-n alone, and with Shift, belong to the session.
        assert_eq!(passed(&[b"\x0e\x1b[<0;3;4M"]).unwrap(), b"\x0e\x1b[<0;3;4M");
        assert_eq!(
            passed(&[b"\x1c", b"\x1b[110;6u"]).unwrap(),
            b"\x1c\x1b[110;6u"
        );
    }

    #[test]
    fn a_light_background_is_known_by_its_colour() {
        assert!(dark(None));
        assert!(dark(Some("15;0")));
        assert!(!dark(Some("0;15")));
        assert!(!dark(Some("0;default;7")));
    }
}
