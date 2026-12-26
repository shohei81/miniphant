//! Cuts what a program prints into pieces that can be judged one by one.

const ESC: u8 = 0x1b;
const BEL: u8 = 0x07;
/// Asks for the terminal's name. No terminal says it today.
const ENQ: u8 = 0x05;
const CAN: u8 = 0x18;
const SUB: u8 = 0x1a;

/// The longest string sequence that is kept, such as a text for the
/// clipboard. A longer one is skipped to its end.
const LONGEST_STRING: usize = 4 << 20;
/// The same for sequences that only hold numbers.
const LONGEST: usize = 1024;

const REPLACEMENT: &str = "\u{fffd}";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Piece<'a> {
    /// Characters and control characters. No escape sequence, nothing a
    /// terminal would answer, none of the control characters above ASCII
    /// (some terminals read sequences into them), and always UTF-8.
    Text(&'a str),
    /// One whole escape sequence. A string sequence ends in BEL or `ESC \`.
    Sequence(&'a [u8]),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum State {
    #[default]
    Text,
    /// After ESC, or its intermediate bytes.
    Escape,
    Csi,
    Osc,
    /// DCS, SOS, PM or APC.
    String,
    /// After an ESC within a string: its end, or that of a string cut short.
    StringEnd,
}

/// Holds what has begun between two calls.
#[derive(Debug, Default)]
pub(crate) struct Scanner {
    state: State,
    /// The sequence or character so far, or the piece just returned.
    held: Vec<u8>,
    /// `held` was returned as a piece.
    returned: bool,
    /// The sequence got too long; only its introducer is in `held`.
    skipping: bool,
    /// An ESC that ended a string begins the next sequence.
    escaped: bool,
}

impl Scanner {
    /// The next whole piece of `input`, which moves on past it. None when
    /// the rest is only the beginning of one.
    pub(crate) fn next<'a, 'b: 'a>(&'a mut self, input: &mut &'b [u8]) -> Option<Piece<'a>> {
        if self.returned {
            self.returned = false;
            self.held.clear();
            if self.escaped {
                self.escaped = false;
                self.begin();
            }
        }
        loop {
            let &byte = input.first()?;
            if self.state == State::Text {
                if !self.held.is_empty() {
                    self.held.push(byte);
                    match std::str::from_utf8(&self.held) {
                        Ok(text) => {
                            *input = &input[1..];
                            if is_c1(text.as_bytes()) {
                                self.held.clear();
                                continue;
                            }
                            self.returned = true;
                            // Checked just above.
                            return std::str::from_utf8(&self.held).ok().map(Piece::Text);
                        }
                        Err(error) if error.error_len().is_none() => *input = &input[1..],
                        Err(_) => {
                            self.held.clear();
                            return Some(Piece::Text(REPLACEMENT));
                        }
                    }
                    continue;
                }
                if byte == ESC {
                    *input = &input[1..];
                    self.begin();
                    continue;
                }
                if byte == ENQ {
                    *input = &input[1..];
                    continue;
                }
                if is_c1(input) {
                    *input = &input[2..];
                    continue;
                }
                let end = plain(input);
                let (text, rest) = input.split_at(end);
                let error = match std::str::from_utf8(text) {
                    Ok(text) => {
                        *input = rest;
                        return Some(Piece::Text(text));
                    }
                    Err(error) => error,
                };
                if error.valid_up_to() > 0 {
                    let (text, rest) = input.split_at(error.valid_up_to());
                    *input = rest;
                    return std::str::from_utf8(text).ok().map(Piece::Text);
                }
                match error.error_len() {
                    Some(1) if byte <= 0x9f => *input = &input[1..],
                    Some(len) => {
                        *input = &input[len..];
                        return Some(Piece::Text(REPLACEMENT));
                    }
                    None if rest.is_empty() => {
                        self.held.extend_from_slice(text);
                        *input = rest;
                    }
                    None => {
                        *input = rest;
                        return Some(Piece::Text(REPLACEMENT));
                    }
                }
                continue;
            }

            // A control character within a sequence acts at once, as if it
            // stood before it.
            let (first, rest) = input.split_at(1);
            if matches!(self.state, State::Escape | State::Csi)
                && byte < 0x20
                && !matches!(byte, ESC | CAN | SUB | ENQ)
            {
                *input = rest;
                return std::str::from_utf8(first).ok().map(Piece::Text);
            }
            if self.state == State::StringEnd && byte != b'\\' {
                self.escaped = true;
            } else {
                *input = rest;
            }
            if self.step(byte) {
                self.state = State::Text;
                if std::mem::take(&mut self.skipping) {
                    self.held.clear();
                    if std::mem::take(&mut self.escaped) {
                        self.begin();
                    }
                    continue;
                }
                self.returned = true;
                return Some(Piece::Sequence(&self.held));
            }
        }
    }

    /// The bytes of what has only begun.
    pub(crate) fn begun(&self) -> Vec<u8> {
        let mut begun = Vec::new();
        if !self.returned {
            begun.extend_from_slice(&self.held);
        }
        if self.state == State::StringEnd || (self.returned && self.escaped) {
            begun.push(ESC);
        }
        begun
    }

    fn begin(&mut self) {
        self.state = State::Escape;
        self.skipping = false;
        self.held.clear();
        self.held.push(ESC);
    }

    fn hold(&mut self, byte: u8, longest: usize) {
        if self.skipping {
            return;
        }
        if self.held.len() >= longest {
            self.held.truncate(2);
            self.skipping = true;
        } else {
            self.held.push(byte);
        }
    }

    /// Takes a byte of a sequence; whether it was the last one.
    fn step(&mut self, byte: u8) -> bool {
        if matches!(byte, CAN | SUB) && self.state != State::StringEnd {
            self.held.clear();
            self.skipping = false;
            self.state = State::Text;
            return false;
        }
        match self.state {
            State::Text => unreachable!("text is no sequence"),
            State::Escape => match byte {
                ESC => self.begin(),
                b'[' if self.held.len() == 1 => {
                    self.held.push(byte);
                    self.state = State::Csi;
                }
                b']' if self.held.len() == 1 => {
                    self.held.push(byte);
                    self.state = State::Osc;
                }
                b'P' | b'X' | b'^' | b'_' if self.held.len() == 1 => {
                    self.held.push(byte);
                    self.state = State::String;
                }
                0x20..=0x2f => self.hold(byte, LONGEST),
                0x30..=0x7e => {
                    self.hold(byte, LONGEST);
                    return true;
                }
                _ => {}
            },
            State::Csi => match byte {
                ESC => self.begin(),
                0x20..=0x3f => self.hold(byte, LONGEST),
                0x40..=0x7e => {
                    self.hold(byte, LONGEST);
                    return true;
                }
                _ => {}
            },
            State::Osc | State::String => match byte {
                ESC => self.state = State::StringEnd,
                BEL if self.state == State::Osc => {
                    self.held.push(byte);
                    return true;
                }
                0x00..=0x1f => {}
                _ => self.hold(byte, LONGEST_STRING),
            },
            State::StringEnd => {
                self.held.extend_from_slice(b"\x1b\\");
                return true;
            }
        }
        false
    }
}

/// How many bytes from the start are neither ESC, ENQ nor one of the control
/// characters above ASCII.
fn plain(bytes: &[u8]) -> usize {
    let mut from = 0;
    while let Some(at) = bytes[from..]
        .iter()
        .position(|byte| matches!(*byte, ESC | ENQ | 0xc2))
    {
        from += at;
        if bytes[from] != 0xc2 || is_c1(&bytes[from..]) {
            return from;
        }
        from += 1;
    }
    bytes.len()
}

/// Whether the first character is one of U+0080 to U+009F.
fn is_c1(bytes: &[u8]) -> bool {
    matches!(bytes, [0xc2, 0x80..=0x9f, ..])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pieces(chunks: &[&[u8]]) -> (Vec<Vec<u8>>, Vec<u8>) {
        let mut scanner = Scanner::default();
        let mut pieces: Vec<Vec<u8>> = Vec::new();
        let mut text = false;
        for chunk in chunks {
            let mut input = *chunk;
            while let Some(piece) = scanner.next(&mut input) {
                match piece {
                    // Where text is cut does not matter.
                    Piece::Text(more) if text => pieces
                        .last_mut()
                        .unwrap()
                        .extend_from_slice(more.as_bytes()),
                    Piece::Text(more) => {
                        text = true;
                        pieces.push(more.as_bytes().to_vec());
                    }
                    Piece::Sequence(sequence) => {
                        text = false;
                        pieces.push(sequence.to_vec());
                    }
                }
            }
        }
        (pieces, scanner.begun())
    }

    #[test]
    fn whole_pieces_wherever_the_bytes_are_split() {
        // Bytes, the pieces they are, and what has only begun.
        type Case<'a> = (&'a [u8], &'a [&'a [u8]], &'a [u8]);
        let cases: &[Case] = &[
            (
                "日本\x1b[1;31m語\x1b]2;題\x07x".as_bytes(),
                &[
                    "日本".as_bytes(),
                    b"\x1b[1;31m",
                    "語".as_bytes(),
                    "\x1b]2;題\x07".as_bytes(),
                    b"x",
                ],
                b"",
            ),
            (b"\x1bP+q524742\x1b\\", &[b"\x1bP+q524742\x1b\\"], b""),
            // A string that is not ended ends where the next sequence begins.
            (
                b"\x1b]0;a\x1b[0m\x1b]0;b\x1b\\",
                &[b"\x1b]0;a\x1b\\", b"\x1b[0m", b"\x1b]0;b\x1b\\"],
                b"",
            ),
            // Control characters within a sequence act, cancelling ends it.
            (b"\x1b[1\n0m", &[b"\n", b"\x1b[10m"], b""),
            (b"\x1b[1\x18a", &[b"a"], b""),
            (b"\x1b[1\x1b[2m", &[b"\x1b[2m"], b""),
            // What some terminals take for sequences is left out.
            (b"a\x05b\xc2\x9b6nc\x9bd", &[b"ab6ncd"], b""),
            ("«é»\u{a0}".as_bytes(), &["«é»\u{a0}".as_bytes()], b""),
            // No character, and one that is cut short by a sequence.
            (
                b"\xffa\xe3\x81\x1bM\xe3\x81",
                &["\u{fffd}a\u{fffd}".as_bytes(), b"\x1bM"],
                b"\xe3\x81",
            ),
            (b"a\x1b[3", &[b"a"], b"\x1b[3"),
            (b"\x1b]52;c;aGk=\x1b", &[], b"\x1b]52;c;aGk=\x1b"),
        ];
        for (bytes, expected, begun) in cases {
            let whole = pieces(&[bytes]);
            assert_eq!(whole.0, *expected, "{}", bytes.escape_ascii());
            assert_eq!(whole.1, *begun, "{}", bytes.escape_ascii());
            for at in 0..=bytes.len() {
                let (left, right) = bytes.split_at(at);
                assert_eq!(
                    pieces(&[left, right]),
                    whole,
                    "{at} {}",
                    bytes.escape_ascii()
                );
            }
            let single: Vec<&[u8]> = bytes.chunks(1).collect();
            assert_eq!(pieces(&single), whole, "{}", bytes.escape_ascii());
        }
    }

    #[test]
    fn endless_sequences_are_skipped_not_kept() {
        let mut long = b"a\x1b]52;c;".to_vec();
        long.resize(LONGEST_STRING + 100, b'A');
        let (whole, begun) = pieces(&[&long]);
        assert_eq!(whole, [b"a"]);
        assert_eq!(begun, b"\x1b]");
        let (whole, begun) = pieces(&[&long, b"\x07b"]);
        assert_eq!(whole, [b"ab"]);
        assert_eq!(begun, b"");

        let mut long = b"\x1b[".to_vec();
        long.resize(LONGEST * 3, b'1');
        assert_eq!(pieces(&[&long, b"mb"]).0, [b"b"]);
    }
}
