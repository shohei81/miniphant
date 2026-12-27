use std::borrow::Cow;
use std::cell::Cell;
use std::collections::HashMap;

use resvg::tiny_skia::Transform;
use resvg::usvg::roxmltree::{Document, Node, NodeId, ParsingOptions};
use resvg::usvg::{ImageHrefResolver, Options, Resolvers, Tree};

use crate::{Palette, Picture, apart, canvas, fonts};

const SVG: &str = "http://www.w3.org/2000/svg";
const XLINK: &str = "http://www.w3.org/1999/xlink";
const XML: &str = "http://www.w3.org/XML/1998/namespace";

/// Room for a drawing with a photograph in it.
const MAX_SOURCE: usize = 8 << 20;
const MAX_ELEMENTS: usize = 100_000;
/// Elements in elements, a reference to another element counting as one.
const MAX_DEPTH: usize = 100;
/// `var()` in the value of a `var()`.
const MAX_VARIABLES: usize = 16;
const MAX_IMAGE_PIXELS: usize = 16_000_000;

/// Draws `source` in its own size, or smaller to fit `max_width` points.
/// `None` when it is no SVG, or too large or too deep to draw.
pub fn svg(source: &str, max_width: f32, scale: f32, palette: &Palette) -> Option<Picture> {
    let fits = |value: f32| value.is_finite() && value > 0.0;
    if source.len() > MAX_SOURCE || !fits(max_width) || !fits(scale) {
        return None;
    }
    let (source, palette) = (source.to_owned(), *palette);
    apart(move || {
        let source = clean(&source, &palette)?;
        let document = parse(&source)?;
        // Not before `clean`: variables can hold references.
        let root = document.root_element();
        let (cost, _) = Weight::new(root).of(root, 0)?;
        if cost > MAX_ELEMENTS {
            return None;
        }
        let tree = Tree::from_xmltree(&document, &options(), &resolvers()).ok()?;
        let size = tree.size();
        let shown = size.width().min(max_width);
        // Whole pixels, so that a point is `scale` of them exactly.
        let width = (shown * scale)
            .ceil()
            .min((max_width * scale).floor())
            .max(1.0);
        let height = (shown * scale * size.height() / size.width())
            .ceil()
            .max(1.0);
        let mut pixels = canvas(width, height)?;
        resvg::render(
            &tree,
            Transform::from_scale(width / size.width(), height / size.height()),
            &mut pixels.as_mut(),
        );
        Some(Picture {
            png: pixels.encode_png().ok()?,
            width: width / scale,
            height: height / scale,
            baseline: height / scale,
        })
    })
}

fn options() -> Options {
    Options {
        font_family: "sans-serif".into(),
        font_size: 16.0,
        languages: vec!["en".into(), "ja".into()],
        ..Options::default()
    }
}

fn resolvers() -> Resolvers<'static> {
    let embedded = ImageHrefResolver::default_data_resolver();
    Resolvers {
        image_href: ImageHrefResolver {
            resolve_data: Box::new(move |kind, data, options, resolvers| {
                if !matches!(
                    kind,
                    "image/png" | "image/jpeg" | "image/jpg" | "image/gif" | "image/webp"
                ) {
                    return None;
                }
                let size = imagesize::blob_size(&data).ok()?;
                if size.width.saturating_mul(size.height) > MAX_IMAGE_PIXELS {
                    return None;
                }
                embedded(kind, data, options, resolvers)
            }),
            // Anything else is a file or an address.
            resolve_string: Box::new(|_, _, _| None),
        },
        font: fonts::system(),
    }
}

fn parse(source: &str) -> Option<Document<'_>> {
    let options = ParsingOptions {
        allow_dtd: true,
        nodes_limit: 2 * MAX_ELEMENTS as u32,
        ..ParsingOptions::default()
    };
    Document::parse_with_options(source, options).ok()
}

/// What the style sheets in a drawing say.
fn sheets<'a>(root: Node<'a, '_>) -> impl Iterator<Item = &'a str> {
    root.descendants()
        .filter(|node| node.has_tag_name("style") || node.has_tag_name((SVG, "style")))
        .flat_map(|node| node.children())
        .filter_map(|node| node.text())
}

/// The drawing again, without what does not belong in a still picture, and
/// with the palette's colours in place. `None` when it is too deep.
fn clean(source: &str, palette: &Palette) -> Option<String> {
    let document = parse(source.trim_start())?;
    let root = document.root_element();
    if !drawn(root) || root.tag_name().name() != "svg" {
        return None;
    }

    let mut own = HashMap::new();
    let styles = root
        .descendants()
        .filter_map(|node| node.attribute("style"));
    for text in sheets(root).chain(styles) {
        variables(text, &mut own);
    }
    let writer = Writer {
        palette,
        own,
        room: Cell::new(MAX_SOURCE),
    };
    let mut out = String::with_capacity(source.len() + 256);
    writer.element(root, 0, false, &mut out)?;
    Some(out)
}

/// Whether an element is part of the picture. Those without a namespace are:
/// `xmlns` is often forgotten.
fn drawn(node: Node) -> bool {
    let tag = node.tag_name();
    matches!(tag.namespace(), None | Some(SVG)) && !matches!(tag.name(), "script" | "foreignObject")
}

/// Counts what a drawing comes to with every reference followed: a few lines
/// of `<use>` can stand for billions of elements, and the renderer recurses.
struct Weight<'a, 'input> {
    ids: HashMap<&'a str, Node<'a, 'input>>,
    /// What style sheets refer to, by the words of the selectors.
    sheet: HashMap<&'a str, Vec<&'a str>>,
    /// Elements and depth; `None` while they are being counted.
    known: HashMap<NodeId, Option<(usize, usize)>>,
}

impl<'a, 'input> Weight<'a, 'input> {
    fn new(root: Node<'a, 'input>) -> Self {
        let mut ids = HashMap::new();
        for node in root.descendants() {
            if let Some(id) = node.attribute("id") {
                ids.entry(id).or_insert(node);
            }
        }
        let mut sheet: HashMap<&str, Vec<&str>> = HashMap::new();
        for rule in sheets(root).flat_map(|sheet| sheet.split('}')) {
            let Some((before, body)) = rule.rsplit_once('{') else {
                continue;
            };
            let selector = before.rsplit('{').next().unwrap_or(before);
            for target in targets(body) {
                if selector.contains(['*', '[', ':']) {
                    sheet.entry("*").or_default().push(target);
                }
                for word in selector
                    .split(|c| !is_name(c))
                    .filter(|word| !word.is_empty())
                {
                    sheet.entry(word).or_default().push(target);
                }
            }
        }
        Self {
            ids,
            sheet,
            known: HashMap::new(),
        }
    }

    /// `None` when it is too deep, or refers to itself.
    fn of(&mut self, node: Node<'a, 'input>, depth: usize) -> Option<(usize, usize)> {
        if depth > MAX_DEPTH {
            return None;
        }
        if let Some(known) = self.known.get(&node.id()) {
            return known.filter(|(_, below)| depth + below <= MAX_DEPTH);
        }
        self.known.insert(node.id(), None);

        let mut next: Vec<Node> = node
            .children()
            .filter(|child| child.is_element() && drawn(*child))
            .collect();
        let mut refer = |id: &str| next.extend(self.ids.get(id));
        for attribute in node.attributes() {
            if attribute.name() == "href" {
                // A link only points.
                if node.tag_name().name() != "a" {
                    attribute.value().trim().strip_prefix('#').map(&mut refer);
                }
            } else {
                targets(attribute.value()).for_each(&mut refer);
            }
        }
        if !self.sheet.is_empty() {
            let classes = node.attribute("class").unwrap_or_default();
            [
                "*",
                node.tag_name().name(),
                node.attribute("id").unwrap_or_default(),
            ]
            .into_iter()
            .chain(classes.split_ascii_whitespace())
            .filter_map(|word| self.sheet.get(word))
            .flatten()
            .for_each(|id| refer(id));
        }

        let (mut cost, mut below) = (1usize, 0);
        for node in next {
            let (more, deeper) = self.of(node, depth + 1)?;
            cost = cost.saturating_add(more);
            below = below.max(deeper + 1);
        }
        self.known.insert(node.id(), Some((cost, below)));
        Some((cost, below))
    }
}

/// The ids in `url(#id)`.
fn targets(value: &str) -> impl Iterator<Item = &str> {
    value.split("url(").skip(1).filter_map(|rest| {
        let inside = rest.split(')').next()?;
        inside
            .trim_matches(|c: char| c.is_whitespace() || c == '"' || c == '\'')
            .strip_prefix('#')
    })
}

fn is_name(c: char) -> bool {
    c.is_alphanumeric() || c == '-' || c == '_'
}

/// The custom properties `css` sets. The first one counts: later ones are
/// for another colour scheme.
fn variables<'a>(css: &'a str, own: &mut HashMap<&'a str, &'a str>) {
    for (at, _) in css.match_indices("--") {
        if css[..at].ends_with(is_name) {
            continue;
        }
        let rest = &css[at + 2..];
        let (name, rest) = rest.split_at(rest.find(|c| !is_name(c)).unwrap_or(rest.len()));
        if let Some(value) = rest.trim_start().strip_prefix(':') {
            let end = value.find([';', '}']).unwrap_or(value.len());
            own.entry(name).or_insert(value[..end].trim());
        }
    }
}

struct Writer<'a> {
    palette: &'a Palette,
    /// The drawing's own custom properties.
    own: HashMap<&'a str, &'a str>,
    /// Bytes that variables may still come to.
    room: Cell<usize>,
}

impl Writer<'_> {
    /// `None` when it is too deep.
    fn element(&self, node: Node, depth: usize, in_text: bool, out: &mut String) -> Option<()> {
        if depth > MAX_DEPTH {
            return None;
        }
        let tag = node.tag_name().name();
        let in_text = in_text || tag == "text";
        out.push('<');
        out.push_str(tag);
        if depth == 0 {
            out.push_str(" xmlns=\"");
            out.push_str(SVG);
            out.push('"');
            if node.attribute("color").is_none() {
                out.push_str(" color=\"");
                out.push_str(&hex(self.palette.fg));
                out.push('"');
            }
        }
        let mut attributes = node.attributes();
        let plain_href = attributes.any(|it| it.namespace().is_none() && it.name() == "href");
        for attribute in node.attributes() {
            let name = attribute.name();
            let prefix = match attribute.namespace() {
                None if name.starts_with("on") => continue,
                // The renderer would stretch each of `runs` to it.
                None if name == "textLength" && !ascii(node) => continue,
                Some(XLINK) if name != "href" || plain_href => continue,
                None | Some(XLINK) => "",
                Some(XML) => "xml:",
                Some(_) => continue,
            };
            let value = attribute.value();
            if name == "href" {
                let value = value.trim_start();
                if tag == "a" || !(value.starts_with('#') || value.starts_with("data:image/")) {
                    continue;
                }
            }
            out.push(' ');
            out.push_str(prefix);
            out.push_str(name);
            out.push_str("=\"");
            escape(&self.value(value, 0), out);
            out.push('"');
        }
        out.push('>');
        let moved = tag == "text" || node.attributes().any(|it| matches!(it.name(), "x" | "y"));
        let base = if in_text && moved { base(node) } else { None };
        if let Some(c) = base {
            run("\u{200b}", Some(c), out);
        }
        for child in node.children() {
            if child.is_element() {
                if drawn(child) {
                    self.element(child, depth + 1, in_text, out)?;
                }
            } else if let Some(text) = child.text().filter(|_| child.is_text()) {
                if tag == "style" {
                    escape(&self.value(text, 0), out);
                    continue;
                }
                // At the start of a line spaces do not show, after `base` they would.
                let text = match base {
                    Some(_) if child.prev_sibling().is_none() => text.trim_start(),
                    _ => text,
                };
                if in_text && !text.is_ascii() {
                    for part in runs(text) {
                        run(part.text, part.like, out);
                    }
                } else {
                    escape(text, out);
                }
            }
        }
        out.push_str("</");
        out.push_str(tag);
        out.push('>');
        Some(())
    }

    /// `text` with each `var()` replaced by what it stands for, and
    /// `currentColor` in the one spelling the renderer knows.
    fn value<'t>(&self, text: &'t str, depth: usize) -> Cow<'t, str> {
        const CURRENT: &str = "currentColor";
        let mut out = String::new();
        let mut done = 0;
        let mut at = 0;
        while let Some(step) = text[at..].find(['v', 'c', 'C']) {
            at += step;
            let rest = &text[at..];
            let starts = !text[..at].ends_with(is_name);
            if starts && rest.starts_with("var(") {
                let Some(end) = closing(rest) else { break };
                out.push_str(&text[done..at]);
                self.variable(&rest[4..end], depth, &mut out);
                at += end + 1;
                done = at;
            } else if starts
                && rest
                    .get(..CURRENT.len())
                    .is_some_and(|word| word.eq_ignore_ascii_case(CURRENT))
            {
                out.push_str(&text[done..at]);
                out.push_str(CURRENT);
                at += CURRENT.len();
                done = at;
            } else {
                at += 1;
            }
        }
        if done == 0 {
            return Cow::Borrowed(text);
        }
        out.push_str(&text[done..]);
        Cow::Owned(out)
    }

    /// Writes what `var(inside)` stands for: what the drawing itself says,
    /// what the palette has, the fallback, or the text's colour.
    fn variable(&self, inside: &str, depth: usize, out: &mut String) {
        let (name, fallback) = match inside.split_once(',') {
            Some((name, fallback)) => (name.trim(), Some(fallback.trim())),
            None => (inside.trim(), None),
        };
        let name = name.strip_prefix("--").unwrap_or(name);
        let own = self.own.get(name).copied();
        let text = match (own, self.color(name)) {
            (None, Some(color)) => Cow::Owned(hex(color)),
            (own, _) => match own.or(fallback) {
                Some(text) if depth < MAX_VARIABLES => self.value(text, depth + 1),
                _ => Cow::Borrowed("currentColor"),
            },
        };
        if let Some(room) = self.room.get().checked_sub(text.len()) {
            self.room.set(room);
            out.push_str(&text);
        }
    }

    fn color(&self, name: &str) -> Option<[u8; 4]> {
        let palette = self.palette;
        Some(match name {
            "fg" => palette.fg,
            "muted" => palette.muted,
            "border" => palette.border,
            "surface" => palette.surface,
            "accent" => palette.accent,
            "success" => palette.success,
            "warning" => palette.warning,
            "error" => palette.error,
            _ => {
                let place: usize = name.strip_prefix('c')?.parse().ok()?;
                *palette.series.get(place.checked_sub(1)?)?
            }
        })
    }
}

fn ascii(node: Node) -> bool {
    node.descendants()
        .filter_map(|node| node.text())
        .all(str::is_ascii)
}

/// Text that one font sets.
struct Run<'a> {
    text: &'a str,
    /// In the font that has this character; in the one the drawing asks for
    /// when `None`.
    like: Option<char>,
    /// Several characters may make one glyph.
    joined: bool,
}

/// Parts `text` so that what ordinary fonts lack, such as Japanese, stands
/// apart. Left to itself the renderer sets the whole line in the first font
/// that has such a character, its Latin letters too.
fn runs(text: &str) -> Vec<Run<'_>> {
    let fonts = fonts::system();
    let mut runs: Vec<Run> = Vec::new();
    let emoji = fonts.instead(EMOJI);
    let (mut from, mut font) = (0, None);
    let (mut like, mut joined) = (None, false);
    let mut before = '\0';
    let mut flag = false;
    for (at, c) in text.char_indices() {
        let regional = |c| matches!(c, '\u{1f1e6}'..='\u{1f1ff}');
        let belongs = follows(c) || before == '\u{200d}' || (flag && regional(c));
        flag = regional(c) && !belongs;
        before = c;
        if belongs {
            joined |= like.is_some();
            continue;
        }
        // An ordinary character may be asked for as an emoji.
        let next = if text[at + c.len_utf8()..].starts_with(['\u{fe0f}', '\u{20e3}']) {
            emoji
        } else {
            fonts.instead(c)
        };
        if next != font {
            runs.push(Run {
                text: &text[from..at],
                like,
                joined,
            });
            (from, font) = (at, next);
            like = next.map(|_| if next == emoji { EMOJI } else { c });
            joined = false;
        }
        joined |= like.is_some() && shapes(c);
    }
    runs.push(Run {
        text: &text[from..],
        like,
        joined,
    });
    runs
}

/// Stands for the font with emoji.
const EMOJI: char = '\u{1f600}';

/// Whether `c` changes the character before it.
fn follows(c: char) -> bool {
    matches!(
        c,
        '\u{300}'..='\u{36f}'
            | '\u{200d}'
            | '\u{20d0}'..='\u{20ff}'
            | '\u{3099}' | '\u{309a}'
            | '\u{fe00}'..='\u{fe0f}'
            | '\u{1f3fb}'..='\u{1f3ff}'
            | '\u{e0020}'..='\u{e007f}'
    )
}

/// Whether `c` is from a script whose letters combine: Hebrew to Myanmar,
/// and Khmer.
fn shapes(c: char) -> bool {
    matches!(c, '\u{590}'..='\u{109f}' | '\u{1780}'..='\u{17ff}')
}

/// The character whose font must come first in the text of `node`. The
/// renderer sets a line in the font it starts with and then puts the glyphs of
/// the others in place; where one of those stands for several of the first, it
/// drops letters or panics.
fn base(node: Node) -> Option<char> {
    let joined: Vec<char> = node
        .descendants()
        .filter(|node| node.is_text())
        .filter_map(|node| node.text())
        .filter(|text| !text.is_ascii())
        .flat_map(runs)
        .filter(|run| run.joined)
        .filter_map(|run| run.like)
        .collect();
    // Emoji join the most characters.
    let emoji = joined.iter().find(|like| **like == EMOJI);
    emoji.or(joined.first()).copied()
}

fn run(text: &str, like: Option<char>, out: &mut String) {
    match like {
        Some(like) => {
            out.push_str("<tspan font-family=\"");
            out.push_str(&fonts::family_for(like));
            out.push_str("\">");
            escape(text, out);
            out.push_str("</tspan>");
        }
        None => escape(text, out),
    }
}

/// Where the parenthesis opened first in `text` closes.
fn closing(text: &str) -> Option<usize> {
    let mut open = 0usize;
    for (at, byte) in text.bytes().enumerate() {
        match byte {
            b'(' => open += 1,
            b')' if open == 1 => return Some(at),
            b')' => open -= 1,
            _ => {}
        }
    }
    None
}

fn hex([r, g, b, a]: [u8; 4]) -> String {
    if a == 255 {
        format!("#{r:02x}{g:02x}{b:02x}")
    } else {
        format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
    }
}

fn escape(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            // An attribute would read them as spaces.
            '\n' => out.push_str("&#10;"),
            '\t' => out.push_str("&#9;"),
            '\r' => out.push_str("&#13;"),
            c => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use resvg::tiny_skia::Pixmap;

    use super::*;

    const RED: [u8; 4] = [255, 0, 0, 255];
    const GREEN: [u8; 4] = [0, 255, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];
    const CLEAR: [u8; 4] = [0; 4];

    fn palette() -> Palette {
        let gray = [128, 128, 128, 255];
        Palette {
            fg: RED,
            muted: gray,
            border: gray,
            surface: gray,
            accent: GREEN,
            success: gray,
            warning: gray,
            error: gray,
            series: [gray, BLUE, gray, gray, gray, gray],
        }
    }

    fn draw(source: &str) -> Option<Picture> {
        svg(source, 100.0, 1.0, &palette())
    }

    /// The colour in the middle of a drawing of ten by ten.
    #[track_caller]
    fn middle(inside: &str) -> [u8; 4] {
        let picture = draw(&format!("<svg viewBox='0 0 10 10'>{inside}</svg>")).unwrap();
        let pixel = Pixmap::decode_png(&picture.png)
            .unwrap()
            .pixel(5, 5)
            .unwrap()
            .demultiply();
        [pixel.red(), pixel.green(), pixel.blue(), pixel.alpha()]
    }

    const ALL: &str = "width='10' height='10'";

    #[test]
    fn colours_come_from_the_palette() {
        let fill = |value: &str| middle(&format!("<rect {ALL} fill='{value}'/>"));
        assert_eq!(fill("currentColor"), RED);
        assert_eq!(fill("var(--fg)"), RED);
        assert_eq!(fill("var( --accent , blue )"), GREEN);
        assert_eq!(fill("var(--c2)"), BLUE);
        assert_eq!(fill("var(--c7, var(--nothing, rgb(0, 0, 255)))"), BLUE);
        assert_eq!(fill("var(--nothing)"), RED);
        assert_eq!(
            middle(&format!("<rect {ALL} style='fill: var(--accent)'/>")),
            GREEN
        );
        assert_eq!(
            middle(&format!(
                "<style>.a {{ fill: var(--accent) }}</style><rect class='a' {ALL}/>"
            )),
            GREEN
        );
        assert_eq!(
            middle(&format!(
                "<g color='var(--c2)'><rect {ALL} fill='currentcolor'/></g>"
            )),
            BLUE
        );
    }

    #[test]
    fn a_drawings_own_variables_count_first() {
        let own = "<style>:root { --accent: blue } @media (x) { :root { --accent: red } }</style>";
        assert_eq!(
            middle(&format!("{own}<rect {ALL} fill='var(--accent)'/>")),
            BLUE
        );
        // One that stands for itself ends.
        let itself = "<style>:root { --a: var(--a) }</style>";
        assert_eq!(
            middle(&format!("{itself}<rect {ALL} fill='var(--a)'/>")),
            RED
        );
    }

    #[test]
    fn it_fits_the_width() {
        let size = |source: &str, scale: f32| {
            let picture = svg(source, 100.0, scale, &palette()).unwrap();
            let pixels = Pixmap::decode_png(&picture.png).unwrap();
            assert_eq!(pixels.width() as f32, picture.width * scale);
            assert_eq!(pixels.height() as f32, picture.height * scale);
            (picture.width, picture.height)
        };
        assert_eq!(size("<svg viewBox='0 0 40 20'/>", 2.0), (40.0, 20.0));
        assert_eq!(
            size("<svg width='30' height='10' viewBox='0 0 3 1'/>", 1.0),
            (30.0, 10.0)
        );
        assert_eq!(size("<svg viewBox='0 0 400 200'/>", 3.0), (100.0, 50.0));
        assert_eq!(
            size("<svg width='100%' viewBox='0 0 1e9 1e9'/>", 1.0),
            (100.0, 100.0)
        );
    }

    #[test]
    fn nothing_from_outside_is_drawn() {
        let file = std::env::temp_dir().join(format!("mphant-render-{}.png", std::process::id()));
        let mut pixels = Pixmap::new(1, 1).unwrap();
        pixels.fill(resvg::tiny_skia::Color::BLACK);
        pixels.save_png(&file).unwrap();
        for href in ["href", "xlink:href"] {
            let image = format!(
                "<g xmlns:xlink='{XLINK}'><image {ALL} {href}='{}'/></g>",
                file.display()
            );
            assert_eq!(middle(&image), CLEAR);
        }
        std::fs::remove_file(&file).unwrap();

        let embedded = format!("<svg xmlns='{SVG}' {ALL}><rect {ALL}/></svg>")
            .replace('\'', "%22")
            .replace('<', "%3C");
        assert_eq!(
            middle(&format!(
                "<image {ALL} href='data:image/svg+xml,{embedded}'/>"
            )),
            CLEAR
        );
        assert_eq!(
            middle(&format!(
                "<foreignObject {ALL}><rect {ALL}/></foreignObject>"
            )),
            CLEAR
        );
    }

    #[test]
    fn scripts_and_handlers_are_gone() {
        let source = "<svg onload='a()'><script>b()</script><a href='https://c'><g onclick='d()'/></a>\
             <image href='https://e'/></svg>";
        let clean = clean(source, &palette()).unwrap();
        for part in ["a()", "b()", "d()", "https:"] {
            assert!(!clean.contains(part), "{clean}");
        }
    }

    #[test]
    fn references_work_in_both_spellings() {
        let used = |href: &str| {
            middle(&format!(
                "<g xmlns:xlink='{XLINK}'><defs><rect id='a' {ALL}/></defs><use {href}='#a' fill='blue'/></g>"
            ))
        };
        assert_eq!(used("href"), BLUE);
        assert_eq!(used("xlink:href"), BLUE);
    }

    #[test]
    fn what_cannot_be_drawn_is_refused() {
        for source in [
            "",
            "text",
            "<html/>",
            "<svg viewBox='0 0 1 1'>",
            "<svg width='0' height='0'/>",
            "<svg width='1' height='1e9'/>",
            "<svg width='NaN' height='1e99'/>",
        ] {
            assert_eq!(draw(source), None, "{source}");
        }
        let whole = "<svg viewBox='0 0 1 1'/>";
        for (width, scale) in [
            (0.0, 1.0),
            (-1.0, 1.0),
            (f32::NAN, 1.0),
            (1.0, f32::INFINITY),
        ] {
            assert_eq!(svg(whole, width, scale, &palette()), None);
        }
    }

    #[test]
    fn absurd_nesting_is_refused() {
        let nested = |depth: usize| {
            format!(
                "<svg viewBox='0 0 1 1'>{}<rect width='1' height='1'/>{}</svg>",
                "<g opacity='.9'>".repeat(depth),
                "</g>".repeat(depth)
            )
        };
        assert!(draw(&nested(90)).is_some());
        assert_eq!(draw(&nested(100_000)), None);

        // Each group twice the one before: 2^60 elements in the end.
        let chain = |link: &dyn Fn(usize) -> String| {
            let groups: String = (1..60).map(link).collect();
            format!(
                "<svg viewBox='0 0 1 1'><rect id='a0' class='a1' width='1' height='1'/>{groups}</svg>"
            )
        };
        let uses = chain(&|n| {
            let use_before = format!("<use href='#a{}'/>", n - 1);
            format!("<g id='a{n}'>{use_before}{use_before}</g>")
        });
        assert_eq!(draw(&uses), None);
        let masks = chain(&|n| {
            let rect = format!("<rect class='a{}' width='1' height='1'/>", n + 1);
            format!(
                "<style>.a{n} {{ mask: url(#a{n}) }}</style><mask id='a{n}'>{rect}{rect}</mask>"
            )
        });
        assert_eq!(draw(&masks), None);
        let itself = "<svg viewBox='0 0 1 1'><g id='a'><use href='#a'/></g></svg>";
        assert_eq!(draw(itself), None);
    }

    #[test]
    fn references_in_variables_count() {
        // Each definition draws the next one twice: 2^30 elements in the end,
        // and not too deep.
        let set: String = (1..=30)
            .map(|n| format!("--m{n}: url(#a{n}); --i{n}: a{n};"))
            .collect();
        let set = format!("--u: u; {set}");
        let sheet = format!("<style>#vars {{ {set} }}</style><g id='vars'/>");
        let inline = format!("<g style='{set}'/>");
        let refused = |first: &str, link: &dyn Fn(usize) -> String| {
            let links: String = (1..30).map(link).collect();
            for own in [&sheet, &inline] {
                let source = format!("<svg viewBox='0 0 1 1'>{own}{links}{first}</svg>");
                assert_eq!(draw(&source), None, "{first}");
            }
        };
        let rect = |attribute: &str| format!("<rect width='1' height='1' {attribute}/>");
        for (tag, attribute) in [("mask", "mask"), ("clipPath", "clip-path")] {
            refused(&rect(&format!("{attribute}='var(--m1)'")), &|n| {
                let next = rect(&format!("{attribute}='var(--m{})'", n + 1));
                format!("<{tag} id='a{n}'>{next}{next}</{tag}>")
            });
        }
        refused(&rect("filter='var(--m1)'"), &|n| {
            let image = format!("<feImage href='#b{n}'/>");
            let next = rect(&format!("id='b{n}' filter='var(--m{})'", n + 1));
            format!("<filter id='a{n}'>{image}{image}</filter>{next}")
        });
        // A variable may also hold a part of the reference.
        refused(&rect("mask='var(--u)rl(#a1)'"), &|n| {
            let next = rect(&format!("style='mask: var(--u)rl(#a{})'", n + 1));
            format!("<mask id='a{n}'>{next}{next}</mask>")
        });
        refused("<use href='#var(--i1)'/>", &|n| {
            let next = format!("<use href='#var(--i{})'/>", n + 1);
            format!("<g id='a{n}'>{next}{next}</g>")
        });

        // An ordinary one is drawn.
        let gradient = "<linearGradient id='a'><stop stop-color='blue'/></linearGradient>";
        for own in [
            "<g style='--paint: url(#a)'/>",
            "<style>#vars { --paint: url(#a) }</style><g id='vars'/>",
        ] {
            assert_eq!(
                middle(&format!("{own}{gradient}<rect {ALL} fill='var(--paint)'/>")),
                BLUE
            );
        }
    }

    /// Where the ink of `text` ends, in a line 100 points wide.
    fn end(text: &str) -> usize {
        let picture = draw(&format!(
            "<svg viewBox='0 0 100 20'><text y='15' font-size='10'>{text}</text></svg>"
        ))
        .unwrap();
        let pixels = Pixmap::decode_png(&picture.png).unwrap();
        let ink = |(at, pixel): (usize, &resvg::tiny_skia::PremultipliedColorU8)| {
            (pixel.alpha() > 0).then_some(at % 100)
        };
        pixels
            .pixels()
            .iter()
            .enumerate()
            .filter_map(ink)
            .max()
            .unwrap_or(0)
    }

    #[test]
    fn text_with_japanese_and_emoji_is_whole() {
        if fonts::system().covering('日').is_none() || fonts::system().covering('👍').is_none() {
            return;
        }
        assert!(end("日本") > 15);
        // Latin letters keep their own font beside Japanese ones.
        let both = end("iiiiiiiii日") as i32 - end("日") as i32;
        assert!((both - end("iiiiiiiii") as i32).abs() <= 2, "{both}");
        // Emoji of several characters neither take letters along nor fail.
        let tail = end("a 👍🏽 三 ⚠️ iiiii") as i32 - end("a 👍🏽 三 ⚠️") as i32;
        assert!(
            (tail - end("a iiiii") as i32 + end("a") as i32).abs() <= 3,
            "{tail}"
        );
    }
}
