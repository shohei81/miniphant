//! The model and the effort an agent uses, and what its harness's list calls
//! them. The sources of that each have words of their own: a screen says
//! `Opus 5.6 with high effort`, a transcript `claude-opus-5-6`, and the list
//! `opus`.

use std::collections::HashMap;

use mphant_protocol::{AgentModel, Harness};
use serde::{Deserialize, Serialize};

/// A model and an effort, as far as a source tells them. An empty effort says
/// that none is chosen.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Uses {
    pub model: Option<String>,
    pub effort: Option<String>,
}

/// What a harness lists, with the other names it has for its models.
#[derive(Clone, Copy)]
pub(crate) struct Listed<'a> {
    pub harness: &'a Harness,
    /// A name, and the [`AgentModel::id`] it stands for.
    pub names: &'a [(String, String)],
    /// How many tokens a model takes, by its [`AgentModel::id`] or, where the
    /// list has it not, the harness's own name for it.
    pub windows: &'a HashMap<String, u64>,
}

/// How many tokens a model takes whose name says so: `claude-opus-4-6[1m]`.
pub(crate) fn tagged_window(model: &str) -> Option<u64> {
    model.ends_with("[1m]").then_some(1_000_000)
}

/// The words the harnesses have for an effort, also for none.
const LEVELS: &[&str] = &[
    "off",
    "auto",
    "minimal",
    "low",
    "medium",
    "high",
    "xhigh",
    "max",
    "ultra",
    "persistent",
];

/// The effort one of `words` names.
fn level(words: &str) -> Option<String> {
    words
        .split(|c: char| !c.is_ascii_alphanumeric())
        .find_map(|word| {
            Some(match word {
                "default" => "",
                // omp's status line is short of room.
                "med" => "medium",
                "min" => "minimal",
                "xhi" => "xhigh",
                word => LEVELS.iter().find(|level| **level == word)?,
            })
        })
        .map(str::to_owned)
}

/// Whether `word` names an effort.
pub(crate) fn is_level(word: &str) -> bool {
    word == "none" || LEVELS.contains(&word)
}

/// `Gemini 4 Neon (High)` as the name of the model and its effort. None for a
/// name with something else in brackets, or nothing.
pub(crate) fn with_effort(title: &str) -> Option<(&str, &'static str)> {
    let (model, word) = title.strip_suffix(')')?.rsplit_once(" (")?;
    let mut levels = LEVELS.iter();
    let level = levels.find(|level| word.eq_ignore_ascii_case(level))?;
    Some((model, level))
}

/// What follows `name` in `said`, which begins with it.
fn after<'a>(said: &'a str, name: &str) -> Option<&'a str> {
    let begins = said.get(..name.len())?.eq_ignore_ascii_case(name);
    let rest = &said[name.len()..];
    (begins && !name.is_empty() && (rest.is_empty() || rest.starts_with(' '))).then_some(rest)
}

/// Whether `words` begin with the provider `id`, however that is written:
/// `OpenCode Zen` is `opencode`.
fn provider(words: &str, id: &str) -> bool {
    let plain = |text: &str| -> String {
        let letters = text.chars().filter(char::is_ascii_alphanumeric);
        letters.map(|c| c.to_ascii_lowercase()).collect()
    };
    let id = plain(id);
    !id.is_empty() && plain(words).starts_with(&id)
}

impl<'a> Listed<'a> {
    pub fn model(&self, id: &str) -> Option<&'a AgentModel> {
        self.harness.models.iter().find(|model| model.id == id)
    }

    /// How many tokens the model takes that [`Self::told`] calls `model`.
    pub fn window(&self, model: &str) -> Option<u64> {
        self.windows.get(model).copied()
    }

    /// The models `said` may begin with the name of, and what follows that.
    /// The longest name counts: `Thinker Mini` is no `Thinker`.
    fn named<'s>(&self, said: &'s str) -> (Vec<&'a AgentModel>, &'s str) {
        let own = self.harness.models.iter();
        let own = own.flat_map(|model| [(&model.id, model), (&model.title, model)]);
        let other = self.names.iter();
        let other = other.filter_map(|(name, id)| Some((name, self.model(id)?)));
        let mut found: Vec<&AgentModel> = Vec::new();
        let mut rest = said;
        for (name, model) in own.chain(other) {
            let Some(left) = after(said, name) else {
                continue;
            };
            if left.len() < rest.len() {
                found.clear();
                rest = left;
            }
            if left.len() == rest.len() && !found.iter().any(|known| known.id == model.id) {
                found.push(model);
            }
        }
        (found, rest)
    }

    /// Whether a model is called `title` that is not of the provider in
    /// `words`, or it cannot be told.
    pub fn is_ambiguous(&self, id: &str, title: &str, words: &str) -> bool {
        let same: Vec<_> = (self.harness.models.iter())
            .filter(|model| model.title == title)
            .collect();
        let of = |model: &&&AgentModel| {
            let detail = model.detail.as_deref();
            detail.is_some_and(|detail| provider(words, detail))
        };
        let mut fits = same.iter().filter(of);
        same.len() > 1 && !(fits.next().is_some_and(|m| m.id == id) && fits.next().is_none())
    }

    /// What the words of a source mean. Several providers may have a model of
    /// one name: then the one that is `likely` is meant, or only the name is
    /// known. A model that is not listed is known where there is no list.
    pub fn heard(&self, said: &Uses, likely: &[Option<&str>]) -> Uses {
        let Some(words) = said.model.as_deref() else {
            return said.clone();
        };
        let (mut found, rest) = self.named(words);
        let name = words[..words.len() - rest.len()].trim();
        if found.len() > 1 {
            let of = |model: &&AgentModel| {
                let detail = model.detail.as_deref();
                detail.is_some_and(|detail| provider(rest, detail))
            };
            if found.iter().filter(|model| of(model)).count() == 1 {
                found.retain(of);
            }
        }
        let likely = || {
            let mut likely = likely.iter().flatten();
            likely.find_map(|id| found.iter().find(|model| model.id == **id))
        };
        let (model, rest) = match found[..] {
            [] if self.harness.models.is_empty() => {
                let end = words.split(' ').take_while(|word| level(word).is_none());
                let end = end.map(|word| word.len() + 1).sum::<usize>();
                let (name, rest) = words.split_at(end.saturating_sub(1).min(words.len()));
                (Some(name.to_owned()).filter(|name| !name.is_empty()), rest)
            }
            [] => (None, ""),
            [model] => (Some(model.id.clone()), rest),
            _ => {
                let id = likely().map_or(name, |model| &model.id);
                (Some(id.to_owned()), rest)
            }
        };
        Uses {
            model,
            effort: said.effort.as_deref().map_or_else(
                || level(rest),
                |said| Some(level(said).unwrap_or_else(|| said.to_owned())),
            ),
        }
    }

    /// What a device is told of an agent that uses `model` with `effort`, in
    /// a source's words; what is not known is what the harness begins with.
    pub fn told(&self, model: Option<&str>, effort: Option<&str>) -> Uses {
        let default = self.harness.default_model.as_deref();
        let Some(said) = model.or(default) else {
            return Uses::default();
        };
        let (found, _) = self.named(said);
        let effort = effort.filter(|effort| !effort.is_empty());
        let model = match found[..] {
            [model] => model,
            _ => {
                return Uses {
                    model: Some(said.to_owned()),
                    effort: effort.map(str::to_owned),
                };
            }
        };
        // omp's and pi's count for whatever model they use.
        let usual = self.harness.default_effort.as_deref();
        let usual = usual
            .filter(|_| {
                default == Some(model.id.as_str()) || matches!(&*self.harness.name, "omp" | "pi")
            })
            .filter(|usual| model.efforts.iter().any(|known| known == usual))
            .or(model.default_effort.as_deref());
        Uses {
            model: Some(model.id.clone()),
            effort: (effort.or(usual))
                .filter(|effort| model.efforts.iter().any(|known| known == effort))
                .map(str::to_owned),
        }
    }
}

/// The model and effort the command line of `harness` names.
pub(super) fn given(harness: &str, args: &[String]) -> Uses {
    let mut uses = Uses::default();
    let mut args = args.iter().map(String::as_str);
    while let Some(arg) = args.next() {
        let (flag, joined) = match arg.split_once('=') {
            Some((flag, value)) if flag.starts_with("--") => (flag, Some(value)),
            _ => (arg, None),
        };
        let mut value = || joined.or_else(|| args.next()).map(str::to_owned);
        match (harness, flag) {
            ("claude" | "omp" | "pi" | "codex" | "grok" | "agy", "--model")
            | ("codex" | "grok", "-m") => {
                uses.model = value();
            }
            ("claude" | "grok" | "agy", "--effort") | ("omp" | "pi", "--thinking") => {
                uses.effort = value();
            }
            ("codex", "-c" | "--config") => {
                let set = value().unwrap_or_default();
                let set = set.split_once('=').unwrap_or_default();
                let value = Some(set.1.trim_matches('"').to_owned());
                match set.0 {
                    "model" => uses.model = value,
                    "model_reasoning_effort" => uses.effort = value,
                    _ => {}
                }
            }
            _ => {}
        }
    }
    uses
}

#[cfg(test)]
mod tests {
    use mphant_protocol::AgentAccount;

    use super::*;

    fn uses(model: &str, effort: &str) -> Uses {
        Uses {
            model: Some(model.to_owned()),
            effort: Some(effort.to_owned()),
        }
    }

    fn harness(name: &str, models: &[(&str, &str, &str, &[&str])]) -> Harness {
        let models = models
            .iter()
            .map(|(id, title, detail, efforts)| AgentModel {
                id: (*id).to_owned(),
                title: (*title).to_owned(),
                detail: Some((*detail).to_owned()),
                efforts: efforts.iter().map(|effort| (*effort).to_owned()).collect(),
                default_effort: None,
            });
        Harness {
            name: name.to_owned(),
            title: name.to_owned(),
            installed: true,
            version: None,
            account: AgentAccount::Unknown,
            models: models.collect(),
            default_model: None,
            default_effort: None,
            detail: None,
            why: None,
            steps: Vec::new(),
            resumes: false,
            switches: true,
        }
    }

    const SOME: &[&str] = &["low", "medium", "high"];

    #[test]
    fn what_a_screen_calls_a_model_is_found_in_the_list() {
        let harness = harness(
            "any",
            &[
                ("opus", "Opus", "", SOME),
                ("gpt-6-sol", "GPT-6-Sol", "", SOME),
                ("a/thinker", "Thinker", "a", SOME),
                ("a/mini", "Thinker Mini", "a", SOME),
                ("opencode/thinker", "Thinker", "opencode", SOME),
            ],
        );
        let names = [("opus 5.6".to_owned(), "opus".to_owned())];
        let listed = Listed {
            harness: &harness,
            names: &names,
            windows: &HashMap::new(),
        };
        let heard = |said: &str, likely: Option<&str>| {
            let said = Uses {
                model: Some(said.to_owned()),
                effort: None,
            };
            let heard = listed.heard(&said, &[likely]);
            (heard.model.unwrap_or_default(), heard.effort)
        };
        for (said, model, effort) in [
            ("Opus 5.6 with high effort", "opus", Some("high")),
            ("GPT-6-Sol medium fast", "gpt-6-sol", Some("medium")),
            ("GPT-6-Sol default", "gpt-6-sol", Some("")),
            ("Thinker Mini (low)", "a/mini", Some("low")),
            ("Thinker Mini med", "a/mini", Some("medium")),
            ("Thinker Mini xhi", "a/mini", Some("xhigh")),
            ("Thinker OpenCode Zen", "opencode/thinker", None),
            // Cut off in a narrow terminal, or not on the list.
            ("Think", "", None),
            ("GPT-6-Solar", "", None),
            // Of whom, nobody says.
            ("Thinker high", "Thinker", Some("high")),
        ] {
            let effort = effort.map(str::to_owned);
            assert_eq!(heard(said, None), (model.to_owned(), effort), "{said}");
        }
        assert_eq!(heard("Thinker", Some("a/thinker")).0, "a/thinker");
        assert!(listed.is_ambiguous("a/thinker", "Thinker", "Free"));
        assert!(!listed.is_ambiguous("opencode/thinker", "Thinker", "OpenCode Zen"));
        assert!(!listed.is_ambiguous("a/mini", "Thinker Mini", ""));
    }

    #[test]
    fn without_a_list_an_agent_has_its_own_name_for_a_model() {
        let harness = harness("codex", &[]);
        let listed = Listed {
            harness: &harness,
            names: &[],
            windows: &HashMap::new(),
        };
        let said = Uses {
            model: Some("My Own high fast".to_owned()),
            effort: None,
        };
        assert_eq!(listed.heard(&said, &[]), uses("My Own", "high"));
        assert_eq!(
            listed.told(Some("My Own"), Some("high")),
            uses("My Own", "high")
        );
        assert_eq!(listed.told(None, None), Uses::default());
    }

    #[test]
    fn what_is_not_known_is_what_the_harness_begins_with() {
        let mut harness = harness("codex", &[("a", "A", "", SOME), ("b", "B", "", SOME)]);
        harness.default_model = Some("a".to_owned());
        harness.default_effort = Some("high".to_owned());
        harness.models[1].default_effort = Some("low".to_owned());
        let listed = Listed {
            harness: &harness,
            names: &[],
            windows: &HashMap::new(),
        };
        assert_eq!(listed.told(None, None), uses("a", "high"));
        assert_eq!(listed.told(Some("b"), None), uses("b", "low"));
        assert_eq!(listed.told(Some("b"), Some("")), uses("b", "low"));
        // `off` is no effort to choose.
        assert_eq!(listed.told(Some("b"), Some("off")).effort, None);
        assert_eq!(
            listed.told(Some("other"), Some("high")),
            uses("other", "high")
        );
    }

    #[test]
    fn an_effort_in_brackets_is_no_part_of_a_models_name() {
        let apart = [
            ("Some Model (High)", Some(("Some Model", "high"))),
            ("Some Model (XHigh)", Some(("Some Model", "xhigh"))),
            ("Some Model (Thinking)", None),
            ("Some Model", None),
        ];
        for (title, parts) in apart {
            assert_eq!(with_effort(title), parts, "{title}");
        }
    }

    #[test]
    fn a_command_line_names_model_and_effort() {
        for (harness, line, model, effort) in [
            (
                "claude",
                "claude --model opus --effort high",
                "opus",
                "high",
            ),
            ("claude", "claude --effort=low --model=opus", "opus", "low"),
            ("omp", "omp --thinking low --model a/b", "a/b", "low"),
            ("pi", "pi --model a/b --thinking low", "a/b", "low"),
            ("agy", "agy --model=a --effort low -c", "a", "low"),
            (
                "codex",
                "codex -m gpt-6-sol -c model_reasoning_effort=high -c tui.vim_mode_default=true",
                "gpt-6-sol",
                "high",
            ),
        ] {
            let args: Vec<String> = line.split(' ').map(str::to_owned).collect();
            assert_eq!(given(harness, &args), uses(model, effort), "{line}");
        }
    }
}
