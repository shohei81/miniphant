//! A session's working folder as clients browse it: its files, and what
//! changed there as `git` reads it. Nothing here changes the folder, its
//! index or its refs; a snapshot only adds objects to the repository, as
//! `git stash create` does.

use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::{OsStr, OsString};
use std::fs::{File, Metadata};
use std::io::{Read, Write};
use std::iter;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;

use crate::refusal::{self, Refused, refuse};
use crate::start;
use anyhow::{Context, Result, bail};
use mphant_protocol::{
    Changes, DiffTurn, FileBody, FileDiff, FileEntry, FileKind, Hunk, MAX_FILE_BYTES,
    MAX_FOLDER_ENTRIES, Why, hex,
};

/// How much of a diff is read; the files past it read as too large.
const MAX_PATCH_BYTES: usize = 384 * 1024;

/// The most lines one file's hunks may hold before it reads as too large.
const MAX_FILE_LINES: usize = 3000;
/// How many of the files after a patch that was cut get their changes still.
const MAX_AGAIN: usize = 200;
/// What there is of the patch for these at least.
const MIN_AGAIN_BYTES: usize = MAX_PATCH_BYTES / 8;

/// How many entries of a folder are asked of `git` whether it ignores them.
const MAX_READ_ENTRIES: usize = 5 * MAX_FOLDER_ENTRIES;

/// How many turns of each session are kept.
const KEPT_TURNS: usize = 20;

/// `path`, relative to the session's folder `cwd`, as a path on disk that
/// is inside it, links resolved.
pub fn inside(cwd: &str, path: &str) -> Result<PathBuf> {
    let cwd = cwd.trim_end();
    let path = path.trim_end();
    let outside = || {
        let said = format!("`{path}` is not inside the session's folder");
        anyhow::Error::new(Refused(Why::Outside, said))
    };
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

/// What a device may read by path.
#[derive(Clone)]
pub struct Reader {
    /// The hub's own folder, with the keys that open this machine and others.
    /// Nobody reads there.
    hub: PathBuf,
    user: PathBuf,
    /// The system's folders for secrets, but for the user's own.
    system: Vec<PathBuf>,
    /// Without it a device sees the work and nothing beside it.
    control: bool,
}

/// Where a system keeps what is nobody's work.
const SYSTEM: [&str; 3] = ["/etc", "/root", "/var/root"];

/// Where a Mac keeps the files of iCloud Drive and the like, which may be
/// somebody's work, in the folder that is otherwise for settings.
const CLOUD: [&str; 2] = ["Library/Mobile Documents", "Library/CloudStorage"];

impl Reader {
    /// Whether it reads for a device with control access.
    pub fn control(&self) -> bool {
        self.control
    }

    pub fn new(hub: &Path, user: &Path, control: bool) -> Self {
        let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
        let user = real(user);
        // Root's own home is a home like others.
        let system = SYSTEM.iter().map(|folder| real(Path::new(folder)));
        Self {
            hub: real(hub),
            system: system.filter(|folder| !user.starts_with(folder)).collect(),
            user,
            control,
        }
    }

    /// The folder `cwd` of a session, links resolved, when its files may be
    /// read.
    pub fn root(&self, cwd: &str) -> Result<PathBuf> {
        let root = inside(cwd, "")?;
        self.not_the_hubs(&root)?;
        if self.control {
            return Ok(root);
        }
        if self.user.starts_with(&root) || self.hub.starts_with(&root) {
            refuse!(
                Why::WatchOnly,
                "this device may only watch: it sees no files of a session that works in the home folder"
            );
        }
        // `~/.ssh`, `~/.config/gh`, `~/Library`: where programs keep what
        // they know.
        let hidden = root.strip_prefix(&self.user).is_ok_and(|below| {
            let first = below.as_os_str().as_encoded_bytes();
            let library = cfg!(target_os = "macos")
                && below.starts_with("Library")
                && !CLOUD.iter().any(|cloud| below.starts_with(cloud));
            first.starts_with(b".") || library
        });
        if hidden || self.system.iter().any(|folder| root.starts_with(folder)) {
            refuse!(
                Why::WatchOnly,
                "this device may only watch: it sees no files of a session that works in a folder for settings"
            );
        }
        if in_git(&root) {
            refuse!(
                Why::WatchOnly,
                "this device may only watch: it sees nothing of git's own files"
            );
        }
        Ok(root)
    }

    /// `path` in the session's folder `cwd`, as [`inside`] says.
    pub fn path(&self, cwd: &str, path: &str) -> Result<PathBuf> {
        let root = self.root(cwd)?;
        let target = inside(cwd, path)?;
        self.not_the_hubs(&target)?;
        if !self.control {
            // As they are left out where files are listed.
            if in_git(&target) {
                refuse!(
                    Why::WatchOnly,
                    "this device may only watch: it sees nothing of git's own files"
                );
            }
            if !ignored_below(&root, iter::once(target.as_path())).is_empty() {
                refuse!(
                    Why::WatchOnly,
                    "this device may only watch: it sees no files that git ignores"
                );
            }
        }
        Ok(target)
    }

    /// `path` as [`path`](Self::path) for a page that was opened from `folder`:
    /// see [`mphant_protocol::Command::Download`]. A page is not to learn why it
    /// gets nothing.
    pub fn for_page(&self, cwd: &str, path: &str, folder: &str) -> Result<PathBuf> {
        let found = || -> Result<Option<PathBuf>> {
            let (root, own) = (self.root(cwd)?, inside(cwd, folder)?);
            let target = self.path(cwd, path)?;
            let shows = |path: &Path| {
                let mut parts = path.components();
                parts.all(|part| match part {
                    Component::Normal(name) => {
                        name == ".well-known" || !name.as_encoded_bytes().starts_with(b".")
                    }
                    _ => true,
                })
            };
            let is_shown = shows(Path::new(path)) && target.strip_prefix(&root).is_ok_and(shows);
            let is_beside = if self.user.starts_with(&own) {
                target.parent() == Some(&own)
            } else {
                target.starts_with(&own) || !self.user.starts_with(&root)
            };
            Ok((is_shown && is_beside).then_some(target))
        };
        match found() {
            Ok(Some(target)) => Ok(target),
            _ => refuse!(Why::Missing, "there is no such file for a page"),
        }
    }

    /// Those of `files`, links resolved, in the folder [`Reader::root`] gave
    /// that [`Reader::path`] refuses for what git says of them.
    pub fn refused<'a>(
        &self,
        root: &Path,
        files: impl Iterator<Item = &'a Path> + Clone,
    ) -> HashSet<&'a Path> {
        if self.control {
            return HashSet::new();
        }
        let ignored = ignored_below(root, files.clone());
        let hidden = |file: &Path| file.ancestors().any(|on_way| ignored.contains(on_way));
        files.filter(|file| in_git(file) || hidden(file)).collect()
    }

    /// The file at the absolute `path`, for a device that may read any.
    pub fn anywhere(&self, path: &str) -> Result<PathBuf> {
        if !self.control {
            refuse!(
                Why::WatchOnly,
                "this device is paired read-only; it reads only files in the session's folder"
            );
        }
        let target = Path::new(path)
            .canonicalize()
            .with_context(|| format!("cannot read `{path}`"))?;
        // What devices put there themselves.
        if !target.starts_with(self.hub.join("uploads")) {
            self.not_the_hubs(&target)?;
        }
        Ok(target)
    }

    fn not_the_hubs(&self, path: &Path) -> Result<()> {
        if self.is_hubs(path) {
            refuse!(Why::Outside, "the hub's own folder is read by nobody");
        }
        Ok(())
    }

    pub fn is_hubs(&self, path: &Path) -> bool {
        path.starts_with(&self.hub)
    }
}

/// Whether a file or folder of this `name` is git's own, also where the disk
/// takes `.GIT` for the same.
pub fn is_git(name: &OsStr) -> bool {
    name.eq_ignore_ascii_case(".git")
}

fn in_git(path: &Path) -> bool {
    path.components().any(|part| is_git(part.as_os_str()))
}

pub fn in_repository(folder: &Path) -> bool {
    folder.ancestors().any(|above| above.join(".git").exists())
}

/// What hides `targets`, below `root`: those that git ignores, and the
/// repositories they are in where one further up ignores these. Each
/// repository on the way is asked by its own rules, and where git cannot tell
/// everything counts as ignored.
fn ignored_below<'a>(root: &Path, targets: impl Iterator<Item = &'a Path>) -> HashSet<&'a Path> {
    let mut repositories = HashMap::from([(root, in_repository(root))]);
    let mut asked: HashMap<&Path, HashSet<&Path>> = HashMap::new();
    for target in targets {
        let mut below = target;
        for folder in target.ancestors().skip(1) {
            if !folder.starts_with(root) {
                break;
            }
            let is_one = repositories
                .entry(folder)
                .or_insert_with(|| folder.join(".git").exists());
            if *is_one {
                asked.entry(folder).or_default().insert(below);
                below = folder;
            }
        }
    }
    let mut hidden = HashSet::new();
    for (repository, mut paths) in asked {
        if let Some(ignored) = ignored(repository, paths.iter().map(|path| path.as_os_str())) {
            paths.retain(|path| ignored.contains(path.as_os_str()));
        }
        hidden.extend(paths);
    }
    hidden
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
pub fn list(reader: &Reader, cwd: &str, path: &str) -> Result<(Vec<FileEntry>, bool)> {
    let root = reader.root(cwd)?;
    let folder = reader.path(cwd, path)?;
    if !folder.is_dir() {
        refuse!(Why::Missing, "`{path}` is not a folder");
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
        if is_git(name.as_ref()) {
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
    let names = entries.iter().map(|entry| OsStr::new(&entry.name));
    let ignored = match ignored(&folder, names) {
        Some(ignored) => ignored,
        None if reader.control || !in_repository(&folder) => HashSet::new(),
        None => bail!("git cannot tell what it ignores here"),
    };
    entries.retain(|e| !ignored.contains(OsStr::new(&e.name)));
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

/// Those of `paths`, absolute or in `folder`, that git ignores by the rules of
/// the repository `folder` is in. `None` when it cannot tell, as outside one.
fn ignored<'a>(folder: &Path, paths: impl Iterator<Item = &'a OsStr>) -> Option<HashSet<OsString>> {
    let run = || -> Option<Vec<u8>> {
        let mut git = git_in(folder);
        git.args(["check-ignore", "-z", "--stdin"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = start::spawn_now(&mut git).ok()?;
        let mut stdin = child.stdin.take()?;
        let mut asked = Vec::new();
        for path in paths {
            asked.extend_from_slice(path.as_bytes());
            asked.push(0);
        }
        // Written beside the reading: git answers while it reads.
        let writer = std::thread::spawn(move || stdin.write_all(&asked));
        let output = child.wait_with_output().ok()?;
        let _ = writer.join();
        matches!(output.status.code(), Some(0 | 1)).then_some(output.stdout)
    };
    let ignored = run()?;
    let ignored = ignored.split(|b| *b == 0).filter(|path| !path.is_empty());
    Some(
        ignored
            .map(|path| OsStr::from_bytes(path).to_owned())
            .collect(),
    )
}

/// Reads the file `path` in `cwd`: its size and its text, or why not.
pub fn read(reader: &Reader, cwd: &str, path: &str) -> Result<(u64, FileBody)> {
    let file = reader.path(cwd, path)?;
    let size = std::fs::metadata(&file)?.len();
    if !file.is_file() {
        refuse!(Why::Missing, "`{path}` is not a file");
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

/// A `git` that runs in `dir` and takes no locks it can do without.
pub fn git_in(dir: &Path) -> Command {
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
    git.args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
    let output = start::spawn_now(&mut git)
        .and_then(Child::wait_with_output)
        .with_context(refusal::no_git)?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        if said.contains("not a git repository") {
            refuse!(
                Why::NoRepository,
                "the session's folder is not in a git repository"
            );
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
    let index = git(
        cwd,
        None,
        &["rev-parse", "--path-format=absolute", "--git-path", "index"],
    )?;
    struct Private(PathBuf);
    impl Drop for Private {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let mut random = [0u8; 8];
    getrandom::fill(&mut random).context("no system randomness")?;
    let folder = std::env::temp_dir().join(format!("mphd-index-{}", hex::encode(&random)));
    // Everybody may look into the system's folder, and git writes an index
    // for all to read.
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&folder)
        .with_context(|| format!("cannot create {}", folder.display()))?;
    let folder = Private(folder);
    let copy = folder.0.join("index");
    // A repository without a commit may have no index yet, and one an
    // interrupted run left may be empty: either way start from none.
    if let Ok(meta) = std::fs::metadata(&index)
        && meta.len() > 0
        && copy_index(Path::new(&index), &copy, &meta).is_err()
    {
        let _ = std::fs::remove_file(&copy);
    }
    let added = git(cwd, Some(&copy), &["add", "-A", "--", "."]);
    if added.is_err() {
        // A corrupted copy is no use; read the tree without it.
        let _ = std::fs::remove_file(&copy);
        git(cwd, Some(&copy), &["add", "-A", "--", "."])
            .with_context(|| format!("could not read the working tree of `{cwd}`"))?;
    }
    git(cwd, Some(&copy), &["write-tree"])
}

/// With the time it was written at: git tells a changed file by its size and
/// its time, and looks into those as young as the index, which may have changed
/// again in the same second. A younger copy would hide that change for good.
fn copy_index(index: &Path, copy: &Path, meta: &Metadata) -> std::io::Result<()> {
    std::fs::copy(index, copy)?;
    let copy = File::options().write(true).open(copy)?;
    copy.set_modified(meta.modified()?)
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

/// The files changed under `cwd` from the tree `from` to the tree `to`, with
/// their counts and without their hunks.
fn numstat(cwd: &str, from: &str, to: &str) -> Result<Vec<FileDiff>> {
    let numstat = git(
        cwd,
        None,
        &["diff", "--numstat", "-z", "-M", "--relative", from, to],
    )?;
    Ok(parse_numstat(&numstat))
}

/// How much changed in `files`.
pub fn sum(files: &[FileDiff]) -> Changes {
    files.iter().fold(Changes::default(), |sum, file| Changes {
        files: sum.files + 1,
        added: sum.added.saturating_add(file.added),
        removed: sum.removed.saturating_add(file.removed),
    })
}

/// How much the working tree of `cwd` has changed against `HEAD`, when
/// `tree` is its [`snapshot`].
pub fn changes(cwd: &str, tree: &str) -> Result<Changes> {
    Ok(sum(&numstat(cwd, &head(cwd)?, tree)?))
}

/// What changed under `cwd` from the tree `from` to the tree `to`.
pub fn diff(cwd: &str, from: &str, to: &str) -> Result<Vec<FileDiff>> {
    let mut files = numstat(cwd, from, to)?;
    let (whole, sent) = {
        let mut all: Vec<&mut FileDiff> = files.iter_mut().collect();
        fill(&mut all, &patch(cwd, &[from, to], MAX_PATCH_BYTES)?)
    };
    // One that is long does not take the place of the short ones after it.
    let after = files.iter_mut().skip(whole);
    let short = after.filter(|file| {
        let lines = file.added as usize + file.removed as usize;
        !file.binary && file.hunks.is_empty() && lines <= MAX_FILE_LINES
    });
    let mut rest: Vec<&mut FileDiff> = short.take(MAX_AGAIN).collect();
    if !rest.is_empty() {
        let paths = rest.iter().flat_map(|file| {
            let old = file.old_path.iter();
            old.chain([&file.path])
                .map(|path| format!(":(literal){path}"))
        });
        let paths: Vec<String> = paths.collect();
        let mut which = vec![from, to, "--"];
        which.extend(paths.iter().map(String::as_str));
        let left = MAX_PATCH_BYTES.saturating_sub(sent).max(MIN_AGAIN_BYTES);
        fill(&mut rest, &patch(cwd, &which, left)?);
    }
    Ok(files)
}

/// Gives `files` their hunks out of the patch of exactly these, which may be cut.
/// Returns how many have all of it, and how many bytes were taken.
fn fill(files: &mut [&mut FileDiff], (patch, cut): &(Vec<u8>, bool)) -> (usize, usize) {
    let mut sections = sections(patch);
    // The last section may be cut short, within a line.
    let whole = match cut {
        true => sections.len().saturating_sub(1),
        false => files.len(),
    };
    if *cut && let Some(section) = sections.get_mut(whole) {
        section.pop();
    }
    let mut sent = 0;
    for (i, file) in files.iter_mut().enumerate() {
        if file.binary {
            continue;
        }
        file.too_large = i >= whole;
        if let Some(section) = sections.get(i) {
            let is_all;
            (file.hunks, is_all) = hunks(section);
            file.too_large |= !is_all;
            let lines = file.hunks.iter().flat_map(|hunk| &hunk.lines);
            sent += lines.map(String::len).sum::<usize>();
        }
    }
    (whole, sent)
}

/// What the working tree of `cwd` has changed against `HEAD`, as git's patch in
/// whole lines, and whether more of it is left out.
pub fn uncommitted(cwd: &str) -> Result<(String, bool)> {
    let (from, to) = (head(cwd)?, snapshot(cwd)?);
    let (mut patch, cut) = patch(cwd, &[&from, &to], MAX_PATCH_BYTES)?;
    if cut {
        let end = patch.iter().rposition(|b| *b == b'\n');
        patch.truncate(end.map_or(0, |end| end + 1));
    }
    Ok((String::from_utf8_lossy(&patch).into_owned(), cut))
}

/// The patch of `which`, two trees and what of them, at most `most` bytes of it,
/// and whether there is more.
fn patch(cwd: &str, which: &[&str], most: usize) -> Result<(Vec<u8>, bool)> {
    let mut git = git_in(Path::new(cwd));
    git.args(["diff", "--no-color", "--no-ext-diff", "--no-textconv"])
        .args(["-M", "-U3", "--relative"])
        .args(which)
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = start::spawn_now(&mut git).context("git cannot run")?;
    let mut patch = Vec::new();
    child
        .stdout
        .take()
        .context("git's output")?
        .take(most as u64 + 1)
        .read_to_end(&mut patch)?;
    let cut = patch.len() > most;
    let _ = child.kill();
    let _ = child.wait();
    if cut {
        patch.truncate(most);
    }
    Ok((patch, cut))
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

/// One file's hunks, and whether they are all: the first [`MAX_FILE_LINES`] lines
/// are sent.
fn hunks(section: &[&[u8]]) -> (Vec<Hunk>, bool) {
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
                return (hunks, false);
            }
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            hunk.lines.push(String::from_utf8_lossy(line).into_owned());
        }
    }
    (hunks, true)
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

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use super::*;

    /// A device with control, on a machine whose hub is elsewhere.
    fn any() -> Reader {
        Reader::new(Path::new("/no/hub"), Path::new("/no/home"), true)
    }

    /// A folder that is gone when the test ends, also when that fails.
    struct Scratch(PathBuf);

    impl std::ops::Deref for Scratch {
        type Target = Path;

        fn deref(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn scratch(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("mphd-worktree-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    fn repo(name: &str) -> Scratch {
        let dir = scratch(name);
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

    /// By size and time alone git tells no two changes of one moment apart.
    #[test]
    fn a_change_of_the_moment_the_index_was_written_in_is_seen() {
        let dir = repo("moment");
        let cwd = dir.to_str().unwrap();
        // This time cannot be set, and gives the second one away.
        git(cwd, None, &["config", "core.trustctime", "false"]).unwrap();
        let moment = SystemTime::now() - Duration::from_secs(60);
        let then = |path: &str| {
            let file = File::options().write(true).open(dir.join(path));
            file.unwrap().set_modified(moment).unwrap();
        };
        write(&dir, "a.txt", "one\n");
        then("a.txt");
        git(cwd, None, &["add", "."]).unwrap();
        then(".git/index");
        let before = snapshot(cwd).unwrap();
        write(&dir, "a.txt", "two\n");
        then("a.txt");
        assert_ne!(snapshot(cwd).unwrap(), before);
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
        let (entries, _) = list(&any(), cwd, "").unwrap();
        let out = entries.iter().find(|e| e.name == "out").unwrap();
        assert_eq!(out.kind, FileKind::Link);
        assert!(read(&any(), cwd, "out").is_err());
    }

    #[test]
    fn nobody_reads_the_hubs_own_folder_and_all_may_what_was_uploaded() {
        let user = repo("hubs");
        write(&user, ".mphant/device-key", "key\n");
        write(&user, ".mphant/uploads/a.png", "png\n");
        write(&user, "notes.txt", "hi\n");
        std::os::unix::fs::symlink(".mphant", user.join("way")).unwrap();
        let hub = user.join(".mphant");
        let reader = Reader::new(&hub, &user, true);
        let cwd = user.to_str().unwrap();
        assert!(read(&reader, cwd, "notes.txt").is_ok());
        for path in [".mphant/device-key", "way/device-key", ".mphant"] {
            assert!(reader.path(cwd, path).is_err(), "{path}");
        }
        assert!(reader.root(hub.to_str().unwrap()).is_err());
        let absolute = |path: &str| reader.anywhere(hub.join(path).to_str().unwrap());
        assert!(absolute("device-key").is_err());
        assert!(absolute("uploads/../device-key").is_err());
        assert!(absolute("uploads/a.png").is_ok());
    }

    #[test]
    fn a_device_that_may_only_watch_reads_what_is_listed_and_no_home() {
        let user = scratch("watch");
        let project = user.join("proj");
        write(&project, ".gitignore", ".env\nbuild/\n");
        git(project.to_str().unwrap(), None, &["init", "-q"]).unwrap();
        write(&project, ".env", "SECRET=1\n");
        write(&project, "src/main.rs", "fn main() {}\n");
        // A repository of its own in what the outer one ignores.
        write(&project, "build/dep/readme", "hi\n");
        git(
            project.join("build/dep").to_str().unwrap(),
            None,
            &["init", "-q"],
        )
        .unwrap();
        write(&user, ".ssh/id_ed25519", "key\n");
        std::os::unix::fs::symlink(".env", project.join("env")).unwrap();

        let hub = user.join(".mphant");
        let watch = Reader::new(&hub, &user, false);
        let control = Reader::new(&hub, &user, true);
        let cwd = project.to_str().unwrap();
        assert!(read(&watch, cwd, "src/main.rs").is_ok());
        for path in [
            ".env",
            "env",
            ".git/config",
            ".git",
            "build",
            "build/dep/readme",
        ] {
            assert!(watch.path(cwd, path).is_err(), "{path}");
            assert!(control.path(cwd, path).is_ok(), "{path}");
        }
        assert!(list(&watch, cwd, "build").is_err());
        for above in [&*user, user.parent().unwrap()] {
            assert!(watch.root(above.to_str().unwrap()).is_err());
        }
        assert!(
            control
                .path(user.to_str().unwrap(), ".ssh/id_ed25519")
                .is_ok()
        );
        for secret in [user.join(".ssh"), "/etc".into(), "/etc/ssh".into()] {
            let secret = secret.to_str().unwrap();
            assert!(watch.root(secret).is_err(), "{secret}");
            assert!(control.root(secret).is_ok(), "{secret}");
        }
        if cfg!(target_os = "macos") {
            write(&user, "Library/Keychains/login", "key\n");
            write(&user, "Library/Mobile Documents/proj/a.md", "hi\n");
            let library = |folder: &str| user.join("Library").join(folder);
            for secret in ["", "Keychains"] {
                assert!(watch.root(library(secret).to_str().unwrap()).is_err());
            }
            let work = library("Mobile Documents/proj");
            assert!(watch.root(work.to_str().unwrap()).is_ok());
        }
        // Root works in its own home, though that is one of the system's.
        let root = Reader::new(&hub, Path::new("/etc"), false);
        assert!(root.root("/etc/ssh").is_ok());

        // A repository git cannot read hides everything.
        write(&project, ".git/config", "[core\n");
        assert!(watch.path(cwd, "src/main.rs").is_err());
        assert!(list(&watch, cwd, "").is_err());
        assert!(list(&control, cwd, "").is_ok());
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
        let (entries, more) = list(&any(), cwd, "").unwrap();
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
        let (inner, _) = list(&any(), cwd, "src").unwrap();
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
            read(&any(), cwd, "a.txt").unwrap(),
            (
                7,
                FileBody::Text {
                    text: "héllo\n".into()
                }
            )
        );
        assert_eq!(read(&any(), cwd, "b.bin").unwrap().1, FileBody::Binary);
        assert_eq!(read(&any(), cwd, "big").unwrap().1, FileBody::TooLarge);
        assert!(read(&any(), cwd, "").is_err());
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
    fn a_large_diff_shows_its_beginning_and_all_of_its_counts() {
        let dir = repo("large");
        let cwd = dir.to_str().unwrap();
        let many: String = (0..MAX_FILE_LINES + 1).map(|n| format!("{n}\n")).collect();
        write(&dir, "many.txt", &many);
        write(&dir, "small.txt", "s\n");
        let files = diff(cwd, &head(cwd).unwrap(), &snapshot(cwd).unwrap()).unwrap();
        assert!(files[0].too_large);
        assert_eq!(files[0].hunks[0].lines.len(), MAX_FILE_LINES);
        assert_eq!(files[0].added as usize, MAX_FILE_LINES + 1);
        assert!(!files[1].too_large);
        let (patch, cut) = uncommitted(cwd).unwrap();
        assert!(!cut && patch.ends_with("\n+s\n"), "{patch}");
        write(&dir, "huge.txt", &"一二三\n".repeat(MAX_PATCH_BYTES / 10));
        let (patch, cut) = uncommitted(cwd).unwrap();
        assert!(cut && patch.len() <= MAX_PATCH_BYTES && patch.ends_with("一二三\n"));
        // What is cut within a line, and within a letter, ends before it.
        std::fs::write(
            dir.join("huge.txt"),
            format!("{}\n", "一".repeat(400)).repeat(400),
        )
        .unwrap();
        let files = diff(cwd, &head(cwd).unwrap(), &snapshot(cwd).unwrap()).unwrap();
        let huge = &files[0];
        assert!(huge.path == "huge.txt" && huge.too_large, "{}", huge.path);
        let lines = &huge.hunks[0].lines;
        assert!(lines.len() > 200 && lines.iter().all(|line| line.len() == 1201));
        assert!(files[1].too_large && files[1].hunks.is_empty(), "after it");
        let small = &files[2];
        assert!(!small.too_large && small.hunks[0].lines == ["+s"], "short");
    }

    #[test]
    fn listing_works_outside_a_git_repository() {
        let dir = scratch("plain");
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.txt"), "a").unwrap();
        std::fs::write(dir.join("sub/b.txt"), "b").unwrap();
        let cwd = dir.to_str().unwrap();
        let (entries, _) = list(&any(), cwd, "").unwrap();
        let names: Vec<_> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["sub", "a.txt"]);
    }

    #[test]
    fn listing_keeps_a_broken_link_and_the_rest_of_the_folder() {
        let dir = scratch("broken");
        std::fs::write(dir.join("ok.txt"), "ok").unwrap();
        std::os::unix::fs::symlink(dir.join("missing"), dir.join("broken")).unwrap();
        let cwd = dir.to_str().unwrap();
        let (entries, _) = list(&any(), cwd, "").unwrap();
        assert!(entries.iter().any(|e| e.name == "ok.txt"));
        let broken = entries.iter().find(|e| e.name == "broken").unwrap();
        assert_eq!(broken.kind, FileKind::Link);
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
