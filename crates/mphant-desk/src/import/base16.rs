//! Themes of base16 and base24: a list of `base00` to `base0F`, or to `base17`,
//! as YAML, bare or below `palette:`.

use super::text::{color, unquoted};
use super::{Colors, Import, Source, one_sided};

/// Which of them each of the sixteen is.
const ANSI: [usize; 16] = [
    0x0, 0x8, 0xB, 0xA, 0xD, 0xE, 0xC, 0x5, 0x3, 0x8, 0xB, 0xA, 0xD, 0xE, 0xC, 0x7,
];
/// The bright ones of base24, from the tenth on.
const BRIGHT: [usize; 6] = [0x12, 0x14, 0x13, 0x16, 0x17, 0x15];

pub fn file(path: &str, text: &str) -> Option<Import> {
    let mut bases = [None; 24];
    let mut name = "";
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        // `"#282828" # the ground`
        let value = value.trim();
        let value = match value.chars().next() {
            Some(quote @ ('"' | '\'')) => value[1..].split(quote).next().unwrap_or(""),
            _ => value.split(" #").next().unwrap_or(""),
        };
        match unquoted(key) {
            "scheme" | "name" => name = value,
            key => {
                let base = key.strip_prefix("base").filter(|base| base.len() == 2);
                let base = base.and_then(|base| usize::from_str_radix(base, 16).ok());
                if let Some(slot) = base.and_then(|base| bases.get_mut(base)) {
                    *slot = color(value);
                }
            }
        }
    }
    let mut colors = Colors {
        background: bases[0x0],
        foreground: bases[0x5],
        cursor: bases[0x5],
        selection: bases[0x2],
        ansi: ANSI.map(|base| bases[base]),
        ..Colors::default()
    };
    for (slot, base) in colors.ansi[9..].iter_mut().zip(BRIGHT) {
        *slot = bases[base].or(*slot);
    }
    let mut import = Import::new(Source::File, path);
    import.theme = Some(one_sided(name, colors.theme()?));
    Some(import)
}
