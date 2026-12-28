//! What another terminal is set to, chosen from and written down.

use super::*;
use crate::config::{Cursor, OptionAsAlt};
use crate::import::{Import, Source, SplitKey};
use crate::{ImportSheet, TerminalColors, ThemeFamily, ThemeFile};

fn colors(background: u32) -> TerminalColors {
    TerminalColors {
        background,
        foreground: 0xC0_CAF5,
        ansi: vec![0x11_2233; 16],
        cursor: None,
        cursor_text: None,
        selection: None,
        selection_text: None,
    }
}

fn theme(name: &str) -> ThemeFamily {
    ThemeFamily {
        name: name.into(),
        light: None,
        dark: Some(colors(0x12_3456)),
    }
}

fn ghostty() -> Import {
    let key = |text: &str, command, usual| SplitKey {
        key: key::parse(text).unwrap()[0],
        command,
        usual,
    };
    Import {
        theme: Some(theme("Night: Storm")),
        font: Some("JetBrains Mono".into()),
        font_size: Some(13.5),
        opacity: Some(0.85),
        blur: Some(20),
        cursor: Some(Cursor::Bar),
        cursor_blink: Some(false),
        option_as_alt: Some(OptionAsAlt::Left),
        font_features: vec!["-calt".into()],
        keys: vec![
            key("ctrl+alt+h", "window.left", false),
            key("ctrl+alt+l", "window.right", false),
            // The app has another command there.
            key("ctrl+d", "window.vsplit", true),
        ],
        stays: vec!["cursor-opacity".into(), "window-padding-x".into()],
        ..Import::new(Source::Ghostty, "~/.config/ghostty/config")
    }
}

fn app(mac_keys: bool, config: &str) -> App {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.runs("diff.show");
    app.desk.set_symbols(mac_keys);
    app.desk.configure(config);
    app
}

impl App {
    fn finds(&mut self, all: Vec<Import>) {
        let response = self.desk.set_imports(all);
        self.take(response);
    }

    fn sheet(&self) -> ImportSheet {
        self.desk.import_sheet().expect("there is a sheet")
    }

    /// The files an import wrote: the theme's, and the configuration.
    fn imports(&mut self) -> (Option<ThemeFile>, String) {
        let response = self.desk.take_import();
        self.take(response);
        let mut theme = None;
        let mut config = None;
        for effect in &self.effects {
            match effect {
                Effect::WriteTheme(file) => theme = Some(file.clone()),
                Effect::WriteConfig(text) => config = Some(text.clone()),
                other => panic!("{other:?}"),
            }
        }
        (theme, config.expect("the configuration was written"))
    }
}

/// What the file says, without the comments that were there before.
fn said(config: &str) -> Vec<&str> {
    let lines = config.lines();
    lines
        .filter(|line| line.contains("rom Ghostty") || line.starts_with("\"<"))
        .collect()
}

#[test]
fn an_import_is_two_keys_away_and_undone_by_one() {
    let mut app = app(false, "");
    let before = app.desk.look(true);
    app.runs("app.import");
    assert_eq!(app.effects, [Effect::FindImports]);
    assert!(app.picker().busy);
    app.finds(vec![ghostty()]);
    assert_eq!(app.rows(), ["Ghostty", "From a file…"]);
    assert_eq!(
        app.picker().rows[0].detail,
        "Night: Storm · JetBrains Mono 13.5"
    );
    app.keys("<CR>");
    assert_eq!(app.effects, [Effect::ShowImport]);

    let sheet = app.sheet();
    assert_eq!(sheet.title, "Import from Ghostty");
    assert_eq!(sheet.from, "~/.config/ghostty/config");
    assert_eq!(
        sheet.stays,
        "Stays in Ghostty: cursor-opacity, window-padding-x"
    );
    let rows: Vec<_> = sheet
        .rows
        .iter()
        .map(|row| (&*row.id, &*row.detail))
        .collect();
    assert_eq!(
        rows,
        [
            ("colors", "Night: Storm · dark"),
            ("font", "JetBrains Mono 13.5"),
            ("opacity", "85%"),
            ("keys", "^Alt+h  ^Alt+l"),
            ("cursor", "Bar, steady"),
            ("font_features", "-calt"),
        ]
    );
    assert!(sheet.rows.iter().all(|row| row.on));

    let (theme, config) = app.imports();
    let theme = theme.expect("the colours are a theme");
    assert_eq!(theme.name, "Ghostty Night- Storm");
    assert!(theme.text.starts_with("# Imported from Ghostty\n"));
    assert_eq!(
        said(&config),
        [
            "colors = \"Ghostty Night- Storm\"  # from Ghostty",
            "opacity = 0.85  # from Ghostty",
            "font = \"JetBrains Mono\"  # from Ghostty",
            "font_size = 13.5  # from Ghostty",
            "cursor = \"bar\"  # from Ghostty",
            "cursor_blink = false  # from Ghostty",
            "font_features = [\"-calt\"]  # from Ghostty",
            "# From Ghostty",
            "\"<C-M-h>\" = \"window.left\"",
            "\"<C-M-l>\" = \"window.right\"",
        ]
    );
    assert_eq!(app.desk.look(true).colors.background, 0x12_3456);
    assert_eq!(app.desk.options().font_size, Some(13.5));
    assert_eq!(app.desk.import_sheet(), None);
    assert_eq!(app.desk.import_to_undo().as_deref(), Some("Ghostty"));
    assert!(app.message().starts_with("Imported from Ghostty. "));

    app.runs("session.reopen");
    assert_eq!(
        app.effects,
        [
            Effect::RemoveTheme(theme.name),
            Effect::WriteConfig(String::new())
        ]
    );
    assert_eq!(app.desk.look(true), before);
    assert_eq!(app.desk.import_to_undo(), None);
}

#[test]
fn only_what_is_ticked_comes_and_the_users_own_lines_stay() {
    let own = "# mine\n[keys.terminal]\n\"<A-C-h>\" = \"window.down\"\n\n[appearance]\nfont_size = 12 # small\n";
    let mut app = app(true, own);
    app.hits(":Import<Space>gho<CR>");
    assert_eq!(app.effects.last(), Some(&Effect::FindImports));
    app.finds(vec![Import::new(Source::Kitty, ""), ghostty()]);
    let ids: Vec<_> = app.sheet().rows.into_iter().map(|row| row.id).collect();
    assert!(ids.contains(&"blur".into()) && ids.contains(&"option_as_alt".into()));
    for id in ids {
        app.desk
            .turn_import(&id, ["font", "keys"].contains(&id.as_str()));
    }
    let (theme, config) = app.imports();
    assert_eq!(theme, None);
    assert_eq!(
        config,
        "# mine\n[keys.terminal]\n\"<A-C-h>\" = \"window.left\"\n# From Ghostty\n\
         \"<C-M-l>\" = \"window.right\"\n\n[appearance]\nfont_size = 13.5 # small\n\
         font = \"JetBrains Mono\"  # from Ghostty\n"
    );
}

#[test]
fn a_theme_of_the_users_own_is_not_written_over() {
    let mut app = app(false, "");
    let own = ThemeFile {
        name: "Ghostty Night- Storm".into(),
        text: "[dark]\nbackground = \"#000000\"\nforeground = \"#ffffff\"\n".into(),
    };
    app.desk.set_themes(&[own]);
    for _ in 0..2 {
        app.runs("app.import");
        app.finds(vec![ghostty()]);
        app.keys("<CR>");
        let (theme, _) = app.imports();
        assert_eq!(theme.unwrap().name, "Ghostty Night- Storm 2");
    }
}

#[test]
fn what_ended_since_is_undone_first() {
    let mut app = app(false, "");
    app.runs("app.import");
    app.finds(vec![ghostty()]);
    app.keys("<CR>");
    app.imports();
    app.ends(mac("2"));
    app.runs("session.reopen");
    let writes = |effect: &Effect| matches!(effect, Effect::WriteConfig(_));
    assert!(!app.effects.iter().any(writes));
    assert_eq!(app.desk.import_to_undo().as_deref(), Some("Ghostty"));
    // The button in the settings means the import.
    let response = app.desk.take_import_back();
    app.take(response);
    assert!(app.effects.iter().any(writes));
}

#[test]
fn a_file_is_imported_and_one_with_nothing_in_it_is_said_so() {
    let mut app = app(false, "");
    app.runs("app.import");
    app.finds(Vec::new());
    assert_eq!(app.rows(), ["From a file…"]);
    assert_eq!(app.desk.import_offer(), None);
    app.keys("<CR>");
    assert_eq!(app.effects, [Effect::ChooseImport]);
    let response = app.desk.offer_import("/tmp/a.toml", None);
    app.take(response);
    assert!(app.message().contains("a.toml has no colours"));

    app.hits(":Import<Space>~/x/Nord.itermcolors<CR>");
    let read = Effect::ReadImport("~/x/Nord.itermcolors".into());
    assert_eq!(app.effects.last(), Some(&read));
    let nord = Import {
        theme: Some(theme("Nord")),
        ..Import::new(Source::File, "~/x/Nord.itermcolors")
    };
    let response = app.desk.offer_import("~/x/Nord.itermcolors", Some(nord));
    app.take(response);
    assert_eq!(app.sheet().title, "Import from Nord.itermcolors");
    let (theme, config) = app.imports();
    assert_eq!(theme.unwrap().name, "Nord");
    assert!(config.contains("colors = \"Nord\"  # from Nord.itermcolors"));
}

#[test]
fn the_line_completes_what_was_found() {
    let mut app = app(false, "");
    app.hits(":Import<Space>");
    assert!(app.effects.contains(&Effect::FindImports));
    app.finds(vec![ghostty(), Import::new(Source::GnomeTerminal, "")]);
    let rows = app.rows();
    assert!(rows.contains(&"Ghostty".into()) && rows.contains(&"GNOME Terminal".into()));
    app.types("Import kitty");
    app.keys("<CR>");
    assert!(app.message().contains(":Import"), "{}", app.message());
    let offer = app.desk.import_offer().unwrap();
    assert_eq!(offer.detail, "Ghostty, GNOME Terminal");
}

#[test]
fn a_broken_file_is_put_right_first() {
    let mut app = app(false, "[appearance\n");
    app.runs("app.import");
    app.finds(vec![ghostty()]);
    app.keys("<CR>");
    let response = app.desk.take_import();
    app.take(response);
    assert_eq!(app.effects, []);
    assert!(app.message().contains(":Config"));
}
