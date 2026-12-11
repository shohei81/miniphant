//! Changing the model and effort of a session's next turn, with the slash
//! commands its harness takes as a prompt.
//!
//! Per harness:
//! - Claude Code: `/model <alias or name>` and `/effort <level>` set both
//!   for the rest of the session.
//! - omp: `/effort <level>` sets the thinking level for the session. Its
//!   `/model <name>` takes any model omp knows, so there is no list to
//!   offer; typing `/model <name>` in the composer does it.
//! - Codex: `/model` opens a picker for model and reasoning effort in its
//!   terminal and takes no name, so the app offers neither.
//! - OpenCode: `/models` opens a picker in its terminal; likewise.
//! - Others herdr detects: nothing known, nothing offered.
//!
//! The provider and the harness are fixed for a running session: changing
//! either means a new session.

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

type Table = &'static [(&'static str, &'static str)];

const CLAUDE_MODELS: Table = &[
    ("default", "Default"),
    ("opus", "Opus"),
    ("sonnet", "Sonnet"),
    ("haiku", "Haiku"),
];
const CLAUDE_EFFORTS: Table = &[
    ("low", "Low"),
    ("medium", "Medium"),
    ("high", "High"),
    ("xhigh", "Extra high"),
    ("max", "Max"),
];
const OMP_EFFORTS: Table = &[
    ("off", "Off"),
    ("minimal", "Minimal"),
    ("low", "Low"),
    ("medium", "Medium"),
    ("high", "High"),
    ("xhigh", "Extra high"),
    ("max", "Max"),
    ("auto", "Auto"),
];

fn table(harness: &str) -> (Table, Table) {
    match harness {
        "claude" => (CLAUDE_MODELS, CLAUDE_EFFORTS),
        "omp" => (&[], OMP_EFFORTS),
        _ => (&[], &[]),
    }
}

fn listed(table: Table, value: &str) -> bool {
    table.iter().any(|(listed, _)| *listed == value)
}

/// What the next turn of a session running `harness` (its
/// [`crate::Session::agent`]) can be changed to.
#[uniffi::export]
pub fn turn_choices(harness: String) -> TurnChoices {
    let (models, efforts) = table(&harness);
    let choices = |table: Table| {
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
    listed(table(&harness).0, &model).then(|| format!("/model {model}"))
}

/// The prompt that sets the effort of a session running `harness`, when
/// `effort` is one of its [`TurnChoices::efforts`].
#[uniffi::export]
pub fn effort_command(harness: String, effort: String) -> Option<String> {
    listed(table(&harness).1, &effort).then(|| format!("/effort {effort}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_code_changes_model_and_effort_by_slash_command() {
        let choices = turn_choices("claude".into());
        assert!(choices.models.iter().any(|m| m.value == "sonnet"));
        assert_eq!(
            model_command("claude".into(), "sonnet".into()).as_deref(),
            Some("/model sonnet")
        );
        assert_eq!(
            effort_command("claude".into(), "high".into()).as_deref(),
            Some("/effort high")
        );
    }

    #[test]
    fn omp_changes_only_its_effort_from_a_list() {
        let choices = turn_choices("omp".into());
        assert!(choices.models.is_empty());
        assert_eq!(
            effort_command("omp".into(), "minimal".into()).as_deref(),
            Some("/effort minimal")
        );
        assert_eq!(model_command("omp".into(), "sonnet".into()), None);
    }

    #[test]
    fn harnesses_with_only_a_picker_are_offered_nothing() {
        for harness in ["codex", "opencode", "agent"] {
            assert_eq!(turn_choices(harness.into()), TurnChoices::default());
            assert_eq!(effort_command(harness.into(), "high".into()), None);
        }
    }

    #[test]
    fn only_a_listed_choice_becomes_a_prompt() {
        // Whatever else reaches the harness as a prompt of its own.
        assert_eq!(model_command("claude".into(), "sonnet\n/exit".into()), None);
        assert_eq!(effort_command("claude".into(), "minimal".into()), None);
    }
}
