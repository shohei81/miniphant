//! What a blocked session asks, made out from its terminal screen.
//!
//! Harnesses draw their questions differently, but alike enough: a few
//! lines saying what it is about, then numbered choices (`❯ 1. Yes`), or a
//! `(y/n)` at the end, then perhaps a line of hints. Everything above a
//! horizontal rule or a box's edge belongs to the conversation before it.

use sha2::{Digest, Sha256};

use crate::{Choice, Question};

/// How many lines of a question's text are kept, the nearest the choices.
const MAX_TEXT_LINES: usize = 12;

/// How far below the last choice hint lines may run.
const MAX_FOOTER_LINES: usize = 4;

/// Reads the question at the end of `screen`, the terminal's text without
/// escape sequences. `None` when the screen shows nothing at all; a
/// question whose choices cannot be made out keeps the end of the screen as
/// its text and offers no choices.
pub fn read(screen: &str) -> Option<Question> {
    let screen = strip_ansi(screen);
    let mut lines: Vec<&str> = screen.lines().map(unframed).collect();
    while lines.last().is_some_and(|l| l.trim().is_empty()) {
        lines.pop();
    }
    if lines.is_empty() {
        return None;
    }
    let (top, choices) = numbered(&lines)
        .or_else(|| yes_no(&lines))
        .unwrap_or((lines.len(), Vec::new()));
    let text = above(&lines[..top]);
    let seen = fingerprint(&text, &choices);
    Some(Question {
        text,
        choices,
        seen,
    })
}

/// `screen` without escape sequences, so stray ones cannot break a choice:
/// CSI (`ESC [ ... letter`), OSC (`ESC ] ... BEL` or `ESC \`), and the rest
/// of the two-character escapes.
fn strip_ansi(screen: &str) -> String {
    let mut out = String::with_capacity(screen.len());
    let mut chars = screen.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        match chars.peek() {
            Some('[') => {
                chars.next();
                for n in chars.by_ref() {
                    if ('@'..='~').contains(&n) {
                        break;
                    }
                }
            }
            Some(']') => {
                chars.next();
                while let Some(n) = chars.next() {
                    if n == '\u{7}' {
                        break;
                    }
                    if n == '\u{1b}' {
                        if chars.peek() == Some(&'\\') {
                            chars.next();
                        }
                        break;
                    }
                }
            }
            // A two-character escape, e.g. `ESC ( B`.
            Some(_) => {
                chars.next();
            }
            None => {}
        }
    }
    out
}

/// The line without the edges of a box drawn around it.
fn unframed(line: &str) -> &str {
    let line = line.trim_end();
    let line = line.trim_start_matches(['│', '┃', '║', '▌', '▐']);
    line.trim_end_matches(['│', '┃', '║', '▌', '▐']).trim_end()
}

/// A line of nothing but rule or box-corner characters.
fn rule(line: &str) -> bool {
    let line = line.trim();
    line.chars().count() >= 3
        && line.chars().all(|c| {
            matches!(
                c,
                '─' | '━' | '═' | '╌' | '┄' | '-' | '_' | '╭' | '╮' | '╰' | '╯'
            ) || matches!(c, '┌' | '┐' | '└' | '┘' | '╔' | '╗' | '╚' | '╝' | ' ')
        })
}

/// The choices of one line: `1. Yes`, several apart by two spaces or more,
/// after a cursor mark on the chosen one. `None` unless the line starts
/// with one.
fn line_choices(line: &str) -> Option<Vec<(u32, String)>> {
    let rest = line
        .trim_start()
        .trim_start_matches(['❯', '›', '>', '▶', '→', '●', '○', '◯', '◉', '*'])
        .trim_start();
    let mut found = Vec::new();
    let mut rest = rest;
    loop {
        let (number, after) = choice_number(rest)?;
        // The label runs to the next choice set apart on the same line.
        let mut end = after.len();
        let mut next = None;
        let bytes = after.as_bytes();
        let mut i = 0;
        while i + 1 < bytes.len() {
            if bytes[i] == b' ' && bytes[i + 1] == b' ' {
                let gap = after[i..].trim_start();
                let gap = gap
                    .trim_start_matches(['❯', '›', '>', '▶', '→', '●', '○', '◯', '◉', '*'])
                    .trim_start();
                if choice_number(gap).is_some() {
                    end = i;
                    next = Some(gap);
                    break;
                }
            }
            i += 1;
        }
        let label = after[..end].trim();
        if label.is_empty() {
            return None;
        }
        found.push((number, label.to_owned()));
        match next {
            Some(gap) => rest = gap,
            None => return Some(found),
        }
    }
}

/// `3. ` or `3) ` at the start: the number, and what follows the space.
fn choice_number(text: &str) -> Option<(u32, &str)> {
    let digits = text.chars().take_while(char::is_ascii_digit).count();
    if !(1..=2).contains(&digits) {
        return None;
    }
    let number: u32 = text[..digits].parse().ok()?;
    let after = text[digits..]
        .strip_prefix(". ")
        .or_else(|| text[digits..].strip_prefix(") "))?;
    Some((number, after))
}

/// Numbered choices near the end: where they start, and them in order.
/// Lines under a choice indented further belong to it, as a description.
fn numbered(lines: &[&str]) -> Option<(usize, Vec<Choice>)> {
    let last = lines
        .iter()
        .rposition(|l| line_choices(l).is_some())
        .filter(|&at| lines.len() - 1 - at <= MAX_FOOTER_LINES)?;
    let mut top = last;
    let mut found = line_choices(lines[last])?;
    let mut at = last;
    while at > 0 {
        at -= 1;
        let line = lines[at];
        if line.trim().is_empty() {
            // Blank lines may sit between choices or under a description.
            continue;
        }
        if let Some(mut more) = line_choices(line) {
            more.append(&mut found);
            found = more;
            top = at;
        } else if indent(line) > indent(lines[top]) + 2 {
            // A description of the choice above it, it is not the question.
            continue;
        } else {
            break;
        }
    }
    let in_order = found
        .iter()
        .enumerate()
        .all(|(i, (number, _))| *number as usize == i + 1);
    if !in_order {
        return None;
    }
    let choices = found
        .into_iter()
        .map(|(number, label)| Choice {
            key: number.to_string(),
            label,
        })
        .collect();
    Some((top, choices))
}

fn indent(line: &str) -> usize {
    line.chars().take_while(|c| c.is_whitespace()).count()
}

/// A `(y/n)` or `[Y/n]` question on one of the last lines: everything up to
/// and with that line is the question.
fn yes_no(lines: &[&str]) -> Option<(usize, Vec<Choice>)> {
    let from = lines.len().saturating_sub(MAX_FOOTER_LINES + 1);
    let at = (from..lines.len()).rev().find(|&i| {
        let line = lines[i].to_ascii_lowercase();
        ["(y/n)", "[y/n]", "(yes/no)", "[yes/no]"]
            .iter()
            .any(|asks| line.contains(asks))
    })?;
    let choices = vec![
        Choice {
            key: "y".into(),
            label: "Yes".into(),
        },
        Choice {
            key: "n".into(),
            label: "No".into(),
        },
    ];
    Some((at + 1, choices))
}

/// The question's text: the lines above its choices up to the rule or box
/// edge before them, the nearest [`MAX_TEXT_LINES`], without blank lines at
/// either end or the common indent.
fn above(lines: &[&str]) -> String {
    let start = lines.iter().rposition(|l| rule(l)).map_or(0, |at| at + 1);
    let mut kept: Vec<&str> = lines[start..].to_vec();
    while kept.last().is_some_and(|l| l.trim().is_empty()) {
        kept.pop();
    }
    if kept.len() > MAX_TEXT_LINES {
        kept.drain(..kept.len() - MAX_TEXT_LINES);
    }
    while kept.first().is_some_and(|l| l.trim().is_empty()) {
        kept.remove(0);
    }
    let common = kept
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| indent(l))
        .min()
        .unwrap_or(0);
    kept.iter()
        .map(|l| l.chars().skip(common).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Stands for a question as shown, the same for the same text and choices.
fn fingerprint(text: &str, choices: &[Choice]) -> String {
    let mut hash = Sha256::new();
    hash.update(text.as_bytes());
    for choice in choices {
        hash.update([0]);
        hash.update(choice.key.as_bytes());
        hash.update([0]);
        hash.update(choice.label.as_bytes());
    }
    hash.finalize()[..16]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(question: &Question) -> Vec<(&str, &str)> {
        question
            .choices
            .iter()
            .map(|c| (c.key.as_str(), c.label.as_str()))
            .collect()
    }

    #[test]
    fn choices_on_one_line_follow_the_command_they_are_about() {
        let screen = "● The release build needs a clean target directory.\n\n\
            ────────────────────────────────────────\n \
            Allow codex to run this command?\n\n   \
            rm -rf target/ && cargo build --release\n\n \
            › 1. Yes   2. Yes, and do not ask again   3. No\n\n \
            press enter to confirm or esc to cancel\n\n";
        let question = read(screen).unwrap();
        assert_eq!(
            question.text,
            "Allow codex to run this command?\n\n  rm -rf target/ && cargo build --release"
        );
        assert_eq!(
            keys(&question),
            [
                ("1", "Yes"),
                ("2", "Yes, and do not ask again"),
                ("3", "No")
            ]
        );
    }

    #[test]
    fn a_boxed_question_lists_its_choices_a_line_each() {
        let screen = "\
╭──────────────────────────────────────────────╮
│ Bash command                                 │
│                                              │
│   rm -rf target                              │
│   Remove the build directory                 │
│                                              │
│ Do you want to proceed?                      │
│ ❯ 1. Yes                                     │
│   2. Yes, and don't ask again for rm commands │
│   3. No, and tell Claude what to do (esc)    │
╰──────────────────────────────────────────────╯
";
        let question = read(screen).unwrap();
        assert_eq!(
            question.text,
            "Bash command\n\n  rm -rf target\n  Remove the build directory\n\nDo you want to proceed?"
        );
        assert_eq!(
            keys(&question),
            [
                ("1", "Yes"),
                ("2", "Yes, and don't ask again for rm commands"),
                ("3", "No, and tell Claude what to do (esc)"),
            ]
        );
    }

    #[test]
    fn descriptions_under_choices_are_not_the_question() {
        let screen = "\
──────────
 Which database?

 ❯ 1. Postgres
      The one in production
   2. SQLite
      Simpler

 Enter to select · Esc to cancel
";
        let question = read(screen).unwrap();
        assert_eq!(question.text, "Which database?");
        assert_eq!(keys(&question), [("1", "Postgres"), ("2", "SQLite")]);
    }

    #[test]
    fn a_yes_no_question_offers_y_and_n() {
        let question = read("Installing.\nOverwrite config.toml? (y/N) [y/n]\n").unwrap();
        assert_eq!(
            question.text,
            "Installing.\nOverwrite config.toml? (y/N) [y/n]"
        );
        assert_eq!(keys(&question), [("y", "Yes"), ("n", "No")]);
    }

    #[test]
    fn a_screen_without_choices_keeps_its_end() {
        let question = read("a\nb\n─────\nPress any key\n\n").unwrap();
        assert_eq!(question.text, "Press any key");
        assert!(question.choices.is_empty());
        assert_eq!(read(" \n\n"), None);
    }

    #[test]
    fn a_numbered_list_in_the_conversation_is_no_choice() {
        // Far above the end, and not counted from 1.
        let screen = "Steps:\n2. build\n3. test\n\n\n\n\n\n❯ ";
        assert!(read(screen).unwrap().choices.is_empty());
    }

    #[test]
    fn the_same_question_is_seen_the_same_and_a_changed_one_not() {
        let asks = |command: &str| {
            read(&format!("Run this?\n  {command}\n❯ 1. Yes\n  2. No\n"))
                .unwrap()
                .seen
        };
        assert_eq!(asks("ls"), asks("ls"));
        assert_ne!(asks("ls"), asks("rm -rf /"));
        // Where the cursor is says nothing of which question it is.
        let moved = read("Run this?\n  ls\n  1. Yes\n❯ 2. No\n").unwrap().seen;
        assert_eq!(moved, asks("ls"));
    }

    #[test]
    fn escape_sequences_do_not_hide_the_choices() {
        let screen = "Allow?\n\u{1b}[32m\u{1b}[1m❯ 1\u{1b}[0m. Yes\n  2. No\n";
        let question = read(screen).unwrap();
        assert_eq!(question.text, "Allow?");
        assert_eq!(keys(&question), [("1", "Yes"), ("2", "No")]);
    }

    #[test]
    fn ten_choices_with_blank_lines_and_descriptions_are_read() {
        let mut screen = String::from("Pick one.\n");
        for n in 1..=10 {
            screen.push_str(&format!("\n{n}. Choice {n}\n   more about {n}\n"));
        }
        let question = read(&screen).unwrap();
        assert_eq!(question.text, "Pick one.");
        let numbers: Vec<_> = question.choices.iter().map(|c| c.key.as_str()).collect();
        assert_eq!(numbers, ["1", "2", "3", "4", "5", "6", "7", "8", "9", "10"]);
    }
}
