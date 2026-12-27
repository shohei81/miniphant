//! What a hub answers about a session's folder, as the lines a window shows
//! with a cursor: a folder, a file, the changes.

use std::fmt::Write;

use mphant_desk::{LineKind, Target, Text, TextLine};
use mphant_protocol::{DiffTurn, FileBody, FileDiff, FileEntry, FileKind};

use crate::l10n::tr;

fn quiet(text: impl Into<String>) -> TextLine {
    TextLine {
        text: text.into(),
        kind: LineKind::Quiet,
        ..TextLine::default()
    }
}

fn join(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.to_owned()
    } else {
        format!("{folder}/{name}")
    }
}

/// A line that offers something: `<CR>` and a click do it.
fn offer(text: impl Into<String>, target: Target) -> TextLine {
    TextLine {
        text: text.into(),
        target: Some(target),
        ..TextLine::default()
    }
}

/// A folder of the session's; `path` is empty for the working folder.
pub fn folder(path: &str, entries: &[FileEntry], truncated: bool) -> Text {
    let mut lines = Vec::with_capacity(entries.len() + 2);
    if !path.is_empty() {
        let above = path.rsplit_once('/').map_or("", |(above, _)| above);
        lines.push(TextLine {
            text: "..".into(),
            target: Some(Target::Folder { path: above.into() }),
            ..TextLine::default()
        });
    }
    // The cursor starts on what the folder holds.
    let line = lines.len() as u32;
    if entries.is_empty() {
        lines.push(quiet(tr("An empty folder", "空のフォルダ")));
    }
    lines.extend(entries.iter().map(|entry| {
        let path = join(path, &entry.name);
        let target = match entry.kind {
            FileKind::Folder => Some(Target::Folder { path }),
            FileKind::File => Some(Target::File { path, line: None }),
            FileKind::Link | FileKind::Other => None,
        };
        TextLine {
            text: entry.name.clone(),
            detail: entry.size.map(size).unwrap_or_default(),
            kind: if target.is_some() {
                LineKind::Plain
            } else {
                LineKind::Quiet
            },
            target,
            ..TextLine::default()
        }
    }));
    let width = lines.len().to_string().len();
    for (number, line) in (1..).zip(&mut lines) {
        line.gutter = format!("{number:>width$}");
    }
    if truncated {
        let line = "file.find".into();
        lines.push(offer(
            tr("Find the others by name", "ほかのファイルを名前で探す"),
            Target::Run { line },
        ));
    }
    Text { lines, line }
}

/// `412 B`, `9.6 kB`, `3.4 MB`.
fn size(bytes: u64) -> String {
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut size = bytes as f64;
    let mut unit = "B";
    for larger in ["kB", "MB", "GB", "TB"] {
        // What would be rounded to 1000 is one of the next.
        if size < 999.5 {
            break;
        }
        size /= 1000.0;
        unit = larger;
    }
    if size < 9.95 {
        format!("{size:.1} {unit}")
    } else {
        format!("{size:.0} {unit}")
    }
}

/// A file for other apps than this one.
pub fn for_other_apps(path: &str) -> Text {
    let path = path.to_owned();
    Text {
        lines: vec![offer(
            tr("Save it to your downloads", "ダウンロードに保存"),
            Target::Save { path },
        )],
        line: 0,
    }
}

/// A file, its lines numbered.
pub fn file(path: &str, size: u64, body: &FileBody) -> Text {
    let lines = match body {
        FileBody::Text { text } if text.is_empty() => {
            vec![quiet(tr("An empty file", "空のファイル"))]
        }
        FileBody::Text { text } => text
            .lines()
            .enumerate()
            .map(|(index, line)| TextLine {
                text: line.to_owned(),
                gutter: (index + 1).to_string(),
                ..TextLine::default()
            })
            .collect(),
        // More than comes over the connection.
        FileBody::TooLarge => {
            let quoted = path.replace('\'', r"'\''");
            let less = offer(
                tr("Read it with less", "less で読む"),
                Target::Run {
                    line: format!("!less -- '{quoted}'"),
                },
            );
            let lines = vec![quiet(self::size(size)), less];
            return Text { lines, line: 1 };
        }
        FileBody::Binary | FileBody::Unknown => {
            let what = tr("A binary file", "バイナリファイル");
            let mut text = for_other_apps(path);
            let what = quiet(format!("{what} · {}", self::size(size)));
            text.lines.insert(0, what);
            return Text { line: 1, ..text };
        }
    };
    Text { lines, line: 0 }
}

/// The changes of a working folder, or of one of the session's turns: under
/// each file its hunks, each line with its old and new number.
pub fn diff(files: &[FileDiff], turns: &[DiffTurn], turn: Option<u32>) -> Text {
    let mut lines = Vec::new();
    let (added, removed) = files
        .iter()
        .fold((0, 0), |(a, r), file| (a + file.added, r + file.removed));
    let what = match turn {
        Some(turn) => tr(format!("Turn {turn}"), format!("ターン{turn}")),
        None => tr("Since the last commit", "最後のコミットから").to_owned(),
    };
    if files.is_empty() {
        lines.push(quiet(format!("{what}: {}", tr("no changes", "変更なし"))));
        return Text { lines, line: 0 };
    }
    let count = files.len();
    let counted = tr(
        format!("{count} file{}", if count == 1 { "" } else { "s" }),
        format!("{count}ファイル"),
    );
    let mut summary = format!("{what}: {counted}");
    if let (None, Some(last)) = (turn, turns.last()) {
        let _ = write!(
            summary,
            "  ({})",
            tr(
                format!(
                    "{} turn{} so far",
                    last.number,
                    if last.number == 1 { "" } else { "s" }
                ),
                format!("これまでに{}ターン", last.number)
            )
        );
    }
    lines.push(TextLine {
        added: Some(added),
        removed: Some(removed),
        ..quiet(summary)
    });
    let width = files
        .iter()
        .flat_map(|file| &file.hunks)
        .map(|hunk| hunk.old_start.max(hunk.new_start) as usize + hunk.lines.len())
        .max()
        .unwrap_or(0)
        .to_string()
        .len();
    for file in files {
        lines.push(TextLine::default());
        let name = match &file.old_path {
            Some(old) => format!("{old} → {}", file.path),
            None => file.path.clone(),
        };
        let open = |line| {
            Some(Target::File {
                path: file.path.clone(),
                line,
            })
        };
        lines.push(TextLine {
            text: name,
            kind: LineKind::Heading,
            target: open(None),
            added: Some(file.added),
            removed: Some(file.removed),
            ..TextLine::default()
        });
        if file.binary {
            lines.push(quiet(tr("A binary file", "バイナリファイル")));
        }
        for hunk in &file.hunks {
            lines.push(TextLine {
                text: hunk.header(),
                kind: LineKind::Hunk,
                target: open(Some(hunk.new_start)),
                ..TextLine::default()
            });
            let mut next = hunk.new_start;
            for line in hunk.numbered() {
                let number = |n: Option<u32>| n.map_or(String::new(), |n| n.to_string());
                let (kind, mark) = match line.mark {
                    '+' => (LineKind::Added, '+'),
                    '-' => (LineKind::Removed, '−'),
                    _ => (LineKind::Plain, ' '),
                };
                next = line.new.map_or(next, |new| new + 1);
                lines.push(TextLine {
                    text: line.text.to_owned(),
                    gutter: format!(
                        "{:>width$} {:>width$} {mark}",
                        number(line.old),
                        number(line.new)
                    ),
                    kind,
                    // A removed line stood before what follows it now.
                    target: open(Some(line.new.unwrap_or(next))),
                    ..TextLine::default()
                });
            }
        }
        if file.too_large {
            let text = if file.hunks.is_empty() {
                tr("Open the file", "ファイルを開く")
            } else {
                tr(
                    "Open the file: it has more changes",
                    "ファイルを開く（変更はほかにもあります）",
                )
            };
            lines.extend(open(None).map(|target| offer(text, target)));
        }
    }
    Text { lines, line: 0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mphant_protocol::Hunk;

    #[test]
    fn a_folder_leads_up_down_and_to_its_files() {
        let entry = |name: &str, kind| FileEntry {
            name: name.into(),
            kind,
            size: None,
        };
        let entries = [
            entry("bin", FileKind::Folder),
            entry("lib.rs", FileKind::File),
            entry("away", FileKind::Link),
        ];
        let text = folder("crates/hub", &entries, false);
        assert_eq!(text.line, 1);
        let to: Vec<_> = text.lines.iter().map(|l| l.target.clone()).collect();
        let folder_at = |path: &str| Some(Target::Folder { path: path.into() });
        assert_eq!(
            to,
            [
                folder_at("crates"),
                folder_at("crates/hub/bin"),
                Some(Target::File {
                    path: "crates/hub/lib.rs".into(),
                    line: None
                }),
                None
            ]
        );
        // From the working folder there is no way up.
        assert_eq!(folder("", &entries, false).lines.len(), 3);
        assert_eq!(folder("src", &[], false).lines[0].target, folder_at(""));
    }

    #[test]
    fn sizes_have_two_digits_that_count() {
        let sizes = [412, 1200, 48_000, 999_700, 3_400_000].map(size);
        assert_eq!(sizes, ["412 B", "1.2 kB", "48 kB", "1.0 MB", "3.4 MB"]);
    }

    #[test]
    fn a_change_leads_to_its_line_in_the_file_as_it_is_now() {
        let file = FileDiff {
            path: "a.rs".into(),
            old_path: None,
            added: 1,
            removed: 2,
            binary: false,
            too_large: false,
            hunks: vec![Hunk {
                old_start: 9,
                new_start: 9,
                context: String::new(),
                lines: [" a", "-b", "-c", "+d", " e"].map(String::from).to_vec(),
            }],
        };
        let text = diff(&[file], &[], None);
        let hunk = text
            .lines
            .iter()
            .position(|l| l.kind == LineKind::Hunk)
            .unwrap();
        let changes = &text.lines[hunk + 1..];
        let gutters: Vec<_> = changes.iter().map(|l| l.gutter.as_str()).collect();
        assert_eq!(
            gutters,
            [" 9  9  ", "10    −", "11    −", "   10 +", "12 11  "]
        );
        let lines: Vec<_> = changes
            .iter()
            .map(|l| match &l.target {
                Some(Target::File { line, .. }) => *line,
                _ => None,
            })
            .collect();
        assert_eq!(lines, [9, 10, 10, 10, 11].map(Some));
    }
}
