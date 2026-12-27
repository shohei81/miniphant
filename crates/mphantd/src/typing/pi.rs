//! pi. Its text field is what stands between the last two rules that go
//! across the whole screen, on the main one and on one of its own alike. In
//! the upper one it says what it does, and how much of a long text is above.
//! A menu follows below, then the folder, and a row with how full the context
//! is and the model. What it asks and lists takes the place of the field, with
//! the same two rules around it.
//!
//! pi draws the cursor itself, but has the terminal's stand there too, hidden
//! unless the user wants to see that one instead.

use std::borrow::Cow;

use mphant_protocol::{AgentField, Typing};
use unicode_width::UnicodeWidthStr;

use super::{Field, Look, rule, words, written};
use crate::agents::Uses;

/// In front of the chosen row of a menu or a list.
const CHOSEN: &str = "→ ";

/// Whether `row` is a rule across all of the screen.
fn across(look: &Look, row: usize) -> bool {
    let row = look.row(row);
    rule(row) && row.width() == look.cols
}

/// The rules across the screen above the row `end`, the lowest first.
fn rules(look: &Look, end: usize) -> impl Iterator<Item = usize> + '_ {
    (0..end).rev().filter(|&row| across(look, row))
}

/// Without a field that has the keyboard the cursor stays where pi drew last:
/// at the end of a row, however little that shows.
fn is_left(look: &Look) -> bool {
    let cursor = look.cursor;
    cursor.col + 1 >= look.cols && look.row(cursor.row).width() + 1 < cursor.col
}

/// Whether the cursor stands in a dialog's own line to write in, which has
/// something below it. What is written in the text field has the cursor at its
/// end.
fn asks_line(look: &Look, lower: usize) -> bool {
    let at = look.cursor.row;
    let line = look.row(at);
    (line == ">" || line.starts_with("> "))
        && (at + 2 < lower && look.row(at + 1).is_empty()
            || look.row(at + 1).starts_with(['›', '→']))
}

/// The end of the conversation that pi was just told to go on with: what stands
/// above ` Resumed session`, which is the last it said above its text `field`.
pub(super) fn resumed<'a>(look: &'a Look, field: &Field) -> Option<&'a [String]> {
    let area = field.area.filter(|area| !area.dialog)?;
    let above = &look.rows[..area.top.into()];
    let last = above.iter().rposition(|row| !row.is_empty())?;
    let went_on = above[last].starts_with(" Resumed session");
    went_on.then_some(&above[..last])
}

/// What the upper rule says that pi does: `── ⠦ Working ─── ↑ 3 more ───`.
fn does(row: &str) -> Option<&str> {
    let inner = row.trim_matches('─').split('─').next()?.trim();
    let more = inner.starts_with('↑') && inner.ends_with(" more");
    (!inner.is_empty() && !more).then_some(inner)
}

/// That a command of the user's own runs, the last thing above the row `top`:
/// ` ⠋ Running... (escape to cancel)` and a rule below it.
fn runs(look: &Look, top: usize) -> Option<&str> {
    let last = (0..top).rev().find(|&row| !look.row(row).is_empty())?;
    let row = look.row(last.checked_sub(1)?).trim();
    let turns = row.starts_with(|c| ('\u{2801}'..='\u{28ff}').contains(&c));
    (across(look, last) && turns && row.ends_with(" to cancel)")).then_some(row)
}

/// What pi says that it does above its text field, or in the edge of that,
/// which is the row `top`.
fn activity(look: &Look, top: usize) -> Option<String> {
    let says = does(look.row(top)).or_else(|| runs(look, top))?;
    let what = match says.rsplit_once(" (") {
        Some((what, key)) if key.ends_with(" to cancel)") => what,
        _ => says,
    };
    // In a narrow window only the sign that turns is left.
    let what = words(what).trim_end_matches('.');
    Some(if what.is_empty() { "Working" } else { what }.to_owned())
}

/// What pi says of itself in its last rows.
#[derive(Debug, Default, PartialEq, Eq)]
struct Says {
    /// Where several providers can be used and there is room.
    provider: Option<String>,
    model: Option<String>,
    /// None for a model without a choice of it.
    effort: Option<String>,
    full: Option<String>,
}

/// `↑20 ↓10 0.7%/200k (auto)          (local) thinker • medium`
fn says(look: &Look, from: usize, end: usize) -> Says {
    let full = |row: &str| {
        let left = row.split("  ").next()?;
        let part = left.split(' ').find(|part| part.contains("%/"))?;
        Some(format!("{}%", part.split('%').next()?))
    };
    let knows = |row: &&str| {
        let left = row.split("  ").next().unwrap_or_default();
        left.contains("%/") || left.contains("?/")
    };
    let rows = (from..=end).rev().map(|row| look.row(row));
    let Some(row) = rows.clone().find(knows) else {
        return Says::default();
    };
    let mut says = Says {
        full: full(row),
        ..Says::default()
    };
    // With no more room than that between the two, the model may be cut off.
    let Some((_, model)) = row.split_once("   ") else {
        return says;
    };
    let mut model = model.trim_start();
    if let Some((provider, rest)) = model
        .strip_prefix('(')
        .and_then(|rest| rest.split_once(") "))
    {
        says.provider = Some(provider.to_owned());
        model = rest;
    }
    // Behind the arrow stands the model that one chose for this answer.
    let mut parts = model.split(" → ").next().unwrap_or(model).split(" • ");
    says.model = parts.next().map(str::to_owned);
    says.effort = parts
        .next()
        .map(|effort| effort.trim_start_matches("thinking ").to_owned());
    says
}

/// The model and the effort in pi's words, none where it does not say.
pub(super) fn uses(look: &Look) -> Uses {
    let Some(end) = look.end() else {
        return Uses::default();
    };
    let Some(lower) = rules(look, end).next() else {
        return Uses::default();
    };
    let says = says(look, lower + 1, end);
    let Some(model) = says.model else {
        return Uses::default();
    };
    Uses {
        model: Some(match says.provider {
            Some(provider) => format!("{provider}/{model}"),
            None => model,
        }),
        effort: Some(says.effort.unwrap_or_default()),
    }
}

pub(super) fn read(look: &Look) -> Field {
    let Some(end) = look.end() else {
        return Field::unknown();
    };
    let mut rules = rules(look, end + 1);
    let at = look.cursor.row;
    let (lower, upper) = match (rules.next(), rules.next()) {
        (Some(lower), Some(upper)) => (lower, upper),
        // A low screen cuts a list off before its lower rule.
        (Some(upper), None) if at > upper => return Field::dialog(upper, end),
        _ => return Field::unknown(),
    };
    if is_left(look) || !(upper + 1..lower).contains(&at) || asks_line(look, lower) {
        // The field without the keyboard, which something else must have.
        if (upper + 1..lower).all(|row| look.row(row).is_empty()) {
            return Field::unknown();
        }
        return Field::dialog(begins(look, upper, rules), end);
    }

    let entry = |row: usize| {
        let row = look.row(row);
        let rest = row.trim_start_matches(' ');
        rest.starts_with(CHOSEN).then_some(row.len() - rest.len())
    };
    let menu = (lower + 1..=end).find_map(entry);
    // `editorPaddingX` leaves up to three blanks on both sides, also of the
    // menu.
    let indent = |row: usize| {
        let row = look.row(row);
        (!row.is_empty()).then(|| row.len() - row.trim_start_matches(' ').len())
    };
    let left = menu.unwrap_or_else(|| {
        let texts = (upper + 1..lower).filter_map(indent);
        texts.chain([look.cursor.col, 3]).min().unwrap_or(0)
    });
    // A word needs room for the blank behind it, too.
    let right = look.cols.saturating_sub(left.max(1) + 1);
    let text = written(look, upper + 1, lower - 1, left, right);
    let says = says(look, lower + 1, end);
    let about = says.model.into_iter().chain(says.effort).chain(says.full);
    Field {
        agent: Some(AgentField {
            text,
            about: about.collect(),
            activity: activity(look, upper),
        }),
        ..Field::new(Typing::Plain, upper, end, menu.is_some())
    }
}

/// The first row of the dialog whose last part begins with the rule `upper`,
/// with those `above` it, the lowest first. Where it has more parts, the
/// cursor is in one of these, perhaps under another one with the title.
fn begins(look: &Look, upper: usize, mut above: impl Iterator<Item = usize>) -> usize {
    let cursor = look.cursor.row;
    let mut top = upper;
    if !is_left(look)
        && cursor < upper
        && let Some(part) = above.find(|&rule| rule < cursor)
    {
        let blank = |row: usize| look.row(row).is_empty();
        let title = above.next().filter(|&rule| part - rule == 4);
        let title = title.filter(|&rule| blank(rule + 1) && blank(part - 1));
        top = title.unwrap_or(part);
    }
    // The one place where the title stands above the rule.
    let near = top.saturating_sub(5)..top;
    let title = near
        .into_iter()
        .find(|&row| look.row(row) == " Fork from Message");
    title.unwrap_or(top)
}

/// Where in a menu's row the name of a command begins: `→ model   Select a
/// model`. The last row counts them, `  (1/29)`, and those below are not
/// indented.
pub(super) fn command(row: &str) -> Option<usize> {
    let entry = row.trim_start_matches(' ');
    let name = entry.strip_prefix(CHOSEN).unwrap_or(entry);
    let named = name.starts_with(char::is_alphanumeric) && name.len() < row.len();
    named.then(|| row.len() - name.len())
}

/// What pi's menu shows of a command as its name and as the words about it:
/// it cuts a long name without a sign, and has what may follow the command in
/// front of the words, `<level> — Set thinking level`.
pub(super) fn entry<'a>(name: &'a str, detail: &'a str) -> (Cow<'a, str>, &'a str) {
    const MOST: usize = 30;
    let name = match name.width() {
        MOST.. => format!("{name}…").into(),
        _ => name.into(),
    };
    let after = detail
        .split_once(" — ")
        .filter(|(hint, _)| hint.starts_with('<'));
    (name, after.map_or(detail, |(_, words)| words))
}
