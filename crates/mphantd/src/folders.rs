//! Finds a folder of the home folder by a few letters of its name, for a new
//! session, on a machine where no other program knows its folders.
//!
//! The first search looks through the folders, those nearest to the home
//! folder first, and answers after a moment with what it has. It goes on while
//! somebody asks, and what it saw serves the next letters for a while. Nothing
//! is looked through unless somebody searches.
//!
//! macOS asks the user before a program looks into some folders. The search
//! never causes that: it goes there only once a device listed one of them
//! itself since the hub started, which is when the user was asked.

use std::collections::{HashSet, VecDeque};
use std::fs::{self, DirEntry};
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use mphant_protocol::KnownFolder;

/// How long a search waits for the folders to be looked through before it
/// answers with those seen so far.
const FIRST: Duration = Duration::from_millis(80);
/// How long, how far and how deep the folders are looked through.
const MOST_TIME: Duration = Duration::from_secs(4);
const MOST_FOLDERS: usize = 100_000;
const DEEPEST: usize = 8;
/// It ends when nobody asked for so long.
const ASKED: Duration = Duration::from_secs(2);
/// How long what was seen counts.
const FRESH: Duration = Duration::from_secs(30);
const THREADS: usize = 4;

/// What a project has in its folder, besides `.git`.
const PROJECT: &[&str] = &[
    "Cargo.toml",
    "package.json",
    "pyproject.toml",
    "setup.py",
    "requirements.txt",
    "go.mod",
    "pom.xml",
    "build.gradle",
    "build.gradle.kts",
    "Gemfile",
    "composer.json",
    "deno.json",
    "mix.exs",
    "Package.swift",
    "CMakeLists.txt",
    "Makefile",
];
/// What says of a folder that a program made all that is in it.
const MADE: &[&str] = &["CACHEDIR.TAG", "pyvenv.cfg"];
/// The names such folders have where nothing says so.
const BUILT: &[&str] = &[
    "node_modules",
    "bower_components",
    "target",
    "build",
    "dist",
    "out",
    "obj",
    "vendor",
    "venv",
    "Pods",
    "DerivedData",
    "__pycache__",
    "site-packages",
];
/// Folders that macOS shows as one file, some of which are a library of
/// photos or music that it guards.
const BUNDLES: &[&str] = &[
    "app",
    "bundle",
    "framework",
    "xcodeproj",
    "xcworkspace",
    "xcassets",
    "photoslibrary",
    "musiclibrary",
    "tvlibrary",
    "aplibrary",
    "imovielibrary",
    "fcpbundle",
];
/// The folders in the home folder that macOS asks the user about, or that have
/// a library in them that it does, and how those of clouds begin.
const GUARDED: &[&str] = &[
    "desktop",
    "documents",
    "downloads",
    "movies",
    "music",
    "pictures",
    "box",
    "box sync",
];
const CLOUDS: &[&str] = &[
    "dropbox",
    "google drive",
    "googledrive",
    "icloud",
    "onedrive",
    "pcloud",
    "proton drive",
];

/// What was found by now.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Found {
    /// The best first.
    pub folders: Vec<KnownFolder>,
    /// The folders are still being looked through: ask again.
    pub more: bool,
    /// Where it did not look, as macOS would have asked the user.
    pub closed: Vec<String>,
}

pub(crate) struct Finder {
    home: PathBuf,
    /// The system asks about folders.
    asks: bool,
    /// The guarded folders a device listed itself, by their names.
    opened: Mutex<HashSet<String>>,
    walk: Mutex<Option<Arc<Walk>>>,
}

impl Finder {
    pub fn new(home: &Path) -> Self {
        Self::with(home, cfg!(target_os = "macos"))
    }

    fn with(home: &Path, asks: bool) -> Self {
        Self {
            home: home.to_owned(),
            asks,
            opened: Mutex::default(),
            walk: Mutex::default(),
        }
    }

    /// The name of the guarded folder `path` is in, if the system may still ask
    /// about it.
    fn guarded(&self, path: &Path) -> Option<String> {
        let below = path.strip_prefix(&self.home).ok()?;
        let name = below.components().next()?.as_os_str().to_str()?;
        let opened = self.opened.lock().expect("opened lock");
        (self.asks && is_guarded(name) && !opened.contains(name)).then(|| name.to_owned())
    }

    /// Whether looking at what is in `path` may have the system ask the user.
    pub fn is_closed(&self, path: &Path) -> bool {
        self.guarded(path).is_some()
    }

    /// A device listed the folder `path`, and it could be read.
    pub fn listed(&self, path: &Path) {
        if let Some(name) = self.guarded(path) {
            self.opened.lock().expect("opened lock").insert(name);
            // The next search goes there too.
            *self.walk.lock().expect("walk lock") = None;
        }
    }

    /// The folders whose name has the letters of `query`: see
    /// [`mphant_protocol::Command::FindFolders`]. Blocks for a moment.
    pub fn find(&self, query: &str, limit: usize, given_up: &AtomicBool) -> Found {
        let Some(query) = Query::new(query) else {
            return Found::default();
        };
        let walk = self.walk();
        let (mut found, more) = {
            let seen = walk.wait(FIRST, given_up);
            let folders = seen.folders.iter().filter(|folder| !folder.made);
            let found: Vec<(Rank, String, bool)> = folders
                .filter_map(|one| Some((query.rank(one)?, one.path.clone(), one.repo)))
                .collect();
            (found, !seen.over)
        };
        found.sort_unstable();
        found.truncate(limit);
        let whole = |path: &str| self.home.join(path).to_string_lossy().into_owned();
        Found {
            folders: found
                .into_iter()
                .map(|(_, path, repo)| KnownFolder {
                    path: whole(&path),
                    used_at: None,
                    repo,
                })
                .collect(),
            more,
            closed: walk.closed.iter().map(|name| whole(name)).collect(),
        }
    }

    /// The one that goes on, or whose folders are still fresh, else a new one.
    fn walk(&self) -> Arc<Walk> {
        let mut last = self.walk.lock().expect("walk lock");
        if let Some(walk) = last.as_ref().filter(|walk| walk.is_fresh()) {
            return walk.clone();
        }
        let walk = Arc::new(self.begin());
        for _ in 0..THREADS {
            let walk = walk.clone();
            thread::spawn(move || walk.look());
        }
        last.insert(walk).clone()
    }

    fn begin(&self) -> Walk {
        let mut seen = Seen::new();
        let mut closed = Vec::new();
        for entry in entries(&self.home) {
            let Some(name) = name_of(&entry) else {
                continue;
            };
            // What programs keep for themselves, those of clouds included.
            if self.asks && name == "Library" {
                continue;
            }
            let is_folder = is_folder(&entry);
            if !is_folder && !self.leads_to_folder(&entry) {
                continue;
            }
            let at = seen.folders.len();
            seen.folders.push(Folder::new(name.clone(), 1));
            if self.is_closed(&entry.path()) {
                closed.push(name);
            } else if is_folder {
                seen.near.push_back(at);
            }
        }
        closed.sort_unstable();
        Walk {
            home: self.home.clone(),
            device: fs::metadata(&self.home).map(|home| home.dev()).ok(),
            begun: Instant::now(),
            closed,
            seen: Mutex::new(seen),
            changed: Condvar::new(),
        }
    }

    /// A link to a folder is offered, and nothing below it, as it may lead back
    /// or anywhere. One to where the system asks is left alone.
    fn leads_to_folder(&self, link: &DirEntry) -> bool {
        // An error for what is no link.
        let Ok(to) = fs::read_link(link.path()) else {
            return false;
        };
        let to = self.home.join(to);
        let is_asked = self.asks
            && (to.starts_with(self.home.join("Library"))
                || to.starts_with("/Volumes")
                || to.components().any(|part| part == Component::ParentDir)
                || self.is_closed(&to));
        !is_asked && to.is_dir()
    }
}

fn is_guarded(name: &str) -> bool {
    let name = name.to_lowercase();
    GUARDED.contains(&name.as_str()) || CLOUDS.iter().any(|cloud| name.starts_with(cloud))
}

fn entries(folder: &Path) -> impl Iterator<Item = DirEntry> {
    fs::read_dir(folder).into_iter().flatten().flatten()
}

fn is_folder(entry: &DirEntry) -> bool {
    entry.file_type().is_ok_and(|kind| kind.is_dir())
}

/// The name of a folder that may be worth proposing.
fn name_of(entry: &DirEntry) -> Option<String> {
    let name = entry.file_name().into_string().ok()?;
    let is_bundle = || {
        let end = Path::new(&name).extension();
        end.is_some_and(|end| {
            BUNDLES
                .iter()
                .any(|bundle| end.eq_ignore_ascii_case(bundle))
        })
    };
    let is_left = name.starts_with('.') || BUILT.contains(&name.as_str()) || is_bundle();
    (!is_left).then_some(name)
}

/// The folders as far as they were looked through.
struct Walk {
    home: PathBuf,
    /// The volume of the home folder.
    device: Option<u64>,
    begun: Instant,
    closed: Vec<String>,
    seen: Mutex<Seen>,
    changed: Condvar,
}

struct Seen {
    folders: Vec<Folder>,
    /// Those to look into, each in the order it was seen: what is in a project
    /// comes last.
    near: VecDeque<usize>,
    inside: VecDeque<usize>,
    /// How many are being looked into.
    busy: usize,
    over: bool,
    /// It ended as nobody asked any more.
    left: bool,
    asked: Instant,
}

struct Folder {
    /// Below the home folder.
    path: String,
    /// The same in small letters.
    small: String,
    depth: usize,
    project: bool,
    /// It is in a project.
    inside: bool,
    repo: bool,
    /// A program made what is in it.
    made: bool,
}

impl Folder {
    fn new(path: String, depth: usize) -> Self {
        Self {
            small: path.to_lowercase(),
            path,
            depth,
            project: false,
            inside: false,
            repo: false,
            made: false,
        }
    }
}

/// What one look into a folder says.
#[derive(Default)]
struct Look {
    names: Vec<String>,
    git: bool,
    project: bool,
    made: bool,
}

impl Walk {
    fn seen(&self) -> MutexGuard<'_, Seen> {
        self.seen.lock().expect("seen lock")
    }

    fn is_fresh(&self) -> bool {
        self.begun.elapsed() < FRESH && !self.seen().left
    }

    /// The folders once all were seen, `limit` is over or nobody waits.
    fn wait(&self, limit: Duration, given_up: &AtomicBool) -> MutexGuard<'_, Seen> {
        let since = Instant::now();
        let mut seen = self.seen();
        loop {
            seen.asked = Instant::now();
            let left = limit.saturating_sub(since.elapsed());
            if seen.over || left.is_zero() || given_up.load(Ordering::Relaxed) {
                return seen;
            }
            let woken = self.changed.wait_timeout(seen, left);
            seen = woken.expect("seen lock").0;
        }
    }

    /// Looks into one folder after the other, beside other threads that do.
    fn look(&self) {
        let mut seen = self.seen();
        while !seen.over {
            seen.left = seen.asked.elapsed() > ASKED;
            let next = match seen.near.pop_front() {
                Some(at) => Some(at),
                None => seen.inside.pop_front(),
            };
            let is_enough = seen.folders.len() >= MOST_FOLDERS || self.begun.elapsed() > MOST_TIME;
            if seen.left || is_enough || next.is_none() && seen.busy == 0 {
                seen.over = true;
                self.changed.notify_all();
                return;
            }
            let Some(at) = next else {
                seen = self.changed.wait(seen).expect("seen lock");
                continue;
            };
            seen.busy += 1;
            let path = self.home.join(&seen.folders[at].path);
            drop(seen);
            let look = self.look_into(&path);
            seen = self.seen();
            seen.busy -= 1;
            seen.take(at, look);
            self.changed.notify_all();
        }
    }

    fn look_into(&self, path: &Path) -> Look {
        let mut look = Look::default();
        // Another volume may be far away, and as large as it likes.
        let device = fs::symlink_metadata(path).map(|folder| folder.dev()).ok();
        if device != self.device {
            return look;
        }
        for entry in entries(path) {
            let file = entry.file_name();
            look.git |= file == ".git";
            look.project |= PROJECT.iter().any(|name| file == *name);
            look.made |= MADE.iter().any(|name| file == *name);
            if is_folder(&entry) {
                look.names.extend(name_of(&entry));
            }
        }
        look
    }
}

impl Seen {
    fn new() -> Self {
        Self {
            folders: Vec::new(),
            near: VecDeque::new(),
            inside: VecDeque::new(),
            busy: 0,
            over: false,
            left: false,
            asked: Instant::now(),
        }
    }

    fn take(&mut self, at: usize, look: Look) {
        let folder = &mut self.folders[at];
        folder.made = look.made;
        folder.project = look.git || look.project;
        folder.repo |= look.git;
        if look.made || folder.depth == DEEPEST {
            return;
        }
        let (path, depth, repo) = (folder.path.clone(), folder.depth + 1, folder.repo);
        let inside = folder.inside || folder.project;
        for name in look.names {
            let next = self.folders.len();
            self.folders.push(Folder {
                inside,
                repo,
                ..Folder::new(format!("{path}/{name}"), depth)
            });
            match inside {
                true => self.inside.push_back(next),
                false => self.near.push_back(next),
            }
        }
    }
}

/// What the user typed: the last word is for the folder's name, those before
/// it for anywhere in its path.
struct Query {
    name: String,
    around: Vec<String>,
}

/// The order of what was found, the best first: the letters side by side; the
/// folders of the home folder, projects, others and what is in a project; how
/// the name has the letters; how near it is.
type Rank = (bool, u8, u8, usize, usize);

impl Query {
    fn new(query: &str) -> Option<Self> {
        let query = query.to_lowercase();
        let mut around: Vec<String> = query.split_whitespace().map(str::to_owned).collect();
        let name = around.pop()?;
        Some(Self { name, around })
    }

    fn rank(&self, folder: &Folder) -> Option<Rank> {
        let path = &folder.small;
        let name = &path[path.rfind('/').map_or(0, |at| at + 1)..];
        if !self.around.iter().all(|word| path.contains(word)) {
            return None;
        }
        let fits = match name.find(&self.name) {
            Some(0) if name.len() == self.name.len() => 0,
            Some(0) => 1,
            Some(at) if !name[..at].ends_with(char::is_alphanumeric) => 2,
            Some(_) => 3,
            None if begins_words(&self.name, name) => 4,
            // Deep down too many have a few letters somewhere.
            None if folder.depth == 1 && has_in_order(&self.name, name) => 5,
            None => return None,
        };
        let place = match (folder.depth, folder.inside, folder.project) {
            (1, ..) => 0,
            (_, false, true) => 1,
            (_, false, false) => 2,
            (_, true, _) => 3,
        };
        Some((fits > 3, place, fits, folder.depth, path.len()))
    }
}

fn has_in_order(letters: &str, name: &str) -> bool {
    let mut name = name.chars();
    letters.chars().all(|letter| name.any(|c| c == letter))
}

/// Whether `letters` are the beginnings of words of `name`, in order: `mphde`
/// is `mphant-desk`.
fn begins_words(letters: &str, name: &str) -> bool {
    let letters: Vec<char> = letters.chars().collect();
    // Which of the letters can be the last one used: right before, and anywhere
    // before.
    let mut right_before = vec![false; letters.len() + 1];
    let mut before = right_before.clone();
    before[0] = true;
    let mut starts = true;
    for c in name.chars() {
        let mut here = vec![false; letters.len() + 1];
        for (used, letter) in letters.iter().enumerate() {
            here[used + 1] = *letter == c && (right_before[used] || starts && before[used]);
        }
        for (before, here) in before.iter_mut().zip(&here) {
            *before |= here;
        }
        right_before = here;
        starts = !c.is_alphanumeric();
    }
    before[letters.len()]
}

#[cfg(test)]
mod tests;
