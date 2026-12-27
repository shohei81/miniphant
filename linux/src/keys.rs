//! Key presses as GDK reports them, as the desk and the terminal take them.

use gtk::gdk::{self, ModifierType};
use gtk::prelude::*;
use mphant_desk::{Code, Key};

/// A key press, kept whole: one that the desk held back reaches the terminal
/// later.
#[derive(Debug, Clone)]
pub struct Press {
    /// The key on a Latin layout; `None` for one that is nothing to the
    /// app, such as a modifier alone or a key of the input method.
    pub key: Option<Key>,
    /// What it types on the layout that is on.
    pub text: Option<char>,
    /// The event itself, for the input method.
    pub event: gdk::Event,
}

impl Press {
    pub fn new(event: gdk::Event) -> Option<Self> {
        let key = event.downcast_ref::<gdk::KeyEvent>()?;
        let (value, code, state) = (key.keyval(), key.keycode(), event.modifier_state());
        let latin = || on_latin_layout(&event.display()?, value, code, state);
        Some(Self {
            key: read(value, state, latin),
            text: value.to_unicode().filter(|c| !c.is_control()),
            event,
        })
    }

    /// The name `mphant_term::keys` knows the key by; `latin` for the
    /// character on a Latin layout, rather than the one the layout types.
    pub fn name(&self, latin: bool) -> Option<String> {
        let Some(key) = self.key else {
            // A character no Latin layout has a key for.
            return self.text.map(String::from);
        };
        let chord = key.ctrl || key.alt;
        name(match (key.code, self.text) {
            (Code::Char(_), Some(typed)) if !latin && !chord => Key {
                code: Code::Char(typed),
                ..key
            },
            _ => key,
        })
    }
}

/// The key as [`mphant_term::keys::named`] writes it; `None` for a chord
/// with Super, which no program in a terminal knows.
fn name(key: Key) -> Option<String> {
    if key.cmd {
        return None;
    }
    let mut name = String::new();
    for (held, modifier) in [
        (key.ctrl, "ctrl+"),
        (key.alt, "alt+"),
        (key.shift, "shift+"),
    ] {
        if held {
            name.push_str(modifier);
        }
    }
    name.push_str(match key.code {
        Code::Char(' ') => "space",
        Code::Char(c) => {
            name.push(c);
            return Some(name);
        }
        Code::F(n) => {
            name.push_str(&format!("f{n}"));
            return Some(name);
        }
        Code::Enter => "enter",
        Code::Esc => "esc",
        Code::Tab => "tab",
        Code::Backspace => "backspace",
        Code::Delete => "delete",
        Code::Up => "up",
        Code::Down => "down",
        Code::Left => "left",
        Code::Right => "right",
        Code::Home => "home",
        Code::End => "end",
        Code::PageUp => "pageup",
        Code::PageDown => "pagedown",
    });
    Some(name)
}

fn read(value: gdk::Key, state: ModifierType, latin: impl FnOnce() -> Option<char>) -> Option<Key> {
    let named = named(value);
    let code = match named {
        Some(code) => code,
        None => match value.to_unicode() {
            Some(c) if c == ' ' || c.is_ascii_graphic() => Code::Char(c),
            // A character of another script, a dead key, or a key of the
            // input method itself; the first two stand on a Latin layout's
            // key.
            _ => Code::Char(accent(value).map_or_else(latin, Some)?),
        },
    };
    let has = |modifier| state.contains(modifier);
    Some(Key {
        code,
        ctrl: has(ModifierType::CONTROL_MASK),
        alt: has(ModifierType::ALT_MASK),
        shift: named.is_some()
            && (has(ModifierType::SHIFT_MASK) || value == gdk::Key::ISO_Left_Tab),
        cmd: has(ModifierType::SUPER_MASK),
    })
}

/// The keys that are no characters, the keypad's included.
fn named(value: gdk::Key) -> Option<Code> {
    use gdk::Key as K;
    Some(match value {
        K::Return | K::KP_Enter | K::ISO_Enter => Code::Enter,
        K::Escape => Code::Esc,
        K::Tab | K::KP_Tab | K::ISO_Left_Tab => Code::Tab,
        K::BackSpace => Code::Backspace,
        K::Delete | K::KP_Delete => Code::Delete,
        K::Up | K::KP_Up => Code::Up,
        K::Down | K::KP_Down => Code::Down,
        K::Left | K::KP_Left => Code::Left,
        K::Right | K::KP_Right => Code::Right,
        K::Home | K::KP_Home => Code::Home,
        K::End | K::KP_End => Code::End,
        K::Page_Up | K::KP_Page_Up => Code::PageUp,
        K::Page_Down | K::KP_Page_Down => Code::PageDown,
        _ => {
            use gtk::glib::translate::IntoGlib;
            let first = K::F1.into_glib();
            let number = value.into_glib().checked_sub(first)?;
            return (number < 24).then(|| Code::F(number as u8 + 1));
        }
    })
}

/// What a key that types a character of another script types on a Latin
/// layout: on one of the layouts the user has, or else on the US one.
fn on_latin_layout(
    display: &gdk::Display,
    value: gdk::Key,
    keycode: u32,
    state: ModifierType,
) -> Option<char> {
    // Only what types something, or would after the next key, is a
    // character's key; the ones that switch the input method are not.
    if value.to_unicode().is_none_or(char::is_control) && !dead(value) {
        return None;
    }
    let shift = i32::from(state.contains(ModifierType::SHIFT_MASK));
    display
        .map_keycode(keycode)
        .into_iter()
        .flatten()
        .filter(|(place, _)| place.level() == shift)
        .filter_map(|(_, value)| value.to_unicode())
        .find(char::is_ascii_graphic)
        .or_else(|| us(keycode, shift == 1))
}

/// The character a key has on it that waits for a letter to put it on: German
/// and French keyboards have `^` so. The one with a yen on it types `\\`.
fn accent(value: gdk::Key) -> Option<char> {
    Some(match value {
        gdk::Key::dead_circumflex => '^',
        gdk::Key::dead_grave => '`',
        gdk::Key::dead_tilde => '~',
        gdk::Key::yen => '\\',
        _ => return None,
    })
}

fn dead(value: gdk::Key) -> bool {
    use gtk::glib::translate::IntoGlib;
    (0xfe50..=0xfe93).contains(&value.into_glib())
}

/// The US layout's character of a hardware key, which has the same number
/// (evdev's plus eight) on X11 and Wayland.
fn us(keycode: u32, shift: bool) -> Option<char> {
    const ROWS: [(u32, &str, &str); 4] = [
        (10, "1234567890-=", "!@#$%^&*()_+"),
        (24, "qwertyuiop[]", "QWERTYUIOP{}"),
        (38, "asdfghjkl;'`", "ASDFGHJKL:\"~"),
        (51, "\\zxcvbnm,./", "|ZXCVBNM<>?"),
    ];
    ROWS.iter().find_map(|(first, plain, shifted)| {
        let row = if shift { shifted } else { plain };
        row.chars().nth(keycode.checked_sub(*first)? as usize)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: ModifierType = ModifierType::empty();

    fn plain(code: Code) -> Key {
        Key {
            code,
            ctrl: false,
            alt: false,
            shift: false,
            cmd: false,
        }
    }

    #[test]
    fn a_character_has_the_shift_in_it_and_a_named_key_beside_it() {
        let shift = ModifierType::SHIFT_MASK;
        assert_eq!(
            read(gdk::Key::A, shift, || None),
            Some(plain(Code::Char('A')))
        );
        let tab = Some(Key {
            shift: true,
            ..plain(Code::Tab)
        });
        assert_eq!(read(gdk::Key::Tab, shift, || None), tab);
        assert_eq!(read(gdk::Key::ISO_Left_Tab, NONE, || None), tab);
        assert_eq!(
            read(gdk::Key::w, ModifierType::CONTROL_MASK, || None),
            Some(Key {
                ctrl: true,
                ..plain(Code::Char('w'))
            })
        );
        assert_eq!(read(gdk::Key::F12, NONE, || None), Some(plain(Code::F(12))));
    }

    #[test]
    fn a_letter_of_another_script_is_its_keys_latin_letter() {
        // й stands where q does.
        assert_eq!(
            read(gdk::Key::Cyrillic_shorti, NONE, || us(24, false)),
            Some(plain(Code::Char('q')))
        );
        assert_eq!(us(47, true), Some(':'));
        assert_eq!(us(61, false), Some('/'));
        assert_eq!(us(9, false), None, "Escape is no character");
        // A key that switches the input method is nobody's command.
        assert_eq!(read(gdk::Key::Zenkaku_Hankaku, NONE, || None), None);
    }

    #[test]
    fn control_keys_are_what_is_on_them() {
        let control = ModifierType::CONTROL_MASK;
        let us_layout = |code| move || us(code, false);
        let ctrl = |c| {
            Some(Key {
                ctrl: true,
                ..plain(Code::Char(c))
            })
        };
        // On a Japanese keyboard, and on a German one, where it is a dead key.
        assert_eq!(read(gdk::Key::asciicircum, control, || None), ctrl('^'));
        assert_eq!(
            read(gdk::Key::dead_circumflex, control, us_layout(49)),
            ctrl('^')
        );
        assert_eq!(read(gdk::Key::yen, control, || None), ctrl('\\'));
        assert_eq!(read(gdk::Key::backslash, control, || None), ctrl('\\'));
        // Tab is another key.
        assert_eq!(read(gdk::Key::i, control, || None), ctrl('i'));
        assert_eq!(read(gdk::Key::Tab, NONE, || None), Some(plain(Code::Tab)));
        assert_eq!(
            read(gdk::Key::Left, control, || None),
            Some(Key {
                ctrl: true,
                ..plain(Code::Left)
            })
        );
    }

    #[test]
    fn keys_are_named_as_a_terminal_writes_them() {
        let chord = |code, ctrl, alt, shift| Key {
            code,
            ctrl,
            alt,
            shift,
            cmd: false,
        };
        let names = [
            (chord(Code::Char('c'), true, false, false), "ctrl+c"),
            (chord(Code::Char(' '), true, false, false), "ctrl+space"),
            (chord(Code::Enter, false, false, true), "shift+enter"),
            (chord(Code::Left, false, true, false), "alt+left"),
            (chord(Code::F(5), false, false, false), "f5"),
            (chord(Code::Char('+'), false, false, false), "+"),
        ];
        for (key, written) in names {
            assert_eq!(name(key).as_deref(), Some(written));
        }
        let mut command = plain(Code::Char('k'));
        command.cmd = true;
        assert_eq!(name(command), None);
    }
}
