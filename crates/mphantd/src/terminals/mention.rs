//! `@session:3` in what is sent to an agent names another session of this
//! machine. In its place the agent gets the path of a file with what that one
//! changed and what was said in it.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt::Write;
use std::ops::Range;
use std::path::Path;

use anyhow::Result;
use mphant_protocol::Session;
use tokio::task::spawn_blocking;

use super::{Terminal, Terminals};
use crate::transcript::{self, MENTION, Reference, Roots};
use crate::{transfer, worktree};

impl Terminals {
    /// `text` with a file for each session it names. A shell gets its command
    /// line as it is.
    pub(super) async fn with_mentioned<'a>(
        &self,
        terminal: &Terminal,
        text: &'a str,
    ) -> Result<Cow<'a, str>> {
        let named = named(text);
        let is_shell = {
            let live = terminal.live();
            live.agent.is_none() && !live.starts()
        };
        if named.is_empty() || is_shell {
            return Ok(text.into());
        }
        let own = terminal.id.to_string();
        let list = self.sessions().borrow().clone();
        let mut files: HashMap<&str, String> = HashMap::new();
        let mut told = String::new();
        let mut done = 0;
        for (place, id) in named {
            let mut sessions = list.iter().filter(|session| session.id != own);
            let Some(session) = sessions.find(|session| session.id == id) else {
                continue;
            };
            if !files.contains_key(id) {
                files.insert(id, self.write_session(session.clone()).await?);
            }
            told.push_str(&text[done..place.start]);
            told.push_str(&files[id]);
            done = place.end;
        }
        told.push_str(&text[done..]);
        Ok(told.into())
    }

    /// Writes down what the session changed and said, where uploads are kept,
    /// and says where.
    async fn write_session(&self, session: Session) -> Result<String> {
        // One that has just ended has no conversation any more.
        let conversation = self.conversation(&session.id).ok().flatten();
        let setup = &self.0.setup;
        let (home, roots) = (setup.home.clone(), setup.transcripts.clone());
        spawn_blocking(move || {
            let text = written(&session, conversation, &roots);
            let name = format!("{MENTION}{}.md", session.id);
            transfer::keep(&home, &name, text.as_bytes())
        })
        .await?
    }
}

/// The sessions `text` names by their numbers, and where: at its start or after
/// white space, and not in code.
fn named(text: &str) -> Vec<(Range<usize>, &str)> {
    let mut found = Vec::new();
    if !text.contains(MENTION) {
        return found;
    }
    let mut at = 0;
    let mut begins = true;
    while let Some(next) = text[at..].chars().next() {
        let rest = &text[at..];
        if next == '`' {
            let ticks = ticks(rest);
            at += ticks + code(&rest[ticks..], ticks);
            begins = false;
            continue;
        }
        if begins && let Some(number) = rest.strip_prefix(MENTION) {
            let digits = number.len()
                - number
                    .trim_start_matches(|c: char| c.is_ascii_digit())
                    .len();
            let (id, after) = number.split_at(digits);
            if digits > 0 && ends(after) {
                let end = at + MENTION.len() + digits;
                found.push((at..end, id));
                at = end;
                begins = false;
                continue;
            }
        }
        begins = next.is_whitespace();
        at += next.len_utf8();
    }
    found
}

/// Whether a number ends before `after`, and is no part of a name such as
/// `3.md` or `3-old`.
fn ends(after: &str) -> bool {
    let after = after.strip_prefix('.').unwrap_or(after);
    let goes_on = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '/');
    !after.starts_with(goes_on)
}

fn ticks(text: &str) -> usize {
    text.len() - text.trim_start_matches('`').len()
}

/// How long the code is that `text` begins with, up to as many backticks as
/// stand before it; nothing when these do not come.
fn code(text: &str, before: usize) -> usize {
    let mut at = 0;
    while let Some(next) = text[at..].find('`') {
        let ticks = ticks(&text[at + next..]);
        at += next + ticks;
        if ticks == before {
            return at;
        }
    }
    0
}

/// What changed first: it is what most ask for, and the shorter part.
fn written(session: &Session, conversation: Option<(Reference, &str)>, roots: &Roots) -> String {
    let agent = conversation.as_ref().map(|(_, title)| *title);
    let agent = agent
        .or(session.agent.as_deref())
        .unwrap_or("none, a shell");
    let mut text = format!(
        "# Session {}: {}\n\n- Agent: {agent}\n",
        session.id, session.name
    );
    for (what, is) in [("Folder", &session.cwd), ("Branch", &session.branch)] {
        if let Some(is) = is {
            let _ = writeln!(text, "- {what}: {is}");
        }
    }
    text.push_str("\n## What changed there since the last commit\n\n");
    match &session.cwd {
        Some(cwd) if worktree::in_repository(Path::new(cwd)) => {
            put_changes(&mut text, worktree::uncommitted(cwd));
        }
        _ => text.push_str("Its folder is in no git repository.\n"),
    }
    text.push_str("\n---\n\n");
    let said = conversation
        .map(|(reference, title)| transcript::markdown(&reference, roots, title))
        .transpose();
    match said {
        Ok(Some(Some(said))) => text.push_str(&said),
        Ok(_) => text.push_str("There is no conversation in this session.\n"),
        Err(e) => {
            let _ = writeln!(text, "Its conversation cannot be read: {e:#}");
        }
    }
    text
}

fn put_changes(text: &mut String, changes: Result<(String, bool)>) {
    let (patch, is_cut) = match changes {
        Ok(changes) => changes,
        Err(e) => {
            let _ = writeln!(text, "It cannot be read: {e:#}");
            return;
        }
    };
    if patch.is_empty() {
        text.push_str("Nothing.\n");
        return;
    }
    // Longer than any in the patch.
    let runs = patch.split(|c| c != '`').map(str::len);
    let fence = "`".repeat(runs.max().unwrap_or(0).max(2) + 1);
    let _ = writeln!(text, "{fence}diff\n{patch}{fence}");
    if is_cut {
        text.push_str("\n*The rest is left out here, as it is too long.*\n");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[track_caller]
    fn names(text: &str, ids: &[&str]) {
        let found = named(text);
        for (place, id) in &found {
            assert_eq!(&text[place.clone()], format!("{MENTION}{id}"));
        }
        let found: Vec<_> = found.into_iter().map(|(_, id)| id).collect();
        assert_eq!(found, ids, "{text:?}");
    }

    #[test]
    fn a_session_is_named_by_a_word_of_its_own() {
        names("@session:3", &["3"]);
        names("Look at @session:3 and\n@session:12.", &["3", "12"]);
        names("/review @session:3", &["3"]);
        names("見て\u{3000}@session:3、@session:4を", &["3"]);
        names("(@session:3) mail@session:3 @@session:3", &[]);
        names(
            "@session: @session:x @session:3x @session:3.md @session:3/a",
            &[],
        );
        names("@session:3, then @session:4?", &["3", "4"]);
    }

    #[test]
    fn code_is_left_as_it_is() {
        names("`x @session:3` @session:4", &["4"]);
        names("```sh\n@session:3\n`\n @session:3\n```\n@session:4", &["4"]);
        names("``a ` @session:3`` @session:4", &["4"]);
        names("a lone ` and @session:3", &["3"]);
    }
}
