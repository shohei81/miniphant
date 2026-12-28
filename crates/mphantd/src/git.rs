//! Where a session works, as `git` reads it: its repository and branch, and
//! how much its working tree has changed.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::{Output, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use futures_util::future::join_all;
use mphant_protocol::Changes;
use tokio::process::Command;

use crate::worktree::git_in;
use crate::{start, trees};

/// How long a folder's reading stands. A busy agent's session
/// changes many times a second; a branch switched meanwhile shows on
/// the next change after this.
const FRESH: Duration = Duration::from_secs(3);

/// The repository a folder is in, and the branch checked out there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub repo: String,
    /// Absent on a detached head.
    pub branch: Option<String>,
    /// The hub made this working tree ([`trees`]).
    pub ours: bool,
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

/// How much the folders' working trees have changed, as last counted. Who
/// counts is told by [`Tallies::begin`], so that no folder is counted twice
/// at once nor again for every look at it.
#[derive(Default)]
pub struct Tallies(Mutex<HashMap<String, Tally>>);

#[derive(Default)]
struct Tally {
    changes: Option<Changes>,
    /// When what `changes` says was read, and how long that took.
    read: Option<(Instant, Duration)>,
    counting: bool,
    /// Something changed while it was counted.
    again: bool,
}

/// How much longer than it takes to count a folder its count stands, for
/// those who only look.
const REST: u32 = 10;

impl Tallies {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Tally>> {
        self.0.lock().expect("tallies lock")
    }

    /// Whether to count `folder` now: always when something `changed` in it,
    /// and for a look at it when the last count is old. When it is, the
    /// caller must [`Tallies::finish`].
    pub fn begin(&self, folder: &str, changed: bool) -> bool {
        let mut tallies = self.lock();
        let tally = tallies.entry(folder.to_owned()).or_default();
        if tally.counting {
            tally.again |= changed;
            return false;
        }
        let fresh = tally
            .read
            .is_some_and(|(at, took)| at.elapsed() < FRESH.max(took * REST));
        tally.counting = changed || !fresh;
        tally.counting
    }

    /// The count begun at `started` came to `changes`. Whether to count once
    /// more, as something changed meanwhile.
    pub fn finish(&self, folder: &str, started: Instant, changes: Option<Changes>) -> bool {
        let mut tallies = self.lock();
        let Some(tally) = tallies.get_mut(folder) else {
            return false;
        };
        tally.note(started, changes);
        tally.counting = std::mem::take(&mut tally.again);
        tally.counting
    }

    /// Keeps a count someone made for another reason, begun at `started`.
    pub fn record(&self, folder: &str, started: Instant, changes: Changes) {
        self.lock()
            .entry(folder.to_owned())
            .or_default()
            .note(started, Some(changes));
    }

    pub fn get(&self, folder: &str) -> Option<Changes> {
        self.lock().get(folder)?.changes
    }

    /// Forgets the folders not among `folders`.
    pub fn keep(&self, folders: &HashSet<String>) {
        self.lock()
            .retain(|folder, tally| tally.counting || folders.contains(folder));
    }
}

impl Tally {
    fn note(&mut self, started: Instant, changes: Option<Changes>) {
        // A count that took longer than a later one is older.
        if self.read.is_none_or(|(at, _)| at < started) {
            self.changes = changes;
            self.read = Some((started, started.elapsed()));
        }
    }
}

/// Reads where `cwd` is. `None` outside a repository or without `git`.
pub async fn place(cwd: &str) -> Option<Place> {
    let read = ask_git(
        cwd,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--git-common-dir",
            "--absolute-git-dir",
            "--abbrev-ref",
            "HEAD",
        ],
    )
    .await?;
    let mut place = parse(&String::from_utf8_lossy(&read.stdout))?;
    // Before the first commit `git` names the repository and then fails:
    // `HEAD` is a branch that does not exist yet.
    if !read.status.success() {
        let head = ask_git(cwd, &["symbolic-ref", "--short", "-q", "HEAD"]).await?;
        let branch = String::from_utf8_lossy(&head.stdout);
        place.branch = branch.lines().next().map(str::to_owned);
    }
    Some(place)
}

/// Runs `git` in `cwd`, to read only.
async fn ask_git(cwd: &str, args: &[&str]) -> Option<Output> {
    let mut git = Command::from(git_in(Path::new(cwd)));
    git.args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    start::output(&mut git).await.ok()
}

/// The folder of the repository whose `--git-common-dir` is `common`, and what
/// the repository is called: `<repo>/.git` for a checkout and its linked
/// worktrees alike, `<repo>.git` for a bare one.
pub fn repository(common: &Path) -> Option<(&Path, String)> {
    let dir = if common.file_name()? == ".git" {
        common.parent()?
    } else {
        common
    };
    let name = dir.file_name()?.to_string_lossy();
    let repo = name.strip_suffix(".git").unwrap_or(&name).to_owned();
    Some((dir, repo))
}

/// `git rev-parse --git-common-dir --absolute-git-dir --abbrev-ref HEAD`, one
/// per line.
fn parse(out: &str) -> Option<Place> {
    let mut lines = out.lines();
    let common = Path::new(lines.next()?);
    let (_, repo) = repository(common)?;
    let git_dir = Path::new(lines.next()?);
    let branch = lines
        .next()
        .filter(|branch| !branch.is_empty() && *branch != "HEAD")
        .map(str::to_owned);
    Some(Place {
        repo,
        branch,
        ours: trees::is_ours(git_dir, common),
    })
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
            ours: false,
        };
        // A folder inside the checkout is in it too.
        assert_eq!(at(&repo.join("src")).await, Some(main.clone()));
        let feature = Place {
            repo: "miniphant".into(),
            branch: Some("feature".into()),
            ours: false,
        };
        assert_eq!(at(&tree).await, Some(feature));

        git(&repo, &["checkout", "-q", "--detach"]);
        let detached = Place {
            repo: "miniphant".into(),
            branch: None,
            ours: false,
        };
        assert_eq!(at(&repo).await, Some(detached));
        assert_eq!(at(&root).await, None);
        assert_eq!(at(&root.join("gone")).await, None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn a_repository_is_one_before_its_first_commit() {
        let root = std::env::temp_dir().join(format!("mphd-git-new-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let repo = root.join("fresh");
        std::fs::create_dir_all(repo.join("src")).unwrap();
        git(&repo, &["init", "-q", "-b", "topic/first"]);
        let fresh = Place {
            repo: "fresh".into(),
            branch: Some("topic/first".into()),
            ours: false,
        };
        for dir in [repo.clone(), repo.join("src")] {
            assert_eq!(place(dir.to_str().unwrap()).await, Some(fresh.clone()));
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_folder_is_counted_once_at_a_time_and_not_for_every_look() {
        let tallies = Tallies::default();
        let changes = |files| Changes {
            files,
            added: 1,
            removed: 0,
        };
        assert!(tallies.begin("/a", false));
        // Looks wait for the count that goes on; a change needs another.
        assert!(!tallies.begin("/a", false));
        assert!(!tallies.begin("/a", true));
        let first = Instant::now();
        assert!(tallies.finish("/a", first, Some(changes(1))));
        assert_eq!(tallies.get("/a"), Some(changes(1)));
        // A later count of someone else's stands against an older one.
        let second = first + Duration::from_millis(1);
        tallies.record("/a", second + Duration::from_millis(1), changes(3));
        assert!(!tallies.finish("/a", second, Some(changes(2))));
        assert_eq!(tallies.get("/a"), Some(changes(3)));

        assert!(!tallies.begin("/a", false));
        assert!(tallies.begin("/a", true));
        assert!(tallies.begin("/b", false));
        assert!(!tallies.finish("/b", Instant::now(), None));
        tallies.keep(&HashSet::new());
        // The one still counted is kept until its count is in.
        assert_eq!(tallies.get("/a"), Some(changes(3)));
        assert!(tallies.begin("/b", false));
    }

    #[test]
    fn a_bare_repository_drops_its_suffix() {
        let place = parse("/srv/tools.git\n/srv/tools.git\nHEAD\n").unwrap();
        assert_eq!(
            place,
            Place {
                repo: "tools".into(),
                branch: None,
                ours: false,
            }
        );
    }
}
