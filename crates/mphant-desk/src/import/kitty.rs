//! kitty: `kitty.conf`, the files it includes where they are named, and over it
//! the themes it has for a light and a dark desktop.

use super::text::{color, switch, unquoted};
use super::{Colors, Files, Import, Places, Source, World, folder, keys, one_sided, two_sided};
use crate::TerminalColors;
use crate::config::{Cursor, MOST_LINES, OptionAsAlt, is_feature};

pub fn find(places: &Places, world: &dyn World) -> Option<Import> {
    let folder = format!("{}/kitty", places.config);
    let path = format!("{folder}/kitty.conf");
    let mut files = Files::new(world);
    let mut lines = Vec::new();
    collect(&path, places, &mut files, &mut lines)?;
    let mut side = |name: &str| {
        let mut lines = Vec::new();
        collect(
            &format!("{folder}/{name}-theme.auto.conf"),
            places,
            &mut files,
            &mut lines,
        )?;
        Some((colors(&lines), theme_name(&lines)))
    };
    let (light, dark) = (side("light"), side("dark"));
    let mut import = read(&lines, &path, world);
    if light.is_some() || dark.is_some() {
        let base = colors(&lines);
        let wear = |side: &Option<(Colors, String)>| {
            let own = base.over(&defaults());
            side.as_ref()
                .map_or(own.clone(), |(colors, _)| colors.over(&own))
        };
        let name = |side: &Option<(Colors, String)>| {
            side.as_ref()
                .map(|(_, name)| name.clone())
                .unwrap_or_default()
        };
        let names = [name(&light), name(&dark)];
        let names: Vec<_> = names.into_iter().filter(|name| !name.is_empty()).collect();
        import.theme = Some(two_sided(&names.join(" + "), wear(&light), wear(&dark)));
    }
    Some(import)
}

/// A theme or a configuration the user chose.
pub fn file(path: &str, places: &Places, world: &dyn World) -> Option<Import> {
    let mut lines = Vec::new();
    collect(path, places, &mut Files::new(world), &mut lines)?;
    let import = read(&lines, path, world);
    // Any text has lines of two words.
    (import.theme.is_some() || import.font.is_some()).then_some(import)
}

/// The lines of a file, those of one it includes in the place of its name.
fn collect(
    path: &str,
    places: &Places,
    files: &mut Files,
    all: &mut Vec<(String, String)>,
) -> Option<()> {
    let text = files.text(path)?;
    // A line that begins with a backslash goes on with the one before.
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines().map(str::trim_start) {
        match (line.strip_prefix('\\'), lines.last_mut()) {
            (Some(more), Some(last)) => last.push_str(more),
            _ => lines.push(line.into()),
        }
    }
    for line in lines {
        let plain = line.trim_start_matches('#').trim();
        if line.starts_with('#') {
            // Its themes say so what they are called.
            if let Some(name) = plain.strip_prefix("name:") {
                all.push(("# name".into(), name.trim().into()));
            }
            continue;
        }
        let (name, value) = line.split_once(char::is_whitespace).unwrap_or((&line, ""));
        let value = value.trim();
        match name {
            "" => {}
            "include" => {
                let _ = collect(&places.path(value, path), places, files, all);
            }
            "globinclude" => {
                let pattern = places.path(value, path);
                let (start, end) = pattern
                    .rsplit('/')
                    .next()?
                    .split_once('*')
                    .unwrap_or(("", ""));
                let within = folder(&pattern).to_string();
                for name in files.world.names(&within) {
                    let is_meant = !(start.is_empty() && end.is_empty())
                        && name.len() >= start.len() + end.len()
                        && name.starts_with(start)
                        && name.ends_with(end);
                    if is_meant {
                        let _ = collect(&format!("{within}/{name}"), places, files, all);
                    }
                }
            }
            // What a program or the environment would say is not asked for.
            name => all.push((name.into(), value.into())),
        }
    }
    Some(())
}

fn theme_name(lines: &[(String, String)]) -> String {
    let mut names = lines.iter().rev();
    let name = names.find(|(name, _)| name == "# name");
    name.map(|(_, name)| name.clone()).unwrap_or_default()
}

fn colors(lines: &[(String, String)]) -> Colors {
    let mut colors = Colors::default();
    for (name, value) in lines {
        set(&mut colors, name, value);
    }
    colors
}

/// Whether it is a setting of a colour.
fn set(colors: &mut Colors, name: &str, value: &str) -> bool {
    let slot = match name {
        "background" => &mut colors.background,
        "foreground" => &mut colors.foreground,
        "cursor" => &mut colors.cursor,
        "cursor_text_color" => &mut colors.cursor_text,
        "selection_background" => &mut colors.selection,
        "selection_foreground" => &mut colors.selection_text,
        name => {
            let index = name
                .strip_prefix("color")
                .and_then(|index| index.parse::<usize>().ok());
            match index.and_then(|index| colors.ansi.get_mut(index)) {
                Some(slot) => slot,
                None => return false,
            }
        }
    };
    // Also `none` and `background`, which are no colour.
    *slot = color(value);
    true
}

fn read(lines: &[(String, String)], from: &str, world: &dyn World) -> Import {
    let mut import = Import::new(Source::Kitty, from);
    let mut with = "ctrl+shift";
    for (name, value) in lines {
        let value = value.as_str();
        match name.as_str() {
            "# name" => {}
            "font_family" => import.font = family(value, world),
            "font_size" => import.font_size = value.parse().ok(),
            "background_opacity" => import.opacity = value.parse().ok(),
            "background_blur" => import.blur = value.parse().ok(),
            "cursor_shape" => {
                import.cursor = match value {
                    "block" => Some(Cursor::Block),
                    "beam" => Some(Cursor::Bar),
                    "underline" => Some(Cursor::Underline),
                    _ => None,
                };
            }
            // Below 0 as the system has it.
            "cursor_blink_interval" => {
                let seconds = value
                    .split(' ')
                    .next()
                    .and_then(|value| value.parse::<f64>().ok());
                let seconds = seconds.filter(|seconds| *seconds >= 0.0);
                import.cursor_blink = seconds.map(|seconds| seconds > 0.0);
            }
            "macos_option_as_alt" => {
                import.option_as_alt = match (value, switch(value)) {
                    ("left", _) => Some(OptionAsAlt::Left),
                    ("right", _) => Some(OptionAsAlt::Right),
                    ("both", _) | (_, Some(true)) => Some(OptionAsAlt::Both),
                    (_, Some(false)) => Some(OptionAsAlt::Off),
                    _ => None,
                };
            }
            "modify_font" => {
                let percent = value.strip_prefix("cell_height").map(str::trim);
                let percent = percent.and_then(|value| value.strip_suffix('%'));
                match percent.and_then(|percent| percent.parse::<f64>().ok()) {
                    Some(percent) => import.line_height = Some(percent / 100.0),
                    None => import.stays("modify_font"),
                }
            }
            // The font's name, then what is on and off of it.
            "font_features" => {
                let all = value
                    .split_whitespace()
                    .skip(1)
                    .filter(|one| is_feature(one));
                let all = all.map(|one| one.trim_start_matches('+').to_string());
                import.font_features.extend(all);
            }
            "scrollback_lines" => {
                let lines = value.parse::<i64>().ok();
                import.scrollback = lines.map(|lines| match u32::try_from(lines) {
                    Ok(lines) => lines,
                    Err(_) => MOST_LINES,
                });
            }
            "kitty_mod" => with = value,
            "map" => {
                if !map(&mut import, value, with) {
                    import.stays("map");
                }
            }
            name if set(&mut Colors::default(), name, value) => {}
            name => import.stays(name),
        }
    }
    let colors = colors(lines);
    let name = theme_name(lines);
    import.theme = colors
        .any()
        .then(|| one_sided(&name, colors.over(&defaults())));
    import
}

/// `family="JetBrains Mono" style=…`, or the name of a font.
fn family(value: &str, world: &dyn World) -> Option<String> {
    let name = match value.strip_prefix("family=") {
        Some(rest) => match rest.strip_prefix(['"', '\'']) {
            Some(quoted) => quoted.split(['"', '\'']).next()?,
            None => rest.split(' ').next()?,
        },
        None => unquoted(value),
    };
    match name {
        "" | "auto" | "monospace" => None,
        name => world.family(name).or_else(|| Some(name.into())),
    }
}

/// Whether the key does something with splits, or is taken from it.
fn map(import: &mut Import, line: &str, with: &str) -> bool {
    let mut words = line.split_whitespace();
    // Of a mode of its own.
    let Some(keys) = words.next().filter(|keys| !keys.starts_with("--")) else {
        return false;
    };
    let action: Vec<&str> = words.collect();
    let Some(key) = keys::read(keys, with).filter(|_| !keys.contains('>')) else {
        return false;
    };
    let command = match action[..] {
        ["neighboring_window", side] => keys::go(side),
        ["next_window"] => Some("window.next"),
        ["previous_window"] => Some("window.previous"),
        ["close_window"] => Some("window.close"),
        ["resize_window", "reset"] => Some("window.equal"),
        ["resize_window", side, ..] => keys::grow(side),
        ["toggle_layout", "stack"] => Some("window.zoom"),
        ["launch", ..] => {
            let place = action
                .iter()
                .find_map(|one| one.strip_prefix("--location="));
            match place {
                Some("vsplit" | "split") => Some("window.vsplit"),
                Some("hsplit") => Some("window.split"),
                _ => None,
            }
        }
        _ => None,
    };
    keys::bind(&mut import.keys, key, command, false);
    command.is_some() || matches!(action[..], [] | ["no_op"])
}

/// What kitty shows without a theme.
fn defaults() -> TerminalColors {
    TerminalColors {
        background: 0x000000,
        foreground: 0xDDDDDD,
        ansi: vec![
            0x000000, 0xCC0403, 0x19CB00, 0xCECB00, 0x0D73CC, 0xCB1ED1, 0x0DCDCD, 0xDDDDDD,
            0x767676, 0xF2201F, 0x23FD00, 0xFFFD00, 0x1A8FFF, 0xFD28FF, 0x14FFFF, 0xFFFFFF,
        ],
        cursor: Some(0xCCCCCC),
        cursor_text: Some(0x111111),
        selection: Some(0xFFFACD),
        selection_text: Some(0x000000),
    }
}
