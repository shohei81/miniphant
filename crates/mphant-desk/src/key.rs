//! Keys, and how they are written: `<C-w>v`, `<leader>ff`, `<D-Left>`. The
//! configuration may also write a chord as `ctrl+w` or `cmd+left`.

use std::fmt;

use unicode_segmentation::UnicodeSegmentation;

/// A key press. A character has the shift already in it: `A`, not shift and
/// `a`. It is the key's character on a Latin layout, whatever input method
/// is on, so the app's keys work while the user writes Japanese.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Key {
    pub code: Code,
    pub ctrl: bool,
    pub alt: bool,
    /// Only with keys that are no characters.
    pub shift: bool,
    /// Command on a Mac, Super elsewhere.
    pub cmd: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Code {
    Char(char),
    Enter,
    Esc,
    Tab,
    Backspace,
    Delete,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    /// `F1` to `F24`.
    F(u8),
}

impl From<Code> for Key {
    fn from(code: Code) -> Self {
        Self {
            code,
            ctrl: false,
            alt: false,
            shift: false,
            cmd: false,
        }
    }
}

impl From<char> for Key {
    fn from(c: char) -> Self {
        Code::Char(c).into()
    }
}

impl Key {
    pub fn ctrl(c: char) -> Self {
        Self {
            ctrl: true,
            ..c.into()
        }
    }

    /// The one form of keys that are the same: `<C-[>` is `<Esc>`, as in
    /// every terminal, and a character has no shift of its own.
    pub(crate) fn canonical(mut self) -> Self {
        if let Code::Char(c) = self.code {
            self.shift = false;
            if c == '[' && self.ctrl && !self.alt && !self.cmd {
                return Code::Esc.into();
            }
        }
        self
    }

    /// The character it types, when it types one.
    pub(crate) fn text(self) -> Option<char> {
        match self.code {
            Code::Char(c) if !self.ctrl && !self.alt && !self.cmd => Some(c),
            _ => None,
        }
    }

    pub(crate) fn is(self, code: Code) -> bool {
        self == code.into()
    }

    /// Whether it can be the app's everywhere without taking away what the
    /// user writes with.
    pub(crate) fn is_chord(self) -> bool {
        self.ctrl || self.alt || self.cmd || self.shift || matches!(self.code, Code::F(_))
    }
}

/// Reads keys as the configuration writes them: `<C-w>v`, `ctrl+w`,
/// `cmd+shift+left`, or the name of one key such as `space`.
/// None when a key in it is not known.
pub fn parse(text: &str) -> Option<Vec<Key>> {
    read(text, None).ok()
}

/// As [`parse`], with a key for `<leader>`. Fails with the piece that is no
/// key.
pub(crate) fn read(text: &str, leader: Option<Key>) -> Result<Vec<Key>, String> {
    if text == " " {
        return Ok(vec![' '.into()]);
    }
    if text.chars().count() > 1
        && let Some(code) = named(text)
    {
        return Ok(vec![code.into()]);
    }
    let mut keys = Vec::new();
    for piece in text.split_whitespace() {
        match chord(piece)? {
            Some(key) => keys.push(key),
            None => vim(piece, leader, &mut keys)?,
        }
    }
    if keys.is_empty() {
        return Err(text.into());
    }
    Ok(keys)
}

#[derive(Default, Clone, Copy)]
struct Held {
    ctrl: bool,
    alt: bool,
    shift: bool,
    cmd: bool,
}

impl Held {
    /// The key a name stands for while these are held.
    fn key(self, name: &str) -> Option<Key> {
        let mut chars = name.chars();
        let code = match (chars.next()?, chars.next()) {
            (c, None) => Code::Char(match c {
                c if self.shift => shifted(c),
                // `<C-W>` and `cmd+L` are written so and mean no shift.
                c if self.ctrl || self.cmd => c.to_ascii_lowercase(),
                c => c,
            }),
            _ => match named(name)? {
                Code::Char(c) if self.shift => Code::Char(shifted(c)),
                code => code,
            },
        };
        let key = Key {
            code,
            ctrl: self.ctrl,
            alt: self.alt,
            shift: self.shift,
            cmd: self.cmd,
        };
        Some(key.canonical())
    }
}

/// `ctrl+shift+left`; none when the piece is not written this way.
fn chord(piece: &str) -> Result<Option<Key>, String> {
    let (held, name) = match piece.strip_suffix("++") {
        Some(held) => (held, "+"),
        None => match piece.rsplit_once('+') {
            Some((held, name)) if !name.is_empty() => (held, name),
            _ => return Ok(None),
        },
    };
    let mut keys = Held::default();
    for name in held.split('+') {
        match name.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => keys.ctrl = true,
            "alt" | "option" | "opt" => keys.alt = true,
            "shift" => keys.shift = true,
            "cmd" | "command" | "super" => keys.cmd = true,
            _ => return Ok(None),
        }
    }
    keys.key(name).map(Some).ok_or_else(|| piece.into())
}

fn vim(piece: &str, leader: Option<Key>, keys: &mut Vec<Key>) -> Result<(), String> {
    let mut rest = piece;
    while let Some(c) = rest.chars().next() {
        if c == '<'
            && let Some((name, after)) = angled(rest)
        {
            let key = if name.eq_ignore_ascii_case("leader") {
                leader
            } else {
                in_angles(name)
            };
            keys.push(key.ok_or_else(|| format!("<{name}>"))?);
            rest = after;
        } else {
            keys.push(c.into());
            rest = &rest[c.len_utf8()..];
        }
    }
    Ok(())
}

/// The name in `<…>` and what follows; none for a `<` that is one itself.
fn angled(text: &str) -> Option<(&str, &str)> {
    let end = text.find('>')?;
    // `<C->>`
    let end = if text[..end].ends_with('-') && text[end + 1..].starts_with('>') {
        end + 1
    } else {
        end
    };
    let name = &text[1..end];
    let is_name = name.starts_with(|c: char| c.is_ascii_alphabetic());
    is_name.then(|| (name, &text[end + 1..]))
}

fn in_angles(name: &str) -> Option<Key> {
    let mut held = Held::default();
    let mut rest = name;
    while let Some(after) = rest.get(1..)
        && let Some(after) = after.strip_prefix('-')
        && !after.is_empty()
    {
        match rest.as_bytes()[0].to_ascii_uppercase() {
            b'C' => held.ctrl = true,
            b'S' => held.shift = true,
            b'M' | b'A' => held.alt = true,
            b'D' | b'T' => held.cmd = true,
            _ => return None,
        }
        rest = after;
    }
    if rest == name && rest.chars().count() == 1 {
        return None;
    }
    held.key(rest)
}

fn named(name: &str) -> Option<Code> {
    let name = name.to_ascii_lowercase();
    Some(match name.as_str() {
        "cr" | "enter" | "return" => Code::Enter,
        "esc" | "escape" => Code::Esc,
        "tab" => Code::Tab,
        "bs" | "backspace" => Code::Backspace,
        "del" | "delete" => Code::Delete,
        "up" | "arrow_up" => Code::Up,
        "down" | "arrow_down" => Code::Down,
        "left" | "arrow_left" => Code::Left,
        "right" | "arrow_right" => Code::Right,
        "home" => Code::Home,
        "end" => Code::End,
        "pageup" | "page_up" => Code::PageUp,
        "pagedown" | "page_down" => Code::PageDown,
        "space" => Code::Char(' '),
        "lt" => Code::Char('<'),
        "bar" => Code::Char('|'),
        "bslash" | "backslash" => Code::Char('\\'),
        "plus" => Code::Char('+'),
        "minus" => Code::Char('-'),
        "equal" => Code::Char('='),
        "comma" => Code::Char(','),
        "period" => Code::Char('.'),
        "slash" => Code::Char('/'),
        "semicolon" => Code::Char(';'),
        "quote" | "apostrophe" => Code::Char('\''),
        "backquote" | "grave_accent" => Code::Char('`'),
        "bracket_left" | "left_bracket" => Code::Char('['),
        "bracket_right" | "right_bracket" => Code::Char(']'),
        _ => {
            if let Some(digit) = name.strip_prefix("digit_") {
                return digit.parse().ok().map(Code::Char);
            }
            if let Some(letter) = name.strip_prefix("key_") {
                return letter.parse().ok().map(Code::Char);
            }
            let number = name.strip_prefix('f')?.parse().ok()?;
            return (1..=24).contains(&number).then_some(Code::F(number));
        }
    })
}

/// What shift makes of a character on a US keyboard.
fn shifted(c: char) -> char {
    const PLAIN: &str = "1234567890-=[]\\;',./`";
    const SHIFTED: &str = "!@#$%^&*()_+{}|:\"<>?~";
    PLAIN
        .find(c)
        .and_then(|at| SHIFTED[at..].chars().next())
        .unwrap_or_else(|| c.to_ascii_uppercase())
}

/// As Vim writes it: `<C-w>`, `A`, `<Space>`, `<D-Left>`.
impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut shift = self.shift;
        let mut buffer = [0; 4];
        let held = self.ctrl || self.alt || self.cmd;
        let name: &str = match self.code {
            Code::Char(' ') => "Space",
            Code::Char('<') => "lt",
            Code::Char(c) if !held => return write!(f, "{c}"),
            Code::Char(c) => {
                shift = c.is_ascii_uppercase();
                c.to_ascii_lowercase().encode_utf8(&mut buffer)
            }
            Code::Enter => "CR",
            Code::Esc => "Esc",
            Code::Tab => "Tab",
            Code::Backspace => "BS",
            Code::Delete => "Del",
            Code::Up => "Up",
            Code::Down => "Down",
            Code::Left => "Left",
            Code::Right => "Right",
            Code::Home => "Home",
            Code::End => "End",
            Code::PageUp => "PageUp",
            Code::PageDown => "PageDown",
            Code::F(_) => "F",
        };
        f.write_str("<")?;
        for (held, letter) in [
            (self.cmd, "D-"),
            (self.ctrl, "C-"),
            (self.alt, "M-"),
            (shift, "S-"),
        ] {
            if held {
                f.write_str(letter)?;
            }
        }
        f.write_str(name)?;
        if let Code::F(number) = self.code {
            write!(f, "{number}")?;
        }
        f.write_str(">")
    }
}

/// As keys are drawn: `␣an`, and `⌃w v` on a Mac, `^w v` elsewhere.
pub fn symbols(keys: &[Key], signs: Signs) -> String {
    let mut drawn = String::new();
    let mut was_wide = false;
    for key in keys {
        let (symbol, is_wide) = key.symbol(signs);
        if !drawn.is_empty() && (was_wide || is_wide) {
            drawn.push(' ');
        }
        drawn.push_str(&symbol);
        was_wide = is_wide;
    }
    drawn
}

impl Key {
    /// And whether it stands apart from its neighbours: a chord, or a word.
    fn symbol(self, signs: Signs) -> (String, bool) {
        if signs.words {
            return (self.in_words(signs.mac), true);
        }
        let mut shift = self.shift;
        let is_chord = self.ctrl || self.alt || self.cmd;
        let mut name = String::new();
        let word = match self.code {
            Code::Char(' ') => "␣",
            Code::Char(c) if is_chord => {
                shift = c.is_uppercase();
                name.extend(c.to_lowercase());
                ""
            }
            Code::Char(c) => {
                name.push(c);
                ""
            }
            Code::Enter => "↩",
            Code::Esc => "esc",
            Code::Tab => "⇥",
            Code::Backspace => "⌫",
            Code::Delete => "⌦",
            Code::Up => "↑",
            Code::Down => "↓",
            Code::Left => "←",
            Code::Right => "→",
            Code::Home => "home",
            Code::End => "end",
            Code::PageUp => "pgup",
            Code::PageDown => "pgdn",
            Code::F(number) => {
                name = format!("F{number}");
                ""
            }
        };
        name.push_str(word);
        let is_wide = is_chord || shift || name.chars().count() > 1;
        let marks = if signs.mac {
            ["⌃", "⌥", "⇧", "⌘"]
        } else {
            ["^", "Alt+", "⇧", "Super+"]
        };
        let held: String = [self.ctrl, self.alt, shift, self.cmd]
            .into_iter()
            .zip(marks)
            .filter_map(|(held, mark)| held.then_some(mark))
            .collect();
        (held + &name, is_wide)
    }
}

/// How keys are drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Signs {
    pub mac: bool,
    /// As menus and keyboards have them, `Ctrl+Shift+P` and `⇧⌘P`, rather than
    /// as short as can be.
    pub words: bool,
}

impl Key {
    fn in_words(self, mac: bool) -> String {
        let is_chord = self.ctrl || self.alt || self.cmd;
        let shift = self.shift || is_chord && matches!(self.code, Code::Char('A'..='Z'));
        let mut name = String::new();
        let mut hold = |held: bool, on_a_mac: &str, elsewhere: &str| {
            if held {
                name.push_str(if mac { on_a_mac } else { elsewhere });
            }
        };
        hold(self.ctrl, "⌃", "Ctrl+");
        hold(self.alt, "⌥", "Alt+");
        hold(shift, "⇧", "Shift+");
        hold(self.cmd, "⌘", "Super+");
        match self.code {
            Code::Char(' ') => name.push_str("Space"),
            Code::Char(c) if is_chord => name.push(c.to_ascii_uppercase()),
            Code::Char(c) => name.push(c),
            Code::Enter if mac => name.push_str(if is_chord || shift { "↩" } else { "Return" }),
            Code::Enter => name.push_str("Enter"),
            Code::Esc => name.push_str("Esc"),
            Code::Tab => name.push_str("Tab"),
            Code::Backspace => name.push_str(if mac { "⌫" } else { "Backspace" }),
            Code::Delete => name.push_str(if mac { "⌦" } else { "Delete" }),
            Code::Up => name.push('↑'),
            Code::Down => name.push('↓'),
            Code::Left => name.push('←'),
            Code::Right => name.push('→'),
            Code::Home => name.push_str("Home"),
            Code::End => name.push_str("End"),
            Code::PageUp => name.push_str("Page Up"),
            Code::PageDown => name.push_str("Page Down"),
            Code::F(number) => name.push_str(&format!("F{number}")),
        }
        name
    }
}

/// What stands around keys in a sentence until it is said.
const CAP: [char; 2] = ['\u{e000}', '\u{e001}'];

/// Keys in symbols, to put into a sentence.
pub(crate) fn capped(symbols: &str) -> String {
    format!("{}{symbols}{}", CAP[0], CAP[1])
}

/// The sentence, and where the keys stand in it: from, and up to but not
/// including, in characters (grapheme clusters).
pub(crate) fn uncapped(text: &str) -> (String, Vec<(u32, u32)>) {
    let mut plain = String::with_capacity(text.len());
    let mut keys = Vec::new();
    let mut from = 0;
    for piece in text.split_inclusive(CAP) {
        let end = piece.chars().next_back();
        plain.push_str(piece.trim_end_matches(CAP));
        let at = || plain.graphemes(true).count() as u32;
        if end == Some(CAP[0]) {
            from = at();
        } else if end == Some(CAP[1]) {
            keys.push((from, at()));
        }
    }
    (plain, keys)
}

pub(crate) fn written(keys: &[Key]) -> String {
    keys.iter().map(Key::to_string).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round(text: &str) -> String {
        written(&parse(text).unwrap_or_else(|| panic!("{text} is not read")))
    }

    #[test]
    fn keys_are_written_as_in_vim_and_as_chords() {
        assert_eq!(round("<C-w>v"), "<C-w>v");
        assert_eq!(round("<c-W>V"), "<C-w>V");
        assert_eq!(round("ctrl+w"), "<C-w>");
        assert_eq!(round("cmd+left"), "<D-Left>");
        assert_eq!(round("super+shift+arrow_left"), "<D-S-Left>");
        assert_eq!(round("ctrl+shift+o"), "<C-S-o>");
        assert_eq!(round("<C-S-o>"), "<C-S-o>");
        assert_eq!(round("cmd+shift+]"), "<D-}>");
        assert_eq!(round("space"), "<Space>");
        assert_eq!(round("ctrl+a v"), "<C-a>v");
        assert_eq!(round("<S-Tab>"), "<S-Tab>");
        assert_eq!(round("F5"), "<F5>");
        assert_eq!(round("ctrl++"), "<C-+>");
    }

    #[test]
    fn keys_are_drawn_in_symbols() {
        let drawn = |text: &str, mac| symbols(&parse(text).unwrap(), Signs { mac, words: false });
        for (keys, mac, linux) in [
            ("<Space>an", "␣an", "␣an"),
            ("<C-w>v", "⌃w v", "^w v"),
            ("<C-w><C-v>", "⌃w ⌃v", "^w ^v"),
            ("<Space><Tab><Tab>", "␣⇥⇥", "␣⇥⇥"),
            ("cmd+shift+left", "⇧⌘←", "⇧Super+←"),
            ("<C-S-o>", "⌃⇧o", "^⇧o"),
            ("<A-p>", "⌥p", "Alt+p"),
            ("g<Esc>x", "g esc x", "g esc x"),
            ("G", "G", "G"),
        ] {
            assert_eq!(drawn(keys, true), mac);
            assert_eq!(drawn(keys, false), linux);
        }
    }

    #[test]
    fn the_signs_that_resize_windows_are_keys_too() {
        for text in ["<C-w>>", "<C-w>+", "<C-w>-", "<C-w>=", "<C->>"] {
            assert_eq!(round(text), text);
        }
        assert_eq!(round("<C-w><"), "<C-w><lt>");
        assert_eq!(round("<C-w><lt>"), "<C-w><lt>");
    }

    #[test]
    fn a_piece_that_is_no_key_is_named() {
        assert_eq!(read("<C-w><foo>", None), Err("<foo>".into()));
        assert_eq!(read("ctrl+foo", None), Err("ctrl+foo".into()));
        assert_eq!(read("<leader>x", None), Err("<leader>".into()));
        assert!(read("", None).is_err());
        assert_eq!(
            read("<Leader>x", Some(' '.into())),
            Ok(vec![' '.into(), 'x'.into()])
        );
    }

    #[test]
    fn keys_are_found_in_a_sentence() {
        let text = format!("が終了。{} か {}", capped("␣bu"), capped("⌘d"));
        let (plain, keys) = uncapped(&text);
        assert_eq!(plain, "が終了。␣bu か ⌘d");
        assert_eq!(keys, [(4, 7), (10, 12)]);
        assert_eq!(uncapped("plain"), ("plain".into(), vec![]));
    }

    #[test]
    fn ctrl_and_the_bracket_are_escape() {
        assert_eq!(Key::ctrl('[').canonical(), Code::Esc.into());
        assert_eq!(round("<C-[>"), "<Esc>");
    }
}
