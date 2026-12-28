//! The settings as both apps show them: pages, groups and rows, with what each
//! is now and where that comes from. What a user changes is written into the
//! configuration file, one setting at a time ([`crate::Desk::set_setting`]).

use std::borrow::Cow;

use crate::config::{
    Colors, Config, Cursor, Hints, LARGEST, LOWEST, OptionAsAlt, Options, Problem, SMALLEST,
    TALLEST, Theme,
};
use crate::key::{self, Key, symbols};
use crate::palette::{self, TerminalLook, their_opacity};
use crate::themes::{self, ThemeChoice, Themes};

/// All settings that are in the file.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// Why nothing can be changed: the file cannot be read. The page says so,
    /// with a button that runs `app.config`.
    pub broken: Option<String>,
    /// In the order the pages are listed. The apps add what is no matter of
    /// the file: a page without groups is all theirs.
    pub pages: Vec<SettingPage>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SettingPage {
    /// `general`, `agents`, `appearance`, `keys`, `notifications`, `devices`,
    /// `permissions` or `about`.
    pub id: String,
    pub title: String,
    pub icon: String,
    pub groups: Vec<SettingGroup>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SettingGroup {
    pub title: String,
    pub rows: Vec<Setting>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Setting {
    /// Its section and name in the file, e.g. `appearance.opacity`. One may
    /// stand on two pages.
    pub key: String,
    pub icon: String,
    pub title: String,
    /// What it does, in a sentence; may be empty.
    pub detail: String,
    pub kind: SettingKind,
    /// What counts now, wherever it comes from.
    pub value: SettingValue,
    /// The same as a person reads it, e.g. `85%`.
    pub shown: String,
    /// What it is when the file does not set it.
    pub default: SettingValue,
    /// The file sets it: only then can it be reset.
    pub set: bool,
    /// Where the value comes from when neither the file nor the app decides,
    /// e.g. `From Ghostty`.
    pub source: Option<String>,
    /// What is wrong with what the file says of it.
    pub problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SettingKind {
    Switch,
    /// One of a few.
    Choice {
        choices: Vec<SettingChoice>,
    },
    Slider {
        min: f64,
        max: f64,
        step: f64,
    },
    Number {
        min: f64,
        max: f64,
        step: f64,
    },
    /// The family of a monospaced font.
    Font,
    /// Colours: moving in the list previews them.
    Theme {
        choices: Vec<ThemeChoice>,
    },
    /// One key, as [`Key`] writes itself.
    Key,
    /// The path of a sound file.
    Sound,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingChoice {
    pub value: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SettingValue {
    /// Of a sound that is not played, or a font the system chooses.
    Nothing,
    Bool(bool),
    Number(f64),
    Text(String),
}

impl SettingValue {
    fn text(text: impl Into<String>) -> Self {
        Self::Text(text.into())
    }

    fn some(text: Option<&str>) -> Self {
        text.map_or(Self::Nothing, Self::text)
    }

    /// As the file has it. None for nothing.
    pub(crate) fn written(&self) -> Option<String> {
        Some(match self {
            Self::Nothing => return None,
            Self::Bool(on) => on.to_string(),
            Self::Number(number) => {
                // Without what a slider's steps add up to.
                let number = (number * 100.0).round() / 100.0;
                number.to_string()
            }
            Self::Text(text) => toml_edit::Value::from(text.as_str()).to_string(),
        })
    }
}

/// The two languages of a word.
type Words = (&'static str, &'static str);

struct Page {
    id: &'static str,
    title: Words,
    icon: &'static str,
}

const PAGES: [Page; 8] = [
    page("general", ("General", "一般"), "settings"),
    page("agents", ("Agents", "エージェント"), "bot"),
    page("appearance", ("Appearance", "外観"), "palette"),
    page("keys", ("Keys", "キー"), "keyboard"),
    page("notifications", ("Notifications", "通知"), "bell"),
    page("devices", ("Devices", "デバイス"), "monitor-smartphone"),
    page("permissions", ("Permissions", "権限"), "lock"),
    page("about", ("About", "情報"), "info"),
];

const fn page(id: &'static str, title: Words, icon: &'static str) -> Page {
    Page { id, title, icon }
}

struct Spec {
    key: &'static str,
    page: &'static str,
    group: Words,
    icon: &'static str,
    title: Words,
    detail: Words,
}

const VIM: Words = (
    "Normal and Insert in every text field, the agents' own too",
    "入力欄でVimのキー操作を使います（エージェントの入力欄も）",
);
const NO_DETAIL: Words = ("", "");
const TERMINALS: Words = ("Terminals", "ターミナル");

/// Vim's modes stand on two pages.
#[rustfmt::skip]
const ALL: [Spec; 24] = [
    Spec { key: "agents.view", page: "agents", group: ("Sessions", "セッション"), icon: "message-square", title: ("Open as", "表示方法"), detail: NO_DETAIL },
    Spec { key: "agents.vim", page: "agents", group: ("Sessions", "セッション"), icon: "text-cursor-input", title: ("Vim mode", "Vimモード"), detail: VIM },
    Spec { key: "appearance.theme", page: "appearance", group: ("Theme", "テーマ"), icon: "sun-moon", title: ("Theme", "テーマ"), detail: NO_DETAIL },
    Spec { key: "appearance.colors", page: "appearance", group: ("Window", "ウィンドウ"), icon: "palette", title: ("Colours", "配色"), detail: NO_DETAIL },
    Spec { key: "appearance.opacity", page: "appearance", group: ("Window", "ウィンドウ"), icon: "blend", title: ("Opacity", "不透明度"), detail: NO_DETAIL },
    Spec { key: "appearance.blur", page: "appearance", group: ("Window", "ウィンドウ"), icon: "droplet", title: ("Blur", "背景のぼかし"), detail: NO_DETAIL },
    Spec { key: "appearance.sidebar", page: "appearance", group: ("Window", "ウィンドウ"), icon: "panel-left", title: ("Sidebar", "サイドバー"), detail: NO_DETAIL },
    Spec { key: "appearance.font", page: "appearance", group: ("Terminals and code", "ターミナルとコード"), icon: "type", title: ("Font", "フォント"), detail: NO_DETAIL },
    Spec { key: "appearance.font_size", page: "appearance", group: ("Terminals and code", "ターミナルとコード"), icon: "a-large-small", title: ("Font size", "文字サイズ"), detail: NO_DETAIL },
    Spec { key: "terminal.line_height", page: "appearance", group: TERMINALS, icon: "rows-2", title: ("Line height", "行の高さ"), detail: NO_DETAIL },
    Spec { key: "terminal.cursor", page: "appearance", group: TERMINALS, icon: "text-cursor-input", title: ("Cursor", "カーソル"), detail: ("Programs may ask for another", "プログラムが別の形にすることがあります") },
    Spec { key: "terminal.cursor_blink", page: "appearance", group: TERMINALS, icon: "activity", title: ("Blinking cursor", "カーソルの点滅"), detail: NO_DETAIL },
    Spec { key: "terminal.scrollback", page: "appearance", group: TERMINALS, icon: "history", title: ("Lines to scroll back", "さかのぼれる行数"), detail: NO_DETAIL },
    Spec { key: "text.wrap", page: "appearance", group: ("Files and changes", "ファイルと変更"), icon: "corner-down-left", title: ("Wrap long lines", "長い行を折り返す"), detail: NO_DETAIL },
    Spec { key: "text.numbers", page: "appearance", group: ("Files and changes", "ファイルと変更"), icon: "file-text", title: ("Line numbers", "行番号"), detail: NO_DETAIL },
    Spec { key: "agents.vim", page: "keys", group: ("Vim", "Vim"), icon: "text-cursor-input", title: ("Vim mode", "Vimモード"), detail: VIM },
    Spec { key: "shell.esc", page: "keys", group: ("Vim", "Vim"), icon: "square-terminal", title: ("Esc at a shell's prompt", "シェルでのEscキー"), detail: NO_DETAIL },
    Spec { key: "terminal.window_keys", page: "keys", group: ("Vim", "Vim"), icon: "columns-2", title: ("Ctrl-h, j, k and l in terminals", "ターミナルでのCtrl-h・j・k・l"), detail: ("They go to the window on that side, as everywhere else", "ほかの場所と同じように、その方向のウィンドウへ移ります") },
    Spec { key: "terminal.option_as_alt", page: "keys", group: TERMINALS, icon: "keyboard", title: ("Option as Alt", "OptionキーをAltにする"), detail: ("For the shortcuts of programs in terminals", "ターミナルのプログラムのショートカットに使います") },
    Spec { key: "hints", page: "keys", group: ("Commands", "コマンド"), icon: "keyboard", title: ("Keys of the moment", "使えるキーの表示"), detail: ("At the right of the status line", "ステータスラインの右端に表示します") },
    Spec { key: "leader", page: "keys", group: ("Commands", "コマンド"), icon: "keyboard", title: ("Leader", "リーダーキー"), detail: ("Begins the app's own commands", "アプリのコマンドの最初に押すキー") },
    Spec { key: "hint_ms", page: "keys", group: ("Commands", "コマンド"), icon: "timer", title: ("Keys that may follow after", "続きのキーを表示するまでの時間"), detail: ("How long to wait before the keys that may follow show", "続きのキーを待つ長さ") },
    Spec { key: "sound.waiting", page: "notifications", group: ("Sounds", "通知音"), icon: "volume-2", title: ("When one waits", "回答待ちのとき"), detail: NO_DETAIL },
    Spec { key: "sound.done", page: "notifications", group: ("Sounds", "通知音"), icon: "volume-2", title: ("When one is done", "完了したとき"), detail: NO_DETAIL },
];

/// A list of names has no row: it is written in the file.
pub(crate) const IN_THE_FILE: &str = "terminal.font_features";

pub(crate) fn is_known(key: &str) -> bool {
    keys().any(|known| known == key)
}

/// All settings by their names; one may come twice.
pub(crate) fn keys() -> impl Iterator<Item = &'static str> {
    ALL.iter().map(|spec| spec.key)
}

/// What is needed to tell the settings.
pub(crate) struct Now<'a> {
    pub config: &'a Config,
    /// The config's own, or with what is tried out.
    pub options: &'a Options,
    pub themes: &'a Themes,
    pub terminal: &'a TerminalLook,
    /// What the file sets.
    pub is_set: &'a dyn Fn(&str) -> bool,
    pub problems: &'a [Problem],
    pub japanese: bool,
    pub mac: bool,
}

impl Now<'_> {
    fn tr(&self, (english, japanese): Words) -> &'static str {
        if self.japanese { japanese } else { english }
    }

    pub fn pages(&self) -> Vec<SettingPage> {
        PAGES
            .iter()
            .map(|page| {
                let mut groups: Vec<SettingGroup> = Vec::new();
                let here = |spec: &&Spec| self.mac || spec.key != "terminal.option_as_alt";
                for spec in ALL.iter().filter(here).filter(|spec| spec.page == page.id) {
                    let title = self.tr(spec.group);
                    let row = self.setting(spec);
                    match groups.last_mut().filter(|group| group.title == title) {
                        Some(group) => group.rows.push(row),
                        None => groups.push(SettingGroup {
                            title: title.into(),
                            rows: vec![row],
                        }),
                    }
                }
                SettingPage {
                    id: page.id.into(),
                    title: self.tr(page.title).into(),
                    icon: page.icon.into(),
                    groups,
                }
            })
            .collect()
    }

    pub fn find(&self, key: &str) -> Option<Setting> {
        let spec = ALL.iter().find(|spec| spec.key == key)?;
        Some(self.setting(spec))
    }

    fn setting(&self, spec: &Spec) -> Setting {
        let options = self.options;
        let own = value(options, self.config.leader, spec.key);
        let first = Config::default();
        let (from_terminal, source) = self.their_value(spec.key);
        let default = from_terminal
            .clone()
            .or_else(|| value(&first.options, first.leader, spec.key))
            .unwrap_or_else(|| without(spec.key, self.mac));
        let is_theirs = own.is_none() && from_terminal.is_some();
        let value = own.unwrap_or_else(|| default.clone());
        let kind = self.kind(spec.key);
        Setting {
            key: spec.key.into(),
            icon: spec.icon.into(),
            title: self.tr(spec.title).into(),
            detail: self.tr(spec.detail).into(),
            shown: self.shown(spec.key, &kind, &value),
            kind,
            value,
            default,
            set: (self.is_set)(spec.key),
            source: is_theirs.then(|| self.tr(source).into()),
            problem: self
                .problems
                .iter()
                .find(|problem| problem.key == spec.key)
                .map(|problem| problem.text.clone()),
        }
    }

    /// What the user's terminal says of it, and in which words that is told.
    /// Its opacity may count only while the app is dark, or only while it is
    /// light.
    fn their_value(&self, key: &str) -> (Option<SettingValue>, Words) {
        const ALWAYS: Words = ("From Ghostty", "Ghosttyの設定");
        let value = value_of_terminal(self.terminal, key);
        if key != "appearance.opacity" {
            return (value, ALWAYS);
        }
        let counts = |dark| their_opacity(self.options, self.themes, self.terminal, dark).is_some();
        let (light, dark) = match self.options.theme {
            Theme::System => (counts(false), counts(true)),
            Theme::Light => (counts(false), counts(false)),
            Theme::Dark => (counts(true), counts(true)),
        };
        match (light, dark) {
            (true, true) => (value, ALWAYS),
            (true, false) => (
                value,
                ("From Ghostty, while light", "Ghosttyの設定（ライトのとき）"),
            ),
            (false, true) => (
                value,
                ("From Ghostty, while dark", "Ghosttyの設定（ダークのとき）"),
            ),
            (false, false) => (None, ALWAYS),
        }
    }

    fn kind(&self, key: &str) -> SettingKind {
        let choices = |choices: &[(&str, Words)]| SettingKind::Choice {
            choices: choices
                .iter()
                .map(|(value, title)| SettingChoice {
                    value: (*value).into(),
                    title: self.tr(*title).into(),
                })
                .collect(),
        };
        match key {
            "agents.view" => choices(&[
                ("chat", ("Conversation", "会話")),
                ("terminal", ("Terminal", "ターミナル")),
            ]),
            "appearance.colors" => SettingKind::Theme {
                choices: self.themes(),
            },
            "appearance.theme" => choices(&[
                ("system", ("Automatic", "自動")),
                ("light", ("Light", "ライト")),
                ("dark", ("Dark", "ダーク")),
            ]),
            "appearance.opacity" => SettingKind::Slider {
                min: 0.5,
                max: 1.0,
                step: 0.05,
            },
            "appearance.blur" => SettingKind::Slider {
                min: 0.0,
                max: 60.0,
                step: 5.0,
            },
            "appearance.sidebar" => {
                choices(&[("left", ("Left", "左")), ("right", ("Right", "右"))])
            }
            "appearance.font" => SettingKind::Font,
            "appearance.font_size" => SettingKind::Number {
                min: SMALLEST,
                max: LARGEST,
                step: 1.0,
            },
            "leader" => SettingKind::Key,
            "hint_ms" => SettingKind::Number {
                min: 0.0,
                max: 5000.0,
                step: 100.0,
            },
            "hints" => choices(&[
                ("always", ("Always", "常に表示")),
                ("away", ("On screens you went to", "移動した先の画面だけ")),
                ("off", ("Never", "表示しない")),
            ]),
            "terminal.line_height" => SettingKind::Number {
                // VTE makes no line lower than the font has it.
                min: if self.mac { LOWEST } else { 1.0 },
                max: TALLEST,
                step: 0.05,
            },
            "terminal.scrollback" => SettingKind::Number {
                min: 0.0,
                max: 100_000.0,
                step: 1000.0,
            },
            "terminal.cursor" => choices(&[
                ("block", ("Block", "ブロック")),
                ("bar", ("Bar", "縦線")),
                ("underline", ("Underline", "下線")),
            ]),
            "terminal.option_as_alt" => choices(&[
                ("auto", ("Automatic", "自動")),
                ("left", ("Left", "左")),
                ("right", ("Right", "右")),
                ("both", ("Both", "両方")),
                ("off", ("Off", "オフ")),
            ]),
            "shell.esc" => choices(&[
                ("normal", ("To the app", "アプリへ")),
                ("program", ("To the shell", "シェルへ")),
            ]),
            "sound.waiting" | "sound.done" => SettingKind::Sound,
            _ => SettingKind::Switch,
        }
    }

    fn themes(&self) -> Vec<ThemeChoice> {
        // As the terminals would have them, at the opacity it would have.
        let swatch = |colors: &Colors, dark| {
            let options = Options {
                colors: colors.clone(),
                ..self.options.clone()
            };
            crate::Swatch::of(&palette::colors(&options, self.themes, self.terminal, dark))
        };
        let choice = |value: &str, name: Words, colors: Colors| ThemeChoice {
            value: value.into(),
            name: self.tr(name).into(),
            light: Some(swatch(&colors, false)),
            dark: Some(swatch(&colors, true)),
            apart: false,
        };
        let family = |name: &str, light: bool, dark: bool, apart: bool| {
            let colors = Colors::Family(name.into());
            ThemeChoice {
                value: name.into(),
                name: name.into(),
                light: light.then(|| swatch(&colors, false)),
                dark: dark.then(|| swatch(&colors, true)),
                apart,
            }
        };
        let first = [
            choice(
                "terminal",
                ("Your Ghostty theme", "Ghosttyのテーマ"),
                Colors::Terminal,
            ),
            choice("miniphant", ("Miniphant", "Miniphant"), Colors::Own),
        ];
        let own = self.themes.own().iter().enumerate();
        let own = own.map(|(at, theme)| {
            family(
                &theme.name,
                theme.light.is_some(),
                theme.dark.is_some(),
                at == 0,
            )
        });
        let is_free = |name: &str| self.themes.name(name) == Some(name);
        let shipped = themes::ALL.iter().filter(|one| is_free(one.name));
        let shipped = shipped.enumerate();
        let shipped =
            shipped.map(|(at, one)| family(one.name, one.has(false), one.has(true), at == 0));
        first.into_iter().chain(own).chain(shipped).collect()
    }

    fn shown(&self, key: &str, kind: &SettingKind, value: &SettingValue) -> String {
        match (kind, value) {
            (SettingKind::Font, SettingValue::Nothing) => self.tr(("Default", "デフォルト")).into(),
            (_, SettingValue::Nothing) => self.tr(("None", "なし")).into(),
            (_, SettingValue::Bool(true)) => self.tr(("On", "オン")).into(),
            (_, SettingValue::Bool(false)) => self.tr(("Off", "オフ")).into(),
            (_, SettingValue::Number(number)) => match key {
                "appearance.opacity" => format!("{:.0}%", number * 100.0),
                "hint_ms" => format!("{number}{}", self.tr((" ms", "ミリ秒"))),
                // Without what the steps add up to.
                "terminal.line_height" => ((number * 100.0).round() / 100.0).to_string(),
                _ => number.to_string(),
            },
            (SettingKind::Choice { choices }, SettingValue::Text(text)) => choices
                .iter()
                .find(|choice| choice.value == *text)
                .map_or_else(|| text.clone(), |choice| choice.title.clone()),
            (SettingKind::Theme { choices }, SettingValue::Text(text)) => choices
                .iter()
                .find(|choice| choice.value == *text)
                .map_or_else(|| text.clone(), |choice| choice.name.clone()),
            (SettingKind::Key, SettingValue::Text(text)) => {
                key::parse(text).map_or_else(|| text.clone(), |keys| symbols(&keys, self.mac))
            }
            (SettingKind::Sound, SettingValue::Text(path)) => {
                path.rsplit('/').next().unwrap_or(path).into()
            }
            (_, SettingValue::Text(text)) => text.clone(),
        }
    }
}

/// What a setting is as the options have it; none when they leave it open.
fn value(options: &Options, leader: Key, key: &str) -> Option<SettingValue> {
    let either = |on: bool, yes: &str, no: &str| SettingValue::text(if on { yes } else { no });
    Some(match key {
        "leader" => SettingValue::text(leader.to_string()),
        "hint_ms" => SettingValue::Number(options.hint_ms.into()),
        "hints" => SettingValue::text(match options.hints {
            Hints::Always => "always",
            Hints::Away => "away",
            Hints::Off => "off",
        }),
        "text.wrap" => SettingValue::Bool(options.text_wrap),
        "text.numbers" => SettingValue::Bool(options.text_numbers),
        "terminal.window_keys" => SettingValue::Bool(options.window_keys),
        "terminal.cursor" => SettingValue::text(match options.cursor {
            Cursor::Block => "block",
            Cursor::Bar => "bar",
            Cursor::Underline => "underline",
        }),
        "terminal.cursor_blink" => SettingValue::Bool(options.cursor_blink?),
        "terminal.option_as_alt" => SettingValue::text(match options.option_as_alt {
            OptionAsAlt::Auto => "auto",
            OptionAsAlt::Left => "left",
            OptionAsAlt::Right => "right",
            OptionAsAlt::Both => "both",
            OptionAsAlt::Off => "off",
        }),
        "terminal.line_height" => SettingValue::Number(options.line_height),
        "terminal.scrollback" => SettingValue::Number(options.scrollback?.into()),
        "agents.vim" => SettingValue::Bool(options.vim),
        "agents.view" => either(options.chat, "chat", "terminal"),
        "shell.esc" => either(options.shell_esc, "normal", "program"),
        "sound.waiting" => SettingValue::some(options.sound_waiting.as_deref()),
        "sound.done" => SettingValue::some(options.sound_done.as_deref()),
        "appearance.colors" => SettingValue::text(match &options.colors {
            Colors::Terminal => "terminal",
            Colors::Own => "miniphant",
            Colors::Family(name) => name,
        }),
        "appearance.theme" => SettingValue::text(match options.theme {
            Theme::System => "system",
            Theme::Light => "light",
            Theme::Dark => "dark",
        }),
        "appearance.sidebar" => either(options.sidebar_right, "right", "left"),
        "appearance.opacity" => SettingValue::Number(options.opacity?),
        "appearance.blur" => SettingValue::Number(options.blur?.into()),
        "appearance.font" => SettingValue::text(options.font.as_deref()?),
        "appearance.font_size" => SettingValue::Number(options.font_size?),
        _ => return None,
    })
}

fn value_of_terminal(terminal: &TerminalLook, key: &str) -> Option<SettingValue> {
    Some(match key {
        "appearance.opacity" => SettingValue::Number(terminal.opacity?),
        "appearance.blur" => SettingValue::Number(terminal.blur?.into()),
        "appearance.font" => SettingValue::text(terminal.font.as_deref()?),
        "appearance.font_size" => SettingValue::Number(terminal.font_size?),
        _ => return None,
    })
}

/// What it is when nobody decides.
fn without(key: &str, mac: bool) -> SettingValue {
    match key {
        "appearance.opacity" => SettingValue::Number(1.0),
        "appearance.blur" => SettingValue::Number(0.0),
        "terminal.cursor_blink" => SettingValue::Bool(true),
        "terminal.scrollback" => SettingValue::Number(if mac { 50_000.0 } else { 10_000.0 }),
        "appearance.font_size" => SettingValue::Number(crate::palette::FONT_SIZE),
        _ => SettingValue::Nothing,
    }
}

impl Setting {
    /// The value `by` steps on, for `h` and `l`: a switch goes off and on,
    /// the choices go round. None for what is chosen in another way.
    pub(crate) fn stepped(&self, by: i32) -> Option<SettingValue> {
        let along = |values: Vec<&String>| {
            let SettingValue::Text(now) = &self.value else {
                return None;
            };
            let at = values.iter().position(|value| *value == now).unwrap_or(0);
            let to = (at as i32 + by).rem_euclid(values.len() as i32);
            Some(SettingValue::text(values[to as usize]))
        };
        match (&self.kind, &self.value) {
            (SettingKind::Switch, _) => Some(SettingValue::Bool(by > 0)),
            (SettingKind::Choice { choices }, _) => {
                along(choices.iter().map(|choice| &choice.value).collect())
            }
            (SettingKind::Theme { choices }, _) => {
                along(choices.iter().map(|choice| &choice.value).collect())
            }
            (
                SettingKind::Slider { min, max, step } | SettingKind::Number { min, max, step },
                SettingValue::Number(now),
            ) => {
                let to = now + step * f64::from(by);
                Some(SettingValue::Number(to.clamp(*min, *max)))
            }
            _ => None,
        }
    }
}

/// What the template shows a setting to be.
pub(crate) fn template_value(key: &str) -> Cow<'static, str> {
    let told = crate::file::told(crate::config::TEMPLATE, key);
    debug_assert!(told.is_some(), "{key} is not in the template");
    told.unwrap_or("\"\"").into()
}
