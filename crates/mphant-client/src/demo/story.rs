//! What the demo tells: the folders, the sessions and the words, as
//! `scripts/pictures/demo.py` writes them, and what differs between two files.

use std::collections::BTreeMap;

use mphant_protocol::{Changes, FileDiff, Hunk, Step, StepKind};
use serde::Deserialize;

/// By their path in the folder.
pub(super) type Files = BTreeMap<String, String>;

#[derive(Deserialize)]
pub(super) struct Story {
    pub words: BTreeMap<String, String>,
    pub folders: Vec<Folder>,
    pub sessions: Vec<Scene>,
    /// What the shell ran last.
    pub runs: String,
}

impl Story {
    pub fn read(japanese: bool) -> Self {
        let told = match japanese {
            true => include_str!("ja.json"),
            false => include_str!("en.json"),
        };
        let mut story: Self = serde_json::from_str(told).expect("the story is written by a script");
        for folder in &mut story.folders {
            let changed = std::mem::replace(&mut folder.now, folder.then.clone());
            folder.now.extend(changed);
            folder.path = format!("{CODE}/{}", folder.name);
            folder.is_repo = true;
        }
        let names: Vec<&str> = story.folders.iter().map(|one| one.name.as_str()).collect();
        let settings: Files = [(".gitconfig".into(), "[user]\n\tname = Ada\n".into())].into();
        story.folders.push(Folder {
            name: "ada".into(),
            branch: String::new(),
            then: settings.clone(),
            now: settings,
            command: "ls code".into(),
            prints: names.join("\n"),
            is_allowed: false,
            path: HOME.into(),
            is_repo: false,
            is_tree: false,
        });
        story
    }

    pub fn word(&self, name: &str) -> &str {
        &self.words[name]
    }
}

pub(super) const HOME: &str = "/home/ada";
pub(super) const CODE: &str = "/home/ada/code";

/// A folder of the machine.
#[derive(Clone, Deserialize)]
pub(super) struct Folder {
    pub name: String,
    pub branch: String,
    /// As committed.
    pub then: Files,
    pub now: Files,
    /// What an agent runs here to see whether all is well, and what it prints.
    pub command: String,
    pub prints: String,
    /// The user said that it need not ask for that any more.
    #[serde(skip)]
    pub is_allowed: bool,
    #[serde(skip)]
    pub path: String,
    #[serde(skip)]
    pub is_repo: bool,
    /// It is a working tree made for a session.
    #[serde(skip)]
    pub is_tree: bool,
}

impl Folder {
    pub fn changes(&self) -> Changes {
        let files = diff(&self.then, &self.now);
        Changes {
            files: files.len() as u32,
            added: files.iter().map(|file| file.added).sum(),
            removed: files.iter().map(|file| file.removed).sum(),
        }
    }
}

/// A session as the demo begins with it.
#[derive(Deserialize)]
pub(super) struct Scene {
    pub folder: String,
    /// None is a shell.
    pub agent: Option<String>,
    pub told: Option<String>,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub steps: Vec<Did>,
    #[serde(default)]
    pub answer: String,
    #[serde(default)]
    pub context: u64,
    pub asks: Option<Asks>,
    /// It is still at it.
    #[serde(default)]
    pub works: bool,
}

/// What the agent wants to run then.
#[derive(Deserialize)]
pub(super) struct Asks {
    pub command: String,
    pub why: String,
    pub prints: String,
    /// What it says once that ran, and when it may not.
    pub yes: String,
    pub no: String,
}

/// Something an agent does.
#[derive(Clone, Deserialize)]
pub(super) struct Did {
    pub tool: String,
    pub given: BTreeMap<String, String>,
    pub said: String,
    pub seconds: f64,
    #[serde(default)]
    pub failed: bool,
}

impl Did {
    pub fn runs(command: &str, why: &str, prints: &str) -> Self {
        let given = [("command", command), ("description", why)];
        Self {
            tool: "Bash".into(),
            given: given.map(|(key, value)| (key.into(), value.into())).into(),
            said: prints.into(),
            seconds: 2.5,
            failed: false,
        }
    }

    pub fn reads(path: &str, text: &str) -> Self {
        Self {
            tool: "Read".into(),
            given: [("file_path".into(), path.into())].into(),
            said: text.into(),
            seconds: 0.6,
            failed: false,
        }
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.given.get(key).map(String::as_str)
    }

    /// The command, the path or the words it is about.
    pub fn target(&self) -> &str {
        let keys = ["command", "file_path", "pattern"];
        keys.iter().find_map(|key| self.get(key)).unwrap_or("")
    }

    /// The file it changes, with what was there and what is.
    fn edit(&self) -> Option<(&str, &str, &str)> {
        let path = self.get("file_path")?;
        match self.tool.as_str() {
            "Edit" => Some((path, self.get("old_string")?, self.get("new_string")?)),
            "Write" => Some((path, "", self.get("content")?)),
            _ => None,
        }
    }

    /// Does to the files what it says.
    pub fn apply(&self, files: &mut Files) {
        if let Some((path, old, new)) = self.edit()
            && let Some(text) = files.get_mut(path)
            && !old.is_empty()
        {
            *text = text.replace(old, new);
        }
    }

    pub fn step(&self) -> Step {
        let edit = self.edit().map(|(_, old, new)| file("", old, new));
        Step {
            kind: match self.tool.as_str() {
                "Bash" => StepKind::Run,
                "Read" => StepKind::Read,
                "Edit" | "Write" => StepKind::Edit,
                "Grep" => StepKind::Search,
                _ => StepKind::Tool,
            },
            title: self.get("description").unwrap_or(&self.tool).to_owned(),
            target: Some(self.target().to_owned()),
            added: edit.as_ref().map(|edit| edit.added),
            removed: edit.as_ref().map(|edit| edit.removed),
            ..Step::default()
        }
    }

    /// What it was given, as a person reads it.
    pub fn input(&self) -> String {
        let Some((path, old, new)) = self.edit() else {
            return self.target().to_owned();
        };
        let before = if old.is_empty() {
            "/dev/null".into()
        } else {
            format!("a/{path}")
        };
        let mut patch = format!("--- {before}\n+++ b/{path}\n");
        patch.push_str(&patched(&file(path, old, new)));
        patch
    }
}

/// The hunks as `git diff` prints them.
pub(super) fn patched(file: &FileDiff) -> String {
    let mut patch = String::new();
    for hunk in &file.hunks {
        for line in std::iter::once(&hunk.header()).chain(&hunk.lines) {
            patch.push_str(line);
            patch.push('\n');
        }
    }
    patch
}

/// The files that differ.
pub(super) fn diff(then: &Files, now: &Files) -> Vec<FileDiff> {
    let paths = now
        .iter()
        .filter(|(path, text)| then.get(*path) != Some(text));
    let one = |(path, text): (&String, &String)| {
        file(path, then.get(path).map_or("", String::as_str), text)
    };
    paths.map(one).collect()
}

fn file(path: &str, old: &str, new: &str) -> FileDiff {
    let hunks = hunks(old, new);
    let count = |mark| {
        let lines = hunks.iter().flat_map(|hunk| &hunk.lines);
        lines.filter(|line| line.starts_with(mark)).count() as u32
    };
    FileDiff {
        path: path.to_owned(),
        old_path: None,
        added: count('+'),
        removed: count('-'),
        binary: false,
        too_large: false,
        hunks,
    }
}

/// What it takes to come from `old` to `new`, with three lines around it. The
/// files of the demo are short, so every pair of lines is looked at.
fn hunks(old: &str, new: &str) -> Vec<Hunk> {
    const AROUND: usize = 3;
    let (old, new): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    // How many lines are common from these two on.
    let mut common = vec![vec![0u32; new.len() + 1]; old.len() + 1];
    for (a, line) in old.iter().enumerate().rev() {
        for (b, other) in new.iter().enumerate().rev() {
            common[a][b] = match line == other {
                true => common[a + 1][b + 1] + 1,
                false => common[a + 1][b].max(common[a][b + 1]),
            };
        }
    }
    // Each line with its mark and where it stands in both.
    let mut lines = Vec::with_capacity(old.len() + new.len());
    let (mut a, mut b) = (0, 0);
    while a < old.len() || b < new.len() {
        let place = (a, b);
        let line = if a < old.len() && b < new.len() && old[a] == new[b] {
            (a, b) = (a + 1, b + 1);
            format!(" {}", new[b - 1])
        } else if b == new.len() || a < old.len() && common[a + 1][b] >= common[a][b + 1] {
            a += 1;
            format!("-{}", old[a - 1])
        } else {
            b += 1;
            format!("+{}", new[b - 1])
        };
        lines.push((place, line));
    }
    let mut hunks: Vec<(usize, usize)> = Vec::new();
    for (at, (_, line)) in lines.iter().enumerate() {
        if line.starts_with(' ') {
            continue;
        }
        let (from, to) = (
            at.saturating_sub(AROUND),
            (at + AROUND + 1).min(lines.len()),
        );
        match hunks.last_mut() {
            Some(last) if last.1 >= from => last.1 = to,
            _ => hunks.push((from, to)),
        }
    }
    let hunk = |(from, to): (usize, usize)| {
        let ((a, b), _) = lines[from];
        Hunk {
            old_start: a as u32 + u32::from(!old.is_empty()),
            new_start: b as u32 + u32::from(!new.is_empty()),
            context: String::new(),
            lines: lines[from..to]
                .iter()
                .map(|(_, line)| line.clone())
                .collect(),
        }
    };
    hunks.into_iter().map(hunk).collect()
}
