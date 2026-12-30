//! The list that opens over the windows, and how a folder for a new session
//! is found in it. What the rows of the other lists are is up to the desk.

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use unicode_segmentation::UnicodeSegmentation;

use crate::clock::Instant;
use crate::{
    Conversation, Folder, FoundConversation, FoundFolders, ListedFolder, NewWorktree, Page, PageAt,
    PickerRow, SessionRef, StartOptions, StripPart, fuzzy, icon,
};

#[derive(Debug)]
pub(crate) enum Kind {
    /// A new session, or what one goes on with.
    Start(Box<Start>),
    /// Those there are, then the conversations of earlier ones.
    Sessions,
    /// The conversations alone.
    Past,
    Files(SessionRef),
    /// Lines in the files.
    Text(SessionRef),
    /// Pages: what is served, and HTML files.
    Pages(Pages),
    /// What is typed after `:`, and all commands.
    Line(Line),
    /// What can be added.
    Machines,
    /// The other terminals that can be imported from.
    Import,
}

#[derive(Debug)]
pub(crate) struct Pages {
    /// The one whose come first.
    pub session: SessionRef,
    /// What its machine serves, once that has said so.
    pub served: Option<Vec<Page>>,
    /// The HTML files of its folder that were found for the query.
    pub files: Vec<String>,
}

#[derive(Debug, Default)]
pub(crate) struct Line {
    /// It is the list of all commands, which is searched by their titles.
    pub all: bool,
    /// Files there are that are called nearly as what is typed.
    pub near: Vec<String>,
    /// Which of the lines before it shows, from the last one; 0 for none.
    pub back: usize,
    /// The user went to a row himself.
    pub moved: bool,
}

/// What choosing a row does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Go {
    /// A session starts in this folder.
    Folder(String),
    Session(SessionRef),
    /// Of this machine.
    Conversation(String, Conversation),
    File {
        path: String,
        line: Option<u32>,
    },
    Page(SessionRef, PageAt),
    Command(&'static str),
    /// Runs this line.
    Line(String),
    /// The line has this now, and goes on.
    Fill(String),
    /// Nothing: the line as it stands is no command, for this reason.
    No(String),
    Add(Candidate),
    /// Something a new session starts with.
    Choose(Choice),
    /// Of those that were found.
    Import(usize),
    ImportFile,
}

/// What is chosen for a new session; no model or effort for the harness's own
/// choice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Choice {
    Agent(String),
    Model(Option<String>),
    Effort(Option<String>),
    Machine(String),
    /// Of the working tree; none for one that the hub makes up.
    Branch(Option<String>),
}

/// A machine that can be added.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Candidate {
    /// By its key.
    Nearby(String),
    Ssh(String),
    /// None for the one on the clipboard.
    Link(Option<String>),
}

#[derive(Debug)]
pub(crate) struct Row {
    pub shown: PickerRow,
    pub go: Go,
}

#[derive(Debug)]
pub(crate) struct Picker {
    pub kind: Kind,
    pub query: String,
    pub ghost: String,
    pub rows: Vec<Row>,
    pub chosen: usize,
    pub busy: bool,
    pub said: Said,
    /// The user did not open it: until they pause, keys and clicks are meant
    /// for what was there before. Since when no key came.
    pub came_at: Option<Instant>,
}

/// The conversations in which the query was said.
#[derive(Debug, Default)]
pub(crate) struct Said {
    /// The machines that have not answered yet.
    pub asked: Vec<String>,
    /// Each with its machine, in the order the answers came: what is on show
    /// stays where it is.
    pub found: Vec<(String, FoundConversation)>,
    /// There are more, or there may be.
    pub truncated: bool,
}

impl Picker {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            query: String::new(),
            ghost: String::new(),
            rows: Vec::new(),
            chosen: 0,
            busy: false,
            said: Said::default(),
            came_at: None,
        }
    }

    pub fn choose(&mut self, by: i32) {
        self.moved();
        let count = self.rows.len() as i32;
        if count > 0 {
            self.chosen = (self.chosen as i32 + by).rem_euclid(count) as usize;
        }
    }

    pub fn moved(&mut self) {
        if let Kind::Line(line) = &mut self.kind {
            line.moved = true;
        }
    }

    /// Half a page on, or back, as far as the list goes.
    pub fn scroll(&mut self, down: bool) {
        self.moved();
        let last = self.rows.len().saturating_sub(1);
        self.chosen = if down {
            (self.chosen + HALF_PAGE).min(last)
        } else {
            self.chosen.saturating_sub(HALF_PAGE)
        };
    }
}

/// How many rows `<C-d>` and `<C-u>` go.
const HALF_PAGE: usize = 8;

/// What runs in a new session.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Run {
    pub harness: String,
    pub model: Option<String>,
    pub effort: Option<String>,
}

/// What the user chose in the panel, whatever folder is chosen then.
#[derive(Debug, Default)]
pub(crate) struct Picked {
    pub harness: Option<String>,
    pub model: Option<Option<String>>,
    pub effort: Option<Option<String>>,
}

/// The rows are what one part can be, not folders.
#[derive(Debug)]
pub(crate) struct Choosing {
    pub part: StripPart,
    /// What was typed for the folder, and the folder that was chosen.
    pub query: String,
    pub folder: Option<String>,
}

/// Where a new session works and what runs in it.
#[derive(Debug, Default)]
pub(crate) struct Start {
    pub machine: String,
    /// The session whose agent goes on with something else: only the choices
    /// are listed, no folders.
    pub running: Option<SessionRef>,
    pub picked: Picked,
    /// Chosen for whatever folder is, where it can have one.
    pub worktree: Option<NewWorktree>,
    pub choosing: Option<Choosing>,
    /// The folder of the session the picker was opened from.
    pub here: Option<String>,
    /// The folders in the ones looked into so far, by path. None while the
    /// answer is on its way.
    pub listed: HashMap<String, Option<Vec<ListedFolder>>>,
    /// What the machine found below its home folder for these words, or the
    /// ones before.
    pub found: FoundFolders,
    /// It has not answered yet.
    pub asked: bool,
}

/// A query that is a path, up to its last slash and after it.
#[derive(Debug, PartialEq, Eq)]
struct Typed<'a> {
    /// As the user wrote it, with the slash.
    written: &'a str,
    /// What that is, in full.
    folder: String,
    /// The beginning of a name in it.
    rest: &'a str,
}

/// None for words, which are looked for in the known folders.
fn typed<'a>(query: &'a str, home: &str, here: Option<&str>) -> Option<Typed<'a>> {
    if query == "~" {
        return Some(Typed {
            written: "~/",
            folder: clean(home),
            rest: "",
        });
    }
    let (written, rest) = query.split_at(query.rfind('/')? + 1);
    let folder = match written.strip_prefix("~/") {
        Some(below) => format!("{home}/{below}"),
        None if written.starts_with('/') => written.into(),
        None => format!("{}/{written}", here.unwrap_or(home)),
    };
    Some(Typed {
        written,
        folder: clean(&folder),
        rest,
    })
}

/// A path without `.`, `..` and a slash at its end: from the root, or from
/// `~` while the home folder is not known.
pub(crate) fn clean(path: &str) -> String {
    if let Some(below) = path.strip_prefix('~') {
        return format!("~{}", clean(below).trim_end_matches('/'));
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    format!("/{}", parts.join("/"))
}

pub(crate) fn join(folder: &str, name: &str) -> String {
    match folder {
        "" => name.into(),
        folder if folder.ends_with('/') => format!("{folder}{name}"),
        folder => format!("{folder}/{name}"),
    }
}

/// What is left of a path below a folder, with its slash; empty for the folder
/// itself.
pub(crate) fn below<'a>(path: &'a str, folder: &str) -> Option<&'a str> {
    path.strip_prefix(folder)
        .filter(|below| below.is_empty() || below.starts_with('/'))
}

/// With `~` for the home folder.
pub(crate) fn short(path: &str, home: &str) -> String {
    match below(path, home) {
        Some(below) if !home.is_empty() => format!("~{below}"),
        _ => path.into(),
    }
}

/// The name of the folder `path` has the last word of `query` in it as it is
/// written, in any case.
pub(crate) fn is_named(query: &str, path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    let word = query.split_whitespace().last().unwrap_or_default();
    name.contains(&word.to_lowercase())
}

/// `name` begins with `start`, in any case: what is left of it.
pub(crate) fn completes<'a>(start: &str, name: &'a str) -> Option<&'a str> {
    let mut rest = name.chars();
    for c in start.chars() {
        let next = rest.next()?;
        if !next.to_lowercase().eq(c.to_lowercase()) {
            return None;
        }
    }
    Some(rest.as_str())
}

impl Start {
    /// The folder whose names complete the query, when it is a path.
    pub fn folder(&self, query: &str, options: &StartOptions) -> Option<String> {
        let query = self.or_home(query, options);
        typed(query, &options.home, self.here.as_deref()).map(|typed| typed.folder)
    }

    /// Where no folder is known yet, those in the home folder are listed.
    fn or_home<'a>(&self, query: &'a str, options: &StartOptions) -> &'a str {
        let is_first = self.here.is_none() && options.folders.is_empty();
        if query.is_empty() && is_first {
            "~/"
        } else {
            query
        }
    }

    pub fn rows(&self, query: &str, options: &StartOptions, japanese: bool) -> Vec<Row> {
        let query = self.or_home(query, options);
        match typed(query, &options.home, self.here.as_deref()) {
            Some(typed) => self.inside(&typed, options, japanese),
            None => self.known(query, options, japanese),
        }
    }

    /// The words that are looked for below the home folder: a query that is no
    /// path.
    pub fn words<'a>(&self, query: &'a str, options: &StartOptions) -> Option<&'a str> {
        let is_path = self.folder(query, options).is_some();
        Some(query.trim()).filter(|query| !query.is_empty() && !is_path)
    }

    /// Where the user works now, then the folders the hub knows; those it found
    /// come before the ones that only have the letters somewhere.
    fn known(&self, query: &str, options: &StartOptions, japanese: bool) -> Vec<Row> {
        let now = now();
        let here = self.here.iter().map(|path| {
            let detail = if japanese { "ここ" } else { "here" };
            (path, detail.to_string())
        });
        let others = options
            .folders
            .iter()
            .filter(|folder| self.here.as_ref() != Some(&folder.path))
            .map(|folder| {
                let used = folder.used_at.map(|at| age(now, at, japanese));
                (&folder.path, used.unwrap_or_default())
            });
        let mut rows: Vec<(bool, i32, Row)> = here
            .chain(others)
            .filter_map(|(path, detail)| {
                let text = short(path, &options.home);
                let found = fuzzy::find(query, &text)?;
                let row = row(path.clone(), text, detail, found.at);
                Some((!is_named(query, path), found.score, row))
            })
            .collect();
        // Those that match alike stay in the order of the hub.
        rows.sort_by_key(|(is_far, score, _)| (*is_far, std::cmp::Reverse(*score)));
        let named = rows.iter().take_while(|(is_far, ..)| !is_far).count();
        let mut rows: Vec<Row> = rows.into_iter().map(|(.., row)| row).collect();
        let far = rows.split_off(named);
        let is_new = |path: &String| {
            let is_known = |known: &Folder| known.path == *path;
            self.here.as_ref() != Some(path) && !options.folders.iter().any(is_known)
        };
        let found = self.found.folders.iter().map(|folder| &folder.path);
        rows.extend(found.filter(|path| is_new(path)).filter_map(|path| {
            let text = short(path, &options.home);
            let found = fuzzy::find(query, &text)?;
            Some(row(path.clone(), text, String::new(), found.at))
        }));
        rows.extend(far);
        rows
    }

    /// The folders one level below what was typed.
    fn inside(&self, typed: &Typed, options: &StartOptions, japanese: bool) -> Vec<Row> {
        let Typed { folder, rest, .. } = typed;
        let text = short(folder, &options.home);
        let mut rows = Vec::new();
        if rest.is_empty() {
            let detail = if japanese {
                "このフォルダ"
            } else {
                "this folder"
            };
            rows.push(row(folder.clone(), text.clone(), detail.into(), Vec::new()));
        }
        // On the way to a folder the user works in is the likeliest.
        let inside = join(folder, "");
        let mut likely = HashMap::new();
        for (at, known) in options.folders.iter().enumerate() {
            let below = known.path.strip_prefix(&inside);
            if let Some(name) = below.and_then(|below| below.split('/').next()) {
                likely.entry(name).or_insert(at);
            }
        }
        let names = self.listed.get(folder).and_then(Option::as_deref);
        let mut found: Vec<_> = names
            .unwrap_or_default()
            .iter()
            .filter_map(|ListedFolder { name, .. }| {
                let path = join(folder, name);
                let begins = completes(rest, name).is_some();
                let found = fuzzy::find(rest, name)?;
                let likely = likely.get(name.as_str()).copied().unwrap_or(usize::MAX);
                Some(((!begins, likely, -found.score), path, name, found.at))
            })
            .collect();
        found.sort_by_key(|(order, ..)| *order);
        let before = join(&text, "").graphemes(true).count() as u32;
        rows.extend(found.into_iter().map(|(_, path, name, at)| {
            let at = at.into_iter().map(|at| at + before).collect();
            row(path, join(&text, name), String::new(), at)
        }));
        if rows.is_empty() {
            // It may be hidden, or the machine has not answered yet.
            let path = clean(&join(folder, rest));
            let text = short(&path, &options.home);
            rows.push(row(path, text, String::new(), Vec::new()));
        }
        rows
    }

    /// The row `<Tab>` takes: the chosen one, but not the folder that was
    /// typed already.
    fn completion<'a>(&self, typed: &Typed, rows: &'a [Row], chosen: usize) -> Option<&'a str> {
        let path = |row: &'a Row| match &row.go {
            Go::Folder(path) => Some(path.as_str()),
            _ => None,
        };
        let chosen = if chosen == 0 && typed.rest.is_empty() {
            1
        } else {
            chosen
        };
        let name = path(rows.get(chosen)?)?.rsplit('/').next()?;
        let listed = self.listed.get(&typed.folder)?.as_ref()?;
        let is_listed = listed.iter().any(|other| other.name == name);
        is_listed.then_some(name)
    }

    /// Whether a folder that was looked into, or one of the folders seen in
    /// it, says that this one is in a git repository.
    pub fn is_listed_in_repo(&self, path: &str) -> bool {
        let mut found = self.found.folders.iter().filter(|folder| folder.repo);
        found.any(|folder| folder.path == path)
            || self.listed.iter().any(|(folder, names)| {
                let mut repos = names.iter().flatten().filter(|listed| listed.repo);
                repos.any(|listed| below(path, &join(folder, &listed.name)).is_some())
            })
    }

    /// The rest of the name `<Tab>` completes, to show behind the query.
    pub fn ghost(&self, picker: &Picker, options: &StartOptions) -> String {
        typed(&picker.query, &options.home, self.here.as_deref())
            .and_then(|typed| {
                let name = self.completion(&typed, &picker.rows, picker.chosen)?;
                Some(format!("{}/", completes(typed.rest, name)?))
            })
            .unwrap_or_default()
    }

    /// The query after `<Tab>`.
    pub fn complete(&self, picker: &Picker, options: &StartOptions) -> Option<String> {
        match typed(&picker.query, &options.home, self.here.as_deref()) {
            Some(typed) => {
                let name = self.completion(&typed, &picker.rows, picker.chosen)?;
                Some(format!("{}{name}/", typed.written))
            }
            None => match &picker.rows.get(picker.chosen)?.go {
                Go::Folder(path) => Some(join(&short(path, &options.home), "")),
                _ => None,
            },
        }
    }
}

/// The query after `<C-w>`: without the name begun, or one folder up;
/// without the last word when it is no path.
pub(crate) fn shorter(query: &str, home: &str) -> String {
    let Some(slash) = query.rfind('/') else {
        let query = query.trim_end();
        let end = query
            .char_indices()
            .rev()
            .find(|(_, c)| c.is_whitespace())
            .map_or(0, |(at, c)| at + c.len_utf8());
        return query[..end].trim_start().into();
    };
    if slash + 1 < query.len() {
        return query[..=slash].into();
    }
    let above = &query[..slash];
    match above.rfind('/') {
        _ if above == "~" => join(&clean(&format!("{home}/..")), ""),
        _ if above == ".." || above.ends_with("/..") => format!("{query}../"),
        Some(slash) => query[..=slash].into(),
        None => String::new(),
    }
}

/// A folder by its name, with where it is and what else there is to say of it
/// at the right. `matched` counts in all of `text`.
fn row(path: String, text: String, note: String, matched: Vec<u32>) -> Row {
    let (name, place, matched) = by_name(&text, matched);
    let detail = if place.is_empty() || note.is_empty() {
        format!("{place}{note}")
    } else {
        format!("{place} · {note}")
    };
    Row {
        shown: PickerRow {
            text: name.into(),
            detail,
            matched,
            icon: Some(icon::FOLDER.into()),
            ..PickerRow::default()
        },
        go: Go::Folder(path),
    }
}

/// The name at the end of a path, the folder it is in, and what matched in
/// the name.
pub(crate) fn by_name(path: &str, matched: Vec<u32>) -> (&str, &str, Vec<u32>) {
    let start = match path.rfind('/') {
        Some(slash) if slash + 1 < path.len() => slash + 1,
        _ => return (path, "", matched),
    };
    let before = path[..start].graphemes(true).count() as u32;
    let matched = matched
        .into_iter()
        .filter_map(|at| at.checked_sub(before))
        .collect();
    let folder = if start == 1 { "/" } else { &path[..start - 1] };
    (&path[start..], folder, matched)
}

/// In seconds since the Unix epoch.
pub(crate) fn now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |now| now.as_secs())
}

pub(crate) fn age(now: u64, at: u64, japanese: bool) -> String {
    let minutes = now.saturating_sub(at) / 60;
    let (count, english, unit) = match minutes {
        0 => return if japanese { "今" } else { "now" }.into(),
        1..60 => (minutes, "min", "分前"),
        60..1440 => (minutes / 60, "h", "時間前"),
        _ => (minutes / 1440, "d", "日前"),
    };
    if japanese {
        format!("{count} {unit}")
    } else {
        format!("{count} {english} ago")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_what_a_shell_would_make_of_it() {
        let folder = |query, here| typed(query, "/Users/me", here).map(|typed| typed.folder);
        assert_eq!(folder("~", None).unwrap(), "/Users/me");
        assert_eq!(folder("~/Doc", None).unwrap(), "/Users/me");
        assert_eq!(folder("~/Documents/", None).unwrap(), "/Users/me/Documents");
        assert_eq!(folder("/", None).unwrap(), "/");
        assert_eq!(folder("../other", Some("/work/this")).unwrap(), "/work");
        assert_eq!(
            folder("src/", Some("/work/this")).unwrap(),
            "/work/this/src"
        );
        assert_eq!(folder("src/", None).unwrap(), "/Users/me/src");
        assert_eq!(folder("mini", None), None);
    }

    #[test]
    fn taking_a_folder_away_goes_up_one_level_at_a_time() {
        let mut query = String::from("~/Documents/repo/min");
        let mut seen = Vec::new();
        while !query.is_empty() {
            query = shorter(&query, "/Users/me");
            seen.push(query.clone());
        }
        assert_eq!(
            seen,
            [
                "~/Documents/repo/",
                "~/Documents/",
                "~/",
                "/Users/",
                "/",
                ""
            ]
        );
        assert_eq!(shorter("../", "/Users/me"), "../../");
        assert_eq!(shorter("two words", "/Users/me"), "two ");
        assert_eq!(shorter("two ", "/Users/me"), "");
    }

    #[test]
    fn taking_a_word_away_stops_after_any_whitespace() {
        let shorter = |query: &str| shorter(query, "/Users/me");
        for space in [" ", "\t", "\u{a0}", "\u{3000}"] {
            let left = format!("二つ{space}");
            assert_eq!(shorter(&format!("二つ{space}言葉")), left);
            assert_eq!(shorter(&format!("二つ{space}言葉{space}")), left);
            assert_eq!(shorter(&left), "");
            assert_eq!(shorter(&format!("{space}言葉")), "");
            assert_eq!(shorter(space), "");
        }
        assert_eq!(shorter("one\u{3000} two"), "one\u{3000} ");
        assert_eq!(shorter("one \u{3000}two"), "one \u{3000}");
    }

    #[test]
    fn paths_are_shown_from_home() {
        assert_eq!(short("/Users/me/x", "/Users/me"), "~/x");
        assert_eq!(short("/Users/me", "/Users/me"), "~");
        assert_eq!(short("/Users/melon", "/Users/me"), "/Users/melon");
        assert_eq!(short("/srv", ""), "/srv");
    }

    #[test]
    fn a_name_is_completed_in_any_case() {
        assert_eq!(completes("doc", "Documents"), Some("uments"));
        assert_eq!(completes("Doc", "documents"), Some("uments"));
        assert_eq!(completes("書", "書類"), Some("類"));
    }
}
