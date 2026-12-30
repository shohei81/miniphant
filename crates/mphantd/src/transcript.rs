//! A session's conversation, read from the transcript its harness writes
//! (`docs/session-view.md`).
//!
//! The hub opens it read-only, turns what it understands into
//! [`ChatMessage`]s and skips the rest. Nothing here writes to a harness's
//! files, and only files inside the harness's own directory are read.
//!
//! [`reader`] follows a transcript, one module for each harness says what
//! its entries mean, [`messages`] keeps what they made, and [`step`] and
//! [`patch`] make out what the agent did, [`attached`] which files the user
//! sent. [`past`] lists the conversations there are and [`search`] looks through
//! them. An answer is written down when it is complete: [`live`] shows it until
//! then. [`pending`] has what an agent asks about in full.

mod agy;
mod attached;
mod claude;
mod codex;
mod find;
mod grok;
mod live;
mod markdown;
mod messages;
mod omp;
mod opencode;
mod past;
mod patch;
mod pending;
mod reader;
mod resumed;
mod search;
mod step;
mod subagents;
#[cfg(test)]
mod tests;
mod uses;
mod wire;

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use mphant_protocol::ChatMessage;
use rusqlite::{Connection, OpenFlags};

use crate::terminals::Text;
use find::locate;
pub(crate) use find::{Found, Writer, by_id, find, id_of};
use live::Live;
pub(crate) use markdown::markdown;
use messages::Transcript;
pub(crate) use past::{Past, open};
pub(crate) use pending::{Pending, Steps};
use reader::{Follow, Read};
pub(crate) use step::{Act, Detail};
pub(crate) use subagents::Subagents;
pub(crate) use uses::{Watch, Wrote};

/// What names another session of the same machine in a message, before its
/// number.
pub(crate) const MENTION: &str = "@session:";

/// Messages of one session the hub keeps; older ones are dropped.
pub(crate) const KEPT: usize = 1000;
/// How much of a transcript is read when following starts. Claude Code and
/// Codex write large context entries, so a few turns can take a megabyte.
const FIRST_READ: u64 = 8 << 20;
/// Read per poll at most; the rest follows on the next one.
const STEP_READ: u64 = 4 << 20;
/// A longer line is skipped.
const MAX_LINE: usize = 8 << 20;
/// Characters of one message that are sent; a longer one is cut.
const MAX_TEXT: usize = 32 * 1024;
/// Characters of a tool step's title.
const MAX_TITLE: usize = 160;
/// How often a transcript that is not there yet is looked for, and how
/// often Codex is looked at for a rollout that goes on from the one read.
const LOOK_AGAIN: Duration = Duration::from_secs(2);
/// Messages sent again after some were taken out: as many as the apps
/// ask for when they open a session.
const REPLAY: usize = 200;
/// Claude Code and omp entries whose place in the conversation is
/// remembered.
const CHAIN_KEPT: usize = 20_000;
/// Codex rollouts one conversation is read from, at most.
const MAX_PARTS: usize = 64;

/// Where each harness keeps its transcripts on this machine.
#[derive(Debug, Clone)]
pub struct Roots {
    /// Claude Code's `projects` directory.
    pub claude: PathBuf,
    /// Codex's `sessions` directory.
    pub codex: PathBuf,
    /// omp's `agent/sessions` directory. Beside it is the database with the last
    /// usage it read ([`crate::usage`]).
    pub omp: PathBuf,
    /// pi's `agent/sessions` directory, or the one its settings name.
    pub pi: PathBuf,
    /// opencode's database.
    pub opencode: PathBuf,
    /// Grok Build's `agent-host/sessions` directory, one directory with a
    /// SQLite store per session.
    pub grok: PathBuf,
    /// Antigravity's own folder, with a database for each conversation.
    pub agy: PathBuf,
    /// Claude Code's state file, `.claude.json`, where it keeps the last
    /// usage it read, and whose it is. Only that is read out of it
    /// ([`crate::usage`]).
    pub claude_state: PathBuf,
}

impl Roots {
    /// Where the harnesses keep them for the user whose home is `home`,
    /// with the environment variables they honour themselves.
    pub fn of(home: &Path) -> Self {
        let var = |name: &str| {
            std::env::var_os(name)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        let claude = var("CLAUDE_CONFIG_DIR");
        Self {
            claude_state: claude
                .clone()
                .unwrap_or_else(|| home.to_path_buf())
                .join(".claude.json"),
            claude: claude
                .unwrap_or_else(|| home.join(".claude"))
                .join("projects"),
            codex: var("CODEX_HOME")
                .unwrap_or_else(|| home.join(".codex"))
                .join("sessions"),
            omp: home.join(".omp/agent/sessions"),
            pi: var("PI_CODING_AGENT_SESSION_DIR").unwrap_or_else(|| {
                let agent = var("PI_CODING_AGENT_DIR");
                pi_sessions(&agent.unwrap_or_else(|| home.join(".pi/agent")), home)
            }),
            opencode: var("XDG_DATA_HOME")
                .unwrap_or_else(|| home.join(".local/share"))
                .join("opencode/opencode.db"),
            grok: var("GROK_HOME")
                .unwrap_or_else(|| home.join(".grok"))
                .join("agent-host/sessions"),
            agy: home.join(".gemini/antigravity-cli"),
        }
    }
}

/// Where pi, whose own folder is `agent`, keeps its transcripts: the settings
/// may name another place, which counts from the folder it is started in if it
/// is not a whole path, and then cannot be known here.
fn pi_sessions(agent: &Path, home: &Path) -> PathBuf {
    let set = || {
        let settings = std::fs::read(agent.join("settings.json")).ok()?;
        let settings: serde_json::Value = serde_json::from_slice(&settings).ok()?;
        let dir = settings["sessionDir"].as_str()?;
        let dir = match dir.strip_prefix("~/") {
            Some(rest) => home.join(rest),
            None => PathBuf::from(dir),
        };
        dir.is_absolute().then_some(dir)
    };
    set().unwrap_or_else(|| agent.join("sessions"))
}

/// A harness's own conversation: the path of its transcript (`kind` `path`)
/// or its session id (`kind` `id`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AgentSession {
    pub agent: String,
    pub kind: String,
    pub value: String,
}

/// The transcript format of a harness that writes JSON lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Format {
    Claude,
    Codex,
    /// omp's, and that of pi, which omp comes from.
    Omp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Source {
    File(Format, PathBuf),
    /// opencode keeps its sessions in one SQLite database.
    Opencode {
        db: PathBuf,
        session: String,
    },
    /// Grok Build keeps each session in a SQLite store of its own.
    Grok {
        db: PathBuf,
    },
    /// Antigravity keeps each conversation in a database of its own.
    Agy {
        db: PathBuf,
    },
}

/// The harnesses whose conversations the hub reads.
pub(crate) const AGENTS: &[&str] = &["claude", "codex", "omp", "pi", "opencode", "grok", "agy"];

fn open_read_only(path: &Path) -> Result<Connection> {
    Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .with_context(|| format!("cannot open {}", path.display()))
}

/// The file the conversation is in, once it is there. opencode has one for all
/// of them.
pub(crate) fn file(reference: &Reference, roots: &Roots) -> Option<PathBuf> {
    let session = reference.session.as_ref()?;
    Some(match locate(roots, session, reference.cwd.as_deref())? {
        Source::File(_, path) => path,
        Source::Opencode { db, .. } | Source::Grok { db } | Source::Agy { db } => db,
    })
}

/// What a device following a session hears.
pub(crate) enum Update {
    Message(ChatMessage),
    /// The session's transcript was replaced: forget its messages.
    Cleared,
}

/// Where a session's transcript is, as the hub last found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Reference {
    /// None until the harness began one.
    pub session: Option<AgentSession>,
    pub cwd: Option<String>,
}

#[derive(Default)]
struct Inner {
    reference: Option<Reference>,
    follow: Option<Follow>,
    transcript: Transcript,
    live: Live,
    /// Counts the updates, so a device can tell those it already has in
    /// its history from those that came after.
    rev: u64,
    looked: Option<Instant>,
    /// The last reason the transcript could not be read, reported once.
    complaint: Option<String>,
}

/// Follows one session's transcript while devices look at it.
#[derive(Default)]
pub(crate) struct Follower {
    inner: Mutex<Inner>,
}

impl Follower {
    /// Reads what is new, and hands each update with its number to
    /// `publish` while no one can take the history in between.
    pub(crate) fn poll(
        &self,
        reference: Option<&Reference>,
        roots: &Roots,
        mut publish: impl FnMut(u64, Update),
    ) {
        let mut inner = self.inner.lock().expect("follower lock");
        inner.read(reference, roots, &mut publish);
        inner.show(&mut publish);
    }

    /// The agent wrote `texts` last; `goes_on`: it still writes. What the
    /// transcript does not have yet is shown as its last message.
    pub(crate) fn write(
        &self,
        texts: Vec<Text>,
        goes_on: bool,
        mut publish: impl FnMut(u64, Update),
    ) {
        let mut inner = self.inner.lock().expect("follower lock");
        inner.live.write(texts, goes_on);
        inner.show(&mut publish);
    }

    /// Why the transcript cannot be read, if it cannot.
    pub(crate) fn complaint(&self) -> Option<String> {
        let inner = self.inner.lock().expect("follower lock");
        inner.complaint.clone()
    }

    /// The last `limit` messages and the number of the last update they
    /// include.
    pub(crate) fn history(&self, limit: usize) -> (u64, Vec<ChatMessage>) {
        let inner = self.inner.lock().expect("follower lock");
        let live = inner.live.shown();
        let mut messages = inner.transcript.last(limit.saturating_sub(live.len()));
        messages.extend(live.cloned());
        (inner.rev, messages)
    }

    /// Reads what the step `seq` was given and what came of it out of the
    /// transcript: only where that stands is remembered.
    pub(crate) fn detail(&self, seq: u64) -> Result<Detail> {
        const GONE: &str = "This step is not in the conversation any more.";
        let (store, place, cwd) = {
            let inner = self.inner.lock().expect("follower lock");
            let place = inner.transcript.place(seq).context(GONE)?;
            let follow = inner
                .follow
                .as_ref()
                .context("Try again in a moment: the conversation is being opened.")?;
            let cwd = inner.transcript.cwd().map(str::to_owned);
            (follow.store(), place, cwd)
        };
        store.detail(&place, cwd.as_deref())?.context(GONE)
    }
}

impl Inner {
    fn read(
        &mut self,
        reference: Option<&Reference>,
        roots: &Roots,
        publish: &mut impl FnMut(u64, Update),
    ) {
        let inner = self;
        if let Some(reference) = reference
            && inner.reference.as_ref().map(|r| &r.session) != Some(&reference.session)
        {
            // Another conversation in the same terminal.
            let before = inner.reference.replace(reference.clone());
            inner.follow = None;
            inner.looked = None;
            inner.transcript.restart(reference.cwd.clone());
            if before.is_some_and(|before| before.session.is_some()) {
                inner.rev += 1;
                publish(inner.rev, Update::Cleared);
                inner.live.cleared();
            }
        }
        if inner.follow.is_none() {
            let Some((session, cwd)) = inner
                .reference
                .as_ref()
                .and_then(|r| Some((r.session.as_ref()?, r.cwd.as_deref())))
            else {
                return;
            };
            let soon = inner.looked.is_some_and(|at| at.elapsed() < LOOK_AGAIN);
            if soon && !inner.live.waits() {
                return;
            }
            inner.looked = Some(Instant::now());
            match locate(roots, session, cwd) {
                Some(source) => inner.follow = Some(Follow::new(source)),
                None => return,
            }
        }
        let follow = inner.follow.as_mut().expect("a follow was just made");
        match follow.read(&mut inner.transcript) {
            Ok(Read::Changed(changed)) => {
                inner.complaint = None;
                inner.live.passed(&changed);
                for message in changed {
                    inner.rev += 1;
                    publish(inner.rev, Update::Message(message));
                }
            }
            Ok(Read::Replaced) => {
                // The protocol only adds and replaces messages: forget them
                // all, then hear the latest again.
                inner.complaint = None;
                inner.live.cleared();
                inner.forget(publish);
            }
            Ok(Read::Again) => {
                let again = follow.again();
                inner.follow = Some(again);
                let cwd = inner.transcript.cwd().map(str::to_owned);
                inner.transcript.restart(cwd);
                inner.rev += 1;
                publish(inner.rev, Update::Cleared);
                inner.live.cleared();
            }
            Err(e) => {
                let complaint = format!("{e:#}");
                if inner.complaint.as_ref() != Some(&complaint) {
                    eprintln!("mphd: session transcript: {complaint}");
                    inner.complaint = Some(complaint);
                }
                inner.follow = None;
            }
        }
    }

    /// Has the devices forget all messages and hear the latest again: the
    /// protocol only adds and replaces them.
    fn forget(&mut self, publish: &mut impl FnMut(u64, Update)) {
        self.rev += 1;
        publish(self.rev, Update::Cleared);
        for message in self.transcript.last(REPLAY) {
            self.rev += 1;
            publish(self.rev, Update::Message(message));
        }
    }

    /// Tells what the agent writes, behind what the transcript has.
    fn show(&mut self, publish: &mut impl FnMut(u64, Update)) {
        let shows = self.live.show(&self.transcript);
        if shows.gone {
            self.forget(publish);
        }
        for message in shows.messages {
            self.rev += 1;
            publish(self.rev, Update::Message(message));
        }
    }
}
