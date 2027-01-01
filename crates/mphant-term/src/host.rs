//! The process that holds the terminals, so that programs outlive the hub.
//!
//! It is small on purpose: what is not in it needs no update, and an update
//! of it ends every program. So it only moves bytes. What a terminal shows,
//! what runs in it and what it is called is the hub's business; the host
//! remembers for the next hub what the last one gave it.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs::{self, Permissions};
use std::io::ErrorKind;
use std::os::fd::OwnedFd;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use tokio::io::unix::AsyncFd;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::process::Child;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc, watch};
use tokio::task::{JoinSet, spawn_blocking};
use tokio::time::{Instant, sleep, timeout};

use crate::place::Place;
use crate::pty::{self, Program, Pty};
use crate::wire::{self, GREETING, Label, Order, Reply, Request, Role};
use crate::{Held, HostEvent, Size};

/// How long the host stays when there is nothing to hold and nobody to hold
/// it for.
const IDLE: Duration = Duration::from_secs(60);
/// What programs have to end by themselves when their terminal is closed.
const GRACE: Duration = Duration::from_secs(3);
/// How often to look which process group is in the foreground.
const LOOK: Duration = Duration::from_millis(500);
/// How long who connects may take to say what for.
const PATIENCE: Duration = Duration::from_secs(5);

/// The most read from a terminal at once.
const CHUNK: usize = 32 << 10;
/// The most output on its way to the hub, of all terminals together. When
/// the hub does not take it, programs wait. Little, as whatever is echoed to
/// the user comes behind it.
const UNREAD: usize = 4 * CHUNK;
/// The most kept of a terminal: the hub's last checkpoint and the output
/// since then.
const KEPT: usize = 8 << 20;
/// The longest checkpoint, so that there is always room for output.
const LONGEST_STATE: usize = KEPT - (1 << 20);
/// The most input kept for a program that does not read it.
const UNWRITTEN: usize = 4 << 20;
/// How much output of a program that ended is still taken.
const LAST_WORDS: usize = 1 << 20;

/// Holds terminals for the hub of `home` until a minute after the last of
/// them ended and the last hub left. Returns at once when another process
/// does so already. Run it as a process of its own: see
/// [`Host::connect`](crate::Host::connect).
pub async fn serve(home: &Path) -> Result<()> {
    serve_for(home, IDLE).await
}

pub(crate) async fn serve_for(home: &Path, idle: Duration) -> Result<()> {
    let place = Place::prepare(home)?;
    let Some(lock) = place.lock()? else {
        return Ok(());
    };
    // With the lock, a socket that is there is a dead one's.
    let socket = place.socket.clone();
    let named = || socket.display().to_string();
    match fs::remove_file(&socket) {
        Err(error) if error.kind() != ErrorKind::NotFound => {
            return Err(error).with_context(named);
        }
        _ => {}
    }
    let listener = UnixListener::bind(&socket).with_context(named)?;
    fs::set_permissions(&socket, Permissions::from_mode(0o600)).with_context(named)?;

    let keeper = Arc::new(Keeper {
        place: Mutex::new(place),
        socket: socket.clone(),
        state: Mutex::default(),
        changed: watch::Sender::new(()),
    });
    let mut tasks = JoinSet::new();
    tasks.spawn(keeper.clone().watch_foreground());
    let mut done = pin!(keeper.done(idle));
    loop {
        tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok((stream, _)) => {
                    tasks.spawn(keeper.clone().serve_one(stream));
                }
                // Out of descriptors, most likely. Asking again at once
                // would not help.
                Err(_) => sleep(LOOK).await,
            },
            Some(_) = tasks.join_next() => {}
            () = &mut done => break,
        }
    }
    // The next host may only come once the socket is gone, or it would lose
    // its own.
    let _ = fs::remove_file(&socket);
    tasks.shutdown().await;
    drop(lock);
    Ok(())
}

struct Keeper {
    /// Locked while it gives a number.
    place: Mutex<Place>,
    socket: PathBuf,
    /// Never locked for what takes its time: every terminal's output and
    /// input goes by here.
    state: Mutex<State>,
    /// Told whenever a terminal or the hub comes or goes.
    changed: watch::Sender<()>,
}

#[derive(Default)]
struct State {
    terminals: BTreeMap<u64, Terminal>,
    hub: Option<Hub>,
    /// How many hubs there were.
    hubs: u64,
    /// Terminals that are not among them yet.
    opening: usize,
    /// The ids some of those are to have again.
    again: BTreeSet<u64>,
    /// Closed terminals whose programs have not all ended.
    ending: usize,
    /// The host ends; it takes nothing on any more.
    leaving: bool,
}

struct Hub {
    number: u64,
    events: mpsc::UnboundedSender<Outgoing>,
    /// For how many bytes of output there is room on the way. Closed when
    /// the hub is gone.
    room: Arc<Semaphore>,
}

struct Outgoing {
    frame: Vec<u8>,
    /// Given back once the frame is written.
    _room: Option<OwnedSemaphorePermit>,
}

struct Terminal {
    pid: u32,
    size: Size,
    labels: BTreeMap<String, String>,
    started_at: u64,
    master: Arc<AsyncFd<OwnedFd>>,
    input: mpsc::UnboundedSender<Vec<u8>>,
    unwritten: Arc<AtomicUsize>,
    kept: Kept,
    foreground: u32,
    closing: watch::Sender<bool>,
}

impl Keeper {
    fn state(&self) -> MutexGuard<'_, State> {
        // What went wrong in one task must not end all programs.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Returns when the host has nothing to do any more.
    async fn done(&self, idle: Duration) {
        let mut changed = self.changed.subscribe();
        loop {
            changed.borrow_and_update();
            let patience = self.state().patience(idle);
            let Some(patience) = patience else {
                let _ = changed.changed().await;
                continue;
            };
            tokio::select! {
                _ = changed.changed() => {}
                () = sleep(patience) => {
                    let mut state = self.state();
                    if state.patience(idle).is_some() {
                        state.leaving = true;
                        return;
                    }
                }
            }
        }
    }

    async fn watch_foreground(self: Arc<Self>) {
        let mut changed = self.changed.subscribe();
        loop {
            changed.borrow_and_update();
            let idle = {
                let state = self.state();
                state.hub.is_none() || state.terminals.is_empty()
            };
            if idle {
                let _ = changed.changed().await;
            } else {
                sleep(LOOK).await;
                self.state().look();
            }
        }
    }

    async fn serve_one(self: Arc<Self>, mut stream: UnixStream) {
        let mut greeting = [0; GREETING];
        let greeted = timeout(PATIENCE, stream.read_exact(&mut greeting)).await;
        if !matches!(greeted, Ok(Ok(_))) || stream.write_all(&wire::welcome()).await.is_err() {
            return;
        }
        match wire::read_greeting(&greeting) {
            Some(Role::Link) => self.link(stream).await,
            Some(Role::Ask) => {
                let _ = self.ask(stream).await;
            }
            Some(Role::Stop) => {
                self.stop();
                // The connection stays until the host is gone.
                std::future::pending().await
            }
            None => {}
        }
    }

    fn stop(self: &Arc<Self>) {
        let mut state = self.state();
        state.leaving = true;
        let ids: Vec<u64> = state.terminals.keys().copied().collect();
        for id in ids {
            self.close(&mut state, id);
        }
        drop(state);
        self.changed.send_replace(());
    }

    async fn ask(self: Arc<Self>, mut stream: UnixStream) -> Result<()> {
        let frame = timeout(PATIENCE, wire::read_frame(&mut stream)).await??;
        let reply = match wire::read_message(frame) {
            Ok(request) => self.answer(request).await,
            Err(error) => Reply::Failed(format!("{error:#}")),
        };
        stream.write_all(&wire::message(&reply)?).await?;
        Ok(())
    }

    async fn answer(self: &Arc<Self>, request: Request) -> Reply {
        match request {
            Request::Open {
                argv,
                env,
                cwd,
                size,
                labels,
                again,
            } => {
                if let Some(id) = again
                    && !self.reserve(id).await
                {
                    return Reply::Opened(id);
                }
                let keeper = self.clone();
                let open = move || keeper.open(&argv, &env, &cwd, size, labels, again);
                let opened = spawn_blocking(open).await;
                if let Some(id) = again {
                    self.state().again.remove(&id);
                    self.changed.send_replace(());
                }
                match opened.map_err(Into::into).flatten() {
                    Ok(id) => Reply::Opened(id),
                    Err(error) => Reply::Failed(format!("{error:#}")),
                }
            }
            Request::Report(Label { id, key, value }) => {
                let mut state = self.state();
                let Some(terminal) = state.terminals.get_mut(&id) else {
                    return Reply::Failed(format!("there is no terminal {id}"));
                };
                let value = value.unwrap_or_default();
                terminal.labels.insert(key.clone(), value.clone());
                state.tell(&HostEvent::Labelled { id, key, value });
                Reply::Reported
            }
            Request::Terminals => {
                Reply::Terminals(self.state().terminals.keys().copied().collect())
            }
        }
    }

    /// Sees to it that nobody else opens the terminal `id` until this one is there.
    /// False when it is there already: a hub that was killed right after it asked
    /// for it does not know, nor does the next one, which asks for it again.
    async fn reserve(&self, id: u64) -> bool {
        let mut changed = self.changed.subscribe();
        loop {
            changed.borrow_and_update();
            {
                let mut state = self.state();
                if state.terminals.contains_key(&id) {
                    return false;
                }
                if state.again.insert(id) {
                    return true;
                }
            }
            let _ = changed.changed().await;
        }
    }

    /// Opens a terminal: see [`crate::Host::open`]. Blocks while the number is
    /// written down and the program started.
    fn open(
        self: &Arc<Self>,
        argv: &[String],
        env: &[(String, String)],
        cwd: &Path,
        size: Size,
        labels: BTreeMap<String, String>,
        again: Option<u64>,
    ) -> Result<u64> {
        {
            let mut state = self.state();
            if state.leaving {
                bail!("the terminal host is about to end");
            }
            state.opening += 1;
        }
        let started = self.start(argv, env, cwd, size, again);
        let mut state = self.state();
        state.opening -= 1;
        let opened = started.and_then(|(id, pty)| {
            self.hold(&mut state, id, pty, size, labels)?;
            Ok(id)
        });
        drop(state);
        self.changed.send_replace(());
        opened
    }

    /// Starts a program in a terminal that nobody knows of yet, and gives it
    /// its number.
    fn start(
        &self,
        argv: &[String],
        env: &[(String, String)],
        cwd: &Path,
        size: Size,
        again: Option<u64>,
    ) -> Result<(u64, Pty)> {
        let id = {
            let place = self.place.lock();
            let mut place = place.unwrap_or_else(PoisonError::into_inner);
            match again.filter(|id| place.was_given(*id)) {
                Some(id) => id,
                None => place.next_id()?,
            }
        };
        let pty = pty::spawn(&Program {
            id,
            socket: &self.socket,
            argv,
            env,
            cwd,
            size,
        })?;
        Ok((id, pty))
    }

    /// Takes a new terminal among the others.
    fn hold(
        self: &Arc<Self>,
        state: &mut State,
        id: u64,
        pty: Pty,
        size: Size,
        labels: BTreeMap<String, String>,
    ) -> Result<()> {
        let (input, typed) = mpsc::unbounded_channel();
        let mut terminal = Terminal {
            pid: pty.child.id().context("the program is gone")?,
            size,
            labels,
            started_at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |since| since.as_secs()),
            // SAFETY: the descriptor is open, and owned until it is dropped.
            master: Arc::new(unsafe { AsyncFd::register(pty.master) }?),
            input,
            unwritten: Arc::default(),
            kept: Kept::default(),
            foreground: 0,
            closing: watch::Sender::new(false),
        };
        let pump = Pump {
            id,
            keeper: self.clone(),
            master: terminal.master.clone(),
            _slave: pty.slave,
            child: pty.child,
            closing: terminal.closing.subscribe(),
        };
        let typing = write_all(terminal.master.clone(), typed, terminal.unwritten.clone());
        state.tell(&HostEvent::Held(terminal.held(id)));
        state.terminals.insert(id, terminal);
        tokio::spawn(pump.run(typing));
        if state.leaving {
            // The others were closed while it opened.
            self.close(state, id);
        }
        Ok(())
    }

    /// Ends a terminal: see [`crate::Host::close`].
    fn close(self: &Arc<Self>, state: &mut State, id: u64) {
        let Some(terminal) = state.terminals.get(&id) else {
            return;
        };
        if terminal.closing.send_replace(true) {
            return;
        }
        state.ending += 1;
        let keeper = self.clone();
        let leader = terminal.pid;
        tokio::spawn(async move {
            end_session(leader).await;
            keeper.state().ending -= 1;
            keeper.changed.send_replace(());
        });
    }

    async fn link(self: Arc<Self>, stream: UnixStream) {
        let (mut from, mut to) = stream.into_split();
        let (events, mut outgoing) = mpsc::unbounded_channel::<Outgoing>();
        let room = Arc::new(Semaphore::new(UNREAD));
        let Some(number) = self.state().receive(events, room.clone()) else {
            return;
        };
        self.changed.send_replace(());

        let write = async {
            while let Some(outgoing) = outgoing.recv().await {
                if to.write_all(&outgoing.frame).await.is_err() {
                    break;
                }
            }
        };
        let read = async {
            while let Ok(Some(frame)) = wire::read_frame(&mut from).await {
                match Order::read(frame) {
                    Ok(Some(order)) => self.carry_out(number, order),
                    Ok(None) => {}
                    Err(_) => break,
                }
            }
        };
        let replaced = async {
            let mut changed = self.changed.subscribe();
            loop {
                changed.borrow_and_update();
                if !self.state().is_linked(number) {
                    break;
                }
                let _ = changed.changed().await;
            }
        };
        // Writing alone would not end when another hub takes over because
        // this one hangs.
        tokio::select! {
            () = write => {}
            () = read => {}
            () = replaced => {}
        }
        room.close();
        self.state().hub.take_if(|hub| hub.number == number);
        self.changed.send_replace(());
    }

    fn carry_out(self: &Arc<Self>, hub: u64, order: Order) {
        let mut state = self.state();
        if !state.is_linked(hub) {
            return;
        }
        let terminals = &mut state.terminals;
        match order {
            Order::Write { id, bytes } => {
                if let Some(terminal) = terminals.get_mut(&id)
                    && terminal.unwritten.load(Ordering::Relaxed) + bytes.len() <= UNWRITTEN
                {
                    terminal.unwritten.fetch_add(bytes.len(), Ordering::Relaxed);
                    let _ = terminal.input.send(bytes);
                }
            }
            Order::Resize { id, size } => {
                if let Some(terminal) = terminals.get_mut(&id)
                    && pty::resize(terminal.master.get_ref(), size).is_ok()
                {
                    terminal.size = size;
                }
            }
            Order::Close { id } => self.close(&mut state, id),
            Order::Label(Label { id, key, value }) => {
                if let Some(terminal) = terminals.get_mut(&id) {
                    match value {
                        Some(value) => terminal.labels.insert(key, value),
                        None => terminal.labels.remove(&key),
                    };
                }
            }
            Order::Checkpoint { id, offset, state } => {
                if let Some(terminal) = terminals.get_mut(&id) {
                    terminal.kept.checkpoint(offset, state);
                }
            }
        }
    }

    /// Waits until there is room for a chunk on the way to the hub. None
    /// without a hub, or when nobody wants the output any more.
    async fn room(&self, closing: &mut watch::Receiver<bool>) -> Option<OwnedSemaphorePermit> {
        let room = self.state().hub.as_ref()?.room.clone();
        tokio::select! {
            room = room.acquire_many_owned(CHUNK as u32) => room.ok(),
            _ = closing.wait_for(|closing| *closing) => None,
        }
    }
}

impl State {
    /// How long the host still waits for something to do; None while it has
    /// something.
    fn patience(&self, idle: Duration) -> Option<Duration> {
        if !self.terminals.is_empty() || self.opening + self.ending > 0 {
            None
        } else if self.leaving {
            Some(Duration::ZERO)
        } else {
            self.hub.is_none().then_some(idle)
        }
    }

    /// Tells a new hub of all there is and has it take over from the one
    /// before. Returns its number.
    fn receive(
        &mut self,
        events: mpsc::UnboundedSender<Outgoing>,
        room: Arc<Semaphore>,
    ) -> Option<u64> {
        if self.leaving {
            return None;
        }
        self.hubs += 1;
        self.hub = Some(Hub {
            number: self.hubs,
            events,
            room,
        });
        let held: Vec<Held> = (self.terminals.iter_mut())
            .map(|(id, terminal)| {
                terminal.foreground = 0;
                terminal.held(*id)
            })
            .collect();
        for held in held {
            self.tell(&HostEvent::Held(held));
        }
        self.look();
        self.tell(&HostEvent::Ready);
        Some(self.hubs)
    }

    /// Whether this is still the hub to talk to.
    fn is_linked(&self, number: u64) -> bool {
        self.hub.as_ref().is_some_and(|hub| hub.number == number)
    }

    fn tell(&self, event: &HostEvent) {
        if let Some(hub) = &self.hub {
            hub.tell(event, None);
        }
    }

    /// Reports the terminals that have another process group in the
    /// foreground than before.
    fn look(&mut self) {
        let Some(hub) = &self.hub else {
            return;
        };
        for (id, terminal) in &mut self.terminals {
            if let Some(pid) = pty::foreground(terminal.master.get_ref())
                && pid != terminal.foreground
            {
                terminal.foreground = pid;
                hub.tell(&HostEvent::Foreground { id: *id, pid }, None);
            }
        }
    }
}

impl Hub {
    fn tell(&self, event: &HostEvent, room: Option<OwnedSemaphorePermit>) {
        // A hub that is gone is noticed where its connection is read.
        if let Ok(Some(frame)) = wire::event_frame(event) {
            let _ = self.events.send(Outgoing { frame, _room: room });
        }
    }
}

impl Terminal {
    /// What a hub is told that hears of it for the first time.
    fn held(&mut self, id: u64) -> Held {
        Held {
            id,
            pid: self.pid,
            size: self.size,
            labels: self.labels.clone(),
            started_at: self.started_at,
            replay: self.kept.replay(),
            fresh: self.kept.take_fresh(),
            offset: self.kept.end,
        }
    }
}

/// Reads what a terminal's programs print, until the first of them ends.
struct Pump {
    id: u64,
    keeper: Arc<Keeper>,
    master: Arc<AsyncFd<OwnedFd>>,
    _slave: OwnedFd,
    child: Child,
    closing: watch::Receiver<bool>,
}

impl Pump {
    async fn run(mut self, typing: impl Future<Output = ()> + Send + 'static) {
        let typing = tokio::spawn(typing);
        self.read().await;
        // It may wait for a program that never reads.
        typing.abort();
        let mut state = self.keeper.state();
        state.terminals.remove(&self.id);
        state.tell(&HostEvent::Exited { id: self.id });
        drop(state);
        self.keeper.changed.send_replace(());
    }

    async fn read(&mut self) {
        let mut buffer = vec![0; CHUNK];
        loop {
            let ready = tokio::select! {
                // What it printed is taken before it is called ended.
                biased;
                ready = self.master.readable() => ready,
                _ = self.child.wait() => break,
            };
            let Ok(mut ready) = ready else {
                break;
            };
            let room = self.keeper.room(&mut self.closing).await;
            match ready.try_io(|master| pty::read(master.get_ref(), &mut buffer)) {
                Ok(Ok(length)) if length > 0 => self.take(&buffer[..length], room),
                Ok(Err(error)) if error.kind() == ErrorKind::Interrupted => {}
                // The terminal ended, which it does with its first program.
                Ok(_) => break,
                // There was nothing to read after all.
                Err(_) => {}
            }
        }
        let _ = self.child.wait().await;
        let mut taken = 0;
        while taken < LAST_WORDS {
            let room = self.keeper.room(&mut self.closing).await;
            match pty::read(self.master.get_ref(), &mut buffer) {
                Ok(length) if length > 0 => {
                    taken += length;
                    self.take(&buffer[..length], room);
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                _ => break,
            }
        }
    }

    fn take(&self, bytes: &[u8], room: Option<OwnedSemaphorePermit>) {
        if *self.closing.borrow() {
            return;
        }
        let mut state = self.keeper.state();
        let State { terminals, hub, .. } = &mut *state;
        let Some(terminal) = terminals.get_mut(&self.id) else {
            return;
        };
        let offset = terminal.kept.end;
        terminal.kept.record(bytes);
        if let Some(hub) = hub {
            let event = HostEvent::Output {
                id: self.id,
                offset,
                bytes: bytes.to_vec(),
            };
            hub.tell(&event, room.and_then(|mut room| room.split(bytes.len())));
            terminal.kept.take_fresh();
        }
    }
}

/// Types into a terminal, as fast as its program reads.
async fn write_all(
    master: Arc<AsyncFd<OwnedFd>>,
    mut typed: mpsc::UnboundedReceiver<Vec<u8>>,
    unwritten: Arc<AtomicUsize>,
) {
    while let Some(bytes) = typed.recv().await {
        let mut rest = &bytes[..];
        while !rest.is_empty() {
            let Ok(mut ready) = master.writable().await else {
                return;
            };
            match ready.try_io(|master| pty::write(master.get_ref(), rest)) {
                Ok(Ok(length)) => rest = &rest[length..],
                Ok(Err(error)) if error.kind() == ErrorKind::Interrupted => {}
                Ok(Err(_)) => return,
                Err(_) => {}
            }
        }
        unwritten.fetch_sub(bytes.len(), Ordering::Relaxed);
    }
}

/// Asks every program of a session to end, and ends those that do not.
async fn end_session(leader: u32) {
    const PAUSE: Duration = Duration::from_millis(50);
    let deadline = Instant::now() + GRACE;
    // One that is stopped only hears of it when it goes on.
    let mut any = pty::signal_session(leader, &[libc::SIGHUP, libc::SIGCONT]);
    while any && Instant::now() < deadline {
        sleep(PAUSE).await;
        any = pty::signal_session(leader, &[]);
    }
    // Again, for those started in the meantime.
    for _ in 0..20 {
        if !any {
            return;
        }
        any = pty::signal_session(leader, &[libc::SIGKILL]);
        sleep(PAUSE).await;
    }
}

/// What the next hub gets to know of a terminal's past.
#[derive(Default)]
struct Kept {
    /// Stands for all output before `since`.
    state: Vec<u8>,
    since: u64,
    /// The last output there was, up to `end`.
    output: VecDeque<u8>,
    end: u64,
    /// How much of it a hub was sent.
    sent: u64,
}

impl Kept {
    fn record(&mut self, bytes: &[u8]) {
        self.output.extend(bytes);
        self.end += bytes.len() as u64;
        self.trim();
    }

    /// Drops the oldest output that is too much, up to where a line or a
    /// sequence begins.
    fn trim(&mut self) {
        let room = KEPT - self.state.len();
        let Some(over) = (self.output.len().checked_sub(room)).filter(|over| *over > 0) else {
            return;
        };
        let start = (self.output.range(over..).enumerate())
            .take(CHUNK)
            .find_map(|(at, byte)| match byte {
                0x1b => Some(at),
                b'\n' => Some(at + 1),
                _ => None,
            });
        self.output.drain(..over + start.unwrap_or(0));
    }

    fn checkpoint(&mut self, offset: u64, state: Vec<u8>) {
        if state.len() > LONGEST_STATE || offset < self.since || offset > self.end {
            return;
        }
        let start = self.end - self.output.len() as u64;
        // It may stand for output that is gone already.
        self.output.drain(..offset.saturating_sub(start) as usize);
        self.output.shrink_to_fit();
        self.state = state;
        self.since = offset;
        self.trim();
    }

    fn replay(&self) -> Vec<u8> {
        /// Ends a sequence that was cut off.
        const CANCEL: u8 = 0x18;
        let mut replay = Vec::with_capacity(self.state.len() + self.output.len() + 1);
        replay.extend_from_slice(&self.state);
        if self.since + (self.output.len() as u64) < self.end {
            replay.push(CANCEL);
        }
        let (front, back) = self.output.as_slices();
        replay.extend_from_slice(front);
        replay.extend_from_slice(back);
        replay
    }

    /// How much of the output no hub was sent. All of it counts as sent now.
    fn take_fresh(&mut self) -> usize {
        let fresh = self.end - self.sent;
        self.sent = self.end;
        (fresh as usize).min(self.output.len())
    }
}

#[cfg(test)]
mod tests;
