//! What the apps draw as pictures in a conversation: SVG and mathematics, and
//! where in Markdown the mathematics is. Nothing a message says makes this
//! crate read a file or the network; only the system's fonts are looked up.

mod fonts;
mod math;
mod pieces;
mod svg;

use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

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

/// Takes what to draw next, on a thread of its own. The thread ends with it,
/// or with a panic.
type Painter = Sender<Box<dyn FnOnce() + Send>>;

/// Those with nothing to draw. A new thread for each would be a fifth of the
/// time that short formulas take.
static IDLE: Mutex<Vec<Painter>> = Mutex::new(Vec::new());
const MAX_IDLE: usize = 2;
/// Who drew for longer is let go: a busy system runs a thread later the more
/// it has run, and a deep drawing leaves a large stack behind.
const MAX_WORK: Duration = Duration::from_millis(10);

/// Runs `draw` on a stack of known size. Apps call from threads with as little
/// as 512 KB, and the libraries recurse as deep as the source is nested. A
/// panic in one of them costs the picture, not the app. No picture waits for
/// another: there are as many threads as pictures being drawn.
fn apart<T: Send + 'static>(draw: impl FnOnce() -> Option<T> + Send + 'static) -> Option<T> {
    let idle = || IDLE.lock().unwrap_or_else(PoisonError::into_inner);
    let kept = idle().pop();
    let painter = kept.or_else(painter)?;
    let (done, drawn) = channel();
    let begun = Instant::now();
    painter
        .send(Box::new(move || {
            let _ = done.send(draw());
        }))
        .ok()?;
    let picture = drawn.recv().ok()?;
    let mut idle = idle();
    if idle.len() < MAX_IDLE && begun.elapsed() < MAX_WORK {
        idle.push(painter);
    }
    picture
}

fn painter() -> Option<Painter> {
    let (painter, pictures) = channel::<Box<dyn FnOnce() + Send>>();
    std::thread::Builder::new()
        .name("mphant-render".into())
        .stack_size(16 << 20)
        .spawn(move || pictures.into_iter().for_each(|draw| draw()))
        .ok()?;
    Some(painter)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn formula() -> Option<Picture> {
        math("x", false, 20.0, [0, 0, 0, 255], 1.0)
    }

    #[test]
    fn a_panic_costs_one_picture() {
        let whole = formula();
        assert!(whole.is_some());
        for _ in 0..2 * MAX_IDLE {
            assert_eq!(apart(|| -> Option<()> { panic!("on purpose") }), None);
            assert_eq!(formula(), whole);
        }
    }

    #[test]
    fn no_picture_waits_for_another() {
        let (begun, begins) = channel();
        let hopeless: Vec<_> = (0..2 * MAX_IDLE)
            .map(|_| {
                let begun = begun.clone();
                let (end, ends) = channel::<()>();
                let caller = std::thread::spawn(move || {
                    apart(move || {
                        begun.send(()).unwrap();
                        ends.recv().ok()
                    })
                });
                begins.recv_timeout(Duration::from_secs(10)).unwrap();
                (end, caller)
            })
            .collect();
        let (done, drawn) = channel();
        std::thread::spawn(move || done.send(formula()));
        let picture = drawn.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(picture.is_some());
        for (end, caller) in hopeless {
            drop(end);
            assert_eq!(caller.join().unwrap(), None);
        }
    }
}
