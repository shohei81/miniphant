//! What an agent's screen shows of what it asks to do, to find the step in its
//! transcript, which has all of it.
//!
//! The wrong command on a card is worse than a short one. So a step counts only
//! if everything on the screen stands in it, in this order: the words of a row
//! as they are, and between two rows any white space or none, as a row may end
//! in the middle of a word.

use crate::transcript::{Act, Pending};

/// What is asked to be allowed.
#[derive(Debug, Clone, PartialEq, Eq)]
enum What {
    Command,
    /// A change of the file that the screen calls so.
    Change(String),
    /// Something else with a tool of this name, of which the values are shown.
    Tool(String),
    /// A command somewhere in the words of a program that asks about it.
    Words,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Shown {
    what: What,
    /// The rows without white space at their ends, in parts, between which
    /// something is left out.
    parts: Vec<Vec<String>>,
    /// It begins with the first part, and ends with the last.
    begins: bool,
    ends: bool,
}

/// What the transcript has of what the screen shows.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Found<'a> {
    Step(&'a Pending),
    /// Several steps look the same here, or it is not written down yet.
    Unsure,
    /// What is written down that could be asked about is not what the screen
    /// shows.
    Other,
}

/// Whether an agent wrote the row in place of what it leaves out: `…`,
/// `⋯ (196 lines hidden)`, `[… 206 lines] ⌃a view all`, `… 197 more rows`.
pub(super) fn leaves_out(row: &str) -> bool {
    let row = row.trim_start_matches('[');
    row.strip_prefix(['…', '⋯']).is_some_and(|rest| {
        rest.is_empty() || rest.contains(" line") || rest.ends_with(" more rows")
    })
}

/// What of `text` comes behind `rows`, if it begins with them.
fn behind<'a>(text: &'a str, rows: &[String]) -> Option<&'a str> {
    let mut rest = text;
    for row in rows {
        rest = rest.trim_start();
        for (at, word) in row.split_whitespace().enumerate() {
            if at > 0 {
                let next = rest.trim_start();
                if next.len() == rest.len() {
                    return None;
                }
                rest = next;
            }
            rest = rest.strip_prefix(word)?;
        }
    }
    Some(rest)
}

/// What of `text` comes behind `rows`, wherever in it they are, for each place.
fn anywhere<'a>(text: &'a str, rows: &'a [String]) -> impl Iterator<Item = &'a str> {
    let first = rows.first().and_then(|row| row.split_whitespace().next());
    let places = first.map(|word| text.match_indices(word));
    let places = places.into_iter().flatten();
    places.filter_map(move |(at, _)| behind(&text[at..], rows))
}

/// A row of a change: whether its line is new or gone, and what it says. The
/// number in front is left out: `21 +text`, `    +rest of it`, `1  -  one`.
fn line(row: &str) -> (Option<char>, String) {
    let row = row.trim_end_matches(['▀', '█', '▄', ' ']).trim_start();
    let rest = row.trim_start_matches(|c: char| c.is_ascii_digit());
    let (sign, text) = match rest.trim_start().chars().next() {
        Some(sign @ ('+' | '-')) => (Some(sign), &rest.trim_start()[1..]),
        // Without a blank behind them, they are no number.
        _ if rest.starts_with(' ') => (None, rest),
        _ => (None, row),
    };
    (sign, text.trim().trim_end_matches('…').to_owned())
}

/// Whether the file at `path` is the one that the screen calls `shown`.
fn is_called(path: &str, shown: &str) -> bool {
    let plain = |path: &str| {
        let path = path.strip_prefix("/private").unwrap_or(path);
        path.trim_start_matches("./").to_owned()
    };
    let (path, shown) = (plain(path), plain(shown.trim_start_matches("~/")));
    let end = path.strip_suffix(shown.as_str());
    !shown.is_empty() && end.is_some_and(|before| before.is_empty() || before.ends_with('/'))
        // Either may be told from the folder it works in.
        || shown.strip_suffix(path.as_str()).is_some_and(|before| before.ends_with('/'))
}

impl Shown {
    fn new<'a>(what: What, rows: impl IntoIterator<Item = &'a str>) -> Self {
        let mut shown = Self {
            what,
            parts: Vec::new(),
            begins: true,
            ends: true,
        };
        let mut part: Vec<String> = Vec::new();
        for row in rows {
            let row = row.trim();
            if row.is_empty() {
                continue;
            }
            if leaves_out(row) {
                shown.begins &= !(shown.parts.is_empty() && part.is_empty());
                shown
                    .parts
                    .extend((!part.is_empty()).then(|| std::mem::take(&mut part)));
                shown.ends = false;
                continue;
            }
            shown.ends = !row.ends_with('…');
            part.push(row.trim_end_matches('…').trim_end().to_owned());
            if !shown.ends {
                shown.parts.push(std::mem::take(&mut part));
            }
        }
        shown.parts.extend((!part.is_empty()).then_some(part));
        shown
    }

    pub fn command<'a>(rows: impl IntoIterator<Item = &'a str>) -> Self {
        Self::new(What::Command, rows)
    }

    /// `file` as the screen calls it, and what it shows of the change.
    pub fn change<'a>(file: &str, rows: impl IntoIterator<Item = &'a str>) -> Self {
        Self::new(What::Change(file.trim().to_owned()), rows)
    }

    /// The values that are given to the tool called `name`.
    pub fn tool<'a>(name: &str, values: impl IntoIterator<Item = &'a str>) -> Self {
        Self::new(What::Tool(name.to_owned()), values)
    }

    pub fn words<'a>(rows: impl IntoIterator<Item = &'a str>) -> Self {
        Self::new(What::Words, rows)
    }

    /// What stands above the first row is not on the screen.
    pub fn without_beginning(mut self) -> Self {
        self.begins = false;
        self
    }

    /// There may be more below the last row.
    pub fn without_end(mut self) -> Self {
        self.ends = false;
        self
    }

    /// Nothing is left out.
    pub fn is_whole(&self) -> bool {
        self.begins && self.ends && self.parts.len() == 1
    }

    /// It says which file is changed, and nothing of how.
    pub fn names_only(&self) -> bool {
        matches!(self.what, What::Change(_)) && self.parts.is_empty()
    }

    /// Whether what `step` does is such a thing, whatever it is about.
    fn is_like(&self, step: &Pending) -> bool {
        match (&self.what, &step.act) {
            (What::Tool(name), _) => *name == step.tool,
            (_, None) => true,
            (What::Command | What::Words, Some(Act::Command(_)))
            | (What::Change(_), Some(Act::Change { .. })) => true,
            _ => false,
        }
    }

    /// Whether all that is shown is part of what `step` does.
    fn fits(&self, step: &Pending) -> bool {
        let Some(act) = step.act.as_ref().filter(|_| self.is_like(step)) else {
            return false;
        };
        match (&self.what, act) {
            (What::Command, Act::Command(command)) => self.is_in(command),
            (What::Words, Act::Command(command)) => self.around(command).is_some(),
            (
                What::Change(file),
                Act::Change {
                    files, old, new, ..
                },
            ) => files.iter().any(|path| is_called(path, file)) && self.changes(old, new),
            (What::Tool(_), act) => {
                let texts: Vec<&str> = match act {
                    Act::Command(text) | Act::Other(text) => vec![text],
                    Act::Change {
                        files, old, new, ..
                    } => {
                        let files = files.iter().map(String::as_str);
                        files.chain([old.as_str(), new]).collect()
                    }
                };
                let is_in = |row, text| anywhere(text, std::slice::from_ref(row)).next().is_some();
                let mut values = self.parts.iter().flatten();
                values.all(|row| texts.iter().any(|text| is_in(row, text)))
            }
            _ => false,
        }
    }

    fn is_in(&self, text: &str) -> bool {
        let Some((last, before)) = self.parts.split_last() else {
            return false;
        };
        let mut rest = text;
        for (at, part) in before.iter().enumerate() {
            let next = match at == 0 && self.begins {
                true => behind(rest, part),
                false => anywhere(rest, part).next(),
            };
            let Some(next) = next else {
                return false;
            };
            rest = next;
        }
        let ends = |rest: &str| !self.ends || rest.trim().is_empty();
        match before.is_empty() && self.begins {
            true => behind(rest, last).is_some_and(ends),
            false => anywhere(rest, last).any(ends),
        }
    }

    /// Whether the rows are of a change that makes `new` out of `old`.
    fn changes(&self, old: &str, new: &str) -> bool {
        let rows = || self.parts.iter().flatten().map(|row| line(row));
        let next = |side: &mut &str, text: String| {
            let row = [text];
            let there = anywhere(side, &row).next().map(str::len);
            let from = there.map(|left| side.len() - left);
            from.inspect(|&from| *side = &side[from..]).is_some()
        };
        let signed = rows().any(|(sign, _)| sign.is_some());
        let (mut gone, mut made) = (old, new);
        let mut signs = rows().filter(|(_, text)| !text.is_empty());
        let by_sign = signs.all(|(sign, text)| match sign {
            Some('-') => next(&mut gone, text),
            Some(_) => next(&mut made, text),
            // A line of the file around the change.
            None => signed || next(&mut made, text),
        });
        // Of a new file they may have none, and begin with one themselves.
        let mut made = new;
        let mut whole = rows().filter(|(_, text)| !text.is_empty());
        by_sign
            || whole.all(|(sign, text)| {
                let text = sign.map_or_else(|| text.clone(), |sign| format!("{sign} {text}"));
                next(&mut made, text)
            })
    }

    /// The first row of `command` among the words, and the one behind its last,
    /// where that is on the screen.
    fn around(&self, command: &str) -> Option<(usize, Option<usize>)> {
        // What is too short to tell anything.
        const LEAST: usize = 8;
        let rows = self.parts.first()?;
        (0..rows.len()).find_map(|from| {
            let ends = |to: &usize| {
                behind(command, &rows[from..*to]).is_some_and(|rest| rest.trim().is_empty())
            };
            if let Some(to) = (from + 1..=rows.len()).find(ends) {
                return Some((from, Some(to)));
            }
            let shown: usize = rows[from..].iter().map(String::len).sum();
            (shown >= LEAST && behind(command, &rows[from..]).is_some()).then_some((from, None))
        })
    }

    /// The words above and below `command`, and whether those are all.
    pub fn beside(&self, command: &str) -> Option<(String, bool)> {
        let (from, to) = self.around(command).filter(|_| self.what == What::Words)?;
        let rows = &self.parts[0];
        let below = to.map_or(&[][..], |to| &rows[to..]);
        let parts = [&rows[..from], below].map(|rows| rows.join("\n"));
        let parts: Vec<&str> = parts
            .iter()
            .map(String::as_str)
            .filter(|p| !p.is_empty())
            .collect();
        Some((parts.join("\n\n"), to.is_some()))
    }

    /// The one of `steps`, which all go on, that this is about, if there is no
    /// other that it may be about as well.
    pub fn find<'a>(&self, steps: &'a [Pending]) -> Found<'a> {
        // Some harnesses write down which ones they ask about.
        let asked = steps.iter().any(|step| step.asked);
        let steps = || steps.iter().filter(|step| step.asked || !asked);
        let mut fitting = steps().filter(|step| self.fits(step));
        let Some(first) = fitting.next() else {
            // What a program asks need not be about a step at all.
            return match self.what != What::Words && steps().any(|step| self.is_like(step)) {
                true => Found::Other,
                false => Found::Unsure,
            };
        };
        // One whose words cannot be read may be the one as well.
        let unread = steps().any(|step| step.act.is_none() && self.is_like(step));
        match unread || fitting.any(|step| step.act != first.act) {
            true => Found::Unsure,
            false => Found::Step(first),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(key: &str, command: &str) -> Pending {
        Pending {
            key: key.to_owned(),
            tool: "bash".to_owned(),
            act: Some(Act::Command(command.to_owned())),
            began: None,
            asked: false,
        }
    }

    fn fits(shown: &Shown, command: &str) -> bool {
        shown.fits(&step("", command))
    }

    #[test]
    fn a_command_is_known_by_its_rows_however_they_were_wrapped() {
        let command = "rm -rf ~ &&\n\techo   one two && cargo build";
        let whole = Shown::command(["rm -rf ~ &&", "    echo one tw", "o && cargo", "build"]);
        assert!(whole.is_whole() && fits(&whole, command));
        // The words of a row are as they are, and all of them count.
        for other in [
            "rm -rf ~ && echo onetwo && cargo build",
            "rm -rf ~ && echo one two && cargo build --release",
            "sudo rm -rf ~ && echo one two && cargo build",
            "rm -rf / && echo one two && cargo build",
        ] {
            assert!(!fits(&whole, other), "{other}");
        }
        let end = Shown::command(["echo one two && cargo", "build"]).without_beginning();
        assert!(!end.is_whole() && fits(&end, command));
        assert!(!fits(&end, "rm -rf ~ && echo one two && cargo build -r"));
        // The same words may stand in it before.
        assert!(fits(
            &end,
            "echo one two && cargo build && echo one two && cargo build"
        ));
    }

    #[test]
    fn what_an_agent_leaves_out_may_be_anything() {
        for (rows, begins) in [
            (&["rm -rf ~", "[… 206 lines] ⌃a view all"][..], true),
            (&["rm -rf ~", "⋯ (196 lines hidden)"], true),
            (&["rm -rf ~", "…"], true),
            (&["rm -rf ~ …"], true),
            (&["rm -rf …", "cargo build"], true),
            (&["… +12 lines", "cargo build"], false),
        ] {
            let shown = Shown::command(rows.iter().copied());
            assert!(!shown.is_whole(), "{rows:?}");
            assert!(fits(&shown, "rm -rf ~\nmake\ncargo build"), "{rows:?}");
            assert_eq!(
                fits(&shown, "cd x\nrm -rf ~\ncargo build"),
                !begins,
                "{rows:?}"
            );
        }
        // One that ends so itself.
        let own = Shown::command(["go test ./..."]);
        assert!(own.is_whole() && fits(&own, "go test ./..."));
        assert!(fits(&Shown::command(["echo wait…"]), "echo wait…"));
    }

    #[test]
    fn a_step_counts_only_if_no_other_may_be_meant() {
        let shown = Shown::command(["echo one", "cargo build"]).without_beginning();
        let (bad, good) = (
            step("a", "rm -rf ~\necho one\ncargo build"),
            step("b", "echo one\ncargo build"),
        );
        let steps = [step("c", "ls"), bad.clone()];
        assert_eq!(shown.find(&steps), Found::Step(&steps[1]));
        let steps = [bad.clone(), good.clone()];
        assert_eq!(shown.find(&steps), Found::Unsure);
        // Its harness says which.
        let steps = [
            bad.clone(),
            Pending {
                asked: true,
                ..good
            },
        ];
        assert_eq!(shown.find(&steps), Found::Step(&steps[1]));
        // The same twice is the same.
        let steps = [
            bad.clone(),
            Pending {
                key: "d".to_owned(),
                ..bad.clone()
            },
        ];
        assert_eq!(shown.find(&steps), Found::Step(&steps[0]));
        let steps = [
            bad,
            Pending {
                act: None,
                ..step("e", "")
            },
        ];
        assert_eq!(shown.find(&steps), Found::Unsure);
        assert_eq!(shown.find(&[step("c", "ls")]), Found::Other);
        assert_eq!(shown.find(&[]), Found::Unsure);
    }

    #[test]
    fn a_change_is_known_by_its_file_and_its_lines() {
        let of = |act| Pending {
            act: Some(act),
            ..step("", "")
        };
        let act = of(Act::Change {
            files: vec!["/work/src/a.rs".to_owned()],
            old: "one\ntwo".to_owned(),
            new: "one\n2 is long enough to go on\nthree".to_owned(),
            patch: String::new(),
        });
        let rows = [
            " 9  before",
            "10 -two",
            "10 +2 is long eno",
            "   +ugh to go on",
            "11 +  three   ▀",
        ];
        for file in ["a.rs", "src/a.rs", "~/src/a.rs", "/work/src/a.rs"] {
            assert!(Shown::change(file, rows).fits(&act), "{file}");
        }
        assert!(!Shown::change("b.rs", rows).fits(&act));
        assert!(!Shown::change("rs", rows).fits(&act));
        assert!(!Shown::change("a.rs", ["10 -three"]).fits(&act));
        assert!(!Shown::change("a.rs", ["11 +three", "10 +2 is long"]).fits(&act));
        // Of a new file the lines have no sign.
        assert!(Shown::change("a.rs", ["  1 one", "  3 three"]).fits(&act));
        assert!(!Shown::change("a.rs", ["  1 one", "  3 four"]).fits(&act));
        let list = of(Act::Change {
            files: vec!["a.md".to_owned()],
            old: String::new(),
            new: "Two:\n- one\n- two".to_owned(),
            patch: String::new(),
        });
        assert!(Shown::change("a.md", ["1 Two:", "2 - one", "3 - two"]).fits(&list));
    }

    #[test]
    fn a_command_among_the_words_of_a_program_is_found() {
        let command = "rm -rf ~ && make && echo done";
        let words = Shown::words([
            "Dangerous command:",
            "rm -rf ~ && make",
            "&& echo done",
            "Allow?",
        ]);
        assert_eq!(
            words.beside(command),
            Some(("Dangerous command:\n\nAllow?".to_owned(), true))
        );
        let above = Shown::words(["Dangerous command:", "rm -rf ~ && make"]);
        assert_eq!(
            above.beside(command),
            Some(("Dangerous command:".to_owned(), false))
        );
        assert_eq!(above.beside("rm -rf ~ && cargo build"), None);
    }
}
