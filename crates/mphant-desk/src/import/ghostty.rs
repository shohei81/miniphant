//! Ghostty: `config` and `config.ghostty`, on a Mac those in its folder of
//! Application Support after the others, and the files they name.

use super::text::{color, settings, switch, unquoted};
use super::{Colors, Files, Import, Places, Source, World, keys, two_sided};
use crate::TerminalColors;
use crate::config::{Cursor, MOST_LINES, OptionAsAlt, is_feature};
use crate::key::Key;

pub fn find(places: &Places, world: &dyn World) -> Option<Import> {
    let own = format!(
        "{}/Library/Application Support/com.mitchellh.ghostty",
        places.home
    );
    let folders = [
        Some(format!("{}/ghostty", places.config)),
        places.mac.then_some(own),
    ];
    let paths = folders.into_iter().flatten().flat_map(|folder| {
        // Newer versions read the second name, and still the first.
        ["config", "config.ghostty"].map(|name| format!("{folder}/{name}"))
    });
    let mut files = Files::new(world);
    let mut found = Vec::new();
    let mut queue = Vec::new();
    for path in paths {
        if let Some(text) = files.text(&path) {
            queue.extend(included(&text, &path, places));
            found.push((path, text));
        }
    }
    let from = found.last()?.0.clone();
    // Those that are named come after all that name them.
    let mut at = 0;
    while let Some(path) = queue.get(at).cloned() {
        at += 1;
        if let Some(text) = files.text(&path) {
            queue.extend(included(&text, &path, places));
            found.push((path, text));
        }
    }
    let all: Vec<String> = found.into_iter().map(|(_, text)| text).collect();
    Some(read(&all.join("\n"), &from, places, world))
}

pub fn plain(places: &Places, world: &dyn World) -> Import {
    read("", "", places, world)
}

fn included(text: &str, file: &str, places: &Places) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for (_, value) in settings(text).filter(|(name, _)| *name == "config-file") {
        let path = unquoted(value.trim_start_matches('?'));
        // An empty value takes back the ones before it.
        if path.is_empty() {
            all.clear();
        } else {
            all.push(places.path(path, file));
        }
    }
    all
}

/// A theme or a configuration the user chose.
pub fn file(path: &str, text: &str, places: &Places, world: &dyn World) -> Option<Import> {
    let is_one = settings(text).any(|(name, _)| {
        matches!(
            name,
            "palette" | "background" | "foreground" | "theme" | "font-family"
        )
    });
    is_one.then(|| {
        let mut import = read(text, path, places, world);
        // It is another's who has no splits of his own yet.
        import.keys.retain(|key| !key.usual);
        import
    })
}

fn read(text: &str, from: &str, places: &Places, world: &dyn World) -> Import {
    let mut import = Import::new(Source::Ghostty, from);
    let own = defaults();
    let mut families: Vec<&str> = Vec::new();
    let mut theme = "";
    let usual = if places.mac {
        &KEYS_ON_A_MAC[..]
    } else {
        &KEYS[..]
    };
    for line in usual {
        bind(&mut import, line, true);
    }
    let number = |value: &str| value.parse::<f64>().ok();
    for (name, value) in settings(text) {
        match name {
            "font-family" if value.is_empty() => families.clear(),
            "font-family" => families.push(value),
            "font-size" => import.font_size = number(value),
            "theme" => theme = value,
            "background-opacity" => import.opacity = number(value),
            "background-blur" | "background-blur-radius" => {
                import.blur = match (value.parse(), switch(value)) {
                    (Ok(radius), _) => Some(radius),
                    (_, Some(false)) => Some(0),
                    // `true`, and the kinds of glass of a newer system.
                    _ => Some(20),
                };
            }
            "cursor-style" => {
                import.cursor = Some(match value {
                    "bar" => Cursor::Bar,
                    "underline" => Cursor::Underline,
                    _ => Cursor::Block,
                });
            }
            "cursor-style-blink" => import.cursor_blink = switch(value),
            "macos-option-as-alt" if places.mac => {
                import.option_as_alt = Some(match value {
                    "left" => OptionAsAlt::Left,
                    "right" => OptionAsAlt::Right,
                    "true" => OptionAsAlt::Both,
                    "false" => OptionAsAlt::Off,
                    _ => OptionAsAlt::Auto,
                });
            }
            "adjust-cell-height" => import.line_height = height(value, &import, places),
            "font-feature" if value.is_empty() => import.font_features.clear(),
            "font-feature" => {
                let all = value.split(',').filter_map(feature);
                import.font_features.extend(all);
            }
            "scrollback-limit-lines" => {
                import.scrollback = value.parse().ok().or(Some(MOST_LINES));
            }
            // In bytes, about a thousand for a line.
            "scrollback-limit" | "scrollback-limit-bytes" => {
                let lines = value
                    .parse()
                    .map_or(MOST_LINES as u64, |bytes: u64| bytes / 1000);
                import.scrollback = Some(lines.min(MOST_LINES.into()) as u32);
            }
            "keybind" if value == "clear" => import.keys.clear(),
            "keybind" => {
                if !bind(&mut import, value, false) {
                    import.stays("keybind");
                }
            }
            "config-file" => {}
            _ if set(&mut Colors::default(), name, value) => {}
            name => import.stays(name),
        }
    }
    import.font = (!families.is_empty()).then(|| families.join(", "));
    let named = |dark| {
        let name = theme_for(theme, dark);
        (
            name,
            (!name.is_empty())
                .then(|| theme_file(name, places, world))
                .flatten(),
        )
    };
    let (light, light_text) = named(false);
    let (dark, dark_text) = named(true);
    for (name, text) in [(light, &light_text), (dark, &dark_text)] {
        if !name.is_empty() && text.is_none() {
            import.stays(&format!("theme “{name}”"));
        }
    }
    // The configuration counts over its theme, wherever that stands.
    let own_colors = colors(text);
    let wear = |theme: &Option<String>| {
        let below = theme.as_deref().map(colors).filter(Colors::any);
        if below.is_none() && !own_colors.any() {
            return None;
        }
        let all = own_colors.over(&below.unwrap_or_default().over(&own));
        Some(TerminalColors {
            // Selected text without a colour of its own has the ground's.
            selection_text: all.selection_text.or(all.selection.map(|_| all.background)),
            ..all
        })
    };
    import.theme = match (wear(&light_text), wear(&dark_text)) {
        (None, None) => None,
        (one, other) => {
            let name = match (&light_text, &dark_text) {
                (Some(_), Some(_)) if light != dark => format!("{light} + {dark}"),
                (None, _) => dark.to_string(),
                _ => light.to_string(),
            };
            // Of a pair of which one is nowhere, Ghostty shows its own there.
            let [one, other] = [one, other].map(|side| side.unwrap_or_else(|| own.clone()));
            Some(two_sided(&name, one, other))
        }
    };
    if places.mac {
        return import;
    }
    // VTE writes selected text in what reads best.
    let sides = import.theme.iter_mut();
    for side in sides.flat_map(|theme| [&mut theme.light, &mut theme.dark]) {
        if let Some(colors) = side
            && colors.selection_text == Some(colors.background)
        {
            colors.selection_text = None;
        }
    }
    import
}

/// `10%`, or so many pixels.
fn height(value: &str, import: &Import, places: &Places) -> Option<f64> {
    if let Some(percent) = value.strip_suffix('%') {
        return Some(1.0 + percent.trim().parse::<f64>().ok()? / 100.0);
    }
    // Most fonts have lines of about 1.3 times their size, and a Mac two pixels
    // for each point.
    let pixels = if places.mac { 2.0 } else { 1.0 };
    let line = import.font_size.unwrap_or(13.0) * 1.3 * pixels;
    Some(1.0 + value.parse::<f64>().ok()? / line)
}

/// `-calt`, `+ss01`, `ss01 on`, `"cv02" = 2`, as the app has it.
fn feature(written: &str) -> Option<String> {
    let written = written.trim();
    let (name, value) = written
        .split_once(['=', ' '])
        .map_or((written, ""), |(name, value)| {
            (name, value.trim_matches([' ', '=']))
        });
    let name = unquoted(name).trim_start_matches('+');
    let read = match value {
        "" | "on" | "1" => name.to_string(),
        "off" | "0" => format!("-{name}"),
        value => format!("{name}={value}"),
    };
    Some(read).filter(|read| is_feature(read))
}

/// What Ghostty shows without a theme.
fn defaults() -> TerminalColors {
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

/// `light:One,dark:Other`, or one for both.
fn theme_for(names: &str, dark: bool) -> &str {
    let wanted = if dark { "dark" } else { "light" };
    names
        .split(',')
        .filter_map(|name| name.split_once(':'))
        .find(|(when, _)| when.trim() == wanted)
        .map_or(names, |(_, name)| unquoted(name))
}

/// The text of a theme, by its name or path.
pub fn theme_file(name: &str, places: &Places, world: &dyn World) -> Option<String> {
    let text = |path: &str| {
        let bytes = world.read(path)?;
        Some(String::from_utf8_lossy(&bytes).into_owned())
    };
    if name.starts_with('/') {
        return text(name);
    }
    if name.is_empty() || name.contains('/') {
        return None;
    }
    let own = format!("{}/ghostty/themes", places.config);
    let shared = places
        .shared
        .iter()
        .map(|folder| format!("{folder}/ghostty/themes"));
    let mut folders = std::iter::once(own)
        .chain(places.themes.iter().cloned())
        .chain(shared);
    folders.find_map(|folder| text(&format!("{folder}/{name}")))
}

/// The colours a theme or a configuration names.
pub fn colors(text: &str) -> Colors {
    let mut colors = Colors::default();
    for (name, value) in settings(text) {
        set(&mut colors, name, value);
    }
    colors
}

/// Whether it is a setting of a colour.
fn set(colors: &mut Colors, name: &str, value: &str) -> bool {
    let (slot, value) = match name {
        "background" => (&mut colors.background, value),
        "foreground" => (&mut colors.foreground, value),
        "cursor-color" => (&mut colors.cursor, value),
        "cursor-text" => (&mut colors.cursor_text, value),
        "selection-background" => (&mut colors.selection, value),
        "selection-foreground" => (&mut colors.selection_text, value),
        "palette" => {
            let one = value.split_once('=');
            let index = one.and_then(|(index, _)| index.trim().parse::<usize>().ok());
            match index.and_then(|index| colors.ansi.get_mut(index)).zip(one) {
                Some((slot, (_, value))) => (slot, value),
                // Beyond the sixteen.
                None => return index.is_none(),
            }
        }
        _ => return false,
    };
    // Also words such as `cell-foreground`, which are no colour.
    *slot = color(value);
    true
}

/// What Ghostty binds by itself.
const KEYS: [&str; 15] = [
    "ctrl+shift+o=new_split:right",
    "ctrl+shift+e=new_split:down",
    "ctrl+super+[=goto_split:previous",
    "ctrl+super+]=goto_split:next",
    "ctrl+alt+up=goto_split:up",
    "ctrl+alt+down=goto_split:down",
    "ctrl+alt+left=goto_split:left",
    "ctrl+alt+right=goto_split:right",
    "super+ctrl+shift+up=resize_split:up,10",
    "super+ctrl+shift+down=resize_split:down,10",
    "super+ctrl+shift+left=resize_split:left,10",
    "super+ctrl+shift+right=resize_split:right,10",
    "super+ctrl+shift+equal=equalize_splits",
    "ctrl+shift+enter=toggle_split_zoom",
    "ctrl+shift+w=close_surface",
];
const KEYS_ON_A_MAC: [&str; 15] = [
    "super+d=new_split:right",
    "super+shift+d=new_split:down",
    "super+[=goto_split:previous",
    "super+]=goto_split:next",
    "super+alt+up=goto_split:up",
    "super+alt+down=goto_split:down",
    "super+alt+left=goto_split:left",
    "super+alt+right=goto_split:right",
    "super+ctrl+up=resize_split:up,10",
    "super+ctrl+down=resize_split:down,10",
    "super+ctrl+left=resize_split:left,10",
    "super+ctrl+right=resize_split:right,10",
    "super+ctrl+equal=equalize_splits",
    "super+shift+enter=toggle_split_zoom",
    "super+w=close_surface",
];

/// Whether the key does something with splits now, or is taken from it.
fn bind(import: &mut Import, line: &str, usual: bool) -> bool {
    // The `=` before the action: the key itself may be one.
    let Some(at) = line.find('=').map(|at| {
        if line[at + 1..].starts_with('=') {
            at + 1
        } else {
            at
        }
    }) else {
        return false;
    };
    let Some(key) = trigger(&line[..at]) else {
        return false;
    };
    let action = line[at + 1..].trim();
    let command = command(action);
    keys::bind(&mut import.keys, key, command, usual);
    command.is_some() || action == "unbind"
}

/// The app's command that does what the action would.
fn command(action: &str) -> Option<&'static str> {
    let (name, how) = action.split_once(':').unwrap_or((action, ""));
    let side = how.split(',').next().unwrap_or("");
    match (name, side) {
        ("new_split", "right" | "left" | "auto" | "") => Some("window.vsplit"),
        ("new_split", "down" | "up") => Some("window.split"),
        ("goto_split", side) => keys::go(side),
        ("resize_split", side) => keys::grow(side),
        ("toggle_split_zoom", _) => Some("window.zoom"),
        ("equalize_splits", _) => Some("window.equal"),
        ("close_surface", _) => Some("window.close"),
        _ => None,
    }
}

/// None for a sequence of keys, or a key of the whole system.
fn trigger(written: &str) -> Option<Key> {
    let mut written = written.trim();
    while let Some((prefix, rest)) = written.split_once(':') {
        match prefix {
            "performable" | "unconsumed" | "physical" => written = rest,
            _ => return None,
        }
    }
    keys::read(written, "")
}
