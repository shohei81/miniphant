//! The hub's side of the [host](crate::host).

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::process::{Child, Command};
use tokio::sync::{mpsc, oneshot};
use tokio::time::{Instant, sleep, timeout};

use crate::Size;
use crate::place::Place;
use crate::pty::lead_session;
use crate::wire::{self, Label, Order, Reply, Request, Role, VERSION, WELCOME};

/// How long a host may take to start, and to end.
const START: Duration = Duration::from_secs(10);
const END: Duration = Duration::from_secs(20);
/// How long it may take to answer: it does nothing that takes long.
const ANSWER: Duration = Duration::from_secs(5);
const PAUSE: Duration = Duration::from_millis(20);
/// When to try again after a host found that there was one.
const AGAIN: Duration = Duration::from_millis(200);
/// How many events wait for a hub that is busy. Then the host waits, and
/// the programs with it.
const EVENTS: usize = 8;

/// The connection to the process that holds the terminals. It closes when
/// every clone of it, or the receiver of its events, is dropped; the
/// terminals go on.
#[derive(Clone)]
pub struct Host {
    orders: mpsc::UnboundedSender<Given>,
    socket: PathBuf,
    pid: u32,
}

/// What the connection is given to do.
enum Given {
    Order(Order),
    /// Tells that all before it is written.
    Written(oneshot::Sender<()>),
}

/// A terminal to open.
#[derive(Debug, Clone)]
pub struct Open {
    /// The program and its arguments. Looked up in the host's `PATH` unless
    /// it is a path.
    pub argv: Vec<String>,
    /// Set on top of the host's own environment, which is that of the hub
    /// that started it, without what tells of the terminal that hub ran in.
    pub env: Vec<(String, String)>,
    pub cwd: PathBuf,
    pub size: Size,
    pub labels: BTreeMap<String, String>,
    /// The id of a terminal that has exited, for this one to have. When there is
    /// one with it, that is the answer and nothing is started, but by older hosts,
    /// which give a new id.
    pub again: Option<u64>,
}

/// What the host tells the hub.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostEvent {
    /// A terminal there is: at first each one the host held already, later
    /// each one that is opened, before anything else about it.
    Held(Held),
    /// Every terminal that was there when the hub connected has been told.
    Ready,
    /// `bytes` were printed; `offset` is where they start in all the
    /// terminal ever printed.
    Output {
        id: u64,
        offset: u64,
        bytes: Vec<u8>,
    },
    /// The process group in the foreground is another one now; `pid` is the
    /// process that leads it.
    Foreground { id: u64, pid: u32 },
    /// Something in the terminal called [`report`].
    Labelled { id: u64, key: String, value: String },
    /// The terminal's first program ended, and the terminal with it.
    Exited { id: u64 },
    /// The connection is lost, or another hub took it over. The last event.
    Gone,
}

/// A terminal the host holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    pub id: u64,
    /// Its first program, which leads its session.
    pub pid: u32,
    pub size: Size,
    pub labels: BTreeMap<String, String>,
    /// In seconds since the Unix epoch.
    pub started_at: u64,
    /// The last checkpoint and what was printed since: feed it to a new
    /// screen of this size.
    pub replay: Vec<u8>,
    /// How many bytes at the end of `replay` no hub was sent before. Queries
    /// in them still wait for an answer; those before were answered.
    pub fresh: usize,
    /// How much the terminal ever printed: where the next output starts.
    pub offset: u64,
}

/// The host that runs speaks another version of the protocol. It is left
/// alone: ending it would end the programs it holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Incompatible {
    pub host: u32,
    pub hub: u32,
    /// The host's process.
    pub pid: u32,
}

impl std::fmt::Display for Incompatible {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "the process that holds the terminals speaks version {} of its protocol, this hub version {}",
            self.host, self.hub
        )
    }
}

impl std::error::Error for Incompatible {}

impl Host {
    /// Connects to the host of `home`. Starts one when none answers, with
    /// the command `start` (its program an absolute path), which must run
    /// [`serve`](crate::host::serve) for the same home; it is detached, so it
    /// outlives this process. A hub that was connected before loses the
    /// connection. Fails with [`Incompatible`] when the host is of another
    /// version.
    pub async fn connect(
        home: &Path,
        start: &[OsString],
    ) -> Result<(Host, mpsc::Receiver<HostEvent>)> {
        let place = Place::prepare(home)?;
        let deadline = Instant::now() + START;
        let mut started: Option<Started> = None;
        let (stream, pid) = loop {
            if let Some(linked) = greet(&place.socket, Role::Link).await? {
                break linked;
            }
            match &mut started {
                None => started = Some(Started::launch(start, &place)?),
                Some(host) => match host.child.try_wait()? {
                    None => {}
                    // There is another one, started by another hub at the
                    // same time, which answers soon; or about to end.
                    Some(status) if status.success() => {
                        if host.at.elapsed() > AGAIN {
                            started = Some(Started::launch(start, &place)?);
                        }
                    }
                    Some(status) => bail!("{}", host.failure(&format!("it ended with {status}"))),
                },
            }
            if let Some(host) = &started
                && Instant::now() > deadline
            {
                bail!("{}", host.failure("it does not answer"));
            }
            sleep(PAUSE).await;
        };
        if let Some(mut host) = started {
            tokio::spawn(async move { host.child.wait().await });
        }

        let (orders, mut given) = mpsc::unbounded_channel();
        let (events, heard) = mpsc::channel(EVENTS);
        let (mut from, mut to) = stream.into_split();
        tokio::spawn(async move {
            let write = async {
                while let Some(next) = given.recv().await {
                    let order = match next {
                        Given::Order(order) => order,
                        Given::Written(told) => {
                            let _ = told.send(());
                            continue;
                        }
                    };
                    let Ok(frame) = order.frame() else {
                        continue;
                    };
                    if to.write_all(&frame).await.is_err() {
                        break;
                    }
                }
            };
            let read = async {
                while let Ok(Some(frame)) = wire::read_frame(&mut from).await {
                    match wire::read_event(frame) {
                        Ok(Some(event)) => {
                            if events.send(event).await.is_err() {
                                break;
                            }
                        }
                        Ok(None) => {}
                        Err(_) => break,
                    }
                }
            };
            // Writing ends when the hub let go of the host.
            tokio::select! {
                () = write => {}
                () = read => {}
                () = events.closed() => {}
            }
            // So that a `Host` in use knows before the hub does.
            drop(given);
            let _ = events.send(HostEvent::Gone).await;
        });
        let socket = place.socket;
        let host = Host {
            orders,
            socket,
            pid,
        };
        Ok((host, heard))
    }

    /// The host's process.
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Whether the connection is lost.
    pub fn is_lost(&self) -> bool {
        self.orders.is_closed()
    }

    /// Opens a terminal and returns its id: one that was never used before,
    /// unless it was asked for [`again`](Open::again).
    /// Does not wait for the hub to take events.
    pub async fn open(&self, open: Open) -> Result<u64> {
        if self.orders.is_closed() {
            bail!("the connection to the terminal host is lost");
        }
        let request = Request::Open {
            argv: open.argv,
            env: open.env,
            cwd: open.cwd,
            size: open.size,
            labels: open.labels,
            again: open.again,
        };
        match ask(&self.socket, &request).await? {
            Some((Reply::Opened(id), _)) => Ok(id),
            Some((Reply::Failed(reason), _)) => bail!(reason),
            Some(_) => bail!("the terminal host gave another answer"),
            None => bail!("the terminal host does not answer"),
        }
    }

    /// Types `bytes` into the terminal.
    pub fn write(&self, id: u64, bytes: Vec<u8>) {
        self.order(Order::Write { id, bytes });
    }

    pub fn resize(&self, id: u64, size: Size) {
        self.order(Order::Resize { id, size });
    }

    /// Ends the terminal and every program in its session: SIGHUP, and
    /// SIGKILL for what is left after three seconds.
    pub fn close(&self, id: u64) {
        self.order(Order::Close { id });
    }

    /// Remembers something about the terminal for a later hub, or forgets it.
    pub fn label(&self, id: u64, key: &str, value: Option<&str>) {
        self.order(Order::Label(Label {
            id,
            key: key.to_owned(),
            value: value.map(str::to_owned),
        }));
    }

    /// Replaces what is kept of the output before `offset` with `state`, see
    /// [`Screen::checkpoint`](crate::Screen::checkpoint). One longer than
    /// 7 MiB is not kept. Worth doing after a resize as well: a replay has
    /// no word of the size its bytes were printed for.
    pub fn checkpoint(&self, id: u64, offset: u64, state: Vec<u8>) {
        self.order(Order::Checkpoint { id, offset, state });
    }

    /// Comes back once the host was given all that was ordered so far, or is
    /// gone. A process that ends without this may take its last orders along.
    pub async fn written(&self) {
        let (told, written) = oneshot::channel();
        if self.orders.send(Given::Written(told)).is_ok() {
            let _ = written.await;
        }
    }

    fn order(&self, order: Order) {
        // Without a connection there is a `HostEvent::Gone` to act on.
        let _ = self.orders.send(Given::Order(order));
    }
}

/// Connects and says what for. None when no host answers, or one that is
/// just ending. Returns the host's process too.
async fn greet(socket: &Path, role: Role) -> Result<Option<(UnixStream, u32)>> {
    let mut stream = match UnixStream::connect(socket).await {
        Ok(stream) => stream,
        Err(error) if is_nobody(error.kind()) => return Ok(None),
        Err(error) => return Err(error).with_context(|| socket.display().to_string()),
    };
    let mut welcome = [0; WELCOME];
    let greeted = timeout(ANSWER, async {
        stream.write_all(&wire::greeting(role)).await?;
        stream.read_exact(&mut welcome).await
    });
    match greeted.await.context("the terminal host does not answer")? {
        Ok(_) => {}
        Err(error) if is_nobody(error.kind()) => return Ok(None),
        Err(error) => return Err(error).with_context(|| socket.display().to_string()),
    }
    let (host, pid) = wire::read_welcome(&welcome)?;
    if host != VERSION && role != Role::Stop {
        return Err(Incompatible {
            host,
            hub: VERSION,
            pid,
        }
        .into());
    }
    Ok(Some((stream, pid)))
}

/// Whether an error means that nobody listens, or not any more.
fn is_nobody(kind: ErrorKind) -> bool {
    matches!(
        kind,
        ErrorKind::NotFound
            | ErrorKind::ConnectionRefused
            | ErrorKind::ConnectionReset
            | ErrorKind::BrokenPipe
            | ErrorKind::NotConnected
            | ErrorKind::UnexpectedEof
    )
}

/// Asks the host something beside the connection of the hub. Returns the
/// host's process too.
async fn ask(socket: &Path, request: &Request) -> Result<Option<(Reply, u32)>> {
    let Some((mut stream, pid)) = greet(socket, Role::Ask).await? else {
        return Ok(None);
    };
    let asked = timeout(ANSWER, async {
        stream.write_all(&wire::message(request)?).await?;
        wire::read_message(wire::read_frame(&mut stream).await?)
    });
    let reply = asked.await.context("the terminal host does not answer")??;
    Ok(Some((reply, pid)))
}

/// A host this hub started.
struct Started {
    child: Child,
    at: Instant,
    log: PathBuf,
    /// How long the log was before.
    logged: usize,
}

impl Started {
    fn launch(start: &[OsString], place: &Place) -> Result<Self> {
        let (program, arguments) = start.split_first().context("no command to start a host")?;
        let path = place.log();
        let log = File::options()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(&path)
            .with_context(|| path.display().to_string())?;
        let mut command = Command::new(program);
        command
            .args(arguments)
            // No folder is kept from being removed.
            .current_dir("/")
            .stdin(Stdio::null())
            .stdout(Stdio::null());
        let logged = log.metadata()?.len() as usize;
        command.stderr(log);
        // SAFETY: only calls what may be called between fork and exec.
        unsafe {
            command.pre_exec(lead_session);
        }
        let child = command
            .spawn()
            .with_context(|| format!("cannot start {}", program.display()))?;
        Ok(Self {
            child,
            at: Instant::now(),
            log: path,
            logged,
        })
    }

    /// Why there is no host, with what it said itself.
    fn failure(&self, reason: &str) -> String {
        let log = fs::read(&self.log).unwrap_or_default();
        let said = String::from_utf8_lossy(log.get(self.logged..).unwrap_or_default());
        match said.trim() {
            "" => format!("the terminal host did not start: {reason}"),
            said => format!("the terminal host did not start: {reason}: {said}"),
        }
    }
}

/// What a host says of itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Running {
    pub pid: u32,
    pub terminals: Vec<u64>,
}

/// The host of `home`, without starting one or taking it from its hub. None
/// when none answers; [`Incompatible`] for one of another version.
pub async fn running(home: &Path) -> Result<Option<Running>> {
    let Some(place) = Place::find(home)? else {
        return Ok(None);
    };
    match ask(&place.socket, &Request::Terminals).await? {
        Some((Reply::Terminals(terminals), pid)) => Ok(Some(Running { pid, terminals })),
        Some(_) => bail!("the terminal host gave another answer"),
        None => Ok(None),
    }
}

/// Ends every terminal of `home` as [`Host::close`] does, and then its host,
/// also one of another version. Returns once it is gone, also when there was
/// none.
pub async fn stop(home: &Path) -> Result<()> {
    let Some(place) = Place::find(home)? else {
        return Ok(());
    };
    let stopped = timeout(END, async {
        if let Some((mut stream, _)) = greet(&place.socket, Role::Stop).await? {
            // Nothing more is said; the connection closes with the host.
            let _ = stream.read(&mut [0]).await;
        }
        while place.lock()?.is_none() {
            sleep(PAUSE).await;
        }
        Ok(())
    });
    stopped.await.context("the terminal host does not end")?
}

/// Where the host of `home` listens, which the programs in its terminals have in
/// their environment as `MPHANT_TERMINAL_SOCKET`. None when none ever ran.
pub fn socket(home: &Path) -> Option<PathBuf> {
    Some(Place::find(home).ok()??.socket)
}

/// Labels terminal `id` from inside it, for the hub to hear as
/// [`HostEvent::Labelled`]. `socket` and `id` are in the terminal's
/// environment, as `MPHANT_TERMINAL_SOCKET` and `MPHANT_SESSION`. Blocks
/// until the host has it, at most a few seconds.
pub fn report(socket: &Path, id: u64, key: &str, value: &str) -> Result<()> {
    let mut stream = std::os::unix::net::UnixStream::connect(socket)
        .with_context(|| socket.display().to_string())?;
    stream.set_read_timeout(Some(ANSWER))?;
    stream.set_write_timeout(Some(ANSWER))?;
    let request = Request::Report(Label {
        id,
        key: key.to_owned(),
        value: Some(value.to_owned()),
    });
    stream.write_all(&wire::greeting(Role::Ask))?;
    let mut welcome = [0; WELCOME];
    stream.read_exact(&mut welcome)?;
    let (host, pid) = wire::read_welcome(&welcome)?;
    if host != VERSION {
        return Err(Incompatible {
            host,
            hub: VERSION,
            pid,
        }
        .into());
    }
    stream.write_all(&wire::message(&request)?)?;
    match wire::read_message(wire::read_frame_blocking(&mut stream)?)? {
        Reply::Reported => Ok(()),
        Reply::Failed(reason) => bail!(reason),
        _ => bail!("the terminal host gave another answer"),
    }
}
