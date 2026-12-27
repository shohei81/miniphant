//! Folders of this machine: those in a folder, and those worth proposing
//! for a new session.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use mphant_protocol::{FolderEntry, KnownFolder, MAX_FOLDER_ENTRIES, Why};
use serde::{Deserialize, Serialize};
use tokio::process::Command;
use tokio::time::timeout;

use crate::refusal::refuse;
use crate::store;
use crate::worktree::in_repository;

/// The most folders proposed for a new session.
const MAX_KNOWN: usize = 500;

/// How many folders sessions were started in are remembered.
const KEPT: usize = 200;

/// How long another program may take to list the folders it knows.
const ASKING: Duration = Duration::from_secs(2);

/// `path` as typed: absolute, or starting with `~` for the home folder.
pub fn expand(path: &str, home: &Path) -> Result<PathBuf> {
    let path = path.trim();
    let expanded = match path.strip_prefix('~') {
        Some("") => home.to_path_buf(),
        Some(rest) if rest.starts_with('/') => home.join(rest.trim_start_matches('/')),
        _ => PathBuf::from(path),
    };
    if !expanded.is_absolute() {
        bail!("`{path}` is not an absolute path");
    }
    Ok(expanded)
}

/// The folder `path` names on this machine, without `.`, `..` and slashes
/// at the end, but through links as the user wrote them.
pub fn folder(path: &str, home: &Path) -> Result<PathBuf> {
    let expanded = expand(path, home)?;
    if !expanded.is_dir() {
        refuse!(
            Why::Missing,
            "`{}` is not a folder on this machine",
            path.trim()
        );
    }
    let dotted = expanded
        .components()
        .any(|part| matches!(part, std::path::Component::ParentDir));
    if dotted {
        // What `..` leaves depends on links: the system knows.
        return Ok(expanded.canonicalize()?);
    }
    Ok(expanded.components().collect())
}

/// The folders in `path` as [`mphant_protocol::Command::Folders`] lists
/// them, by name, and whether there were more.
pub fn folders(path: &str) -> Result<(PathBuf, Vec<FolderEntry>, bool)> {
    let folder = folder(path, &home())?;
    let mut names: Vec<String> = fs::read_dir(&folder)
        .with_context(|| format!("cannot look into `{}`", folder.display()))?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let kind = entry.file_type().ok()?;
            let is_folder = kind.is_dir() || kind.is_symlink() && entry.path().is_dir();
            (is_folder && !name.starts_with('.')).then_some(name)
        })
        .collect();
    names.sort_by_cached_key(|name| (name.to_lowercase(), name.clone()));
    let more = names.len() > MAX_FOLDER_ENTRIES;
    names.truncate(MAX_FOLDER_ENTRIES);
    let entries = names
        .into_iter()
        .map(|name| FolderEntry {
            // A linked worktree has a file there instead of a folder.
            repo: folder.join(&name).join(".git").exists(),
            name,
        })
        .collect();
    Ok((folder, entries, more))
}

/// The user's home folder.
pub fn home() -> PathBuf {
    std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map_or_else(|| PathBuf::from("/"), PathBuf::from)
}

/// A folder a session was started in.
#[derive(Serialize, Deserialize)]
struct Recent {
    path: String,
    used_at: u64,
}

fn recent_path(home: &Path) -> PathBuf {
    home.join("recent.json")
}

/// The folders sessions were started in, the latest first.
fn recent(home: &Path) -> Vec<Recent> {
    fs::read(recent_path(home))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Remembers in the hub's directory `home` that a session was started in
/// `folder`.
pub fn used(home: &Path, folder: &str, now: u64) -> Result<()> {
    let mut all = recent(home);
    all.retain(|known| known.path != folder);
    all.insert(
        0,
        Recent {
            path: folder.to_owned(),
            used_at: now,
        },
    );
    all.truncate(KEPT);
    store::write_private(&recent_path(home), &serde_json::to_vec(&all)?)
}

/// The folders zoxide and ghq know, where these are on `path`.
pub async fn elsewhere(path: &OsStr) -> Vec<String> {
    elsewhere_within(ASKING, path).await
}

/// [`elsewhere`], where each program has as long as `limit` to answer.
async fn elsewhere_within(limit: Duration, path: &OsStr) -> Vec<String> {
    let (visited, cloned) = tokio::join!(
        ask(limit, path, "zoxide", &["query", "-l"]),
        ask(limit, path, "ghq", &["list", "-p"]),
    );
    visited
        .lines()
        .chain(cloned.lines())
        .map(str::to_owned)
        .collect()
}

/// The folders to propose for a new session: those sessions were started
/// in, then those known `elsewhere`. Each once, and only those that are
/// there.
pub fn known(home: &Path, elsewhere: Vec<String>) -> Vec<KnownFolder> {
    let recent = recent(home)
        .into_iter()
        .map(|known| (known.path, Some(known.used_at)));
    let listed = elsewhere.into_iter().map(|path| (path, None));
    let mut told = HashSet::new();
    recent
        .chain(listed)
        .filter(|(path, _)| path.starts_with('/') && told.insert(path.clone()))
        .filter(|(path, _)| Path::new(path).is_dir())
        .take(MAX_KNOWN)
        .map(|(path, used_at)| KnownFolder {
            repo: in_repository(Path::new(&path)),
            path,
            used_at,
        })
        .collect()
}

/// `program`, looked up on `path`.
pub fn program(path: &OsStr, program: &str) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    std::env::split_paths(path)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(program))
        .find(|file| {
            fs::metadata(file).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
}

/// What `name` prints, if it is on `path`; nothing when it fails.
async fn ask(limit: Duration, path: &OsStr, name: &str, args: &[&str]) -> String {
    let Some(program) = program(path, name) else {
        return String::new();
    };
    let run = Command::new(program)
        .args(args)
        .env("PATH", path)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output();
    match timeout(limit, run).await {
        Ok(Ok(output)) if output.status.success() => {
            String::from_utf8_lossy(&output.stdout).into_owned()
        }
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mphd-files-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir.canonicalize().unwrap()
    }

    /// A program that prints `prints`. It ran once already: macOS looks at a
    /// new program before its first run, which may take longer than one is
    /// waited for.
    fn script(path: &Path, prints: &str) {
        use std::os::unix::fs::PermissionsExt;
        fs::write(path, format!("#!/bin/sh\ncat <<'END'\n{prints}\nEND\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        let ran = (0..50).any(|_| {
            // Another test may start a program while this file is open.
            std::thread::sleep(Duration::from_millis(10));
            std::process::Command::new(path)
                .env("PATH", "/bin")
                .stdout(Stdio::null())
                .status()
                .is_ok_and(|status| status.success())
        });
        assert!(ran, "{} runs", path.display());
    }

    #[tokio::test]
    async fn known_folders_are_the_recent_ones_then_what_other_programs_know() {
        let root = scratch("known");
        let home = root.join("hub");
        fs::create_dir_all(&home).unwrap();
        let at = |name: &str| {
            let dir = root.join(name);
            fs::create_dir_all(&dir).unwrap();
            dir.to_str().unwrap().to_owned()
        };
        let (a, b, c, d) = (at("a"), at("r/b"), at("c"), at("d"));
        at("r/.git");

        // A machine with neither zoxide nor ghq, and no session yet.
        let bare = root.join("bare");
        fs::create_dir_all(&bare).unwrap();
        let none = elsewhere(bare.as_os_str()).await;
        assert_eq!(known(&home, none), []);

        used(&home, &a, 10).unwrap();
        used(&home, &b, 20).unwrap();
        used(&home, &a, 30).unwrap();
        let recent = |path: &str, at| KnownFolder {
            path: path.to_owned(),
            used_at: Some(at),
            repo: path == b,
        };
        let expected = vec![recent(&a, 30), recent(&b, 20)];
        assert_eq!(known(&home, Vec::new()), expected);

        let bin = root.join("bin");
        fs::create_dir_all(&bin).unwrap();
        script(&bin.join("zoxide"), &format!("{c}\n{a}\n/gone/away"));
        script(&bin.join("ghq"), &format!("{d}\n{c}"));
        let path = std::env::join_paths([bin.as_path(), Path::new("/bin")]).unwrap();
        let listed = |path: &str| KnownFolder {
            path: path.to_owned(),
            used_at: None,
            repo: false,
        };
        let expected = vec![recent(&a, 30), recent(&b, 20), listed(&c), listed(&d)];
        // A busy machine may take long to start them.
        let found = elsewhere_within(Duration::from_secs(60), &path).await;
        assert_eq!(known(&home, found), expected);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_folder_lists_its_folders_and_says_which_are_repositories() {
        let root = scratch("list");
        for dir in ["zebra", "Apple/.git", "banana", ".hidden"] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        fs::write(root.join("file"), "").unwrap();
        std::os::unix::fs::symlink(root.join("zebra"), root.join("link")).unwrap();
        let (path, entries, more) = folders(&format!("{}/", root.display())).unwrap();
        assert_eq!(path, root);
        assert!(!more);
        let shown: Vec<_> = entries.iter().map(|e| (e.name.as_str(), e.repo)).collect();
        assert_eq!(
            shown,
            [
                ("Apple", true),
                ("banana", false),
                ("link", false),
                ("zebra", false)
            ]
        );
        assert!(folders("relative").is_err());
        assert!(folders(root.join("file").to_str().unwrap()).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_tilde_is_the_home_folder() {
        let home = Path::new("/home/me");
        assert_eq!(expand("~", home).unwrap(), home);
        assert_eq!(expand("~/src/x", home).unwrap(), home.join("src/x"));
        assert!(expand("~other/x", home).is_err());
    }
}
