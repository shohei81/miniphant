//! The sounds of the configuration file, played through GTK's own media
//! support.

use std::cell::RefCell;

use gtk::prelude::*;

use crate::host;

thread_local! {
    /// What plays now; a stream that nothing holds falls silent.
    static PLAYING: RefCell<Option<gtk::MediaFile>> = const { RefCell::new(None) };
}

pub fn play(path: &str) {
    let sound = gtk::MediaFile::for_filename(host::expand(path));
    sound.connect_error_notify(|sound| {
        if let (Some(why), Some(file)) = (sound.error(), sound.file()) {
            eprintln!("miniphant: cannot play {}: {why}", file.parse_name());
        }
    });
    sound.play();
    PLAYING.set(Some(sound));
}
