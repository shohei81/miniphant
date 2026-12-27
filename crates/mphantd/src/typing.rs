//! Who reads what is typed into an agent, and where, from its screen.
//!
//! Every harness draws its text field its own way; the rules here stand on
//! recorded screens (`tests/fixtures/screens`). A device takes keys away
//! from an agent in Normal mode, so that is only said when the screen shows
//! it: whatever these rules do not know reads as [`Typing::Plain`], and an
//! input area they cannot make out as none.

use mphant_protocol::{AgentCommand, AgentField, InputArea, Typing};
use mphant_term::{Color, Cursor, CursorShape, Run, Screen, Size};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

mod agy;
mod list;
mod omp;
mod pi;
mod uses;

pub(crate) use agy::{
    PAGE_ASKS as AGY_PAGE_ASKS, asks as agy_asks, banner as agy_banner, is_page as is_agy_page,
    rests as agy_rests,
};
pub(crate) use list::list;
pub(crate) use uses::uses;

/// A terminal's screen, as the rules look at it.
pub(crate) struct Look {
    /// The visible rows, without spaces at their ends.
    pub rows: Vec<String>,
    pub cols: usize,
    pub cursor: Cursor,
    pub alternate: bool,
    pub title: String,
    /// What stands at the cursor and behind it is drawn faintly, as agents
    /// draw a placeholder or a prompt they propose.
    pub faint: bool,
    /// The one of several words side by side that stands on another ground:
    /// the chosen one, where nothing else marks it.
    pub chosen: Option<String>,
    /// The one of a dialog's tabs that is open: `Database   Region   Submit`.
    pub tab: Option<String>,
}

impl Look {
    /// The screen of the harness `agent`, as its rules know it.
    pub fn of(agent: &str, screen: &Screen) -> Self {
        Self::at(screen).normal(agent)
    }

    /// Nothing is on it.
    pub fn is_bare(&self) -> bool {
        self.end().is_none()
    }

    fn normal(mut self, agent: &str) -> Self {
        if agent == "omp" {
            omp::normal(&mut self);
        }
        self
    }

    pub fn at(screen: &Screen) -> Self {
        let cursor = screen.cursor();
        let rows = screen.rows();
        let alternate = screen.alternate();
        // The rows that scrolled away count there.
        let line = |row: usize| screen.line(screen.total().saturating_sub(rows.len()) + row);
        let tab = (!cursor.visible)
            .then(|| rows.iter().rposition(|row| has_tabs(row)))
            .flatten()
            .and_then(|row| chosen(&line(row)));
        let chosen = (alternate && !cursor.visible)
            .then(|| rows.iter().rposition(|row| !row.is_empty()))
            .flatten()
            .and_then(|end| {
                (end.saturating_sub(3)..=end)
                    .rev()
                    .find_map(|row| chosen(&line(row)))
            });
        Self {
            tab,
            cols: screen.size().cols.into(),
            faint: faint(&line(cursor.row), cursor.col),
            title: screen.title().unwrap_or_default().to_owned(),
            rows,
            cursor,
            alternate,
            chosen,
        }
    }

    pub fn row(&self, at: usize) -> &str {
        self.rows.get(at).map_or("", String::as_str)
    }

    /// The last row that shows anything.
    pub fn end(&self) -> Option<usize> {
        self.rows.iter().rposition(|row| !row.is_empty())
    }

    /// The words of the rows `from` to `to`, which may go on from one to the next.
    fn words(&self, from: usize, to: usize) -> String {
        let rows = (from..=to).map(|row| self.row(row).trim());
        rows.collect::<Vec<_>>().join(" ")
    }

    /// The first of the rows around `at`, itself included, that `hold`
    /// without one between them that does not.
    fn first(&self, at: usize, hold: impl Fn(&str) -> bool) -> usize {
        (0..at)
            .rev()
            .take_while(|&row| hold(self.row(row)))
            .last()
            .unwrap_or(at)
    }
}

/// Whether what a row shows from `col` on is all drawn faintly.
fn faint(row: &[Run], col: usize) -> bool {
    let quiet = |run: &Run| {
        run.dim
            || match run.fg {
                Color::Default => false,
                Color::Indexed(color) => color == 8,
                // Between the text of a dark theme and that of a light one.
                Color::Rgb(r, g, b) => {
                    (70..=200).contains(&((u32::from(r) + u32::from(g) + u32::from(b)) / 3))
                }
            }
    };
    let mut at = 0;
    let mut shows = false;
    for run in row {
        let start = at;
        at += run.cells;
        let wide = run.text.width() > run.text.chars().count();
        let from = col.saturating_sub(start) / if wide { 2 } else { 1 };
        let words = |c: char| !c.is_whitespace() && !matches!(c, '│' | '┃');
        // One alone is drawn as the cursor by the program itself.
        let cursor = start == col && run.text.chars().count() == 1;
        if !cursor && at > col && run.text.chars().skip(from).any(words) {
            if !quiet(run) {
                return false;
            }
            shows = true;
        }
    }
    shows
}

/// Whether `row` has a dialog's tabs, the last of which sends the answers.
fn has_tabs(row: &str) -> bool {
    row.ends_with("   Submit") || row.ends_with("   Confirm")
}

/// The first words of a row that alone stand on another ground than the
/// others. A row that is cut off may end on another one as well.
fn chosen(row: &[Run]) -> Option<String> {
    let words: Vec<&Run> = row
        .iter()
        .filter(|run| run.text.contains(char::is_alphanumeric))
        .collect();
    let alone = |run: &&&Run| {
        words
            .iter()
            .filter(|other| (other.bg, other.inverse) == (run.bg, run.inverse))
            .count()
            == 1
    };
    let run = words.iter().find(alone).filter(|_| words.len() > 1)?;
    Some(run.text.trim().to_owned())
}

/// What [`read`] makes of an agent's screen.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Field {
    pub typing: Typing,
    pub area: Option<InputArea>,
    /// The screen shows whether the agent's Vim mode is on.
    pub vim: Option<bool>,
    /// Its text field and what it says beside it. That it does something is
    /// said also of what it did last.
    pub agent: Option<AgentField>,
    /// The model it uses, where it says so only now and then.
    pub model: Option<String>,
    /// The effort omp says beside its model.
    pub effort: Option<String>,
}

impl Field {
    fn new(typing: Typing, top: usize, bottom: usize, open: bool) -> Self {
        Self {
            typing,
            area: Some(InputArea {
                top: top as u16,
                bottom: bottom as u16,
                open,
                dialog: false,
            }),
            ..Self::default()
        }
    }

    /// A picker, settings or a question in place of the text field.
    fn dialog(top: usize, bottom: usize) -> Self {
        let mut field = Self::new(Typing::Plain, top, bottom, true);
        if let Some(area) = &mut field.area {
            area.dialog = true;
        }
        field
    }

    /// Nothing the rules know.
    fn unknown() -> Self {
        Self {
            typing: Typing::Plain,
            ..Self::default()
        }
    }

    pub fn has_dialog(&self) -> bool {
        self.area.is_some_and(|area| area.dialog)
    }

    /// What is written in the text field, where that can be read.
    pub fn text(&self) -> Option<&str> {
        self.agent.as_ref().map(|agent| agent.text.as_str())
    }
}

/// The text of the field whose rows are `first` to `last`, between the
/// columns `left` and `right`. A row that is full goes on in the next one.
fn written(look: &Look, first: usize, last: usize, left: usize, right: usize) -> String {
    let wide = |c: Option<char>| c.is_some_and(|c| c.width() == Some(2));
    let cursor = look.cursor;
    let mut text = String::new();
    // How far the row before went.
    let mut before: Option<usize> = None;
    for row in first..=last {
        // What stands in front of the text has a cell a character.
        let skipped = look.row(row).char_indices().nth(left);
        let rest = skipped.map_or("", |(start, _)| &look.row(row)[start..]);
        // omp's shapes may end a row with a corner or a cap.
        let edge = left + rest.width() >= look.cols;
        let ends = |end| rest.strip_suffix(end).filter(|_| edge);
        let rest = ends("─╯").or(ends("▌")).unwrap_or(rest);
        let mut rest = rest.trim_end_matches(['│', ' ', '\u{a0}']);
        // Codex says at the right that there is more of it.
        if let Some(text) = rest.strip_suffix("  ↑").or(rest.strip_suffix("  ↓")) {
            rest = text.trim_end();
        }
        let here = row == cursor.row;
        if here && look.faint {
            let mut at = left;
            let end = rest.char_indices().find(|(_, c)| {
                at += c.width().unwrap_or(0);
                at > cursor.col
            });
            rest = rest[..end.map_or(rest.len(), |(end, _)| end)].trim_end();
        } else if here && cursor.col <= left && rest.starts_with([' ', '\u{a0}']) {
            // Behind a cursor with nothing under it there are only hints.
            rest = "";
        }
        if let Some(end) = before {
            let word = rest.split(' ').next().unwrap_or_default();
            if rest.is_empty() || end + 1 + word.width() <= right {
                text.push('\n');
            } else if !wide(text.chars().next_back()) && !wide(rest.chars().next()) {
                // Only a word that has no room in a row of its own is cut.
                let begun = text.rsplit([' ', '\n']).next().unwrap_or_default();
                if begun.width() + word.width() <= right.saturating_sub(left) {
                    text.push(' ');
                }
            }
        }
        text.push_str(rest);
        before = Some(left + rest.width());
        if here && look.faint {
            break;
        }
    }
    text.truncate(text.trim_end().len());
    text
}

/// Whether `text`, read from an agent's text field on a screen of this size,
/// is all that was written there. A picture and what was pasted may stand
/// there as a sign, `[Image #1]`. Of a long text only a part shows, but always
/// a quarter of the screen.
pub(crate) fn is_whole(text: &str, size: Size) -> bool {
    const SIGNS: &[&str] = &["[image ", "[pasted ", "[paste ", "[...truncated text "];
    let cols = usize::from(size.cols).saturating_sub(8).max(1);
    let rows: usize = text.lines().map(|line| line.width() / cols + 1).sum();
    let text = text.to_ascii_lowercase();
    rows < usize::from(size.rows / 4).max(3) && !SIGNS.iter().any(|sign| text.contains(sign))
}

/// `row` without the signs and blanks in front of its first word.
fn words(row: &str) -> &str {
    row.trim_start_matches(|c: char| !c.is_alphanumeric())
}

/// The first of what a row has far apart.
fn before_gap(row: &str) -> &str {
    row.split("  ").next().unwrap_or_default().trim_end()
}

/// `Perusing… (2s · ↓ 11 tokens)` without the brackets, and without the key
/// that stops it.
fn activity(row: &str) -> String {
    let (what, rest) = row.split_once(" (").unwrap_or((row, ""));
    let rest = rest.split(')').next().unwrap_or_default();
    let keys = |part: &&str| !part.is_empty() && !part.contains("to interrupt");
    let rest: Vec<&str> = rest.split(['·', '•']).map(str::trim).filter(keys).collect();
    format!("{what} {}", rest.join(" · ")).trim().to_owned()
}

/// Reads the screen of the harness `agent`. `vim` says whether its Vim mode
/// was seen to be on: Claude Code shows Normal mode by saying nothing.
pub(crate) fn read(agent: &str, look: &Look, vim: bool) -> Field {
    match agent {
        "claude" => claude(look, vim),
        "omp" => omp::read(look),
        "pi" => pi::read(look),
        "codex" => codex(look, vim),
        "opencode" => opencode(look),
        "grok" => grok(look),
        "agy" => agy::read(look),
        _ => Field::unknown(),
    }
}

/// What the harness `agent` shows of a conversation that it was just told to go
/// on with, where it says to nobody which one that is.
pub(crate) fn resumed<'a>(agent: &str, look: &'a Look, field: &Field) -> Option<&'a [String]> {
    match agent {
        "pi" => pi::resumed(look, field),
        _ => None,
    }
}

/// What the harness `agent` calls the conversation it shows, in a row above it,
/// where its title may still have the name of another. A narrow screen has only
/// the beginning: `say he…`.
pub(crate) fn named<'a>(agent: &str, look: &'a Look) -> Option<&'a str> {
    if agent != "grok" {
        return None;
    }
    // ` Fix the build │ main ~/proj    15 / 100k │ ‹ 2/3 › │ [Dashboard]`, with
    // the number of the session since the dashboard was open for the first time.
    let top = look.rows.iter().find(|row| !row.is_empty())?;
    let (about, _) = top.rsplit_once(" │ ‹ ")?;
    let (name, _) = about.rsplit_once(" │ ")?;
    Some(name.trim_start())
}

/// A row that is a horizontal rule, perhaps with a word in it.
fn rule(row: &str) -> bool {
    let line = |c: char| matches!(c, '─' | '▔');
    row.starts_with(line) && row.ends_with(line) && row.chars().filter(|&c| line(c)).count() >= 10
}

/// A mode's name as harnesses write it.
fn mode(word: &str) -> Option<Typing> {
    match word {
        "INSERT" => Some(Typing::Insert),
        "NORMAL" | "VISUAL" | "VISUAL LINE" => Some(Typing::Normal),
        _ => None,
    }
}

/// Claude Code: the text between two rules, `❯` or `!` in front of its
/// first row, with the mode in a row below, `-- INSERT --` before what the
/// row always says. The menu under `/` and `@` is below the rules, or above
/// them on the alternate screen. A dialog takes the place of all this from
/// a single rule down.
fn claude(look: &Look, vim: bool) -> Field {
    let Some(end) = look.end() else {
        return Field::unknown();
    };
    let cursor = look.cursor.row;
    let Some(upper) = (0..cursor).rev().find(|&row| rule(look.row(row))) else {
        // The beginning of a long question is above the screen, which it has
        // for itself then: only its answers and the keys show.
        let chosen = look.row(cursor).trim_start().starts_with("❯ ");
        return match chosen && look.words(cursor, end).contains("esc to cancel") {
            true => Field::dialog(0, end),
            false => Field::unknown(),
        };
    };
    let below = |from: usize| (from..=end).map(|row| look.row(row));
    let prompt = look.row(upper + 1).starts_with(['❯', '!']);
    let lower = (cursor + 1..=end).find(|&row| rule(look.row(row)));
    let Some(lower) = lower.filter(|_| prompt) else {
        // Every dialog says which keys leave it, or that enter does once an
        // answer is written.
        let last = end.saturating_sub(2).max(upper + 1);
        let keys = look.words(last, end).to_ascii_lowercase();
        let leaves = keys.contains("esc to ") && !keys.contains("esc to interrupt")
            || keys.contains("enter to submit");
        // A low screen has no room for them, but a list has a rule of its own,
        // and what is asked of auto mode is known by how it begins.
        let first = look.row(upper + 1).trim_start();
        let lists = look.row(upper).starts_with('▔') || first.starts_with(UNCHECKED);
        return match (lists || leaves) && lower.is_none() {
            true => Field::dialog(upper, end),
            false => Field::unknown(),
        };
    };

    let marks = |row: &str| {
        let (_, rest) = row.split_once("-- ")?;
        mode(rest.split_once(" --")?.0)
    };
    let shown = below(lower + 1).find_map(marks);
    // What the row with the mode says beside it, also without one.
    let hints = below(lower + 1).any(|row| {
        row.starts_with("  ⏸ ") || row.starts_with("  ⏵⏵ ") || row.starts_with("  ? for ")
    });
    let item = |row: &str| {
        // Of what it only guesses at, none is marked.
        ["  ❯ ", "  + ", "    + ", "    * ", "    /", "    …"]
            .iter()
            .any(|m| row.starts_with(m))
    };
    let under = shown.is_none() && !hints && below(lower + 1).any(item);
    let first = look.first(upper, |row| row.starts_with("  "));
    let over = (first..upper).any(|row| item(look.row(row)));

    // Set in `/config`; what the command line set stands all the same.
    let set = look
        .rows
        .iter()
        .rev()
        .find_map(|row| row.split_once("Set Editor mode to "))
        .map(|(_, to)| to);
    let turned_off = shown.is_none()
        && set.is_some_and(|to| to.starts_with("normal") && !to.contains("override"));
    let vim = vim && !turned_off;
    let typing = match shown {
        Some(typing) => typing,
        // It says no word for Normal mode, so the rest must be there.
        None if vim && hints => Typing::Normal,
        // The menu hides the mode, and opens in Insert mode only.
        None if vim && under => Typing::Insert,
        None => Typing::Plain,
    };
    let shell = look.row(upper + 1).starts_with('!');
    let text = written(look, upper + 1, lower - 1, 2, look.cols.saturating_sub(2));
    let model = claude_model(look);
    let full = |part: &&str| part.contains('%') && part.to_ascii_lowercase().contains("context");
    let parts = below(lower + 1).flat_map(|row| row.split("  ").flat_map(|part| part.split(" · ")));
    let about = parts
        .filter_map(|part| {
            let part = part.trim();
            let part = part.rsplit("-- ").next().unwrap_or(part);
            let mode = part.strip_prefix("⏸ ").or(part.strip_prefix("⏵⏵ "));
            let mode = mode.map(|mode| mode.split(" (").next().unwrap_or(mode));
            mode.or(Some(part).filter(full))
        })
        .map(str::to_owned)
        .collect();
    let spinner = (upper.saturating_sub(6)..upper)
        .rev()
        .map(|row| look.row(row))
        .find(|row| claude_works(row));
    Field {
        vim: shown.map(|_| true).or(turned_off.then_some(false)),
        agent: Some(AgentField {
            text: if shell { format!("!{text}") } else { text },
            about,
            activity: spinner.map(|row| activity(words(row))),
        }),
        model,
        ..Field::new(typing, if over { first } else { upper }, end, under || over)
    }
}

/// How Claude Code begins to ask whether to stay in auto mode where nothing
/// checks what it does.
pub(crate) const UNCHECKED: &str = "Auto mode can't check actions in this";

/// `✻ Perusing… (2s · ↓ 11 tokens)`
pub(crate) fn claude_works(row: &str) -> bool {
    row.starts_with(['·', '✢', '✳', '✶', '✻', '✽', '*']) && row.contains("… (")
}

/// The model as Claude Code names it when it starts and when another one was
/// chosen.
fn claude_model(look: &Look) -> Option<String> {
    look.rows.iter().enumerate().rev().find_map(|(at, row)| {
        let chose = ["  ⎿  Set model to ", "  ⎿  Kept model as "]
            .iter()
            .find_map(|says| row.strip_prefix(says));
        let named = chose.or_else(|| {
            let banner = at > 0 && look.row(at - 1).contains("Claude Code v");
            banner.then(|| words(row)).filter(|row| row.contains(" · "))
        })?;
        let name = named.split(['·', '(']).next()?;
        let name = name.split(" and saved as ").next()?.trim();
        (!name.is_empty()).then(|| name.to_owned())
    })
}

/// Codex: the text with `›` in front of its first row, a blank row on both
/// sides, and rows that end in the mode, unless the text takes them all. Menus are above it; a picker or a
/// question takes the place of it all.
fn codex(look: &Look, vim: bool) -> Field {
    let Some(end) = look.end() else {
        return Field::unknown();
    };
    let cursor = look.cursor;
    // A name is written like a prompt, but below it stand other keys.
    if !cursor.visible || look.row(end).starts_with("  enter submit") {
        return codex_dialog(look, end);
    }
    let Some(first) = (0..=cursor.row).rev().find(|&row| {
        let row = look.row(row);
        !row.is_empty() && !row.starts_with("  ")
    }) else {
        return Field::unknown();
    };
    let shell = look.row(first).starts_with('!');
    if !(shell || look.row(first).starts_with('›')) || cursor.row > end {
        return Field::unknown();
    }
    let last = look.row(end);
    let named = ["INSERT", "NORMAL", "VISUAL"].into_iter().find(|word| {
        last.split_once(word).is_some_and(|(before, after)| {
            (before.ends_with("  ") || before.ends_with(" · "))
                && (after.is_empty() || after.starts_with(" · "))
        })
    });
    let blank = |row: &usize| look.row(*row).is_empty();
    let below = (cursor.row + 1..=end).rev().find(blank);
    let bar = cursor.shape == CursorShape::Bar;
    let typing = match (named.and_then(mode), below) {
        (Some(Typing::Normal), _) if bar => Typing::Plain,
        (Some(typing), _) => typing,
        // A long text leaves no room for the rows below it.
        (None, None) if vim && bar => Typing::Insert,
        (None, None) if vim => Typing::Normal,
        (None, _) => Typing::Plain,
    };
    let top = first.saturating_sub(usize::from(first > 0 && look.row(first - 1).is_empty()));
    let menu = codex_menu(look, first, top);
    let last = below.map_or(end, |row| row - 1);
    let text = written(look, first, last, 2, look.cols.saturating_sub(1));
    // `scripted default · /work · what it was asked`
    let status = (last + 1..=end).map(|row| look.row(row)).find(|row| {
        row.split(" · ")
            .nth(1)
            .is_some_and(|folder| folder.starts_with(['/', '~']))
    });
    let model = status.and_then(|row| row.trim_start().split(" · ").next());
    let full = (last + 1..=end)
        .flat_map(|row| look.row(row).split(" · ").flat_map(|part| part.split("  ")))
        .map(str::trim)
        .find(|part| part.contains("% ") && part.contains("context"));
    let does = (top.saturating_sub(4)..top)
        .rev()
        .filter_map(|row| look.row(row).strip_prefix("• "))
        .find(|row| row.contains("to interrupt)"));
    Field {
        agent: Some(AgentField {
            text: if shell { format!("!{text}") } else { text },
            about: model.into_iter().chain(full).map(str::to_owned).collect(),
            activity: does.map(activity),
        }),
        vim: match (named, below) {
            (None, None) => None,
            _ => Some(named.is_some()),
        },
        ..Field::new(typing, menu.unwrap_or(top), end, menu.is_some())
    }
}

/// Where the menu above Codex's text begins, if one is open.
fn codex_menu(look: &Look, first: usize, top: usize) -> Option<usize> {
    let text = look.row(first).trim_start_matches('›').trim_start();
    let over = top
        .checked_sub(1)
        .filter(|&row| !look.row(row).is_empty())?;
    if text.starts_with('/') {
        let begins = look.first(over, |row| !row.is_empty());
        let command = |row: usize| {
            look.row(row)
                .trim_start_matches(['›', ' '])
                .starts_with('/')
        };
        return command(begins).then_some(begins);
    }
    if look.row(over).contains("esc close") {
        return (0..over).rev().find(|&row| look.row(row) == "  Mentions");
    }
    None
}

/// What stands in the place of Codex's text field: numbered choices and the
/// keys that leave them, and before two blank rows what they are about.
fn codex_dialog(look: &Look, end: usize) -> Field {
    let gap = |row: usize| look.row(row).is_empty() && look.row(row + 1).is_empty();
    let section = |end: usize| (0..end).rev().find(|&row| gap(row)).map(|row| row + 2);
    let numbered = |row: &usize| {
        let first = look.row(*row).trim_start_matches(['›', ' ']);
        // On a narrow screen the keys go on in a row of their own.
        first.starts_with("1. ") && look.words(end.saturating_sub(1), end).contains("esc")
    };
    // On a low screen no blank rows are left around them, and the command may
    // have such rows itself.
    let asks = |row: &usize| look.row(*row).starts_with("  Would you like to ");
    if look.title.contains("Action Required")
        && let Some(choices) = (0..end).rev().find(numbered)
        && let Some(top) = (0..choices).rev().find(asks)
    {
        return Field::dialog(top, end);
    }
    if let Some(choices) = section(end).filter(numbered) {
        let about = (0..choices).rev().find(|&row| !look.row(row).is_empty());
        let top = about.map(|row| section(row).unwrap_or(0));
        return Field::dialog(top.unwrap_or(choices), end);
    }
    // What it asks before it starts has the screen for itself: a paragraph,
    // the choices and the keys, one blank row between them.
    let rows = &look.rows[..=end];
    let top = rows.iter().position(|row| !row.is_empty()).unwrap_or(end);
    let mut parts = rows[top..].split(String::is_empty);
    let alone = parts.next().is_some()
        && parts.next().is_some_and(|choices| !choices.is_empty())
        && parts.next().is_some()
        && parts.next().is_none();
    let choices = look.first(end, |row| !row.is_empty());
    let choices = choices
        .checked_sub(2)
        .map(|last| look.first(last, |row| !row.is_empty()));
    match choices.filter(numbered) {
        Some(_) if alone => Field::dialog(top, end),
        _ => codex_page(look, end).map_or(Field::unknown(), |top| Field::dialog(top, end)),
    }
}

/// Where a page of Codex's own begins that the user opened, such as `/hooks`:
/// below two blank rows, and with the key that leaves it in one of the last
/// rows. The sessions to resume have all of the screen.
fn codex_page(look: &Look, end: usize) -> Option<usize> {
    let leaves = |row: &usize| {
        let row = look.row(*row);
        row.contains("esc ") && !row.contains(" to interrupt")
    };
    let keys = (end.saturating_sub(1)..=end).find(leaves)?;
    let whole = |row: &String| row.ends_with(" a previous session");
    if let Some(top) = look.rows.iter().position(whole) {
        return Some(top);
    }
    // Rows may be free above the keys, too.
    let last = (0..keys).rev().find(|&row| !look.row(row).is_empty())?;
    let gap = |row: usize| look.row(row).is_empty() && look.row(row + 1).is_empty();
    (0..last).rev().find(|&row| gap(row)).map(|row| row + 2)
}

/// The rows down to `bottom` with a bar at the same place.
fn barred(look: &Look, bottom: usize) -> usize {
    let bar = |row: &str| row.chars().position(|c| c == '┃');
    let at = bar(look.row(bottom));
    look.first(bottom, |row| {
        at.is_some() && bar(row) == at && row.chars().take_while(|&c| c != '┃').all(|c| c == ' ')
    })
}

/// opencode: the text beside a bar that ends in `╹▀▀▀`, with a row of hints
/// below and menus above, between two bars. A question is beside a bar that
/// does not end so. A picker is a panel over the middle of the screen, its
/// first row ending in `esc`.
fn opencode(look: &Look) -> Field {
    let Some(end) = look.end() else {
        return Field::unknown();
    };
    let cursor = look.cursor;
    // It has the cursor while an answer is written.
    if look.row(end).trim_start().starts_with('┃') {
        return Field::dialog(barred(look, end), end);
    }
    let panel = |row: &usize| {
        let row = look.row(*row);
        row.trim_start().contains("     ") && row.ends_with(" esc")
    };
    // One without a line to write in has no cursor.
    let over = match cursor.visible {
        true => (cursor.row.saturating_sub(5)..cursor.row).find(panel),
        false => (0..end).rev().find(panel),
    };
    if let Some(top) = over {
        return Field::dialog(top, end);
    }
    if !cursor.visible {
        return Field::unknown();
    }
    let edge = |row: &usize| look.row(*row).trim_start().starts_with("╹▀");
    // The row with the model is above it.
    let Some(edge) = (cursor.row.max(1)..=end).find(edge) else {
        return Field::unknown();
    };
    let bottom = (edge + 1..=end)
        .take_while(|&row| !look.row(row).is_empty())
        .last()
        .unwrap_or(edge);
    let top = barred(look, edge - 1);
    let menu = (top..cursor.row)
        .rev()
        .find(|&row| look.row(row).ends_with('┃') && look.row(row).matches('┃').count() == 2);
    let open = menu.is_some();
    // Below the text is a blank row, and one with the mode and the model.
    let bar = look.row(edge).chars().position(|c| c == '╹').unwrap_or(0);
    let beside = |row: usize| {
        let row = look.row(row).chars().skip(bar + 3).collect::<String>();
        row.trim().to_owned()
    };
    let first = menu.map_or(top, |last| last + 1) + 1;
    // A word needs room for the blank behind it, too.
    let right = look.row(edge).width().saturating_sub(3);
    let text = written(
        look,
        first,
        edge.saturating_sub(3).max(first),
        bar + 3,
        right,
    );
    let says = beside(edge - 1);
    let shell = says == "Shell";
    let mut about: Vec<String> = Vec::new();
    if !shell {
        about.extend(
            says.split(" · ")
                .filter(|part| !part.is_empty())
                .map(str::to_owned),
        );
    }
    // `15 (0%)`, of what the model can take in.
    let full = (edge + 1..=bottom).find_map(|row| {
        let (_, rest) = look.row(row).split_once(" (")?;
        let (number, _) = rest.split_once("%)")?;
        number
            .chars()
            .all(|c| c.is_ascii_digit())
            .then(|| format!("{number}%"))
    });
    about.extend(full);
    Field {
        agent: Some(AgentField {
            text: if shell { format!("!{text}") } else { text },
            about,
            activity: None,
        }),
        ..Field::new(Typing::Plain, top, bottom, open)
    }
}

/// The rows of a box over the middle of Grok Build's screen, `┌─ Settings ──
/// [✗] ─┐`, as its lists and settings are.
fn grok_box(look: &Look, end: usize) -> Option<Field> {
    let top = (0..end).find(|&row| look.row(row).contains(" [✗] ─┐"))?;
    let at = |row: usize, corner| look.row(row).chars().position(|c| c == corner);
    let left = at(top, '┌');
    let bottom = (top + 1..end).find(|&row| left.is_some() && at(row, '└') == left);
    Some(Field::dialog(top, bottom.unwrap_or(end)))
}

/// Grok Build: the text in a box, the mode in its lower edge, a row of hints
/// at the end. Menus are between two rules right above the box. A question
/// is beside a bar.
fn grok(look: &Look) -> Field {
    let Some(end) = look.end() else {
        return Field::unknown();
    };
    if let Some(over) = grok_box(look, end) {
        return over;
    }
    let cursor = look.cursor;
    let writes = look.row(cursor.row).trim_start().starts_with('┃');
    if !cursor.visible || writes {
        // The text field does not have the keyboard.
        let bottom = (0..end).rev().find(|&row| !look.row(row).is_empty());
        return match bottom {
            Some(bottom) if look.row(bottom).trim_start().starts_with('┃') => {
                Field::dialog(barred(look, bottom), end)
            }
            _ => Field::unknown(),
        };
    }
    let edge = |row: usize, corner: char| look.row(row).trim_start().starts_with(corner);
    let Some(top) = (0..cursor.row).rev().find(|&row| edge(row, '╭')) else {
        return Field::unknown();
    };
    let lower = (cursor.row + 1..=end).find(|&row| !edge(row, '│'));
    let Some(lower) = lower.filter(|&row| edge(row, '╰')) else {
        return Field::unknown();
    };
    let named = look
        .row(lower)
        .strip_suffix(" ─╯")
        .and_then(|row| row.rsplit('─').next())
        .and_then(|word| mode(word.trim()));
    let typing = match named {
        Some(Typing::Normal) if cursor.shape != CursorShape::Block => Typing::Plain,
        Some(typing) => typing,
        None => Typing::Plain,
    };
    let menu = top
        .checked_sub(1)
        .filter(|&row| edge(row, '─'))
        .and_then(|over| (0..over).rev().find(|&row| edge(row, '─')));
    let left = look.row(top).chars().position(|c| c == '╭').unwrap_or(0) + 4;
    let right = look.row(top).width().saturating_sub(2);
    let text = written(look, top + 1, lower - 1, left, right);
    let shell = look
        .row(top + 1)
        .trim_start_matches(['│', ' '])
        .starts_with('!');
    let mut about: Vec<String> = Vec::new();
    if !shell {
        // ` Scripted · auto-review ─INSERT ─╯`
        let named = look.row(lower).split(['╰', '╯', '─', '·']).map(str::trim);
        about.extend(
            named
                .filter(|part| !part.is_empty() && mode(part).is_none())
                .map(str::to_owned),
        );
    }
    // `15 / 200k`, of what the model can take in.
    about.extend((0..3).find_map(|row| {
        let (before, after) = look.row(row).split_once(" / ")?;
        let used = before.rsplit(' ').next()?;
        let all = after.split(' ').next()?;
        let number = |word: &str| word.starts_with(|c: char| c.is_ascii_digit());
        (number(used) && number(all)).then(|| format!("{used} / {all}"))
    }));
    // What is queued stands between it and the text.
    let does = (top.saturating_sub(10)..top)
        .rev()
        .map(|row| look.row(row))
        .find(|row| grok_works(row))
        .map(|row| before_gap(words(row)).to_owned());
    // `/model` opens its picker as the menu of what may follow it.
    let picks = menu.is_some_and(|menu| {
        text.starts_with('/') && !(menu..top).any(|row| command("grok", look.row(row)).is_some())
    });
    if picks {
        return Field {
            typing,
            ..Field::dialog(menu.unwrap_or(top), end)
        };
    }
    Field {
        agent: Some(AgentField {
            text: if shell { format!("!{text}") } else { text },
            about,
            activity: does,
        }),
        ..Field::new(typing, menu.unwrap_or(top), end, menu.is_some())
    }
}

/// `⠼ Responding… 2.5s                      3.0s ⇣15 [stop]`
fn grok_works(row: &str) -> bool {
    row.contains("… ") && row.contains('[')
}

/// The ground each row of `screen` stands on, where that sets it apart from
/// the others, as agents set apart the prompts they repeat. Of a row with a
/// bar beside it, the colour of the bar.
pub(crate) fn grounds(screen: &Screen) -> impl Fn(usize) -> Option<Color> + '_ {
    let size = screen.size();
    let over = screen.total().saturating_sub(size.rows.into());
    let line = move |row: usize| screen.line(over + row);
    let ground = |line: &[Run], col: usize| {
        let mut at = 0;
        let run = line.iter().find(|run| {
            at += run.cells;
            col < at
        });
        run.map_or(Color::Default, |run| run.bg)
    };
    // Past what a row may have in front, and before a scroll bar.
    let (left, right) = (6, usize::from(size.cols).saturating_sub(4));
    let last = screen.rows().iter().rposition(|row| !row.is_empty());
    let plain = ground(&line(last.unwrap_or(0)), left);
    move |row| {
        let line = line(row);
        let first = line.iter().find(|run| !run.text.trim().is_empty());
        if let Some(bar) = first.filter(|run| run.text.trim_start().starts_with('┃')) {
            return Some(bar.fg);
        }
        let set = ground(&line, left);
        (set != plain && set == ground(&line, right)).then_some(set)
    }
}

/// The rows of what the harness `agent` has written since the last prompt,
/// the first and the last, and whether that prompt still shows above them.
/// Where it does not, they go up to the top.
pub(crate) fn writing(
    agent: &str,
    look: &Look,
    field: &Field,
    ground: impl Fn(usize) -> Option<Color>,
) -> (bool, Option<(usize, usize)>) {
    let Some(area) = field.area.filter(|area| !area.dialog) else {
        return (false, None);
    };
    let top = usize::from(area.top);
    let does = |row: &&usize| {
        let row = look.row(**row);
        match agent {
            "claude" => claude_works(row),
            "omp" => row.starts_with("  ⎋ "),
            "codex" => row.starts_with("• ") && row.contains("to interrupt)"),
            "grok" => grok_works(row),
            _ => false,
        }
    };
    let near: Vec<usize> = (top.saturating_sub(10)..top).rev().collect();
    let mut end = near.iter().find(does).copied().unwrap_or(top);

    let mut above = end;
    let mut from = None;
    while let Some(bottom) = (0..above).rev().find(|&row| ground(row).is_some()) {
        let set = ground(bottom);
        let first = (0..bottom)
            .rev()
            .take_while(|&row| ground(row) == set)
            .last()
            .unwrap_or(bottom);
        above = first;
        let mut rows = (first..=bottom).map(|row| look.row(row));
        // Output, code and changes may have grounds of their own.
        let prompt = match agent {
            "claude" => rows.any(|row| row.starts_with("❯ ")),
            "codex" => rows.any(|row| row.starts_with("› ")),
            "grok" => rows.any(|row| row.trim_start().starts_with("❯ ")),
            "opencode" => set == ground(top),
            _ => !rows.any(|row| row.starts_with(['╭', '│', '├', '╰'])),
        };
        if !prompt {
            continue;
        }
        let next = (bottom + 1..end).find(|&row| !look.row(row).is_empty());
        let queued = next.is_some_and(|row| look.row(row).starts_with("  ⎿  Queued"))
            || agent == "opencode"
                && (first..=bottom).any(|row| look.row(row).ends_with(" QUEUED"));
        if queued {
            end = first;
            continue;
        }
        from = Some(bottom + 1);
        break;
    }

    let start = from.unwrap_or_else(|| {
        // Grok's first rows say where it works.
        let header = (0..end.min(3)).find(|&row| look.row(row).contains("│ [Dashboard]"));
        header.map_or(0, |row| row + 1)
    });
    let shows = |row: &usize| !matches!(look.row(*row).trim(), "" | "⏺" | "•" | "▲" | "▼");
    let mut bottom = (start..end).rev().find(shows);
    if agent == "omp"
        && let Some(last) = bottom
        && look.row(last).starts_with("   └ ")
        && look.row(last).ends_with(" to edit")
    {
        // What is queued: ` Steering · 1`, and a row for each.
        let queue = (start..last).rev().find(|&row| look.row(row).is_empty());
        bottom = (start..queue.unwrap_or(start)).rev().find(shows);
    }
    if agent == "pi"
        && let Some(last) = bottom
        && look.row(last).starts_with(" ↳ ")
        && look.row(last).ends_with(" queued messages")
    {
        // What is queued: a row for each, ` Steering: and then`.
        let queue = (start..last).rev().find(|&row| look.row(row).is_empty());
        bottom = (start..queue.unwrap_or(start)).rev().find(shows);
    }
    if agent == "opencode"
        && let Some(last) = bottom
        && look.row(last).trim_start().starts_with("▣  ")
    {
        // Who writes it: `▣  Build · Scripted`.
        bottom = (start..last).rev().find(shows);
    }
    let rows = bottom.and_then(|bottom| Some(((start..=bottom).find(shows)?, bottom)));
    (from.is_some(), rows)
}

/// The commands an agent offers under `/`, as far as its menu shows them now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Menu {
    /// A long name may be cut: `/builtin:imagine-…`, and in Claude Code at
    /// its front: `/…er-permission-prompts`.
    pub commands: Vec<AgentCommand>,
    /// The one that enter runs, where a sign marks it.
    pub mark: Option<usize>,
}

/// Reads the menu that is open in the harness `agent`.
pub(crate) fn menu(agent: &str, look: &Look, field: &Field) -> Menu {
    let mut menu = Menu::default();
    // Files have a menu too, under `@`.
    let asked = field.text().is_some_and(|text| text.starts_with('/'));
    let Some(area) = field.area.filter(|area| asked && area.open) else {
        return menu;
    };
    // Where names begin, and where the words about the last command did.
    let mut names = usize::MAX;
    let mut column = 0;
    for at in area.top.into()..=usize::from(area.bottom) {
        if at == look.cursor.row {
            continue;
        }
        let row = look.row(at).trim_end_matches(['┃', '█', '│', ' ']);
        // Words that go on in a second row may begin with a `/` as well.
        let begin = command(agent, row).filter(|&begin| row[..begin].width() <= names);
        let Some(begin) = begin else {
            // What goes on in a second row.
            let more = row.trim_start_matches(['┃', ' ']);
            let indent = row[..row.len() - more.len()].width();
            if !more.is_empty()
                && column > 0
                && indent >= column
                && let Some(last) = menu.commands.last_mut()
            {
                last.detail.push(' ');
                last.detail.push_str(more);
            } else {
                column = 0;
            }
            continue;
        };
        if row[..begin].width() < names {
            // What came before was the rest of a command further up.
            menu = Menu::default();
            names = row[..begin].width();
        }
        let marked = match agent {
            // Its signs may be marks themselves.
            "omp" => row.starts_with('❯'),
            "pi" => row[..begin].contains('→'),
            "agy" => row.starts_with('>'),
            _ => row[..begin].contains(['❯', '›']),
        };
        if marked {
            menu.mark = Some(menu.commands.len());
        }
        // `/btw <question>    Ask`, `/bedrock configure|enable|s… Run`
        let entry = &row[begin..];
        let gap = entry.find("  ").unwrap_or(entry.len());
        let gap = match entry.find("… ") {
            Some(cut) if agent == "grok" => gap.min(cut + "…".len()),
            _ => gap,
        };
        let (name, detail) = entry.split_at(gap);
        let detail = detail.trim_start();
        column = match detail {
            "" => 0,
            _ => row[..row.len() - detail.len()].width(),
        };
        let name = name.split(' ').next().unwrap_or(name);
        let (name, detail) = match agent {
            "pi" => pi::entry(name, detail),
            _ => (name.into(), detail),
        };
        menu.commands.push(AgentCommand {
            name: format!("/{}", name.trim_start_matches('/')),
            detail: detail.to_owned(),
        });
    }
    menu
}

/// Where in a menu's row a command's name begins, if one does.
fn command(agent: &str, row: &str) -> Option<usize> {
    if agent == "omp" {
        // `❯ ⬢  model             Model: local/scripted`; the set `ascii` has
        // no signs.
        let rest = row.strip_prefix(['❯', ' '])?.strip_prefix(' ')?;
        let name = words(rest);
        let sign = rest[..rest.len() - name.len()].trim_end();
        return (!name.is_empty() && !sign.contains(' ')).then(|| row.len() - name.len());
    }
    match agent {
        "pi" => return pi::command(row),
        "agy" => return agy::command(row),
        _ => {}
    }
    if agent == "opencode" && !row.trim_start().starts_with('┃') {
        // Below its text is the folder, which begins with a `/` as well.
        return None;
    }
    let rest = row.trim_start_matches(['┃', '❯', '›', ' ']);
    let cut = agent == "claude" && rest.starts_with('…');
    (rest.starts_with('/') || cut).then(|| row.len() - rest.len())
}

/// The recorded screens the rules stand on.
#[cfg(test)]
pub(crate) mod screens {
    use std::path::Path;

    use super::*;

    /// A line that says what it shows, one that says how it is to be read
    /// and one what the text field holds, the cursor, the screen and the
    /// title, perhaps the chosen words, and after `---` the rows.
    fn parse(text: &str) -> Look {
        let mut lines = text.lines();
        let mut field = |name: &str| {
            lines
                .find_map(|line| line.strip_prefix(name))
                .unwrap()
                .trim_start()
                .to_owned()
        };
        let cursor = field("cursor ");
        let alternate = field("alternate ") == "true";
        let title = field("title");
        let named = |name: &str| text.lines().find_map(|line| line.strip_prefix(name));
        let (chosen, tab) = (named("chosen "), named("tab "));
        field("---");
        let mut cursor = cursor.split(' ');
        let mut number = || cursor.next().unwrap().parse().unwrap();
        let (row, col) = (number(), number());
        let shape = match cursor.next().unwrap() {
            "default" => CursorShape::Default,
            "block" => CursorShape::Block,
            "bar" => CursorShape::Bar,
            "underline" => CursorShape::Underline,
            other => panic!("no cursor {other}"),
        };
        let signs: Vec<&str> = cursor.collect();
        let rows: Vec<String> = lines.map(str::to_owned).collect();
        Look {
            cols: rows.iter().map(|row| row.width()).max().unwrap_or(0),
            rows,
            cursor: Cursor {
                row,
                col,
                shape,
                visible: !signs.contains(&"hidden"),
            },
            alternate,
            title,
            faint: signs.contains(&"faint"),
            chosen: chosen.map(str::to_owned),
            tab: tab.map(str::to_owned),
        }
    }

    pub fn folder() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/screens")
    }

    fn text(name: &str) -> String {
        std::fs::read_to_string(folder().join(format!("{name}.txt"))).unwrap()
    }

    pub fn one(name: &str) -> Look {
        parse(&text(name)).normal(agent(name))
    }

    /// How its second line says what the rules make of it.
    pub fn reads(field: &Field) -> String {
        let area = field.area.map_or("no input area".to_owned(), |area| {
            let open = match (area.dialog, area.open) {
                (true, _) => " dialog",
                (_, true) => " open",
                _ => "",
            };
            format!("input {}-{}{open}", area.top, area.bottom)
        });
        format!("{:?}, {area}", field.typing)
    }

    /// What the rules are to make of it, as its second line says.
    pub fn expected(name: &str) -> String {
        let text = text(name);
        let line = text.lines().nth(1).unwrap();
        line.strip_prefix("reads ").unwrap().to_owned()
    }

    /// What it is to make of the text field, as its third line says.
    pub fn holds(name: &str) -> String {
        let text = text(name);
        let line = text.lines().nth(2).unwrap();
        line.strip_prefix("holds ").unwrap().to_owned()
    }

    /// The grounds its rows stand on, `bands 5=0 15=1`, and the rows it is to
    /// find written since the last prompt, if a screen says so.
    pub fn bands(name: &str) -> Option<(impl Fn(usize) -> Option<Color>, String)> {
        let text = text(name);
        let line = |name: &str| text.lines().find_map(|line| line.strip_prefix(name));
        let rows: Vec<(usize, u8)> = line("bands")?
            .split_whitespace()
            .map(|band| band.split_once('=').unwrap())
            .map(|(row, ground)| (row.parse().unwrap(), ground.parse().unwrap()))
            .collect();
        let ground = move |at: usize| {
            let (_, ground) = rows.iter().find(|(row, _)| *row == at)?;
            Some(Color::Indexed(*ground))
        };
        Some((ground, line("writes ").unwrap().to_owned()))
    }

    /// The text those rows are, as JSON.
    pub fn says(name: &str) -> String {
        let text = text(name);
        let line = text.lines().find_map(|line| line.strip_prefix("says "));
        line.unwrap().to_owned()
    }

    pub fn all() -> Vec<(String, Look)> {
        let mut names: Vec<String> = std::fs::read_dir(folder())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter_map(|name| Some(name.strip_suffix(".txt")?.to_owned()))
            .collect();
        names.sort_unstable();
        names
            .into_iter()
            .map(|name| (name.clone(), one(&name)))
            .collect()
    }

    pub fn agent(name: &str) -> &str {
        name.split('-').next().unwrap()
    }

    /// Whether the agent was started in its Vim mode.
    pub fn vim(name: &str) -> bool {
        match agent(name) {
            "claude" | "omp" | "codex" => !name.contains("plain"),
            _ => name.contains("vim"),
        }
    }
}

#[cfg(test)]
mod record;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_recorded_screen_reads_as_it_says() {
        let screens = screens::all();
        assert!(!screens.is_empty());
        for (name, look) in screens {
            let field = read(screens::agent(&name), &look, screens::vim(&name));
            assert_eq!(screens::reads(&field), screens::expected(&name), "{name}");
            let holds = serde_json::to_string(&(field.model, field.agent)).unwrap();
            assert_eq!(holds, screens::holds(&name), "{name}");
        }
    }

    #[test]
    fn what_was_written_since_the_last_prompt_is_found_without_it() {
        let mut told = 0;
        for (name, look) in screens::all() {
            let Some((ground, writes)) = screens::bands(&name) else {
                continue;
            };
            let agent = screens::agent(&name);
            let field = read(agent, &look, screens::vim(&name));
            let (prompt, rows) = writing(agent, &look, &field, &ground);
            let away =
                name.contains("long") && !name.starts_with("codex") && !name.starts_with("grok");
            assert_eq!(prompt, !away, "{name}");
            let rows = rows.map_or("nothing".to_owned(), |(top, bottom)| {
                format!("{top}-{bottom}")
            });
            assert_eq!(rows, writes, "{name}");
            told += 1;

            // Where the prompt scrolled away, all there is was written since.
            let (prompt, rows) = writing(agent, &look, &field, |_| None);
            assert!(!prompt && rows.is_some(), "{name}");
        }
        assert!(told > 0);
    }

    #[test]
    fn the_chosen_answer_is_known_by_its_ground_also_in_a_row_that_is_cut_off() {
        let mut screen = Screen::new(mphant_term::Size { cols: 60, rows: 4 }, 9, true);
        // opencode's hints reach past its panel in a narrow window.
        let panel = "\x1b[48;2;30;30;30m";
        let row = |first: &str, second: &str| {
            format!(
                "\x1b[?1049h\x1b[?25l\x1b[H\x1b[2J{panel}  $ touch \x1b[48;2;9;9;9mmade.txt\r\n\
                 {first} Allow once {panel}  {second} Reject {panel}  enter confi\x1b[48;2;9;9;9mrm"
            )
        };
        let marked = "\x1b[48;2;245;167;66m";
        for (first, second, chosen) in [(marked, panel, "Allow once"), (panel, marked, "Reject")] {
            screen.feed(row(first, second).as_bytes());
            assert_eq!(Look::at(&screen).chosen.as_deref(), Some(chosen));
        }
    }

    #[test]
    fn a_repeated_prompt_is_known_by_the_ground_it_stands_on() {
        let mut screen = Screen::new(mphant_term::Size { cols: 20, rows: 6 }, 9, true);
        screen.feed(b"away\r\n".repeat(8).as_slice());
        screen.feed(b"\x1b[2J\x1b[H\x1b[48;2;50;50;50m> prompt\x1b[K\x1b[m\r\nanswer\r\n");
        screen.feed(b"  \x1b[48;2;9;90;9mchanged\x1b[m\r\n");
        screen.feed("\x1b[34m┃\x1b[m barred\r\nlast".as_bytes());
        let ground = grounds(&screen);
        let rows: Vec<_> = (0..5).map(ground).collect();
        assert_eq!(
            rows,
            [
                Some(Color::Rgb(50, 50, 50)),
                None,
                None,
                Some(Color::Indexed(4)),
                None
            ]
        );
    }

    #[test]
    fn a_long_text_is_read_as_it_was_written() {
        let look = |rows: &[&str], cursor: (usize, usize)| Look {
            rows: rows.iter().map(|&row| row.to_owned()).collect(),
            cols: 22,
            cursor: Cursor {
                row: cursor.0,
                col: cursor.1,
                ..Screen::new(mphant_term::Size { cols: 22, rows: 9 }, 0, true).cursor()
            },
            alternate: false,
            title: String::new(),
            faint: false,
            chosen: None,
            tab: None,
        };
        let read = |rows: &[&str]| {
            let look = look(rows, (rows.len() - 1, 5));
            written(&look, 0, rows.len() - 1, 2, 20)
        };
        // The next word would have had no room, or would have had.
        assert_eq!(
            read(&["❯ one two three four", "  five six"]),
            "one two three four five six"
        );
        assert_eq!(read(&["❯ one two three", "  four"]), "one two three\nfour");
        assert_eq!(read(&["❯ one", "", "  two"]), "one\n\ntwo");
        // Longer than a row, so cut where the row ended.
        assert_eq!(
            read(&["❯ /a/very/long/path/t", "  o/a/file.rs next"]),
            "/a/very/long/path/to/a/file.rs next"
        );
        // No blank stands between words there.
        assert_eq!(
            read(&["❯ これは長い日本語の", "  文章です。"]),
            "これは長い日本語の文章です。"
        );
    }

    #[test]
    fn a_text_is_whole_where_nothing_stands_for_more_of_it() {
        let whole = |text: &str| is_whole(text, Size { cols: 80, rows: 24 });
        assert!(whole("") && whole("one [two]\nthree"));
        for sign in [
            "see [Image #1]",
            "[Pasted text #1 +20 lines]",
            "[Pasted Content 1200 chars]",
        ] {
            assert!(!whole(sign), "{sign}");
        }
        // Of these only the end may show.
        assert!(!whole("line\n".repeat(9).trim_end()));
        assert!(!whole(&"word ".repeat(100)));
    }

    #[test]
    fn what_is_faint_at_the_cursor_is_not_written() {
        let mut screen = Screen::new(mphant_term::Size { cols: 30, rows: 3 }, 9, true);
        // Rows that scrolled away are none of those on the screen.
        screen.feed(b"1\r\n2\r\n3\r\n4\r\n5");
        let faint = |screen: &mut Screen, drawn: &str| {
            screen.feed(format!("\x1b[2J\x1b[H{drawn}").as_bytes());
            Look::at(screen).faint
        };
        assert!(faint(&mut screen, "> \x1b[2mAsk anything\x1b[m\x1b[1;3H"));
        assert!(faint(
            &mut screen,
            "> \x1b[38;2;128;128;128mAsk\x1b[m\x1b[1;3H"
        ));
        // Claude Code draws the cursor on its first character itself.
        assert!(faint(
            &mut screen,
            "> \x1b[7mP\x1b[27;2mress up\x1b[m\x1b[1;3H"
        ));
        assert!(!faint(&mut screen, "> written\x1b[1;3H"));
        assert!(!faint(
            &mut screen,
            "> \x1b[38;2;229;229;231mwritten\x1b[m\x1b[1;3H"
        ));
        assert!(!faint(&mut screen, "> \x1b[2mdim\x1b[m written\x1b[1;3H"));
        assert!(!faint(&mut screen, "> written \x1b[1;11H"));
    }

    #[test]
    fn a_dialog_of_pis_is_told_from_a_text_that_looks_like_one() {
        let field = |rows: &[&str], cursor: (usize, usize)| {
            let mut look = screens::one("pi-regular-plain");
            let top = look.rows.iter().position(|row| rule(row)).unwrap();
            let rows = rows.iter().map(|&row| row.to_owned());
            look.rows.splice(top + 1..top + 2, rows);
            look.cursor.row = top + 1 + cursor.0;
            look.cursor.col = cursor.1;
            read("pi", &look, false)
        };
        let quoted = field(&["> a quote", "", "and an answer"], (2, 13));
        assert_eq!(quoted.text(), Some("> a quote\n\nand an answer"));
        assert_eq!(field(&["> a quote"], (0, 9)).text(), Some("> a quote"));
        assert!(field(&["", " Name", "", "> it", "", " enter submit"], (3, 4)).has_dialog());
        // The cursor was left where something was drawn last.
        assert!(field(&["", " Name", "", " → Yes", "   No", ""], (3, 99)).has_dialog());
        // Something else has the keyboard, and hides more than it shows.
        assert_eq!(field(&[""], (9, 99)).area, None);
    }

    /// An extension of omp's may draw the text field in a shape of its own.
    #[test]
    fn a_text_field_in_an_unknown_shape_still_takes_input() {
        let mut look = screens::one("omp-box-insert");
        for row in &mut look.rows {
            *row = row.replace(['╭', '╰'], "┃");
        }
        let field = read("omp", &look, true);
        assert_eq!(field.typing, Typing::Insert);
        let area = field.area.unwrap();
        assert_eq!(
            (usize::from(area.top), area.dialog),
            (look.cursor.row, false)
        );
        assert_eq!(field.text(), None);
        // The shell it starts from is no text field, nor is what stands there
        // before omp draws anything.
        let bar = std::mem::replace(&mut look.cursor.shape, CursorShape::Default);
        assert_eq!(read("omp", &look, true).area, None);
        look.cursor.shape = bar;
        look.title.clear();
        assert_eq!(read("omp", &look, true).area, None);
    }

    #[test]
    fn the_edge_of_opencodes_text_field_alone_is_no_field() {
        let mut look = screens::one("opencode-insert");
        let mut rows = look.rows.iter();
        let edge = rows.position(|row| row.contains("╹▀")).unwrap();
        look.rows.drain(..edge);
        look.cursor.row = 0;
        assert_eq!(read("opencode", &look, false).area, None);
    }

    #[test]
    fn a_menu_shows_its_commands_as_they_are_typed() {
        let read = |name: &str| {
            let look = screens::one(name);
            let agent = screens::agent(name);
            let field = read(agent, &look, screens::vim(name));
            menu(agent, &look, &field)
        };
        let command = |menu: &Menu, name: &str| {
            let found = menu.commands.iter().find(|command| command.name == name);
            found
                .unwrap_or_else(|| panic!("no {name}: {menu:?}"))
                .detail
                .clone()
        };
        let claude = read("claude-menu");
        assert_eq!(claude.mark, Some(0));
        assert_eq!(command(&claude, "/add-dir"), "Add a working directory");
        let narrow = read("claude-narrow-menu");
        assert_eq!(command(&narrow, "/add-dir"), "Add a working directory");
        assert_eq!(command(&narrow, "/changelog"), "View release notes");
        assert_eq!(
            command(&read("claude-full-menu"), "/add-dir"),
            "Add a working directory"
        );
        assert_eq!(read("claude-middle-menu").mark, Some(7));
        let omp = read("omp-middle-menu");
        assert_eq!(omp.commands[0].name, "/guided-goal");
        assert_eq!(command(&omp, "/model"), "Model: local/scripted");
        assert_eq!(
            command(&omp, "/slow"),
            "Toggle slow mode: flex tier on OpenAI/Google; on Anthropic, continue at low priority after the Claude session limit"
        );
        assert_eq!(omp.mark, Some(5));
        let skills = read("omp-skills-menu");
        assert_eq!(command(&skills, "/skill:my-skill"), "A skill of my own");
        assert_eq!(skills.commands.len(), 1);
        // It is the same one however omp looks.
        let first = read("omp-box-menu");
        assert_eq!((first.commands.len(), first.mark), (10, Some(0)));
        for look in [
            "claude",
            "pi",
            "borderless",
            "rule",
            "field",
            "rail",
            "nerd",
            "ascii",
            "fullscreen",
        ] {
            assert_eq!(read(&format!("omp-{look}-menu")), first, "{look}");
        }
        let pi = read("pi-full-menu");
        assert_eq!((pi.commands.len(), pi.mark), (5, Some(0)));
        assert_eq!(command(&pi, "/settings"), "Open settings menu");
        assert_eq!(command(&pi, "/thinking"), "Set thinking level");
        assert_eq!(read("pi-regular-menu"), pi);
        assert_eq!(read("pi-roomy-menu").commands.len(), 10);
        let middle = read("pi-full-middle-menu");
        assert_eq!(middle.commands[middle.mark.unwrap()].name, "/share");
        // Its longest names are cut, and nothing says so.
        let mut look = screens::one("pi-full-menu");
        let settings = look.rows.iter().position(|row| row.starts_with("→ "));
        look.rows[settings.unwrap()] =
            "→ skill:a-name-that-goes-on-and-o  A skill of my own".to_owned();
        let field = super::read("pi", &look, false);
        let cut = menu("pi", &look, &field);
        assert_eq!(
            command(&cut, "/skill:a-name-that-goes-on-and-o…"),
            "A skill of my own"
        );
        let agy = read("agy-main-menu");
        assert_eq!((agy.commands.len(), agy.mark), (5, Some(0)));
        assert_eq!(
            command(&agy, "/add-dir"),
            "Add a directory to the workspace"
        );
        for look in ["full", "vim"] {
            assert_eq!(read(&format!("agy-{look}-menu")), agy, "{look}");
        }
        let middle = read("agy-main-middle-menu");
        assert_eq!(middle.commands[middle.mark.unwrap()].name, "/context");
        // What may follow a command is none.
        assert_eq!(read("agy-main-arguments"), Menu::default());
        let codex = read("codex-middle-menu");
        assert_eq!((codex.commands.len(), codex.mark), (8, Some(7)));
        assert_eq!(
            command(&codex, "/new"),
            "start a new chat during a conversation"
        );
        assert_eq!(
            command(&read("opencode-menu"), "/init"),
            "guided AGENTS.md setup"
        );
        assert_eq!(read("opencode-middle-menu").mark, None);
        // The menu is open before anything is in it.
        let mut look = screens::one("opencode-menu");
        for row in &mut look.rows {
            if row.contains("ctrl+p commands") {
                "   /work/src/relay          5.2K (3%)  ctrl+p commands".clone_into(row);
            } else if row.matches('┃').count() == 2 {
                *row = format!("             ┃{}┃", " ".repeat(74));
            }
        }
        let field = super::read("opencode", &look, false);
        assert!(field.area.unwrap().open);
        assert_eq!(menu("opencode", &look, &field), Menu::default());
        let mut look = screens::one("claude-narrow-menu");
        let bug = look
            .rows
            .iter()
            .position(|row| row.contains("/bug"))
            .unwrap();
        look.rows[bug] = "    …er-permission-prompts  Pre-approve".to_owned();
        let field = super::read("claude", &look, true);
        let cut = menu("claude", &look, &field);
        assert_eq!(command(&cut, "/…er-permission-prompts"), "Pre-approve");
        let mut look = screens::one("grok-middle-menu");
        let fork = look
            .rows
            .iter()
            .position(|row| row.contains("/fork"))
            .unwrap();
        look.rows[fork] = "      /fork configure|enable|s… Branch the session".to_owned();
        let field = super::read("grok", &look, false);
        assert_eq!(
            command(&menu("grok", &look, &field), "/fork"),
            "Branch the session"
        );
        let grok = read("grok-middle-menu");
        assert_eq!(command(&grok, "/plan"), "Enter plan mode");
        assert_eq!(
            command(&grok, "/resume"),
            "Resume a previous session by id or name, or pick one"
        );
        // What goes on in a second row is no command, whatever it begins
        // with, and neither is the end of one that scrolled away.
        let mut look = screens::one("grok-middle-menu");
        let row = |look: &Look, word: &str| look.rows.iter().position(|r| r.contains(word));
        let resume = row(&look, "/resume").unwrap();
        look.rows[resume + 1] = look.rows[resume + 1].replace("one", "/foo).");
        let models = row(&look, "/models").unwrap();
        look.rows.swap(models, resume + 1);
        let field = super::read("grok", &look, false);
        let grok = menu("grok", &look, &field);
        assert_eq!(grok.commands[0].name, "/context");
        assert!(grok.commands.iter().all(|command| command.name != "/foo)."));
        for (name, look) in screens::all() {
            let agent = screens::agent(&name);
            let field = super::read(agent, &look, screens::vim(&name));
            let shows = !menu(agent, &look, &field).commands.is_empty();
            assert_eq!(shows, name.ends_with("menu"), "{name}");
        }
    }

    #[test]
    fn claude_code_without_its_vim_mode_is_never_in_normal_mode() {
        for (name, look) in screens::all() {
            if screens::agent(&name) == "claude" {
                let field = read("claude", &look, false);
                let marked = look.rows.iter().any(|row| row.contains("-- VISUAL --"));
                assert_eq!(field.typing == Typing::Normal, marked, "{name}");
            }
        }
    }

    #[test]
    fn claude_code_says_nothing_of_a_mode_when_its_hints_are_gone() {
        // In Insert mode too, a warning takes the place of the whole row.
        let mut look = screens::one("claude-insert");
        look.rows[8] = "  Press Ctrl-C again to exit".to_owned();
        assert_eq!(read("claude", &look, true).typing, Typing::Plain);
    }

    #[test]
    fn turning_claude_codes_vim_mode_off_ends_normal_mode() {
        let mut look = screens::one("claude-done");
        look.rows[27] = "  ⏸ manual mode on · ? for shortcuts".to_owned();
        look.rows[20] = "  ⎿  Set Editor mode to normal".to_owned();
        let field = read("claude", &look, true);
        assert_eq!((field.typing, field.vim), (Typing::Plain, Some(false)));
        // Started in it by the command line, it stays on.
        look.rows[20] += " · command line arguments override what you save here";
        assert_eq!(read("claude", &look, true).typing, Typing::Normal);
    }

    #[test]
    fn what_is_typed_is_not_taken_for_the_mode() {
        let mut look = screens::one("codex-plain-text");
        look.rows[26] = "› switch to  NORMAL".to_owned();
        assert_eq!(read("codex", &look, false).typing, Typing::Plain);
        let mut look = screens::one("omp-plain-text");
        look.rows[12] = "╰─ > NORMAL >".to_owned();
        assert_eq!(read("omp", &look, false).typing, Typing::Plain);
    }
}
