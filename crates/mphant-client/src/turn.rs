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

/// A harness's choices: what it calls each, and how to show it.
pub type Table = &'static [(&'static str, &'static str)];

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

/// The models and the effort levels the next turn of a session running
/// `harness` can be set to. Empty when the harness picks them only in its
/// own terminal.
pub fn table(harness: &str) -> (Table, Table) {
    match harness {
        "claude" => (CLAUDE_MODELS, CLAUDE_EFFORTS),
        "omp" => (&[], OMP_EFFORTS),
        _ => (&[], &[]),
    }
}

fn listed(table: Table, value: &str) -> bool {
    table.iter().any(|(listed, _)| *listed == value)
}

/// The prompt that sets the model of a session running `harness`, when
/// `model` is one of its models in [`table`].
pub fn model_command(harness: &str, model: &str) -> Option<String> {
    listed(table(harness).0, model).then(|| format!("/model {model}"))
}

/// The prompt that sets the effort of a session running `harness`, when
/// `effort` is one of its effort levels in [`table`].
pub fn effort_command(harness: &str, effort: &str) -> Option<String> {
    listed(table(harness).1, effort).then(|| format!("/effort {effort}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_code_changes_model_and_effort_by_slash_command() {
        assert!(table("claude").0.iter().any(|(m, _)| *m == "sonnet"));
        assert_eq!(
            model_command("claude", "sonnet").as_deref(),
            Some("/model sonnet")
        );
        assert_eq!(
            effort_command("claude", "high").as_deref(),
            Some("/effort high")
        );
    }

    #[test]
    fn omp_changes_only_its_effort_from_a_list() {
        assert!(table("omp").0.is_empty());
        assert_eq!(
            effort_command("omp", "minimal").as_deref(),
            Some("/effort minimal")
        );
        assert_eq!(model_command("omp", "sonnet"), None);
    }

    #[test]
    fn harnesses_with_only_a_picker_are_offered_nothing() {
        for harness in ["codex", "opencode", "agent"] {
            assert_eq!(table(harness), (&[][..], &[][..]));
            assert_eq!(effort_command(harness, "high"), None);
        }
    }

    #[test]
    fn only_a_listed_choice_becomes_a_prompt() {
        // Whatever else reaches the harness as a prompt of its own.
        assert_eq!(model_command("claude", "sonnet\n/exit"), None);
        assert_eq!(effort_command("claude", "minimal"), None);
    }
}
