//! The lists of keys: all there are by mode, those of one place, and the
//! user's own.

use unicode_width::UnicodeWidthStr;

use super::read::{painted, wrapped};
use super::run::Where;
use super::{Content, Desk};
use crate::command::{self, Does, Table};
use crate::key::{Key, symbols, written};
use crate::keymap::{Bind, Origin, Scope, title};
use crate::trouble;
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
    Registers,
    Marks,
    /// The places of the window it was asked for in.
    Jumps(Vec<(String, String)>),
    /// The lines of before, the last one last.
    History,
    /// What the machines and the system said when something went wrong.
    Messages,
}

impl Listing {
    /// What its window is called.
    pub fn title(&self, japanese: bool) -> &'static str {
        let (english, title) = match self {
            Self::All | Self::Here(_) => ("Keys", "キーの一覧"),
            Self::Maps(_) => ("Maps", "マップ"),
            Self::Commands => ("Your own commands", "自分のコマンド"),
            Self::Registers => ("Registers", "レジスタ"),
            Self::Marks => ("Marks", "印"),
            Self::Jumps(_) => ("Jumps", "表示した場所"),
            Self::History => ("Lines of before", "以前に実行したコマンド"),
            Self::Messages => ("Messages", "メッセージ"),
        };
        if japanese { title } else { english }
    }
}

/// Commands that stand in one line of the page of a place, and what they do
/// together.
#[rustfmt::skip]
const TOGETHER: &[(&str, &str, &str)] = &[
    ("edit.left edit.down edit.up edit.right", "Move; past the text what you sent before", "移動（端を越えると前に送ったもの）"),
    ("edit.word edit.word_back edit.word_end edit.big_word edit.big_word_back edit.big_word_end", "Word by word", "単語ごとに移動"),
    ("edit.line_start edit.line_text edit.line_end edit.top edit.bottom edit.next_paragraph edit.previous_paragraph", "In the line, to the ends, by paragraphs", "行内・先頭と末尾・段落ごとに移動"),
    ("edit.find edit.find_back edit.till edit.till_back edit.find_again edit.find_reverse", "To a letter of the line, and again", "行内の文字へ・もう一度"),
    ("edit.delete edit.change edit.copy", "Delete, change, copy, with a motion", "移動と組み合わせて削除・変更・コピー"),
    ("edit.delete_end edit.change_end edit.copy_line", "The same to the end of the line; copy the line", "行末まで削除・変更、行をコピー"),
    ("edit.delete_char edit.delete_before edit.substitute edit.substitute_line edit.replace edit.case edit.join", "Delete, change or join characters and lines", "文字や行を削除・変更・つなげる"),
    ("edit.put edit.put_before", "Put what was taken", "貼り付け"),
    ("edit.undo edit.redo edit.again", "Undo, redo, again", "元に戻す・やり直す・繰り返す"),
    ("edit.select edit.select_lines", "Select", "選択"),
    ("edit.insert edit.append edit.insert_line edit.append_line edit.open_below edit.open_above", "Write: here, behind, at the ends of the line, on a new one", "入力（ここ・次・行頭・行末・新しい行）"),
    ("edit.inside edit.around edit.other_end", "Select inside, around; to the other end", "内側・全体を選択、反対の端へ"),
    ("read.left read.down read.up read.right", "Move", "移動"),
    ("read.word read.word_back read.word_end read.line_start read.line_text read.line_end", "Word by word, in the line", "単語ごと・行内で移動"),
    ("read.top read.bottom read.half_down read.half_up read.page_down read.page_up", "To the ends, by half a page, by pages", "先頭・末尾へ、半ページ・1ページずつ"),
    ("read.next_paragraph read.previous_paragraph read.next_message read.previous_message read.next_change read.previous_change", "By paragraphs or what you said, by messages or files, by changes", "段落・自分の発言、メッセージ・ファイル、変更ごとに移動"),
    ("read.search read.search_back read.next_match read.previous_match read.search_word", "Search", "検索"),
    ("read.select read.select_lines", "Select", "選択"),
    ("read.copy read.copy_line read.copy_code read.copy_all", "Copy: with a motion, the line or message, its code, all", "コピー（移動と組み合わせて・行やメッセージ・コード・全体）"),
    ("read.toggle_fold read.unfold read.fold read.unfold_all read.fold_all", "Fold and unfold", "折りたたむ・開く"),
    ("read.open_right read.open_below read.open_tab", "Open to the right, below, in a tab", "右・下・新しいタブに開く"),
    ("group.1 group.2 group.3 group.4 group.5 group.next", "Only one group of the overview", "一覧の1グループだけを表示"),
    ("card.1 card.2 card.3 card.4 card.5 card.6 card.7 card.8 card.9", "Give that answer", "その番号で回答"),
    ("card.next card.previous", "Choose an answer", "回答を選ぶ"),
    ("card.yes card.no card.both card.own", "To what concerns your devices: yes, no, both ways, it is mine", "デバイスについての質問：はい・いいえ・双方向・自分のもの"),
    ("window.left window.down window.up window.right", "To the window on that side", "その方向のウィンドウへ"),
    ("window.narrower window.wider window.taller window.shorter", "Resize the window", "ウィンドウの大きさを変える"),
    ("tab.previous tab.next", "Tabs", "タブを切り替え"),
    ("session.next session.previous", "The sessions beside this one", "前後のセッション"),
    ("waiting.next waiting.previous", "The sessions that wait", "待っているセッション"),
    ("jump.back jump.forward", "Back to where you were, and forward", "前の場所に戻る・進む"),
    ("mark.set mark.go", "Mark a place, go to a mark", "印を付ける・印へ"),
];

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
            self.text_came(window, help);
            if let Some(pane) = self.panes.get_mut(&window) {
                pane.cells = Some(cells);
            }
        }
    }

    fn help(&self, window: WindowId, cells: usize) -> Text {
        let listing = &self.panes[&window].listing;
        let parts = match listing {
            Listing::All | Listing::Here(_) if !self.is_vim() => self.standard_keys(),
            Listing::All => self.all_keys(),
            Listing::Here(scope) => self.keys_in(*scope),
            Listing::Maps(tables) => self.maps_of(tables),
            Listing::Commands => self.listed_commands(),
            Listing::Registers => self.told(
                self.tr(
                    "Taken, run and looked for last",
                    "最後にコピー・実行・検索したもの",
                ),
                self.tr(
                    "What y copies stands here",
                    "y でコピーしたものがここに並びます",
                ),
                self.registers(),
            ),
            Listing::Messages => self.told(
                self.tr(
                    "What the machines said, the last first",
                    "マシンからの応答（新しい順）",
                ),
                self.tr(
                    "What went wrong is told here",
                    "うまくいかなかったことの詳細がここに並びます",
                ),
                (1..)
                    .map(|number: usize| number.to_string())
                    .zip(trouble::said())
                    .collect(),
            ),
            Listing::Marks => self.told(
                self.tr(
                    "Marks: ' and the letter goes there",
                    "印（' と文字でそこへ）",
                ),
                self.tr(
                    "m and a letter marks a place",
                    "m と文字で場所に印を付けます",
                ),
                self.told_marks(),
            ),
            Listing::Jumps(places) => self.told(
                self.tr("Where this window was", "このウィンドウで表示した場所"),
                "",
                places.clone(),
            ),
            Listing::History => {
                let all = self.history.iter().enumerate();
                let all = all.map(|(at, line)| ((at + 1).to_string(), format!(":{line}")));
                let heading = self.tr("Lines of before", "以前に実行したコマンド");
                self.told(heading, heading, all.collect())
            }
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
        if *listing == Listing::All && self.is_vim() {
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
            let keys: Vec<String> = mine.map(|bind| self.told_keys(&bind.keys)).collect();
            (!keys.is_empty()).then(|| Entry {
                keys,
                title: self.told_title(&Does::Command(spec.name)),
                name: spec.name.into(),
            })
        });
        let is_other = |bind: &&Bind| matches!(bind.does, Does::Line(_) | Does::Keys(_));
        let others = binds.clone().filter(is_other).map(|bind| Entry {
            keys: vec![self.told_keys(&bind.keys)],
            title: self.told_title(&bind.does),
            name: String::new(),
        });
        others.chain(commands).collect()
    }

    /// As Vim writes them, or as the keyboard has them.
    fn told_keys(&self, keys: &[Key]) -> String {
        if self.is_vim() {
            written(keys)
        } else {
            symbols(keys, self.signs())
        }
    }

    pub(super) fn told_title(&self, does: &Does) -> String {
        let own = match does {
            Does::Command(command) if !self.is_vim() => {
                command::standard_title(command, self.japanese)
            }
            _ => None,
        };
        own.map_or_else(|| title(does, self.japanese), str::to_owned)
    }

    /// Every place of the standard keyboard, the one where one writes first.
    fn standard_keys(&self) -> Vec<Part> {
        let places = [
            (Table::Insert, "While you write", "入力中"),
            (
                Table::Terminal,
                "Everywhere, in terminals too",
                "どこでも（ターミナルでも）",
            ),
            (Table::Card, "When something is asked", "質問されたとき"),
            (
                Table::Text,
                "In a conversation, a file or changes",
                "会話・ファイル・変更",
            ),
            (Table::List, "Also in the sidebar", "サイドバーでは"),
            (
                Table::Picker,
                "In a list to choose from",
                "一覧から選ぶとき",
            ),
        ];
        let part = |(table, english, japanese)| {
            let mut tables = self.keymap.tables().iter();
            let (_, binds) = tables.find(|(of, _)| *of == table)?;
            Some(Part {
                heading: self.tr(english, japanese).into(),
                is_group: false,
                entries: self.as_in(table, self.entries(binds.iter())),
            })
        };
        places.into_iter().filter_map(part).collect()
    }

    /// In the order of the standard keyboard, the nine numbers on one line.
    fn as_in(&self, table: Table, mut entries: Vec<Entry>) -> Vec<Entry> {
        let tables = command::STANDARD.iter();
        let order = tables.filter(|(of, _)| *of == table);
        let order: Vec<&str> = order
            .flat_map(|(_, commands)| commands.iter().map(|(name, ..)| *name))
            .collect();
        entries.sort_by_key(|entry| order.iter().position(|name| *name == entry.name));
        for (family, english, japanese) in [
            ("tab.", "Tab 1 to 9", "タブ 1〜9"),
            ("card.", "Answer 1 to 9", "回答 1〜9"),
        ] {
            let is_number = |entry: &Entry| {
                let name = entry.name.strip_prefix(family);
                name.is_some_and(|name| name.parse::<u8>().is_ok())
            };
            let numbers = || entries.iter().filter(|entry| is_number(entry));
            let (Some(first), 9, Some(last)) =
                (numbers().next(), numbers().count(), numbers().next_back())
            else {
                continue;
            };
            let one = Entry {
                keys: vec![format!("{} … {}", first.keys[0], last.keys[0])],
                title: self.tr(english, japanese).into(),
                name: String::new(),
            };
            let at = entries.iter().position(is_number).unwrap_or_default();
            entries.retain(|entry| !is_number(entry));
            entries.insert(at, one);
        }
        entries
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
        let names = self.line_names().map(|(name, title, runs)| Entry {
            keys: vec![name],
            title,
            name: runs,
        });
        parts.push(Part {
            heading: self.tr("After :", ":の後").into(),
            is_group: false,
            entries: names.collect(),
        });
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

    /// The keys of one place, its own first, then in one group those that work
    /// everywhere. Those of a kind stand in one line, and what begins with the
    /// leader or `<C-w>` only has what it is about: the panel has the rest.
    fn keys_in(&self, scope: Scope) -> Vec<Part> {
        let leader = self.config.leader;
        let (mut own, mut others): (Vec<&Bind>, Vec<&Bind>) = (Vec::new(), Vec::new());
        for (table, binds) in self.keymap.here(scope) {
            for bind in binds {
                let family = match &bind.does {
                    Does::Command(name) => name.split('.').next().unwrap_or_default(),
                    _ => "",
                };
                let is_edited = matches!(family, "edit" | "insert" | "read");
                let is_own = match table {
                    Table::Normal => scope.is_composer() && is_edited,
                    Table::Terminal => false,
                    _ => true,
                };
                let is_long = bind.keys.len() > 1
                    && (bind.keys[0] == leader || bind.keys[0] == Key::ctrl('w'));
                // The menus of the app have these.
                let is_menus =
                    table == Table::Terminal && !bind.from.is_own() && scope != Scope::Terminal;
                if is_own {
                    own.push(bind);
                } else if !(is_long && !bind.from.is_own() || is_menus) {
                    others.push(bind);
                }
            }
        }
        let place = match scope {
            Scope::Composer | Scope::ComposerVisual => self.tr("In the text field", "入力欄"),
            Scope::Agent => self.tr("Beside the agent", "エージェントの画面"),
            scope => scope.tables()[0].title(self.japanese),
        };
        let mut everywhere = self.together(self.entries(others.into_iter()));
        for (key, name) in [(leader, "<leader>"), (Key::ctrl('w'), "")] {
            let hints = self
                .keymap
                .hints(scope, &[key], self.japanese, self.signs());
            if name.is_empty() {
                let title = command::family("window", self.japanese);
                everywhere.extend((!hints.is_empty()).then(|| Entry {
                    keys: vec![written(&[key])],
                    title: format!("{title} …"),
                    name: String::new(),
                }));
                continue;
            }
            everywhere.extend(hints.into_iter().map(|hint| Entry {
                keys: vec![format!("{}{}", written(&[key]), hint.keys)],
                title: if hint.group {
                    format!("{} …", hint.text)
                } else {
                    hint.text
                },
                name: String::new(),
            }));
        }
        let parts = [
            (place, self.together(self.entries(own.into_iter()))),
            (self.tr("Everywhere", "どこでも"), everywhere),
        ];
        let parts = parts.into_iter().filter(|(_, all)| !all.is_empty());
        parts
            .map(|(heading, entries)| Part {
                heading: heading.into(),
                is_group: false,
                entries,
            })
            .collect()
    }

    /// Commands of a kind in one line, each with its first key.
    fn together(&self, entries: Vec<Entry>) -> Vec<Entry> {
        let kind_of = |entry: &Entry| {
            TOGETHER.iter().position(|(names, ..)| {
                let mut names = names.split(' ');
                names.any(|name| name == entry.name)
            })
        };
        let mut all: Vec<Entry> = Vec::new();
        let mut kinds: Vec<(usize, Vec<Entry>)> = Vec::new();
        for entry in entries {
            match kind_of(&entry) {
                None => all.push(entry),
                Some(kind) => match kinds.iter_mut().find(|(other, _)| *other == kind) {
                    Some((_, same)) => same.push(entry),
                    None => kinds.push((kind, vec![entry])),
                },
            }
        }
        kinds.sort_by_key(|(kind, _)| *kind);
        let lines = kinds.into_iter().map(|(kind, mut same)| {
            if same.len() == 1 {
                return same.remove(0);
            }
            let (_, english, japanese) = TOGETHER[kind];
            let keys = same
                .into_iter()
                .flat_map(|entry| entry.keys.into_iter().take(1));
            Entry {
                keys: keys.collect(),
                title: self.tr(english, japanese).into(),
                name: String::new(),
            }
        });
        all.extend(lines);
        all
    }

    /// What was copied, looked for and run last, as Vim names them.
    fn registers(&self) -> Vec<(String, String)> {
        let taken = self.draft_of(self.pane()).map(|draft| draft.editor.taken());
        let search = self.search.as_ref().map(|search| &*search.query);
        let line = self.history.last().map(String::as_str);
        let all = [("\"\"", taken), ("\":", line), ("\"/", search)];
        let all = all
            .into_iter()
            .filter_map(|(name, text)| Some((name, text?)));
        all.filter(|(_, text)| !text.is_empty())
            .map(|(name, text)| (name.into(), text.replace('\n', "↵")))
            .collect()
    }

    /// A list that is no list of keys, or that it is empty.
    fn told(&self, heading: &str, none: &str, all: Vec<(String, String)>) -> Vec<Part> {
        let heading = if all.is_empty() { none } else { heading };
        let entries = all.into_iter().map(|(key, title)| Entry {
            keys: vec![key],
            title,
            name: String::new(),
        });
        vec![Part {
            heading: heading.into(),
            is_group: false,
            entries: entries.collect(),
        }]
    }

    /// A word is somewhere in the list of all keys.
    pub(super) fn is_in_help(&self, word: &str) -> bool {
        let word = word.to_lowercase();
        let has = |text: &String| text.to_lowercase().contains(&word);
        self.all_keys().iter().any(|part| {
            let mut entries = part.entries.iter();
            has(&part.heading)
                || entries.any(|entry| {
                    has(&entry.title) || has(&entry.name) || entry.keys.iter().any(has)
                })
        })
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
                "Add a command of your own: :com Name line",
                "自分のコマンドを追加: :com 名前 コマンドライン",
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
