//! What a terminal shows, made out from what its program prints.

use std::time::Duration;

use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::Line;
use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::vte::ansi::{self, NamedColor, Processor, Timeout};

use crate::Size;
use crate::query::{appearance, sift};
use crate::redraw::{LOOK_OF_BLANK, is_blank, redraw};
use crate::scan::{Piece, Scanner};
use crate::vt::Vt;

/// A terminal without a window: takes what a program prints, answers what it
/// asks, and says what is to be seen.
pub struct Screen {
    size: Size,
    scanner: Scanner,
    processor: Processor<Unbuffered>,
    pub(crate) vt: Vt,
}

/// Has the parser act on a synchronized update as it comes, not when it is
/// complete, so that the screen always holds all that was fed to it.
#[derive(Default)]
struct Unbuffered;

impl Timeout for Unbuffered {
    fn set_timeout(&mut self, _: Duration) {}

    fn clear_timeout(&mut self) {}

    fn pending_timeout(&self) -> bool {
        false
    }
}

/// What came of [`Screen::feed`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fed {
    /// What the terminal replies to the program's queries: write it to the
    /// program.
    pub answer: Vec<u8>,
    /// The same bytes without those queries, for other emulators that show
    /// the terminal, so that nothing is answered twice. Always whole
    /// sequences and characters: what has only begun comes with a later call.
    pub shown: Vec<u8>,
    /// The program rang the bell.
    pub bell: bool,
}

/// Where the cursor is, counted from 0, within the visible rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cursor {
    pub row: usize,
    pub col: usize,
    pub shape: CursorShape,
    pub visible: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum CursorShape {
    /// The program did not choose one.
    #[default]
    Default,
    Block,
    Bar,
    Underline,
}

/// What a program asked of the terminal that decides how keys, pastes and
/// the mouse reach it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modes {
    /// Arrows, Home and End are sent as `ESC O` (DECCKM).
    pub application_cursor: bool,
    pub application_keypad: bool,
    pub bracketed_paste: bool,
    /// The program is told when the terminal gains or loses the focus.
    pub focus: bool,
    pub mouse: Mouse,
    /// Mouse events are sent in the SGR form, else in the oldest one.
    pub sgr_mouse: bool,
    /// The flags of the kitty keyboard protocol in force, 0 for none.
    pub kitty: u8,
    /// xterm's modifyOtherKeys, 0 to 2.
    pub modify_other_keys: u8,
}

/// Which mouse events a program wants.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Mouse {
    #[default]
    None,
    Click,
    /// Clicks, and motion while a button is down.
    Drag,
    /// Clicks and all motion.
    Motion,
}

/// A colour as the program chose it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum Color {
    /// The terminal's own text or background colour.
    #[default]
    Default,
    /// One of the 256: 0 to 15 are the theme's, the others are fixed.
    Indexed(u8),
    Rgb(u8, u8, u8),
}

/// Neighbouring cells of a row that look the same.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Run {
    pub text: String,
    /// How many cells it covers. The characters of a run are all as wide:
    /// one cell each, or two.
    pub cells: usize,
    pub fg: Color,
    pub bg: Color,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// Text and background colour change places.
    pub inverse: bool,
}

impl Screen {
    /// An empty terminal that remembers `scrollback` rows above the visible
    /// ones and tells programs that ask that it is `dark`. It has at least
    /// two columns and a row.
    pub fn new(size: Size, scrollback: usize, dark: bool) -> Self {
        Self {
            size,
            scanner: Scanner::default(),
            processor: Processor::new(),
            vt: Vt::new(size, scrollback, dark),
        }
    }

    /// Takes what the program printed. A sequence may be split anywhere
    /// between two calls.
    pub fn feed(&mut self, bytes: &[u8]) -> Fed {
        let mut shown = Vec::with_capacity(bytes.len());
        let fed = self.take(bytes, |bytes| shown.extend_from_slice(bytes));
        Fed { shown, ..fed }
    }

    /// [`Self::feed`] where no other emulator shows the terminal: returns
    /// only what it replies to the program.
    pub fn show(&mut self, bytes: &[u8]) -> Vec<u8> {
        self.take(bytes, |_| {}).answer
    }

    /// Hands what is no query to `shown` as well.
    fn take(&mut self, bytes: &[u8], mut shown: impl FnMut(&[u8])) -> Fed {
        let mut fed = Fed::default();
        let mut input = bytes;
        while let Some(piece) = self.scanner.next(&mut input) {
            match piece {
                Piece::Text(text) => {
                    self.processor.advance(&mut self.vt, text.as_bytes());
                    shown(text.as_bytes());
                }
                Piece::Sequence(sequence) => {
                    let rest = sift(&mut self.vt, sequence, &mut fed.answer);
                    self.processor.advance(&mut self.vt, &rest);
                    shown(&rest);
                }
            }
        }
        fed.bell = std::mem::take(&mut self.vt.bell);
        fed
    }

    pub fn resize(&mut self, size: Size) {
        self.size = size;
        self.vt.resize(size);
    }

    /// Changes what a program that asks for the colours is told. Returns
    /// what to write to one that wants to hear of the change, mostly
    /// nothing.
    pub fn set_dark(&mut self, dark: bool) -> Vec<u8> {
        let changed = self.vt.dark != dark;
        self.vt.dark = dark;
        if changed && self.vt.color_reports {
            appearance(dark).to_vec()
        } else {
            Vec::new()
        }
    }

    pub fn size(&self) -> Size {
        self.size
    }

    /// A full reset and then all there is, as bytes that make an emulator of
    /// the same size show the same and behave the same: up to `scrollback`
    /// rows of history, both screens, colours, modes, cursor and title. What
    /// `shown` holds from the next [`Self::feed`] on follows it seamlessly.
    pub fn redraw(&self, scrollback: usize) -> Vec<u8> {
        redraw(&self.vt, scrollback)
    }

    /// [`Self::redraw`] for [`Host::checkpoint`](crate::Host::checkpoint):
    /// with the beginning of a sequence whose end has not come yet, so that
    /// a new screen fed with it goes on exactly where this one is.
    pub fn checkpoint(&self, scrollback: usize) -> Vec<u8> {
        let mut state = self.redraw(scrollback);
        state.extend_from_slice(&self.scanner.begun());
        state
    }

    /// The last `lines` lines as plain text, with those that scrolled away.
    /// Rows that belong to one line, as it was too long, are put together.
    /// Empty rows at the end do not count.
    pub fn text(&self, lines: usize) -> String {
        let grid = self.vt.grid();
        let mut found = Vec::new();
        let mut line = String::new();
        // From the bottom up, as only the end is wanted.
        for row in (grid.topmost_line().0..=grid.bottommost_line().0).rev() {
            let cells = &grid[Line(row)][..];
            line.insert_str(0, &plain(cells));
            let continues = row > grid.topmost_line().0 && wraps(&grid[Line(row - 1)][..]);
            if continues {
                continue;
            }
            line.truncate(line.trim_end().len());
            if !line.is_empty() || !found.is_empty() {
                found.push(std::mem::take(&mut line));
            }
            if found.len() == lines {
                break;
            }
        }
        found.reverse();
        found.join("\n")
    }

    /// The visible rows as plain text, without spaces at their ends.
    pub fn rows(&self) -> Vec<String> {
        let grid = self.vt.grid();
        (0..grid.screen_lines() as i32)
            .map(|row| {
                let mut text = plain(&grid[Line(row)][..]);
                text.truncate(text.trim_end().len());
                text
            })
            .collect()
    }

    pub fn cursor(&self) -> Cursor {
        let point = self.vt.grid().cursor.point;
        Cursor {
            row: point.line.0 as usize,
            col: point.column.0,
            shape: self.vt.shape,
            visible: self.vt.term.mode().contains(TermMode::SHOW_CURSOR),
        }
    }

    /// Whether the program uses the alternate screen, as full-screen
    /// programs do.
    pub fn alternate(&self) -> bool {
        self.vt.alternate
    }

    /// Whether the program is in the middle of drawing and said so
    /// (synchronized output): what is shown now is not meant to be seen. A
    /// program that ends there never says that it is done.
    pub fn updating(&self) -> bool {
        self.vt.updating
    }

    /// The title the program set.
    pub fn title(&self) -> Option<&str> {
        self.vt.title.as_deref()
    }

    pub fn modes(&self) -> Modes {
        self.vt.modes()
    }

    /// How many rows there are, those that scrolled away and the visible.
    pub fn total(&self) -> usize {
        self.vt.grid().total_lines()
    }

    /// A row for an app that draws it, counted from the oldest one: the
    /// visible ones are the last of [`Self::total`]. Without the empty cells
    /// at its end; empty beyond the last row.
    pub fn line(&self, row: usize) -> Vec<Run> {
        let grid = self.vt.grid();
        if row >= grid.total_lines() {
            return Vec::new();
        }
        let cells = &grid[Line(row as i32 - grid.history_size() as i32)][..];
        let empty = |cell: &Cell| is_blank(cell) && self.background(cell) == Color::Default;
        let end = cells
            .iter()
            .rposition(|cell| !empty(cell))
            .map_or(0, |at| at + 1);

        let mut runs: Vec<Run> = Vec::new();
        let mut last: Option<Look> = None;
        for cell in &cells[..end] {
            if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                if let Some(run) = runs.last_mut() {
                    run.cells += 1;
                }
                continue;
            }
            let look = self.look(cell);
            let run = match (&last, runs.last_mut()) {
                (Some(last), Some(run))
                    if *last == look || (is_blank(cell) && last.hides(look)) =>
                {
                    run
                }
                _ => {
                    last = Some(look);
                    runs.push(look.run());
                    runs.last_mut().expect("just pushed")
                }
            };
            run.cells += 1;
            push(&mut run.text, cell);
        }
        runs
    }

    fn look(&self, cell: &Cell) -> Look {
        Look {
            fg: self.color(cell.fg, NamedColor::Foreground),
            bg: self.background(cell),
            flags: cell.flags
                & (LOOK_OF_BLANK | Flags::BOLD | Flags::DIM | Flags::ITALIC | Flags::HIDDEN),
            wide: cell.flags.contains(Flags::WIDE_CHAR),
        }
    }

    fn background(&self, cell: &Cell) -> Color {
        self.color(cell.bg, NamedColor::Background)
    }

    /// `own` is the terminal's own colour in this place.
    fn color(&self, color: ansi::Color, own: NamedColor) -> Color {
        let colors = self.vt.term.colors();
        let changed = |index: usize| colors[index].map(|rgb| Color::Rgb(rgb.r, rgb.g, rgb.b));
        match color {
            ansi::Color::Spec(rgb) => Color::Rgb(rgb.r, rgb.g, rgb.b),
            ansi::Color::Indexed(index) => changed(index.into()).unwrap_or(Color::Indexed(index)),
            ansi::Color::Named(name) => match name as usize {
                index @ 0..16 => changed(index).unwrap_or(Color::Indexed(index as u8)),
                _ => changed(own as usize).unwrap_or_default(),
            },
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Look {
    fg: Color,
    bg: Color,
    flags: Flags,
    wide: bool,
}

impl Look {
    /// Whether a blank that looks like `blank` can be written like this and
    /// nobody sees a difference.
    fn hides(self, blank: Look) -> bool {
        !self.wide && self.bg == blank.bg && !self.flags.intersects(LOOK_OF_BLANK)
    }

    fn run(self) -> Run {
        let has = |flag| self.flags.contains(flag);
        Run {
            text: String::new(),
            cells: 0,
            fg: self.fg,
            bg: self.bg,
            bold: has(Flags::BOLD),
            dim: has(Flags::DIM),
            italic: has(Flags::ITALIC),
            underline: self.flags.intersects(Flags::ALL_UNDERLINES),
            strike: has(Flags::STRIKEOUT),
            inverse: has(Flags::INVERSE),
        }
    }
}

fn wraps(cells: &[Cell]) -> bool {
    cells
        .last()
        .is_some_and(|cell| cell.flags.contains(Flags::WRAPLINE))
}

fn plain(cells: &[Cell]) -> String {
    let mut text = String::with_capacity(cells.len());
    for cell in cells {
        if !cell
            .flags
            .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
        {
            push(&mut text, cell);
        }
    }
    text
}

fn push(text: &mut String, cell: &Cell) {
    // A tab stands in its first cell; the others are blanks.
    let hidden = cell.flags.contains(Flags::HIDDEN) || cell.c == '\t';
    text.push(if hidden { ' ' } else { cell.c });
    if !hidden {
        text.extend(cell.zerowidth().unwrap_or_default());
    }
}
