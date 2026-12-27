//! The files the user sent with a message. An app puts them on the hub's
//! machine and their paths, one a line, in front of the text; so does who
//! drops them onto a terminal. A harness leaves these in the text, or takes a
//! picture out of it, writes a mark such as `[Image #1]` in its place and
//! notes beside the text where the picture was.

use std::borrow::Cow;
use std::fs;
use std::path::Path;

use mphant_protocol::MessageFile;

use super::MENTION;
use crate::transfer;

/// Pictures the apps can show.
const PICTURES: &[&str] = &["png", "jpg", "jpeg", "gif", "webp"];

/// What the user wrote, without the files in front of it, and their paths.
/// With `marks`, those of a harness count as files whose paths are known.
/// What stands in the middle of a sentence is left there.
pub(super) fn cut(text: &str, marks: bool) -> (&str, Vec<&str>) {
    let mut paths = Vec::new();
    let mut rest = text.trim();
    loop {
        if let Some(after) = marks.then(|| after_mark(rest)).flatten() {
            rest = after.trim_start();
            continue;
        }
        let line = rest.split('\n').next().unwrap_or_default().trim_end();
        let word = line.split(char::is_whitespace).next().unwrap_or_default();
        // Claude Code joins lines it took pictures out of; so a path may have
        // others behind it, but no words of a sentence that begins with it,
        // unless only an app can have put it there.
        let alone = || line.split_whitespace().all(is_file);
        let path = if transfer::is_upload(word) || is_file(word) && alone() {
            word
        } else if is_file(line) {
            line
        } else {
            return (rest, paths);
        };
        paths.push(path);
        rest = rest[path.len()..].trim_start();
    }
}

/// What the user wrote, with `@session:3` where the hub put the path of what it
/// wrote down of that session ([`MENTION`]).
pub(super) fn mentioned(text: &str) -> Cow<'_, str> {
    const UPLOADS: &str = "/uploads/";
    /// 16 digits and `.md`.
    const NAME: usize = 19;
    let mut told = String::new();
    let mut done = 0;
    for (at, _) in text.match_indices(UPLOADS) {
        let before = text[done..at].rfind(char::is_whitespace);
        let start = before.map_or(done, |before| {
            let space = text[done + before..].chars().next();
            done + before + space.map_or(0, char::len_utf8)
        });
        let end = at + UPLOADS.len() + NAME;
        let name = text
            .get(start..end)
            .map(Path::new)
            .and_then(transfer::uploaded_as);
        let Some(mention) = name.as_deref().and_then(|name| name.strip_suffix(".md")) else {
            continue;
        };
        if mention.starts_with(MENTION) {
            told.push_str(&text[done..start]);
            told.push_str(mention);
            done = end;
        }
    }
    if done == 0 {
        return text.into();
    }
    told.push_str(&text[done..]);
    told.into()
}

/// What follows the mark `text` begins with: `[Image #1]`, or opencode's
/// `[Image 1]`.
fn after_mark(text: &str) -> Option<&str> {
    let number = text.strip_prefix("[Image ")?;
    let number = number.strip_prefix('#').unwrap_or(number);
    let after = number.trim_start_matches(|c: char| c.is_ascii_digit());
    (after.len() < number.len())
        .then(|| after.strip_prefix(']'))
        .flatten()
}

fn is_file(path: &str) -> bool {
    path.starts_with('/')
        && (transfer::is_upload(path) || fs::metadata(path).is_ok_and(|meta| meta.is_file()))
}

/// The file at `path` as a device shows it.
pub(super) fn file(path: &str) -> MessageFile {
    let at = Path::new(path);
    let extension = at
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let own = at.file_name().unwrap_or(at.as_os_str()).to_string_lossy();
    // A copy a harness made of what was pasted says nothing by its name.
    let copy = own.starts_with("codex-clipboard-")
        || own.starts_with("pi-clipboard-")
        || own.len() > "image-".len() + 36 && own.starts_with("image-");
    MessageFile {
        name: match transfer::uploaded_as(at) {
            Some(name) => name,
            None if copy => format!("Image.{extension}"),
            None => own.into_owned(),
        },
        path: path.to_owned(),
        picture: PICTURES.contains(&extension.as_str()),
        size: fs::metadata(at).ok().map(|meta| meta.len()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UPLOAD: &str = "/gone/hub/uploads/b34ead7abf6a91b1.png";

    #[test]
    fn files_in_front_are_taken_out_and_sentences_are_left_whole() {
        let here = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
        let dir = std::env::temp_dir().join(format!("mphd-attached-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let spaced = dir.join("My notes.txt");
        fs::write(&spaced, "x").unwrap();
        let spaced = spaced.to_str().unwrap();
        for (text, marks, rest, paths) in [
            ("Hello\nyou", false, "Hello\nyou", vec![]),
            (
                &format!("{UPLOAD}\nWhat is this?"),
                false,
                "What is this?",
                vec![UPLOAD],
            ),
            // As Claude Code writes several of them.
            (
                &format!("[Image #2] [Image #3] {UPLOAD}\nCompare"),
                true,
                "Compare",
                vec![UPLOAD],
            ),
            (
                &format!("{UPLOAD} [Image #1] fix"),
                true,
                "fix",
                vec![UPLOAD],
            ),
            (
                &format!("{here} {UPLOAD}\n\nfix"),
                false,
                "fix",
                vec![here, UPLOAD],
            ),
            (&format!("{spaced}\nread"), false, "read", vec![spaced]),
            (UPLOAD, false, "", vec![UPLOAD]),
            ("[Image 1] ", true, "", vec![]),
            // Words about a file, a command, a folder, somebody's own marks.
            (
                &format!("{here} is wrong"),
                false,
                &format!("{here} is wrong"),
                vec![],
            ),
            (
                &format!("see {UPLOAD}"),
                false,
                &format!("see {UPLOAD}"),
                vec![],
            ),
            ("Like [Image #1] here", true, "Like [Image #1] here", vec![]),
            ("[Image #1] here", false, "[Image #1] here", vec![]),
            ("[Image #x] here", true, "[Image #x] here", vec![]),
            ("/model haiku", false, "/model haiku", vec![]),
            ("/tmp\nlook", false, "/tmp\nlook", vec![]),
        ] {
            assert_eq!(cut(text, marks), (rest, paths), "{text:?}");
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_file_tells_whether_it_is_there_and_a_picture() {
        let gone = file(UPLOAD);
        assert_eq!(
            (gone.name.as_str(), gone.size),
            ("b34ead7abf6a91b1.png", None)
        );
        assert!(gone.picture);
        let here = file(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"));
        assert_eq!((here.name.as_str(), here.picture), ("Cargo.toml", false));
        assert!(here.size.is_some());
        assert_eq!(file("/tmp/codex-clipboard-9zqj6K.png").name, "Image.png");
    }
}
