//! `docs/keys.md` says what the tables say.

use std::collections::{BTreeMap, BTreeSet};

use super::*;
use crate::command::{ALL, MAC, MORE, OLD, STANDARD, Table, find, standard_title};
use crate::key::{self, Signs, symbols};

const PAGE: &str = include_str!("../../../../../docs/keys.md");

/// What stands in backticks in a cell of a table.
fn quoted(cell: &str) -> Vec<String> {
    let cell = cell.replace("`` ` ``", "`<backtick>`").replace("\\|", "|");
    let all = cell.split('`').skip(1).step_by(2);
    all.map(|one| one.replace("<backtick>", "`")).collect()
}

/// The cells of the page's rows, each with the last `##` over it.
fn rows() -> impl Iterator<Item = (&'static str, Vec<&'static str>)> {
    let mut chapter = "";
    PAGE.lines().filter_map(move |line| {
        if let Some(title) = line.strip_prefix("## ") {
            chapter = title;
        }
        let cells = line.strip_prefix("| ")?.split(" | ").collect();
        Some((chapter, cells))
    })
}

/// The tables whose second column has commands.
fn table_of(chapter: &str) -> Option<Table> {
    Some(match chapter {
        "Normal mode" => Table::Normal,
        "Insert mode" => Table::Insert,
        "Visual mode" => Table::Visual,
        "In every terminal" => Table::Terminal,
        "Texts and conversations" => Table::Text,
        "The sidebar and the overview" => Table::List,
        "Lists with a field" => Table::Picker,
        "When something is asked" => Table::Card,
        _ => return None,
    })
}

#[test]
fn the_page_has_every_command_with_its_keys_and_no_other() {
    let mut keys: BTreeMap<(&str, &str), BTreeSet<&str>> = BTreeMap::new();
    for spec in ALL {
        let own = keys.entry((spec.table().name(), spec.name)).or_default();
        own.extend(spec.keys);
    }
    for (table, more) in MORE {
        for (key, command) in *more {
            keys.entry((table.name(), command)).or_default().insert(key);
        }
    }
    let on_a_mac: BTreeMap<&str, &str> = MAC.iter().copied().collect();
    let mut seen = BTreeSet::new();
    let mut seen_on_a_mac = BTreeSet::new();
    for (chapter, cells) in rows() {
        let Some(table) = table_of(chapter) else {
            continue;
        };
        let mut family = String::new();
        let commands = quoted(cells.get(1).copied().unwrap_or_default());
        let commands: Vec<&str> = commands
            .iter()
            .map(|name| {
                let name = match name.strip_prefix('.') {
                    Some(name) => format!("{family}.{name}"),
                    None => name.clone(),
                };
                family = name.split('.').next().unwrap_or_default().into();
                find(&name).unwrap_or_else(|| panic!("no {name}")).name
            })
            .collect();
        let written = quoted(cells[0]);
        if written.iter().any(|key| on_a_mac.contains_key(&**key)) {
            for key in written {
                assert!(commands.contains(&on_a_mac[&*key]), "{key} on a Mac");
                seen_on_a_mac.insert(key);
            }
            continue;
        }
        let none = BTreeSet::new();
        let of = |name: &&'static str| keys.get(&(table.name(), *name)).unwrap_or(&none);
        let expected: BTreeSet<&str> = commands.iter().flat_map(of).copied().collect();
        let written: BTreeSet<&str> = written.iter().map(String::as_str).collect();
        assert_eq!(written, expected, "{commands:?} under “{chapter}”");
        seen.extend(commands.into_iter().map(|name| (table.name(), name)));
    }
    // One without a key stands wherever it fits.
    let named: BTreeSet<&str> = seen.iter().map(|(_, name)| *name).collect();
    let is_there = |of: &(&str, &str), keys: &BTreeSet<&str>| {
        seen.contains(of) || keys.is_empty() && named.contains(of.1)
    };
    let left = keys.iter().filter(|(of, keys)| !is_there(of, keys));
    let left: Vec<_> = left.map(|(of, _)| of).collect();
    assert!(left.is_empty(), "not on the page: {left:?}");
    assert_eq!(seen_on_a_mac.len(), MAC.len());
}

/// The rows of one table of the standard keyboard, as the page has them.
fn standard_rows(table: &[(&str, &str, &str)]) -> String {
    let shown = |keys: &str, mac| {
        let signs = Signs { mac, words: true };
        let keys = keys.split_whitespace();
        let keys = keys.map(|keys| symbols(&key::parse(keys).unwrap(), signs));
        let keys: Vec<_> = keys.map(|keys| format!("`{keys}`")).collect();
        keys.join(" ")
    };
    let mut rows = String::new();
    for (command, mac, elsewhere) in table {
        let (family, name) = command.split_once('.').unwrap();
        // Nine numbers are one row.
        let numbers = match name.parse::<u8>() {
            Ok(1) => format!(" … `{family}.9`"),
            Ok(_) => continue,
            Err(_) => String::new(),
        };
        let to = |keys: String| match numbers.is_empty() {
            true => keys,
            false => format!("{keys} … {}", keys.replace('1', "9")),
        };
        let title = standard_title(command, false).unwrap();
        rows += &format!(
            "| {title} | {} | {} | `{command}`{numbers} |\n",
            to(shown(mac, true)),
            to(shown(elsewhere, false)),
        );
    }
    rows
}

#[test]
fn the_page_has_the_standard_keyboard() {
    for (table, commands) in STANDARD {
        let rows = standard_rows(commands);
        assert!(PAGE.contains(&rows), "{}:\n{rows}", table.name());
    }
}

#[test]
fn the_page_has_the_names_of_the_line_and_the_keys_of_before() {
    let line = rows().filter(|(chapter, _)| *chapter == "The command line");
    let written: BTreeSet<String> = line.flat_map(|(_, cells)| quoted(cells[0])).collect();
    let names = crate::desk::line::names().map(|name| format!(":{name}"));
    assert_eq!(written, names.collect::<BTreeSet<_>>());

    let table = PAGE.split("### Keys of before").nth(1).unwrap();
    let table = table.split("\n### ").next().unwrap();
    let moved: Vec<_> = table
        .lines()
        .filter(|line| line.starts_with("| `"))
        .collect();
    assert_eq!(moved.len(), OLD.len());
    for (line, (old, command)) in moved.into_iter().zip(OLD) {
        let written = quoted(line);
        assert_eq!(written[0], *old);
        let keys = find(command).unwrap().keys;
        assert!(keys.contains(&&*written[1]), "{line}");
    }
}

#[test]
fn the_file_on_the_page_can_be_read() {
    let file = PAGE.split("```toml\n").nth(1).unwrap();
    let file = file.split("```").next().unwrap();
    let mut app = App::new();
    assert_eq!(app.desk.configure(file), Vec::<String>::new());
}
