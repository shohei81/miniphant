//! What a conversation shows as pictures: see `mphant_render`.

use mphant_render::{Palette, Picture};

/// A drawing. Lengths are points; the PNG has `scale` pixels a point.
#[uniffi::remote(Record)]
pub struct Picture {
    pub png: Vec<u8>,
    pub width: f32,
    pub height: f32,
    /// From the top edge down to the line that text around it sits on. The
    /// full height for an SVG.
    pub baseline: f32,
}

/// The app's colours, each `0xRRGGBBAA`.
#[derive(Debug, Clone, uniffi::Record)]
pub struct RenderPalette {
    pub fg: u32,
    pub muted: u32,
    pub border: u32,
    pub surface: u32,
    pub accent: u32,
    pub success: u32,
    pub warning: u32,
    pub error: u32,
    /// Six, for charts; what is missing is drawn in `fg`.
    pub series: Vec<u32>,
}

impl From<&RenderPalette> for Palette {
    fn from(p: &RenderPalette) -> Self {
        Self {
            fg: p.fg.to_be_bytes(),
            muted: p.muted.to_be_bytes(),
            border: p.border.to_be_bytes(),
            surface: p.surface.to_be_bytes(),
            accent: p.accent.to_be_bytes(),
            success: p.success.to_be_bytes(),
            warning: p.warning.to_be_bytes(),
            error: p.error.to_be_bytes(),
            series: std::array::from_fn(|i| *p.series.get(i).unwrap_or(&p.fg))
                .map(u32::to_be_bytes),
        }
    }
}

/// A part of a message.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum MarkdownPiece {
    Text {
        text: String,
    },
    /// A formula, without its delimiters: on a line of its own when
    /// `display`.
    Math {
        latex: String,
        display: bool,
    },
}

/// Draws an SVG in its own size, or smaller to fit `max_width` points.
/// `None` when it cannot be drawn; show the source then. Takes a moment:
/// call it off the main thread.
#[uniffi::export]
pub fn render_svg(
    source: String,
    max_width: f32,
    scale: f32,
    palette: RenderPalette,
) -> Option<Picture> {
    mphant_render::svg(&source, max_width, scale, &(&palette).into())
}

/// Sets a formula at `size` points in `color` (`0xRRGGBBAA`). `None` when it
/// cannot be set; show the source then.
#[uniffi::export]
pub fn render_math(
    latex: String,
    display: bool,
    size: f32,
    color: u32,
    scale: f32,
) -> Option<Picture> {
    mphant_render::math(&latex, display, size, color.to_be_bytes(), scale)
}

/// Splits Markdown where formulas stand.
#[uniffi::export]
pub fn markdown_pieces(markdown: String) -> Vec<MarkdownPiece> {
    use mphant_render::Piece;
    mphant_render::pieces(&markdown)
        .into_iter()
        .map(|piece| match piece {
            Piece::Text(text) => MarkdownPiece::Text { text },
            Piece::Math { latex, display } => MarkdownPiece::Math { latex, display },
        })
        .collect()
}
