//! The terminals of the demo, as bytes for an emulator. What was said stays;
//! only what stands at the end, such as the text field, is drawn again.

/// What a terminal shows: lines that stay, and those at its end that change.
#[derive(Clone, Default)]
pub(super) struct Picture {
    pub body: Vec<String>,
    pub end: Vec<String>,
    /// The line of `end` that has the cursor, behind its last letter.
    pub cursor: usize,
}

impl Picture {
    /// The last `count` lines, without colours.
    pub fn text(&self, count: usize) -> String {
        let lines: Vec<String> = self
            .body
            .iter()
            .chain(&self.end)
            .map(|line| plain(line))
            .collect();
        lines[lines.len().saturating_sub(count)..].join("\n")
    }

    /// The rows `end` takes on such a screen, the first and the last.
    pub fn area(&self, cols: u16, rows: u16) -> (u16, u16) {
        let end = height(&self.end, cols);
        let all = (height(&self.body, cols) + end).min(rows.into());
        (
            (all.saturating_sub(end)) as u16,
            all.saturating_sub(1) as u16,
        )
    }
}

/// What one device was shown of a terminal.
#[derive(Default)]
pub(super) struct Drawn {
    body: Vec<String>,
    cols: u16,
    /// How many rows the cursor is below the first that changes.
    below: usize,
}

impl Drawn {
    /// What takes the device from what it shows to `picture`.
    pub fn draw(&mut self, picture: &Picture, cols: u16) -> String {
        let goes_on = self.cols == cols && picture.body.starts_with(&self.body);
        let (mut out, new) = match goes_on {
            true => (
                up(self.below) + "\r\x1b[J",
                &picture.body[self.body.len()..],
            ),
            false => ("\x1bc".to_owned(), &picture.body[..]),
        };
        for line in new {
            out.push_str(line);
            out.push_str("\r\n");
        }
        out.push_str(&picture.end.join("\r\n"));
        let (before, after) = picture.end.split_at(picture.cursor);
        let column = width(&after[0]);
        self.below = height(before, cols) + column / usize::from(cols);
        // A letter wider than what is left of a row begins the next, which only
        // puts the cursor a little off.
        out.push_str(&up(
            height(&picture.end, cols).saturating_sub(self.below + 1)
        ));
        out.push_str(&format!("\x1b[{}G", column % usize::from(cols) + 1));
        if !goes_on {
            self.body.clear();
        }
        self.body.extend_from_slice(new);
        self.cols = cols;
        out
    }
}

fn up(rows: usize) -> String {
    match rows {
        0 => String::new(),
        rows => format!("\x1b[{rows}A"),
    }
}

fn height(lines: &[String], cols: u16) -> usize {
    let rows = |line: &String| width(line).div_ceil(usize::from(cols)).max(1);
    lines.iter().map(rows).sum()
}

/// Without what sets colours, the only escape sequences in a [`Picture`].
fn plain(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some((before, after)) = rest.split_once('\x1b') {
        out.push_str(before);
        rest = after.split_once('m').map_or("", |(_, after)| after);
    }
    out + rest
}

fn width(line: &str) -> usize {
    let wide = |c: char| {
        matches!(c, '\u{1100}'..='\u{115f}' | '\u{2e80}'..='\u{a4cf}' | '\u{ac00}'..='\u{d7a3}'
            | '\u{f900}'..='\u{faff}' | '\u{fe30}'..='\u{fe6f}' | '\u{ff00}'..='\u{ff60}'
            | '\u{ffe0}'..='\u{ffe6}' | '\u{1f300}'..='\u{1faff}' | '\u{20000}'..='\u{3fffd}')
    };
    plain(line).chars().map(|c| 1 + usize::from(wide(c))).sum()
}

/// What a person typed, taken apart.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Key {
    Char(char),
    Enter,
    Esc,
    Up,
    Down,
    Back,
    /// Ctrl and this letter.
    Ctrl(char),
}

pub(super) fn keys(bytes: &[u8]) -> Vec<Key> {
    let text = String::from_utf8_lossy(bytes);
    let mut chars = text.chars().peekable();
    let mut keys = Vec::new();
    while let Some(c) = chars.next() {
        keys.push(match c {
            '\x1b' => match chars.next_if(|c| matches!(c, '[' | 'O')) {
                None => Key::Esc,
                Some(_) => match chars.find(|c| matches!(c, '@'..='~')) {
                    Some('A') => Key::Up,
                    Some('B') => Key::Down,
                    // Others mean nothing here, such as those around a paste.
                    _ => continue,
                },
            },
            '\r' | '\n' => Key::Enter,
            '\x7f' | '\x08' => Key::Back,
            '\x01'..='\x1a' => Key::Ctrl((c as u8 + b'a' - 1) as char),
            c if c.is_control() => continue,
            c => Key::Char(c),
        });
    }
    keys
}

/// The bytes of a key as [`mphant_protocol::Command::Keys`] names it; none for
/// one the demo has no use for.
pub(super) fn named(key: &str) -> Vec<u8> {
    match key {
        "enter" => b"\r".to_vec(),
        "esc" | "escape" => b"\x1b".to_vec(),
        "up" => b"\x1b[A".to_vec(),
        "down" => b"\x1b[B".to_vec(),
        "backspace" => b"\x7f".to_vec(),
        "space" => b" ".to_vec(),
        key if key.chars().count() == 1 => key.into(),
        key => match key.strip_prefix("ctrl+").map(str::as_bytes) {
            Some(&[letter @ b'a'..=b'z']) => vec![letter - b'a' + 1],
            _ => Vec::new(),
        },
    }
}
