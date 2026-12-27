//! How full an agent's context is. The hub reads it from the agent's transcript
//! ([`mphant_protocol::Session::context`]), and the agent's screen may say it as
//! well, in words that every harness chooses for itself. Every app shows it once,
//! by this rule.

use mphant_protocol::ContextUse;

/// What there is to show of [`mphant_protocol::AgentField::about`] beside
/// `context`. Where that has a percentage, what the screen says of the same is
/// left out; else the screen knows more, and all of it stays.
pub fn about(about: Vec<String>, context: Option<&ContextUse>) -> Vec<String> {
    match context.and_then(ContextUse::percent) {
        Some(_) => rest(about),
        None => about,
    }
}

/// The same without what says how full the context is.
pub fn rest(mut about: Vec<String>) -> Vec<String> {
    about.retain(|part| !says_how_full(part));
    about
}

/// `5.7%`, `ctx 3%`, `42% context left`, `84k / 200k`.
fn says_how_full(part: &str) -> bool {
    let part = part.trim();
    if let Some((used, window)) = part.split_once('/') {
        return is_count(used.trim_end()) && is_count(window.trim_start());
    }
    let named = || {
        let part = part.to_ascii_lowercase();
        part.contains("context") || part.contains("ctx")
    };
    part.contains('%') && (part.strip_suffix('%').is_some_and(is_number) || named())
}

/// `200k`, `1.2M`, `15`.
fn is_count(word: &str) -> bool {
    is_number(word.strip_suffix(['k', 'K', 'm', 'M']).unwrap_or(word))
}

fn is_number(word: &str) -> bool {
    word.starts_with(|c: char| c.is_ascii_digit())
        && word.chars().all(|c| c.is_ascii_digit() || c == '.')
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::Path;

    use mphant_protocol::AgentField;

    use super::*;

    fn filled(window: Option<u64>) -> ContextUse {
        ContextUse {
            tokens: 84_000,
            window,
            compact: None,
        }
    }

    fn beside(parts: &[&str], context: Option<&ContextUse>) -> Vec<String> {
        about(parts.iter().map(|&part| part.into()).collect(), context)
    }

    #[test]
    fn what_a_screen_says_of_the_context_is_left_out_where_the_session_says_it() {
        let known = filled(Some(200_000));
        for part in [
            "5%",
            "5.7%",
            "ctx 3%",
            "42% context left",
            "Context left until auto-compact: 8%",
            "84k/200k",
            "0 / 200k",
            "1.2M / 2M",
        ] {
            assert!(beside(&[part], Some(&known)).is_empty(), "{part}");
            // Nothing else tells it.
            assert_eq!(beside(&[part], None), [part]);
            assert_eq!(beside(&[part], Some(&filled(None))), [part]);
        }
        for part in [
            "Opus 5.6",
            "auto mode on",
            "openai/gpt-oss-120b",
            "gpt-6.2-sol high",
            "Thinker (1M context)",
            "3/4 done",
        ] {
            assert_eq!(beside(&[part], Some(&known)), [part]);
        }
    }

    #[test]
    fn the_model_and_the_mode_stay_of_every_recorded_screen() {
        let screens =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../mphantd/tests/fixtures/screens");
        let known = filled(Some(200_000));
        let (mut fewer, mut left) = (0, BTreeSet::new());
        for screen in fs::read_dir(screens).unwrap() {
            let text = fs::read_to_string(screen.unwrap().path()).unwrap();
            let holds = text.lines().find_map(|line| line.strip_prefix("holds "));
            let (_, field): (Option<String>, Option<AgentField>) =
                serde_json::from_str(holds.unwrap()).unwrap();
            let all = field.unwrap_or_default().about;
            let count = all.len();
            let rest = about(all, Some(&known));
            fewer += usize::from(rest.len() < count);
            left.insert(rest.join(" · "));
        }
        assert!(fewer > 50, "{fewer}");
        let left: Vec<&str> = left.iter().map(String::as_str).collect();
        assert_eq!(
            left,
            [
                "",
                "Build · Scripted Local",
                "Gemini 4 Neon · high",
                "Gemini 4 Neon · high · plan",
                "Scripted",
                "Scripted · auto-review",
                "auto mode on",
                "manual mode on",
                "plan mode on",
                "scripted",
                "scripted default",
                "thinker · low",
            ]
        );
    }
}
