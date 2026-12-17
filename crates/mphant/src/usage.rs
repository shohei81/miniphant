//! What `mph` says when a command is not given as its usage shows: why, and
//! that command's lines of the usage rather than all of it.

use std::fmt;

/// A command given arguments it does not take. `main` answers it with the
/// command's usage and exit code 2, as it does arguments no command takes.
#[derive(Debug)]
pub struct Misuse(pub String);

impl fmt::Display for Misuse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Misuse {}

pub fn misuse(reason: impl Into<String>) -> anyhow::Error {
    Misuse(reason.into()).into()
}

/// After a command's first line, lines indented less than this go on with
/// its synopsis; lines indented more describe it.
const DESCRIPTION_INDENT: usize = 20;

/// One command of the usage: its lines, and each way of writing it.
struct Entry<'a> {
    lines: Vec<&'a str>,
    forms: Vec<Form>,
}

/// One way of writing a command: the words that name it, e.g. `bot new`,
/// and the rest, e.g. `<name>`, `[engine]`, `--role`, `R`.
struct Form {
    command: Vec<String>,
    rest: Vec<String>,
}

impl Form {
    /// The words outside brackets: what has to be given.
    fn required(&self) -> Vec<&str> {
        let mut depth = 0i32;
        let mut required = Vec::new();
        for word in &self.rest {
            let outside = depth == 0 && !word.starts_with(['[', '(']);
            depth += word.matches(['[', '(']).count() as i32;
            depth -= word.matches([']', ')']).count() as i32;
            if outside && word != "|" {
                required.push(word.as_str());
            }
        }
        required
    }

    /// The most words it takes after its command, unless it takes any number.
    fn most(&self) -> Option<usize> {
        if self
            .rest
            .iter()
            .any(|w| w.contains("...") || w.contains('('))
        {
            return None;
        }
        Some(self.rest.iter().filter(|w| *w != "|").count())
    }
}

fn entries(usage: &str) -> Vec<Entry<'_>> {
    let mut entries = Vec::new();
    let mut current: Option<(Vec<&str>, String)> = None;
    for line in usage.lines().skip(1) {
        let indent = line.len() - line.trim_start().len();
        match &mut current {
            Some((lines, synopsis)) if indent > 2 => {
                lines.push(line);
                if indent < DESCRIPTION_INDENT {
                    synopsis.push(' ');
                    synopsis.push_str(line.trim().split("  ").next().unwrap_or_default());
                }
            }
            _ => {
                if let Some((lines, synopsis)) = current.take() {
                    entries.push(Entry {
                        lines,
                        forms: forms(&synopsis),
                    });
                }
                if indent == 2 {
                    let synopsis = line.trim().split("  ").next().unwrap_or_default();
                    current = Some((vec![line], synopsis.to_owned()));
                }
            }
        }
    }
    if let Some((lines, synopsis)) = current {
        entries.push(Entry {
            lines,
            forms: forms(&synopsis),
        });
    }
    entries
}

/// Splits a synopsis at each `|` outside brackets: `approve <id> | deny <id>`.
fn forms(synopsis: &str) -> Vec<Form> {
    let mut forms = Vec::new();
    let mut words: Vec<String> = Vec::new();
    let mut depth = 0i32;
    let mut finish = |words: &mut Vec<String>| {
        let named = words
            .iter()
            .take_while(|w| {
                !w.starts_with('-') && w.chars().all(|c| c.is_ascii_lowercase() || c == '-')
            })
            .count();
        let rest = words.split_off(named);
        let command = std::mem::take(words);
        if !command.is_empty() {
            forms.push(Form { command, rest });
        }
    };
    for word in synopsis.split_whitespace() {
        if word == "|" && depth == 0 {
            finish(&mut words);
            continue;
        }
        depth += word.matches(['[', '(']).count() as i32;
        depth -= word.matches([']', ')']).count() as i32;
        words.push(word.to_owned());
    }
    finish(&mut words);
    forms
}

/// The options an entry mentions anywhere, its description included.
fn options<'a>(entry: &Entry<'a>) -> Vec<&'a str> {
    entry
        .lines
        .iter()
        .flat_map(|l| l.split_whitespace())
        .map(|w| w.trim_matches(|c: char| !(c.is_ascii_alphanumeric() || c == '-')))
        .filter(|w| w.starts_with("--"))
        .collect()
}

/// What to print for `args`, which no command takes as given; `reason` is
/// why, when the command itself said.
pub fn explain(usage: &str, args: &[&str], reason: Option<&str>) -> String {
    if args.is_empty() {
        return format!("{usage}\n");
    }
    let entries = entries(usage);
    let matched = |form: &Form, n: usize| {
        form.command.len() >= n && args.len() >= n && form.command[..n] == args[..n]
    };
    // The longest command `args` start with, or else the most of one's words.
    let whole = entries
        .iter()
        .flat_map(|e| &e.forms)
        .map(|f| f.command.len())
        .filter(|&n| {
            entries
                .iter()
                .flat_map(|e| &e.forms)
                .any(|f| f.command.len() == n && matched(f, n))
        })
        .max();
    let named = whole.unwrap_or_else(|| {
        (1..=args.len())
            .take_while(|&n| entries.iter().flat_map(|e| &e.forms).any(|f| matched(f, n)))
            .last()
            .unwrap_or(0)
    });
    if named == 0 {
        return format!(
            "mph: there is no command `{}`; `mph --help` lists them\n",
            args[0]
        );
    }
    let fits = |f: &Form| match whole {
        Some(n) => f.command.len() == n && matched(f, n),
        None => matched(f, named),
    };
    let chosen: Vec<&Entry> = entries
        .iter()
        .filter(|e| e.forms.iter().any(fits))
        .collect();
    let reason = match (reason, whole) {
        (Some(reason), _) => reason.to_owned(),
        (None, None) if args.len() > named => {
            format!("there is no command `{}`", args[..=named].join(" "))
        }
        (None, None) => "say which one".to_owned(),
        (None, Some(_)) => {
            let forms: Vec<&Form> = chosen
                .iter()
                .flat_map(|e| &e.forms)
                .filter(|f| fits(f))
                .collect();
            why(&chosen, &forms, &args[named..])
        }
    };
    let mut out = format!("mph {}: {reason}\nusage:\n", args[..named].join(" "));
    for line in chosen.iter().flat_map(|e| &e.lines) {
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// Why `given`, the words after the command, fit none of its `forms`.
fn why(entries: &[&Entry], forms: &[&Form], given: &[&str]) -> String {
    let known: Vec<&str> = entries.iter().flat_map(|e| options(e)).collect();
    if let Some(unknown) = given
        .iter()
        .find(|g| g.starts_with('-') && g.len() > 1 && !known.contains(g))
    {
        return format!("unknown option `{unknown}`");
    }
    let fewest = forms.iter().map(|f| f.required()).min_by_key(Vec::len);
    if let Some(required) = fewest
        && given.len() < required.len()
    {
        let missing = required[given.len()].trim_end_matches("...");
        return format!("missing {missing}");
    }
    let most = forms
        .iter()
        .map(|f| f.most())
        .try_fold(0, |most, f| Some(most.max(f?)));
    if let Some(most) = most
        && given.len() > most
    {
        return format!("unexpected `{}`", given[most]);
    }
    match given.iter().find(|g| !g.starts_with('-')).or(given.last()) {
        Some(odd) => format!("unexpected `{odd}`"),
        None => "missing arguments".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const USAGE: &str = "usage: mph <command>
  status [--json]            what is on the hub; --json for scripts
  read <session> [lines]     print the end of a session's terminal
  keys <session> <key>...    press keys
  bot new <name> [engine] --role R [--model M]
          [--routines a,b | --no-routines] [--start]
                             make a bot from a role
  bot new <name> <engine> [--model M]
                             <engine> is a harness
  bot stop <name>            interrupt what the bot is doing
  connector remove <name> [--forget]
                             stop using it; --forget also drops its keys
  approve <id> | deny <id>   answer one
<session> is the pane shown in `sessions`";

    #[test]
    fn a_misused_command_shows_only_its_own_lines_and_why() {
        assert_eq!(
            explain(USAGE, &["status", "--yaml"], None),
            "mph status: unknown option `--yaml`\nusage:\n  \
             status [--json]            what is on the hub; --json for scripts\n",
        );
        assert_eq!(
            explain(USAGE, &["status", "now"], None).lines().next(),
            Some("mph status: unexpected `now`"),
        );
        assert_eq!(
            explain(USAGE, &["read"], None).lines().next(),
            Some("mph read: missing <session>"),
        );
        assert_eq!(
            explain(USAGE, &["read", "w1:p1", "4", "5"], None)
                .lines()
                .next(),
            Some("mph read: unexpected `5`"),
        );
        assert_eq!(
            explain(USAGE, &["keys", "w1:p1"], None).lines().next(),
            Some("mph keys: missing <key>"),
        );
        assert_eq!(
            explain(USAGE, &["deny"], None).lines().next(),
            Some("mph deny: missing <id>"),
        );
        // `--forget` is named in the description; it is not unknown.
        assert_eq!(
            explain(USAGE, &["connector", "remove", "a", "--forget", "x"], None)
                .lines()
                .next(),
            Some("mph connector remove: unexpected `x`"),
        );
    }

    #[test]
    fn both_ways_of_making_a_bot_are_shown_with_what_is_missing() {
        let shown = explain(USAGE, &["bot", "new", "pal"], None);
        assert!(
            shown.starts_with("mph bot new: missing <engine>\nusage:\n"),
            "{shown}"
        );
        assert!(
            shown.contains("[--routines a,b | --no-routines]"),
            "{shown}"
        );
        assert!(shown.contains("<engine> is a harness"), "{shown}");
        assert!(!shown.contains("bot stop"), "{shown}");
    }

    #[test]
    fn half_a_command_shows_the_commands_it_begins() {
        let shown = explain(USAGE, &["bot"], None);
        assert!(shown.starts_with("mph bot: say which one\n"), "{shown}");
        assert!(
            shown.contains("bot stop") && shown.contains("bot new"),
            "{shown}"
        );
        assert!(!shown.contains("status"), "{shown}");
        assert!(
            explain(USAGE, &["bot", "fly"], None)
                .starts_with("mph bot: there is no command `bot fly`\n")
        );
        assert_eq!(
            explain(USAGE, &["fly"], None),
            "mph: there is no command `fly`; `mph --help` lists them\n",
        );
    }

    #[test]
    fn a_reason_from_the_command_is_kept() {
        let shown = explain(USAGE, &["bot", "stop", "a"], Some("it is not running"));
        assert!(
            shown.starts_with("mph bot stop: it is not running\nusage:\n  bot stop"),
            "{shown}"
        );
    }
}
