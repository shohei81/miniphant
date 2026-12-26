//! How a conversation shows the steps an agent took: those in a row are one
//! line that opens to them, and what runs now stands below it. Every app shows
//! a conversation by this rule.

use mphant_protocol::{ChatMessage, Role};

/// What the rule needs to know of one message of a conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Line {
    /// [`Role::User`] starts a turn, [`Role::Action`] is a step.
    pub role: Role,
    /// False while the step runs, or waits for the user's answer.
    pub done: bool,
    /// Only steps fail.
    pub failed: bool,
    /// Seconds since the Unix epoch.
    pub at: i64,
}

impl From<&ChatMessage> for Line {
    fn from(message: &ChatMessage) -> Self {
        Self {
            role: message.role,
            done: message.done,
            failed: message.failed,
            at: message.at,
        }
    }
}

/// One thing in the conversation's column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    /// The message at this index, shown as it is.
    Message(usize),
    /// The steps `start..end`, one per line: they run, wait for an answer, or
    /// are the latest the agent did in the turn that still runs.
    Steps { start: usize, end: usize },
    /// The steps `start..end`, which are done, as one line that opens to them;
    /// `mphant_desk::steps` says what it reads.
    Folded {
        start: usize,
        end: usize,
        failed: bool,
        /// From the first step to what came after the last, or to the
        /// last when nothing did.
        seconds: u64,
    },
}

/// Puts `lines` into blocks. `running` says whether the last turn, the one
/// after the last thing said, is still going.
pub fn blocks(lines: &[Line], running: bool) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut at = 0;
    while at < lines.len() {
        if lines[at].role != Role::Action {
            blocks.push(Block::Message(at));
            at += 1;
            continue;
        }
        let steps = lines[at..].iter().take_while(|l| l.role == Role::Action);
        let end = at + steps.count();
        // The latest step stays until something follows it: the agent goes on
        // from there, and the column does not jump with each one that ends.
        let goes_on = running && end == lines.len();
        let shows = |step: usize| !lines[step].done || goes_on && step + 1 == end;
        while at < end {
            let start = at;
            let alike = (start..end).take_while(|&step| shows(step) == shows(start));
            at += alike.count();
            if shows(start) {
                blocks.push(Block::Steps { start, end: at });
                continue;
            }
            let steps = &lines[start..at];
            let until = lines.get(at).unwrap_or(&steps[steps.len() - 1]).at;
            blocks.push(Block::Folded {
                start,
                end: at,
                failed: steps.iter().any(|step| step.failed),
                seconds: u64::try_from(until - steps[0].at).unwrap_or(0),
            });
        }
    }
    blocks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(at: i64) -> Line {
        Line {
            role: Role::User,
            done: true,
            failed: false,
            at,
        }
    }
    fn step(at: i64) -> Line {
        Line {
            role: Role::Action,
            done: true,
            failed: false,
            at,
        }
    }
    fn reply(at: i64) -> Line {
        Line {
            role: Role::Agent,
            done: true,
            failed: false,
            at,
        }
    }

    #[test]
    fn a_finished_turn_folds_its_steps_into_one_line_timed_to_the_reply() {
        let lines = [said(0), step(10), step(20), step(30), reply(74)];
        assert_eq!(
            blocks(&lines, false),
            [
                Block::Message(0),
                Block::Folded {
                    start: 1,
                    end: 4,
                    failed: false,
                    seconds: 64
                },
                Block::Message(4),
            ]
        );
    }

    #[test]
    fn in_the_running_turn_only_the_latest_step_shows_below_the_line() {
        let folded = |start, end, seconds| Block::Folded {
            start,
            end,
            failed: false,
            seconds,
        };
        let mut lines = vec![said(0), step(10), reply(20), step(25), step(30), step(37)];
        let before = [Block::Message(0), folded(1, 2, 10), Block::Message(2)];
        let show = |lines: &[Line]| {
            let blocks = blocks(lines, true);
            assert_eq!(blocks[..3], before);
            blocks[3..].to_vec()
        };
        let latest = Block::Steps { start: 5, end: 6 };
        assert_eq!(show(&lines), [folded(3, 5, 12), latest.clone()]);
        // It looks the same while that one runs.
        lines[5].done = false;
        assert_eq!(show(&lines), [folded(3, 5, 12), latest]);
        // Something else follows: the agent is done with all of them.
        lines[5].done = true;
        lines.push(reply(40));
        assert_eq!(show(&lines), [folded(3, 6, 15), Block::Message(6)]);
    }

    #[test]
    fn a_step_that_is_not_done_shows_wherever_it_stands() {
        // One in the background, and what came after it.
        let mut running = step(5);
        running.done = false;
        let lines = [said(0), step(1), running, step(8), step(9), reply(11)];
        let folded = |start, end, seconds| Block::Folded {
            start,
            end,
            failed: false,
            seconds,
        };
        assert_eq!(
            blocks(&lines, true),
            [
                Block::Message(0),
                folded(1, 2, 4),
                Block::Steps { start: 2, end: 3 },
                folded(3, 5, 3),
                Block::Message(5),
            ]
        );
        // A permission prompt: the turn is not running, but the step waits.
        assert_eq!(
            blocks(&lines[..3], false)[1..],
            [folded(1, 2, 4), Block::Steps { start: 2, end: 3 }]
        );
    }

    #[test]
    fn a_failed_step_marks_the_fold_and_a_lone_run_times_to_its_last_step() {
        let mut failed = step(9);
        failed.failed = true;
        let lines = [step(2), failed];
        assert_eq!(
            blocks(&lines, false),
            [Block::Folded {
                start: 0,
                end: 2,
                failed: true,
                seconds: 7
            }]
        );
    }
}
