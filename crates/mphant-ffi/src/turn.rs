//! A session's next turn and the steps of a conversation, as the apps
//! show them: the rules are in `mphant_client::turn` and
//! `mphant_client::steps`.

use mphant_client::{steps, turn};

/// The models and effort levels a session's next turn can be set to.
#[derive(uniffi::Record, Debug, Clone, PartialEq, Eq, Default)]
pub struct TurnChoices {
    /// Empty when the harness picks its model only in its own terminal.
    pub models: Vec<TurnChoice>,
    /// Empty when the harness has no effort the app can set.
    pub efforts: Vec<TurnChoice>,
}

/// A model or an effort level: what the harness calls it, and how to show it.
#[derive(uniffi::Record, Debug, Clone, PartialEq, Eq)]
pub struct TurnChoice {
    pub value: String,
    pub label: String,
}

/// What the next turn of a session running `harness` (its
/// [`crate::Session::agent`]) can be changed to.
#[uniffi::export]
pub fn turn_choices(harness: String) -> TurnChoices {
    let (models, efforts) = turn::table(&harness);
    let choices = |table: turn::Table| {
        table
            .iter()
            .map(|(value, label)| TurnChoice {
                value: (*value).to_owned(),
                label: (*label).to_owned(),
            })
            .collect()
    };
    TurnChoices {
        models: choices(models),
        efforts: choices(efforts),
    }
}

/// The prompt that sets the model of a session running `harness`, when
/// `model` is one of its [`TurnChoices::models`].
#[uniffi::export]
pub fn model_command(harness: String, model: String) -> Option<String> {
    turn::model_command(&harness, &model)
}

/// The prompt that sets the effort of a session running `harness`, when
/// `effort` is one of its [`TurnChoices::efforts`].
#[uniffi::export]
pub fn effort_command(harness: String, effort: String) -> Option<String> {
    turn::effort_command(&harness, &effort)
}

/// What [`chat_blocks`] needs of one message of a conversation.
#[derive(uniffi::Record, Debug, Clone, Copy)]
pub struct StepLine {
    /// The user or a routine said it: a turn starts.
    pub said: bool,
    /// Something the bot did (an `Action` that is not `engine_changed`).
    pub step: bool,
    pub done: bool,
    pub failed: bool,
    pub at: i64,
}

/// One thing in a conversation's column; indices are into the messages.
#[derive(uniffi::Enum, Debug, Clone, PartialEq, Eq)]
pub enum ChatBlock {
    /// One message as it is.
    Message { index: u32 },
    /// Steps `start..end`, one per line: their turn runs, or one of them
    /// runs or waits for an answer. A spinner leads the one that runs.
    Steps { start: u32, end: u32 },
    /// Steps `start..end` of a finished turn, folded into the line
    /// `summary` (`Worked · N steps · T`) that opens to them.
    Folded {
        start: u32,
        end: u32,
        failed: bool,
        summary: String,
    },
}

/// Puts a conversation's messages, as `lines`, into the blocks it shows.
/// `running` says whether its last turn still runs.
#[uniffi::export]
pub fn chat_blocks(lines: Vec<StepLine>, running: bool) -> Vec<ChatBlock> {
    let lines: Vec<steps::Line> = lines
        .iter()
        .map(|line| steps::Line {
            kind: match (line.said, line.step) {
                (true, _) => steps::LineKind::Said,
                (false, true) => steps::LineKind::Step,
                (false, false) => steps::LineKind::Other,
            },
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
                summary: steps::summary(end - start, failed, seconds),
            },
        })
        .collect()
}
