//! Which icon stands for what. A name is that of a file in `design/icons`,
//! without its ending; the mark of an agent is `agent-` and the harness's
//! name. For an agent without a mark the apps draw two letters.

use crate::{DeviceKind, QuestionKind, StepKind};

/// The mark of a harness, or of a shell.
pub fn agent(harness: Option<&str>) -> String {
    format!("agent-{}", harness.unwrap_or("shell"))
}

pub fn step(kind: StepKind) -> &'static str {
    match kind {
        StepKind::Run => "terminal",
        StepKind::Read => "file-text",
        StepKind::Edit => "file-pen",
        StepKind::Search => "search",
        StepKind::Web => "globe",
        StepKind::Agent => "bot",
        StepKind::Plan => "list-todo",
        StepKind::Ask => "message-circle-question",
        StepKind::Compact => "archive",
        StepKind::Tool => "plug",
    }
}

pub fn question(kind: QuestionKind) -> &'static str {
    match kind {
        QuestionKind::Approval => "shield",
        QuestionKind::Question => "message-circle-question",
    }
}

pub const fn device(kind: DeviceKind) -> &'static str {
    match kind {
        DeviceKind::Phone => "smartphone",
        DeviceKind::Tablet => "tablet",
        DeviceKind::Computer => "monitor",
    }
}

/// Of a machine of this app.
pub const fn machine(here: bool) -> &'static str {
    if here { "laptop" } else { "server" }
}

pub const FOLDER: &str = "folder";
pub const BRANCH: &str = "git-branch";

const PICTURES: [&str; 10] = [
    "png", "jpg", "jpeg", "gif", "webp", "avif", "heic", "bmp", "tif", "tiff",
];

/// Whether an app can show the file as a picture, by its name.
pub(crate) fn is_picture(name: &str) -> bool {
    let ending = name.rsplit_once('.').map_or("", |(_, ending)| ending);
    PICTURES.contains(&&*ending.to_lowercase())
}

/// By the file's name.
pub fn file(path: &str) -> &'static str {
    let name = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    let is_secret = name == ".env"
        || name.starts_with(".env.")
        || name.starts_with("id_") && !name.ends_with(".pub");
    if is_secret || name.ends_with(".lock") || name == "package-lock.json" {
        return "file-lock";
    }
    match name.rsplit_once('.').map_or("", |(_, ending)| ending) {
        "pem" | "key" | "p12" | "gpg" | "asc" => "file-lock",
        "json" | "jsonc" | "json5" | "jsonl" | "ndjson" => "file-json",
        ending if PICTURES.contains(&ending) => "file-image",
        "ico" | "icns" | "svg" => "file-image",
        "zip" | "tar" | "gz" | "tgz" | "xz" | "bz2" | "zst" | "7z" | "rar" | "jar" | "dmg"
        | "deb" | "rpm" | "apk" => "file-archive",
        "md" | "markdown" | "txt" | "rst" | "adoc" | "org" | "tex" | "pdf" | "rtf" | "doc"
        | "docx" | "log" | "csv" | "tsv" => "file-text",
        "rs" | "swift" | "kt" | "kts" | "java" | "c" | "h" | "cc" | "cpp" | "hpp" | "m" | "mm"
        | "go" | "py" | "rb" | "php" | "pl" | "lua" | "vim" | "el" | "hs" | "ml" | "ex" | "exs"
        | "erl" | "clj" | "scala" | "cs" | "fs" | "dart" | "zig" | "nim" | "jl" | "r" | "sql"
        | "sh" | "bash" | "zsh" | "fish" | "ps1" | "js" | "mjs" | "cjs" | "jsx" | "ts" | "mts"
        | "cts" | "tsx" | "vue" | "svelte" | "html" | "css" | "scss" | "less" | "xml" | "yml"
        | "yaml" | "toml" | "ini" | "nix" | "tf" | "proto" | "graphql" | "gradle" | "cmake"
        | "mk" | "diff" | "patch" => "file-code",
        _ if matches!(
            &*name,
            "makefile" | "justfile" | "dockerfile" | "gemfile" | "rakefile"
        ) =>
        {
            "file-code"
        }
        _ if matches!(
            &*name,
            "readme" | "license" | "changelog" | "notice" | "authors"
        ) =>
        {
            "file-text"
        }
        _ => "file",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The files the apps' icons are made from.
    #[test]
    fn every_icon_is_drawn() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../design/icons");
        let is_there = |name: &str| {
            let path = match name.strip_prefix("agent-") {
                Some(agent) => format!("{folder}/agents/{agent}.svg"),
                None => format!("{folder}/{name}.svg"),
            };
            assert!(std::path::Path::new(&path).exists(), "{path} is missing");
        };
        let specs = crate::command::ALL.iter().filter_map(|spec| spec.icon());
        let groups = crate::command::GROUPS.iter();
        let groups = groups.filter_map(|(keys, ..)| crate::command::group_icon(keys));
        specs.chain(groups).for_each(is_there);
        for kind in [
            StepKind::Run,
            StepKind::Read,
            StepKind::Edit,
            StepKind::Search,
            StepKind::Web,
            StepKind::Agent,
            StepKind::Plan,
            StepKind::Ask,
            StepKind::Compact,
            StepKind::Tool,
        ] {
            is_there(step(kind));
        }
        is_there(question(QuestionKind::Approval));
        for path in ["a", "a.md", "a.rs", "a.png", "a.json", "a.lock", "a.zip"] {
            is_there(file(path));
        }
        for kind in [DeviceKind::Phone, DeviceKind::Tablet, DeviceKind::Computer] {
            is_there(device(kind));
        }
        for name in [machine(true), machine(false), "link", FOLDER, BRANCH] {
            is_there(name);
        }
        is_there(&agent(None));
    }

    #[test]
    fn a_file_has_the_icon_of_its_type() {
        for (path, icon) in [
            ("src/main.rs", "file-code"),
            ("docs/操作.md", "file-text"),
            ("a/LOGO.PNG", "file-image"),
            ("package.json", "file-json"),
            ("Cargo.lock", "file-lock"),
            (".env.local", "file-lock"),
            ("x.tar.gz", "file-archive"),
            ("Makefile", "file-code"),
            ("LICENSE", "file-text"),
            ("a.b/thing", "file"),
        ] {
            assert_eq!(file(path), icon, "{path}");
        }
    }
}
