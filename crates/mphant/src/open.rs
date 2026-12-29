//! `mph new` and `mph attach`: starting a session, and this terminal as a
//! window onto one.

use std::fs;
use std::io::IsTerminal;
use std::path::{Component, Path};

use anyhow::{Context, Result, bail};
use mphant_client::tty::{self, AttachError, Ended};
use mphant_client::{Error, replies};
use mphant_protocol::{Command, NewSession, NewWorktree};

use crate::explain::misuse;
use crate::login::{self, connect};
use crate::{history, own_session, reply};

/// What `mph new` was asked for.
#[derive(Debug, Default, PartialEq, Eq)]
struct New {
    harness: Option<String>,
    folder: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    text: Option<String>,
    resume: Option<String>,
    worktree: Option<NewWorktree>,
    no_vim: bool,
    attach: bool,
}

/// Whether a word names a folder rather than a harness: it is written as a
/// path, as `./claude` is and `claude` is not.
fn is_path(word: &str) -> bool {
    word.contains('/') || matches!(word, "." | ".." | "~")
}

fn parse(args: &[&str]) -> Result<New> {
    let mut new = New::default();
    let mut args = args.iter().copied();
    while let Some(arg) = args.next() {
        match arg {
            "--text" | "--model" | "--effort" | "--resume" => {
                let value = args
                    .next()
                    .ok_or_else(|| misuse(format!("{arg} needs a value")))?;
                let to = match arg {
                    "--text" => &mut new.text,
                    "--model" => &mut new.model,
                    "--resume" => &mut new.resume,
                    _ => &mut new.effort,
                };
                *to = Some(value.to_owned());
            }
            "--worktree" => new.worktree = Some(NewWorktree::default()),
            "--worktree=" => return Err(misuse("--worktree= needs the name of a branch")),
            "--no-vim" => new.no_vim = true,
            "--attach" => new.attach = true,
            option if option.starts_with("--") => {
                let Some(branch) = option.strip_prefix("--worktree=") else {
                    return Err(misuse(format!("unknown option `{option}`")));
                };
                new.worktree = Some(NewWorktree {
                    branch: Some(branch.to_owned()),
                    ..NewWorktree::default()
                });
            }
            word if new.folder.is_some() => return Err(misuse(format!("unexpected `{word}`"))),
            word if new.harness.is_some() || is_path(word) => new.folder = Some(word.to_owned()),
            word => new.harness = Some(word.to_owned()),
        }
    }
    Ok(new)
}

/// `folder` as the hub takes it: absolute, or starting with `~`. A relative
/// one is meant from here. A folder that is not on this machine is passed
/// on as written, as the hub may be on another.
fn absolute(folder: &str) -> Result<String> {
    let path = Path::new(folder);
    if folder == "~" || folder.starts_with("~/") {
        return Ok(folder.to_owned());
    }
    let climbs = path.components().any(|c| c == Component::ParentDir);
    let path = if path.is_absolute() && !climbs {
        path.to_owned()
    } else {
        fs::canonicalize(path)
            .or_else(|_| std::path::absolute(path))
            .context("cannot tell the current folder")?
    };
    path.into_os_string()
        .into_string()
        .map_err(|path| anyhow::anyhow!("{} is not UTF-8", path.display()))
}

/// `new [harness] [folder] [--model M] [--effort E] [--text T] [--resume ID]
/// [--worktree[=BRANCH]] [--no-vim] [--attach]`, given the words after `new`.
/// Prints the new session's number, for scripts, unless it is shown here.
pub async fn new(args: &[&str]) -> Result<()> {
    let new = parse(args)?;
    if new.attach {
        // Before there is a session nobody sees.
        needs_terminal()?;
    }
    let folder = new.folder.as_deref().map(absolute).transpose()?;
    let opened = {
        let mut hub = connect().await?;
        let (harness, cwd) = match (&new.resume, folder) {
            (Some(id), folder) => {
                let (harness, folder) = (new.harness.as_deref(), folder.as_deref());
                let (harness, cwd) = history::find(&mut hub, id, harness, folder).await?;
                (Some(harness), cwd)
            }
            (None, Some(folder)) => (new.harness, folder),
            (None, None) => (new.harness, absolute(".")?),
        };
        let start = Command::NewSession(NewSession {
            cwd,
            vim: harness.is_some() && !new.no_vim,
            harness,
            model: new.model,
            effort: new.effort,
            text: new.text,
            resume: new.resume,
            worktree: new.worktree,
            ..NewSession::default()
        });
        reply(replies::opened(hub.call(start).await?))?
    };
    let shown = if new.attach {
        show(&opened.session).await
    } else {
        println!("{}", opened.session);
        Ok(())
    };
    // After the terminal was shown, which would have wiped it away.
    if let Some(why) = opened.unsent {
        eprintln!("mph: the text was not sent: {why}");
    }
    shown
}

/// `attach <session>`
pub async fn attach(session: &str) -> Result<()> {
    needs_terminal()?;
    if own_session().as_deref() == Some(session) {
        bail!(
            "this terminal is session {session} itself; if yours is on another machine, unset MPHANT_SESSION first"
        );
    }
    show(session).await
}

fn needs_terminal() -> Result<()> {
    if std::io::stdin().is_terminal() && std::io::stdout().is_terminal() {
        return Ok(());
    }
    bail!("attaching needs a terminal; `mph read <session>` prints one")
}

async fn show(session: &str) -> Result<()> {
    let (login, device) = login::login()?;
    let place = login::place(&login);
    // Shown while it fails, a complaint would only spoil the screen; the next
    // command says the same.
    let store = |login| drop(login::store(&login));
    let mut ended = tty::attach(login.clone(), device, session.to_owned(), store).await;
    if let Err(AttachError::Hub(Error::Rejected)) = ended
        && let Some(login) = login::renew(&login)?
    {
        ended = tty::attach(login, None, session.to_owned(), store).await;
    }
    match ended.context(place)? {
        Ended::Detached => eprintln!("[left session {session}, which goes on]"),
        Ended::Closed(None) => eprintln!("[session {session} ended]"),
        Ended::Closed(Some(reason)) => bail!("session {session}: {reason}"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lone_word_is_a_harness_and_a_path_a_folder() {
        let new = |args: &[&str]| parse(args).unwrap();
        let of = |harness: Option<&str>, folder: Option<&str>| New {
            harness: harness.map(str::to_owned),
            folder: folder.map(str::to_owned),
            ..New::default()
        };
        assert_eq!(new(&[]), of(None, None));
        assert_eq!(new(&["claude"]), of(Some("claude"), None));
        assert_eq!(new(&["./claude"]), of(None, Some("./claude")));
        assert_eq!(new(&[".."]), of(None, Some("..")));
        assert_eq!(new(&["~"]), of(None, Some("~")));
        assert_eq!(new(&["codex", "src"]), of(Some("codex"), Some("src")));
    }

    #[test]
    fn a_folder_is_sent_absolute() {
        let here = fs::canonicalize(".").unwrap();
        assert_eq!(absolute(".").unwrap(), here.to_str().unwrap());
        assert_eq!(
            absolute("src/..").unwrap(),
            here.to_str().unwrap(),
            "no `..` reaches the hub"
        );
        assert_eq!(absolute("~/src").unwrap(), "~/src");
        // Not on this machine, perhaps on the hub's.
        assert_eq!(absolute("/no/such/place").unwrap(), "/no/such/place");
    }
}
