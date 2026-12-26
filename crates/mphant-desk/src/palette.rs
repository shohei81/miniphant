//! The colours of the apps, made from those of the terminal, so that panels
//! and terminals are one. Every colour is `0xRRGGBB`.

use crate::config::{Colors, Options};
use crate::themes;

/// A terminal's theme.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalColors {
    pub background: u32,
    pub foreground: u32,
    /// Sixteen: the normal ones, then the bright ones.
    pub ansi: Vec<u32>,
    pub cursor: Option<u32>,
    pub selection: Option<u32>,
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
            0x828385, 0xB91C1C, 0x166534, 0xD97706, 0x2A56B8, 0x7426A0, 0x155E75, 0x81858C,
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
        selection: Some(selection),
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
        selection: None,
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

/// `#1a2b3c`, `1a2b3c` or `#abc`.
fn color(text: &str) -> Option<u32> {
    let digits = text.strip_prefix('#').unwrap_or(text);
    if !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let color = u32::from_str_radix(digits, 16).ok()?;
    match digits.len() {
        6 => Some(color),
        3 => Some([8, 4, 0].iter().fold(0, |all, shift| {
            (all << 8) | (((color >> shift) & 0xF) * 0x11)
        })),
        _ => None,
    }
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

fn luminance(color: u32) -> f64 {
    let [r, g, b] = channels(color).map(|channel| {
        let channel = f64::from(channel) / 255.0;
        if channel <= 0.040_45 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// From 1 for the same to 21 for black on white.
fn contrast(a: u32, b: u32) -> f64 {
    let (a, b) = (luminance(a) + 0.05, luminance(b) + 0.05);
    a.max(b) / a.min(b)
}

/// Moves a colour towards the foreground, then on to black or white, until
/// it can be read.
fn readable(color: u32, background: u32, foreground: u32, least: f64) -> u32 {
    let end = if contrast(0, background) > contrast(0xFF_FFFF, background) {
        0
    } else {
        0xFF_FFFF
    };
    let mut from = color;
    for to in [foreground, end] {
        for step in 0..=50 {
            let mixed = mix(from, to, step * 20);
            if contrast(mixed, background) >= least {
                return mixed;
            }
        }
        from = to;
    }
    end
}

/// How the user's terminal looks, as far as its configuration says.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TerminalLook {
    /// For a light and a dark desktop.
    pub light: Option<TerminalColors>,
    pub dark: Option<TerminalColors>,
    /// Of its ground, up to 1.
    pub opacity: Option<f64>,
    /// As Ghostty counts it.
    pub blur: Option<u32>,
    /// The family.
    pub font: Option<String>,
    /// In points.
    pub font_size: Option<f64>,
}

impl TerminalLook {
    /// Its colours, or the app's own.
    pub(crate) fn colors(&self, dark: bool) -> TerminalColors {
        let theirs = if dark { &self.dark } else { &self.light };
        theirs.clone().unwrap_or_else(|| own(dark))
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

pub(crate) fn look(options: &Options, terminal: &TerminalLook, dark: bool) -> Look {
    let colors = match &options.colors {
        Colors::Terminal => terminal.colors(dark),
        Colors::Own => own(dark),
        Colors::Family(name) => {
            themes::find(name).map_or_else(|| own(dark), |family| family.colors(dark))
        }
    };
    let opacity = options.opacity.or(terminal.opacity).unwrap_or(1.0);
    let opacity = opacity.clamp(0.0, 1.0);
    Look {
        palette: palette_over(&colors, opacity),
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

/// The colours beside a terminal whose ground lets through what is behind it:
/// what is written straight on it can be read over a white window and over a
/// black one, as far as any colour can.
pub fn palette_over(colors: &TerminalColors, opacity: f64) -> Palette {
    let palette = palette(colors);
    if opacity >= 1.0 {
        return palette;
    }
    let through = ((1.0 - opacity.max(0.0)) * 1000.0).round() as u32;
    let grounds = [0xFF_FFFF, 0].map(|behind| mix(palette.background, behind, through));
    let text = |color, least| legible(color, grounds, least);
    let accent = text(palette.accent, 4.5);
    Palette {
        ink: text(palette.ink, 7.0),
        secondary: text(palette.secondary, 4.5),
        tertiary: text(palette.tertiary, 3.0),
        accent,
        on_accent: on(accent, palette.background, colors.foreground),
        attention: text(palette.attention, 3.0),
        danger: text(palette.danger, 4.5),
        added: text(palette.added, 4.5),
        removed: text(palette.removed, 4.5),
        magenta: text(palette.magenta, 4.5),
        ..palette
    }
}

/// The lesser contrast with either of them.
fn worst(color: u32, grounds: [u32; 2]) -> f64 {
    let [a, b] = grounds.map(|ground| contrast(color, ground));
    a.min(b)
}

/// The nearest colour of the same hue, lighter or darker, that can be read on
/// both grounds; white or black when none can.
fn legible(color: u32, grounds: [u32; 2], least: f64) -> u32 {
    let end = if worst(0, grounds) > worst(0xFF_FFFF, grounds) {
        0
    } else {
        0xFF_FFFF
    };
    (0..=50)
        .map(|step| mix(color, end, step * 20))
        .find(|mixed| worst(*mixed, grounds) >= least)
        .unwrap_or(end)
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
        color if contrast(color, ground) >= 4.5 => color,
        _ => better(0, 0xFF_FFFF),
    }
}

/// The apps' colours beside a terminal of these.
pub fn palette(colors: &TerminalColors) -> Palette {
    let TerminalColors {
        background,
        foreground,
        ..
    } = *colors;
    let dark = contrast(0xFF_FFFF, background) > contrast(0, background);
    let own = own(dark);
    let ansi = |index: usize| *colors.ansi.get(index).unwrap_or(&own.ansi[index]);
    let text = |color, least| readable(color, background, foreground, least);
    // In thousandths, light and dark.
    let toward = |to, light, dark_one| mix(background, to, if dark { dark_one } else { light });

    let ink = text(foreground, 4.5);
    let quiet = |light, dark, least| text(toward(foreground, light, dark), least);
    let accent = text(ansi(4), 4.5);
    let danger = text(ansi(1), 4.5);
    let added = text(ansi(2), 4.5);
    let magenta = text(ansi(5), 4.5);
    let attention = ansi(11);
    let on = |ground| on(ground, background, foreground);
    Palette {
        dark,
        background,
        ink,
        secondary: quiet(650, 720, 4.5),
        tertiary: quiet(520, 520, 3.0),
        raised: toward(foreground, 0, 45),
        card: toward(foreground, 25, 25),
        bubble: toward(accent, 100, 160),
        code: toward(foreground, 45, 75),
        fill: toward(foreground, 55, 90),
        pressed: toward(foreground, 105, 150),
        line: toward(foreground, 110, 120),
        accent,
        on_accent: on(accent),
        accent_soft: toward(accent, 170, 240),
        attention,
        danger,
        added,
        added_line: toward(added, 110, 160),
        removed: danger,
        removed_line: toward(danger, 110, 160),
        magenta,
        mode_normal: accent,
        mode_insert: added,
        mode_visual: magenta,
        mode_program: attention,
        on_mode_normal: on(accent),
        on_mode_insert: on(added),
        on_mode_visual: on(magenta),
        on_mode_program: on(attention),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_own_theme_gives_the_table_of_the_design() {
        let light = Palette {
            dark: false,
            background: 0xFFFFFF,
            ink: 0x0F1115,
            secondary: 0x636467,
            tertiary: 0x828385,
            raised: 0xFFFFFF,
            card: 0xF9F9F9,
            code: 0xF4F4F4,
            fill: 0xF2F2F2,
            pressed: 0xE6E6E6,
            line: 0xE5E5E5,
            bubble: 0xECF1FC,
            accent: 0x3D70DE,
            on_accent: 0xFFFFFF,
            accent_soft: 0xDEE7F9,
            attention: 0xD97706,
            danger: 0xDC2626,
            removed: 0xDC2626,
            added: 0x15803D,
            added_line: 0xE5F1EA,
            removed_line: 0xFBE7E7,
            magenta: 0x9333C7,
            mode_normal: 0x3D70DE,
            mode_insert: 0x15803D,
            mode_visual: 0x9333C7,
            mode_program: 0xD97706,
            on_mode_normal: 0xFFFFFF,
            on_mode_insert: 0xFFFFFF,
            on_mode_visual: 0xFFFFFF,
            on_mode_program: 0x0F1115,
        };
        let dark = Palette {
            dark: true,
            background: 0x151517,
            ink: 0xF5F7FA,
            secondary: 0xB6B8BA,
            tertiary: 0x898B8D,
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
            danger: 0xF25A5A,
            removed: 0xF25A5A,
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

    #[test]
    fn text_can_be_read_beside_any_theme() {
        for background in [0x1A1B26, 0xFDF6E3, 0x808080, 0x000000, 0xFFFF00, 0x7A7A7A] {
            for foreground in [0xC0CAF5, 0x657B83, 0x777777, 0x000000] {
                let palette = palette(&TerminalColors {
                    background,
                    foreground,
                    ansi: vec![background; 16],
                    cursor: None,
                    selection: None,
                });
                for color in [
                    palette.ink,
                    palette.secondary,
                    palette.accent,
                    palette.danger,
                    palette.added,
                ] {
                    let reads = contrast(color, background);
                    assert!(reads >= 4.5, "{color:06x} on {background:06x}: {reads}");
                }
                assert!(contrast(palette.tertiary, background) >= 3.0);
                for (ground, text) in [
                    (palette.accent, palette.on_accent),
                    (palette.mode_normal, palette.on_mode_normal),
                    (palette.mode_insert, palette.on_mode_insert),
                    (palette.mode_visual, palette.on_mode_visual),
                    (palette.mode_program, palette.on_mode_program),
                ] {
                    assert!(contrast(ground, text) >= 4.5, "{text:06x} on {ground:06x}");
                }
            }
        }
    }

    #[test]
    fn text_on_a_see_through_ground_can_be_read_whatever_is_behind_it() {
        let own = [true, false].map(|dark| (format!("own {dark}"), own(dark)));
        let shipped = themes::ALL.iter().flat_map(|family| {
            [true, false].map(|dark| (format!("{} {dark}", family.name), family.colors(dark)))
        });
        for (name, colors) in own.into_iter().chain(shipped) {
            assert_eq!(palette_over(&colors, 1.0), palette(&colors));
            for opacity in [0.5, 0.7, 0.85] {
                let palette = palette_over(&colors, opacity);
                let through = ((1.0 - opacity) * 1000.0_f64).round() as u32;
                let grounds = [0, 0xFF_FFFF].map(|behind| mix(colors.background, behind, through));
                let most = worst(0, grounds).max(worst(0xFF_FFFF, grounds));
                let texts: [(u32, f64); 8] = [
                    (palette.ink, 7.0),
                    (palette.secondary, 4.5),
                    (palette.tertiary, 3.0),
                    (palette.accent, 4.5),
                    (palette.attention, 3.0),
                    (palette.danger, 4.5),
                    (palette.added, 4.5),
                    (palette.magenta, 4.5),
                ];
                for (color, least) in texts {
                    let reads = worst(color, grounds);
                    assert!(
                        reads >= least.min(most),
                        "{name} at {opacity}: {color:06x} reads {reads}, of {most} at most"
                    );
                }
                assert!(contrast(palette.accent, palette.on_accent) >= 4.5);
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
