use std::collections::HashMap;
use std::sync::Arc;

use ratex_font::{FontId, katex_ttf_glyph_char};
use ratex_layout::{
    FallbackGlyphMetrics, LayoutOptions, layout_with_fallback_metrics, to_display_list,
    validate_layout,
};
use ratex_types::color::Color;
use ratex_types::display_item::{DisplayItem, DisplayList};
use ratex_types::math_style::MathStyle;
use ratex_types::path_command::PathCommand;
use resvg::tiny_skia::{
    FillRule, LineCap, LineJoin, Paint, Path, PathBuilder, Rect, Stroke, StrokeDash, Transform,
};
use resvg::usvg::FontData;
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::TableProvider;
use skrifa::{FontRef, MetadataProvider};

use crate::{Picture, apart, canvas, fonts};

const MAX_SOURCE: usize = 16 << 10;
/// What agents write and the parser does not know.
const COMMANDS: &str = concat!(
    r"\providecommand{\label}[1]{}",
    r"\providecommand{\vspace}[1]{}",
    r"\providecommand{\mbox}{\text}",
    r"\providecommand{\mathds}{\mathbb}",
    r"\providecommand{\abs}[1]{\left\lvert #1\right\rvert}",
    r"\providecommand{\norm}[1]{\left\lVert #1\right\rVert}",
);
/// Environments that number their lines, which says nothing in a message,
/// and some the parser does not know, each with the one that sets the same.
/// `\tag` still shows.
const ENVIRONMENTS: &[(&str, &str)] = &[
    ("{equation}", "{equation*}"),
    ("{align}", "{align*}"),
    ("{alignat}", "{alignat*}"),
    ("{gather}", "{gather*}"),
    ("{flalign}", "{align*}"),
    ("{flalign*}", "{align*}"),
    ("{multline}", "{gather*}"),
    ("{multline*}", "{gather*}"),
];
/// In ems: strokes such as those of `\cancel`, which come without a width.
const STROKE: f32 = 0.046;

/// Sets a formula at `size` points, as a block of its own when `display`.
/// `None` when it cannot be set; show the source then.
pub fn math(latex: &str, display: bool, size: f32, color: [u8; 4], scale: f32) -> Option<Picture> {
    let em = size * scale;
    if latex.len() > MAX_SOURCE || !(em.is_finite() && em > 0.0 && scale > 0.0) {
        return None;
    }
    let latex = latex.to_owned();
    apart(move || {
        let mut fonts = Fonts::default();
        let list = set(&latex, display, color, &mut fonts)?;
        draw(&list, em, color[3], &mut fonts, scale)
    })
}

fn set(latex: &str, display: bool, color: [u8; 4], fonts: &mut Fonts) -> Option<DisplayList> {
    let mut source = format!("{COMMANDS}{latex}");
    if latex.contains("\\begin{") {
        for (name, plain) in ENVIRONMENTS {
            source = source.replace(name, plain);
        }
    }
    let nodes = ratex_parser::parse(&source).ok()?;
    let [r, g, b] = [color[0], color[1], color[2]].map(|part| f32::from(part) / 255.0);
    let options = LayoutOptions {
        style: if display {
            MathStyle::Display
        } else {
            MathStyle::Text
        },
        color: Color::rgb(r, g, b),
        ..LayoutOptions::default()
    };
    let others = latex
        .chars()
        .filter(|c| !c.is_ascii())
        .filter_map(|c| Some((c, fonts.other(c)?.metrics)))
        .collect();
    let set = layout_with_fallback_metrics(&nodes, &options, Arc::new(others));
    validate_layout(&set).ok()?;
    Some(to_display_list(&set))
}

/// A shape in pixels, from the formula's top left corner.
struct Shape {
    path: Path,
    color: Color,
    /// Filled when `None`.
    stroke: Option<Stroke>,
}

fn draw(list: &DisplayList, em: f32, alpha: u8, fonts: &mut Fonts, scale: f32) -> Option<Picture> {
    let mut shapes = Vec::with_capacity(list.items.len());
    for item in &list.items {
        shape(item, em, fonts, &mut shapes)?;
    }
    // Slanted letters, accents and strokes reach past the box they are set in.
    let (mut left, mut top) = (0f32, 0f32);
    let mut right = list.width as f32 * em;
    let mut bottom = (list.height + list.depth) as f32 * em;
    for shape in &shapes {
        let bounds = shape.path.bounds();
        let around = shape
            .stroke
            .as_ref()
            .map_or(0.0, |stroke| stroke.width / 2.0);
        left = left.min(bounds.left() - around);
        top = top.min(bounds.top() - around);
        right = right.max(bounds.right() + around);
        bottom = bottom.max(bounds.bottom() + around);
    }
    // The baseline falls between two rows of pixels, so that letters stand on
    // it as sharply as those of the text around.
    let baseline = list.height as f32 * em;
    let above = (baseline - top).ceil();
    let (dx, dy) = ((-left).ceil(), above - baseline);
    let (width, height) = ((dx + right).ceil(), (dy + bottom).ceil());
    if shapes.is_empty() {
        return None;
    }
    let mut pixels = canvas(width, height)?;
    let mut paint = Paint {
        anti_alias: true,
        ..Paint::default()
    };
    let place = Transform::from_translate(dx, dy);
    for shape in &shapes {
        let [r, g, b, a] = [shape.color.r, shape.color.g, shape.color.b, shape.color.a]
            .map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8);
        paint.set_color_rgba8(r, g, b, a);
        match &shape.stroke {
            None => pixels.fill_path(&shape.path, &paint, FillRule::Winding, place, None),
            Some(stroke) => pixels.stroke_path(&shape.path, &paint, stroke, place, None),
        }
    }
    if alpha != 255 {
        // At once, or parts that overlap would show.
        for byte in pixels.data_mut() {
            *byte = ((u16::from(*byte) * u16::from(alpha) + 127) / 255) as u8;
        }
    }
    Some(Picture {
        png: pixels.encode_png().ok()?,
        width: width / scale,
        height: height / scale,
        baseline: above / scale,
    })
}

/// Adds what `item` looks like. `None` when no font has its character.
fn shape(item: &DisplayItem, em: f32, fonts: &mut Fonts, shapes: &mut Vec<Shape>) -> Option<()> {
    let px = |length: f64| length as f32 * em;
    let mut add = |path: Option<Path>, color: &Color, stroke: Option<Stroke>| {
        // Nothing to see, as a space.
        if let Some(path) = path {
            shapes.push(Shape {
                path,
                color: *color,
                stroke,
            });
        }
    };
    match item {
        DisplayItem::GlyphPath {
            x,
            y,
            scale,
            font,
            char_code,
            color,
        } => {
            let glyph = Glyph {
                x: px(*x),
                y: px(*y),
                em: px(*scale),
            };
            add(fonts.outline(font, *char_code, glyph)?, color, None);
        }
        DisplayItem::Line {
            x,
            y,
            width,
            thickness,
            color,
            dashed,
        } => {
            // Never thinner than a pixel, or it fades.
            let thickness = px(*thickness).max(1.0);
            let (x, y, width) = (px(*x), px(*y), px(*width));
            if *dashed {
                let mut line = PathBuilder::new();
                line.move_to(x, y);
                line.line_to(x + width, y);
                let stroke = Stroke {
                    width: thickness,
                    dash: StrokeDash::new(vec![thickness * 3.0; 2], 0.0),
                    ..Stroke::default()
                };
                add(line.finish(), color, Some(stroke));
            } else {
                let rule = Rect::from_xywh(x, y - thickness / 2.0, width, thickness);
                add(rule.map(PathBuilder::from_rect), color, None);
            }
        }
        DisplayItem::Rect {
            x,
            y,
            width,
            height,
            color,
        } => {
            let rect = Rect::from_xywh(px(*x), px(*y), px(*width), px(*height));
            add(rect.map(PathBuilder::from_rect), color, None);
        }
        DisplayItem::Path {
            x,
            y,
            commands,
            fill,
            color,
        } => {
            let (x, y) = (px(*x), px(*y));
            if *fill {
                // Each part on its own: where a brace's parts overlap they
                // must not cancel out.
                let parts =
                    commands.chunk_by(|_, next| !matches!(next, PathCommand::MoveTo { .. }));
                for part in parts {
                    add(trace(part, x, y, em), color, None);
                }
            } else {
                let stroke = Stroke {
                    width: (STROKE * em).max(1.0),
                    line_cap: LineCap::Round,
                    line_join: LineJoin::Round,
                    ..Stroke::default()
                };
                add(trace(commands, x, y, em), color, Some(stroke));
            }
        }
    }
    Some(())
}

fn trace(commands: &[PathCommand], left: f32, top: f32, em: f32) -> Option<Path> {
    let (x, y) = (
        |value: &f64| left + *value as f32 * em,
        |value: &f64| top + *value as f32 * em,
    );
    let mut path = PathBuilder::new();
    for command in commands {
        match command {
            PathCommand::MoveTo { x: to_x, y: to_y } => path.move_to(x(to_x), y(to_y)),
            PathCommand::LineTo { x: to_x, y: to_y } => path.line_to(x(to_x), y(to_y)),
            PathCommand::QuadTo {
                x1,
                y1,
                x: to_x,
                y: to_y,
            } => path.quad_to(x(x1), y(y1), x(to_x), y(to_y)),
            PathCommand::CubicTo {
                x1,
                y1,
                x2,
                y2,
                x: to_x,
                y: to_y,
            } => path.cubic_to(x(x1), y(y1), x(x2), y(y2), x(to_x), y(to_y)),
            PathCommand::Close => path.close(),
        }
    }
    path.finish()
}

/// The fonts one formula uses.
#[derive(Default)]
struct Fonts {
    own: HashMap<FontId, Option<FontRef<'static>>>,
    /// For characters the formula fonts lack, such as Japanese.
    others: HashMap<char, Option<Other>>,
}

struct Other {
    font: FontData,
    metrics: FallbackGlyphMetrics,
}

/// Where a glyph goes and how large, in pixels.
#[derive(Clone, Copy)]
struct Glyph {
    x: f32,
    y: f32,
    em: f32,
}

impl Fonts {
    fn other(&mut self, c: char) -> Option<&Other> {
        self.others
            .entry(c)
            .or_insert_with(|| {
                let font = fonts::system().covering(c)?;
                let face = FontRef::from_index(font.as_bytes(), font.index).ok()?;
                // Emoji are pictures, their outlines only stand-ins.
                if face.sbix().is_ok() || face.cbdt().is_ok() || face.colr().is_ok() {
                    return None;
                }
                let location = regular(&face);
                let glyph = face.charmap().map(c)?;
                let metrics = face.glyph_metrics(Size::new(1.0), &location);
                let bounds = metrics.bounds(glyph).unwrap_or_default();
                let metrics = FallbackGlyphMetrics {
                    width: f64::from(metrics.advance_width(glyph)?),
                    height: f64::from(bounds.y_max.max(0.0)),
                    depth: f64::from((-bounds.y_min).max(0.0)),
                };
                Some(Other { font, metrics })
            })
            .as_ref()
    }

    /// `None` when no font has the character, `Some(None)` when it is blank.
    fn outline(&mut self, name: &str, code: u32, at: Glyph) -> Option<Option<Path>> {
        let id = FontId::parse(name).unwrap_or(FontId::MainRegular);
        let own = self.own.entry(id).or_insert_with(|| {
            let bytes = ratex_katex_fonts::ttf_bytes(&format!("KaTeX_{}.ttf", id.as_str()))?;
            // They are part of the program.
            let std::borrow::Cow::Borrowed(bytes) = bytes else {
                return None;
            };
            FontRef::new(bytes).ok()
        });
        let c = katex_ttf_glyph_char(id, code);
        if let Some(face) = own
            && let Some(path) = outline(face, c, LocationRef::default(), at)
        {
            return Some(path);
        }
        let other = self.other(c)?;
        let face = FontRef::from_index(other.font.as_bytes(), other.font.index).ok()?;
        outline(&face, c, (&regular(&face)).into(), at)
    }
}

/// A variable font's own default may be its thinnest weight.
fn regular(face: &FontRef) -> skrifa::instance::Location {
    face.axes().location([("wght", 400.0)])
}

fn outline(face: &FontRef, c: char, location: LocationRef, at: Glyph) -> Option<Option<Path>> {
    let glyph = face.charmap().map(c)?;
    let mut pen = Pen {
        at,
        path: PathBuilder::new(),
    };
    if let Some(outline) = face.outline_glyphs().get(glyph) {
        let settings = DrawSettings::unhinted(Size::new(at.em), location);
        outline.draw(settings, &mut pen).ok()?;
    }
    Some(pen.path.finish())
}

/// Fonts count upwards, pictures downwards.
struct Pen {
    at: Glyph,
    path: PathBuilder,
}

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.path.move_to(self.at.x + x, self.at.y - y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.path.line_to(self.at.x + x, self.at.y - y);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let Glyph {
            x: left, y: base, ..
        } = self.at;
        self.path.quad_to(left + x1, base - y1, left + x, base - y);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let Glyph {
            x: left, y: base, ..
        } = self.at;
        self.path.cubic_to(
            left + x1,
            base - y1,
            left + x2,
            base - y2,
            left + x,
            base - y,
        );
    }

    fn close(&mut self) {
        self.path.close();
    }
}

#[cfg(test)]
mod tests {
    use resvg::tiny_skia::Pixmap;

    use super::*;

    const BLACK: [u8; 4] = [0, 0, 0, 255];

    fn set(latex: &str, display: bool) -> Option<Picture> {
        math(latex, display, 20.0, BLACK, 2.0)
    }

    #[track_caller]
    fn sets(latex: &str) -> Picture {
        let Some(picture) = set(latex, true) else {
            panic!("not set: {latex}");
        };
        picture
    }

    #[test]
    fn what_agents_write_is_set() {
        for latex in [
            r"\frac{-b \pm \sqrt{b^2-4ac}}{2a}",
            r"\sum_{n=1}^{\infty} \int_0^1 \prod_{\substack{i\\j}} \sqrt[3]{x}",
            r"\begin{pmatrix} a & b \\ c & d \end{pmatrix}",
            r"\begin{aligned} a &= b \\ &= c \end{aligned}",
            r"f(x) = \begin{cases} 1 & \text{if } x \\ 0 \end{cases}",
            r"\hat{x} \vec{v} \overline{AB} \widehat{abc} \underbrace{x}_{n}",
            r"x \in \mathbb{R}, \mathcal{L}, \mathbf{v}, \mathds{1}",
            r"\begin{equation} E = mc^2 \label{eq:a} \end{equation}",
            r"\begin{multline} a \\ b \end{multline}",
            r"\norm{x} \abs{\frac12} \mbox{hi}",
            r"\newcommand{\mean}[1]{\mathbb{E}[#1]} \mean{X}",
        ] {
            sets(latex);
        }
    }

    #[test]
    fn a_line_is_not_numbered() {
        let plain = sets(r"\begin{align*} a &= b \end{align*}");
        assert_eq!(sets(r"\begin{align} a &= b \end{align}"), plain);
        assert!(sets(r"\begin{align} a &= b \tag{1} \end{align}").width > plain.width);
    }

    #[test]
    fn what_is_malformed_is_refused() {
        for latex in [
            "",
            "  ",
            r"\frac{a}{b",
            "}{",
            r"\nothing",
            r"\left( x",
            "x^a^b",
            "%",
        ] {
            assert_eq!(set(latex, true), None, "{latex}");
        }
        for size in [0.0, -1.0, f32::NAN, f32::INFINITY, 1e30] {
            assert_eq!(math("x", false, size, BLACK, 1.0), None);
        }
    }

    #[test]
    fn what_is_absurd_is_refused() {
        for latex in [
            "{".repeat(8000) + &"}".repeat(8000),
            r"\sqrt{".repeat(2000) + &"}".repeat(2000),
            r"\frac".repeat(3000),
            r"\def\a{\a\a}\a".into(),
            r"\rule{100000em}{100000em}".into(),
            "x".repeat(MAX_SOURCE + 1),
        ] {
            assert_eq!(set(&latex, true), None);
        }
    }

    #[test]
    fn letters_stand_on_the_baseline() {
        let ink = |picture: &Picture| {
            let pixels = Pixmap::decode_png(&picture.png).unwrap();
            let width = pixels.width() as usize;
            let rows: Vec<usize> = pixels
                .pixels()
                .iter()
                .enumerate()
                .filter(|(_, pixel)| pixel.alpha() > 100)
                .map(|(at, _)| at / width)
                .collect();
            (
                rows[0] as f32 / 2.0,
                (rows[rows.len() - 1] + 1) as f32 / 2.0,
            )
        };
        let capital = set("H", false).unwrap();
        assert_eq!(ink(&capital).1, capital.baseline);
        // Some two thirds of the size.
        assert!((12.0..15.0).contains(&capital.baseline));
        let hanging = set("y", false).unwrap();
        assert!(ink(&hanging).1 > hanging.baseline + 2.0);
        // The bar is at the height of a minus, above the line.
        let fraction = set(r"\frac{a}{b}", false).unwrap();
        assert!(fraction.baseline > fraction.height / 2.0);
        assert!(fraction.baseline < fraction.height);
    }

    #[test]
    fn limits_stand_above_only_in_a_block() {
        let sum = r"\sum_{i=1}^{n}";
        assert!(sets(sum).height > set(sum, false).unwrap().height * 1.5);
    }

    #[test]
    fn colour_and_opacity_are_those_asked_for() {
        let picture = math(r"\rule{1em}{1em}", false, 20.0, [200, 100, 50, 128], 1.0).unwrap();
        let pixels = Pixmap::decode_png(&picture.png).unwrap();
        let pixel = pixels.pixel(10, 10).unwrap().demultiply();
        assert_eq!(pixel.alpha(), 128);
        assert!(pixel.red().abs_diff(200) <= 1 && pixel.blue().abs_diff(50) <= 1);
    }

    #[test]
    fn japanese_takes_the_room_it_needs() {
        if fonts::system().covering('日').is_none() {
            return;
        }
        let width = |latex| set(latex, false).unwrap().width;
        let two = width(r"\text{日本}");
        assert!((36.0..44.0).contains(&two), "{two}");
        assert!(width(r"\text{日本}x") > two + 5.0);
    }
}
