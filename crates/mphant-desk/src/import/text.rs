//! What the formats of text have in common.

use super::names;

/// A colour however a terminal writes it: `#1a2b3c`, `1a2b3c`, `0x1a2b3c`,
/// `#abc`, `#1a1a2b2b3c3c`, `rgb(26, 43, 60)`, `rgb:1a/2b/3c`, or its name.
pub fn color(text: &str) -> Option<u32> {
    let text = text.trim();
    let join = |parts: [u32; 3]| parts.iter().fold(0, |all, part| (all << 8) | part);
    if let Some(parts) = text.strip_prefix("rgb(").and_then(|t| t.strip_suffix(')')) {
        return bytes(parts, ',').map(join);
    }
    if let Some(parts) = text.strip_prefix("rgb:") {
        let mut all = parts.split('/').map(|part| {
            let value = u32::from_str_radix(part, 16).ok()?;
            let most = 16_u32.checked_pow(part.len() as u32)?.checked_sub(1)?;
            (part.len() <= 4).then(|| (value * 255 + most / 2) / most)
        });
        let parts = [all.next()??, all.next()??, all.next()??];
        return all.next().is_none().then(|| join(parts));
    }
    let digits = text.strip_prefix('#').or_else(|| text.strip_prefix("0x"));
    let digits = digits.unwrap_or(text);
    if digits.len() == 12 && digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        let part = |at: usize| u32::from_str_radix(&digits[at..at + 2], 16).ok();
        return Some(join([part(0)?, part(4)?, part(8)?]));
    }
    crate::themes::color(digits).or_else(|| names::color(text))
}

/// `26,43,60`.
pub fn bytes(text: &str, between: char) -> Option<[u32; 3]> {
    let mut all = text.split(between).map(|part| part.trim().parse::<u8>());
    let mut next = || Some(u32::from(all.next()?.ok()?));
    Some([next()?, next()?, next()?])
}

pub fn unquoted(value: &str) -> &str {
    let value = value.trim();
    ['"', '\'']
        .into_iter()
        .find_map(|quote| value.strip_prefix(quote)?.strip_suffix(quote))
        .unwrap_or(value)
}

/// The lines `name = value` of a file, without what is a comment.
pub fn settings(text: &str) -> impl Iterator<Item = (&str, &str)> {
    let lines = text.lines().map(str::trim);
    let lines = lines.filter(|line| !line.starts_with(['#', ';']));
    lines.filter_map(|line| {
        let (name, value) = line.split_once('=')?;
        Some((name.trim(), unquoted(value)))
    })
}

/// The lines of a file with `[sections]`, each with the one it is in.
pub fn sections(text: &str) -> impl Iterator<Item = (&str, &str, &str)> {
    let mut section = "";
    text.lines().filter_map(move |line| {
        let line = line.trim();
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name.trim();
            return None;
        }
        let (name, value) = settings(line).next()?;
        Some((section, name, value))
    })
}

/// `yes` and `no` in their many ways.
pub fn switch(value: &str) -> Option<bool> {
    match value.to_ascii_lowercase().as_str() {
        "yes" | "true" | "on" | "1" | "y" => Some(true),
        "no" | "false" | "off" | "0" | "n" => Some(false),
        _ => None,
    }
}

/// `JetBrains Mono 12`, as GNOME writes a font: the family and the size. Its
/// style is not part of the name.
pub fn font(text: &str) -> (Option<String>, Option<f64>) {
    let (name, size) = match text.trim().rsplit_once([' ', ',']) {
        Some((name, size)) if size.parse::<f64>().is_ok() => (name, size.parse().ok()),
        _ => (text.trim(), None),
    };
    const STYLES: [&str; 9] = [
        "Regular",
        "Normal",
        "Medium",
        "Bold",
        "Semi-Bold",
        "Light",
        "Italic",
        "Book",
        "Thin",
    ];
    let mut name = name.trim_end_matches([' ', ',']);
    while let Some((before, last)) = name.rsplit_once(' ')
        && STYLES.contains(&last)
    {
        name = before.trim_end_matches([' ', ',']);
    }
    // It is what the desktop has by itself.
    let is_named = !name.is_empty() && !name.eq_ignore_ascii_case("monospace");
    (is_named.then(|| name.into()), size)
}
