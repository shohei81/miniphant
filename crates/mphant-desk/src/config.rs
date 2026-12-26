//! The user's configuration file, `~/.config/miniphant/config.toml`
//! (`$XDG_CONFIG_HOME/miniphant/config.toml`), the same for both apps.
//!
//! ```toml
//! leader = "space"          # any key, or a chord such as "ctrl+a"
//! hint_ms = 400             # how long to hesitate before the hints show
//!
//! [agents]
//! vim = true                # Vim's modes in the text field, the app's and the agents' own
//! view = "chat"             # or "terminal": how an agent opens
//!
//! [appearance]
//! colors = "terminal"       # your terminal's theme, or "miniphant"
//! theme = "system"          # or "light", "dark"
//!
//! [shell]
//! esc = "normal"            # or "program": <Esc> at a shell's prompt goes to the shell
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

use crate::command;
use crate::key::{self, Key};

/// The file as the app writes it for a user who has none yet: every setting
/// with its default, commented out, so that it changes nothing.
pub const TEMPLATE: &str = include_str!("config.toml");

/// What the file says, defaults filled in, apart from the keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    /// How long the user hesitates before the hints show, in milliseconds.
    pub hint_ms: u32,
    /// Whether agents start with their text field's Vim mode on, and the
    /// app's own field has one.
    pub vim: bool,
    /// Whether an agent opens as a conversation.
    pub chat: bool,
    /// Whether `<Esc>` at a shell's prompt gives the keyboard to the app.
    pub shell_esc: bool,
    /// Files to play, as written, `~` included.
    pub sound_waiting: Option<String>,
    pub sound_done: Option<String>,
    /// Take the colours of the user's terminal when it has a theme, rather
    /// than Miniphant's own.
    pub terminal_colors: bool,
    pub theme: Theme,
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
            hint_ms: 400,
            vim: true,
            chat: true,
            shell_esc: true,
            sound_waiting: None,
            sound_done: None,
            terminal_colors: true,
            theme: Theme::System,
        }
    }
}

/// A key binding of the file: a command, or none when it takes a default
/// away.
pub(crate) type Bound = (Vec<Key>, Option<&'static str>);

/// All the file says.
#[derive(Debug, Clone, PartialEq, Eq)]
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

/// Reads the file. None when it is no TOML at all; the sentences say what is
/// wrong either way.
pub(crate) fn read(text: &str, japanese: bool) -> (Option<Config>, Vec<String>) {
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
    problems: Vec<String>,
    japanese: bool,
}

impl Reader {
    fn problem(&mut self, english: String, japanese: String) {
        self.problems
            .push(if self.japanese { japanese } else { english });
    }

    fn unknown(&mut self, name: &str) {
        self.problem(
            format!("There is no setting “{name}”."),
            format!("「{name}」という設定はありません。"),
        );
    }

    fn wrong(&mut self, name: &str, english: &str, japanese: &str) {
        self.problem(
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
            ("agents" | "appearance" | "shell" | "sound", Value::Table(table)) => {
                for (key, value) in table {
                    self.setting(&format!("{name}.{key}"), value);
                }
            }
            ("keys", Value::Table(table)) => {
                for (scope, value) in table {
                    self.keys(scope, value);
                }
            }
            ("agents" | "appearance" | "shell" | "sound" | "keys", _) => self.wrong(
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
                Some("terminal") => options.terminal_colors = true,
                Some("miniphant") => options.terminal_colors = false,
                _ => self.wrong(
                    name,
                    "\"terminal\" or \"miniphant\"",
                    "\"terminal\"か\"miniphant\"",
                ),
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
        assert_eq!(problems, Vec::<String>::new());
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
            colors = "miniphant"
            theme = "dark"
            [shell]
            esc = "program"
            [sound]
            waiting = "~/a.mp3"
            "#,
        );
        assert_eq!(
            config.options,
            Options {
                hint_ms: 400,
                vim: false,
                chat: false,
                shell_esc: false,
                sound_waiting: Some("~/a.mp3".into()),
                sound_done: None,
                terminal_colors: false,
                theme: Theme::Dark,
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
        let sounds = Options {
            sound_waiting: None,
            sound_done: None,
            ..config.options
        };
        assert_eq!(sounds, Options::default());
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
        assert_eq!(config.options.hint_ms, 400);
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
                problems.iter().any(|problem| problem.contains(part)),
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
        assert!(problems[0].contains("2行目"), "{problems:?}");
    }
}
