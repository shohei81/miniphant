//! Importing from another terminal: the list of what is on this computer, the
//! sheet with a tick for each thing it would bring, and taking it back. What is
//! brought stands in the user's own files, as if he had written it.

use super::Desk;
use crate::command::{Does, Table};
use crate::config::{Cursor, Opacity, OptionAsAlt, TEMPLATE, refused};
use crate::file::{self, Refused};
use crate::import::{Import, Source};
use crate::key::{self, symbols};
use crate::palette;
use crate::picker::{Go, Kind, Row};
use crate::settings::SettingValue;
use crate::themes::{Swatch, ThemeFamily, ThemeFile, written};
use crate::{Effect, ImportOffer, ImportRow, ImportSheet, PickerRow, Response, SessionRef, fuzzy};

/// Something an import brings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Colors,
    Font,
    Opacity,
    Blur,
    Keys,
    Cursor,
    OptionAsAlt,
    LineHeight,
    FontFeatures,
    Scrollback,
}

/// The two languages of a word.
type Words = (&'static str, &'static str);

impl Part {
    /// In the order of the sheet.
    const ALL: [Self; 10] = [
        Self::Colors,
        Self::Font,
        Self::Opacity,
        Self::Blur,
        Self::Keys,
        Self::Cursor,
        Self::LineHeight,
        Self::FontFeatures,
        Self::Scrollback,
        Self::OptionAsAlt,
    ];

    fn id(self) -> &'static str {
        match self {
            Self::Colors => "colors",
            Self::Font => "font",
            Self::Opacity => "opacity",
            Self::Blur => "blur",
            Self::Keys => "keys",
            Self::Cursor => "cursor",
            Self::OptionAsAlt => "option_as_alt",
            Self::LineHeight => "line_height",
            Self::FontFeatures => "font_features",
            Self::Scrollback => "scrollback",
        }
    }

    /// As the settings call it.
    fn title(self) -> Words {
        match self {
            Self::Colors => ("Colours", "配色"),
            Self::Font => ("Font", "フォント"),
            Self::Opacity => ("Opacity", "不透明度"),
            Self::Blur => ("Blur", "背景のぼかし"),
            Self::Keys => ("Keys for windows", "ウィンドウ操作のキー"),
            Self::Cursor => ("Cursor", "カーソル"),
            Self::OptionAsAlt => ("Option as Alt", "OptionキーをAltにする"),
            Self::LineHeight => ("Line height", "行の高さ"),
            Self::FontFeatures => ("Font features", "フォントの機能"),
            Self::Scrollback => ("Lines to scroll back", "さかのぼれる行数"),
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Colors => "palette",
            Self::Font => "type",
            Self::Opacity => "blend",
            Self::Blur => "droplet",
            Self::Keys | Self::OptionAsAlt => "keyboard",
            Self::Cursor => "text-cursor-input",
            Self::LineHeight => "rows-2",
            Self::FontFeatures => "a-large-small",
            Self::Scrollback => "history",
        }
    }
}

/// What the sheet is about.
#[derive(Debug)]
pub(super) struct Importing {
    import: Import,
    /// Not to be brought.
    off: Vec<Part>,
}

/// What was brought last, to be taken back.
#[derive(Debug)]
pub(super) struct Imported {
    source: String,
    before: String,
    after: String,
    /// The theme that was written, and what its file had before.
    theme: Option<(String, Option<ThemeFile>)>,
    /// What had ended last then: what ended since is undone first.
    ended: Option<SessionRef>,
}

/// What an import comes to in the user's files.
struct Brought {
    text: String,
    /// It says something else than before.
    is_new: bool,
    theme: Option<ThemeFamily>,
}

const COLORS: &str = "appearance.colors";

/// How a theme's file begins that an import wrote, which another one may write
/// again.
const NOTE: &str = "Imported from ";

impl Desk {
    // ── What there is ──────────────────────────────────────────────────

    pub(super) fn pick_import(&mut self, out: &mut Vec<Effect>) {
        // What is set there may have changed since the last time.
        self.imports = None;
        self.open_picker(Kind::Import, out);
        out.push(Effect::FindImports);
    }

    /// Answers [`Effect::FindImports`].
    pub fn set_imports(&mut self, mut all: Vec<Import>) -> Response {
        let mut out = Vec::new();
        // Of some there is only what counts elsewhere.
        all.retain(|import| !self.parts_of(import).is_empty());
        self.imports = Some(all);
        if let Some(name) = self.wanted_import.take() {
            match self.import_named(&name) {
                Ok(import) => self.offer_parts(import, &mut out),
                Err(problem) => self.say(&problem, true),
            }
        }
        self.refresh_picker();
        self.list_line_again();
        self.respond(true, out)
    }

    /// Answers [`Effect::ReadImport`] and [`Effect::ChooseImport`]: what the file
    /// has, if it is one.
    pub fn offer_import(&mut self, file: &str, import: Option<Import>) -> Response {
        let mut out = Vec::new();
        match import.filter(|import| !self.parts_of(import).is_empty()) {
            Some(import) => self.offer_parts(import, &mut out),
            None => {
                let text = self.tr(
                    "Choose a theme or the configuration of a terminal: {} has no colours and no font",
                    "テーマかターミナルの設定ファイルを選んでください。{} には配色もフォントもありません",
                );
                self.say(&text.replace("{}", &file_name(file)), true);
            }
        }
        self.respond(true, out)
    }

    fn offer_parts(&mut self, import: Import, out: &mut Vec<Effect>) {
        self.over = None;
        self.importing = Some(Importing {
            import,
            off: Vec::new(),
        });
        out.push(Effect::ShowImport);
    }

    /// What `:Import` is to read, as far as that is known.
    pub(super) fn read_import(&self, wanted: &str) -> Result<String, String> {
        if self.imports.is_some() && !is_file(wanted) {
            self.import_named(wanted)?;
        }
        Ok(wanted.into())
    }

    /// By its name, or by how only one of them begins.
    fn import_named(&self, wanted: &str) -> Result<Import, String> {
        let all = self.imports.as_deref().unwrap_or_default();
        let name = plain(wanted);
        let is_it = |import: &&Import| plain(import.source.name()) == name;
        let mut begun = all
            .iter()
            .filter(|import| plain(import.source.name()).starts_with(&name));
        let only = begun.next().filter(|_| begun.next().is_none());
        all.iter().find(is_it).or(only).cloned().ok_or_else(|| {
            let names = all.iter().map(|import| import.source.name().to_string());
            let near = self.similar(wanted, names);
            near.unwrap_or_else(|| {
                self.tr(
                    ":Import lists what is on this computer, and takes a file",
                    "このパソコンにあるものは :Import で一覧できます。ファイルも指定できます",
                )
                .into()
            })
        })
    }

    pub(super) fn import_rows(&self, query: &str) -> Vec<Row> {
        let all = self.imports.iter().flatten().enumerate();
        let mut rows: Vec<Row> = all
            .filter_map(|(at, import)| {
                let name = import.source.name();
                Some(Row {
                    shown: PickerRow {
                        text: name.into(),
                        detail: self.told_import(import),
                        matched: fuzzy::find(query, name)?.at,
                        icon: Some("square-terminal".into()),
                        ..PickerRow::default()
                    },
                    go: Go::Import(at),
                })
            })
            .collect();
        let file = self.tr("From a file…", "ファイルから…");
        if let Some(found) = fuzzy::find(query, file) {
            rows.push(Row {
                shown: PickerRow {
                    text: file.into(),
                    detail: ".itermcolors, .terminal, base16, Alacritty, kitty".into(),
                    matched: found.at,
                    icon: Some("folder".into()),
                    ..PickerRow::default()
                },
                go: Go::ImportFile,
            });
        }
        rows
    }

    /// `:Import ghostty`, or a file. What is set there may have changed since
    /// it was read last.
    pub(super) fn import_this(&mut self, wanted: String, out: &mut Vec<Effect>) {
        if is_file(&wanted) {
            out.push(Effect::ReadImport(wanted));
        } else {
            self.wanted_import = Some(wanted);
            out.push(Effect::FindImports);
        }
    }

    pub(super) fn go_import(&mut self, at: usize, out: &mut Vec<Effect>) {
        let import = self.imports.as_ref().and_then(|all| all.get(at));
        if let Some(import) = import.cloned() {
            self.offer_parts(import, out);
        }
    }

    /// What the first start offers beside the colours; none when no other
    /// terminal is set to anything here.
    pub fn import_offer(&self) -> Option<ImportOffer> {
        Some(match self.imports.as_deref()? {
            [] => return None,
            [only] => ImportOffer {
                title: self.import_title(only),
                detail: self.told_import(only),
            },
            several => {
                let names = several.iter().map(|import| import.source.name());
                ImportOffer {
                    title: self
                        .tr(
                            "Import from another terminal",
                            "ほかのターミナルから取り込む",
                        )
                        .into(),
                    detail: names.collect::<Vec<_>>().join(self.tr(", ", "、")),
                }
            }
        })
    }

    /// Goes on from that: to the sheet, or to the list first.
    pub fn take_import_offer(&mut self) -> Response {
        let mut out = Vec::new();
        match self.imports.as_deref() {
            Some([_]) => self.go_import(0, &mut out),
            _ => self.pick_import(&mut out),
        }
        self.respond(true, out)
    }

    fn import_title(&self, import: &Import) -> String {
        let title = self.tr("Import from {}", "{}から取り込む");
        title.replace("{}", &source_name(import))
    }

    /// Its theme and its font, else what else it would bring.
    fn told_import(&self, import: &Import) -> String {
        let parts = self.parts_of(import);
        let has = |part: Part| parts.contains(&part);
        let theme = import.theme.as_ref().filter(|_| has(Part::Colors));
        let mut told: Vec<String> = Vec::new();
        told.extend(theme.map(|theme| match theme.name.as_str() {
            "" => self.word(Part::Colors.title()).into(),
            name => name.to_string(),
        }));
        if has(Part::Font) {
            told.push(self.told_part(Part::Font, import));
        }
        if told.is_empty() {
            told.extend(parts.iter().map(|part| self.word(part.title()).to_string()));
        }
        told.join(" · ")
    }

    // ── The sheet ──────────────────────────────────────────────────────

    /// What is on the sheet that [`Effect::ShowImport`] opens; none once it is
    /// done or left.
    pub fn import_sheet(&self) -> Option<ImportSheet> {
        let Importing { import, off } = self.importing.as_ref()?;
        let name = &source_name(import);
        let theme = import.theme.as_ref();
        let sides = theme.map(|theme| [&theme.light, &theme.dark]);
        let sides = sides.into_iter().flatten().flatten();
        let swatches: Vec<Swatch> = sides.map(Swatch::of).collect();
        let rows = self.parts_of(import).into_iter().map(|part| ImportRow {
            id: part.id().into(),
            icon: part.icon().into(),
            title: self.word(part.title()).into(),
            detail: self.told_part(part, import),
            on: !off.contains(&part),
            swatches: match part {
                Part::Colors => swatches.clone(),
                _ => Vec::new(),
            },
        });
        let stays = match &import.stays[..] {
            [] => String::new(),
            all => {
                const NAMED: usize = 4;
                let more = all.len().saturating_sub(NAMED);
                let names = all[..all.len() - more].join(self.tr(", ", "、"));
                let more = match more {
                    0 => String::new(),
                    more => self
                        .tr(" and {} more", "、ほか{}件")
                        .replace("{}", &more.to_string()),
                };
                self.tr("Stays in {}: ", "{}に残る設定: ")
                    .replace("{}", name)
                    + &names
                    + &more
            }
        };
        Some(ImportSheet {
            title: self.import_title(import),
            from: import.from.clone(),
            rows: rows.collect(),
            stays,
            button: self.tr("Import", "取り込む").into(),
        })
    }

    /// Ticks one of the rows, or takes its tick away.
    pub fn turn_import(&mut self, id: &str, on: bool) {
        let part = Part::ALL.into_iter().find(|part| part.id() == id);
        if let (Some(importing), Some(part)) = (&mut self.importing, part) {
            importing.off.retain(|other| *other != part);
            if !on {
                importing.off.push(part);
            }
        }
    }

    pub fn leave_import(&mut self) {
        self.importing = None;
    }

    /// Brings what is ticked: into the configuration file, and the colours into a
    /// theme of the user's own.
    pub fn take_import(&mut self) -> Response {
        let mut out = Vec::new();
        if let Some(Importing { import, off }) = self.importing.take() {
            let mut parts = self.parts_of(&import);
            parts.retain(|part| !off.contains(part));
            match self.brought(&import, &parts, true) {
                Ok(brought) if !brought.is_new => {
                    let text = self.tr("All of it is here already", "すべて取り込み済みです");
                    self.say(text, false);
                }
                Ok(brought) => {
                    let name = source_name(&import);
                    self.bring(name.clone(), brought, &mut out);
                    let text = self.tr(
                        "Imported from {}. {keys} undoes it",
                        "{}から取り込みました。{keys} で元に戻せます",
                    );
                    self.propose("session.reopen", &text.replace("{}", &name));
                }
                Err(problem) => self.say(&problem, true),
            }
        }
        self.respond(true, out)
    }

    /// What there is of it that counts on this computer.
    fn parts_of(&self, import: &Import) -> Vec<Part> {
        let has = |part: &Part| match part {
            Part::Colors => import.theme.is_some(),
            Part::Font => import.font.is_some() || import.font_size.is_some(),
            Part::Opacity => import.opacity.is_some(),
            // GTK blurs nothing, and has no Option key.
            Part::Blur => self.mac && import.blur.is_some(),
            Part::OptionAsAlt => self.mac && import.option_as_alt.is_some(),
            Part::Keys => !self.new_keys(import).is_empty(),
            Part::Cursor => import.cursor.is_some() || import.cursor_blink.is_some(),
            Part::LineHeight => import.line_height.is_some(),
            Part::FontFeatures => !import.font_features.is_empty(),
            Part::Scrollback => import.scrollback.is_some(),
        };
        Part::ALL.into_iter().filter(has).collect()
    }

    fn told_part(&self, part: Part, import: &Import) -> String {
        let percent = |part: f64| format!("{:.0}%", part * 100.0);
        match part {
            Part::Colors => {
                let theme = import.theme.as_ref();
                let theme = theme.map(|theme| match (&theme.light, &theme.dark) {
                    (None, _) => (theme, self.tr("dark", "ダーク")),
                    (_, None) => (theme, self.tr("light", "ライト")),
                    _ => (theme, self.tr("light and dark", "ライトとダーク")),
                });
                let (name, sides) = theme.map_or(("", ""), |(theme, sides)| (&*theme.name, sides));
                [name, sides]
                    .into_iter()
                    .filter(|word| !word.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ")
            }
            Part::Font => {
                let size = import.font_size.map(|size| match &import.font {
                    Some(_) => size.to_string(),
                    None => format!("{size} pt"),
                });
                let both = [import.font.clone(), size].into_iter().flatten();
                both.collect::<Vec<_>>().join(" ")
            }
            Part::Opacity => import.opacity.map(percent).unwrap_or_default(),
            Part::Blur => import.blur.unwrap_or_default().to_string(),
            Part::Keys => {
                let keys = self.new_keys(import);
                let shown = keys.iter().map(|(key, _)| symbols(&[*key], self.signs()));
                shown.collect::<Vec<_>>().join("  ")
            }
            Part::Cursor => {
                let shape = import.cursor.map(|cursor| match cursor {
                    Cursor::Block => self.tr("Block", "ブロック"),
                    Cursor::Bar => self.tr("Bar", "縦線"),
                    Cursor::Underline => self.tr("Underline", "下線"),
                });
                let blink = import.cursor_blink.map(|on| {
                    if on {
                        self.tr("blinking", "点滅あり")
                    } else {
                        self.tr("steady", "点滅なし")
                    }
                });
                let both = [shape, blink].into_iter().flatten();
                both.collect::<Vec<_>>().join(self.tr(", ", "、"))
            }
            Part::OptionAsAlt => match import.option_as_alt.unwrap_or_default() {
                OptionAsAlt::Auto => self.tr("Automatic", "自動"),
                OptionAsAlt::Left => self.tr("Left", "左"),
                OptionAsAlt::Right => self.tr("Right", "右"),
                OptionAsAlt::Both => self.tr("Both", "両方"),
                OptionAsAlt::Off => self.tr("Off", "オフ"),
            }
            .into(),
            Part::LineHeight => import.line_height.map(percent).unwrap_or_default(),
            Part::FontFeatures => import.font_features.join(", "),
            Part::Scrollback => import.scrollback.unwrap_or_default().to_string(),
        }
    }

    fn word(&self, (english, japanese): Words) -> &'static str {
        self.tr(english, japanese)
    }

    // ── Bringing it ────────────────────────────────────────────────────

    /// The keys that do here what they do there once they are bound. What the
    /// other terminal has by itself takes no key of the app's.
    fn new_keys(&self, import: &Import) -> Vec<(key::Key, &'static str)> {
        let binds = || self.keymap.tables().iter().flat_map(|(_, binds)| binds);
        let all = import.keys.iter().filter(|wanted| {
            let keys = [wanted.key.canonical()];
            if refused(Table::Terminal, &keys).is_some() {
                return false;
            }
            let hit = self.keymap.look(crate::keymap::Scope::Terminal, &keys);
            let is_taken = || {
                binds().any(|bind| bind.keys == keys && bind.does != Does::Command(wanted.command))
            };
            hit.command() != Some(wanted.command) && !(wanted.usual && is_taken())
        });
        all.map(|wanted| (wanted.key.canonical(), wanted.command))
            .collect()
    }

    /// Once, where the app was used while it still wore what Ghostty was set to
    /// of itself: writes that down, as far as the file leaves it open, so that
    /// nothing looks or works otherwise than before. None while the file cannot
    /// be read, which is to be tried again another time.
    pub fn adopt(&mut self, ghostty: Option<Import>) -> Option<Response> {
        let mut out = Vec::new();
        let import = ghostty.unwrap_or_else(|| Import::new(Source::Ghostty, ""));
        // Elsewhere nothing else was read.
        const WORN: [Part; 4] = [Part::Colors, Part::Font, Part::Opacity, Part::Keys];
        let mut parts = self.parts_of(&import);
        parts.retain(|part| self.mac || WORN.contains(part));
        let has_colors = file::sets(&self.written.text)(COLORS);
        if has_colors && !self.names_the_terminal() {
            parts.retain(|part| *part != Part::Colors);
        }
        let brought = self.brought(&import, &parts, false).ok()?;
        let is_new = brought.is_new;
        if is_new {
            // That the old value counts no more is said there.
            self.message = None;
            self.bring(source_name(&import), brought, &mut out);
            // Later on `:undo` is about sessions, not about an update.
            self.imported = None;
        }
        if is_new && !parts.is_empty() {
            let text = self.tr(
                "Your look and keys from Ghostty are Miniphant's own now. {keys} changes them",
                "Ghosttyの見た目とキーを、Miniphantの設定に写しました。{keys} で変更できます",
            );
            self.propose("app.settings", text);
            self.message_stays = true;
        }
        Some(self.respond(true, out))
    }

    /// The file has the value for “as in Ghostty” that there was.
    fn names_the_terminal(&self) -> bool {
        file::text_of(&self.written.text, COLORS).as_deref() == Some("terminal")
    }

    /// Ghostty's opacity counted only while the app was dark or light as Ghostty
    /// is, which has a dark ground by itself.
    fn worn_opacity(&self, opacity: f64, import: &Import, comes: bool) -> Opacity {
        let theirs = import.theme.as_ref();
        let is_dark = |theme: Option<&ThemeFamily>, dark: bool| {
            let (wanted, other) = theme.map(|theme| {
                if dark {
                    (&theme.dark, &theme.light)
                } else {
                    (&theme.light, &theme.dark)
                }
            })?;
            let colors = wanted.as_ref().or(other.as_ref())?;
            Some(palette::is_dark(colors.background))
        };
        let of = |dark: bool| {
            let ghostty = is_dark(theirs, dark).unwrap_or(true);
            let app = match theirs.filter(|_| comes) {
                Some(theme) => is_dark(Some(theme), dark).unwrap_or(dark),
                None => palette::is_dark(self.look(dark).colors.background),
            };
            if app == ghostty { opacity } else { 1.0 }
        };
        Opacity {
            light: of(false),
            dark: of(true),
        }
    }

    /// The configuration file with these parts in it. Where the file says
    /// something already it stays so unless `over`.
    fn brought(&self, import: &Import, parts: &[Part], over: bool) -> Result<Brought, String> {
        let source = source_name(import);
        let mut text = match self.written.text.trim() {
            "" => TEMPLATE.to_string(),
            _ => self.written.text.clone(),
        };
        let before = text.clone();
        let has = |part: Part| parts.contains(&part);
        let theme = import.theme.as_ref().filter(|_| has(Part::Colors));
        let theme = theme.map(|theme| ThemeFamily {
            name: self.theme_name(import.source, &theme.name),
            ..theme.clone()
        });
        let mut values: Vec<(&str, SettingValue)> = Vec::new();
        let words = |text: &str| SettingValue::Text(text.into());
        if let Some(theme) = &theme {
            values.push((COLORS, words(&theme.name)));
        }
        if has(Part::Font) {
            values.extend(
                import
                    .font
                    .iter()
                    .map(|font| ("appearance.font", words(font))),
            );
            let size = import.font_size.map(SettingValue::Number);
            values.extend(size.map(|size| ("appearance.font_size", size)));
        }
        let opacity = import.opacity.filter(|_| has(Part::Opacity));
        let opacity = opacity.map(|opacity| {
            if over {
                Opacity::both(opacity)
            } else {
                self.worn_opacity(opacity, import, theme.is_some())
            }
        });
        let numbers = [
            (Part::Blur, "appearance.blur", import.blur.map(f64::from)),
            (Part::LineHeight, "terminal.line_height", import.line_height),
            (
                Part::Scrollback,
                "terminal.scrollback",
                import.scrollback.map(f64::from),
            ),
        ];
        for (part, key, number) in numbers {
            let number = number.filter(|_| has(part)).map(SettingValue::Number);
            values.extend(number.map(|number| (key, number)));
        }
        if has(Part::Cursor) {
            let shape = import.cursor.map(|cursor| match cursor {
                Cursor::Block => "block",
                Cursor::Bar => "bar",
                Cursor::Underline => "underline",
            });
            values.extend(shape.map(|shape| ("terminal.cursor", words(shape))));
            let blink = import.cursor_blink.map(SettingValue::Bool);
            values.extend(blink.map(|blink| ("terminal.cursor_blink", blink)));
        }
        if has(Part::OptionAsAlt) {
            let which = match import.option_as_alt.unwrap_or_default() {
                OptionAsAlt::Auto => "auto",
                OptionAsAlt::Left => "left",
                OptionAsAlt::Right => "right",
                OptionAsAlt::Both => "both",
                OptionAsAlt::Off => "off",
            };
            values.push(("terminal.option_as_alt", words(which)));
        }
        let mut values: Vec<(&str, String)> = values
            .into_iter()
            .filter_map(|(key, value)| Some((key, value.written()?)))
            .collect();
        values.extend(opacity.map(|opacity| ("appearance.opacity", opacity.written())));
        if has(Part::FontFeatures) {
            let all: toml_edit::Array = import.font_features.iter().map(String::as_str).collect();
            let all = toml_edit::Value::Array(all).to_string();
            values.push((crate::settings::IN_THE_FILE, all));
        }
        let is_set = file::sets(&self.written.text);
        let note = format!("from {source}");
        let failed = |refused: Refused, key: &str| self.refusal(refused, key);
        let names_the_terminal = self.names_the_terminal();
        if names_the_terminal && theme.is_none() {
            text = file::set(&text, COLORS, "\"miniphant\"")
                .map_err(|refused| failed(refused, COLORS))?;
        }
        for (key, value) in values {
            if over || !is_set(key) || key == COLORS && names_the_terminal {
                text = file::set_noted(&text, key, &value, &note)
                    .map_err(|refused| failed(refused, key))?;
            }
        }
        if has(Part::Keys) {
            let keys = self.new_keys(import);
            let bound = |key: &key::Key| {
                let mut own = self.config.keys.iter();
                own.any(|(table, keys, _)| *table == Table::Terminal && keys[..] == [*key])
            };
            let keys: Vec<_> = keys
                .into_iter()
                .filter(|(key, _)| over || !bound(key))
                .map(|(key, command)| (key.to_string(), command))
                .collect();
            let leader = self.config.leader;
            let is_same = |one: &str, other: &str| {
                key::read(one, Some(leader)) == key::read(other, Some(leader))
            };
            let table = Table::Terminal.name();
            text = file::set_keys(&text, table, &keys, &format!("From {source}"), is_same)
                .map_err(|refused| failed(refused, "keys.terminal"))?;
        }
        let is_new_theme = theme.as_ref().is_some_and(|theme| {
            let file = self.themes.file(&theme.name);
            file.is_none_or(|file| file.text != written(theme, &format!("{NOTE}{source}")))
        });
        Ok(Brought {
            is_new: text != before || is_new_theme,
            text,
            theme,
        })
    }

    /// What a theme is called that comes from there: by both their names, and not
    /// as one that the user made himself.
    fn theme_name(&self, source: Source, name: &str) -> String {
        let name: String = name
            .chars()
            .map(|c| {
                if matches!(c, '/' | '\\' | ':') || c.is_control() {
                    '-'
                } else {
                    c
                }
            })
            .take(80)
            .collect();
        let name = [source.name(), name.trim_matches(['.', ' '])].join(" ");
        let name = match name.trim() {
            "" => "Imported",
            name => name,
        };
        let is_free = |name: &str| {
            let known = self.themes.file(name);
            known.is_none_or(|file| file.text.starts_with(&format!("# {NOTE}")))
        };
        if is_free(name) {
            return name.into();
        }
        let more = (2..).map(|number| format!("{name} {number}"));
        let mut free = more.filter(|name| is_free(name));
        free.next().expect("the numbers do not end")
    }

    fn bring(&mut self, source: String, brought: Brought, out: &mut Vec<Effect>) {
        let before = self.written.text.clone();
        let theme = brought.theme.map(|theme| {
            let text = written(&theme, &format!("{NOTE}{source}"));
            let file = ThemeFile {
                name: theme.name,
                text,
            };
            let before = self.themes.put(file.clone(), self.japanese);
            out.push(Effect::WriteTheme(file.clone()));
            (file.name, before)
        });
        self.write_config(brought.text, out);
        self.imported = Some(Imported {
            source,
            before,
            after: self.written.text.clone(),
            theme,
            ended: self.ended.front().map(|ended| ended.session().clone()),
        });
    }

    // ── Taking it back ─────────────────────────────────────────────────

    /// What was imported last and can be taken back still: nothing has changed
    /// the file since.
    fn last_import(&self) -> Option<&Imported> {
        let imported = self.imported.as_ref();
        imported.filter(|imported| imported.after == self.written.text)
    }

    /// Where the last import came from, for the button that takes it back.
    pub fn import_to_undo(&self) -> Option<String> {
        self.last_import().map(|imported| imported.source.clone())
    }

    /// It is what `:undo` means: nothing ended since.
    pub(super) fn undoes_import(&self) -> bool {
        let ended = self.ended.front().map(|ended| ended.session());
        let last = self.last_import();
        last.is_some_and(|imported| imported.ended.as_ref() == ended)
    }

    pub(super) fn undo_import(&mut self, out: &mut Vec<Effect>) {
        if self.last_import().is_none() {
            return;
        }
        let Some(imported) = self.imported.take() else {
            return;
        };
        if let Some((name, before)) = imported.theme {
            match before {
                Some(file) => {
                    self.themes.put(file.clone(), self.japanese);
                    out.push(Effect::WriteTheme(file));
                }
                None => {
                    self.themes.take(&name);
                    out.push(Effect::RemoveTheme(name));
                }
            }
        }
        self.write_config(imported.before, out);
        let text = self.tr(
            "What came from {} is taken back",
            "{}から取り込んだものを元に戻しました",
        );
        self.say(&text.replace("{}", &imported.source), false);
    }

    /// The same for a button.
    pub fn take_import_back(&mut self) -> Response {
        let mut out = Vec::new();
        self.undo_import(&mut out);
        self.respond(true, out)
    }
}

/// What is typed is a file and no name of a terminal.
fn is_file(text: &str) -> bool {
    text.contains(['/', '.']) || text.starts_with('~')
}

/// The last part of a path, to be shown and to stand in a comment.
fn file_name(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.replace(char::is_control, " ")
}

fn source_name(import: &Import) -> String {
    match import.source {
        Source::File => file_name(&import.from),
        source => source.name().into(),
    }
}

/// `gnome-terminal` is GNOME Terminal.
fn plain(name: &str) -> String {
    let letters = name.chars().filter(|c| c.is_alphanumeric());
    letters.flat_map(char::to_lowercase).collect()
}
