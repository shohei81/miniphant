//! What a terminal sends to its program for a key or a paste.

use crate::Modes;

/// The bits of the kitty keyboard protocol that matter for a key press.
const DISAMBIGUATE: u8 = 1;
const ALTERNATE_KEYS: u8 = 4;
const ALL_AS_ESCAPES: u8 = 8;
const ASSOCIATED_TEXT: u8 = 16;

const SHIFT: u8 = 1;
const ALT: u8 = 2;
const CTRL: u8 = 4;

/// The bytes for a key: `enter`, `esc`, `tab`, `space`, `backspace`,
/// `delete`, `insert`, `up`, `down`, `left`, `right`, `home`, `end`,
/// `pageup`, `pagedown`, `f1` to `f12`, or any one character; with `shift+`,
/// `ctrl+` and `alt+` in front of it, or `ctrl-` and the like. None for a
/// name that is no key.
pub fn named(name: &str, modes: Modes) -> Option<Vec<u8>> {
    let (key, held) = parse(name)?;
    Some(match key {
        Key::Char(c) => character(c, held, modes),
        Key::Control(byte) => control(byte, held, modes),
        Key::Letter(letter) => cursor(letter, held, modes),
        Key::Tilde(number) if held == 0 => format!("\x1b[{number}~").into_bytes(),
        Key::Tilde(number) => format!("\x1b[{number};{}~", held + 1).into_bytes(),
    })
}

/// The bytes for `text` pasted at once. A program that asked to be told of
/// pastes gets it in brackets, which nothing in `text` can close: control
/// characters other than tabs and line ends are left out.
pub fn paste(text: &str, modes: Modes) -> Vec<u8> {
    let mut pasted = String::with_capacity(text.len() + 12);
    // Without brackets the program takes a line end for the Enter key.
    let newline = if modes.bracketed_paste { '\n' } else { '\r' };
    if modes.bracketed_paste {
        pasted.push_str("\x1b[200~");
    }
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                chars.next_if_eq(&'\n');
                pasted.push(newline);
            }
            '\n' => pasted.push(newline),
            '\t' => pasted.push(c),
            _ if c.is_control() => {}
            _ => pasted.push(c),
        }
    }
    if modes.bracketed_paste {
        pasted.push_str("\x1b[201~");
    }
    pasted.into_bytes()
}

enum Key {
    Char(char),
    /// Enter, Tab, Backspace and Escape: the byte they have always sent.
    Control(u8),
    /// `CSI` and this letter.
    Letter(u8),
    /// `CSI`, this number and `~`.
    Tilde(u8),
}

fn parse(name: &str) -> Option<(Key, u8)> {
    let mut rest = name;
    let mut held = 0;
    while let Some(at) = rest.find(['+', '-']) {
        // What follows a sign may be a sign: `ctrl+-`.
        if at + 1 == rest.len() {
            break;
        }
        held |= match rest[..at].to_ascii_lowercase().as_str() {
            "shift" => SHIFT,
            "alt" | "option" | "meta" => ALT,
            "ctrl" | "control" => CTRL,
            _ => return None,
        };
        rest = &rest[at + 1..];
    }
    let mut chars = rest.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        return (!c.is_control()).then_some((Key::Char(c), held));
    }
    let key = match rest.to_ascii_lowercase().as_str() {
        "enter" | "return" => Key::Control(b'\r'),
        "esc" | "escape" => Key::Control(0x1b),
        "tab" => Key::Control(b'\t'),
        "backspace" => Key::Control(0x7f),
        "space" => Key::Char(' '),
        "up" => Key::Letter(b'A'),
        "down" => Key::Letter(b'B'),
        "right" => Key::Letter(b'C'),
        "left" => Key::Letter(b'D'),
        "home" => Key::Letter(b'H'),
        "end" => Key::Letter(b'F'),
        "f1" => Key::Letter(b'P'),
        "f2" => Key::Letter(b'Q'),
        "f3" => Key::Letter(b'R'),
        "f4" => Key::Letter(b'S'),
        "insert" => Key::Tilde(2),
        "delete" => Key::Tilde(3),
        "pageup" => Key::Tilde(5),
        "pagedown" => Key::Tilde(6),
        "f5" => Key::Tilde(15),
        "f6" => Key::Tilde(17),
        "f7" => Key::Tilde(18),
        "f8" => Key::Tilde(19),
        "f9" => Key::Tilde(20),
        "f10" => Key::Tilde(21),
        "f11" => Key::Tilde(23),
        "f12" => Key::Tilde(24),
        _ => return None,
    };
    Some((key, held))
}

fn character(c: char, held: u8, modes: Modes) -> Vec<u8> {
    // `shift+a` and `A` are the same key, however it was written.
    let upper = c.is_uppercase();
    let mut held = held;
    if upper {
        held |= SHIFT;
    }
    let base = if upper {
        single(c.to_lowercase(), c)
    } else {
        c
    };
    let typed = if held & SHIFT != 0 {
        single(base.to_uppercase(), base)
    } else {
        c
    };
    // Shift alone is part of the text.
    let combined = held & (ALT | CTRL) != 0;

    if modes.kitty & ALL_AS_ESCAPES != 0 || (modes.kitty & DISAMBIGUATE != 0 && combined) {
        let mut key = u32::from(base).to_string();
        if modes.kitty & ALTERNATE_KEYS != 0 && typed != base {
            key.push_str(&format!(":{}", u32::from(typed)));
        }
        let text = modes.kitty & ASSOCIATED_TEXT != 0 && !combined;
        if held != 0 || text {
            key.push_str(&format!(";{}", held + 1));
        }
        if text {
            key.push_str(&format!(";{}", u32::from(typed)));
        }
        return format!("\x1b[{key}u").into_bytes();
    }
    let known = held == CTRL && ctrl(base).is_some();
    if modes.kitty == 0
        && combined
        && (modes.modify_other_keys == 2
            || (modes.modify_other_keys == 1 && !known && held & CTRL != 0))
    {
        return other_key(typed.into(), held);
    }
    let mut bytes = Vec::new();
    if held & ALT != 0 {
        bytes.push(0x1b);
    }
    match ctrl(base).filter(|_| held & CTRL != 0) {
        Some(byte) => bytes.push(byte),
        None => bytes.extend_from_slice(typed.encode_utf8(&mut [0; 4]).as_bytes()),
    }
    bytes
}

/// A case that is no single character, such as that of `ß`, is `other`.
fn single(mut case: impl Iterator<Item = char>, other: char) -> char {
    match (case.next(), case.next()) {
        (Some(c), None) => c,
        _ => other,
    }
}

/// What Ctrl makes of a character, on the keyboards terminals grew up with.
fn ctrl(c: char) -> Option<u8> {
    Some(match c {
        'a'..='z' => c as u8 & 0x1f,
        ' ' | '@' | '2' => 0,
        '[' | '3' => 0x1b,
        '\\' | '4' => 0x1c,
        ']' | '5' => 0x1d,
        '^' | '~' | '6' => 0x1e,
        '_' | '-' | '/' | '7' => 0x1f,
        '?' | '8' => 0x7f,
        _ => return None,
    })
}

/// Enter, Tab, Backspace and Escape.
fn control(byte: u8, held: u8, modes: Modes) -> Vec<u8> {
    const ESC: u8 = 0x1b;
    if modes.kitty & ALL_AS_ESCAPES != 0
        || (modes.kitty & DISAMBIGUATE != 0 && (held != 0 || byte == ESC))
    {
        return if held == 0 {
            format!("\x1b[{byte}u").into_bytes()
        } else {
            format!("\x1b[{byte};{}u", held + 1).into_bytes()
        };
    }
    if byte == b'\t' && held == SHIFT {
        return b"\x1b[Z".to_vec();
    }
    if modes.kitty == 0 && modes.modify_other_keys != 0 && held != 0 {
        return other_key(byte.into(), held);
    }
    let mut bytes = Vec::new();
    if held & ALT != 0 {
        bytes.push(ESC);
    }
    match (byte, held & CTRL != 0, held & SHIFT != 0) {
        (0x7f, true, _) => bytes.push(0x08),
        (b'\t', _, true) => bytes.extend_from_slice(b"\x1b[Z"),
        _ => bytes.push(byte),
    }
    bytes
}

/// xterm's form for a key that has no byte of its own.
fn other_key(code: u32, held: u8) -> Vec<u8> {
    format!("\x1b[27;{};{code}~", held + 1).into_bytes()
}

/// Arrows, Home, End, and F1 to F4.
fn cursor(letter: u8, held: u8, modes: Modes) -> Vec<u8> {
    let function = matches!(letter, b'P'..=b'S');
    // `CSI R` is how a terminal tells where its cursor is.
    if letter == b'R' && modes.kitty != 0 {
        return if held == 0 {
            b"\x1b[13~".to_vec()
        } else {
            format!("\x1b[13;{}~", held + 1).into_bytes()
        };
    }
    let letter = char::from(letter);
    if held != 0 {
        format!("\x1b[1;{}{letter}", held + 1).into_bytes()
    } else if modes.kitty == 0 && (function || modes.application_cursor) {
        format!("\x1bO{letter}").into_bytes()
    } else {
        format!("\x1b[{letter}").into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn sends(modes: Modes, keys: &[(&str, &str)]) {
        for (name, bytes) in keys {
            let sent = named(name, modes).unwrap_or_else(|| panic!("{name} is no key"));
            assert_eq!(
                String::from_utf8(sent).unwrap().escape_debug().to_string(),
                bytes.escape_debug().to_string(),
                "{name}"
            );
        }
    }

    #[test]
    fn keys_of_an_old_terminal() {
        sends(
            Modes::default(),
            &[
                ("enter", "\r"),
                ("Return", "\r"),
                ("esc", "\x1b"),
                ("tab", "\t"),
                ("shift+tab", "\x1b[Z"),
                ("space", " "),
                ("backspace", "\x7f"),
                ("ctrl+backspace", "\x08"),
                ("alt+backspace", "\x1b\x7f"),
                ("alt+enter", "\x1b\r"),
                ("delete", "\x1b[3~"),
                ("ctrl+delete", "\x1b[3;5~"),
                ("up", "\x1b[A"),
                ("ctrl+left", "\x1b[1;5D"),
                ("shift+alt+end", "\x1b[1;4F"),
                ("home", "\x1b[H"),
                ("pageup", "\x1b[5~"),
                ("f1", "\x1bOP"),
                ("shift+f1", "\x1b[1;2P"),
                ("f5", "\x1b[15~"),
                ("f12", "\x1b[24~"),
                ("a", "a"),
                ("A", "A"),
                ("shift+a", "A"),
                ("あ", "あ"),
                ("ctrl+c", "\x03"),
                ("ctrl-c", "\x03"),
                ("Ctrl+C", "\x03"),
                ("ctrl+space", "\0"),
                ("ctrl+-", "\x1f"),
                ("ctrl--", "\x1f"),
                ("ctrl+[", "\x1b"),
                ("alt+x", "\x1bx"),
                ("ctrl+alt+x", "\x1b\x18"),
                ("+", "+"),
                ("-", "-"),
                ("1", "1"),
            ],
        );
        for name in ["", "entr", "hyper+a", "ctrl+", "ctrl+ab", "f13", "\x1b"] {
            assert_eq!(named(name, Modes::default()), None, "{name:?}");
        }
    }

    #[test]
    fn arrows_follow_the_application_mode() {
        let modes = Modes {
            application_cursor: true,
            ..Modes::default()
        };
        sends(
            modes,
            &[
                ("up", "\x1bOA"),
                ("home", "\x1bOH"),
                ("ctrl+up", "\x1b[1;5A"),
                ("delete", "\x1b[3~"),
            ],
        );
    }

    #[test]
    fn keys_in_the_kitty_protocol() {
        let modes = |kitty| Modes {
            kitty,
            application_cursor: true,
            ..Modes::default()
        };
        sends(
            modes(DISAMBIGUATE),
            &[
                ("a", "a"),
                ("A", "A"),
                ("esc", "\x1b[27u"),
                ("enter", "\r"),
                ("shift+enter", "\x1b[13;2u"),
                ("tab", "\t"),
                ("shift+tab", "\x1b[9;2u"),
                ("backspace", "\x7f"),
                ("ctrl+c", "\x1b[99;5u"),
                ("ctrl+shift+c", "\x1b[99;6u"),
                ("alt+あ", "\x1b[12354;3u"),
                ("up", "\x1b[A"),
                ("f1", "\x1b[P"),
                ("f3", "\x1b[13~"),
                ("ctrl+f3", "\x1b[13;5~"),
            ],
        );
        sends(
            modes(DISAMBIGUATE | ALTERNATE_KEYS | ALL_AS_ESCAPES),
            &[
                ("a", "\x1b[97u"),
                ("A", "\x1b[97:65;2u"),
                ("enter", "\x1b[13u"),
            ],
        );
        sends(
            modes(ALL_AS_ESCAPES | ASSOCIATED_TEXT),
            &[
                ("a", "\x1b[97;1;97u"),
                ("A", "\x1b[97;2;65u"),
                ("ctrl+a", "\x1b[97;5u"),
            ],
        );
    }

    #[test]
    fn keys_with_modify_other_keys() {
        let modes = |modify_other_keys| Modes {
            modify_other_keys,
            ..Modes::default()
        };
        sends(
            modes(1),
            &[
                ("ctrl+c", "\x03"),
                ("ctrl+,", "\x1b[27;5;44~"),
                ("alt+x", "\x1bx"),
                ("shift+enter", "\x1b[27;2;13~"),
                ("enter", "\r"),
            ],
        );
        sends(
            modes(2),
            &[
                ("A", "A"),
                ("ctrl+c", "\x1b[27;5;99~"),
                ("ctrl+shift+c", "\x1b[27;6;67~"),
                ("shift+tab", "\x1b[Z"),
            ],
        );
    }

    #[test]
    fn a_paste_cannot_end_itself() {
        let bracketed = Modes {
            bracketed_paste: true,
            ..Modes::default()
        };
        let sly = "a\x1b[201~\r\nrm -rf\x1b\x1b[201~[201~\u{9b}201~\n\tb\x03";
        let pasted = String::from_utf8(paste(sly, bracketed)).unwrap();
        assert_eq!(
            pasted,
            "\x1b[200~a[201~\nrm -rf[201~[201~201~\n\tb\x1b[201~"
        );
        assert_eq!(paste("a\r\nb\nc\rd\x1b", Modes::default()), b"a\rb\rc\rd");
    }
}
