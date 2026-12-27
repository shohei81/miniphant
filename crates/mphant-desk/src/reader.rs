//! A cursor that moves through text without changing it, in files, changes,
//! a shell's text, the overview, conversations and the sidebar's list. The motions are
//! Vim's.
//!
//! | name | default keys | in a text | in a conversation |
//! | --- | --- | --- | --- |
//! | `read.left` `.down` `.up` `.right` | `h j k l`, arrows | a character, a line | `j` `k` go by step where steps are unfolded, else scroll a line |
//! | `read.word` `.word_back` `.word_end` | `w b e` | words; Japanese by its scripts | |
//! | `read.line_start` `.line_text` `.line_end` | `0 ^ $` | in the line | |
//! | `read.top` `.bottom` | `gg G` | with a number, that line | first message, end |
//! | `read.half_down` `.half_up` | `<C-d> <C-u>` | half a page | the same |
//! | `read.page_down` `.page_up` | `<C-f> <C-b>` | a page | the same |
//! | `read.next_paragraph` `.previous_paragraph` | `} {` | empty lines | what the user said |
//! | `read.next_message` `.previous_message` | `]] [[` | files of a diff | messages |
//! | `read.next_change` `.previous_change` | `]c [c` | hunks of a diff | |
//! | `read.search` `.search_back` | `/ ?` | as typed, in any case without a capital letter | the same |
//! | `read.next_match` `.previous_match` | `n N` | | |
//! | `read.search_word` | `*` | the word under the cursor | |
//! | `read.select` `.select_lines` | `v V` | selects; again or `<Esc>` ends it | |
//! | `read.copy` | `y` | the selection, or what a motion passes: `yw` `y3j` | the message, after a moment |
//! | `read.copy_line` | `yy Y` | lines | the message, or the step |
//! | `read.copy_all` | `C` | the whole text | |
//! | `read.copy_code` | `yc` | | its code block, with a number that one; what went into a step |
//! | `read.toggle_fold` `.unfold` `.fold` | `za zo zc` | | the steps under the cursor; on a step what went in and came out |
//! | `read.unfold_all` `.fold_all` | `zR zM` | | all steps |
//! | `read.open` | `<CR> gf` | the file or folder of the line | folds or unfolds steps; on a step what went in and came out |
//! | `read.open_right` `.open_below` `.open_tab` | `<C-v> <C-x> <C-t>` | the same elsewhere | the file a step read or changed |
//! | `read.parent` | `-` | the folder above | |
//! | `read.group` | `f` | the next group of the overview | |
//! | `read.reload` | `r` | loads it again | |
//! | `read.close` | `q` | goes up to what this belongs to, or closes the window when that is on show beside it | |
//! | `read.type` | `i a` | back to the live shell | to the agent's text field |
//!
//! In the sidebar `j k gg G`, the pages and `<CR>` with its companions move
//! and open; `/` lists only what matches until `<Esc>`, `q` hides the
//! sidebar, and `i`, `a` and `<Esc>` go back to the window.
//!
//! A frozen shell is live again after `i`, `a` or `q`, and when another
//! window gets the keyboard, so that what it runs is seen.
//!
//! Numbers count: `5j`, `3}`, `12G`. Columns are characters as people see
//! them (grapheme clusters). A wide character takes two cells, and moving by
//! line keeps the cell.

use std::iter;
use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::motion::{
    Lines, Motion, Size, Span, becomes, cell_at, is_exact, length, script_of, slice,
};
use crate::{Line, LineKind, Position, Target, Text, TextLine};

/// How many lines stay on show around the cursor.
const MARGIN: u32 = 3;

/// What moves the cursor in a text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    Move(Motion),
    HalfDown,
    HalfUp,
    PageDown,
    PageUp,
    NextHeading,
    PreviousHeading,
    NextHunk,
    PreviousHunk,
}

impl Step {
    pub fn of(command: &str) -> Option<Self> {
        Some(Self::Move(match command {
            "read.left" => Motion::Left,
            "read.down" => Motion::Down,
            "read.up" => Motion::Up,
            "read.right" => Motion::Right,
            "read.word" => Motion::Word(Size::Small),
            "read.word_back" => Motion::WordBack(Size::Small),
            "read.word_end" => Motion::WordEnd(Size::Small),
            "read.line_start" => Motion::LineStart,
            "read.line_text" => Motion::LineText,
            "read.line_end" => Motion::LineEnd,
            "read.top" => Motion::Top,
            "read.bottom" => Motion::Bottom,
            "read.next_paragraph" => Motion::NextParagraph,
            "read.previous_paragraph" => Motion::PreviousParagraph,
            "read.half_down" => return Some(Self::HalfDown),
            "read.half_up" => return Some(Self::HalfUp),
            "read.page_down" => return Some(Self::PageDown),
            "read.page_up" => return Some(Self::PageUp),
            "read.next_message" => return Some(Self::NextHeading),
            "read.previous_message" => return Some(Self::PreviousHeading),
            "read.next_change" => return Some(Self::NextHunk),
            "read.previous_change" => return Some(Self::PreviousHunk),
            _ => return None,
        }))
    }
}

/// What `/`, `?` and `*` look for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Search {
    pub query: String,
    pub back: bool,
    /// Not as a part of a longer word.
    whole: bool,
    /// See [`is_exact`].
    exact: bool,
    /// The query, in lower case unless it is `exact`.
    letters: String,
}

impl Search {
    pub fn new(query: String, back: bool, whole: bool) -> Self {
        let exact = is_exact(&query);
        let letters = if exact {
            query.clone()
        } else {
            query.chars().flat_map(char::to_lowercase).collect()
        };
        Self {
            query,
            back,
            whole,
            exact,
            letters,
        }
    }

    /// The same, in this direction.
    pub fn turned(self, back: bool) -> Self {
        Self { back, ..self }
    }

    /// Where it stands in a line, in characters.
    pub fn in_line(&self, line: &str) -> impl Iterator<Item = (u32, u32)> {
        let mut here = Place::start(line);
        iter::from_fn(move || {
            loop {
                let letters = self.letters_in(&line[here.at..])?;
                let (start, end) = (here.at + letters.start, here.at + letters.end);
                if !here.go_to(line, start) {
                    continue;
                }
                let mut after = here;
                if after.go_to(line, end) && self.stands_alone(&line[..start], &line[end..]) {
                    let from = here.column;
                    here = after;
                    return Some((from, here.column));
                }
                here.go_to(line, start + 1);
            }
        })
    }

    /// Where its letters come first, in bytes. What they begin or end with
    /// may be a part of a character there.
    fn letters_in(&self, text: &str) -> Option<Range<usize>> {
        let first = self.letters.chars().next()?;
        text.char_indices()
            .filter(|(_, c)| *c == first || !self.exact && becomes(*c, first))
            .find_map(|(at, _)| Some(at..at + self.length_at(&text[at..])?))
    }

    /// How many bytes of the text it takes, when the text begins with it.
    fn length_at(&self, text: &str) -> Option<usize> {
        if self.exact {
            return text
                .starts_with(&self.letters)
                .then_some(self.letters.len());
        }
        let mut letters = self.letters.chars();
        let mut rest = text.chars();
        while !letters.as_str().is_empty() {
            for c in rest.next()?.to_lowercase() {
                if letters.next() != Some(c) {
                    return None;
                }
            }
        }
        Some(text.len() - rest.as_str().len())
    }

    fn stands_alone(&self, before: &str, after: &str) -> bool {
        let first = |text: &str| text.graphemes(true).next().map(script_of);
        let last = |text: &str| text.graphemes(true).next_back().map(script_of);
        let differ = |a: Option<u8>, b: Option<u8>| a.is_none() || a != b;
        !self.whole
            || differ(last(before), first(&self.letters))
                && differ(first(after), last(&self.letters))
    }

    pub fn is_in(&self, text: &str) -> bool {
        let mut lines = text.lines();
        lines.any(|line| self.in_line(line).next().is_some())
    }
}

/// Where a character of a line begins: in bytes, and how many are before it.
#[derive(Clone, Copy)]
struct Place {
    at: usize,
    column: u32,
    is_ascii: bool,
}

impl Place {
    fn start(line: &str) -> Self {
        Self {
            at: 0,
            column: 0,
            is_ascii: line.is_ascii(),
        }
    }

    /// Goes on to this byte, or behind the character it is within; whether one
    /// begins there.
    fn go_to(&mut self, line: &str, to: usize) -> bool {
        if self.is_ascii {
            self.column += (to - self.at) as u32;
            self.at = to;
            return true;
        }
        for character in line[self.at..].graphemes(true) {
            if self.at >= to {
                break;
            }
            self.at += character.len();
            self.column += 1;
        }
        self.at == to
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Selection {
    /// Where it started; the cursor is its other end.
    from: Position,
    pub lines: bool,
}

/// A text with the cursor in it.
#[derive(Debug, Clone, Default)]
pub(crate) struct Reader {
    lines: Vec<TextLine>,
    cursor: Position,
    /// The cell the cursor keeps to when it moves by line; none for the end
    /// of each.
    cell: Option<usize>,
    top: u32,
    rows: u32,
    /// The wheel took the cursor along to where it is.
    carried: bool,
    selection: Option<Selection>,
}

impl Lines for Reader {
    fn count(&self) -> u32 {
        self.lines.len() as u32
    }

    fn text(&self, line: u32) -> &str {
        self.lines
            .get(line as usize)
            .map_or("", |line| line.text.as_str())
    }
}

impl Reader {
    pub fn new(text: Text, rows: u32) -> Self {
        let mut reader = Self {
            lines: text.lines,
            cell: Some(0),
            rows: rows.max(1),
            ..Self::default()
        };
        reader.go_to(Position {
            line: text.line,
            column: 0,
        });
        reader
    }

    /// As the terminal it was taken from shows it: its last rows.
    pub fn at_end(text: Text, rows: u32) -> Self {
        let mut reader = Self::new(text, rows);
        reader.top = reader.last_top();
        if reader.cursor.line < reader.top {
            reader.show_cursor();
        }
        reader
    }

    pub fn top(&self) -> u32 {
        self.top
    }

    /// None in a text without lines.
    pub fn cursor(&self) -> Option<Position> {
        (!self.lines.is_empty()).then_some(self.cursor)
    }

    pub fn line(&self) -> Option<&TextLine> {
        self.lines.get(self.cursor.line as usize)
    }

    pub fn find_line(&self, is: impl FnMut(&TextLine) -> bool) -> Option<u32> {
        self.lines.iter().position(is).map(|line| line as u32)
    }

    /// The line that opens this, the nearest one of several.
    pub fn nearest(&self, line: u32, target: &Target) -> Option<u32> {
        let lines = (0u32..).zip(&self.lines);
        let same = lines.filter(|(_, line)| line.target.as_ref() == Some(target));
        same.map(|(at, _)| at).min_by_key(|at| at.abs_diff(line))
    }

    fn last_top(&self) -> u32 {
        self.count().saturating_sub(self.rows)
    }

    // ── The view ───────────────────────────────────────────────────────

    /// The app laid the window out or the wheel scrolled it. The cursor is
    /// taken along by the wheel; a new height keeps it where it is. Where long
    /// lines are wrapped, each place has a height of its own.
    pub fn set_view(&mut self, top: u32, rows: u32) {
        let rows = rows.max(1);
        let resized = rows != self.rows && top == self.top;
        self.rows = rows;
        self.top = top.min(self.last_top());
        if resized {
            self.show_cursor();
            return;
        }
        self.carry_cursor();
    }

    /// Takes the cursor along into what is on show.
    fn carry_cursor(&mut self) {
        let margin = self.margin();
        let first = if self.top == 0 { 0 } else { self.top + margin };
        let last = if self.top == self.last_top() {
            self.last_line()
        } else {
            self.top + self.rows - 1 - margin
        };
        let line = self.cursor.line.clamp(first.min(last), last);
        if line != self.cursor.line {
            self.cursor = self.on_line(line, self.cell);
            self.carried = true;
        }
    }

    /// The lines have changed under the reader's eyes. What is on show stays
    /// where it is, and the cursor on what its line opens. When that has gone
    /// off, the text follows it only if the user has put it there; when it is
    /// no more, the cursor is on what has come to its place.
    pub fn rewrite(&mut self, lines: Vec<TextLine>) {
        if lines == self.lines {
            return;
        }
        let opens = |line: &TextLine| line.target.is_some();
        let mut to = self.cursor.line as usize;
        if let Some(target) = self.line().and_then(|line| line.target.as_ref()) {
            let mut there = lines.iter();
            to = there
                .position(|line| line.target.as_ref() == Some(target))
                .or_else(|| (to..lines.len()).find(|at| opens(&lines[*at])))
                .or_else(|| lines.iter().rposition(opens))
                .unwrap_or(0);
        } else if let Some(line) = self.line() {
            // It opens nothing, but has a name, as in `runs: for 3 min`.
            let here = name(line);
            let same = (0..lines.len()).filter(|at| name(&lines[*at]) == here);
            to = same.min_by_key(|at| at.abs_diff(to)).unwrap_or(to);
        }
        self.lines = lines;
        self.top = self.top.min(self.last_top());
        let to = (to as u32).min(self.last_line());
        self.cursor = self.on_line(to, self.cell);
        if self.carried {
            self.carry_cursor();
        } else {
            self.show_cursor();
        }
    }

    fn margin(&self) -> u32 {
        MARGIN.min((self.rows - 1) / 2)
    }

    /// Scrolls no further than it takes to see the cursor, or puts it in the
    /// middle when it is far off.
    fn show_cursor(&mut self) {
        let line = self.cursor.line;
        let margin = self.margin();
        let first = self.top + margin;
        let last = self.top + self.rows - 1 - margin;
        if line + self.rows < first || line > last + self.rows {
            self.top = line.saturating_sub(self.rows / 2);
        } else if line < first {
            self.top = line.saturating_sub(margin);
        } else if line > last {
            self.top = line + margin + 1 - self.rows;
        }
        self.top = self.top.min(self.last_top());
    }

    // ── Moving ─────────────────────────────────────────────────────────

    /// Puts the cursor there, or as near as the text goes.
    pub fn go_to(&mut self, to: Position) {
        self.cursor = self.on_text(to);
        self.cell = Some(cell_at(self.text(self.cursor.line), self.cursor.column));
        self.carried = false;
        self.show_cursor();
    }

    pub fn go(&mut self, step: Step, count: Option<u32>) {
        if self.lines.is_empty() {
            return;
        }
        let from = self.cursor;
        self.carried = false;
        match step {
            Step::Move(motion) => {
                let Some(to) = self.after(from, motion, count, self.cell) else {
                    return;
                };
                if motion.keeps_cell() {
                    self.cursor = to;
                    self.show_cursor();
                } else {
                    self.go_to(to);
                }
                if motion == Motion::LineEnd {
                    self.cell = None;
                }
            }
            Step::HalfDown | Step::HalfUp | Step::PageDown | Step::PageUp => {
                let by = self.jump(step, count);
                self.top = self.top.saturating_add_signed(by).min(self.last_top());
                self.cursor = self.on_line(self.jumped(step, count), self.cell);
                self.show_cursor();
            }
            Step::NextHeading | Step::PreviousHeading | Step::NextHunk | Step::PreviousHunk => {
                self.go_to(Position {
                    line: self.jumped(step, count),
                    column: 0,
                });
            }
        }
    }

    /// The line a step leads to that is no motion.
    fn jumped(&self, step: Step, count: Option<u32>) -> u32 {
        let (kind, down) = match step {
            Step::NextHeading => (LineKind::Heading, true),
            Step::PreviousHeading => (LineKind::Heading, false),
            Step::NextHunk => (LineKind::Hunk, true),
            Step::PreviousHunk => (LineKind::Hunk, false),
            _ => {
                let by = self.jump(step, count);
                let line = self.cursor.line.saturating_add_signed(by);
                return line.min(self.last_line());
            }
        };
        let mut line = self.cursor.line;
        for _ in 0..count.unwrap_or(1) {
            match self.next_kind(line, kind, down) {
                Some(next) => line = next,
                None => break,
            }
        }
        line
    }

    /// By how many lines a page moves.
    fn jump(&self, step: Step, count: Option<u32>) -> i32 {
        let half = (self.rows / 2).max(1);
        let page = self.rows.saturating_sub(2).max(1);
        let count = count.unwrap_or(1);
        let by = |lines: u32| i32::try_from(lines.saturating_mul(count)).unwrap_or(i32::MAX);
        match step {
            Step::HalfDown => by(half),
            Step::HalfUp => -by(half),
            Step::PageDown => by(page),
            Step::PageUp => -by(page),
            _ => 0,
        }
    }

    fn next_kind(&self, from: u32, kind: LineKind, down: bool) -> Option<u32> {
        let is = |line: &u32| self.lines[*line as usize].kind == kind;
        if down {
            (from + 1..self.count()).find(is)
        } else {
            (0..from).rev().find(is)
        }
    }

    // ── Searching ──────────────────────────────────────────────────────

    /// The next match from `from`, and whether it went past an end of the
    /// text to get there.
    pub fn search(&self, search: &Search, from: Position, back: bool) -> Option<(Position, bool)> {
        let count = self.count();
        if count == 0 {
            return None;
        }
        for step in 0..=count {
            let line = if back {
                (from.line + count - step) % count
            } else {
                (from.line + step) % count
            };
            let mut found = search.in_line(self.text(line)).map(|(at, _)| at);
            // The line it starts on is looked at twice: what lies ahead
            // first, the rest in the end.
            let column = match (back, step) {
                (false, 0) => found.find(|at| *at > from.column),
                (true, 0) => found.take_while(|at| *at < from.column).last(),
                (false, _) => found.next(),
                (true, _) => found.last(),
            };
            if let Some(column) = column {
                let to = Position { line, column };
                let wrapped = if back { to >= from } else { to <= from };
                return Some((to, wrapped));
            }
        }
        None
    }

    /// The number of the match the cursor is on, or of the last before it, and
    /// how many there are.
    pub fn match_here(&self, search: &Search) -> (usize, usize) {
        let (mut at, mut all) = (0, 0);
        for line in 0..self.count() {
            for (column, _) in search.in_line(self.text(line)) {
                all += 1;
                at += usize::from(Position { line, column } <= self.cursor);
            }
        }
        (at, all)
    }

    /// The word under the cursor, or the next one on its line.
    pub fn word_here(&self) -> Option<(Position, String)> {
        let line = self.cursor.line;
        let scripts = self.scripts(line, Size::Small);
        let at = (self.cursor.column as usize..scripts.len()).find(|at| scripts[*at] > 1)?;
        let mut from = at;
        while from > 0 && scripts[from - 1] == scripts[at] {
            from -= 1;
        }
        let mut to = at + 1;
        while scripts.get(to) == Some(&scripts[at]) {
            to += 1;
        }
        let word = slice(self.text(line), from as u32, to as u32);
        let start = Position {
            line,
            column: from as u32,
        };
        Some((start, word.into()))
    }

    // ── Selecting and copying ──────────────────────────────────────────

    pub fn selection(&self) -> Option<Selection> {
        self.selection
    }

    /// Starts selecting at the cursor, or changes how, or ends it when it
    /// was this way already.
    pub fn select(&mut self, lines: bool) {
        self.selection = match self.selection {
            Some(selection) if selection.lines == lines => None,
            Some(selection) => Some(Selection { lines, ..selection }),
            None => (!self.lines.is_empty()).then_some(Selection {
                from: self.cursor,
                lines,
            }),
        };
    }

    pub fn unselect(&mut self) {
        self.selection = None;
    }

    /// Selects up to there from where the cursor is.
    pub fn extend(&mut self, to: Position) {
        if self.selection.is_none() {
            self.select(false);
        }
        self.go_to(to);
    }

    /// The first and the last character selected.
    fn selected(&self) -> Option<(Position, Position, bool)> {
        let Selection { from, lines } = self.selection?;
        Some((from.min(self.cursor), from.max(self.cursor), lines))
    }

    /// The lines something is selected in, or the one here, and the number of
    /// the first of them, from 0.
    pub fn lines_here(&self) -> (u32, &[TextLine]) {
        if self.lines.is_empty() {
            return (0, &[]);
        }
        let (from, to, _) = self.selected().unwrap_or((self.cursor, self.cursor, true));
        (
            from.line,
            &self.lines[from.line as usize..=to.line as usize],
        )
    }

    /// The cursor's line and all below it.
    pub fn lines_below(&self) -> &[TextLine] {
        let lines = self.lines.get(self.cursor.line as usize..);
        lines.unwrap_or_default()
    }

    /// Goes to the next line from this one on that is so, else to the last one
    /// before.
    pub fn go_past(&mut self, is: impl Fn(&TextLine) -> bool) {
        let at = self.cursor.line as usize;
        let next = (at..self.lines.len()).find(|at| is(&self.lines[*at]));
        let next = next.or_else(|| (0..at).rev().find(|at| is(&self.lines[*at])));
        if let Some(line) = next.filter(|line| *line != at) {
            self.go_to(Position {
                line: line as u32,
                column: 0,
            });
        }
    }

    /// Ends the selection and gives its text.
    pub fn take_selected(&mut self) -> Option<String> {
        let (from, to, lines) = self.selected()?;
        self.selection = None;
        self.go_to(from);
        Some(self.copied(from, to, lines, true))
    }

    /// What a motion passes over, for `y`.
    pub fn passed(&mut self, step: Step, count: Option<u32>) -> Option<String> {
        if self.lines.is_empty() {
            return None;
        }
        let from = self.cursor;
        let span = match step {
            Step::Move(motion) => self.span(from, motion, count, self.cell)?,
            _ => {
                let to = self.on_line(self.jumped(step, count), self.cell);
                Span {
                    from: from.min(to),
                    to: from.max(to),
                    lines: true,
                }
            }
        };
        self.go_to(span.from);
        Some(self.copied(span.from, span.to, span.lines, false))
    }

    /// All of it, whatever is selected.
    pub fn whole(&self) -> String {
        let lines: Vec<&str> = self.lines.iter().map(|line| line.text.as_str()).collect();
        lines.join("\n")
    }

    pub fn copy_lines(&self, count: u32) -> String {
        let last = Position {
            line: self
                .cursor
                .line
                .saturating_add(count.max(1) - 1)
                .min(self.last_line()),
            column: 0,
        };
        self.copied(self.cursor, last, true, true)
    }

    fn copied(&self, from: Position, to: Position, lines: bool, inclusive: bool) -> String {
        let mut copied = String::new();
        for line in from.line..=to.line {
            if line > from.line {
                copied.push('\n');
            }
            let text = self.text(line);
            let first = if lines || line > from.line {
                0
            } else {
                from.column
            };
            let end = if lines || line < to.line {
                u32::MAX
            } else {
                to.column + u32::from(inclusive)
            };
            copied.push_str(slice(text, first, end));
        }
        copied
    }

    // ── Drawing ────────────────────────────────────────────────────────

    pub fn drawn(
        &self,
        first: u32,
        count: u32,
        search: Option<&Search>,
        is_list: bool,
        icon: impl Fn(&Target) -> Option<String>,
    ) -> Vec<Line> {
        let selected = self.selected();
        let end = first.saturating_add(count).min(self.count());
        (first..end)
            .map(|at| {
                let line = &self.lines[at as usize];
                let selected = selected.and_then(|(from, to, lines)| {
                    if at < from.line || at > to.line {
                        return None;
                    }
                    let length = length(&line.text);
                    Some((
                        if lines || at > from.line {
                            0
                        } else {
                            from.column
                        },
                        if lines || at < to.line {
                            length
                        } else {
                            (to.column + 1).min(length)
                        },
                    ))
                });
                let has_icon = is_list || line.kind == LineKind::Heading;
                let target = line.target.as_ref().filter(|_| has_icon);
                Line {
                    icon: target.and_then(&icon),
                    detail: line.detail.clone(),
                    added: line.added,
                    removed: line.removed,
                    spans: line.spans.clone(),
                    text: line.text.clone(),
                    gutter: line.gutter.clone(),
                    kind: line.kind,
                    selected,
                    found: search
                        .map_or_else(Vec::new, |search| search.in_line(&line.text).collect()),
                }
            })
            .collect()
    }
}

/// What a line is about, whatever it says of it now.
fn name(line: &TextLine) -> Option<&str> {
    line.text.split(':').next()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn finds(query: &str, whole: bool, line: &str, columns: &[(u32, u32)]) {
        let search = Search::new(query.into(), false, whole);
        assert_eq!(search.in_line(line).collect::<Vec<_>>(), columns);
    }

    #[test]
    fn a_search_finds_characters_as_people_see_them() {
        finds("the", false, "入力🙂 The tHE", &[(4, 7), (8, 11)]);
        finds("The", false, "入力🙂 The tHE", &[(4, 7)]);
        finds("aa", false, "aaaaa", &[(0, 2), (2, 4)]);
        // No part of one: of a letter with its mark, a family or a flag.
        finds("か", false, "か\u{3099}か", &[(1, 2)]);
        finds("👩", false, "👩\u{200d}👩\u{200d}👧👩", &[(1, 2)]);
        finds("🇵", false, "🇯🇵", &[]);
        finds("aba", false, "aba\u{301}ba aba", &[(6, 9)]);
        finds("入力", true, "入力 入力中 入力した", &[(0, 2), (7, 9)]);
    }

    #[test]
    fn a_search_knows_the_small_letter_of_every_capital() {
        finds("é", false, "É e\u{301} é", &[(0, 1), (4, 5)]);
        finds("ǆ", false, "ǅǄ", &[(0, 1), (1, 2)]);
        finds("i", false, "İi", &[(1, 2)]);
        finds("i\u{307}", false, "İi", &[(0, 1)]);
    }
}
