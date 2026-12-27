//! Antigravity. Its text field stands between two rules that go across the
//! whole screen, `> ` in front of its first row, on the main screen and on one
//! of its own alike. Below are its menus and pickers, then what goes on in the
//! background, and last a row with the mode, a hint and the model. What it
//! asks takes the place of all this: a title, a rule below it, the question.

use mphant_protocol::{AgentField, Typing};
use mphant_term::CursorShape;
use unicode_width::UnicodeWidthStr;

use super::{Field, Look, mode, rule, words, written};
use crate::agents::is_level;

/// Whether `row` is a rule across all of the screen. Those above a prompt that
/// was sent are shorter, but in a narrow terminal not by much.
fn across(look: &Look, row: usize) -> bool {
    let row = look.row(row);
    rule(row) && row.width() == look.cols
}

/// Whether the text field may begin in `row`.
fn begins(row: &str) -> bool {
    row == ">" || row.starts_with("> ") || row.starts_with('!')
}

/// `⣽ Generating...`
fn works(row: &str) -> Option<&str> {
    let rest = row.strip_prefix(|c: char| ('\u{2801}'..='\u{28ff}').contains(&c))?;
    rest.strip_prefix(' ').map(str::trim)
}

/// What the last row says at its right: `plan · Gemini 4 Neon · high`, and how
/// many tasks go on. The user may have a program of their own write that row.
#[derive(Default)]
struct Says<'a> {
    model: Option<&'a str>,
    effort: Option<&'a str>,
    mode: Option<&'a str>,
}

fn says(row: &str) -> Says<'_> {
    const MODES: &[&str] = &["accept-edits", "auto", "plan"];
    let mut parts = row.rsplit("  ").next().unwrap_or_default().split(" · ");
    let Some(first) = parts.next().map(str::trim) else {
        return Says::default();
    };
    let mode = Some(first).filter(|first| MODES.contains(first));
    let Some(model) = mode.map_or(Some(first), |_| parts.next()) else {
        return Says::default();
    };
    let effort = parts.next().filter(|word| is_level(word));
    // Without an effort nothing tells a model from anything else, but that it
    // stands far to the right.
    let far = || row.starts_with("  ") || row.contains("   ");
    Says {
        model: Some(model).filter(|model| !model.is_empty() && (effort.is_some() || far())),
        effort,
        mode,
    }
}

pub(super) fn read(look: &Look) -> Field {
    let Some(end) = look.end() else {
        return Field::unknown();
    };
    let cursor = look.cursor;
    let rules = || (0..=end).rev().filter(|&row| across(look, row));
    // The nearest one above the cursor, wherever that was left.
    if cursor.visible
        && let Some(upper) = rules().find(|&row| row < cursor.row)
        && begins(look.row(upper + 1))
        && let Some(lower) = (cursor.row + 1..=end).find(|&row| across(look, row))
    {
        return field(look, upper, lower, end);
    }
    if let Some(last) = rules().next() {
        let title = last.checked_sub(1).map_or("", |row| look.row(row));
        if title.starts_with(|c: char| c.is_alphabetic()) {
            return Field::dialog(last - 1, end);
        }
        // A picker, below the text field.
        let upper = rules().nth(1).filter(|&row| begins(look.row(row + 1)));
        if upper.is_some() && !cursor.visible && last < end {
            return Field::dialog(last + 1, end);
        }
    }
    // What it asks before it starts, its help and its changes have the screen
    // for themselves. So has a list, where that leaves no room for the field:
    // the rule below it may still be there.
    let last = &look.rows[end.saturating_sub(HINTS)..=end];
    if !cursor.visible && last.iter().any(|row| names_keys(row)) {
        let first = || look.rows.iter().position(|row| !row.is_empty());
        let top = rules().next().map(|rule| rule + 1).or_else(first);
        return Field::dialog(top.unwrap_or(0), end);
    }
    Field::unknown()
}

/// How far above the last row the keys may begin that work in a list.
const HINTS: usize = 5;

/// Whether `row` says which keys work in what has the place of the text field.
fn names_keys(row: &str) -> bool {
    let says = ["↑/↓ Navigate", "esc dismiss"];
    row.starts_with("Keyboard:") || says.iter().any(|keys| row.contains(keys))
}

fn field(look: &Look, upper: usize, lower: usize, end: usize) -> Field {
    let below = || (lower + 1..=end).map(|row| look.row(row));
    let named = below().find_map(|row| {
        let (name, _) = row.strip_prefix("-- ")?.split_once(" --")?;
        mode(name)
    });
    // Normal mode has no name. The user's own row may leave out the others,
    // too, but the cursor has a shape of its own in each.
    let typing = match (named, look.cursor.shape) {
        (Some(typing), _) => typing,
        (None, CursorShape::Block) => Typing::Normal,
        (None, CursorShape::Bar) => Typing::Insert,
        _ => Typing::Plain,
    };
    let open = below().any(|row| row.contains("↑/↓ Navigate"));
    let shell = look.row(upper + 1).starts_with('!');
    // A word needs room for the blank behind it, too.
    let text = written(look, upper + 1, lower - 1, 2, look.cols.saturating_sub(2));
    let says = if end > lower {
        says(look.row(end))
    } else {
        Says::default()
    };
    // `─── ctx 3% ──`, where the user wants to see it.
    let full = look.row(lower).trim_matches('─').trim();
    let about = [says.model, says.effort, says.mode, Some(full)];
    let about = about.into_iter().flatten().filter(|part| !part.is_empty());
    let does = (upper.saturating_sub(10)..upper)
        .rev()
        .find_map(|row| works(look.row(row)));
    Field {
        agent: Some(AgentField {
            text: if shell { format!("!{text}") } else { text },
            about: about.map(str::to_owned).collect(),
            activity: does.map(|does| words(does).to_owned()),
        }),
        effort: says.effort.map(str::to_owned),
        ..Field::new(typing, upper, end, open)
    }
}

/// Whether the dialog that `field` is asks something. The user's own lists have
/// no title above a rule: they stand below the text field, or say which keys
/// they take behind a word of their own.
pub(crate) fn asks(look: &Look, field: &Field) -> bool {
    const KEYS: &[&str] = &["enter Confirm", "enter Toggle", "enter Select"];
    let Some(area) = field.area.filter(|area| area.dialog) else {
        return false;
    };
    let (top, end) = (usize::from(area.top), usize::from(area.bottom));
    let rows = &look.rows[top..=end];
    if rows.get(1).is_some_and(|row| rule(row)) {
        return true;
    }
    let lists =
        top > 1 && across(look, top - 1) || rows.iter().any(|row| row.starts_with("Keyboard:"));
    let keys = |row: &String| row.starts_with("  ") && KEYS.iter().any(|k| row.contains(k));
    // What it asks before it starts has a screen of its own. On a low one the
    // title is cut off, and only the turn that waits tells.
    !lists
        && (look.alternate && rows.iter().any(keys) || look.row(end).starts_with("esc to cancel"))
}

/// Where in a menu's row a command's name begins, if one does.
pub(super) fn command(row: &str) -> Option<usize> {
    let rest = row.strip_prefix("> ").or(row.strip_prefix("  "))?;
    rest.starts_with('/').then_some(2)
}
