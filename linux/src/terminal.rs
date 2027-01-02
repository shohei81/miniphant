//! A session's terminal on this device: a VTE widget that shows what the hub
//! sends. No program runs in it; what is typed goes back to the hub.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use gtk::prelude::*;
use gtk::{gdk, glib, pango};
use mphant_client::{Client, Refusal, TerminalSink};
use mphant_desk::config::{Cursor, Options};
use mphant_desk::{SessionRef, TerminalColors, palette};
use mphant_protocol::{TerminalState, Viewport};
use mphant_term::{Modes, Screen, Size, keys};
use vte::prelude::*;

use crate::hub;
use crate::l10n::tr;

/// Rows above the visible ones, about as many as the hub remembers.
const SCROLLBACK: u32 = 10_000;

/// How many messages of output may wait for the interface; the hub skips
/// what a slower one has no room for.
const WAITING: usize = 16;

enum Heard {
    Output(Vec<u8>),
    State(TerminalState),
    Detached(Option<String>),
}

struct Sink(async_channel::Sender<Heard>);

impl Sink {
    /// Waits for room: the hub is told to go on only once this returns. It
    /// fails when the terminal is closed.
    fn pass(&self, heard: Heard) {
        let _ = self.0.send_blocking(heard);
    }
}

impl TerminalSink for Sink {
    fn output(&self, bytes: Vec<u8>) {
        self.pass(Heard::Output(bytes));
    }

    fn state(&self, state: TerminalState) {
        self.pass(Heard::State(state));
    }

    fn detached(&self, reason: Option<Refusal>) {
        self.pass(Heard::Detached(
            reason.map(|refusal| hub::refused(&refusal)),
        ));
    }
}

/// What the settings have of every terminal.
#[derive(Debug, Clone, PartialEq)]
pub struct Manner {
    pub font: pango::FontDescription,
    /// Times what the font has.
    pub line_height: f64,
    pub cursor: vte::CursorShape,
    pub blink: vte::CursorBlinkMode,
    /// Rows above the visible ones.
    pub scrollback: u32,
}

impl Manner {
    pub fn of(mut font: pango::FontDescription, options: &Options) -> Self {
        if !options.font_features.is_empty() {
            font.set_features(Some(&options.font_features.join(",")));
        }
        Self {
            font,
            line_height: options.line_height,
            cursor: match options.cursor {
                Cursor::Block => vte::CursorShape::Block,
                Cursor::Bar => vte::CursorShape::Ibeam,
                Cursor::Underline => vte::CursorShape::Underline,
            },
            blink: match options.cursor_blink {
                None => vte::CursorBlinkMode::System,
                Some(true) => vte::CursorBlinkMode::On,
                Some(false) => vte::CursorBlinkMode::Off,
            },
            scrollback: options.scrollback.unwrap_or(SCROLLBACK),
        }
    }
}

/// What every terminal and text shares: how it is set, and the size of its
/// cells.
#[derive(Debug, Clone)]
pub struct Metrics {
    pub manner: Manner,
    pub cell: (i32, i32),
}

impl Metrics {
    pub fn of(manner: Manner) -> Self {
        // VTE rounds a cell up to whole pixels; the texts follow it.
        let probe = vte::Terminal::new();
        probe.set_font(Some(&manner.font));
        probe.set_cell_height_scale(manner.line_height);
        let cell = (probe.char_width() as i32, probe.char_height() as i32);
        Self { manner, cell }
    }

    /// How many cells fit in a space.
    pub fn size(&self, width: i32, height: i32) -> Size {
        let fit = |space: i32, cell: i32| (space / cell.max(1)).clamp(2, 1000) as u16;
        Size {
            cols: fit(width, self.cell.0),
            rows: fit(height, self.cell.1),
        }
    }
}

/// What is new about a terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// Its state, or that it is not shown any more.
    State,
    /// Only what it shows.
    Output,
}

/// `0xRRGGBB`, opaque.
fn rgba(color: u32) -> gdk::RGBA {
    let part = |shift: u32| (color >> shift & 0xff) as f32 / 255.0;
    gdk::RGBA::new(part(16), part(8), part(0), 1.0)
}

type Changed = Box<dyn Fn(&Rc<Terminal>, Change)>;
type Opens = Box<dyn Fn(&str)>;

pub struct Terminal {
    pub session: SessionRef,
    pub vte: vte::Terminal,
    name: RefCell<String>,
    /// The same bytes read once more, for what VTE does not tell: the modes
    /// that decide how a key is written, and where the cursor is.
    screen: RefCell<Screen>,
    state: RefCell<TerminalState>,
    /// Light on dark, as a program that asks is told.
    dark: Cell<bool>,
    /// The size this device wants; the terminal may have another device's.
    wanted: Cell<Option<Viewport>>,
    follows: Cell<bool>,
    /// The hub has told its size.
    told: Cell<bool>,
    /// The last size it had behind a conversation that is too small there.
    small: Cell<Option<Size>>,
    link: RefCell<Option<mphant_client::Terminal>>,
    /// Which connection of the machine `link` belongs to.
    generation: Cell<u64>,
    /// It is not shown any more, and why.
    detached: RefCell<Option<String>>,
    changed: Changed,
    on_link: RefCell<Option<Opens>>,
}

impl Terminal {
    pub fn new(
        session: SessionRef,
        metrics: &Metrics,
        (colors, solid): (&TerminalColors, bool),
        changed: impl Fn(&Rc<Terminal>, Change) + 'static,
    ) -> Rc<Self> {
        let vte = vte::Terminal::new();
        vte.set_scroll_on_output(false);
        vte.set_scroll_on_keystroke(false);
        vte.set_audible_bell(false);
        vte.set_allow_hyperlink(true);
        vte.set_bold_is_bright(false);
        let terminal = Rc::new(Self {
            session,
            vte,
            name: RefCell::default(),
            screen: RefCell::new(Screen::new(Size { cols: 80, rows: 24 }, 0, false)),
            state: RefCell::new(TerminalState {
                cols: 80,
                rows: 24,
                ..TerminalState::default()
            }),
            dark: Cell::new(false),
            wanted: Cell::new(None),
            follows: Cell::new(true),
            told: Cell::new(false),
            small: Cell::new(None),
            link: RefCell::new(None),
            generation: Cell::new(0),
            detached: RefCell::new(None),
            changed: Box::new(changed),
            on_link: RefCell::default(),
        });
        terminal.set_metrics(metrics);
        terminal.set_colors(colors, solid);
        // What VTE itself has to say: the mouse in a program that wants it.
        let weak = Rc::downgrade(&terminal);
        terminal.vte.connect_commit(move |_, text, _| {
            if let Some(terminal) = weak.upgrade() {
                terminal.write(text.as_bytes().to_vec());
            }
        });
        terminal.open_links();
        terminal
    }

    /// A link in it was opened; without this the browser opens it.
    pub fn on_link(&self, action: impl Fn(&str) + 'static) {
        *self.on_link.borrow_mut() = Some(Box::new(action));
    }

    /// Shows the session on a machine's connection, unless it already is.
    /// The terminal takes the size [`fit`](Self::fit) gave it; without one,
    /// as on a device that may only watch, it keeps the size it has.
    pub fn attach(self: &Rc<Self>, client: &Arc<Client>, generation: u64) {
        if self.link.borrow().is_some() && self.generation.get() == generation {
            return;
        }
        self.generation.set(generation);
        self.detached.take();
        let (sender, heard) = async_channel::bounded(WAITING);
        let session = self.session.session.clone();
        let link = client.attach(session, self.wanted.get(), Arc::new(Sink(sender)));
        self.link.replace(Some(link));
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            while let Ok(heard) = heard.recv().await {
                let Some(terminal) = weak.upgrade() else {
                    return;
                };
                if terminal.generation.get() != generation {
                    return;
                }
                terminal.hear(heard);
            }
        });
    }

    fn hear(self: &Rc<Self>, heard: Heard) {
        match heard {
            Heard::Output(bytes) => {
                self.screen.borrow_mut().show(&bytes);
                self.vte.feed(&bytes);
                (self.changed)(self, Change::Output);
            }
            Heard::State(state) => {
                let size = Size {
                    cols: state.cols.max(1),
                    rows: state.rows.max(1),
                };
                if self.screen.borrow().size() != size {
                    self.screen.borrow_mut().resize(size);
                    self.vte.set_size(size.cols.into(), size.rows.into());
                }
                self.told.set(true);
                self.settle();
                if self.state.replace(state.clone()) != state {
                    (self.changed)(self, Change::State);
                }
            }
            Heard::Detached(reason) => {
                self.link.take();
                self.detached.replace(Some(reason.unwrap_or_default()));
                (self.changed)(self, Change::State);
            }
        }
    }

    /// Whose it is, for a screen reader, to which VTE tells the text.
    pub fn set_name(&self, session: &str) {
        if *self.name.borrow() != session {
            self.name.replace(session.to_owned());
            let name = tr(
                format!("Terminal: {session}"),
                format!("ターミナル: {session}"),
            );
            let label = gtk::accessible::Property::Label(&name);
            self.vte.update_property(&[label]);
        }
    }

    /// The hub said on this connection that it does not show it.
    pub fn refused(&self, generation: u64) -> bool {
        self.generation.get() == generation && self.detached.borrow().is_some()
    }

    /// Why it is not shown any more; empty when the session just ended.
    pub fn detached(&self) -> Option<String> {
        self.detached.borrow().clone()
    }

    pub fn state(&self) -> TerminalState {
        self.state.borrow().clone()
    }

    pub fn modes(&self) -> Modes {
        self.screen.borrow().modes()
    }

    /// Where the cursor is, in cells from the top left.
    pub fn cursor(&self) -> (i32, i32) {
        let cursor = self.screen.borrow().cursor();
        (cursor.col as i32, cursor.row as i32)
    }

    /// The whole terminal's size, in pixels.
    pub fn pixels(&self, metrics: &Metrics) -> (i32, i32) {
        let state = self.state.borrow();
        (
            i32::from(state.cols.max(1)) * metrics.cell.0,
            i32::from(state.rows.max(1)) * metrics.cell.1,
        )
    }

    /// Whether its size here is known, or does not matter.
    pub fn sized(&self) -> bool {
        !self.follows.get() || self.wanted.get().is_some()
    }

    /// Whether it takes the size of its window. Else it is behind a
    /// conversation, where nobody sees it. True when that is new.
    pub fn set_follows(&self, follows: bool) -> bool {
        let is_new = self.follows.replace(follows) != follows;
        if is_new {
            self.wanted.set(None);
            self.small.set(None);
            if !follows && let Some(link) = &*self.link.borrow() {
                link.release();
            }
            self.settle();
        }
        is_new
    }

    /// Behind a conversation it stays as large as it is, unless the agent has
    /// too little room there to draw what the hub reads. That is asked for once
    /// for each size: a device that takes it back shows it.
    fn settle(&self) {
        if self.follows.get() || !self.told.get() {
            return;
        }
        let has = self.screen.borrow().size();
        let right = Size::unseen(Some(has));
        if right != has && self.small.replace(Some(has)) != Some(has) {
            self.resize(self.viewport(right));
        }
    }

    fn viewport(&self, size: Size) -> Viewport {
        Viewport {
            cols: size.cols,
            rows: size.rows,
            dark: self.dark.get(),
        }
    }

    /// The window has room for `size` now.
    pub fn fit(&self, size: Size) {
        if !self.follows.get() {
            return;
        }
        let viewport = self.viewport(size);
        if self.wanted.replace(Some(viewport)) != Some(viewport) {
            self.resize(viewport);
        }
    }

    /// Takes the terminal's size back from a device that has another.
    pub fn claim(&self) {
        let state = self.state.borrow();
        if let Some(wanted) = self.wanted.get()
            && (wanted.cols, wanted.rows) != (state.cols, state.rows)
        {
            self.resize(wanted);
        }
    }

    fn resize(&self, viewport: Viewport) {
        if let Some(link) = &*self.link.borrow() {
            link.resize(viewport);
        }
    }

    pub fn write(&self, bytes: Vec<u8>) {
        if bytes.is_empty() {
            return;
        }
        // What is typed is typed at the bottom.
        self.scroll_to_end();
        if let Some(link) = &*self.link.borrow() {
            link.write(bytes);
        }
    }

    /// Presses a key, by its name in [`mphant_term::keys`].
    pub fn press(&self, name: &str) {
        if let Some(bytes) = keys::named(name, self.modes()) {
            self.write(bytes);
        }
    }

    pub fn paste(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let clipboard = self.vte.clipboard();
        glib::spawn_future_local(async move {
            let text = clipboard.read_text_future().await;
            if let (Some(terminal), Ok(Some(text))) = (weak.upgrade(), text) {
                terminal.write(keys::paste(&text, terminal.modes()));
            }
        });
    }

    /// Copies what the pointer selected; false when it selected nothing.
    pub fn copy(&self) -> bool {
        let selected = self.vte.has_selection();
        if selected {
            self.vte.copy_clipboard_format(vte::Format::Text);
        }
        selected
    }

    pub fn scroll_to_end(&self) {
        if let Some(rows) = self.vte.vadjustment() {
            rows.set_value(rows.upper() - rows.page_size());
        }
    }

    /// Scrolls back by half of what is on show, down when positive.
    pub fn scroll(&self, halves: f64) {
        if let Some(rows) = self.vte.vadjustment() {
            rows.set_value(rows.value() + halves * rows.page_size() / 2.0);
        }
    }

    /// Everything it holds, a line for each of its rows, the scrollback
    /// included, and the row the cursor is on.
    pub fn text(&self) -> (Vec<String>, u32) {
        let (first, end) = self
            .vte
            .vadjustment()
            .map_or((0, self.vte.row_count()), |rows| {
                (rows.lower() as i64, rows.upper() as i64)
            });
        let cols = self.vte.column_count();
        let lines = (first..end)
            .map(|row| {
                let (text, _) = self
                    .vte
                    .text_range_format(vte::Format::Text, row, 0, row, cols);
                text.map(|text| text.trim_end().to_owned())
                    .unwrap_or_default()
            })
            .collect();
        let (_, row) = self.vte.cursor_position();
        (lines, (row - first).max(0) as u32)
    }

    pub fn set_metrics(&self, metrics: &Metrics) {
        let manner = &metrics.manner;
        self.vte.set_font(Some(&manner.font));
        self.vte.set_cell_height_scale(manner.line_height);
        self.vte.set_cursor_shape(manner.cursor);
        self.vte.set_cursor_blink_mode(manner.blink);
        self.vte.set_scrollback_lines(manner.scrollback.into());
    }

    /// `solid`: the terminal has its own ground. Else that of the window
    /// shows, which lets through what is behind it.
    pub fn set_colors(&self, colors: &TerminalColors, solid: bool) {
        let ansi: Vec<gdk::RGBA> = colors.ansi.iter().map(|color| rgba(*color)).collect();
        self.vte.set_colors(
            Some(&rgba(colors.foreground)),
            Some(&rgba(colors.background).with_alpha(if solid { 1.0 } else { 0.0 })),
            &ansi.iter().collect::<Vec<_>>(),
        );
        self.vte.set_color_cursor(colors.cursor.map(rgba).as_ref());
        self.vte
            .set_color_cursor_foreground(colors.cursor_text.map(rgba).as_ref());
        self.vte
            .set_color_highlight(colors.selection.map(rgba).as_ref());
        self.vte
            .set_color_highlight_foreground(palette::on_selection(colors).map(rgba).as_ref());
        let dark = palette::palette(colors).dark;
        self.dark.set(dark);
        self.screen.borrow_mut().set_dark(dark);
        if let Some(wanted) = self.wanted.get()
            && wanted.dark != dark
        {
            let viewport = Viewport { dark, ..wanted };
            self.wanted.set(Some(viewport));
            self.resize(viewport);
        }
    }

    /// Ctrl and a click open a link: one the program marked, or an address
    /// in its text.
    fn open_links(self: &Rc<Self>) {
        const PCRE2_MULTILINE: u32 = 0x0000_0400;
        let address = r#"https?://[^\s<>"'`]+[^\s<>"'`.,;:!?)\]}]"#;
        if let Ok(address) = vte::Regex::for_match(address, PCRE2_MULTILINE) {
            let tag = self.vte.match_add_regex(&address, 0);
            self.vte.match_set_cursor_name(tag, "pointer");
        }
        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_PRIMARY);
        click.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        click.connect_pressed(move |gesture, _, x, y| {
            let Some(terminal) = weak.upgrade() else {
                return;
            };
            let ctrl = gesture
                .current_event_state()
                .contains(gdk::ModifierType::CONTROL_MASK);
            if !ctrl {
                return;
            }
            let link = terminal
                .vte
                .check_hyperlink_at(x, y)
                .or_else(|| terminal.vte.check_match_at(x, y).0);
            if let Some(link) = link {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                if let Some(open) = &*terminal.on_link.borrow() {
                    return open(&link);
                }
                let parent = terminal.vte.root().and_downcast::<gtk::Window>();
                crate::widgets::open_link(&link, parent.as_ref());
            }
        });
        self.vte.add_controller(click);
    }
}
