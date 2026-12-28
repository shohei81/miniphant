//! foot: `foot.ini`, with the files it includes where they are named.

use super::text::{color, sections, switch};
use super::{Colors, Files, Import, Places, Source, World, one_sided, two_sided};
use crate::TerminalColors;
use crate::config::Cursor;

pub fn find(places: &Places, world: &dyn World) -> Option<Import> {
    let path = format!("{}/foot/foot.ini", places.config);
    let mut all = Vec::new();
    collect(&path, places, &mut Files::new(world), &mut all)?;
    let mut import = Import::new(Source::Foot, &path);
    // Those without a word for which are the dark ones.
    let (mut light, mut dark) = (Colors::default(), Colors::default());
    let mut wears_light = false;
    for (section, name, value) in &all {
        let value = value.as_str();
        match (section.as_str(), name.as_str()) {
            ("" | "main", "font") => {
                let mut parts = value.split(',').next().unwrap_or("").split(':');
                let name = parts.next().unwrap_or("").trim();
                import.font = Some(name.into()).filter(|_| name != "monospace");
                let size = parts.find_map(|part| part.trim().strip_prefix("size="));
                import.font_size = size.and_then(|size| size.parse().ok());
            }
            ("" | "main", "initial-color-theme") => wears_light = matches!(value, "light" | "2"),
            ("scrollback", "lines") => import.scrollback = value.parse().ok(),
            ("cursor", "style") => {
                import.cursor = match value {
                    "block" => Some(Cursor::Block),
                    "beam" => Some(Cursor::Bar),
                    "underline" => Some(Cursor::Underline),
                    _ => None,
                };
            }
            ("cursor", "blink") => import.cursor_blink = switch(value),
            // Its place in older versions.
            ("cursor", "color") => cursor(&mut dark, value),
            ("colors" | "colors-dark", "alpha") => import.opacity = value.parse().ok(),
            ("colors" | "colors-dark", name) if set(&mut dark, name, value) => {}
            ("colors-light" | "colors2", name) if set(&mut light, name, value) => {}
            ("", name) => import.stays(name),
            (section, name) => import.stays(&format!("{section}.{name}")),
        }
    }
    let own = defaults();
    import.theme = match (light.any(), dark.any()) {
        (false, false) => None,
        (true, false) if wears_light => Some(one_sided("", light.over(&own))),
        (false, true) => Some(one_sided("", dark.over(&own))),
        _ => Some(two_sided("", light.over(&own), dark.over(&own))),
    };
    Some(import)
}

fn collect(
    path: &str,
    places: &Places,
    files: &mut Files,
    all: &mut Vec<(String, String, String)>,
) -> Option<()> {
    let text = files.text(path)?;
    for (section, name, value) in sections(&text) {
        if name == "include" && matches!(section, "" | "main") {
            let _ = collect(&places.path(value, path), places, files, all);
        } else {
            all.push((section.into(), name.into(), value.into()));
        }
    }
    Some(())
}

/// The character's colour, then the cursor's.
fn cursor(colors: &mut Colors, value: &str) {
    let mut both = value.split_whitespace().map(color);
    (colors.cursor_text, colors.cursor) = (both.next().flatten(), both.next().flatten());
}

fn set(colors: &mut Colors, name: &str, value: &str) -> bool {
    let index = |name: &str, first: usize| {
        let index = name.parse::<usize>().ok().filter(|index| *index < 8)?;
        Some(first + index)
    };
    let slot = match name {
        "background" => &mut colors.background,
        "foreground" => &mut colors.foreground,
        "selection-background" => &mut colors.selection,
        "selection-foreground" => &mut colors.selection_text,
        "cursor" => {
            cursor(colors, value);
            return true;
        }
        name => {
            let normal = name.strip_prefix("regular").and_then(|name| index(name, 0));
            let bright = name.strip_prefix("bright").and_then(|name| index(name, 8));
            match normal.or(bright) {
                Some(index) => &mut colors.ansi[index],
                None => return false,
            }
        }
    };
    *slot = color(value);
    true
}

/// What foot shows without a theme.
fn defaults() -> TerminalColors {
    TerminalColors {
        background: 0x242424,
        foreground: 0xFFFFFF,
        ansi: vec![
            0x242424, 0xF62B5A, 0x47B413, 0xE3C401, 0x24ACD4, 0xF2AFFD, 0x13C299, 0xE6E6E6,
            0x616161, 0xFF4D51, 0x35D450, 0xE9E836, 0x5DC5F8, 0xFEABF2, 0x24DFC4, 0xFFFFFF,
        ],
        cursor: None,
        cursor_text: None,
        selection: None,
        selection_text: None,
    }
}
