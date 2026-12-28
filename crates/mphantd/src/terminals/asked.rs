//! What a session's agent asks: read from its screen, with the whole of what it
//! wants to do from its transcript.
//!
//! Two questions may look the same, as the screen shows only a part of a long
//! command. So each has a number, and a step that was asked about once counts
//! for no later question: until the transcript says that it ended, that may be
//! about another one that is not written down yet.
//!
//! Where the transcript does not tell, the agent shows all of it itself
//! ([`super::unfold`]).

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use anyhow::Result;
use mphant_protocol::{Question, SessionStatus};
use tokio::task::spawn_blocking;
use tokio::time::sleep;

use super::live::{Agent, Live, millis};
use super::{Terminal, Terminals};
use crate::question::{self, Asked, Found};
use crate::transcript::{Act, Pending, Reference, Subagents};

/// How long a question has to stand before a step counts for it of which the
/// screen shows only a part: the one that it is about may be written down a
/// little later than another one that looks the same.
const SETTLES: Duration = Duration::from_millis(300);
/// How long its step may take to be written down, before the question is told
/// without it.
const LATE: Duration = Duration::from_secs(1);
/// How often it is looked for meanwhile.
const PAUSE: Duration = Duration::from_millis(100);
/// How long an agent may take to put away a question that was answered. One
/// that still stands then is another one.
const LEAVES: Duration = Duration::from_secs(1);
/// How long an agent that prints nothing may still react to a key.
const REACTS: Duration = Duration::from_secs(3);
/// How long an answer in the terminal, of which nobody knows to what, keeps
/// steps from counting that do not say when they began.
const DOUBTS: Duration = Duration::from_secs(10);
/// How often an agent is made to show all of what a question is about.
const TRIES: u8 = 2;
/// How many steps that were asked about are remembered.
const PAST: usize = 64;

/// The questions of one session.
#[derive(Default)]
pub(super) struct Questions {
    now: Option<One>,
    /// The number of the last one.
    last: u64,
    /// The steps that those before were about, the latest last.
    past: Vec<String>,
    /// When a question was answered of which it is not known what it was about.
    unknown: Option<SystemTime>,
}

struct One {
    number: u64,
    /// What it says: [`Asked::sign`].
    sign: String,
    since: Instant,
    /// When a key was typed that may have answered it: the first one, and the last.
    answered: Option<Instant>,
    typed: Option<Instant>,
    /// Its answers are on the screen.
    answers: bool,
    /// The step it is about.
    step: Option<String>,
    /// All of it, as its agent showed it, and how often that was asked for.
    whole: Option<Asked>,
    tried: u8,
}

/// Whether `bytes` may answer a question: anything but keys that move a mark,
/// and what a terminal says itself of its mouse, its focus or its colours.
pub(super) fn answers(bytes: &[u8]) -> bool {
    let mut rest = bytes;
    while let Some((&byte, after)) = rest.split_first() {
        let (0x1b, Some((&kind, tail))) = (byte, after.split_first()) else {
            if byte == b'\t' {
                rest = after;
                continue;
            }
            return true;
        };
        // Up to where the sequence ends, and whether that is no key's.
        let end = match kind {
            b'[' => {
                let end = tail.iter().position(|byte| (b'@'..=b'~').contains(byte));
                end.filter(|&end| !matches!(tail[end], b'u' | b'~'))
            }
            b'O' => tail.first().filter(|key| **key != b'M').map(|_| 0),
            b']' | b'P' => tail.iter().position(|byte| matches!(byte, 0x07 | b'\\')),
            _ => None,
        };
        let Some(end) = end else {
            return true;
        };
        rest = &tail[end + 1..];
    }
    false
}

impl Questions {
    /// `bytes` were typed while a question stood.
    pub fn typed(&mut self, bytes: &[u8]) {
        if let Some(one) = &mut self.now {
            // Its mark may move, from which the keys of its answers count. Where
            // the screen has no answers, no one sees that.
            one.whole.take_if(|_| !one.answers);
        }
        if !answers(bytes) {
            return;
        }
        let now = Instant::now();
        if let Some(one) = &mut self.now {
            one.answered.get_or_insert(now);
            one.typed = Some(now);
        }
        if self.now.as_ref().is_none_or(|one| one.step.is_none()) {
            self.unknown = Some(SystemTime::now());
        }
    }

    /// A question is known that is not known to be gone.
    pub fn is_open(&self) -> bool {
        self.now.is_some()
    }

    /// The question does not stand any more.
    pub fn gone(&mut self) {
        let step = self.now.take().and_then(|one| one.step);
        if let Some(step) = step {
            if self.past.len() == PAST {
                self.past.remove(0);
            }
            self.past.push(step);
        }
    }

    /// One that says `sign` stands at `now`, first seen at `since`. `printed`:
    /// when its agent last did so.
    fn stands(
        &mut self,
        sign: String,
        since: Instant,
        printed: Option<Instant>,
        now: Instant,
    ) -> &mut One {
        let left = self.now.as_ref().is_some_and(|one| {
            one.answered.is_some_and(|at| {
                let reacted = printed.is_some_and(|printed| printed > at);
                reacted && (one.sign != sign || now.saturating_duration_since(at) >= LEAVES)
            })
        });
        let since = if left { now } else { since };
        if left {
            self.gone();
        }
        let last = &mut self.last;
        let one = self.now.get_or_insert_with(|| {
            // An earlier hub gave out numbers, too.
            *last = (*last + 1).max(millis(SystemTime::now()));
            One {
                number: *last,
                sign: String::new(),
                since,
                answered: None,
                typed: None,
                step: None,
                whole: None,
                tried: 0,
                answers: true,
            }
        });
        // It may only have been drawn anew, for another size.
        one.sign = sign;
        one
    }

    /// Takes an answer to question `number`, unless that is another one by now.
    /// `once`: only the first, as its agent may not have seen it yet, and the
    /// next question may look the same.
    pub fn takes(&mut self, number: u64, once: bool) -> bool {
        let answered = once && self.is_answered();
        let one = self.now.as_mut().filter(|one| one.number == number);
        let Some(one) = one.filter(|_| !answered) else {
            return false;
        };
        let now = Instant::now();
        one.answered.get_or_insert(now);
        one.typed = Some(now);
        true
    }

    /// The question was answered just now, which its agent may not have seen.
    pub fn is_answered(&self) -> bool {
        let at = self.now.as_ref().and_then(|one| one.typed);
        at.is_some_and(|at| at.elapsed() < REACTS)
    }

    /// All of question `number` shows as `whole`.
    pub fn unfolded(&mut self, number: u64, whole: Asked) {
        let one = self.now.as_mut();
        if let Some(one) = one.filter(|one| one.number == number) {
            one.whole = Some(whole);
        }
    }

    /// Whether the question may be about `step`, which it looks like. It is
    /// from then on.
    fn is_about(&mut self, step: &Pending) -> bool {
        let Some(one) = &mut self.now else {
            return false;
        };
        if one.step.as_ref() == Some(&step.key) {
            return true;
        }
        let doubtful = self.unknown.is_some_and(|at| match step.began {
            Some(began) => u64::try_from(began).unwrap_or(0) <= millis(at),
            None => at.elapsed().is_ok_and(|since| since < DOUBTS),
        });
        if doubtful || self.past.contains(&step.key) {
            return false;
        }
        one.step = Some(step.key.clone());
        true
    }
}

/// What a session's agent asks at one moment.
struct Now {
    asked: Asked,
    number: u64,
    since: Instant,
    /// Its agent showed all of it.
    unfolded: bool,
    /// Its conversation, and what knows of those of its subagents.
    conversation: Option<Reference>,
    subagents: Option<Arc<Mutex<Subagents>>>,
}

impl Live {
    fn asks_now(&mut self) -> Option<Now> {
        if self.status.told() != SessionStatus::Blocked {
            return None;
        }
        let asked = self.asked()?;
        let agent = self.agent.as_ref();
        let session = agent
            .filter(|agent| agent.chats())
            .and_then(Agent::conversation);
        let conversation = session.map(|session| Reference {
            session: Some(session),
            cwd: self.cwd.clone(),
        });
        let crew = agent.and_then(|agent| agent.crew.as_ref());
        let subagents = crew.map(|crew| crew.reader());
        let now = Instant::now();
        let since = self.asking.unwrap_or(now);
        let printed = self.last_printed();
        let one = self.questions.stands(asked.sign(), since, printed, now);
        let whole = one.whole.as_ref();
        one.answers = whole.is_none_or(|whole| asked.has_answers_of(whole));
        Some(Now {
            number: one.number,
            since: one.since,
            unfolded: one.whole.is_some(),
            asked: match &one.whole {
                Some(whole) => asked.with(whole),
                None => asked,
            },
            conversation,
            subagents,
        })
    }

    /// The question of which its agent is to show more, and its number.
    pub fn may_unfold(&mut self) -> Option<(Asked, u64)> {
        if self.reading.is_some() || self.settling.is_some() {
            return None;
        }
        let now = self.asks_now()?;
        let one = self.questions.now.as_mut()?;
        let may = !now.unfolded && one.answered.is_none() && now.asked.may_show_more();
        if !may || one.tried == TRIES {
            return None;
        }
        one.tried += 1;
        Some((now.asked, now.number))
    }
}

impl Now {
    /// As a device is told it: with all of what `step` does, else with what the
    /// screen has.
    fn told(self, step: Option<&Pending>) -> Question {
        let act = step.and_then(|step| step.act.as_ref());
        let mut question = match act {
            Some(act) => self.asked.whole(act),
            None => self.asked.question,
        };
        let step = step.filter(|_| matches!(act, Some(Act::Change { .. })));
        let key = step.map(|step| step.key.as_str());
        question.seen = question::fingerprint(&question, self.number, key);
        question
    }
}

impl Terminals {
    /// What the session waits for: as its screen shows it now, and all of what
    /// it wants to do where its transcript tells that for certain. With
    /// `control` the agent is made to show it where not.
    pub async fn question(&self, session: &str, control: bool) -> Result<Option<Question>> {
        let terminal = self.terminal(session)?;
        let question = self.asked(&terminal).await?;
        if !control || question.as_ref().is_none_or(|question| !question.cut) {
            return Ok(question);
        }
        // On its own, so that a device that goes away leaves nothing open.
        let unfolds = {
            let (this, terminal) = (self.clone(), terminal.clone());
            tokio::spawn(async move { this.unfold(&terminal).await })
        };
        unfolds.await??;
        self.asked(&terminal).await
    }

    pub(super) async fn asked(&self, terminal: &Arc<Terminal>) -> Result<Option<Question>> {
        let asked = self.asked_with_number(terminal).await?;
        Ok(asked.map(|(question, _)| question))
    }

    /// What it asks, and the number of that.
    pub(super) async fn asked_with_number(
        &self,
        terminal: &Arc<Terminal>,
    ) -> Result<Option<(Question, u64)>> {
        let begun = Instant::now();
        loop {
            let now = {
                let mut live = terminal.live();
                live.unfolded.is_none().then(|| live.asks_now())
            };
            let Some(now) = now else {
                sleep(PAUSE).await;
                continue;
            };
            let Some(now) = now else {
                return Ok(None);
            };
            let number = now.number;
            let (Some(shown), Some(conversation)) = (&now.asked.shown, &now.conversation) else {
                return Ok(Some((now.told(None), number)));
            };
            let stood = now.since.elapsed();
            if !shown.is_whole() && stood < SETTLES {
                sleep(SETTLES - stood).await;
                continue;
            }
            let (subagents, conversation) = (now.subagents.clone(), conversation.clone());
            let steps = self.steps(terminal, conversation, subagents).await?;
            let found = shown.find(&steps);
            let step = {
                let mut live = terminal.live();
                let then = live.asks_now();
                // It went on meanwhile, perhaps to one that looks the same.
                let Some(then) = then.filter(|then| then.number == number) else {
                    continue;
                };
                let still = then.asked == now.asked;
                match found {
                    Found::Step(step) if still && live.questions.is_about(step) => Some(step),
                    _ => None,
                }
            };
            if step.is_none()
                && !now.unfolded
                && begun.elapsed() < LATE
                && now.since.elapsed() < LATE
            {
                sleep(PAUSE).await;
                continue;
            }
            let other = found == Found::Other && !now.unfolded;
            let mut question = now.told(step);
            question.cut |= other;
            return Ok(Some((question, number)));
        }
    }

    /// What its agent and the subagents at work for it have begun.
    async fn steps(
        &self,
        terminal: &Arc<Terminal>,
        conversation: Reference,
        subagents: Option<Arc<Mutex<Subagents>>>,
    ) -> Result<Vec<Pending>> {
        let (this, terminal) = (self.clone(), terminal.clone());
        let read = spawn_blocking(move || {
            let roots = &this.0.setup.transcripts;
            let mut conversations = vec![conversation];
            if let Some(subagents) = subagents {
                let mut subagents = subagents.lock().expect("subagents lock");
                subagents.read(roots, false);
                conversations.extend(subagents.at_work_in());
            }
            let mut steps = terminal.steps.lock().expect("steps lock");
            steps.read(&conversations, roots)
        });
        Ok(read.await?)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use mphant_term::{Held, Size};

    use super::*;

    fn step(key: &str, began: Option<i64>) -> Pending {
        Pending {
            key: key.to_owned(),
            tool: "Bash".to_owned(),
            act: Some(Act::Command("make".to_owned())),
            began,
            asked: false,
        }
    }

    #[test]
    fn only_keys_that_answer_count_as_an_answer() {
        for bytes in [
            &b"1"[..],
            b"\r",
            b"\x1b",
            b"y",
            b"\x1b[13u",
            b"\x1bOM",
            b"\x1b[B\r",
        ] {
            assert!(answers(bytes), "{bytes:?}");
        }
        for bytes in [
            &b""[..],
            b"\x1b[A\x1b[B",
            b"\x1bOB",
            b"\t",
            b"\x1b[I",
            b"\x1b[<0;10;5M",
            b"\x1b]11;rgb:0/0/0\x07",
        ] {
            assert!(!answers(bytes), "{bytes:?}");
        }
    }

    #[test]
    fn a_question_that_looks_like_the_answered_one_is_another_one() {
        let start = Instant::now();
        let after = |ms| start + Duration::from_millis(ms);
        let mut questions = Questions::default();
        let number = |questions: &mut Questions, sign: &str, printed, now| {
            questions
                .stands(sign.to_owned(), start, Some(printed), now)
                .number
        };
        let first = number(&mut questions, "make", start, start);
        assert!(questions.is_about(&step("a", None)));
        // Drawn anew for another size it is the same, and so is its step.
        assert_eq!(number(&mut questions, "mak", after(50), after(50)), first);
        assert_eq!(number(&mut questions, "make", after(60), after(60)), first);

        questions.typed(b"1");
        let typed = questions.now.as_ref().unwrap().answered.unwrap();
        let after = |ms| typed + Duration::from_millis(ms);
        assert!(questions.is_answered());
        // It may still be on the screen for a moment.
        assert_eq!(number(&mut questions, "make", after(5), after(100)), first);
        assert_eq!(number(&mut questions, "make", typed, after(5000)), first);
        let second = number(&mut questions, "make", after(5), after(1000));
        assert_ne!(second, first);
        // Until its own step is written down, the first one's is there alone.
        assert!(!questions.is_about(&step("a", None)));
        assert!(questions.is_about(&step("b", None)));

        // Another one shows at once.
        questions.typed(b"1");
        let typed = questions.now.as_ref().unwrap().answered.unwrap();
        let soon = typed + Duration::from_millis(5);
        assert!(![first, second].contains(&number(&mut questions, "ls", soon, soon)));
        assert!(!questions.is_about(&step("b", None)));
    }

    #[test]
    fn an_answer_counts_while_the_question_is_drawn_anew() {
        let held = Held {
            id: 1,
            pid: 1,
            size: Size { cols: 80, rows: 24 },
            labels: BTreeMap::new(),
            started_at: 0,
            replay: Vec::new(),
            fresh: 0,
            offset: 0,
        };
        let (mut live, _) = Live::new(held);
        let now = Instant::now();
        live.types(b"1");
        assert!(!live.questions.is_answered(), "nothing was asked");
        // A device was told of it, and the screen was read half drawn since.
        live.questions.stands("make".to_owned(), now, None, now);
        assert!(live.asking.is_none());
        live.types(b"1");
        assert!(live.questions.is_answered());
    }

    #[test]
    fn an_answer_is_taken_once_and_by_its_own_question() {
        let now = Instant::now();
        let mut questions = Questions::default();
        let stands = |questions: &mut Questions| {
            let one = questions.stands("make".to_owned(), now, None, now);
            one.number
        };
        let first = stands(&mut questions);
        assert!(questions.takes(first, true));
        assert!(!questions.takes(first, true), "another device was quicker");
        assert!(questions.takes(first, false), "each key ticks a box");
        questions.gone();
        assert!(!questions.takes(first, true), "nothing is asked");
        let second = stands(&mut questions);
        assert!(!questions.takes(first, true), "it only looks the same");
        assert!(questions.takes(second, true));
    }

    #[test]
    fn the_last_key_is_the_one_an_agent_may_still_react_to() {
        let now = Instant::now();
        let mut questions = Questions::default();
        questions.stands("make".to_owned(), now, None, now);
        questions.typed(b"x");
        // It did nothing with that one, long ago.
        let one = questions.now.as_mut().unwrap();
        let long_ago = now.checked_sub(REACTS);
        (one.answered, one.typed) = (long_ago, long_ago);
        assert!(!questions.is_answered());
        questions.typed(b"1");
        assert!(questions.is_answered());
    }

    #[test]
    fn what_was_answered_unseen_leaves_the_steps_before_in_doubt() {
        let mut questions = Questions::default();
        // Nobody had asked what it is.
        questions.typed(b"y");
        let now = Instant::now();
        questions.stands("make".to_owned(), now, None, now);
        let at = |later: i64| Some(millis(SystemTime::now()) as i64 + later);
        assert!(!questions.is_about(&step("a", at(-1000))));
        assert!(!questions.is_about(&step("b", None)));
        assert!(questions.is_about(&step("c", at(1000))));
    }
}
