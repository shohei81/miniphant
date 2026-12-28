//! The colours of the apps, made from those of the terminal, so that panels
//! and terminals are one. Every colour is `0xRRGGBB`.

use std::sync::LazyLock;

use crate::config::{Colors, Options};
use crate::themes::{Themes, color};

/// A terminal's theme.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalColors {
    pub background: u32,
    pub foreground: u32,
    /// Sixteen: the normal ones, then the bright ones.
    pub ansi: Vec<u32>,
    pub cursor: Option<u32>,
    /// The character under the cursor.
    pub cursor_text: Option<u32>,
    pub selection: Option<u32>,
    pub selection_text: Option<u32>,
}

/// The apps' colours, by the names `docs/visual-design.md` gives them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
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
pub fn own(dark: bool) -> TerminalColors {
    let ansi: [u32; 16] = if dark {
        [
            0x303032, 0xF25A5A, 0x4ED17E, 0xD9A441, 0x7AAAFF, 0xC99BF5, 0x5CC8D7, 0xC6CAD0,
            0x898B8D, 0xFF8080, 0x7BE0A0, 0xF7AD31, 0xA3C4FF, 0xDDBDFA, 0x8BDCE7, 0xF5F7FA,
        ]
    } else {
        [
            0x0F1115, 0xDC2626, 0x15803D, 0xA16207, 0x3D70DE, 0x9333C7, 0x0E7490, 0x5D6269,
            0x828385, 0xB91C1C, 0x166534, 0xB26205, 0x2A56B8, 0x7426A0, 0x155E75, 0x81858C,
        ]
    };
    let (background, foreground, selection) = if dark {
        (0x151517, 0xF5F7FA, 0x2D394F)
    } else {
        (0xFFFFFF, 0x0F1115, 0xDEE7F9)
    };
    TerminalColors {
        background,
        foreground,
        ansi: ansi.to_vec(),
        cursor: Some(foreground),
        cursor_text: None,
        selection: Some(selection),
        selection_text: None,
    }
}

/// What Ghostty shows without a theme.
fn ghosttys_own() -> TerminalColors {
    TerminalColors {
        background: 0x282C34,
        foreground: 0xFFFFFF,
        ansi: vec![
            0x1D1F21, 0xCC6666, 0xB5BD68, 0xF0C674, 0x81A2BE, 0xB294BB, 0x8ABEB7, 0xC5C8C6,
            0x666666, 0xD54E53, 0xB9CA4A, 0xE7C547, 0x7AA6DA, 0xC397D8, 0x70C0B1, 0xEAEAEA,
        ],
        cursor: None,
        cursor_text: None,
        selection: None,
        selection_text: None,
    }
}

/// The colours a Ghostty configuration asks for; `theme` reads a theme by
/// its name. None when it asks for none, so that the app's own count.
pub fn ghostty(
    config: &str,
    theme: impl Fn(&str) -> Option<String>,
    dark: bool,
) -> Option<TerminalColors> {
    let mut colors = ghosttys_own();
    let named = settings(config)
        .filter(|(key, value)| *key == "theme" && !value.is_empty())
        .last()
        .and_then(|(_, names)| theme(theme_for(names, dark)));
    // The configuration counts over its theme, wherever that stands.
    let by_theme = named.is_some_and(|theme| read(&theme, &mut colors));
    let by_config = read(config, &mut colors);
    (by_theme || by_config).then_some(colors)
}

fn settings(config: &str) -> impl Iterator<Item = (&str, &str)> {
    config
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| {
            let (key, value) = line.split_once('=')?;
            Some((key.trim(), value.trim().trim_matches('"')))
        })
}

/// `light:One,dark:Other`, or one for both.
fn theme_for(names: &str, dark: bool) -> &str {
    let wanted = if dark { "dark" } else { "light" };
    names
        .split(',')
        .filter_map(|name| name.split_once(':'))
        .find(|(when, _)| when.trim() == wanted)
        .map_or(names, |(_, name)| name.trim())
}

/// Whether there was a colour in it.
fn read(config: &str, colors: &mut TerminalColors) -> bool {
    let mut any = false;
    for (key, value) in settings(config) {
        let (slot, value) = match key {
            "background" => (Some(&mut colors.background), value),
            "foreground" => (Some(&mut colors.foreground), value),
            // Also words such as `cell-foreground`, which are no colour.
            "cursor-color" => {
                colors.cursor = color(value);
                any |= colors.cursor.is_some();
                continue;
            }
            "selection-background" => {
                colors.selection = color(value);
                any |= colors.selection.is_some();
                continue;
            }
            "palette" => {
                let Some((index, value)) = value.split_once('=') else {
                    continue;
                };
                let index: Option<usize> = index.trim().parse().ok();
                (index.and_then(|index| colors.ansi.get_mut(index)), value)
            }
            _ => continue,
        };
        if let (Some(slot), Some(color)) = (slot, color(value.trim())) {
            *slot = color;
            any = true;
        }
    }
    any
}

fn channels(color: u32) -> [u32; 3] {
    [(color >> 16) & 0xFF, (color >> 8) & 0xFF, color & 0xFF]
}

/// `thousandths` of the way from one colour to another.
fn mix(from: u32, to: u32, thousandths: u32) -> u32 {
    channels(from)
        .into_iter()
        .zip(channels(to))
        .fold(0, |all, (from, to)| {
            let mixed = (from * (1000 - thousandths) + to * thousandths + 500) / 1000;
            (all << 8) | mixed
        })
}

/// How bright each value of a channel is: a theme asks for thousands.
static BRIGHT: LazyLock<[f64; 256]> = LazyLock::new(|| {
    std::array::from_fn(|channel| {
        let channel = channel as f64 / 255.0;
        if channel <= 0.040_45 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    })
});

fn luminance(color: u32) -> f64 {
    let [r, g, b] = channels(color).map(|channel| BRIGHT[channel as usize]);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// From 1 for the same to 21 for black on white.
fn contrast(a: u32, b: u32) -> f64 {
    ratio(luminance(a), luminance(b))
}

fn ratio(a: f64, b: f64) -> f64 {
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// What a text has to reach on every ground it is drawn on.
const TEXT: f64 = 4.5;
/// What one reads most.
const INK: f64 = 7.0;
/// A mark, and the hints of a shell.
const MARK: f64 = 3.0;

/// All that a colour is drawn on, by the luminance of the two that matter.
#[derive(Clone, Copy)]
struct Grounds {
    darkest: f64,
    lightest: f64,
}

impl Grounds {
    /// A ground that lets through what is behind it, over black and over
    /// white, and itself.
    fn seen_through(background: u32, opacity: f64) -> Self {
        let through = ((1.0 - opacity) * 1000.0).round() as u32;
        let [darkest, lightest] =
            [0, 0xFF_FFFF].map(|behind| luminance(mix(background, behind, through)));
        Self { darkest, lightest }
    }

    fn with(self, others: &[u32]) -> Self {
        others.iter().fold(self, |all, ground| {
            let luminance = luminance(*ground);
            Self {
                darkest: all.darkest.min(luminance),
                lightest: all.lightest.max(luminance),
            }
        })
    }

    /// The contrast where it is least; none for a colour between them.
    fn reads(self, color: u32) -> f64 {
        let luminance = luminance(color);
        if luminance >= self.lightest {
            ratio(luminance, self.lightest)
        } else if luminance <= self.darkest {
            ratio(luminance, self.darkest)
        } else {
            1.0
        }
    }

    /// The nearest colour of the same hue, lighter or darker, that reads;
    /// white or black when none does.
    fn legible(self, color: u32, least: f64) -> u32 {
        let end = if self.reads(0) > self.reads(0xFF_FFFF) {
            0
        } else {
            0xFF_FFFF
        };
        (0..100)
            .map(|percent| mix(color, end, percent * 10))
            .find(|mixed| self.reads(*mixed) >= least)
            .unwrap_or(end)
    }
}

/// A theme whose hues and foreground can be read as text on its ground, also
/// where that lets something through. Black and the two whites stay: programs
/// use them as grounds.
pub(crate) fn legible(mut colors: TerminalColors, opacity: f64) -> TerminalColors {
    let background = colors.background;
    let grounds = Grounds::seen_through(background, opacity);
    // Some themes turn the colours of selected text round; here it keeps the
    // foreground, so the selection comes nearer to the ground, as long as it
    // can be told from it.
    colors.selection = colors.selection.map(|selection| {
        (0..100)
            .map(|percent| mix(selection, background, percent * 10))
            .find(|mixed| {
                contrast(*mixed, colors.foreground) >= TEXT || contrast(*mixed, background) <= 1.25
            })
            .unwrap_or(background)
    });
    // Over any window it needs more, as the ink of the app does.
    let least = if opacity < 1.0 { INK } else { TEXT };
    colors.foreground = grounds
        .with(colors.selection.as_slice())
        .legible(colors.foreground, least);
    for (index, color) in colors.ansi.iter_mut().enumerate() {
        match index {
            1..=6 | 9..=14 => *color = grounds.legible(*color, TEXT),
            8 => *color = grounds.legible(*color, MARK),
            _ => {}
        }
    }
    colors
}

/// Whether white reads better on it than black.
pub(crate) fn is_dark(background: u32) -> bool {
    contrast(0xFF_FFFF, background) > contrast(0, background)
}

/// How the user's terminal looks, as far as its configuration says.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TerminalLook {
    /// For a light and a dark desktop.
    pub light: Option<TerminalColors>,
    pub dark: Option<TerminalColors>,
    /// Of its ground, up to 1. It counts only with colours that are light or
    /// dark as its own are.
    pub opacity: Option<f64>,
    /// As Ghostty counts it.
    pub blur: Option<u32>,
    /// The family.
    pub font: Option<String>,
    /// In points.
    pub font_size: Option<f64>,
}

impl TerminalLook {
    fn theirs(&self, dark: bool) -> Option<&TerminalColors> {
        if dark { &self.dark } else { &self.light }.as_ref()
    }
}

/// How the app looks now, the settings and the user's terminal taken together.
#[derive(Debug, Clone, PartialEq)]
pub struct Look {
    /// Of the terminals.
    pub colors: TerminalColors,
    /// Of everything else, legible at this opacity.
    pub palette: Palette,
    pub opacity: f64,
    pub blur: u32,
    /// None for the system's monospaced one.
    pub font: Option<String>,
    pub font_size: f64,
}

/// The size of a font nobody chose, in points.
pub(crate) const FONT_SIZE: f64 = 13.0;

/// The theme that is chosen, and whether it is the user's own.
fn theme(
    options: &Options,
    themes: &Themes,
    terminal: &TerminalLook,
    dark: bool,
) -> (TerminalColors, bool) {
    let theme = match &options.colors {
        Colors::Terminal => terminal.theirs(dark).map(|theirs| (theirs.clone(), true)),
        Colors::Own => None,
        Colors::Family(name) => themes.colors(name, dark),
    };
    theme.unwrap_or_else(|| (own(dark), false))
}

/// The opacity of the user's terminal, where it counts: with a theme that is
/// light or dark as the terminal is.
pub(crate) fn their_opacity(
    options: &Options,
    themes: &Themes,
    terminal: &TerminalLook,
    dark: bool,
) -> Option<f64> {
    let ground = terminal.theirs(dark);
    let ground = ground.map_or_else(|| ghosttys_own().background, |colors| colors.background);
    let (theme, _) = theme(options, themes, terminal, dark);
    let is_alike = is_dark(ground) == is_dark(theme.background);
    terminal.opacity.filter(|_| is_alike)
}

/// The colours of the theme that is chosen, those of the terminals and the
/// opacity of the ground. The user's own colours stay as they are.
fn worn(
    options: &Options,
    themes: &Themes,
    terminal: &TerminalLook,
    dark: bool,
) -> (TerminalColors, TerminalColors, f64) {
    let (theme, is_theirs) = theme(options, themes, terminal, dark);
    let opacity = options.opacity;
    let opacity = opacity.or_else(|| their_opacity(options, themes, terminal, dark));
    let opacity = opacity.unwrap_or(1.0).clamp(0.0, 1.0);
    let colors = if is_theirs {
        theme.clone()
    } else {
        legible(theme.clone(), opacity)
    };
    (theme, colors, opacity)
}

/// Those of the terminals.
pub(crate) fn colors(
    options: &Options,
    themes: &Themes,
    terminal: &TerminalLook,
    dark: bool,
) -> TerminalColors {
    worn(options, themes, terminal, dark).1
}

pub(crate) fn look(
    options: &Options,
    themes: &Themes,
    terminal: &TerminalLook,
    dark: bool,
) -> Look {
    let (theme, colors, opacity) = worn(options, themes, terminal, dark);
    Look {
        palette: palette_over(&theme, opacity),
        colors,
        opacity,
        blur: options.blur.or(terminal.blur).unwrap_or(0),
        font: options.font.clone().or_else(|| terminal.font.clone()),
        font_size: options
            .font_size
            .or(terminal.font_size)
            .unwrap_or(FONT_SIZE),
    }
}

/// The theme's own two, or black and white where neither can be read.
fn on(ground: u32, background: u32, foreground: u32) -> u32 {
    let better = |a: u32, b: u32| {
        if contrast(a, ground) >= contrast(b, ground) {
            a
        } else {
            b
        }
    };
    match better(background, foreground) {
        color if contrast(color, ground) >= TEXT => color,
        _ => better(0, 0xFF_FFFF),
    }
}

/// Text on a terminal's selection.
pub fn on_selection(colors: &TerminalColors) -> Option<u32> {
    let selection = colors.selection?;
    let own = || on(selection, colors.background, colors.foreground);
    Some(colors.selection_text.unwrap_or_else(own))
}

/// The apps' colours beside a terminal of these.
pub fn palette(colors: &TerminalColors) -> Palette {
    palette_over(colors, 1.0)
}

/// The same where the ground lets through what is behind it: what is written
/// straight on it can be read over a white window and over a black one, as far
/// as any colour can.
pub fn palette_over(colors: &TerminalColors, opacity: f64) -> Palette {
    let TerminalColors {
        background,
        foreground,
        ..
    } = *colors;
    let dark = is_dark(background);
    let own = own(dark);
    let ansi = |index: usize| *colors.ansi.get(index).unwrap_or(&own.ansi[index]);

    // The grounds, in thousandths of the way to another colour, light and
    // dark. They are the same at any opacity.
    let toward = |to, light, dark_one| mix(background, to, if dark { dark_one } else { light });
    let solid = Grounds::seen_through(background, 1.0);
    let [red, green, blue, magenta] = [1, 2, 4, 5].map(|hue| solid.legible(ansi(hue), TEXT));
    let raised = toward(foreground, 0, 45);
    let card = toward(foreground, 25, 25);
    let code = toward(foreground, 45, 75);
    let fill = toward(foreground, 55, 90);
    let pressed = toward(foreground, 105, 150);
    let bubble = toward(blue, 100, 160);
    let accent_soft = toward(blue, 170, 240);
    let added_line = toward(green, 110, 160);
    let removed_line = toward(red, 110, 160);

    // Which text is drawn on which of them. Marks stand on the ground, in
    // panels and rows. Text of every colour does too, and can be selected.
    // The signs of a change stand on its lines, the numbers of the lines and
    // the text itself on both; an error can stand on a removed line's colour.
    // On a message of the user's there is ink alone.
    let marks = Grounds::seen_through(background, opacity)
        .with(&[background, raised, card, code, fill, pressed]);
    let texts = marks.with(&[accent_soft]);
    let lines = texts.with(&[added_line, removed_line]);

    let ink = lines.with(&[bubble]).legible(foreground, INK);
    // At least so many thousandths of the way to the ink.
    let quiet = |least: u32, grounds: Grounds, reads: f64| {
        (least..1000)
            .step_by(10)
            .map(|part| mix(background, ink, part))
            .find(|color| grounds.reads(*color) >= reads)
            .unwrap_or(ink)
    };
    let tertiary = quiet(520, lines, TEXT);
    // In the middle between the other two, where these are close.
    let middle = (lines.reads(tertiary) * lines.reads(ink).min(INK)).sqrt();
    let secondary = quiet(if dark { 780 } else { 750 }, lines, middle);

    let accent = texts.legible(blue, TEXT);
    let added = texts.with(&[added_line]).legible(green, TEXT);
    let danger = texts.with(&[removed_line]).legible(red, TEXT);
    let magenta = texts.legible(magenta, TEXT);
    let attention = marks.legible(ansi(11), MARK);
    // The list of keys has the names of the modes in these.
    let program = texts.legible(attention, TEXT);
    let on = |ground| on(ground, background, ink);
    Palette {
        dark,
        background,
        ink,
        secondary,
        tertiary,
        raised,
        card,
        bubble,
        code,
        fill,
        pressed,
        line: toward(foreground, 110, 120),
        accent,
        on_accent: on(accent),
        accent_soft,
        attention,
        danger,
        added,
        added_line,
        removed: danger,
        removed_line,
        magenta,
        mode_normal: accent,
        mode_insert: added,
        mode_visual: magenta,
        mode_program: program,
        on_mode_normal: on(accent),
        on_mode_insert: on(added),
        on_mode_visual: on(magenta),
        on_mode_program: on(program),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::themes;

    #[test]
    fn our_own_theme_gives_the_table_of_the_design() {
        let light = Palette {
            dark: false,
            background: 0xFFFFFF,
            ink: 0x0F1115,
            secondary: 0x4B4D50,
            tertiary: 0x656769,
            raised: 0xFFFFFF,
            card: 0xF9F9F9,
            code: 0xF4F4F4,
            fill: 0xF2F2F2,
            pressed: 0xE6E6E6,
            line: 0xE5E5E5,
            bubble: 0xECF1FC,
            accent: 0x3663C3,
            on_accent: 0xFFFFFF,
            accent_soft: 0xDEE7F9,
            attention: 0xB26205,
            danger: 0xC82323,
            removed: 0xC82323,
            added: 0x147739,
            added_line: 0xE5F1EA,
            removed_line: 0xFBE7E7,
            magenta: 0x9333C7,
            mode_normal: 0x3663C3,
            mode_insert: 0x147739,
            mode_visual: 0x9333C7,
            mode_program: 0x9B5504,
            on_mode_normal: 0xFFFFFF,
            on_mode_insert: 0xFFFFFF,
            on_mode_visual: 0xFFFFFF,
            on_mode_program: 0xFFFFFF,
        };
        let dark = Palette {
            dark: true,
            background: 0x151517,
            ink: 0xF5F7FA,
            secondary: 0xC4C5C8,
            tertiary: 0xA2A3A6,
            raised: 0x1F1F21,
            card: 0x1B1B1D,
            code: 0x262628,
            fill: 0x29292B,
            pressed: 0x373739,
            line: 0x303032,
            bubble: 0x252D3C,
            accent: 0x7AAAFF,
            on_accent: 0x151517,
            accent_soft: 0x2D394F,
            attention: 0xF7AD31,
            danger: 0xF57E7E,
            removed: 0xF57E7E,
            added: 0x4ED17E,
            added_line: 0x1E3327,
            removed_line: 0x382022,
            magenta: 0xC99BF5,
            mode_normal: 0x7AAAFF,
            mode_insert: 0x4ED17E,
            mode_visual: 0xC99BF5,
            mode_program: 0xF7AD31,
            on_mode_normal: 0x151517,
            on_mode_insert: 0x151517,
            on_mode_visual: 0x151517,
            on_mode_program: 0x151517,
        };
        assert_eq!(palette(&own(false)), light);
        assert_eq!(palette(&own(true)), dark);
    }

    /// The own theme and all families, light and dark, on grounds that let
    /// more and less through.
    fn all_looks() -> Vec<(String, f64, Look)> {
        let families = themes::ALL
            .iter()
            .map(|family| Colors::Family(family.name.into()));
        let mut all = Vec::new();
        for colors in std::iter::once(Colors::Own).chain(families) {
            for dark in [false, true] {
                for opacity in [1.0, 0.85, 0.7] {
                    let options = Options {
                        colors: colors.clone(),
                        opacity: Some(opacity),
                        ..Options::default()
                    };
                    let look = look(&options, &Themes::default(), &TerminalLook::default(), dark);
                    let name = format!("{colors:?}, dark {dark}, at {opacity}");
                    all.push((name, opacity, look));
                }
            }
        }
        all
    }

    /// The ground over a black window and over a white one.
    fn seen_through(background: u32, opacity: f64) -> [u32; 2] {
        let through = ((1.0 - opacity) * 1000.0).round() as u32;
        [0, 0xFF_FFFF].map(|behind| mix(background, behind, through))
    }

    fn least(color: u32, grounds: &[u32]) -> f64 {
        grounds
            .iter()
            .map(|ground| contrast(color, *ground))
            .fold(f64::INFINITY, f64::min)
    }

    /// What of `palette` cannot be read where it is drawn, as far as any
    /// colour could be.
    fn unreadable(palette: &Palette, opacity: f64) -> Vec<String> {
        let p = palette;
        let mut everywhere = seen_through(p.background, opacity).to_vec();
        everywhere.extend([p.background, p.raised, p.card, p.code, p.fill, p.pressed]);
        let marked = everywhere.clone();
        everywhere.push(p.accent_soft);
        let mut wrong = Vec::new();
        for (name, color, enough, others) in [
            (
                "ink",
                p.ink,
                7.0,
                &[p.bubble, p.added_line, p.removed_line][..],
            ),
            ("secondary", p.secondary, 4.5, &[]),
            ("tertiary", p.tertiary, 4.5, &[p.added_line, p.removed_line]),
            ("accent", p.accent, 4.5, &[]),
            ("danger", p.danger, 4.5, &[p.removed_line]),
            ("added", p.added, 4.5, &[p.added_line]),
            ("removed", p.removed, 4.5, &[p.removed_line]),
            ("magenta", p.magenta, 4.5, &[]),
            ("mode_normal", p.mode_normal, 4.5, &[]),
            ("mode_insert", p.mode_insert, 4.5, &[]),
            ("mode_visual", p.mode_visual, 4.5, &[]),
            ("mode_program", p.mode_program, 4.5, &[]),
        ] {
            let grounds = [&everywhere[..], others].concat();
            let most = least(0, &grounds).max(least(0xFF_FFFF, &grounds));
            let reads = least(color, &grounds);
            if reads < most.min(enough) {
                wrong.push(format!("{name} {color:06x} {reads:.2}"));
            }
        }
        let most = least(0, &marked).max(least(0xFF_FFFF, &marked));
        let reads = least(p.attention, &marked);
        if reads < 3.0_f64.min(most) {
            wrong.push(format!("attention {:06x} {reads:.2}", p.attention));
        }
        for (name, ground, text) in [
            ("on_accent", p.accent, p.on_accent),
            ("on_accent on danger", p.danger, p.on_accent),
            ("on_mode_normal", p.mode_normal, p.on_mode_normal),
            ("on_mode_insert", p.mode_insert, p.on_mode_insert),
            ("on_mode_visual", p.mode_visual, p.on_mode_visual),
            ("on_mode_program", p.mode_program, p.on_mode_program),
        ] {
            let reads = contrast(ground, text);
            if reads < 4.5 {
                wrong.push(format!("{name} {text:06x} {reads:.2}"));
            }
        }
        wrong
    }

    #[test]
    fn every_text_can_be_read_on_every_ground_it_is_drawn_on() {
        let mut wrong = Vec::new();
        for (name, opacity, look) in all_looks() {
            let these = unreadable(&look.palette, opacity);
            if !these.is_empty() {
                wrong.push(format!("{name}: {}", these.join(", ")));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn the_levels_of_text_stay_apart() {
        for (name, opacity, look) in all_looks() {
            let p = look.palette;
            let mut grounds = seen_through(p.background, opacity).to_vec();
            grounds.extend([p.background, p.pressed, p.accent_soft]);
            let [ink, secondary, tertiary] =
                [p.ink, p.secondary, p.tertiary].map(|color| least(color, &grounds));
            // Where nothing reads better, there is no room between them.
            if ink >= 7.0 {
                assert!(ink >= secondary * 1.1, "{name}: {ink} {secondary}");
                assert!(
                    secondary >= tertiary * 1.1,
                    "{name}: {secondary} {tertiary}"
                );
            }
        }
    }

    #[test]
    fn text_can_be_read_beside_any_theme() {
        for background in [0x1A1B26, 0xFDF6E3, 0x808080, 0x000000, 0xFFFF00, 0x7A7A7A] {
            for foreground in [0xC0CAF5, 0x657B83, 0x777777, 0x000000] {
                let palette = palette(&TerminalColors {
                    background,
                    foreground,
                    ansi: vec![background; 16],
                    cursor: None,
                    cursor_text: None,
                    selection: None,
                    selection_text: None,
                });
                let mut wrong = unreadable(&palette, 1.0);
                // Only a theme of one's own can be so grey that the ground
                // itself reads on nothing.
                wrong.retain(|one| !one.starts_with("on_accent on danger"));
                assert!(
                    wrong.is_empty(),
                    "{background:06x} {foreground:06x}: {wrong:?}"
                );
            }
        }
    }

    #[test]
    fn a_terminals_hues_can_be_read_on_its_ground() {
        let mut wrong = Vec::new();
        for (name, opacity, look) in all_looks() {
            let TerminalColors {
                background,
                foreground,
                ansi,
                selection,
                ..
            } = look.colors;
            let grounds = seen_through(background, opacity);
            let most = least(0, &grounds).max(least(0xFF_FFFF, &grounds));
            let hues = (1..=6).chain(9..=14).map(|index| (index, 4.5));
            for (index, enough) in hues.chain([(8, 3.0)]) {
                let reads = least(ansi[index], &grounds);
                if reads < most.min(enough) {
                    wrong.push(format!("{name}: {index} {:06x} {reads:.2}", ansi[index]));
                }
            }
            let reads = least(foreground, &grounds);
            if reads < most.min(4.5) {
                wrong.push(format!("{name}: foreground {foreground:06x} {reads:.2}"));
            }
            let selection = selection.unwrap();
            let reads = contrast(foreground, selection);
            if reads < 4.5 {
                wrong.push(format!("{name}: foreground when selected {reads:.2}"));
            }
            let shows = contrast(selection, background);
            // That of Everforest differs from its ground in hue alone.
            if shows < 1.1 && !name.contains("Everforest") {
                wrong.push(format!("{name}: selection {selection:06x} {shows:.2}"));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn the_users_own_terminal_colours_stay_as_they_are() {
        let theirs = TerminalColors {
            background: 0xFFFFFF,
            foreground: 0x999999,
            ansi: vec![0xEEEEEE; 16],
            cursor: None,
            cursor_text: None,
            selection: Some(0x999999),
            selection_text: None,
        };
        let terminal = TerminalLook {
            light: Some(theirs.clone()),
            opacity: Some(0.7),
            ..TerminalLook::default()
        };
        let look = look(&Options::default(), &Themes::default(), &terminal, false);
        assert_eq!((look.colors, look.opacity), (theirs, 0.7));
        assert_eq!(unreadable(&look.palette, 0.7), [""; 0]);
    }

    #[test]
    fn the_terminals_opacity_belongs_to_its_look() {
        let dark = ghostty("background = 1a1b26", |_| None, false);
        let terminal = TerminalLook {
            light: dark.clone(),
            dark,
            opacity: Some(0.7),
            ..TerminalLook::default()
        };
        // Ghostty without a theme is dark, whatever the desktop is.
        let plain = TerminalLook {
            opacity: Some(0.7),
            ..TerminalLook::default()
        };
        let opacity = |colors: Colors, opacity, terminal: &TerminalLook, dark| {
            let options = Options {
                colors,
                opacity,
                ..Options::default()
            };
            look(&options, &Themes::default(), terminal, dark).opacity
        };
        for dark in [false, true] {
            assert_eq!(opacity(Colors::Terminal, None, &terminal, dark), 0.7);
            for terminal in [&terminal, &plain] {
                let expected = if dark { 0.7 } else { 1.0 };
                assert_eq!(opacity(Colors::Own, None, terminal, dark), expected);
                let github = Colors::Family("GitHub".into());
                assert_eq!(opacity(github, None, terminal, dark), expected);
                // It has only a dark one.
                let nord = Colors::Family("Nord".into());
                assert_eq!(opacity(nord, None, terminal, dark), 0.7);
                assert_eq!(opacity(Colors::Own, Some(0.8), terminal, dark), 0.8);
            }
        }
    }

    #[test]
    fn a_ghostty_configuration_counts_over_its_theme() {
        let theme = |name: &str| {
            let background = match name {
                "Tokyo Night" => "1a1b26",
                "Day" => "e1e2e7",
                _ => return None,
            };
            Some(format!(
                "palette = 4=#7aa2f7\nbackground = #{background}\nforeground = #c0caf5\n"
            ))
        };
        let config = "# mine\nforeground = #abc\ntheme = light:Day,dark:Tokyo Night\npalette = 1=ff0000\ncursor-color = cell-foreground\n";
        let dark = ghostty(config, theme, true).unwrap();
        assert_eq!(dark.background, 0x1A1B26);
        assert_eq!(dark.foreground, 0xAABBCC);
        assert_eq!((dark.ansi[1], dark.ansi[4]), (0xFF0000, 0x7AA2F7));
        assert_eq!(ghostty(config, theme, false).unwrap().background, 0xE1E2E7);
        assert_eq!(ghostty("font-size = 14\ntheme = Lost\n", theme, true), None);
        assert_eq!(
            ghostty("theme = \"Tokyo Night\"", theme, false).map(|colors| colors.background),
            Some(0x1A1B26)
        );
    }
}
