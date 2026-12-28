//! Alacritty: `alacritty.toml`, over the files it imports.

use toml::{Table, Value};

use super::text::color;
use super::{Colors, Files, Import, Places, Source, World, one_sided, stem};
use crate::TerminalColors;
use crate::config::{Cursor, OptionAsAlt};

/// As deep as Alacritty itself goes.
const DEEPEST: usize = 5;

pub fn find(places: &Places, world: &dyn World) -> Option<Import> {
    let (config, home) = (&places.config, &places.home);
    let paths = [
        format!("{config}/alacritty/alacritty.toml"),
        format!("{config}/alacritty.toml"),
        format!("{home}/.alacritty.toml"),
    ];
    // The first there is counts alone.
    paths.iter().find_map(|path| read(path, places, world))
}

/// A theme or a configuration the user chose.
pub fn file(path: &str, places: &Places, world: &dyn World) -> Option<Import> {
    let import = read(path, places, world)?;
    (import.theme.is_some() || import.font.is_some()).then_some(import)
}

fn read(path: &str, places: &Places, world: &dyn World) -> Option<Import> {
    let mut named = String::new();
    let table = load(path, places, &mut Files::new(world), &mut named, 0)?;
    let mut import = Import::new(Source::Alacritty, path);
    let at = |path: &str| {
        let mut parts = path.split('.');
        let first = table.get(parts.next()?)?;
        parts.try_fold(first, |value, part| value.get(part))
    };
    let number = |value: &Value| value.as_float().or(value.as_integer().map(|n| n as f64));
    let text = |path: &str| at(path).and_then(Value::as_str);
    import.font = text("font.normal.family").map(Into::into);
    import.font_size = at("font.size").and_then(number);
    import.opacity = at("window.opacity").and_then(number);
    let blur = at("window.blur").and_then(Value::as_bool);
    import.blur = blur.map(|on| if on { 20 } else { 0 });
    import.option_as_alt = text("window.option_as_alt").and_then(|which| {
        Some(match which {
            "OnlyLeft" => OptionAsAlt::Left,
            "OnlyRight" => OptionAsAlt::Right,
            "Both" => OptionAsAlt::Both,
            "None" => OptionAsAlt::Off,
            _ => return None,
        })
    });
    import.cursor = text("cursor.style")
        .or(text("cursor.style.shape"))
        .and_then(|shape| {
            Some(match shape {
                "Block" => Cursor::Block,
                "Beam" => Cursor::Bar,
                "Underline" => Cursor::Underline,
                _ => return None,
            })
        });
    import.cursor_blink = text("cursor.style.blinking").and_then(|when| match when {
        "On" | "Always" => Some(true),
        "Off" | "Never" => Some(false),
        _ => None,
    });
    let lines = at("scrolling.history").and_then(Value::as_integer);
    import.scrollback = lines.and_then(|lines| lines.try_into().ok());

    let one = |path: &str| text(path).and_then(color);
    let mut colors = Colors {
        background: one("colors.primary.background"),
        foreground: one("colors.primary.foreground"),
        // Also `CellForeground`, which is no colour.
        cursor: one("colors.cursor.cursor"),
        cursor_text: one("colors.cursor.text"),
        selection: one("colors.selection.background"),
        selection_text: one("colors.selection.text"),
        ..Colors::default()
    };
    const NAMES: [&str; 8] = [
        "black", "red", "green", "yellow", "blue", "magenta", "cyan", "white",
    ];
    for (index, slot) in colors.ansi.iter_mut().enumerate() {
        let shade = if index < 8 { "normal" } else { "bright" };
        *slot = one(&format!("colors.{shade}.{}", NAMES[index % 8]));
    }
    import.theme = colors
        .any()
        .then(|| one_sided(&named, colors.over(&defaults())));

    const BROUGHT: [&str; 14] = [
        "import",
        "general.import",
        "general.live_config_reload",
        "font.normal",
        "font.size",
        "window.opacity",
        "window.blur",
        "window.option_as_alt",
        "cursor.style",
        "scrolling.history",
        "colors.primary",
        "colors.cursor",
        "colors.selection",
        "colors.normal",
    ];
    for (section, value) in &table {
        let names = value
            .as_table()
            .map(|table| table.keys().map(String::as_str));
        let names: Vec<String> = match names {
            Some(names) => names.map(|name| format!("{section}.{name}")).collect(),
            None => vec![section.clone()],
        };
        for name in names {
            if !BROUGHT.contains(&name.as_str()) && name != "colors.bright" {
                import.stays(&name);
            }
        }
    }
    Some(import)
}

/// A file with those it imports below it. `named` is the last that has colours.
fn load(
    path: &str,
    places: &Places,
    files: &mut Files,
    named: &mut String,
    depth: usize,
) -> Option<Table> {
    let own: Table = files.text(path)?.parse().ok()?;
    let imports = own.get("general").and_then(|general| general.get("import"));
    let imports = imports.or(own.get("import")).and_then(Value::as_array);
    let mut all = Table::new();
    for import in imports.into_iter().flatten().filter_map(Value::as_str) {
        if depth < DEEPEST
            && let Some(below) = load(&places.path(import, path), places, files, named, depth + 1)
        {
            merge(&mut all, below);
        }
    }
    if depth > 0 && own.contains_key("colors") {
        *named = stem(path).into();
    }
    merge(&mut all, own);
    Some(all)
}

fn merge(all: &mut Table, over: Table) {
    for (name, value) in over {
        match (all.get_mut(&name), value) {
            (Some(Value::Table(known)), Value::Table(value)) => merge(known, value),
            (_, value) => {
                all.insert(name, value);
            }
        }
    }
}

/// What Alacritty shows without a theme.
fn defaults() -> TerminalColors {
    TerminalColors {
        background: 0x181818,
        foreground: 0xD8D8D8,
        ansi: vec![
            0x181818, 0xAC4242, 0x90A959, 0xF4BF75, 0x6A9FB5, 0xAA759F, 0x75B5AA, 0xD8D8D8,
            0x6B6B6B, 0xC55555, 0xAAC474, 0xFECA88, 0x82B8C8, 0xC28CB8, 0x93D3C3, 0xF8F8F8,
        ],
        cursor: None,
        cursor_text: None,
        selection: None,
        selection_text: None,
    }
}
