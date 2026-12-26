//! `alacritty_terminal`'s terminal, with what it keeps to itself or leaves to
//! the application kept here instead: both screens, the scroll region, the
//! title, the keyboard flags. [`crate::redraw`] needs all of it.

use std::collections::BTreeMap;
use std::ops::Range;

use alacritty_terminal::event::VoidListener;
use alacritty_terminal::grid::{Dimensions, Grid, Row};
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::color::COUNT;
use alacritty_terminal::term::{Config, MIN_COLUMNS, MIN_SCREEN_LINES, Term, TermMode};
use alacritty_terminal::vte::ansi::{
    Attr, CharsetIndex, ClearMode, CursorShape as Shape, CursorStyle, Handler, Hyperlink,
    KeyboardModes, KeyboardModesApplyBehavior, LineClearMode, Mode, ModifyOtherKeys, NamedMode,
    NamedPrivateMode, PrivateMode, Rgb, StandardCharset, TabulationClearMode,
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::{CursorShape, Modes, Mouse, Size};

/// A program tells the terminal again and again what it wants; these keep
/// one that never stops from filling the memory.
const TITLES: usize = 16;
const TITLE_LENGTH: usize = 1024;
const KEYBOARD_FLAGS: usize = 16;
const OTHER_MODES: usize = 64;
const MARKS: usize = 16;
const LINK_LENGTH: usize = 4096;

/// Private modes that switch to the alternate screen, and 1048, which only
/// saves the cursor. Alacritty knows 1049 alone.
const ALTERNATE: [u16; 3] = [47, 1047, 1049];
const SAVE_CURSOR: u16 = 1048;
/// The program wants to be told when the terminal turns dark or light.
pub(crate) const COLOR_REPORTS: u16 = 2031;
/// The program wants to be told of the size in the output. Not supported:
/// it is told by a signal.
pub(crate) const SIZE_REPORTS: u16 = 2048;

/// The first character that goes on top of the one before it.
const FIRST_MARK: char = '\u{300}';
const ZERO_WIDTH_JOINER: char = '\u{200d}';
/// Makes the character before it an emoji, which is wide.
pub(crate) const EMOJI_VARIATION: char = '\u{fe0f}';
const SKIN_TONES: std::ops::RangeInclusive<char> = '\u{1f3fb}'..='\u{1f3ff}';

pub(crate) struct Vt {
    /// Never told of the alternate screen: its grid is the one in use, and
    /// the other one waits in `other`.
    pub(crate) term: Term<VoidListener>,
    other: Grid<Cell>,
    pub(crate) alternate: bool,
    /// The rows that scroll.
    pub(crate) region: Range<usize>,
    pub(crate) tabs: Vec<bool>,
    /// The second character set is in use.
    pub(crate) shifted: bool,
    pub(crate) title: Option<String>,
    /// Titles put aside, to come back later.
    pub(crate) titles: Vec<Option<String>>,
    pub(crate) shape: CursorShape,
    pub(crate) blink: Option<bool>,
    /// The kitty keyboard flags of the main and the alternate screen. The
    /// last ones are in force; there are always some.
    pub(crate) keyboard: [Vec<u8>; 2],
    pub(crate) modify_other_keys: u8,
    /// Private modes that mean nothing here but may to an emulator, as the
    /// program last set them.
    pub(crate) switched: BTreeMap<u16, bool>,
    /// The program is in the middle of drawing.
    pub(crate) updating: bool,
    pub(crate) color_reports: bool,
    pub(crate) dark: bool,
    pub(crate) bell: bool,
}

struct Cells(Size);

impl Dimensions for Cells {
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }

    fn screen_lines(&self) -> usize {
        usize::from(self.0.rows).max(MIN_SCREEN_LINES)
    }

    fn columns(&self) -> usize {
        usize::from(self.0.cols).max(MIN_COLUMNS)
    }
}

pub(crate) fn default_tabs(columns: usize) -> impl Iterator<Item = bool> {
    (0..columns).map(|column| column % 8 == 0)
}

impl Vt {
    pub(crate) fn new(size: Size, scrollback: usize, dark: bool) -> Self {
        let cells = Cells(size);
        let config = Config {
            scrolling_history: scrollback,
            ..Config::default()
        };
        Self {
            other: Grid::new(cells.screen_lines(), cells.columns(), 0),
            region: 0..cells.screen_lines(),
            tabs: default_tabs(cells.columns()).collect(),
            term: Term::new(config, &cells, VoidListener),
            alternate: false,
            shifted: false,
            title: None,
            titles: Vec::new(),
            shape: CursorShape::Default,
            blink: None,
            keyboard: [vec![0], vec![0]],
            modify_other_keys: 0,
            switched: BTreeMap::new(),
            updating: false,
            color_reports: false,
            dark,
            bell: false,
        }
    }

    pub(crate) fn resize(&mut self, size: Size) {
        let cells = Cells(size);
        let (lines, columns) = (cells.screen_lines(), cells.columns());
        if (lines, columns) == (self.term.screen_lines(), self.term.columns()) {
            return;
        }
        // Only the main screen's lines are wrapped anew.
        self.swap_if_alternate();
        self.term.resize(cells);
        self.other.resize(false, lines, columns);
        self.swap_if_alternate();
        for grid in [self.term.grid_mut(), &mut self.other] {
            for line in grid.topmost_line().0..lines as i32 {
                // A cleared row that got longer is taken for one with
                // nothing in it, and would keep its background when cleared
                // again. Touching the cells marks them as used.
                let row = &mut grid[Line(line)];
                let _ = &mut row[..];
                mend(row);
            }
            // The column is not the last one any more, where writing stops
            // until the next character.
            for cursor in [&mut grid.cursor, &mut grid.saved_cursor] {
                if cursor.point.column.0 + 1 < columns {
                    cursor.input_needs_wrap = false;
                }
            }
        }
        self.region = 0..lines;
        let kept = self.tabs.len().min(columns);
        self.tabs.truncate(columns);
        self.tabs.extend(default_tabs(columns).skip(kept));
    }

    fn swap_if_alternate(&mut self) {
        if self.alternate {
            std::mem::swap(self.term.grid_mut(), &mut self.other);
        }
    }

    /// The screen in use.
    pub(crate) fn grid(&self) -> &Grid<Cell> {
        self.term.grid()
    }

    /// The screen with the history.
    pub(crate) fn main(&self) -> &Grid<Cell> {
        if self.alternate {
            &self.other
        } else {
            self.term.grid()
        }
    }

    pub(crate) fn modes(&self) -> Modes {
        let mode = self.term.mode();
        Modes {
            application_cursor: mode.contains(TermMode::APP_CURSOR),
            application_keypad: mode.contains(TermMode::APP_KEYPAD),
            bracketed_paste: mode.contains(TermMode::BRACKETED_PASTE),
            focus: mode.contains(TermMode::FOCUS_IN_OUT),
            mouse: if mode.contains(TermMode::MOUSE_MOTION) {
                Mouse::Motion
            } else if mode.contains(TermMode::MOUSE_DRAG) {
                Mouse::Drag
            } else if mode.contains(TermMode::MOUSE_REPORT_CLICK) {
                Mouse::Click
            } else {
                Mouse::None
            },
            sgr_mouse: mode.contains(TermMode::SGR_MOUSE),
            kitty: self.keyboard_flags(),
            modify_other_keys: self.modify_other_keys,
        }
    }

    pub(crate) fn keyboard_flags(&self) -> u8 {
        let stack = &self.keyboard[usize::from(self.alternate)];
        stack.last().copied().unwrap_or(0)
    }

    /// DECSTR, which `alacritty_terminal` does not know: `tput init` and
    /// programs that clean up after others rely on it.
    pub(crate) fn soft_reset(&mut self) {
        for (mode, on) in [
            (NamedPrivateMode::CursorKeys, false),
            (NamedPrivateMode::Origin, false),
            (NamedPrivateMode::ShowCursor, true),
            (NamedPrivateMode::LineWrap, true),
        ] {
            self.set_private(mode.into(), on);
        }
        self.term.unset_mode(NamedMode::Insert.into());
        self.term.unset_keypad_application_mode();
        self.term.terminal_attribute(Attr::Reset);
        self.set_active_charset(CharsetIndex::G0);
        // Setting the region moves the cursor; a soft reset does not.
        let point = self.term.grid().cursor.point;
        self.set_scrolling_region(1, None);
        let cursor = &mut self.term.grid_mut().cursor;
        cursor.point = point;
        cursor.charsets = Default::default();
        self.term.grid_mut().saved_cursor = Default::default();
    }

    fn current_keyboard(&mut self) -> &mut Vec<u8> {
        &mut self.keyboard[usize::from(self.alternate)]
    }

    fn mend(&mut self) {
        let grid = self.term.grid_mut();
        let line = grid.cursor.point.line;
        mend(&mut grid[line]);
    }

    fn enter_alternate(&mut self) {
        if self.alternate {
            return;
        }
        let main = self.term.grid_mut();
        self.other.cursor = main.cursor.clone();
        self.other.saved_cursor = main.cursor.clone();
        self.other.reset_region(..);
        self.alternate = true;
        self.swap_if_alternate();
    }

    fn leave_alternate(&mut self) {
        if self.alternate {
            self.swap_if_alternate();
            self.alternate = false;
            // The cursor is where it was when the program entered; that is
            // what it saved then.
            let main = self.term.grid_mut();
            main.saved_cursor = main.cursor.clone();
        }
    }

    /// Whether `c` belongs to the character before the cursor, although it
    /// has a width of its own: an emoji after a joiner, or a skin tone.
    fn joins(&mut self, c: char) -> bool {
        let Some(cell) = self.before_cursor() else {
            return false;
        };
        let marks = cell.zerowidth().unwrap_or_default();
        if marks.len() >= MARKS
            || !SKIN_TONES.contains(&c) && marks.last() != Some(&ZERO_WIDTH_JOINER)
        {
            return false;
        }
        let mut cluster = String::from(cell.c);
        cluster.extend(marks);
        let width = cluster.width();
        cluster.push(c);
        if cluster.width() > width {
            return false;
        }
        cell.push_zerowidth(c);
        true
    }

    /// The cell of the character written last, unless the cursor moved away
    /// to the start of a row.
    fn before_cursor(&mut self) -> Option<&mut Cell> {
        let grid = self.term.grid_mut();
        let point = grid.cursor.point;
        let mut column = point.column.0;
        if !grid.cursor.input_needs_wrap {
            column = column.checked_sub(1)?;
        }
        let row = &mut grid[point.line];
        if row[Column(column)].flags.contains(Flags::WIDE_CHAR_SPACER) {
            column = column.checked_sub(1)?;
        }
        Some(&mut row[Column(column)])
    }

    /// Makes the character before the cursor an emoji: gives it two cells,
    /// if there is room and it is one that becomes wide.
    fn widen(&mut self) {
        let wraps = self.term.grid().cursor.input_needs_wrap;
        let Some(cell) = self.before_cursor().filter(|cell| cell.c != ' ') else {
            return;
        };
        cell.push_zerowidth(EMOJI_VARIATION);
        if wraps
            || cell.flags.contains(Flags::WIDE_CHAR)
            || String::from_iter([cell.c, EMOJI_VARIATION]).width() < 2
        {
            return;
        }
        cell.flags.insert(Flags::WIDE_CHAR);
        let point = self.term.grid().cursor.point;
        self.term.input(' ');
        self.term.grid_mut()[point.line][point.column]
            .flags
            .insert(Flags::WIDE_CHAR_SPACER);
        self.mend();
    }

    fn switch(&mut self, mode: u16, on: bool) {
        if ALTERNATE.contains(&mode) {
            if on {
                self.enter_alternate();
            } else {
                self.leave_alternate();
            }
        } else if mode == SAVE_CURSOR {
            if on {
                self.term.save_cursor_position();
            } else {
                self.term.restore_cursor_position();
            }
        } else if mode == COLOR_REPORTS {
            self.color_reports = on;
        } else if mode != SIZE_REPORTS
            && (self.switched.len() < OTHER_MODES || self.switched.contains_key(&mode))
        {
            self.switched.insert(mode, on);
        }
    }

    fn set_private(&mut self, mode: PrivateMode, on: bool) {
        match mode {
            // Clears the screen, which today's terminals do not: they have
            // no two widths to choose from.
            PrivateMode::Named(NamedPrivateMode::ColumnMode) => {}
            PrivateMode::Named(NamedPrivateMode::SyncUpdate) => self.updating = on,
            PrivateMode::Named(NamedPrivateMode::BlinkingCursor) => self.blink = Some(on),
            PrivateMode::Unknown(_)
            | PrivateMode::Named(
                NamedPrivateMode::SwapScreenAndSetRestoreCursor
                | NamedPrivateMode::AlternateScroll
                | NamedPrivateMode::UrgencyHints,
            ) => self.switch(mode.raw(), on),
            PrivateMode::Named(_) if on => self.term.set_private_mode(mode),
            PrivateMode::Named(_) => self.term.unset_private_mode(mode),
        }
    }
}

/// Clears the halves of wide characters whose other half was erased or
/// moved away. Alacritty leaves them, but no emulator could draw them again.
fn mend(row: &mut Row<Cell>) {
    for column in 0..row.len() {
        let has = |column: usize, flag| {
            (row[..].get(column)).is_some_and(|cell: &Cell| cell.flags.contains(flag))
        };
        if has(column, Flags::WIDE_CHAR) && !has(column + 1, Flags::WIDE_CHAR_SPACER) {
            row[Column(column)].clear_wide();
        } else if has(column, Flags::WIDE_CHAR_SPACER)
            && (column == 0 || !has(column - 1, Flags::WIDE_CHAR))
        {
            row[Column(column)].flags.remove(Flags::WIDE_CHAR_SPACER);
        }
    }
}

macro_rules! forward {
    ($($name:ident($($arg:ident: $kind:ty),*);)*) => {
        $(fn $name(&mut self, $($arg: $kind),*) {
            self.term.$name($($arg),*);
        })*
    };
}

/// For what can cut a wide character on the cursor's row in two.
macro_rules! forward_and_mend {
    ($($name:ident($arg:ident: $kind:ty);)*) => {
        $(fn $name(&mut self, $arg: $kind) {
            self.term.$name($arg);
            self.mend();
        })*
    };
}

/// Queries never get here: [`crate::query`] answers them.
impl Handler for Vt {
    forward! {
        goto(line: i32, column: usize);
        goto_line(line: i32);
        goto_col(column: usize);
        move_up(rows: usize);
        move_down(rows: usize);
        move_forward(columns: usize);
        move_backward(columns: usize);
        move_down_and_cr(rows: usize);
        move_up_and_cr(rows: usize);
        put_tab(count: u16);
        backspace();
        carriage_return();
        linefeed();
        newline();
        scroll_up(rows: usize);
        scroll_down(rows: usize);
        insert_blank_lines(rows: usize);
        delete_lines(rows: usize);
        move_backward_tabs(count: u16);
        move_forward_tabs(count: u16);
        save_cursor_position();
        restore_cursor_position();
        reverse_index();
        terminal_attribute(attribute: Attr);
        set_mode(mode: Mode);
        unset_mode(mode: Mode);
        set_keypad_application_mode();
        unset_keypad_application_mode();
        configure_charset(index: CharsetIndex, charset: StandardCharset);
        set_color(index: usize, color: Rgb);
        reset_color(index: usize);
        decaln();
    }

    forward_and_mend! {
        insert_blank(count: usize);
        erase_chars(count: usize);
        delete_chars(count: usize);
        clear_line(mode: LineClearMode);
    }

    fn input(&mut self, c: char) {
        if c >= FIRST_MARK {
            if c.width() == Some(0) {
                let marks = |cell: &mut Cell| cell.zerowidth().map_or(0, <[char]>::len);
                if self
                    .before_cursor()
                    .is_some_and(|cell| marks(cell) >= MARKS)
                {
                    return;
                }
                if c == EMOJI_VARIATION {
                    self.widen();
                    return;
                }
            } else if self.joins(c) {
                return;
            }
        }
        self.term.input(c);
        if self.term.mode().contains(TermMode::INSERT) {
            self.mend();
        }
    }

    fn set_hyperlink(&mut self, link: Option<Hyperlink>) {
        let link = link
            .filter(|link| link.uri.len() + link.id.as_ref().map_or(0, String::len) <= LINK_LENGTH);
        self.term.set_hyperlink(link);
    }

    fn bell(&mut self) {
        self.bell = true;
    }

    fn set_title(&mut self, title: Option<String>) {
        self.title = title
            .map(|title| {
                title
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(TITLE_LENGTH)
                    .collect::<String>()
            })
            .filter(|title| !title.is_empty());
    }

    fn push_title(&mut self) {
        if self.titles.len() == TITLES {
            self.titles.remove(0);
        }
        self.titles.push(self.title.clone());
    }

    fn pop_title(&mut self) {
        if let Some(title) = self.titles.pop() {
            self.title = title;
        }
    }

    fn set_cursor_style(&mut self, style: Option<CursorStyle>) {
        self.blink = style.map(|style| style.blinking);
        match style {
            Some(style) => self.set_cursor_shape(style.shape),
            None => self.shape = CursorShape::Default,
        }
    }

    fn set_cursor_shape(&mut self, shape: Shape) {
        self.shape = match shape {
            Shape::Beam => CursorShape::Bar,
            Shape::Underline => CursorShape::Underline,
            Shape::Block | Shape::HollowBlock | Shape::Hidden => CursorShape::Block,
        };
    }

    fn set_horizontal_tabstop(&mut self) {
        let column = self.term.grid().cursor.point.column.0;
        self.tabs[column] = true;
        self.term.set_horizontal_tabstop();
    }

    fn clear_tabs(&mut self, mode: TabulationClearMode) {
        match mode {
            TabulationClearMode::Current => {
                let column = self.term.grid().cursor.point.column.0;
                self.tabs[column] = false;
            }
            TabulationClearMode::All => self.tabs.fill(false),
        }
        self.term.clear_tabs(mode);
    }

    fn clear_screen(&mut self, mode: ClearMode) {
        let grid = self.term.grid_mut();
        match mode {
            // Alacritty would move what is shown into the history, which
            // then fills with the frames of a program that clears for each.
            ClearMode::All => grid.reset_region(..),
            // Alacritty forgets the first row when the cursor is on the
            // second.
            ClearMode::Above if grid.cursor.point.line == Line(1) => {
                grid.reset_region(..Line(1));
                self.term.clear_screen(mode);
            }
            _ => self.term.clear_screen(mode),
        }
        self.mend();
    }

    fn set_scrolling_region(&mut self, top: usize, bottom: Option<usize>) {
        let rows = self.term.screen_lines();
        let bottom = bottom.map_or(rows, |bottom| bottom.min(rows));
        if top < bottom {
            self.region = top - 1..bottom;
            self.term.set_scrolling_region(top, Some(bottom));
        }
    }

    fn set_active_charset(&mut self, index: CharsetIndex) {
        self.shifted = index == CharsetIndex::G1;
        self.term.set_active_charset(index);
    }

    fn set_private_mode(&mut self, mode: PrivateMode) {
        self.set_private(mode, true);
    }

    fn unset_private_mode(&mut self, mode: PrivateMode) {
        self.set_private(mode, false);
    }

    fn push_keyboard_mode(&mut self, mode: KeyboardModes) {
        let stack = self.current_keyboard();
        if stack.len() == KEYBOARD_FLAGS {
            stack.remove(0);
        }
        stack.push(mode.bits());
    }

    fn pop_keyboard_modes(&mut self, count: u16) {
        let stack = self.current_keyboard();
        stack.truncate(stack.len().saturating_sub(count.into()));
        if stack.is_empty() {
            stack.push(0);
        }
    }

    fn set_keyboard_mode(&mut self, mode: KeyboardModes, behavior: KeyboardModesApplyBehavior) {
        if let Some(flags) = self.current_keyboard().last_mut() {
            match behavior {
                KeyboardModesApplyBehavior::Replace => *flags = mode.bits(),
                KeyboardModesApplyBehavior::Union => *flags |= mode.bits(),
                KeyboardModesApplyBehavior::Difference => *flags &= !mode.bits(),
            }
        }
    }

    fn set_modify_other_keys(&mut self, mode: ModifyOtherKeys) {
        self.modify_other_keys = mode as u8;
    }

    fn reset_state(&mut self) {
        self.leave_alternate();
        self.term.reset_state();
        for index in 0..COUNT {
            self.term.reset_color(index);
        }
        self.other.reset();
        self.region = 0..self.term.screen_lines();
        self.tabs = default_tabs(self.term.columns()).collect();
        self.shifted = false;
        self.title = None;
        self.titles.clear();
        self.shape = CursorShape::Default;
        self.blink = None;
        self.keyboard = [vec![0], vec![0]];
        self.modify_other_keys = 0;
        self.switched.clear();
        self.updating = false;
        self.color_reports = false;
    }
}
