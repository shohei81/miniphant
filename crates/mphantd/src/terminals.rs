//! The sessions of this machine: the terminals its host holds, what runs in
//! them, and the devices that look at them.
//!
//! One task ([`Terminals::tend`]) hears everything the host says and keeps a
//! [`Screen`] of each terminal, from which it makes out who reads what is
//! typed ([`typing`]) and what the session does ([`status`]). Another
//! ([`Terminals::keep`]) does what takes longer: it reads repositories and
//! looks for agents' transcripts. What a later hub must know is written onto
//! the terminals themselves, as labels.

mod asked;
mod commands;
mod guard;
mod live;
mod meant;
mod mention;
mod model;
mod once;
mod returns;
mod shape;
mod subagents;
mod unfold;
mod using;
mod window;
mod writes;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::task::{self, Poll, ready};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use mphant_protocol::diagnostics::TroubleKind;
use mphant_protocol::{
    Conversation, DiffTurn, FileDiff, FoundConversation, Harness, KnownFolder, MeantFor,
    NewSession, Question, QuestionKind, Session, SessionStatus, SetUpStep, TerminalState, Typing,
    Viewport, Why,
};
use mphant_term::{Host, HostEvent, Incompatible, Modes, Open, Size, keys};
use tokio::sync::{Notify, mpsc, oneshot, watch};
use tokio::task::spawn_blocking;
use tokio::time::{sleep, timeout};

use crate::agents::{Choice, Offers, Uses};
use crate::diagnostics::Troubles;
use crate::folders::Finder;
use crate::git::{Place, Places, Tallies};
use crate::refusal::{Refused, refuse};
use crate::status::Doing;
use crate::transcript::Past;
use crate::trees::Tree;
use crate::{agents, files, status, transcript, trees, worktree};
use commands::Offered;
use live::{Again, Live, Look, Told};
use meant::{To, Typist};
pub use returns::{none_comes_back, on_their_way};
pub(crate) use subagents::parts;
use window::{Taken, Window};
pub(crate) use writes::Text;

/// What the sessions need to know of the hub they belong to.
pub struct Setup {
    /// The hub's private directory.
    pub home: PathBuf,
    /// Where the harnesses keep their transcripts.
    pub transcripts: transcript::Roots,
    /// The `mph` binary, for the hook a harness reports its session with.
    pub cli: PathBuf,
    /// The command that starts the terminal host.
    pub host: Vec<OsString>,
    /// Where it is kept that the terminals were lost.
    pub troubles: Arc<Troubles>,
}

/// The size of a terminal nobody looked at yet.
const SIZE: Size = Size {
    cols: 100,
    rows: 30,
};
/// Rows a terminal remembers above the visible ones.
const SCROLLBACK: usize = 3000;
/// How long the hub's start waits for the terminals there are.
const FIRST: Duration = Duration::from_secs(5);
/// How soon a lost host is tried again, and one that cannot be reached.
const RECONNECT: Duration = Duration::from_millis(500);
const RETRY: Duration = Duration::from_secs(5);
/// How long a screen must stay as it is to be read: a program draws a frame
/// in several pieces, and half of one may look like something else.
const SETTLED: Duration = Duration::from_millis(8);
/// How long a screen that never settles goes unread.
const UNSETTLED: Duration = Duration::from_millis(40);
/// How long a new session's opening waits for its harness to take input.
const STARTUP: Duration = Duration::from_secs(15);
/// How long an agent is left alone with a paste before the key that sends
/// it: together they would be one paste.
const PASTE: Duration = Duration::from_millis(80);
/// How long an approval has to stand before omp takes an answer.
const GUARDS: Duration = Duration::from_millis(700);
/// How long the first screen of an agent has to stay as it is before it is
/// typed into.
const SETTLES: Duration = Duration::from_millis(300);
/// How long an agent may take to send what stands in its text field.
const SENDS: Duration = Duration::from_secs(5);
/// How long a program may take to show what it was given: on a busy machine
/// seconds. Whoever sees that it did waits no longer.
const TAKES: Duration = Duration::from_secs(5);
/// How long it is waited for where it may as well show nothing.
const SOON: Duration = Duration::from_secs(1);
/// How long after the last sign of life of a session the keeper goes on
/// looking at what may have changed with it.
const STIRRED: Duration = Duration::from_secs(6);
/// How often it does.
const KEEP: Duration = Duration::from_secs(1);

/// How long an Escape is left alone: with a key right behind it, it would
/// read as that key with Alt, or Antigravity would take that key in the mode
/// it is about to leave.
const ESCAPE: Duration = Duration::from_millis(60);

/// Why a new session's first message was not sent when its harness asks
/// something first, such as whether to trust the folder.
const ASKS_FIRST: &str = "It is asking something first. Answer it, then send.";

/// What `mph hook` labels its terminal with ([`mphant_term::report`]): the id
/// of the conversation the agent has now. Claude Code was the first to tell.
const CONVERSATION: &str = "claude-session";
/// What `mph hook` labels it with while the agent writes: a piece of its
/// answer. Only a hub that hears it at that moment has a use for it.
const SAYS: &str = "says";

struct Closed {
    exited: bool,
    terminal: std::sync::Weak<Terminal>,
}

impl Closed {
    fn is_over(&self) -> bool {
        self.exited && self.terminal.strong_count() == 0
    }
}

#[derive(Clone)]
pub struct Terminals(Arc<Inner>);

struct Inner {
    setup: Setup,
    /// The user's shell.
    shell: String,
    /// The user's home folder.
    user: PathBuf,
    host: Mutex<Link>,
    terminals: Mutex<BTreeMap<u64, Arc<Terminal>>>,
    /// Those that ended, until nothing of them is left: whether the
    /// host still has them, and who else may write to them.
    closed: Mutex<HashMap<u64, Closed>>,
    /// What every device sees.
    list: watch::Sender<Arc<[Session]>>,
    /// Repositories by folder, as last read.
    places: Mutex<HashMap<String, Place>>,
    /// How much their working trees have changed.
    tallies: Tallies,
    /// The commands agents offer.
    offered: Mutex<Offered>,
    /// Terminals to read again although they printed nothing.
    look: mpsc::UnboundedSender<u64>,
    /// When something last happened in some session, for the keeper.
    stirred: Mutex<Instant>,
    stir: Notify,
    /// The subagents of some agent have to be read.
    crews: Notify,
    /// What sessions can be started with.
    offers: Offers,
    finder: Arc<Finder>,
    /// What the harnesses kept.
    past: Past,
    /// Held while a session goes on with a conversation, until it is listed: so
    /// that none is opened twice.
    resuming: tokio::sync::Mutex<()>,
    /// The prompts that came with a key.
    prompted: once::Prompted,
    /// What it takes to open the sessions again.
    returns: returns::Returns,
}

/// The connection to the host, or why there is none.
enum Link {
    Up(Host),
    /// There is one in a moment.
    Soon,
    Down(String),
}

struct Terminal {
    id: u64,
    live: Mutex<Live>,
    /// Marked whenever the screen was read or the agent told something itself,
    /// for those who wait for either.
    read: watch::Sender<()>,
    /// Held while text is submitted or its agent is told to use another model,
    /// so that the one does not mix with the other.
    submitting: tokio::sync::Mutex<()>,
    /// What its agent has begun, read when that asks something.
    steps: Mutex<transcript::Steps>,
}

impl Terminal {
    fn new(id: u64, live: Live) -> Self {
        Self {
            id,
            live: Mutex::new(live),
            read: watch::Sender::new(()),
            submitting: tokio::sync::Mutex::new(()),
            steps: Mutex::default(),
        }
    }

    fn live(&self) -> MutexGuard<'_, Live> {
        self.live.lock().expect("terminal lock")
    }

    /// What the key sends, in the state the program put its terminal.
    fn key(&self, name: &str) -> Vec<u8> {
        let modes = self.live().screen.modes();
        keys::named(name, modes).expect("the key is known")
    }

    /// Waits until what was typed just now shows on the screen and was read.
    async fn echoes(&self) {
        const ECHOES: Duration = Duration::from_millis(120);
        let typed = self.live().typed();
        let since = typed.map_or(ECHOES, |at| at.elapsed());
        sleep(ECHOES.saturating_sub(since)).await;
    }

    /// Waits until its screen, whenever it was read, is as `wanted`.
    async fn shows(&self, limit: Duration, wanted: impl Fn(&Live) -> bool) -> bool {
        let mut read = self.read.subscribe();
        let shown = async {
            loop {
                if wanted(&self.live()) {
                    return;
                }
                if read.changed().await.is_err() {
                    std::future::pending::<()>().await;
                }
            }
        };
        timeout(limit, shown).await.is_ok()
    }
}

pub(crate) fn unix_now() -> u64 {
    unix_seconds(SystemTime::now())
}

pub(crate) fn unix_seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

pub(crate) fn unix_millis() -> u64 {
    live::millis(SystemTime::now())
}

impl Terminals {
    /// Connects to the host and takes over the terminals it holds. Without
    /// a host there are none, until one can be reached.
    pub async fn start(setup: Setup) -> Result<Self> {
        let this = Self::with(setup, agents::shell(), files::home()).await;
        this.0.offers.ask_again();
        Ok(this)
    }

    /// [`Self::start`] for the user with this shell and home folder.
    async fn with(setup: Setup, shell: String, user: PathBuf) -> Self {
        let (look, looks) = mpsc::unbounded_channel();
        let inner = Inner {
            past: Past::new(setup.transcripts.clone()),
            resuming: tokio::sync::Mutex::default(),
            prompted: once::Prompted::default(),
            returns: returns::Returns::new(),
            setup,
            finder: Arc::new(Finder::new(&user)),
            user,
            host: Mutex::new(Link::Soon),
            terminals: Mutex::default(),
            closed: Mutex::default(),
            list: watch::Sender::new(Arc::from([])),
            places: Mutex::default(),
            tallies: Tallies::default(),
            offered: Mutex::default(),
            look,
            stirred: Mutex::new(Instant::now()),
            stir: Notify::new(),
            crews: Notify::new(),
            offers: Offers::new(shell.clone()),
            shell,
        };
        let this = Self(Arc::new(inner));
        this.recall().await;
        let (first, there) = oneshot::channel();
        tokio::spawn(this.clone().tend(looks, first));
        tokio::spawn(this.clone().keep_written());
        tokio::spawn(this.clone().keep());
        tokio::spawn(this.clone().keep_subagents());
        tokio::spawn(this.clone().relearn());
        let _ = timeout(FIRST, there).await;
        this
    }

    /// The sessions by number, whenever they change.
    pub fn sessions(&self) -> watch::Receiver<Arc<[Session]>> {
        self.0.list.subscribe()
    }

    /// Finds the folders below the user's home folder.
    pub fn finder(&self) -> Arc<Finder> {
        self.0.finder.clone()
    }

    /// The user's home folder, the harnesses the hub knows, the installed
    /// ones first, folders to start in, and whether more is on its way.
    pub async fn start_options(&self) -> Result<(String, Vec<Harness>, Vec<KnownFolder>, bool)> {
        let (harnesses, elsewhere, more) = self.0.offers.now().await;
        let this = self.clone();
        let known = spawn_blocking(move || files::known(&this.0.setup.home, elsewhere));
        let home = self.0.user.to_string_lossy().into_owned();
        Ok((home, harnesses, known.await?, more))
    }

    /// Opens a session that installs the harness or signs the user in to
    /// it, and that ends with that. Then the harnesses are asked anew.
    pub async fn set_up(
        &self,
        harness: &str,
        step: SetUpStep,
        viewport: Option<Viewport>,
    ) -> Result<String> {
        let agent =
            agents::named(harness).with_context(|| format!("no harness named `{harness}`"))?;
        let host = self.host()?;
        let start = agents::set_up(agent, step, &self.0.shell)?;
        let mut labels = BTreeMap::from([(live::NAME.to_owned(), agent.title.to_owned())]);
        if !viewport.is_none_or(|viewport| viewport.dark) {
            labels.insert(live::LIGHT.to_owned(), String::new());
        }
        let ended = self.0.offers.setting_up(agent, step);
        let session = self
            .launch(&host, start, self.0.user.clone(), viewport, labels, None)
            .await?;
        let mut list = self.sessions();
        let id = session.clone();
        tokio::spawn(async move {
            let _ = list.wait_for(|list| !list.iter().any(|s| s.id == id)).await;
            drop(ended);
        });
        Ok(session)
    }

    /// Opens a terminal and waits until it is in the list.
    async fn launch(
        &self,
        host: &Host,
        start: agents::Start,
        cwd: PathBuf,
        viewport: Option<Viewport>,
        labels: BTreeMap<String, String>,
        again: Option<u64>,
    ) -> Result<String> {
        let mut env = start.env;
        env.extend(language());
        let open = Open {
            argv: start.argv,
            env,
            cwd,
            size: viewport.map_or(SIZE, size),
            labels,
            again,
        };
        let session = host.open(open).await?.to_string();
        let mut list = self.sessions();
        let listed = list.wait_for(|list| list.iter().any(|s| s.id == session));
        let opened = async {
            let _ = listed.await;
            // One that comes back was on the list all the while.
            let there = |live: &Live| !live.is_away();
            match self.terminal(&session) {
                Ok(terminal) => terminal.shows(FIRST, there).await,
                Err(_) => true,
            }
        };
        let opened = timeout(FIRST, opened).await;
        if !opened.unwrap_or(false) {
            bail!("the terminal did not open");
        }
        Ok(session)
    }

    /// Opens a terminal as [`mphant_protocol::Command::NewSession`] says.
    /// Returns its session, and why the text was not sent when it was not.
    pub async fn open(&self, new: NewSession) -> Result<(String, Option<Refused>)> {
        let Some(tree) = &new.worktree else {
            return self.open_now(new, None).await;
        };
        if tree.again {
            let this = self.clone();
            return tokio::spawn(async move { this.open_again(new).await }).await?;
        }
        if new.resume.is_some() {
            bail!("Leave the working tree out: a conversation goes on in the folder it has.");
        }
        // On its own, so that a device that goes away leaves no half of it.
        let this = self.clone();
        tokio::spawn(async move { this.open_now(new, None).await }).await?
    }

    /// The same in the tree that went with the session `new` goes on from.
    async fn open_again(&self, new: NewSession) -> Result<(String, Option<Refused>)> {
        let cwd = Path::new(&new.cwd);
        let tree = if cwd.is_dir() {
            None
        } else {
            let env = self.0.offers.env().await;
            let env = env.context("The user's shell does not start.")?;
            Some(trees::make_again(cwd, &self.0.setup.home, env).await?)
        };
        let new = NewSession {
            worktree: None,
            ..new
        };
        let opened = self.open_now(new, None).await;
        if let (Err(_), Some(tree)) = (&opened, tree) {
            tree.undo().await;
        }
        opened
    }

    /// `back`: what the session was that comes back as this one.
    async fn open_now(
        &self,
        new: NewSession,
        back: Option<&Again>,
    ) -> Result<(String, Option<Refused>)> {
        let agent = match &new.harness {
            Some(name) => {
                Some(agents::named(name).with_context(|| format!("no harness named `{name}`"))?)
            }
            None => None,
        };
        let host = self.host_soon().await?;
        let mut resuming = None;
        let folder = match &new.resume {
            Some(id) => {
                resuming = Some(self.0.resuming.lock().await);
                let folder = self.resumable(agent, id, back.map(|back| back.id)).await?;
                files::folder(&folder, &self.0.user).map_err(|_| {
                    let said =
                        format!("Make the folder {folder} again to go on with this conversation.");
                    Refused(Why::Missing, said)
                })?
            }
            None => files::folder(&new.cwd, &self.0.user)?,
        };
        // opencode goes on with the model the conversation had, whatever it is
        // started with, and is told once it runs.
        let told_later =
            new.resume.is_some() && new.harness.as_deref() == Some("opencode") && back.is_none();
        let (model, effort) = (new.model.as_deref(), new.effort.as_deref());
        let mut chosen = Uses::default();
        let start = match agent {
            Some(agent) => {
                let (offers, resumes) = (&self.0.offers, new.resume.is_some());
                if resumes && agent.name == "grok" && effort.is_some() && back.is_none() {
                    refuse!(
                        Why::EffortLater {
                            agent: agent.title.to_owned()
                        },
                        "Leave the effort out and change it there: Grok Build goes on with the one the conversation had."
                    );
                }
                let mut how = match back {
                    Some(_) => offers.as_before(agent, model, effort, resumes).await?,
                    None => offers.check(agent, model, effort).await?,
                };
                if told_later {
                    how = Choice::default();
                }
                chosen.model.clone_from(&how.model);
                chosen.effort.clone_from(&how.effort);
                let (this, vim, resume) = (self.clone(), new.vim, new.resume.clone());
                spawn_blocking(move || {
                    let (setup, shell) = (&this.0.setup, &this.0.shell);
                    let dir = setup.home.join("terminals");
                    let resume = resume.as_deref();
                    agents::start(agent, vim, &how, resume, shell, &dir, &setup.cli)
                })
                .await??
            }
            None if new.model.is_some() || new.effort.is_some() => {
                bail!("a shell has no model and no effort to choose")
            }
            None => agents::start_shell(&self.0.shell),
        };
        let mut labels = back.map(Again::labels).unwrap_or_default();
        if let Some(agent) = agent {
            let given = match &start.session {
                Some(session) => format!("{} {session}", agent.name),
                None => agent.name.to_owned(),
            };
            labels.insert(live::GIVEN.to_owned(), given);
        }
        if !new.viewport.is_none_or(|viewport| viewport.dark) {
            labels.insert(live::LIGHT.to_owned(), String::new());
        }
        let made = match &new.worktree {
            Some(new) => {
                let branch = new.branch.as_deref();
                Some(self.make_tree(&folder, agent, branch).await?)
            }
            None => None,
        };
        let (tree, place) =
            made.map_or((None, folder.clone()), |(tree, place)| (Some(tree), place));
        // Nobody gets the one of a session that is open, but that session itself.
        let was = new.was.as_deref();
        let was = was.filter(|was| back.is_some() || self.terminal(was).is_err());
        let again = self.free_again(was).await;
        if let (Some(again), None) = (again, back) {
            self.0.returns.begins(again);
        }
        let launched = self.launch(&host, start, place, new.viewport, labels, again);
        let session = match (launched.await, tree) {
            (Err(error), Some(tree)) => {
                tree.undo().await;
                return Err(error);
            }
            (launched, _) => launched?,
        };
        drop(resuming);
        if back.is_none() {
            let this = self.clone();
            let used = spawn_blocking(move || {
                files::used(&this.0.setup.home, &folder.to_string_lossy(), unix_now())
            });
            if let Err(e) = used.await.map_err(Into::into).flatten() {
                eprintln!("mphd: {e:#}");
            }
        }

        let terminal = self.terminal(&session)?;
        {
            let mut live = terminal.live();
            (live.chosen, live.vim) = (chosen, new.vim);
        }
        let ready = match agent {
            Some(_) => terminal.shows(STARTUP, Live::ready).await,
            None => terminal.shows(FIRST, Live::printed).await,
        };
        let runs = terminal.live().agent.is_some();
        if told_later && ready && runs && (model.is_some() || effort.is_some()) {
            // What is said first is meant for the model that was chosen.
            if let Err(e) = self.set_model(&session, model, effort, None).await {
                return Ok((session, Some(e.into())));
            }
        }
        // The session is open whatever becomes of the first message, so the
        // answer names it either way: asked again, the client would open a
        // second one.
        let text = new.text.filter(|text| !text.trim().is_empty());
        let meant = agent.map(|agent| MeantFor {
            agent: agent.name.to_owned(),
            run: None,
            conversation: None,
        });
        let meant = meant.as_ref();
        let unsent = match text {
            None => None,
            Some(_) if agent.is_some() && ready && !runs => {
                let said = "Its terminal says why it did not start.";
                Some(Refused(Why::Screen, said.into()))
            }
            Some(_) if agent.is_some() && !ready => {
                let said = "Send it once it takes input: it is slow to start.";
                Some(Refused(Why::Soon, said.into()))
            }
            Some(text) => self
                .submit(&terminal, &text, meant, None)
                .await
                .err()
                .map(|e| match Refused::from(e) {
                    Refused(Why::Asks, _) => Refused(Why::Asks, ASKS_FIRST.into()),
                    refused => refused,
                }),
        };
        Ok((session, unsent))
    }

    fn note_closed(&self, terminal: &Arc<Terminal>, exited: bool) {
        let mut closed = self.0.closed.lock().expect("closed lock");
        closed.retain(|_, closed| !closed.is_over());
        let ends = Closed {
            exited,
            terminal: Arc::downgrade(terminal),
        };
        closed.insert(terminal.id, ends);
    }

    /// The number of a session that has ended, once nothing can reach it under
    /// that any more.
    async fn free_again(&self, was: Option<&str>) -> Option<u64> {
        /// Longer than the host takes to end all programs.
        const ENDS: Duration = Duration::from_secs(5);
        const PAUSE: Duration = Duration::from_millis(20);
        let id = was?.parse().ok()?;
        let over = async {
            loop {
                {
                    let mut closed = self.0.closed.lock().expect("closed lock");
                    if closed.get(&id).is_none_or(Closed::is_over) {
                        closed.remove(&id);
                        return;
                    }
                }
                sleep(PAUSE).await;
            }
        };
        timeout(ENDS, over).await.is_ok().then_some(id)
    }

    /// What the harnesses kept that can be gone on with, and which of it a
    /// session has open: see [`mphant_protocol::Command::Conversations`].
    pub async fn kept_conversations(&self, limit: usize) -> Result<Vec<Conversation>> {
        let this = self.clone();
        let mut kept = spawn_blocking(move || this.0.past.list(limit)).await?;
        self.note_open(kept.iter_mut());
        Ok(kept)
    }

    /// Those in which `query` was said, and whether there may be more: see
    /// [`mphant_protocol::Command::FindConversations`]. Blocks.
    pub fn find_conversations(
        &self,
        query: &str,
        limit: usize,
        given_up: &AtomicBool,
    ) -> Result<(Vec<FoundConversation>, bool)> {
        /// The answer has to be there after two seconds.
        const TIME: Duration = Duration::from_millis(1800);
        let until = Instant::now() + TIME;
        let (mut found, more) = self.0.past.search(query, limit, until, given_up)?;
        self.note_open(found.iter_mut().map(|one| &mut one.conversation));
        Ok((found, more))
    }

    /// Notes which of `kept` a session has open.
    fn note_open<'a>(&self, kept: impl Iterator<Item = &'a mut Conversation>) {
        let mut kept: Vec<_> = kept.collect();
        for terminal in self.all() {
            let live = terminal.live();
            let has = live.conversation();
            let open = has.and_then(|(agent, id)| {
                let mut kept = kept.iter_mut();
                kept.find(|one| one.agent == agent && one.id == id)
            });
            if let Some(open) = open {
                open.session = Some(terminal.id.to_string());
            }
        }
    }

    /// The session that has the conversation `id` of `agent` open. `own`: the one
    /// that comes back with it, before others that would.
    fn has_open(&self, agent: &agents::Known, id: &str, own: Option<u64>) -> Option<u64> {
        let all = self.all();
        let mut others = all.iter().filter(|terminal| Some(terminal.id) != own);
        let open = others.find(|one| {
            let live = one.live();
            let waits = own.is_some() && live.is_away();
            let has = live.conversation() == Some((agent.name, id));
            drop(live);
            has && (!waits || self.0.returns.opens(one.id))
        });
        open.map(|open| open.id)
    }

    /// The folder in which `agent` goes on with the conversation `id`, or why
    /// it cannot. `own`: the session that does so.
    async fn resumable(
        &self,
        agent: Option<&'static agents::Known>,
        id: &str,
        own: Option<u64>,
    ) -> Result<String> {
        let agent = agent.context("A shell has no conversation to go on with.")?;
        let title = agent.title;
        if !transcript::AGENTS.contains(&agent.name) {
            refuse!(
                Why::ResumeThere {
                    agent: title.to_owned()
                },
                "Miniphant does not know how {title} goes on with a conversation."
            );
        }
        if let Some(open) = self.has_open(agent, id, own) {
            refuse!(
                Why::Open,
                "Go to session {open}: it has this conversation open."
            );
        }
        let (this, wanted) = (self.clone(), id.to_owned());
        let kept = spawn_blocking(move || this.0.past.find(agent.name, &wanted)).await?;
        let kept = kept.with_context(|| {
            let said = format!("{title} has no conversation `{id}`.");
            Refused(Why::Missing, said)
        })?;
        Ok(kept.cwd)
    }

    /// Makes the working tree a new session of `agent`'s in `folder` is to have,
    /// and returns it with the folder the session starts in.
    async fn make_tree(
        &self,
        folder: &Path,
        agent: Option<&agents::Known>,
        branch: Option<&str>,
    ) -> Result<(Tree, PathBuf)> {
        let env = self.0.offers.env().await;
        let env = env.context("The user's shell does not start.")?;
        // Else there would be a tree for nothing.
        if let Some(agent) = agent
            && files::program(env.path(), agent.program).is_none()
        {
            refuse!(
                Why::NotInstalled {
                    agent: agent.title.to_owned()
                },
                "Install {} on this machine first.",
                agent.title
            );
        }
        let who = agent.map_or("shell", |agent| agent.name);
        trees::make(folder, branch, who, env).await
    }

    /// Ends the session, with every program in it.
    pub async fn close(&self, session: &str) -> Result<()> {
        let terminal = self.terminal(session)?;
        let host = self.host_of(&terminal)?;
        self.forget(terminal.id).await;
        self.note_closed(&terminal, host.is_none());
        if let Some(host) = host {
            host.close(terminal.id);
        }
        self.remove(terminal.id, None);
        Ok(())
    }

    /// Ends the session and removes the working tree the hub made for it, or
    /// says why that has to stay, and the session goes on.
    pub async fn close_with_tree(&self, session: &str) -> Result<()> {
        /// How long the host may take to end all programs.
        const ENDS: Duration = Duration::from_secs(5);
        const PAUSE: Duration = Duration::from_millis(50);
        let terminal = self.terminal(session)?;
        let env = self.0.offers.env().await;
        let env = env.context("The user's shell does not start.")?;
        let tree = Tree::removable(Path::new(&self.cwd(session)?), env).await?;
        let others = self.all().into_iter().filter(|one| one.id != terminal.id);
        for other in others {
            let live = other.live();
            let there = live.cwd.as_ref().map(Path::new);
            if there.is_some_and(|cwd| cwd.starts_with(tree.top())) {
                refuse!(
                    Why::Shared,
                    "Session {} works in this working tree too.",
                    other.id
                );
            }
        }
        self.close(session).await?;
        let first = terminal.live().first;
        let home = self.0.setup.home.clone();
        // On its own, so that a device that goes away leaves no half of it.
        tokio::spawn(async move {
            // What still ran there could write into it meanwhile.
            let ended = async {
                while mphant_term::runs(first) {
                    sleep(PAUSE).await;
                }
            };
            let _ = timeout(ENDS, ended).await;
            tree.remove(&home).await
        })
        .await?
        .context("The session has ended, but its working tree stays")
    }

    pub fn rename(&self, session: &str, name: Option<String>) -> Result<()> {
        let terminal = self.terminal(session)?;
        let name = name
            .map(|name| name.trim().to_owned())
            .filter(|name| !name.is_empty());
        if let Some(host) = self.host_of(&terminal)? {
            host.label(terminal.id, live::NAME, name.as_deref());
        }
        terminal.live().name = name;
        self.publish();
        Ok(())
    }

    /// Keeps the session at hand, on every device, or lets it go again.
    pub fn pin(&self, session: &str, on: bool) -> Result<()> {
        let terminal = self.terminal(session)?;
        if let Some(host) = self.host_of(&terminal)? {
            host.label(terminal.id, live::PINNED, on.then_some("yes"));
        }
        terminal.live().pinned = on;
        self.publish();
        Ok(())
    }

    /// The user looked at the session: what is done is no news any more.
    pub fn seen(&self, session: &str) -> Result<()> {
        self.looked(session)?;
        let terminal = self.terminal(session)?;
        let label = {
            let mut live = terminal.live();
            live.status.seen().then(|| live.told_label())
        };
        if let Some(label) = label {
            if let Ok(host) = self.host() {
                host.label(terminal.id, live::TOLD, Some(&label));
            }
            self.publish();
        }
        Ok(())
    }

    /// Submits `text` to the agent it is `meant` for in place of what stands
    /// in its text field. Without one it goes to the agent there is, or as a
    /// command line to a shell that no agent has left.
    pub async fn prompt(&self, session: &str, text: &str, meant: Option<&MeantFor>) -> Result<()> {
        let terminal = self.terminal(session)?;
        self.submit(&terminal, text, meant, None).await
    }

    /// Submits `text`, and with a `mark` ([`once`]) notes it on the terminal
    /// as it goes out.
    async fn submit(
        &self,
        terminal: &Terminal,
        text: &str,
        meant: Option<&MeantFor>,
        mark: Option<&str>,
    ) -> Result<()> {
        terminal.live().interrupt_reading();
        let _turn = terminal.submitting.lock().await;
        self.until_back(terminal).await?;
        let text = self.with_mentioned(terminal, text).await?;
        self.submit_now(terminal, &text, meant, mark).await
    }

    /// The same for one who holds [`Terminal::submitting`].
    async fn submit_now(
        &self,
        terminal: &Terminal,
        text: &str,
        meant: Option<&MeantFor>,
        mark: Option<&str>,
    ) -> Result<()> {
        let host = self.host()?;
        // What was typed just now may not show yet, and would stay.
        terminal.echoes().await;
        let goes_out = || {
            if let Some(mark) = mark {
                let label = terminal.live().went_out(mark);
                host.label(terminal.id, live::PROMPTED, Some(&label));
            }
        };
        // Before it takes input there is nobody to read it: some throw away
        // what was typed until then, and a shell would run it.
        let starting = {
            let live = terminal.live();
            if live.agent.is_some() {
                live.addressed(meant)?;
            }
            live.starts()
        };
        if starting && !terminal.shows(STARTUP, |live| !live.starts()).await {
            refuse!(Why::Soon, "Send it once it takes input: it is starting.");
        }
        if starting && terminal.live().agent.is_none() {
            refuse!(Why::Screen, "Its terminal says why it did not start.");
        }
        let to = terminal.live().addressed(meant)?;
        let agent = matches!(to, To::Agent(_));
        let typist = Typist {
            host: &host,
            terminal,
            to,
        };
        // The status follows the screen only after a moment: one who sends
        // right after answering a question would hear that it is still open.
        // Its text field back on show says that it is gone.
        let blocked = {
            let live = terminal.live();
            live.status.told() == SessionStatus::Blocked && !live.asks()
        };
        // Where the field was read before, it has to be read again: else a
        // draft that nobody sees would go out with the text.
        let there = |live: &Live| live.field.text().is_some() || !live.shows_field();
        if blocked && !terminal.shows(TAKES, there).await {
            return Err(asks_first());
        }
        {
            let live = terminal.live();
            if live.asks() {
                return Err(asks_first());
            }
            if agent && live.field.has_dialog() {
                refuse!(Why::Screen, "Close the menu that is open in it, then send.");
            }
        }
        let first = agent && !terminal.live().was_told();
        let text = text.trim_end_matches(['\n', '\r']);
        if agent && !terminal.shows(TAKES, there).await {
            refuse!(Why::Screen, "Send it once its text field shows.");
        }
        if !agent {
            let modes = terminal.live().screen.modes();
            terminal.live().reaches(&typist.to)?;
            goes_out();
            typist.write(keys::paste(text, modes))?;
            return typist.press("enter", 1);
        }
        insert(&typist).await?;
        if first {
            // It may put a question of its own over its first screen, which
            // the key that sends the text would answer.
            let stands = async {
                while terminal.shows(SETTLES, |live| !live.printed()).await {
                    terminal.shows(TAKES, Live::printed).await;
                }
            };
            let _ = timeout(SOON * 2, stands).await;
        }
        // Nothing is typed into a question, and none answered by accident.
        let asks = || {
            let live = terminal.live();
            live.field.has_dialog() || live.asks()
        };
        if asks() {
            return Err(asks_first());
        }
        fill(&typist, text).await?;
        if command(text) == Some(text) {
            choose(&typist, text)?;
        }
        if asks() {
            return Err(asks_first());
        }
        terminal.live().reaches(&typist.to)?;
        goes_out();
        typist.press("enter", 1)?;
        // Without a field to read there is no telling.
        if !terminal.live().shows_field() {
            return Ok(());
        }
        let sent = |live: &Live| {
            live.field.has_dialog() || live.field.text().is_none_or(|text| text.is_empty())
        };
        // In Antigravity's menu enter completes a command that may have words
        // behind it, and only the next one sends it.
        let completed = |live: &Live| {
            let agent = live.agent.as_ref().map(live::Agent::name);
            agent == Some("agy")
                && command(text) == Some(text)
                && live.field.text() == Some(text)
                && live.field.area.is_some_and(|area| !area.open)
        };
        let either = |live: &Live| sent(live) || completed(live);
        if terminal.shows(SENDS, either).await && completed(&terminal.live()) {
            typist.press("enter", 1)?;
        }
        if !terminal.shows(SENDS, sent).await {
            refuse!(
                Why::Screen,
                "Press Enter in its terminal: the text stands in its text field."
            );
        }
        // An agent that is still drawing its first screens may have emptied
        // the field itself, or cover it with a question.
        let begins = |live: &Live| live.took_up(text);
        if !first || text.starts_with(['/', '!']) {
            return Ok(());
        }
        if !terminal.shows(SENDS, begins).await {
            if asks() {
                return Err(asks_first());
            }
            refuse!(
                Why::Soon,
                "Send it again: it lost the text while it started."
            );
        }
        terminal.live().took_prompt();
        Ok(())
    }

    /// Stops what the session does now, in the way its harness wants it.
    /// The first key is pressed at once, more only if that was not enough:
    /// Escape first leaves Insert mode, or has to be pressed twice, and
    /// Ctrl-C first empties the text field.
    pub fn stop(&self, session: &str, meant: Option<&MeantFor>) -> Result<()> {
        /// How long a key may take to have its effect.
        const STOPS: Duration = Duration::from_millis(700);
        let host = self.host()?;
        let terminal = self.terminal(session)?;
        let busy = |live: &Live| {
            live.reading.is_none() && live.does() != Doing::Nothing && !live.others_ask()
        };
        let (to, (names, times)): (To, (&[&str], usize)) = {
            let live = terminal.live();
            if !busy(&live) {
                return Ok(());
            }
            // A command that the user runs where an agent was is theirs to stop.
            let to = match meant {
                None if live.agent.is_none() => To::Shell,
                _ => live.addressed(meant)?,
            };
            let asks = live.asks();
            let how: (&[&str], usize) = match live.agent.as_ref().map(live::Agent::name) {
                // A second one would be on its way to ending it.
                Some("claude") if !asks => (&["ctrl+c"], 1),
                Some("grok") => (&["ctrl+c"], if asks { 1 } else { 2 }),
                Some("opencode") if !asks => (&["esc", "esc"], 2),
                Some("codex" | "omp") if !asks => (&["esc"], 3),
                // Two that come after it has stopped open its tree.
                Some("pi") if !asks => (&["esc"], 2),
                // It goes on when a question is skipped.
                Some("agy") => (&["esc"], 3),
                Some(_) => (&["esc"], 1),
                None => (&["ctrl+c"], 1),
            };
            (to, how)
        };
        let names: Vec<String> = names.iter().map(|&name| name.to_owned()).collect();
        press(&host, &terminal, &names, Some(&to))?;
        if times == 1 {
            return Ok(());
        }
        tokio::spawn(async move {
            for _ in 1..times {
                let typing = terminal.live().field.typing;
                let answered = |live: &Live| !busy(live) || live.field.typing != typing;
                terminal.shows(STOPS, answered).await;
                let goes_on = busy(&terminal.live());
                if !goes_on || press(&host, &terminal, &names, Some(&to)).is_err() {
                    return;
                }
            }
        });
        Ok(())
    }

    /// Presses keys, e.g. `shift+tab`, in whatever is there unless they are
    /// `meant` for an agent.
    pub fn keys(&self, session: &str, names: &[String], meant: Option<&MeantFor>) -> Result<()> {
        let host = self.host()?;
        let terminal = self.terminal(session)?;
        let to = meant.map(|meant| terminal.live().addressed(Some(meant)));
        press(&host, &terminal, names, to.transpose()?.as_ref())
    }

    /// Presses `names` if the session still asks what `seen` stands for,
    /// else returns what it asks now. Then types and sends `text`, if the
    /// answer is one that takes words.
    pub async fn answer(
        &self,
        session: &str,
        seen: &str,
        names: &[String],
        text: Option<&str>,
        meant: Option<&MeantFor>,
    ) -> Result<Result<(), Option<Question>>> {
        let host = self.host()?;
        let terminal = self.terminal(session)?;
        let now = self.asked_with_number(&terminal).await?;
        let Some((question, number)) = now.as_ref().filter(|(question, _)| question.seen == seen)
        else {
            return Ok(Err(now.map(|(question, _)| question)));
        };
        let to = terminal.live().addressed(meant)?;
        let approves = question.kind == QuestionKind::Approval;
        let Some(text) = text else {
            // omp leaves out what is pressed in the first moment of an
            // approval, as it may have been meant for its text field.
            let guards = {
                let live = terminal.live();
                let omp = live
                    .agent
                    .as_ref()
                    .is_some_and(|agent| agent.name() == "omp");
                let stood = live.asking.map(|since| since.elapsed());
                stood.filter(|_| omp && approves)
            };
            if let Some(stood) = guards {
                sleep(GUARDS.saturating_sub(stood)).await;
            }
            if !terminal.live().questions.takes(*number, approves) {
                return self.asked(&terminal).await.map(Err);
            }
            press(&host, &terminal, names, Some(&to))?;
            return Ok(Ok(()));
        };
        // A line of its own would send the ones before it.
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut choices = question.choices.iter();
        if !choices.any(|choice| choice.writes && choice.keys == names) {
            bail!("This answer takes no words.");
        }
        if text.is_empty() {
            bail!("Write an answer first.");
        }
        let _turn = terminal.submitting.lock().await;
        if !terminal.live().questions.takes(*number, approves) {
            return self.asked(&terminal).await.map(Err);
        }
        press(&host, &terminal, names, Some(&to))?;
        if !terminal.shows(TAKES, Live::takes_words).await {
            refuse!(
                Why::Screen,
                "Write the answer in its terminal: it did not take the words."
            );
        }
        let write = |bytes: Vec<u8>| {
            let mut live = terminal.live();
            live.reaches(&to)?;
            live.types(&bytes);
            live.write(&host, terminal.id, bytes, Some(&to));
            anyhow::Ok(())
        };
        // It may still be drawing the field it takes them in.
        sleep(PASTE).await;
        write(text.into_bytes())?;
        sleep(PASTE).await;
        write(terminal.key("enter"))?;
        Ok(Ok(()))
    }

    /// The last `lines` lines of the terminal.
    pub fn read(&self, session: &str, lines: usize) -> Result<String> {
        Ok(self.terminal(session)?.live().screen.text(lines))
    }

    /// Someone looks at the session: what its folder has changed is counted
    /// again if that was a while ago.
    pub fn looked(&self, session: &str) -> Result<()> {
        let cwd = self.terminal(session)?.live().cwd.clone();
        if let Some(cwd) = cwd {
            self.recount(cwd, false);
        }
        Ok(())
    }

    /// Counts what `folder` has changed, beside everything else. `changed`
    /// when it surely has, not only when someone looks.
    fn recount(&self, folder: String, changed: bool) {
        if !self.0.tallies.begin(&folder, changed) {
            return;
        }
        let this = self.clone();
        spawn_blocking(move || {
            loop {
                let started = Instant::now();
                // Outside a repository there is nothing to count.
                let changes = worktree::snapshot(&folder)
                    .and_then(|tree| worktree::changes(&folder, &tree))
                    .ok();
                let again = this.0.tallies.finish(&folder, started, changes);
                this.publish();
                if !again {
                    return;
                }
            }
        });
    }

    /// The folder the session works in.
    pub fn cwd(&self, session: &str) -> Result<String> {
        let terminal = self.terminal(session)?;
        let cwd = terminal.live().cwd.clone();
        cwd.context("this session has no working folder")
    }

    /// The first program of its terminal: for the system it leads a session,
    /// which all are in that were started there.
    pub(crate) fn leader(&self, session: &str) -> Result<u32> {
        Ok(self.terminal(session)?.live().first)
    }

    /// Where the conversation of the session's agent is; none for a shell
    /// and for an agent whose conversation the hub does not read. Of a subagent
    /// by `<session>/<id>`.
    pub fn transcript(&self, session: &str) -> Result<Option<transcript::Reference>> {
        if let (session, Some(subagent)) = parts(session) {
            return self.subagent(session, subagent).map(Some);
        }
        let terminal = self.terminal(session)?;
        let live = terminal.live();
        Ok(live.reference(&self.0.setup.transcripts))
    }

    /// Hears whenever something may have happened in the session: its terminal
    /// was read, or its agent told something itself. None when it is gone.
    pub(crate) fn signs(&self, session: &str) -> Option<watch::Receiver<()>> {
        Some(self.terminal(parts(session).0).ok()?.read.subscribe())
    }

    /// The texts the session's agent wrote last, one of them perhaps still
    /// on its way, and whether it goes on. None for what has no agent.
    pub(crate) fn writes(&self, session: &str) -> Option<(Vec<Text>, bool)> {
        let terminal = self.terminal(session).ok()?;
        let mut live = terminal.live();
        live.agent.as_ref()?;
        let now = Instant::now();
        if live.writes.ask(now) {
            let _ = self.0.look.send(terminal.id);
        }
        let works = live.status.in_turn();
        Some(live.writes.texts(works, now))
    }

    /// What changed in the session's folder: in its working tree against
    /// `HEAD`, or during one of its turns; and the turns there are.
    pub async fn diff(
        &self,
        session: &str,
        turn: Option<u32>,
    ) -> Result<(Vec<FileDiff>, Vec<DiffTurn>)> {
        let cwd = self.cwd(session)?;
        let folder = cwd.clone();
        let terminal = self.terminal(session)?;
        let started = Instant::now();
        let (trees, uncounted) = {
            let live = terminal.live();
            let trees = turn.map(|number| live.turns.trees(number)).transpose()?;
            (trees, live.turns.uncounted())
        };
        let (files, counts) = spawn_blocking(move || -> Result<_> {
            let (from, to) = match trees {
                Some((start, Some(end))) => (start, end),
                // A turn that goes on: up to now.
                Some((start, None)) => (start, worktree::snapshot(&cwd)?),
                None => (worktree::head(&cwd)?, worktree::snapshot(&cwd)?),
            };
            let files = worktree::diff(&cwd, &from, &to)?;
            let counts: Vec<(u32, u32)> = uncounted
                .into_iter()
                .filter_map(|(n, start, end)| Some((n, worktree::count(&cwd, &start, &end).ok()?)))
                .collect();
            Ok((files, counts))
        })
        .await??;
        let mut live = terminal.live();
        for (number, files) in counts {
            live.turns.counted(number, files);
        }
        let turns = live.turns.list();
        drop(live);
        if turn.is_none() {
            let changes = worktree::sum(&files);
            self.0.tallies.record(&folder, started, changes);
            self.publish();
        }
        Ok((files, turns))
    }

    /// Shows the session's terminal to a device. One without `control` only
    /// looks at it, at the size it has.
    pub fn attach(&self, session: &str, viewport: Option<Viewport>, control: bool) -> Result<View> {
        let terminal = self.terminal(session)?;
        let host = self.host_of(&terminal)?;
        self.looked(session)?;
        let window = Arc::new(Window::new());
        let view = View {
            terminals: self.clone(),
            terminal: terminal.clone(),
            window: window.clone(),
            viewport: viewport.filter(|_| control),
            control,
        };
        let mut live = terminal.live();
        // Drawn at the size the terminal has from here on.
        let settles = view.viewport.is_some_and(|viewport| {
            self.claim(host.as_ref(), &terminal, &mut live, &window, viewport)
        });
        if settles {
            window.wait_for_drawing();
        } else {
            window.state(live.state());
            window.draw(live.screen.redraw(SCROLLBACK));
        }
        live.windows.push(window);
        drop(live);
        Ok(view)
    }

    /// Gives the terminal the size of the device that `window` is. Returns
    /// whether it has that only in a moment.
    fn claim(
        &self,
        host: Option<&Host>,
        terminal: &Terminal,
        live: &mut Live,
        window: &Arc<Window>,
        viewport: Viewport,
    ) -> bool {
        live.owner = Some(Arc::downgrade(window));
        if live.light == viewport.dark {
            live.light = !viewport.dark;
            let tells = live.screen.set_dark(viewport.dark);
            if let Some(host) = host {
                if !tells.is_empty() {
                    host.write(terminal.id, tells);
                }
                host.label(terminal.id, live::LIGHT, live.light.then_some(""));
            }
            self.0.returns.stir();
        }
        if live.is_away() {
            // Its program has not drawn anything for another size.
            live.screen.resize(size(viewport));
            return false;
        }
        let settles = live.asks_size(size(viewport), window, Instant::now());
        if settles {
            let _ = self.0.look.send(terminal.id);
        }
        settles
    }

    /// Comes back once all that was done to the terminals has left this process:
    /// a name, what was typed. To wait for before the hub ends.
    pub async fn done(&self) {
        self.rest().await;
        if let Ok(host) = self.host() {
            let _ = timeout(SOON, host.written()).await;
        }
    }

    fn host(&self) -> Result<Host> {
        match &*self.0.host.lock().expect("host lock") {
            Link::Up(host) => Ok(host.clone()),
            Link::Soon => bail!("The hub lost its terminals for a moment. Try again."),
            Link::Down(why) => bail!("{why}"),
        }
    }

    /// The host, once there is one again.
    async fn host_soon(&self) -> Result<Host> {
        const PAUSE: Duration = Duration::from_millis(20);
        let there = async {
            while matches!(&*self.0.host.lock().expect("host lock"), Link::Soon) {
                sleep(PAUSE).await;
            }
        };
        let _ = timeout(FIRST, there).await;
        self.host()
    }

    /// The host that has the terminal; none for a session without one.
    fn host_of(&self, terminal: &Terminal) -> Result<Option<Host>> {
        if terminal.live().is_away() {
            return Ok(None);
        }
        self.host().map(Some)
    }

    fn terminal(&self, session: &str) -> Result<Arc<Terminal>> {
        let id = session.parse().ok();
        id.and_then(|id| self.by_id(id))
            .with_context(|| Refused(Why::NoSession, "no such session".into()))
    }

    fn by_id(&self, id: u64) -> Option<Arc<Terminal>> {
        let terminals = self.0.terminals.lock().expect("terminals lock");
        terminals.get(&id).cloned()
    }

    /// Every terminal there is, by number.
    fn all(&self) -> Vec<Arc<Terminal>> {
        let terminals = self.0.terminals.lock().expect("terminals lock");
        terminals.values().cloned().collect()
    }

    /// Takes the terminal off the list and tells the devices that show it.
    fn remove(&self, id: u64, reason: Option<&str>) {
        let removed = self.0.terminals.lock().expect("terminals lock").remove(&id);
        if let Some(terminal) = removed {
            for window in terminal.live().windows.drain(..) {
                window.end(reason.map(str::to_owned));
            }
            self.publish();
        }
    }

    /// The session as the list has it. Whoever changes anything of it calls
    /// [`Self::publish`] after that, or has the terminal read again.
    fn session(&self, terminal: &Terminal, places: &HashMap<String, Place>) -> Session {
        let live = terminal.live();
        let changes = live.cwd.as_ref().and_then(|cwd| self.0.tallies.get(cwd));
        Session {
            changes,
            ..live.session(terminal.id, &self.0.user, places)
        }
    }

    /// Tells every device the sessions, if this one is not on the list as it
    /// is now. The others are not looked at for that. False when that cannot
    /// be said yet: a list is just being made, which may have it as it was, and
    /// waits for sessions that are busy.
    fn publish_one(&self, terminal: &Terminal) -> bool {
        let listed = {
            let places = match self.0.places.try_lock() {
                Err(TryLockError::WouldBlock) => return false,
                places => places.expect("places lock"),
            };
            let now = self.session(terminal, &places);
            self.0.list.borrow().contains(&now)
        };
        if !listed {
            self.publish();
        }
        true
    }

    /// Tells every device the sessions, if they changed.
    fn publish(&self) {
        // Held to the end, so that two calls cannot tell them out of order.
        let places = self.0.places.lock().expect("places lock");
        let list: Vec<Session> = self
            .all()
            .iter()
            .map(|terminal| self.session(terminal, &places))
            .collect();
        self.0.list.send_if_modified(|told| {
            let changed = **told != *list;
            if changed {
                *told = list.into();
            }
            changed
        });
    }

    // ── Hearing the host ───────────────────────────────────────────────

    /// Keeps a connection to the host and follows what it says, for as long
    /// as the hub runs.
    async fn tend(self, mut looks: mpsc::UnboundedReceiver<u64>, first: oneshot::Sender<()>) {
        let mut first = Some(first);
        let mut reported = String::new();
        loop {
            let setup = &self.0.setup;
            match Host::connect(&setup.home, &setup.host).await {
                Ok((host, mut events)) => {
                    reported.clear();
                    *self.0.host.lock().expect("host lock") = Link::Up(host.clone());
                    self.follow(&host, &mut events, &mut looks, &mut first)
                        .await;
                    // The sessions stay on the list: they go on, or are opened
                    // again.
                    *self.0.host.lock().expect("host lock") = Link::Soon;
                    self.let_go().await;
                    let lost = "the connection to the process that holds them broke off";
                    setup.troubles.note(TroubleKind::Terminals, None, lost);
                    sleep(RECONNECT).await;
                }
                Err(e) => {
                    let is_old = e.is::<Incompatible>();
                    let why = match e.downcast_ref::<Incompatible>() {
                        Some(_) => format!(
                            "The terminals of an older Miniphant are still open: {e}. \
                             End them with `mphd terminals stop`, which ends the programs in them."
                        ),
                        None => format!("The hub cannot open terminals: {e:#}"),
                    };
                    if reported != why {
                        eprintln!("mphd: {why}; retrying");
                        reported.clone_from(&why);
                        setup.troubles.note(TroubleKind::Terminals, None, &why);
                    }
                    // Those on their way back come once there is a host.
                    for terminal in self.all() {
                        if is_old || !terminal.live().is_away() {
                            self.remove(terminal.id, Some(&why));
                        }
                    }
                    *self.0.host.lock().expect("host lock") = Link::Down(why);
                    if let Some(first) = first.take() {
                        let _ = first.send(());
                    }
                    sleep(RETRY).await;
                }
            }
        }
    }

    /// Follows the host until the connection is lost.
    async fn follow(
        &self,
        host: &Host,
        events: &mut mpsc::Receiver<HostEvent>,
        looks: &mut mpsc::UnboundedReceiver<u64>,
        first: &mut Option<oneshot::Sender<()>>,
    ) {
        // The terminals to read, and when.
        let mut due: HashMap<u64, Instant> = HashMap::new();
        let mut held: HashSet<u64> = HashSet::new();
        loop {
            let next = due.values().min().copied();
            let event = tokio::select! {
                biased;
                // What is due goes first, or a terminal that prints without
                // end would keep the others from being read.
                () = async {
                    match next {
                        Some(at) => tokio::time::sleep_until(at.into()).await,
                        None => std::future::pending().await,
                    }
                } => {
                    let now = Instant::now();
                    due.retain(|&id, at| {
                        if *at > now {
                            return true;
                        }
                        match self.look(host, id, now) {
                            Some(again) => {
                                *at = now + again;
                                true
                            }
                            None => false,
                        }
                    });
                    continue;
                }
                Some(id) = looks.recv() => {
                    due.insert(id, Instant::now());
                    continue;
                }
                event = events.recv() => event,
            };
            match event {
                Some(HostEvent::Held(terminal)) => {
                    let id = terminal.id;
                    held.insert(id);
                    self.hold(host, terminal);
                    due.insert(id, Instant::now());
                }
                Some(HostEvent::Ready) => {
                    self.found(host, &held);
                    for &id in &held {
                        self.look(host, id, Instant::now());
                    }
                    self.publish();
                    if let Some(first) = first.take() {
                        let _ = first.send(());
                    }
                }
                Some(HostEvent::Output { id, offset, bytes }) => {
                    let Some(terminal) = self.by_id(id) else {
                        continue;
                    };
                    let mut live = terminal.live();
                    let fed = live.feed(&bytes, offset);
                    if !fed.answer.is_empty() {
                        host.write(id, fed.answer);
                    }
                    if live.checkpoint_due {
                        live.checkpoint(host, id);
                    }
                    let now = Instant::now();
                    let since = *live.unread.get_or_insert(now);
                    let read = (now + SETTLED).min(since + UNSETTLED);
                    let settles = live.settling.as_ref().map(|settling| settling.due());
                    drop(live);
                    due.insert(id, settles.map_or(read, |at| at.min(read)));
                }
                Some(HostEvent::Foreground { id, pid }) => {
                    if let Some(terminal) = self.by_id(id) {
                        terminal.live().foreground(pid);
                        due.insert(id, Instant::now());
                    }
                }
                Some(HostEvent::Labelled { id, key, value }) => {
                    let Some(terminal) = self.by_id(id) else {
                        continue;
                    };
                    let mut live = terminal.live();
                    match key.as_str() {
                        CONVERSATION => {
                            live.hooked(value);
                            due.insert(id, Instant::now());
                            self.stir();
                        }
                        SAYS => {
                            let works = live.status.in_turn();
                            live.writes.hear(&value, works, Instant::now());
                            // It is nothing to remember.
                            host.label(id, SAYS, None);
                        }
                        _ => continue,
                    }
                    terminal.read.send_replace(());
                }
                Some(HostEvent::Exited { id }) => {
                    due.remove(&id);
                    match self.by_id(id) {
                        Some(terminal) => self.note_closed(&terminal, true),
                        None => {
                            let mut closed = self.0.closed.lock().expect("closed lock");
                            if let Some(closed) = closed.get_mut(&id) {
                                closed.exited = true;
                            }
                        }
                    }
                    self.remove(id, None);
                    self.0.returns.stir();
                }
                Some(HostEvent::Gone) | None => return,
            }
        }
    }

    /// Takes over a terminal the host holds.
    fn hold(&self, host: &Host, held: mphant_term::Held) {
        let id = held.id;
        if self.0.returns.is_closed(id) {
            // The user ended it while it was opened again.
            return host.close(id);
        }
        let opens = self.0.returns.opens(id);
        let (mut live, answer) = Live::new(held);
        if !answer.is_empty() {
            host.write(id, answer);
        }
        let mut terminals = self.0.terminals.lock().expect("terminals lock");
        if let Some(known) = terminals.get(&id) {
            // The connection was lost for a moment, or it is opened again: the
            // devices still show it, and see what they missed.
            let mut before = known.live();
            live.takes_windows(&mut before);
            live.takes_back(&mut before);
            if opens {
                live.opened(&before, host, id);
            }
            let state = live.state();
            for window in &live.windows {
                window.state(state.clone());
                window.draw(live.screen.redraw(SCROLLBACK));
            }
            *before = live;
            return;
        }
        terminals.insert(id, Arc::new(Terminal::new(id, live)));
    }

    /// Reads the terminal's screen. Returns when to read it again although
    /// it prints nothing.
    fn look(&self, host: &Host, id: u64, now: Instant) -> Option<Duration> {
        let terminal = self.by_id(id)?;
        let mut live = terminal.live();
        if live.is_away() {
            return None;
        }
        let settles = self.settle(host, id, &mut live, now);
        let Look {
            told,
            crew,
            stirs,
            state,
            size,
            again,
        } = live.look(now);
        if let Some(agent) = &mut live.agent {
            self.learn(agent);
        }
        if let Some(size) = size {
            host.resize(id, size);
        }
        if live.checkpoint_due && live.unfolded.is_none() {
            live.checkpoint(host, id);
        }
        if let Some(state) = state {
            for window in &live.windows {
                window.state(state.clone());
            }
        }
        for (key, value) in live.labels() {
            host.label(id, key, value.as_deref());
            self.0.returns.stir();
        }
        if let Some(Told { from, to }) = told {
            let boundary = live.boundary(from, to, unix_now());
            match (boundary, live.cwd.clone()) {
                (Some((number, start)), Some(cwd)) => {
                    let (this, terminal) = (self.clone(), terminal.clone());
                    spawn_blocking(move || {
                        let started = Instant::now();
                        // Outside a repository there is nothing to compare.
                        let Ok(tree) = worktree::snapshot(&cwd) else {
                            return;
                        };
                        if !start && let Ok(changes) = worktree::changes(&cwd, &tree) {
                            this.0.tallies.record(&cwd, started, changes);
                        }
                        terminal.live().turns.record(number, start, tree);
                        this.publish();
                    });
                }
                // A command of a shell's ended.
                (None, Some(cwd)) if status::in_turn(from) && !status::in_turn(to) => {
                    self.recount(cwd, true);
                }
                _ => {}
            }
        }
        drop(live);
        terminal.read.send_replace(());
        if stirs {
            self.stir();
        }
        if crew {
            self.0.crews.notify_one();
        }
        let untold = (!self.publish_one(&terminal)).then_some(SETTLED);
        [settles, again, untold].into_iter().flatten().min()
    }

    // ── Keeping up with what the screens do not say ────────────────────

    fn stir(&self) {
        *self.0.stirred.lock().expect("stirred lock") = Instant::now();
        self.0.stir.notify_one();
    }

    /// Reads repositories and looks for transcripts while something happens
    /// in some session, and a little longer.
    async fn keep(self) {
        let mut places = Places::default();
        loop {
            let stirred = *self.0.stirred.lock().expect("stirred lock");
            if stirred.elapsed() > STIRRED {
                self.0.stir.notified().await;
            }
            self.find_transcripts().await;
            self.read_uses().await;
            let folders: HashSet<String> = self
                .all()
                .iter()
                .filter_map(|terminal| terminal.live().cwd.clone())
                .collect();
            places.refresh(folders.iter().map(String::as_str)).await;
            self.0.tallies.keep(&folders);
            *self.0.places.lock().expect("places lock") = folders
                .into_iter()
                .filter_map(|folder| Some((places.get(&folder)?.clone(), folder)))
                .map(|(place, folder)| (folder, place))
                .collect();
            self.publish();
            sleep(KEEP).await;
        }
    }

    /// Looks for the conversation of each agent that may have another one
    /// than was known.
    async fn find_transcripts(&self) {
        for terminal in self.all() {
            let search = terminal.live().search();
            if let Some(search) = search {
                let taken = self.conversations(terminal.id);
                let this = self.clone();
                let found = spawn_blocking(move || {
                    let found = search.find(&this.0.setup.transcripts, &taken);
                    (search, found)
                });
                if let Ok((search, found)) = found.await {
                    let mut live = terminal.live();
                    let has = |live: &Live| live.agent.as_ref()?.conversation();
                    let before = has(&live);
                    live.found(&search, found);
                    if has(&live) != before {
                        let _ = self.0.look.send(terminal.id);
                    }
                }
            }
            let unsure = terminal.live().unsure();
            if let Some((agent, id)) = unsure {
                let this = self.clone();
                let kept = spawn_blocking(move || this.0.past.find(agent, &id));
                if let Ok(Some(kept)) = kept.await {
                    terminal.live().keeps(kept.id);
                }
            }
        }
    }

    /// The conversations of every terminal but `id`.
    fn conversations(&self, id: u64) -> HashSet<String> {
        self.all()
            .iter()
            .filter(|terminal| terminal.id != id)
            .filter_map(|terminal| terminal.live().owns())
            .collect()
    }
}

/// The agent asks something, which has to be answered first.
fn asks_first() -> anyhow::Error {
    Refused(Why::Asks, "Answer what it asks first.".into()).into()
}

/// The slash command `text` begins with. The path of a file, which a message
/// with one begins with, is none.
fn command(text: &str) -> Option<&str> {
    let word = text.split(char::is_whitespace).next()?;
    let name = word.strip_prefix('/')?;
    (!name.contains('/')).then_some(word)
}

/// Has the agent's text field take text if it is in Normal mode.
async fn insert(typist: &Typist<'_>) -> Result<()> {
    let terminal = typist.terminal;
    if terminal.live().field.typing != Typing::Normal {
        return Ok(());
    }
    typist.press("i", 1)?;
    let inserts = |live: &Live| live.field.typing == Typing::Insert;
    if !terminal.shows(TAKES, inserts).await {
        refuse!(
            Why::Screen,
            "Click into its text field, then send: it did not take the keyboard."
        );
    }
    Ok(())
}

/// Writes `text` into the agent's text field in place of what stands there,
/// and sees that it stays. An agent that just started may draw its field
/// before it reads from it, or clear it once more.
async fn fill(typist: &Typist<'_>, text: &str) -> Result<()> {
    const TRIES: usize = 3;
    let terminal = typist.terminal;
    for again in 0..TRIES {
        if again > 0 {
            // Should it only be late, this takes it away again.
            typist.press("backspace", text.chars().count() + 1)?;
        }
        empty(typist).await?;
        // A command is typed, so that the agent knows it for one. What
        // follows is not: typed so fast, some would take it for a paste
        // and the key that sends it for a part of that.
        let name = match text.chars().next() {
            Some('!') => "!",
            _ => command(text).unwrap_or_default(),
        };
        let mut rest = &text[name.len()..];
        if !name.is_empty() {
            typist.write(name.as_bytes().to_vec())?;
            let begins = |live: &Live| {
                let text = live.field.text();
                text.is_none_or(|text| text.starts_with(name))
            };
            terminal.shows(TAKES, begins).await;
            if name != "!" && !rest.is_empty() {
                // The blank closes the menu, which opencode has to have
                // done before it takes a paste.
                typist.write(b" ".to_vec())?;
                sleep(PASTE).await;
                rest = rest.strip_prefix(' ').unwrap_or(rest);
            }
        }
        let mut read = terminal.read.subscribe();
        if !rest.is_empty() {
            let modes = terminal.live().screen.modes();
            typist.write(keys::paste(rest, modes))?;
        }
        if !terminal.live().shows_field() {
            let _ = timeout(SOON, read.changed()).await;
            sleep(PASTE).await;
            return Ok(());
        }
        // In the mode for a shell's commands the agent would run it.
        let shell = text.starts_with('!');
        let there = |live: &Live| {
            let text = live.field.text();
            text.is_some_and(|text| !text.is_empty() && (shell || !text.starts_with('!')))
        };
        if terminal.shows(SOON * 2, there).await {
            sleep(PASTE).await;
            if there(&terminal.live()) {
                return Ok(());
            }
        }
    }
    refuse!(
        Why::Screen,
        "Look at its terminal, then send: its text field did not take the text."
    )
}

/// Empties the agent's text field, where the hub can read it, also while the
/// agent works. Its own key for that is Ctrl-C, which would stop it.
async fn empty(typist: &Typist<'_>) -> Result<()> {
    // Of a long text only a part shows.
    const ROUNDS: usize = 200;
    let terminal = typist.terminal;
    // What is in front of the cursor, then what is behind it.
    let mut keys = ["backspace", "delete"].into_iter().cycle();
    let mut key = keys.next().expect("there are two");
    let mut unmoved = 0;
    for _ in 0..ROUNDS {
        // Between two drawings it may seem to be gone.
        let there = |live: &Live| live.printed() && live.field.text().is_some();
        if !terminal.shows(TAKES, there).await && terminal.live().shows_field() {
            break;
        }
        let text = terminal.live().field.text().map(str::to_owned);
        let Some(before) = text.filter(|text| !text.is_empty()) else {
            return Ok(());
        };
        // One more leaves the mode for a shell's commands.
        typist.press(key, before.chars().count() + 1)?;
        let changed = |live: &Live| live.field.text() != Some(before.as_str());
        if terminal.shows(SOON / 2, changed).await {
            unmoved = 0;
            continue;
        }
        key = keys.next().expect("there are two");
        unmoved += 1;
        // What neither key takes away was not written: a prompt the agent
        // proposes, in colours that do not tell.
        if unmoved == 2 {
            return Ok(());
        }
    }
    refuse!(Why::Screen, "Empty its text field, then send.")
}

/// Moves the mark in the agent's menu to the command `name`, if it stands
/// at another one, which enter would run.
fn choose(typist: &Typist<'_>, name: &str) -> Result<()> {
    let menu = typist.terminal.live().menu();
    let wanted = menu
        .commands
        .iter()
        .position(|command| command.name == name);
    if let (Some(mark), Some(wanted)) = (menu.mark, wanted)
        && mark != wanted
    {
        let key = if wanted < mark { "up" } else { "down" };
        typist.press(key, wanted.abs_diff(mark))?;
    }
    Ok(())
}

/// What the keys `names` send, in the pieces that an Escape stands at the end of.
fn pieces(names: &[String], modes: Modes) -> Result<Vec<Vec<u8>>> {
    let mut pieces: Vec<Vec<u8>> = vec![Vec::new()];
    for name in names {
        let bytes = keys::named(name, modes).with_context(|| format!("no key named `{name}`"))?;
        pieces.last_mut().expect("there is one").extend(bytes);
        if name == "esc" {
            pieces.push(Vec::new());
        }
    }
    pieces.retain(|piece| !piece.is_empty());
    Ok(pieces)
}

/// Presses keys in the terminal, for as long as `to` has the keyboard if it is
/// given, without waiting for them to be pressed.
fn press(host: &Host, terminal: &Arc<Terminal>, names: &[String], to: Option<&To>) -> Result<()> {
    let modes = terminal.live().screen.modes();
    let pieces = pieces(names, modes)?;
    let mut live = terminal.live();
    if let Some(to) = to {
        live.reaches(to)?;
    }
    live.types(&pieces.concat());
    let mut pieces = pieces.into_iter();
    if live.reading.is_some() {
        // They are kept apart there, too.
        pieces.for_each(|piece| live.write(host, terminal.id, piece, to));
        return Ok(());
    }
    if let Some(first) = pieces.next() {
        live.send(host, terminal.id, first, to);
    }
    drop(live);
    if pieces.len() > 0 {
        let (host, terminal, to) = (host.clone(), terminal.clone(), to.cloned());
        tokio::spawn(async move {
            for piece in pieces {
                sleep(ESCAPE).await;
                let mut live = terminal.live();
                if to.as_ref().is_some_and(|to| live.reaches(to).is_err()) {
                    return;
                }
                live.write(&host, terminal.id, piece, to.as_ref());
            }
        });
    }
    Ok(())
}

/// The cells of a device's screen, within what a terminal can sensibly have.
fn size(viewport: Viewport) -> Size {
    Size {
        cols: viewport.cols.clamp(2, 1000),
        rows: viewport.rows.clamp(1, 500),
    }
}

/// What makes programs print UTF-8 when the system started the hub without
/// a language.
fn language() -> Option<(String, String)> {
    let set = |name| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    if ["LC_ALL", "LC_CTYPE", "LANG"].into_iter().any(set) {
        return None;
    }
    let utf8 = if cfg!(target_os = "macos") {
        "en_US.UTF-8"
    } else {
        "C.UTF-8"
    };
    Some(("LANG".to_owned(), utf8.to_owned()))
}

/// The last part of a folder's path, or what stands for it.
fn folder_name(folder: &str, user: &Path) -> String {
    let path = Path::new(folder);
    if path == user {
        return "~".to_owned();
    }
    path.file_name().map_or_else(
        || folder.to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// One device's window on a terminal; dropping it detaches.
pub struct View {
    terminals: Terminals,
    terminal: Arc<Terminal>,
    window: Arc<Window>,
    /// What the device shows it in, unless it takes it at the size it has.
    viewport: Option<Viewport>,
    control: bool,
}

/// What a [`View`] shows next.
#[derive(Debug, PartialEq, Eq)]
pub enum Shown {
    State(TerminalState),
    Data(Vec<u8>),
    /// The session is over, or why it is not shown any more.
    Ended(Option<String>),
}

impl View {
    /// The next thing to send.
    pub fn poll_next(&mut self, cx: &mut task::Context<'_>) -> Poll<Shown> {
        loop {
            match ready!(self.window.take(cx)) {
                Taken::Shown(shown) => return Poll::Ready(shown),
                Taken::Draw => {
                    // Locked while the drawing is queued, so that the output
                    // behind it is what follows it.
                    let live = self.terminal.live();
                    self.window.draw(live.screen.redraw(SCROLLBACK));
                }
            }
        }
    }

    /// The device took in that many bytes more.
    pub fn credit(&mut self, bytes: u32) {
        self.window.credit(bytes);
    }

    /// Types into the terminal, which takes the size of this device if it
    /// had another's.
    pub fn write(&mut self, bytes: &[u8]) -> Result<()> {
        if !self.control {
            bail!("this device is paired read-only");
        }
        let mut live = self.terminal.live();
        if live.is_away() {
            bail!("it is starting");
        }
        let host = self.terminals.host()?;
        if live.keeps_back(bytes) {
            live.was_typed();
            return Ok(());
        }
        live.types(bytes);
        let owns = live
            .owner
            .as_ref()
            .and_then(std::sync::Weak::upgrade)
            .is_some_and(|owner| Arc::ptr_eq(&owner, &self.window));
        if let Some(viewport) = self.viewport.filter(|_| !owns) {
            let host = Some(&host);
            self.terminals
                .claim(host, &self.terminal, &mut live, &self.window, viewport);
        }
        live.write(&host, self.terminal.id, bytes.to_vec(), None);
        Ok(())
    }

    /// The device shows it at another size now, or wants its size back.
    pub fn resize(&mut self, viewport: Viewport) -> Result<()> {
        if !self.control {
            bail!("this device is paired read-only");
        }
        self.viewport = Some(viewport);
        let host = self.terminals.host_of(&self.terminal)?;
        let mut live = self.terminal.live();
        self.terminals.claim(
            host.as_ref(),
            &self.terminal,
            &mut live,
            &self.window,
            viewport,
        );
        Ok(())
    }
}

impl Drop for View {
    fn drop(&mut self) {
        let mut live = self.terminal.live();
        live.windows
            .retain(|window| !Arc::ptr_eq(window, &self.window));
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// For what a machine busy with other work may take long over. A wait ends as
    /// soon as what it waits for is seen, so only a failure waits this out.
    pub(crate) const WAIT: Duration = Duration::from_secs(60);

    impl View {
        pub async fn next(&mut self) -> Shown {
            std::future::poll_fn(|cx| self.poll_next(cx)).await
        }
    }

    #[test]
    fn an_escape_is_left_alone_in_whatever_way_it_is_sent() {
        let names = ["1", "esc", "ctrl+k"].map(str::to_owned);
        for kitty in [0, 1] {
            let modes = Modes {
                kitty,
                ..Modes::default()
            };
            let pieces = pieces(&names, modes).unwrap();
            assert_eq!(pieces.len(), 2, "{pieces:?}");
            assert!(pieces[0].starts_with(b"1\x1b"), "{pieces:?}");
        }
    }

    /// Sessions of a user whose shell is `sh`, on a host of their own.
    pub(crate) async fn sessions(name: &str) -> (Terminals, PathBuf) {
        sessions_in(name, |_| "/bin/sh".to_owned()).await
    }

    /// The same with the shell that `shell` puts into the home folder.
    pub(super) async fn sessions_in(
        name: &str,
        shell: fn(&Path) -> String,
    ) -> (Terminals, PathBuf) {
        let home = std::env::temp_dir().join(format!("mphd-t-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("proj")).unwrap();
        let home = home.canonicalize().unwrap();
        let hub = home.join("hub");
        crate::store::create_private_dir(&hub).unwrap();
        let serves = hub.clone();
        tokio::spawn(async move { mphant_term::host::serve(&serves).await.unwrap() });
        // Until it answers, a host would be started, which this is no command
        // for.
        while mphant_term::running(&hub).await.unwrap().is_none() {
            sleep(Duration::from_millis(20)).await;
        }
        let setup = Setup {
            transcripts: transcript::Roots::of(&home),
            home: hub,
            cli: "/nowhere/mph".into(),
            host: vec!["/usr/bin/false".into()],
            troubles: Arc::default(),
        };
        let terminals = Terminals::with(setup, shell(&home), home.clone()).await;
        (terminals, home)
    }

    /// A shell that finds the stand-in for Claude Code, and nothing of the
    /// user who runs the tests.
    pub(super) fn with_claude(home: &Path) -> String {
        let bin = home.join("bin");
        std::fs::create_dir(&bin).unwrap();
        let at = bin.display();
        let shell = format!(
            "#!/bin/sh\nHOME={} PATH={at}:/usr/bin:/bin exec /bin/sh \"$@\"\n",
            home.display()
        );
        for (name, script) in [
            ("sh", shell.as_str()),
            ("claude", include_str!("../tests/common/claude.sh")),
        ] {
            let path = bin.join(name);
            crate::program::write(&path, script);
        }
        // The system's own profile puts other folders first.
        std::fs::write(home.join(".profile"), format!("PATH={at}:$PATH\n")).unwrap();
        bin.join("sh").to_string_lossy().into_owned()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_conversation_is_gone_on_with_after_its_session_ended() {
        let (terminals, home) = sessions_in("resumes", with_claude).await;
        let proj = home.join("proj");
        let new = |resume: Option<&str>, text: Option<&str>| NewSession {
            cwd: proj.to_string_lossy().into_owned(),
            harness: Some("claude".to_owned()),
            viewport: viewport(80, 24),
            resume: resume.map(str::to_owned),
            text: text.map(str::to_owned),
            ..NewSession::default()
        };
        let refused = |new: NewSession| {
            let terminals = terminals.clone();
            async move { terminals.open(new).await.unwrap_err().to_string() }
        };

        let (first, _) = terminals.open(new(None, None)).await.unwrap();
        sleep(KEEP * 2).await;
        let empty = listed(&terminals, |s| s.agent.is_some()).await;
        assert_eq!(empty.conversation, None, "nothing was said yet");
        terminals.prompt(&first, "hello", None).await.unwrap();
        let session = listed(&terminals, |s| s.conversation.is_some()).await;
        let id = session.conversation.unwrap();
        let kept = terminals.kept_conversations(10).await.unwrap();
        let [one] = &kept[..] else {
            panic!("{kept:?}");
        };
        assert_eq!((&one.id, one.title.as_str()), (&id, "hello"));
        assert_eq!(
            (one.agent.as_str(), one.cwd.as_str()),
            ("claude", proj.to_str().unwrap())
        );
        assert_eq!(one.session.as_ref(), Some(&first));
        let open = format!("Go to session {first}: it has this conversation open.");
        assert_eq!(refused(new(Some(&id), None)).await, open);

        terminals.close(&first).await.unwrap();
        let kept = terminals.kept_conversations(10).await.unwrap();
        assert_eq!((kept.len(), &kept[0].session), (1, &None));
        // Two devices at once: one of them gets it. It goes on in its own
        // folder, whatever the device takes that for.
        let mut again = new(Some(&id), Some("again"));
        again.cwd = "/".to_owned();
        let (one, other) = tokio::join!(terminals.open(again.clone()), terminals.open(again));
        let (opened, late) = match (one, other) {
            (Ok(opened), Err(late)) | (Err(late), Ok(opened)) => (opened, late),
            both => panic!("{both:?}"),
        };
        let (second, unsent) = opened;
        assert_eq!(unsent, None);
        assert_eq!(
            late.to_string(),
            format!("Go to session {second}: it has this conversation open.")
        );
        let session = listed(&terminals, |s| s.conversation.is_some()).await;
        assert_eq!(
            (&session.id, session.conversation.as_ref()),
            (&second, Some(&id))
        );
        let reference = terminals.transcript(&second).unwrap();
        let follower = transcript::Follower::default();
        let said = async {
            loop {
                follower.poll(
                    reference.as_ref(),
                    &terminals.0.setup.transcripts,
                    |_, _| {},
                );
                let said: Vec<String> = follower.history(9).1.into_iter().map(|m| m.text).collect();
                if said.len() == 4 {
                    return said;
                }
                sleep(Duration::from_millis(20)).await;
            }
        };
        let said = timeout(WAIT, said).await.unwrap();
        assert_eq!(said, ["hello", "you said hello", "again", "you said again"]);

        terminals.close(&second).await.unwrap();
        let shell = NewSession {
            harness: None,
            ..new(Some(&id), None)
        };
        assert_eq!(
            refused(shell).await,
            "A shell has no conversation to go on with."
        );
        let gemini = NewSession {
            harness: Some("gemini".to_owned()),
            ..new(Some(&id), None)
        };
        assert!(refused(gemini).await.contains("Gemini CLI"));
        for unknown in ["nobody", "../secret"] {
            let why = refused(new(Some(unknown), None)).await;
            assert_eq!(why, format!("Claude Code has no conversation `{unknown}`."));
        }
        std::fs::remove_dir(&proj).unwrap();
        let why = refused(new(Some(&id), None)).await;
        assert!(why.starts_with("Make the folder"), "{why}");
        std::fs::remove_dir_all(home).unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_session_starts_until_its_agent_draws_whatever_the_shell_said() {
        let (terminals, home) = sessions_in("greets", with_claude).await;
        let rule = "─".repeat(40);
        let claude = format!(
            "#!/bin/sh\nwhile [ ! -e greeted ]; do sleep 0.05; done\nprintf '{rule}\\n❯ \\n{rule}\\n  ? for shortcuts\\033[2A\\033[3G'\nread line\n"
        );
        crate::program::write(&home.join("bin/claude"), claude);
        let profile = format!("PATH={}:$PATH\necho Welcome\n", home.join("bin").display());
        std::fs::write(home.join(".profile"), profile).unwrap();
        let new = NewSession {
            cwd: home.join("proj").to_string_lossy().into_owned(),
            harness: Some("claude".to_owned()),
            viewport: viewport(80, 24),
            ..NewSession::default()
        };
        let opening = {
            let terminals = terminals.clone();
            tokio::spawn(async move { terminals.open(new).await })
        };
        let id = listed(&terminals, |_| true).await.id;
        let terminal = terminals.terminal(&id).unwrap();
        let mut read = terminal.read.subscribe();
        let mut greeted = false;
        loop {
            let (draws, starting, shown) = {
                let live = terminal.live();
                let draws = live.field.text().is_some();
                (draws, live.state().starting, live.screen.text(24))
            };
            assert_eq!(starting, !draws, "{shown}");
            if draws {
                break;
            }
            if !greeted && shown.contains("Welcome") {
                greeted = true;
                std::fs::write(home.join("proj/greeted"), "").unwrap();
            }
            let changed = timeout(WAIT, read.changed());
            changed.await.unwrap().unwrap();
        }
        assert!(greeted);
        opening.await.unwrap().unwrap();
        terminals.close(&id).await.unwrap();
        std::fs::remove_dir_all(home).unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_shell_that_was_left_without_its_agent_is_only_a_shell() {
        let (terminals, home) = sessions_in("left", with_claude).await;
        // Nothing the user of this machine has is found either.
        let bin = home.join("bin");
        let profile = format!("PATH={}\nunset HISTFILE\n", bin.display());
        std::fs::write(home.join(".profile"), profile).unwrap();
        std::fs::remove_file(bin.join("claude")).unwrap();
        let new = NewSession {
            cwd: home.join("proj").to_string_lossy().into_owned(),
            harness: Some("claude".to_owned()),
            viewport: viewport(80, 24),
            text: Some("hello".to_owned()),
            ..NewSession::default()
        };
        let (id, unsent) = terminals.open(new).await.unwrap();
        let why = "Its terminal says why it did not start.";
        assert_eq!(unsent, Some(Refused(Why::Screen, why.into())));
        let mut view = terminals.attach(&id, viewport(80, 24), true).unwrap();
        view.write(b"/bin/sleep 600\n").unwrap();
        let terminal = terminals.terminal(&id).unwrap();
        let works = |live: &Live| live.status.told() == SessionStatus::Working;
        assert!(terminal.shows(WAIT, works).await);
        let (starting, has) = {
            let live = terminal.live();
            let starting = live.state().starting || live.starts();
            (starting, live.conversation().is_some())
        };
        assert_eq!((starting, has), (false, false));
        terminals.close(&id).await.unwrap();
        std::fs::remove_dir_all(home).unwrap();
    }

    pub(super) fn viewport(cols: u16, rows: u16) -> Option<Viewport> {
        Some(Viewport {
            cols,
            rows,
            dark: true,
        })
    }

    pub(crate) async fn open(
        terminals: &Terminals,
        home: &Path,
        viewport: Option<Viewport>,
    ) -> String {
        let new = NewSession {
            cwd: home.join("proj").to_string_lossy().into_owned(),
            viewport,
            ..NewSession::default()
        };
        terminals.open(new).await.unwrap().0
    }

    /// What a view shows until `wanted` is in it; the state it had last.
    async fn until(view: &mut View, wanted: &str) -> (Option<TerminalState>, String) {
        let (mut state, mut text) = (None, Vec::new());
        let shown = async {
            loop {
                match view.next().await {
                    Shown::State(new) => state = Some(new),
                    Shown::Data(bytes) => {
                        view.credit(bytes.len() as u32);
                        text.extend(bytes);
                        if String::from_utf8_lossy(&text).contains(wanted) {
                            return;
                        }
                    }
                    Shown::Ended(reason) => panic!("ended: {reason:?}"),
                }
            }
        };
        let found = timeout(WAIT, shown).await;
        let text = String::from_utf8_lossy(&text).into_owned();
        assert!(found.is_ok(), "no `{wanted}` in {text:?}");
        (state, text)
    }

    pub(super) async fn listed(
        terminals: &Terminals,
        wanted: impl Fn(&Session) -> bool,
    ) -> Session {
        let mut list = terminals.sessions();
        let found = timeout(WAIT, list.wait_for(|list| list.iter().any(&wanted)));
        let list = found.await.expect("a session is as wanted").unwrap();
        list.iter().find(|session| wanted(session)).unwrap().clone()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_terminal_has_the_size_of_the_device_that_last_typed() {
        let (terminals, home) = sessions("size").await;
        let id = open(&terminals, &home, viewport(80, 24)).await;
        let mut big = terminals.attach(&id, viewport(120, 40), true).unwrap();
        big.write(b"echo first-$((40+2))\n").unwrap();
        let (state, _) = until(&mut big, "first-42").await;
        assert_eq!(state.map(|s| (s.cols, s.rows)), Some((120, 40)));

        // Another device takes the size, and the first sees it drawn anew.
        let mut small = terminals.attach(&id, viewport(50, 20), true).unwrap();
        assert!(matches!(small.next().await, Shown::State(s) if (s.cols, s.rows) == (50, 20)));
        let (state, text) = until(&mut big, "first-42").await;
        assert_eq!(state.map(|s| (s.cols, s.rows)), Some((50, 20)));
        assert!(text.contains("first-42"));
        until(&mut small, "first-42").await;
        // One that only looks changes nothing.
        let mut looks = terminals.attach(&id, viewport(200, 60), false).unwrap();
        let (state, _) = until(&mut looks, "first-42").await;
        assert_eq!(state.map(|s| (s.cols, s.rows)), Some((50, 20)));
        assert!(looks.write(b"x").is_err() && looks.resize(viewport(9, 9).unwrap()).is_err());

        big.write(b"stty size\n").unwrap();
        until(&mut big, "40 120").await;
        let (state, _) = until(&mut small, "40 120").await;
        assert_eq!(state.map(|s| (s.cols, s.rows)), Some((120, 40)));

        terminals.close(&id).await.unwrap();
        assert!(terminals.sessions().borrow().is_empty());
        loop {
            match small.next().await {
                Shown::Ended(reason) => break assert_eq!(reason, None),
                _ => continue,
            }
        }
        std::fs::remove_dir_all(home).unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_drawing_that_never_ends_is_read_after_a_while() {
        let (terminals, home) = sessions("half").await;
        let id = open(&terminals, &home, viewport(80, 24)).await;
        let mut view = terminals.attach(&id, viewport(80, 24), true).unwrap();
        // The alternate screen, and nothing printed after it.
        view.write(b"printf '\\033[?2026h\\033[?1049h'\n").unwrap();
        let program = async {
            loop {
                if let Shown::State(state) = view.next().await
                    && state.typing == Typing::Program
                {
                    return;
                }
            }
        };
        timeout(WAIT, program).await.unwrap();
        terminals.close(&id).await.unwrap();
        std::fs::remove_dir_all(home).unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_session_that_prints_waits_for_no_other_until_the_list_changes() {
        let (terminals, home) = sessions("apart").await;
        let quiet = open(&terminals, &home, viewport(80, 24)).await;
        let loud = open(&terminals, &home, viewport(80, 24)).await;
        let mut view = terminals.attach(&loud, viewport(80, 24), true).unwrap();
        listed(&terminals, |s| s.id == loud && s.cwd.is_some()).await;

        // On threads of its own: whoever waits for the quiet one holds up the
        // runtime, and with it every timer.
        let (host, id) = (terminals.host().unwrap(), loud.parse().unwrap());
        let busy = terminals.terminal(&quiet).unwrap();
        let live = busy.live();
        let lists = terminals.clone();
        let making = std::thread::spawn(move || lists.publish());
        let (tells, told) = std::sync::mpsc::channel();
        let reads = terminals.clone();
        let reading = std::thread::spawn(move || {
            // Once a list is being made, it is read again soon.
            let soon = |again: Option<Duration>| again.is_some_and(|again| again <= SETTLED);
            while !soon(reads.look(&host, id, Instant::now())) {
                std::thread::sleep(SETTLED);
            }
            let _ = tells.send(());
        });
        let read = told.recv_timeout(WAIT);
        drop(live);
        making.join().unwrap();
        read.expect("it waited for the other one");
        reading.join().unwrap();

        view.write(b"printf '\\033]2;mine\\007'\n").unwrap();
        let named = listed(&terminals, |s| s.title.as_deref() == Some("mine")).await;
        assert_eq!(named.id, loud);
        for id in [quiet, loud] {
            terminals.close(&id).await.unwrap();
        }
        assert!(terminals.sessions().borrow().is_empty());
        std::fs::remove_dir_all(home).unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_flood_can_be_stopped_and_a_slow_device_sees_its_end() {
        let (terminals, home) = sessions("flood").await;
        let id = open(&terminals, &home, viewport(80, 24)).await;
        let mut view = terminals.attach(&id, viewport(80, 24), true).unwrap();
        view.write(b"yes flood; echo over-$((1+1))\n").unwrap();
        until(&mut view, "flood\r\nflood").await;
        // Many megabytes, of which the device takes none.
        sleep(Duration::from_millis(500)).await;
        view.write(b"\x03").unwrap();
        view.write(b"echo over-$((1+1))\n").unwrap();
        let (_, text) = until(&mut view, "over-2").await;
        let most = 4 * mphant_protocol::stream::WINDOW as usize;
        assert!(text.len() < most, "{} of {most}", text.len());
        terminals.close(&id).await.unwrap();
        std::fs::remove_dir_all(home).unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_agent_started_by_hand_is_known_while_it_runs() {
        let (terminals, home) = sessions("byhand").await;
        let elsewhere = home.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::write(home.join("claude"), "read line\n").unwrap();
        let id = open(&terminals, &home, viewport(80, 24)).await;
        let session = listed(&terminals, |s| s.cwd.is_some()).await;
        assert_eq!((session.agent, session.name.as_str()), (None, "proj"));
        assert_eq!(session.status, SessionStatus::Idle);

        let line = format!("cd {}; sh ../claude\n", elsewhere.display());
        let mut view = terminals.attach(&id, viewport(80, 24), true).unwrap();
        view.write(line.as_bytes()).unwrap();
        let session = listed(&terminals, |s| s.agent.is_some()).await;
        assert_eq!(session.agent.as_deref(), Some("claude"));
        assert_eq!(session.name, "elsewhere");
        assert!(session.chat && terminals.transcript(&id).unwrap().is_some());

        terminals.rename(&id, Some(" Mine ".to_owned())).unwrap();
        assert_eq!(terminals.sessions().borrow()[0].name, "Mine");
        terminals.pin(&id, true).unwrap();
        assert!(terminals.sessions().borrow()[0].pinned);
        view.write(b"\n").unwrap();
        let session = listed(&terminals, |s| s.agent.is_none()).await;
        assert!(!session.chat && terminals.transcript(&id).unwrap().is_none());
        terminals.close(&id).await.unwrap();
        std::fs::remove_dir_all(home).unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_shell_works_while_a_command_runs_and_is_done_until_seen() {
        let (terminals, home) = sessions("works").await;
        let id = open(&terminals, &home, None).await;
        terminals
            .prompt(
                &id,
                "while [ ! -e seen ]; do sleep 0.05; done; echo so-$((1+1))",
                None,
            )
            .await
            .unwrap();
        listed(&terminals, |s| s.status == SessionStatus::Working).await;
        std::fs::write(home.join("proj/seen"), "").unwrap();
        listed(&terminals, |s| s.status == SessionStatus::Done).await;
        assert!(terminals.read(&id, 10).unwrap().contains("so-2"));
        terminals.seen(&id).unwrap();
        assert_eq!(terminals.sessions().borrow()[0].status, SessionStatus::Idle);
        terminals.keys(&id, &["ctrl+d".to_owned()], None).unwrap();
        let mut list = terminals.sessions();
        let gone = list.wait_for(|list| list.is_empty());
        timeout(WAIT, gone)
            .await
            .expect("the session ends")
            .unwrap();
        assert!(terminals.keys(&id, &["enter".to_owned()], None).is_err());
        // Nothing is written in the folder once that is.
        terminals.rest().await;
        std::fs::remove_dir_all(home).unwrap();
    }

    /// Tells each size its terminal gets.
    const SIZES: &str = r#"
trap 'echo "became $(stty size);"' WINCH
trap exit INT
echo ready
while :; do sleep 0.01; done
"#;

    /// What the view is sent in the next `time`.
    async fn sent(view: &mut View, time: Duration) -> (Vec<TerminalState>, String) {
        let (mut states, mut text) = (Vec::new(), Vec::new());
        let _ = timeout(time, async {
            loop {
                match view.next().await {
                    Shown::State(state) => states.push(state),
                    Shown::Data(bytes) => {
                        view.credit(bytes.len() as u32);
                        text.extend(bytes);
                    }
                    Shown::Ended(reason) => panic!("ended: {reason:?}"),
                }
            }
        })
        .await;
        (states, String::from_utf8_lossy(&text).into_owned())
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_size_counts_once_it_stands_still() {
        let (terminals, home) = sessions("settle").await;
        std::fs::write(home.join("sizes"), SIZES).unwrap();
        let id = open(&terminals, &home, viewport(84, 42)).await;
        let mut view = terminals.attach(&id, viewport(84, 42), true).unwrap();
        view.write(b"sh ../sizes\n").unwrap();
        until(&mut view, "ready").await;
        let _ = sent(&mut view, Duration::from_millis(200)).await;

        // There and back: the program hears nothing, and the device, whose
        // emulator went along, gets the screen anew.
        loop {
            let started = Instant::now();
            view.resize(viewport(100, 37).unwrap()).unwrap();
            view.resize(viewport(84, 42).unwrap()).unwrap();
            let at_once = started.elapsed() < shape::STILL;
            let (state, mut text) = until(&mut view, "ready").await;
            let (states, more) = sent(&mut view, Duration::from_millis(300)).await;
            text += &more;
            if !at_once {
                // The first one stood still.
                continue;
            }
            let mut states = states.iter().chain(&state);
            assert!(states.all(|s| (s.cols, s.rows) == (84, 42)));
            assert!(!text.contains("became"), "{text:?}");
            break;
        }

        // A window that is dragged.
        let started = Instant::now();
        for step in 1..=30 {
            view.resize(viewport(84 + step, 42).unwrap()).unwrap();
            sleep(Duration::from_millis(10)).await;
        }
        let most = started.elapsed().as_millis() / shape::MOVES.as_millis() + 1;
        let (state, text) = until(&mut view, "became 42 114;").await;
        // Where it was printed for the size before, it is drawn anew as well.
        let sizes: HashSet<&str> = text.lines().filter(|l| l.contains("became")).collect();
        let sizes = sizes.len() as u128;
        assert!(sizes <= most, "{sizes} of {most}: {text:?}");
        assert_eq!(state.map(|s| s.cols), Some(114));

        // What is typed comes after the size it was typed at.
        view.write(b"\x03").unwrap();
        until(&mut view, "$").await;
        view.resize(viewport(60, 20).unwrap()).unwrap();
        view.write(b"stty size\n").unwrap();
        until(&mut view, "20 60").await;
        terminals.close(&id).await.unwrap();
        std::fs::remove_dir_all(home).unwrap();
    }

    /// Shows a text field as Claude Code does until there is a file `lose`,
    /// then something else, and draws anew what it is told to with each size.
    const LOSES: &str = r#"
rule=────────────────────────────────────────
field() {
  printf "\033[?2026h\033[H\033[2Jdrawn $1\r\n$rule\r\n❯ \r\n$rule\r\n  ? for shortcuts\r\n\033[3;3H\033[?2026l"
}
half() { printf "\033[H\033[2Jhalf $1\r\n"; }
sizes=0
trap 'sizes=$((sizes + 1)); $1 $sizes' WINCH
field 0
while :; do
  sleep 0.02
  [ -e lose ] && rm lose && half 0
done
"#;

    #[tokio::test(flavor = "multi_thread")]
    async fn a_lost_text_field_is_asked_for_once_before_it_is_told() {
        let (terminals, home) = sessions("heals").await;
        std::fs::write(home.join("claude"), LOSES).unwrap();
        for draws in ["field", "half"] {
            let id = open(&terminals, &home, viewport(80, 24)).await;
            let mut view = terminals.attach(&id, viewport(80, 24), true).unwrap();
            view.write(format!("sh ../claude {draws}\n").as_bytes())
                .unwrap();
            let terminal = terminals.terminal(&id).unwrap();
            let there = |live: &Live| live.agent.is_some() && live.field.area.is_some();
            assert!(terminal.shows(WAIT, there).await);
            let _ = sent(&mut view, Duration::from_millis(100)).await;

            std::fs::write(home.join("proj/lose"), "").unwrap();
            // The program has a row less, and its size again, of which it may
            // see both or only the last.
            let asked = if draws == "half" { "half" } else { "drawn" };
            let (_, mut text) = until(&mut view, &format!("{asked} 1")).await;
            assert!(text.contains("half 0"), "{text:?}");
            let lost = draws == "half";
            let known = |live: &Live| {
                live.shown.rows == 24 && live.shown.input.is_none() == lost && {
                    live.field.area.is_none() == lost
                }
            };
            assert!(terminal.shows(WAIT, known).await);
            text += &sent(&mut view, Duration::from_millis(1500)).await.1;
            assert!(!text.contains(" 3"), "once: {text:?}");
            assert!(known(&terminal.live()));
            terminals.close(&id).await.unwrap();
        }

        // A shell is left alone, and so is what else it runs.
        let id = open(&terminals, &home, viewport(80, 24)).await;
        std::fs::write(home.join("sizes"), SIZES).unwrap();
        let mut view = terminals.attach(&id, viewport(80, 24), true).unwrap();
        view.write(b"sh ../sizes\n").unwrap();
        until(&mut view, "ready").await;
        let (_, text) = sent(&mut view, Duration::from_millis(1500)).await;
        assert!(!text.contains("became"), "{text:?}");
        terminals.close(&id).await.unwrap();
        std::fs::remove_dir_all(home).unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn what_an_agent_tells_of_its_answer_is_heard_and_not_kept() {
        let (terminals, home) = sessions("says").await;
        let script = "echo \"at $MPHANT_TERMINAL_SOCKET;\"; read line\n";
        std::fs::write(home.join("claude"), script).unwrap();
        let id = open(&terminals, &home, viewport(200, 24)).await;
        assert!(terminals.writes(&id).is_none(), "a shell writes nothing");
        let mut view = terminals.attach(&id, viewport(200, 24), true).unwrap();
        view.write(b"sh ../claude\n").unwrap();
        listed(&terminals, |s| s.agent.is_some()).await;
        let (_, text) = until(&mut view, "sock;").await;
        let (_, socket) = text.rsplit_once("at ").unwrap();
        let socket = PathBuf::from(socket.split_once(';').unwrap().0);

        // As `mph hook` does, the second one first.
        let number: u64 = id.parse().unwrap();
        for piece in [
            r#"{"message":"m","index":1,"text":"you","end":true}"#,
            r#"{"message":"m","index":0,"text":"Hello "}"#,
        ] {
            let socket = socket.clone();
            let told = spawn_blocking(move || mphant_term::report(&socket, number, SAYS, piece));
            told.await.unwrap().unwrap();
        }
        let heard = async {
            loop {
                let mut signs = terminals.signs(&id).unwrap();
                let (texts, _) = terminals.writes(&id).unwrap();
                if let [text] = &texts[..]
                    && text.over
                {
                    return text.text.to_string();
                }
                signs.changed().await.unwrap();
            }
        };
        let heard = timeout(WAIT, heard).await.unwrap();
        assert_eq!(heard, "Hello you");
        // The next hub gets what the terminal remembers. What was heard is
        // taken back from it a moment later.
        let host = [OsString::from("/usr/bin/false")];
        let forgotten = async {
            loop {
                let (_host, mut events) = Host::connect(&home.join("hub"), &host).await.unwrap();
                let Some(HostEvent::Held(held)) = events.recv().await else {
                    panic!("no terminal is held");
                };
                if !held.labels.contains_key(SAYS) {
                    return;
                }
                sleep(Duration::from_millis(20)).await;
            }
        };
        let forgotten = timeout(WAIT, forgotten).await;
        forgotten.expect("the terminal keeps it");
        terminals.rest().await;
        std::fs::remove_dir_all(home).unwrap();
    }

    /// Draws a text field as Claude Code does, with a menu of thirty
    /// commands under `/`, five at a time, and says what it is sent.
    const FIELD: &str = r#"
stty raw -echo
rule=────────────────────────────────────────
text= mark=0 said=
draw() {
  out="\033[?2026h\033[H\033[2J$said\r\n$rule\r\n❯ $text\r\n$rule\r\n"
  case $text in
  /*)
    top=$((mark - 2))
    [ $top -gt 25 ] && top=25
    [ $top -lt 0 ] && top=0
    for at in 0 1 2 3 4; do
      n=$((top + at)); sign=' '
      [ $n = $mark ] && sign='❯'
      out="$out  $sign /command-$n    Does $n\r\n"
    done ;;
  *) out="$out  ? for shortcuts\r\n" ;;
  esac
  printf "$out\033[3;$((3 + ${#text}))H\033[?2026l"
}
draw
while IFS= read -rsn1 key; do
  case $key in
  $'\x7f') text=${text%?} ;;
  $'\r' | '') said="$said[$text]" text= ;;
  $'\e')
    IFS= read -rsn2 key
    case $key in
    '[A') mark=$(((mark + 29) % 30)) ;;
    '[B') mark=$(((mark + 1) % 30)) ;;
    '[3') IFS= read -rsn1 key ;;
    esac ;;
  *) text=$text$key ;;
  esac
  case $text in /*) ;; *) mark=0 ;; esac
  draw
done
"#;

    #[tokio::test(flavor = "multi_thread")]
    async fn an_agents_commands_are_read_from_its_menu_which_leaves_no_trace() {
        let (terminals, home) = sessions("menu").await;
        std::fs::write(home.join("claude"), FIELD).unwrap();
        let id = open(&terminals, &home, viewport(80, 24)).await;
        let mut view = terminals.attach(&id, viewport(80, 24), true).unwrap();
        view.write(b"bash ../claude\n").unwrap();
        listed(&terminals, |s| s.agent.is_some()).await;
        let terminal = terminals.terminal(&id).unwrap();
        let shows = |wanted: &'static str| {
            let terminal = terminal.clone();
            async move {
                let text =
                    |live: &Live| live.reading.is_none() && live.field.text() == Some(wanted);
                assert!(
                    terminal.shows(WAIT, text).await,
                    "no `{wanted}` in {:?}",
                    terminal.live().screen.rows()
                );
            }
        };
        shows("").await;
        // Only who may type makes the hub open it.
        assert_eq!(terminals.agent_commands(&id, false).await.unwrap(), []);

        // Typed while it is read, `hey` comes behind it as if nothing was. Where
        // all was read before that, it is read once more.
        let begun = |live: &Live| {
            let begun = live.reading.is_some() && live.field.text() == Some("/");
            if begun {
                let heard = live.state();
                assert_eq!(heard.agent.unwrap().text, "");
                assert!(!heard.input.unwrap().open);
            }
            begun
        };
        loop {
            terminals.forget_commands();
            let mut reads = {
                let (terminals, id) = (terminals.clone(), id.clone());
                tokio::spawn(async move { terminals.agent_commands(&id, true).await })
            };
            tokio::select! {
                begun = terminal.shows(WAIT, begun) => assert!(begun),
                _ = &mut reads => continue,
            }
            view.write(b"he").unwrap();
            view.write(b"y").unwrap();
            if reads.await.unwrap().unwrap().is_empty() {
                break;
            }
            shows("hey").await;
            view.write(b"\x7f\x7f\x7f").unwrap();
            shows("").await;
        }
        shows("hey").await;
        // With text in its field there is no menu to open.
        assert_eq!(terminals.agent_commands(&id, true).await.unwrap(), []);
        terminals.prompt(&id, "hello", None).await.unwrap();
        shows("").await;
        let said = |live: &Live| live.screen.rows()[0].contains("[hello]");
        assert!(terminal.shows(WAIT, said).await);

        let commands = timeout(WAIT, async {
            loop {
                let commands = terminals.agent_commands(&id, true).await.unwrap();
                if !commands.is_empty() {
                    return commands;
                }
            }
        });
        let commands = commands.await.unwrap();
        let names: Vec<&str> = commands.iter().map(|c| c.name.as_str()).collect();
        let expected: Vec<String> = (0..30).map(|n| format!("/command-{n}")).collect();
        assert_eq!(names, expected);
        assert_eq!(commands[7].detail, "Does 7");
        shows("").await;
        assert_eq!(
            terminals.agent_commands(&id, false).await.unwrap(),
            commands
        );
        terminals.close(&id).await.unwrap();
        std::fs::remove_dir_all(home).unwrap();
    }
}
