//! The lists opencode opens to pick a model or an effort from.

use mphant_term::{Run, Screen};

/// A list with a field to search in.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct List {
    pub title: String,
    pub search: String,
    /// The row that enter picks, and what stands at its right.
    pub marked: String,
    pub beside: String,
}

/// The text of a row between two columns, of the runs that `count`.
fn between(row: &[Run], from: usize, to: usize, count: impl Fn(&Run) -> bool) -> String {
    let mut at = 0;
    let mut text = String::new();
    for run in row {
        let start = at;
        at += run.cells;
        if start >= from && start < to && count(run) {
            text.push_str(&run.text);
        }
    }
    text
}

/// Reads the list on opencode's screen: a panel on a ground of its own over
/// the middle of whatever is there, its first row `Select model … esc`. The
/// marked row alone stands on another ground in it.
pub(crate) fn list(screen: &Screen) -> Option<List> {
    let rows = usize::from(screen.size().rows);
    let above = screen.total().saturating_sub(screen.rows().len());
    let line = |row: usize| screen.line(above + row);
    let (top, title, ground, from, to) = (0..rows).find_map(|row| {
        let line = line(row);
        let first = line
            .iter()
            .position(|run| run.text.trim().starts_with("Select "))?;
        let ground = line[first].bg;
        // The panel reaches as far as its ground does.
        let left = line[..first]
            .iter()
            .rev()
            .take_while(|run| run.bg == ground);
        let begin = first - left.count();
        let len = line[begin..]
            .iter()
            .take_while(|run| run.bg == ground)
            .count();
        let cells = |runs: &[Run]| runs.iter().map(|run| run.cells).sum::<usize>();
        let from = cells(&line[..begin]);
        let to = from + cells(&line[begin..begin + len]);
        let text = between(&line, from, to, |_| true);
        let title = text.trim().strip_suffix("esc")?.trim().to_owned();
        Some((row, title, ground, from, to))
    })?;
    let search = between(&line(top + 2), from, to, |_| true)
        .trim()
        .to_owned();
    let marked = (top + 3..rows).find_map(|row| {
        let text = between(&line(row), from, to, |run| run.bg != ground);
        let text = text.trim().trim_start_matches('●').trim().to_owned();
        (!text.is_empty()).then_some(text)
    });
    let marked = marked.unwrap_or_default();
    let (marked, beside) = marked.split_once("  ").unwrap_or((&marked, ""));
    Some(List {
        title,
        search,
        marked: marked.to_owned(),
        beside: beside.trim().to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use mphant_term::Size;

    use super::*;

    #[test]
    fn the_marked_row_is_told_from_what_is_searched_and_what_is_behind() {
        let mut screen = Screen::new(Size { cols: 60, rows: 9 }, 9, true);
        let (behind, panel) = ("\x1b[48;2;4;4;4m", "\x1b[48;2;20;20;20m");
        let marked = "\x1b[48;2;250;178;131m";
        let row = |text: &str| {
            format!("{behind}word word {panel}  {text}{panel}  {behind} word word\r\n")
        };
        let rows = [
            row("Select model               esc"),
            row("                              "),
            row("Thinker                       "),
            row("                              "),
            row("Thinker Mini             Local"),
            row(&format!("{marked}● Thinker            Local Zen")),
        ];
        screen.feed(format!("\x1b[H{}", rows.concat()).as_bytes());
        let read = list(&screen).unwrap();
        assert_eq!((&*read.title, &*read.search), ("Select model", "Thinker"));
        assert_eq!((&*read.marked, &*read.beside), ("Thinker", "Local Zen"));
        screen.feed(b"\x1b[H\x1b[2JSelect model for this");
        assert_eq!(list(&screen), None);
    }
}
