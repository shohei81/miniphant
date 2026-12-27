//! The agents that the agents in the terminals started themselves: how many of
//! them are at work, which the status of a session goes by, and which there
//! are.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, Result};
use mphant_protocol::{SessionStatus, Subagent};
use tokio::task::spawn_blocking;
use tokio::time::timeout;

use super::live::Live;
use super::{Terminal, Terminals};
use crate::transcript::{AgentSession, Reference, Subagents};

/// How often those of an agent at work are read.
const EACH: Duration = Duration::from_secs(1);
/// How long an agent whose turn is over may keep its session at work before it
/// is known whether it left somebody behind who works on.
const LATE: Duration = Duration::from_secs(2);
/// How long after the last of them ended its session still counts as at work:
/// their agent hears of it only after a moment, and then may go on itself.
const HEARS: Duration = Duration::from_millis(1500);

/// The subagents of the conversation an agent has.
pub(super) struct Crew {
    session: AgentSession,
    reader: Arc<Mutex<Subagents>>,
    /// When it was found that the agent has this conversation.
    since: Instant,
    /// When reading them last began.
    read: Option<Instant>,
    pub working: u32,
    /// When it was seen that none works any more, after some did.
    over: Option<Instant>,
    /// Their conversations, by their ids.
    conversations: Arc<HashMap<String, AgentSession>>,
}

impl Crew {
    /// Of the agent that has the conversation `session` in `cwd`, whose process
    /// started at `started`. None when its harness writes nothing of them down.
    fn new(session: AgentSession, cwd: Option<String>, started: SystemTime) -> Option<Self> {
        let reference = Reference {
            session: Some(session.clone()),
            cwd,
        };
        Some(Self {
            session,
            reader: Arc::new(Mutex::new(Subagents::of(reference, started)?)),
            since: Instant::now(),
            read: None,
            working: 0,
            over: None,
            conversations: Arc::default(),
        })
    }
}

impl Crew {
    pub fn reader(&self) -> Arc<Mutex<Subagents>> {
        self.reader.clone()
    }
}

impl Live {
    /// Sees to it that it knows whose subagents to look for, and tells when they
    /// have to be read, if at all. `printed`: when its agent last showed
    /// something.
    pub fn crew_due(&mut self, printed: Option<Instant>, now: Instant) -> Option<Duration> {
        let cwd = &self.cwd;
        let over = self.status.helped().then_some(now);
        let rests = self.status.rests();
        let agent = self.agent.as_mut()?;
        let session = agent.conversation()?;
        if agent.crew.as_ref().is_none_or(|c| c.session != session) {
            let crew = Crew::new(session, cwd.clone(), agent.started);
            // Those of the conversation before may go on in this one.
            agent.crew = crew.map(|crew| Crew { over, ..crew });
        }
        let crew = agent.crew.as_ref()?;
        let Some(read) = crew.read else {
            return Some(Duration::ZERO);
        };
        if self.status.told() == SessionStatus::Working && rests.is_some_and(|rests| read < rests) {
            return Some(Duration::ZERO);
        }
        let more = crew.working > 0 || crew.over.is_some();
        let changed = more || printed.is_some_and(|at| at >= read);
        changed.then(|| (read + EACH).saturating_duration_since(now))
    }

    /// Whether subagents keep the session at work at `now`, and when to look at
    /// that again although nothing happens.
    pub fn is_helped(&self, now: Instant) -> (bool, Option<Duration>) {
        let Some(crew) = self.agent.as_ref().and_then(|agent| agent.crew.as_ref()) else {
            return (false, None);
        };
        if crew.working > 0 {
            return (true, None);
        }
        // It was at work until now, and nobody has looked since.
        let unsure = match (crew.read, self.status.rests()) {
            (None, _) => Some(crew.since),
            (Some(read), Some(rests)) if read < rests => Some(rests),
            _ => None,
        };
        let unsure = unsure.filter(|_| self.status.told() == SessionStatus::Working);
        let until = [
            unsure.map(|since| since + LATE),
            crew.over.map(|over| over + HEARS),
        ];
        let left = until.into_iter().flatten().max();
        let left = left.map(|until| until.saturating_duration_since(now));
        let left = left.filter(|left| !left.is_zero());
        (left.is_some(), left)
    }

    /// `reader`, whose reading began at `read`, knows this now. Returns whether
    /// the devices have to hear of it.
    fn counted(
        &mut self,
        reader: &Arc<Mutex<Subagents>>,
        read: Instant,
        working: u32,
        known: HashMap<String, AgentSession>,
    ) -> bool {
        let waited = self.status.rests().is_some_and(|rests| rests <= read);
        let Some(crew) = self.agent.as_mut().and_then(|agent| agent.crew.as_mut()) else {
            return false;
        };
        // It may have another conversation by now.
        if !Arc::ptr_eq(&crew.reader, reader) || crew.read.is_some_and(|before| before > read) {
            return false;
        }
        let first = crew.read.replace(read).is_none_or(|before| before < read);
        let before = std::mem::replace(&mut crew.working, working);
        if working > 0 {
            crew.over = None;
        } else if before > 0 {
            crew.over = Some(Instant::now());
        } else if crew.over.is_some_and(|over| over.elapsed() >= HEARS) {
            crew.over = None;
        }
        if known.len() != crew.conversations.len() {
            crew.conversations = Arc::new(known);
        }
        before != working || first && waited
    }

    /// How many subagents of its agent are at work.
    pub fn subagents(&self) -> u32 {
        let crew = self.agent.as_ref().and_then(|agent| agent.crew.as_ref());
        crew.map_or(0, |crew| crew.working)
    }

    /// The conversation of the subagent `id`, if the hub has seen it.
    fn subagent(&self, id: &str) -> Option<AgentSession> {
        let crew = self.agent.as_ref()?.crew.as_ref()?;
        crew.conversations.get(id).cloned()
    }
}

/// `<session>/<subagent>`, or only the session.
pub(crate) fn parts(session: &str) -> (&str, Option<&str>) {
    match session.split_once('/') {
        Some((session, subagent)) => (session, Some(subagent)),
        None => (session, None),
    }
}

impl Terminals {
    /// The subagents of the session's conversation: see
    /// [`mphant_protocol::Command::Subagents`].
    pub async fn subagents(&self, session: &str) -> Result<Vec<Subagent>> {
        let terminal = self.terminal(session)?;
        terminal.live().crew_due(None, Instant::now());
        self.read_subagents(&terminal, true).await
    }

    /// Reads what is new of them, and, if a device `asked`, what they are.
    async fn read_subagents(&self, terminal: &Terminal, asked: bool) -> Result<Vec<Subagent>> {
        let reader = {
            let live = terminal.live();
            let crew = live.agent.as_ref().and_then(|agent| agent.crew.as_ref());
            crew.map(|crew| crew.reader.clone())
        };
        let Some(reader) = reader else {
            return Ok(Vec::new());
        };
        let (this, reads) = (self.clone(), reader.clone());
        let read = spawn_blocking(move || {
            let mut subagents = reads.lock().expect("subagents lock");
            let began = Instant::now();
            subagents.read(&this.0.setup.transcripts, asked);
            let list = match asked {
                true => subagents.list(),
                false => Vec::new(),
            };
            (began, subagents.working(), subagents.conversations(), list)
        });
        let (began, working, known, list) = read.await?;
        let tells = terminal.live().counted(&reader, began, working, known);
        if tells {
            let _ = self.0.look.send(terminal.id);
        }
        if working > 0 {
            // For who follows one of them: the terminal may show nothing.
            terminal.read.send_replace(());
        }
        Ok(list)
    }

    /// Reads the subagents of agents while either is at work.
    pub(super) async fn keep_subagents(self) {
        loop {
            let mut next: Option<Duration> = None;
            for terminal in self.all() {
                let due = |live: &mut Live| live.crew_due(live.last_printed(), Instant::now());
                let mut wait = due(&mut terminal.live());
                if wait.is_some_and(|wait| wait.is_zero()) {
                    if let Err(e) = self.read_subagents(&terminal, false).await {
                        eprintln!("mphd: looking for subagents failed: {e:#}");
                    }
                    wait = due(&mut terminal.live()).map(|wait| wait.max(EACH / 10));
                }
                next = [next, wait].into_iter().flatten().min();
            }
            let stirs = self.0.crews.notified();
            match next {
                Some(wait) => {
                    let _ = timeout(wait, stirs).await;
                }
                None => stirs.await,
            }
        }
    }

    /// Looks for the one that `session` names, if it names one that is not known
    /// yet: a device may have heard of it before the hub looked.
    pub async fn seek(&self, session: &str) -> Result<()> {
        if let (session, Some(id)) = parts(session)
            && self.subagent(session, id).is_err()
        {
            let terminal = self.terminal(session)?;
            terminal.live().crew_due(None, Instant::now());
            self.read_subagents(&terminal, false).await?;
        }
        Ok(())
    }

    /// Where the conversation of the subagent `id` is: only of one the hub has
    /// found itself, so that no device names a file.
    pub(super) fn subagent(&self, session: &str, id: &str) -> Result<Reference> {
        let terminal = self.terminal(session)?;
        let live = terminal.live();
        let found = live.subagent(id).context("no such subagent")?;
        Ok(Reference {
            session: Some(found),
            cwd: live.cwd.clone(),
        })
    }
}
