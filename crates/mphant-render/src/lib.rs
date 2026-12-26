//! What the apps draw as pictures in a conversation: SVG and mathematics, and
//! where in Markdown the mathematics is. Nothing a message says makes this
//! crate read a file or the network; only the system's fonts are looked up.

mod fonts;
mod math;
mod pieces;
mod svg;

use resvg::tiny_skia::Pixmap;

pub use math::math;
pub use pieces::{Piece, pieces};
pub use svg::svg;

/// A drawing. Lengths are points; the PNG has `scale` pixels a point.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub png: Vec<u8>,
    pub width: f32,
    pub height: f32,
    /// From the top edge down to the line that text around it sits on. The
    /// full height for an SVG.
    pub baseline: f32,
}

/// The app's colours, as red, green, blue and opacity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub fg: [u8; 4],
    pub muted: [u8; 4],
    pub border: [u8; 4],
    pub surface: [u8; 4],
    pub accent: [u8; 4],
    pub success: [u8; 4],
    pub warning: [u8; 4],
    pub error: [u8; 4],
    /// `--c1` to `--c6`, for charts.
    pub series: [[u8; 4]; 6],
}

/// 64 MB of pixels: a screen's width at three pixels a point, and some fifteen
/// screens high.
const MAX_PIXELS: f32 = 16e6;

/// An empty picture, unless it would be absurdly large.
fn canvas(width: f32, height: f32) -> Option<Pixmap> {
    let pixels = width * height;
    if pixels.is_nan() || pixels > MAX_PIXELS {
        return None;
    }
    Pixmap::new(width as u32, height as u32)
}

/// Runs `draw` on a stack of known size. Apps call from threads with as little
/// as 512 KB, and the libraries recurse as deep as the source is nested. A
/// panic in one of them costs the picture, not the app.
fn apart<T: Send>(draw: impl FnOnce() -> Option<T> + Send) -> Option<T> {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("mphant-render".into())
            .stack_size(16 << 20)
            .spawn_scoped(scope, draw)
            .ok()?
            .join()
            .ok()?
    })
}
