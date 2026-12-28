//! What other terminals are set to, to import from: their colours, font and the
//! few settings the app has too. Each is read as that terminal reads it, with
//! the files it includes and the profile it starts with.
//!
//! These are files of strangers: how large and how many they can be has an end,
//! no command in them is run, and what is wrong in one is passed over.

mod alacritty;
mod apple;
mod base16;
mod foot;
mod ghostty;
mod gnome;
mod keys;
mod kitty;
mod konsole;
mod names;
mod plist;
mod text;
mod wezterm;

use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::Path;

use crate::config::{Cursor, LARGEST, LOWEST, MOST_LINES, OptionAsAlt, SMALLEST, TALLEST};
use crate::key::Key;
use crate::themes::{self, ThemeFamily};
use crate::{TerminalColors, palette};

/// A terminal one can import from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Ghostty,
    Iterm2,
    Terminal,
    Alacritty,
    Kitty,
    WezTerm,
    Ptyxis,
    GnomeTerminal,
    Konsole,
    Foot,
    /// One the user chose.
    File,
}

impl Source {
    pub(crate) const ALL: [Self; 10] = [
        Self::Ghostty,
        Self::Iterm2,
        Self::Terminal,
        Self::Alacritty,
        Self::Kitty,
        Self::WezTerm,
        Self::Ptyxis,
        Self::GnomeTerminal,
        Self::Konsole,
        Self::Foot,
    ];

    /// As its makers write it; none for a file.
    pub fn name(self) -> &'static str {
        match self {
            Self::Ghostty => "Ghostty",
            Self::Iterm2 => "iTerm2",
            Self::Terminal => "Terminal",
            Self::Alacritty => "Alacritty",
            Self::Kitty => "kitty",
            Self::WezTerm => "WezTerm",
            Self::Ptyxis => "Ptyxis",
            Self::GnomeTerminal => "GNOME Terminal",
            Self::Konsole => "Konsole",
            Self::Foot => "foot",
            Self::File => "",
        }
    }
}

/// What one of them is set to. What it leaves open is none.
#[derive(Debug, Clone, PartialEq)]
pub struct Import {
    pub(crate) source: Source,
    /// The file it stands in, or what else was asked.
    pub(crate) from: String,
    /// Its name is that of the theme there, which may be empty.
    pub(crate) theme: Option<ThemeFamily>,
    pub(crate) font: Option<String>,
    pub(crate) font_size: Option<f64>,
    pub(crate) opacity: Option<f64>,
    pub(crate) blur: Option<u32>,
    pub(crate) cursor: Option<Cursor>,
    pub(crate) cursor_blink: Option<bool>,
    pub(crate) option_as_alt: Option<OptionAsAlt>,
    pub(crate) line_height: Option<f64>,
    pub(crate) font_features: Vec<String>,
    pub(crate) scrollback: Option<u32>,
    pub(crate) keys: Vec<SplitKey>,
    /// What is set there and stays there, by the names it has.
    pub(crate) stays: Vec<String>,
}

/// A key that works splits there, and the command that does the same here.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SplitKey {
    pub key: Key,
    pub command: &'static str,
    /// The terminal has it by itself: nobody asked for it.
    pub usual: bool,
}

impl Import {
    pub(crate) fn new(source: Source, from: &str) -> Self {
        Self {
            source,
            from: from.into(),
            theme: None,
            font: None,
            font_size: None,
            opacity: None,
            blur: None,
            cursor: None,
            cursor_blink: None,
            option_as_alt: None,
            line_height: None,
            font_features: Vec::new(),
            scrollback: None,
            keys: Vec::new(),
            stays: Vec::new(),
        }
    }

    /// Nothing comes of it.
    fn is_empty(&self) -> bool {
        let empty = Self {
            stays: self.stays.clone(),
            ..Self::new(self.source, &self.from)
        };
        *self == empty
    }

    fn stays(&mut self, name: &str) {
        if !self.stays.iter().any(|known| known == name) {
            self.stays.push(name.into());
        }
    }

    /// As the app has it: only what it can be set to, `~` for the home folder,
    /// and keys by what they type.
    fn told(mut self, places: &Places, world: &dyn World) -> Self {
        if let Some(rest) = self.from.strip_prefix(&places.home)
            && rest.starts_with('/')
        {
            self.from = format!("~{rest}");
        }
        let in_range = |range: std::ops::RangeInclusive<f64>| move |n: &f64| range.contains(n);
        self.keys = std::mem::take(&mut self.keys)
            .into_iter()
            .filter_map(|bound| {
                let key = keys::typed(bound.key, world)?;
                Some(SplitKey { key, ..bound })
            })
            .collect();
        self.font = self.font.filter(|font| !font.trim().is_empty());
        self.font_size = self.font_size.filter(in_range(SMALLEST..=LARGEST));
        self.opacity = self.opacity.filter(|opacity| opacity.is_finite());
        self.opacity = self
            .opacity
            .map(|opacity| hundredths(opacity.clamp(0.0, 1.0)));
        self.blur = self.blur.map(|blur| blur.min(100));
        self.line_height = self.line_height.map(hundredths);
        self.line_height = self.line_height.filter(in_range(LOWEST..=TALLEST));
        self.scrollback = self.scrollback.map(|lines| lines.min(MOST_LINES));
        self
    }
}

fn hundredths(number: f64) -> f64 {
    (number * 100.0).round() / 100.0
}

/// Where the terminals of this computer have their files.
#[derive(Debug, Clone, Default)]
pub struct Places {
    /// The user's home folder.
    pub home: String,
    /// `~/.config`, or where the user has that.
    pub config: String,
    /// `~/.local/share`, or where the user has that.
    pub data: String,
    /// What comes with the system, such as `/usr/share`.
    pub shared: Vec<String>,
    /// More folders with themes as Ghostty has them.
    pub themes: Vec<String>,
    /// It is a Mac.
    pub mac: bool,
}

impl Places {
    /// A path as a configuration has it: `~` is the home folder, and what does
    /// not begin at the root stands beside the file.
    fn path(&self, written: &str, beside: &str) -> String {
        match written.strip_prefix('~') {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => {
                format!("{}{rest}", self.home)
            }
            _ if written.starts_with('/') => written.into(),
            _ => format!("{}/{written}", folder(beside)),
        }
    }
}

fn folder(file: &str) -> &str {
    file.rsplit_once('/').map_or("", |(folder, _)| folder)
}

fn stem(file: &str) -> &str {
    let name = file.rsplit('/').next().unwrap_or(file);
    name.rsplit_once('.')
        .map_or(name, |(stem, _)| if stem.is_empty() { name } else { stem })
}

/// This computer, as far as the readers see it.
pub trait World {
    /// What a file has; none without it, or when it is too large.
    fn read(&self, path: &str) -> Option<Vec<u8>>;
    /// The names of what is in a folder.
    fn names(&self, folder: &str) -> Vec<String>;
    /// What `gsettings` prints for these arguments.
    fn gsettings(&self, arguments: &[&str]) -> Option<String>;
    /// The family of a font that is named in another way, such as
    /// `JetBrainsMono-Regular`.
    fn family(&self, font: &str) -> Option<String>;
    /// What the key that types this character types with Shift, on the keyboard
    /// here; none to take an American one.
    fn shifted(&self, key: char) -> Option<char>;
}

/// How large a file can be. iTerm2 keeps all its profiles in one.
const LARGEST_FILE: u64 = 16 << 20;
/// How many files one configuration can be made of.
const MOST_FILES: usize = 64;

/// The computer the app runs on.
pub struct Computer<G, F, S> {
    /// Runs `gsettings`.
    pub gsettings: G,
    pub family: F,
    pub shifted: S,
}

impl<G, F, S> World for Computer<G, F, S>
where
    G: Fn(&[&str]) -> Option<String>,
    F: Fn(&str) -> Option<String>,
    S: Fn(char) -> Option<char>,
{
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        // Not a pipe or a device, which may never end.
        if !fs::metadata(path).ok()?.is_file() {
            return None;
        }
        let mut bytes = Vec::new();
        let file = fs::File::open(path).ok()?;
        file.take(LARGEST_FILE + 1).read_to_end(&mut bytes).ok()?;
        (bytes.len() as u64 <= LARGEST_FILE).then_some(bytes)
    }

    fn names(&self, folder: &str) -> Vec<String> {
        let entries = fs::read_dir(Path::new(folder)).into_iter().flatten();
        let names = entries.filter_map(|entry| entry.ok()?.file_name().into_string().ok());
        let mut names: Vec<String> = names.take(10_000).collect();
        names.sort();
        names
    }

    fn gsettings(&self, arguments: &[&str]) -> Option<String> {
        (self.gsettings)(arguments)
    }

    fn family(&self, font: &str) -> Option<String> {
        (self.family)(font)
    }

    fn shifted(&self, key: char) -> Option<char> {
        (self.shifted)(key)
    }
}

/// The files of one configuration. None is read twice, so that a loop ends.
struct Files<'a> {
    world: &'a dyn World,
    read: HashSet<String>,
}

impl<'a> Files<'a> {
    fn new(world: &'a dyn World) -> Self {
        Self {
            world,
            read: HashSet::new(),
        }
    }

    fn text(&mut self, path: &str) -> Option<String> {
        if self.read.len() >= MOST_FILES || !self.read.insert(path.into()) {
            return None;
        }
        let bytes = self.world.read(path)?;
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }
}

/// What there is on this computer, in the order to list it: only what something
/// would come of.
pub fn find(places: &Places, world: &dyn World) -> Vec<Import> {
    let all = Source::ALL.into_iter().filter_map(|source| match source {
        Source::Ghostty => ghostty::find(places, world),
        Source::Iterm2 => apple::iterm2(places, world),
        Source::Terminal => apple::terminal(places, world),
        Source::Alacritty => alacritty::find(places, world),
        Source::Kitty => kitty::find(places, world),
        Source::WezTerm => wezterm::find(places, world),
        Source::Ptyxis => gnome::ptyxis(places, world),
        Source::GnomeTerminal => gnome::terminal(world),
        Source::Konsole => konsole::find(places, world),
        Source::Foot => foot::find(places, world),
        Source::File => None,
    });
    all.map(|import| import.told(places, world))
        .filter(|import| !import.is_empty())
        .collect()
}

/// What Ghostty is set to, alone.
pub fn ghostty(places: &Places, world: &dyn World) -> Option<Import> {
    let import = ghostty::find(places, world)?.told(places, world);
    (!import.is_empty()).then_some(import)
}

/// The keys of a Ghostty that nobody has set to anything.
pub fn plain_ghostty(places: &Places, world: &dyn World) -> Import {
    ghostty::plain(places, world).told(places, world)
}

/// What a file has that the user chose, whichever of the kinds it is: a theme,
/// or the configuration of a terminal. None when it is none of them.
pub fn open(path: &str, places: &Places, world: &dyn World) -> Option<Import> {
    let bytes = world.read(path)?;
    let mut import = apple::file(path, &bytes, world).or_else(|| {
        let text = String::from_utf8_lossy(&bytes);
        base16::file(path, &text)
            .or_else(|| alacritty::file(path, places, world))
            .or_else(|| ghostty::file(path, &text, places, world))
            .or_else(|| kitty::file(path, places, world))
    })?;
    import.source = Source::File;
    // The file is called as its theme mostly, and what is in it may not say.
    if let Some(theme) = &mut import.theme
        && theme.name.is_empty()
    {
        theme.name = stem(path).into();
    }
    let import = import.told(places, world);
    (!import.is_empty()).then_some(import)
}

/// Colours that are found one after another.
#[derive(Debug, Clone, Default, PartialEq)]
struct Colors {
    background: Option<u32>,
    foreground: Option<u32>,
    cursor: Option<u32>,
    cursor_text: Option<u32>,
    selection: Option<u32>,
    selection_text: Option<u32>,
    ansi: [Option<u32>; 16],
}

impl Colors {
    fn any(&self) -> bool {
        *self != Self::default()
    }

    /// With what is not named as the terminal has it by itself.
    fn over(&self, own: &TerminalColors) -> TerminalColors {
        let ansi = self.ansi.iter().zip(&own.ansi);
        TerminalColors {
            background: self.background.unwrap_or(own.background),
            foreground: self.foreground.unwrap_or(own.foreground),
            ansi: ansi.map(|(set, own)| set.unwrap_or(*own)).collect(),
            cursor: self.cursor.or(own.cursor),
            cursor_text: self.cursor_text.or(own.cursor_text),
            selection: self.selection.or(own.selection),
            selection_text: self.selection_text.or(own.selection_text),
        }
    }

    /// Those of a theme, which says at least what is written on what.
    fn theme(&self) -> Option<TerminalColors> {
        let (background, foreground) = (self.background?, self.foreground?);
        let own = palette::own(palette::is_dark(background));
        let own = TerminalColors {
            background,
            foreground,
            cursor: None,
            selection: None,
            ..own
        };
        Some(self.over(&own))
    }
}

/// A theme of one side, on the one its ground belongs to.
fn one_sided(name: &str, colors: TerminalColors) -> ThemeFamily {
    let dark = palette::is_dark(colors.background);
    let (light, dark) = if dark {
        (None, Some(colors))
    } else {
        (Some(colors), None)
    };
    ThemeFamily {
        name: name.into(),
        light,
        dark,
    }
}

/// One of two sides, or of one where both are the same.
fn two_sided(name: &str, light: TerminalColors, dark: TerminalColors) -> ThemeFamily {
    if light == dark {
        return one_sided(name, dark);
    }
    ThemeFamily {
        name: name.into(),
        light: Some(light),
        dark: Some(dark),
    }
}

/// A theme that several terminals know by the same name: among those Ghostty
/// has, and those that come with the app.
fn named_theme(name: &str, places: &Places, world: &dyn World) -> Option<ThemeFamily> {
    // Where WezTerm has it from.
    let plain = name.split(" (").next().unwrap_or(name);
    for name in [name, plain] {
        if let Some(text) = ghostty::theme_file(name, places, world) {
            let colors = ghostty::colors(&text).theme()?;
            return Some(one_sided(name, colors));
        }
        if let Some(family) = themes::find(name) {
            let side = |dark| family.has(dark).then(|| family.plain(dark));
            return Some(ThemeFamily {
                name: family.name.into(),
                light: side(false),
                dark: side(true),
            });
        }
    }
    None
}

#[cfg(test)]
mod tests;
