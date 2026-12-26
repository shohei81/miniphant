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

/// One command of the usage: its lines, and what follows its name, e.g.
/// `<session>`, `[--text`, `T]`.
struct Entry<'a> {
    lines: Vec<&'a str>,
    rest: Vec<&'a str>,
}

impl<'a> Entry<'a> {
    /// The command `name`, if the usage has it.
    fn find(usage: &'a str, name: &str) -> Option<Self> {
        let indent = |line: &str| line.len() - line.trim_start().len();
        let mut lines = usage
            .lines()
            .skip_while(|l| indent(l) != 2 || l.split_whitespace().next() != Some(name));
        let first = lines.next()?;
        let mut entry = Self {
            lines: vec![first],
            rest: synopsis(first).skip(1).collect(),
        };
        for line in lines.take_while(|l| indent(l) > 2) {
            entry.lines.push(line);
            if indent(line) < DESCRIPTION_INDENT {
                entry.rest.extend(synopsis(line));
            }
        }
        Some(entry)
    }

    /// The words outside brackets: what has to be given.
    fn required(&self) -> Vec<&'a str> {
        let mut depth = 0i32;
        let mut required = Vec::new();
        for &word in &self.rest {
            if depth == 0 && !word.starts_with('[') {
                required.push(word);
            }
            depth += word.matches('[').count() as i32 - word.matches(']').count() as i32;
        }
        required
    }

    /// The most words it takes, unless it takes any number.
    fn most(&self) -> Option<usize> {
        if self.rest.iter().any(|w| w.contains("...")) {
            return None;
        }
        Some(self.rest.iter().filter(|w| **w != "|").count())
    }

    /// Whether it mentions `option` anywhere, its description included.
    fn knows(&self, option: &str) -> bool {
        self.lines
            .iter()
            .flat_map(|l| l.split_whitespace())
            .any(|w| w.trim_matches(|c: char| !(c.is_ascii_alphanumeric() || c == '-')) == option)
    }

    /// Why `given`, the words after the command, are not what it takes.
    fn why(&self, given: &[&str]) -> String {
        if let Some(unknown) = given
            .iter()
            .find(|g| g.starts_with('-') && g.len() > 1 && !self.knows(g))
        {
            return format!("unknown option `{unknown}`");
        }
        if let Some(missing) = self.required().get(given.len()) {
            return format!("missing {}", missing.trim_end_matches("..."));
        }
        if let Some(most) = self.most()
            && given.len() > most
        {
            return format!("unexpected `{}`", given[most]);
        }
        match given.iter().find(|g| !g.starts_with('-')).or(given.last()) {
            Some(odd) => format!("unexpected `{odd}`"),
            None => "missing arguments".to_owned(),
        }
    }
}

/// The words of a line before the two spaces that set off its description.
fn synopsis(line: &str) -> impl Iterator<Item = &str> {
    let synopsis = line.trim().split("  ").next().unwrap_or_default();
    synopsis.split_whitespace()
}

/// What to print for `args`, which no command takes as given; `reason` is
/// why, when the command itself said.
pub fn explain(usage: &str, args: &[&str], reason: Option<&str>) -> String {
    let [name, given @ ..] = args else {
        return format!("{usage}\n");
    };
    let Some(entry) = Entry::find(usage, name) else {
        return format!("mph: there is no command `{name}`; `mph --help` lists them\n");
    };
    let reason = reason.map_or_else(|| entry.why(given), str::to_owned);
    let mut out = format!("mph {name}: {reason}\nusage:\n");
    for line in entry.lines {
        out.push_str(line);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const USAGE: &str = "usage: mph <command>
  status [--json]            what is on the hub; --json for scripts
  read <session> [lines]     print the end of a session's terminal
  keys <session> <key>...    press keys
  new [harness] [folder] [--text T]
          [--attach]
                             start a session; --quiet is mentioned here
<session> is the number shown in `sessions`";

    fn why(args: &[&str]) -> String {
        let shown = explain(USAGE, args, None);
        shown.lines().next().unwrap().to_owned()
    }

    #[test]
    fn a_misused_command_shows_only_its_own_lines_and_why() {
        assert_eq!(
            explain(USAGE, &["status", "--yaml"], None),
            "mph status: unknown option `--yaml`\nusage:\n  \
             status [--json]            what is on the hub; --json for scripts\n",
        );
        assert_eq!(why(&["status", "now"]), "mph status: unexpected `now`");
        assert_eq!(why(&["read"]), "mph read: missing <session>");
        assert_eq!(why(&["read", "3", "4", "5"]), "mph read: unexpected `5`");
        assert_eq!(why(&["keys", "3"]), "mph keys: missing <key>");
    }

    #[test]
    fn a_synopsis_may_go_on_over_lines_and_a_description_name_options() {
        let shown = explain(USAGE, &["new", "--fast"], None);
        assert!(
            shown.starts_with("mph new: unknown option `--fast`\nusage:\n  new [harness]"),
            "{shown}"
        );
        assert!(shown.ends_with("mentioned here\n"), "{shown}");
        assert_eq!(
            why(&["new", "--attach", "--fast"]),
            "mph new: unknown option `--fast`"
        );
        assert_eq!(why(&["new", "--quiet"]), "mph new: unexpected `--quiet`");
    }

    #[test]
    fn a_reason_from_the_command_is_kept_and_an_unknown_one_is_named() {
        let shown = explain(USAGE, &["read", "3", "x"], Some("lines must be a number"));
        assert!(
            shown.starts_with("mph read: lines must be a number\nusage:\n  read"),
            "{shown}"
        );
        assert_eq!(
            explain(USAGE, &["fly"], None),
            "mph: there is no command `fly`; `mph --help` lists them\n",
        );
        assert_eq!(explain(USAGE, &[], None), format!("{USAGE}\n"));
    }
}
