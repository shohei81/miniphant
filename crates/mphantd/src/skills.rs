//! Skills: named procedures the user keeps for their bots, in the `SKILL.md`
//! format, under `<home>/skills/<name>/SKILL.md`.
//!
//! ```text
//! ---
//! name: weekly-report
//! description: How to write the Friday report for the team.
//! ---
//! The steps, in Markdown.
//! ```
//!
//! A bot is told each skill's name and description; it reads the rest with
//! the hub's `skill_read` tool when a task calls for it. `skills = [...]` in
//! a bot's `bot.toml` limits it to those skills.

use std::fs;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::store;

/// The most a `SKILL.md` may hold.
pub const MAX_SKILL_BYTES: usize = 32 * 1024;
/// The most skills a bot is told about, so its instructions stay short.
pub const MAX_LISTED: usize = 30;
/// The most of a description a bot is told.
const MAX_DESCRIPTION_CHARS: usize = 200;
const MAX_NAME_LEN: usize = 64;

/// A skill as a bot is told it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skill {
    pub name: String,
    pub description: String,
}

pub fn dir(home: &Path) -> PathBuf {
    home.join("skills")
}

/// Names that are one plain path component: 1 to 64 of a-z, 0-9, `-` and
/// `_`, starting with a letter or digit.
pub fn valid_name(name: &str) -> bool {
    (1..=MAX_NAME_LEN).contains(&name.len())
        && name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
}

fn allows(allowed: Option<&[String]>, name: &str) -> bool {
    allowed.is_none_or(|allowed| allowed.iter().any(|a| a == name))
}

/// The skills a bot that may use `allowed` (every one when `None`) has,
/// by name. One that cannot be read is left out and reported in the log.
pub fn list(home: &Path, allowed: Option<&[String]>) -> Vec<Skill> {
    let entries = match fs::read_dir(dir(home)) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Vec::new(),
        Err(e) => {
            eprintln!("mphd: cannot read {}: {e}", dir(home).display());
            return Vec::new();
        }
    };
    let mut skills: Vec<Skill> = entries
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| valid_name(name) && allows(allowed, name))
        .filter_map(|name| match load(home, &name) {
            Ok((skill, _)) => Some(skill),
            Err(e) => {
                eprintln!("mphd: skill `{name}`: {e:#}");
                None
            }
        })
        .collect();
    skills.sort_by(|a, b| a.name.cmp(&b.name));
    skills
}

/// The procedure of the skill `name`, for a bot that may use `allowed`.
pub fn read(home: &Path, name: &str, allowed: Option<&[String]>) -> Result<String> {
    if !valid_name(name) || !allows(allowed, name) {
        bail!("there is no skill `{name}`");
    }
    let (_, body) = load(home, name)?;
    Ok(body)
}

/// Reads and parses `<home>/skills/<name>/SKILL.md`, which must not lead
/// out of the skills directory.
fn load(home: &Path, name: &str) -> Result<(Skill, String)> {
    let missing = || format!("there is no skill `{name}`");
    let root = dir(home).canonicalize().with_context(missing)?;
    let real = root
        .join(name)
        .join("SKILL.md")
        .canonicalize()
        .with_context(missing)?;
    if !real.starts_with(&root) {
        bail!("the skill `{name}` leads out of the skills directory");
    }
    let file = store::open_regular(&real)?.with_context(missing)?;
    let mut text = String::new();
    file.take(MAX_SKILL_BYTES as u64 + 1)
        .read_to_string(&mut text)
        .context("SKILL.md is not text")?;
    if text.len() > MAX_SKILL_BYTES {
        bail!("SKILL.md holds more than {} KiB", MAX_SKILL_BYTES / 1024);
    }
    let (skill, body) = parse(&text)?;
    if skill.name != name {
        bail!(
            "SKILL.md names itself `{}`, not its directory's name",
            skill.name
        );
    }
    Ok((skill, body.to_owned()))
}

/// Splits a `SKILL.md` into its frontmatter's `name` and `description` and
/// the procedure after it. The frontmatter is the YAML subset skills use:
/// `key: value` lines, values optionally quoted, a value continued on
/// indented lines (as after `>` or `|`). Other keys are ignored.
fn parse(text: &str) -> Result<(Skill, &str)> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = text.split_inclusive('\n');
    if lines.next().map(str::trim_end) != Some("---") {
        bail!("SKILL.md does not start with `---` frontmatter");
    }
    let mut offset = text.len() - lines.clone().map(str::len).sum::<usize>();
    let mut fields: Vec<(&str, String)> = Vec::new();
    let mut closed = false;
    for line in lines {
        offset += line.len();
        let line = line.trim_end();
        if line == "---" {
            closed = true;
            break;
        }
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        if line.starts_with([' ', '\t']) {
            if let Some((_, value)) = fields.last_mut() {
                value.push(' ');
                value.push_str(line.trim());
            }
            continue;
        }
        let Some((key, value)) = line.split_once(':') else {
            bail!("the frontmatter line `{line}` is not `key: value`");
        };
        let value = match value.trim() {
            ">" | ">-" | "|" | "|-" => "",
            value => value,
        };
        fields.push((key.trim(), value.to_owned()));
    }
    if !closed {
        bail!("SKILL.md's frontmatter does not end with `---`");
    }
    let field = |key: &str| {
        fields
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, value)| unquote(value.trim()))
            .filter(|value| !value.is_empty())
            .with_context(|| format!("SKILL.md has no `{key}`"))
    };
    let name = field("name")?;
    let description: String = field("description")?
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_DESCRIPTION_CHARS)
        .collect();
    Ok((Skill { name, description }, text[offset..].trim()))
}

fn unquote(value: &str) -> String {
    for quote in ['"', '\''] {
        if let Some(inner) = value
            .strip_prefix(quote)
            .and_then(|v| v.strip_suffix(quote))
        {
            return inner.to_owned();
        }
    }
    value.to_owned()
}

/// What a bot that may use `allowed` is told about its skills; empty when
/// it has none. It reads one as the file under the skills directory when
/// `files` (a harness without the hub's tools), else with `skill_read`.
pub fn told(home: &Path, allowed: Option<&[String]>, files: bool) -> String {
    let skills = list(home, allowed);
    if skills.is_empty() {
        return String::new();
    }
    let how = match files {
        true => format!(
            "read `{}/<name>/SKILL.md`",
            dir(home).display().to_string().trim_end_matches('/')
        ),
        false => "read it with the `skill_read` tool".to_owned(),
    };
    let mut text = format!(
        "\n## Skills\n\n\
         Skills are procedures the user keeps for their bots. When a task \
         matches one, {how} first and follow it.\n\n"
    );
    for skill in skills.iter().take(MAX_LISTED) {
        text.push_str(&format!("- `{}`: {}\n", skill.name, skill.description));
    }
    if skills.len() > MAX_LISTED {
        text.push_str(&format!(
            "- and {} more, not listed here.\n",
            skills.len() - MAX_LISTED
        ));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Home(PathBuf);

    impl Home {
        fn new(test: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("mphantd-skills-{test}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(dir(&path)).unwrap();
            Self(path)
        }

        fn skill(&self, name: &str, text: &str) {
            let skill = dir(&self.0).join(name);
            fs::create_dir_all(&skill).unwrap();
            fs::write(skill.join("SKILL.md"), text).unwrap();
        }

        fn plain(&self, name: &str, description: &str) {
            self.skill(
                name,
                &format!("---\nname: {name}\ndescription: {description}\n---\nDo {name}.\n"),
            );
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn frontmatter_gives_the_name_and_description_and_the_rest_is_the_procedure() {
        let text = "---\r\nname: report\r\n# a comment\r\nlicense: MIT\r\n\
                    description: \"Write the Friday report.\"\r\n---\r\n\r\n# Steps\r\n1. Look.\r\n";
        let (skill, body) = parse(text).unwrap();
        assert_eq!(skill.name, "report");
        assert_eq!(skill.description, "Write the Friday report.");
        assert_eq!(body, "# Steps\r\n1. Look.");

        let folded = "\u{feff}---\nname: 'mail'\ndescription: >\n  Sort the inbox\n  every morning.\n---\nBody";
        let (skill, body) = parse(folded).unwrap();
        assert_eq!(skill.name, "mail");
        assert_eq!(skill.description, "Sort the inbox every morning.");
        assert_eq!(body, "Body");

        let long = format!("---\nname: a\ndescription: {}\n---\n", "x ".repeat(300));
        assert_eq!(
            parse(&long).unwrap().0.description.chars().count(),
            MAX_DESCRIPTION_CHARS
        );
        for bad in [
            "name: a\ndescription: b\n",
            "---\nname: a\ndescription: b\n",
            "---\nname: a\n---\nbody",
            "---\ndescription: b\n---\n",
            "---\nname: a\ndescription: \"\"\n---\n",
            "---\nname a\ndescription: b\n---\n",
        ] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn listing_is_sorted_skips_broken_skills_and_keeps_to_the_allow_list() {
        let home = Home::new("list");
        assert!(list(&home.0.join("nowhere"), None).is_empty());
        home.plain("report", "Write the report.");
        home.plain("mail", "Sort mail.");
        home.skill("broken", "no frontmatter");
        home.skill("other", "---\nname: report\ndescription: x\n---\n");
        home.plain("Upper", "Not a skill name.");
        fs::create_dir_all(dir(&home.0).join("empty")).unwrap();
        fs::write(dir(&home.0).join("loose.md"), "x").unwrap();
        let names = |allowed: Option<&[String]>| -> Vec<String> {
            list(&home.0, allowed).into_iter().map(|s| s.name).collect()
        };
        assert_eq!(names(None), ["mail", "report"]);
        assert_eq!(
            list(&home.0, None)[0],
            Skill {
                name: "mail".into(),
                description: "Sort mail.".into()
            }
        );
        let only = ["report".to_owned(), "gone".to_owned()];
        assert_eq!(names(Some(&only)), ["report"]);
        assert!(names(Some(&[])).is_empty());
    }

    #[test]
    fn reading_gives_the_procedure_of_an_allowed_skill_only() {
        let home = Home::new("read");
        home.plain("report", "Write the report.");
        assert_eq!(read(&home.0, "report", None).unwrap(), "Do report.");
        let only = ["report".to_owned()];
        assert_eq!(read(&home.0, "report", Some(&only)).unwrap(), "Do report.");
        home.plain("mail", "Sort mail.");
        let refused = read(&home.0, "mail", Some(&only)).unwrap_err();
        assert_eq!(refused.to_string(), "there is no skill `mail`");
        assert!(read(&home.0, "nothing", None).is_err());
    }

    #[test]
    fn names_paths_links_and_sizes_cannot_escape_or_overflow() {
        for good in ["a", "weekly-report", "x_2", "9lives", &"a".repeat(64)] {
            assert!(valid_name(good), "{good}");
        }
        for bad in [
            "",
            ".",
            "..",
            "../x",
            "a/b",
            "a\\b",
            "-a",
            "_a",
            "A",
            "a.b",
            "a b",
            "é",
            &"a".repeat(65),
        ] {
            assert!(!valid_name(bad), "{bad}");
        }

        let home = Home::new("safety");
        let outside = home.0.join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::write(
            outside.join("SKILL.md"),
            "---\nname: away\ndescription: Escapes.\n---\nSecret.\n",
        )
        .unwrap();
        // A skill directory, or its SKILL.md, linked out of the skills
        // directory is refused.
        std::os::unix::fs::symlink(&outside, dir(&home.0).join("away")).unwrap();
        let file = dir(&home.0).join("file");
        fs::create_dir_all(&file).unwrap();
        std::os::unix::fs::symlink(outside.join("SKILL.md"), file.join("SKILL.md")).unwrap();
        for name in ["away", "file"] {
            let refused = read(&home.0, name, None).unwrap_err();
            assert!(
                refused.to_string().contains("leads out"),
                "{name}: {refused}"
            );
        }
        assert!(list(&home.0, None).is_empty());
        assert!(read(&home.0, "../outside", None).is_err());

        // Linked within the skills directory is fine.
        home.plain("real", "Real.");
        std::os::unix::fs::symlink(dir(&home.0).join("real"), dir(&home.0).join("alias")).unwrap();
        assert!(read(&home.0, "real", None).is_ok());

        let big = format!(
            "---\nname: big\ndescription: Big.\n---\n{}",
            "x".repeat(MAX_SKILL_BYTES)
        );
        home.skill("big", &big);
        assert!(
            read(&home.0, "big", None)
                .unwrap_err()
                .to_string()
                .contains("more than")
        );
    }

    #[test]
    fn a_bot_is_told_names_and_descriptions_only_up_to_a_limit() {
        let home = Home::new("told");
        assert_eq!(told(&home.0, None, false), "");
        for i in 0..MAX_LISTED + 2 {
            home.plain(&format!("s{i:02}"), "Does a thing.");
        }
        let text = told(&home.0, None, false);
        assert!(text.contains("## Skills") && text.contains("`skill_read`"));
        assert!(text.contains("- `s00`: Does a thing.\n"));
        assert!(!text.contains("Do s00."), "the procedure is not told");
        assert!(!text.contains(&format!("`s{:02}`", MAX_LISTED)));
        assert!(text.contains("and 2 more"));
        let only = ["s01".to_owned()];
        let text = told(&home.0, Some(&only), true);
        assert!(text.contains("`s01`") && !text.contains("`s00`"));
        assert!(text.contains("/skills/<name>/SKILL.md") && !text.contains("skill_read"));
    }
}
