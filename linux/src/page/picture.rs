//! The picture of a page for an agent: as large as is of use to it.

use gtk::gdk;
use gtk::gdk_pixbuf::{Colorspace, InterpType, Pixbuf};
use gtk::prelude::*;

/// The longest side, in pixels: agents make larger ones smaller themselves.
const SIDE: i32 = 2000;
/// A PNG of more bytes than this is made a JPEG.
const MOST: usize = 1_500_000;

/// The file and what it is called.
pub fn file(picture: &gdk::Texture) -> Option<(&'static str, Vec<u8>)> {
    let (width, height) = fitted(picture.width(), picture.height());
    let mut pixels = pixels(picture);
    if width != picture.width() || height != picture.height() {
        pixels = pixels.scale_simple(width, height, InterpType::Bilinear)?;
    }
    let png = pixels.save_to_bufferv("png", &[]).ok()?;
    if png.len() > MOST
        && let Ok(jpeg) = pixels.save_to_bufferv("jpeg", &[("quality", "85")])
    {
        return Some(("page.jpg", jpeg));
    }
    Some(("page.png", png))
}

fn pixels(picture: &gdk::Texture) -> Pixbuf {
    let mut reads = gdk::TextureDownloader::new(picture);
    reads.set_format(gdk::MemoryFormat::R8g8b8a8);
    let (bytes, row) = reads.download_bytes();
    let (width, height) = (picture.width(), picture.height());
    Pixbuf::from_bytes(&bytes, Colorspace::Rgb, true, 8, width, height, row as i32)
}

fn fitted(width: i32, height: i32) -> (i32, i32) {
    let longest = width.max(height);
    if longest <= SIDE {
        return (width, height);
    }
    let share = f64::from(SIDE) / f64::from(longest);
    let side = |side: i32| ((f64::from(side) * share).round() as i32).max(1);
    (side(width), side(height))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gtk::glib;

    fn picture(width: i32, height: i32, noise: bool) -> gdk::Texture {
        let mut now: u32 = 1;
        let mut next = || {
            now = now.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            if noise { (now >> 24) as u8 } else { 0xff }
        };
        let bytes: Vec<u8> = (0..width * height * 3).map(|_| next()).collect();
        let (format, bytes) = (gdk::MemoryFormat::R8g8b8, glib::Bytes::from_owned(bytes));
        gdk::MemoryTexture::new(width, height, format, &bytes, width as usize * 3).upcast()
    }

    #[gtk::test]
    fn it_is_as_large_as_an_agent_can_use() {
        let sized = |picture: &gdk::Texture| {
            let (name, bytes) = file(picture).unwrap();
            let read = gdk::Texture::from_bytes(&glib::Bytes::from_owned(bytes)).unwrap();
            (name, read.width(), read.height())
        };
        assert_eq!(sized(&picture(3000, 1500, false)), ("page.png", 2000, 1000));
        assert_eq!(sized(&picture(780, 1600, false)), ("page.png", 780, 1600));
        assert_eq!(sized(&picture(1200, 1200, true)), ("page.jpg", 1200, 1200));
    }
}
