//! What the hub makes of each terminal and by what, for
//! [`mphant_protocol::Command::Diagnostics`].

use std::time::{Duration, Instant};

use mphant_protocol::SessionStatus;
use mphant_protocol::diagnostics::{
    ConversationFrom, ConversationReport, ProcessReport, SessionReport, StatusFrom, UnreadReport,
    UnreadWhy,
};
use mphant_term::Size;

use super::super::{Link, Terminals, unix_now};
use super::{Agent, Live};
use crate::agents;
use crate::question;
use crate::status::{self, Doing};
use crate::transcript::{self, Reference};

/// How long a text field has to be away to count: a program that draws may be
/// between two frames.
const AWAY: Duration = Duration::from_millis(700);

/// Counts how often the text field of a session's agent could not be read.
#[derive(Default)]
pub(super) struct Misses {
    /// Since when it cannot be, and what is known of that.
    now: Option<(Instant, UnreadReport)>,
    /// The last time it could not be.
    last: Option<UnreadReport>,
}

impl Misses {
    /// `why` it cannot be read at `now`, on a screen of this size, if it cannot.
    pub fn see(&mut self, why: Option<UnreadWhy>, size: Size, now: Instant) {
        let Some(why) = why else {
            self.last = self
                .report(now)
                .map(|last| UnreadReport { now: false, ..last });
            self.now = None;
            return;
        };
        let since = self.now.as_ref().map_or(now, |(since, _)| *since);
        self.now = Some((since, self.missed(why, size)));
    }

    /// It cannot be read now.
    fn missed(&self, why: UnreadWhy, size: Size) -> UnreadReport {
        UnreadReport {
            times: self.last.map_or(0, |last| last.times) + 1,
            last: unix_now(),
            now: true,
            why,
            cols: size.cols,
            rows: size.rows,
        }
    }

    fn report(&self, now: Instant) -> Option<UnreadReport> {
        let missed = self.now.as_ref();
        let missed = missed.filter(|(since, _)| now.saturating_duration_since(*since) >= AWAY);
        missed.map(|(_, missed)| *missed).or(self.last)
    }
}

impl Terminals {
    /// The sessions, each with where the conversation of its agent is looked
    /// for, and why there are no terminals when there are none.
    pub(crate) fn report(&self) -> (Vec<(SessionReport, Option<Reference>)>, Option<String>) {
        let now = Instant::now();
        let sessions = self.all().into_iter().map(|terminal| {
            let live = terminal.live();
            let mut report = live.report(terminal.id, now);
            if let Some(agent) = &live.agent {
                let offers = &self.0.offers;
                report.agent_version =
                    offers.listed(agent.known, |listed, _| listed.harness.version.clone());
            }
            let reference = live.agent.as_ref().map(|agent| Reference {
                session: agent.conversation(),
                cwd: live.cwd.clone(),
            });
            (report, reference)
        });
        let problem = match &*self.0.host.lock().expect("host lock") {
            Link::Up(_) => None,
            Link::Down(why) => Some(why.clone()),
        };
        (sessions.collect(), problem)
    }
}

impl Agent {
    fn conversation_report(&self) -> ConversationReport {
        let from = match (&self.hooked, &self.found) {
            (Some(_), _) => ConversationFrom::Hook,
            (None, Some(_)) => self.found_from,
            (None, None) => ConversationFrom::Started,
        };
        let session = self.conversation();
        let id = session.as_ref().and_then(transcript::id_of);
        let id = id.or(self.given.as_deref());
        ConversationReport {
            id: id.map(str::to_owned),
            from: id.map(|_| from),
            ..ConversationReport::default()
        }
    }
}

impl Live {
    fn report(&self, id: u64, now: Instant) -> SessionReport {
        let size = self.screen.size();
        let agent = self.agent.as_ref();
        let status = self.status.told();
        // A screen on which nothing happens was not looked at since.
        let rests = self
            .printed
            .is_none_or(|at| now.saturating_duration_since(at) >= AWAY);
        let missing = self.missing(self.does()).filter(|_| rests);
        SessionReport {
            id: id.to_string(),
            agent: agent.map(|agent| agent.name().to_owned()),
            agent_version: None,
            cwd: self.cwd.clone(),
            processes: self.processes(),
            cols: size.cols,
            rows: size.rows,
            shown: self.windows.len() as u32,
            status,
            status_since: self.active,
            status_from: self.status_from(now),
            answers: (status == SessionStatus::Blocked).then(|| self.answers()),
            conversation: agent
                .filter(|agent| agent.chats())
                .map(Agent::conversation_report),
            unread: missing
                .map(|why| self.misses.missed(why, size))
                .or_else(|| self.misses.report(now)),
        }
    }

    fn processes(&self) -> Vec<ProcessReport> {
        let agent = self.agent.as_ref().map(|agent| agent.pid);
        let mut pids = vec![self.first];
        for pid in [Some(self.front), agent].into_iter().flatten() {
            if !pids.contains(&pid) {
                pids.push(pid);
            }
        }
        let report = |pid| ProcessReport {
            pid,
            program: agents::program(pid),
            agent: Some(pid) == agent,
        };
        pids.into_iter().map(report).collect()
    }

    /// How many answers the hub can offer for what the agent asks.
    fn answers(&self) -> u32 {
        let look = self.sees();
        let field = self.read(&look);
        let agent = self.agent.as_ref().map_or("", Agent::name);
        let question = question::read(agent, &look, &field);
        question.map_or(0, |question| question.choices.len() as u32)
    }

    fn status_from(&self, now: Instant) -> StatusFrom {
        let mut look = self.sees();
        let doing = self.doing(&look, now);
        let Some(agent) = &self.agent else {
            return match doing {
                Doing::Nothing => StatusFrom::Nothing,
                _ => StatusFrom::Command,
            };
        };
        if doing == Doing::Nothing {
            return match self.subagents() {
                0 => StatusFrom::Nothing,
                _ => StatusFrom::Subagents,
            };
        }
        if doing == Doing::Working && !status::tells(agent.name()) {
            return StatusFrom::Changes;
        }
        look.title.clear();
        if self.doing(&look, now) == doing {
            StatusFrom::Screen
        } else {
            StatusFrom::Title
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_field_that_is_away_for_a_while_is_counted_once_each_time() {
        let size = Size { cols: 60, rows: 12 };
        let start = Instant::now();
        let mut misses = Misses::default();
        let mut see = |why, at: u64| {
            let now = start + Duration::from_millis(at);
            misses.see(why, size, now);
            misses.report(now).map(|missed| (missed.times, missed.now))
        };
        let covered = Some(UnreadWhy::Covered);
        // Between two frames.
        assert_eq!(see(covered, 0), None);
        assert_eq!(see(None, 100), None);
        assert_eq!(see(covered, 1000), None);
        assert_eq!(see(covered, 1800), Some((1, true)));
        assert_eq!(see(covered, 5000), Some((1, true)));
        assert_eq!(see(None, 5100), Some((1, false)));
        assert_eq!(see(covered, 6000), Some((1, false)));
        assert_eq!(see(covered, 6800), Some((2, true)));
        assert_eq!(see(None, 6900), Some((2, false)));
    }
}
