//! Where a session works, as `git` reads it: its repository and branch.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use futures_util::future::join_all;
use tokio::process::Command;

/// How long a folder's reading stands. herdr reports changes to a busy
/// agent's pane many times a second; a branch switched meanwhile shows on
/// the next change after this.
const FRESH: Duration = Duration::from_secs(3);

/// The repository a folder is in, and the branch checked out there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub repo: String,
    /// Absent on a detached head.
    pub branch: Option<String>,
}

/// What the folders read as lately, so a burst of changes runs `git` once.
#[derive(Default)]
pub struct Places(HashMap<String, (Instant, Option<Place>)>);

impl Places {
    /// Reads `folders` again where the last reading is stale, and forgets
    /// the folders not among them.
    pub async fn refresh<'a>(&mut self, folders: impl IntoIterator<Item = &'a str>) {
        let asked: HashSet<&str> = folders.into_iter().collect();
        self.0.retain(|folder, _| asked.contains(folder.as_str()));
        let now = Instant::now();
        let stale: Vec<&str> = asked
            .into_iter()
            .filter(|folder| {
                self.0
                    .get(*folder)
                    .is_none_or(|(read, _)| now.duration_since(*read) >= FRESH)
            })
            .collect();
        let read = join_all(stale.iter().map(|folder| place(folder))).await;
        for (folder, place) in stale.into_iter().zip(read) {
            self.0.insert(folder.to_owned(), (now, place));
        }
    }

    /// Where `folder` was when it was last read.
    pub fn get(&self, folder: &str) -> Option<&Place> {
        self.0.get(folder).and_then(|(_, place)| place.as_ref())
    }
}

/// Reads where `cwd` is. `None` outside a repository, in one without a
/// commit yet, or without `git`.
pub async fn place(cwd: &str) -> Option<Place> {
    let output = Command::new("git")
        .args([
            "-C",
            cwd,
            "rev-parse",
            "--path-format=absolute",
            "--git-common-dir",
        ])
        .args(["--abbrev-ref", "HEAD"])
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse(&String::from_utf8_lossy(&output.stdout))
}

/// `git rev-parse --git-common-dir --abbrev-ref HEAD`, one per line.
fn parse(out: &str) -> Option<Place> {
    let mut lines = out.lines();
    let common = Path::new(lines.next()?);
    // `<repo>/.git` for a checkout and its linked worktrees alike,
    // `<repo>.git` for a bare repository.
    let dir = if common.file_name()? == ".git" {
        common.parent()?
    } else {
        common
    };
    let name = dir.file_name()?.to_string_lossy();
    let repo = name.strip_suffix(".git").unwrap_or(&name).to_owned();
    let branch = lines
        .next()
        .filter(|branch| !branch.is_empty() && *branch != "HEAD")
        .map(str::to_owned);
    Some(Place { repo, branch })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(dir: &Path, args: &[&str]) {
        let status = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    }

    #[tokio::test]
    async fn a_worktree_is_named_after_its_repository_with_its_own_branch() {
        let root = std::env::temp_dir().join(format!("mphd-git-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let repo = root.join("miniphant");
        std::fs::create_dir_all(repo.join("src")).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        let commit = [
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "x",
        ];
        git(&repo, &commit);
        let tree = root.join("feature-tree");
        git(
            &repo,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "feature",
                tree.to_str().unwrap(),
            ],
        );

        async fn at(dir: &Path) -> Option<Place> {
            place(dir.to_str().unwrap()).await
        }
        let main = Place {
            repo: "miniphant".into(),
            branch: Some("main".into()),
        };
        // A folder inside the checkout is in it too.
        assert_eq!(at(&repo.join("src")).await, Some(main.clone()));
        let feature = Place {
            repo: "miniphant".into(),
            branch: Some("feature".into()),
        };
        assert_eq!(at(&tree).await, Some(feature));

        git(&repo, &["checkout", "-q", "--detach"]);
        let detached = Place {
            repo: "miniphant".into(),
            branch: None,
        };
        assert_eq!(at(&repo).await, Some(detached));
        assert_eq!(at(&root).await, None);
        assert_eq!(at(&root.join("gone")).await, None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_bare_repository_drops_its_suffix() {
        let place = parse("/srv/tools.git\nHEAD\n").unwrap();
        assert_eq!(
            place,
            Place {
                repo: "tools".into(),
                branch: None
            }
        );
    }
}
