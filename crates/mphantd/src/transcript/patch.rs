//! Edits as unified patches, from the many ways the harnesses write them
//! down.
//!
//! Where a transcript has only the text an edit replaced, not where it
//! stood, a hunk's line numbers count from that text's start.

use std::fmt::Write as _;

use mphant_protocol::Hunk;
use serde_json::Value;

use super::step::{Lines, relative, text};

/// Lines kept around a change.
const CONTEXT: usize = 3;

/// One file's changes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct FilePatch {
    /// None for a file that is new.
    pub from: Option<String>,
    /// None for one that is deleted.
    pub to: Option<String>,
    pub hunks: Vec<Hunk>,
}

impl FilePatch {
    pub(super) fn of(path: &str, hunks: Vec<Hunk>) -> Self {
        Self {
            from: Some(path.to_owned()),
            to: Some(path.to_owned()),
            hunks,
        }
    }

    /// A new file with `content`.
    pub(super) fn created(path: &str, content: &str) -> Self {
        Self {
            from: None,
            to: Some(path.to_owned()),
            hunks: between("", content).into_iter().collect(),
        }
    }
}

/// The files, each once, by the name each has afterwards.
pub(super) fn paths(files: &[FilePatch]) -> Vec<String> {
    let mut paths: Vec<String> = Vec::new();
    for path in files
        .iter()
        .filter_map(|f| f.to.as_ref().or(f.from.as_ref()))
    {
        if !paths.contains(path) {
            paths.push(path.clone());
        }
    }
    paths
}

/// The lines added and removed; none when nothing says so, as for a file
/// that was only deleted.
pub(super) fn count(files: &[FilePatch]) -> Option<Lines> {
    let mut lines = files
        .iter()
        .flat_map(|file| &file.hunks)
        .flat_map(|hunk| &hunk.lines)
        .peekable();
    lines.peek()?;
    Some(lines.fold(
        (0, 0),
        |(added, removed), line| match line.as_bytes().first() {
            Some(b'+') => (added + 1, removed),
            Some(b'-') => (added, removed + 1),
            _ => (added, removed),
        },
    ))
}

/// The patch, its paths relative to `cwd`.
pub(super) fn render(files: &[FilePatch], cwd: Option<&str>) -> String {
    let mut out = String::new();
    let name = |side: &str, path: &Option<String>| match path.as_deref() {
        None => "/dev/null".to_owned(),
        Some(path) => match relative(path, cwd) {
            outside if outside.starts_with('/') => outside.to_owned(),
            path => format!("{side}/{path}"),
        },
    };
    for file in files {
        let _ = writeln!(out, "--- {}", name("a", &file.from));
        let _ = writeln!(out, "+++ {}", name("b", &file.to));
        for hunk in &file.hunks {
            let _ = writeln!(out, "{}", hunk.header());
            for line in &hunk.lines {
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    out.truncate(out.trim_end_matches('\n').len());
    out
}

/// What changed from `old` to `new`: the lines between those both begin and
/// end with. None when nothing did.
fn between(old: &str, new: &str) -> Option<Hunk> {
    let (old, new): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    let most = old.len().min(new.len());
    let first = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let last = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take(most - first)
        .take_while(|(a, b)| a == b)
        .count();
    if first == old.len() && first == new.len() {
        return None;
    }
    let from = first.saturating_sub(CONTEXT);
    let end = old.len() - last;
    let marked = |mark: char, lines: &[&str]| -> Vec<String> {
        lines.iter().map(|line| format!("{mark}{line}")).collect()
    };
    let mut lines = marked(' ', &old[from..first]);
    lines.extend(marked('-', &old[first..end]));
    lines.extend(marked('+', &new[first..new.len() - last]));
    lines.extend(marked(' ', &old[end..old.len().min(end + CONTEXT)]));
    // A side without lines starts at 0, as in git's patches.
    let start = |side: &[&str]| if side.is_empty() { 0 } else { from as u32 + 1 };
    Some(Hunk {
        old_start: start(&old),
        new_start: start(&new),
        context: String::new(),
        lines,
    })
}

/// The changes the arguments of an edit describe: a file's whole content,
/// or pieces of text and what replaces them.
pub(super) fn from_arguments(tool: &str, input: &Value, path: Option<&str>) -> Vec<FilePatch> {
    let Some(path) = path else {
        return Vec::new();
    };
    if tool.to_ascii_lowercase().contains("delete") {
        return vec![FilePatch {
            from: Some(path.to_owned()),
            ..FilePatch::default()
        }];
    }
    let content = ["content", "contents", "file_text"]
        .iter()
        .find_map(|name| input[*name].as_str());
    if let Some(content) = content {
        return vec![FilePatch::created(path, content)];
    }
    let string = |edit: &Value, names: &[&str]| {
        names
            .iter()
            .find_map(|name| edit[*name].as_str())
            .map(str::to_owned)
    };
    let replaced = |edit: &Value| {
        let old = ["old_string", "oldString", "old_str", "oldText", "old_text"];
        let new = [
            "new_string",
            "newString",
            "new_str",
            "newText",
            "new_text",
            "new_source",
        ];
        let (old, new) = (string(edit, &old), string(edit, &new));
        if old.is_none() && new.is_none() {
            return None;
        }
        between(&old.unwrap_or_default(), &new.unwrap_or_default())
    };
    let hunks: Vec<Hunk> = match input["edits"].as_array() {
        Some(edits) => {
            // Patches of their own, one after another.
            let diffs = edits.iter().filter_map(|edit| edit["diff"].as_str());
            let hunks: Vec<Hunk> = diffs.flat_map(update).collect();
            if hunks.is_empty() {
                edits.iter().filter_map(replaced).collect()
            } else {
                hunks
            }
        }
        None => replaced(input).into_iter().collect(),
    };
    if hunks.is_empty() {
        return Vec::new();
    }
    vec![FilePatch::of(path, hunks)]
}

/// The files an edit in a format of its harness's own names: `[path#1A2B]`
/// or `@@:open path` (omp).
pub(super) fn named(text: &str) -> Vec<String> {
    let mut paths: Vec<String> = Vec::new();
    for line in text.lines() {
        let path = line.strip_prefix("@@:open ").or_else(|| {
            let (path, tag) = line
                .strip_prefix('[')?
                .strip_suffix(']')?
                .rsplit_once('#')?;
            (!tag.is_empty() && tag.bytes().all(|b| b.is_ascii_hexdigit())).then_some(path)
        });
        if let Some(path) = path.map(str::trim).filter(|path| !path.is_empty())
            && !paths.iter().any(|known| known == path)
        {
            paths.push(path.to_owned());
        }
    }
    paths
}

/// Codex's patches: `*** Begin Patch`, then for each file `*** Add File: `,
/// `*** Delete File: ` or `*** Update File: ` and its lines, also inside a
/// command or as a string in a script. None when `text` holds none.
pub(super) fn envelope(text: &str) -> Option<Vec<FilePatch>> {
    const BEGIN: &str = "*** Begin Patch";
    let at = text.find(BEGIN)?;
    let start = at + BEGIN.len();
    let string;
    let body = if text[start..].starts_with(['\n', '\r']) {
        &text[start..]
    } else {
        // Inside a string of a script, its line ends written `\n`.
        let quote = text[..at].char_indices().next_back()?.0;
        string = literal(&text[quote..])?;
        &string
    };
    let mut files: Vec<FilePatch> = Vec::new();
    // The lines of the file last named.
    let mut lines = String::new();
    let finish = |files: &mut Vec<FilePatch>, lines: &mut String| {
        if let Some(file) = files.last_mut() {
            match (&file.from, &file.to) {
                (None, _) => {
                    let content: Vec<&str> = lines
                        .lines()
                        .map(|line| line.strip_prefix('+').unwrap_or(line))
                        .collect();
                    file.hunks = between("", &content.join("\n")).into_iter().collect();
                }
                (_, None) => {}
                _ => file.hunks = update(lines),
            }
        }
        lines.clear();
    };
    for line in body.lines() {
        if line.starts_with("*** End Patch") {
            break;
        }
        let path = |mark: &str| line.strip_prefix(mark).map(|path| path.trim().to_owned());
        if let Some(path) = path("*** Add File: ") {
            finish(&mut files, &mut lines);
            files.push(FilePatch {
                to: Some(path),
                ..FilePatch::default()
            });
        } else if let Some(path) = path("*** Delete File: ") {
            finish(&mut files, &mut lines);
            files.push(FilePatch {
                from: Some(path),
                ..FilePatch::default()
            });
        } else if let Some(path) = path("*** Update File: ") {
            finish(&mut files, &mut lines);
            files.push(FilePatch::of(&path, Vec::new()));
        } else if let Some(path) = path("*** Move to: ") {
            if let Some(file) = files.last_mut() {
                file.to = Some(path);
            }
        } else if !line.starts_with("*** ") {
            lines.push_str(line);
            lines.push('\n');
        }
    }
    finish(&mut files, &mut lines);
    (!files.is_empty()).then_some(files)
}

/// The hunks of one file whose headers may name the place instead of its
/// numbers: `@@ impl Call {`, or only `@@`.
fn update(text: &str) -> Vec<Hunk> {
    let mut hunks: Vec<Hunk> = Vec::new();
    for line in text.lines() {
        if let Some(header) = line.strip_prefix("@@") {
            let (old_start, new_start, context) = match numbers(line) {
                Some((old, _, new, _, context)) => (old, new, context),
                None => (1, 1, header.trim_end_matches("@@").trim()),
            };
            hunks.push(Hunk {
                old_start,
                new_start,
                context: context.to_owned(),
                lines: Vec::new(),
            });
            continue;
        }
        if hunks.is_empty() {
            hunks.push(Hunk {
                old_start: 1,
                new_start: 1,
                context: String::new(),
                lines: Vec::new(),
            });
        }
        let lines = &mut hunks.last_mut().expect("just made").lines;
        match line.as_bytes().first() {
            Some(b' ' | b'+' | b'-') => lines.push(line.to_owned()),
            _ => lines.push(format!(" {line}")),
        }
    }
    hunks.retain(|hunk| !hunk.lines.is_empty());
    hunks
}

/// `@@ -212,6 +212,10 @@ context`: where each side starts and how many
/// lines it has.
fn numbers(header: &str) -> Option<(u32, u32, u32, u32, &str)> {
    let (ranges, context) = header.strip_prefix("@@ -")?.split_once(" @@")?;
    let (old, new) = ranges.split_once(" +")?;
    let range = |range: &str| {
        let (start, count) = range.split_once(',').unwrap_or((range, "1"));
        Some((start.parse().ok()?, count.parse().ok()?))
    };
    let ((old, removed), (new, added)) = (range(old)?, range(new)?);
    Some((old, removed, new, added, context.trim()))
}

/// A patch as `diff -u` or git writes it. None when `text` is none.
pub(super) fn unified(text: &str) -> Option<Vec<FilePatch>> {
    let mut files: Vec<FilePatch> = Vec::new();
    let mut from = None;
    // What is left of the hunk's two sides: a removed line may look like a
    // file's name.
    let (mut old, mut new) = (0, 0);
    for line in text.lines() {
        if old > 0 || new > 0 {
            let hunk = files.last_mut()?.hunks.last_mut()?;
            let sides = match line.as_bytes().first() {
                Some(b'+') => (0, 1),
                Some(b'-') => (1, 0),
                Some(b' ') | None => (1, 1),
                // `\ No newline at end of file`
                Some(_) => continue,
            };
            old = u32::saturating_sub(old, sides.0);
            new = u32::saturating_sub(new, sides.1);
            hunk.lines
                .push(if line.is_empty() { " " } else { line }.to_owned());
        } else if let Some(path) = line.strip_prefix("--- ") {
            from = Some(file_name(path, "a/"));
        } else if let Some(path) = line.strip_prefix("+++ ") {
            files.push(FilePatch {
                from: from.take()?,
                to: file_name(path, "b/"),
                hunks: Vec::new(),
            });
        } else if let Some((old_start, removed, new_start, added, context)) = numbers(line) {
            (old, new) = (removed, added);
            files.last_mut()?.hunks.push(Hunk {
                old_start,
                new_start,
                context: context.to_owned(),
                lines: Vec::new(),
            });
        }
    }
    (!files.is_empty()).then_some(files)
}

/// The path after `--- ` or `+++ `, without git's `a/` and a time.
fn file_name(path: &str, side: &str) -> Option<String> {
    let path = path.split('\t').next().unwrap_or(path).trim_end();
    let path = path.strip_prefix(side).unwrap_or(path);
    (path != "/dev/null").then(|| path.to_owned())
}

/// The changes a harness noted of the file `path`: a unified patch, with or
/// without the names of its file, or lines that each carry their number,
/// `+12|text` or `+12 text` (omp). None when it is neither.
pub(super) fn noted(path: &str, diff: &str) -> Option<Vec<FilePatch>> {
    if let Some(mut files) = unified(diff) {
        // It may name the file from elsewhere.
        if let [file] = files.as_mut_slice() {
            file.from = file.from.take().map(|_| path.to_owned());
            file.to = file.to.take().map(|_| path.to_owned());
        }
        return Some(files);
    }
    let hunks = if diff.lines().any(|line| numbers(line).is_some()) {
        unified(&format!("--- a\n+++ b\n{diff}"))?.pop()?.hunks
    } else {
        numbered(diff)
    };
    (!hunks.is_empty()).then(|| vec![FilePatch::of(path, hunks)])
}

/// Lines that carry their number: a new one the new file's, any other the
/// old file's.
fn numbered(diff: &str) -> Vec<Hunk> {
    let mut hunks: Vec<Hunk> = Vec::new();
    // The next line of the old file and of the new one.
    let (mut old, mut new) = (0u32, 0u32);
    for line in diff.lines() {
        let Some((mark, number, text)) = number(line) else {
            continue;
        };
        let next = if mark == '+' { new } else { old };
        if hunks.is_empty() || number != next {
            let shift = i64::from(new) - i64::from(old);
            let at = |number: i64| u32::try_from(number.max(0)).unwrap_or(0);
            (old, new) = if mark == '+' {
                (at(i64::from(number) - shift), number)
            } else {
                (number, at(i64::from(number) + shift))
            };
            hunks.push(Hunk {
                old_start: old,
                new_start: new,
                context: String::new(),
                lines: Vec::new(),
            });
        }
        old += u32::from(mark != '+');
        new += u32::from(mark != '-');
        let hunk = hunks.last_mut().expect("just made");
        hunk.lines.push(format!("{mark}{text}"));
    }
    hunks
}

/// `+ 12|text`: its mark, its number and the text.
fn number(line: &str) -> Option<(char, u32, &str)> {
    let mark = line
        .chars()
        .next()
        .filter(|c| matches!(c, ' ' | '+' | '-'))?;
    let rest = line[1..].trim_start_matches(' ');
    let end = rest.find(|c: char| !c.is_ascii_digit())?;
    let number = rest[..end].parse().ok()?;
    let text = rest[end..].strip_prefix(['|', ' ', ':'])?;
    Some((mark, number, text))
}

/// The hunks Claude Code notes of an edit:
/// `[{oldStart, newStart, lines: [" a", "-b", "+c"]}]`.
pub(super) fn structured(patch: &Value) -> Vec<Hunk> {
    let start = |hunk: &Value, name: &str| {
        hunk[name]
            .as_u64()
            .and_then(|start| start.try_into().ok())
            .unwrap_or(1)
    };
    patch
        .as_array()
        .into_iter()
        .flatten()
        .map(|hunk| Hunk {
            old_start: start(hunk, "oldStart"),
            new_start: start(hunk, "newStart"),
            context: String::new(),
            lines: hunk["lines"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter(|line| !line.starts_with('\\'))
                .map(str::to_owned)
                .collect(),
        })
        .collect()
}

/// The changes a result names file by file, under `diff` or
/// `perFileResults` (omp).
pub(super) fn of_details(details: &Value, path: Option<&str>) -> Vec<FilePatch> {
    let one = |result: &Value| {
        let path = text(result, &["path", "resolvedPath"]).or(path)?;
        noted(path, result["diff"].as_str()?)
    };
    match details["perFileResults"].as_array() {
        Some(results) if !results.is_empty() => results.iter().filter_map(one).flatten().collect(),
        _ => one(details).unwrap_or_default(),
    }
}

/// The string that the property `name` has in the JavaScript object `text`
/// begins with. None as well when it is put together from several.
pub(super) fn property(text: &str, name: &str) -> Option<String> {
    let mut rest = text.trim_start().strip_prefix('{')?;
    loop {
        rest = rest.trim_start_matches([',', ' ', '\n', '\t', '\r']);
        let (key, after) = match string(rest) {
            Some(key) => key,
            None => {
                let end = rest.find(|c: char| !c.is_alphanumeric() && c != '_' && c != '$')?;
                (rest[..end].to_owned(), &rest[end..])
            }
        };
        let value = after.trim_start().strip_prefix(':')?.trim_start();
        let ends = |rest: &str| rest.trim_start().starts_with([',', '}']);
        if let Some((text, after)) = string(value).filter(|(_, after)| ends(after)) {
            let plain = !value.starts_with('`') || !text.contains("${");
            if key == name {
                return Some(text).filter(|_| plain);
            }
            rest = after;
            continue;
        }
        if key == name {
            return None;
        }
        // A number, a word or a list of strings.
        let end = match value.strip_prefix('[') {
            Some(_) => value.find(']')? + 1,
            None => value.find([',', '}', '(', '{', '"', '\'', '`'])?,
        };
        rest = Some(&value[end..]).filter(|rest| ends(rest))?;
    }
}

/// The JavaScript string `text` begins with.
pub(super) fn literal(text: &str) -> Option<String> {
    string(text).map(|(text, _)| text)
}

/// The JavaScript string `text` begins with, and what follows it.
fn string(text: &str) -> Option<(String, &str)> {
    let mut chars = text.chars();
    let quote = chars.next().filter(|c| matches!(c, '"' | '\'' | '`'))?;
    let mut out = String::new();
    loop {
        match chars.next()? {
            c if c == quote => return Some((out, chars.as_str())),
            '\\' => match chars.next()? {
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                '0' => out.push('\0'),
                'b' => out.push('\u{8}'),
                'f' => out.push('\u{c}'),
                'v' => out.push('\u{b}'),
                '\n' => {}
                'x' => out.push(char::from_u32(code(&mut chars, 2)?)?),
                'u' => {
                    let first = code(&mut chars, 4)?;
                    // Characters beyond the first plane come in two halves.
                    let c = if (0xd800..0xdc00).contains(&first) {
                        let mut rest = chars.clone();
                        let half = (rest.next() == Some('\\') && rest.next() == Some('u'))
                            .then(|| code(&mut rest, 4))
                            .flatten()
                            .filter(|half| (0xdc00..0xe000).contains(half));
                        half.and_then(|half| {
                            chars = rest;
                            char::from_u32(0x10000 + ((first - 0xd800) << 10) + (half - 0xdc00))
                        })
                    } else {
                        char::from_u32(first)
                    };
                    out.push(c.unwrap_or(char::REPLACEMENT_CHARACTER));
                }
                c => out.push(c),
            },
            c => out.push(c),
        }
    }
}

/// `digits` hexadecimal digits.
fn code(chars: &mut std::str::Chars<'_>, digits: usize) -> Option<u32> {
    (0..digits).try_fold(0, |code, _| Some(code << 4 | chars.next()?.to_digit(16)?))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const CWD: Option<&str> = Some("/work/proj");

    #[test]
    fn arguments_of_an_edit_become_a_patch() {
        let input = json!({
            "file_path": "/work/proj/src/a.rs",
            "old_string": "a\nb\nc\nd\nold\ne",
            "new_string": "a\nb\nc\nd\nnew\nmore\ne",
        });
        let files = from_arguments("Edit", &input, Some("/work/proj/src/a.rs"));
        assert_eq!(count(&files), Some((2, 1)));
        assert_eq!(
            render(&files, CWD),
            "--- a/src/a.rs\n+++ b/src/a.rs\n@@ -2,5 +2,6 @@\n b\n c\n d\n-old\n+new\n+more\n e"
        );
        let edits = json!({ "edits": [
            { "old_string": "x", "new_string": "y" },
            { "old_string": "gone\n", "new_string": "" },
        ] });
        assert_eq!(
            render(&from_arguments("MultiEdit", &edits, Some("/etc/a")), CWD),
            "--- /etc/a\n+++ /etc/a\n@@ -1,1 +1,1 @@\n-x\n+y\n@@ -1,1 +0,0 @@\n-gone"
        );
        let written = from_arguments("Write", &json!({ "content": "one\ntwo\n" }), Some("b.txt"));
        assert_eq!(
            render(&written, CWD),
            "--- /dev/null\n+++ b/b.txt\n@@ -0,0 +1,2 @@\n+one\n+two"
        );
        let deleted = from_arguments("Delete", &json!({}), Some("b.txt"));
        assert_eq!(render(&deleted, CWD), "--- a/b.txt\n+++ /dev/null");
        assert_eq!(count(&deleted), None);
    }

    #[test]
    fn a_codex_patch_becomes_a_unified_one() {
        let patch = "*** Begin Patch\n*** Update File: src/a.rs\n*** Move to: src/b.rs\n@@ impl Call {\n a\n-b\n+c\n\n@@\n+d\n*** End of File\n*** Add File: /work/proj/n.txt\n+one\n+\n+two\n*** Delete File: old.txt\n*** End Patch\n";
        let files = envelope(patch).unwrap();
        assert_eq!(paths(&files), ["src/b.rs", "/work/proj/n.txt", "old.txt"]);
        assert_eq!(count(&files), Some((5, 1)));
        assert_eq!(
            render(&files, CWD),
            "--- a/src/a.rs\n+++ b/src/b.rs\n@@ -1,3 +1,3 @@ impl Call {\n a\n-b\n+c\n \n@@ -1,0 +1,1 @@\n+d\n--- /dev/null\n+++ b/n.txt\n@@ -0,0 +1,3 @@\n+one\n+\n+two\n--- a/old.txt\n+++ /dev/null"
        );
        // Talk of patches is no patch.
        assert_eq!(envelope("grep '*** Begin Patch' notes"), None);
        assert_eq!(envelope("*** Begin Patch\nnothing"), None);
        assert_eq!(literal(r#""a\u00e9\ud83d\ude00\x41""#).unwrap(), "aé😀A");
    }

    #[test]
    fn what_a_harness_notes_of_an_edit_is_read_in_its_format() {
        // A removed line that looks like a file's name.
        let unified = "Index: a.sql\n====\n--- a/a.sql\t2026\n+++ b/a.sql\n@@ -7,3 +7,3 @@ x\n a\n--- note\n+note\n b\n\\ No newline at end of file\n";
        let files = noted("/work/proj/a.sql", unified).unwrap();
        assert_eq!(count(&files), Some((1, 1)));
        assert_eq!(
            render(&files, CWD),
            "--- a/a.sql\n+++ b/a.sql\n@@ -7,3 +7,3 @@ x\n a\n--- note\n+note\n b"
        );
        let numbered = " 11|a\n-12|b\n+12|c\n+13|d\n 13|e\n ...\n 40|x\n+42|y";
        let details = json!({ "diff": numbered });
        assert_eq!(
            render(&of_details(&details, Some("a.rs")), CWD),
            "--- a/a.rs\n+++ b/a.rs\n@@ -11,3 +11,4 @@\n a\n-b\n+c\n+d\n e\n@@ -40,1 +41,2 @@\n x\n+y"
        );
        assert_eq!(noted("a.rs", "changed a few things"), None);
    }

    #[test]
    fn an_edit_in_a_format_of_its_own_still_names_its_files() {
        assert_eq!(
            named("[src/a.rs#1A2B]\nPUT 3:\n+[x]\n[b.md#00FF]\nCUT 1"),
            ["src/a.rs", "b.md"]
        );
        assert_eq!(named("@@:open src/a.rs\n@@:find\nx"), ["src/a.rs"]);
    }
}
