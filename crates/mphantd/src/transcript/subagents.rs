//! The agents that a session's agent started to work for it, as the harnesses
//! write them down (`docs/session-view.md`).
//!
//! Each has a conversation of its own, which names the one that started it.
//! [`files`] reads those that are files of JSON lines, [`stores`] those that
//! are databases: of each the end, and then what is added.

mod files;
mod stores;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

use mphant_protocol::{MAX_SUBAGENTS, Step, Subagent, SubagentStatus};

use super::agy::{Stamp, log, stamp};
use super::messages::Event;
use super::{AgentSession, Reference, Roots, step};
use crate::terminals::unix_seconds;

/// How long one may write nothing and still be at work: a model may think for
/// many minutes before its answer is written down.
const THINKS: Duration = Duration::from_secs(30 * 60);
/// And while something it began goes on. The harnesses let a command run for an
/// hour at most when nobody says else.
const RUNS: Duration = Duration::from_secs(2 * 60 * 60);
/// Files' times and the start of a process are not taken by the same clock.
const EARLIER: Duration = Duration::from_secs(1);

/// The subagents of one conversation, read again and again, each time what is
/// new.
pub(crate) struct Subagents {
    pub reference: Reference,
    /// When the process of the conversation's agent started. Its subagents live
    /// in it, so one that wrote nothing since is not at work, whatever its
    /// transcript was in the middle of when the agent was killed or the machine
    /// went down.
    since: SystemTime,
    kept: Option<Kept>,
    all: All,
}

/// Those that are known, by [`Subagent::id`].
type All = BTreeMap<String, One>;

/// Where a harness keeps them.
enum Kept {
    Claude(files::Claude),
    Omp(files::Omp),
    Codex(files::Codex),
    Opencode(stores::Opencode),
    Grok(stores::Grok),
    Agy(stores::Agy),
}

/// What is known of one of them.
#[derive(Default)]
struct One {
    title: String,
    role: Option<String>,
    parent: Option<String>,
    /// In milliseconds since the Unix epoch.
    began: Option<i64>,
    /// How its last turn ended; none while that goes on.
    over: Option<Over>,
    steps: Steps,
    /// When it last wrote, and when the hub saw that.
    wrote: Option<SystemTime>,
    seen: Option<Instant>,
    /// Its last turn failed, and its harness may begin it anew.
    tries_again: bool,
    /// Its own conversation, once there is one.
    conversation: Option<AgentSession>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Over {
    /// In milliseconds since the Unix epoch.
    at: Option<i64>,
    failed: bool,
}

/// What one of them does.
#[derive(Default)]
struct Steps {
    /// What goes on, by the key its transcript has for it, and when that began.
    open: Vec<(String, Step, Option<i64>)>,
    /// What ended last.
    last: Option<Step>,
}

impl Steps {
    fn take(&mut self, event: Event, cwd: Option<&str>) {
        match event {
            Event::Put {
                key,
                done,
                call: Some(call),
                ..
            } => {
                let began = call.began;
                let step = call.shown(cwd);
                self.open.retain(|(open, ..)| *open != key);
                if done {
                    self.last = Some(step);
                } else {
                    self.open.push((key, step, began));
                }
            }
            Event::Finish {
                key,
                failed,
                at,
                took_ms,
                lines,
                ..
            } => {
                let Some(ended) = self.open.iter().position(|(open, ..)| *open == key) else {
                    return;
                };
                let (_, mut step, began) = self.open.remove(ended);
                let took = || u64::try_from(at? - began?).ok();
                step::end(&mut step, failed, took_ms.or_else(took), lines);
                self.last = Some(step);
            }
            _ => {}
        }
    }

    /// Nothing goes on any more.
    fn end(&mut self) {
        if let Some((_, step, _)) = self.open.pop() {
            self.last = Some(step);
        }
        self.open.clear();
    }

    fn now(&self) -> Option<&Step> {
        let open = self.open.last().map(|(_, step, _)| step);
        open.or(self.last.as_ref())
    }
}

impl One {
    /// Its turn ended.
    fn ends(&mut self, at: Option<i64>, failed: bool) {
        self.steps.end();
        self.over = Some(Over { at, failed });
    }

    /// It wrote at `at`.
    fn writes(&mut self, at: Option<SystemTime>) {
        if self.wrote != at || self.seen.is_none() {
            self.wrote = at;
            self.seen = Some(Instant::now());
        }
    }

    /// Whether it may be at work in a process that started at `since`.
    fn goes_on(&self, since: SystemTime) -> bool {
        (self.over.is_none() || self.tries_again) && is_since(self.wrote, Some(since))
    }

    fn is_silent(&self, now: Instant) -> bool {
        let most = if self.steps.open.is_empty() {
            THINKS
        } else {
            RUNS
        };
        self.seen
            .is_none_or(|seen| now.saturating_duration_since(seen) > most)
    }
}

/// Whether what was written last at `wrote` was not all written before `since`.
fn is_since(wrote: Option<SystemTime>, since: Option<SystemTime>) -> bool {
    since.is_none_or(|since| wrote.is_some_and(|at| at + EARLIER >= since))
}

/// The files of a database as they are: they change with whatever is written to
/// it.
type Stamps = [Option<Stamp>; 2];

fn stamps(path: &Path) -> Stamps {
    [stamp(path), stamp(&log(path))]
}

impl Subagents {
    /// Of the conversation `reference` of an agent whose process started at
    /// `since`. None when its harness has none, or keeps nothing of them.
    pub fn of(reference: Reference, since: SystemTime) -> Option<Self> {
        let agent = reference.session.as_ref()?.agent.as_str();
        matches!(
            agent,
            "claude" | "omp" | "codex" | "opencode" | "grok" | "agy"
        )
        .then(|| Self {
            reference,
            since,
            kept: None,
            all: All::new(),
        })
    }

    /// Reads what came since. Of those that cannot be at work any more only
    /// their names are read, unless `whole` asks for the rest.
    pub fn read(&mut self, roots: &Roots, whole: bool) {
        if self.kept.is_none() {
            self.kept = self.find(roots);
        }
        let cwd = self.reference.cwd.as_deref();
        // What of them is worth reading.
        let since = (!whole).then_some(self.since);
        let all = &mut self.all;
        let read = match &mut self.kept {
            None => return,
            Some(Kept::Claude(kept)) => kept.read(all, cwd, since),
            Some(Kept::Omp(kept)) => kept.read(all, cwd, since),
            Some(Kept::Codex(kept)) => kept.read(roots, all, cwd, since),
            Some(Kept::Opencode(kept)) => kept.read(all, cwd),
            Some(Kept::Grok(kept)) => kept.read(all, cwd, since),
            Some(Kept::Agy(kept)) => kept.read(all, cwd, since),
        };
        if read.is_err() {
            // It is looked for anew. What was read of it still counts.
            self.kept = None;
        }
    }

    fn find(&self, roots: &Roots) -> Option<Kept> {
        let session = self.reference.session.as_ref()?;
        let id = session.value.as_str();
        match session.agent.as_str() {
            "claude" => {
                let cwd = self.reference.cwd.as_deref();
                files::Claude::of(roots, id, cwd).map(Kept::Claude)
            }
            "omp" => files::Omp::of(roots, id).map(Kept::Omp),
            "codex" => Some(Kept::Codex(files::Codex::of(id))),
            "opencode" => Some(Kept::Opencode(stores::Opencode::of(roots, id))),
            "grok" => Some(Kept::Grok(stores::Grok::of(roots, id))),
            "agy" => Some(Kept::Agy(stores::Agy::of(roots, id))),
            _ => None,
        }
    }

    /// Those at work.
    fn at_work(&self, now: Instant) -> HashSet<&str> {
        let goes_on = |one: &One| one.goes_on(self.since);
        let mut found: Vec<&str> = (self.all.iter())
            .filter(|(_, one)| goes_on(one) && !one.is_silent(now))
            .map(|(id, _)| id.as_str())
            .collect();
        let mut working = HashSet::new();
        // One that waits for another one has nothing to write meanwhile.
        while let Some(id) = found.pop() {
            if !working.insert(id) {
                continue;
            }
            let parent = self.all[id].parent.as_deref();
            let parent = parent.and_then(|parent| self.all.get_key_value(parent));
            found.extend(
                parent
                    .filter(|(_, one)| goes_on(one))
                    .map(|(id, _)| id.as_str()),
            );
        }
        working
    }

    /// How many of them are at work.
    pub fn working(&self) -> u32 {
        self.at_work(Instant::now()).len() as u32
    }

    /// The conversations of those at work.
    pub fn at_work_in(&self) -> Vec<Reference> {
        let working = self.at_work(Instant::now());
        let conversation = |id| self.all.get(id)?.conversation.clone();
        let conversations = working.into_iter().filter_map(conversation);
        conversations
            .map(|session| Reference {
                session: Some(session),
                cwd: self.reference.cwd.clone(),
            })
            .collect()
    }

    /// The conversations of those that have one, by [`Subagent::id`].
    pub fn conversations(&self) -> HashMap<String, AgentSession> {
        let known = self.all.iter();
        let known = known.filter_map(|(id, one)| Some((id.clone(), one.conversation.clone()?)));
        known.collect()
    }

    /// The latest first: see [`mphant_protocol::Command::Subagents`].
    pub fn list(&self) -> Vec<Subagent> {
        let working = self.at_work(Instant::now());
        let seconds = |at: i64| u64::try_from(at / 1000).ok();
        let mut list: Vec<(Option<i64>, Subagent)> = (self.all.iter())
            .map(|(id, one)| {
                let works = working.contains(id.as_str());
                let status = match one.over {
                    _ if works => SubagentStatus::Working,
                    Some(over) if over.failed => SubagentStatus::Failed,
                    Some(_) => SubagentStatus::Done,
                    None => SubagentStatus::Unknown,
                };
                let ended = one.over.filter(|_| !works);
                let subagent = Subagent {
                    id: id.clone(),
                    title: one.title.clone(),
                    role: one.role.clone(),
                    status,
                    step: one.steps.now().cloned(),
                    started_at: one.began.and_then(seconds),
                    ended_at: ended.and_then(|over| {
                        let wrote = || one.wrote.map(unix_seconds);
                        over.at.and_then(seconds).or_else(wrote)
                    }),
                    parent: one.parent.clone(),
                    chat: one.conversation.is_some(),
                };
                (one.began, subagent)
            })
            .collect();
        list.sort_by(|(a, _), (b, _)| b.cmp(a));
        list.truncate(MAX_SUBAGENTS as usize);
        list.into_iter().map(|(_, subagent)| subagent).collect()
    }
}
