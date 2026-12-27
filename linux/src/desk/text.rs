//! A text a cursor moves through: files, diffs, the help and a frozen
//! shell. Only the lines on show are asked for and drawn, on the grid of the
//! terminals' cells, so a frozen shell stands where the live one stood and
//! what the desk counts as on show is on show.

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene, gsk, pango};
use mphant_desk::{Line, LineKind, Position, Window, WindowId};
use unicode_segmentation::UnicodeSegmentation;

use super::grid::Cells;
use crate::l10n::tr;

glib::wrapper! {
    pub struct TextView(ObjectSubclass<imp::TextView>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::AccessibleText, gtk::Buildable, gtk::ConstraintTarget;
}

impl TextView {
    /// `lines` gives `count` lines from `first` of a window's text, as
    /// `Desk::lines` does. It is called while drawing.
    pub fn new(lines: impl Fn(WindowId, u32, u32) -> Vec<Line> + 'static) -> Self {
        let view: Self = glib::Object::new();
        let _ = view.imp().lines.set(Box::new(lines));
        view
    }

    /// The terminals' font, and the size of their cells in points.
    pub fn set_metrics(&self, font: &pango::FontDescription, cell_width: f64, cell_height: f64) {
        self.imp().set_metrics(font, cell_width, cell_height);
    }

    /// Draws the window anew, with its lines as the desk has them now. `keyed`:
    /// it has the keyboard.
    pub fn show(&self, window: &Window, keyed: bool) {
        self.imp().show(window, keyed);
    }

    /// What it is the text of, for a screen reader.
    pub fn set_name(&self, name: &str) {
        if *self.imp().name.borrow() != name {
            self.imp().name.replace(name.to_owned());
            self.update_property(&[gtk::accessible::Property::Label(name)]);
        }
    }

    /// The pointer went down on a character, or was dragged to one: then
    /// the last argument is true. Called with the line and the column.
    pub fn on_click(&self, action: impl Fn(u32, u32, bool) + 'static) {
        *self.imp().on_click.borrow_mut() = Some(Box::new(action));
    }

    /// A line that stands for something, a file or a session, was
    /// double-clicked.
    pub fn on_open(&self, action: impl Fn() + 'static) {
        *self.imp().on_open.borrow_mut() = Some(Box::new(action));
    }

    /// The wheel asks for another first line, or another number of whole
    /// lines fits: both go to `Desk::set_view`, and what the desk makes of
    /// them comes back with [`Self::show`].
    pub fn on_view(&self, action: impl Fn(WindowId, u32, u32) + 'static) {
        *self.imp().on_view.borrow_mut() = Some(Box::new(action));
    }
}

/// The first and the last character of the word at one.
fn word(text: &str, column: u32) -> (u32, u32) {
    let mut from = 0;
    for part in text.split_word_bounds() {
        let end = from + part.graphemes(true).count() as u32;
        if column < end {
            return (from, end - 1);
        }
        from = end;
    }
    (column, column)
}

/// All of a text as a screen reader gets it: before a line of changes the sign
/// of whether it came or went, and behind each what stands at the right edge.
struct Spoken {
    text: String,
    /// Where each line begins, and what the user reads of it: in characters, and
    /// the first in bytes, too.
    lines: Vec<(usize, u32, u32)>,
    /// From, and up to but not including.
    selected: Option<(u32, u32)>,
}

impl Spoken {
    fn new(lines: Vec<Line>) -> Self {
        let mut spoken = Self {
            text: String::new(),
            lines: Vec::with_capacity(lines.len()),
            selected: None,
        };
        let mut start = 0;
        for line in &lines {
            if !spoken.lines.is_empty() {
                spoken.text.push('\n');
                start += 1;
            }
            let from = spoken.text.len();
            spoken.text.push_str(match line.kind {
                LineKind::Added => "+",
                LineKind::Removed => "-",
                _ => "",
            });
            let words = start + spoken.text[from..].chars().count() as u32;
            spoken.lines.push((from, start, words));
            if let Some((first, end)) = line.selected {
                let cells = Cells::new(&line.text);
                let at = |column| words + line.text[..cells.byte(column)].chars().count() as u32;
                let begun = spoken.selected.map_or(at(first), |(from, _)| from);
                spoken.selected = Some((begun, at(end)));
            }
            spoken.text.push_str(&line.text);
            for aside in beside(line) {
                spoken.text.push_str("  ");
                spoken.text.push_str(&aside);
            }
            start += spoken.text[from..].chars().count() as u32;
        }
        spoken
    }

    /// The line a character is on.
    fn line_of(&self, offset: u32) -> usize {
        let after = self.lines.partition_point(|(_, start, _)| *start <= offset);
        after.saturating_sub(1)
    }

    /// A line with its end.
    fn line(&self, line: usize) -> &str {
        let from = self.lines.get(line).map_or(0, |(byte, ..)| *byte);
        let end = self.lines.get(line + 1).map(|(byte, ..)| *byte);
        &self.text[from..end.unwrap_or(self.text.len())]
    }

    /// The byte a character begins at; the end of the text for one beyond it.
    fn byte(&self, offset: u32) -> usize {
        let line = self.line_of(offset);
        let Some((from, start, _)) = self.lines.get(line) else {
            return 0;
        };
        let mut characters = self.line(line).char_indices();
        let within = characters.nth((offset - start) as usize);
        within.map_or(from + self.line(line).len(), |(byte, _)| from + byte)
    }

    fn part(&self, from: u32, to: u32) -> glib::Bytes {
        let part = &self.text[self.byte(from)..self.byte(to)];
        glib::Bytes::from(part.as_bytes())
    }

    /// Where the cursor of the desk is.
    fn offset(&self, at: Position) -> u32 {
        let line = at.line as usize;
        let Some((from, _, words)) = self.lines.get(line) else {
            return 0;
        };
        let text = &self.line(line)[self.byte(*words) - from..];
        let before = text.graphemes(true).take(at.column as usize);
        let before: usize = before.map(|character| character.chars().count()).sum();
        words + before as u32
    }

    /// The same the other way round; on what is not the user's text, its start.
    fn position(&self, offset: u32) -> Position {
        let line = self.line_of(offset);
        let words = self.lines.get(line).map_or(0, |(_, _, words)| *words);
        let text = &self.text[self.byte(words)..self.byte(offset).max(self.byte(words))];
        Position {
            line: line as u32,
            column: text.graphemes(true).count() as u32,
        }
    }

    /// The word a character is in, or what is between two of them; or its line.
    fn around(&self, offset: u32, is_word: bool) -> (u32, u32) {
        let line = self.line_of(offset);
        let start = self.lines.get(line).map_or(0, |(_, start, _)| *start);
        let mut from = start;
        for word in self.line(line).split_word_bounds() {
            let end = from + word.chars().count() as u32;
            if is_word && offset < end {
                return (from, end);
            }
            from = end;
        }
        (if is_word { offset } else { start }, from)
    }
}

/// What stands at the right edge of a line: `+3`, `−2` and a quiet word.
fn beside(line: &Line) -> impl Iterator<Item = String> {
    let (added, removed) = super::counts(line.added, line.removed);
    let all = [added, removed, line.detail.clone()].into_iter();
    all.filter(|aside| !aside.is_empty())
}

/// A line as it is read out when the cursor comes to it.
fn said(line: &Line) -> String {
    let kind = match line.kind {
        LineKind::Added => tr("added: ", "追加: "),
        LineKind::Removed => tr("removed: ", "削除: "),
        _ if line.text.trim().is_empty() => tr("empty line", "空行"),
        _ => "",
    };
    let words: Vec<String> = std::iter::once(format!("{kind}{}", line.text))
        .chain(beside(line))
        .collect();
    words.join(", ")
}

/// The sizes everything is placed by.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Geometry {
    cell_width: f64,
    cell_height: f64,
    /// Cells left of the text: the gutter with the space around it, or the
    /// margin of a text without one.
    gutter: u32,
    /// The cell of the text at the left edge.
    left: u32,
    /// The line at the top.
    top: u32,
}

/// The cells between the gutter and the text, and before the gutter.
const GAP: u32 = 2;
const MARGIN: u32 = 1;
/// The cells an icon has right before the text.
const ICON: u32 = 3;

impl Geometry {
    fn text_x(&self) -> f64 {
        f64::from(self.gutter) * self.cell_width
    }

    /// How many whole cells of text fit into a width.
    fn cells(&self, width: f64) -> u32 {
        (((width - self.text_x()) / self.cell_width).floor() as u32).max(1)
    }

    /// Where a cell of the text begins.
    fn x(&self, cell: u32) -> f64 {
        self.text_x() + (f64::from(cell) - f64::from(self.left)) * self.cell_width
    }

    /// The line at a height below `line`, or above it, when each is as high as
    /// a cell, in a text of `lines`.
    fn line(&self, line: u32, y: f64, lines: u32) -> u32 {
        let line = f64::from(line) + (y / self.cell_height).floor();
        line.clamp(0.0, f64::from(lines.saturating_sub(1))) as u32
    }

    /// The cell of the text under a place, the first one left of it.
    fn cell(&self, x: f64) -> u32 {
        (f64::from(self.left) + ((x - self.text_x()) / self.cell_width).floor()).max(0.0) as u32
    }
}

mod imp {
    use std::cell::{Cell, OnceCell, RefCell};
    use std::rc::Rc;
    use std::time::Duration;

    use mphant_desk::{Paint, Span, View};

    use super::*;
    use crate::desk::Callback;
    use crate::desk::grid::reveal;
    use crate::desk::icon;
    use crate::desk::theme::{self, Theme};

    /// Lines longer than this are shaped only around what is on show.
    const LONG: u32 = 512;
    /// The cells what stands at the right edge leaves a text at least.
    const FEW: u32 = 12;
    /// The lines of one click of a wheel.
    const WHEEL: f64 = 3.0;
    /// How long the whole text is kept for a screen reader, which asks several
    /// times for one move of the cursor.
    const ASKED: Duration = Duration::from_secs(1);

    type Lines = Box<dyn Fn(WindowId, u32, u32) -> Vec<Line>>;

    /// Glyphs of one font, each cluster as wide as its cells.
    struct Run {
        font: pango::Font,
        glyphs: pango::GlyphString,
        cell: u32,
    }

    /// A line on show, ready to be drawn.
    struct Row {
        number: u32,
        line: Line,
        cells: Cells,
        /// The characters `runs` holds.
        shaped: (u32, u32),
        runs: Vec<Run>,
        gutter: Vec<Run>,
        /// The `+` or `-` at the gutter's end, which has a colour.
        marker: Vec<Run>,
        gutter_width: u32,
        /// What stands at the right edge, from the left.
        asides: Vec<Aside>,
        /// The cells of the text on each of its lines on the screen: more than
        /// one when it goes on below.
        parts: Vec<(u32, u32)>,
        /// Where the first of them is.
        y: f64,
    }

    /// Something at the right edge of a line: how many lines came and went,
    /// or a quiet word.
    struct Aside {
        runs: Vec<Run>,
        cells: u32,
        tone: Tone,
    }

    #[derive(Clone, Copy)]
    enum Tone {
        Added,
        Removed,
        Quiet,
    }

    impl Row {
        fn new(line: Line, number: u32) -> Self {
            Self {
                number,
                cells: Cells::new(&line.text),
                line,
                shaped: (0, 0),
                runs: Vec::new(),
                gutter: Vec::new(),
                marker: Vec::new(),
                gutter_width: 0,
                asides: Vec::new(),
                parts: Vec::new(),
                y: 0.0,
            }
        }

        /// The cells what stands at the right edge takes from the text.
        fn taken(&self) -> u32 {
            let cells: u32 = self.asides.iter().map(|aside| aside.cells + 1).sum();
            if cells == 0 { 0 } else { cells + 2 }
        }

        /// What is drawn of the line is the same, but for what is selected
        /// and found in it.
        fn looks_like(&self, line: &Line) -> bool {
            let same = |a: &Line, b: &Line| {
                a.text == b.text
                    && a.gutter == b.gutter
                    && a.kind == b.kind
                    && a.icon == b.icon
                    && (a.added, a.removed) == (b.added, b.removed)
                    && a.detail == b.detail
                    && a.spans == b.spans
            };
            same(&self.line, line)
        }

        /// The cells left of the text this line needs.
        fn before(&self) -> u32 {
            let gutter = match self.gutter_width {
                0 => MARGIN,
                width => MARGIN + width + GAP,
            };
            gutter + if self.line.icon.is_some() { ICON } else { 0 }
        }
    }

    pub struct State {
        window: Option<Window>,
        keyed: bool,
        geometry: Geometry,
        baseline: f64,
        rows: Vec<Row>,
        /// The rows are not what the desk has now.
        stale: bool,
        /// Move sideways to where the cursor is.
        follow: bool,
        /// The line of the cursor a screen reader was told.
        spoken: Option<u32>,
    }

    #[derive(Default)]
    pub struct TextView {
        pub lines: OnceCell<Lines>,
        pub on_click: Callback<dyn Fn(u32, u32, bool)>,
        pub on_open: Callback<dyn Fn()>,
        pub on_view: Callback<dyn Fn(WindowId, u32, u32)>,
        /// The window and its number of whole lines, as last told.
        told: Cell<Option<(WindowId, u32)>>,
        state: RefCell<State>,
        font: RefCell<pango::FontDescription>,
        /// What the wheel turned since the last whole line and cell.
        turned: Cell<(f64, f64)>,
        /// Where the pointer drags to and the character it is on.
        drag: Cell<Option<(f64, f64)>>,
        dragged: Cell<(u32, u32)>,
        pub name: RefCell<String>,
        /// The whole text, while a screen reader asks for it.
        spoken_text: RefCell<Option<Rc<Spoken>>>,
        /// Something was selected when it was told of that last.
        selects: Cell<bool>,
        dragging_on: RefCell<Option<glib::SourceId>>,
    }

    fn paint(theme: &Theme, paint: Paint) -> &gdk::RGBA {
        match paint {
            Paint::Heading => &theme.ink,
            Paint::Key => &theme.accent,
            Paint::Group => &theme.magenta,
            Paint::Command => &theme.tertiary,
            Paint::Added => &theme.added,
            Paint::Removed => &theme.removed,
            Paint::ModeNormal => &theme.mode_normal,
            Paint::ModeInsert => &theme.mode_insert,
            Paint::ModeVisual => &theme.mode_visual,
            Paint::ModeProgram => &theme.mode_program,
        }
    }

    impl Default for State {
        fn default() -> Self {
            Self {
                window: None,
                keyed: false,
                geometry: Geometry {
                    cell_width: 8.0,
                    cell_height: 20.0,
                    gutter: 0,
                    left: 0,
                    top: 0,
                },
                baseline: 15.0,
                rows: Vec::new(),
                stale: true,
                follow: false,
                spoken: None,
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TextView {
        const NAME: &'static str = "MphTextView";
        type Type = super::TextView;
        type ParentType = gtk::Widget;
        type Interfaces = (gtk::AccessibleText,);

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("desk-text");
            class.set_accessible_role(gtk::AccessibleRole::TextBox);
        }
    }

    impl ObjectImpl for TextView {
        fn constructed(&self) {
            self.parent_constructed();
            let view = self.obj();
            view.set_focusable(true);
            view.set_hexpand(true);
            view.set_vexpand(true);
            view.set_overflow(gtk::Overflow::Hidden);
            view.set_cursor_from_name(Some("text"));
            view.update_property(&[
                gtk::accessible::Property::MultiLine(true),
                gtk::accessible::Property::ReadOnly(true),
            ]);
            self.set_metrics(
                &pango::FontDescription::from_string("monospace 9"),
                8.0,
                20.0,
            );

            theme::watch(&*view, |view| view.queue_draw());
            self.listen_to_pointer();
        }

        fn dispose(&self) {
            self.end_drag();
        }
    }

    impl AccessibleTextImpl for TextView {
        fn attributes(
            &self,
            _: u32,
        ) -> Vec<(gtk::AccessibleTextRange, glib::GString, glib::GString)> {
            Vec::new()
        }

        fn default_attributes(&self) -> Vec<(glib::GString, glib::GString)> {
            Vec::new()
        }

        fn caret_position(&self) -> u32 {
            let state = self.state.borrow();
            let cursor = state.window.as_ref().and_then(|window| window.cursor);
            drop(state);
            cursor.map_or(0, |cursor| self.spoken().offset(cursor))
        }

        fn contents(&self, start: u32, end: u32) -> Option<glib::Bytes> {
            Some(self.spoken().part(start, end))
        }

        fn contents_at(
            &self,
            offset: u32,
            granularity: gtk::AccessibleTextGranularity,
        ) -> Option<(u32, u32, glib::Bytes)> {
            use gtk::AccessibleTextGranularity as Granularity;
            let spoken = self.spoken();
            let (from, to) = match granularity {
                Granularity::Character => (offset, offset + 1),
                Granularity::Word => spoken.around(offset, true),
                _ => spoken.around(offset, false),
            };
            Some((from, to, spoken.part(from, to)))
        }

        fn selection(&self) -> Vec<gtk::AccessibleTextRange> {
            let selected = self.spoken().selected.into_iter();
            let range = |(from, to): (u32, u32)| {
                gtk::AccessibleTextRange::new(from as usize, (to - from) as usize)
            };
            selected.map(range).collect()
        }

        fn extents(&self, start: u32, end: u32) -> Option<graphene::Rect> {
            let spoken = self.spoken();
            let (from, to) = (spoken.position(start), spoken.position(end));
            self.refresh();
            let state = self.state.borrow();
            let row = state.rows.iter().find(|row| row.number == from.line)?;
            let cell = row.cells.cell(from.column);
            let part = row.parts.partition_point(|(_, end)| *end <= cell);
            let (first, _) = row.parts[part.min(row.parts.len() - 1)];
            let last = if to.line == from.line {
                row.cells.cell(to.column)
            } else {
                row.cells.width()
            };
            let (wide, tall) = (state.geometry.cell_width, state.geometry.cell_height);
            Some(graphene::Rect::new(
                (state.geometry.text_x() + f64::from(cell.saturating_sub(first)) * wide) as f32,
                (row.y + part as f64 * tall) as f32,
                (f64::from(last.saturating_sub(cell).max(1)) * wide) as f32,
                tall as f32,
            ))
        }

        fn offset(&self, point: &graphene::Point) -> Option<u32> {
            let (line, column) = self.character(point.x().into(), point.y().into())?;
            Some(self.spoken().offset(Position { line, column }))
        }
    }

    impl WidgetImpl for TextView {
        fn measure(&self, _: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            (0, 0, -1, -1)
        }

        fn size_allocate(&self, _: i32, _: i32, _: i32) {
            // A narrower window may hide the cursor, a taller one shows
            // more lines.
            let mut state = self.state.borrow_mut();
            state.stale = true;
            state.follow = true;
            drop(state);
            self.tell_rows();
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            self.refresh();
            self.draw(snapshot);
        }
    }

    impl TextView {
        pub fn set_metrics(&self, font: &pango::FontDescription, width: f64, height: f64) {
            let metrics = self.obj().pango_context().metrics(Some(font), None);
            let scale = f64::from(pango::SCALE);
            let ascent = f64::from(metrics.ascent()) / scale;
            let descent = f64::from(metrics.descent()) / scale;
            {
                let mut state = self.state.borrow_mut();
                state.geometry.cell_width = width.max(1.0);
                state.geometry.cell_height = height.max(1.0);
                state.baseline = ((height - ascent - descent) / 2.0 + ascent).round();
                state.rows.clear();
                state.stale = true;
                state.follow = true;
            }
            self.font.replace(font.clone());
            self.tell_rows();
            self.obj().queue_draw();
        }

        pub fn show(&self, window: &Window, keyed: bool) {
            if self.state.borrow().keyed == keyed && self.is_shown(window) {
                return;
            }
            let mut state = self.state.borrow_mut();
            state.keyed = keyed;
            let same_text = state.window.as_ref().is_some_and(|old| {
                old.id == window.id
                    && old.view == window.view
                    && old.frozen == window.frozen
                    && old.wrap == window.wrap
            });
            if !same_text {
                state.geometry.left = 0;
                // A shell's text stands where its terminal had it.
                state.geometry.gutter = if window.frozen { 0 } else { MARGIN };
                state.spoken = None;
                state.rows.clear();
            }
            let moved = state
                .window
                .as_ref()
                .is_none_or(|old| old.cursor != window.cursor);
            state.follow |= !same_text || moved;
            state.geometry.top = window.top;
            state.window = Some(window.clone());
            state.stale = true;
            drop(state);
            self.spoken_text.take();
            if let Some(cursor) = window.cursor.filter(|_| moved) {
                self.tell_moved(cursor);
            }
            self.tell_rows();
            self.obj().queue_draw();
        }

        /// All of the text. A screen reader wants every part of it, whatever is
        /// on show.
        fn spoken(&self) -> Rc<Spoken> {
            if let Some(spoken) = &*self.spoken_text.borrow() {
                return spoken.clone();
            }
            let id = self.state.borrow().window.as_ref().map(|window| window.id);
            let lines = self.lines.get().zip(id);
            let lines = lines.map(|(lines, id)| lines(id, 0, u32::MAX));
            let spoken = Rc::new(Spoken::new(lines.unwrap_or_default()));
            self.spoken_text.replace(Some(spoken.clone()));
            let weak = self.obj().downgrade();
            glib::timeout_add_local_once(ASKED, move || {
                if let Some(view) = weak.upgrade() {
                    view.imp().spoken_text.take();
                }
            });
            spoken
        }

        /// The cursor is elsewhere, or something else is selected.
        fn tell_moved(&self, cursor: Position) {
            let view = self.obj();
            view.update_caret_position();
            let id = self.state.borrow().window.as_ref().map(|window| window.id);
            let here = self.lines.get().zip(id);
            let selects = here.is_some_and(|(lines, id)| {
                let mut here = lines(id, cursor.line, 1).into_iter();
                here.any(|line| line.selected.is_some())
            });
            if self.selects.replace(selects) || selects {
                view.update_selection_bound();
            }
        }

        /// Whether the window and its lines are drawn as the desk has them.
        fn is_shown(&self, window: &Window) -> bool {
            let state = self.state.borrow();
            let Some(lines) = self.lines.get() else {
                return false;
            };
            if state.stale || state.window.as_ref() != Some(window) {
                return false;
            }
            let now = lines(window.id, window.top, state.rows.len() as u32);
            now.iter().eq(state.rows.iter().map(|row| &row.line))
        }

        /// How many whole lines fit; of those that go on below, from the top
        /// one on.
        fn rows(&self) -> u32 {
            let height = f64::from(self.obj().height());
            let fit = |height: f64, cell: f64| (height / cell).floor().max(0.0) as u32;
            let wraps = |state: &State| state.window.as_ref().is_some_and(|window| window.wrap);
            if !wraps(&self.state.borrow()) {
                return fit(height, self.state.borrow().geometry.cell_height).max(1);
            }
            self.refresh();
            let state = self.state.borrow();
            let cell = state.geometry.cell_height;
            let bottom = |row: &Row| row.y + row.parts.len() as f64 * cell;
            let whole = state.rows.iter().take_while(|row| bottom(row) <= height);
            let below = state.rows.last().map_or(height, |row| height - bottom(row));
            // Below the last line there is room for more.
            (whole.count() as u32 + fit(below, cell)).max(1)
        }

        /// Says so when another number of lines fits, once GTK is done with
        /// its layout.
        fn tell_rows(&self) {
            let Some(id) = self.state.borrow().window.as_ref().map(|window| window.id) else {
                return;
            };
            if self.obj().height() == 0 {
                return;
            }
            let now = Some((id, self.rows()));
            if self.told.replace(now) == now {
                return;
            }
            let weak = self.obj().downgrade();
            glib::idle_add_local_once(move || {
                if let Some(view) = weak.upgrade() {
                    let top = view.imp().state.borrow().geometry.top;
                    view.imp().ask(top);
                }
            });
        }

        /// Asks the desk for another first line.
        fn ask(&self, top: u32) {
            let id = self.state.borrow().window.as_ref().map(|window| window.id);
            if let (Some(id), Some(ask)) = (id, &*self.on_view.borrow()) {
                ask(id, top, self.rows());
            }
        }

        /// Asks for the lines on show, if they may have changed, and shapes
        /// those that did.
        fn refresh(&self) {
            let view = self.obj();
            let (Some(lines), true) = (self.lines.get(), self.state.borrow().stale) else {
                return;
            };
            let Some((id, top)) = self.state.borrow().window.as_ref().map(|w| (w.id, w.top)) else {
                return;
            };
            let height = f64::from(view.height());
            let count = (height / self.state.borrow().geometry.cell_height).ceil() as u32;
            let fresh = lines(id, top, count);

            let state = &mut *self.state.borrow_mut();
            state.stale = false;
            let mut old = std::mem::take(&mut state.rows);
            state.rows = fresh
                .into_iter()
                .zip(top..)
                .map(|(line, number)| {
                    let known = old
                        .iter()
                        .position(|row| row.number == number && row.looks_like(&line));
                    match known {
                        Some(at) => Row {
                            line,
                            ..old.swap_remove(at)
                        },
                        None => Row::new(line, number),
                    }
                })
                .collect();

            let context = view.create_pango_context();
            let mut font = self.font.borrow().clone();
            for row in &mut state.rows {
                context.set_font_description(&font);
                if row.gutter_width == 0 && !row.line.gutter.is_empty() {
                    self.shape_gutter(&context, row, state.geometry.cell_width);
                }
                if row.asides.is_empty() {
                    row.asides = asides(&context, &row.line, state.geometry.cell_width);
                }
                // Only ever wider while the same text is on show, so that
                // scrolling to line 1000 moves the text once at most.
                if row.gutter_width > 0 || row.line.icon.is_some() {
                    state.geometry.gutter = state.geometry.gutter.max(row.before());
                }
            }

            let on_show = state.geometry.cells(f64::from(view.width()));
            let wraps = state.window.as_ref().is_some_and(|window| window.wrap);
            if wraps {
                state.geometry.left = 0;
            }
            if std::mem::take(&mut state.follow)
                && let Some(cursor) = state.window.as_ref().and_then(|window| window.cursor)
                && let Some(row) = state.rows.iter().find(|row| row.number == cursor.line)
            {
                if !wraps {
                    state.geometry.left =
                        reveal(state.geometry.left, on_show, row.cells.span(cursor.column));
                }
                // It follows no caret but its own keys'.
                if state.spoken != Some(cursor.line) && view.has_focus() {
                    state.spoken = Some(cursor.line);
                    crate::widgets::announce(&*view, &said(&row.line));
                }
            }

            let left = state.geometry.left;
            for row in &mut state.rows {
                // What the line says comes first.
                if row.taken() + FEW > on_show {
                    row.asides.clear();
                }
                row.parts = if wraps {
                    // Not under the sign of how far down this is.
                    row.cells
                        .parts(on_show.saturating_sub(row.taken() + 1).max(2))
                } else {
                    vec![(left, u32::MAX)]
                };
            }
            // A line that is higher than the window is on show where the cursor
            // is.
            let cursor = state.window.as_ref().and_then(|window| window.cursor);
            let hidden = match (state.rows.first(), cursor) {
                (Some(row), Some(cursor)) if wraps && row.number == cursor.line => {
                    let cell = row.cells.cell(cursor.column);
                    let part = row.parts.partition_point(|(_, end)| *end <= cell);
                    let fit = (height / state.geometry.cell_height).floor() as usize;
                    (part + 1).saturating_sub(fit.max(1))
                }
                _ => 0,
            };
            let mut y = -(hidden as f64) * state.geometry.cell_height;
            for row in &mut state.rows {
                row.y = y;
                y += row.parts.len() as f64 * state.geometry.cell_height;
            }
            state.rows.retain(|row| row.y < height);

            for row in &mut state.rows {
                let all = row.cells.len();
                let wanted = if all <= LONG {
                    (0, all)
                } else if wraps {
                    let last = (hidden + count as usize).min(row.parts.len()) - 1;
                    let end = row.parts[last].1.min(row.cells.width());
                    (0, (row.cells.column(end) + 2).min(all))
                } else {
                    let from = row.cells.column(left);
                    let to = (row.cells.column(left + on_show) + 2).min(all);
                    if row.shaped.0 <= from && to <= row.shaped.1 {
                        row.shaped
                    } else {
                        (from.saturating_sub(LONG / 4), (to + LONG / 4).min(all))
                    }
                };
                if wanted != row.shaped {
                    let titles = |span: &Span| span.paint == Paint::Heading;
                    let bold =
                        row.line.kind == LineKind::Heading || row.line.spans.iter().any(titles);
                    let weight = if bold {
                        pango::Weight::Semibold
                    } else {
                        pango::Weight::Normal
                    };
                    font.set_weight(weight);
                    context.set_font_description(&font);
                    row.runs = shape(
                        &context,
                        &row.line.text,
                        &row.cells,
                        wanted,
                        state.geometry.cell_width,
                    );
                    row.shaped = wanted;
                }
            }
        }

        fn shape_gutter(&self, context: &pango::Context, row: &mut Row, cell_width: f64) {
            let text = row.line.gutter.as_str();
            let cells = Cells::new(text);
            let changed = matches!(row.line.kind, LineKind::Added | LineKind::Removed);
            let marked = changed && text.ends_with(['+', '-', '−']);
            let number = cells.len() - u32::from(marked);
            row.gutter = shape(context, text, &cells, (0, number), cell_width);
            row.marker = shape(context, text, &cells, (number, cells.len()), cell_width);
            row.gutter_width = cells.width();
        }

        fn draw(&self, snapshot: &gtk::Snapshot) {
            let state = self.state.borrow();
            let Some(window) = &state.window else {
                return;
            };
            let now = theme::now();
            let theme = &*now;
            let at = &state.geometry;
            let width = self.obj().width() as f32;
            let cell = at.cell_height as f32;

            for row in &state.rows {
                let y = row.y as f32;
                let whole = graphene::Rect::new(0.0, y, width, row.parts.len() as f32 * cell);
                match row.line.kind {
                    LineKind::Added => snapshot.append_color(&theme.added_line, &whole),
                    LineKind::Removed => snapshot.append_color(&theme.removed_line, &whole),
                    LineKind::Hunk => snapshot.append_color(&theme.fill, &whole),
                    // The files of a diff are apart by a line, but for the
                    // first.
                    LineKind::Heading if row.number > 0 => {
                        snapshot.append_color(&theme.line, &graphene::Rect::new(0.0, y, width, 1.0))
                    }
                    // In a list the cursor is a whole line.
                    LineKind::Plain
                        if matches!(
                            window.view,
                            View::Files { .. } | View::Overview | View::Subagents { .. }
                        ) && window.cursor.is_some_and(|at| at.line == row.number) =>
                    {
                        snapshot.append_color(&theme.fill, &whole)
                    }
                    LineKind::Heading | LineKind::Plain | LineKind::Quiet => {}
                }
                if let Some(name) = &row.line.icon {
                    let size = 16.0_f32.min(cell - 2.0).floor();
                    let left = f64::from(at.gutter - ICON) * at.cell_width;
                    snapshot.save();
                    snapshot.translate(&graphene::Point::new(
                        left.round() as f32,
                        y + ((cell - size) / 2.0).floor(),
                    ));
                    icon::draw(snapshot, &*self.obj(), name, size, &theme.secondary);
                    snapshot.restore();
                }
                if row.gutter_width > 0 {
                    let icon = if row.line.icon.is_some() { ICON } else { 0 };
                    let x = f64::from(at.gutter - icon - GAP - row.gutter_width) * at.cell_width;
                    let place = (x, f64::from(y) + state.baseline);
                    append(snapshot, &row.gutter, &theme.tertiary, place, at.cell_width);
                    let marker = if row.line.kind == LineKind::Added {
                        &theme.added
                    } else {
                        &theme.removed
                    };
                    append(snapshot, &row.marker, marker, place, at.cell_width);
                }
            }

            let left = at.text_x() as f32;
            let lines = state.rows.iter().flat_map(|row| {
                let parts = (0..).zip(&row.parts);
                parts.map(move |(below, part)| (row, below as f32 * cell + row.y as f32, *part))
            });
            for (row, y, (first, end)) in lines {
                let at = &Geometry {
                    left: first,
                    ..state.geometry
                };
                let right = if end == u32::MAX {
                    width
                } else {
                    at.x(end) as f32
                };
                let part = graphene::Rect::new(left, y, (right - left).max(0.0), cell);
                snapshot.push_clip(&part);
                self.draw_part(snapshot, &state, (row, y), at, theme);
                snapshot.pop();
            }
            if !window.wrap {
                self.draw_cuts(snapshot, &state, theme);
            }
            self.draw_asides(snapshot, &state, theme);
            self.draw_place(snapshot, &state, window.lines, theme);
        }

        /// The text of a line from `at.left` on, at a height.
        fn draw_part(
            &self,
            snapshot: &gtk::Snapshot,
            state: &State,
            (row, y): (&Row, f32),
            at: &Geometry,
            theme: &Theme,
        ) {
            let cell = at.cell_height as f32;
            let cells = |from: u32, to: u32| {
                let (x, end) = (at.x(from) as f32, at.x(to) as f32);
                graphene::Rect::new(x, y, end - x, cell)
            };
            if let Some((from, to)) = row.line.selected {
                let from = row.cells.cell(from);
                // An empty line shows that it is selected, too.
                let to = row.cells.cell(to).max(from + 1);
                snapshot.append_color(&theme.accent_soft, &cells(from, to));
            }
            for (from, to) in &row.line.found {
                let place = cells(row.cells.cell(*from), row.cells.cell(*to));
                snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(place, 3.0));
                snapshot.append_color(&theme.pressed, &place);
                snapshot.pop();
            }
            let colour = match row.line.kind {
                LineKind::Hunk | LineKind::Quiet => &theme.tertiary,
                _ => &theme.ink,
            };
            let place = (at.x(0), f64::from(y) + state.baseline);
            if row.line.spans.is_empty() {
                append(snapshot, &row.runs, colour, place, at.cell_width);
            }
            // Each piece in its colour, and what is between them.
            let mut done = 0;
            for span in &row.line.spans {
                let ends = (row.cells.cell(span.start), row.cells.cell(span.end));
                for (from, to, colour) in [
                    (done, ends.0, colour),
                    (ends.0, ends.1, paint(theme, span.paint)),
                ] {
                    if from < to {
                        snapshot.push_clip(&cells(from, to));
                        append(snapshot, &row.runs, colour, place, at.cell_width);
                        snapshot.pop();
                    }
                }
                done = ends.1;
            }
            if done > 0 && done < row.cells.width() {
                snapshot.push_clip(&cells(done, row.cells.width()));
                append(snapshot, &row.runs, colour, place, at.cell_width);
                snapshot.pop();
            }

            let cursor = state.window.as_ref().and_then(|window| window.cursor);
            let Some(cursor) = cursor.filter(|cursor| cursor.line == row.number) else {
                return;
            };
            let (from, to) = row.cells.span(cursor.column);
            // On a tab, only its first cell.
            let to = if to - from > 2 { from + 1 } else { to };
            let block = cells(from, to);
            if state.keyed {
                snapshot.append_color(&theme.ink, &block);
                snapshot.push_clip(&block);
                append(snapshot, &row.runs, &theme.background, place, at.cell_width);
                snapshot.pop();
            } else {
                snapshot.append_border(
                    &gsk::RoundedRect::from_rect(block, 0.0),
                    &[1.0; 4],
                    &[theme.tertiary; 4],
                );
            }
        }

        /// What stands at the right edge, over a long line's end.
        fn draw_asides(&self, snapshot: &gtk::Snapshot, state: &State, theme: &Theme) {
            let at = &state.geometry;
            let width = f64::from(self.obj().width());
            for row in &state.rows {
                if row.asides.is_empty() {
                    continue;
                }
                let y = row.y;
                // One cell between them, two behind the last one.
                let cells: u32 = row.asides.iter().map(|aside| aside.cells + 1).sum();
                let mut x = width - f64::from(cells + 1) * at.cell_width;
                if at.x(row.cells.width()) > x - at.cell_width {
                    let ground = graphene::Rect::new(
                        (x - at.cell_width) as f32,
                        y as f32 + 1.0,
                        (width - x + at.cell_width) as f32,
                        at.cell_height as f32 - 1.0,
                    );
                    snapshot.append_color(&theme.background, &ground);
                }
                for aside in &row.asides {
                    let colour = match aside.tone {
                        Tone::Added => &theme.added,
                        Tone::Removed => &theme.removed,
                        Tone::Quiet => &theme.tertiary,
                    };
                    let place = (x, y + state.baseline);
                    append(snapshot, &aside.runs, colour, place, at.cell_width);
                    x += f64::from(aside.cells + 1) * at.cell_width;
                }
            }
        }

        /// A `…` at the right edge of each line that goes on behind it.
        fn draw_cuts(&self, snapshot: &gtk::Snapshot, state: &State, theme: &Theme) {
            let at = &state.geometry;
            let width = f64::from(self.obj().width());
            // The last cell of a line before what stands at the right edge.
            let last = |row: &Row| (at.left + at.cells(width)).saturating_sub(row.taken() + 1);
            let cut = |row: &Row| row.cells.width() > last(row) + 1;
            if !state.rows.iter().any(cut) {
                return;
            }
            let context = self.obj().create_pango_context();
            context.set_font_description(&self.font.borrow());
            let dots = shape(&context, "…", &Cells::new("…"), (0, 1), at.cell_width);
            for row in state.rows.iter().filter(|row| cut(row)) {
                let y = row.y;
                let x = at.x(last(row));
                let ground = graphene::Rect::new(
                    x as f32,
                    y as f32,
                    (width - x) as f32,
                    at.cell_height as f32,
                );
                snapshot.append_color(&theme.background, &ground);
                match row.line.kind {
                    LineKind::Added => snapshot.append_color(&theme.added_line, &ground),
                    LineKind::Removed => snapshot.append_color(&theme.removed_line, &ground),
                    LineKind::Hunk => snapshot.append_color(&theme.fill, &ground),
                    LineKind::Heading | LineKind::Plain | LineKind::Quiet => {}
                }
                let place = (x, y + state.baseline);
                append(snapshot, &dots, &theme.tertiary, place, at.cell_width);
            }
        }

        /// How far down the text this is, at the right edge.
        fn draw_place(&self, snapshot: &gtk::Snapshot, state: &State, lines: u32, theme: &Theme) {
            let (width, height) = (
                f64::from(self.obj().width()),
                f64::from(self.obj().height()),
            );
            let on_show = match state.rows.last() {
                // Lines that go on below are fewer.
                Some(last) if last.parts.len() > 1 || state.rows.len() > 1 => {
                    let end = last.y + last.parts.len() as f64 * state.geometry.cell_height;
                    height * state.rows.len() as f64 / end.max(1.0)
                }
                _ => height / state.geometry.cell_height,
            };
            let lines = f64::from(lines);
            if lines <= on_show {
                return;
            }
            let long = (height * on_show / lines).max(24.0).min(height);
            let last = (lines - on_show.floor()).max(1.0);
            let y = (height - long) * (f64::from(state.geometry.top) / last).min(1.0);
            let thumb = graphene::Rect::new((width - 6.0) as f32, y as f32, 4.0, long as f32);
            snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(thumb, 2.0));
            snapshot.append_color(&theme.pressed, &thumb);
            snapshot.pop();
        }

        // ── The pointer ────────────────────────────────────────────────

        fn listen_to_pointer(&self) {
            let view = self.obj();
            let drag = gtk::GestureDrag::new();
            drag.set_button(gdk::BUTTON_PRIMARY);
            let weak = view.downgrade();
            drag.connect_drag_begin(move |gesture, x, y| {
                if let Some(view) = weak.upgrade() {
                    let extend = gesture
                        .current_event_state()
                        .contains(gdk::ModifierType::SHIFT_MASK);
                    view.imp().drag.set(Some((x, y)));
                    view.imp().point(x, y, extend, true);
                }
            });
            let weak = view.downgrade();
            drag.connect_drag_update(move |gesture, by_x, by_y| {
                if let (Some(view), Some((x, y))) = (weak.upgrade(), gesture.start_point()) {
                    view.imp().drag_to(x + by_x, y + by_y);
                }
            });
            let weak = view.downgrade();
            drag.connect_end(move |_, _| {
                if let Some(view) = weak.upgrade() {
                    view.imp().end_drag();
                }
            });

            let click = gtk::GestureClick::new();
            click.set_button(gdk::BUTTON_PRIMARY);
            let weak = view.downgrade();
            click.connect_pressed(move |_, times, x, y| {
                if let Some(view) = weak.upgrade()
                    && let Some((line, column)) = view.imp().character(x, y)
                {
                    match times {
                        2 => view.imp().take_word(line, column),
                        3 => view.imp().take(line, 0, u32::MAX),
                        _ => {}
                    }
                }
            });
            let weak = view.downgrade();
            click.connect_released(move |_, times, x, y| {
                let weak = weak.clone();
                // The text may go with it: not while the button is still down.
                glib::idle_add_local_once(move || {
                    if let Some(view) = weak.upgrade()
                        && times == 2
                        && let Some((line, _)) = view.imp().character(x, y)
                        && view.imp().stands_for(line)
                        && let Some(open) = &*view.imp().on_open.borrow()
                    {
                        open();
                    }
                });
            });
            view.add_controller(click);
            // The last one hears first: where a press puts the cursor comes
            // before what more of them take.
            view.add_controller(drag);

            let wheel = gtk::EventControllerScroll::new(
                gtk::EventControllerScrollFlags::BOTH_AXES
                    | gtk::EventControllerScrollFlags::KINETIC,
            );
            let weak = view.downgrade();
            wheel.connect_scroll(move |wheel, by_x, by_y| {
                if let Some(view) = weak.upgrade() {
                    let geometry = view.imp().state.borrow().geometry;
                    let (cells, lines) = match wheel.unit() {
                        gdk::ScrollUnit::Surface => {
                            (by_x / geometry.cell_width, by_y / geometry.cell_height)
                        }
                        _ => (by_x * WHEEL, by_y * WHEEL),
                    };
                    view.imp().turn(cells, lines);
                }
                glib::Propagation::Stop
            });
            view.add_controller(wheel);
        }

        /// The character under a place, or the nearest one.
        fn character(&self, x: f64, y: f64) -> Option<(u32, u32)> {
            self.refresh();
            let state = self.state.borrow();
            let window = state.window.as_ref()?;
            let tall = state.geometry.cell_height;
            let part = |row: &Row| ((y - row.y) / tall).floor();
            let on = state.rows.iter().find(|row| {
                let part = part(row);
                part >= 0.0 && (part as usize) < row.parts.len()
            });
            let line = match (on, state.rows.last()) {
                (Some(row), _) => row.number,
                (None, Some(last)) if y > 0.0 => {
                    let end = last.y + last.parts.len() as f64 * tall;
                    state.geometry.line(last.number + 1, y - end, window.lines)
                }
                _ => state.geometry.line(window.top, y, window.lines),
            };
            let cell = state.geometry.cell(x);
            let column = match on {
                Some(row) => {
                    let (first, end) = row.parts[part(row) as usize];
                    let cell = first + cell.saturating_sub(state.geometry.left);
                    row.cells.column(cell.min(end - 1))
                }
                // Above or below what is on show, where a drag scrolls to.
                None => {
                    let lines = self.lines.get()?;
                    let line = lines(window.id, line, 1).pop()?;
                    Cells::new(&line.text).column(cell)
                }
            };
            Some((line, column))
        }

        fn line_at(&self, line: u32) -> Option<Line> {
            let id = self
                .state
                .borrow()
                .window
                .as_ref()
                .map(|window| window.id)?;
            self.lines.get()?(id, line, 1).pop()
        }

        /// Whether a line stands for a file or a session, which two clicks open.
        fn stands_for(&self, line: u32) -> bool {
            self.line_at(line).is_some_and(|line| line.icon.is_some())
        }

        /// Two clicks in a text select the word.
        fn take_word(&self, line: u32, column: u32) {
            if let Some(on) = self.line_at(line)
                && on.icon.is_none()
            {
                let (from, to) = word(&on.text, column);
                self.take(line, from, to);
            }
        }

        /// Selects from one character of a line to another.
        fn take(&self, line: u32, from: u32, to: u32) {
            if let Some(click) = &*self.on_click.borrow() {
                click(line, from, false);
                if to > from {
                    click(line, to, true);
                }
            }
        }

        fn point(&self, x: f64, y: f64, extend: bool, always: bool) {
            let Some(place) = self.character(x, y) else {
                return;
            };
            if (self.dragged.replace(place) != place || always)
                && let Some(click) = &*self.on_click.borrow()
            {
                click(place.0, place.1, extend);
            }
        }

        /// While the pointer is above or below the text, the text comes to
        /// it line by line.
        fn drag_to(&self, x: f64, y: f64) {
            self.drag.set(Some((x, y)));
            self.point(x, y, true, false);
            let height = f64::from(self.obj().height());
            if (0.0..height).contains(&y) {
                if let Some(source) = self.dragging_on.take() {
                    source.remove();
                }
            } else if self.dragging_on.borrow().is_none() {
                let weak = self.obj().downgrade();
                let source = glib::timeout_add_local(Duration::from_millis(50), move || {
                    if let Some(view) = weak.upgrade()
                        && let Some((x, y)) = view.imp().drag.get()
                    {
                        view.imp().point(x, y, true, false);
                    }
                    glib::ControlFlow::Continue
                });
                self.dragging_on.replace(Some(source));
            }
        }

        fn end_drag(&self) {
            self.drag.set(None);
            if let Some(source) = self.dragging_on.take() {
                source.remove();
            }
        }

        fn turn(&self, cells: f64, lines: f64) {
            let (rest_x, rest_y) = self.turned.get();
            let (cells, lines) = (rest_x + cells, rest_y + lines);
            self.turned.set((cells.fract(), lines.fract()));
            if lines.trunc() != 0.0 {
                let rows = self.rows();
                let state = self.state.borrow();
                let all = state.window.as_ref().map_or(0, |window| window.lines);
                let last = i64::from(all.saturating_sub(rows));
                let top = i64::from(state.geometry.top) + lines.trunc() as i64;
                drop(state);
                self.ask(top.clamp(0, last) as u32);
            }
            if cells.trunc() != 0.0 {
                let mut state = self.state.borrow_mut();
                let on_show = state.geometry.cells(f64::from(self.obj().width()));
                let longest = state.rows.iter().map(|row| row.cells.width()).max();
                // Up to where the longest line on show ends, with a place for
                // the cursor behind it.
                let most = (longest.unwrap_or(0) + 1).saturating_sub(on_show);
                let left = i64::from(state.geometry.left) + cells.trunc() as i64;
                let left = left.clamp(0, i64::from(most.max(state.geometry.left))) as u32;
                if left != state.geometry.left {
                    state.geometry.left = left;
                    state.stale = true;
                    drop(state);
                    self.obj().queue_draw();
                }
            }
        }
    }

    fn asides(context: &pango::Context, line: &Line, cell_width: f64) -> Vec<Aside> {
        let (added, removed) = crate::desk::counts(line.added, line.removed);
        [
            (added.as_str(), Tone::Added),
            (removed.as_str(), Tone::Removed),
            (line.detail.as_str(), Tone::Quiet),
        ]
        .into_iter()
        .filter(|(text, _)| !text.is_empty())
        .map(|(text, tone)| {
            let cells = Cells::new(text);
            Aside {
                runs: shape(context, text, &cells, (0, cells.len()), cell_width),
                cells: cells.width(),
                tone,
            }
        })
        .collect()
    }

    /// The glyphs of the characters `from..to`, piece by piece between tabs
    /// and other characters that are not drawn.
    fn shape(
        context: &pango::Context,
        text: &str,
        cells: &Cells,
        (from, to): (u32, u32),
        cell_width: f64,
    ) -> Vec<Run> {
        let mut runs = Vec::new();
        let attributes = pango::AttrList::new();
        let mut start = cells.byte(from);
        for piece in text[start..cells.byte(to)].split_inclusive(char::is_control) {
            let drawn = piece.trim_end_matches(char::is_control);
            if !drawn.trim().is_empty() {
                let length = drawn.len() as i32;
                for item in pango::itemize(context, drawn, 0, length, &attributes, None) {
                    let offset = item.offset() as usize;
                    let part = &drawn[offset..offset + item.length() as usize];
                    let mut glyphs = pango::GlyphString::new();
                    pango::shape_full(part, Some(drawn), item.analysis(), &mut glyphs);
                    let place = |byte: usize| cells.cell_of_byte(start + offset + byte);
                    fit(&mut glyphs, part.len(), cell_width, place);
                    runs.push(Run {
                        font: item.analysis().font(),
                        glyphs,
                        cell: place(0),
                    });
                }
            }
            start += piece.len();
        }
        runs
    }

    /// Makes each cluster of glyphs as wide as its cells, and centres one
    /// that is narrower: a character of another font than the terminal's.
    /// `cell` tells the cell of a byte.
    fn fit(
        glyphs: &mut pango::GlyphString,
        length: usize,
        cell_width: f64,
        cell: impl Fn(usize) -> u32,
    ) {
        let clusters = glyphs.log_clusters().to_vec();
        let mut starts = clusters.clone();
        starts.sort_unstable();
        starts.dedup();
        let glyphs = glyphs.glyph_info_mut();
        let mut at = 0;
        while at < clusters.len() {
            let count = clusters[at..]
                .iter()
                .take_while(|c| **c == clusters[at])
                .count();
            let next = starts.partition_point(|start| *start <= clusters[at]);
            let end = starts.get(next).map_or(length, |end| *end as usize);
            let wide = cell(end) - cell(clusters[at] as usize);
            let target = (f64::from(wide) * cell_width * f64::from(pango::SCALE)).round() as i32;
            let cluster = &mut glyphs[at..at + count];
            let natural: i32 = cluster.iter().map(|glyph| glyph.geometry().width()).sum();
            let shift = ((target - natural) / 2).max(0);
            for glyph in cluster.iter_mut() {
                let geometry = glyph.geometry_mut();
                geometry.set_x_offset(geometry.x_offset() + shift);
            }
            let last = cluster[count - 1].geometry_mut();
            last.set_width(last.width() + target - natural);
            at += count;
        }
    }

    fn append(
        snapshot: &gtk::Snapshot,
        runs: &[Run],
        colour: &gdk::RGBA,
        (x, baseline): (f64, f64),
        cell_width: f64,
    ) {
        for run in runs {
            let place = graphene::Point::new(
                (x + f64::from(run.cell) * cell_width) as f32,
                baseline as f32,
            );
            if let Some(node) = gsk::TextNode::new(&run.font, &run.glyphs, colour, &place) {
                snapshot.append_node(&node);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use super::*;

    #[gtk::test]
    fn a_text_is_drawn_again_when_something_in_it_is_another() {
        let mut desk = mphant_desk::Desk::new(None);
        desk.run("help.keys");
        let mut shown = desk.shown().windows;
        let shown = shown.iter_mut().find(|w| w.lines > 0).unwrap();
        let lines = Rc::new(RefCell::new(desk.lines(shown.id, 0, 3)));
        let now = lines.clone();
        let view = TextView::new(move |_, _, _| now.borrow().clone());
        view.set_metrics(
            &pango::FontDescription::from_string("monospace 9"),
            8.0,
            20.0,
        );
        view.show(shown, true);
        let window = gtk::Window::new();
        window.set_default_size(400, 60);
        window.set_child(Some(&view));
        window.present();
        let draws = Rc::new(Cell::new(0));
        let settle = |least| {
            // What is awaited may take long on a busy machine.
            let wait = Duration::from_millis(if least == 0 { 500 } else { 10_000 });
            let end = Instant::now() + wait;
            while Instant::now() < end && (least == 0 || draws.get() < least) {
                glib::MainContext::default().iteration(false);
            }
            draws.take()
        };
        settle(0);
        let picture = gtk::WidgetPaintable::new(Some(&view));
        let drawn = draws.clone();
        picture.connect_invalidate_contents(move |_| drawn.set(drawn.get() + 1));
        view.show(shown, true);
        assert_eq!(settle(0), 0);
        lines.borrow_mut()[1].selected = Some((0, 1));
        view.show(shown, true);
        assert!(settle(1) > 0);
        view.show(shown, false);
        assert!(settle(1) > 0);
        window.destroy();
    }

    #[test]
    fn a_screen_reader_finds_its_way_in_the_text() {
        let line = |kind, text: &str, added| Line {
            kind,
            text: text.into(),
            gutter: String::new(),
            icon: None,
            detail: String::new(),
            added,
            removed: None,
            spans: Vec::new(),
            selected: None,
            found: Vec::new(),
        };
        let mut lines = vec![
            line(LineKind::Heading, "a.rs", Some(1)),
            line(LineKind::Removed, "let x = 1;", None),
            line(LineKind::Added, "残り e\u{301}x", None),
            line(LineKind::Plain, "", None),
        ];
        lines[1].selected = Some((4, 10));
        lines[2].selected = Some((0, 2));
        let text = Spoken::new(lines);
        assert_eq!(text.text, "a.rs  +1\n-let x = 1;\n+残り e\u{301}x\n");
        let whole = text.text.chars().count() as u32;
        for offset in 0..=whole {
            let before: String = text.text.chars().take(offset as usize).collect();
            assert_eq!(text.byte(offset), before.len(), "{offset}");
        }
        // The cursor counts what one sees as one character.
        let at = |line, column| Position { line, column };
        assert_eq!(text.offset(at(1, 4)), 14);
        assert_eq!(text.offset(at(2, 4)), 27);
        assert_eq!(text.position(27), at(2, 4));
        assert_eq!(text.offset(at(3, 0)), whole);
        assert_eq!(text.selected, Some((14, 24)));
        let part = |(from, to)| String::from_utf8(text.part(from, to).to_vec()).unwrap();
        assert_eq!(part(text.around(14, true)), "x");
        assert_eq!(part(text.around(14, false)), "-let x = 1;\n");
        assert_eq!(part((14, 24)), "x = 1;\n+残り");
        assert_eq!(part(text.around(whole, false)), "");
    }

    const GEOMETRY: Geometry = Geometry {
        cell_width: 8.0,
        cell_height: 20.0,
        gutter: 6,
        left: 0,
        top: 100,
    };

    #[test]
    fn a_place_is_a_line_and_a_cell() {
        assert_eq!(GEOMETRY.line(100, 59.0, 1000), 102);
        assert_eq!(GEOMETRY.cell(48.0), 0);
        assert_eq!(GEOMETRY.cell(64.5), 2);
        // On the gutter: the line's start.
        assert_eq!(GEOMETRY.cell(10.0), 0);
        let aside = Geometry {
            left: 40,
            ..GEOMETRY
        };
        assert_eq!(aside.cell(48.0), 40);
        assert_eq!(aside.x(41), 56.0);
    }

    #[test]
    fn a_drag_beyond_the_edge_names_lines_that_are_not_on_show() {
        assert_eq!(GEOMETRY.line(100, -30.0, 1000), 98);
        assert_eq!(GEOMETRY.line(100, -9000.0, 1000), 0);
        assert_eq!(GEOMETRY.line(100, 700.0, 120), 119);
        assert_eq!(GEOMETRY.line(100, 5.0, 0), 0);
    }

    #[test]
    fn the_gutter_takes_from_the_cells_of_the_text() {
        assert_eq!(GEOMETRY.cells(48.0 + 8.0 * 80.0 + 7.0), 80);
        assert_eq!(GEOMETRY.cells(10.0), 1);
    }
}
