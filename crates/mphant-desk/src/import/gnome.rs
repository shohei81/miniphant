//! GNOME Terminal and Ptyxis, whose profiles are among the settings of GNOME:
//! `gsettings` prints them. Those of a Ptyxis from Flathub stand in a file.

use super::text::{color, font, sections, switch, unquoted};
use super::{Colors, Import, Places, Source, World, named_theme, one_sided, two_sided};
use crate::TerminalColors;
use crate::config::{Cursor, MOST_LINES};
use crate::themes::ThemeFamily;

/// Settings by their names, as `gsettings` writes their values.
struct Settings(Vec<(String, String)>);

impl Settings {
    /// Of a schema, and of the profile it is about.
    fn ask(world: &dyn World, schema: &str) -> Option<Self> {
        let printed = world.gsettings(&["list-recursively", schema])?;
        let lines = printed.lines().filter_map(|line| {
            let mut parts = line.splitn(3, ' ').skip(1);
            Some((parts.next()?.to_string(), parts.next()?.trim().to_string()))
        });
        Some(Self(lines.collect())).filter(|all| !all.0.is_empty())
    }

    fn raw(&self, name: &str) -> Option<&str> {
        let mut all = self.0.iter();
        all.find(|(known, _)| known == name)
            .map(|(_, value)| &**value)
    }

    fn text(&self, name: &str) -> Option<&str> {
        self.raw(name).map(unquoted).filter(|text| !text.is_empty())
    }

    fn on(&self, name: &str) -> bool {
        self.raw(name).and_then(switch) == Some(true)
    }

    fn number(&self, name: &str) -> Option<f64> {
        self.raw(name)?.parse().ok()
    }

    fn color(&self, name: &str) -> Option<u32> {
        self.text(name).and_then(color)
    }

    /// What both have by the same names.
    fn common(&self, profile: &Self, import: &mut Import) {
        let cursor = profile.text("cursor-shape").or(self.text("cursor-shape"));
        import.cursor = match cursor {
            Some("block") => Some(Cursor::Block),
            Some("ibeam") => Some(Cursor::Bar),
            Some("underline") => Some(Cursor::Underline),
            _ => None,
        };
        let blink = profile
            .text("cursor-blink-mode")
            .or(self.text("cursor-blink-mode"));
        import.cursor_blink = blink.and_then(switch);
        let height = profile.number("cell-height-scale");
        import.line_height = height.filter(|height| *height != 1.0);
        let lines = profile.number("scrollback-lines").map(|lines| lines as u32);
        let is_endless =
            profile.on("scrollback-unlimited") || profile.raw("limit-scrollback") == Some("false");
        import.scrollback = if is_endless { Some(MOST_LINES) } else { lines };
    }
}

/// It stands in a path: only what a UUID has.
fn is_name(profile: &str) -> bool {
    !profile.is_empty() && profile.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

pub fn terminal(world: &dyn World) -> Option<Import> {
    let printed = world.gsettings(&["get", "org.gnome.Terminal.ProfilesList", "default"])?;
    let profile = unquoted(&printed);
    let schema = format!(
        "org.gnome.Terminal.Legacy.Profile:/org/gnome/terminal/legacy/profiles:/:{profile}/"
    );
    let settings = is_name(profile)
        .then(|| Settings::ask(world, &schema))
        .flatten()?;
    let mut import = Import::new(Source::GnomeTerminal, "gsettings");
    settings.common(&settings, &mut import);
    if !settings.on("use-system-font") {
        (import.font, import.font_size) = settings.text("font").map(font).unwrap_or_default();
    }
    let through = settings.number("background-transparency-percent");
    let through = through.filter(|_| settings.on("use-transparent-background"));
    import.opacity = through.map(|percent| 1.0 - percent / 100.0);

    let palette = settings.raw("palette").unwrap_or_default();
    let mut colors = Colors::default();
    let named = palette.split('\'').skip(1).step_by(2).map(color);
    for (slot, color) in colors.ansi.iter_mut().zip(named) {
        *slot = color;
    }
    if settings.on("cursor-colors-set") {
        colors.cursor = settings.color("cursor-background-color");
        colors.cursor_text = settings.color("cursor-foreground-color");
    }
    if settings.on("highlight-colors-set") {
        colors.selection = settings.color("highlight-background-color");
        colors.selection_text = settings.color("highlight-foreground-color");
    }
    let name = settings.text("visible-name").unwrap_or_default();
    let name = if name == "Unnamed" { "" } else { name };
    // On the grounds of the desktop, or on its own.
    let on = |background, foreground| {
        let on = Colors {
            background,
            foreground,
            ..colors.clone()
        };
        on.theme()
    };
    import.theme = if settings.on("use-theme-colors") {
        let (light, dark) = (Some(0xFF_FFFF), Some(0x1E_1E1E));
        on(light, dark)
            .zip(on(dark, light))
            .map(|(one, other)| two_sided(name, one, other))
    } else {
        let own = on(
            settings.color("background-color"),
            settings.color("foreground-color"),
        );
        own.map(|colors| one_sided(name, colors))
    };
    Some(import)
}

pub fn ptyxis(places: &Places, world: &dyn World) -> Option<Import> {
    let flatpak = format!("{}/.var/app/app.devsuite.Ptyxis", places.home);
    let (mut import, palette, data) =
        installed(places, world).or_else(|| in_flatpak(&flatpak, world))?;
    import.theme = match palette.as_str() {
        // What it has by itself.
        "" | "gnome" => Some(gnomes()),
        name => palette_file(
            &format!("{data}/org.gnome.Ptyxis/palettes/{name}.palette"),
            world,
        )
        .or_else(|| named_theme(name, places, world)),
    };
    if import.theme.is_none() {
        import.stays(&format!("palette “{palette}”"));
    }
    Some(import)
}

/// With the name of the palette, and the folder its own ones are in.
fn installed(places: &Places, world: &dyn World) -> Option<(Import, String, String)> {
    const APP: &str = "org.gnome.Ptyxis";
    let settings = Settings::ask(world, APP)?;
    let profile = settings
        .text("default-profile-uuid")
        .filter(|name| is_name(name))?;
    let schema = format!("{APP}.Profile:/org/gnome/Ptyxis/Profiles/{profile}/");
    let profile = Settings::ask(world, &schema)?;
    let (import, palette) = of_ptyxis(&settings, &profile, "gsettings");
    Some((import, palette, places.data.clone()))
}

fn in_flatpak(folder: &str, world: &dyn World) -> Option<(Import, String, String)> {
    let path = format!("{folder}/config/glib-2.0/settings/keyfile");
    let text = String::from_utf8_lossy(&world.read(&path)?).into_owned();
    let of = |end: &str| {
        let all = sections(&text).filter(|(section, ..)| section.ends_with(end));
        Settings(
            all.map(|(_, name, value)| (name.into(), value.into()))
                .collect(),
        )
    };
    let settings = of("/Ptyxis");
    let profile = settings
        .text("default-profile-uuid")
        .filter(|name| is_name(name));
    let profile = of(&format!("/Ptyxis/Profiles/{}", profile?));
    let (import, palette) = of_ptyxis(&settings, &profile, &path);
    Some((import, palette, format!("{folder}/data")))
}

fn of_ptyxis(settings: &Settings, profile: &Settings, from: &str) -> (Import, String) {
    let mut import = Import::new(Source::Ptyxis, from);
    settings.common(profile, &mut import);
    // A file has only what is not as it was.
    if settings.raw("use-system-font").and_then(switch) == Some(false) {
        (import.font, import.font_size) = settings.text("font-name").map(font).unwrap_or_default();
    }
    import.opacity = profile.number("opacity").filter(|opacity| *opacity < 1.0);
    (import, profile.text("palette").unwrap_or_default().into())
}

fn palette_file(path: &str, world: &dyn World) -> Option<ThemeFamily> {
    let text = String::from_utf8_lossy(&world.read(path)?).into_owned();
    let mut name = "";
    let (mut light, mut dark) = (Colors::default(), Colors::default());
    for (section, key, value) in sections(&text) {
        // Colours of no side are those of both.
        let sides: &mut [&mut Colors] = match section {
            "Light" => &mut [&mut light],
            "Dark" => &mut [&mut dark],
            _ => &mut [&mut light, &mut dark],
        };
        if key == "Name" {
            name = value;
        }
        for colors in sides {
            let slot = match key {
                "Background" => &mut colors.background,
                "Foreground" => &mut colors.foreground,
                "Cursor" | "CursorBackground" => &mut colors.cursor,
                "CursorForeground" => &mut colors.cursor_text,
                key => {
                    let index = key
                        .strip_prefix("Color")
                        .and_then(|key| key.parse::<usize>().ok());
                    match index.and_then(|index| colors.ansi.get_mut(index)) {
                        Some(slot) => slot,
                        None => continue,
                    }
                }
            };
            *slot = color(value);
        }
    }
    match (light.theme(), dark.theme()) {
        (Some(light), Some(dark)) => Some(two_sided(name, light, dark)),
        (one, other) => one.or(other).map(|colors| one_sided(name, colors)),
    }
}

/// The palette *GNOME* of Ptyxis (GPL-3.0-or-later, its colours are GNOME's own).
fn gnomes() -> ThemeFamily {
    let side = |background, foreground, ansi: [u32; 16]| {
        Some(TerminalColors {
            background,
            foreground,
            ansi: ansi.into(),
            cursor: Some(foreground),
            cursor_text: None,
            selection: None,
            selection_text: None,
        })
    };
    ThemeFamily {
        name: "GNOME".into(),
        light: side(
            0xFFFFFF,
            0x1D1D20,
            [
                0x1D1D20, 0xC01C28, 0x26A269, 0xA2734C, 0x12488B, 0xA347BA, 0x2AA1B3, 0xCFCFCF,
                0x5D5D5D, 0xF66151, 0x33D17A, 0xE9AD0C, 0x2A7BDE, 0xC061CB, 0x33C7DE, 0xFFFFFF,
            ],
        ),
        dark: side(
            0x1C1C1F,
            0xFFFFFF,
            [
                0x241F31, 0xC01C28, 0x2EC27E, 0xF5C211, 0x1E78E4, 0x9841BB, 0x0AB9DC, 0xC0BFBC,
                0x5E5C64, 0xED333B, 0x57E389, 0xF8E45C, 0x51A1FF, 0xC061CB, 0x4FD2FD, 0xF6F5F4,
            ],
        ),
    }
}
