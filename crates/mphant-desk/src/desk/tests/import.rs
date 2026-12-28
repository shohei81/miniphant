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

/// Another one, that is set to little.
fn small(source: Source) -> Import {
    Import {
        font_size: Some(12.0),
        ..Import::new(source, "")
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
    app.finds(vec![small(Source::Kitty), ghostty()]);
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
    for background in [0x12_3456, 0x65_4321] {
        let mut import = ghostty();
        let colors = import.theme.as_mut().and_then(|theme| theme.dark.as_mut());
        colors.unwrap().background = background;
        app.runs("app.import");
        app.finds(vec![import.clone()]);
        app.keys("<CR>");
        let (theme, _) = app.imports();
        assert_eq!(theme.unwrap().name, "Ghostty Night- Storm 2");
        assert_eq!(app.desk.look(true).colors.background, background);
        // Once more it brings nothing.
        app.runs("app.import");
        app.finds(vec![import]);
        app.keys("<CR>");
        let response = app.desk.take_import();
        app.take(response);
        assert_eq!(app.effects, []);
        assert_eq!(app.message(), "All of it is here already");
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
    // Foot has something that only a Mac could take.
    let foot = Import {
        blur: Some(20),
        ..Import::new(Source::Foot, "")
    };
    app.finds(vec![ghostty(), foot, small(Source::GnomeTerminal)]);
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

/// What the desk wrote of Ghostty's configuration for one who had the app
/// already: the theme's file, and the configuration.
fn adopts(app: &mut App, ghostty: Option<Import>) -> Option<(Option<ThemeFile>, String)> {
    let response = app.desk.adopt(ghostty).expect("the file can be read");
    app.take(response);
    match &app.effects[..] {
        [] => None,
        [Effect::WriteConfig(text)] => Some((None, text.clone())),
        [Effect::WriteTheme(theme), Effect::WriteConfig(text)] => {
            Some((Some(theme.clone()), text.clone()))
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn one_who_had_the_app_keeps_what_it_wore_of_ghostty() {
    let mut app = app(true, "[appearance]\nfont_size = 12\n");
    let (theme, config) = adopts(&mut app, Some(ghostty())).unwrap();
    assert_eq!(theme.unwrap().name, "Ghostty Night- Storm");
    assert_eq!(
        config,
        "[appearance]\nfont_size = 12\ncolors = \"Ghostty Night- Storm\"  # from Ghostty\n\
         font = \"JetBrains Mono\"  # from Ghostty\nblur = 20  # from Ghostty\n\
         opacity = 0.85  # from Ghostty\n\
         \n[terminal]\ncursor = \"bar\"  # from Ghostty\ncursor_blink = false  # from Ghostty\n\
         option_as_alt = \"left\"  # from Ghostty\nfont_features = [\"-calt\"]  # from Ghostty\n\
         \n[keys.terminal]\n# From Ghostty\n\"<C-M-h>\" = \"window.left\"\n\
         \"<C-M-l>\" = \"window.right\"\n"
    );
    assert!(app.message().contains("Miniphant's own now"));
    assert_eq!(app.desk.import_to_undo(), None);
    // A second time there is nothing to do.
    assert_eq!(adopts(&mut app, Some(ghostty())), None);
}

#[test]
fn colours_of_the_users_choice_keep_the_opacity_they_had() {
    let own = "[appearance]\ncolors = \"miniphant\"\n";
    let mut app = app(false, own);
    let import = Import {
        opacity: Some(0.7),
        theme: Some(theme("Night")),
        ..Import::new(Source::Ghostty, "")
    };
    let (theme, config) = adopts(&mut app, Some(import)).unwrap();
    assert_eq!(theme, None);
    // Ghostty is dark, so it did not count while the app was light.
    let written = "opacity = { light = 1.0, dark = 0.7 }  # from Ghostty\n";
    assert_eq!(config, format!("{own}{written}"));
    let opacity = [false, true].map(|dark| app.desk.look(dark).opacity);
    assert_eq!(opacity, [1.0, 0.7]);
}

#[test]
fn the_value_for_the_terminals_colours_goes_once() {
    let own = "[appearance]\ncolors = \"terminal\" # mine\n";
    let mut with = app(false, own);
    let import = Import {
        theme: Some(theme("Night")),
        ..Import::new(Source::Ghostty, "")
    };
    let (_, config) = adopts(&mut with, Some(import)).unwrap();
    assert_eq!(config, own.replace("terminal", "Ghostty Night"));
    let mut without = app(false, own);
    let (theme, config) = adopts(&mut without, None).unwrap();
    assert_eq!(
        (theme, config),
        (None, own.replace("terminal", "miniphant"))
    );
    assert_eq!(without.message(), "");
}

#[test]
fn nothing_is_adopted_where_there_was_nothing() {
    let mut app = app(false, "");
    assert_eq!(adopts(&mut app, None), None);
    assert_eq!(app.message(), "");
    app.desk.configure("[appearance\n");
    assert!(app.desk.adopt(Some(ghostty())).is_none());
}
