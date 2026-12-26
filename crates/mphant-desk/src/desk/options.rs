//! The settings and how the app looks: what the configuration file says, and
//! changing it from the app.

use super::Desk;
use crate::config::{self, Options, Problem, TEMPLATE};
use crate::file::{self, Refused};
use crate::palette::{Look, TerminalLook, look};
use crate::settings::{self, Now, Setting, SettingValue, Settings};
use crate::{Effect, Response};

/// The configuration file as it was last read or written.
#[derive(Debug, Default)]
pub(super) struct Written {
    text: String,
    problems: Vec<Problem>,
    /// It is no TOML: what it said before still counts.
    broken: bool,
}

/// A setting that is tried out.
#[derive(Debug)]
pub(super) struct Preview {
    key: String,
    value: SettingValue,
    options: Options,
}

impl Desk {
    /// Takes the user's configuration file and says, a sentence each, what
    /// in it is wrong; that keeps its default, the rest counts. A file that
    /// cannot be read at all changes nothing.
    pub fn configure(&mut self, toml: &str) -> Vec<String> {
        let (config, problems) = config::read(toml, self.japanese);
        let said = problems.iter().map(|one| one.text.clone()).collect();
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
        // What is tried out stays so over what the file says now.
        if let Some(Preview { key, value, .. }) = self.preview.take() {
            self.preview_setting(&key, value);
        }
        said
    }

    /// What counts now: the file, and over it what is tried out.
    pub fn options(&self) -> &Options {
        self.preview
            .as_ref()
            .map_or(&self.config.options, |preview| &preview.options)
    }

    /// How the user's own terminal looks, as far as the app can tell. It
    /// counts for what the configuration file leaves open.
    pub fn set_terminal_look(&mut self, terminal: TerminalLook) {
        self.terminal_look = terminal;
    }

    /// How the app looks on a light or dark desktop. A setting `theme` that
    /// is not `system` decides which of the two that is.
    pub fn look(&self, dark: bool) -> Look {
        look(self.options(), &self.terminal_look, dark)
    }

    /// All settings of the file, as they are now.
    pub fn settings(&self) -> Settings {
        let broken = self.written.broken;
        let problem = self.written.problems.first().filter(|_| broken);
        Settings {
            broken: problem.map(|problem| problem.text.clone()),
            pages: self
                .now(&|key| file::is_set(&self.written.text, key))
                .pages(),
        }
    }

    fn setting(&self, key: &str) -> Option<Setting> {
        self.now(&|key| file::is_set(&self.written.text, key))
            .find(key)
    }

    fn now<'a>(&'a self, is_set: &'a dyn Fn(&str) -> bool) -> Now<'a> {
        Now {
            config: &self.config,
            options: self.options(),
            terminal: &self.terminal_look,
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
        let Ok(text) = self.with_setting(key, &value) else {
            return;
        };
        if let (Some(config), _) = config::read(&text, self.japanese) {
            self.preview = Some(Preview {
                key: key.into(),
                value,
                options: config.options,
            });
        }
    }

    /// Everything is again as the file has it.
    pub fn end_preview(&mut self) {
        self.preview = None;
    }

    /// The file's text with the setting in it, or why that cannot be.
    fn with_setting(&self, key: &str, value: &SettingValue) -> Result<String, String> {
        if !settings::is_known(key) {
            return Err(self
                .tr("There is no setting “{}”", "「{}」という設定はありません")
                .replace("{}", key));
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
        let (_, problems) = config::read(&text, self.japanese);
        match problems.into_iter().find(|problem| problem.key == key) {
            Some(problem) => Err(problem.text),
            None => Ok(text),
        }
    }

    fn write_config(&mut self, text: String, out: &mut Vec<Effect>) {
        self.configure(&text);
        out.push(Effect::WriteConfig(text));
    }

    fn refusal(&self, refused: Refused, key: &str) -> String {
        match refused {
            Refused::Unreadable => self
                .tr(
                    "The configuration file cannot be read, so nothing was changed",
                    "設定ファイルが読めないため、変更していません",
                )
                .into(),
            Refused::NoSection => {
                let section = key.split('.').next().unwrap_or(key);
                self.tr(
                    "“{}” in the configuration file is no section, so nothing was changed",
                    "設定ファイルの「{}」がセクションではないため、変更していません",
                )
                .replace("{}", section)
            }
        }
    }
}
