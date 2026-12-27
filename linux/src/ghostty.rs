//! What the user set for Ghostty, when they have it: the keys that work its
//! splits, which work everywhere in the app as they do there, the colours and
//! the font.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use mphant_desk::{Code, Key, TerminalLook, palette};

use crate::host;

/// What Ghostty's configuration says, with the files it includes.
#[derive(Debug, PartialEq)]
pub struct Ghostty {
    /// The keys that work its splits, and the commands they run here.
    pub split_keys: Vec<(Key, String)>,
    /// The colours, the ground and the font, as far as it sets them.
    pub look: TerminalLook,
}

impl Ghostty {
    /// None without Ghostty. Slow where only the host of a Flatpak knows.
    pub fn find() -> Option<Self> {
        Self::configured().or_else(|| host::find("ghostty").map(|_| Self::of("")))
    }

    /// None without a configuration.
    pub fn configured() -> Option<Self> {
        let dir = host::config_dir().join("ghostty");
        // Newer versions read `config.ghostty`, and still the older name.
        let files = ["config", "config.ghostty"].map(|name| dir.join(name));
        if files.iter().all(|file| !file.exists()) {
            return None;
        }
        let mut text = String::new();
        let mut read = HashSet::new();
        for file in &files {
            collect(file, &mut text, &mut read);
        }
        Some(Self::of(&text))
    }

    fn of(text: &str) -> Self {
        // An empty value takes back the ones before it; further families
        // stand in for characters the first one lacks.
        let mut families: Vec<&str> = Vec::new();
        for family in values(text, "font-family") {
            if family.is_empty() {
                families.clear();
            } else {
                families.push(family);
            }
        }
        let last = |name| values(text, name).last();
        let number = |name| last(name).and_then(|value| value.parse::<f64>().ok());
        Self {
            split_keys: bindings(values(text, "keybind")),
            look: TerminalLook {
                light: palette::ghostty(text, theme, false),
                dark: palette::ghostty(text, theme, true),
                opacity: number("background-opacity").map(|opacity| opacity.clamp(0.0, 1.0)),
                // Nothing blurs here.
                blur: None,
                font: (!families.is_empty()).then(|| families.join(",")),
                font_size: number("font-size").filter(|points| (4.0..=72.0).contains(points)),
            },
        }
    }
}

fn values<'a>(text: &'a str, name: &str) -> impl Iterator<Item = &'a str> {
    text.lines()
        .filter_map(setting)
        .filter(move |(known, _)| *known == name)
        .map(|(_, value)| value)
}

fn setting(line: &str) -> Option<(&str, &str)> {
    let (name, value) = line.split_once('=')?;
    let value = value.trim();
    let value = value
        .strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'))
        .unwrap_or(value);
    Some((name.trim(), value)).filter(|(name, _)| !name.starts_with('#'))
}

/// Adds a file, then those it includes, which Ghostty reads after it.
fn collect(file: &Path, text: &mut String, read: &mut HashSet<PathBuf>) {
    if !read.insert(file.to_owned()) {
        return;
    }
    let Ok(own) = fs::read_to_string(file) else {
        return;
    };
    text.push_str(&own);
    text.push('\n');
    for (name, value) in own.lines().filter_map(setting) {
        if name == "config-file" {
            let named = host::expand(value.trim_start_matches('?').trim_matches('"'));
            let folder = file.parent().unwrap_or(Path::new("/"));
            collect(&folder.join(named), text, read);
        }
    }
}

/// A theme's file, by its name or path.
fn theme(name: &str) -> Option<String> {
    if name.starts_with('/') {
        return fs::read_to_string(name).ok();
    }
    if name.contains('/') {
        return None;
    }
    let resources = std::env::var_os("GHOSTTY_RESOURCES_DIR").map(PathBuf::from);
    [
        Some(host::config_dir().join("ghostty")),
        resources,
        Some("/usr/share/ghostty".into()),
        Some("/usr/local/share/ghostty".into()),
        // The distribution's, seen from inside a Flatpak.
        Some("/run/host/usr/share/ghostty".into()),
    ]
    .into_iter()
    .flatten()
    .find_map(|dir| fs::read_to_string(dir.join("themes").join(name)).ok())
}

/// What Ghostty binds on Linux by itself.
const DEFAULTS: [&str; 15] = [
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

fn bindings<'a>(configured: impl Iterator<Item = &'a str>) -> Vec<(Key, String)> {
    let mut bound: Vec<(Key, Option<&str>)> = Vec::new();
    for line in DEFAULTS.into_iter().chain(configured) {
        if line == "clear" {
            bound.clear();
            continue;
        }
        // The `=` before the action: the key itself may be one.
        let Some(at) = line.find('=').map(|at| {
            if line[at + 1..].starts_with('=') {
                at + 1
            } else {
                at
            }
        }) else {
            continue;
        };
        let Some(key) = trigger(&line[..at]) else {
            continue;
        };
        // Whatever else the user bound the key to, it is no split's now.
        bound.retain(|(known, _)| *known != key);
        bound.push((key, command(line[at + 1..].trim())));
    }
    bound
        .into_iter()
        .filter_map(|(key, command)| Some((key, command?.to_owned())))
        .collect()
}

/// The app's command that does what Ghostty's action would.
fn command(action: &str) -> Option<&'static str> {
    let (name, how) = action.split_once(':').unwrap_or((action, ""));
    let direction = how.split(',').next().unwrap_or("");
    Some(match (name, direction) {
        ("new_split", "right" | "left" | "auto" | "") => "window.vsplit",
        ("new_split", "down" | "up") => "window.split",
        ("goto_split", "left") => "window.left",
        ("goto_split", "right") => "window.right",
        ("goto_split", "up" | "top") => "window.up",
        ("goto_split", "down" | "bottom") => "window.down",
        ("goto_split", "next") => "window.next",
        ("goto_split", "previous") => "window.previous",
        ("resize_split", "left") => "window.narrower",
        ("resize_split", "right") => "window.wider",
        ("resize_split", "up") => "window.shorter",
        ("resize_split", "down") => "window.taller",
        ("toggle_split_zoom", _) => "window.zoom",
        ("equalize_splits", _) => "window.equal",
        ("close_surface", _) => "window.close",
        _ => return None,
    })
}

/// A key as Ghostty writes it, e.g. `super+ctrl+left`; none for a sequence
/// of keys, or a key of the whole system.
fn trigger(written: &str) -> Option<Key> {
    let mut written = written.trim();
    while let Some((prefix, rest)) = written.split_once(':') {
        match prefix {
            "performable" | "unconsumed" | "physical" => written = rest,
            _ => return None,
        }
    }
    let mut key = Key {
        code: Code::Esc,
        ctrl: false,
        alt: false,
        shift: false,
        cmd: false,
    };
    // `ctrl++` binds the plus itself.
    let (modifiers, name) = match written.strip_suffix("++") {
        Some(modifiers) => (modifiers, "+"),
        None if written == "+" => ("", "+"),
        None => written.rsplit_once('+').unwrap_or(("", written)),
    };
    for modifier in modifiers.split('+').filter(|m| !m.is_empty()) {
        match modifier {
            "ctrl" | "control" => key.ctrl = true,
            "alt" | "opt" | "option" => key.alt = true,
            "shift" => key.shift = true,
            "super" | "cmd" | "command" => key.cmd = true,
            _ => return None,
        }
    }
    key.code = match name {
        "left" | "arrow_left" => Code::Left,
        "right" | "arrow_right" => Code::Right,
        "up" | "arrow_up" => Code::Up,
        "down" | "arrow_down" => Code::Down,
        "home" => Code::Home,
        "end" => Code::End,
        "page_up" => Code::PageUp,
        "page_down" => Code::PageDown,
        "enter" | "return" => Code::Enter,
        "tab" => Code::Tab,
        "escape" => Code::Esc,
        "backspace" => Code::Backspace,
        "delete" => Code::Delete,
        _ => {
            let typed = character(name)?;
            // Ghostty names the key; the desk the character it types.
            let typed = if key.shift { shifted(typed)? } else { typed };
            key.shift = false;
            Code::Char(typed)
        }
    };
    Some(key)
}

fn character(name: &str) -> Option<char> {
    let mut letters = name.chars();
    if let (Some(only), None) = (letters.next(), letters.next()) {
        return Some(only.to_ascii_lowercase());
    }
    if let Some(digit) = name.strip_prefix("digit_").or(name.strip_prefix("key_")) {
        return character(digit);
    }
    Some(match name {
        "space" => ' ',
        "zero" => '0',
        "one" => '1',
        "two" => '2',
        "three" => '3',
        "four" => '4',
        "five" => '5',
        "six" => '6',
        "seven" => '7',
        "eight" => '8',
        "nine" => '9',
        "bracket_left" | "left_bracket" => '[',
        "bracket_right" | "right_bracket" => ']',
        "equal" => '=',
        "plus" => '+',
        "minus" => '-',
        "comma" => ',',
        "period" => '.',
        "slash" => '/',
        "backslash" => '\\',
        "semicolon" => ';',
        "quote" | "apostrophe" => '\'',
        "backquote" | "grave_accent" => '`',
        _ => return None,
    })
}

/// The character a key types with shift, on the US layout.
fn shifted(key: char) -> Option<char> {
    const PAIRS: &str = "1!2@3#4$5%6^7&8*9(0)-_=+[{]}\\|;:'\",<.>/?`~";
    if key.is_ascii_lowercase() {
        return Some(key.to_ascii_uppercase());
    }
    let at = PAIRS.find(key).filter(|at| at % 2 == 0)?;
    PAIRS[at + 1..].chars().next()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(configured: &[&str], key: Key) -> Option<String> {
        bindings(configured.iter().copied())
            .into_iter()
            .find(|(bound, _)| *bound == key)
            .map(|(_, command)| command)
    }

    const LEFT: Key = Key {
        code: Code::Left,
        ctrl: true,
        alt: true,
        shift: false,
        cmd: false,
    };
    const ZOOM: Key = Key {
        code: Code::Enter,
        ctrl: true,
        alt: false,
        shift: true,
        cmd: false,
    };

    fn letter(c: char) -> Key {
        Key {
            code: Code::Char(c),
            ctrl: true,
            alt: false,
            shift: false,
            cmd: false,
        }
    }

    #[test]
    fn ghosttys_own_keys_work_until_the_user_binds_others() {
        assert_eq!(of(&[], LEFT).as_deref(), Some("window.left"));
        // With the shift in the character, as the desk wants it.
        assert_eq!(of(&[], letter('O')).as_deref(), Some("window.vsplit"));
        assert_eq!(of(&["ctrl+alt+left=unbind"], LEFT), None);
        assert_eq!(of(&["ctrl+alt+left=text:hi"], LEFT), None);
        let own = ["clear", "ctrl+h=goto_split:left"];
        assert_eq!(of(&own, letter('h')).as_deref(), Some("window.left"));
        assert_eq!(of(&own, ZOOM), None);
    }

    #[test]
    fn the_look_is_ghosttys_where_it_sets_one() {
        let look = |text: &str| Ghostty::of(text).look;
        assert_eq!(look("").font, None);
        let own = look(
            "# font-size = 40\nfont-family = \"\"\nfont-family = JetBrains Mono\nfont-size=13.5\nbackground-opacity = 0.9",
        );
        assert_eq!(own.font.as_deref(), Some("JetBrains Mono"));
        assert_eq!((own.font_size, own.opacity), (Some(13.5), Some(0.9)));
    }

    #[test]
    fn keys_are_read_as_ghostty_writes_them() {
        let wider = ["performable:ctrl+shift+period=resize_split:right,40"];
        assert_eq!(of(&wider, letter('>')).as_deref(), Some("window.wider"));
        assert_eq!(
            of(&["ctrl+==equalize_splits"], letter('=')).as_deref(),
            Some("window.equal")
        );
        assert_eq!(
            of(&["ctrl++=toggle_split_zoom"], letter('+')).as_deref(),
            Some("window.zoom")
        );
        // Not keys of a window: a sequence, and one of the whole desktop.
        assert_eq!(trigger("ctrl+a>n"), None);
        assert_eq!(trigger("global:ctrl+h"), None);
    }
}
