//! Konsole: the profile `konsolerc` starts with, over the one it comes from, and
//! its scheme of colours.

use super::text::{bytes, sections, switch};
use super::{Colors, Files, Import, Places, Source, World, one_sided};
use crate::config::{Cursor, MOST_LINES};

/// How many profiles one can come from.
const DEEPEST: usize = 8;

pub fn find(places: &Places, world: &dyn World) -> Option<Import> {
    let mut files = Files::new(world);
    let settings = files.text(&format!("{}/konsolerc", places.config))?;
    let mut settings = sections(&settings);
    let (_, _, first) = settings
        .find(|(section, name, _)| (*section, *name) == ("Desktop Entry", "DefaultProfile"))?;
    let shared = places.shared.iter();
    let folders: Vec<String> = std::iter::once(&places.data)
        .chain(shared)
        .map(|folder| format!("{folder}/konsole"))
        .collect();
    let mut look_for = |name: &str| {
        if name.starts_with('/') {
            return Some((name.to_string(), files.text(name)?));
        }
        let mut paths = folders.iter().map(|folder| format!("{folder}/{name}"));
        paths.find_map(|path| files.text(&path).map(|text| (path, text)))
    };

    // The nearest first: what it says counts over those it comes from.
    let (from, text) = look_for(first)?;
    let mut profiles = vec![text];
    while profiles.len() < DEEPEST {
        let parent = value(&profiles[profiles.len() - 1..], "General", "Parent");
        let parent = parent.filter(|parent| !parent.starts_with("FALLBACK"));
        let parent = parent.map(|parent| match parent.ends_with(".profile") {
            true => parent.to_string(),
            false => format!("{parent}.profile"),
        });
        match parent.and_then(|parent| look_for(&parent)) {
            Some((_, text)) => profiles.push(text),
            None => break,
        }
    }
    let of = |section: &str, name: &str| value(&profiles, section, name);
    let mut import = Import::new(Source::Konsole, &from);
    // As Qt writes a font: its family, its size, and much more.
    let mut font = of("Appearance", "Font")
        .into_iter()
        .flat_map(|font| font.split(','));
    import.font = font.next().map(Into::into);
    import.font_size = font.next().and_then(|size| size.parse().ok());
    import.cursor = of("Cursor Options", "CursorShape").and_then(|shape| {
        Some(match shape {
            "0" => Cursor::Block,
            "1" => Cursor::Bar,
            "2" => Cursor::Underline,
            _ => return None,
        })
    });
    import.cursor_blink = of("Terminal Features", "BlinkingCursorEnabled").and_then(switch);
    let lines = of("Scrolling", "HistorySize").and_then(|lines| lines.parse().ok());
    import.scrollback = match of("Scrolling", "HistoryMode") {
        Some("0") => Some(0),
        Some("2") => Some(MOST_LINES),
        _ => lines,
    };
    if of("Appearance", "LineSpacing").is_some_and(|space| space != "0") {
        import.stays("LineSpacing");
    }

    let scheme = of("Appearance", "ColorScheme")
        .unwrap_or("Breeze")
        .to_string();
    let Some((_, text)) = look_for(&format!("{scheme}.colorscheme")) else {
        import.stays(&format!("ColorScheme “{scheme}”"));
        return Some(import);
    };
    let scheme_text = [text];
    let one = |section: &str| {
        value(&scheme_text, section, "Color").and_then(|color| {
            bytes(color, ',').map(|parts| parts.iter().fold(0, |all, part| (all << 8) | part))
        })
    };
    let mut colors = Colors {
        background: one("Background"),
        foreground: one("Foreground"),
        ..Colors::default()
    };
    for index in 0..8 {
        colors.ansi[index] = one(&format!("Color{index}"));
        colors.ansi[index + 8] = one(&format!("Color{index}Intense"));
    }
    if of("Cursor Options", "UseCustomCursorColor").and_then(switch) == Some(true) {
        let one = |name| {
            let parts = bytes(of("Cursor Options", name)?, ',')?;
            Some(parts.iter().fold(0, |all, part| (all << 8) | part))
        };
        colors.cursor = one("CustomCursorColor");
        colors.cursor_text = one("CustomCursorTextColor");
    }
    let title = value(&scheme_text, "General", "Description").unwrap_or(&scheme);
    import.theme = colors.theme().map(|colors| one_sided(title, colors));
    let general = |name| value(&scheme_text, "General", name);
    import.opacity = general("Opacity").and_then(|opacity| opacity.parse().ok());
    let blur = general("Blur").and_then(switch);
    import.blur = blur.map(|on| if on { 20 } else { 0 });
    Some(import)
}

/// The first of these files that has it says it.
fn value<'a>(files: &'a [String], section: &str, name: &str) -> Option<&'a str> {
    files.iter().find_map(|text| {
        let mut all = sections(text);
        let found = all.find(|(at, key, _)| (*at, *key) == (section, name));
        found.map(|(_, _, value)| value)
    })
}
