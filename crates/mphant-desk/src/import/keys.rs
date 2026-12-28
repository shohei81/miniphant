//! The keys that work splits, as Ghostty and kitty write them.

use super::SplitKey;
use crate::key::{Code, Key};

pub const NONE: Key = Key {
    code: Code::Esc,
    ctrl: false,
    alt: false,
    shift: false,
    cmd: false,
};

/// Binds a key anew: whatever else it did, it does no more.
pub fn bind(bound: &mut Vec<SplitKey>, key: Key, command: Option<&'static str>, usual: bool) {
    // The same as ever is no wish of the user's.
    let is_known = |known: &SplitKey| known.key == key && Some(known.command) == command;
    if bound.iter().any(is_known) {
        return;
    }
    bound.retain(|known| known.key != key);
    bound.extend(command.map(|command| SplitKey {
        key,
        command,
        usual,
    }));
}

/// The command that goes to a side.
pub fn go(side: &str) -> Option<&'static str> {
    Some(match side.to_ascii_lowercase().as_str() {
        "left" => "window.left",
        "right" => "window.right",
        "up" | "top" => "window.up",
        "down" | "bottom" => "window.down",
        "next" => "window.next",
        "previous" | "prev" => "window.previous",
        _ => return None,
    })
}

/// The one that makes a window larger to a side.
pub fn grow(side: &str) -> Option<&'static str> {
    Some(match side.to_ascii_lowercase().as_str() {
        "left" | "narrower" => "window.narrower",
        "right" | "wider" => "window.wider",
        "up" | "shorter" => "window.shorter",
        "down" | "taller" => "window.taller",
        _ => return None,
    })
}

/// A key such as `super+ctrl+left` or `ctrl++`; none for a sequence of keys.
/// `with` is what `kitty_mod` stands for.
pub fn read(written: &str, with: &str) -> Option<Key> {
    let mut key = NONE;
    // `ctrl++` binds the plus itself.
    let (modifiers, name) = match written.strip_suffix("++") {
        Some(modifiers) => (modifiers, "+"),
        None if written == "+" => ("", "+"),
        None => written.rsplit_once('+').unwrap_or(("", written)),
    };
    let all = modifiers.split('+').flat_map(|modifier| match modifier {
        "kitty_mod" => with.split('+'),
        modifier => modifier.split('+'),
    });
    for modifier in all.filter(|modifier| !modifier.is_empty()) {
        match modifier.to_ascii_lowercase().as_str() {
            "ctrl" | "control" | "⌃" => key.ctrl = true,
            "alt" | "opt" | "option" | "⌥" => key.alt = true,
            "shift" | "⇧" => key.shift = true,
            "super" | "cmd" | "command" | "⌘" => key.cmd = true,
            _ => return None,
        }
    }
    named(name, key)
}

/// With the key itself, by its name or character.
pub fn named(name: &str, mut key: Key) -> Option<Key> {
    let lower = name.to_ascii_lowercase();
    key.code = match lower.as_str() {
        "left" | "arrow_left" | "leftarrow" => Code::Left,
        "right" | "arrow_right" | "rightarrow" => Code::Right,
        "up" | "arrow_up" | "uparrow" => Code::Up,
        "down" | "arrow_down" | "downarrow" => Code::Down,
        "home" => Code::Home,
        "end" => Code::End,
        "page_up" | "pageup" => Code::PageUp,
        "page_down" | "pagedown" => Code::PageDown,
        "enter" | "return" => Code::Enter,
        "tab" => Code::Tab,
        "escape" | "esc" => Code::Esc,
        "backspace" => Code::Backspace,
        "delete" => Code::Delete,
        lower => {
            let typed = character(lower)?;
            // The terminal names the key; the desk the character it types.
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
        return Some(only);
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
    let at = PAIRS.find(key)?;
    if at % 2 == 1 {
        // It is what shift makes of a key already.
        return Some(key);
    }
    PAIRS[at + 1..].chars().next()
}
