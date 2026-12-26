//! What an agent's Normal mode makes of the keys that were passed on to it:
//! whether it waits for more of a command, which is then its key and not the
//! app's, and whether the command leads into Insert mode. The hub tells the
//! latter too, but later than the next key may come.

use crate::key::{Code, Key};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Next {
    /// A command, or the motion of an operator.
    #[default]
    Command,
    /// Any one key: after `f`, `r`, a mark, `iw`'s `i`.
    Any,
    Register,
    AfterG,
    /// A line of its own, so many characters long: after `/` and `:`.
    Line(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Operator {
    /// Typed twice it takes the line: `dd`, `guu`.
    key: char,
    /// Insert mode follows: `c`.
    inserts: bool,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Commands {
    next: Next,
    operator: Option<Operator>,
    counted: bool,
    /// A register was named, for the command that follows.
    named: bool,
    /// The kind of Visual mode it is in.
    visual: Option<char>,
}

impl Commands {
    /// For a text field whose Visual mode is known: `v`, `V` or none.
    pub fn within(visual: Option<char>) -> Self {
        Self {
            visual,
            ..Self::default()
        }
    }

    /// The next key belongs to a command under way.
    pub fn waits(&self) -> bool {
        self.next != Next::Command || self.operator.is_some() || self.counted || self.named
    }

    /// The next key is a character, whatever it means otherwise.
    pub fn waits_for_any(&self) -> bool {
        matches!(self.next, Next::Any | Next::Register)
    }

    /// What is typed is text, in a line of its own.
    pub fn in_line(&self) -> bool {
        matches!(self.next, Next::Line(_))
    }

    /// Follows a key that was passed on. True when it leads into Insert
    /// mode.
    pub fn pass(&mut self, key: Key) -> bool {
        match self.next {
            Next::Command => self.command(key),
            Next::Any if key.is(Code::Esc) => self.give_up(),
            Next::Any => self.done(),
            Next::Register if key.is(Code::Esc) => self.give_up(),
            Next::Register => {
                self.next = Next::Command;
                self.named = true;
                false
            }
            Next::AfterG => self.after_g(key),
            Next::Line(length) => self.line(key, length),
        }
    }

    fn command(&mut self, key: Key) -> bool {
        if key.is(Code::Esc) {
            self.visual = None;
            return self.give_up();
        }
        let Some(c) = key.text() else {
            return self.done();
        };
        match c {
            '1'..='9' => {
                self.counted = true;
                return false;
            }
            '0' if self.counted => return false,
            '"' => return self.wait(Next::Register),
            'f' | 'F' | 't' | 'T' | '\'' | '`' | '[' | ']' | 'z' | 'Z' => {
                return self.wait(Next::Any);
            }
            'g' => return self.wait(Next::AfterG),
            '/' | '?' | ':' => return self.wait(Next::Line(0)),
            _ => {}
        }
        if let Some(operator) = self.operator {
            return match c {
                c if c == operator.key => self.done(),
                'i' | 'a' => self.wait(Next::Any),
                // They only say what the motion takes along.
                'v' | 'V' => false,
                _ => self.done(),
            };
        }
        if let Some(kind) = self.visual {
            return match c {
                'i' | 'a' | 'r' => {
                    if c == 'r' {
                        self.visual = None;
                    }
                    self.wait(Next::Any)
                }
                'v' | 'V' => {
                    self.visual = (c != kind).then_some(c);
                    self.done()
                }
                'c' | 'C' | 's' | 'S' | 'R' | 'I' | 'A' => self.insert(),
                'd' | 'D' | 'x' | 'X' | 'y' | 'Y' | '<' | '>' | '=' | '~' | 'u' | 'U' | 'J'
                | 'p' | 'P' => {
                    self.visual = None;
                    self.done()
                }
                _ => self.done(),
            };
        }
        match c {
            'i' | 'I' | 'a' | 'A' | 'o' | 'O' | 's' | 'S' | 'C' | 'R' => self.insert(),
            'd' | 'y' | '<' | '>' | '=' | 'c' => self.operate(c),
            'v' | 'V' => {
                self.visual = Some(c);
                self.done()
            }
            'r' | 'm' => self.wait(Next::Any),
            _ => self.done(),
        }
    }

    fn after_g(&mut self, key: Key) -> bool {
        if key.is(Code::Esc) {
            return self.give_up();
        }
        self.next = Next::Command;
        match key.text() {
            Some('i' | 'I') if self.operator.is_none() && self.visual.is_none() => self.insert(),
            Some(c @ ('u' | 'U' | '~' | 'q' | 'w'))
                if self.operator.is_none() && self.visual.is_none() =>
            {
                self.operate(c)
            }
            Some('r' | '\'' | '`') => self.wait(Next::Any),
            _ => self.done(),
        }
    }

    fn line(&mut self, key: Key, length: usize) -> bool {
        let length = match key.code {
            Code::Esc => return self.give_up(),
            Code::Char('c') if key.ctrl => return self.give_up(),
            Code::Enter => return self.done(),
            Code::Backspace if length == 0 => return self.give_up(),
            Code::Backspace => length - 1,
            Code::Char('u') if key.ctrl => 0,
            Code::Char(_) if key.text().is_some() => length + 1,
            _ => length,
        };
        self.wait(Next::Line(length))
    }

    fn wait(&mut self, next: Next) -> bool {
        self.next = next;
        false
    }

    fn operate(&mut self, key: char) -> bool {
        self.operator = Some(Operator {
            key,
            inserts: key == 'c',
        });
        self.counted = false;
        self.named = false;
        false
    }

    /// The command is complete.
    fn done(&mut self) -> bool {
        if self.operator.is_some_and(|operator| operator.inserts) {
            return self.insert();
        }
        self.give_up()
    }

    fn insert(&mut self) -> bool {
        *self = Self::default();
        true
    }

    fn give_up(&mut self) -> bool {
        *self = Self {
            visual: self.visual,
            ..Self::default()
        };
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::key;

    /// Whether the last key led into Insert mode, and whether the agent
    /// waits for more after it.
    fn after(keys: &str) -> (bool, bool) {
        let mut commands = Commands::default();
        let mut inserts = false;
        for key in key::parse(keys).unwrap() {
            inserts = commands.pass(key);
        }
        (inserts, commands.waits())
    }

    const DONE: (bool, bool) = (false, false);
    const WAITS: (bool, bool) = (false, true);
    const INSERT: (bool, bool) = (true, false);

    #[test]
    fn a_command_under_way_waits_for_its_rest() {
        for keys in [
            "d", "3", "10", "\"", "\"a", "\"ad", "d2", "di", "f", "df", "r", "g", "gU", "z", "'",
            "m", "y", ">", "/", ":", "dv", "vi", "[", "ct",
        ] {
            assert_eq!(after(keys), WAITS, "{keys}");
        }
    }

    #[test]
    fn a_complete_command_leaves_the_next_key_free() {
        for keys in [
            "dw",
            "dd",
            "d<Space>",
            "f<Space>",
            "r<Space>",
            "di<Space>",
            "3j",
            "0",
            "\"ayy",
            "guu",
            "gUU",
            "gUw",
            "gg",
            "dgg",
            "zt",
            "x",
            "p",
            "<C-r>",
            "d<Esc>",
            "c<Esc>",
            "f<Esc>",
            "3<Esc>",
            "ci<Esc>",
            "ma",
            "2d3w",
            "<CR>",
            "/foo<CR>",
            "d/foo<CR>",
            ":w<CR>",
            "/<Esc>",
            "/a<BS><BS>",
            "v",
            "viw",
            "vd",
            "vy",
            "vV",
            "vf<Space>",
        ] {
            assert_eq!(after(keys), DONE, "{keys}");
        }
    }

    #[test]
    fn what_leads_into_insert_mode_is_known_at_once() {
        for keys in [
            "i",
            "I",
            "a",
            "A",
            "o",
            "O",
            "s",
            "S",
            "C",
            "R",
            "gi",
            "gI",
            "cw",
            "cc",
            "ciw",
            "ct<Space>",
            "c3w",
            "c/foo<CR>",
            "3i",
            "vc",
            "vjs",
            "V<Esc>i",
            "vdi",
            "vvi",
            "vVVi",
            "\"_cc",
            "cgg",
        ] {
            assert_eq!(after(keys), INSERT, "{keys}");
        }
    }

    #[test]
    fn a_line_of_its_own_is_text_until_it_ends() {
        let mut commands = Commands::default();
        for key in key::parse("/if<Space>dd").unwrap() {
            assert!(!commands.pass(key));
            assert!(commands.in_line());
        }
        commands.pass(Code::Enter.into());
        assert!(!commands.in_line());
    }
}
