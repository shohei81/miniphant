//! `mph files` and `mph diff`: what is in a session's working folder, and
//! what changed there.

use std::fmt::Write as _;
use std::io::IsTerminal;

use anyhow::{Result, bail};
use mphant_client::{Changes, Folder, replies};
use mphant_protocol::{Command, FileBody, FileDiff, FileKind};
use serde_json::json;

use crate::explain::misuse;
use crate::{connect, find, reply, take_json};

/// `files <session> [path] [--json]`: lists a folder, or prints a file.
pub async fn files(args: &[&str]) -> Result<()> {
    let (words, as_json) = take_json(args)?;
    let (session, path) = match *words {
        [] => return Err(misuse("missing <session>")),
        [session] => (session, ""),
        [session, path] => (session, path),
        [_, _, odd, ..] => return Err(misuse(format!("unexpected `{odd}`"))),
    };
    let mut hub = connect().await?;
    let session = find(&mut hub, session).await?.id;
    let list = Command::Files {
        session: session.clone(),
        path: path.to_owned(),
    };
    let refusal = match replies::folder(hub.call(list).await?)? {
        Ok(folder) => {
            if as_json {
                println!("{}", folder_json(&folder));
            } else {
                print!("{}", folder_text(&folder));
                if folder.truncated {
                    eprintln!("mph: there are more than are listed");
                }
            }
            return Ok(());
        }
        Err(refusal) => refusal,
    };
    if path.is_empty() {
        bail!(refusal);
    }
    // No folder, so perhaps a file.
    let read = Command::ReadFile {
        session,
        path: path.to_owned(),
    };
    let file = reply(replies::file_text(hub.call(read).await?))?;
    match file.body {
        FileBody::Text { text } if as_json => {
            println!(
                "{}",
                json!({ "path": file.path, "size": file.size, "text": text })
            );
        }
        FileBody::Text { text } => print!("{text}"),
        FileBody::TooLarge => bail!(
            "read {} on its machine, e.g. with less: it has {} bytes",
            file.path,
            file.size
        ),
        FileBody::Binary => bail!("{} is not a text file", file.path),
        FileBody::Unknown => bail!("the hub does not send {}", file.path),
    }
    Ok(())
}

/// One entry a line, marked as `ls -F` does.
fn folder_text(folder: &Folder) -> String {
    let mut out = String::new();
    for entry in &folder.entries {
        let mark = match entry.kind {
            FileKind::Folder => "/",
            FileKind::Link => "@",
            FileKind::File | FileKind::Other => "",
        };
        let _ = writeln!(out, "{}{mark}", entry.name);
    }
    out
}

fn folder_json(folder: &Folder) -> serde_json::Value {
    let entries: Vec<_> = folder
        .entries
        .iter()
        .map(|e| json!({ "name": e.name, "kind": e.kind, "size": e.size }))
        .collect();
    json!({ "path": folder.path, "truncated": folder.truncated, "entries": entries })
}

/// `diff <session> [turn] [--json]`
pub async fn diff(args: &[&str]) -> Result<()> {
    let (words, as_json) = take_json(args)?;
    let (session, turn) = match *words {
        [] => return Err(misuse("missing <session>")),
        [session] => (session, None),
        [session, turn] => {
            let turn = turn.parse().map_err(|_| misuse("turn must be a number"))?;
            (session, Some(turn))
        }
        [_, _, odd, ..] => return Err(misuse(format!("unexpected `{odd}`"))),
    };
    let mut hub = connect().await?;
    let session = find(&mut hub, session).await?.id;
    let answer = hub.call(Command::Diff { session, turn }).await?;
    let Changes { files, turns } = reply(replies::changes(answer))?;
    if as_json {
        println!("{}", json!({ "files": files, "turns": turns }));
    } else {
        let coloured = std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none();
        print!("{}", patch(&files, coloured));
    }
    Ok(())
}

/// The changes as `git diff` writes them, so that what reads its patches
/// reads these.
fn patch(files: &[FileDiff], coloured: bool) -> String {
    let mut out = String::new();
    let mut line = |colour: &str, text: &str| {
        let _ = if coloured && !colour.is_empty() {
            writeln!(out, "\x1b[{colour}m{text}\x1b[m")
        } else {
            writeln!(out, "{text}")
        };
    };
    for file in files {
        let (old, new) = (file.old_path.as_deref().unwrap_or(&file.path), &file.path);
        line("1", &format!("diff --git a/{old} b/{new}"));
        if file.old_path.is_some() {
            line("1", &format!("rename from {old}"));
            line("1", &format!("rename to {new}"));
        }
        if file.binary {
            line("", &format!("Binary files a/{old} and b/{new} differ"));
        } else if file.too_large {
            let first = match file.hunks[..] {
                [] => "",
                _ => "The first of ",
            };
            let (added, removed) = (file.added, file.removed);
            line(
                "",
                &format!("{first}{added} added and {removed} removed lines"),
            );
        }
        let Some(first) = file.hunks.first() else {
            continue;
        };
        // Only a file that is new, or gone, has a side without a first line.
        let side = |start: u32, name: String| match start {
            0 => "/dev/null".to_owned(),
            _ => name,
        };
        line(
            "1",
            &format!("--- {}", side(first.old_start, format!("a/{old}"))),
        );
        line(
            "1",
            &format!("+++ {}", side(first.new_start, format!("b/{new}"))),
        );
        for hunk in &file.hunks {
            line("36", &hunk.header());
            for text in &hunk.lines {
                let colour = match text.as_bytes().first() {
                    Some(b'+') => "32",
                    Some(b'-') => "31",
                    _ => "",
                };
                line(colour, text);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use mphant_protocol::Hunk;

    use super::*;

    fn change(path: &str, hunks: Vec<Hunk>) -> FileDiff {
        FileDiff {
            path: path.into(),
            old_path: None,
            added: 1,
            removed: 1,
            binary: false,
            too_large: false,
            hunks,
        }
    }

    fn hunk(old_start: u32, new_start: u32, lines: &[&str]) -> Hunk {
        Hunk {
            old_start,
            new_start,
            context: String::new(),
            lines: lines.iter().map(|l| (*l).to_owned()).collect(),
        }
    }

    #[test]
    fn changes_print_as_a_patch() {
        let mut moved = change("b.rs", vec![hunk(3, 3, &[" x", "-y", "+z"])]);
        moved.old_path = Some("a.rs".into());
        let mut picture = change("logo.png", vec![]);
        picture.binary = true;
        let mut huge = change("lock", vec![]);
        huge.too_large = true;
        let new = change("new.rs", vec![hunk(0, 1, &["+hi"])]);
        assert_eq!(
            patch(&[moved, picture, huge, new], false),
            "diff --git a/a.rs b/b.rs\n\
             rename from a.rs\n\
             rename to b.rs\n\
             --- a/a.rs\n\
             +++ b/b.rs\n\
             @@ -3,2 +3,2 @@\n x\n-y\n+z\n\
             diff --git a/logo.png b/logo.png\n\
             Binary files a/logo.png and b/logo.png differ\n\
             diff --git a/lock b/lock\n\
             1 added and 1 removed lines\n\
             diff --git a/new.rs b/new.rs\n\
             --- /dev/null\n\
             +++ b/new.rs\n\
             @@ -0,0 +1,1 @@\n+hi\n"
        );
        let coloured = patch(&[change("a", vec![hunk(1, 1, &["-y", "+z"])])], true);
        assert!(
            coloured.contains("\x1b[31m-y\x1b[m\n\x1b[32m+z\x1b[m\n"),
            "{coloured:?}"
        );
    }
}
