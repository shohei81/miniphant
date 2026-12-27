//! Which sequences a program expects an answer to, and the answers.
//!
//! A terminal of the hub is shown by several emulators or by none, so the
//! program is answered here, once, and the emulators never see the question.
//! They do not see either what would make them send something by themselves,
//! or what [`crate::Screen`] cannot show and so could not draw again.

use std::borrow::Cow;

use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::term::TermMode;
use alacritty_terminal::vte::ansi::NamedColor;

use crate::CursorShape;
use crate::redraw::{cursor_style, sgr};
use crate::vt::{COLOR_REPORTS, SIZE_REPORTS, Vt};

/// A cell in pixels, for programs that ask: nothing here knows the font.
const CELL: (usize, usize) = (8, 16);

/// Appends the answer to `sequence`, if it is a question, to `answer`, and
/// returns what is left of it to act on and to show.
pub(crate) fn sift<'a>(vt: &mut Vt, sequence: &'a [u8], answer: &mut Vec<u8>) -> Cow<'a, [u8]> {
    const NOTHING: Cow<'static, [u8]> = Cow::Borrowed(&[]);
    match sequence {
        b"\x1bZ" => {
            answer.extend_from_slice(DEVICE);
            NOTHING
        }
        [_, b'[', body @ .., last] => csi(vt, sequence, body, *last, answer),
        [_, b']', ..] => osc(vt, sequence, answer),
        [_, b'P', body @ .., _, _] => {
            dcs(vt, body, answer);
            NOTHING
        }
        [_, b'X' | b'^' | b'_', _, ..] => NOTHING,
        _ => Cow::Borrowed(sequence),
    }
}

/// A VT220 with colours.
const DEVICE: &[u8] = b"\x1b[?62;22c";
/// The terminal this one is made of: programs know what to expect of it.
const VERSION: &[u8] = b"\x1b[>0;2600;1c";
const UNIT: &[u8] = b"\x1bP!|00000000\x1b\\";

fn csi<'a>(
    vt: &mut Vt,
    sequence: &'a [u8],
    body: &[u8],
    last: u8,
    answer: &mut Vec<u8>,
) -> Cow<'a, [u8]> {
    let (private, body) = match body {
        [first @ 0x3c..=0x3f, rest @ ..] => (*first, rest),
        _ => (0, body),
    };
    let numbers = body
        .iter()
        .position(|byte| (0x20..=0x2f).contains(byte))
        .unwrap_or(body.len());
    let (numbers, intermediates) = body.split_at(numbers);
    let first = number(numbers.split(|byte| *byte == b';').next());
    let mut say = |text: String| answer.extend_from_slice(text.as_bytes());

    match (private, intermediates, last) {
        (0, b"", b'c') if first == 0 => answer.extend_from_slice(DEVICE),
        (b'>', b"", b'c') if first == 0 => answer.extend_from_slice(VERSION),
        (b'=', b"", b'c') if first == 0 => answer.extend_from_slice(UNIT),
        (_, b"", b'c') => {}
        (0, b"", b'n') => match first {
            5 => say("\x1b[0n".into()),
            6 => {
                let (row, column) = cursor(vt);
                say(format!("\x1b[{row};{column}R"));
            }
            _ => {}
        },
        (b'?', b"", b'n') => match first {
            6 => {
                let (row, column) = cursor(vt);
                say(format!("\x1b[?{row};{column};1R"));
            }
            996 => answer.extend_from_slice(appearance(vt.dark)),
            _ => {}
        },
        (0, b"$", b'p') => {
            let mode = vt.term.mode();
            let state = match first {
                4 => on(mode.contains(TermMode::INSERT)),
                20 => on(mode.contains(TermMode::LINE_FEED_NEW_LINE)),
                _ => 0,
            };
            say(format!("\x1b[{first};{state}$y"));
        }
        (b'?', b"$", b'p') => say(format!("\x1b[?{first};{}$y", private_mode(vt, first))),
        (b'?', b"", b'u') => say(format!("\x1b[?{}u", vt.keyboard_flags())),
        (b'?', b"", b'm') => {
            if first == 4 {
                say(format!("\x1b[>4;{}m", vt.modify_other_keys));
            }
        }
        (b'>', b"", b'q') => {
            if first == 0 {
                say(format!(
                    "\x1bP>|miniphant {}\x1b\\",
                    env!("CARGO_PKG_VERSION")
                ));
            }
        }
        (0, b"", b't') => {
            let (rows, columns) = (vt.term.screen_lines(), vt.term.columns());
            let (width, height) = (columns * CELL.0, rows * CELL.1);
            match first {
                11 => say("\x1b[1t".into()),
                13 => say("\x1b[3;0;0t".into()),
                14 => say(format!("\x1b[4;{height};{width}t")),
                15 => say(format!("\x1b[5;{height};{width}t")),
                16 => say(format!("\x1b[6;{};{}t", CELL.1, CELL.0)),
                18 => say(format!("\x1b[8;{rows};{columns}t")),
                19 => say(format!("\x1b[9;{rows};{columns}t")),
                // The titles put aside and back.
                22 | 23 => return Cow::Borrowed(sequence),
                // The others move and resize the window, or ask for the
                // title, which is no safe thing to type into a program.
                _ => {}
            }
        }
        // Reports without an answer here, and printing.
        (0, b"", b'x' | b'i')
        | (0, b"*", b'y')
        | (0, b"$", b'w' | b'u')
        | (0, b"&", b'u')
        | (b'?', b"", b'S' | b'i') => {}
        (0, b"!", b'p') => {
            vt.soft_reset();
            return Cow::Borrowed(sequence);
        }
        (b'?', b"", b'h' | b'l') => {
            // An emulator would report these by itself. The colours are
            // reported by `Screen::set_dark`.
            let own = |mode: &[u8]| matches!(number(Some(mode)), COLOR_REPORTS | SIZE_REPORTS);
            let modes = || numbers.split(|byte| *byte == b';');
            if !modes().any(own) {
                return Cow::Borrowed(sequence);
            }
            if modes().any(|mode| number(Some(mode)) == COLOR_REPORTS) {
                vt.color_reports = last == b'h';
            }
            let others: Vec<&[u8]> = modes().filter(|mode| !own(mode)).collect();
            if !others.is_empty() {
                let mut rest = b"\x1b[?".to_vec();
                rest.extend_from_slice(&others.join(&b';'));
                rest.push(last);
                return Cow::Owned(rest);
            }
        }
        _ => return Cow::Borrowed(sequence),
    }
    Cow::Borrowed(&[])
}

/// What tells a program whether the terminal is dark.
pub(crate) fn appearance(dark: bool) -> &'static [u8] {
    if dark {
        b"\x1b[?997;1n"
    } else {
        b"\x1b[?997;2n"
    }
}

fn number(digits: Option<&[u8]>) -> u16 {
    digits
        .unwrap_or_default()
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .fold(0, |number: u16, digit| {
            number
                .saturating_mul(10)
                .saturating_add(u16::from(digit - b'0'))
        })
}

/// Counted from 1, and within the scroll region in origin mode.
fn cursor(vt: &Vt) -> (usize, usize) {
    let point = vt.grid().cursor.point;
    let mut row = point.line.0 as usize;
    if vt.term.mode().contains(TermMode::ORIGIN) {
        row = row.saturating_sub(vt.region.start);
    }
    (row + 1, point.column.0 + 1)
}

/// How DECRPM puts it.
fn on(on: bool) -> u8 {
    if on { 1 } else { 2 }
}

/// 0 for a mode this terminal does not have, whatever its emulators do.
fn private_mode(vt: &Vt, mode: u16) -> u8 {
    let flag = match mode {
        1 => TermMode::APP_CURSOR,
        6 => TermMode::ORIGIN,
        7 => TermMode::LINE_WRAP,
        25 => TermMode::SHOW_CURSOR,
        66 => TermMode::APP_KEYPAD,
        1000 => TermMode::MOUSE_REPORT_CLICK,
        1002 => TermMode::MOUSE_DRAG,
        1003 => TermMode::MOUSE_MOTION,
        1004 => TermMode::FOCUS_IN_OUT,
        1005 => TermMode::UTF8_MOUSE,
        1006 => TermMode::SGR_MOUSE,
        2004 => TermMode::BRACKETED_PASTE,
        12 => return on(vt.blink == Some(true)),
        47 | 1047 | 1049 => return on(vt.alternate),
        1007 => return on(vt.switched.get(&mode) != Some(&false)),
        2026 => return on(vt.updating),
        COLOR_REPORTS => return on(vt.color_reports),
        _ => return 0,
    };
    on(vt.term.mode().contains(flag))
}

fn osc<'a>(vt: &Vt, sequence: &'a [u8], answer: &mut Vec<u8>) -> Cow<'a, [u8]> {
    let (body, end) = match sequence {
        [_, _, body @ .., 0x07] => (body, &b"\x07"[..]),
        [_, _, body @ .., _, _] => (body, &b"\x1b\\"[..]),
        _ => return Cow::Borrowed(sequence),
    };
    let mut parts = body.split(|byte| *byte == b';');
    let code = parts.next().unwrap_or_default();
    let mut rest = Vec::new();
    let mut keep = |code: &[u8], value: &[u8]| {
        rest.extend_from_slice(b"\x1b]");
        rest.extend_from_slice(code);
        rest.push(b';');
        rest.extend_from_slice(value);
        rest.extend_from_slice(end);
    };
    let mut say = |code: &str, index: usize| {
        let [r, g, b] = color(vt, index);
        answer.extend_from_slice(
            format!("\x1b]{code};rgb:{r:02x}{r:02x}/{g:02x}{g:02x}/{b:02x}{b:02x}").as_bytes(),
        );
        answer.extend_from_slice(end);
    };

    match code {
        // The clipboard is nobody's to read, and pictures cannot be kept.
        b"52" if body.ends_with(b";?") => return Cow::Borrowed(&[]),
        b"1337" => return Cow::Borrowed(&[]),
        b"21" if body.windows(2).any(|pair| pair == b"=?") => return Cow::Borrowed(&[]),
        b"22" if parts.next().is_some_and(|value| value.starts_with(b"?")) => {
            return Cow::Borrowed(&[]);
        }
        b"99" if body.windows(3).any(|part| part == b"p=?") => return Cow::Borrowed(&[]),
        _ if !body.contains(&b'?') => return Cow::Borrowed(sequence),
        b"4" | b"5" => {
            // A pair for each colour there is. Each comes out longer than it
            // was, so an endless list must not be followed.
            for _ in 0..256 {
                let (Some(index), Some(value)) = (parts.next(), parts.next()) else {
                    break;
                };
                let number = number(Some(index));
                if value != b"?" {
                    keep(code, &[index, value].join(&b';'));
                } else if code == b"4" && number < 256 && !index.is_empty() {
                    say(&format!("4;{number}"), number.into());
                }
            }
        }
        b"10" | b"11" | b"12" | b"13" | b"14" | b"15" | b"16" | b"17" | b"18" | b"19" => {
            // Each further value is for the next colour, up to the last one.
            for (code, value) in (number(Some(code))..=19).zip(parts) {
                if value != b"?" {
                    keep(code.to_string().as_bytes(), value);
                } else if code <= 12 {
                    let index = NamedColor::Foreground as usize + usize::from(code - 10);
                    say(&code.to_string(), index);
                }
            }
        }
        _ => return Cow::Borrowed(sequence),
    }
    Cow::Owned(rest)
}

/// What the terminal's colour is, as far as programs need to know: the one
/// a program set, else the usual one.
fn color(vt: &Vt, index: usize) -> [u8; 3] {
    const NAMED: [[u8; 3]; 16] = [
        [0x00, 0x00, 0x00],
        [0xcd, 0x00, 0x00],
        [0x00, 0xcd, 0x00],
        [0xcd, 0xcd, 0x00],
        [0x00, 0x00, 0xee],
        [0xcd, 0x00, 0xcd],
        [0x00, 0xcd, 0xcd],
        [0xe5, 0xe5, 0xe5],
        [0x7f, 0x7f, 0x7f],
        [0xff, 0x00, 0x00],
        [0x00, 0xff, 0x00],
        [0xff, 0xff, 0x00],
        [0x5c, 0x5c, 0xff],
        [0xff, 0x00, 0xff],
        [0x00, 0xff, 0xff],
        [0xff, 0xff, 0xff],
    ];
    const BACKGROUND: usize = NamedColor::Background as usize;
    if let Some(color) = vt.term.colors()[index] {
        return [color.r, color.g, color.b];
    }
    let level = |step: usize| if step == 0 { 0 } else { 55 + 40 * step as u8 };
    match index {
        0..16 => NAMED[index],
        16..232 => {
            let cube = index - 16;
            [level(cube / 36), level(cube / 6 % 6), level(cube % 6)]
        }
        232..=255 => [8 + 10 * (index - 232) as u8; 3],
        BACKGROUND if vt.dark => [0x15, 0x15, 0x17],
        BACKGROUND => [0xff; 3],
        // The cursor's is that of the text.
        _ => match vt.term.colors()[NamedColor::Foreground] {
            Some(color) => [color.r, color.g, color.b],
            None if vt.dark => [0xf5; 3],
            None => [0x0d; 3],
        },
    }
}

fn dcs(vt: &Vt, body: &[u8], answer: &mut Vec<u8>) {
    if let Some(names) = body.strip_prefix(b"+q") {
        for name in names.split(|byte| *byte == b';') {
            let value = match unhex(name).as_slice() {
                b"TN" | b"name" => "xterm-256color",
                b"Co" | b"colors" => "256",
                b"RGB" => "8",
                // How to fill the clipboard.
                b"Ms" => "\x1b]52;%p1%s;%p2%s\x07",
                _ => {
                    answer.extend_from_slice(b"\x1bP0+r");
                    answer.extend_from_slice(name);
                    answer.extend_from_slice(b"\x1b\\");
                    continue;
                }
            };
            answer.extend_from_slice(b"\x1bP1+r");
            answer.extend_from_slice(name);
            answer.push(b'=');
            for byte in value.bytes() {
                answer.extend_from_slice(format!("{byte:02X}").as_bytes());
            }
            answer.extend_from_slice(b"\x1b\\");
        }
    } else if let Some(setting) = body.strip_prefix(b"$q") {
        let value = match setting {
            b"m" => {
                let mut value = Vec::new();
                sgr(&mut value, &vt.grid().cursor.template);
                // Without the introducer.
                value.split_off(2)
            }
            b" q" => {
                let style = match (vt.shape, vt.blink) {
                    (CursorShape::Default, _) => 0,
                    (shape, blink) => cursor_style(shape, blink),
                };
                format!("{style} q").into_bytes()
            }
            b"r" => format!("{};{}r", vt.region.start + 1, vt.region.end).into_bytes(),
            _ => {
                answer.extend_from_slice(b"\x1bP0$r\x1b\\");
                return;
            }
        };
        answer.extend_from_slice(b"\x1bP1$r");
        answer.extend_from_slice(&value);
        answer.extend_from_slice(b"\x1b\\");
    }
}

fn unhex(digits: &[u8]) -> Vec<u8> {
    digits
        .chunks(2)
        .map_while(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
        .collect()
}
