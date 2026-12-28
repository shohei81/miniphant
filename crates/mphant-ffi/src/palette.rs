//! The colours of the app and its terminals, which are one: see
//! `mphant_desk::palette`.

use mphant_desk::ThemeFamily;
use mphant_desk::palette::{self, Palette, TerminalColors};

/// A terminal's theme, each colour `0xRRGGBB`.
#[uniffi::remote(Record)]
pub struct TerminalColors {
    pub background: u32,
    pub foreground: u32,
    /// The sixteen a program names by number.
    pub ansi: Vec<u32>,
    pub cursor: Option<u32>,
    /// The character under the cursor.
    pub cursor_text: Option<u32>,
    pub selection: Option<u32>,
    pub selection_text: Option<u32>,
}

pub type ColorPalette = Palette;

/// The colours of the app around such a terminal, each `0xRRGGBB`.
#[uniffi::remote(Record)]
pub struct ColorPalette {
    pub dark: bool,
    pub background: u32,
    pub ink: u32,
    pub secondary: u32,
    pub tertiary: u32,
    pub raised: u32,
    pub card: u32,
    pub bubble: u32,
    pub code: u32,
    pub fill: u32,
    pub pressed: u32,
    pub line: u32,
    pub accent: u32,
    /// Text on the accent.
    pub on_accent: u32,
    pub accent_soft: u32,
    pub attention: u32,
    pub danger: u32,
    pub added: u32,
    pub added_line: u32,
    pub removed: u32,
    pub removed_line: u32,
    pub magenta: u32,
    /// The grounds of the mode in the status line, and the text on them.
    /// Those of `Prompt` and `Pick` are `mode_normal`, that of `VisualLine`
    /// `mode_visual`.
    pub mode_normal: u32,
    pub mode_insert: u32,
    pub mode_visual: u32,
    pub mode_program: u32,
    pub on_mode_normal: u32,
    pub on_mode_insert: u32,
    pub on_mode_visual: u32,
    pub on_mode_program: u32,
}

/// Miniphant's own terminal theme.
#[uniffi::export]
pub fn own_colors(dark: bool) -> TerminalColors {
    palette::own(dark)
}

/// The app's colours for this terminal theme.
#[uniffi::export]
pub fn color_palette(colors: TerminalColors) -> ColorPalette {
    palette::palette(&colors)
}

/// A family of themes that ships with the apps.
#[uniffi::remote(Record)]
pub struct ThemeFamily {
    pub name: String,
    /// None when there is only a dark one, which then counts for both.
    pub light: Option<TerminalColors>,
    pub dark: Option<TerminalColors>,
}

/// All themes that ship with the apps, in the order to list them.
#[uniffi::export]
pub fn theme_families() -> Vec<ThemeFamily> {
    mphant_desk::theme_families()
}

/// Implemented by the app: finds Ghostty's theme files.
#[cfg(feature = "desktop")]
#[uniffi::export(with_foreign)]
pub trait ThemeSource: Send + Sync {
    /// The text of the theme with this name or path; none when there is
    /// none.
    fn theme(&self, name: String) -> Option<String>;
}

/// The colours the user's Ghostty configuration, as text, gives a terminal;
/// none when it names none.
#[cfg(feature = "desktop")]
#[uniffi::export]
pub fn ghostty_colors(
    config: String,
    themes: std::sync::Arc<dyn ThemeSource>,
    dark: bool,
) -> Option<TerminalColors> {
    palette::ghostty(&config, |name| themes.theme(name.to_owned()), dark)
}
