//! iTerm2 and Terminal, which keep their profiles in property lists, and the
//! files they write of one: `.itermcolors` and `.terminal`.

use super::plist::{Archive, Value, read};
use super::{Colors, Import, Places, Source, World, keys, one_sided, two_sided};
use crate::TerminalColors;
use crate::config::{Cursor, MOST_LINES, OptionAsAlt};
use crate::key::{Code, Key};

pub fn iterm2(places: &Places, world: &dyn World) -> Option<Import> {
    let path = format!(
        "{}/Library/Preferences/com.googlecode.iterm2.plist",
        places.home
    );
    let settings = read(&world.read(&path)?)?;
    let profiles = settings.get("New Bookmarks")?.array();
    let first = settings.get("Default Bookmark Guid").and_then(Value::text);
    let profile = profiles
        .iter()
        .find(|profile| profile.get("Guid").and_then(Value::text) == first)
        .or(profiles.first())?;
    let mut import = Import::new(Source::Iterm2, &path);
    let text = |name: &str| profile.get(name).and_then(Value::text);
    let number = |name: &str| profile.get(name).and_then(Value::number);
    let on = |name: &str| profile.get(name).and_then(Value::on);
    // `JetBrainsMono-Regular 13`
    if let Some((name, size)) = text("Normal Font").and_then(|font| font.rsplit_once(' ')) {
        import.font = family(name, world);
        import.font_size = size.parse().ok();
    }
    let through = number("Transparency").filter(|through| *through > 0.0);
    import.opacity = through.map(|through| 1.0 - through);
    if through.is_some() && on("Blur") == Some(true) {
        import.blur = Some(number("Blur Radius").unwrap_or(20.0) as u32);
    }
    import.cursor = match number("Cursor Type") {
        Some(0.0) => Some(Cursor::Underline),
        Some(1.0) => Some(Cursor::Bar),
        Some(2.0) => Some(Cursor::Block),
        _ => None,
    };
    import.cursor_blink = on("Blinking Cursor");
    let sends = |name: &str| on(name).unwrap_or(false);
    import.option_as_alt = number("Option Key Sends").map(|_| {
        match (sends("Option Key Sends"), sends("Right Option Key Sends")) {
            (true, true) => OptionAsAlt::Both,
            (true, false) => OptionAsAlt::Left,
            (false, true) => OptionAsAlt::Right,
            (false, false) => OptionAsAlt::Off,
        }
    });
    import.line_height = number("Vertical Spacing").filter(|height| *height != 1.0);
    import.scrollback = match on("Unlimited Scrollback") {
        Some(true) => Some(MOST_LINES),
        _ => number("Scrollback Lines").map(|lines| lines as u32),
    };
    let name = text("Name")
        .filter(|name| *name != "Default")
        .unwrap_or_default();
    import.theme = if on("Use Separate Colors for Light and Dark Mode") == Some(true) {
        let (light, dark) = (
            of_iterm2(profile, " (Light)"),
            of_iterm2(profile, " (Dark)"),
        );
        match (light.theme(), dark.theme()) {
            (Some(light), Some(dark)) => Some(two_sided(name, light, dark)),
            (one, other) => one.or(other).map(|colors| one_sided(name, colors)),
        }
    } else {
        of_iterm2(profile, "")
            .theme()
            .map(|colors| one_sided(name, colors))
    };

    for (key, command) in ITERM2 {
        let key = keys::read(key, "").expect("it is written as Ghostty would");
        keys::bind(&mut import.keys, key, Some(command), true);
    }
    // The profile's count over those of all.
    for map in [settings.get("GlobalKeyMap"), profile.get("Keyboard Map")] {
        let Some(Value::Dict(map)) = map else {
            continue;
        };
        for (key, does) in map {
            let action = does.get("Action").and_then(Value::number);
            let command = action.and_then(|action| action_of(action as i64));
            match pressed(key) {
                Some(key) => keys::bind(&mut import.keys, key, command, false),
                None if command.is_some() => import.stays("Keyboard Map"),
                None => {}
            }
        }
    }
    if text("Background Image Location").is_some_and(|path| !path.is_empty()) {
        import.stays("Background Image");
    }
    if profile
        .get("Triggers")
        .is_some_and(|all| !all.array().is_empty())
    {
        import.stays("Triggers");
    }
    Some(import)
}

/// What the menus of iTerm2 have.
const ITERM2: [(&str, &str); 14] = [
    ("cmd+d", "window.vsplit"),
    ("cmd+shift+d", "window.split"),
    ("cmd+]", "window.next"),
    ("cmd+[", "window.previous"),
    ("cmd+alt+left", "window.left"),
    ("cmd+alt+right", "window.right"),
    ("cmd+alt+up", "window.up"),
    ("cmd+alt+down", "window.down"),
    ("cmd+shift+enter", "window.zoom"),
    ("cmd+ctrl+left", "window.narrower"),
    ("cmd+ctrl+right", "window.wider"),
    ("cmd+ctrl+up", "window.shorter"),
    ("cmd+ctrl+down", "window.taller"),
    ("cmd+w", "window.close"),
];

/// By the numbers of `iTermKeyBindingAction.h`.
fn action_of(action: i64) -> Option<&'static str> {
    Some(match action {
        18 => "window.left",
        19 => "window.right",
        20 => "window.up",
        21 => "window.down",
        28 => "window.split",
        29 => "window.vsplit",
        30 => "window.next",
        31 => "window.previous",
        _ => return None,
    })
}

/// `0xf702-0x280000-0x7b`: the character, what is held, and the key's code.
fn pressed(written: &str) -> Option<Key> {
    let mut parts = written.split('-').map(|part| {
        let part = part.strip_prefix("0x")?;
        u32::from_str_radix(part, 16).ok()
    });
    let (character, held) = (parts.next()??, parts.next()??);
    let holds = |bit: u32| held & bit != 0;
    let mut key = Key {
        shift: holds(0x2_0000),
        ctrl: holds(0x4_0000),
        alt: holds(0x8_0000),
        cmd: holds(0x10_0000),
        ..keys::NONE
    };
    key.code = match character {
        0xF700 => Code::Up,
        0xF701 => Code::Down,
        0xF702 => Code::Left,
        0xF703 => Code::Right,
        0xD => Code::Enter,
        0x9 => Code::Tab,
        character => {
            // The one that Shift makes of the key.
            key.shift = false;
            Code::Char(char::from_u32(character).filter(|c| !c.is_control())?)
        }
    };
    Some(key)
}

const ITERM2_NAMES: [&str; 6] = [
    "Background Color",
    "Foreground Color",
    "Cursor Color",
    "Cursor Text Color",
    "Selection Color",
    "Selected Text Color",
];

fn of_iterm2(profile: &Value, side: &str) -> Colors {
    let one = |name: &str| {
        let color = profile.get(&format!("{name}{side}"))?;
        let part = |name: &str| {
            color
                .get(&format!("{name} Component"))
                .and_then(Value::number)
        };
        let parts = [part("Red")?, part("Green")?, part("Blue")?];
        let is_wide = color.get("Color Space").and_then(Value::text) == Some("P3");
        Some(joined(if is_wide { narrowed(parts) } else { parts }))
    };
    let [
        background,
        foreground,
        cursor,
        cursor_text,
        selection,
        selection_text,
    ] = ITERM2_NAMES.map(one);
    Colors {
        background,
        foreground,
        cursor,
        cursor_text,
        selection,
        selection_text,
        ansi: std::array::from_fn(|index| one(&format!("Ansi {index} Color"))),
    }
}

fn joined(parts: [f64; 3]) -> u32 {
    parts.iter().fold(0, |all, part| {
        (all << 8) | (part.clamp(0.0, 1.0) * 255.0).round() as u32
    })
}

type Matrix = [[f64; 3]; 3];
type Convert = fn([f64; 3]) -> [f64; 3];

/// A colour of Display P3 as sRGB has it, as near as it can.
fn narrowed(parts: [f64; 3]) -> [f64; 3] {
    const TO_SRGB: Matrix = [
        [1.224_94, -0.224_94, 0.0],
        [-0.042_06, 1.042_06, 0.0],
        [-0.019_64, -0.078_64, 1.098_27],
    ];
    let linear = parts.map(|part| {
        if part <= 0.040_45 {
            part / 12.92
        } else {
            ((part + 0.055) / 1.055).powf(2.4)
        }
    });
    encoded(TO_SRGB, linear)
}

/// The same of the RGB that older Macs call the generic one.
fn generic(parts: [f64; 3]) -> [f64; 3] {
    const TO_SRGB: Matrix = [
        [1.025_25, -0.026_55, 0.001_30],
        [0.019_39, 0.948_03, 0.032_58],
        [-0.001_77, -0.001_44, 1.003_21],
    ];
    encoded(TO_SRGB, parts.map(|part| part.powf(1.8)))
}

fn encoded(by: Matrix, linear: [f64; 3]) -> [f64; 3] {
    by.map(|row| {
        let part: f64 = row.iter().zip(linear).map(|(by, part)| by * part).sum();
        if part <= 0.003_130_8 {
            part * 12.92
        } else {
            1.055 * part.powf(1.0 / 2.4) - 0.055
        }
    })
}

/// A font by its PostScript name, `JetBrainsMono-Regular`.
fn family(name: &str, world: &dyn World) -> Option<String> {
    let known = world.family(name);
    // Without what is behind the dash it is the family's more often than not.
    let guessed = || name.split('-').next().unwrap_or(name).to_string();
    // What a Mac's terminals have by themselves says nothing.
    Some(known.unwrap_or_else(guessed)).filter(|name| !name.starts_with('.'))
}

pub fn terminal(places: &Places, world: &dyn World) -> Option<Import> {
    let path = format!(
        "{}/Library/Preferences/com.apple.Terminal.plist",
        places.home
    );
    let settings = read(&world.read(&path)?)?;
    let name = settings.get("Default Window Settings")?.text()?;
    let profile = settings.get("Window Settings")?.get(name)?;
    Some(of_terminal(profile, name, &path, Source::Terminal, world))
}

fn of_terminal(
    profile: &Value,
    name: &str,
    path: &str,
    source: Source,
    world: &dyn World,
) -> Import {
    let mut import = Import::new(source, path);
    let number = |name: &str| profile.get(name).and_then(Value::number);
    let on = |name: &str| profile.get(name).and_then(Value::on);
    let archive = |name: &str| match profile.get(name) {
        Some(Value::Data(bytes)) => Archive::read(bytes),
        _ => None,
    };
    if let Some(font) = archive("Font") {
        let name = font.get("NSName").and_then(Value::text);
        import.font = name.and_then(|name| family(name, world));
        import.font_size = font.get("NSSize").and_then(Value::number);
    }
    let one = |name: &str| archive(name).and_then(|archive| color(&archive));
    const NAMES: [&str; 8] = [
        "Black", "Red", "Green", "Yellow", "Blue", "Magenta", "Cyan", "White",
    ];
    let ground = one("BackgroundColor");
    let opaque = |found: Option<(u32, f64)>| found.map(|(color, _)| color);
    let colors = Colors {
        background: opaque(ground),
        foreground: opaque(one("TextColor")),
        cursor: opaque(one("CursorColor")),
        selection: opaque(one("SelectionColor")),
        ansi: std::array::from_fn(|index| {
            let bright = if index < 8 { "" } else { "Bright" };
            opaque(one(&format!("ANSI{bright}{}Color", NAMES[index % 8])))
        }),
        ..Colors::default()
    };
    import.theme = colors
        .any()
        .then(|| one_sided(name, colors.over(&defaults())));
    let opacity = ground
        .map(|(_, opacity)| opacity)
        .filter(|opacity| *opacity < 1.0);
    import.opacity = opacity;
    let blurs = opacity.is_some() && number("BackgroundBlur").is_some_and(|blur| blur > 0.0);
    import.blur = blurs.then_some(20);
    import.cursor = match number("CursorType") {
        Some(0.0) => Some(Cursor::Block),
        Some(1.0) => Some(Cursor::Underline),
        Some(2.0) => Some(Cursor::Bar),
        _ => None,
    };
    import.cursor_blink = on("CursorBlink");
    let is_alt = on("useOptionAsMetaKey");
    import.option_as_alt = is_alt.map(|on| {
        if on {
            OptionAsAlt::Both
        } else {
            OptionAsAlt::Off
        }
    });
    import.line_height = number("FontHeightSpacing").filter(|height| *height != 1.0);
    import.scrollback = match on("ShouldLimitScrollback") {
        Some(true) => number("ScrollbackLines").map(|lines| lines as u32),
        _ => None,
    };
    import
}

/// An `NSColor`, and how opaque it is.
fn color(archive: &Archive) -> Option<(u32, f64)> {
    // `0.1 0.2 0.3 0.9`, with a zero at its end mostly.
    let numbers = |name: &str| -> Option<Vec<f64>> {
        let Some(Value::Data(bytes)) = archive.get(name) else {
            return None;
        };
        let text = String::from_utf8_lossy(bytes);
        let all = text.trim_end_matches('\0').split_whitespace();
        all.map(|part| part.parse().ok()).collect()
    };
    let number = |value: Option<&Value>| value.and_then(Value::number).map(|n| n as i64);
    let own_space = number(
        archive
            .get("NSCustomColorSpace")
            .and_then(|own| own.get("NSID")),
    );
    let is_device = matches!(number(archive.get("NSColorSpace")), Some(2 | 4));
    let (parts, convert): (_, Convert) = match own_space {
        // sRGB and Display P3 beside what older Macs read.
        Some(7) => (numbers("NSComponents")?, |parts| parts),
        Some(11) => (numbers("NSComponents")?, narrowed),
        _ if is_device => (numbers("NSRGB").or(numbers("NSWhite"))?, |parts| parts),
        _ => (numbers("NSRGB").or(numbers("NSWhite"))?, generic),
    };
    let (parts, opacity) = match parts[..] {
        [red, green, blue, opacity] => ([red, green, blue], opacity),
        [red, green, blue] => ([red, green, blue], 1.0),
        [white, opacity] => ([white; 3], opacity),
        [white] => ([white; 3], 1.0),
        _ => return None,
    };
    Some((joined(convert(parts)), opacity))
}

/// What Terminal shows where a profile says nothing.
fn defaults() -> TerminalColors {
    TerminalColors {
        background: 0xFFFFFF,
        foreground: 0x000000,
        ansi: vec![
            0x000000, 0xC23621, 0x25BC24, 0xADAD27, 0x492EE1, 0xD338D3, 0x33BBC8, 0xCBCCCD,
            0x818383, 0xFC391F, 0x31E722, 0xEAEC23, 0x5833FF, 0xF935F8, 0x14F0F0, 0xE9EBEB,
        ],
        cursor: None,
        cursor_text: None,
        selection: None,
        selection_text: None,
    }
}

/// An `.itermcolors` or a `.terminal`, whatever it is called.
pub fn file(path: &str, bytes: &[u8], world: &dyn World) -> Option<Import> {
    let list = read(bytes)?;
    if let Some(theme) = of_iterm2(&list, "").theme() {
        let mut import = Import::new(Source::File, path);
        let light = of_iterm2(&list, " (Light)").theme();
        let dark = of_iterm2(&list, " (Dark)").theme();
        import.theme = Some(match light.zip(dark) {
            Some((light, dark)) => two_sided("", light, dark),
            None => one_sided("", theme),
        });
        return Some(import);
    }
    let name = list.get("name").and_then(Value::text).unwrap_or_default();
    Some(of_terminal(&list, name, path, Source::File, world))
}
