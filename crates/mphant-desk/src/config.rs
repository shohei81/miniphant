//! The user's configuration file, `~/.config/miniphant/config.toml`
//! (`$XDG_CONFIG_HOME/miniphant/config.toml`), the same for both apps.
//!
//! ```toml
//! leader = "space"          # any key, or a chord such as "ctrl+a"
//! hint_ms = 200             # how long to hesitate before the keys that may follow show
//! hints = "always"          # the keys of the moment: or "away", on screens one went to, or "off"
//!
//! [agents]
//! vim = true                # Vim's modes in the text field, the app's and the agents' own
//! view = "chat"             # or "terminal": how an agent opens
//!
//! [appearance]
//! colors = "terminal"       # your terminal's theme, "miniphant", or a theme's name
//! theme = "system"          # or "light", "dark"
//! opacity = 1.0             # these four are your terminal's while they are not set
//! blur = 20
//! font = "monospace"
//! font_size = 13
//! sidebar = "left"          # or "right"
//!
//! [shell]
//! esc = "normal"            # or "program": <Esc> at a shell's prompt goes to the shell
//!
//! [text]
//! wrap = false              # long lines go on below
//! numbers = true            # the lines of a file have their numbers
//!
//! [terminal]
//! window_keys = false       # <C-h>, <C-j>, <C-k> and <C-l> go to other windows from a terminal, too
//!
//! [sound]                   # played when a session waits or is done; none by default
//! waiting = "~/sounds/request.mp3"
//! done = "~/sounds/done.mp3"
//!
//! [keys.normal]             # while the app's keys work
//! "<leader>wl" = "window.right"
//! "<C-w>x" = ""             # takes a default away
//!
//! [keys.always]             # everywhere, in an agent's text and in an editor too
//! "cmd+l" = "window.right"
//!
//! [keys.reading]            # in a text or a conversation
//! "J" = "read.next_message"
//! ```

use toml::{Table, Value};

use crate::key::{self, Key};
use crate::{command, themes};

/// The file as the app writes it for a user who has none yet: every setting
/// with its default, commented out, so that it changes nothing.
pub const TEMPLATE: &str = include_str!("config.toml");

/// What the file says, defaults filled in, apart from the keys.
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    /// How long the user hesitates before the hints show, in milliseconds.
    pub hint_ms: u32,
    /// Where the keys of the moment show.
    pub hints: Hints,
    /// Whether agents start with their text field's Vim mode on, and the
    /// app's own field has one.
    pub vim: bool,
    /// Whether an agent opens as a conversation.
    pub chat: bool,
    /// Whether `<Esc>` at a shell's prompt gives the keyboard to the app.
    pub shell_esc: bool,
    /// Whether a long line of a text goes on below.
    pub text_wrap: bool,
    /// Whether lines of a text have their numbers.
    pub text_numbers: bool,
    /// Whether `<C-h>`, `<C-j>`, `<C-k>` and `<C-l>` change windows from a
    /// terminal, too.
    pub window_keys: bool,
    /// Files to play, as written, `~` included.
    pub sound_waiting: Option<String>,
    pub sound_done: Option<String>,
    pub colors: Colors,
    pub theme: Theme,
    /// Of the window's ground, up to 1. None where the user's terminal
    /// decides, as for the next three: [`crate::Desk::look`] has what counts.
    pub opacity: Option<f64>,
    /// How far what is behind the ground is blurred, as Ghostty counts it; 0
    /// for not at all.
    pub blur: Option<u32>,
    /// The family of everything monospaced.
    pub font: Option<String>,
    /// In points.
    pub font_size: Option<f64>,
    /// The sidebar stands at the right.
    pub sidebar_right: bool,
}

/// Which colours the apps and their terminals have.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Colors {
    /// Those of the user's terminal when it has a theme, else the app's own.
    #[default]
    Terminal,
    /// Miniphant's own.
    Own,
    /// A family of themes that ships with the apps, by its name.
    Family(String),
}

/// Where the status line has the keys that count now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Hints {
    #[default]
    Always,
    /// Only on screens one went to and comes back from.
    Away,
    Off,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Theme {
    /// As the system is.
    #[default]
    System,
    Light,
    Dark,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            hint_ms: 200,
            hints: Hints::Always,
            vim: true,
            chat: true,
            shell_esc: true,
            text_wrap: false,
            text_numbers: true,
            window_keys: false,
            sound_waiting: None,
            sound_done: None,
            colors: Colors::Terminal,
            theme: Theme::System,
            opacity: None,
            blur: None,
            font: None,
            font_size: None,
            sidebar_right: false,
        }
    }
}

/// What `font_size` can be.
pub(crate) const SMALLEST: f64 = 6.0;
pub(crate) const LARGEST: f64 = 72.0;

fn number(value: &Value) -> Option<f64> {
    value
        .as_float()
        .or_else(|| value.as_integer().map(|whole| whole as f64))
}

/// A key binding of the file: a command, or none when it takes a default
/// away.
pub(crate) type Bound = (Vec<Key>, Option<&'static str>);

/// All the file says.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Config {
    pub options: Options,
    pub leader: Key,
    pub normal: Vec<Bound>,
    pub always: Vec<Bound>,
    pub reading: Vec<Bound>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            options: Options::default(),
            leader: ' '.into(),
            normal: Vec::new(),
            always: Vec::new(),
            reading: Vec::new(),
        }
    }
}

/// Something wrong with the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Problem {
    /// Of the setting it is about, e.g. `agents.view`; empty when it is about
    /// none.
    pub key: String,
    /// A sentence.
    pub text: String,
}

/// Reads the file. None when it is no TOML at all; the sentences say what is
/// wrong either way.
pub(crate) fn read(text: &str, japanese: bool) -> (Option<Config>, Vec<Problem>) {
    let table: Table = match text.parse() {
        Ok(table) => table,
        Err(error) => {
            let error: toml::de::Error = error;
            let line = error
                .span()
                .and_then(|span| text.get(..span.start))
                .map_or(1, |before| before.matches('\n').count() + 1);
            let why = error.message().lines().next().unwrap_or_default();
            let problem = if japanese {
                format!("設定ファイルの{line}行目が読めないため、変更は反映されていません: {why}")
            } else {
                format!(
                    "Line {line} of the configuration file cannot be read, so nothing in it changed: {why}"
                )
            };
            let problem = Problem {
                key: String::new(),
                text: problem,
            };
            return (None, vec![problem]);
        }
    };
    let mut reader = Reader {
        config: Config::default(),
        problems: Vec::new(),
        japanese,
    };
    // The keys are read with the leader the file names, wherever it stands.
    if let Some(value) = table.get("leader") {
        reader.leader(value);
    }
    for (name, value) in &table {
        reader.top(name, value);
    }
    (Some(reader.config), reader.problems)
}

struct Reader {
    config: Config,
    problems: Vec<Problem>,
    japanese: bool,
}

impl Reader {
    fn problem(&mut self, english: String, japanese: String) {
        self.problem_of("", english, japanese);
    }

    fn problem_of(&mut self, key: &str, english: String, japanese: String) {
        self.problems.push(Problem {
            key: key.into(),
            text: if self.japanese { japanese } else { english },
        });
    }

    fn unknown(&mut self, name: &str) {
        self.problem(
            format!("There is no setting “{name}”."),
            format!("「{name}」という設定はありません。"),
        );
    }

    fn wrong(&mut self, name: &str, english: &str, japanese: &str) {
        self.problem_of(
            name,
            format!("“{name}” must be {english}."),
            format!("「{name}」には{japanese}を書いてください。"),
        );
    }

    fn leader(&mut self, value: &Value) {
        let keys = value.as_str().and_then(key::parse);
        match keys.as_deref() {
            Some([key]) => self.config.leader = *key,
            _ => self.wrong(
                "leader",
                "one key, such as \"space\" or \"ctrl+a\"",
                "キーを1つ（\"space\"や\"ctrl+a\"など）",
            ),
        }
    }

    fn top(&mut self, name: &str, value: &Value) {
        match (name, value) {
            ("leader", _) => {}
            ("hint_ms", value) => match value.as_integer() {
                Some(ms @ 0..=60_000) => self.config.options.hint_ms = ms as u32,
                _ => self.wrong(
                    name,
                    "a whole number of milliseconds up to 60000",
                    "60000までの整数（ミリ秒）",
                ),
            },
            ("hints", value) => match value.as_str() {
                Some("always") => self.config.options.hints = Hints::Always,
                Some("away") => self.config.options.hints = Hints::Away,
                Some("off") => self.config.options.hints = Hints::Off,
                _ => self.wrong(
                    name,
                    "\"always\", \"away\" or \"off\"",
                    "\"always\"、\"away\"、\"off\"のどれか",
                ),
            },
            (
                "agents" | "appearance" | "shell" | "sound" | "terminal" | "text",
                Value::Table(table),
            ) => {
                for (key, value) in table {
                    self.setting(&format!("{name}.{key}"), value);
                }
            }
            ("keys", Value::Table(table)) => {
                for (scope, value) in table {
                    self.keys(scope, value);
                }
            }
            ("agents" | "appearance" | "shell" | "sound" | "terminal" | "text" | "keys", _) => self
                .wrong(
                    name,
                    &format!("a section, [{name}]"),
                    &format!("[{name}]というセクション"),
                ),
            _ => self.unknown(name),
        }
    }

    fn setting(&mut self, name: &str, value: &Value) {
        let options = &mut self.config.options;
        match (name, value) {
            ("agents.vim", Value::Boolean(on)) => options.vim = *on,
            ("agents.vim", _) => self.wrong(name, "true or false", "trueかfalse"),
            ("agents.view", value) => match value.as_str() {
                Some("terminal") => options.chat = false,
                Some("chat") => options.chat = true,
                _ => self.wrong(name, "\"terminal\" or \"chat\"", "\"terminal\"か\"chat\""),
            },
            ("appearance.colors", value) => match value.as_str() {
                Some("terminal") => options.colors = Colors::Terminal,
                Some("miniphant") => options.colors = Colors::Own,
                Some(theme) => match themes::find(theme) {
                    Some(family) => options.colors = Colors::Family(family.name.into()),
                    None => self.problem_of(
                        name,
                        format!("There is no theme “{theme}”, so the terminal's colours count."),
                        format!(
                            "「{theme}」というテーマはないため、ターミナルの色を使っています。"
                        ),
                    ),
                },
                None => self.wrong(
                    name,
                    "\"terminal\", \"miniphant\" or the name of a theme",
                    "\"terminal\"、\"miniphant\"、テーマの名前のどれか",
                ),
            },
            ("appearance.opacity", value) => match number(value) {
                Some(opacity) if (0.0..=1.0).contains(&opacity) => {
                    options.opacity = Some(opacity);
                }
                _ => self.wrong(name, "a number from 0 to 1", "0から1までの数"),
            },
            ("appearance.blur", value) => match value.as_integer() {
                Some(radius @ 0..=100) => options.blur = Some(radius as u32),
                _ => self.wrong(name, "a whole number up to 100", "100までの整数"),
            },
            ("appearance.font", Value::String(family)) => {
                options.font = Some(family.clone()).filter(|family| !family.trim().is_empty());
            }
            ("appearance.font", _) => {
                self.wrong(name, "the name of a font", "フォントの名前");
            }
            ("appearance.font_size", value) => match number(value) {
                Some(points) if (SMALLEST..=LARGEST).contains(&points) => {
                    options.font_size = Some(points);
                }
                _ => self.wrong(name, "a number from 6 to 72", "6から72までの数"),
            },
            ("appearance.sidebar", value) => match value.as_str() {
                Some("left") => options.sidebar_right = false,
                Some("right") => options.sidebar_right = true,
                _ => self.wrong(name, "\"left\" or \"right\"", "\"left\"か\"right\""),
            },
            ("appearance.theme", value) => match value.as_str() {
                Some("system") => options.theme = Theme::System,
                Some("light") => options.theme = Theme::Light,
                Some("dark") => options.theme = Theme::Dark,
                _ => self.wrong(
                    name,
                    "\"system\", \"light\" or \"dark\"",
                    "\"system\"、\"light\"、\"dark\"のどれか",
                ),
            },
            ("shell.esc", value) => match value.as_str() {
                Some("normal") => options.shell_esc = true,
                Some("program") => options.shell_esc = false,
                _ => self.wrong(name, "\"normal\" or \"program\"", "\"normal\"か\"program\""),
            },
            ("text.wrap", Value::Boolean(on)) => options.text_wrap = *on,
            ("text.numbers", Value::Boolean(on)) => options.text_numbers = *on,
            ("terminal.window_keys", Value::Boolean(on)) => options.window_keys = *on,
            ("text.wrap" | "text.numbers" | "terminal.window_keys", _) => {
                self.wrong(name, "true or false", "trueかfalse");
            }
            ("sound.waiting", Value::String(path)) => {
                options.sound_waiting = Some(path.clone()).filter(|path| !path.is_empty());
            }
            ("sound.done", Value::String(path)) => {
                options.sound_done = Some(path.clone()).filter(|path| !path.is_empty());
            }
            ("sound.waiting" | "sound.done", _) => {
                self.wrong(name, "the path of a file", "ファイルのパス")
            }
            _ => self.unknown(name),
        }
    }

    fn keys(&mut self, scope: &str, value: &Value) {
        let section = format!("keys.{scope}");
        if !matches!(scope, "normal" | "always" | "reading") {
            return self.unknown(&section);
        }
        let Value::Table(table) = value else {
            return self.wrong(
                &section,
                &format!("a section, [{section}]"),
                &format!("[{section}]というセクション"),
            );
        };
        for (written, command) in table {
            let Some(bound) = self.bound(&section, written, command) else {
                continue;
            };
            match scope {
                "normal" => &mut self.config.normal,
                "always" => &mut self.config.always,
                _ => &mut self.config.reading,
            }
            .push(bound);
        }
    }

    fn bound(&mut self, section: &str, written: &str, command: &Value) -> Option<Bound> {
        let keys = match key::read(written, Some(self.config.leader)) {
            Ok(keys) => keys,
            Err(piece) => {
                self.problem(
                    format!("[{section}] “{written}”: “{piece}” is not a key."),
                    format!("[{section}]「{written}」: 「{piece}」というキーはありません。"),
                );
                return None;
            }
        };
        if section == "keys.always" && !keys[0].is_chord() {
            self.problem(
                format!("[{section}] “{written}” must start with Ctrl, Alt, Cmd or a function key, or it could not be typed any more."),
                format!("[{section}]「{written}」はCtrl、Alt、Cmd、ファンクションキーのどれかで始めてください。そうしないと文字を入力できなくなります。"),
            );
            return None;
        }
        let Some(name) = command.as_str() else {
            self.problem(
                format!("[{section}] “{written}” must have the name of a command in quotes."),
                format!(
                    "[{section}]「{written}」にはコマンドの名前を引用符で囲んで書いてください。"
                ),
            );
            return None;
        };
        if name.is_empty() {
            return Some((keys, None));
        }
        let Some(spec) = command::find(name) else {
            self.problem(
                format!("[{section}] “{written}”: there is no command “{name}”."),
                format!("[{section}]「{written}」: 「{name}」というコマンドはありません。"),
            );
            return None;
        };
        Some((keys, Some(spec.name)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn good(text: &str) -> Config {
        let (config, problems) = read(text, false);
        assert_eq!(problems, []);
        config.expect("the file is read")
    }

    #[test]
    fn everything_can_be_set() {
        let config = good(
            r#"
            [keys.normal]
            "<leader>wl" = "window.right"
            "<C-w>x" = ""
            [keys.always]
            "cmd+l" = "window.right"
            [keys.reading]
            "J" = "read.next_message"
            [agents]
            vim = false
            view = "terminal"
            [appearance]
            colors = "rose pine"
            theme = "dark"
            opacity = 0.85
            blur = 20
            font = "PlemolJP"
            font_size = 13
            sidebar = "right"
            [shell]
            esc = "program"
            [text]
            wrap = true
            numbers = false
            [terminal]
            window_keys = true
            [sound]
            waiting = "~/a.mp3"
            "#,
        );
        assert_eq!(
            config.options,
            Options {
                hint_ms: 200,
                hints: Hints::Always,
                vim: false,
                chat: false,
                shell_esc: false,
                text_wrap: true,
                text_numbers: false,
                window_keys: true,
                sound_waiting: Some("~/a.mp3".into()),
                sound_done: None,
                colors: Colors::Family("Rosé Pine".into()),
                theme: Theme::Dark,
                opacity: Some(0.85),
                blur: Some(20),
                font: Some("PlemolJP".into()),
                font_size: Some(13.0),
                sidebar_right: true,
            }
        );
        assert_eq!(config.normal.len(), 2);
        assert_eq!(config.normal[0].1, None);
        assert_eq!(key::written(&config.normal[1].0), "<Space>wl");
        assert_eq!(key::written(&config.always[0].0), "<D-l>");
        assert_eq!(
            config.reading,
            [(vec!['J'.into()], Some("read.next_message"))]
        );
    }

    #[test]
    fn the_leader_counts_for_all_keys_wherever_it_stands() {
        let config = good("[keys.normal]\n\"<leader>x\" = \"tab.new\"\n");
        assert_eq!(key::written(&config.normal[0].0), "<Space>x");
        let config = good("leader = \"ctrl+a\"\n[keys.normal]\n\"<leader>x\" = \"tab.new\"\n");
        assert_eq!(key::written(&config.normal[0].0), "<C-a>x");
    }

    #[test]
    fn the_template_changes_nothing_and_shows_the_defaults() {
        assert_eq!(good(TEMPLATE), Config::default());
        let written: String = TEMPLATE
            .lines()
            .map(|line| match line.strip_prefix("# ") {
                Some(setting) if setting.contains(" = ") => format!("{setting}\n"),
                _ => format!("{line}\n"),
            })
            .collect();
        let config = good(&written);
        // Where nothing or the terminal decides there is only an example.
        let others = Options {
            sound_waiting: None,
            sound_done: None,
            opacity: None,
            blur: None,
            font: None,
            font_size: None,
            ..config.options
        };
        assert_eq!(others, Options::default());
        assert_eq!(config.leader, ' '.into());
        assert_eq!(config.normal.len(), 2);
    }

    #[test]
    fn what_is_wrong_is_told_and_the_rest_counts() {
        let (config, problems) = read(
            r#"
            hint_ms = "soon"
            colour = "blue"
            leader = "space bar"
            [agents]
            vim = false
            view = "window"
            [keys.normal]
            "<leader>x" = "window.explode"
            "<foo>" = "tab.new"
            "<leader>y" = "tab.new"
            [keys.always]
            "x" = "tab.new"
            [keys.insert]
            "#,
            false,
        );
        let config = config.expect("the file is read");
        assert_eq!(config.options.hint_ms, 200);
        assert!(!config.options.vim);
        assert_eq!(config.normal.len(), 1);
        assert_eq!(config.always, []);
        for part in [
            "“hint_ms” must be a whole number",
            "no setting “colour”",
            "“leader” must be one key",
            "“agents.view” must be",
            "no command “window.explode”",
            "“<foo>” is not a key",
            "“x” must start with Ctrl",
            "no setting “keys.insert”",
        ] {
            assert!(
                problems.iter().any(|problem| problem.text.contains(part)),
                "{part} is missing in {problems:#?}"
            );
        }
        assert_eq!(problems.len(), 8);
    }

    #[test]
    fn a_file_that_is_no_toml_says_where() {
        let (config, problems) = read("leader = \"space\"\n[agents\nvim = true\n", true);
        assert_eq!(config, None);
        assert_eq!(problems.len(), 1);
        assert!(problems[0].text.contains("2行目"), "{problems:?}");
    }
}
