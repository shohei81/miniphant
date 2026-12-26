//! The model and effort an agent's screen says it uses.

use super::{Field, Look, pi, rule};
use crate::agents::Uses;

/// What the screen of the harness `agent` says of them now, in its words, and
/// what its banner says, which may be what it began with. The effort may stand
/// with the model: `GPT-6-Sol high fast`.
pub(crate) fn uses(agent: &str, look: &Look, field: &Field) -> (Uses, Uses) {
    let Some(says) = &field.agent else {
        return Default::default();
    };
    // How full the context is stands there too.
    let mut about = says.about.iter();
    let mut first = || {
        about
            .next()
            .filter(|part| !part.contains(['%', '/']))
            .cloned()
    };
    let now = match agent {
        "claude" => return claude(look, field),
        "codex" => Uses {
            model: first(),
            effort: None,
        },
        "omp" => Uses {
            model: first(),
            effort: field.effort.clone(),
        },
        "agy" => {
            let model = first();
            let effort = model.as_ref().map(|_| field.effort.clone());
            Uses {
                effort: effort.map(Option::unwrap_or_default),
                model,
            }
        }
        "pi" => pi::uses(look),
        // Neither says that no effort is chosen.
        "grok" => {
            let model = first();
            let none = model.as_ref().filter(|model| !model.contains('('));
            Uses {
                effort: none.map(|_| String::new()),
                model,
            }
        }
        // `Build · Thinker Local · high`
        "opencode" if says.about.len() > 1 => {
            first();
            let model = first();
            let effort = model.as_ref().map(|_| first().unwrap_or_default());
            Uses { model, effort }
        }
        _ => Uses::default(),
    };
    (now, Uses::default())
}

/// Claude Code says it for a moment above its text field when it changes,
/// right behind the command or, while it works, at the right. The effort
/// stands there for a while as `◐ medium · /effort`. Its banner, as long as
/// that is on show, has both.
fn claude(look: &Look, field: &Field) -> (Uses, Uses) {
    let mut uses = Uses::default();
    let mut began = Uses::default();
    let Some(area) = field.area else {
        return (uses, began);
    };
    let top = (usize::from(area.top)..=usize::from(area.bottom))
        .find(|&row| rule(look.row(row)))
        .unwrap_or(area.top.into());
    let effort = |row: &str| {
        let (said, _) = row.split_once(" · /effort")?;
        Some(said.split_whitespace().next_back()?.to_owned())
    };
    uses.effort =
        (usize::from(area.top)..=usize::from(area.bottom)).find_map(|row| effort(look.row(row)));
    for row in (top.saturating_sub(6)..top).rev().map(|row| look.row(row)) {
        // What stands above the command is older.
        if row.starts_with('❯') {
            break;
        }
        uses.effort = uses.effort.take().or_else(|| effort(row));
        let says = row.trim_start_matches([' ', '⎿', '\u{a0}']);
        if !row.starts_with(' ') {
            continue;
        }
        let model = says
            .strip_prefix("Set model to ")
            .or(says.strip_prefix("Kept model as "));
        if uses.model.is_none() {
            // `Opus 5.6 (default) and saved as your default for new sessions`
            let named = model.and_then(|said| said.split(" and saved as ").next());
            uses.model = named.map(|name| name.trim_end_matches(" (default)").to_owned());
        }
        let level = says.strip_prefix("Set effort level to ");
        if uses.effort.is_none() {
            uses.effort = level
                .and_then(|said| said.split([' ', ':']).next())
                .map(str::to_owned);
        }
    }
    let banner = (1..top).find(|&row| look.row(row - 1).contains("Claude Code v"));
    if let Some(row) = banner.map(|row| look.row(row))
        && let Some((said, _)) = super::words(row).split_once(" · ")
    {
        let (model, level) = said.split_once(" with ").unwrap_or((said, ""));
        began.model = Some(model.to_owned());
        began.effort = level.strip_suffix(" effort").map(str::to_owned);
    }
    (uses, began)
}

#[cfg(test)]
mod tests {
    use super::super::screens;
    use super::*;

    fn read(look: &Look, agent: &str) -> (String, String) {
        let field = super::super::read(agent, look, false);
        let (uses, began) = uses(agent, look, &field);
        (
            uses.model.or(began.model).unwrap_or("?".into()),
            uses.effort.or(began.effort).unwrap_or("?".into()),
        )
    }

    fn says(model: &str, effort: &str) -> (String, String) {
        (model.to_owned(), effort.to_owned())
    }

    #[test]
    fn each_screen_names_its_model() {
        for (name, model, effort) in [
            ("claude-insert", "Opus 5.6", "medium"),
            ("codex-insert", "scripted default", "?"),
            ("omp-insert", "Scripted", "?"),
            ("opencode-insert", "Scripted Local", ""),
            ("pi-full-plain", "scripted", ""),
            ("pi-thinker-plain", "thinker", "low"),
            ("agy-main-plan", "Gemini 4 Neon", "high"),
            ("agy-main-background", "Gemini 4 Neon", "high"),
            // The user has a program of their own write that row.
            ("agy-own-done", "?", "?"),
        ] {
            let look = screens::one(name);
            assert_eq!(
                read(&look, screens::agent(name)),
                says(model, effort),
                "{name}"
            );
        }
        let look = screens::one("grok-middle-menu");
        assert_eq!(read(&look, "grok"), says("Scripted", ""));
    }

    #[test]
    fn antigravity_names_a_model_far_to_the_right() {
        for (row, model, effort) in [
            (
                "? for shortcuts          Some Model (Thinking)",
                "Some Model (Thinking)",
                "",
            ),
            (
                "          accept-edits · Some Model · max",
                "Some Model",
                "max",
            ),
            ("? for shortcuts · Some Model", "?", "?"),
            ("esc to cancel", "?", "?"),
        ] {
            let mut look = screens::one("agy-main-plain");
            let end = look.end().unwrap();
            look.rows[end] = row.to_owned();
            assert_eq!(read(&look, "agy"), says(model, effort), "{row}");
        }
    }

    #[test]
    fn pi_names_the_provider_where_there_are_several_and_room_for_it() {
        let last = "0.0%/200k (auto)";
        for (row, model, effort) in [
            ("     (a) b/thinker • high", "a/b/thinker", "high"),
            ("     thinker • thinking off", "thinker", "off"),
            ("     (a) router • low → thinker • high", "a/router", "low"),
            // Perhaps cut off.
            ("  (a) think", "?", "?"),
            ("", "?", "?"),
        ] {
            let mut look = screens::one("pi-full-plain");
            *look.rows.last_mut().unwrap() = format!("{last}{row}");
            assert_eq!(read(&look, "pi"), says(model, effort), "{row}");
        }
    }

    #[test]
    fn omp_names_an_effort_in_each_of_its_sets_of_symbols() {
        for (name, model, shown, effort) in [
            ("omp-insert", "◒ Scripted", "⬢ Thinker · ◑ med", "med"),
            ("omp-insert", "◒ Scripted", "⬢ Thinker · ◕ xhigh", "xhigh"),
            ("omp-insert", "◒ Scripted", "⬢ Thinker · ∞", "persistent"),
            // What it chose itself for this turn is not what was chosen.
            ("omp-insert", "◒ Scripted", "⬢ Thinker · ⟳ low", "auto"),
            ("omp-insert", "◒ Scripted", "⟳ ◔ Thinker", "?"),
            (
                "omp-nerd-insert",
                "\u{ec19} Scripted",
                "\u{ec19} Thinker · \u{f0aa5} xhi",
                "xhi",
            ),
            (
                "omp-nerd-insert",
                "\u{ec19} Scripted",
                "\u{ec19} Thinker · \u{f06e4}",
                "persistent",
            ),
            (
                "omp-nerd-insert",
                "\u{ec19} Scripted",
                "\u{ec19} Thinker · \u{f074} low",
                "auto",
            ),
            (
                "omp-ascii-insert",
                "[M] Scripted",
                "[M] Thinker - [xhi]",
                "xhi",
            ),
            (
                "omp-ascii-insert",
                "[M] Scripted",
                "[M] Thinker - [persistent]",
                "persistent",
            ),
            (
                "omp-ascii-insert",
                "[M] Scripted",
                "[M] Thinker - [~] low",
                "auto",
            ),
            (
                "omp-ascii-insert",
                "[M] Scripted",
                "[M] Thinker - [ ] off",
                "off",
            ),
        ] {
            let mut look = screens::one(name);
            for row in &mut look.rows {
                *row = row.replace(model, shown);
            }
            assert_eq!(read(&look, "omp"), says("Thinker", effort), "{shown}");
        }
    }

    #[test]
    fn claude_code_says_what_was_chosen_above_its_field() {
        let mut look = screens::one("claude-insert");
        look.rows.splice(
            3..5,
            [
                "❯ /model sonnet",
                "  ⎿  Set model to Sonnet 5.6 and saved as your default for new sessions",
            ]
            .map(str::to_owned),
        );
        assert_eq!(read(&look, "claude").0, "Sonnet 5.6");
        // While it works.
        look.rows[3].clear();
        look.rows[4] = "               Set effort level to xhigh (saved as your default".to_owned();
        look.rows[8] = "  ? for shortcuts".to_owned();
        assert_eq!(read(&look, "claude"), says("Opus 5.6", "xhigh"));
        look.rows[4].clear();
        look.rows[1] = "▝▜██████▀  Opus 5.6 with low effort · API Usage Billing".to_owned();
        assert_eq!(read(&look, "claude"), says("Opus 5.6", "low"));
    }
}
