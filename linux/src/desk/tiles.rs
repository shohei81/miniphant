//! The files that go with a message, as tiles: a picture in small, another
//! file with its icon, name and size. Over the composer's text and over a
//! message that was sent.

use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, graphene, pango};
use mphant_desk::Attachment;

use super::icon::{self, Icon};
use super::label;
use crate::l10n::tr;
use crate::markdown::LoadImage;
use crate::widgets;

/// As `desk.css` sizes a tile.
const HEIGHT: i32 = 56;
const WIDEST: i32 = 96;
const NARROWEST: i32 = 40;

/// What a tile's buttons do, by the file's place in the message.
pub type Act = Rc<dyn Fn(u32)>;

/// The tiles of `files`, as many to a line as fit. `load` fetches a picture
/// by its path, `open` is a click on a tile; with `remove` each has a button
/// that takes it away.
pub fn view(
    files: &[Attachment],
    load: Option<&LoadImage>,
    open: &Act,
    remove: Option<&Act>,
) -> adw::WrapBox {
    let tiles = adw::WrapBox::new();
    tiles.set_child_spacing(8);
    tiles.set_line_spacing(8);
    for (at, file) in (0..).zip(files) {
        let tile = gtk::Button::builder().focusable(false).build();
        tile.add_css_class("desk-tile");
        show_file(&tile, file, remove.is_some());
        if file.picture
            && let Some(load) = load
        {
            let weak = tile.downgrade();
            load(
                &file.path,
                Box::new(move |picture| {
                    if let (Some(tile), Some(picture)) = (weak.upgrade(), picture) {
                        show_picture(&tile, &picture);
                    }
                }),
            );
        }
        let says = match file.size {
            Some(size) => format!("{}, {}", file.name, self::size(size)),
            None => file.name.clone(),
        };
        widgets::name(&tile, &says);
        tile.set_tooltip_text(Some(&file.name));
        let act = open.clone();
        tile.connect_clicked(move |_| act(at));
        let Some(remove) = remove else {
            tiles.append(&tile);
            continue;
        };
        let away = icon::button(
            "x",
            12,
            &tr(
                format!("Remove {}", file.name),
                format!("{}を外す", file.name),
            ),
        );
        away.add_css_class("desk-tile-away");
        away.set_focusable(false);
        away.set_halign(gtk::Align::End);
        away.set_valign(gtk::Align::Start);
        let act = remove.clone();
        away.connect_clicked(move |_| act(at));
        let both = gtk::Overlay::new();
        both.set_child(Some(&tile));
        both.add_overlay(&away);
        tiles.append(&both);
    }
    tiles
}

fn show_file(tile: &gtk::Button, file: &Attachment, removable: bool) {
    tile.add_css_class("file");
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    content.add_css_class("desk-tile-file");
    super::set_class(&content, "removable", removable);
    content.append(&Icon::new(mphant_desk::icon::file(&file.name), 20));
    let words = gtk::Box::new(gtk::Orientation::Vertical, 0);
    words.set_valign(gtk::Align::Center);
    let name = label(&["desk-tile-name"], pango::EllipsizeMode::Middle);
    name.set_text(&file.name);
    name.set_max_width_chars(22);
    words.append(&name);
    let kind = file
        .name
        .rsplit_once('.')
        .map(|(_, kind)| kind.to_uppercase());
    let detail: Vec<String> = kind.into_iter().chain(file.size.map(size)).collect();
    if !detail.is_empty() {
        let about = label(&["desk-tile-size"], pango::EllipsizeMode::End);
        about.set_text(&detail.join(" · "));
        words.append(&about);
    }
    content.append(&words);
    tile.set_child(Some(&content));
}

fn show_picture(tile: &gtk::Button, picture: &gdk::Texture) {
    let (wide, tall) = (picture.width() as f32, picture.height() as f32);
    let size = graphene::Size::new(
        width(picture.width(), picture.height()) as f32,
        HEIGHT as f32,
    );
    // The whole tile is covered, from the picture's middle.
    let scale = (size.width() / wide).max(size.height() / tall);
    let (wide, tall) = (wide * scale, tall * scale);
    let snapshot = gtk::Snapshot::new();
    snapshot.push_clip(&graphene::Rect::new(0.0, 0.0, size.width(), size.height()));
    snapshot.append_scaled_texture(
        picture,
        gtk::gsk::ScalingFilter::Trilinear,
        &graphene::Rect::new(
            (size.width() - wide) / 2.0,
            (size.height() - tall) / 2.0,
            wide,
            tall,
        ),
    );
    snapshot.pop();
    let small = snapshot.to_paintable(Some(&size));
    let shown = gtk::Picture::new();
    shown.set_paintable(small.as_ref());
    // By itself a picture is as tall as fits the width of all tiles.
    let place = gtk::Overlay::new();
    place.set_size_request(size.width() as i32, HEIGHT);
    place.add_overlay(&shown);
    tile.set_overflow(gtk::Overflow::Hidden);
    tile.remove_css_class("file");
    tile.set_child(Some(&place));
}

/// How wide a picture's tile is: in the picture's proportions, but neither a
/// thread nor a banner.
fn width(width: i32, height: i32) -> i32 {
    (width * HEIGHT / height.max(1)).clamp(NARROWEST, WIDEST)
}

/// `48 KB`, `3.4 MB`.
pub fn size(bytes: u64) -> String {
    match bytes {
        0..1000 => format!("{bytes} B"),
        1000..1_000_000 => format!("{} KB", bytes.div_ceil(1000)),
        _ => format!("{:.1} MB", bytes as f64 / 1e6),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gtk::test]
    fn a_tall_picture_makes_no_tall_tile() {
        let bytes = gtk::glib::Bytes::from_owned(vec![0; 100 * 300 * 4]);
        let format = gdk::MemoryFormat::R8g8b8a8;
        let picture = gdk::MemoryTexture::new(100, 300, format, &bytes, 400);
        let tile = gtk::Button::new();
        show_picture(&tile, picture.upcast_ref());
        let (_, tall, ..) = tile.measure(gtk::Orientation::Vertical, 800);
        assert!(tall < 2 * HEIGHT, "{tall}");
    }

    #[test]
    fn a_tile_keeps_a_pictures_proportions_within_bounds() {
        assert_eq!(width(1600, 1600), 56);
        assert_eq!(width(1500, 1000), 84);
        assert_eq!(width(4000, 500), 96);
        assert_eq!(width(10, 5000), 40);
        assert_eq!(
            [999, 47_001, 3_400_000].map(size),
            ["999 B", "48 KB", "3.4 MB"]
        );
    }
}
