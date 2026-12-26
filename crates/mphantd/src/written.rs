//! What an agent is writing, as text, from the rows of its screen.
//!
//! For harnesses that tell it no other way, and those the user started
//! himself. A terminal shows an answer wrapped, indented and in colours:
//! [`last`] finds the rows of the latest text among what was written since
//! the last prompt, [`Kept`] remembers those that scroll away, and
//! [`markdown`] makes out what the text was. The transcript's own message
//! takes its place in the end, which [`same`] recognizes.

use mphant_term::{Color, Run};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

pub(crate) type Row = Vec<Run>;

/// Rows of one text that are kept. Only their end is ever looked at again.
const ROWS: usize = 2000;
/// Rows at the end of a text that may still change: a word that has no room
/// any more moves into the next one.
const LOOSE: usize = 3;
/// Letters by which a text is known again.
const HEAD: usize = 40;

/// The text a screen shows last.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Block {
    /// Without the harness's marks and its margin.
    pub rows: Vec<Row>,
    /// It is all there: nothing of it scrolled away.
    pub whole: bool,
    /// Something else stands below it already.
    pub over: bool,
}

/// What a row is to the text it stands in.
enum Kind {
    Blank,
    /// A text begins in it, behind a mark of so many cells.
    Begins(usize),
    /// It is part of a text, behind a margin of so many cells.
    Goes(usize),
    /// The harness's own, within a text.
    Drawn,
    /// Something else: a tool call, its output, how long it took.
    Other,
}

/// The latest text in `rows`, which `agent` wrote since the last prompt.
/// `prompt`: that stands right above them.
pub(crate) fn last(agent: &str, rows: &[Row], cols: usize, prompt: bool) -> Option<Block> {
    // Only its mark tells where a text begins.
    let marked = matches!(agent, "claude" | "codex");
    // Whether a row that begins one is seen to.
    let mut seen = prompt && !marked;
    let mut other = false;
    // Where the latest text begins, and whether that is its beginning.
    let mut start: Option<(usize, bool)> = None;
    let mut end = 0;
    let mut over = false;
    let mut fenced = false;
    let mut before_blank = true;
    let mut kinds = Vec::with_capacity(rows.len());
    // pi's `outputPad` takes the margin away.
    let begins = |row: &Row| row.first().is_some_and(|run| !run.text.starts_with(' '));
    let margin = usize::from(agent == "pi" && !rows.iter().any(begins));
    for (at, row) in rows.iter().enumerate() {
        let next = rows.get(at + 1);
        let kind = match agent {
            _ if aside(row, cols) => Kind::Drawn,
            "claude" => claude(row, next, before_blank),
            "codex" => codex(row),
            "omp" => omp(row, &mut fenced),
            "opencode" => opencode(row),
            "grok" => grok(row),
            "pi" => pi(row, margin),
            _ => return None,
        };
        before_blank = matches!(kind, Kind::Blank);
        match kind {
            Kind::Blank | Kind::Drawn => {}
            Kind::Begins(_) => {
                start = Some((at, true));
                end = at;
                over = false;
            }
            // Below something else it needs a mark, where there are marks.
            Kind::Goes(_) if marked && other => {}
            Kind::Goes(_) => {
                if start.is_none() || over {
                    start = Some((at, seen));
                    over = false;
                }
                end = at;
            }
            Kind::Other => {
                over = start.is_some();
                seen = !marked;
            }
        }
        match kind {
            Kind::Begins(_) => other = false,
            Kind::Other => other = true,
            _ => {}
        }
        kinds.push(kind);
    }
    let (start, whole) = start?;
    // It keeps the prompt on show while what is below that scrolls.
    let whole = match agent {
        "grok" => before_time(&rows[start]).is_some(),
        _ => whole,
    };
    let rows: Vec<Row> = (start..=end)
        .filter_map(|at| match kinds[at] {
            Kind::Blank => Some(Row::new()),
            Kind::Begins(cells) | Kind::Goes(cells) => {
                let mut row = behind(&rows[at], cells);
                if agent == "grok"
                    && let Some(cells) = before_time(&row)
                {
                    keep_cells(&mut row, cells);
                }
                Some(row)
            }
            Kind::Drawn | Kind::Other => None,
        })
        .collect();
    // Far to the right is output whose beginning scrolled away.
    let output = marked
        && !whole
        && rows
            .iter()
            .filter(|row| !row.is_empty())
            .all(|row| indent(row) >= 3);
    let shows = rows.iter().any(|row| !row.is_empty());
    (shows && !output).then_some(Block { rows, whole, over })
}

/// A hint at the right that has nothing to do with the text.
fn aside(row: &Row, cols: usize) -> bool {
    let shown = || row.iter().filter(|run| !run.text.trim().is_empty());
    indent(row) > cols / 3 && shown().any(grey) && indent(row) > 0
}

/// `⏺ ` in front of a text and of a tool call alike, with a sign on Linux
/// that has the terminal's height; the rest two columns in. The mark of a
/// text has the text's colour.
fn claude(row: &Row, next: Option<&Row>, after_blank: bool) -> Kind {
    let text = plain(row);
    if text.is_empty() {
        return Kind::Blank;
    }
    if text.starts_with(['⏺', '●']) {
        let below = next.is_some_and(|next| plain(next).starts_with("  ⎿"));
        let mark = &row[0];
        let quiet = grey(mark) || chromatic(mark.fg);
        return match below || quiet {
            true => Kind::Other,
            false => Kind::Begins(2),
        };
    }
    let Some(inner) = text.strip_prefix("  ") else {
        return Kind::Other;
    };
    // The mark in front of a call that runs comes and goes.
    let below = next.is_some_and(|next| plain(next).starts_with("  ⎿"));
    // `  Ran 1 shell command`, `  Running 1 shell command…`, where calls
    // were folded into a line.
    let mut shown = row.iter().filter(|run| !run.text.trim().is_empty());
    let counted = shown.clone().nth(1).is_some_and(|run| {
        let number = run.text.trim();
        run.bold && !number.is_empty() && number.chars().all(|c| c.is_ascii_digit())
    });
    let folded = inner.starts_with(char::is_uppercase) && (counted || shown.all(grey));
    match after_blank && (below || folded) || inner.trim_start().starts_with('⎿') {
        true => Kind::Other,
        false => Kind::Goes(2),
    }
}

/// `• ` in front of a text, and of most else: calls begin with a bold word,
/// thoughts are faint.
fn codex(row: &Row) -> Kind {
    let text = plain(row);
    if text.is_empty() {
        return Kind::Blank;
    }
    let shown = |run: &&Run| !run.text.trim().is_empty();
    if let Some(inner) = text.strip_prefix('•') {
        const DOES: &[&str] = &[
            "Ran",
            "Running",
            "Explored",
            "Exploring",
            "Edited",
            "Editing",
            "Added",
            "Deleted",
            "Called",
            "Calling",
            "Searched",
            "Searching",
            "Viewed",
            "Updated",
            "Proposed",
            "Waited",
            "Waiting",
            "Working",
            "You",
        ];
        let rest = behind(row, 2);
        let bold = rest.iter().find(shown).is_some_and(|run| run.bold);
        let word = inner.trim_start().split(' ').next().unwrap_or_default();
        let faint = rest.iter().any(|run| shown(&run)) && rest.iter().filter(shown).all(|r| r.dim);
        return match bold && DOES.contains(&word) || faint {
            true => Kind::Other,
            false => Kind::Begins(2),
        };
    }
    let Some(inner) = text.strip_prefix("  ") else {
        return Kind::Other;
    };
    match inner.trim_start().starts_with(['▸', '▾', '└', '│']) {
        true => Kind::Other,
        false => Kind::Goes(2),
    }
}

/// A text one column in, its code at the edge between the fences as they
/// were written. Calls are boxes.
fn omp(row: &Row, fenced: &mut bool) -> Kind {
    let text = plain(row);
    if text.starts_with("```") {
        *fenced = !*fenced;
        return Kind::Goes(0);
    }
    if *fenced {
        return Kind::Goes(0);
    }
    if text.is_empty() {
        return Kind::Blank;
    }
    let Some(inner) = text.strip_prefix(' ') else {
        return Kind::Other;
    };
    // The set `nerd` has a font's own signs.
    let sign = |c: char| {
        "⏱✔✘✓✗⏺●○⋯".contains(c) || matches!(c, '\u{e000}'..='\u{f8ff}' | '\u{f0000}'..='\u{ffffd}')
    };
    let call = inner.trim_start().starts_with(sign);
    match call {
        true => Kind::Other,
        false => Kind::Goes(1),
    }
}

/// A text five columns in. Calls stand beside a bar, or are a row that
/// begins with a sign.
fn opencode(row: &Row) -> Kind {
    let text = plain(row);
    if text.is_empty() {
        return Kind::Blank;
    }
    let Some(inner) = text.strip_prefix("     ") else {
        return Kind::Other;
    };
    let mut signs = inner.chars();
    let sign = signs.next().filter(|_| signs.next() == Some(' '));
    let call = sign.is_some_and(|sign| "▣→←✱⚙⚡◈◇◆✓✗✔✘~%#$".contains(sign))
        && !behind(row, 5).first().is_some_and(|run| run.bold);
    match call || inner.starts_with('┃') {
        true => Kind::Other,
        false => Kind::Goes(5),
    }
}

/// A text five columns in; `◆` in front of a call. Below a table or code is
/// a row to copy it with.
fn grok(row: &Row) -> Kind {
    let text = plain(row);
    let inner = text.trim_start();
    if inner.is_empty() {
        return Kind::Blank;
    }
    if matches!(inner, "▲" | "▼") || inner.starts_with("◇ ") && inner.contains("[Copy") {
        return Kind::Drawn;
    }
    const SAYS: &[&str] = &["Worked for ", "Thought for ", "Thinking", "Turn "];
    let own =
        SAYS.iter().any(|says| inner.starts_with(says)) && behind(row, 5).first().is_some_and(grey);
    match own || inner.starts_with('◆') || !text.starts_with("     ") {
        true => Kind::Other,
        false => Kind::Goes(5),
    }
}

/// A text behind a margin of so many cells. Calls and what came of them stand
/// on a ground of their own, thoughts are grey and italic, and errors have the
/// colour of those.
fn pi(row: &Row, margin: usize) -> Kind {
    if row.first().is_some_and(|run| run.bg != Color::Default) {
        return Kind::Other;
    }
    let text = plain(row);
    if text.is_empty() {
        return Kind::Blank;
    }
    let mut shown = row.iter().filter(|run| !run.text.trim().is_empty());
    let thought = shown.clone().all(|run| run.italic && grey(run));
    let inner = text.trim_start();
    let own = inner.starts_with("Error: ") || inner == "Operation aborted";
    match thought || own && shown.all(|run| chromatic(run.fg)) {
        true => Kind::Other,
        false => Kind::Goes(margin),
    }
}

/// The cells of a row in front of the time that Grok has at the right of the
/// first row of each text. None for another row.
fn before_time(row: &Row) -> Option<usize> {
    let text = plain(row);
    let (before, time) = text.rsplit_once("   ")?;
    let clock = time.trim_end_matches(" AM").trim_end_matches(" PM");
    let (hour, minute) = clock.split_once(':')?;
    let digits = |part: &str| (1..=2).contains(&part.len()) && part.parse::<u8>().is_ok();
    (digits(hour) && digits(minute)).then(|| before.trim_end().width())
}

// ── Rows ───────────────────────────────────────────────────────────────

/// What a row shows, without the blanks at its end.
fn plain(row: &[Run]) -> String {
    let mut text: String = row.iter().map(|run| run.text.as_str()).collect();
    text.truncate(text.trim_end().len());
    text
}

fn indent(row: &[Run]) -> usize {
    let text = plain(row);
    text.len() - text.trim_start_matches(' ').len()
}

/// The row from its cell `from` on, without the blanks at its end.
fn behind(row: &[Run], from: usize) -> Row {
    let mut at = 0;
    let mut rest = Row::new();
    for run in row {
        let mut run = run.clone();
        if at < from {
            let mut skip = 0;
            while at < from
                && let Some(c) = run.text[skip..].chars().next()
            {
                skip += c.len_utf8();
                let cells = c.width().unwrap_or(0);
                at += cells;
                run.cells = run.cells.saturating_sub(cells);
            }
            run.text.drain(..skip);
        } else {
            at += run.cells;
        }
        if !run.text.is_empty() {
            rest.push(run);
        }
    }
    let cells = plain(&rest).width();
    keep_cells(&mut rest, cells);
    rest
}

/// Leaves only the first `cells` cells.
fn keep_cells(row: &mut Row, cells: usize) {
    let mut at = 0;
    row.retain_mut(|run| {
        if at >= cells {
            return false;
        }
        let mut end = 0;
        for (start, c) in run.text.char_indices() {
            let wide = c.width().unwrap_or(0);
            if at >= cells && wide > 0 {
                break;
            }
            at += wide;
            end = start + c.len_utf8();
        }
        run.text.truncate(end);
        run.cells = run.text.width();
        !run.text.is_empty()
    });
}

/// How far apart a colour's parts are, and how bright it is.
fn tone(color: Color) -> Option<(u8, u8)> {
    let Color::Rgb(r, g, b) = color else {
        return None;
    };
    let mean = (u16::from(r) + u16::from(g) + u16::from(b)) / 3;
    Some((r.max(g).max(b) - r.min(g).min(b), mean as u8))
}

/// Whether a run is drawn less clearly than text is.
fn grey(run: &Run) -> bool {
    run.dim
        || run.fg == Color::Indexed(8)
        || tone(run.fg).is_some_and(|(spread, mean)| spread < 32 && (70..=190).contains(&mean))
}

fn chromatic(color: Color) -> bool {
    matches!(color, Color::Indexed(1..=6 | 9..=14))
        || tone(color).is_some_and(|(spread, _)| spread >= 32)
}

// ── What scrolls away ──────────────────────────────────────────────────

/// The rows of a text as far as they were seen.
#[derive(Default)]
pub(crate) struct Kept(Vec<Row>);

impl Kept {
    pub fn rows(&self) -> &[Row] {
        &self.0
    }

    /// Whether `block` is this text, further on or the same. `over`: this one
    /// was complete.
    pub fn goes_on(&self, block: &Block, over: bool) -> bool {
        if !block.whole {
            return !over || self.meets(&block.rows).is_some();
        }
        let head = |rows: &[Row]| letters(&rows[..rows.len().min(LOOSE)]);
        let (was, is) = (head(&self.0), head(&block.rows));
        let (had, has) = (was.chars().count(), is.chars().count());
        let len = had.min(has).min(HEAD);
        // A complete text does not begin again: this is the next one. While
        // it is drawn anew its end may be missing for a moment.
        let begins = over && !block.over && has < had / 2;
        !begins && was.chars().take(len).eq(is.chars().take(len))
    }

    /// Whether `block` shows where it follows on what was seen.
    pub fn follows(&self, block: &Block) -> bool {
        block.whole || self.0.is_empty() || self.meets(&block.rows).is_some()
    }

    /// Takes over what `block` shows of this text.
    pub fn take(&mut self, block: Block) {
        if block.whole {
            self.0 = block.rows;
            return;
        }
        match self.meets(&block.rows) {
            Some((at, cells)) => {
                self.0.truncate(at + usize::from(cells > 0));
                if cells > 0
                    && let Some(cut) = self.0.last_mut()
                {
                    keep_cells(cut, cells);
                }
            }
            None if self.0.last().is_some_and(|row| !row.is_empty()) => self.0.push(Row::new()),
            None => {}
        }
        self.0.extend(block.rows);
        let over = self.0.len().saturating_sub(ROWS);
        self.0.drain(..over);
    }

    /// Where in the kept rows `rows` begin, if they share some: in which one,
    /// and at which cell of it.
    fn meets(&self, rows: &[Row]) -> Option<(usize, usize)> {
        let kept: Vec<String> = self.0.iter().map(|row| plain(row)).collect();
        let now: Vec<String> = rows.iter().map(|row| plain(row)).collect();
        // A table at the end is laid out anew as it grows.
        let group = kept
            .iter()
            .rposition(String::is_empty)
            .map_or(0, |at| at + 1);
        let loose = match boxed(&kept[group..]) {
            true => group,
            false => kept.len().saturating_sub(LOOSE),
        };
        let fits = |&at: &usize| {
            let mut both = kept[at..].iter().zip(&now).enumerate();
            kept[at] == now[0] && both.all(|(row, (was, is))| was == is || at + row >= loose)
        };
        if let Some(at) = (0..kept.len()).find(fits) {
            return Some((at, 0));
        }
        // The terminal has another width since: its letters are the same.
        let head: String = letters(rows).chars().take(HEAD / 2).collect();
        if head.chars().count() < HEAD / 2 {
            return None;
        }
        let all = letters(&self.0);
        let mut left = all[..all.find(&head)?].chars().count();
        for (at, text) in kept.iter().enumerate() {
            let has = text.chars().filter(|c| c.is_alphanumeric()).count();
            if left >= has {
                left -= has;
                continue;
            }
            // They may begin in the middle of this one.
            let mut cells = 0;
            for c in text.chars() {
                if left == 0 {
                    break;
                }
                left -= usize::from(c.is_alphanumeric());
                cells += c.width().unwrap_or(0);
            }
            return Some((at, cells));
        }
        None
    }
}

fn letters(rows: &[Row]) -> String {
    rows.iter()
        .flat_map(|row| row.iter())
        .flat_map(|run| run.text.chars())
        .filter(|c| c.is_alphanumeric())
        .collect()
}

/// Whether `own`, as the harness wrote it down, is the text that `seen` is
/// the beginning of, or a part.
pub(crate) fn same(seen: &str, own: &str) -> bool {
    let letters = |text: &str, most: usize| -> String {
        let letters = text.chars().filter(|c| c.is_alphanumeric());
        letters.take(most).collect()
    };
    let head = letters(seen, HEAD);
    if head.is_empty() {
        return seen.trim().is_empty() || own.trim_start().starts_with(seen.trim());
    }
    // What a fence says of the code in it is not on the screen.
    let told = own
        .lines()
        .filter(|line| !line.trim_start().starts_with("```"));
    let own = letters(&told.collect::<Vec<_>>().join("\n"), usize::MAX);
    match head.chars().count() < HEAD / 2 {
        true => own.starts_with(&head),
        false => own.contains(&head),
    }
}

// ── Rows to Markdown ───────────────────────────────────────────────────

/// How many cells a row of a text has at most, behind its margin, in a
/// terminal of `cols` columns.
fn room(agent: &str, cols: usize) -> usize {
    cols.saturating_sub(match agent {
        "omp" => 2,
        "opencode" => 9,
        "grok" => 20,
        _ => 2,
    })
}

/// A line of the text as it was written, however many rows it took.
struct Written {
    /// `- `, `2. `, `> `, with what it is indented by.
    lead: String,
    runs: Row,
}

/// How a harness draws a text.
#[derive(Clone, Copy)]
struct Style {
    room: usize,
    /// The colour of plain words.
    base: Color,
    /// Inline code is bold, and a block of it has a ground of its own.
    /// Elsewhere what is bold may have a colour, and code has several.
    bold_code: bool,
    /// Headings are bold and have no colour of their own.
    plain_heads: bool,
}

/// The text that `agent` shows as `rows` in a terminal of `cols` columns:
/// its wrapped lines put together, bold, italic and inline code marked, and
/// tables and code between fences.
pub(crate) fn markdown(agent: &str, rows: &[Row], cols: usize) -> String {
    let style = Style {
        room: room(agent, cols),
        base: base(rows),
        bold_code: agent == "grok",
        plain_heads: agent == "claude",
    };
    let mut out = String::new();
    let mut lists: Vec<(usize, usize)> = Vec::new();
    let mut at = 0;
    // What the piece before was, to put two of code into one.
    let mut code = false;
    while at < rows.len() {
        if rows[at].is_empty() {
            at += 1;
            continue;
        }
        if plain(&rows[at]).starts_with("```") {
            let close = (at + 1..rows.len()).find(|&row| plain(&rows[row]) == "```");
            let end = close.unwrap_or(rows.len());
            let mut inner: Vec<String> = rows[at + 1..end].iter().map(|row| plain(row)).collect();
            // pi's `codeBlockIndent`.
            let indented = |line: &String| line.is_empty() || line.starts_with("  ");
            if agent == "pi" && inner.iter().all(indented) {
                let cut = |line: &mut String| drop(line.drain(..2.min(line.len())));
                inner.iter_mut().for_each(cut);
            }
            part(
                &mut out,
                &format!("{}\n{}\n```", plain(&rows[at]), inner.join("\n")),
            );
            at = end + 1;
            code = false;
            continue;
        }
        let end = (at..rows.len())
            .find(|&row| rows[row].is_empty() || plain(&rows[row]).starts_with("```"))
            .unwrap_or(rows.len());
        let group = &rows[at..end];
        at = end;
        let texts: Vec<String> = group.iter().map(|row| plain(row)).collect();
        if let [only] = &texts[..]
            && only.chars().count() >= 3
            && only.chars().all(|c| matches!(c, '─' | '━' | '-'))
        {
            part(&mut out, "---");
            code = false;
        } else if boxed(&texts) || is_code(group, &texts, style) {
            let margin = group.iter().map(|row| indent(row)).min().unwrap_or(0);
            let inner: Vec<&str> = texts.iter().map(|text| &text[margin..]).collect();
            let table = boxed(&texts);
            if code && !table && out.ends_with("\n```") {
                out.truncate(out.len() - 4);
                out.push_str(&format!("\n\n{}\n```", texts.join("\n")));
            } else {
                part(&mut out, &format!("```\n{}\n```", inner.join("\n")));
            }
            code = !table;
        } else {
            part(&mut out, &lines(group, style, &mut lists));
            code = false;
        }
    }
    out
}

fn part(out: &mut String, text: &str) {
    if !out.is_empty() {
        out.push_str("\n\n");
    }
    out.push_str(text);
}

/// The colour text has: the terminal's own wherever that is used at all.
fn base(rows: &[Row]) -> Color {
    let mut found: Vec<(Color, usize)> = Vec::new();
    for run in rows.iter().flatten() {
        let letters = run.text.chars().filter(|c| c.is_alphanumeric()).count();
        if letters == 0 || run.bold {
            continue;
        }
        match found.iter_mut().find(|(color, _)| *color == run.fg) {
            Some((_, count)) => *count += letters,
            None => found.push((run.fg, letters)),
        }
    }
    if found.iter().any(|(color, _)| *color == Color::Default) {
        return Color::Default;
    }
    let most = found.into_iter().max_by_key(|(_, count)| *count);
    most.map_or(Color::Default, |(color, _)| color)
}

/// A table, or whatever is drawn with lines.
fn boxed(texts: &[String]) -> bool {
    let line = |c: char| ('\u{2500}'..='\u{257f}').contains(&c);
    texts.iter().any(|text| {
        let mut signs = text.chars().filter(|c| !c.is_whitespace());
        let first = signs.next();
        let ruled = first.is_some_and(line) && signs.clone().all(line) && signs.next().is_some();
        ruled || text.trim_start().starts_with('│') && text.matches('│').count() > 1
    })
}

/// Code has its words in several colours, a ground of its own, or rows that
/// are indented without a sign in front of them.
fn is_code(group: &[Row], texts: &[String], style: Style) -> bool {
    let colours = |row: &Row| {
        let mut seen: Vec<Color> = Vec::new();
        for run in &row[usize::from(marker(&plain(row)).is_some())..] {
            let marked = run.underline || run.bold || run.italic || is_address(run);
            let plain = run.text.trim().is_empty() || run.fg == style.base;
            if !plain && !marked && !seen.contains(&run.fg) {
                seen.push(run.fg);
            }
        }
        seen.len() > 1
    };
    let ground = |row: &Row| {
        let mut shown = row.iter().filter(|run| !run.text.trim().is_empty());
        let first = shown.next().map(|run| run.bg);
        first.filter(|bg| shown.all(|run| run.bg == *bg))
    };
    let has_ground = |row: &Row| match ground(row) {
        // The rest of the screen may have one as well.
        Some(Color::Rgb(r, g, b)) => row
            .iter()
            .any(|run| run.text.trim().is_empty() && run.bg != Color::Rgb(r, g, b)),
        _ => false,
    };
    let listed = texts.iter().any(|text| marker(text).is_some());
    let first = group.first().map_or(0, |row| indent(row));
    let stepped = !listed && group.iter().any(|row| indent(row) != first);
    !style.bold_code && group.iter().any(colours) || group.iter().all(has_ground) || stepped
}

/// Where a link leads, which may have a colour of its own.
fn is_address(run: &Run) -> bool {
    let text = run.text.trim_start().trim_start_matches('(');
    text.starts_with("http")
}

/// The sign in front of a list's item or a quoted line: where the text
/// begins behind it, and what it is in Markdown.
fn marker(text: &str) -> Option<(usize, String)> {
    let inner = text.trim_start();
    let at = text.len() - inner.len();
    for sign in ["- ", "• ", "* ", "◦ ", "▪ "] {
        if inner.starts_with(sign) {
            return Some((at + sign.len(), "- ".to_owned()));
        }
    }
    for sign in ["│ ", "▎ ", "▏ ", "▌ ", "> "] {
        if inner.starts_with(sign) {
            return Some((at + sign.len(), "> ".to_owned()));
        }
    }
    let digits = inner.len() - inner.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let rest = &inner[digits..];
    ((1..=9).contains(&digits) && (rest.starts_with(". ") || rest.starts_with(") ")))
        .then(|| (at + digits + 2, inner[..digits + 2].to_owned()))
}

/// Paragraphs, headings and lists: what is one line in them.
fn lines(group: &[Row], style: Style, lists: &mut Vec<(usize, usize)>) -> String {
    let mut written: Vec<Written> = Vec::new();
    let mut before: Option<usize> = None;
    for row in group {
        let text = plain(row);
        let indent = indent(row);
        let marked = marker(&text);
        let quote = marked.as_ref().is_some_and(|(_, sign)| sign == "> ");
        let cells = marked
            .as_ref()
            .map_or(indent, |(end, _)| text[..*end].width());
        let runs = behind(row, cells);
        let end = text.width();
        let joined = before.and_then(|end| wrapped(end, style.room, indent, text.trim_start()));
        // A quote has its sign in every row.
        let goes_on = match &marked {
            Some(_) => quote && written.last().is_some_and(|line| line.lead.ends_with("> ")),
            None => true,
        };
        before = Some(end);
        if let (true, Some(space), Some(line)) = (goes_on, joined, written.last_mut()) {
            join(&mut line.runs, runs, space);
            continue;
        }
        if marked.is_none() && indent == 0 && written.is_empty() {
            lists.clear();
        }
        let mut lead = String::new();
        match marked {
            Some((_, sign)) => {
                while lists.pop_if(|(at, _)| *at >= indent).is_some() {}
                lead = " ".repeat(lists.iter().map(|(_, wide)| wide).sum());
                if !quote {
                    lists.push((indent, sign.len()));
                }
                lead.push_str(&sign);
            }
            // Within the item it stands under.
            None => lead.push_str(&" ".repeat(lists.iter().map(|(_, wide)| wide).sum())),
        }
        written.push(Written { lead, runs });
    }
    let mut out = String::new();
    for line in &written {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&line.lead);
        out.push_str(&inline(&line.runs, style, &line.lead));
    }
    out
}

/// Whether a row that ended at `end` was only cut for want of room before
/// the one that begins with `next`, and then whether a blank stood there.
fn wrapped(end: usize, room: usize, indent: usize, next: &str) -> Option<bool> {
    let first = next.chars().next()?;
    if first.width() == Some(2) {
        // It may break anywhere, or only behind a sentence's part.
        let run: usize = next
            .chars()
            .take_while(|c| c.width() == Some(2) && !matches!(c, '、' | '。'))
            .filter_map(|c| c.width())
            .sum();
        return (end + run > room).then_some(false);
    }
    let word = next.split(' ').next().unwrap_or_default().width();
    if end + 1 + word <= room {
        return None;
    }
    // Only a word that has no room in a row of its own is cut.
    Some(end < room || indent + word < room / 2)
}

fn join(line: &mut Row, more: Row, blank: bool) {
    let wide = |c: Option<char>| c.is_some_and(|c| c.width() == Some(2));
    let last = line.last().and_then(|run| run.text.chars().next_back());
    let next = more.first().and_then(|run| run.text.chars().next());
    if blank
        && !(wide(last) && wide(next))
        && let Some(run) = line.last_mut()
    {
        run.text.push(' ');
    }
    line.extend(more);
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
struct Look {
    bold: bool,
    italic: bool,
    strike: bool,
    code: bool,
}

/// A line's runs with what sets them apart marked, and everything else that
/// would be read as a mark escaped.
fn inline(runs: &[Run], style: Style, lead: &str) -> String {
    let Style {
        base,
        bold_code,
        plain_heads,
        ..
    } = style;
    let shown = |run: &&Run| !run.text.trim().is_empty();
    let all = |has: fn(&Run) -> bool| runs.iter().filter(shown).all(has);
    let text = plain(runs);
    // A heading is bold as a whole and has a colour of its own. Codex leaves
    // its signs.
    let whole_bold = all(|run| run.bold);
    let level = text.len() - text.trim_start_matches('#').len();
    let signed = whole_bold && (1..=6).contains(&level) && text[level..].starts_with(' ');
    let coloured = runs.iter().filter(shown).all(|run| run.fg != base);
    if whole_bold && !lead.contains(['-', '.', ')', '>']) && !text.is_empty() {
        if signed {
            return format!("{} {}", &text[..level], escaped(text[level..].trim()));
        }
        let sentence = text.ends_with(['.', ':', '。', '：', '、']);
        if coloured || plain_heads && !sentence {
            return format!("## {}", escaped(&text));
        }
    }
    let quoted_italic = lead.ends_with("> ") && all(|run| run.italic);
    let mut pieces: Vec<(Look, String)> = Vec::new();
    for run in runs {
        let other = run.fg != base && !run.underline && !run.dim && !is_address(run);
        let quoted = lead.ends_with("> ") && coloured;
        let code = other && run.bold == bold_code && !run.italic && !quoted;
        let look = Look {
            bold: run.bold && !code,
            italic: run.italic && !quoted_italic,
            strike: run.strike,
            code,
        };
        if run.text.trim().is_empty()
            && let Some((_, last)) = pieces.last_mut()
        {
            last.push_str(&run.text);
            continue;
        }
        match pieces.last_mut() {
            Some((before, text)) if *before == look => text.push_str(&run.text),
            _ => pieces.push((look, run.text.clone())),
        }
    }
    let mut out = String::new();
    for (at, (look, text)) in pieces.iter().enumerate() {
        let inner = text.trim();
        if *look == Look::default() || inner.is_empty() {
            out.push_str(&escaped(text));
            continue;
        }
        let start = text.len() - text.trim_start().len();
        out.push_str(&text[..start]);
        if look.code {
            let mark = if inner.contains('`') { "``" } else { "`" };
            out.push_str(&format!("{mark}{inner}{mark}"));
        } else {
            let mut mark = String::new();
            for (on, sign) in [(look.strike, "~~"), (look.bold, "**"), (look.italic, "*")] {
                mark.push_str(if on { sign } else { "" });
            }
            let after = text[start + inner.len()..].chars().next();
            let after = after.or_else(|| pieces.get(at + 1)?.1.chars().next());
            let reads = |beside: Option<char>, edge: Option<char>| {
                edge.is_none_or(char::is_alphanumeric)
                    || beside.is_none_or(|c| !c.is_alphanumeric())
            };
            let marks = reads(out.chars().next_back(), inner.chars().next())
                && reads(after, inner.chars().next_back());
            if marks {
                out.push_str(&mark);
            }
            out.push_str(&escaped(inner));
            if marks {
                out.extend(mark.chars().rev());
            }
        }
        out.push_str(&text[start + inner.len()..]);
    }
    let out = out.trim_end();
    match out.chars().next() {
        Some('#' | '+' | '=') if lead.trim().is_empty() => format!("\\{out}"),
        _ => out.to_owned(),
    }
}

fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut before = None;
    let mut rest = text.chars().peekable();
    while let Some(c) = rest.next() {
        let within = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        let lone = |c: Option<char>| c.is_none_or(char::is_whitespace);
        let next = rest.peek().copied();
        let marks = match c {
            '\\' | '`' | '<' => true,
            '*' => !(lone(before) && lone(next)),
            '_' => !(within(before) && within(next)),
            '~' => next == Some('~') || before == Some('~'),
            _ => false,
        };
        if marks {
            out.push('\\');
        }
        out.push(c);
        before = Some(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use mphant_term::{Screen, Size};

    use super::*;
    use crate::typing::{self, screens};

    /// A row without any colour.
    fn row(text: &str) -> Row {
        let run = |c: char| Run {
            text: c.to_string(),
            cells: c.width().unwrap_or(0),
            ..Run::default()
        };
        text.chars().map(run).collect()
    }

    fn rows(text: &[&str]) -> Vec<Row> {
        text.iter().map(|text| row(text)).collect()
    }

    #[test]
    fn what_every_recorded_screen_writes_is_read_as_text() {
        let mut told = 0;
        for (name, look) in screens::all() {
            let Some((ground, _)) = screens::bands(&name) else {
                continue;
            };
            let agent = screens::agent(&name);
            let field = typing::read(agent, &look, screens::vim(&name));
            let (prompt, span) = typing::writing(agent, &look, &field, &ground);
            let block = span.and_then(|(top, bottom)| {
                let rows: Vec<Row> = (top..=bottom).map(|at| row(look.row(at))).collect();
                last(agent, &rows, look.cols, prompt)
            });
            let text = block.map(|block| {
                assert_eq!(
                    block.whole,
                    !name.contains("long") && name != "grok-lines-working"
                );
                markdown(agent, &block.rows, look.cols)
            });
            let text = serde_json::to_string(&text).unwrap();
            assert_eq!(text, screens::says(&name), "{name}");
            told += 1;
        }
        assert!(told > 0);
    }

    /// `written/<agent>.ansi` is a terminal of 100x60 cells as it was while
    /// the agent wrote, `<agent>.md` what is to be made of it.
    #[test]
    fn a_text_in_colours_gets_its_markdown_back() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/written");
        for agent in ["claude", "codex", "omp", "opencode", "grok", "pi"] {
            let mut screen = Screen::new(
                Size {
                    cols: 100,
                    rows: 60,
                },
                0,
                true,
            );
            screen.feed(&std::fs::read(dir.join(format!("{agent}.ansi"))).unwrap());
            let look = typing::Look::at(&screen);
            let field = typing::read(agent, &look, true);
            let grounds = typing::grounds(&screen);
            let (prompt, span) = typing::writing(agent, &look, &field, grounds);
            let (top, bottom) = span.unwrap();
            let rows: Vec<Row> = (top..=bottom).map(|at| screen.line(at)).collect();
            let block = last(agent, &rows, look.cols, prompt).unwrap();
            let text = markdown(agent, &block.rows, look.cols);
            let expected = std::fs::read_to_string(dir.join(format!("{agent}.md"))).unwrap();
            assert_eq!(text, expected.trim_end(), "{agent}");
        }
    }

    #[test]
    fn what_scrolls_away_is_kept() {
        let block = |text: &[&str], whole| Block {
            rows: rows(text),
            whole,
            over: false,
        };
        let mut kept = Kept::default();
        kept.take(block(&["one", "", "two", "", "thr"], true));
        kept.take(block(&["two", "", "three", "", "four"], false));
        kept.take(block(&["four", "", "five", "same", "same"], false));
        kept.take(block(&["same", "same", "same"], false));
        let text = |kept: &Kept| -> Vec<String> { kept.rows().iter().map(|r| plain(r)).collect() };
        assert_eq!(
            text(&kept),
            [
                "one", "", "two", "", "three", "", "four", "", "five", "same", "same", "same"
            ]
        );

        // A table gets other columns, and the window another width.
        let mut kept = Kept::default();
        kept.take(block(&["before it", "", "┌──┐", "│a │", "└──┘"], true));
        kept.take(block(
            &["before it", "", "┌───┐", "│abc│", "├───┤", "│d  │", "└───┘"],
            false,
        ));
        assert_eq!(text(&kept)[2..4], ["┌───┐", "│abc│"]);
        let mut kept = Kept::default();
        kept.take(block(
            &[
                "a sentence that is",
                "wrapped in a narrow",
                "window and goes on",
            ],
            true,
        ));
        kept.take(block(&["in a narrow window and goes", "on and on"], false));
        assert_eq!(
            text(&kept),
            [
                "a sentence that is",
                "wrapped",
                "in a narrow window and goes",
                "on and on"
            ]
        );
    }

    #[test]
    fn a_text_is_known_again_in_the_harness_own_words() {
        let own = "See **the** [docs](https://example.com) in `a/b.rs`:\n\n```rust\nfn a() {}\n```";
        assert!(same("See the docs (https://exa", own));
        assert!(same("See", own));
        assert!(!same("The docs", own));
        // Its beginning may have scrolled away before anyone looked.
        assert!(same("docs (https://example.com) in `a/b.rs`: fn", own));
        assert!(!same("in", own));
        assert!(same("だから、つなげて", "だから、**つなげて**表示する"));
    }
}
