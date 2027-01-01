//! What brings the sessions back once the process that held them is gone, as when
//! the computer was restarted.
//!
//! Which sessions are open and what it takes to open each again stands on the disk
//! ([`Written`]), with the host that holds them. As long as that host lives it is
//! what counts: a session it has not got any more is over. When it is gone, those
//! that were open stay on the list ([`Live::away`]) and are opened again as a user
//! would open them, two at a time.
//!
//! A session may be what ends the host, or the computer with it. When the next host
//! does not live for two minutes either, they come back one at a time, then without
//! the one that was being opened as it ended, and then not by themselves.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use mphant_protocol::diagnostics::TroubleKind;
use mphant_protocol::returned::{NotBack, NotBackWhy, Returned};
use mphant_protocol::{NewSession, SessionStatus, Viewport, Why};
use mphant_term::Host;
use serde::{Deserialize, Serialize};
use tokio::sync::{Notify, watch};
use tokio::task::{AbortHandle, JoinSet, spawn_blocking};
use tokio::time::{sleep, timeout};

use super::live::{Again, Live};
use super::{SIZE, SOON, Terminal, Terminals};
use crate::refusal::{self, Refused, refuse};
use crate::status::{Status, in_turn};
use crate::{agents, files, store};

/// The version of what is on the disk. A hub that does not know it leaves it.
const VERSION: u32 = 1;
/// How long changes are gathered before they are written down.
const GATHERS: Duration = Duration::from_millis(300);
/// How long an agent has to be gone before its session is written down as a shell,
/// and how long a session that nobody closed before it is over: as a computer shuts
/// down, all programs may end a moment before the hub does.
const LEAVES: Duration = Duration::from_secs(2);
/// How long an agent may take to write what it said last, once it shows that it
/// pauses.
const WRITES: Duration = Duration::from_secs(1);
/// How soon it is tried again to write.
const AGAIN: Duration = Duration::from_secs(30);
/// How long the host has to live once the sessions are back, for none of them to be
/// what ended the one before.
const CALM: Duration = Duration::from_secs(120);
/// How long a folder that is not there is waited for, and how often it is looked
/// for: its disk may come after the hub.
const DISKS: Duration = Duration::from_secs(30);
const LOOKS: Duration = Duration::from_secs(1);
/// For how long it is tried again to open a session where that failed for a reason
/// that is not its own.
const TRIES: Duration = Duration::from_secs(10);
/// How long a session that comes back alone has the host for itself, so that what
/// it does to it is not laid to the next one.
const ALONE: Duration = Duration::from_secs(3);
/// How many come back at once.
const AT_ONCE: usize = 2;
/// How long what is meant for a session waits for it to be back.
const WAITS: Duration = Duration::from_secs(60);

/// The process that holds the terminals, told from every other one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Mark {
    pid: u32,
    born: u64,
    /// Since when the system runs, by a name.
    boot: String,
}

impl Mark {
    fn of(pid: u32) -> Self {
        Self {
            pid,
            born: agents::born(pid).unwrap_or(0),
            boot: agents::boot(),
        }
    }

    fn is_gone(&self) -> bool {
        *self != Self::of(self.pid)
    }
}

/// What is on the disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Written {
    version: u32,
    host: Mark,
    /// The user ended them all, and this host with them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    ended: bool,
    #[serde(default)]
    sessions: Vec<Again>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    round: Option<Round>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    report: Option<Report>,
    /// The notice that told the user the last time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    notice: Option<u64>,
}

/// Sessions are coming back, or were back less than two minutes ago.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Round {
    /// 1 at first, and one more each time the host ended meanwhile.
    tries: u8,
    /// The one that is being opened, from the second time on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    opening: Option<u64>,
}

/// What the user is told once all are back that can be.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Report {
    restarted: bool,
    /// Those that were open.
    all: Vec<u64>,
    /// Those that were at work or asked something, and their names.
    cut: Vec<(u64, String)>,
    lost: Vec<(u64, NotBack)>,
    /// All are back that can be.
    over: bool,
}

fn place(home: &Path) -> PathBuf {
    home.join("terminals").join("sessions.json")
}

/// What is on the disk; none when nothing was ever written.
fn read(home: &Path) -> Result<Option<Written>> {
    #[derive(Deserialize)]
    struct Version {
        version: u32,
    }
    let path = place(home);
    let bytes = match fs::read(&path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        bytes => bytes.with_context(|| path.display().to_string())?,
    };
    let unreadable = || format!("{} cannot be read", path.display());
    let Version { version } = serde_json::from_slice(&bytes).with_context(unreadable)?;
    if version != VERSION {
        bail!("{} is of another version of Miniphant", path.display());
    }
    serde_json::from_slice(&bytes)
        .map(Some)
        .with_context(unreadable)
}

fn lock(home: &Path) -> Result<fs::File> {
    let folder = home.join("terminals");
    store::create_private_dir(&folder)?;
    store::lock(&folder.join("sessions.lock"))
}

fn write(home: &Path, written: &Written) -> Result<()> {
    let path = place(home);
    store::write_private(&path, &serde_json::to_vec(written)?)?;
    // Else a computer that loses its power now may have what stood there before.
    fs::File::open(home.join("terminals"))?.sync_all()?;
    Ok(())
}

/// Those in which something was said since `before`, as soon as their agents pause,
/// and at once when it was the first.
fn paused(now: &Written, before: Option<&Written>) -> Vec<Again> {
    let known = |id: u64| before?.sessions.iter().find(|one| one.id == id);
    let now = now.sessions.iter().filter(|one| {
        let was = known(one.id);
        let began = !was.is_some_and(|was| was.said && was.conversation == one.conversation);
        let went_on = was.is_none_or(|was| (was.active, was.status) != (one.active, one.status));
        one.said && !one.away && (began || went_on && one.status != SessionStatus::Working)
    });
    now.cloned().collect()
}

/// The host whose sessions the user ended all at once ([`none_comes_back`]), when
/// that is the last that was written.
fn ended(home: &Path) -> Option<Mark> {
    let written = read(home).ok()??;
    written.ended.then_some(written.host)
}

/// Sees to it that no session comes back by itself, before all are ended.
pub fn none_comes_back(home: &Path) -> Result<()> {
    let _lock = lock(home)?;
    // What cannot be read brings nothing back.
    let Ok(Some(written)) = read(home) else {
        return Ok(());
    };
    let ended = Written {
        ended: true,
        sessions: Vec::new(),
        round: None,
        report: None,
        ..written
    };
    write(home, &ended)
}

/// How many sessions are on their way back or will be, beside those that are open.
pub fn on_their_way(home: &Path, open: &[u64]) -> usize {
    let Ok(Some(written)) = read(home) else {
        return 0;
    };
    let lost = written.host.is_gone();
    let sessions = written.sessions.iter();
    sessions
        .filter(|one| (one.away || lost) && !open.contains(&one.id))
        .count()
}

/// What the hub knows of all that.
pub(super) struct Returns {
    state: Mutex<State>,
    /// Something changed that has to be written down now.
    stirs: Notify,
    /// What stands on the disk. Held while something is written.
    last: tokio::sync::Mutex<Option<Written>>,
    /// Marked when there may be something to tell the user.
    tells: watch::Sender<()>,
}

#[derive(Default)]
struct State {
    /// The host the sessions are at, or were at last.
    host: Option<Mark>,
    /// It is connected, and has told all it holds.
    linked: bool,
    all: BTreeMap<u64, Again>,
    /// Those that are over, until their number is given out again.
    closed: HashSet<u64>,
    /// Since when an agent is gone from its session.
    left: HashMap<u64, Instant>,
    /// Since when a session is gone whose programs ended by themselves.
    exited: HashMap<u64, Instant>,
    round: Option<Round>,
    report: Option<Report>,
    notice: Option<u64>,
    /// The host whose sessions the user ended all at once, as far as the hub has
    /// heard.
    ended: Option<Mark>,
    /// Those that somebody waits for.
    wanted: HashSet<u64>,
    bringing: Option<AbortHandle>,
    /// The hub ends, and what is on the disk is for the next one.
    rests: bool,
}

impl Returns {
    pub fn new() -> Self {
        Self {
            state: Mutex::default(),
            stirs: Notify::new(),
            last: tokio::sync::Mutex::default(),
            tells: watch::Sender::new(()),
        }
    }

    /// Nothing of a terminal may be locked by who asks for this.
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("returns lock")
    }

    /// Has what changed written down, soon.
    pub fn stir(&self) {
        self.stirs.notify_one();
    }

    /// Whether the session is over, also when the host has it still.
    pub fn is_closed(&self, id: u64) -> bool {
        self.state().closed.contains(&id)
    }

    /// Whether a terminal that is there now is the session come back, which the hub
    /// before this one may have asked for.
    pub fn opens(&self, id: u64) -> bool {
        let state = self.state();
        state.linked && state.all.get(&id).is_some_and(|one| one.away)
    }

    /// The number is given out again.
    pub fn begins(&self, id: u64) {
        self.state().closed.remove(&id);
    }
}

impl State {
    /// Takes over what the sessions are `now`; of one that cannot be told yet what
    /// was known stays. Returns when to look again although nothing changes.
    fn note(&mut self, now: Vec<(u64, Option<Again>)>, at: Instant) -> Option<Duration> {
        if !self.linked {
            // Nobody knows of those at the host that was there. What devices do to
            // the others counts.
            for one in now.into_iter().filter_map(|(_, one)| one) {
                if let Some(known) = self.all.get_mut(&one.id).filter(|known| known.away) {
                    *known = one;
                }
            }
            return None;
        }
        let mut before = std::mem::take(&mut self.all);
        let mut next: Option<Duration> = None;
        let mut waits = |left: Duration| {
            next = Some(next.map_or(left, |next| next.min(left)));
        };
        for (id, one) in now {
            self.exited.remove(&id);
            let was = before.remove(&id);
            if self.closed.contains(&id) {
                continue;
            }
            let Some(mut one) = one.or_else(|| was.clone()) else {
                continue;
            };
            let had = was.filter(|was| was.agent.is_some() && one.agent.is_none());
            match had {
                Some(was) => {
                    if let Some(left) = counts(&mut self.left, id, at) {
                        one = was;
                        waits(left);
                    }
                }
                None => {
                    self.left.remove(&id);
                }
            }
            self.all.insert(id, one);
        }
        // Those that are not there any more.
        for (id, was) in before {
            self.left.remove(&id);
            if self.closed.contains(&id) {
                self.exited.remove(&id);
            } else if let Some(left) = counts(&mut self.exited, id, at) {
                waits(left);
                let was = Again { away: false, ..was };
                self.all.insert(id, was);
            }
        }
        next
    }

    /// Whether the session is there or comes back, and did not just end.
    fn is_open(&self, id: u64) -> bool {
        self.all.contains_key(&id) && !self.exited.contains_key(&id)
    }

    fn written(&self) -> Option<Written> {
        let host = self.host.clone()?;
        if self.rests || self.ended.as_ref() == Some(&host) {
            return None;
        }
        Some(Written {
            version: VERSION,
            host,
            ended: false,
            sessions: self.all.values().cloned().collect(),
            round: self.round.clone(),
            report: self.report.clone(),
            notice: self.notice,
        })
    }

    /// The host there is now holds `held`. `title`: what the list calls a session.
    fn found(&mut self, host: Mark, held: &HashSet<u64>, title: impl Fn(&Again) -> String) {
        self.linked = true;
        self.exited.clear();
        let before = self.host.replace(host.clone());
        match before {
            Some(before) if before != host && held.is_empty() => {
                self.lose(before.boot != host.boot, title);
            }
            // A hub that writes nothing down was here since.
            Some(before) if before != host => self.forget_all(),
            _ => {}
        }
        // Those it has not got ended while no hub was there.
        self.all.retain(|id, one| {
            one.away &= !held.contains(id);
            one.away || held.contains(id)
        });
    }

    /// The host that held them is gone.
    fn lose(&mut self, restarted: bool, title: impl Fn(&Again) -> String) {
        let before = self.round.take();
        if self.all.is_empty() {
            return;
        }
        let report = self.report.get_or_insert_default();
        report.over = false;
        report.all = self.all.keys().copied().collect();
        report.restarted |= restarted;
        // They are opened once more. An agent that ended as it started may have done
        // so with the host, a moment before the hub heard of that.
        report.lost.retain(|(id, _)| !self.all.contains_key(id));
        for one in self.all.values_mut() {
            if !one.away && in_turn(one.status) {
                report.cut.retain(|(id, _)| *id != one.id);
                report.cut.push((one.id, title(one)));
                one.status = SessionStatus::Done;
            }
            one.away = true;
        }
        let tries = before.as_ref().map_or(0, |round| round.tries) + 1;
        let blamed = before.and_then(|round| round.opening);
        self.round = match (tries, blamed) {
            (1 | 2, _) => Some(Round {
                tries,
                opening: None,
            }),
            (3, Some(blamed)) => {
                self.stays(blamed, NotBackWhy::Blamed, &title);
                Some(Round {
                    tries,
                    opening: None,
                })
            }
            _ => {
                let all: Vec<u64> = self.all.keys().copied().collect();
                for id in all {
                    self.stays(id, NotBackWhy::Again, &title);
                }
                None
            }
        };
    }

    /// The session does not come back. Returns what was known of it.
    fn stays(
        &mut self,
        id: u64,
        why: NotBackWhy,
        title: impl Fn(&Again) -> String,
    ) -> Option<Again> {
        let one = self.all.remove(&id)?;
        self.closed.insert(id);
        let name = title(&one);
        let report = self.report.get_or_insert_default();
        report.lost.push((id, NotBack { name, why }));
        Some(one)
    }

    /// The user ended it.
    fn forget(&mut self, id: u64) {
        self.closed.insert(id);
        self.all.remove(&id);
        if let Some(report) = &mut self.report {
            report.cut.retain(|(cut, _)| *cut != id);
        }
    }

    fn forget_all(&mut self) {
        self.all.clear();
        self.round = None;
        self.report = None;
    }

    /// How many may be opened at once.
    fn width(&self) -> usize {
        match &self.round {
            Some(round) if round.tries > 1 => 1,
            _ => AT_ONCE,
        }
    }

    /// Those that have no terminal, the next one to open first.
    fn away(&self) -> Vec<Again> {
        let away = self.all.values().filter(|one| one.away);
        let mut away: Vec<Again> = away.cloned().collect();
        away.sort_by_key(|one| {
            let wanted = self.wanted.contains(&one.id);
            Reverse((wanted, one.pinned, one.active))
        });
        away
    }
}

/// How long what ended `since` its first call still counts; none once that is over.
fn counts(since: &mut HashMap<u64, Instant>, id: u64, at: Instant) -> Option<Duration> {
    let began = *since.entry(id).or_insert(at);
    let left = LEAVES.saturating_sub(at.saturating_duration_since(began));
    if left.is_zero() {
        since.remove(&id);
        return None;
    }
    Some(left)
}

/// Where a session goes on, and with which conversation.
struct Berth {
    folder: String,
    resume: Option<String>,
}

/// What came of opening a session again.
enum Came {
    Back,
    Stays(NotBackWhy),
    /// It was closed meanwhile, or ended at once.
    Nowhere,
    /// The host or the hub failed: the host is gone, which the hub hears in a moment,
    /// or there were too many files or programs. That says nothing of the session.
    Later(anyhow::Error),
}

impl Terminals {
    // ── What is written down ───────────────────────────────────────────

    /// Puts the sessions on the list that were open when a hub last wrote them
    /// down, until the host says which of them it has.
    pub(super) async fn recall(&self) {
        let home = self.0.setup.home.clone();
        let read = spawn_blocking(move || read(&home));
        let written = match read.await.map_err(Into::into).flatten() {
            Ok(Some(written)) => written,
            Ok(None) => return,
            Err(e) => {
                let why = format!("the sessions that were open are not known: {e:#}");
                eprintln!("mphd: {why}");
                self.0
                    .setup
                    .troubles
                    .note(TroubleKind::Terminals, None, why);
                return;
            }
        };
        *self.0.returns.last.lock().await = Some(written.clone());
        let sessions = {
            let mut state = self.0.returns.state();
            state.ended = written.ended.then(|| written.host.clone());
            state.host = Some(written.host);
            state.round = written.round;
            state.report = written.report;
            state.notice = written.notice;
            let sessions = written.sessions.into_iter().filter(|one| one.id > 0);
            state.all = sessions.map(|one| (one.id, one)).collect();
            state.all.clone()
        };
        for one in sessions.into_values() {
            self.put_away(one);
        }
        self.publish();
    }

    /// Writes down what changes, soon after it did, for as long as the hub runs.
    pub(super) async fn keep_written(self) {
        let mut list = self.sessions();
        let mut again: Option<Instant> = None;
        loop {
            let stirs = self.0.returns.stirs.notified();
            tokio::select! {
                () = stirs => {}
                _ = list.changed() => {
                    let _ = timeout(GATHERS, self.0.returns.stirs.notified()).await;
                }
                () = async {
                    match again {
                        Some(at) => tokio::time::sleep_until(at.into()).await,
                        None => std::future::pending().await,
                    }
                } => {}
            }
            list.borrow_and_update();
            again = self.note().await.map(|wait| Instant::now() + wait);
        }
    }

    /// Writes down what the sessions are, if that is not on the disk already.
    /// Returns when to look again although nothing changes.
    async fn note(&self) -> Option<Duration> {
        let returns = &self.0.returns;
        let mut last = returns.last.lock().await;
        let (written, known, again) = {
            let mut state = returns.state();
            let now = self.now(&state.all);
            let again = state.note(now, Instant::now());
            (state.written(), state.ended.clone(), again)
        };
        let Some(written) = written.filter(|written| last.as_ref() != Some(written)) else {
            return again;
        };
        let paused = paused(&written, last.as_ref());
        if !paused.is_empty() {
            let roots = self.0.setup.transcripts.clone();
            tokio::spawn(async move {
                sleep(WRITES).await;
                let keeps = spawn_blocking(move || {
                    for one in paused {
                        one.keep_said(&roots);
                    }
                });
                let _ = keeps.await;
            });
        }
        let home = self.0.setup.home.clone();
        let keeps = spawn_blocking(move || {
            let _lock = lock(&home)?;
            if let Some(host) = ended(&home).filter(|host| known.as_ref() != Some(host)) {
                return Ok(Err(host));
            }
            write(&home, &written)?;
            anyhow::Ok(Ok(written))
        });
        match keeps.await.map_err(Into::into).flatten() {
            Ok(Ok(written)) => *last = Some(written),
            Ok(Err(host)) => {
                drop(last);
                self.all_ended(host);
            }
            Err(e) => {
                let why = format!("open sessions cannot be written down: {e:#}");
                self.0
                    .setup
                    .troubles
                    .note(TroubleKind::Terminals, None, why);
                return Some(AGAIN);
            }
        }
        again
    }

    /// What it takes to open each session again, as they are now.
    fn now(&self, known: &BTreeMap<u64, Again>) -> Vec<(u64, Option<Again>)> {
        let places = self.0.places.lock().expect("places lock");
        let all = self.all().into_iter().map(|terminal| {
            let id = terminal.id;
            let live = terminal.live();
            (id, live.again(id, known.get(&id), &places, &self.0.offers))
        });
        all.collect()
    }

    /// The user ended all sessions of `host`, by `mphd terminals stop`.
    fn all_ended(&self, host: Mark) {
        let is_here = {
            let mut state = self.0.returns.state();
            let is_here = state.host.as_ref() == Some(&host);
            state.ended = Some(host);
            state.forget_all();
            is_here && state.linked
        };
        for terminal in self.all() {
            // The host tells of the end of those it has.
            if !is_here || terminal.live().is_away() {
                self.remove(terminal.id, None);
            }
        }
    }

    /// The user ends the session: it does not come back, whatever happens next.
    pub(super) async fn forget(&self, id: u64) {
        self.0.returns.state().forget(id);
        self.note().await;
    }

    /// The hub is told to end. Its host ends with the computer then, if it did not
    /// a moment ago, and not by one of its sessions.
    pub(super) async fn rest(&self) {
        self.0.returns.state().round = None;
        let _ = timeout(SOON, self.note()).await;
        self.0.returns.state().rests = true;
    }

    // ── The host comes and goes ────────────────────────────────────────

    /// The connection to the host is lost. If its process is, too, its sessions are
    /// on their way back from now on.
    pub(super) async fn let_go(&self) {
        let host = {
            let mut state = self.0.returns.state();
            let now = self.now(&state.all);
            state.note(now, Instant::now());
            state.linked = false;
            if let Some(task) = state.bringing.take() {
                task.abort();
            }
            state.host.clone()
        };
        let Some(host) = host else {
            return;
        };
        let home = self.0.setup.home.clone();
        let ended = spawn_blocking(move || ended(&home)).await.ok().flatten();
        if ended.as_ref() == Some(&host) {
            return self.all_ended(host);
        }
        // Its connections end a moment before it does.
        for _ in 0..20 {
            if host.is_gone() {
                let all = self.0.returns.state().all.clone();
                for mut one in all.into_values() {
                    if in_turn(one.status) {
                        one.status = SessionStatus::Done;
                    }
                    self.put_away(one);
                }
                return self.publish();
            }
            sleep(Duration::from_millis(10)).await;
        }
    }

    /// The host has told all it holds. What it has not got is over, or is brought
    /// back if it was at another one.
    pub(super) fn found(&self, host: &Host, held: &HashSet<u64>) {
        let (away, goes_on) = {
            let mut state = self.0.returns.state();
            state.found(Mark::of(host.pid()), held, |one| one.title(&self.0.user));
            let away = state.away();
            let goes_on = !away.is_empty() || state.round.is_some() || state.report.is_some();
            (away, goes_on)
        };
        for terminal in self.all() {
            let is_away = away.iter().any(|one| one.id == terminal.id);
            if !held.contains(&terminal.id) && !is_away {
                self.remove(terminal.id, None);
            }
        }
        for one in away {
            self.put_away(one);
        }
        if goes_on {
            let task = tokio::spawn(self.clone().bring_back());
            self.0.returns.state().bringing = Some(task.abort_handle());
        }
        self.0.returns.stir();
    }

    /// Has the session on the list without a terminal. Devices that show it go on
    /// doing so.
    fn put_away(&self, one: Again) {
        let id = one.id;
        let mut terminals = self.0.terminals.lock().expect("terminals lock");
        let Some(known) = terminals.get(&id) else {
            let terminal = Terminal::new(id, Live::away(one, SIZE));
            terminals.insert(id, terminal.into());
            return;
        };
        let mut before = known.live();
        if before.is_away() {
            before.status = Status::new(one.status);
            return;
        }
        let mut live = Live::away(one, before.screen.size());
        live.takes_windows(&mut before);
        let state = live.state();
        for window in &live.windows {
            window.state(state.clone());
        }
        *before = live;
        drop(before);
        known.read.send_replace(());
    }

    // ── Opening them again ─────────────────────────────────────────────

    /// Opens those again that have no terminal, and says when all are back.
    async fn bring_back(self) {
        {
            let mut state = self.0.returns.state();
            if state.all.values().any(|one| one.away) {
                state.round.get_or_insert(Round {
                    tries: 1,
                    opening: None,
                });
            }
        }
        // The next hub has to know at which host they are.
        self.note().await;
        let began = Instant::now();
        let mut berths: HashMap<u64, Berth> = HashMap::new();
        let mut taken: HashSet<u64> = HashSet::new();
        // Since when opening them fails, and when it did last.
        let mut failed: HashMap<u64, (Instant, Instant)> = HashMap::new();
        let mut opening = JoinSet::new();
        loop {
            let (waiting, width) = {
                let state = self.0.returns.state();
                (state.away(), state.width())
            };
            let mut waits = false;
            let waiting = waiting.into_iter().filter(|one| {
                let rests = failed.get(&one.id);
                let rests = rests.is_some_and(|(_, last)| last.elapsed() < LOOKS);
                let is_left = !taken.contains(&one.id);
                waits |= is_left && rests;
                is_left && !rests
            });
            let waiting: Vec<Again> = waiting.collect();
            let unknown = waiting.iter().filter(|one| !berths.contains_key(&one.id));
            for (id, berth) in self.berths(unknown.cloned().collect()).await {
                match berth {
                    Ok(berth) => {
                        berths.insert(id, berth);
                    }
                    Err(NotBackWhy::Folder { .. }) if began.elapsed() < DISKS => waits = true,
                    // Not found may be not read: too many files open, a locked database.
                    Err(NotBackWhy::Conversation { .. }) if began.elapsed() < TRIES => {
                        waits = true;
                    }
                    Err(why) => {
                        taken.insert(id);
                        self.stays(id, why);
                    }
                }
            }
            for one in waiting {
                if opening.len() >= width {
                    break;
                }
                let Some(berth) = berths.remove(&one.id) else {
                    continue;
                };
                taken.insert(one.id);
                let resumes = one.known().zip(berth.resume.as_deref());
                if let Some(session) =
                    resumes.and_then(|(known, id)| self.has_open(known, id, Some(one.id)))
                {
                    let session = session.to_string();
                    self.stays(one.id, NotBackWhy::Open { session });
                    continue;
                }
                let is_alone = width == 1;
                {
                    let mut state = self.0.returns.state();
                    if let Some(round) = state.round.as_mut().filter(|_| is_alone) {
                        round.opening = Some(one.id);
                    }
                }
                if is_alone {
                    self.note().await;
                }
                let this = self.clone();
                opening.spawn(async move {
                    let came = this.bring(&one, berth).await;
                    if is_alone {
                        sleep(ALONE).await;
                    }
                    (one, came)
                });
            }
            if opening.is_empty() && !waits {
                break;
            }
            tokio::select! {
                Some(done) = opening.join_next() => {
                    let Ok((one, came)) = done else {
                        continue;
                    };
                    let came = match came {
                        Came::Later(error) => {
                            let now = Instant::now();
                            let (first, last) = failed.entry(one.id).or_insert((now, now));
                            *last = now;
                            if now - *first < TRIES {
                                taken.remove(&one.id);
                                self.failed();
                                continue;
                            }
                            Came::Stays(self.why(&error, &one))
                        }
                        came => came,
                    };
                    self.came(one.id, came);
                }
                () = sleep(LOOKS), if waits => {}
            }
        }
        {
            let mut state = self.0.returns.state();
            state
                .report
                .take_if(|report| report.cut.is_empty() && report.lost.is_empty());
            if let Some(report) = &mut state.report {
                report.over = true;
            }
        }
        self.note().await;
        self.0.returns.tells.send_replace(());
        if self.0.returns.state().round.is_some() {
            sleep(CALM).await;
            self.0.returns.state().round = None;
            self.note().await;
        }
    }

    /// Where each of them goes on, or why it cannot. A folder on a disk that does
    /// not answer is not there.
    async fn berths(&self, sessions: Vec<Again>) -> HashMap<u64, Result<Berth, NotBackWhy>> {
        let mut looks = JoinSet::new();
        let mut found = HashMap::new();
        for one in sessions {
            let path = self.short(&one.cwd);
            found.insert(one.id, Err(NotBackWhy::Folder { path }));
            let this = self.clone();
            looks.spawn_blocking(move || (one.id, this.berth(&one)));
        }
        let all = async {
            while let Some(one) = looks.join_next().await {
                found.extend(one);
            }
        };
        let _ = timeout(SOON, all).await;
        found
    }

    /// Blocks.
    fn berth(&self, one: &Again) -> Result<Berth, NotBackWhy> {
        let known = one.known();
        let kept = known
            .zip(one.conversation.as_deref())
            .and_then(|(known, id)| self.0.past.find(known.name, id));
        if let Some(known) = known.filter(|_| kept.is_none() && one.said) {
            return Err(NotBackWhy::Conversation {
                agent: known.title.to_owned(),
            });
        }
        let folder = kept.as_ref().map_or(&one.cwd, |kept| &kept.cwd);
        if !Path::new(folder).is_dir() {
            let path = self.short(folder);
            return Err(NotBackWhy::Folder { path });
        }
        Ok(Berth {
            folder: folder.clone(),
            resume: kept.map(|kept| kept.id),
        })
    }

    /// The path as the user would write it.
    fn short(&self, folder: &str) -> String {
        match Path::new(folder).strip_prefix(&self.0.user) {
            Ok(rest) => Path::new("~").join(rest).to_string_lossy().into_owned(),
            Err(_) => folder.to_owned(),
        }
    }

    /// Opens the session again: with its number, in its folder, with its
    /// conversation.
    async fn bring(&self, one: &Again, berth: Berth) -> Came {
        let Some(terminal) = self.by_id(one.id) else {
            return Came::Nowhere;
        };
        let size = terminal.live().screen.size();
        let new = NewSession {
            cwd: berth.folder,
            harness: one.agent.clone(),
            model: one.model.clone(),
            effort: one.effort.clone(),
            viewport: Some(Viewport {
                cols: size.cols,
                rows: size.rows,
                dark: !one.light,
            }),
            vim: one.vim,
            resume: berth.resume,
            was: Some(one.id.to_string()),
            ..NewSession::default()
        };
        let session = match self.open_now(new, Some(one)).await {
            Ok((session, _)) => session,
            // The user ended it, or everything.
            Err(_) if self.by_id(one.id).is_none() => return Came::Nowhere,
            Err(e) if matches!(refusal::why(&e), None | Some(Why::Missing)) => {
                return Came::Later(e);
            }
            Err(e) => return Came::Stays(self.why(&e, one)),
        };
        if session != one.id.to_string() {
            // Its number was not to be had.
            self.0.returns.state().all.remove(&one.id);
            self.remove(one.id, None);
        }
        let Some(known) = one.known() else {
            return Came::Back;
        };
        let started = self.terminal(&session).map(|terminal| {
            let live = terminal.live();
            live.agent.is_some() || live.awaits()
        });
        match started {
            Err(_) => Came::Nowhere,
            Ok(true) => Came::Back,
            Ok(false) => {
                let agent = known.title.to_owned();
                let env = self.0.offers.env().await;
                let is_there =
                    env.is_none_or(|env| files::program(env.path(), known.program).is_some());
                Came::Stays(match is_there {
                    true => NotBackWhy::Screen { agent },
                    false => NotBackWhy::NotInstalled { agent },
                })
            }
        }
    }

    fn why(&self, error: &anyhow::Error, one: &Again) -> NotBackWhy {
        match refusal::why(error) {
            Some(Why::Missing) => NotBackWhy::Folder {
                path: self.short(&one.cwd),
            },
            Some(Why::SignedOut { agent }) => NotBackWhy::SignedOut { agent },
            _ => {
                let why = format!("{} did not come back: {error:#}", one.title(&self.0.user));
                eprintln!("mphd: {why}");
                let (kind, session) = (TroubleKind::Terminals, one.id.to_string());
                self.0.setup.troubles.note(kind, Some(&session), why);
                NotBackWhy::Other
            }
        }
    }

    /// Opening the last one failed, and is tried again. The host lived on, so that it
    /// did not end by that.
    fn failed(&self) {
        if let Some(round) = &mut self.0.returns.state().round {
            round.opening = None;
        }
    }

    fn came(&self, id: u64, came: Came) {
        {
            let mut state = self.0.returns.state();
            state.wanted.remove(&id);
            if let Some(round) = &mut state.round {
                round.opening = None;
            }
        }
        if let Came::Stays(why) = came {
            self.stays(id, why);
        }
        self.0.returns.stir();
    }

    /// The session is not opened again, and the user hears why.
    fn stays(&self, id: u64, why: NotBackWhy) {
        let title = |one: &Again| one.title(&self.0.user);
        // What its agent said last stands in the shell it left.
        if matches!(why, NotBackWhy::Screen { .. }) {
            let mut state = self.0.returns.state();
            let name = state.all.get(&id).map(title);
            let report = state.report.get_or_insert_default();
            report
                .lost
                .extend(name.map(|name| (id, NotBack { name, why })));
            return;
        }
        if self.0.returns.state().stays(id, why, title).is_none() {
            return;
        }
        let Some(terminal) = self.by_id(id) else {
            return;
        };
        let is_away = {
            let mut live = terminal.live();
            live.stays_away();
            live.is_away()
        };
        if let (Ok(host), false) = (self.host(), is_away) {
            self.note_closed(&terminal, false);
            host.close(id);
        }
        self.remove(id, None);
        terminal.read.send_replace(());
    }

    /// Waits until the session is back, if it is on its way.
    pub(super) async fn until_back(&self, terminal: &Terminal) -> Result<()> {
        if !terminal.live().comes_back() {
            return Ok(());
        }
        self.0.returns.state().wanted.insert(terminal.id);
        if !terminal.shows(WAITS, |live| !live.comes_back()).await {
            refuse!(Why::Soon, "Send it once it takes input: it is starting.");
        }
        if self.by_id(terminal.id).is_none() {
            let said = "Look at the notice, which says why: this session did not come back.";
            return Err(Refused(Why::NoSession, said.into()).into());
        }
        Ok(())
    }

    // ── What the user hears of it ──────────────────────────────────────

    /// Tells when there may be something to say: [`Self::returned`].
    pub fn returns(&self) -> watch::Receiver<()> {
        self.0.returns.tells.subscribe()
    }

    /// What became of the sessions since the process that held them was gone, and
    /// which of them to look at, until somebody was told
    /// ([`Self::told_returned`]).
    pub fn returned(&self) -> Option<(Returned, Vec<String>)> {
        let state = self.0.returns.state();
        let report = state.report.as_ref().filter(|report| report.over)?;
        let lost = |id: &u64| report.lost.iter().any(|(lost, _)| lost == id);
        let back = report.all.iter();
        let back = back.filter(|id| state.is_open(**id) && !lost(id));
        let name = |(id, name): &(u64, String)| {
            let now = state.all.get(id).map(|one| one.title(&self.0.user));
            now.unwrap_or_else(|| name.clone())
        };
        let returned = Returned {
            mac: cfg!(target_os = "macos"),
            restarted: report.restarted,
            back: back.count() as u32,
            cut: report.cut.iter().map(name).collect(),
            lost: report.lost.iter().map(|(_, lost)| lost.clone()).collect(),
        };
        let cut = report.cut.iter().map(|(id, _)| id);
        let mut look: Vec<String> = Vec::new();
        for id in cut.chain(report.lost.iter().map(|(id, _)| id)) {
            let session = id.to_string();
            if state.is_open(*id) && !look.contains(&session) {
                look.push(session);
            }
        }
        Some((returned, look))
    }

    /// The user is told by `notice`. Returns the one before, which that replaces.
    pub fn tells_returned(&self, notice: u64) -> Option<u64> {
        let before = self.0.returns.state().notice.replace(notice);
        self.0.returns.stir();
        before
    }

    /// Somebody heard `notice`. What came after that is still to be told.
    pub fn told_returned(&self, notice: u64) {
        {
            let mut state = self.0.returns.state();
            if state.notice != Some(notice) {
                return;
            }
            state.report.take_if(|report| report.over);
        }
        self.0.returns.stir();
    }
}

#[cfg(test)]
mod tests;
