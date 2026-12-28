//! Each terminal's configuration as it stands on a computer: the files in
//! `tests/` are made up, in the form that the terminal itself writes.

use std::collections::BTreeMap;

use super::*;
use crate::config::Cursor;

/// A computer that has these files and no others.
#[derive(Default)]
struct Laptop {
    files: BTreeMap<String, Vec<u8>>,
    gsettings: BTreeMap<String, &'static str>,
    read: std::cell::RefCell<Vec<String>>,
}

impl World for Laptop {
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.read.borrow_mut().push(path.into());
        self.files.get(path).cloned()
    }

    fn names(&self, folder: &str) -> Vec<String> {
        let below = format!("{folder}/");
        let names = self
            .files
            .keys()
            .filter_map(|path| path.strip_prefix(&below));
        names
            .filter(|name| !name.contains('/'))
            .map(Into::into)
            .collect()
    }

    fn gsettings(&self, arguments: &[&str]) -> Option<String> {
        self.gsettings
            .get(&arguments.join(" "))
            .map(|text| (*text).into())
    }

    fn shifted(&self, key: char) -> Option<char> {
        // As on a Japanese keyboard.
        [('-', '='), ('¥', '|')]
            .iter()
            .find(|(known, _)| *known == key)
            .map(|(_, typed)| *typed)
    }

    fn family(&self, font: &str) -> Option<String> {
        let known = [("FiraCode-Retina", "Fira Code"), ("Menlo-Regular", "Menlo")];
        known
            .iter()
            .find(|(name, _)| *name == font)
            .map(|(_, family)| (*family).into())
    }
}

fn with(files: &[(&str, &[u8])]) -> Laptop {
    let files = files.iter().map(|(path, bytes)| {
        let path = path.replacen("~", "/home/me", 1);
        (path, bytes.to_vec())
    });
    Laptop {
        files: files.collect(),
        ..Laptop::default()
    }
}

fn places(mac: bool) -> Places {
    Places {
        home: "/home/me".into(),
        config: "/home/me/.config".into(),
        data: "/home/me/.local/share".into(),
        shared: vec!["/usr/share".into()],
        themes: vec!["/app/themes".into()],
        mac,
    }
}

/// The only thing there is to import.
#[track_caller]
fn only(world: &Laptop, mac: bool) -> Import {
    let mut all = find(&places(mac), world);
    assert_eq!(all.len(), 1, "{all:?}");
    all.remove(0)
}

fn keys(import: &Import) -> Vec<(String, &str)> {
    let keys = import.keys.iter().filter(|key| !key.usual);
    keys.map(|key| (key.key.to_string(), key.command)).collect()
}

fn sides(import: &Import) -> (Option<&TerminalColors>, Option<&TerminalColors>) {
    let theme = import.theme.as_ref().expect("it has colours");
    (theme.light.as_ref(), theme.dark.as_ref())
}

const GHOSTTY: &[u8] = include_bytes!("tests/ghostty.conf");
const MORE: &[u8] = include_bytes!("tests/ghostty-more.conf");
const NIGHT: &[u8] = include_bytes!("tests/ghostty-night.theme");
const DAY: &[u8] = include_bytes!("tests/ghostty-day.theme");

fn with_ghostty() -> Laptop {
    with(&[
        ("~/.config/ghostty/config", GHOSTTY),
        ("~/.config/ghostty/more.conf", MORE),
        ("~/.config/ghostty/themes/Night", NIGHT),
        ("/app/themes/Day", DAY),
    ])
}

#[test]
fn ghostty_is_read_with_its_theme_and_the_files_it_names() {
    let world = with_ghostty();
    let import = only(&world, true);
    assert_eq!(
        import.font.as_deref(),
        Some("JetBrains Mono, Noto Sans CJK JP")
    );
    assert_eq!(import.font_size, Some(14.0), "the named file comes after");
    assert_eq!((import.opacity, import.blur), (Some(0.9), Some(20)));
    assert_eq!(import.cursor, Some(Cursor::Bar));
    assert_eq!(import.cursor_blink, Some(false));
    assert_eq!(import.option_as_alt, Some(OptionAsAlt::Left));
    assert_eq!(import.line_height, Some(1.1));
    assert_eq!(import.font_features, ["-calt", "ss01", "cv02=2"]);
    assert_eq!(import.scrollback, Some(20_000));
    assert_eq!(import.theme.as_ref().unwrap().name, "Day + Night");
    let (Some(light), Some(dark)) = sides(&import) else {
        panic!("{import:?}")
    };
    assert_eq!((light.background, dark.background), (0xE1E2E7, 0x1A1B26));
    // The configuration counts over both, and what nobody names is Ghostty's.
    assert_eq!((light.ansi[1], dark.ansi[1]), (0xFF0000, 0xFF0000));
    assert_eq!((dark.ansi[4], dark.ansi[2]), (0x7AA2F7, 0xB5BD68));
    assert_eq!(
        (dark.cursor_text, dark.selection_text),
        (Some(0x15161E), Some(0xC0CAF5))
    );
    assert_eq!(
        import.stays,
        ["window-padding-x", "keybind", "custom-shader"]
    );
    assert_eq!(
        keys(&import),
        [
            ("<D-h>".into(), "window.left"),
            ("<C->>".into(), "window.wider"),
            ("<C-=>".into(), "window.equal"),
        ]
    );
    // Each file once, though they name each other.
    let read = world.read.borrow();
    assert_eq!(
        read.iter()
            .filter(|path| path.ends_with("more.conf"))
            .count(),
        1
    );
}

#[test]
fn ghosttys_own_keys_go_along_until_they_are_bound_otherwise() {
    let has = |config: &str, key: &str| {
        let world = with(&[("~/.config/ghostty/config", config.as_bytes())]);
        let import = ghostty(&places(false), &world).unwrap();
        let mut all = import.keys.into_iter();
        all.find(|one| one.key.to_string() == key)
            .map(|one| (one.command, one.usual))
    };
    let left = "<C-M-Left>";
    assert_eq!(has("", left), Some(("window.left", true)));
    // With the shift in the character, as the desk wants it.
    assert_eq!(has("", "<C-S-o>"), Some(("window.vsplit", true)));
    assert_eq!(has("keybind = ctrl+alt+left=unbind", left), None);
    assert_eq!(has("keybind = ctrl+alt+left=text:hi", left), None);
    assert_eq!(
        has(
            "keybind = clear\nkeybind = ctrl+h=goto_split:left",
            "<C-S-o>"
        ),
        None
    );
    assert_eq!(
        has("keybind = ctrl++=toggle_split_zoom", "<C-+>"),
        Some(("window.zoom", false))
    );
    assert_eq!(
        has("keybind = global:ctrl+h=goto_split:left", "<C-h>"),
        None
    );
    // By the keyboard here, else as an American one has it.
    let split = Some(("window.split", false));
    assert_eq!(
        has("keybind = super+shift+-=new_split:down", "<D-=>"),
        split
    );
    assert_eq!(
        has("keybind = super+shift+¥=new_split:down", "<D-|>"),
        split
    );
    assert_eq!(
        has("keybind = super+shift+;=new_split:down", "<D-:>"),
        split
    );
}

#[test]
fn one_theme_of_ghosttys_is_a_theme_of_one_side() {
    let world = with(&[
        (
            "~/.config/ghostty/config",
            b"theme = Night\nforeground = #abc\n",
        ),
        ("~/.config/ghostty/themes/Night", NIGHT),
    ]);
    let import = only(&world, false);
    let (light, dark) = sides(&import);
    assert_eq!((light, dark.unwrap().foreground), (None, 0xAABBCC));
    // A theme that is nowhere is named, and leaves the colours alone.
    let world = with(&[(
        "~/.config/ghostty/config",
        b"theme = Lost\nfont-size = 11\n",
    )]);
    let import = only(&world, false);
    assert_eq!(
        (import.theme, import.stays),
        (None, vec!["theme “Lost”".to_string()])
    );
    // Of a pair the one that is there, and Ghostty's own beside it.
    let world = with(&[
        (
            "~/.config/ghostty/config",
            b"theme = light:Lost,dark:Night\n",
        ),
        ("~/.config/ghostty/themes/Night", NIGHT),
    ]);
    let import = only(&world, false);
    let (light, dark) = sides(&import);
    let grounds = [light, dark].map(|side| side.unwrap().background);
    assert_eq!(grounds, [0x28_2C34, 0x1A_1B26]);
    assert_eq!(import.theme.unwrap().name, "Night");
    // Only comments, as Ghostty writes one for who has none.
    let world = with(&[("~/.config/ghostty/config", b"# font-size = 11\n")]);
    assert_eq!(
        find(&places(true), &world)
            .first()
            .map(|one| one.keys.len()),
        Some(15)
    );
    assert_eq!(find(&places(true), &with(&[])), []);
}

#[test]
fn kitty_is_read_with_what_it_includes() {
    let world = with(&[
        (
            "~/.config/kitty/kitty.conf",
            include_bytes!("tests/kitty.conf"),
        ),
        (
            "~/.config/kitty/current-theme.conf",
            include_bytes!("tests/kitty-theme.conf"),
        ),
        ("~/.config/kitty/parts/a.conf", b"font_size 13\n"),
        ("~/.config/kitty/parts/a.txt", b"font_size 40\n"),
    ]);
    let import = only(&world, true);
    assert_eq!(import.font.as_deref(), Some("JetBrains Mono"));
    assert_eq!(
        import.font_size,
        Some(13.0),
        "a file counts where it is named"
    );
    assert_eq!(import.font_features, ["zero", "-calt"]);
    assert_eq!((import.opacity, import.blur), (Some(0.95), Some(24)));
    assert_eq!(
        (import.cursor, import.cursor_blink),
        (Some(Cursor::Bar), Some(false))
    );
    assert_eq!(import.option_as_alt, Some(OptionAsAlt::Right));
    assert_eq!(
        (import.line_height, import.scrollback),
        (Some(1.1), Some(1_000_000))
    );
    let theme = import.theme.as_ref().unwrap();
    assert_eq!(theme.name, "Gruvbox Dark");
    let dark = theme.dark.as_ref().unwrap();
    assert_eq!(
        (dark.background, dark.ansi[9], dark.ansi[2]),
        (0x282828, 0xFB4934, 0x19CB00)
    );
    assert_eq!(
        keys(&import),
        [
            ("<C-S-Left>".into(), "window.left"),
            ("<C-M-CR>".into(), "window.vsplit"),
            ("<C-S-z>".into(), "window.zoom"),
        ]
    );
    assert_eq!(import.stays, ["bold_font", "map", "enabled_layouts"]);

    // Its newer themes for a light and a dark desktop count over the rest.
    let world = with(&[
        ("~/.config/kitty/kitty.conf", b"background black\n"),
        (
            "~/.config/kitty/light-theme.auto.conf",
            b"## name: Day\nbackground #ffffff\n",
        ),
        (
            "~/.config/kitty/dark-theme.auto.conf",
            include_bytes!("tests/kitty-theme.conf"),
        ),
    ]);
    let import = only(&world, false);
    let (light, dark) = sides(&import);
    assert_eq!(light.unwrap().background, 0xFFFFFF);
    assert_eq!(dark.unwrap().background, 0x282828);
    assert_eq!(import.theme.unwrap().name, "Day + Gruvbox Dark");
}

#[test]
fn alacritty_is_read_over_what_it_imports() {
    let world = with(&[
        (
            "~/.config/alacritty/alacritty.toml",
            include_bytes!("tests/alacritty.toml"),
        ),
        (
            "~/.config/alacritty/themes/ocean.toml",
            include_bytes!("tests/alacritty-ocean.toml"),
        ),
        ("~/loop.toml", include_bytes!("tests/alacritty-loop.toml")),
    ]);
    let import = only(&world, true);
    assert_eq!(
        (import.font.as_deref(), import.font_size),
        (Some("Iosevka"), Some(12.0))
    );
    assert_eq!((import.opacity, import.blur), (Some(0.8), Some(20)));
    assert_eq!(
        (import.cursor, import.cursor_blink),
        (Some(Cursor::Underline), Some(true))
    );
    assert_eq!(import.option_as_alt, Some(OptionAsAlt::Right));
    assert_eq!(import.scrollback, Some(30_000));
    let dark = sides(&import).1.unwrap();
    assert_eq!((dark.background, dark.cursor), (0x2B303B, None));
    let ansi = [dark.ansi[0], dark.ansi[1], dark.ansi[4]];
    assert_eq!(
        ansi,
        [0x2B303B, 0xFF0000, 0x0000FF],
        "the file counts over its imports"
    );
    assert_eq!(import.stays, ["env.TERM", "window.decorations"]);
}

#[test]
fn what_stands_plainly_in_wezterms_program_is_taken_and_it_is_not_run() {
    let world = with(&[
        (
            "~/.config/wezterm/wezterm.lua",
            include_bytes!("tests/wezterm.lua"),
        ),
        ("/app/themes/Night", NIGHT),
    ]);
    let import = only(&world, true);
    assert_eq!(
        (import.font.as_deref(), import.font_size),
        (Some("Cascadia Code"), Some(14.0))
    );
    assert_eq!((import.opacity, import.blur), (Some(0.92), Some(30)));
    assert_eq!(
        (import.line_height, import.scrollback),
        (Some(1.1), Some(3500))
    );
    assert_eq!(import.font_features, ["calt=0", "ss01"]);
    assert_eq!(
        (import.cursor, import.cursor_blink),
        (Some(Cursor::Bar), Some(false))
    );
    assert_eq!(
        import.option_as_alt,
        Some(OptionAsAlt::Off),
        "the right one types by itself"
    );
    let theme = import.theme.as_ref().unwrap();
    assert_eq!(theme.name, "Night (Gogh)");
    let dark = theme.dark.as_ref().unwrap();
    // The table over the scheme, and not that of the tabs in it.
    assert_eq!(
        (dark.background, dark.ansi[1], dark.ansi[4]),
        (0x1A1B26, 0xAA0000, 0x7AA2F7)
    );
    assert_eq!(dark.cursor, Some(0x663399));
    assert_eq!(
        keys(&import),
        [
            ("<D-d>".into(), "window.vsplit"),
            ("<D-S-Left>".into(), "window.left")
        ]
    );
    assert!(!Path::new("/tmp/it-was-run").exists());

    // A scheme of the user's own, and one the program makes up as it runs.
    let own =
        b"[colors]\nbackground = '#101010'\nforeground = '#eeeeee'\n[metadata]\nname = 'Coal'\n";
    let world = with(&[
        ("~/.wezterm.lua", b"return { color_scheme = 'Coal' }"),
        ("~/.config/wezterm/colors/x.toml", own),
    ]);
    assert_eq!(sides(&only(&world, false)).1.unwrap().background, 0x101010);
    let world = with(&[(
        "~/.wezterm.lua",
        b"c.font_size = 9\nc.color_scheme = pick()",
    )]);
    assert_eq!(only(&world, false).stays, ["color_scheme"]);
}

#[test]
fn foot_is_read_with_both_its_themes() {
    let world = with(&[
        ("~/.config/foot/foot.ini", include_bytes!("tests/foot.ini")),
        (
            "~/.config/foot/colors.ini",
            include_bytes!("tests/foot-colors.ini"),
        ),
    ]);
    let import = only(&world, false);
    assert_eq!(
        (import.font.as_deref(), import.font_size),
        (Some("Hack"), Some(11.0))
    );
    assert_eq!(
        (import.opacity, import.scrollback),
        (Some(0.75), Some(2000))
    );
    assert_eq!(
        (import.cursor, import.cursor_blink),
        (Some(Cursor::Underline), Some(true))
    );
    let (light, dark) = sides(&import);
    assert_eq!(light.unwrap().background, 0xFDF6E3);
    let dark = dark.unwrap();
    assert_eq!(
        (dark.background, dark.ansi[1], dark.ansi[8]),
        (0x002B36, 0xFF0000, 0x08404F)
    );
    assert_eq!(
        (dark.cursor_text, dark.cursor),
        (Some(0x002B36), Some(0x93A1A1))
    );
    assert_eq!(import.stays, ["pad"]);
}

#[test]
fn konsoles_first_profile_is_read_over_the_one_it_comes_from() {
    let world = with(&[
        ("~/.config/konsolerc", include_bytes!("tests/konsolerc")),
        (
            "~/.local/share/konsole/Mine.profile",
            include_bytes!("tests/Mine.profile"),
        ),
        // It names the first again.
        (
            "~/.local/share/konsole/Base.profile",
            include_bytes!("tests/Base.profile"),
        ),
        (
            "/usr/share/konsole/Mirage.colorscheme",
            include_bytes!("tests/Mirage.colorscheme"),
        ),
    ]);
    let import = only(&world, false);
    assert_eq!(
        (import.font.as_deref(), import.font_size),
        (Some("Hack"), Some(12.0))
    );
    assert_eq!((import.opacity, import.blur), (Some(0.85), Some(20)));
    assert_eq!(
        (import.cursor, import.cursor_blink),
        (Some(Cursor::Bar), Some(true))
    );
    assert_eq!(import.scrollback, Some(1_000_000));
    let theme = import.theme.unwrap();
    assert_eq!(theme.name, "Ayu Mirage");
    let dark = theme.dark.unwrap();
    assert_eq!(
        (dark.background, dark.ansi[1], dark.ansi[9]),
        (0x1F2430, 0xFF3333, 0xFF6666)
    );
}

#[test]
fn gnomes_terminals_are_read_from_its_settings() {
    const PROFILE: &str = "b1dcc9dd-5262-4d8d-a863-c897e6d979b9";
    let list =
        "list-recursively org.gnome.Terminal.Legacy.Profile:/org/gnome/terminal/legacy/profiles:/:";
    let mut world = Laptop::default();
    let get = "get org.gnome.Terminal.ProfilesList default";
    world
        .gsettings
        .insert(get.into(), "'b1dcc9dd-5262-4d8d-a863-c897e6d979b9'\n");
    let printed = include_str!("tests/gnome-terminal.txt");
    world.gsettings.insert(format!("{list}{PROFILE}/"), printed);
    let import = only(&world, false);
    assert_eq!(
        (import.font.as_deref(), import.font_size),
        (Some("Ubuntu Mono"), Some(13.0))
    );
    assert_eq!(
        (import.cursor, import.cursor_blink),
        (Some(Cursor::Bar), Some(false))
    );
    assert_eq!(
        (import.line_height, import.scrollback),
        (Some(1.2), Some(8000))
    );
    let theme = import.theme.unwrap();
    let dark = theme.dark.unwrap();
    assert_eq!(
        (theme.name.as_str(), dark.background, dark.foreground),
        ("Tango", 0x2E3436, 0xD3D7CF)
    );
    assert_eq!((dark.ansi[1], dark.ansi[2]), (0xCC0000, 0x4E9A06));
    // What is no name of a profile is not asked for.
    world.gsettings.insert(get.into(), "'x/ y'");
    assert_eq!(find(&places(false), &world), []);

    // Ptyxis from Flathub, with a palette of the user's own.
    let folder = "~/.var/app/app.devsuite.Ptyxis";
    let keyfile = format!("{folder}/config/glib-2.0/settings/keyfile");
    let palette = format!("{folder}/data/org.gnome.Ptyxis/palettes/Deep Sea.palette");
    let world = with(&[
        (&keyfile, include_bytes!("tests/ptyxis.keyfile")),
        (&palette, include_bytes!("tests/Deep Sea.palette")),
    ]);
    let import = only(&world, false);
    assert_eq!(
        (import.font.as_deref(), import.font_size),
        (Some("Fira Code"), Some(12.0))
    );
    assert_eq!(
        (import.opacity, import.scrollback),
        (Some(0.9), Some(1_000_000))
    );
    let (light, dark) = sides(&import);
    assert_eq!(
        (light.unwrap().background, dark.unwrap().ansi[1]),
        (0xF0F8FF, 0xFF6060)
    );

    // One that is installed, with what it has by itself.
    let mut world = Laptop::default();
    let profile = "list-recursively org.gnome.Ptyxis.Profile:/org/gnome/Ptyxis/Profiles/ab12/";
    world.gsettings.insert(
        "list-recursively org.gnome.Ptyxis".into(),
        "org.gnome.Ptyxis default-profile-uuid 'ab12'\norg.gnome.Ptyxis use-system-font true\n\
         org.gnome.Ptyxis font-name 'Monospace 10'\n",
    );
    world
        .gsettings
        .insert(profile.into(), "org.gnome.Ptyxis.Profile palette 'gnome'\n");
    let import = only(&world, false);
    assert_eq!(
        (import.font.as_deref(), import.theme.unwrap().name.as_str()),
        (None, "GNOME")
    );
}

#[test]
fn iterm2s_first_profile_is_read() {
    let path = "~/Library/Preferences/com.googlecode.iterm2.plist";
    let world = with(&[(path, include_bytes!("tests/com.googlecode.iterm2.plist"))]);
    let import = only(&world, true);
    assert_eq!(
        (import.font.as_deref(), import.font_size),
        (Some("Fira Code"), Some(13.0))
    );
    assert_eq!((import.opacity, import.blur), (Some(0.88), Some(12)));
    assert_eq!(
        (import.cursor, import.cursor_blink),
        (Some(Cursor::Bar), Some(false))
    );
    assert_eq!(import.option_as_alt, Some(OptionAsAlt::Left));
    assert_eq!(
        (import.line_height, import.scrollback),
        (Some(1.05), Some(5000))
    );
    assert_eq!(import.theme.as_ref().unwrap().name, "Work");
    let (Some(light), Some(dark)) = sides(&import) else {
        panic!("{import:?}")
    };
    assert_eq!((light.background, dark.background), (0xFFFBEB, 0x282A36));
    // The red of a wider space than sRGB has.
    assert_eq!((light.ansi[1], dark.ansi[1]), (0xFF0000, 0xFF5555));
    assert_eq!(
        (dark.cursor_text, dark.selection_text),
        (Some(0x282A36), Some(0xFFFFFF))
    );
    assert_eq!(
        keys(&import),
        [
            ("<D-d>".into(), "window.split"),
            ("<D-h>".into(), "window.left")
        ]
    );
    let has = |key: &str| {
        let key = crate::key::parse(key).unwrap()[0];
        import.keys.iter().any(|one| one.key == key)
    };
    assert!(
        has("cmd+alt+left") && !has("cmd+alt+right"),
        "that sends an escape there"
    );
}

#[test]
fn the_profile_terminal_begins_with_is_read() {
    let path = "~/Library/Preferences/com.apple.Terminal.plist";
    let world = with(&[(path, include_bytes!("tests/com.apple.Terminal.plist"))]);
    let import = only(&world, true);
    assert_eq!(
        (import.font.as_deref(), import.font_size),
        (Some("Menlo"), Some(14.0))
    );
    assert_eq!((import.opacity, import.blur), (Some(0.85), Some(20)));
    assert_eq!(
        (import.cursor, import.cursor_blink),
        (Some(Cursor::Bar), Some(true))
    );
    assert_eq!(import.option_as_alt, Some(OptionAsAlt::Both));
    assert_eq!(
        (import.line_height, import.scrollback),
        (Some(1.1), Some(20_000))
    );
    let theme = import.theme.as_ref().unwrap();
    assert_eq!(theme.name, "Night");
    let dark = theme.dark.as_ref().unwrap();
    // In sRGB, in the generic space of older Macs, and in that of the screen.
    assert_eq!(dark.foreground, 0xC0CAF5);
    assert_eq!((dark.background, dark.ansi[1]), (0x1A1B26, 0xF7768E));
}

#[test]
fn a_file_is_known_by_what_is_in_it() {
    let files: [(&str, &[u8], &str, u32); 9] = [
        (
            "/x/Vampire.itermcolors",
            include_bytes!("tests/Vampire.itermcolors"),
            "Vampire",
            0x282A36,
        ),
        (
            "/x/Night.terminal",
            include_bytes!("tests/Night.terminal"),
            "Night",
            0x1A1B26,
        ),
        (
            "/x/ocean.yaml",
            include_bytes!("tests/base16.yaml"),
            "Ocean",
            0x2B303B,
        ),
        (
            "/x/one.yaml",
            include_bytes!("tests/base24.yaml"),
            "One Light",
            0xFAFAFA,
        ),
        ("/x/Tokyo", NIGHT, "Tokyo", 0x1A1B26),
        (
            "/x/ocean.toml",
            include_bytes!("tests/alacritty-ocean.toml"),
            "ocean",
            0x2B303B,
        ),
        (
            "/x/g.conf",
            include_bytes!("tests/kitty-theme.conf"),
            "Gruvbox Dark",
            0x282828,
        ),
        ("/x/config", b"theme = Night\n", "Night", 0x1A1B26),
        ("/x/any.txt", b"background #ffffff\n", "any", 0xFFFFFF),
    ];
    for (path, bytes, name, background) in files {
        let world = with(&[(path, bytes), ("/app/themes/Night", NIGHT)]);
        let import = open(path, &places(true), &world);
        let import = import.unwrap_or_else(|| panic!("{path} is not known"));
        assert_eq!(import.source, Source::File);
        assert!(import.keys.is_empty(), "{path}");
        let theme = import.theme.unwrap();
        let colors = theme.dark.or(theme.light).unwrap();
        assert_eq!(
            (theme.name.as_str(), colors.background),
            (name, background),
            "{path}"
        );
    }
    let light = with(&[("/x/one.yaml", include_bytes!("tests/base24.yaml"))]);
    let theme = open("/x/one.yaml", &places(false), &light)
        .unwrap()
        .theme
        .unwrap();
    let light = theme.light.unwrap();
    assert_eq!(
        (light.ansi[1], light.ansi[9], light.ansi[14]),
        (0xCA1243, 0xEC2258, 0x0083BC)
    );
    // What is none of them.
    for bytes in [
        &b"Dear Sir or Madam,\n"[..],
        b"",
        b"\xFF\xFE\x00",
        b"{\"a\": 1}",
        b"<html></html>",
    ] {
        let world = with(&[("/x/letter", bytes)]);
        assert_eq!(open("/x/letter", &places(true), &world), None);
    }
}

/// Every recorded file cut off anywhere, and with bytes turned over: nothing
/// that is read may stop the app.
#[test]
fn broken_files_are_passed_over() {
    let all: [(&str, &[u8]); 14] = [
        ("~/.config/ghostty/config", GHOSTTY),
        (
            "~/.config/kitty/kitty.conf",
            include_bytes!("tests/kitty.conf"),
        ),
        (
            "~/.config/alacritty/alacritty.toml",
            include_bytes!("tests/alacritty.toml"),
        ),
        (
            "~/.config/wezterm/wezterm.lua",
            include_bytes!("tests/wezterm.lua"),
        ),
        ("~/.config/foot/foot.ini", include_bytes!("tests/foot.ini")),
        ("~/.config/konsolerc", include_bytes!("tests/konsolerc")),
        (
            "~/.local/share/konsole/Mine.profile",
            include_bytes!("tests/Mine.profile"),
        ),
        (
            "/usr/share/konsole/Mirage.colorscheme",
            include_bytes!("tests/Mirage.colorscheme"),
        ),
        (
            "~/.var/app/app.devsuite.Ptyxis/config/glib-2.0/settings/keyfile",
            include_bytes!("tests/ptyxis.keyfile"),
        ),
        (
            "~/Library/Preferences/com.googlecode.iterm2.plist",
            include_bytes!("tests/com.googlecode.iterm2.plist"),
        ),
        (
            "~/Library/Preferences/com.apple.Terminal.plist",
            include_bytes!("tests/com.apple.Terminal.plist"),
        ),
        ("/x/Night.terminal", include_bytes!("tests/Night.terminal")),
        (
            "/x/Vampire.itermcolors",
            include_bytes!("tests/Vampire.itermcolors"),
        ),
        ("/x/base16.yaml", include_bytes!("tests/base16.yaml")),
    ];
    // The same ones every time.
    let mut seed = 7_u32;
    let mut next = |below: usize| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (seed >> 8) as usize % below
    };
    for (path, bytes) in all {
        for round in 0..60 {
            let mut broken = bytes.to_vec();
            if round % 2 == 0 {
                broken.truncate(next(bytes.len()));
            } else {
                for _ in 0..=round / 4 {
                    let at = next(bytes.len());
                    broken[at] = next(256) as u8;
                }
            }
            let mut world = with(&all);
            let path = path.replacen("~", "/home/me", 1);
            world.files.insert(path.clone(), broken);
            find(&places(true), &world);
            open(&path, &places(false), &world);
        }
    }
}

/// A list whose arrays name each other many times would fill the memory, one
/// that names itself never end.
#[test]
fn a_property_list_has_an_end() {
    let list = |objects: &[Vec<u8>]| {
        let mut bytes = b"bplist00".to_vec();
        let mut offsets = Vec::new();
        for object in objects {
            offsets.push(bytes.len() as u8);
            bytes.extend(object);
        }
        let from = bytes.len() as u64;
        bytes.extend(&offsets);
        bytes.extend([0; 6]);
        bytes.extend([1, 1]);
        bytes.extend((objects.len() as u64).to_be_bytes());
        bytes.extend(0_u64.to_be_bytes());
        bytes.extend(from.to_be_bytes());
        bytes
    };
    let twice = |of: u8| vec![0xA8, of, of, of, of, of, of, of, of];
    let mut bomb: Vec<_> = (1..13).map(twice).collect();
    bomb.push(vec![0x09]);
    assert_eq!(plist::read(&list(&bomb)), None);
    assert_eq!(
        plist::read(&list(&[vec![0xA1, 0]])),
        None,
        "it is in itself"
    );
    let small = plist::read(&list(&[vec![0xA1, 1], vec![0x51, b'x']]));
    assert_eq!(
        small,
        Some(plist::Value::Array(vec![plist::Value::Text("x".into())]))
    );
    let deep = format!(
        "<plist>{}{}</plist>",
        "<array>".repeat(5000),
        "</array>".repeat(5000)
    );
    assert_eq!(plist::read(deep.as_bytes()), None);
}

#[test]
fn neither_size_nor_number_of_files_goes_without_an_end() {
    let folder = std::env::temp_dir().join(format!("mphant-import-{}", std::process::id()));
    std::fs::create_dir_all(folder.join("ghostty")).unwrap();
    let config = folder.join("ghostty/config");
    let computer = Computer {
        gsettings: |_: &[&str]| None,
        shifted: |_: char| None,
        family: |_: &str| None,
    };
    let here = Places {
        home: folder.display().to_string(),
        config: folder.display().to_string(),
        ..Places::default()
    };
    // It says nothing: what is too large is not read at all.
    let file = std::fs::File::create(&config).unwrap();
    file.set_len(LARGEST_FILE + 1).unwrap();
    assert_eq!(find(&here, &computer), []);
    std::fs::write(&config, "font-size = 12\n").unwrap();
    assert_eq!(find(&here, &computer)[0].font_size, Some(12.0));
    // A folder and a pipe are none.
    std::fs::remove_file(&config).unwrap();
    std::fs::create_dir(&config).unwrap();
    assert_eq!(find(&here, &computer), []);
    std::fs::remove_dir_all(&folder).unwrap();

    // A chain of files that has no end ends, and what came before counts.
    let chain: Vec<(String, String)> = (0..200)
        .map(|at| {
            let path = format!("~/.config/ghostty/{at}");
            (
                path,
                format!("font-size = {}\nconfig-file = {}\n", 10 + at % 9, at + 1),
            )
        })
        .collect();
    let mut files: Vec<(&str, &[u8])> = chain
        .iter()
        .map(|(path, text)| (&**path, text.as_bytes()))
        .collect();
    files.push(("~/.config/ghostty/config", b"config-file = 0\n"));
    let world = with(&files);
    assert!(only(&world, false).font_size.is_some());
    assert!(world.read.borrow().len() < 100);
}
