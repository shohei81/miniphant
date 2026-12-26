//! The system's fonts, looked up once for the process.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use resvg::usvg::fontdb::{Database, Family, ID, Query, Stretch, Style, Weight};
use resvg::usvg::{Font, FontData, FontFamily, FontKey, FontResolver};
use skrifa::{FontRef, MetadataProvider};

/// What the generic families stand for where the system names none that is
/// installed.
const SANS: &[&str] = &[
    "Helvetica Neue",
    "Roboto",
    "Noto Sans",
    "Adwaita Sans",
    "Cantarell",
    "DejaVu Sans",
    "Liberation Sans",
];
const SERIF: &[&str] = &["Times", "Noto Serif", "DejaVu Serif", "Liberation Serif"];
const MONO: &[&str] = &[
    "Menlo",
    "Noto Sans Mono",
    "Droid Sans Mono",
    "Adwaita Mono",
    "DejaVu Sans Mono",
    "Liberation Mono",
];

/// Where to look first for a character the chosen font lacks. Japanese before
/// any other font with Han characters, which would show their Chinese shapes.
const FALLBACK: &[&str] = &[
    "Hiragino Sans",
    "Hiragino Kaku Gothic ProN",
    "Noto Sans CJK JP",
    "Noto Sans JP",
    "Source Han Sans JP",
    "Source Han Sans",
    "IPAexGothic",
    "IPAGothic",
    "VL PGothic",
    "TakaoPGothic",
    "Droid Sans Fallback",
    "Apple Color Emoji",
    "Noto Color Emoji",
    "Menlo",
    "DejaVu Sans",
    "Noto Sans Symbols",
    "Noto Sans Symbols 2",
    "Noto Sans Symbols2",
];

pub struct Fonts(Mutex<State>);

struct State {
    db: Database,
    /// A face's key is its place here.
    faces: Vec<ID>,
    /// Which face has a character, regular or bold. Asking every font on the
    /// system takes a while.
    covering: HashMap<(char, bool), Option<ID>>,
    /// Whether the sans serif font has a character.
    ordinary: HashMap<char, bool>,
}

/// Names, as a `font-family`, whichever font has `c`.
pub fn family_for(c: char) -> String {
    format!("{COVERING}{:x}", c as u32)
}

const COVERING: &str = "mphant-";

/// The first call reads what fonts there are.
pub fn system() -> &'static Fonts {
    static FONTS: OnceLock<Fonts> = OnceLock::new();
    FONTS.get_or_init(|| {
        let mut db = Database::new();
        // Knows macOS, iOS and Linux.
        db.load_system_fonts();
        #[cfg(target_os = "android")]
        for folder in ["/system/fonts", "/product/fonts", "/data/fonts"] {
            db.load_fonts_dir(folder);
        }
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        {
            db.set_sans_serif_family("Helvetica Neue");
            db.set_monospace_family("Menlo");
        }
        if let Some(name) = missing(&db, Family::SansSerif, SANS) {
            db.set_sans_serif_family(name);
        }
        if let Some(name) = missing(&db, Family::Serif, SERIF) {
            db.set_serif_family(name);
        }
        if let Some(name) = missing(&db, Family::Monospace, MONO) {
            db.set_monospace_family(name);
        }
        Fonts(Mutex::new(State {
            faces: db.faces().map(|face| face.id).collect(),
            db,
            covering: HashMap::new(),
            ordinary: HashMap::new(),
        }))
    })
}

/// The first of `names` that is installed, if what `family` stands for is not.
fn missing(db: &Database, family: Family, names: &[&'static str]) -> Option<&'static str> {
    let installed = |family| {
        db.query(&Query {
            families: &[family],
            ..Query::default()
        })
        .is_some()
    };
    if installed(family) {
        return None;
    }
    names
        .iter()
        .copied()
        .find(|name| installed(Family::Name(name)))
}

impl Fonts {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The font `c` needs when one for Latin text has no such character.
    pub fn instead(&self, c: char) -> Option<ID> {
        let mut state = self.state();
        if state.ordinary(c) {
            return None;
        }
        state.covering(c, 400)
    }

    /// The font to draw `c` with when the formula's own fonts lack it.
    pub fn covering(&self, c: char) -> Option<FontData> {
        let mut state = self.state();
        let id = state.covering(c, 400)?;
        state.data(id)
    }
}

impl State {
    /// Whether `c` is one that a font for Latin text has.
    fn ordinary(&mut self, c: char) -> bool {
        // Lines and blocks only join within one monospaced font.
        if c.is_ascii() || matches!(c, '\u{2500}'..='\u{259f}') {
            return true;
        }
        if let Some(known) = self.ordinary.get(&c) {
            return *known;
        }
        let sans = self.db.query(&Query {
            families: &[Family::SansSerif],
            ..Query::default()
        });
        let ordinary = sans.is_some_and(|id| self.has(id, c));
        self.ordinary.insert(c, ordinary);
        ordinary
    }

    fn key(&self, id: ID) -> Option<FontKey> {
        let place = self.faces.iter().position(|face| *face == id)?;
        Some(FontKey(place as u64))
    }

    fn covering(&mut self, c: char, weight: u16) -> Option<ID> {
        let bold = weight >= 600;
        if let Some(known) = self.covering.get(&(c, bold)) {
            return *known;
        }
        let weight = Weight(if bold { 700 } else { 400 });
        let found = FALLBACK
            .iter()
            .filter_map(|name| {
                self.db.query(&Query {
                    families: &[Family::Name(name)],
                    weight,
                    ..Query::default()
                })
            })
            .find(|id| self.has(*id, c))
            .or_else(|| {
                let plain = self
                    .db
                    .faces()
                    .filter(|face| face.style == Style::Normal && face.stretch == Stretch::Normal);
                let near = |face: ID| {
                    self.db
                        .face(face)
                        .map_or(u16::MAX, |face| face.weight.0.abs_diff(weight.0))
                };
                plain
                    .map(|face| face.id)
                    .filter(|id| self.has(*id, c))
                    .min_by_key(|id| near(*id))
            });
        self.covering.insert((c, bold), found);
        found
    }

    fn has(&self, id: ID, c: char) -> bool {
        self.db
            .with_face_data(id, |data, index| {
                FontRef::from_index(data, index)
                    .ok()
                    .and_then(|font| font.charmap().map(c))
            })
            .flatten()
            .is_some()
    }

    fn data(&mut self, id: ID) -> Option<FontData> {
        // SAFETY: the mapping is only wrong if another process rewrites an
        // installed font in place. Installers replace the file, which leaves
        // the mapped one as it was; every toolkit relies on that. A copy would
        // be some 20 MB for each Japanese font.
        let (data, index) = unsafe { self.db.make_shared_face_data(id) }?;
        Some(FontData { data, index })
    }
}

/// The character whose font [`family_for`] asked for.
fn covered(font: &Font) -> Option<char> {
    let [FontFamily::Named(name)] = font.families() else {
        return None;
    };
    char::from_u32(u32::from_str_radix(name.strip_prefix(COVERING)?, 16).ok()?)
}

impl FontResolver for Fonts {
    fn select_font(&self, font: &Font) -> Option<FontKey> {
        let mut state = self.state();
        if let Some(c) = covered(font) {
            let id = state.covering(c, font.weight())?;
            return state.key(id);
        }
        let mut families: Vec<Family> = font
            .families()
            .iter()
            .map(|family| match family {
                FontFamily::Serif => Family::Serif,
                FontFamily::SansSerif => Family::SansSerif,
                FontFamily::Cursive => Family::Cursive,
                FontFamily::Fantasy => Family::Fantasy,
                FontFamily::Monospace => Family::Monospace,
                FontFamily::Named(name) => match name.as_str() {
                    "ui-monospace" => Family::Monospace,
                    "ui-serif" => Family::Serif,
                    "system-ui" | "ui-sans-serif" | "-apple-system" | "BlinkMacSystemFont" => {
                        Family::SansSerif
                    }
                    name => Family::Name(name),
                },
            })
            .collect();
        families.push(Family::SansSerif);
        let id = state
            .db
            .query(&Query {
                families: &families,
                weight: Weight(font.weight()),
                stretch: font.stretch().into(),
                style: font.style().into(),
            })
            .or_else(|| state.faces.first().copied())?;
        state.key(id)
    }

    fn select_fallback(&self, c: char, font: &Font, _: &[FontKey]) -> Option<FontKey> {
        let mut state = self.state();
        // The renderer sets a line in each of its fonts and then picks the
        // spans. What stands in a span of its own is not to be found here.
        if covered(font).is_none() && !state.ordinary(c) {
            return None;
        }
        let id = state.covering(c, font.weight())?;
        state.key(id)
    }

    fn load(&self, key: FontKey) -> Option<FontData> {
        let mut state = self.state();
        let id = *state.faces.get(key.0 as usize)?;
        state.data(id)
    }
}
