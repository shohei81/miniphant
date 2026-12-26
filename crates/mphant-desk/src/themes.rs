//! The colour themes that ship with the apps, by families: a light and a dark
//! one where there are both.
//!
//! The files they were read from are those of [iTerm2-Color-Schemes], which
//! Ghostty ships too (MIT, copyright (c) 2011 to present Mark Badolato). Each
//! theme belongs to its author:
//!
//! | theme | by | licence |
//! | --- | --- | --- |
//! | Tokyo Night | Enkia; this version Folke Lemaitre, tokyonight.nvim | MIT; Apache-2.0 |
//! | Catppuccin | Catppuccin | MIT |
//! | Gruvbox | Pavel Pertsev | MIT |
//! | Rosé Pine | Rosé Pine | MIT |
//! | Everforest | sainnhe | MIT |
//! | Solarized | Ethan Schoonover | MIT |
//! | GitHub | GitHub, Primer | MIT |
//! | One | GitHub, Atom | MIT |
//! | Ayu | Ike Ku | MIT |
//! | Kanagawa | Tommaso Laurenzi | MIT |
//! | Nord | Sven Greb and Arctic Ice Studio | MIT |
//! | Dracula | Dracula Theme | MIT |
//!
//! Solarized has the colours its author published, not those iTerm2 changed,
//! but for the bright black of the dark one, which is its ground there and
//! could not be read.
//!
//! The table has the authors' colours. [`Family::colors`] moves those that
//! cannot be read on their ground, which is most hues of the light ones.
//!
//! [iTerm2-Color-Schemes]: https://github.com/mbadolato/iTerm2-Color-Schemes

use crate::{TerminalColors, palette};

/// Something the setting `colors` can be, with a few colours to show it by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeChoice {
    /// As the configuration file has it.
    pub value: String,
    /// To show.
    pub name: String,
    /// None when there is only a dark one, which then counts for both.
    pub light: Option<Swatch>,
    pub dark: Option<Swatch>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Swatch {
    pub background: u32,
    pub foreground: u32,
    /// Red, yellow, green, cyan, blue and magenta.
    pub hues: Vec<u32>,
}

impl Swatch {
    pub(crate) fn of(colors: &TerminalColors) -> Self {
        Self {
            background: colors.background,
            foreground: colors.foreground,
            hues: [1, 3, 2, 6, 4, 5]
                .into_iter()
                .filter_map(|index| colors.ansi.get(index).copied())
                .collect(),
        }
    }
}

/// Ground, text, cursor and selection, then the sixteen.
type Colors = [u32; 20];

pub(crate) struct Family {
    pub name: &'static str,
    light: Option<&'static Colors>,
    dark: Option<&'static Colors>,
}

const fn family(
    name: &'static str,
    light: Option<&'static Colors>,
    dark: Option<&'static Colors>,
) -> Family {
    Family { name, light, dark }
}

impl Family {
    /// The member for a light or dark desktop, else the only one there is, its
    /// text legible.
    pub fn colors(&self, dark: bool) -> TerminalColors {
        let (wanted, other) = if dark {
            (self.dark, self.light)
        } else {
            (self.light, self.dark)
        };
        let [background, foreground, cursor, selection, ansi @ ..] =
            *wanted.or(other).expect("every family has a member");
        let colors = TerminalColors {
            background,
            foreground,
            ansi: ansi.to_vec(),
            cursor: Some(cursor),
            selection: Some(selection),
        };
        palette::legible(colors, 1.0)
    }

    pub fn has(&self, dark: bool) -> bool {
        if dark { self.dark } else { self.light }.is_some()
    }
}

/// A family with all its colours.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeFamily {
    pub name: String,
    /// None when there is only a dark one, which then counts for both.
    pub light: Option<TerminalColors>,
    pub dark: Option<TerminalColors>,
}

/// All themes, in the order to list them.
pub fn theme_families() -> Vec<ThemeFamily> {
    ALL.iter()
        .map(|family| ThemeFamily {
            name: family.name.into(),
            light: family.has(false).then(|| family.colors(false)),
            dark: family.has(true).then(|| family.colors(true)),
        })
        .collect()
}

/// By its name in any case, `Rose Pine` and `tokyo-night` too.
pub(crate) fn find(name: &str) -> Option<&'static Family> {
    let plain = |name: &str| -> String {
        name.chars()
            .filter(|c| !matches!(c, ' ' | '-' | '_'))
            .flat_map(char::to_lowercase)
            .map(|c| if c == 'é' { 'e' } else { c })
            .collect()
    };
    let name = plain(name);
    ALL.iter().find(|family| plain(family.name) == name)
}

#[rustfmt::skip]
pub(crate) const ALL: &[Family] = &[
    family("Tokyo Night", Some(&[
        0xE1E2E7, 0x3760BF, 0x3760BF, 0x99A7DF,
        0xE9E9ED, 0xF52A65, 0x587539, 0x8C6C3E, 0x2E7DE9, 0x9854F1, 0x007197, 0x6172B0,
        0xA1A6C5, 0xF52A65, 0x587539, 0x8C6C3E, 0x2E7DE9, 0x9854F1, 0x007197, 0x3760BF,
    ]), Some(&[
        0x1A1B26, 0xC0CAF5, 0xC0CAF5, 0x283457,
        0x15161E, 0xF7768E, 0x9ECE6A, 0xE0AF68, 0x7AA2F7, 0xBB9AF7, 0x7DCFFF, 0xA9B1D6,
        0x414868, 0xF7768E, 0x9ECE6A, 0xE0AF68, 0x7AA2F7, 0xBB9AF7, 0x7DCFFF, 0xC0CAF5,
    ])),
    family("Catppuccin", Some(&[
        0xEFF1F5, 0x4C4F69, 0xDC8A78, 0xDC8A78,
        0xBCC0CC, 0xD20F39, 0x40A02B, 0xDF8E1D, 0x1E66F5, 0xEA76CB, 0x179299, 0x5C5F77,
        0xACB0BE, 0xE7103F, 0x46B02F, 0xE49931, 0x3878F6, 0xEF95D7, 0x19A1A8, 0x6C6F85,
    ]), Some(&[
        0x1E1E2E, 0xCDD6F4, 0xF5E0DC, 0xF5E0DC,
        0x45475A, 0xF38BA8, 0xA6E3A1, 0xF9E2AF, 0x89B4FA, 0xF5C2E7, 0x94E2D5, 0xBAC2DE,
        0x585B70, 0xF7AEC2, 0xC2ECBF, 0xFCD682, 0xAECCFC, 0xF398DA, 0xB1EAE1, 0xA6ADC8,
    ])),
    family("Gruvbox", Some(&[
        0xFBF1C7, 0x3C3836, 0x3C3836, 0x3C3836,
        0xFBF1C7, 0xCC241D, 0x98971A, 0xD79921, 0x458588, 0xB16286, 0x689D6A, 0x7C6F64,
        0x928374, 0x9D0006, 0x79740E, 0xB57614, 0x076678, 0x8F3F71, 0x427B58, 0x3C3836,
    ]), Some(&[
        0x282828, 0xEBDBB2, 0xEBDBB2, 0x665C54,
        0x282828, 0xCC241D, 0x98971A, 0xD79921, 0x458588, 0xB16286, 0x689D6A, 0xA89984,
        0x928374, 0xFB4934, 0xB8BB26, 0xFABD2F, 0x83A598, 0xD3869B, 0x8EC07C, 0xEBDBB2,
    ])),
    family("Rosé Pine", Some(&[
        0xFAF4ED, 0x575279, 0x575279, 0xDFDAD9,
        0xF2E9E1, 0xB4637A, 0x286983, 0xEA9D34, 0x56949F, 0x907AA9, 0xD7827E, 0x575279,
        0x9893A5, 0xB4637A, 0x286983, 0xEA9D34, 0x56949F, 0x907AA9, 0xD7827E, 0x575279,
    ]), Some(&[
        0x191724, 0xE0DEF4, 0xE0DEF4, 0x403D52,
        0x26233A, 0xEB6F92, 0x31748F, 0xF6C177, 0x9CCFD8, 0xC4A7E7, 0xEBBCBA, 0xE0DEF4,
        0x6E6A86, 0xEB6F92, 0x31748F, 0xF6C177, 0x9CCFD8, 0xC4A7E7, 0xEBBCBA, 0xE0DEF4,
    ])),
    family("Everforest", Some(&[
        0xEFEBD4, 0x5C6A72, 0xF57D26, 0xEAEDC8,
        0x7A8478, 0xE67E80, 0x9AB373, 0xC1A266, 0x7FBBB3, 0xD699B6, 0x83C092, 0xB2AF9F,
        0xA6B0A0, 0xF85552, 0x8DA101, 0xDFA000, 0x3A94C5, 0xDF69BA, 0x35A77C, 0xFFFBEF,
    ]), Some(&[
        0x232A2E, 0xD3C6AA, 0xE69875, 0x543A48,
        0x7A8478, 0xE67E80, 0xA7C080, 0xDBBC7F, 0x7FBBB3, 0xD699B6, 0x83C092, 0xF2EFDF,
        0xA6B0A0, 0xF85552, 0x8DA101, 0xDFA000, 0x3A94C5, 0xDF69BA, 0x35A77C, 0xFFFBEF,
    ])),
    family("Solarized", Some(&[
        0xFDF6E3, 0x657B83, 0x657B83, 0xEEE8D5,
        0x073642, 0xDC322F, 0x859900, 0xB58900, 0x268BD2, 0xD33682, 0x2AA198, 0xEEE8D5,
        0x002B36, 0xCB4B16, 0x586E75, 0x657B83, 0x839496, 0x6C71C4, 0x93A1A1, 0xFDF6E3,
    ]), Some(&[
        0x002B36, 0x839496, 0x839496, 0x073642,
        0x073642, 0xDC322F, 0x859900, 0xB58900, 0x268BD2, 0xD33682, 0x2AA198, 0xEEE8D5,
        0x586E75, 0xCB4B16, 0x586E75, 0x657B83, 0x839496, 0x6C71C4, 0x93A1A1, 0xFDF6E3,
    ])),
    family("GitHub", Some(&[
        0xFFFFFF, 0x1F2328, 0x0969DA, 0x1F2328,
        0x24292F, 0xCF222E, 0x116329, 0x4D2D00, 0x0969DA, 0x8250DF, 0x1B7C83, 0x6E7781,
        0x57606A, 0xA40E26, 0x1A7F37, 0x633C01, 0x218BFF, 0xA475F9, 0x3192AA, 0x8C959F,
    ]), Some(&[
        0x0D1117, 0xE6EDF3, 0x2F81F7, 0xE6EDF3,
        0x484F58, 0xFF7B72, 0x3FB950, 0xD29922, 0x58A6FF, 0xBC8CFF, 0x39C5CF, 0xB1BAC4,
        0x6E7681, 0xFFA198, 0x56D364, 0xE3B341, 0x79C0FF, 0xD2A8FF, 0x56D4DD, 0xFFFFFF,
    ])),
    family("One", Some(&[
        0xF9F9F9, 0x2A2C33, 0xBBBBBB, 0xD0DFFC,
        0x000000, 0xDE3E35, 0x3F953A, 0xD2B67C, 0x2F5AF3, 0x950095, 0x3F953A, 0xBBBBBB,
        0x000000, 0xDE3E35, 0x3F953A, 0xD2B67C, 0x2F5AF3, 0xA00095, 0x3F953A, 0xFFFFFF,
    ]), Some(&[
        0x21252B, 0xABB2BF, 0xABB2BF, 0x323844,
        0x21252B, 0xE06C75, 0x98C379, 0xE5C07B, 0x61AFEF, 0xC678DD, 0x56B6C2, 0xABB2BF,
        0x767676, 0xE06C75, 0x98C379, 0xE5C07B, 0x61AFEF, 0xC678DD, 0x56B6C2, 0xABB2BF,
    ])),
    family("Ayu", Some(&[
        0xF8F9FA, 0x5C6166, 0xFFAA33, 0x035BD6,
        0x000000, 0xEA6C6D, 0x6CBF43, 0xECA944, 0x3199E1, 0x9E75C7, 0x46BA94, 0xBABABA,
        0x686868, 0xF07171, 0x86B300, 0xF2AE49, 0x399EE6, 0xA37ACC, 0x4CBF99, 0xD1D1D1,
    ]), Some(&[
        0x0B0E14, 0xBFBDB6, 0xE6B450, 0x409FFF,
        0x11151C, 0xEA6C73, 0x7FD962, 0xF9AF4F, 0x53BDFA, 0xCDA1FA, 0x90E1C6, 0xC7C7C7,
        0x686868, 0xF07178, 0xAAD94C, 0xFFB454, 0x59C2FF, 0xD2A6FF, 0x95E6CB, 0xFFFFFF,
    ])),
    family("Kanagawa", Some(&[
        0xF2ECBC, 0x545464, 0x43436C, 0x545464,
        0x1F1F28, 0xC84053, 0x6F894E, 0x77713F, 0x4D699B, 0xB35B79, 0x597B75, 0x545464,
        0x8A8980, 0xD7474B, 0x6E915F, 0x836F4A, 0x6693BF, 0x624C83, 0x5E857A, 0x43436C,
    ]), Some(&[
        0x1F1F28, 0xDCD7BA, 0xDCD7BA, 0xDCD7BA,
        0x090618, 0xC34043, 0x76946A, 0xC0A36E, 0x7E9CD8, 0x957FB8, 0x6A9589, 0xC8C093,
        0x727169, 0xE82424, 0x98BB6C, 0xE6C384, 0x7FB4CA, 0x938AA9, 0x7AA89F, 0xDCD7BA,
    ])),
    family("Nord", None, Some(&[
        0x2E3440, 0xD8DEE9, 0xECEFF4, 0xECEFF4,
        0x3B4252, 0xBF616A, 0xA3BE8C, 0xEBCB8B, 0x81A1C1, 0xB48EAD, 0x88C0D0, 0xE5E9F0,
        0x596377, 0xBF616A, 0xA3BE8C, 0xEBCB8B, 0x81A1C1, 0xB48EAD, 0x8FBCBB, 0xECEFF4,
    ])),
    family("Dracula", None, Some(&[
        0x282A36, 0xF8F8F2, 0xF8F8F2, 0x44475A,
        0x21222C, 0xFF5555, 0x50FA7B, 0xF1FA8C, 0xBD93F9, 0xFF79C6, 0x8BE9FD, 0xF8F8F2,
        0x6272A4, 0xFF6E6E, 0x69FF94, 0xFFFFA5, 0xD6ACFF, 0xFF92DF, 0xA4FFFF, 0xFFFFFF,
    ])),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Desk, SettingKind, SettingValue};

    #[test]
    fn a_swatch_has_the_colours_one_gets() {
        let mut desk = Desk::new(None);
        for opacity in ["", "opacity = 0.7\n"] {
            desk.configure(&format!("[appearance]\n{opacity}"));
            let settings = desk.settings();
            let choices = settings
                .pages
                .iter()
                .flat_map(|page| &page.groups)
                .flat_map(|group| &group.rows)
                .find_map(|setting| match &setting.kind {
                    SettingKind::Theme { choices } => Some(choices),
                    _ => None,
                })
                .unwrap();
            assert_eq!(choices.len(), ALL.len() + 2);
            for choice in choices {
                let value = SettingValue::Text(choice.value.clone());
                desk.preview_setting("appearance.colors", value);
                for (dark, swatch) in [(false, &choice.light), (true, &choice.dark)] {
                    if let Some(swatch) = swatch {
                        let colors = desk.look(dark).colors;
                        assert_eq!(*swatch, Swatch::of(&colors), "{} {dark}", choice.name);
                    }
                }
            }
            desk.end_preview();
        }
    }

    #[test]
    fn a_family_gives_the_member_for_the_desktop() {
        let tokyo = find("tokyo-night").unwrap();
        assert_eq!(tokyo.colors(true).background, 0x1A1B26);
        assert_eq!(tokyo.colors(false).background, 0xE1E2E7);
        assert_eq!(find("Rose Pine").unwrap().name, "Rosé Pine");
        let dracula = find("Dracula").unwrap();
        assert_eq!(dracula.colors(false), dracula.colors(true));
        assert!(!dracula.has(false));
        assert!(find("Tokyo").is_none());
        // A light one is light and a dark one dark.
        for family in ALL {
            assert!(
                crate::palette::palette(&family.colors(true)).dark,
                "{}",
                family.name
            );
            if family.light.is_some() {
                assert!(
                    !crate::palette::palette(&family.colors(false)).dark,
                    "{}",
                    family.name
                );
            }
        }
    }
}
