//! Writes a whole terminal down as the bytes that make an emulator of the
//! same size show it and behave like it.

use alacritty_terminal::grid::{Charsets, Cursor, Dimensions, Grid};
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::cell::{Cell, Flags, Hyperlink};
use alacritty_terminal::vte::ansi::{CharsetIndex, Color, NamedColor, StandardCharset};
use unicode_width::UnicodeWidthChar;

use crate::vt::{COLOR_REPORTS, EMOJI_VARIATION, Vt, default_tabs};
use crate::{CursorShape, Mouse};

/// What of a cell's flags is its look.
const LOOK: Flags = Flags::INVERSE
    .union(Flags::BOLD)
    .union(Flags::DIM)
    .union(Flags::ITALIC)
    .union(Flags::HIDDEN)
    .union(Flags::STRIKEOUT)
    .union(Flags::ALL_UNDERLINES);
/// What can be seen of it without a character.
pub(crate) const LOOK_OF_BLANK: Flags = Flags::INVERSE
    .union(Flags::STRIKEOUT)
    .union(Flags::ALL_UNDERLINES);
const DEFAULT_BACKGROUND: Color = Color::Named(NamedColor::Background);

/// The end of ids `alacritty_terminal` gives to links that have none.
const NO_ID: &str = "_alacritty";

pub(crate) fn redraw(vt: &Vt, scrollback: usize) -> Vec<u8> {
    let mut painter = Painter {
        out: Vec::with_capacity(16 * 1024),
        pen: Cell::default(),
        link: None,
        charsets: Charsets::default(),
        shifted: false,
    };
    // A reset does not everywhere include the rows that scrolled away, and
    // hardly anywhere the colours.
    painter.put("\x1bc\x1b[3J\x1b]104\x1b\\\x1b]110\x1b\\\x1b]111\x1b\\\x1b]112\x1b\\");
    painter.colors(vt);
    for title in &vt.titles {
        painter.title(title.as_deref());
        painter.put("\x1b[22;2t");
    }
    painter.title(vt.title.as_deref());

    if !vt.alternate && vt.keyboard[1] != [0] {
        // Left behind for the next program there.
        painter.put("\x1b[?1049h");
        painter.keyboard(&vt.keyboard[1]);
        painter.put("\x1b[?1049l");
    }
    painter.screen(vt.main(), scrollback);
    if vt.alternate {
        // What is in force now is what comes back when the program leaves.
        let cursor = &vt.main().cursor;
        painter.cursor(vt.main(), cursor, 0);
        painter.charsets(cursor.charsets, false);
        painter.keyboard(&vt.keyboard[0]);
        painter.put("\x1b[?1049h");
        painter.pen(&Cell::default());
        painter.charsets(Charsets::default(), false);
        painter.put("\x1b[2J\x1b[H");
        painter.screen(vt.grid(), 0);
    }
    painter.keyboard(&vt.keyboard[usize::from(vt.alternate)]);
    painter.state(vt);
    painter.out
}

struct Painter {
    out: Vec<u8>,
    /// How the emulator writes the next character.
    pen: Cell,
    link: Option<Hyperlink>,
    charsets: Charsets,
    shifted: bool,
}

impl Painter {
    fn put(&mut self, text: &str) {
        self.out.extend_from_slice(text.as_bytes());
    }

    fn colors(&mut self, vt: &Vt) {
        const FOREGROUND: usize = NamedColor::Foreground as usize;
        for index in 0..=NamedColor::Cursor as usize {
            let Some(color) = vt.term.colors()[index] else {
                continue;
            };
            let code = match index {
                0..FOREGROUND => format!("4;{index}"),
                _ => (10 + index - FOREGROUND).to_string(),
            };
            let (r, g, b) = (color.r, color.g, color.b);
            self.put(&format!("\x1b]{code};rgb:{r:02x}/{g:02x}/{b:02x}\x1b\\"));
        }
    }

    fn title(&mut self, title: Option<&str>) {
        self.put("\x1b]2;");
        self.put(title.unwrap_or_default());
        self.put("\x1b\\");
    }

    /// Writes all rows from the top left, so that those before the last
    /// screenful scroll away.
    fn screen(&mut self, grid: &Grid<Cell>, scrollback: usize) {
        let rows = grid.screen_lines() as i32;
        let columns = grid.columns();
        let first = -(grid.history_size().min(scrollback) as i32);
        let mut continued = false;
        for line in first..rows {
            let cells = &grid[Line(line)][..];
            let next = (line + 1 < rows).then(|| &grid[Line(line + 1)][..]);
            // The next character wraps the line by itself, if there is one.
            let last = &cells[columns - 1];
            let wraps =
                last.flags.contains(Flags::WRAPLINE) && next.is_some_and(|next| used(next) > 0);
            // One that does not fit in the last column leaves it empty by
            // itself, and in its own look; unless only the mark behind it
            // makes it wide.
            let skips = last.flags.contains(Flags::LEADING_WIDE_CHAR_SPACER)
                && next.is_some_and(|next| {
                    next[0].c.width() == Some(2)
                        && looks_like(last, &next[0])
                        && last.hyperlink() == next[0].hyperlink()
                });
            let end = match (wraps, skips) {
                (true, true) => columns - 1,
                (true, false) => columns,
                (false, _) => used(cells),
            };
            self.cells(&cells[..end]);
            if !wraps {
                // The rest has one background. A row that came up while
                // another one was in force is filled with that.
                let rest = cells[columns - 1].bg;
                let filled = continued && cells[0].bg != DEFAULT_BACKGROUND;
                if end < columns && (rest != DEFAULT_BACKGROUND || filled) {
                    self.pen(&Cell {
                        bg: rest,
                        ..Cell::default()
                    });
                    self.put("\x1b[K");
                }
                if next.is_some() {
                    if self.pen.bg != DEFAULT_BACKGROUND {
                        self.pen(&Cell::default());
                    }
                    self.put("\r\n");
                }
            }
            continued = wraps;
        }
    }

    fn cells(&mut self, cells: &[Cell]) {
        for cell in cells {
            if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }
            let wide = cell.flags.contains(Flags::WIDE_CHAR);
            let unseen = is_blank(cell)
                && cell.bg == self.pen.bg
                && !self.pen.flags.intersects(LOOK_OF_BLANK)
                && self.link.is_none();
            if !unseen {
                self.pen(cell);
            }
            let mut text = [0; 4];
            let c = if cell.c == '\t' { ' ' } else { cell.c };
            self.put(c.encode_utf8(&mut text));
            for mark in cell.zerowidth().unwrap_or_default() {
                // Where there was no room for a wide one there may be now.
                if *mark != EMOJI_VARIATION || wide {
                    self.put(mark.encode_utf8(&mut text));
                }
            }
        }
    }

    /// Writes from now on as `cell` is written.
    fn pen(&mut self, cell: &Cell) {
        let link = cell.hyperlink();
        if link != self.link {
            match &link {
                Some(link) if link.id().ends_with(NO_ID) => {
                    self.put(&format!("\x1b]8;;{}\x1b\\", link.uri()));
                }
                Some(link) => {
                    self.put(&format!("\x1b]8;id={};{}\x1b\\", link.id(), link.uri()));
                }
                None => self.put("\x1b]8;;\x1b\\"),
            }
            self.link = link;
        }
        if !looks_like(&self.pen, cell) {
            sgr(&mut self.out, cell);
            self.pen = Cell {
                fg: cell.fg,
                bg: cell.bg,
                flags: cell.flags & LOOK,
                ..Cell::default()
            };
            self.pen.set_underline_color(cell.underline_color());
        }
    }

    fn charsets(&mut self, charsets: Charsets, shifted: bool) {
        for (index, designator) in [
            (CharsetIndex::G0, '('),
            (CharsetIndex::G1, ')'),
            (CharsetIndex::G2, '*'),
            (CharsetIndex::G3, '+'),
        ] {
            if self.charsets[index] != charsets[index] {
                let set = match charsets[index] {
                    StandardCharset::Ascii => 'B',
                    StandardCharset::SpecialCharacterAndLineDrawing => '0',
                };
                self.put(&format!("\x1b{designator}{set}"));
            }
        }
        if self.shifted != shifted {
            self.put(if shifted { "\x0e" } else { "\x0f" });
        }
        self.charsets = charsets;
        self.shifted = shifted;
    }

    /// Puts the emulator's cursor where `cursor` is, with all it carries.
    /// Rows count from `top`.
    fn cursor(&mut self, grid: &Grid<Cell>, cursor: &Cursor<Cell>, top: usize) {
        let row = (cursor.point.line.0 as usize).saturating_sub(top) + 1;
        let column = cursor.point.column.0;
        if cursor.input_needs_wrap {
            // The last column was just written, and only the next character
            // moves on: no sequence says so, but writing it again does.
            let cells = &grid[cursor.point.line];
            let spacer = cells[Column(column)]
                .flags
                .contains(Flags::WIDE_CHAR_SPACER);
            let start = column - usize::from(spacer);
            self.put(&format!("\x1b[{row};{}H", start + 1));
            self.cells(&cells[Column(start)..Column(column + 1)]);
        } else {
            self.put(&format!("\x1b[{row};{}H", column + 1));
        }
        self.pen(&cursor.template);
    }

    fn keyboard(&mut self, stack: &[u8]) {
        for (depth, flags) in stack.iter().enumerate() {
            match (depth, flags) {
                (0, 0) => {}
                (0, _) => self.put(&format!("\x1b[={flags};1u")),
                _ => self.put(&format!("\x1b[>{flags}u")),
            }
        }
    }

    /// Everything but the content.
    fn state(&mut self, vt: &Vt) {
        let grid = vt.grid();
        let mode = vt.term.mode();
        if vt.region != (0..grid.screen_lines()) {
            self.put(&format!("\x1b[{};{}r", vt.region.start + 1, vt.region.end));
        }
        if !vt.tabs.iter().copied().eq(default_tabs(vt.tabs.len())) {
            self.put("\x1b[3g");
            for (column, _) in vt.tabs.iter().enumerate().filter(|(_, stop)| **stop) {
                self.put(&format!("\x1b[{}G\x1bH", column + 1));
            }
        }
        let saved = &grid.saved_cursor;
        if vt.alternate || *saved != Cursor::default() {
            self.cursor(grid, saved, 0);
            self.charsets(saved.charsets, false);
            self.put("\x1b7");
            self.charsets(Charsets::default(), false);
        }
        let origin = mode.contains(TermMode::ORIGIN);
        if origin {
            self.put("\x1b[?6h");
        }
        self.cursor(grid, &grid.cursor, if origin { vt.region.start } else { 0 });
        self.charsets(grid.cursor.charsets, vt.shifted);

        let modes = vt.modes();
        for (flag, sequence) in [
            (mode.contains(TermMode::INSERT), "\x1b[4h"),
            (mode.contains(TermMode::LINE_FEED_NEW_LINE), "\x1b[20h"),
            (!mode.contains(TermMode::LINE_WRAP), "\x1b[?7l"),
            (modes.application_cursor, "\x1b[?1h"),
            (modes.application_keypad, "\x1b="),
            (modes.bracketed_paste, "\x1b[?2004h"),
            (modes.focus, "\x1b[?1004h"),
            (modes.mouse == Mouse::Click, "\x1b[?1000h"),
            (modes.mouse == Mouse::Drag, "\x1b[?1002h"),
            (modes.mouse == Mouse::Motion, "\x1b[?1003h"),
            (mode.contains(TermMode::UTF8_MOUSE), "\x1b[?1005h"),
            (modes.sgr_mouse, "\x1b[?1006h"),
        ] {
            if flag {
                self.put(sequence);
            }
        }
        if vt.color_reports {
            self.put(&format!("\x1b[?{COLOR_REPORTS}h"));
        }
        for (mode, on) in &vt.switched {
            self.put(&format!("\x1b[?{mode}{}", if *on { 'h' } else { 'l' }));
        }
        if vt.modify_other_keys != 0 {
            self.put(&format!("\x1b[>4;{}m", vt.modify_other_keys));
        }
        match (vt.shape, vt.blink) {
            (CursorShape::Default, None) => {}
            (CursorShape::Default, Some(true)) => self.put("\x1b[?12h"),
            (CursorShape::Default, Some(false)) => self.put("\x1b[?12l"),
            (shape, blink) => self.put(&format!("\x1b[{} q", cursor_style(shape, blink))),
        }
        if !mode.contains(TermMode::SHOW_CURSOR) {
            self.put("\x1b[?25l");
        }
        if vt.updating {
            self.put("\x1b[?2026h");
        }
    }
}

/// The number DECSCUSR has for it.
pub(crate) fn cursor_style(shape: CursorShape, blink: Option<bool>) -> u8 {
    let steady = u8::from(blink != Some(true));
    match shape {
        CursorShape::Default => 0,
        CursorShape::Block => 1 + steady,
        CursorShape::Underline => 3 + steady,
        CursorShape::Bar => 5 + steady,
    }
}

/// Whether both are written the same way, apart from links.
fn looks_like(one: &Cell, other: &Cell) -> bool {
    one.fg == other.fg
        && one.bg == other.bg
        && one.flags & LOOK == other.flags & LOOK
        && one.underline_color() == other.underline_color()
}

/// How many cells there are up to the last one that differs from an empty
/// one with the background of the row's end.
fn used(cells: &[Cell]) -> usize {
    let Some(last) = cells.last() else {
        return 0;
    };
    cells
        .iter()
        .rposition(|cell| !is_blank(cell) || cell.bg != last.bg)
        .map_or(0, |at| at + 1)
}

/// Whether nothing of the cell can be seen but its background.
pub(crate) fn is_blank(cell: &Cell) -> bool {
    matches!(cell.c, ' ' | '\t')
        && !cell
            .flags
            .intersects(LOOK_OF_BLANK | Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER)
        && cell.extra.as_ref().is_none_or(|_| {
            cell.zerowidth().unwrap_or_default().is_empty() && cell.hyperlink().is_none()
        })
}

/// The sequence that makes an emulator write as `cell` is written.
pub(crate) fn sgr(out: &mut Vec<u8>, cell: &Cell) {
    out.extend_from_slice(b"\x1b[0");
    for (flag, code) in [
        (Flags::BOLD, ";1"),
        (Flags::DIM, ";2"),
        (Flags::ITALIC, ";3"),
        (Flags::UNDERLINE, ";4"),
        (Flags::DOUBLE_UNDERLINE, ";4:2"),
        (Flags::UNDERCURL, ";4:3"),
        (Flags::DOTTED_UNDERLINE, ";4:4"),
        (Flags::DASHED_UNDERLINE, ";4:5"),
        (Flags::INVERSE, ";7"),
        (Flags::HIDDEN, ";8"),
        (Flags::STRIKEOUT, ";9"),
    ] {
        if cell.flags.contains(flag) {
            out.extend_from_slice(code.as_bytes());
        }
    }
    color(out, cell.fg, 30);
    color(out, cell.bg, 40);
    // With colons: an emulator that does not know it takes it for nothing,
    // not for the numbers it is made of.
    match cell.underline_color() {
        Some(Color::Indexed(index)) => {
            out.extend_from_slice(format!(";58:5:{index}").as_bytes());
        }
        Some(Color::Spec(rgb)) => {
            out.extend_from_slice(format!(";58:2::{}:{}:{}", rgb.r, rgb.g, rgb.b).as_bytes());
        }
        Some(Color::Named(_)) | None => {}
    }
    out.push(b'm');
}

/// `base` is 30 for the text's colour, 40 for the background's.
fn color(out: &mut Vec<u8>, color: Color, base: usize) {
    let code = match color {
        Color::Named(name) => match name as usize {
            index @ 0..8 => format!(";{}", base + index),
            index @ 8..16 => format!(";{}", base + 60 + index - 8),
            // The terminal's own.
            _ => return,
        },
        Color::Indexed(index) => format!(";{};5;{index}", base + 8),
        Color::Spec(rgb) => format!(";{};2;{};{};{}", base + 8, rgb.r, rgb.g, rgb.b),
    };
    out.extend_from_slice(code.as_bytes());
}
