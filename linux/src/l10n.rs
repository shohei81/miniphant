//! The app's words, in English and in Japanese: whichever the desktop's
//! languages name first, English for any other.

use std::sync::LazyLock;

use gtk::glib;

static JAPANESE: LazyLock<bool> = LazyLock::new(|| {
    glib::language_names()
        .iter()
        .find(|language| *language != "C")
        .is_some_and(|language| language.starts_with("ja"))
});

pub fn japanese() -> bool {
    *JAPANESE
}

/// The words in the user's language, both written where they are used.
pub fn tr<T>(english: T, japanese: T) -> T {
    if self::japanese() { japanese } else { english }
}
