//! Changes one setting in the text of the configuration file and leaves the
//! rest of it as the user wrote it: order, comments and spaces.

use std::ops::Range;

use toml_edit::{Document, DocumentMut, Item, Table};

/// Why a setting cannot be written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refused {
    /// The file is no TOML.
    Unreadable,
    /// What should be the section of the setting is something else.
    NoSection,
}

/// A setting's section, empty for none, and its name.
fn split(key: &str) -> (&str, &str) {
    key.split_once('.').unwrap_or(("", key))
}

/// What the file sets, if it sets it.
fn item<'a>(root: &'a Table, key: &str) -> Option<&'a Item> {
    let (section, name) = split(key);
    match section {
        "" => root.get(name),
        section => root.get(section)?.get(name),
    }
}

/// Whether the file sets a key; it is read once for all of them.
pub(crate) fn sets(text: &str) -> impl Fn(&str) -> bool {
    let file = Document::parse(text);
    move |key| {
        let file = file.as_ref();
        file.is_ok_and(|file| item(file.as_table(), key).is_some())
    }
}

/// The line on which something stands in the file, by its names from the outermost
/// on; that of what is around it where it has none.
pub(crate) fn lines_of(text: &str) -> impl Fn(&[String]) -> usize {
    let file = Document::parse(text);
    move |at| {
        let mut found = 0;
        let mut item = file.as_ref().ok().map(Document::as_item);
        for name in at {
            item = item.and_then(|item| item.get(name.as_str()));
            if let Some(span) = item.and_then(Item::span) {
                found = span.start;
            }
        }
        text[..found].matches('\n').count() + 1
    }
}

fn is_set(text: &str, key: &str) -> bool {
    sets(text)(key)
}

/// Sets `key` (`appearance.theme`) to a value as TOML writes it: in place
/// where the file sets it, else where it stands commented out, else at the
/// end of its section.
pub(crate) fn set(text: &str, key: &str, value: &str) -> Result<String, Refused> {
    let file = Document::parse(text).map_err(|_| Refused::Unreadable)?;
    if let Some(span) = item(file.as_table(), key).and_then(Item::span)
        && item(file.as_table(), key).is_some_and(Item::is_value)
    {
        return Ok(replaced(text, span, value));
    }
    let (section, name) = split(key);
    let lines = lines(text, file.as_table());
    for commented in lines.iter().filter_map(|line| line.commented(text, key)) {
        let now = commented.uncommented(text, value);
        if is_set(&now, key) {
            return Ok(now);
        }
    }
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let own = |line: &&Line| !line.is_aside && line.section == section;
    let now = if let Some(last) = lines.iter().rfind(own) {
        let gap = if text[..last.end].ends_with('\n') {
            ""
        } else {
            eol
        };
        let line = format!("{gap}{name} = {value}{eol}");
        replaced(text, last.end..last.end, &line)
    } else if section.is_empty() {
        // Before the first section, but after what the file says of itself.
        let end = lines
            .iter()
            .take_while(|line| text[line.start..].starts_with('#'))
            .last()
            .filter(|last| {
                let rest = &text[last.end..];
                rest.is_empty() || rest.starts_with(['\n', '\r'])
            })
            .map_or(0, |last| last.end);
        let gap = match end {
            0 => "",
            _ if text[..end].ends_with('\n') => eol,
            _ => &format!("{eol}{eol}"),
        };
        let after = if end == 0 && !text.trim().is_empty() {
            eol
        } else {
            ""
        };
        replaced(
            text,
            end..end,
            &format!("{gap}{name} = {value}{eol}{after}"),
        )
    } else {
        let gap = match text {
            "" => "",
            text if text.ends_with('\n') => eol,
            _ => &format!("{eol}{eol}"),
        };
        format!("{text}{gap}[{section}]{eol}{name} = {value}{eol}")
    };
    if is_set(&now, key) {
        return Ok(now);
    }
    // `appearance = { … }`, or `appearance.theme = …` without a section.
    let mut file: DocumentMut = text.parse().map_err(|_| Refused::Unreadable)?;
    let table = file
        .get_mut(section)
        .and_then(Item::as_table_like_mut)
        .ok_or(Refused::NoSection)?;
    let value = value.parse().map_err(|_| Refused::Unreadable)?;
    table.insert(name, Item::Value(value));
    Ok(file.to_string())
}

/// Takes `key` out of the file: its line becomes a comment that shows
/// `value`, as the template has it, or goes when there is such a comment
/// already.
pub(crate) fn reset(text: &str, key: &str, value: &str) -> Result<String, Refused> {
    let file = Document::parse(text).map_err(|_| Refused::Unreadable)?;
    let root = file.as_table();
    let Some(set) = item(root, key) else {
        return Ok(text.into());
    };
    let (section, name) = split(key);
    let is_inline = root.get(section).is_some_and(Item::is_inline_table);
    let Some(span) = set.span().filter(|_| set.is_value() && !is_inline) else {
        let mut file: DocumentMut = text.parse().map_err(|_| Refused::Unreadable)?;
        let table = match section {
            "" => Some(file.as_table_mut() as &mut dyn toml_edit::TableLike),
            section => file.get_mut(section).and_then(Item::as_table_like_mut),
        };
        table.ok_or(Refused::NoSection)?.remove(name);
        return Ok(file.to_string());
    };
    let start = text[..span.start].rfind('\n').map_or(0, |at| at + 1);
    let is_told = lines(text, root)
        .iter()
        .any(|line| line.commented(text, key).is_some());
    if is_told {
        let end = text[span.end..]
            .find('\n')
            .map_or(text.len(), |at| span.end + at + 1);
        return Ok(replaced(text, start..end, ""));
    }
    let indent = text[start..].len() - text[start..].trim_start().len();
    let now = replaced(text, span, value);
    Ok(replaced(&now, start + indent..start + indent, "# "))
}

/// The value of `key` in the template, where it stands commented out.
pub(crate) fn told<'a>(template: &'a str, key: &str) -> Option<&'a str> {
    let file = Document::parse(template).ok()?;
    let lines = lines(template, file.as_table());
    let told = lines
        .iter()
        .find_map(|line| line.commented(template, key))?;
    Some(&template[told.value])
}

fn replaced(text: &str, range: Range<usize>, with: &str) -> String {
    [&text[..range.start], with, &text[range.end..]].concat()
}

struct Line {
    start: usize,
    /// After its line end.
    end: usize,
    /// The section it is in, or whose head it is.
    section: String,
    /// The section a setting commented out in it would be in, none after a
    /// head that is commented out itself.
    told: bool,
    /// Empty or a comment.
    is_aside: bool,
}

/// A setting that stands commented out.
struct Commented {
    /// Its `#`, to the setting itself.
    mark: Range<usize>,
    value: Range<usize>,
}

impl Commented {
    fn uncommented(&self, text: &str, value: &str) -> String {
        let now = replaced(text, self.value.clone(), value);
        replaced(&now, self.mark.clone(), "")
    }
}

impl Line {
    fn commented(&self, text: &str, key: &str) -> Option<Commented> {
        let line = &text[self.start..self.end];
        let mark = line.trim_start().strip_prefix('#')?;
        let body = mark.trim_start_matches('#').trim_start();
        if !self.told || !self.is_aside {
            return None;
        }
        let (section, name) = split(key);
        let name = if self.section == section {
            name
        } else if self.section.is_empty() {
            key
        } else {
            return None;
        };
        // Most comments are sentences.
        if !body.starts_with(name.split('.').next()?) {
            return None;
        }
        let setting = Document::parse(body).ok()?;
        let value = item(setting.as_table(), name)?.span()?;
        let from = self.end - body.len();
        let hash = self.start + (line.len() - line.trim_start().len());
        Some(Commented {
            mark: hash..from,
            value: from + value.start..from + value.end,
        })
    }
}

fn lines(text: &str, root: &Table) -> Vec<Line> {
    let mut long = Vec::new();
    long_values(text, root, &mut long);
    let mut section = String::new();
    let mut told = true;
    let mut start = 0;
    text.split_inclusive('\n')
        .map(|line| {
            let at = start;
            start += line.len();
            let is_inside = long.iter().any(|value| value.start < at && at < value.end);
            let plain = line.trim();
            if !is_inside {
                if let Some(head) = head(plain) {
                    section = head;
                    told = true;
                } else if plain.starts_with('#')
                    && head(plain.trim_start_matches(['#', ' '])).is_some()
                {
                    told = false;
                }
            }
            Line {
                start: at,
                end: start,
                section: section.clone(),
                told,
                is_aside: !is_inside && (plain.is_empty() || plain.starts_with('#')),
            }
        })
        .collect()
}

/// The name in a line such as `[keys.normal]`.
fn head(line: &str) -> Option<String> {
    if !line.starts_with('[') {
        return None;
    }
    let file = Document::parse(line).ok()?;
    let (name, mut item) = file.as_table().iter().next()?;
    let mut name = name.to_string();
    while let Some((below, next)) = item.as_table().and_then(|table| table.iter().next()) {
        name = format!("{name}.{below}");
        item = next;
    }
    Some(name)
}

/// Values of several lines: what is in them is neither a comment nor a head.
fn long_values(text: &str, table: &Table, found: &mut Vec<Range<usize>>) {
    for (_, item) in table {
        match item {
            Item::Table(table) => long_values(text, table, found),
            Item::ArrayOfTables(tables) => {
                for table in tables {
                    long_values(text, table, found);
                }
            }
            item => found.extend(item.span().filter(|span| text[span.clone()].contains('\n'))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "\
# My settings.

leader = \"space\"

[keys.normal]
\"<leader>x\" = \"\"   # theme = \"light\"

[appearance]   # how it looks
  # theme = \"system\"  # follows macOS
# The theme = \"dark\" is what I like.
colors   =   \"miniphant\"   # for now

[sound]
note = \"\"\"
[appearance]
# theme = \"light\"
\"\"\"
";

    #[track_caller]
    fn sets(text: &str, key: &str, value: &str, from: &str, to: &str) {
        assert_eq!(text.matches(from).count(), 1, "{from}");
        assert_eq!(set(text, key, value).unwrap(), text.replace(from, to));
    }

    #[test]
    fn only_the_setting_changes() {
        sets(FILE, "leader", "\"x\"", "\"space\"", "\"x\"");
        sets(
            FILE,
            "appearance.colors",
            "\"Nord\"",
            "\"miniphant\"",
            "\"Nord\"",
        );
        // Not the one in another section, in a sentence or in a string.
        sets(
            FILE,
            "appearance.theme",
            "\"dark\"",
            "  # theme = \"system\"  #",
            "  theme = \"dark\"  #",
        );
        // Where there is no line for it, it comes after the last one.
        sets(
            FILE,
            "appearance.blur",
            "20",
            "# for now\n",
            "# for now\nblur = 20\n",
        );
        sets(
            FILE,
            "hint_ms",
            "1",
            "leader = \"space\"\n",
            "leader = \"space\"\nhint_ms = 1\n",
        );
        sets(
            FILE,
            "sound.done",
            "\"a\"",
            "light\"\n\"\"\"\n",
            "light\"\n\"\"\"\ndone = \"a\"\n",
        );
    }

    #[test]
    fn a_reset_puts_the_comment_back() {
        let set_ = set(FILE, "appearance.theme", "\"dark\"").unwrap();
        assert_eq!(
            reset(&set_, "appearance.theme", "\"system\"").unwrap(),
            FILE
        );
        assert_eq!(
            reset(FILE, "appearance.colors", "\"terminal\"").unwrap(),
            FILE.replace("colors   =   \"miniphant\"", "# colors   =   \"terminal\"")
        );
        // The user left the comment and wrote a line of his own.
        let both = "[agents]\n# vim = true\nvim = false\nview = \"chat\"\n";
        assert_eq!(
            reset(both, "agents.vim", "true").unwrap(),
            "[agents]\n# vim = true\nview = \"chat\"\n"
        );
        let long = "[agents]\nvim = [\n  1,\n]\n";
        assert_eq!(
            reset(long, "agents.vim", "true").unwrap(),
            "[agents]\n# vim = true\n"
        );
        assert_eq!(reset("a = 1", "agents.vim", "true").unwrap(), "a = 1");
    }

    #[test]
    fn what_is_missing_is_made() {
        for (text, key, now) in [
            ("", "agents.vim", "[agents]\nvim = 1\n"),
            ("", "leader", "leader = 1\n"),
            (
                "[sound]\ndone = \"a\"",
                "agents.vim",
                "[sound]\ndone = \"a\"\n\n[agents]\nvim = 1\n",
            ),
            (
                "[sound]\ndone = \"a\"",
                "sound.waiting",
                "[sound]\ndone = \"a\"\nwaiting = 1\n",
            ),
            (
                "[agents]\n[sound]\n",
                "agents.vim",
                "[agents]\nvim = 1\n[sound]\n",
            ),
            ("[sound]\n", "leader", "leader = 1\n\n[sound]\n"),
            (
                "# Mine.\n\n[sound]\n",
                "leader",
                "# Mine.\n\nleader = 1\n\n[sound]\n",
            ),
            (
                "# Of the sounds.\n[sound]\n",
                "leader",
                "leader = 1\n\n# Of the sounds.\n[sound]\n",
            ),
            // The head is a comment, too.
            (
                "# [agents]\n# vim = true\n",
                "agents.vim",
                "# [agents]\n# vim = true\n\n[agents]\nvim = 1\n",
            ),
            (
                "[agents]\r\nview = \"chat\"\r\n",
                "agents.vim",
                "[agents]\r\nview = \"chat\"\r\nvim = 1\r\n",
            ),
        ] {
            assert_eq!(set(text, key, "1").as_deref(), Ok(now), "{text:?}");
        }
    }

    #[test]
    fn a_section_written_in_another_way_is_kept() {
        let inline = "agents = { view = \"chat\" } # both\n";
        let now = set(inline, "agents.vim", "true").unwrap();
        assert_eq!(now, "agents = { view = \"chat\" , vim = true } # both\n");
        assert!(!is_set(
            &reset(&now, "agents.vim", "true").unwrap(),
            "agents.vim"
        ));

        let dotted = "agents.view = \"chat\"\n# Mine.\nleader = \"x\"\n";
        let now = set(dotted, "agents.vim", "false").unwrap();
        assert!(
            is_set(&now, "agents.vim") && now.contains("# Mine.\n"),
            "{now}"
        );
        assert!(now.contains("agents.vim = false"), "{now}");
        let back = reset(&now, "agents.vim", "true").unwrap();
        assert!(back.contains("# agents.vim = true"), "{back}");
        assert_eq!(set(&back, "agents.vim", "false").unwrap(), now);
    }

    #[test]
    fn what_cannot_be_written_is_refused() {
        assert_eq!(
            set("[agents\n", "agents.vim", "true"),
            Err(Refused::Unreadable)
        );
        assert_eq!(
            set("agents = 3\n", "agents.vim", "true"),
            Err(Refused::NoSection)
        );
    }
}
