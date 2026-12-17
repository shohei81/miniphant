//! How a conversation shows the steps a bot or harness took: one per line
//! while their turn runs, folded into one line `Worked · N steps · T` when
//! it is over. Every app shows a conversation by this rule.

/// What the rule needs to know of one message of a conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Line {
    pub kind: LineKind,
    /// False while the step runs, or waits for the user's answer.
    pub done: bool,
    /// Only steps fail.
    pub failed: bool,
    /// Seconds since the Unix epoch.
    pub at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    /// What the user (or a routine) said: a turn starts.
    Said,
    /// Something the bot did: a command, an edit, a tool.
    Step,
    /// Anything else: an answer, a problem, a line the app wrote itself.
    Other,
}

/// One thing in the conversation's column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    /// The message at this index, shown as it is.
    Message(usize),
    /// The steps `start..end` in a row, one per line: their turn still
    /// runs, or one of them runs or waits for an answer.
    Steps { start: usize, end: usize },
    /// The steps `start..end` of a turn that is over, as one line that
    /// opens to them; [`summary`] says what it reads.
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
    // Steps after the last thing said belong to the turn that may run.
    let last_turn = lines
        .iter()
        .rposition(|line| line.kind == LineKind::Said)
        .map_or(0, |said| said + 1);
    let mut blocks = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if lines[i].kind != LineKind::Step {
            blocks.push(Block::Message(i));
            i += 1;
            continue;
        }
        let start = i;
        while i < lines.len() && lines[i].kind == LineKind::Step {
            i += 1;
        }
        let steps = &lines[start..i];
        let live = running && start >= last_turn;
        if live || steps.iter().any(|step| !step.done) {
            blocks.push(Block::Steps { start, end: i });
            continue;
        }
        let until = lines.get(i).unwrap_or(&steps[steps.len() - 1]).at;
        blocks.push(Block::Folded {
            start,
            end: i,
            failed: steps.iter().any(|step| step.failed),
            seconds: u64::try_from(until - steps[0].at).unwrap_or(0),
        });
    }
    blocks
}

/// The line a folded run of `steps` steps reads, e.g.
/// `Worked · 3 steps · 1 min 4 s`.
pub fn summary(steps: usize, failed: bool, seconds: u64) -> String {
    let verb = if failed { "Failed" } else { "Worked" };
    let noun = if steps == 1 { "step" } else { "steps" };
    format!("{verb} · {steps} {noun} · {}", duration(seconds))
}

fn duration(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds} s"),
        60..3600 => format!("{} min {} s", seconds / 60, seconds % 60),
        _ => format!("{} h {} min", seconds / 3600, seconds % 3600 / 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(at: i64) -> Line {
        Line {
            kind: LineKind::Said,
            done: true,
            failed: false,
            at,
        }
    }
    fn step(at: i64) -> Line {
        Line {
            kind: LineKind::Step,
            done: true,
            failed: false,
            at,
        }
    }
    fn reply(at: i64) -> Line {
        Line {
            kind: LineKind::Other,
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
        assert_eq!(summary(3, false, 64), "Worked · 3 steps · 1 min 4 s");
        assert_eq!(summary(1, true, 5), "Failed · 1 step · 5 s");
        assert_eq!(summary(2, false, 3700), "Worked · 2 steps · 1 h 1 min");
    }

    #[test]
    fn steps_of_the_running_turn_show_one_per_line() {
        let mut running = step(30);
        running.done = false;
        let lines = [said(0), step(10), reply(20), step(25), running];
        assert_eq!(
            blocks(&lines, true),
            [
                Block::Message(0),
                Block::Steps { start: 1, end: 2 },
                Block::Message(2),
                Block::Steps { start: 3, end: 5 },
            ]
        );
    }

    #[test]
    fn earlier_turns_fold_while_the_last_one_runs() {
        let lines = [said(0), step(1), reply(2), said(3), step(4)];
        assert_eq!(
            blocks(&lines, true),
            [
                Block::Message(0),
                Block::Folded {
                    start: 1,
                    end: 2,
                    failed: false,
                    seconds: 1
                },
                Block::Message(2),
                Block::Message(3),
                Block::Steps { start: 4, end: 5 },
            ]
        );
    }

    #[test]
    fn a_step_that_waits_for_an_answer_never_folds() {
        // A harness's permission prompt in a session: the turn is not
        // running, but the step waits for the user.
        let mut asking = step(5);
        asking.done = false;
        let lines = [said(0), step(1), asking];
        assert_eq!(
            blocks(&lines, false),
            [Block::Message(0), Block::Steps { start: 1, end: 3 }]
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
