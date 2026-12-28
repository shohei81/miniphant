//! Working trees the hub makes for sessions, so that several can work in one
//! repository, and takes away again: git's linked worktrees, beside the
//! repository's main checkout.
//!
//! One that the hub made has a file [`MARK`] in git's own folder of it. No
//! other is ever removed, and none that holds work: git removes it, without
//! force.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use mphant_protocol::{Why, hex};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncReadExt;
use tokio::process::Command;
use tokio::time::timeout;

use crate::agents::{Env, isolate};
use crate::git::repository;
use crate::refusal::{self, Refused, refuse};
use crate::worktree::{git_in, is_git};
use crate::{start, store};

/// Says that the hub made the tree, and which branch it made for it.
const MARK: &str = "miniphant";

/// The file in the hub's own folder with the trees it removed, and how many it
/// has at most.
const REMOVED: &str = "removed-trees.json";
const KEPT: usize = 100;

/// The most files a refusal names.
const NAMED: usize = 3;

/// Whether the hub made the tree whose own folder in the repository `common`
/// is `git_dir`.
pub fn is_ours(git_dir: &Path, common: &Path) -> bool {
    git_dir != common && git_dir.join(MARK).is_file()
}

/// A working tree the hub made.
pub struct Tree {
    git: Git,
    /// Its top folder.
    top: PathBuf,
    /// The branch that was made for it.
    made: Option<Made>,
}

/// A branch the hub made.
#[derive(Clone, Serialize, Deserialize)]
struct Made {
    branch: String,
    /// The commit it began at.
    from: String,
}

/// What it takes to make a tree again that was removed.
#[derive(Serialize, Deserialize)]
struct Removed {
    top: PathBuf,
    /// The repository's main checkout.
    main: PathBuf,
    /// None when it had none checked out.
    branch: Option<String>,
    commit: String,
    made: Option<Made>,
}

impl Removed {
    /// All that are known, the last one first.
    fn all(home: &Path) -> Vec<Self> {
        let read = fs::read(home.join(REMOVED));
        read.ok()
            .and_then(|read| serde_json::from_slice(&read).ok())
            .unwrap_or_default()
    }

    fn keep(self, home: &Path) -> Result<()> {
        let mut all = Self::all(home);
        all.retain(|known| known.top != self.top);
        all.insert(0, self);
        all.truncate(KEPT);
        store::write_private(&home.join(REMOVED), &serde_json::to_vec(&all)?)
    }
}

/// Runs git as the user's own terminal would, hooks and filters included.
struct Git {
    env: Arc<Env>,
    /// Where it runs unless told otherwise.
    dir: PathBuf,
}

impl Git {
    async fn run<S: AsRef<OsStr>>(&self, args: &[S]) -> Result<String> {
        self.run_in(&self.dir, args).await
    }

    /// Runs it in `dir` and returns what it printed.
    async fn run_in<S: AsRef<OsStr>>(&self, dir: &Path, args: &[S]) -> Result<String> {
        /// How long what it said may take to arrive once it has ended.
        const LAST_WORDS: Duration = Duration::from_millis(200);
        let mut git = Command::from(git_in(dir));
        git.args(args)
            .env_clear()
            .envs(self.env.vars())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        isolate(&mut git);
        let mut child = start::spawn(&mut git).await.with_context(refusal::no_git)?;
        let mut stdout = child.stdout.take().context("git's output")?;
        let mut stderr = child.stderr.take().context("git's output")?;
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let status = {
            let mut read = Box::pin(async {
                tokio::join!(stdout.read_to_end(&mut out), stderr.read_to_end(&mut err))
            });
            tokio::select! {
                _ = &mut read => child.wait().await,
                status = child.wait() => {
                    // What a hook left running keeps these open.
                    let _ = timeout(LAST_WORDS, read).await;
                    status
                }
            }
        }
        .context("git cannot run")?;
        if !status.success() {
            let said = String::from_utf8_lossy(&err);
            let mut lines = said.lines().rev().map(str::trim);
            let why = lines.find(|line| !line.is_empty() && !line.starts_with("hint:"));
            let why = why.unwrap_or("it did not say why");
            bail!("git: {}", why.strip_prefix("fatal: ").unwrap_or(why));
        }
        Ok(String::from_utf8_lossy(&out).trim_end().to_owned())
    }

    /// Whether it says something when asked this; not when it fails.
    async fn has(&self, args: &[&str]) -> bool {
        self.run(args).await.is_ok_and(|out| !out.is_empty())
    }
}

/// Makes a working tree of the repository `cwd` is in, on `branch` or on a new
/// one named after `who` works there. Returns it with the folder in it that
/// `cwd` is in its own tree.
pub async fn make(
    cwd: &Path,
    branch: Option<&str>,
    who: &str,
    env: Arc<Env>,
) -> Result<(Tree, PathBuf)> {
    let mut git = Git {
        env,
        dir: cwd.to_owned(),
    };
    let read = git
        .run(&[
            "rev-parse",
            "--path-format=absolute",
            "--git-common-dir",
            "--show-prefix",
        ])
        .await
        .with_context(|| {
            let said = "Choose a folder in a git repository for a working tree";
            Refused(Why::NoRepository, said.into())
        })?;
    let mut lines = read.lines();
    let common = PathBuf::from(lines.next().unwrap_or_default());
    let prefix = lines.next().unwrap_or_default();
    let inside = common.parent().into_iter().flatten().any(is_git);
    if inside {
        refuse!(
            Why::NoRepository,
            "Choose a folder of the main repository: a submodule has no room beside it for a working tree."
        );
    }
    let (main, name) = repository(&common).context("this repository has no folder")?;
    // One such as `.bare` would hide its trees.
    let beside = main.with_file_name(format!("{}.worktrees", name.trim_start_matches('.')));

    // From the folder the session was asked for: another tree may have another
    // commit checked out than the main one.
    let head = git.run(&["rev-parse", "--verify", "-q", "HEAD^{commit}"]);
    let head = head.await.ok();
    git.dir = main.to_owned();
    let known = Known::read(&git).await?;
    let wanted = branch.map(str::trim).filter(|name| !name.is_empty());
    let (branch, start) = match wanted {
        Some(name) => {
            let start = known.start(&git, name).await?;
            (name.to_owned(), start)
        }
        None => (free_name(&git, &known, &beside, who).await?, Start::Head),
    };
    let made = start.make(&git, &branch, head).await?;
    let mut tree = Tree {
        git,
        top: PathBuf::new(),
        made,
    };
    if let Err(error) = tree.check_out(&beside, &branch, &known).await {
        tree.undo().await;
        return Err(error);
    }
    // What git does not have in this commit is not there.
    let mut folder = tree.top.join(prefix);
    while !folder.is_dir() && folder != tree.top {
        folder.pop();
    }
    // As a path is written elsewhere, without a slash at its end.
    let folder = folder.components().collect();
    Ok((tree, folder))
}

/// Makes the tree again that `folder` was in until the hub removed it, in the same
/// place and with the branch it had.
pub async fn make_again(folder: &Path, home: &Path, env: Arc<Env>) -> Result<Tree> {
    let mut known = Removed::all(home).into_iter();
    let removed = known.find(|removed| folder.starts_with(&removed.top));
    let Some(removed) = removed else {
        refuse!(
            Why::Missing,
            "Make {} again yourself, then try again: Miniphant did not make it.",
            folder.display()
        );
    };
    let git = Git {
        env,
        dir: removed.main,
    };
    if !git.dir.is_dir() {
        refuse!(
            Why::Missing,
            "Put the repository {} back first.",
            git.dir.display()
        );
    }
    if removed.top.exists() {
        bail!(
            "Move {} away first: it is something else.",
            removed.top.display()
        );
    }
    let commit = format!("{}^{{commit}}", removed.commit);
    let mut tree = Tree {
        git,
        top: removed.top,
        made: None,
    };
    let top = tree.top.clone();
    let mut args: Vec<&OsStr> = vec!["worktree".as_ref(), "add".as_ref()];
    match &removed.branch {
        Some(branch) => {
            let start = Known::read(&tree.git)
                .await?
                .start(&tree.git, branch)
                .await?;
            tree.made = match start {
                Start::There => None,
                // It went with the tree.
                _ => {
                    let at = ["branch", "-q", "--no-track", branch, &commit];
                    tree.git.run(&at).await.with_context(|| {
                        format!("The commit {} is not there any more", removed.commit)
                    })?;
                    removed.made.clone()
                }
            };
            args.extend([top.as_os_str(), branch.as_ref()]);
        }
        None => args.extend(["--detach".as_ref(), top.as_os_str(), commit.as_ref()]),
    }
    let added = tree.add(&args).await;
    // The hub made the branch also when that was there all the while.
    let new = std::mem::replace(&mut tree.made, removed.made);
    if let Err(error) = added.and_then(|git_dir| tree.mark(&git_dir)) {
        tree.made = new;
        tree.undo().await;
        return Err(error);
    }
    Ok(tree)
}

/// The working trees git knows of a repository, also those whose folder is
/// not there any more.
#[derive(Default)]
struct Known {
    folders: HashSet<PathBuf>,
    /// The branches checked out, and where.
    branches: Vec<(String, PathBuf)>,
}

/// What a branch begins at.
enum Start {
    /// It is there.
    There,
    /// What a remote has under that name.
    Remote(String),
    /// What the session's folder has checked out.
    Head,
}

impl Known {
    async fn read(git: &Git) -> Result<Self> {
        let mut known = Self::default();
        let mut folder = PathBuf::new();
        for line in git.run(&["worktree", "list", "--porcelain"]).await?.lines() {
            if let Some(path) = line.strip_prefix("worktree ") {
                folder = path.into();
                known.folders.insert(folder.clone());
            } else if let Some(branch) = line.strip_prefix("branch refs/heads/") {
                known.branches.push((branch.to_owned(), folder.clone()));
            }
        }
        Ok(known)
    }

    /// How a tree gets the branch `name`, or why it cannot have it.
    async fn start(&self, git: &Git, name: &str) -> Result<Start> {
        // It also takes `@{-1}`, for another name.
        let named = git.run(&["check-ref-format", "--branch", name]).await;
        if !named.is_ok_and(|named| named == name) {
            refuse!(
                Why::Branch,
                "Take another name for the branch: git refuses `{name}`."
            );
        }
        if let Some((_, folder)) = self.branches.iter().find(|(branch, _)| branch == name) {
            let gone = if folder.is_dir() {
                ""
            } else {
                " Or run `git worktree prune`: that folder is gone."
            };
            refuse!(
                Why::Branch,
                "Take another branch: `{name}` is checked out in {}.{gone}",
                folder.display()
            );
        }
        let there = format!("refs/heads/{name}^{{commit}}");
        if git.has(&["rev-parse", "--verify", "-q", &there]).await {
            return Ok(Start::There);
        }
        let remotes = git
            .run(&[
                "for-each-ref",
                "--format=%(refname)",
                &format!("refs/remotes/*/{name}"),
            ])
            .await?;
        let remotes: Vec<&str> = remotes.lines().collect();
        match remotes[..] {
            [] => Ok(Start::Head),
            [one] => Ok(Start::Remote(one.to_owned())),
            _ => {
                let names = remotes.iter().map(|name| &name["refs/remotes/".len()..]);
                let names: Vec<&str> = names.collect();
                refuse!(
                    Why::Branch,
                    "Make one of these branches yours first: {}.",
                    names.join(", ")
                )
            }
        }
    }
}

impl Start {
    /// Makes the branch `name`, unless it is there.
    async fn make(self, git: &Git, name: &str, head: Option<String>) -> Result<Option<Made>> {
        let (track, from) = match self {
            Self::There => return Ok(None),
            Self::Remote(remote) => ("--track", remote),
            Self::Head => (
                "--no-track",
                head.with_context(|| {
                    let said =
                        "Make a first commit in this repository, for a working tree to begin with.";
                    Refused(Why::NoCommit, said.into())
                })?,
            ),
        };
        git.run(&["branch", "-q", track, name, &from]).await?;
        let commit = format!("{from}^{{commit}}");
        let from = git.run(&["rev-parse", "--verify", "-q", &commit]).await?;
        Ok(Some(Made {
            branch: name.to_owned(),
            from,
        }))
    }
}

/// A name for a branch and its tree that nothing has, nor is likely to have
/// had: the agents know a folder's conversations by its path.
async fn free_name(git: &Git, known: &Known, beside: &Path, who: &str) -> Result<String> {
    loop {
        let mut random = [0u8; 2];
        getrandom::fill(&mut random).map_err(|e| anyhow!("no random numbers: {e}"))?;
        let name = format!("{who}-{}", hex::encode(&random));
        let folder = beside.join(&name);
        let branch = format!("refs/heads/{name}");
        let remote = format!("refs/remotes/*/{name}");
        let taken = known.folders.contains(&folder)
            || folder.exists()
            || git.has(&["for-each-ref", &branch, &remote]).await;
        if !taken {
            return Ok(name);
        }
    }
}

/// Makes an empty folder in `beside` for the tree of `branch`, one that nothing
/// had until now.
fn reserve(beside: &Path, branch: &str, known: &Known) -> Result<PathBuf> {
    let name = branch.replace('/', "-");
    let mut number = 1;
    loop {
        let folder = match number {
            1 => beside.join(&name),
            _ => beside.join(format!("{name}-{number}")),
        };
        let cannot = || format!("cannot make the folder {}", folder.display());
        fs::create_dir_all(beside).with_context(cannot)?;
        if known.folders.contains(&folder) {
            number += 1;
            continue;
        }
        match fs::create_dir(&folder) {
            Ok(()) => return Ok(folder),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => number += 1,
            // Another tree was the last in there, and went just now.
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(e).with_context(cannot),
        }
    }
}

impl Tree {
    /// Checks `branch` out in a new folder in `beside`, and marks it.
    async fn check_out(&mut self, beside: &Path, branch: &str, known: &Known) -> Result<()> {
        self.top = reserve(beside, branch, known)?;
        let top = self.top.as_os_str();
        let args = ["worktree".as_ref(), "add".as_ref(), top, branch.as_ref()];
        let git_dir = self.add(&args).await?;
        self.mark(&git_dir)
    }

    /// Has git check the tree out. Returns git's own folder of it.
    async fn add(&self, args: &[&OsStr]) -> Result<String> {
        if let Err(error) = self.git.run(args).await
            // The tree is there also when a hook of the user's was not content.
            && !self.top.join(".git").exists()
        {
            return Err(error);
        }
        self.git
            .run_in(&self.top, &["rev-parse", "--absolute-git-dir"])
            .await
    }

    fn mark(&self, git_dir: &str) -> Result<()> {
        fs::write(
            Path::new(git_dir).join(MARK),
            serde_json::to_vec(&self.made)?,
        )
        .context("cannot mark the working tree")
    }

    /// Takes away what came of making it. No one worked there yet.
    pub async fn undo(self) {
        if self.top.join(".git").exists() {
            let _ = self.take_away().await;
        }
        if !self.top.as_os_str().is_empty() {
            let _ = fs::remove_dir(&self.top);
        }
        self.let_go().await;
    }

    /// The working tree `folder` is in, if the hub made it and it holds nothing
    /// that would be lost with it; else why it has to stay.
    pub async fn removable(folder: &Path, env: Arc<Env>) -> Result<Self> {
        let mut git = Git {
            env,
            dir: folder.to_owned(),
        };
        let read = git
            .run(&[
                "rev-parse",
                "--path-format=absolute",
                "--git-common-dir",
                "--absolute-git-dir",
                "--show-toplevel",
            ])
            .await
            .context("There is no working tree here to remove")?;
        let lines: Vec<&Path> = read.lines().map(Path::new).collect();
        let [common, git_dir, top] = lines[..] else {
            bail!("There is no working tree here to remove.");
        };
        if !is_ours(git_dir, common) {
            refuse!(
                Why::Kept,
                "Miniphant did not make this working tree, so it leaves it alone."
            );
        }
        let (main, _) = repository(common).context("this repository has no folder")?;
        git.dir = main.to_owned();
        let tree = Self {
            git,
            top: top.to_owned(),
            made: serde_json::from_slice(&fs::read(git_dir.join(MARK))?).unwrap_or_default(),
        };
        tree.may_go(git_dir).await?;
        Ok(tree)
    }

    /// Refuses what git would refuse too, before anything has ended, and what
    /// it would not.
    async fn may_go(&self, git_dir: &Path) -> Result<()> {
        // Git knows it by where it was made.
        let known = fs::read_to_string(git_dir.join("gitdir"))?;
        let known = git_dir.join(known.trim_end());
        let known = known.parent().unwrap_or(git_dir);
        if known.canonicalize().ok() != self.top.canonicalize().ok() {
            refuse!(
                Why::Kept,
                "This working tree was moved here from {}, so it stays.",
                known.display()
            );
        }
        if let Ok(why) = fs::read_to_string(git_dir.join("locked")) {
            let why = match why.trim() {
                "" => String::new(),
                why => format!(" ({why})"),
            };
            refuse!(Why::Kept, "This working tree is locked{why}, so it stays.");
        }
        let changed = self
            .git
            .run_in(
                &self.top,
                &[
                    "-c",
                    "core.quotePath=false",
                    "status",
                    "--porcelain",
                    "--untracked-files=normal",
                    "--ignore-submodules=none",
                ],
            )
            .await?;
        if !changed.is_empty() {
            // Two letters and a blank stand before each.
            let files: Vec<&str> = changed.lines().filter_map(|line| line.get(3..)).collect();
            let named = files[..files.len().min(NAMED)].join(", ");
            let more = match files.len().saturating_sub(NAMED) {
                0 => String::new(),
                n => format!(" and {n} more"),
            };
            refuse!(
                Why::Uncommitted,
                "Not everything is committed in this working tree: {named}{more}."
            );
        }
        let nowhere = [
            "rev-list",
            "-1",
            "HEAD",
            "--not",
            "--branches",
            "--tags",
            "--remotes",
        ];
        if !self.git.run_in(&self.top, &nowhere).await?.is_empty() {
            refuse!(
                Why::Uncommitted,
                "This working tree has commits that are on no branch."
            );
        }
        if git_dir.join("modules").is_dir() {
            refuse!(
                Why::Kept,
                "Submodules are checked out in this working tree, and git does not remove one that has any."
            );
        }
        Ok(())
    }

    pub fn top(&self) -> &Path {
        &self.top
    }

    /// Removes it, and its branch if that was made for it and has no commit of
    /// its own. The hub, in its folder `home`, remembers what it was.
    pub async fn remove(self, home: &Path) -> Result<()> {
        let branch = ["symbolic-ref", "-q", "--short", "HEAD"];
        let commit = ["rev-parse", "--verify", "-q", "HEAD^{commit}"];
        let removed = Removed {
            top: self.top.clone(),
            main: self.git.dir.clone(),
            branch: self.git.run_in(&self.top, &branch).await.ok(),
            commit: self.git.run_in(&self.top, &commit).await?,
            made: self.made.clone(),
        };
        self.take_away().await?;
        self.let_go().await;
        removed.keep(home)
    }

    async fn take_away(&self) -> Result<()> {
        let args = [
            "-c".as_ref(),
            // Else git would remove what the user has it not mention.
            "status.showUntrackedFiles=normal".as_ref(),
            "worktree".as_ref(),
            "remove".as_ref(),
            self.top.as_os_str(),
        ];
        self.git.run(&args).await.map(drop)
    }

    /// What was made for a tree that is not there any more goes too.
    async fn let_go(&self) {
        if let Some(beside) = self.top.parent() {
            // Only when it was the last one.
            let _ = fs::remove_dir(beside);
        }
        let Some(Made { branch, from }) = &self.made else {
            return;
        };
        let own = self
            .git
            .run(&[
                "rev-list",
                "-1",
                &format!("refs/heads/{branch}"),
                "--not",
                from,
                &format!("--exclude={branch}"),
                "--branches",
            ])
            .await;
        if own.is_ok_and(|own| own.is_empty()) {
            // Git keeps it when it is checked out elsewhere by now.
            let _ = self.git.run(&["branch", "-q", "-D", branch]).await;
        }
    }
}
