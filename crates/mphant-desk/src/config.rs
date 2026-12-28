//! The user's configuration file, `~/.config/miniphant/config.toml`
//! (`$XDG_CONFIG_HOME/miniphant/config.toml`), the same for both apps.
//!
//! ```toml
//! keyboard = "standard"     # or "vim"; without it Vim's, as it was before there were two
//! leader = "space"          # any key, or a chord such as "ctrl+a"
//! hint_ms = 200             # how long to hesitate before the keys that may follow show
//! hints = "always"          # the keys of the moment: or "away", on screens one went to, or "off"
//!
//! [agents]
//! view = "chat"             # or "terminal": how an agent opens
//!
//! [appearance]
//! colors = "miniphant"      # or a theme's name: one of the app's, or a file of the folder themes
//! theme = "system"          # or "light", "dark"
//! opacity = 1.0             # or { light = 1.0, dark = 0.85 }
//! blur = 0
//! font = "monospace"        # or several, "JetBrains Mono, IBM Plex Mono"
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
//! cursor = "block"          # or "bar", "underline"; a program may ask for another
//! cursor_blink = true
//! option_as_alt = "auto"    # on a Mac: or "left", "right", "both", "off"
//! line_height = 1.0         # of what the font has
//! font_features = []        # such as ["-calt", "ss01"]
//! scrollback = 10000        # lines
//!
//! [sound]                   # played when a session waits or is done; none by default
//! waiting = "~/sounds/request.mp3"
//! done = "~/sounds/done.mp3"
//!
//! [keys.normal]             # and insert, visual, text, list, picker, card, as the modes are
//! "<leader>wl" = "window.right"
//! "<C-w>x" = ""             # takes a default away
//! "<leader>r" = ":vs<CR>:New claude<CR>"
//!
//! [keys.terminal]           # everywhere, in an agent's text and in an editor too
//! "cmd+l" = "window.right"
//!
//! [commands]                # of one's own, for the command line
//! Review = ":vs<CR>:New claude<CR>"
//! ```

use toml::Value;

use crate::command::{self, Does, Table};
use crate::key::{self, Key};
use crate::keymap::Map;
use crate::near::nearest;
use crate::themes::Themes;
use crate::{file, settings};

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
    /// Which keys there are. With Vim's the agents start with their text field's
    /// Vim mode on, too.
    pub keyboard: Keyboard,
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
    pub opacity: Opacity,
    /// How far what is behind the ground is blurred; 0 for not at all.
    pub blur: u32,
    /// The family of everything monospaced, or several with commas between
    /// them: what the first lacks is drawn with the next. None as it is usual on
    /// the system, as for the size: [`crate::Desk::look`] has what counts.
    pub font: Option<String>,
    /// In points.
    pub font_size: Option<f64>,
    /// The sidebar stands at the right.
    pub sidebar_right: bool,
    /// The cursor of terminals where a program asks for none of its own.
    pub cursor: Cursor,
    /// None as the system and the program have it.
    pub cursor_blink: Option<bool>,
    /// Which ⌥ is Alt in terminals, on a Mac.
    pub option_as_alt: OptionAsAlt,
    /// Of a line in terminals, times what the font has.
    pub line_height: f64,
    /// Of the terminals' font, as OpenType names them: `-calt`, `ss01`, `cv02=1`.
    pub font_features: Vec<String>,
    /// How many lines above the screen a terminal keeps; none for as many as is
    /// usual with what draws it.
    pub scrollback: Option<u32>,
}

/// The keys the app is worked with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Keyboard {
    /// Neovim's, with its modes. What counts while the file says nothing: a new
    /// file gets the choice of the first start.
    #[default]
    Vim,
    /// Letters are text wherever there is something to write to, and what the
    /// app does has the keys of the system.
    Standard,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Cursor {
    #[default]
    Block,
    Bar,
    Underline,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum OptionAsAlt {
    /// As the layout of the keyboard has it: on an American one ⌥ types nothing
    /// people look for.
    #[default]
    Auto,
    Left,
    Right,
    Both,
    Off,
}

/// How solid the window's ground is, up to 1, while the app is light and while
/// it is dark.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Opacity {
    pub light: f64,
    pub dark: f64,
}

impl Opacity {
    pub(crate) const SOLID: Self = Self::both(1.0);

    pub(crate) const fn both(opacity: f64) -> Self {
        Self {
            light: opacity,
            dark: opacity,
        }
    }

    pub(crate) fn of(self, dark: bool) -> f64 {
        if dark { self.dark } else { self.light }
    }

    /// As the file has it.
    pub(crate) fn written(self) -> String {
        let Self { light, dark } = self;
        if light == dark {
            light.to_string()
        } else {
            format!("{{ light = {light:?}, dark = {dark:?} }}")
        }
    }

    /// A number, or one for each; what is not named is solid.
    fn read(value: &Value) -> Option<Self> {
        let one = |value: &Value| number(value).filter(|part| (0.0..=1.0).contains(part));
        let Value::Table(table) = value else {
            return one(value).map(Self::both);
        };
        let mut read = Self::SOLID;
        for (side, value) in table {
            match side.as_str() {
                "light" => read.light = one(value)?,
                "dark" => read.dark = one(value)?,
                _ => return None,
            }
        }
        Some(read)
    }
}

/// Which colours the apps and their terminals have.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Colors {
    /// Miniphant's own.
    #[default]
    Own,
    /// A family of themes by its name: one of the user's own, or one that ships
    /// with the apps.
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
            keyboard: Keyboard::Vim,
            chat: true,
            shell_esc: true,
            text_wrap: false,
            text_numbers: true,
            window_keys: false,
            sound_waiting: None,
            sound_done: None,
            colors: Colors::Own,
            theme: Theme::System,
            opacity: Opacity::SOLID,
            blur: 0,
            font: None,
            font_size: None,
            sidebar_right: false,
            cursor: Cursor::Block,
            cursor_blink: None,
            option_as_alt: OptionAsAlt::Auto,
            line_height: 1.0,
            font_features: Vec::new(),
            scrollback: None,
        }
    }
}

/// What `font_size` can be.
pub(crate) const SMALLEST: f64 = 6.0;
pub(crate) const LARGEST: f64 = 72.0;
/// What `line_height` and `scrollback` can be.
pub(crate) const LOWEST: f64 = 0.8;
pub(crate) const TALLEST: f64 = 2.0;
pub(crate) const MOST_LINES: u32 = 1_000_000;

/// A feature of a font as OpenType has it: four letters or digits, on, off or
/// set to a number.
pub(crate) fn is_feature(text: &str) -> bool {
    let name = text.strip_prefix(['+', '-']).unwrap_or(text);
    let (name, value) = name.split_once('=').unwrap_or((name, "1"));
    let is_name = name.len() == 4 && name.bytes().all(|byte| byte.is_ascii_alphanumeric());
    is_name && value.parse::<u16>().is_ok()
}

fn number(value: &Value) -> Option<f64> {
    value
        .as_float()
        .or_else(|| value.as_integer().map(|whole| whole as f64))
}

/// All the file says.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Config {
    pub options: Options,
    pub leader: Key,
    /// In the order they stand.
    pub keys: Vec<Map>,
    /// The user's own commands: a name, and the line it stands for.
    pub commands: Vec<(String, String)>,
    /// The keyboard is the standard one because the file has `vim = false`, as
    /// it was written before.
    pub without_vim: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            options: Options::default(),
            leader: ' '.into(),
            keys: Vec::new(),
            commands: Vec::new(),
            without_vim: false,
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
    /// Where it stands in the file, counted from 1.
    pub line: usize,
    /// The names of what is wrong there, from the outermost.
    at: Vec<String>,
}

/// Reads the file. None when it is no TOML at all; the sentences say what is
/// wrong either way, in the order of the file. What is wrong stays as it was
/// `before`.
pub(crate) fn read(
    text: &str,
    before: &Config,
    themes: &Themes,
    japanese: bool,
) -> (Option<Config>, Vec<Problem>) {
    let table: toml::Table = match text.parse() {
        Ok(table) => table,
        Err(error) => {
            let error: toml::de::Error = error;
            let line = error
                .span()
                .and_then(|span| text.get(..span.start))
                .map_or(1, |before| before.matches('\n').count() + 1);
            let text = if japanese {
                "「名前 = 値」か「[セクション]」の形で書いてください。"
            } else {
                "Write “name = value” or “[section]”."
            };
            let problem = Problem {
                key: String::new(),
                text: text.into(),
                line,
                at: Vec::new(),
            };
            return (None, vec![problem]);
        }
    };
    let mut reader = Reader {
        config: Config::default(),
        before,
        themes,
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
    if !table.contains_key("keyboard") && reader.config.without_vim {
        reader.config.options.keyboard = Keyboard::Standard;
    } else {
        reader.config.without_vim = false;
    }
    reader.keep_needed();
    let Reader {
        config,
        mut problems,
        ..
    } = reader;
    let line = file::lines_of(text);
    for problem in &mut problems {
        problem.line = line(&problem.at);
    }
    problems.sort_by_key(|problem| problem.line);
    (Some(config), problems)
}

struct Reader<'a> {
    config: Config,
    before: &'a Config,
    themes: &'a Themes,
    problems: Vec<Problem>,
    japanese: bool,
}

impl Reader<'_> {
    fn problem(&mut self, at: &[&str], english: String, japanese: String) {
        self.problems.push(Problem {
            key: String::new(),
            text: if self.japanese { japanese } else { english },
            line: 1,
            at: at.iter().map(|name| (*name).into()).collect(),
        });
    }

    /// A setting's value is wrong: it stays what it was.
    fn problem_of(&mut self, key: &str, english: String, japanese: String) {
        self.keep(key);
        self.problem(&key.split('.').collect::<Vec<_>>(), english, japanese);
        if let Some(problem) = self.problems.last_mut() {
            problem.key = key.into();
        }
    }

    /// What is wrong with what a setting names, in words that are there already.
    fn told(&mut self, key: &str, why: &str) {
        self.problem(&key.split('.').collect::<Vec<_>>(), why.into(), why.into());
        if let Some(problem) = self.problems.last_mut() {
            problem.key = key.into();
        }
    }

    fn unknown(&mut self, at: &[&str]) {
        let name = at.join(".");
        let known = settings::keys().chain([settings::IN_THE_FILE]);
        let near = nearest(&name, known.map(str::to_owned));
        let (english, japanese) = match near {
            Some(near) => (
                format!("Did you mean “{near}”? It says “{name}”."),
                format!("「{near}」のことですか？「{name}」とあります。"),
            ),
            None => (
                format!("Take a name from the settings in place of “{name}”."),
                format!("「{name}」の代わりに、設定にある名前を書いてください。"),
            ),
        };
        self.problem(at, english, japanese);
    }

    /// Takes a setting, or all of a section, from before.
    fn keep(&mut self, key: &str) {
        let (now, before) = (&mut self.config.options, &self.before.options);
        match key {
            "leader" => self.config.leader = self.before.leader,
            "keyboard" => now.keyboard = before.keyboard,
            "hint_ms" => now.hint_ms = before.hint_ms,
            "hints" => now.hints = before.hints,
            "agents.view" => now.chat = before.chat,
            "appearance.colors" => now.colors.clone_from(&before.colors),
            "appearance.theme" => now.theme = before.theme,
            "appearance.opacity" => now.opacity = before.opacity,
            "appearance.blur" => now.blur = before.blur,
            "appearance.font" => now.font.clone_from(&before.font),
            "appearance.font_size" => now.font_size = before.font_size,
            "appearance.sidebar" => now.sidebar_right = before.sidebar_right,
            "shell.esc" => now.shell_esc = before.shell_esc,
            "text.wrap" => now.text_wrap = before.text_wrap,
            "text.numbers" => now.text_numbers = before.text_numbers,
            "terminal.window_keys" => now.window_keys = before.window_keys,
            "terminal.cursor" => now.cursor = before.cursor,
            "terminal.cursor_blink" => now.cursor_blink = before.cursor_blink,
            "terminal.option_as_alt" => now.option_as_alt = before.option_as_alt,
            "terminal.line_height" => now.line_height = before.line_height,
            "terminal.font_features" => now.font_features.clone_from(&before.font_features),
            "terminal.scrollback" => now.scrollback = before.scrollback,
            "sound.waiting" => now.sound_waiting.clone_from(&before.sound_waiting),
            "sound.done" => now.sound_done.clone_from(&before.sound_done),
            "keys" => self.config.keys.clone_from(&self.before.keys),
            "commands" => self.config.commands.clone_from(&self.before.commands),
            _ => match key.split_once('.') {
                Some(("commands", name)) => {
                    let mut known = self.before.commands.iter();
                    let known = known.find(|(known, _)| known == name);
                    self.config.commands.extend(known.cloned());
                }
                Some(("keys", scope)) => {
                    let mode = Table::named(scope);
                    let known = self.before.keys.iter();
                    let known = known.filter(|(of, ..)| Some(*of) == mode);
                    self.config.keys.extend(known.cloned());
                }
                Some(_) => {}
                None => {
                    let section = format!("{key}.");
                    for key in settings::keys().filter(|key| key.starts_with(&section)) {
                        self.keep(key);
                    }
                }
            },
        }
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
            ("keyboard", value) => match value.as_str() {
                Some("vim") => self.config.options.keyboard = Keyboard::Vim,
                Some("standard") => self.config.options.keyboard = Keyboard::Standard,
                _ => self.wrong(name, "\"standard\" or \"vim\"", "\"standard\"か\"vim\""),
            },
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
            ("commands", Value::Table(table)) => {
                for (name, line) in table {
                    self.command(name, line);
                }
            }
            ("keys", Value::Table(table)) => {
                for (scope, value) in table {
                    self.keys(scope, value);
                }
            }
            (
                "agents" | "appearance" | "shell" | "sound" | "terminal" | "text" | "commands"
                | "keys",
                _,
            ) => self.wrong(
                name,
                &format!("a section, [{name}]"),
                &format!("[{name}]というセクション"),
            ),
            _ => self.unknown(&[name]),
        }
    }

    fn setting(&mut self, name: &str, value: &Value) {
        let options = &mut self.config.options;
        match (name, value) {
            // It was the only choice of keys before.
            ("agents.vim", Value::Boolean(on)) => self.config.without_vim = !on,
            ("agents.vim", _) => self.wrong(name, "true or false", "trueかfalse"),
            ("agents.view", value) => match value.as_str() {
                Some("terminal") => options.chat = false,
                Some("chat") => options.chat = true,
                _ => self.wrong(name, "\"terminal\" or \"chat\"", "\"terminal\"か\"chat\""),
            },
            ("appearance.colors", value) => match value.as_str() {
                Some("miniphant") => options.colors = Colors::Own,
                // What the app wore of itself before it had files of its own.
                Some("terminal") => self.problem_of(
                    name,
                    ":Import brings the theme of your terminal, in place of “terminal”.".into(),
                    ":Import で使っているターミナルのテーマを取り込めます。「terminal」の代わりに名前が入ります。".into(),
                ),
                Some(theme) => match (self.themes.name(theme), self.themes.broken(theme)) {
                    (Some(known), None) => options.colors = Colors::Family(known.into()),
                    // As it was before the mistake.
                    (Some(known), Some(why)) => {
                        options.colors = Colors::Family(known.into());
                        self.told(name, why);
                    }
                    (None, Some(why)) => {
                        self.keep(name);
                        self.told(name, why);
                    }
                    (None, None) => self.problem_of(
                        name,
                        format!("Take a theme from the settings in place of “{theme}”."),
                        format!("「{theme}」の代わりに、設定にあるテーマの名前を書いてください。"),
                    ),
                },
                None => self.wrong(
                    name,
                    "\"miniphant\" or the name of a theme",
                    "\"miniphant\"かテーマの名前",
                ),
            },
            ("appearance.opacity", value) => match Opacity::read(value) {
                Some(opacity) => options.opacity = opacity,
                None => self.wrong(
                    name,
                    "a number from 0 to 1, or { light = 1.0, dark = 0.85 }",
                    "0から1までの数か、{ light = 1.0, dark = 0.85 } の形",
                ),
            },
            ("appearance.blur", value) => match value.as_integer() {
                Some(radius @ 0..=100) => options.blur = radius as u32,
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
            ("terminal.cursor_blink", Value::Boolean(on)) => options.cursor_blink = Some(*on),
            (
                "text.wrap" | "text.numbers" | "terminal.window_keys" | "terminal.cursor_blink",
                _,
            ) => {
                self.wrong(name, "true or false", "trueかfalse");
            }
            ("terminal.cursor", value) => match value.as_str() {
                Some("block") => options.cursor = Cursor::Block,
                Some("bar") => options.cursor = Cursor::Bar,
                Some("underline") => options.cursor = Cursor::Underline,
                _ => self.wrong(
                    name,
                    "\"block\", \"bar\" or \"underline\"",
                    "\"block\"、\"bar\"、\"underline\"のどれか",
                ),
            },
            ("terminal.option_as_alt", value) => match value.as_str() {
                Some("auto") => options.option_as_alt = OptionAsAlt::Auto,
                Some("left") => options.option_as_alt = OptionAsAlt::Left,
                Some("right") => options.option_as_alt = OptionAsAlt::Right,
                Some("both") => options.option_as_alt = OptionAsAlt::Both,
                Some("off") => options.option_as_alt = OptionAsAlt::Off,
                _ => self.wrong(
                    name,
                    "\"auto\", \"left\", \"right\", \"both\" or \"off\"",
                    "\"auto\"、\"left\"、\"right\"、\"both\"、\"off\"のどれか",
                ),
            },
            ("terminal.line_height", value) => match number(value) {
                Some(height) if (LOWEST..=TALLEST).contains(&height) => {
                    options.line_height = height;
                }
                _ => self.wrong(name, "a number from 0.8 to 2", "0.8から2までの数"),
            },
            ("terminal.font_features", value) => {
                let all = value.as_array().map(|all| {
                    let all = all
                        .iter()
                        .map(|one| one.as_str().filter(|one| is_feature(one)));
                    all.map(|one| one.map(Into::into)).collect()
                });
                match all {
                    Some(Some(all)) => options.font_features = all,
                    _ => self.wrong(
                        name,
                        "a list such as [\"-calt\", \"ss01\"]",
                        "[\"-calt\", \"ss01\"]のようなリスト",
                    ),
                }
            }
            ("terminal.scrollback", value) => match value.as_integer() {
                Some(lines) if (0..=i64::from(MOST_LINES)).contains(&lines) => {
                    options.scrollback = Some(lines as u32);
                }
                _ => self.wrong(
                    name,
                    "a whole number of lines up to 1000000",
                    "1000000までの整数（行数）",
                ),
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
            _ => self.unknown(&name.split('.').collect::<Vec<_>>()),
        }
    }

    fn keys(&mut self, scope: &str, value: &Value) {
        let section = format!("keys.{scope}");
        let Some(mode) = Table::named(scope) else {
            return self.problem(
                &["keys", scope],
                format!("Take [keys.normal], [keys.insert] or [keys.always] in place of [{section}]."),
                format!(
                    "[{section}] の代わりに [keys.normal]、[keys.insert]、[keys.always] などを使ってください。"
                ),
            );
        };
        let Value::Table(table) = value else {
            return self.wrong(
                &section,
                &format!("a section, [{section}]"),
                &format!("[{section}]というセクション"),
            );
        };
        for (written, does) in table {
            if let Some(map) = self.map(&section, mode, written, does) {
                self.config.keys.push(map);
            }
        }
    }

    fn map(&mut self, section: &str, mode: Table, written: &str, does: &Value) -> Option<Map> {
        let at = ["keys", mode.name(), written];
        let keys = match key::read(written, Some(self.config.leader)) {
            Ok(keys) => keys,
            Err(piece) => {
                self.problem(
                    &at,
                    format!("[{section}] “{written}”: write “{piece}” as in “<C-w>v” or “<F5>”."),
                    format!(
                        "[{section}]「{written}」: 「{piece}」は「<C-w>v」や「<F5>」のように書いてください。"
                    ),
                );
                return None;
            }
        };
        if let Some(problem) = refused(mode, &keys) {
            let (english, japanese) = problem.words();
            self.problem(
                &at,
                format!("[{section}] “{written}” {english}"),
                format!("[{section}]「{written}」{japanese}"),
            );
            return None;
        }
        let mut known = self.before.keys.iter();
        let known = known.find(|(of, before, _)| (*of, before) == (mode, &keys));
        let Some(does) = does.as_str() else {
            self.problem(
                &at,
                format!("[{section}] “{written}” must have the name of a command, a line or keys, in quotes."),
                format!(
                    "[{section}]「{written}」にはコマンドの名前、コマンドライン、キーのどれかを引用符で囲んで書いてください。"
                ),
            );
            return known.cloned();
        };
        match Does::read(does, self.config.leader) {
            Ok(does) => Some((mode, keys, does)),
            Err(name) => {
                self.problem(
                    &at,
                    format!("[{section}] “{written}”: take a command from :help in place of “{name}”."),
                    format!(
                        "[{section}]「{written}」: 「{name}」の代わりに :help にあるコマンドを書いてください。"
                    ),
                );
                known.cloned()
            }
        }
    }

    fn command(&mut self, name: &str, line: &Value) {
        let Some(line) = line.as_str().filter(|line| !line.trim().is_empty()) else {
            return self.wrong(
                &format!("commands.{name}"),
                "a line such as \":vs<CR>\"",
                "\":vs<CR>\"のようなコマンドライン",
            );
        };
        if !is_command_name(name) {
            return self.problem(
                &["commands", name],
                format!("[commands] “{name}” must begin with a capital and have letters alone."),
                format!("[commands]「{name}」は大文字で始まる英字だけの名前にしてください。"),
            );
        }
        self.config.commands.push((name.into(), line.into()));
    }

    /// What must stay possible keeps its key when the file leaves none for it.
    fn keep_needed(&mut self) {
        let all = &self.config.keys;
        let lost = all
            .iter()
            .enumerate()
            .filter_map(|(at, map)| Some((at, needed(all, map)?)));
        let lost: Vec<_> = lost.collect();
        for (at, command) in lost.into_iter().rev() {
            let (mode, keys, _) = self.config.keys.remove(at);
            let keys = key::written(&keys);
            let what = |japanese| command::find(command).map_or("", |spec| spec.title(japanese));
            self.problem(
                &["keys", mode.name()],
                format!(
                    "[keys.{}] Before “{keys}” can change, give another key to: {}.",
                    mode.name(),
                    what(false)
                ),
                format!(
                    "[keys.{}]「{keys}」を変えるには、先に「{}」へ別のキーを割り当ててください。",
                    mode.name(),
                    what(true)
                ),
            );
        }
    }
}

/// Why keys cannot be bound in a mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// They would take a character away from what is typed.
    Text,
    /// Only one key at a time counts there.
    Several,
}

impl Refusal {
    pub fn words(self) -> (&'static str, &'static str) {
        match self {
            Self::Text => (
                "must start with Ctrl, Alt, Cmd or a function key: the others are for typing.",
                "はCtrl、Alt、Cmd、ファンクションキーのどれかで始めてください。ほかのキーは文字の入力に使います。",
            ),
            Self::Several => ("must be one key.", "に使えるキーは1つだけです。"),
        }
    }
}

/// What would have no key any more if these did something else in this mode.
pub(crate) fn needed(all: &[Map], (mode, keys, does): &Map) -> Option<&'static str> {
    let mut needed = command::NEEDED.iter();
    let (_, _, command) = needed
        .find(|(table, written, _)| table == mode && key::parse(written).as_ref() == Some(keys))?;
    let runs = |does: &Does| *does == Does::Command(command);
    let has_other = all
        .iter()
        .any(|(table, other, does)| table == mode && other != keys && runs(does));
    (!runs(does) && !has_other).then_some(command)
}

pub(crate) fn refused(mode: Table, keys: &[Key]) -> Option<Refusal> {
    let is_text = keys[0].text().is_some();
    match mode {
        Table::Terminal if !keys[0].is_chord() => Some(Refusal::Text),
        // `jk` can still be typed slowly, a letter alone not at all.
        Table::Insert if is_text && keys.len() == 1 => Some(Refusal::Text),
        Table::Picker if is_text => Some(Refusal::Text),
        Table::Picker | Table::Card if keys.len() > 1 => Some(Refusal::Several),
        _ => None,
    }
}

/// As Vim has it for those of one's own.
pub(crate) fn is_command_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_uppercase())
        && name.chars().all(|c| c.is_ascii_alphabetic())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn good(text: &str) -> Config {
        let (config, problems) = read(text, &Config::default(), &Themes::default(), false);
        assert_eq!(problems, []);
        config.expect("the file is read")
    }

    #[test]
    fn everything_can_be_set() {
        let config = good(
            r#"
            keyboard = "standard"
            [keys.normal]
            "<leader>wl" = "window.right"
            "<C-w>x" = ""
            [keys.always]
            "cmd+l" = "window.right"
            [keys.reading]
            "J" = "read.next_message"
            [agents]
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
            cursor = "bar"
            cursor_blink = false
            option_as_alt = "left"
            line_height = 1.2
            font_features = ["-calt", "ss01", "cv02=1"]
            scrollback = 50000
            [sound]
            waiting = "~/a.mp3"
            "#,
        );
        assert_eq!(
            config.options,
            Options {
                hint_ms: 200,
                hints: Hints::Always,
                keyboard: Keyboard::Standard,
                chat: false,
                shell_esc: false,
                text_wrap: true,
                text_numbers: false,
                window_keys: true,
                sound_waiting: Some("~/a.mp3".into()),
                sound_done: None,
                colors: Colors::Family("Rosé Pine".into()),
                theme: Theme::Dark,
                opacity: Opacity::both(0.85),
                blur: 20,
                font: Some("PlemolJP".into()),
                font_size: Some(13.0),
                sidebar_right: true,
                cursor: Cursor::Bar,
                cursor_blink: Some(false),
                option_as_alt: OptionAsAlt::Left,
                line_height: 1.2,
                font_features: vec!["-calt".into(), "ss01".into(), "cv02=1".into()],
                scrollback: Some(50_000),
            }
        );
        let written: Vec<_> = config
            .keys
            .iter()
            .map(|(table, keys, does)| (table.name(), key::written(keys), does.written()))
            .collect();
        let written: Vec<_> = written.iter().map(|(a, b, c)| (*a, &**b, &**c)).collect();
        // Sections of before are those that took their place.
        assert_eq!(
            written,
            [
                ("terminal", "<D-l>", "window.right"),
                ("normal", "<C-w>x", ""),
                ("normal", "<Space>wl", "window.right"),
                ("text", "J", "read.next_message"),
            ]
        );
    }

    #[test]
    fn the_leader_counts_for_all_keys_wherever_it_stands() {
        let config = good("[keys.normal]\n\"<leader>x\" = \"tab.new\"\n");
        assert_eq!(key::written(&config.keys[0].1), "<Space>x");
        let config = good("leader = \"ctrl+a\"\n[keys.normal]\n\"<leader>x\" = \"tab.new\"\n");
        assert_eq!(key::written(&config.keys[0].1), "<C-a>x");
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
            opacity: Opacity::SOLID,
            blur: 0,
            font: None,
            font_size: None,
            cursor_blink: None,
            scrollback: None,
            ..config.options
        };
        assert_eq!(others, Options::default());
        assert_eq!(config.leader, ' '.into());
        assert_eq!(config.keys.len(), 8);
    }

    #[test]
    fn who_has_miniphant_already_keeps_the_keys_he_has() {
        let keyboard = |text: &str| {
            let config = good(text);
            (config.options.keyboard, config.without_vim)
        };
        assert_eq!(keyboard(""), (Keyboard::Vim, false));
        assert_eq!(keyboard("[agents]\nvim = true\n"), (Keyboard::Vim, false));
        // The one choice there was before.
        let without = "[agents]\nvim = false\n";
        assert_eq!(keyboard(without), (Keyboard::Standard, true));
        for (now, keyboard_now) in [("vim", Keyboard::Vim), ("standard", Keyboard::Standard)] {
            let both = format!("keyboard = \"{now}\"\n{without}");
            assert_eq!(keyboard(&both), (keyboard_now, false));
        }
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
            [keys.pending]
            "#,
            &Config::default(),
            &Themes::default(),
            false,
        );
        let config = config.expect("the file is read");
        assert_eq!(config.options.hint_ms, 200);
        assert_eq!(config.options.keyboard, Keyboard::Standard);
        assert_eq!(config.keys.len(), 1);
        for part in [
            "“hint_ms” must be a whole number",
            "in place of “colour”",
            "“leader” must be one key",
            "“agents.view” must be",
            "in place of “window.explode”",
            "write “<foo>” as in",
            "“x” must start with Ctrl",
            "in place of [keys.pending]",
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
        let text = "leader = \"space\"\n[agents\nvim = true\n";
        let (config, problems) = read(text, &Config::default(), &Themes::default(), true);
        assert_eq!(config, None);
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].line, 2);
    }
}
