//! A session's working folder as clients browse it: its files, and what
//! changed there as `git` reads it. Nothing here changes the folder, its
//! index or its refs; a snapshot only adds objects to the repository, as
//! `git stash create` does.

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context, Result, bail};
use mphant_protocol::{
    DiffTurn, FileBody, FileDiff, FileEntry, FileKind, Hunk, MAX_FILE_BYTES, MAX_FOLDER_ENTRIES,
};

/// How much of a diff is read; the files past it read as too large.
const MAX_PATCH_BYTES: usize = 384 * 1024;

/// The most lines one file's hunks may hold before it reads as too large.
const MAX_FILE_LINES: usize = 3000;

/// How many entries of a folder are asked of `git` whether it ignores them.
const MAX_READ_ENTRIES: usize = 5 * MAX_FOLDER_ENTRIES;

/// How many turns of each session are kept.
const KEPT_TURNS: usize = 20;

/// `path`, relative to the session's folder `cwd`, as a path on disk that
/// is inside it, links resolved.
pub fn inside(cwd: &str, path: &str) -> Result<PathBuf> {
    let cwd = cwd.trim_end();
    let path = path.trim_end();
    let outside = || anyhow::anyhow!("`{path}` is not inside the session's folder");
    let relative = Path::new(path);
    if relative
        .components()
        .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return Err(outside());
    }
    let root = expand_home(cwd)
        .canonicalize()
        .context("the session's folder is gone")?;
    let target = root
        .join(relative)
        .canonicalize()
        .with_context(|| format!("`{path}` is not there"))?;
    if !target.starts_with(&root) {
        return Err(outside());
    }
    Ok(target)
}

/// `~` or `~/...` as the user's home, which some sessions record instead of
/// its path.
fn expand_home(path: &str) -> PathBuf {
    if path == "~" {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home);
        }
    } else if let Some(rest) = path.strip_prefix("~/")
        && let Some(home) = std::env::var_os("HOME")
    {
        return PathBuf::from(home).join(rest);
    }
    PathBuf::from(path)
}

/// Lists the folder `path` in `cwd`, as [`mphant_protocol::Command::Files`]
/// says, and whether it held more than was listed.
pub fn list(cwd: &str, path: &str) -> Result<(Vec<FileEntry>, bool)> {
    let root = inside(cwd, "")?;
    let folder = inside(cwd, path)?;
    if !folder.is_dir() {
        bail!("`{path}` is not a folder");
    }
    let mut entries = Vec::new();
    let mut more = false;
    for entry in std::fs::read_dir(&folder)? {
        if entries.len() == MAX_READ_ENTRIES {
            more = true;
            break;
        }
        // One unreadable entry, e.g. a temp file that vanished or a link
        // whose target is gone, does not fail the whole listing.
        let Ok(entry) = entry else {
            continue;
        };
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name == ".git" {
            continue;
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let (kind, size) = if file_type.is_symlink() {
            // A link reads as what it points at while that is inside.
            match entry.path().canonicalize() {
                Ok(target) if target.starts_with(&root) => kind_of(&target),
                _ => (FileKind::Link, None),
            }
        } else {
            kind_of(&entry.path())
        };
        entries.push(FileEntry { name, kind, size });
    }
    let ignored = ignored(&folder, &entries);
    entries.retain(|e| !ignored.contains(&e.name));
    entries.sort_by(|a, b| {
        (a.kind != FileKind::Folder)
            .cmp(&(b.kind != FileKind::Folder))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    if entries.len() > MAX_FOLDER_ENTRIES {
        entries.truncate(MAX_FOLDER_ENTRIES);
        more = true;
    }
    Ok((entries, more))
}

fn kind_of(path: &Path) -> (FileKind, Option<u64>) {
    match std::fs::metadata(path) {
        Ok(m) if m.is_dir() => (FileKind::Folder, None),
        Ok(m) => (FileKind::File, Some(m.len())),
        Err(_) => (FileKind::Link, None),
    }
}

/// The names among `entries` of `folder` that git ignores; none outside a
/// repository.
fn ignored(folder: &Path, entries: &[FileEntry]) -> std::collections::HashSet<String> {
    let run = || -> Option<Vec<u8>> {
        let mut child = git_in(folder)
            .args(["check-ignore", "-z", "--stdin"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut stdin = child.stdin.take()?;
        let names: Vec<u8> = entries
            .iter()
            .flat_map(|e| e.name.bytes().chain([0]))
            .collect();
        // Written beside the reading: git answers while it reads.
        let writer = std::thread::spawn(move || stdin.write_all(&names));
        let output = child.wait_with_output().ok()?;
        let _ = writer.join();
        Some(output.stdout)
    };
    run()
        .unwrap_or_default()
        .split(|b| *b == 0)
        .filter(|name| !name.is_empty())
        .map(|name| String::from_utf8_lossy(name).into_owned())
        .collect()
}

/// Reads the file `path` in `cwd`: its size and its text, or why not.
pub fn read(cwd: &str, path: &str) -> Result<(u64, FileBody)> {
    let file = inside(cwd, path)?;
    let size = std::fs::metadata(&file)?.len();
    if !file.is_file() {
        bail!("`{path}` is not a file");
    }
    if size > MAX_FILE_BYTES {
        return Ok((size, FileBody::TooLarge));
    }
    let mut bytes = Vec::with_capacity(size as usize);
    std::fs::File::open(&file)?
        .take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Ok((bytes.len() as u64, FileBody::TooLarge));
    }
    let body = if bytes.contains(&0) {
        FileBody::Binary
    } else {
        String::from_utf8(bytes).map_or(FileBody::Binary, |text| FileBody::Text { text })
    };
    Ok((size, body))
}

/// `git`, found where the user's shell would find it, or else where the
/// usual installers put it: a hub started by launchd does not inherit the
/// user's `PATH`.
fn git_bin() -> &'static Path {
    static GIT: OnceLock<PathBuf> = OnceLock::new();
    GIT.get_or_init(|| {
        if let Some(path) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&path) {
                let candidate = dir.join("git");
                if candidate.is_file() {
                    return candidate;
                }
            }
        }
        for path in [
            "/opt/homebrew/bin/git",
            "/usr/local/bin/git",
            "/usr/bin/git",
        ] {
            if Path::new(path).is_file() {
                return PathBuf::from(path);
            }
        }
        PathBuf::from("git")
    })
}

fn git_in(dir: &Path) -> Command {
    let mut git = Command::new(git_bin());
    git.arg("-C")
        .arg(dir)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null());
    git
}

/// Runs `git` in `cwd` and returns what it printed, trimmed.
fn git(cwd: &str, index: Option<&Path>, args: &[&str]) -> Result<String> {
    let mut git = git_in(Path::new(cwd));
    if let Some(index) = index {
        git.env("GIT_INDEX_FILE", index);
    }
    let output = git
        .args(args)
        .stderr(Stdio::piped())
        .output()
        .context("git cannot run")?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        if said.contains("not a git repository") {
            bail!("the session's folder is not in a git repository");
        }
        bail!("git {}: {}", args[0], said.trim());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// The tree of `HEAD` in `cwd`'s repository: the empty tree before the
/// first commit.
pub fn head(cwd: &str) -> Result<String> {
    git(cwd, None, &["rev-parse", "--verify", "-q", "HEAD^{tree}"])
        .or_else(|_| git(cwd, None, &["hash-object", "-t", "tree", "/dev/null"]))
}

/// Records the working tree of `cwd` as it is now, untracked files git
/// does not ignore included, and returns its tree. The repository's index
/// is copied, not touched, so only changed files are read again.
pub fn snapshot(cwd: &str) -> Result<String> {
    static TAKEN: AtomicU64 = AtomicU64::new(0);
    let index = git(
        cwd,
        None,
        &["rev-parse", "--path-format=absolute", "--git-path", "index"],
    )?;
    let copy = std::env::temp_dir().join(format!(
        "mphd-index-{}-{}",
        std::process::id(),
        TAKEN.fetch_add(1, Ordering::Relaxed)
    ));
    struct Removed(PathBuf);
    impl Drop for Removed {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let copy = Removed(copy);
    // A repository without a commit may have no index yet, and a copy left
    // from an interrupted run may be empty: either way start from none.
    if let Ok(meta) = std::fs::metadata(&index)
        && meta.len() > 0
        && std::fs::copy(&index, &copy.0).is_err()
    {
        let _ = std::fs::remove_file(&copy.0);
    }
    let added = git(cwd, Some(&copy.0), &["add", "-A", "--", "."]);
    if added.is_err() {
        // A corrupted copy is no use; read the tree without it.
        let _ = std::fs::remove_file(&copy.0);
        git(cwd, Some(&copy.0), &["add", "-A", "--", "."])
            .with_context(|| format!("could not read the working tree of `{cwd}`"))?;
    }
    git(cwd, Some(&copy.0), &["write-tree"])
}

/// How many files under `cwd` differ between two trees.
pub fn count(cwd: &str, from: &str, to: &str) -> Result<u32> {
    let names = git(
        cwd,
        None,
        &["diff", "--name-only", "-z", "--relative", from, to],
    )?;
    Ok(names.split('\0').filter(|n| !n.is_empty()).count() as u32)
}

/// What changed under `cwd` from the tree `from` to the tree `to`.
pub fn diff(cwd: &str, from: &str, to: &str) -> Result<Vec<FileDiff>> {
    let numstat = git(
        cwd,
        None,
        &["diff", "--numstat", "-z", "-M", "--relative", from, to],
    )?;
    let mut files = parse_numstat(&numstat);
    let mut child = git_in(Path::new(cwd))
        .args(["diff", "--no-color", "--no-ext-diff", "--no-textconv"])
        .args(["-M", "-U3", "--relative", from, to])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("git cannot run")?;
    let mut patch = Vec::new();
    child
        .stdout
        .take()
        .context("git's output")?
        .take(MAX_PATCH_BYTES as u64 + 1)
        .read_to_end(&mut patch)?;
    let cut = patch.len() > MAX_PATCH_BYTES;
    let _ = child.kill();
    let _ = child.wait();
    if cut {
        patch.truncate(MAX_PATCH_BYTES);
    }
    let mut sections = sections(&patch);
    // The last section may be cut short.
    let whole = sections.len() - usize::from(cut && !sections.is_empty());
    sections.truncate(whole);
    for (i, file) in files.iter_mut().enumerate() {
        match sections.get(i) {
            _ if file.binary => {}
            Some(section) => match hunks(section) {
                Some(hunks) => file.hunks = hunks,
                None => file.too_large = true,
            },
            None => file.too_large = true,
        }
    }
    Ok(files)
}

/// `git diff --numstat -z`: `added\tremoved\tpath\0`, or for a rename
/// `added\tremoved\t\0old\0new\0`; `-` for the counts of a binary file.
fn parse_numstat(text: &str) -> Vec<FileDiff> {
    let mut files = Vec::new();
    let mut fields = text.split('\0');
    while let Some(head) = fields.next() {
        let mut parts = head.splitn(3, '\t');
        let (Some(added), Some(removed), Some(path)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let (path, old_path) = if path.is_empty() {
            let old = fields.next().unwrap_or_default().to_owned();
            (fields.next().unwrap_or_default().to_owned(), Some(old))
        } else {
            (path.to_owned(), None)
        };
        files.push(FileDiff {
            path,
            old_path,
            added: added.parse().unwrap_or(0),
            removed: removed.parse().unwrap_or(0),
            binary: added == "-",
            too_large: false,
            hunks: Vec::new(),
        });
    }
    files
}

/// A patch's lines split by file, at each `diff --git`.
fn sections(patch: &[u8]) -> Vec<Vec<&[u8]>> {
    let mut sections: Vec<Vec<&[u8]>> = Vec::new();
    for line in patch.split(|b| *b == b'\n') {
        if line.starts_with(b"diff --git ") {
            sections.push(Vec::new());
        } else if let Some(section) = sections.last_mut() {
            section.push(line);
        }
    }
    sections
}

/// One file's hunks; `None` when they hold too many lines to send.
fn hunks(section: &[&[u8]]) -> Option<Vec<Hunk>> {
    let mut hunks: Vec<Hunk> = Vec::new();
    let mut lines = 0;
    for line in section {
        if let Some(header) = line.strip_prefix(b"@@ -") {
            let header = String::from_utf8_lossy(header);
            let (ranges, context) = header.split_once(" @@").unwrap_or((&header, ""));
            let (old, new) = ranges.split_once(" +").unwrap_or((ranges, ""));
            let start = |range: &str| range.split(',').next().and_then(|n| n.parse().ok());
            hunks.push(Hunk {
                old_start: start(old).unwrap_or(0),
                new_start: start(new).unwrap_or(0),
                context: context.trim().to_owned(),
                lines: Vec::new(),
            });
        } else if let Some(hunk) = hunks.last_mut()
            && matches!(line.first(), Some(b' ' | b'+' | b'-'))
        {
            lines += 1;
            if lines > MAX_FILE_LINES {
                return None;
            }
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            hunk.lines.push(String::from_utf8_lossy(line).into_owned());
        }
    }
    Some(hunks)
}

/// The turns a session's agent took while the hub watched: the tree when
/// each began and when it ended.
#[derive(Default)]
pub struct Turns {
    started: u32,
    kept: VecDeque<Turn>,
}

struct Turn {
    number: u32,
    started_at: u64,
    start: Option<String>,
    end: Option<String>,
    ended: bool,
    files: Option<u32>,
}

impl Turns {
    /// A turn begins at `now`; returns its number, for its snapshot.
    pub fn begin(&mut self, now: u64) -> u32 {
        self.started += 1;
        if self.kept.len() == KEPT_TURNS {
            self.kept.pop_front();
        }
        self.kept.push_back(Turn {
            number: self.started,
            started_at: now,
            start: None,
            end: None,
            ended: false,
            files: None,
        });
        self.started
    }

    /// The turn going on ends; returns its number, for its snapshot.
    pub fn end(&mut self) -> Option<u32> {
        let turn = self.kept.back_mut().filter(|t| !t.ended)?;
        turn.ended = true;
        Some(turn.number)
    }

    /// Keeps the tree a turn began (`start`) or ended with.
    pub fn record(&mut self, number: u32, start: bool, tree: String) {
        if let Some(turn) = self.kept.iter_mut().find(|t| t.number == number) {
            if start {
                turn.start = Some(tree);
            } else {
                turn.end = Some(tree);
            }
        }
    }

    /// The trees turn `number` began and ended with; no end while it goes
    /// on.
    pub fn trees(&self, number: u32) -> Result<(String, Option<String>)> {
        let turn = self
            .kept
            .iter()
            .find(|t| t.number == number)
            .context("no such turn")?;
        let start = turn
            .start
            .clone()
            .context("the folder was not read when this turn began")?;
        Ok((start, turn.end.clone()))
    }

    /// The finished turns whose file count is not known yet, with their
    /// trees.
    pub fn uncounted(&self) -> Vec<(u32, String, String)> {
        self.kept
            .iter()
            .filter(|t| t.files.is_none())
            .filter_map(|t| Some((t.number, t.start.clone()?, t.end.clone()?)))
            .collect()
    }

    pub fn counted(&mut self, number: u32, files: u32) {
        if let Some(turn) = self.kept.iter_mut().find(|t| t.number == number) {
            turn.files = Some(files);
        }
    }

    /// The turns a client may ask the changes of.
    pub fn list(&self) -> Vec<DiffTurn> {
        self.kept
            .iter()
            .filter(|t| t.start.is_some())
            .map(|t| DiffTurn {
                number: t.number,
                started_at: t.started_at,
                files: t.files,
            })
            .collect()
    }
}

/// Whether an agent in herdr status `status` is in the middle of a turn: at
/// work, or waiting on a question within it.
pub fn in_turn(status: &str) -> bool {
    matches!(status, "working" | "blocked")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mphd-worktree-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cwd = dir.to_str().unwrap();
        for args in [
            &["init", "-q", "-b", "main"][..],
            &["config", "user.email", "t@example.com"],
            &["config", "user.name", "t"],
        ] {
            git(cwd, None, args).unwrap();
        }
        dir
    }

    fn write(dir: &Path, path: &str, text: &str) {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn paths_may_not_leave_the_folder() {
        let dir = repo("inside");
        let cwd = dir.to_str().unwrap();
        write(&dir, "src/a.rs", "a\n");
        assert!(inside(cwd, "src/a.rs").is_ok());
        assert!(inside(cwd, "./src").is_ok());
        for path in ["../x", "src/../../x", "/etc/passwd"] {
            let refused = inside(cwd, path).unwrap_err().to_string();
            assert_eq!(
                refused,
                format!("`{path}` is not inside the session's folder")
            );
        }
        std::os::unix::fs::symlink("/etc", dir.join("out")).unwrap();
        assert!(inside(cwd, "out/hosts").is_err());
        let (entries, _) = list(cwd, "").unwrap();
        let out = entries.iter().find(|e| e.name == "out").unwrap();
        assert_eq!(out.kind, FileKind::Link);
        assert!(read(cwd, "out").is_err());
    }

    #[test]
    fn listing_leaves_out_what_git_ignores() {
        let dir = repo("list");
        let cwd = dir.to_str().unwrap();
        write(&dir, ".gitignore", "target/\n*.log\n");
        write(&dir, "target/debug/x", "");
        write(&dir, "run.log", "");
        write(&dir, "src/main.rs", "fn main() {}\n");
        write(&dir, "README.md", "hi\n");
        let (entries, more) = list(cwd, "").unwrap();
        let names: Vec<_> = entries.iter().map(|e| (e.name.as_str(), e.kind)).collect();
        assert_eq!(
            names,
            [
                ("src", FileKind::Folder),
                (".gitignore", FileKind::File),
                ("README.md", FileKind::File),
            ]
        );
        assert!(!more);
        let (inner, _) = list(cwd, "src").unwrap();
        assert_eq!(inner[0].size, Some(13));
    }

    #[test]
    fn files_read_as_text_unless_binary_or_too_large() {
        let dir = repo("read");
        let cwd = dir.to_str().unwrap();
        write(&dir, "a.txt", "héllo\n");
        std::fs::write(dir.join("b.bin"), [0x89, b'P', 0, 1]).unwrap();
        std::fs::write(dir.join("big"), vec![b'x'; MAX_FILE_BYTES as usize + 1]).unwrap();
        assert_eq!(
            read(cwd, "a.txt").unwrap(),
            (
                7,
                FileBody::Text {
                    text: "héllo\n".into()
                }
            )
        );
        assert_eq!(read(cwd, "b.bin").unwrap().1, FileBody::Binary);
        assert_eq!(read(cwd, "big").unwrap().1, FileBody::TooLarge);
        assert!(read(cwd, "").is_err());
    }

    #[test]
    fn working_tree_diff_includes_untracked_files_and_spares_the_index() {
        let dir = repo("diff");
        let cwd = dir.to_str().unwrap();
        // Before the first commit, everything is new.
        write(&dir, "a.rs", "one\ntwo\nthree\n");
        let first = diff(cwd, &head(cwd).unwrap(), &snapshot(cwd).unwrap()).unwrap();
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].added, 3);
        git(cwd, None, &["add", "a.rs"]).unwrap();
        git(cwd, None, &["commit", "-qm", "one"]).unwrap();

        write(&dir, "a.rs", "one\n2\nthree\n");
        write(&dir, "new.txt", "fresh\n");
        std::fs::write(dir.join("pic.png"), [0x89, b'P', 0, 1]).unwrap();
        let files = diff(cwd, &head(cwd).unwrap(), &snapshot(cwd).unwrap()).unwrap();
        let paths: Vec<_> = files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["a.rs", "new.txt", "pic.png"]);
        let a = &files[0];
        assert_eq!((a.added, a.removed), (1, 1));
        assert_eq!(a.hunks.len(), 1);
        assert_eq!((a.hunks[0].old_start, a.hunks[0].new_start), (1, 1));
        assert_eq!(a.hunks[0].lines, [" one", "-two", "+2", " three"]);
        assert_eq!(files[1].hunks[0].lines, ["+fresh"]);
        assert!(files[2].binary && files[2].hunks.is_empty());
        // The repository's own index still knows nothing of them.
        assert_eq!(
            git(cwd, None, &["diff", "--cached", "--name-only"]).unwrap(),
            ""
        );
        assert!(
            git(cwd, None, &["status", "--porcelain"])
                .unwrap()
                .contains("?? new.txt")
        );
    }

    #[test]
    fn a_turn_shows_only_what_changed_during_it() {
        let dir = repo("turns");
        let cwd = dir.to_str().unwrap();
        write(&dir, "a.rs", "one\n");
        write(&dir, "b.rs", "b\n");
        let before = snapshot(cwd).unwrap();
        write(&dir, "b.rs", "b\nmore\n");
        let after = snapshot(cwd).unwrap();
        let files = diff(cwd, &before, &after).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "b.rs");
        assert_eq!(count(cwd, &before, &after).unwrap(), 1);

        let mut turns = Turns::default();
        let first = turns.begin(100);
        assert!(turns.list().is_empty(), "no turn before its start is read");
        turns.record(first, true, before.clone());
        assert_eq!(turns.end(), Some(first));
        assert_eq!(turns.end(), None);
        turns.record(first, false, after.clone());
        assert_eq!(turns.uncounted(), [(first, before.clone(), after.clone())]);
        turns.counted(first, 1);
        assert_eq!(
            turns.list(),
            [DiffTurn {
                number: 1,
                started_at: 100,
                files: Some(1)
            }]
        );
        for _ in 0..KEPT_TURNS {
            turns.begin(200);
        }
        assert!(turns.trees(first).is_err());
    }

    #[test]
    fn a_large_diff_keeps_its_counts_but_no_hunks() {
        let dir = repo("large");
        let cwd = dir.to_str().unwrap();
        let many: String = (0..MAX_FILE_LINES + 1).map(|n| format!("{n}\n")).collect();
        write(&dir, "many.txt", &many);
        write(&dir, "small.txt", "s\n");
        let files = diff(cwd, &head(cwd).unwrap(), &snapshot(cwd).unwrap()).unwrap();
        assert!(files[0].too_large && files[0].hunks.is_empty());
        assert_eq!(files[0].added as usize, MAX_FILE_LINES + 1);
        assert!(!files[1].too_large);
    }

    #[test]
    fn listing_works_outside_a_git_repository() {
        let dir = std::env::temp_dir().join(format!("mphd-worktree-plain-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.txt"), "a").unwrap();
        std::fs::write(dir.join("sub/b.txt"), "b").unwrap();
        let cwd = dir.to_str().unwrap();
        let (entries, _) = list(cwd, "").unwrap();
        let names: Vec<_> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["sub", "a.txt"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn listing_keeps_a_broken_link_and_the_rest_of_the_folder() {
        let dir = std::env::temp_dir().join(format!("mphd-worktree-broken-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("ok.txt"), "ok").unwrap();
        std::os::unix::fs::symlink(dir.join("missing"), dir.join("broken")).unwrap();
        let cwd = dir.to_str().unwrap();
        let (entries, _) = list(cwd, "").unwrap();
        assert!(entries.iter().any(|e| e.name == "ok.txt"));
        let broken = entries.iter().find(|e| e.name == "broken").unwrap();
        assert_eq!(broken.kind, FileKind::Link);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn diff_works_in_a_subdirectory_of_a_repository() {
        let dir = repo("subdiff");
        let cwd = dir.to_str().unwrap();
        write(&dir, "root.txt", "root\n");
        write(&dir, "sub/a.rs", "one\n");
        git(cwd, None, &["add", "."]).unwrap();
        git(cwd, None, &["commit", "-qm", "one"]).unwrap();
        write(&dir, "root.txt", "changed\n");
        write(&dir, "sub/a.rs", "one\ntwo\n");
        let sub = dir.join("sub");
        let sub = sub.to_str().unwrap();
        let files = diff(sub, &head(sub).unwrap(), &snapshot(sub).unwrap()).unwrap();
        let paths: Vec<_> = files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["a.rs"]);
        assert_eq!(files[0].added, 1);
    }
}
