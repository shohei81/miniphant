//! The app's own text field: Vim's Normal and Visual mode over a text that a
//! native field writes in Insert mode.
//!
//! [`Commands`] tells when a command is complete; what it does is worked out
//! here from all of its keys.

use unicode_segmentation::UnicodeSegmentation;

use crate::Position;
use crate::key::{Code, Key};
use crate::motion::{Find, Lines, Motion, Size, Span, cell_at, first_text, length, slice};
use crate::pending::Commands;

/// How many changes can be taken back.
const UNDO: usize = 200;
const MOST: u32 = 9_999;

/// What came of a key in Normal or Visual mode.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Did {
    /// More of the command is to come.
    Waits,
    /// Nothing was under way, and the key does nothing here.
    Nothing,
    /// `copied` is for the clipboard.
    Done {
        copied: Option<String>,
    },
    /// `k` on the first line, `j` on the last.
    Above,
    Below,
}

#[derive(Debug, Clone, Default)]
struct State {
    lines: Vec<String>,
    cursor: Position,
}

#[derive(Debug, Clone, Default)]
struct Register {
    text: String,
    lines: bool,
}

#[derive(Debug, Clone, Copy)]
struct Visual {
    from: Position,
    lines: bool,
    /// `$` was typed: the line's end goes along.
    to_end: bool,
}

/// Insert mode, from its command to `<Esc>`.
#[derive(Debug, Clone)]
struct Insert {
    /// Before the command, for `u`.
    before: State,
    /// When typing began, to tell what was typed.
    start: String,
    /// The command, for `.`; none when it was started with the mouse.
    command: Option<Repeat>,
    /// How often `3i` writes it.
    times: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum What {
    /// Along what a motion passes, or in Visual mode along the selection.
    Operate(char, Along),
    Move(Motion),
    /// `;`, and `,` the other way.
    FindAgain {
        reverse: bool,
    },
    /// The selection becomes this object.
    Select {
        kind: char,
        around: bool,
    },
    /// Any other command, with its character: `rx`.
    Simple(char, Option<char>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Along {
    Motion(Motion),
    FindAgain { reverse: bool },
    Object { kind: char, around: bool },
    Lines,
    Selection,
}

#[derive(Debug, Clone, Copy)]
struct Command {
    count: Option<u32>,
    what: What,
}

/// The last change.
#[derive(Debug, Clone)]
struct Repeat {
    command: Command,
    /// How much was selected: lines below the first one, columns, and
    /// whether whole lines.
    shape: Option<(u32, u32, bool)>,
    typed: String,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Editor {
    /// Never none.
    lines: Vec<String>,
    cursor: Position,
    cell: Option<usize>,
    visual: Option<Visual>,
    insert: Option<Box<Insert>>,
    /// The keys of a command under way.
    keys: Vec<Key>,
    commands: Commands,
    register: Register,
    undo: Vec<State>,
    redo: Vec<State>,
    find: Option<Find>,
    last: Option<Repeat>,
}

impl Lines for Editor {
    fn count(&self) -> u32 {
        self.lines.len() as u32
    }

    fn text(&self, line: u32) -> &str {
        self.lines.get(line as usize).map_or("", String::as_str)
    }
}

impl Editor {
    pub fn new(text: &str) -> Self {
        let mut editor = Self {
            cell: Some(0),
            ..Self::default()
        };
        editor.set(text);
        editor
    }

    pub fn whole(&self) -> String {
        self.lines.join("\n")
    }

    /// Whether this is the whole text.
    pub fn is(&self, text: &str) -> bool {
        let mut rest = text;
        for line in &self.lines[..self.lines.len() - 1] {
            let after = rest.strip_prefix(line.as_str());
            let Some(after) = after.and_then(|after| after.strip_prefix('\n')) else {
                return false;
            };
            rest = after;
        }
        rest == self.text(self.last_line())
    }

    /// What `p` puts.
    pub fn taken(&self) -> &str {
        &self.register.text
    }

    pub fn is_empty(&self) -> bool {
        self.lines.iter().all(String::is_empty) && self.lines.len() < 2
    }

    /// Another text, with the cursor at its end. Nothing before it comes back
    /// with `u`; Insert mode goes on.
    pub fn set(&mut self, text: &str) {
        let insert = self.insert.is_some();
        self.lines = split(text);
        self.undo.clear();
        self.redo.clear();
        self.visual = None;
        self.insert = None;
        self.forget_keys();
        self.cursor = self.end();
        if insert {
            self.start_insert(None);
        } else {
            self.go_to(self.cursor);
        }
    }

    /// Empties the text, which `u` brings back. Insert mode goes on.
    pub fn clear(&mut self) {
        let insert = self.insert.take();
        let before = self.state();
        let is_insert = insert.is_some();
        if let Some(insert) = insert {
            self.keep(insert.before);
        }
        self.visual = None;
        self.forget_keys();
        self.lines = vec![String::new()];
        self.keep(before);
        self.go_to(Position::default());
        if is_insert {
            self.start_insert(None);
        }
    }

    fn end(&self) -> Position {
        Position {
            line: self.last_line(),
            column: length(self.text(self.last_line())),
        }
    }

    // ── Places as offsets ──────────────────────────────────────────────

    /// In Unicode scalar values.
    fn offset(&self, at: Position) -> u32 {
        let before: usize = self.lines[..at.line as usize]
            .iter()
            .map(|line| line.chars().count() + 1)
            .sum();
        let within = slice(self.text(at.line), 0, at.column).chars().count();
        (before + within) as u32
    }

    fn place(&self, offset: u32) -> Position {
        let mut left = offset as usize;
        for (line, text) in self.lines.iter().enumerate() {
            let count = text.chars().count();
            if left <= count {
                let mut column = 0;
                for character in text.graphemes(true) {
                    let size = character.chars().count();
                    if left < size {
                        break;
                    }
                    left -= size;
                    column += 1;
                }
                return Position {
                    line: line as u32,
                    column,
                };
            }
            left -= count + 1;
        }
        self.end()
    }

    pub fn cursor_offset(&self) -> u32 {
        self.offset(self.cursor)
    }

    /// From, and up to but not including.
    pub fn selected(&self) -> Option<(u32, u32)> {
        let span = self.selection()?;
        if !span.lines {
            return Some((self.offset(span.from), self.offset(span.to)));
        }
        let to = Position {
            line: span.to.line,
            column: length(self.text(span.to.line)),
        };
        Some((self.offset(span.from), self.offset(to)))
    }

    /// Whether whole lines are selected; none outside of Visual mode.
    pub fn selects_lines(&self) -> Option<bool> {
        self.visual.map(|visual| visual.lines)
    }

    pub fn on_first_line(&self) -> bool {
        self.cursor.line == 0
    }

    pub fn on_last_line(&self) -> bool {
        self.cursor.line == self.last_line()
    }

    /// The text before the cursor on its line.
    pub fn before_cursor(&self) -> &str {
        slice(self.text(self.cursor.line), 0, self.cursor.column)
    }

    // ── Insert mode ────────────────────────────────────────────────────

    pub fn is_insert(&self) -> bool {
        self.insert.is_some()
    }

    /// As with `a` at the end of a line, else as with `i`.
    pub fn insert_near(&mut self) {
        let end = length(self.text(self.cursor.line));
        if self.insert.is_none() && self.cursor.column + 1 == end {
            self.cursor.column = end;
        }
        self.insert_here();
    }

    /// Without a command, as by the mouse.
    pub fn insert_here(&mut self) {
        if self.insert.is_none() {
            self.visual = None;
            self.forget_keys();
            self.start_insert(None);
        }
    }

    fn start_insert(&mut self, begun: Option<(State, Repeat, u32)>) {
        let (before, command, times) = match begun {
            Some((before, command, times)) => (before, Some(command), times),
            None => (self.state(), None, 1),
        };
        self.insert = Some(Box::new(Insert {
            before,
            start: self.whole(),
            command,
            times,
        }));
    }

    pub fn end_insert(&mut self) {
        let Some(insert) = self.insert.take() else {
            return;
        };
        let typed = written(&insert.start, &self.whole(), self.cursor_offset() as usize);
        let own_line = insert
            .command
            .as_ref()
            .is_some_and(|by| matches!(by.command.what, What::Simple('o' | 'O', _)));
        for _ in 1..insert.times {
            if own_line {
                self.write("\n");
            }
            self.write(&typed);
        }
        if let Some(command) = insert.command {
            self.last = Some(Repeat { typed, ..command });
        }
        self.keep(insert.before);
        self.go_to(Position {
            column: self.cursor.column.saturating_sub(1),
            ..self.cursor
        });
    }

    /// The native field has this text now. Outside of Insert mode it was
    /// pasted there.
    pub fn written(&mut self, text: &str, cursor: u32) {
        let pasted = self.insert.is_none();
        let before = pasted.then(|| self.state());
        self.lines = split(text);
        self.cursor = self.place(cursor);
        if let Some(before) = before {
            self.visual = None;
            self.forget_keys();
            self.keep(before);
            self.go_to(self.cursor);
        }
    }

    /// Writes at the cursor, which goes behind it.
    pub fn write(&mut self, text: &str) {
        let line = self.cursor.line as usize;
        let rest = self.split_line(self.cursor);
        self.lines[line].push_str(text);
        let mut lines = split(&self.lines[line]);
        let last = lines.len() - 1;
        self.cursor = Position {
            line: (line + last) as u32,
            column: length(&lines[last]),
        };
        lines[last].push_str(&rest);
        self.lines.splice(line..=line, lines);
    }

    /// Cuts the line there and gives what was after it.
    fn split_line(&mut self, at: Position) -> String {
        let text = &mut self.lines[at.line as usize];
        let bytes = slice(text, 0, at.column).len();
        text.split_off(bytes)
    }

    /// `<C-w>` in Insert mode.
    pub fn delete_word(&mut self) {
        let from = if self.cursor.column == 0 {
            self.before_line()
        } else {
            let back = self.word_back(self.cursor, Size::Small);
            // White space at the start of a line is as far as it goes.
            back.max(Position {
                line: self.cursor.line,
                column: 0,
            })
        };
        self.delete_to(from);
    }

    /// `<C-u>` in Insert mode.
    pub fn delete_line_start(&mut self) {
        let from = if self.cursor.column == 0 {
            self.before_line()
        } else {
            Position {
                column: 0,
                ..self.cursor
            }
        };
        self.delete_to(from);
    }

    /// The end of the line before.
    fn before_line(&self) -> Position {
        match self.cursor.line.checked_sub(1) {
            Some(line) => Position {
                line,
                column: length(self.text(line)),
            },
            None => self.cursor,
        }
    }

    fn delete_to(&mut self, from: Position) {
        let to = self.cursor;
        self.remove(Span {
            from,
            to,
            lines: false,
        });
        self.cursor = from;
    }

    /// Replaces so many characters before the cursor on its line.
    pub fn replace_before(&mut self, count: u32, text: &str) {
        self.delete_to(Position {
            column: self.cursor.column.saturating_sub(count),
            ..self.cursor
        });
        self.write(text);
    }

    // ── The mouse ──────────────────────────────────────────────────────

    pub fn click(&mut self, at: u32) {
        self.visual = None;
        self.forget_keys();
        self.cursor = self.place(at);
        self.cell = Some(cell_at(self.text(self.cursor.line), self.cursor.column));
    }

    pub fn extend(&mut self, at: u32) {
        self.forget_keys();
        self.end_insert();
        if self.visual.is_none() {
            self.visual = Some(Visual {
                from: self.cursor,
                lines: false,
                to_end: false,
            });
        }
        self.go_to(self.place(at));
    }

    // ── Normal and Visual mode ─────────────────────────────────────────

    /// A command is under way, or something is selected: `<Esc>` ends it.
    pub fn is_busy(&self) -> bool {
        self.waits() || self.visual.is_some()
    }

    /// The next key belongs to a command under way.
    pub fn waits(&self) -> bool {
        !self.keys.is_empty()
    }

    /// The next key is a character, whatever it means otherwise.
    pub fn awaits_any(&self) -> bool {
        self.waits() && self.commands.waits_for_any()
    }

    /// The keys of the command under way.
    pub fn pending(&self) -> &[Key] {
        &self.keys
    }

    pub fn give_up(&mut self) {
        self.forget_keys();
        self.visual = None;
    }

    fn forget_keys(&mut self) {
        self.keys.clear();
    }

    pub fn key(&mut self, key: Key) -> Did {
        if self.keys.is_empty() {
            let visual = self
                .visual
                .map(|visual| if visual.lines { 'V' } else { 'v' });
            self.commands = Commands::within(visual);
        }
        // `/` and `:` have no line of their own here.
        let opens_line = matches!(key.text(), Some('/' | '?' | ':'));
        let awaits_any = self.commands.waits_for_any();
        let key = if awaits_any { key } else { plain(key) };
        if opens_line && !awaits_any {
            self.forget_keys();
            return Did::Nothing;
        }
        if key.text().is_none() && !(awaits_any && key.is(Code::Enter)) {
            let did = if self.keys.is_empty() && key == Key::ctrl('r') {
                self.take_back(true, 1)
            } else {
                Did::Nothing
            };
            self.forget_keys();
            return did;
        }
        self.keys.push(key);
        self.commands.pass(key);
        if self.commands.waits() {
            return Did::Waits;
        }
        let characters: Vec<char> = std::mem::take(&mut self.keys)
            .into_iter()
            .map(|key| key.text().unwrap_or('\n'))
            .collect();
        match read(&characters, self.visual.is_some()) {
            Some(command) => self.run(command),
            None => Did::Nothing,
        }
    }

    fn run(&mut self, command: Command) -> Did {
        let Command { count, what } = command;
        let times = count.unwrap_or(1).max(1);
        match what {
            What::Move(motion) => {
                if let Motion::Find(find) = motion {
                    self.find = Some(find);
                }
                self.travel(motion, count)
            }
            What::FindAgain { reverse } => match self.found_again(reverse) {
                Some(motion) => self.travel(motion, count),
                None => Did::Nothing,
            },
            What::Select { kind, around } => {
                self.select_object(kind, around, times);
                DONE
            }
            What::Simple('u', _) if self.visual.is_none() => self.take_back(false, times),
            What::Simple('.', _) => {
                if let Some(last) = self.last.clone() {
                    self.again(last, count);
                }
                DONE
            }
            What::Simple(kind @ ('v' | 'V'), _) => {
                let lines = kind == 'V';
                self.visual = match self.visual {
                    Some(visual) if visual.lines == lines => None,
                    Some(visual) => Some(Visual { lines, ..visual }),
                    None => Some(Visual {
                        from: self.cursor,
                        lines,
                        to_end: false,
                    }),
                };
                DONE
            }
            What::Simple('o' | 'O', _) if self.visual.is_some() => {
                if let Some(visual) = &mut self.visual {
                    std::mem::swap(&mut visual.from, &mut self.cursor);
                }
                self.go_to(self.cursor);
                DONE
            }
            _ => self.change(command),
        }
    }

    fn travel(&mut self, motion: Motion, count: Option<u32>) -> Did {
        let Some(to) = self.after(self.cursor, motion, count, self.cell) else {
            return match motion {
                Motion::Up if self.visual.is_none() => Did::Above,
                Motion::Down if self.visual.is_none() => Did::Below,
                _ => DONE,
            };
        };
        if motion.keeps_cell() {
            self.cursor = to;
        } else {
            self.go_to(to);
        }
        if motion == Motion::LineEnd {
            self.cell = None;
            if let Some(visual) = &mut self.visual {
                visual.to_end = true;
            }
        }
        DONE
    }

    fn found_again(&self, reverse: bool) -> Option<Motion> {
        let find = self.find?;
        Some(Motion::Find(Find {
            back: find.back != reverse,
            again: true,
            ..find
        }))
    }

    /// Puts the cursor on a character.
    fn go_to(&mut self, to: Position) {
        self.cursor = self.on_text(to);
        self.cell = Some(cell_at(self.text(self.cursor.line), self.cursor.column));
    }

    fn selection(&self) -> Option<Span> {
        let Visual {
            from,
            lines,
            to_end,
        } = self.visual?;
        let to_end = to_end && from <= self.cursor;
        let mut last = from.max(self.cursor);
        // Of an empty line its end is selected.
        let end = length(self.text(last.line));
        let takes_end = end == 0 || to_end && self.cell.is_none();
        last = if !lines && takes_end && last.line < self.last_line() {
            Position {
                line: last.line + 1,
                column: 0,
            }
        } else {
            Position {
                column: (last.column + 1).min(end),
                ..last
            }
        };
        Some(Span {
            from: Position {
                column: if lines {
                    0
                } else {
                    from.min(self.cursor).column
                },
                ..from.min(self.cursor)
            },
            to: last,
            lines,
        })
    }

    fn select_object(&mut self, kind: char, around: bool, times: u32) {
        let Some(visual) = self.visual else { return };
        let grows = visual.from < self.cursor;
        let at = Position {
            column: self.cursor.column + u32::from(grows),
            ..self.cursor
        };
        let Some(span) = self.object(at, kind, around, times) else {
            return;
        };
        let last = if span.lines {
            Position {
                line: span.to.line,
                column: 0,
            }
        } else if span.from < span.to {
            Position {
                column: span.to.column.saturating_sub(1),
                ..span.to
            }
        } else {
            return;
        };
        self.visual = Some(Visual {
            from: if grows { visual.from } else { span.from },
            lines: span.lines,
            to_end: false,
        });
        self.go_to(last);
    }

    // ── Changes ────────────────────────────────────────────────────────

    /// Runs a command that changes or copies something, once for `u` and
    /// `.`.
    fn change(&mut self, command: Command) -> Did {
        let shape = self.selection().map(|span| {
            let lines = span.to.line - span.from.line;
            let columns = if lines == 0 {
                span.to.column - span.from.column
            } else {
                span.to.column
            };
            (lines, columns, span.lines)
        });
        let before = self.state();
        let Some(end) = self.apply(command) else {
            self.visual = None;
            return Did::Nothing;
        };
        let repeat = Repeat {
            command,
            shape,
            typed: String::new(),
        };
        match end {
            End::Copied(text) => return Did::Done { copied: Some(text) },
            End::Insert { times } => {
                self.visual = None;
                self.start_insert(Some((before, repeat, times)));
            }
            End::Changed => {
                self.keep(before);
                self.last = Some(repeat);
            }
        }
        DONE
    }

    fn apply(&mut self, command: Command) -> Option<End> {
        let Command { count, what } = command;
        let times = count.unwrap_or(1).max(1);
        let (kind, along) = match what {
            What::Operate(operator, along) => (operator, along),
            What::Simple(simple, argument) => return self.simple(simple, argument, times),
            _ => return None,
        };
        let from = self.cursor;
        let span = match along {
            Along::Selection => {
                let span = self.selection();
                self.visual = None;
                span
            }
            Along::Lines => {
                let last = from.line + times - 1;
                // As Vim, which does nothing when there are too few.
                (times == 1 || last <= self.last_line() || self.last_line() > from.line).then_some(
                    Span {
                        from,
                        to: Position {
                            line: last.min(self.last_line()),
                            column: 0,
                        },
                        lines: true,
                    },
                )
            }
            Along::Object { kind, around } => self.object(from, kind, around, times),
            Along::FindAgain { reverse } => {
                let motion = self.found_again(reverse)?;
                self.span(from, motion, count, self.cell)
            }
            Along::Motion(motion) => {
                if let Motion::Find(find) = motion {
                    self.find = Some(find);
                }
                match motion {
                    Motion::Word(size) if kind == 'c' && !self.on_blank(from) => {
                        Some(self.words_to_change(from, size, times))
                    }
                    motion => self.span(from, motion, count, self.cell),
                }
            }
        };
        let span = match span {
            Some(span) => span,
            // There is nothing to delete, but a place to write.
            None if kind == 'c'
                && times == 1
                && matches!(
                    along,
                    Along::Motion(Motion::LineEnd | Motion::Right | Motion::Word(_))
                ) =>
            {
                Span {
                    from,
                    to: from,
                    lines: false,
                }
            }
            None => return None,
        };
        let span = if kind == 'd' && !matches!(along, Along::Selection) {
            self.whole_lines(span)
        } else {
            span
        };
        let text = self.copied(span);
        if !text.is_empty() || span.lines {
            self.register = Register {
                text: text.clone(),
                lines: span.lines,
            };
        }
        match kind {
            'y' => {
                let to = if matches!(along, Along::Lines) {
                    from
                } else {
                    span.from
                };
                if to != from {
                    self.go_to(to);
                }
                Some(End::Copied(text))
            }
            'c' => {
                self.empty(span);
                Some(End::Insert { times: 1 })
            }
            _ => {
                self.remove(span);
                self.settle_after(span);
                Some(End::Changed)
            }
        }
    }

    /// Of several lines nothing but white space would be left: they go
    /// altogether.
    fn whole_lines(&self, span: Span) -> Span {
        let blank =
            |line: u32, from: u32, to: u32| slice(self.text(line), from, to).trim().is_empty();
        let whole = span.to.line > span.from.line
            && blank(span.from.line, 0, span.from.column)
            && blank(span.to.line, span.to.column, u32::MAX);
        Span {
            lines: span.lines || whole,
            ..span
        }
    }

    /// The cursor after `span` was taken out.
    fn settle_after(&mut self, span: Span) {
        if span.lines {
            let line = span.from.line.min(self.last_line());
            self.go_to(Position {
                line,
                column: first_text(self.text(line)),
            });
        } else {
            self.go_to(span.from);
        }
    }

    fn on_blank(&self, at: Position) -> bool {
        slice(self.text(at.line), at.column, at.column + 1)
            .trim()
            .is_empty()
    }

    /// `cw` stops at the end of the word.
    fn words_to_change(&self, from: Position, size: Size, times: u32) -> Span {
        let scripts = self.scripts(from.line, size);
        let mut to = from;
        while scripts.get(to.column as usize + 1) == Some(&scripts[to.column as usize]) {
            to.column += 1;
        }
        for _ in 1..times {
            to = self.word_end(to, size);
        }
        Span {
            from,
            to: Position {
                column: to.column + 1,
                ..to
            },
            lines: false,
        }
    }

    fn simple(&mut self, kind: char, argument: Option<char>, times: u32) -> Option<End> {
        let line = self.cursor.line;
        let selection = self.selection();
        match (kind, selection) {
            ('p' | 'P', Some(span)) => {
                let put = self.register.clone();
                let taken = self.copied(span);
                self.visual = None;
                self.empty(span);
                if put.lines && !span.lines {
                    let line = self.cursor.line + 1;
                    let rest = self.split_line(self.cursor);
                    if !rest.is_empty() {
                        self.lines.insert(line as usize, rest);
                    }
                    self.put(&put, line, times);
                } else if put.lines {
                    self.lines.remove(self.cursor.line as usize);
                    self.put(&put, self.cursor.line, times);
                } else {
                    self.put(&put, 0, times);
                    if span.lines {
                        self.go_to(span.from);
                    }
                }
                self.register = Register {
                    text: taken,
                    lines: span.lines,
                };
            }
            ('p' | 'P', None) => {
                let put = self.register.clone();
                if put.text.is_empty() && !put.lines {
                    return None;
                }
                let after = kind == 'p';
                if !put.lines && after && !self.text(line).is_empty() {
                    self.cursor.column += 1;
                }
                self.put(&put, line + u32::from(after), times);
            }
            ('J', selection) => {
                let (first, last) = match selection {
                    Some(span) => (span.from.line, span.to.line.max(span.from.line + 1)),
                    None => (line, line + times.max(2) - 1),
                };
                self.visual = None;
                if first >= self.last_line() {
                    return None;
                }
                self.join(first, last.min(self.last_line()));
            }
            ('~', Some(span)) => {
                self.visual = None;
                self.replace_each(span, toggled);
                self.go_to(span.from);
            }
            ('~', None) => {
                let end = length(self.text(line));
                let to = (self.cursor.column + times).min(end);
                if end == 0 {
                    return None;
                }
                let span = Span {
                    from: self.cursor,
                    to: Position { line, column: to },
                    lines: false,
                };
                self.replace_each(span, toggled);
                self.go_to(span.to);
            }
            ('r', Some(span)) => {
                let with = argument?;
                self.visual = None;
                self.replace_each(span, |_| with.to_string());
                if with == '\n' {
                    self.lines = split(&self.whole());
                }
                self.go_to(span.from);
            }
            ('r', None) => {
                let with = argument?;
                let to = self.cursor.column + times;
                if to > length(self.text(line)) {
                    return None;
                }
                let span = Span {
                    from: self.cursor,
                    to: Position { line, column: to },
                    lines: false,
                };
                self.remove(span);
                self.cursor = span.from;
                if with == '\n' {
                    self.write("\n");
                    self.go_to(self.cursor);
                } else {
                    self.write(&with.to_string().repeat(times as usize));
                    self.go_to(Position {
                        column: self.cursor.column - 1,
                        ..self.cursor
                    });
                }
            }
            ('i', _) => return Some(End::Insert { times }),
            ('a', _) => {
                self.cursor.column = (self.cursor.column + 1).min(length(self.text(line)));
                return Some(End::Insert { times });
            }
            ('I', selection) => {
                self.cursor = match selection {
                    Some(span) => span.from,
                    None => Position {
                        line,
                        column: indent(self.text(line)),
                    },
                };
                return Some(End::Insert { times });
            }
            ('A', Some(span)) if !span.lines => {
                self.cursor = span.to;
                return Some(End::Insert { times });
            }
            ('A', _) => {
                self.cursor.column = length(self.text(line));
                return Some(End::Insert { times });
            }
            ('o' | 'O', None) => {
                let line = line + u32::from(kind == 'o');
                self.lines.insert(line as usize, String::new());
                self.cursor = Position { line, column: 0 };
                return Some(End::Insert { times });
            }
            _ => return None,
        }
        Some(End::Changed)
    }

    /// Puts copied text at the cursor, or copied lines before `line`.
    fn put(&mut self, put: &Register, line: u32, times: u32) {
        if put.lines {
            let new = std::iter::repeat_n(split(&put.text), times as usize).flatten();
            self.lines.splice(line as usize..line as usize, new);
            self.go_to(Position {
                line,
                column: first_text(self.text(line)),
            });
            return;
        }
        let from = self.cursor;
        self.write(&put.text.repeat(times as usize));
        if put.text.is_empty() || put.text.contains('\n') {
            self.go_to(from);
        } else {
            self.go_to(Position {
                column: self.cursor.column.saturating_sub(1),
                ..self.cursor
            });
        }
    }

    fn join(&mut self, first: u32, last: u32) {
        let mut column = 0;
        for _ in first..last {
            let next = self.lines.remove(first as usize + 1);
            let next = next.trim_start();
            let text = &mut self.lines[first as usize];
            column = length(text);
            let spaced = text.is_empty() || text.ends_with([' ', '\t']);
            if !spaced && !next.is_empty() && !next.starts_with(')') {
                text.push(' ');
            }
            text.push_str(next);
        }
        self.go_to(Position {
            line: first,
            column,
        });
    }

    /// Changes each character of a span but the line ends.
    fn replace_each(&mut self, span: Span, with: impl Fn(&str) -> String) {
        for line in span.from.line..=span.to.line {
            let text = &mut self.lines[line as usize];
            let all = length(text);
            let from = if span.lines || line > span.from.line {
                0
            } else {
                span.from.column
            };
            let to = if span.lines || line < span.to.line {
                all
            } else {
                span.to.column
            };
            let middle: String = slice(text, from, to).graphemes(true).map(&with).collect();
            *text = format!("{}{middle}{}", slice(text, 0, from), slice(text, to, all));
        }
    }

    fn copied(&self, span: Span) -> String {
        let mut copied = String::new();
        for line in span.from.line..=span.to.line {
            if line > span.from.line {
                copied.push('\n');
            }
            let from = if span.lines || line > span.from.line {
                0
            } else {
                span.from.column
            };
            let to = if span.lines || line < span.to.line {
                u32::MAX
            } else {
                span.to.column
            };
            copied.push_str(slice(self.text(line), from, to));
        }
        copied
    }

    /// Takes a span out to write there: of whole lines an empty one stays.
    fn empty(&mut self, span: Span) {
        self.cursor = span.from;
        if span.lines {
            let lines = span.from.line as usize..=span.to.line as usize;
            self.lines.splice(lines, [String::new()]);
            self.cursor.column = 0;
        } else {
            self.remove(span);
        }
    }

    fn remove(&mut self, span: Span) {
        let (first, last) = (span.from.line as usize, span.to.line as usize);
        if span.lines {
            self.lines.drain(first..=last);
            if self.lines.is_empty() {
                self.lines.push(String::new());
            }
            return;
        }
        let rest = self.split_line(span.to);
        if first < last {
            self.split_line(span.from);
        } else {
            // What was cut off is no part of the line any more.
            let kept = slice(&self.lines[first], 0, span.from.column).len();
            self.lines[first].truncate(kept);
        }
        self.lines[first].push_str(&rest);
        self.lines.drain(first + 1..=last);
    }

    /// `.`, with another number when one is given.
    fn again(&mut self, last: Repeat, count: Option<u32>) {
        let mut command = last.command;
        command.count = count.or(command.count);
        if let Some((lines, columns, by_lines)) = last.shape {
            self.visual = Some(Visual {
                from: self.cursor,
                lines: by_lines,
                to_end: false,
            });
            let column = if lines == 0 {
                self.cursor.column + columns.max(1) - 1
            } else {
                columns.max(1) - 1
            };
            self.go_to(Position {
                line: self.cursor.line + lines,
                column,
            });
        }
        self.change(command);
        if self.insert.is_some() {
            self.write(&last.typed);
            self.end_insert();
        }
        self.last = Some(Repeat { command, ..last });
    }

    // ── Taking back ────────────────────────────────────────────────────

    fn state(&self) -> State {
        State {
            lines: self.lines.clone(),
            cursor: self.cursor,
        }
    }

    /// Remembers the text before a change.
    fn keep(&mut self, before: State) {
        if before.lines != self.lines {
            self.undo.push(before);
            self.redo.clear();
            if self.undo.len() > UNDO {
                self.undo.remove(0);
            }
        }
    }

    fn take_back(&mut self, forward: bool, times: u32) -> Did {
        for _ in 0..times {
            let from = if forward {
                &mut self.redo
            } else {
                &mut self.undo
            };
            let Some(state) = from.pop() else { break };
            let now = self.state();
            // Where the two differ first.
            let line = now
                .lines
                .iter()
                .zip(&state.lines)
                .position(|(a, b)| a != b)
                .unwrap_or(state.lines.len() - 1);
            let to = if state.cursor.line as usize == line || !forward {
                state.cursor
            } else {
                Position {
                    line: line as u32,
                    column: 0,
                }
            };
            if forward {
                self.undo.push(now);
            } else {
                self.redo.push(now);
            }
            self.lines = state.lines;
            self.go_to(to);
        }
        DONE
    }
}

const DONE: Did = Did::Done { copied: None };

enum End {
    Changed,
    Copied(String),
    Insert { times: u32 },
}

fn split(text: &str) -> Vec<String> {
    text.split('\n').map(Into::into).collect()
}

/// Before the first character that is no white space, which may be the end.
fn indent(text: &str) -> u32 {
    length(text) - length(text.trim_start())
}

fn toggled(character: &str) -> String {
    if character.chars().any(char::is_uppercase) {
        character.to_lowercase()
    } else {
        character.to_uppercase()
    }
}

/// What was typed between two texts, by where the cursor is after it.
fn written(before: &str, after: &str, cursor: usize) -> String {
    let same = |a: &mut dyn Iterator<Item = char>, b: &mut dyn Iterator<Item = char>| {
        a.zip(b).take_while(|(a, b)| a == b).count()
    };
    let (old, new) = (before.chars().count(), after.chars().count());
    let end = same(&mut before.chars().rev(), &mut after.chars().rev());
    let start = same(&mut before.chars(), &mut after.chars());
    if new >= old && cursor >= new - old && start + new >= cursor + old && end + cursor >= new {
        let grown = new - old;
        return after.chars().skip(cursor - grown).take(grown).collect();
    }
    let start = start.min(old).min(new);
    let end = end.min(old - start).min(new - start);
    after.chars().skip(start).take(new - start - end).collect()
}

/// Keys that move as a letter does.
fn plain(key: Key) -> Key {
    let as_char = match key {
        key if key.is(Code::Left) || key.is(Code::Backspace) => 'h',
        key if key.is(Code::Down) => 'j',
        key if key.is(Code::Up) => 'k',
        key if key.is(Code::Right) || key.is(Code::Char(' ')) => 'l',
        key if key.is(Code::Home) => '0',
        key if key.is(Code::End) => '$',
        key if key.is(Code::Delete) => 'x',
        key => return key,
    };
    as_char.into()
}

/// Reads the keys of a complete command.
fn read(keys: &[char], visual: bool) -> Option<Command> {
    let mut keys = keys;
    let first = number(&mut keys);
    if let ['"', _, rest @ ..] = keys {
        keys = rest;
    }
    let second = number(&mut keys);
    let mut counts = [first, second].into_iter().flatten().reduce(times);
    let (&kind, rest) = keys.split_first()?;
    keys = rest;
    let what = match kind {
        'd' | 'c' | 'y' if visual => What::Operate(kind, Along::Selection),
        'd' | 'c' | 'y' => {
            let inner = number(&mut keys);
            counts = [counts, inner].into_iter().flatten().reduce(times);
            while let ['v' | 'V', rest @ ..] = keys {
                keys = rest;
            }
            What::Operate(
                kind,
                match keys {
                    [again] if *again == kind => Along::Lines,
                    [around @ ('i' | 'a'), object] => Along::Object {
                        kind: *object,
                        around: *around == 'a',
                    },
                    [sign @ (';' | ',')] => Along::FindAgain {
                        reverse: *sign == ',',
                    },
                    keys => Along::Motion(motion(keys)?),
                },
            )
        }
        'i' | 'a' if visual => What::Select {
            kind: *keys.first()?,
            around: kind == 'a',
        },
        'x' | 's' if visual => What::Operate(if kind == 'x' { 'd' } else { 'c' }, Along::Selection),
        'x' => What::Operate('d', Along::Motion(Motion::Right)),
        'X' if !visual => What::Operate('d', Along::Motion(Motion::Left)),
        's' => What::Operate('c', Along::Motion(Motion::Right)),
        'S' if !visual => What::Operate('c', Along::Lines),
        'Y' if !visual => What::Operate('y', Along::Lines),
        'D' if !visual => What::Operate('d', Along::Motion(Motion::LineEnd)),
        'C' if !visual => What::Operate('c', Along::Motion(Motion::LineEnd)),
        ';' | ',' => What::FindAgain {
            reverse: kind == ',',
        },
        'r' => What::Simple('r', keys.first().copied()),
        'u' | '.' | 'v' | 'V' | 'p' | 'P' | 'J' | '~' | 'i' | 'a' | 'I' | 'A' | 'o' | 'O' => {
            What::Simple(kind, None)
        }
        _ => {
            let mut all = vec![kind];
            all.extend(keys);
            What::Move(motion(&all)?)
        }
    };
    Some(Command {
        count: counts,
        what,
    })
}

fn times(a: u32, b: u32) -> u32 {
    a.saturating_mul(b).min(MOST)
}

/// Takes a number off the front.
fn number(keys: &mut &[char]) -> Option<u32> {
    let mut number = None;
    while let [digit, rest @ ..] = keys
        && let Some(digit) = digit.to_digit(10)
        && (digit > 0 || number.is_some())
    {
        number = Some((number.unwrap_or(0) * 10 + digit).min(MOST));
        *keys = rest;
    }
    number
}

fn motion(keys: &[char]) -> Option<Motion> {
    Some(match keys {
        ['h'] => Motion::Left,
        ['j'] => Motion::Down,
        ['k'] => Motion::Up,
        ['l'] => Motion::Right,
        ['w'] => Motion::Word(Size::Small),
        ['b'] => Motion::WordBack(Size::Small),
        ['e'] => Motion::WordEnd(Size::Small),
        ['W'] => Motion::Word(Size::Big),
        ['B'] => Motion::WordBack(Size::Big),
        ['E'] => Motion::WordEnd(Size::Big),
        ['0'] => Motion::LineStart,
        ['^'] => Motion::LineText,
        ['$'] => Motion::LineEnd,
        ['g', 'g'] => Motion::Top,
        ['G'] => Motion::Bottom,
        ['{'] => Motion::PreviousParagraph,
        ['}'] => Motion::NextParagraph,
        [kind @ ('f' | 'F' | 't' | 'T'), what] => Motion::Find(Find {
            what: *what,
            till: matches!(kind, 't' | 'T'),
            back: matches!(kind, 'F' | 'T'),
            again: false,
        }),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::key;

    const CODE: &str = "let 名前 = foo(bar, [1, 2]);\n\n  second line\nlast one";
    const JAPANESE: &str = "新しい会話を始める、foo_bar と README です。\n日本語 テスト";
    const PROSE: &str = "say \"it is\" (or {not}) now, go";

    fn press(editor: &mut Editor, keys: &str) -> Did {
        let mut did = Did::Nothing;
        for key in key::parse(keys).unwrap() {
            did = editor.key(key);
        }
        did
    }

    /// Runs commands with the cursor on the first character; `@` writes what
    /// follows and ends Insert mode.
    fn after(text: &str, commands: &str) -> Editor {
        let mut editor = Editor::new(text);
        editor.go_to(Position::default());
        for command in commands.split(' ') {
            if let Some(typed) = command.strip_prefix('@') {
                assert!(editor.is_insert(), "{commands}");
                editor.write(typed);
                editor.end_insert();
            } else {
                press(&mut editor, command);
            }
        }
        editor
    }

    /// Vim 9.1 did the same with the same keys: the text after them, and the
    /// line and the character the cursor is on.
    #[test]
    #[rustfmt::skip]
    fn it_does_what_vim_does() {
        let seen = [
            (CODE, "w dw", "let = foo(bar, [1, 2]);\n\n  second line\nlast one", (0, 4)),
            (CODE, "w cw @x", "let x = foo(bar, [1, 2]);\n\n  second line\nlast one", (0, 4)),
            (CODE, "w 2dw", "let foo(bar, [1, 2]);\n\n  second line\nlast one", (0, 4)),
            (CODE, "f( di(", "let 名前 = foo();\n\n  second line\nlast one", (0, 13)),
            (CODE, "f( da(", "let 名前 = foo;\n\n  second line\nlast one", (0, 12)),
            (CODE, "f( ci( @a", "let 名前 = foo(a);\n\n  second line\nlast one", (0, 13)),
            (CODE, "f[ di]", "let 名前 = foo(bar, []);\n\n  second line\nlast one", (0, 19)),
            (CODE, "dd", "\n  second line\nlast one", (0, 0)),
            (CODE, "dd p", "\nlet 名前 = foo(bar, [1, 2]);\n  second line\nlast one", (1, 0)),
            (CODE, "yy P", "let 名前 = foo(bar, [1, 2]);\nlet 名前 = foo(bar, [1, 2]);\n\n  second line\nlast one", (0, 0)),
            (CODE, "yy 2p", "let 名前 = foo(bar, [1, 2]);\nlet 名前 = foo(bar, [1, 2]);\nlet 名前 = foo(bar, [1, 2]);\n\n  second line\nlast one", (1, 0)),
            (CODE, "d}", "\n  second line\nlast one", (0, 0)),
            (CODE, "G d{", "let 名前 = foo(bar, [1, 2]);\nlast one", (1, 0)),
            (CODE, "$ x", "let 名前 = foo(bar, [1, 2])\n\n  second line\nlast one", (0, 24)),
            (CODE, "D", "\n\n  second line\nlast one", (0, 0)),
            (CODE, "C @x", "x\n\n  second line\nlast one", (0, 0)),
            (CODE, "dj", "  second line\nlast one", (0, 2)),
            (CODE, "G dk", "let 名前 = foo(bar, [1, 2]);\n", (1, 0)),
            (CODE, "dG", "", (0, 0)),
            (CODE, "j dd", "let 名前 = foo(bar, [1, 2]);\n  second line\nlast one", (1, 2)),
            (CODE, "J", "let 名前 = foo(bar, [1, 2]);\n  second line\nlast one", (0, 25)),
            (CODE, "3J", "let 名前 = foo(bar, [1, 2]); second line\nlast one", (0, 26)),
            (CODE, "G k J", "let 名前 = foo(bar, [1, 2]);\n\n  second line last one", (2, 13)),
            (CODE, "w ~", "let 名前 = foo(bar, [1, 2]);\n\n  second line\nlast one", (0, 5)),
            (CODE, "3~", "LET 名前 = foo(bar, [1, 2]);\n\n  second line\nlast one", (0, 3)),
            (CODE, "rX", "Xet 名前 = foo(bar, [1, 2]);\n\n  second line\nlast one", (0, 0)),
            (CODE, "3rX", "XXX 名前 = foo(bar, [1, 2]);\n\n  second line\nlast one", (0, 2)),
            (CODE, "w r<CR>", "let \n前 = foo(bar, [1, 2]);\n\n  second line\nlast one", (1, 0)),
            (CODE, "o @x", "let 名前 = foo(bar, [1, 2]);\nx\n\n  second line\nlast one", (1, 0)),
            (CODE, "O @x", "x\nlet 名前 = foo(bar, [1, 2]);\n\n  second line\nlast one", (0, 0)),
            (CODE, "2o @x", "let 名前 = foo(bar, [1, 2]);\nx\nx\n\n  second line\nlast one", (2, 0)),
            (CODE, "A @x", "let 名前 = foo(bar, [1, 2]);x\n\n  second line\nlast one", (0, 26)),
            (CODE, "2j I @x", "let 名前 = foo(bar, [1, 2]);\n\n  xsecond line\nlast one", (2, 2)),
            (CODE, "3i @ab", "ababablet 名前 = foo(bar, [1, 2]);\n\n  second line\nlast one", (0, 5)),
            (CODE, "w dt(", "let (bar, [1, 2]);\n\n  second line\nlast one", (0, 4)),
            (CODE, "f, ; dF(", "let 名前 = foo, 2]);\n\n  second line\nlast one", (0, 12)),
            (CODE, "$ dT[", "let 名前 = foo(bar, [;\n\n  second line\nlast one", (0, 19)),
            (CODE, "t( ; x", "let 名前 = fo(bar, [1, 2]);\n\n  second line\nlast one", (0, 11)),
            (CODE, "e x", "le 名前 = foo(bar, [1, 2]);\n\n  second line\nlast one", (0, 2)),
            (CODE, "W W x", "let 名前  foo(bar, [1, 2]);\n\n  second line\nlast one", (0, 7)),
            (CODE, "$ B x", "let 名前 = foo(bar, [1, ]);\n\n  second line\nlast one", (0, 22)),
            (CODE, "E x", "le 名前 = foo(bar, [1, 2]);\n\n  second line\nlast one", (0, 2)),
            (CODE, "dw .", "= foo(bar, [1, 2]);\n\n  second line\nlast one", (0, 0)),
            (CODE, "dw 3.", "(bar, [1, 2]);\n\n  second line\nlast one", (0, 0)),
            (CODE, "dw w . u", "名前 = foo(bar, [1, 2]);\n\n  second line\nlast one", (0, 3)),
            (CODE, "dw . u u <C-r>", "名前 = foo(bar, [1, 2]);\n\n  second line\nlast one", (0, 0)),
            (CODE, "cw @foo w .", "foo foo = foo(bar, [1, 2]);\n\n  second line\nlast one", (0, 6)),
            (CODE, "v e d", " 名前 = foo(bar, [1, 2]);\n\n  second line\nlast one", (0, 0)),
            (CODE, "v j d", "  second line\nlast one", (0, 0)),
            (CODE, "V j d", "  second line\nlast one", (0, 2)),
            (CODE, "V p", "\n\n  second line\nlast one", (0, 0)),
            (CODE, "yw w v e p", "let let  = foo(bar, [1, 2]);\n\n  second line\nlast one", (0, 7)),
            (CODE, "v i( d", "let 名前 = foo();\n\n  second line\nlast one", (0, 13)),
            (CODE, "w v iw d", "let  = foo(bar, [1, 2]);\n\n  second line\nlast one", (0, 4)),
            (CODE, "V J", "let 名前 = foo(bar, [1, 2]);\n  second line\nlast one", (0, 25)),
            (CODE, "v e ~", "LET 名前 = foo(bar, [1, 2]);\n\n  second line\nlast one", (0, 0)),
            (CODE, "v e rx", "xxx 名前 = foo(bar, [1, 2]);\n\n  second line\nlast one", (0, 0)),
            (CODE, "v e o x", " 名前 = foo(bar, [1, 2]);\n\n  second line\nlast one", (0, 0)),
            (CODE, "dap", "  second line\nlast one", (0, 2)),
            (CODE, "2j dip", "let 名前 = foo(bar, [1, 2]);\n", (1, 0)),
            (CODE, "cc @x", "x\n\n  second line\nlast one", (0, 0)),
            (CODE, "j cc @x", "let 名前 = foo(bar, [1, 2]);\nx\n  second line\nlast one", (1, 0)),
            (CODE, "S @x", "x\n\n  second line\nlast one", (0, 0)),
            (CODE, "s @x", "xet 名前 = foo(bar, [1, 2]);\n\n  second line\nlast one", (0, 0)),
            (CODE, "2s @x", "xt 名前 = foo(bar, [1, 2]);\n\n  second line\nlast one", (0, 0)),
            (CODE, "X", "let 名前 = foo(bar, [1, 2]);\n\n  second line\nlast one", (0, 0)),
            (CODE, "$ X", "let 名前 = foo(bar, [1, 2];\n\n  second line\nlast one", (0, 24)),
            (CODE, "x p", "elt 名前 = foo(bar, [1, 2]);\n\n  second line\nlast one", (0, 1)),
            (CODE, "2yw $ p", "let 名前 = foo(bar, [1, 2]);let 名前 \n\n  second line\nlast one", (0, 32)),
            (CODE, "y$ G p", "let 名前 = foo(bar, [1, 2]);\n\n  second line\nllet 名前 = foo(bar, [1, 2]);ast one", (3, 26)),
            (CODE, "c} @x", "x\n\n  second line\nlast one", (0, 0)),
            (JAPANESE, "dw", "しい会話を始める、foo_bar と README です。\n日本語 テスト", (0, 0)),
            (JAPANESE, "w dw", "新会話を始める、foo_bar と README です。\n日本語 テスト", (0, 1)),
            (JAPANESE, "w w cw @話", "新しい話を始める、foo_bar と README です。\n日本語 テスト", (0, 3)),
            (JAPANESE, "diw", "しい会話を始める、foo_bar と README です。\n日本語 テスト", (0, 0)),
            (JAPANESE, "w daw", "新会話を始める、foo_bar と README です。\n日本語 テスト", (0, 1)),
            (JAPANESE, "$ dB", "新しい会話を始める、foo_bar と README 。\n日本語 テスト", (0, 27)),
            (JAPANESE, "dW", "と README です。\n日本語 テスト", (0, 0)),
            (JAPANESE, "4l x", "新しい会を始める、foo_bar と README です。\n日本語 テスト", (0, 4)),
            (JAPANESE, "4l j x", "新しい会話を始める、foo_bar と README です。\n日本語 スト", (1, 4)),
            (JAPANESE, "f、 x", "新しい会話を始めるfoo_bar と README です。\n日本語 テスト", (0, 9)),
            (JAPANESE, "dt、", "、foo_bar と README です。\n日本語 テスト", (0, 0)),
            (JAPANESE, "yiw P", "新新しい会話を始める、foo_bar と README です。\n日本語 テスト", (0, 0)),
            (JAPANESE, "J", "新しい会話を始める、foo_bar と README です。 日本語 テスト", (0, 30)),
            (JAPANESE, "3x p", "会新しい話を始める、foo_bar と README です。\n日本語 テスト", (0, 3)),
            (JAPANESE, "$ db", "新しい会話を始める、foo_bar と README 。\n日本語 テスト", (0, 27)),
            (JAPANESE, "j ciw @新 u", "新しい会話を始める、foo_bar と README です。\n日本語 テスト", (1, 0)),
            (JAPANESE, "~", "新しい会話を始める、foo_bar と README です。\n日本語 テスト", (0, 1)),
            (JAPANESE, "3rあ", "あああ会話を始める、foo_bar と README です。\n日本語 テスト", (0, 2)),
            (PROSE, "di\"", "say \"\" (or {not}) now, go", (0, 5)),
            (PROSE, "w w da\"", "say (or {not}) now, go", (0, 4)),
            (PROSE, "ca\" @x", "say x(or {not}) now, go", (0, 4)),
            (PROSE, "f{ di{", "say \"it is\" (or {}) now, go", (0, 17)),
            (PROSE, "f{ 2di(", "say \"it is\" (or {not}) now, go", (0, 16)),
            (PROSE, "f{ dab", "say \"it is\"  now, go", (0, 12)),
            (PROSE, "f{ daB", "say \"it is\" (or ) now, go", (0, 16)),
            (PROSE, "f{ ci{ @x", "say \"it is\" (or {x}) now, go", (0, 17)),
            (PROSE, "$ daw", "say \"it is\" (or {not}) now,", (0, 26)),
            (PROSE, "$ diw", "say \"it is\" (or {not}) now, ", (0, 27)),
            (PROSE, "w dE", "say  is\" (or {not}) now, go", (0, 4)),
            (PROSE, "df(", "or {not}) now, go", (0, 0)),
            (PROSE, "$ dF{", "say \"it is\" (or o", (0, 16)),
            (PROSE, "$ dB", "say \"it is\" (or {not}) now, o", (0, 28)),
            (PROSE, "yi\" $ p", "say \"it is\" (or {not}) now, goit is", (0, 34)),
            (PROSE, "v a\" d", "say (or {not}) now, go", (0, 4)),
        ];
        for (text, commands, expected, cursor) in seen {
            let editor = after(text, commands);
            let at = (editor.cursor.line, editor.cursor.column);
            assert_eq!((editor.whole().as_str(), at), (expected, cursor), "{commands} in {text:?}");
        }
    }

    #[test]
    fn offsets_count_scalar_values() {
        let mut editor = Editor::new("か\u{3099}き\n👨‍👩‍👧x");
        assert_eq!(editor.cursor_offset(), 9);
        editor.click(2);
        assert_eq!(editor.cursor, Position { line: 0, column: 1 });
        editor.click(1);
        assert_eq!(editor.cursor_offset(), 0, "not within a character");
        press(&mut editor, "jv");
        assert_eq!(editor.selected(), Some((4, 9)));
        press(&mut editor, "x");
        assert_eq!(editor.whole(), "か\u{3099}き\nx");
    }

    #[test]
    fn typing_is_one_change_and_can_be_repeated() {
        let mut editor = after("one two", "cw");
        // As the native field tells it, composed text included.
        editor.written("に two", 1);
        editor.written("日本 two", 2);
        editor.end_insert();
        press(&mut editor, "w.");
        assert_eq!(editor.whole(), "日本 日本");
        press(&mut editor, "u");
        assert_eq!(editor.whole(), "日本 two");
        press(&mut editor, "u");
        assert_eq!(editor.whole(), "one two");
        press(&mut editor, "<C-r>");
        assert_eq!(editor.whole(), "日本 two");
    }

    #[test]
    fn insert_mode_deletes_words_and_lines() {
        let mut editor = Editor::new("foo_bar 会話を  \nx");
        editor.insert_near();
        editor.delete_word();
        editor.delete_word();
        assert_eq!(editor.whole(), "foo_bar 会話を  ");
        editor.delete_word();
        assert_eq!(editor.whole(), "foo_bar 会話");
        editor.delete_word();
        assert_eq!(editor.whole(), "foo_bar ");
        editor.delete_line_start();
        assert!(editor.is_empty());
        editor.delete_word();
        assert!(editor.is_empty());
    }

    #[test]
    fn what_is_no_command_does_nothing() {
        let mut editor = Editor::new("one two");
        for keys in ["gz", "zt", "d!", "ci!", ":", "/", "Q", ">>", "<F5>", "\"a"] {
            assert!(
                !matches!(press(&mut editor, keys), Did::Done { .. }),
                "{keys}"
            );
            editor.give_up();
        }
        assert_eq!(editor.whole(), "one two");
        assert_eq!(press(&mut editor, "k"), Did::Above);
        assert_eq!(press(&mut editor, "j"), Did::Below);
        let copied = Some("one two".into());
        assert_eq!(press(&mut editor, "yy"), Did::Done { copied });
    }
}
