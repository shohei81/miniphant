//! Moving through lines of text as Vim does, and what a motion or a text
//! object takes along: one for reading and for writing.

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::Position;

const TAB: usize = 4;

/// Of those that depend only on the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Motion {
    Left,
    Down,
    Up,
    Right,
    Word(Size),
    WordBack(Size),
    WordEnd(Size),
    LineStart,
    LineText,
    LineEnd,
    Top,
    Bottom,
    NextParagraph,
    PreviousParagraph,
    Find(Find),
}

/// What ends a word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Size {
    /// Another script, a sign or white space.
    Small,
    /// Only white space.
    Big,
}

/// `f`, `t`, `F` and `T`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Find {
    pub what: char,
    /// Stops right before it.
    pub till: bool,
    pub back: bool,
    /// With `;` or `,`: `till` does not stop where it stands already.
    pub again: bool,
}

impl Motion {
    /// It takes whole lines along.
    pub fn by_lines(self) -> bool {
        matches!(self, Self::Down | Self::Up | Self::Top | Self::Bottom)
    }

    /// It takes the character it lands on along.
    fn inclusive(self) -> bool {
        match self {
            Self::WordEnd(_) | Self::LineEnd => true,
            Self::Find(find) => !find.back,
            _ => false,
        }
    }

    /// The cursor keeps to its cell.
    pub fn keeps_cell(self) -> bool {
        matches!(self, Self::Down | Self::Up)
    }
}

/// A piece of text: from, and up to but not including; whole lines, the last
/// one included, with `lines`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Span {
    pub from: Position,
    pub to: Position,
    pub lines: bool,
}

/// What a word is made of: a word ends where this changes. White space is 0.
pub(crate) fn script(c: char) -> u8 {
    match c {
        c if c.is_whitespace() => 0,
        '_' | '0'..='9' | 'a'..='z' | 'A'..='Z' => 2,
        '\u{3041}'..='\u{309f}' => 3,
        '\u{30a1}'..='\u{30fa}' | '\u{30fc}'..='\u{30ff}' | '\u{ff66}'..='\u{ff9f}' => 4,
        '々' | '〆' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' => 5,
        '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{3ffff}' => 5,
        '\u{ac00}'..='\u{d7a3}' => 6,
        c if c.is_alphanumeric() => 2,
        _ => 1,
    }
}

pub(crate) fn script_of(character: &str) -> u8 {
    character.chars().next().map_or(0, script)
}

/// Whether only the same letters match what is looked for: it has a capital,
/// or no letter that has one.
pub(crate) fn is_exact(query: &str) -> bool {
    let mut small = query.chars().flat_map(char::to_lowercase);
    query.chars().any(char::is_uppercase) || !small.any(char::is_lowercase)
}

/// Whether `c` in lower case begins with `first`. To look that up takes a
/// while, and only two that are not ASCII become so.
pub(crate) fn becomes(c: char, first: char) -> bool {
    if c.is_ascii() || first.is_ascii() && !matches!(c, 'İ' | '\u{212a}') {
        return c.to_ascii_lowercase() == first;
    }
    c.to_lowercase().next() == Some(first)
}

pub(crate) fn length(text: &str) -> u32 {
    if text.is_ascii() {
        text.len() as u32
    } else {
        text.graphemes(true).count() as u32
    }
}

/// The characters from `from` up to `to`.
pub(crate) fn slice(text: &str, from: u32, to: u32) -> &str {
    if text.is_ascii() {
        let to = (to as usize).min(text.len());
        return &text[(from as usize).min(to)..to];
    }
    let mut starts = text
        .grapheme_indices(true)
        .map(|(at, _)| at)
        .chain([text.len()]);
    let start = starts.nth(from as usize).unwrap_or(text.len());
    if to <= from {
        return "";
    }
    let end = starts.nth((to - from - 1) as usize).unwrap_or(text.len());
    &text[start..end]
}

/// How many cells a character takes that starts in cell `at`.
fn cells(character: &str, at: usize) -> usize {
    if character == "\t" {
        TAB - at % TAB
    } else {
        character.width().max(1)
    }
}

pub(crate) fn cell_at(text: &str, column: u32) -> usize {
    text.graphemes(true)
        .take(column as usize)
        .fold(0, |at, character| at + cells(character, at))
}

/// The character that covers a cell; the last one when the text is shorter.
pub(crate) fn column_at(text: &str, cell: usize) -> u32 {
    let mut at = 0;
    let mut column = 0;
    for character in text.graphemes(true) {
        at += cells(character, at);
        if at > cell {
            return column;
        }
        column += 1;
    }
    column.saturating_sub(1)
}

/// The first character of a line that is no white space.
pub(crate) fn first_text(text: &str) -> u32 {
    let mut last = 0;
    for (column, character) in text.graphemes(true).enumerate() {
        if script_of(character) != 0 {
            return column as u32;
        }
        last = column as u32;
    }
    last
}

pub(crate) trait Lines {
    fn count(&self) -> u32;

    /// Empty beyond the last one.
    fn text(&self, line: u32) -> &str;

    fn last_line(&self) -> u32 {
        self.count().saturating_sub(1)
    }

    /// The place on that line in a cell; its last character without one.
    fn on_line(&self, line: u32, cell: Option<usize>) -> Position {
        let text = self.text(line);
        let column = match cell {
            Some(cell) => column_at(text, cell),
            None => length(text).saturating_sub(1),
        };
        Position { line, column }
    }

    /// As near as the text goes, on a character.
    fn on_text(&self, to: Position) -> Position {
        let line = to.line.min(self.last_line());
        let column = to.column.min(length(self.text(line)).saturating_sub(1));
        Position { line, column }
    }

    /// Where a motion leads; right after the last character when it leaves
    /// the text, which [`on_text`](Self::on_text) corrects. `cell` is the one
    /// the cursor keeps to. None when it leads nowhere.
    fn after(
        &self,
        from: Position,
        motion: Motion,
        count: Option<u32>,
        cell: Option<usize>,
    ) -> Option<Position> {
        let times = count.unwrap_or(1).max(1);
        let last = self.last_line();
        let text = self.text(from.line);
        let start = |line| Position { line, column: 0 };
        let repeat = |step: &dyn Fn(Position) -> Position| {
            let mut at = from;
            for _ in 0..times {
                let next = step(at);
                if next == at {
                    break;
                }
                at = next;
            }
            at
        };
        Some(match motion {
            Motion::Left => Position {
                column: from.column.saturating_sub(times),
                ..from
            },
            Motion::Right => Position {
                column: from.column.saturating_add(times).min(length(text)),
                ..from
            },
            Motion::Down if from.line >= last => return None,
            Motion::Down => self.on_line(from.line.saturating_add(times).min(last), cell),
            Motion::Up if from.line == 0 => return None,
            Motion::Up => self.on_line(from.line.saturating_sub(times), cell),
            Motion::Word(size) => repeat(&|at| self.word(at, size)),
            Motion::WordBack(size) => repeat(&|at| self.word_back(at, size)),
            Motion::WordEnd(size) => repeat(&|at| self.word_end(at, size)),
            Motion::LineStart => start(from.line),
            Motion::LineText => Position {
                line: from.line,
                column: first_text(text),
            },
            Motion::LineEnd if times > 1 && times - 1 > last - from.line => return None,
            Motion::LineEnd => self.on_line(from.line.saturating_add(times - 1).min(last), None),
            Motion::Top | Motion::Bottom => {
                let line = match (count, motion) {
                    (Some(line), _) => line.saturating_sub(1).min(last),
                    (None, Motion::Top) => 0,
                    _ => last,
                };
                Position {
                    line,
                    column: first_text(self.text(line)),
                }
            }
            Motion::NextParagraph | Motion::PreviousParagraph => {
                let down = motion == Motion::NextParagraph;
                let end = if down { last } else { 0 };
                let mut at = from;
                for time in 0..times {
                    // There are not as many.
                    if time > 0 && at.line == end {
                        return None;
                    }
                    at = self.paragraph(at.line, down);
                }
                at
            }
            Motion::Find(find) => Position {
                line: from.line,
                column: find_in(text, from.column, find, times)?,
            },
        })
    }

    /// What a motion takes along.
    fn span(
        &self,
        from: Position,
        motion: Motion,
        count: Option<u32>,
        cell: Option<usize>,
    ) -> Option<Span> {
        let mut to = self.after(from, motion, count, cell)?;
        if motion.by_lines() {
            return Some(Span {
                from: from.min(to),
                to: from.max(to),
                lines: true,
            });
        }
        // The last word of a line ends with the line.
        if matches!(motion, Motion::Word(_))
            && to.line > from.line
            && to.column <= first_text(self.text(to.line))
        {
            to.line -= 1;
            to.column = length(self.text(to.line));
        }
        let (first, mut last) = (from.min(to), from.max(to));
        if motion.inclusive() {
            last.column = (last.column + 1).min(length(self.text(last.line)));
        }
        if first == last {
            return None;
        }
        let mut lines = false;
        // One that stops before a line takes only the end of the one before
        // it, or whole lines when it starts with one.
        if !motion.inclusive() && last.column == 0 && last.line > first.line {
            last.line -= 1;
            last.column = length(self.text(last.line));
            lines = self
                .text(first.line)
                .graphemes(true)
                .take(first.column as usize)
                .all(|character| script_of(character) == 0);
        }
        Some(Span {
            from: first,
            to: last,
            lines,
        })
    }

    fn scripts(&self, line: u32, size: Size) -> Vec<u8> {
        self.text(line)
            .graphemes(true)
            .map(script_of)
            .map(|script| match size {
                Size::Small => script,
                Size::Big => script.min(1),
            })
            .collect()
    }

    fn word(&self, from: Position, size: Size) -> Position {
        let mut line = from.line;
        let mut at = from.column as usize;
        let mut scripts = self.scripts(line, size);
        let here = scripts.get(at).copied().unwrap_or(0);
        while here != 0 && scripts.get(at) == Some(&here) {
            at += 1;
        }
        loop {
            while scripts.get(at) == Some(&0) {
                at += 1;
            }
            if at < scripts.len() || line == self.last_line() {
                break;
            }
            line += 1;
            at = 0;
            scripts = self.scripts(line, size);
            if scripts.is_empty() {
                break;
            }
        }
        Position {
            line,
            column: at as u32,
        }
    }

    fn word_end(&self, from: Position, size: Size) -> Position {
        let mut line = from.line;
        let mut at = from.column as usize + 1;
        let mut scripts = self.scripts(line, size);
        loop {
            while scripts.get(at) == Some(&0) {
                at += 1;
            }
            if at < scripts.len() {
                break;
            }
            if line == self.last_line() {
                return self.on_line(line, None);
            }
            line += 1;
            at = 0;
            scripts = self.scripts(line, size);
        }
        while scripts.get(at + 1) == Some(&scripts[at]) {
            at += 1;
        }
        Position {
            line,
            column: at as u32,
        }
    }

    fn word_back(&self, from: Position, size: Size) -> Position {
        let mut line = from.line;
        let mut at = from.column as usize;
        let mut scripts = self.scripts(line, size);
        loop {
            while at > 0 && scripts.get(at - 1) == Some(&0) {
                at -= 1;
            }
            if at > 0 {
                break;
            }
            if line == 0 {
                return Position::default();
            }
            line -= 1;
            scripts = self.scripts(line, size);
            at = scripts.len();
            if scripts.is_empty() {
                return Position { line, column: 0 };
            }
        }
        at -= 1;
        while at > 0 && scripts[at - 1] == scripts[at] {
            at -= 1;
        }
        Position {
            line,
            column: at as u32,
        }
    }

    /// The next empty line after some text, or the end.
    fn paragraph(&self, from: u32, down: bool) -> Position {
        let empty = |line: &u32| self.text(*line).is_empty();
        let find = |lines: &mut dyn Iterator<Item = u32>| {
            lines
                .skip_while(|line| empty(line))
                .find(|line| empty(line))
        };
        let last = self.last_line();
        match if down {
            find(&mut (from..=last))
        } else {
            find(&mut (0..=from).rev())
        } {
            Some(line) => Position { line, column: 0 },
            None if down => Position {
                line: last,
                column: length(self.text(last)),
            },
            None => Position::default(),
        }
    }

    // ── Text objects ───────────────────────────────────────────────────

    /// The object named by `kind`, as after `i`, or `a` with `around`.
    fn object(&self, at: Position, kind: char, around: bool, count: u32) -> Option<Span> {
        match kind {
            'w' => self.word_object(at, Size::Small, around, count),
            'W' => self.word_object(at, Size::Big, around, count),
            'p' => self.paragraph_object(at.line, around, count),
            '"' | '\'' | '`' => self.quoted(at, kind, around),
            '(' | ')' | 'b' => self.bracketed(at, "(", ")", around, count),
            '[' | ']' => self.bracketed(at, "[", "]", around, count),
            '{' | '}' | 'B' => self.bracketed(at, "{", "}", around, count),
            '<' | '>' => self.bracketed(at, "<", ">", around, count),
            _ => None,
        }
    }

    fn word_object(&self, at: Position, size: Size, around: bool, count: u32) -> Option<Span> {
        let scripts = self.scripts(at.line, size);
        let here = *scripts.get(at.column as usize)?;
        let mut from = at.column as usize;
        while from > 0 && scripts[from - 1] == here {
            from -= 1;
        }
        let run = |mut to: usize| {
            if let Some(script) = scripts.get(to).copied() {
                while scripts.get(to) == Some(&script) {
                    to += 1;
                }
            }
            to
        };
        let mut to = from;
        for _ in 0..count.min(scripts.len() as u32).max(1) {
            to = run(to);
            if around && (here == 0 || scripts.get(to) == Some(&0)) {
                to = run(to);
            }
        }
        // Without white space after it, that before it goes along, unless it
        // is the indent.
        if around && here != 0 && scripts[to - 1] != 0 {
            let blank = scripts[..from].iter().rev().take_while(|c| **c == 0);
            let blank = blank.count();
            if blank < from {
                from -= blank;
            }
        }
        let place = |column: usize| Position {
            line: at.line,
            column: column as u32,
        };
        Some(Span {
            from: place(from),
            to: place(to),
            lines: false,
        })
    }

    fn paragraph_object(&self, line: u32, around: bool, count: u32) -> Option<Span> {
        let empty = |line: u32| self.text(line).trim().is_empty();
        let last = self.last_line();
        let here = empty(line);
        let mut from = line;
        while from > 0 && empty(from - 1) == here {
            from -= 1;
        }
        // The line after the run that starts there.
        let run = |mut to: u32| {
            if to <= last {
                let kind = empty(to);
                while to <= last && empty(to) == kind {
                    to += 1;
                }
            }
            to
        };
        let mut to = from;
        for _ in 0..count.clamp(1, last + 1) {
            to = run(to);
            if around {
                if to > last && here {
                    return None;
                }
                to = run(to);
            }
        }
        if around && !here && !empty(to - 1) {
            while from > 0 && empty(from - 1) {
                from -= 1;
            }
        }
        Some(Span {
            from: Position {
                line: from,
                column: 0,
            },
            to: Position {
                line: to - 1,
                column: 0,
            },
            lines: true,
        })
    }

    fn quoted(&self, at: Position, quote: char, around: bool) -> Option<Span> {
        let characters: Vec<&str> = self.text(at.line).graphemes(true).collect();
        let mut signs = Vec::new();
        let mut escaped = false;
        for (column, character) in characters.iter().enumerate() {
            if !escaped && character.chars().eq([quote]) {
                signs.push(column);
            }
            escaped = !escaped && *character == "\\";
        }
        let column = at.column as usize;
        let &[open, close] = signs
            .as_chunks::<2>()
            .0
            .iter()
            .find(|[_, close]| column <= *close)?;
        let (mut from, mut to) = (open + 1, close);
        if around {
            (from, to) = (open, close + 1);
            let blank = |column: usize| characters.get(column).is_some_and(|c| script_of(c) == 0);
            if blank(to) {
                while blank(to) {
                    to += 1;
                }
            } else {
                while from > 0 && blank(from - 1) {
                    from -= 1;
                }
            }
        }
        let place = |column: usize| Position {
            line: at.line,
            column: column as u32,
        };
        Some(Span {
            from: place(from),
            to: place(to),
            lines: false,
        })
    }

    fn bracketed(
        &self,
        at: Position,
        open: &str,
        close: &str,
        around: bool,
        count: u32,
    ) -> Option<Span> {
        let signs: Vec<(Position, bool)> = (0..self.count())
            .flat_map(|line| {
                let signs = self.text(line).graphemes(true).enumerate();
                signs.filter_map(move |(column, character)| {
                    let place = Position {
                        line,
                        column: column as u32,
                    };
                    (character == open || character == close).then_some((place, character == open))
                })
            })
            .collect();
        let mut opened = Vec::new();
        let mut pairs = Vec::new();
        let mut all = Vec::new();
        for (place, opens) in signs {
            if opens {
                opened.push(place);
            } else if let Some(from) = opened.pop() {
                all.push((from, place));
                // From the innermost outwards.
                if from <= at && at <= place {
                    pairs.push((from, place));
                }
            }
        }
        // Around none, the next one counts.
        let next = || all.iter().filter(|(from, _)| count < 2 && *from > at).min();
        let pair = pairs.get(count.max(1) as usize - 1);
        let (mut from, mut to) = *pair.or_else(next)?;
        if around {
            to.column += 1;
            return Some(Span {
                from,
                to,
                lines: false,
            });
        }
        from.column += 1;
        // Lines between brackets that stand at the ends of theirs.
        let after_open = from.column >= length(self.text(from.line));
        let before_close = first_text_or_end(self.text(to.line)) >= to.column;
        if to.line > from.line + 1 && after_open && before_close {
            return Some(Span {
                from: Position {
                    line: from.line + 1,
                    column: 0,
                },
                to: Position {
                    line: to.line - 1,
                    column: 0,
                },
                lines: true,
            });
        }
        Some(Span {
            from,
            to,
            lines: false,
        })
    }
}

fn first_text_or_end(text: &str) -> u32 {
    text.graphemes(true)
        .take_while(|character| script_of(character) == 0)
        .count() as u32
}

fn find_in(text: &str, from: u32, find: Find, times: u32) -> Option<u32> {
    let is = |character: &str| character.chars().eq([find.what]);
    let columns: Vec<u32> = text
        .graphemes(true)
        .enumerate()
        .filter(|(_, character)| is(character))
        .map(|(column, _)| column as u32)
        .collect();
    let nth = times as usize - 1;
    let skip = u32::from(find.again && find.till);
    if find.back {
        let before = |column: &&u32| **column + skip < from;
        let found = columns.iter().rev().filter(before).nth(nth)?;
        Some(found + u32::from(find.till))
    } else {
        let after = |column: &&u32| **column > from + skip;
        let found = columns.iter().filter(after).nth(nth)?;
        Some(found - u32::from(find.till))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What [`becomes`] and [`is_exact`] say without looking.
    #[test]
    fn every_capital_becomes_its_small_letter() {
        for c in '\0'..=char::MAX {
            let small = c.to_lowercase().next().unwrap();
            assert!(small == c || small.is_lowercase(), "{c}");
            assert!(becomes(c, small), "{c}");
        }
    }
}
