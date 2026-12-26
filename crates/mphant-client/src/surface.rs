//! A session's terminal for an app whose terminal view can only run a
//! command, as libghostty's surfaces do. The app serves the terminal on a
//! private socket, the view runs `mph attach --pipe <path>`
//! ([`crate::tty::pipe`]), and that carries bytes between the two. They go
//! over the app's own connection to the hub, so the command needs no pairing
//! of its own.
//!
//! The app writes what the terminal shows to the socket as it is; the
//! command writes [`Frame`]s, its size first.

use std::collections::VecDeque;
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;
use std::{env, fs, mem};

use mphant_protocol::{TerminalState, Viewport, hex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{UnixListener, UnixStream};
use tokio::runtime::Handle;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::sleep;

use crate::{Client, Terminal, TerminalSink};

/// The longest path a Unix socket can have on macOS, its end mark aside.
const LONGEST_PATH: usize = 103;

const SIZE: u8 = 0;
const KEYS: u8 = 1;

/// What the command tells the app: a kind byte, the payload's length as a
/// `u32`, big-endian, and the payload.
pub(crate) enum Frame<'a> {
    Size { cols: u16, rows: u16 },
    Keys(&'a [u8]),
}

impl Frame<'_> {
    pub fn write_to(&self, to: &mut impl Write) -> io::Result<()> {
        let (kind, payload) = match self {
            Self::Size { cols, rows } => {
                let size = [cols.to_be_bytes(), rows.to_be_bytes()].concat();
                (SIZE, size)
            }
            Self::Keys(bytes) => (KEYS, bytes.to_vec()),
        };
        let mut frame = Vec::with_capacity(5 + payload.len());
        frame.push(kind);
        frame.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        frame.extend_from_slice(&payload);
        to.write_all(&frame)
    }
}

/// Hears about the terminal beside what it shows, in order, on a thread
/// that is not the caller's.
pub trait SurfaceSink: Send + Sync + 'static {
    fn state(&self, state: TerminalState);
    /// The session ended, or `reason` says why it is not shown. The last
    /// call.
    fn detached(&self, reason: Option<String>);
}

/// A session's terminal, served at [`path`](Self::path) until this is
/// dropped or the session ends. The terminal is shown while the command
/// runs; when that goes away, another one can take its place.
pub struct Surface {
    path: PathBuf,
    served: Arc<Served>,
    task: JoinHandle<()>,
}

impl Surface {
    /// Must be called inside a Tokio runtime with more than one thread.
    pub fn open(
        client: &Arc<Client>,
        session: String,
        dark: bool,
        sink: Arc<dyn SurfaceSink>,
    ) -> io::Result<Self> {
        let path = private_folder()?.join("t");
        let listener = UnixListener::bind(&path)?;
        let served = Arc::new(Served {
            client: Arc::downgrade(client),
            session,
            sink,
            inner: Mutex::new(Inner {
                dark,
                ..Inner::default()
            }),
            closed: watch::Sender::new(false),
        });
        let task = tokio::spawn(serve(listener, served.clone()));
        Ok(Self { path, served, task })
    }

    /// What to give to `mph attach --pipe`.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The terminal's state as last heard; none before that.
    pub fn state(&self) -> Option<TerminalState> {
        self.served.inner().state.clone()
    }

    /// Gives the terminal this size, whichever device had its own. Until
    /// then a size another device gave it stands: the command's own is not
    /// passed on, as the app makes its view as large as the other's.
    pub fn claim(&self, cols: u16, rows: u16) {
        let mut inner = self.served.inner();
        inner.foreign = false;
        inner.missed = None;
        inner.ask((cols, rows));
    }

    /// The app shows terminals light on dark now, or no longer.
    pub fn set_dark(&self, dark: bool) {
        let mut inner = self.served.inner();
        if mem::replace(&mut inner.dark, dark) != dark && !inner.foreign {
            let wanted = inner.wanted;
            inner.ask(wanted);
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        self.task.abort();
        self.served.closed.send_replace(true);
        self.served.inner().terminal = None;
        if let Some(folder) = self.path.parent() {
            let _ = fs::remove_dir_all(folder);
        }
    }
}

struct Served {
    client: Weak<Client>,
    session: String,
    sink: Arc<dyn SurfaceSink>,
    inner: Mutex<Inner>,
    closed: watch::Sender<bool>,
}

#[derive(Default)]
struct Inner {
    /// While a command runs.
    terminal: Option<Terminal>,
    dark: bool,
    state: Option<TerminalState>,
    /// The size asked for last.
    wanted: (u16, u16),
    /// The sizes asked for that the hub has not confirmed.
    asked: VecDeque<(u16, u16)>,
    /// Another device gave the terminal its size.
    foreign: bool,
    /// A size the command had meanwhile that was not that one.
    missed: Option<(u16, u16)>,
    ended: bool,
}

impl Inner {
    fn viewport(&self) -> Viewport {
        Viewport {
            cols: self.wanted.0,
            rows: self.wanted.1,
            dark: self.dark,
        }
    }

    fn ask(&mut self, size: (u16, u16)) {
        self.wanted = size;
        self.asked.push_back(size);
        if let Some(terminal) = &self.terminal {
            terminal.resize(self.viewport());
        }
    }

    /// The command's terminal has this size now.
    fn sized(&mut self, size: (u16, u16)) {
        if self.foreign {
            let theirs = self.state.as_ref().map(|state| (state.cols, state.rows));
            self.missed = (theirs != Some(size)).then_some(size);
        } else if size != self.wanted {
            self.ask(size);
        }
    }

    /// The terminal's size, as the hub says.
    fn confirmed(&mut self, size: (u16, u16)) {
        if let Some(at) = self.asked.iter().position(|asked| *asked == size) {
            self.asked.drain(..=at);
        } else if size != self.wanted {
            self.foreign = true;
            return;
        }
        self.foreign = false;
        if let Some(missed) = self.missed.take() {
            self.sized(missed);
        }
    }
}

impl Served {
    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().expect("surface lock")
    }
}

/// Serves one command after another until the session ends.
async fn serve(listener: UnixListener, served: Arc<Served>) {
    while !served.inner().ended {
        match listener.accept().await {
            Ok((stream, _)) => {
                // However it ends: the command went away.
                let _ = carry(stream, &served).await;
                served.inner().terminal = None;
            }
            // Out of file descriptors; there may be some again.
            Err(_) => sleep(Duration::from_secs(1)).await,
        }
    }
}

/// Passes on what one command says, and shows it the terminal.
async fn carry(stream: UnixStream, served: &Arc<Served>) -> io::Result<()> {
    let (mut from, to) = stream.into_split();
    let mut to = Some(to);
    loop {
        let kind = from.read_u8().await?;
        let payload = payload(&mut from).await?;
        match kind {
            SIZE if payload.len() == 4 => {
                let number = |at| u16::from_be_bytes([payload[at], payload[at + 1]]);
                let size = (number(0), number(2));
                let mut inner = served.inner();
                let Some(to) = to.take() else {
                    inner.sized(size);
                    continue;
                };
                let Some(client) = served.client.upgrade() else {
                    return Ok(());
                };
                inner.wanted = size;
                inner.asked = [size].into();
                inner.foreign = false;
                inner.missed = None;
                let pane = Pane {
                    to: Mutex::new(Some(to)),
                    served: served.clone(),
                    runtime: Handle::current(),
                };
                let viewport = Some(inner.viewport());
                let terminal = client.attach(served.session.clone(), viewport, Arc::new(pane));
                inner.terminal = Some(terminal);
            }
            KEYS => {
                if let Some(terminal) = &served.inner().terminal {
                    terminal.write(payload);
                }
            }
            _ => return Err(io::ErrorKind::InvalidData.into()),
        }
    }
}

async fn payload(from: &mut OwnedReadHalf) -> io::Result<Vec<u8>> {
    /// More than a command reads from its terminal at once.
    const MOST: u32 = 1 << 20;
    let length = from.read_u32().await?;
    if length > MOST {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut payload = vec![0; length as usize];
    from.read_exact(&mut payload).await?;
    Ok(payload)
}

/// The command's side of the terminal while it runs.
struct Pane {
    to: Mutex<Option<OwnedWriteHalf>>,
    served: Arc<Served>,
    runtime: Handle,
}

impl TerminalSink for Pane {
    fn output(&self, bytes: Vec<u8>) {
        let mut to = self.to.lock().expect("pane lock");
        let Some(stream) = to.as_mut() else {
            return;
        };
        // The command may be stopped and read nothing: the app closing the
        // terminal must still end this.
        let mut closed = self.served.closed.subscribe();
        let written = self.runtime.block_on(async {
            tokio::select! {
                written = stream.write_all(&bytes) => written.is_ok(),
                _ = closed.wait_for(|closed| *closed) => false,
            }
        });
        if !written {
            *to = None;
        }
    }

    fn state(&self, state: TerminalState) {
        {
            let mut inner = self.served.inner();
            inner.state = Some(state.clone());
            inner.confirmed((state.cols, state.rows));
        }
        self.served.sink.state(state);
    }

    fn detached(&self, reason: Option<String>) {
        self.served.inner().ended = true;
        // The command ends as its socket does.
        *self.to.lock().expect("pane lock") = None;
        self.served.sink.detached(reason);
    }
}

/// A new folder only this user may enter, short enough for a socket in it.
fn private_folder() -> io::Result<PathBuf> {
    let mut random = [0; 8];
    getrandom::fill(&mut random).map_err(io::Error::other)?;
    let name = format!("mphant-{}", hex::encode(&random));
    let mut folder = env::temp_dir().join(&name);
    if folder.as_os_str().as_bytes().len() + "/t".len() > LONGEST_PATH {
        folder = Path::new("/tmp").join(&name);
    }
    fs::DirBuilder::new().mode(0o700).create(&folder)?;
    Ok(folder)
}
