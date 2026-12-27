//! Finds files and lines in a session's working folder. What git ignores is
//! left out inside a repository, `.git` always, and links never lead out of
//! the folder.

use std::cmp::Reverse;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use anyhow::{Result, bail};
use grep_matcher::Matcher;
use grep_regex::{RegexMatcher, RegexMatcherBuilder};
use grep_searcher::{BinaryDetection, SearcherBuilder, Sink, SinkMatch};
use ignore::WalkBuilder;
use mphant_protocol::{MAX_FOUND, TextMatch};

use crate::worktree::{Reader, is_git};

/// The most files looked at, for a session that works in a folder as large
/// as the home folder.
const MAX_FILES: usize = 300_000;

/// Characters of a found line that are sent.
const MAX_LINE: usize = 400;

/// Characters kept before the match when a long line is cut.
const BEFORE: usize = 60;

/// Threads that search files at once, at most.
const MAX_THREADS: usize = 6;

/// Stands for a search nobody waits for any more.
fn cancelled(flag: &AtomicBool) -> Result<()> {
    if flag.load(Ordering::Relaxed) {
        bail!("the search was cancelled");
    }
    Ok(())
}

/// Files found before the first are handed on. It doubles each time, as git is
/// asked of all of them at once for a device that may only watch.
const AT_FIRST: usize = 512;

/// Hands every file in `root` the device may read to `each`, by name, with its
/// path relative to `root` and whether it is a link, until `each` says to stop.
/// Returns whether there were more than [`MAX_FILES`].
fn walk(
    reader: &Reader,
    root: &Path,
    flag: &AtomicBool,
    mut each: impl FnMut(&str, bool) -> bool,
) -> Result<bool> {
    let hidden = reader.clone();
    // A folder that cannot be read does not end the search.
    let mut files = WalkBuilder::new(root)
        .hidden(false)
        .ignore(false)
        .follow_links(false)
        .sort_by_file_name(Ord::cmp)
        .filter_entry(move |entry| !is_git(entry.file_name()) && !hidden.is_hubs(entry.path()))
        .build()
        .flatten()
        .take_while(|_| !flag.load(Ordering::Relaxed))
        .filter_map(|entry| {
            let kind = entry.file_type()?;
            if kind.is_file() {
                return Some((entry.into_path(), None));
            }
            let target = kind
                .is_symlink()
                .then(|| entry.path().canonicalize().ok())??;
            let there = target.starts_with(root) && !reader.is_hubs(&target) && target.is_file();
            there.then(|| (entry.into_path(), Some(target)))
        });
    let mut looked = 0;
    let mut at_once = AT_FIRST;
    loop {
        let some: Vec<(PathBuf, Option<PathBuf>)> = files.by_ref().take(at_once).collect();
        cancelled(flag)?;
        if some.is_empty() {
            return Ok(false);
        }
        at_once *= 2;
        fn real((path, target): &(PathBuf, Option<PathBuf>)) -> &Path {
            target.as_ref().unwrap_or(path)
        }
        let refused = reader.refused(root, some.iter().map(real));
        for file in &some {
            let (path, target) = file;
            if refused.contains(real(file)) {
                continue;
            }
            let Some(path) = path.strip_prefix(root).ok().and_then(Path::to_str) else {
                continue;
            };
            if looked == MAX_FILES {
                return Ok(true);
            }
            looked += 1;
            if !each(path, target.is_some()) {
                return Ok(false);
            }
        }
    }
}

/// The files in the folder `cwd` whose path matches `query` as
/// [`mphant_protocol::Command::FindFiles`] says, the best first, and
/// whether there are more.
pub fn files(
    reader: &Reader,
    cwd: &str,
    query: &str,
    limit: usize,
    flag: &AtomicBool,
) -> Result<(Vec<String>, bool)> {
    let root = reader.root(cwd)?;
    let limit = limit.min(MAX_FOUND as usize);
    let query = Query::new(query);
    let mut found: Vec<(Reverse<i32>, String)> = Vec::new();
    let more = walk(reader, &root, flag, |path, _| {
        if let Some(score) = query.score(path) {
            found.push((Reverse(score), path.to_owned()));
        }
        // Without a query they are wanted as they come.
        !query.is_empty() || found.len() <= limit
    })?;
    if !query.is_empty() {
        found.sort_unstable_by(|(a, one), (b, other)| {
            (a, one.len(), one).cmp(&(b, other.len(), other))
        });
    }
    let more = more || found.len() > limit;
    found.truncate(limit);
    Ok((found.into_iter().map(|(_, path)| path).collect(), more))
}

/// What a path has to hold: the letters of each word, in order. A word with
/// a capital letter minds the case.
struct Query(Vec<(Vec<char>, bool)>);

/// What a letter of the query is worth where it is found: anywhere, right
/// after the letter before it, at the start of a word, and in the file's
/// own name.
const HIT: i32 = 1;
const NEXT: i32 = 6;
const WORD: i32 = 5;
const NAME: i32 = 3;

impl Query {
    fn new(query: &str) -> Self {
        Self(
            query
                .split_whitespace()
                .map(|word| (word.chars().collect(), word.chars().any(char::is_uppercase)))
                .collect(),
        )
    }

    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// How well `path` matches; `None` when it does not.
    fn score(&self, path: &str) -> Option<i32> {
        if self.is_empty() {
            return Some(0);
        }
        let path: Vec<char> = path.chars().collect();
        self.0
            .iter()
            .map(|(word, exact)| score(&path, word, *exact))
            .sum()
    }
}

fn score(path: &[char], word: &[char], exact: bool) -> Option<i32> {
    let same = |a: char, b: char| a == b || !exact && a.to_lowercase().eq(b.to_lowercase());
    let mut letters = word.iter().peekable();
    for &c in path {
        letters.next_if(|&&letter| same(c, letter));
    }
    if letters.peek().is_some() {
        return None;
    }
    const NONE: i32 = i32::MIN / 2;
    let name = path.iter().rposition(|&c| c == '/').map_or(0, |at| at + 1);
    // For the letters so far: the best with the last of them found right
    // here, and the best with it found here or before.
    let mut here = vec![NONE; path.len() + 1];
    let mut upto = vec![0; path.len() + 1];
    for &letter in word {
        let mut before = (NONE, upto[0]);
        upto[0] = NONE;
        here[0] = NONE;
        for (at, &c) in path.iter().enumerate() {
            let hit = if same(c, letter) {
                let starts = at == 0
                    || !path[at - 1].is_alphanumeric()
                    || path[at - 1].is_lowercase() && c.is_uppercase();
                (before.0 + NEXT).max(before.1)
                    + HIT
                    + i32::from(starts) * WORD
                    + i32::from(at >= name) * NAME
            } else {
                NONE
            };
            before = (here[at + 1], upto[at + 1]);
            here[at + 1] = hit;
            upto[at + 1] = upto[at].max(hit);
        }
    }
    upto.last().copied()
}

/// The lines in the text files of the folder `cwd` that hold `query`, as
/// [`mphant_protocol::Command::FindText`] says, and whether there are more.
pub fn text(
    reader: &Reader,
    cwd: &str,
    query: &str,
    limit: usize,
    flag: &AtomicBool,
) -> Result<(Vec<TextMatch>, bool)> {
    let root = reader.root(cwd)?;
    let limit = limit.min(MAX_FOUND as usize);
    if query.is_empty() {
        return Ok((Vec::new(), false));
    }
    if query.contains(['\n', '\r']) {
        bail!("a search is for one line");
    }
    let matcher = RegexMatcherBuilder::new()
        .fixed_strings(true)
        .case_smart(true)
        .line_terminator(Some(b'\n'))
        .build(query)?;
    let mut paths = Vec::new();
    // What a link points at inside the folder is found where it is.
    let more = walk(reader, &root, flag, |path, link| {
        if !link {
            paths.push(path.to_owned());
        }
        true
    })?;
    // Threads take the files in order, so that what is found before there
    // is enough comes from the first files.
    let next = AtomicUsize::new(0);
    let count = AtomicUsize::new(0);
    let found = Mutex::new(Vec::new());
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(MAX_THREADS));
    std::thread::scope(|scope| {
        for _ in 0..threads.min(paths.len()) {
            scope.spawn(|| {
                let mut searcher = SearcherBuilder::new()
                    .binary_detection(BinaryDetection::quit(0))
                    .build();
                while count.load(Ordering::Relaxed) <= limit && !flag.load(Ordering::Relaxed) {
                    let at = next.fetch_add(1, Ordering::Relaxed);
                    let Some(path) = paths.get(at) else {
                        break;
                    };
                    let mut lines = Lines {
                        path,
                        matcher: &matcher,
                        limit,
                        flag,
                        found: Vec::new(),
                    };
                    let full: PathBuf = root.join(path);
                    // One unreadable file does not end the search.
                    if searcher.search_path(&matcher, full, &mut lines).is_ok()
                        && !lines.found.is_empty()
                    {
                        count.fetch_add(lines.found.len(), Ordering::Relaxed);
                        let found = &mut *found.lock().expect("found lines lock");
                        found.push((at, lines.found));
                    }
                }
            });
        }
    });
    cancelled(flag)?;
    let mut found = found.into_inner().expect("found lines lock");
    found.sort_unstable_by_key(|(at, _)| *at);
    let mut found: Vec<TextMatch> = found.into_iter().flat_map(|(_, lines)| lines).collect();
    let more = more || found.len() > limit;
    found.truncate(limit);
    Ok((found, more))
}

/// Collects the lines found in one file.
struct Lines<'a> {
    path: &'a str,
    matcher: &'a RegexMatcher,
    limit: usize,
    flag: &'a AtomicBool,
    found: Vec<TextMatch>,
}

impl Sink for Lines<'_> {
    type Error = io::Error;

    fn matched(&mut self, _: &grep_searcher::Searcher, found: &SinkMatch<'_>) -> io::Result<bool> {
        let at = self
            .matcher
            .find(found.bytes())
            .ok()
            .flatten()
            .map_or(0, |m| m.start());
        self.found.push(TextMatch {
            path: self.path.to_owned(),
            line: found.line_number().unwrap_or(0).min(u32::MAX.into()) as u32,
            text: cut(found.bytes(), at),
        });
        Ok(self.found.len() <= self.limit && !self.flag.load(Ordering::Relaxed))
    }

    fn binary_data(&mut self, _: &grep_searcher::Searcher, _: u64) -> io::Result<bool> {
        // Not a text file after all.
        self.found.clear();
        Ok(false)
    }
}

/// `line` without its end, and of a very long one the part around the match
/// at the byte `at`.
pub(crate) fn cut(line: &[u8], at: usize) -> String {
    let (before, after) = line.split_at(at);
    let mut before = String::from_utf8_lossy(before).into_owned();
    let after = String::from_utf8_lossy(after);
    let after = after.trim_end_matches(['\n', '\r']);
    let whole = before.chars().count() + after.chars().count() <= MAX_LINE;
    if !whole && let Some((from, _)) = before.char_indices().rev().nth(BEFORE - 1) {
        before.replace_range(..from, "…");
    }
    let room = MAX_LINE.saturating_sub(before.chars().count());
    match after.char_indices().nth(room) {
        Some((end, _)) => before + &after[..end] + "…",
        None => before + after,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::process::{Command, Stdio};

    use super::*;

    fn any() -> Reader {
        Reader::new(Path::new("/no/hub"), Path::new("/no/home"), true)
    }

    static GO: AtomicBool = AtomicBool::new(false);

    fn folder(name: &str, files: &[(&str, &str)]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mphd-search-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for (path, text) in files {
            let path = dir.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        dir.canonicalize().unwrap()
    }

    fn found(dir: &Path, query: &str) -> Vec<String> {
        files(&any(), dir.to_str().unwrap(), query, 100, &GO)
            .unwrap()
            .0
    }

    fn lines(dir: &Path, query: &str) -> Vec<(String, u32, String)> {
        let (lines, _) = text(&any(), dir.to_str().unwrap(), query, 100, &GO).unwrap();
        lines
            .into_iter()
            .map(|m| (m.path, m.line, m.text))
            .collect()
    }

    #[test]
    fn ignored_files_and_links_that_lead_out_are_not_searched() {
        let out = folder("out", &[("secret.txt", "needle outside\n")]);
        let dir = folder(
            "repo",
            &[
                (".gitignore", "target/\n*.log\n"),
                (".github/ci.yml", "needle: ci\n"),
                ("src/main.rs", "fn main() {}\n// a needle\n"),
                ("target/debug.txt", "needle ignored\n"),
                ("x.log", "needle ignored\n"),
            ],
        );
        let link = |to: &Path, at: &str| std::os::unix::fs::symlink(to, dir.join(at)).unwrap();
        link(&out, "away");
        link(&out.join("secret.txt"), "away.txt");
        link(&dir.join("src/main.rs"), "inside.rs");
        link(&dir.join("src"), "loop");

        // Without a repository a `.gitignore` says nothing.
        assert!(found(&dir, "").contains(&"x.log".to_owned()));

        let git = Command::new("git")
            .arg("-C")
            .arg(&dir)
            .args(["init", "-q"])
            .stdout(Stdio::null())
            .status();
        assert!(git.unwrap().success());
        assert_eq!(
            found(&dir, ""),
            [".github/ci.yml", ".gitignore", "inside.rs", "src/main.rs"]
        );
        assert_eq!(
            lines(&dir, "needle"),
            [
                (".github/ci.yml".to_owned(), 1, "needle: ci".to_owned()),
                ("src/main.rs".to_owned(), 2, "// a needle".to_owned()),
            ]
        );
        // From a folder inside the repository its rules still hold.
        fs::write(dir.join("src/y.log"), "needle\n").unwrap();
        assert_eq!(found(&dir.join("src"), ""), ["main.rs"]);
        fs::remove_dir_all(dir).unwrap();
        fs::remove_dir_all(out).unwrap();
    }

    #[test]
    fn a_device_that_may_only_watch_finds_only_what_it_may_read() {
        let dir = folder(
            "watch",
            &[
                (".gitignore", ".env\n"),
                (".env", "needle ignored\n"),
                (
                    "mine.txt",
                    "needle ignored by this repository's own rules\n",
                ),
                ("rules", "mine.txt\nrules\n"),
                ("a.txt", "needle\n"),
                ("dep/b.txt", "needle in another repository\n"),
            ],
        );
        let git = |at: &str, args: &[&str]| {
            let git = Command::new("git")
                .arg("-C")
                .arg(dir.join(at))
                .args(args)
                .status();
            assert!(git.unwrap().success(), "git {args:?}");
        };
        git("", &["init", "-q"]);
        git("dep", &["init", "-q"]);
        let rules = dir.join("rules");
        git(
            "",
            &["config", "core.excludesFile", rules.to_str().unwrap()],
        );
        for (to, at) in [(".env", "env"), (".git/config", "conf"), ("a.txt", "z")] {
            std::os::unix::fs::symlink(to, dir.join(at)).unwrap();
        }

        let watch = Reader::new(Path::new("/no/hub"), Path::new("/no/home"), false);
        let cwd = dir.to_str().unwrap();
        let names = || files(&watch, cwd, "", 100, &GO).unwrap().0;
        let holds = || {
            let (lines, _) = text(&watch, cwd, "needle", 100, &GO).unwrap();
            lines.into_iter().map(|m| m.path).collect::<Vec<_>>()
        };
        assert_eq!(names(), [".gitignore", "a.txt", "dep/b.txt", "z"]);
        assert_eq!(holds(), ["a.txt", "dep/b.txt"]);

        // Where git cannot tell what it ignores, everything is.
        fs::write(dir.join("dep/.git/config"), "[core\n").unwrap();
        assert_eq!(names(), [".gitignore", "a.txt", "z"]);
        assert_eq!(holds(), ["a.txt"]);
        fs::write(dir.join(".git/config"), "[core\n").unwrap();
        assert_eq!(names(), Vec::<String>::new());
        assert_eq!(holds(), Vec::<String>::new());
        assert!(found(&dir, "").contains(&"a.txt".to_owned()));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn gits_own_files_are_left_out_however_their_folder_is_written() {
        let dir = folder(
            "case",
            &[(".GIT/config", "needle\n"), ("a.txt", "needle\n")],
        );
        assert_eq!(found(&dir, ""), ["a.txt"]);
        assert_eq!(
            lines(&dir, "needle"),
            [("a.txt".into(), 1, "needle".into())]
        );
        let (listed, _) = crate::worktree::list(&any(), dir.to_str().unwrap(), "").unwrap();
        let listed: Vec<_> = listed.iter().map(|entry| entry.name.as_str()).collect();
        assert_eq!(listed, ["a.txt"]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_likeliest_file_comes_first() {
        let dir = folder(
            "fuzzy",
            &[
                ("src/transcript.rs", ""),
                ("src/terminals.rs", ""),
                ("tests/hub/terminal_test.rs", ""),
                ("docs/the-remains.md", ""),
                ("README.md", ""),
            ],
        );
        assert_eq!(found(&dir, "terminals")[0], "src/terminals.rs");
        assert_eq!(found(&dir, "trpt")[0], "src/transcript.rs");
        assert_eq!(found(&dir, "hub test"), ["tests/hub/terminal_test.rs"]);
        assert_eq!(found(&dir, "readme"), ["README.md"]);
        assert_eq!(found(&dir, "README"), ["README.md"]);
        assert_eq!(found(&dir, "Readme"), Vec::<String>::new());
        assert_eq!(found(&dir, "nothing"), Vec::<String>::new());
        let (some, more) = files(&any(), dir.to_str().unwrap(), "", 2, &GO).unwrap();
        assert_eq!((some.len(), more), (2, true));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn text_is_found_as_it_is_written_in_any_case_unless_it_has_a_capital() {
        let long = format!("{}Needle{}", "x".repeat(5000), "y".repeat(5000));
        let dir = folder(
            "text",
            &[
                ("a.txt", "one\nTwo (three)\r\ntwo\n"),
                ("b.bin", "two\0two\n"),
                ("c.txt", &long),
            ],
        );
        let line = |n, text: &str| ("a.txt".to_owned(), n, text.to_owned());
        assert_eq!(lines(&dir, "two"), [line(2, "Two (three)"), line(3, "two")]);
        assert_eq!(lines(&dir, "Two"), [line(2, "Two (three)")]);
        assert_eq!(lines(&dir, "(three"), [line(2, "Two (three)")]);
        let cut = &lines(&dir, "Needle")[0].2;
        assert!(cut.contains("xNeedley") && cut.chars().count() <= MAX_LINE + 2);
        let (some, more) = text(&any(), dir.to_str().unwrap(), "two", 1, &GO).unwrap();
        assert_eq!((some.len(), more), (1, true));

        let stop = AtomicBool::new(true);
        assert!(text(&any(), dir.to_str().unwrap(), "two", 1, &stop).is_err());
        assert!(files(&any(), dir.to_str().unwrap(), "two", 1, &stop).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
