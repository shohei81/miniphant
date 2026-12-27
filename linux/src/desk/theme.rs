//! The colours and the terminal's font, one set for everything the app
//! draws: [`set`] gives them to the style sheets as variables and to what is
//! drawn by hand, and can be called again at any time.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt::Write;
use std::rc::Rc;

use gtk::gdk::RGBA;
use gtk::prelude::*;
use gtk::{gdk, glib, pango};
use mphant_desk::palette::{Palette, own, palette};

#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    pub background: RGBA,
    pub ink: RGBA,
    pub secondary: RGBA,
    pub tertiary: RGBA,
    pub fill: RGBA,
    pub pressed: RGBA,
    pub line: RGBA,
    pub accent: RGBA,
    /// The second hue.
    pub magenta: RGBA,
    /// Of the modes' labels in the status line.
    pub mode_normal: RGBA,
    pub mode_insert: RGBA,
    pub mode_visual: RGBA,
    pub mode_program: RGBA,
    /// Behind selected text.
    pub accent_soft: RGBA,
    pub added: RGBA,
    pub added_line: RGBA,
    pub removed: RGBA,
    pub removed_line: RGBA,
    /// The family of everything monospaced.
    pub mono: String,
    palette: Palette,
    /// Of the window's ground.
    opacity: f64,
}

fn at(hex: u32, opacity: f32) -> RGBA {
    let part = |shift: u32| (hex >> shift & 0xff) as f32 / 255.0;
    RGBA::new(part(16), part(8), part(0), opacity)
}

fn rgb(hex: u32) -> RGBA {
    at(hex, 1.0)
}

/// What stands behind lines of a text, all but opaque. GTK 4.18 leaves out
/// what is around several opaque ones under each other, once a clipped text
/// follows them on a screen with more than one pixel a point.
fn ground(hex: u32) -> RGBA {
    at(hex, 0.99)
}

/// Runs after a change.
type Watcher = Rc<dyn Fn()>;

thread_local! {
    static NOW: RefCell<Option<Rc<Theme>>> = const { RefCell::new(None) };
    static SHEET: RefCell<Option<gtk::CssProvider>> = const { RefCell::new(None) };
    /// In the order they came.
    static WATCHERS: RefCell<BTreeMap<u64, Watcher>> = const { RefCell::new(BTreeMap::new()) };
}

/// The colours the app is drawn in now: its own, until others are set.
pub fn now() -> Rc<Theme> {
    if let Some(theme) = NOW.with_borrow(Clone::clone) {
        return theme;
    }
    let theme = Rc::new(Theme::new(palette(&own(false)), 1.0, "monospace".into()));
    NOW.set(Some(theme.clone()));
    theme
}

/// Draws the whole app in other colours, on a ground of this opacity, and
/// writes everything monospaced in the terminals' font.
pub fn set(palette: &Palette, opacity: f64, font: &pango::FontDescription) {
    let family = font.family().map_or("monospace".into(), String::from);
    let theme = Theme::new(*palette, opacity, family);
    if SHEET.with_borrow(Option::is_some) && *now() == theme {
        return;
    }
    let sheet = theme.style_sheet();
    NOW.set(Some(Rc::new(theme)));
    let provider = SHEET.with_borrow_mut(|known| {
        known
            .get_or_insert_with(|| {
                let provider = gtk::CssProvider::new();
                if let Some(display) = gdk::Display::default() {
                    // Over style.css, whose rules use the variables.
                    let priority = gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1;
                    gtk::style_context_add_provider_for_display(&display, &provider, priority);
                }
                provider
            })
            .clone()
    });
    provider.load_from_string(&sheet);
    // Outside of the list: a watcher may make widgets that watch, too, and
    // let go of others.
    let watchers: Vec<Watcher> = WATCHERS.with_borrow(|all| all.values().cloned().collect());
    watchers.iter().for_each(|changed| changed());
}

/// Calls `change` after each change of the theme for as long as the widget
/// lives.
pub fn watch<W: IsA<glib::Object>>(widget: &W, change: impl Fn(&W) + 'static) {
    let weak = widget.downgrade();
    let changed = Rc::new(move || {
        if let Some(widget) = weak.upgrade() {
            change(&widget);
        }
    });
    let at = WATCHERS.with_borrow_mut(|watchers| {
        let at = watchers.last_key_value().map_or(0, |(last, _)| last + 1);
        watchers.insert(at, changed);
        at
    });
    widget.add_weak_ref_notify_local(move || {
        // A widget may outlive the list when the app ends.
        let _ = WATCHERS.try_with(|watchers| watchers.borrow_mut().remove(&at));
    });
}

impl Theme {
    fn new(palette: Palette, opacity: f64, mono: String) -> Self {
        Self {
            background: rgb(palette.background),
            ink: rgb(palette.ink),
            secondary: rgb(palette.secondary),
            tertiary: rgb(palette.tertiary),
            fill: ground(palette.fill),
            pressed: ground(palette.pressed),
            line: rgb(palette.line),
            accent: rgb(palette.accent),
            magenta: rgb(palette.magenta),
            mode_normal: rgb(palette.mode_normal),
            mode_insert: rgb(palette.mode_insert),
            mode_visual: rgb(palette.mode_visual),
            mode_program: rgb(palette.mode_program),
            accent_soft: ground(palette.accent_soft),
            added: rgb(palette.added),
            added_line: ground(palette.added_line),
            removed: rgb(palette.removed),
            removed_line: ground(palette.removed_line),
            mono,
            palette,
            opacity,
        }
    }

    /// The variables the app's style sheets draw with.
    fn style_sheet(&self) -> String {
        let p = &self.palette;
        let mut sheet = String::from(":root {\n");
        for (name, colour) in [
            ("bg", p.background),
            ("ink", p.ink),
            ("secondary", p.secondary),
            ("tertiary", p.tertiary),
            ("raised", p.raised),
            ("card", p.card),
            ("bubble", p.bubble),
            ("code", p.code),
            ("fill", p.fill),
            ("fill-pressed", p.pressed),
            ("line", p.line),
            ("accent", p.accent),
            ("on-accent", p.on_accent),
            ("accent-soft", p.accent_soft),
            ("attention", p.attention),
            ("danger", p.danger),
            ("magenta", p.magenta),
            ("added", p.added),
            ("removed", p.removed),
            ("mode-normal", p.mode_normal),
            ("mode-insert", p.mode_insert),
            ("mode-visual", p.mode_visual),
            ("mode-program", p.mode_program),
            ("on-mode-normal", p.on_mode_normal),
            ("on-mode-insert", p.on_mode_insert),
            ("on-mode-visual", p.on_mode_visual),
            ("on-mode-program", p.on_mode_program),
        ] {
            let _ = writeln!(sheet, "  --{name}: #{colour:06x};");
        }
        let ground = p.background;
        let opacity = (self.opacity * 255.0).round() as u32;
        let _ = writeln!(sheet, "  --ground: #{ground:06x}{opacity:02x};");
        let (shadow, scrim) = if p.dark { (0.45, 0.5) } else { (0.16, 0.25) };
        let _ = writeln!(sheet, "  --shadow: rgb(0 0 0 / {shadow});");
        let _ = writeln!(sheet, "  --scrim: rgb(0 0 0 / {scrim});");
        let family = self.mono.replace(['"', '\\', '\n'], "");
        let _ = writeln!(sheet, "  --mono: \"{family}\", monospace;\n}}");
        sheet
    }

    /// For a drawing an agent wrote.
    pub fn drawing(&self) -> mphant_render::Palette {
        let p = &self.palette;
        let part = |hex: u32| [(hex >> 16) as u8, (hex >> 8) as u8, hex as u8, 0xff];
        // Only charts need more hues than the app has.
        let teal = if p.dark { 0x55c7d9 } else { 0x0e8ca3 };
        mphant_render::Palette {
            fg: part(p.ink),
            muted: part(p.secondary),
            border: part(p.line),
            surface: part(p.code),
            accent: part(p.accent),
            success: part(p.added),
            warning: part(p.attention),
            error: part(p.danger),
            series: [p.accent, p.attention, p.added, p.magenta, p.removed, teal].map(part),
        }
    }
}

/// Red, green, blue and opacity in eight bits each.
pub fn bytes(colour: RGBA) -> [u8; 4] {
    [colour.red(), colour.green(), colour.blue(), colour.alpha()]
        .map(|part| (part * 255.0).round() as u8)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[gtk::test]
    fn what_a_widget_does_with_the_theme_goes_with_it() {
        let changes = Rc::new(Cell::new(0));
        let watched = || {
            let widget = gtk::Label::new(None);
            let changes = changes.clone();
            watch(&widget, move |_| changes.set(changes.get() + 1));
            widget
        };
        let stays = watched();
        for _ in 0..100 {
            watched();
        }
        // Beside this one only the widget that stays holds it.
        assert_eq!(Rc::strong_count(&changes), 2);
        set(&palette(&own(true)), 1.0, &pango::FontDescription::new());
        assert_eq!(changes.get(), 1);
        drop(stays);
        assert_eq!(Rc::strong_count(&changes), 1);
    }
}
