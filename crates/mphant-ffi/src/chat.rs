//! The steps of a conversation, as the apps show them: which are folded is
//! `mphant_client::steps`' rule, the words and icons are the desk's.

use mphant_client::steps;
use mphant_protocol::{ChatMessage, StepKind};

use crate::session::ChatRole;

/// What [`chat_blocks`] needs of one message of a conversation.
#[derive(uniffi::Record, Debug, Clone, Copy)]
pub struct StepLine {
    pub role: ChatRole,
    pub done: bool,
    pub failed: bool,
    pub at: i64,
}

/// One thing in a conversation's column; indices are into the messages.
#[derive(uniffi::Enum, Debug, Clone, PartialEq, Eq)]
pub enum ChatBlock {
    /// One message as it is.
    Message { index: u32 },
    /// Steps `start..end`, one per line: they run, wait for an answer, or are
    /// the latest of a turn that still runs. A spinner leads one that runs.
    Steps { start: u32, end: u32 },
    /// Steps `start..end`, which are done, folded into the line
    /// [`steps_summary`] writes, which opens to them.
    Folded {
        start: u32,
        end: u32,
        failed: bool,
        seconds: u64,
    },
}

/// Puts a conversation's messages, as `lines`, into the blocks it shows.
/// `running` says whether its last turn still runs.
#[uniffi::export]
pub fn chat_blocks(lines: Vec<StepLine>, running: bool) -> Vec<ChatBlock> {
    let lines: Vec<steps::Line> = lines
        .iter()
        .map(|line| steps::Line {
            role: line.role,
            done: line.done,
            failed: line.failed,
            at: line.at,
        })
        .collect();
    let index = |i: usize| u32::try_from(i).unwrap_or(u32::MAX);
    steps::blocks(&lines, running)
        .into_iter()
        .map(|block| match block {
            steps::Block::Message(i) => ChatBlock::Message { index: index(i) },
            steps::Block::Steps { start, end } => ChatBlock::Steps {
                start: index(start),
                end: index(end),
            },
            steps::Block::Folded {
                start,
                end,
                failed,
                seconds,
            } => ChatBlock::Folded {
                start: index(start),
                end: index(end),
                failed,
                seconds,
            },
        })
        .collect()
}

/// What fits one line of a phone at the size steps are told in.
const PHONE_COLUMNS: usize = 50;

/// The line that stands for a folded turn's steps, `steps` its messages:
/// `Read 2 files, ran 3 commands · 18 s`, in English or Japanese, or how many
/// there were when a phone has no room for the words. Without `took_ms`, as
/// while the turn runs, it says no time.
#[uniffi::export]
pub fn steps_summary(steps: Vec<ChatMessage>, took_ms: Option<u64>, japanese: bool) -> String {
    let steps: Vec<mphant_desk::Step> = steps
        .into_iter()
        .map(|message| {
            let step = message.step.unwrap_or_default();
            mphant_desk::Step {
                seq: message.seq,
                kind: desk_kind(step.kind),
                title: step.title,
                target: step.target,
                added: step.added,
                removed: step.removed,
                took_ms: step.took_ms,
                failed: message.failed,
                running: !message.done,
                subagents: step.subagents,
            }
        })
        .collect();
    mphant_desk::steps::summary_within(PHONE_COLUMNS, &steps, took_ms, japanese)
}

/// `0.4 s`, `18 s`, `4 min 8 s`, in English or Japanese.
#[uniffi::export]
pub fn duration_text(ms: u64, japanese: bool) -> String {
    mphant_desk::steps::duration(ms, japanese)
}

/// How many lines of a step's input, its first ones, and of its output, its
/// last ones, show before the user asks for all.
#[uniffi::export]
pub fn step_lines() -> u32 {
    mphant_desk::steps::STEP_LINES
}

/// The icon for what an agent did, by its name in `design/icons`.
#[uniffi::export]
pub fn step_icon(kind: StepKind) -> String {
    mphant_desk::icon::step(desk_kind(kind)).to_owned()
}

/// The mark of a harness, or of a shell without one.
#[uniffi::export]
pub fn agent_icon(harness: Option<String>) -> String {
    mphant_desk::icon::agent(harness.as_deref())
}

/// The icon for a file, by its name.
#[uniffi::export]
pub fn file_icon(path: String) -> String {
    mphant_desk::icon::file(&path).to_owned()
}

fn desk_kind(kind: StepKind) -> mphant_desk::StepKind {
    use mphant_desk::StepKind as D;
    match kind {
        StepKind::Run => D::Run,
        StepKind::Read => D::Read,
        StepKind::Edit => D::Edit,
        StepKind::Search => D::Search,
        StepKind::Web => D::Web,
        StepKind::Agent => D::Agent,
        StepKind::Plan => D::Plan,
        StepKind::Ask => D::Ask,
        StepKind::Compact => D::Compact,
        StepKind::Tool => D::Tool,
    }
}

#[cfg(test)]
mod tests {
    use mphant_protocol::Step;

    use super::*;

    #[test]
    fn a_folded_turn_is_told_from_its_messages() {
        let step = |kind, target: &str, failed| ChatMessage {
            seq: 1,
            at: 0,
            role: ChatRole::Action,
            text: String::new(),
            done: true,
            failed,
            step: Some(Step {
                kind,
                target: Some(target.into()),
                ..Step::default()
            }),
            files: Vec::new(),
        };
        let steps = vec![
            step(StepKind::Read, "a.rs", false),
            step(StepKind::Run, "cargo test", true),
        ];
        assert_eq!(
            steps_summary(steps.clone(), Some(18_000), false),
            "Read 1 file, ran 1 command, 1 failed · 18 s"
        );
        assert!(!steps_summary(steps, None, false).contains('·'));
    }
}
