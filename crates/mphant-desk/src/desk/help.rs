//! The lists of keys: all there are by mode, those of one place, and the
//! user's own.

use unicode_width::UnicodeWidthStr;

use super::read::{painted, wrapped};
use super::run::Where;
use super::{Content, Desk};
use crate::command::{self, Does, Table};
use crate::key::written;
use crate::keymap::{Bind, Origin, Scope, title};
use crate::{LineKind, Paint, Text, TextLine, View, WindowId};

/// What a list of keys is of.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) enum Listing {
    /// All there are, and the commands without any.
    #[default]
    All,
    /// Those that work in one place.
    Here(Scope),
    /// The maps of these modes, each with where it comes from.
    Maps(Vec<Table>),
    /// The user's own commands.
    Commands,
}

/// What stands right of the keys has at least so many cells.
const LEAST: usize = 16;

/// A line of the list: keys, what they do, and its name.
struct Entry {
    keys: Vec<String>,
    title: String,
    name: String,
}

/// Entries under a heading, or below one under a quieter one.
struct Part {
    heading: String,
    is_group: bool,
    entries: Vec<Entry>,
}

impl Desk {
    /// Shows a list of keys: in the window that has one, or beside this one.
    pub(super) fn list_keys(&mut self, listing: Listing) {
        let help = Content::Text(View::Help);
        let windows = self.layout.windows_of(self.layout.current());
        let open = windows.iter().find(|id| self.panes[*id].content == help);
        let window = match open.copied() {
            Some(window) => {
                self.jump_to(window);
                Some(window)
            }
            None => {
                let place = if self.pane().content == Content::Empty {
                    Where::Here
                } else {
                    Where::Right
                };
                let window = self.window_for(place);
                window.map(|window| self.show(window, help))
            }
        };
        let Some(window) = window else { return };
        if let Some(pane) = self.panes.get_mut(&window)
            && (pane.listing != listing || pane.text.is_none())
        {
            pane.listing = listing;
            pane.text = None;
            pane.cells = None;
        }
        self.fit_help();
    }

    /// The keys that work where the keyboard is.
    pub(super) fn list_keys_here(&mut self) {
        self.list_keys(Listing::Here(self.scope_here()));
    }

    /// Writes [`View::Help`], the overview and the subagents into the windows
    /// that show them.
    pub(super) fn write_help(&mut self) {
        for pane in self.panes.values_mut() {
            pane.cells = None;
        }
        self.fit_help();
        self.fit_overview();
        self.fit_subagents();
    }

    /// Writes it anew where the window has got another width since.
    pub(super) fn fit_help(&mut self) {
        let windows: Vec<_> = self
            .panes
            .iter()
            .filter(|(_, pane)| pane.content == Content::Text(View::Help))
            .map(|(window, pane)| (*window, pane.cells, self.cells(*window)))
            .filter(|(_, written, cells)| *written != Some(*cells))
            .collect();
        for (window, _, cells) in windows {
            let help = self.help(window, cells);
            self.set_text(window, help);
            if let Some(pane) = self.panes.get_mut(&window) {
                pane.cells = Some(cells);
            }
        }
    }

    fn help(&self, window: WindowId, cells: usize) -> Text {
        let listing = &self.panes[&window].listing;
        let parts = match listing {
            Listing::All => self.all_keys(),
            Listing::Here(scope) => self.keys_in(*scope),
            Listing::Maps(tables) => self.maps_of(tables),
            Listing::Commands => self.listed_commands(),
        };
        let mut lines = Vec::new();
        let all: Vec<&Entry> = parts.iter().flat_map(|part| &part.entries).collect();
        let widest = |texts: &mut dyn Iterator<Item = &str>| {
            texts.map(UnicodeWidthStr::width).max().unwrap_or_default()
        };
        // Each column as wide as it has to be, with two cells after it. Where
        // that is too much, a command's keys stand below each other.
        let beside = |keys: &Vec<String>| {
            let all: usize = keys.iter().map(|key| key.width() + 2).sum();
            all.max(2)
        };
        let one = 2 + widest(&mut all.iter().flat_map(|entry| &entry.keys).map(String::as_str));
        let most = all.iter().map(|entry| beside(&entry.keys)).max();
        let titles = 2 + widest(&mut all.iter().map(|entry| &*entry.title));
        let names = widest(&mut all.iter().map(|entry| &*entry.name));
        let mut first = most.unwrap_or(one).max(MODE);
        if first + titles + names > cells {
            // Few commands have more keys than stand beside each other here.
            first = first.min(one.max(WIDE));
        }
        let has_names = first + titles + names <= cells;
        if first + titles > cells {
            first = (cells * 2 / 5).clamp(one, first.max(one));
        }
        let room = cells.saturating_sub(first).max(LEAST);
        if *listing == Listing::All {
            self.write_modes(first, room, &mut lines);
        }
        for part in &parts {
            if !lines.is_empty() {
                lines.push(TextLine::default());
            }
            let paint = if part.is_group {
                Paint::Group
            } else {
                Paint::Heading
            };
            lines.push(painted(&[(&part.heading, 0, Some(paint))]));
            for entry in &part.entries {
                let keys = packed(&entry.keys, first - 2);
                let titled = wrapped(&entry.title, room);
                for at in 0..keys.len().max(titled.len()) {
                    let keys = keys.get(at).map_or("", String::as_str);
                    let title = titled.get(at).copied().unwrap_or_default();
                    let mut columns = vec![(keys, first, Some(Paint::Key)), (title, 0, None)];
                    if has_names && at == 0 {
                        columns[1].1 = titles;
                        columns.push((&entry.name, 0, Some(Paint::Command)));
                    }
                    lines.push(painted(&columns));
                }
            }
        }
        // `]]` goes from one part to the next.
        for line in &mut lines {
            if line.spans.iter().any(|span| span.paint == Paint::Heading) {
                line.kind = LineKind::Heading;
            }
        }
        Text { lines, line: 0 }
    }

    fn write_modes(&self, first: usize, room: usize, lines: &mut Vec<TextLine>) {
        let heading = self.tr("Modes", "モード");
        lines.push(painted(&[(heading, 0, Some(Paint::Heading))]));
        for (mode, paint, english, japanese) in [
            (
                "NORMAL",
                Paint::ModeNormal,
                "The app's keys work: in the composer, a text, the messages, the sidebar and beside an agent's own Normal mode",
                "アプリのキーが使える。入力欄、テキスト、会話、サイドバー、エージェントのノーマルモードで",
            ),
            (
                "INSERT",
                Paint::ModeInsert,
                "What you type is text for an agent or a shell",
                "エージェントやシェルに文字を入力する",
            ),
            (
                "VISUAL",
                Paint::ModeVisual,
                "You select text",
                "文字を選択する",
            ),
            (
                "PROGRAM",
                Paint::ModeProgram,
                "A program in the terminal gets every key but those that work everywhere",
                "どこでも使えるキーを除き、ターミナルのプログラムがすべてのキーを受け取る",
            ),
        ] {
            let mut mode = (mode, first, Some(paint));
            for part in wrapped(self.tr(english, japanese), room) {
                lines.push(painted(&[mode, (part, 0, None)]));
                mode = ("", first, None);
            }
        }
    }

    // ── What is in it ──────────────────────────────────────────────────

    /// Commands with the keys they have among these, in the order of the table,
    /// then what is no command.
    fn entries<'a>(&self, binds: impl Iterator<Item = &'a Bind> + Clone) -> Vec<Entry> {
        let commands = command::ALL.iter().filter_map(|spec| {
            let mine = binds.clone();
            let mine = mine.filter(|bind| bind.does == Does::Command(spec.name));
            let keys: Vec<String> = mine.map(|bind| written(&bind.keys)).collect();
            (!keys.is_empty()).then(|| Entry {
                keys,
                title: spec.title(self.japanese).into(),
                name: spec.name.into(),
            })
        });
        let is_other = |bind: &&Bind| matches!(bind.does, Does::Line(_) | Does::Keys(_));
        let others = binds.clone().filter(is_other).map(|bind| Entry {
            keys: vec![written(&bind.keys)],
            title: title(&bind.does, self.japanese),
            name: String::new(),
        });
        others.chain(commands).collect()
    }

    /// By mode, those of Normal mode by what they are about.
    fn all_keys(&self) -> Vec<Part> {
        let mut parts = Vec::new();
        for (table, binds) in self.keymap.tables() {
            let mut entries = self.entries(binds.iter());
            if *table == Table::Normal {
                let without = command::ALL
                    .iter()
                    .filter(|spec| !spec.is_local() && self.keymap.bound(spec.name).is_empty());
                entries.extend(without.map(|spec| Entry {
                    keys: Vec::new(),
                    title: spec.title(self.japanese).into(),
                    name: spec.name.into(),
                }));
            }
            let heading = table.title(self.japanese).to_string();
            if *table == Table::Normal {
                parts.push(Part {
                    heading,
                    is_group: false,
                    entries: Vec::new(),
                });
                parts.extend(self.by_family(entries));
            } else if !entries.is_empty() {
                parts.push(Part {
                    heading,
                    is_group: false,
                    entries,
                });
            }
        }
        parts
    }

    fn by_family(&self, entries: Vec<Entry>) -> Vec<Part> {
        let mut parts: Vec<Part> = Vec::new();
        for entry in entries {
            let family = entry.name.split('.').next().unwrap_or_default();
            let heading = match family {
                "" => self.tr("yours", "自分のマップ"),
                family => command::family(family, self.japanese),
            };
            match parts.iter_mut().find(|part| part.heading == heading) {
                Some(part) => part.entries.push(entry),
                None => parts.push(Part {
                    heading: heading.into(),
                    is_group: true,
                    entries: vec![entry],
                }),
            }
        }
        parts
    }

    /// The keys of one place, the nearest first.
    fn keys_in(&self, scope: Scope) -> Vec<Part> {
        let mut parts = Vec::new();
        for (table, binds) in self.keymap.here(scope) {
            let entries = self.entries(binds.iter().copied());
            if !entries.is_empty() {
                parts.push(Part {
                    heading: table.title(self.japanese).into(),
                    is_group: false,
                    entries,
                });
            }
        }
        parts
    }

    fn maps_of(&self, tables: &[Table]) -> Vec<Part> {
        let all = self.keymap.tables().iter();
        let all = all.filter(|(table, _)| tables.contains(table));
        all.map(|(table, binds)| {
            let mut entries: Vec<(bool, Entry)> = binds
                .iter()
                .map(|bind| {
                    let does = match &bind.does {
                        Does::Command(_) => title(&bind.does, self.japanese),
                        Does::Nothing => self.tr("nothing", "なし").into(),
                        does => does.written(),
                    };
                    let entry = Entry {
                        keys: vec![written(&bind.keys)],
                        title: does,
                        name: self.origin(bind.from).into(),
                    };
                    (bind.from == Origin::Default, entry)
                })
                .collect();
            entries.sort_by_key(|(is_default, _)| *is_default);
            Part {
                heading: table.title(self.japanese).into(),
                is_group: false,
                entries: entries.into_iter().map(|(_, entry)| entry).collect(),
            }
        })
        .collect()
    }

    fn listed_commands(&self) -> Vec<Part> {
        let entries: Vec<Entry> = self
            .own_commands()
            .map(|(name, line)| Entry {
                keys: vec![format!(":{name}")],
                title: line.into(),
                name: String::new(),
            })
            .collect();
        let heading = if entries.is_empty() {
            self.tr(
                "No commands of your own: :com Name line",
                "自分のコマンドはありません。:com 名前 コマンドライン",
            )
        } else {
            self.tr("Your own commands", "自分のコマンド")
        };
        vec![Part {
            heading: heading.into(),
            is_group: false,
            entries,
        }]
    }
}

/// The names of the modes and the space after them.
const MODE: usize = 9;
/// As much as the keys get before the names of the commands are left out.
const WIDE: usize = 26;

/// Keys beside each other, in lines of at most so many cells.
fn packed(keys: &[String], cells: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for key in keys {
        match lines.last_mut() {
            Some(line) if line.width() + 2 + key.width() <= cells => {
                line.push_str("  ");
                line.push_str(key);
            }
            _ => lines.push(key.clone()),
        }
    }
    lines
}
