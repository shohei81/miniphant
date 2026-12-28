//! Settings changed from the app.

use super::*;
use crate::config::{Colors, TEMPLATE, Theme};
use crate::{Setting, SettingValue, TerminalLook, palette};

fn text(value: &str) -> SettingValue {
    SettingValue::Text(value.into())
}

impl App {
    fn setting(&self, key: &str) -> Setting {
        let pages = self.desk.settings().pages.into_iter();
        let mut rows = pages
            .flat_map(|page| page.groups)
            .flat_map(|group| group.rows);
        rows.find(|row| row.key == key)
            .expect("there is such a row")
    }

    /// The file's text after a setting was written.
    fn sets(&mut self, key: &str, value: SettingValue) -> String {
        let response = self.desk.set_setting(key, value);
        self.take(response);
        self.file()
    }

    fn resets(&mut self, key: &str) -> String {
        let response = self.desk.reset_setting(key);
        self.take(response);
        self.file()
    }

    fn file(&self) -> String {
        match &self.effects[..] {
            [Effect::WriteConfig(text)] => text.clone(),
            other => panic!("nothing was written: {other:?}, {}", self.message()),
        }
    }
}

#[test]
fn every_setting_is_written_and_taken_back() {
    let mut app = App::new();
    // Where there is an Option key.
    app.desk.set_symbols(true);
    app.desk.configure(TEMPLATE);
    for (key, value) in [
        ("leader", text("<C-a>")),
        ("hint_ms", SettingValue::Number(700.0)),
        ("hints", text("away")),
        ("text.wrap", SettingValue::Bool(true)),
        ("text.numbers", SettingValue::Bool(false)),
        ("terminal.window_keys", SettingValue::Bool(true)),
        ("terminal.cursor", text("bar")),
        ("terminal.cursor_blink", SettingValue::Bool(false)),
        ("terminal.option_as_alt", text("both")),
        ("terminal.line_height", SettingValue::Number(1.15)),
        ("terminal.scrollback", SettingValue::Number(20_000.0)),
        ("agents.vim", SettingValue::Bool(false)),
        ("agents.view", text("terminal")),
        ("appearance.colors", text("Rosé Pine")),
        ("appearance.theme", text("dark")),
        ("appearance.opacity", SettingValue::Number(0.85)),
        ("appearance.blur", SettingValue::Number(20.0)),
        ("appearance.font", text("Plemol \"JP\"")),
        ("appearance.font_size", SettingValue::Number(13.5)),
        ("appearance.sidebar", text("right")),
        ("shell.esc", text("program")),
        ("sound.waiting", text("~/a.mp3")),
        ("sound.done", text("~/b.mp3")),
    ] {
        let before = app.setting(key);
        assert!(!before.set, "{key}");
        let written = app.sets(key, value.clone());
        assert_eq!(
            written.lines().count(),
            TEMPLATE.lines().count(),
            "{key} is uncommented where it stands"
        );
        let after = app.setting(key);
        assert_eq!((after.value, after.set), (value, true), "{key}");
        assert_eq!(after.problem, None);
        assert_eq!(app.resets(key), TEMPLATE, "{key}");
        assert_eq!(app.setting(key), before);
    }
}

#[test]
fn who_has_no_file_gets_one_that_tells_of_everything() {
    let mut app = App::new();
    app.desk.configure("");
    let written = app.sets("agents.vim", SettingValue::Bool(false));
    assert_eq!(written, TEMPLATE.replace("# vim = true", "vim = false"));
}

#[test]
fn a_file_that_cannot_be_read_is_left_alone() {
    let mut app = App::new();
    app.desk.configure("[agents]\nvim = false\n");
    app.desk.configure("[agents\nvim = true\n");
    let settings = app.desk.settings();
    assert!(settings.broken.unwrap().starts_with("Line 1: "));
    assert_eq!(app.setting("agents.vim").value, SettingValue::Bool(false));
    let response = app.desk.set_setting("agents.vim", SettingValue::Bool(true));
    assert_eq!(response.effects, []);
    assert!(app.message().contains(":Config opens it"));
    let response = app.desk.reset_setting("agents.vim");
    assert_eq!(response.effects, []);
}

#[test]
fn what_is_wrong_in_the_file_stays_as_it_was() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.desk.configure(
        "hint_ms = 50\n[appearance]\ntheme = \"dark\"\nfont_size = 15\n\
         [keys.normal]\n\"<leader>zz\" = \"tab.new\"\n[commands]\nMine = \":vs<CR>\"\n",
    );
    app.desk.configure(
        "hint_ms = 60\n[appearance]\ntheme = \"drak\"\n\
         [keys.normal]\n\"<leader>zz\" = \"tab.nwe\"\n[commands]\nMine = 3\n",
    );
    assert_eq!(
        app.desk.options().theme,
        Theme::Dark,
        "the dark app stays dark"
    );
    let options = app.desk.options();
    assert_eq!(
        (options.hint_ms, options.font_size),
        (60, None),
        "the rest counts"
    );
    app.keys("<Space>zz");
    assert_eq!(app.shown().tabs.len(), 2, "its key works on");
    app.keys(":");
    app.types("Mine");
    app.keys("<CR>");
    assert_eq!(app.shown().windows.len(), 2);
    // What is a setting no more is no mistake.
    app.desk.configure("");
    assert_eq!(app.desk.options().theme, Theme::System);
}

#[test]
fn mistakes_are_counted_and_the_first_is_opened_where_it_stands() {
    let mut app = App::new();
    app.desk
        .set_config_file("/Users/me/.config/it's/config.toml");
    let file = "leader = \"space\"\n\n[text]\nwrap = 3\n[appearance]\nthme = \"dark\"\nblur = -1\n";
    let said = app.desk.configure(file);
    assert_eq!(said.len(), 3);
    assert!(
        said[1].starts_with("Line 6: Did you mean “appearance.theme”?"),
        "{said:?}"
    );
    let first =
        ":Config opens config.toml at line 4 (and 2 more): “text.wrap” must be true or false.";
    assert_eq!(app.message(), first);
    let started = app.runs("app.config").to_vec();
    let [
        Effect::Start {
            window,
            machine,
            harness: None,
            ..
        },
    ] = &started[..]
    else {
        panic!("{started:?}")
    };
    assert_eq!(machine, "m1", "on this computer");
    app.desk.opened(*window, mac("9"));
    let mut all = machines();
    let shell = SessionInfo {
        id: "9".into(),
        ..all[0].sessions[1].clone()
    };
    all[0].sessions.push(shell);
    let sent = app.machines(all).to_vec();
    let Some(Effect::Send { text, .. }) = sent.first() else {
        panic!("{sent:?}")
    };
    let ends = "' '/Users/me/.config/it'\\''s/config.toml' 4";
    assert!(
        text.starts_with("sh -c '") && text.ends_with(ends),
        "{text}"
    );
    assert!(!text.contains('\n'));
    // Without a mistake, or a shell here, the app opens it.
    app.desk.configure("");
    assert_eq!(app.runs("app.config"), [Effect::OpenConfig]);
    app.desk.set_japanese(true);
    app.desk.configure("[text\n");
    assert_eq!(
        app.message(),
        ":Config で config.toml の1行目を開けます: 「名前 = 値」か「[セクション]」の形で書いてください。"
    );
}

#[test]
fn a_wrong_value_is_told_beside_its_setting_and_can_be_put_right() {
    let mut app = App::new();
    let file = "[appearance]\ncolors = \"Tokio\" # mine\nopacity = \"much\"\n";
    app.desk.configure(file);
    let colors = app.setting("appearance.colors");
    assert!(colors.problem.unwrap().contains("“Tokio”"));
    assert_eq!((colors.value, colors.set), (text("terminal"), true));
    assert!(app.setting("appearance.opacity").problem.is_some());
    let written = app.sets("appearance.colors", text("Tokyo Night"));
    assert_eq!(written, file.replace("Tokio", "Tokyo Night"));
    assert_eq!(app.setting("appearance.colors").problem, None);
    // What cannot be is not written.
    let response = app
        .desk
        .set_setting("appearance.opacity", SettingValue::Number(3.0));
    assert_eq!(response.effects, []);
    assert!(app.message().contains("from 0 to 1"));
}

#[test]
fn what_is_not_set_comes_from_the_terminal() {
    let mut app = App::new();
    app.desk.configure("");
    let theirs = palette::own(true);
    app.desk.set_terminal_look(TerminalLook {
        dark: Some(crate::TerminalColors {
            background: 0x101010,
            ..theirs
        }),
        opacity: Some(0.8),
        font_size: Some(14.0),
        ..TerminalLook::default()
    });
    let opacity = app.setting("appearance.opacity");
    // On a light desktop the app has its own colours, which are light.
    let source = opacity.source.as_deref();
    assert_eq!(source, Some("From Ghostty, while dark"));
    assert_eq!((opacity.shown.as_str(), opacity.set), ("80%", false));
    assert_eq!(app.setting("appearance.blur").source, None);
    let look = app.desk.look(true);
    assert_eq!((look.colors.background, look.opacity), (0x101010, 0.8));
    assert_eq!((look.font_size, look.font), (14.0, None));
    // `h` goes on from there.
    let response = app.desk.step_setting("appearance.opacity", -1);
    app.take(response);
    assert!(app.file().contains("\nopacity = 0.75\n"));
    assert_eq!(app.setting("appearance.opacity").source, None);
    assert_eq!(app.desk.look(true).opacity, 0.75);
}

#[test]
fn an_opacity_of_the_terminal_that_does_not_count_is_not_told() {
    let mut app = App::new();
    let dark = Some(palette::own(true));
    app.desk.set_terminal_look(TerminalLook {
        light: dark.clone(),
        dark,
        opacity: Some(0.7),
        ..TerminalLook::default()
    });
    let mut told = |file: &str| {
        app.desk.configure(&format!("[appearance]\n{file}"));
        let setting = app.setting("appearance.opacity");
        (setting.shown, setting.source.unwrap_or_default())
    };
    let theirs = |source: &str| ("70%".to_string(), source.to_string());
    // Its colours are dark on a light desktop, too.
    assert_eq!(told("theme = \"light\""), theirs("From Ghostty"));
    let own = "colors = \"miniphant\"\n";
    assert_eq!(told(own), theirs("From Ghostty, while dark"));
    assert_eq!(
        told(&format!("{own}theme = \"dark\"")),
        theirs("From Ghostty")
    );
    let solid = ("100%".to_string(), String::new());
    assert_eq!(told(&format!("{own}theme = \"light\"")), solid);
}

#[test]
fn colours_are_tried_out_before_they_are_kept() {
    let mut app = App::new();
    app.desk.configure("");
    let ground = |app: &App| app.desk.look(true).colors.background;
    let before = ground(&app);
    app.desk.preview_setting("appearance.colors", text("Nord"));
    assert_eq!(ground(&app), 0x2E3440);
    assert_eq!(app.setting("appearance.colors").value, text("Nord"));
    // The file is read again meanwhile.
    app.desk.configure("[agents]\nvim = false\n");
    assert_eq!(ground(&app), 0x2E3440);
    app.desk.end_preview();
    assert_eq!(ground(&app), before);
    assert!(!app.desk.options().vim);
    app.desk.preview_setting("appearance.colors", text("Nord"));
    let written = app.sets("appearance.colors", text("Dracula"));
    assert_eq!(
        written,
        "[agents]\nvim = false\n\n[appearance]\ncolors = \"Dracula\"\n"
    );
    assert_eq!(app.desk.options().colors, Colors::Family("Dracula".into()));
}

/// What `:Config` types in the shell runs the editor with the line as it takes it.
#[cfg(unix)]
#[test]
fn every_editor_opens_the_file_at_the_mistake() {
    use std::os::unix::fs::PermissionsExt;
    let bin = std::env::temp_dir().join(format!("mphant-editors-{}", std::process::id()));
    std::fs::create_dir_all(&bin).unwrap();
    for name in [
        "code", "cursor", "windsurf", "zed", "subl", "mate", "idea", "nano",
    ] {
        let path = bin.join(name);
        std::fs::write(&path, "#!/bin/sh\necho \"${0##*/} $*\"\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    // `sh` itself has to be found, and no editor of this machine.
    std::os::unix::fs::symlink("/bin/sh", bin.join("sh")).unwrap();
    let mut app = App::new();
    app.desk.set_config_file("/my files/config.toml");
    app.desk.configure("\n[text]\nwrap = 3\n");
    let started = app.runs("app.config").to_vec();
    let [Effect::Start { window, .. }] = started[..] else {
        panic!("{started:?}")
    };
    app.desk.opened(window, mac("9"));
    let mut all = machines();
    let shell = SessionInfo {
        id: "9".into(),
        ..all[0].sessions[1].clone()
    };
    all[0].sessions.push(shell);
    let sent = app.machines(all).to_vec();
    let [Effect::Send { text, .. }] = &sent[..] else {
        panic!("{sent:?}")
    };
    let whole = bin.join("cursor").display().to_string();
    for (visual, editor, ran) in [
        (
            "code --wait",
            "vi",
            "code --wait --goto /my files/config.toml:3",
        ),
        (&*whole, "", "cursor --goto /my files/config.toml:3"),
        ("", "windsurf", "windsurf --goto /my files/config.toml:3"),
        ("", "zed --wait", "zed --wait /my files/config.toml:3"),
        ("subl -w", "", "subl -w /my files/config.toml:3"),
        ("mate -w", "", "mate -w --line 3 /my files/config.toml"),
        ("idea", "", "idea --line 3 /my files/config.toml"),
        // None is named: the first of those there are.
        ("", "", "nano +3 /my files/config.toml"),
    ] {
        let mut sh = std::process::Command::new("/bin/sh");
        sh.args(["-c", text]).env_clear();
        sh.envs([("VISUAL", visual), ("EDITOR", editor)]);
        let output = sh.env("PATH", &bin).output().unwrap();
        let said = String::from_utf8_lossy(&output.stdout);
        assert_eq!(said.trim_end(), ran, "{output:?}");
    }
    std::fs::remove_dir_all(&bin).unwrap();
}
