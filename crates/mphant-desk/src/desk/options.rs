//! The settings and how the app looks: what the configuration file says, and
//! changing it from the app.

use super::Desk;
use crate::config::{self, Options, Problem, TEMPLATE};
use crate::file::{self, Refused};
use crate::palette::{Look, UsualFont, look};
use crate::picker::now;
use crate::settings::{self, Now, Setting, SettingValue, Settings};
use crate::themes::{ThemeFile, Themes};
use crate::{Effect, Response};

/// The configuration file as it was last read or written.
#[derive(Debug, Default)]
pub(super) struct Written {
    pub text: String,
    problems: Vec<Problem>,
    /// It is no TOML: what it said before still counts.
    broken: bool,
}

/// What was told once to those whose file says `vim = false`.
const WITHOUT_VIM: &str = "vim = false";

/// A setting that is tried out.
#[derive(Debug)]
pub(super) struct Preview {
    key: String,
    value: SettingValue,
    options: Options,
    /// It is what the `:` line would do, and ends with it.
    pub in_line: bool,
}

impl Preview {
    pub fn value(&self) -> &SettingValue {
        &self.value
    }
}

/// Opens the file `$0` at the line `$1` in the user's editor, or in one there is,
/// each with the line as it takes it. For `sh`, without a quote of its own kind.
const EDIT: &str = r#"e=${VISUAL:-$EDITOR};
[ "$e" ] || for e in nvim vim vi nano code zed subl "open -t" xdg-open; do
command -v ${e%% *} >/dev/null && break; done;
p=${e%% *};
case ${p##*/} in
code*|codium|cursor|windsurf) $e --goto "$0:$1";;
zed*|subl|hx|helix) $e "$0:$1";;
mate|idea|*storm|rustrover|goland|clion) $e --line "$1" "$0";;
open|xdg-open) $e "$0";;
*) $e "+$1" "$0";; esac"#;

impl Desk {
    /// Takes the user's configuration file and says, a sentence each, what
    /// in it is wrong; that keeps its default, the rest counts. A file that
    /// cannot be read at all changes nothing.
    pub fn configure(&mut self, toml: &str) -> Vec<String> {
        let (config, problems) = config::read(toml, &self.config, &self.themes, self.japanese);
        let said = problems.iter().map(|one| self.told_mistake(one)).collect();
        self.written = Written {
            text: toml.into(),
            problems,
            broken: config.is_none(),
        };
        if let Some(config) = config {
            self.config = config;
            self.map_keys();
            self.tidy();
        }
        if self.config.without_vim && !self.told.contains_key(WITHOUT_VIM) {
            self.told.insert(WITHOUT_VIM.into(), now() / (24 * 60 * 60));
            self.say_keyboard();
        }
        self.say_mistakes();
        // What is tried out stays so over what the file says now.
        if let Some(before) = self.preview.take() {
            self.try_out(&before.key, before.value, before.in_line);
        }
        said
    }

    /// Takes the files of the folder with the user's own themes, and the
    /// configuration file once more, which may name one of them.
    pub fn set_themes(&mut self, files: &[ThemeFile]) -> Vec<String> {
        self.themes = Themes::read(files, &self.themes, self.japanese);
        let text = std::mem::take(&mut self.written.text);
        self.configure(&text)
    }

    /// To be called once the configuration file was read. Where the app never ran
    /// before, the keyboard is the standard one unless the user chooses another;
    /// who has it already, or a file for it, keeps the keys he has.
    pub fn first_start(&mut self) -> Response {
        let mut out = Vec::new();
        if self.is_new && self.written.text.trim().is_empty() {
            self.write_setting("keyboard", &SettingValue::Text("standard".into()), &mut out);
        }
        self.respond(true, out)
    }

    pub(super) fn change_keyboard(&mut self, out: &mut Vec<Effect>) {
        let other = if self.is_vim() { "standard" } else { "vim" };
        self.write_setting("keyboard", &SettingValue::Text(other.into()), out);
        self.say_keyboard();
    }

    /// Which keys there are now, and where they stand.
    fn say_keyboard(&mut self) {
        let text = if self.is_vim() {
            self.tr(
                "The keys are Vim's now: {keys} lists them",
                "Vimのキー操作になりました。一覧は {keys} で確認できます",
            )
        } else {
            self.tr(
                "The keyboard is the standard one now: {keys} lists its keys",
                "標準のキー操作になりました。一覧は {keys} で確認できます",
            )
        };
        self.propose("help.keys", text);
    }

    /// A mistake with its line.
    fn told_mistake(&self, problem: &Problem) -> String {
        let line = self.tr("Line {}: ", "{}行目: ");
        line.replace("{}", &problem.line.to_string()) + &problem.text
    }

    /// Where the configuration file is, for an editor.
    pub fn set_config_file(&mut self, path: &str) {
        self.config_file = path.into();
    }

    /// Names the first mistake in the file, and what opens it there.
    fn say_mistakes(&mut self) {
        let Some(first) = self.written.problems.first() else {
            return;
        };
        let more = self.written.problems.len() - 1;
        let more = match (more, self.japanese) {
            (0, _) => String::new(),
            (more, true) => format!("（ほか{more}件）"),
            (more, false) => format!(" (and {more} more)"),
        };
        let text = self
            .tr(
                "{keys} opens config.toml at line {line}{more}: {why}",
                "{keys} で config.toml の{line}行目を開けます{more}: {why}",
            )
            .replace("{line}", &first.line.to_string())
            .replace("{more}", &more)
            .replace("{why}", &first.text);
        self.propose("app.config", &text);
        if let Some((message, _)) = &mut self.message {
            message.error = true;
        }
    }

    /// Opens the file: at its first mistake in the user's editor, where a shell on
    /// this computer can be had, else as the app does.
    pub(super) fn open_config(&mut self, out: &mut Vec<Effect>) {
        let line = self.written.problems.first().map(|first| first.line);
        let (Some(line), Some(machine), false) =
            (line, self.shell_here(), self.config_file.is_empty())
        else {
            return out.push(Effect::OpenConfig);
        };
        let file = self.config_file.replace('\'', r"'\''");
        // Not every shell of a user's reads this.
        let edits = format!("sh -c '{}' '{file}' {line}", EDIT.replace('\n', " "));
        self.run_in_shell_on(machine, edits, out);
    }

    /// This computer, where a shell can be opened on it.
    fn shell_here(&self) -> Option<String> {
        let mut machines = self.machines.iter();
        let here = machines.find(|machine| machine.here && machine.connected && machine.control);
        here.map(|machine| machine.id.clone())
    }

    /// Runs `command` in a new shell on this computer; none where there can be no
    /// such shell.
    pub fn run_here(&mut self, command: String) -> Option<Response> {
        let machine = self.shell_here()?;
        let mut out = Vec::new();
        self.run_in_shell_on(machine, command, &mut out);
        Some(self.respond(true, out))
    }

    /// What counts now: the file, and over it what is tried out.
    pub fn options(&self) -> &Options {
        self.preview
            .as_ref()
            .map_or(&self.config.options, |preview| &preview.options)
    }

    /// The font of terminals and code while the user has chosen none, and its
    /// size in points: what the system or the engine of the terminals has. No
    /// family for one that has no name the user could choose.
    pub fn set_usual_font(&mut self, family: Option<String>, size: f64) {
        self.usual_font = UsualFont { family, size };
    }

    /// How the app looks on a light or dark desktop. A setting `theme` that
    /// is not `system` decides which of the two that is.
    pub fn look(&self, dark: bool) -> Look {
        look(self.options(), &self.themes, &self.usual_font, dark)
    }

    /// All settings of the file, as they are now.
    pub fn settings(&self) -> Settings {
        let broken = self.written.broken;
        let problem = self.written.problems.first().filter(|_| broken);
        Settings {
            broken: problem.map(|problem| self.told_mistake(problem)),
            pages: self.now(&file::sets(&self.written.text)).pages(),
        }
    }

    pub(super) fn setting(&self, key: &str) -> Option<Setting> {
        self.now(&file::sets(&self.written.text)).find(key)
    }

    fn now<'a>(&'a self, is_set: &'a dyn Fn(&str) -> bool) -> Now<'a> {
        Now {
            config: &self.config,
            options: self.options(),
            themes: &self.themes,
            usual: &self.usual_font,
            is_set,
            problems: &self.written.problems,
            japanese: self.japanese,
            mac: self.mac,
        }
    }

    /// Writes one setting into the file, by its [`Setting::key`]. Hand in
    /// what the file says with [`configure`](Self::configure) before, if it
    /// may have changed since. It counts at once; [`Effect::WriteConfig`] has
    /// the new text. Ends a preview.
    pub fn set_setting(&mut self, key: &str, value: SettingValue) -> Response {
        let mut out = Vec::new();
        self.preview = None;
        self.write_setting(key, &value, &mut out);
        self.respond(true, out)
    }

    pub(super) fn write_setting(&mut self, key: &str, value: &SettingValue, out: &mut Vec<Effect>) {
        match self.with_setting(key, value) {
            Ok(text) => self.write_config(text, out),
            Err(problem) => self.say(&problem, true),
        }
    }

    /// Goes `by` steps on from what a setting is now, for `h` and `l`: `1`
    /// turns a switch on and `-1` off, choices go round. Nothing happens with
    /// a font, a key and a sound.
    pub fn step_setting(&mut self, key: &str, by: i32) -> Response {
        match self.setting(key).and_then(|setting| setting.stepped(by)) {
            Some(value) => self.set_setting(key, value),
            None => self.respond(true, Vec::new()),
        }
    }

    /// Takes a setting out of the file, so that its default counts.
    pub fn reset_setting(&mut self, key: &str) -> Response {
        let mut out = Vec::new();
        self.preview = None;
        if settings::is_known(key) {
            match file::reset(&self.written.text, key, &settings::template_value(key)) {
                Ok(text) if text == self.written.text => {}
                Ok(text) => self.write_config(text, &mut out),
                Err(refused) => {
                    let problem = self.refusal(refused, key);
                    self.say(&problem, true);
                }
            }
        }
        self.respond(true, out)
    }

    /// Tries a setting out: [`options`](Self::options) and
    /// [`look`](Self::look) are as if the file had it, until it is set or
    /// [`end_preview`](Self::end_preview).
    pub fn preview_setting(&mut self, key: &str, value: SettingValue) {
        self.try_out(key, value, false);
    }

    pub(super) fn try_out(&mut self, key: &str, value: SettingValue, in_line: bool) {
        let Ok(text) = self.with_setting(key, &value) else {
            return;
        };
        let read = config::read(&text, &self.config, &self.themes, self.japanese);
        if let (Some(config), _) = read {
            self.preview = Some(Preview {
                key: key.into(),
                value,
                options: config.options,
                in_line,
            });
        }
    }

    /// Everything is again as the file has it.
    pub fn end_preview(&mut self) {
        self.preview = None;
    }

    /// The file's text with the setting in it, or why that cannot be.
    pub(super) fn with_setting(&self, key: &str, value: &SettingValue) -> Result<String, String> {
        if !settings::is_known(key) {
            return Err(self.lists_settings());
        }
        // Who has no file yet gets one that tells of all the others.
        let text = match self.written.text.trim() {
            "" => TEMPLATE,
            _ => &self.written.text,
        };
        let text = match value.written() {
            Some(value) => file::set(text, key, &value),
            None => file::reset(text, key, &settings::template_value(key)),
        }
        .map_err(|refused| self.refusal(refused, key))?;
        let (_, problems) = config::read(&text, &self.config, &self.themes, self.japanese);
        match problems.into_iter().find(|problem| problem.key == key) {
            Some(problem) => Err(problem.text),
            None => Ok(text),
        }
    }

    pub(super) fn lists_settings(&self) -> String {
        self.tr(
            ":Settings has them all with their names",
            "設定の名前は :Settings で確認できます",
        )
        .into()
    }

    pub(super) fn write_config(&mut self, text: String, out: &mut Vec<Effect>) {
        self.configure(&text);
        out.push(Effect::WriteConfig(text));
    }

    pub(super) fn refusal(&self, refused: Refused, key: &str) -> String {
        match refused {
            Refused::Unreadable => self
                .tr(
                    "Put the configuration file right first: :Config opens it",
                    "先に設定ファイルを直してください。:Config で開きます",
                )
                .into(),
            Refused::NoSection => {
                let section = key.split('.').next().unwrap_or(key);
                self.tr(
                    "Make “{}” a section of the configuration file first: [{}]",
                    "先に設定ファイルの「{}」をセクション [{}] にしてください",
                )
                .replace("{}", section)
            }
        }
    }
}
