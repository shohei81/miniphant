//! A session's terminal for an app that draws it itself.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use mphant_client::{Terminal, TerminalSink};
use mphant_desk::palette::{self, TerminalColors};
use mphant_protocol::{TerminalState, Viewport};
use mphant_term::{Color, Modes, Mouse, Run, Screen, Size, keys};
use tokio::sync::Notify;
use tokio::task::JoinHandle;
use tokio::time::sleep;

use crate::RUNTIME;
use crate::hub::Hub;

/// Lines kept above the screen.
const SCROLLBACK: usize = 5000;

/// The least time between two calls of [`LiveScreenListener::changed`]: a
/// phone draws no more often.
const FRAME: Duration = Duration::from_millis(33);

/// The size until the hub says the terminal's, when the app names none.
const UNKNOWN: Size = Size { cols: 80, rows: 24 };

/// Implemented by the app for one terminal, passed to
/// [`Hub::live_screen`]. Called on a background thread.
#[uniffi::export(with_foreign)]
pub trait LiveScreenListener: Send + Sync {
    /// What the terminal shows, its state or its cursor changed: draw it
    /// anew. At most every 33 ms.
    fn changed(&self);
    /// The session ended, or `reason` says why it is not shown. What was
    /// shown last stays readable.
    fn detached(&self, reason: Option<String>);
}

/// How many characters fit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct ScreenSize {
    pub cols: u16,
    pub rows: u16,
}

/// The size to give an agent's terminal that nobody sees, behind its
/// conversation: the one it `has`, unless that is too small for what the hub
/// reads there. None for one that is still to start.
#[uniffi::export]
pub fn unseen_size(has: Option<ScreenSize>) -> ScreenSize {
    let has = has.map(|ScreenSize { cols, rows }| Size { cols, rows });
    let Size { cols, rows } = Size::unseen(has);
    ScreenSize { cols, rows }
}

/// A line of the terminal.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ScreenLine {
    pub runs: Vec<ScreenRun>,
}

/// Characters next to each other that look alike.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ScreenRun {
    pub text: String,
    /// How many cells it covers; a wide character covers two.
    pub cells: u32,
    /// `0xRRGGBB`; none for the app's own text colour. Colours that change
    /// places (reverse video) already did.
    pub fg: Option<u32>,
    /// `0xRRGGBB`; none for the app's own background.
    pub bg: Option<u32>,
    /// Text and background are the app's own, in each other's place.
    pub inverse: bool,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CursorShape {
    Block,
    Bar,
    Underline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct ScreenCursor {
    /// Counted as [`LiveScreen::rows`] counts, scrollback included.
    pub row: u32,
    /// In cells.
    pub col: u32,
    pub shape: CursorShape,
}

struct Shown {
    screen: Screen,
    colors: TerminalColors,
    state: Option<TerminalState>,
}

/// What a [`LiveScreen`] types into; dropped with it.
pub(crate) trait Line: Send + Sync {
    fn write(&self, bytes: Vec<u8>);
    fn resize(&self, viewport: Viewport);
    /// Shows the terminal at the size it has from now on.
    fn release(&self);
}

impl Line for Terminal {
    fn write(&self, bytes: Vec<u8>) {
        Terminal::write(self, bytes);
    }

    fn resize(&self, viewport: Viewport) {
        Terminal::resize(self, viewport);
    }

    fn release(&self) {
        Terminal::release(self);
    }
}

/// Where a [`LiveScreen`] hears what its terminal shows.
pub(crate) struct Sink {
    shown: Arc<Mutex<Shown>>,
    changed: Arc<Notify>,
    listener: Arc<dyn LiveScreenListener>,
}

impl Sink {
    /// Shows `bytes` and returns what the terminal answers to what programs
    /// ask in them.
    pub(crate) fn feed(&self, bytes: &[u8]) -> Vec<u8> {
        let answer = self.shown.lock().expect("screen lock").screen.show(bytes);
        self.changed.notify_one();
        answer
    }
}

impl TerminalSink for Sink {
    fn output(&self, bytes: Vec<u8>) {
        // The hub has answered already.
        self.feed(&bytes);
    }

    fn state(&self, state: TerminalState) {
        let mut shown = self.shown.lock().expect("screen lock");
        let size = Size {
            cols: state.cols,
            rows: state.rows,
        };
        if shown.screen.size() != size {
            shown.screen.resize(size);
        }
        shown.state = Some(state);
        drop(shown);
        self.changed.notify_one();
    }

    fn detached(&self, reason: Option<String>) {
        self.listener.detached(reason);
    }
}

/// A session's terminal, live, as text with its looks. After a lost
/// connection it is shown again by itself. Release it to stop showing it;
/// the session goes on.
#[derive(uniffi::Object)]
pub struct LiveScreen {
    shown: Arc<Mutex<Shown>>,
    line: Box<dyn Line>,
    changes: JoinHandle<()>,
}

impl Drop for LiveScreen {
    fn drop(&mut self) {
        self.changes.abort();
    }
}

impl LiveScreen {
    /// A screen of what `open` feeds the sink it is given, which returns
    /// what is typed into.
    pub(crate) fn over(
        size: Option<ScreenSize>,
        mut colors: TerminalColors,
        listener: Arc<dyn LiveScreenListener>,
        open: impl FnOnce(Option<Viewport>, Sink) -> Box<dyn Line>,
    ) -> Arc<Self> {
        let dark = is_dark(&colors);
        if colors.ansi.len() != 16 {
            colors.ansi = palette::own(dark).ansi;
        }
        let start = size.map_or(UNKNOWN, |s| Size {
            cols: s.cols,
            rows: s.rows,
        });
        let shown = Arc::new(Mutex::new(Shown {
            screen: Screen::new(start, SCROLLBACK, dark),
            colors,
            state: None,
        }));
        let changed = Arc::new(Notify::new());
        let changes = RUNTIME.spawn({
            let (changed, listener) = (changed.clone(), listener.clone());
            async move {
                loop {
                    changed.notified().await;
                    listener.changed();
                    sleep(FRAME).await;
                }
            }
        });
        let sink = Sink {
            shown: shown.clone(),
            changed,
            listener,
        };
        let viewport = size.map(|size| viewport(size, dark));
        Arc::new(Self {
            shown,
            line: open(viewport, sink),
            changes,
        })
    }

    fn shown(&self) -> MutexGuard<'_, Shown> {
        self.shown.lock().expect("screen lock")
    }

    fn press_named(&self, name: &str) {
        let modes = self.shown().screen.modes();
        if let Some(bytes) = keys::named(name, modes) {
            self.line.write(bytes);
        }
    }
}

#[uniffi::export]
impl Hub {
    /// Shows the session's terminal. With a `size` the terminal takes it
    /// from whichever device had its own; without one it is shown at the
    /// size it has. `colors`: the terminal's theme, whose sixteen colours
    /// and grounds the runs come in, and which programs that ask are told is
    /// dark or light.
    pub fn live_screen(
        &self,
        session: String,
        size: Option<ScreenSize>,
        colors: TerminalColors,
        listener: Arc<dyn LiveScreenListener>,
    ) -> Arc<LiveScreen> {
        LiveScreen::over(size, colors, listener, |viewport, sink| {
            Box::new(self.client.attach(session, viewport, Arc::new(sink)))
        })
    }
}

#[uniffi::export]
impl LiveScreen {
    /// `count` lines from `first`, counted from 0 at the top of the
    /// scrollback; fewer at the end.
    pub fn rows(&self, first: u32, count: u32) -> Vec<ScreenLine> {
        let shown = self.shown();
        let end = (first.saturating_add(count) as usize).min(shown.screen.total());
        (first as usize..end)
            .map(|row| ScreenLine {
                runs: shown
                    .screen
                    .line(row)
                    .into_iter()
                    .map(|run| styled(run, &shown.colors))
                    .collect(),
            })
            .collect()
    }

    /// How many lines there are: the scrollback, then the screen's rows.
    pub fn total(&self) -> u32 {
        self.shown().screen.total() as u32
    }

    /// None while the program hides it.
    pub fn cursor(&self) -> Option<ScreenCursor> {
        let shown = self.shown();
        let cursor = shown.screen.cursor();
        let top = shown.screen.total() - usize::from(shown.screen.size().rows);
        cursor.visible.then(|| ScreenCursor {
            row: (top + cursor.row) as u32,
            col: cursor.col as u32,
            shape: match cursor.shape {
                mphant_term::CursorShape::Default | mphant_term::CursorShape::Block => {
                    CursorShape::Block
                }
                mphant_term::CursorShape::Bar => CursorShape::Bar,
                mphant_term::CursorShape::Underline => CursorShape::Underline,
            },
        })
    }

    /// The terminal's size, who reads what is typed, and where an agent
    /// takes input, in rows of the screen; none before the hub said it.
    pub fn state(&self) -> Option<TerminalState> {
        self.shown().state.clone()
    }

    /// A program has the whole screen, and there is no scrollback.
    pub fn alternate(&self) -> bool {
        self.shown().screen.alternate()
    }

    /// Presses a key: `enter`, `esc`, `tab`, `space`, `backspace`,
    /// `delete`, `up`, `down`, `left`, `right`, `home`, `end`, `pageup`,
    /// `pagedown`, `f1`, …, or a character.
    pub fn press(&self, key: String, ctrl: bool, alt: bool, shift: bool) {
        let mut name = String::new();
        for (held, prefix) in [(ctrl, "ctrl+"), (alt, "alt+"), (shift, "shift+")] {
            if held {
                name.push_str(prefix);
            }
        }
        name.push_str(&key);
        self.press_named(&name);
    }

    /// Types text as a keyboard would, a line break as Enter.
    pub fn text(&self, text: String) {
        self.line
            .write(text.replace("\r\n", "\r").replace('\n', "\r").into_bytes());
    }

    /// Pastes text: a program that asked for it is told where it begins and
    /// ends, so that a line break in it submits nothing.
    pub fn paste(&self, text: String) {
        let modes = self.shown().screen.modes();
        self.line.write(keys::paste(&text, modes));
    }

    /// Scrolls what the program shows by `lines`, down when positive: with
    /// the mouse's wheel, or with arrow keys in a program that has the whole
    /// screen but no use for a mouse. False when the program does not
    /// scroll: the app moves through [`rows`](Self::rows) then.
    pub fn scroll(&self, lines: i32) -> bool {
        let (modes, alternate, size) = {
            let shown = self.shown();
            (
                shown.screen.modes(),
                shown.screen.alternate(),
                shown.screen.size(),
            )
        };
        let times = lines.unsigned_abs() as usize;
        if modes.mouse != Mouse::None {
            self.line.write(wheel(lines > 0, size, modes).repeat(times));
        } else if alternate {
            let arrow = if lines > 0 { "down" } else { "up" };
            let arrow = keys::named(arrow, modes).expect("arrows are keys");
            self.line.write(arrow.repeat(times));
        } else {
            return false;
        }
        true
    }

    /// The app shows the terminal in this size now, or claims it back from
    /// another device; without a size it is shown at the one it has.
    pub fn fit(&self, size: Option<ScreenSize>) {
        match size {
            Some(size) => {
                let dark = is_dark(&self.shown().colors);
                self.line.resize(viewport(size, dark));
            }
            None => self.line.release(),
        }
    }
}

fn is_dark(colors: &TerminalColors) -> bool {
    palette::palette(colors).dark
}

fn viewport(size: ScreenSize, dark: bool) -> Viewport {
    Viewport {
        cols: size.cols,
        rows: size.rows,
        dark,
    }
}

/// One notch of the wheel in the middle of the screen, as the program wants
/// the mouse told.
fn wheel(down: bool, size: Size, modes: Modes) -> Vec<u8> {
    let button = if down { 65 } else { 64 };
    let (col, row) = (size.cols / 2 + 1, size.rows / 2 + 1);
    if modes.sgr_mouse {
        return format!("\x1b[<{button};{col};{row}M").into_bytes();
    }
    // The oldest form has a byte for each number, counted from 32.
    let byte = |n: u16| (n + 32).min(255) as u8;
    vec![0x1b, b'[', b'M', button + 32, byte(col), byte(row)]
}

fn styled(run: Run, theme: &TerminalColors) -> ScreenRun {
    let color = |color| match color {
        Color::Default => None,
        Color::Indexed(index) => Some(indexed(index, &theme.ansi)),
        Color::Rgb(r, g, b) => Some(rgb(r, g, b)),
    };
    let (mut fg, mut bg) = (color(run.fg), color(run.bg));
    let own = fg.is_none() && bg.is_none();
    if run.inverse && !own {
        // One of the two is the theme's own, drawn in the other's place.
        let (text, ground) = (theme.foreground, theme.background);
        (fg, bg) = (Some(bg.unwrap_or(ground)), Some(fg.unwrap_or(text)));
    }
    ScreenRun {
        text: run.text,
        cells: run.cells as u32,
        fg,
        bg,
        inverse: run.inverse && own,
        bold: run.bold,
        dim: run.dim,
        italic: run.italic,
        underline: run.underline,
        strike: run.strike,
    }
}

fn rgb(r: u8, g: u8, b: u8) -> u32 {
    u32::from_be_bytes([0, r, g, b])
}

/// The colour with this number: up to 15 the theme's, 16 to 231 are a cube of six steps a side,
/// the rest greys.
fn indexed(index: u8, theme: &[u32]) -> u32 {
    match index {
        0..16 => theme[usize::from(index)],
        16..232 => {
            let step = |n: u8| if n == 0 { 0 } else { 55 + 40 * n };
            let n = index - 16;
            rgb(step(n / 36), step(n / 6 % 6), step(n % 6))
        }
        232.. => {
            let grey = 8 + 10 * (index - 232);
            rgb(grey, grey, grey)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(fg: Color, bg: Color, inverse: bool) -> Run {
        Run {
            text: "漢a".into(),
            cells: 3,
            fg,
            bg,
            bold: false,
            dim: false,
            italic: false,
            underline: false,
            strike: false,
            inverse,
        }
    }

    #[test]
    fn colours_are_ready_to_draw() {
        let theme = palette::own(true);
        let cube = styled(run(Color::Indexed(196), Color::Indexed(244), false), &theme);
        assert_eq!((cube.fg, cube.bg), (Some(0xFF0000), Some(0x808080)));
        assert_eq!((cube.text.as_str(), cube.cells), ("漢a", 3));
        let red = styled(run(Color::Indexed(1), Color::Default, false), &theme);
        assert_eq!((red.fg, red.bg), (Some(theme.ansi[1]), None));
        let reversed = styled(run(Color::Rgb(1, 2, 3), Color::Default, true), &theme);
        assert_eq!(
            (reversed.fg, reversed.bg, reversed.inverse),
            (Some(theme.background), Some(0x010203), false)
        );
        // Only the app knows its own colours: it changes their places.
        let own = styled(run(Color::Default, Color::Default, true), &theme);
        assert_eq!((own.fg, own.bg, own.inverse), (None, None, true));
    }

    #[test]
    fn the_wheel_is_told_as_the_program_asked() {
        let size = Size {
            cols: 80,
            rows: 300,
        };
        let sgr = Modes {
            sgr_mouse: true,
            ..Modes::default()
        };
        assert_eq!(wheel(true, size, sgr), b"\x1b[<65;41;151M");
        assert_eq!(
            wheel(false, size, Modes::default()),
            [0x1b, b'[', b'M', 96, 73, 183]
        );
    }
}
