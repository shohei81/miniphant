//! The bot's browser as a view in its chat: the newest picture, letterboxed,
//! with the pointer, the wheel and the keyboard going to the page while the
//! user has it, and the address bar.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::{gdk, glib};
use mphant_protocol::{BrowserInput, PointerAction, PointerButton};

use super::{Phase, Watch, hand_back, put, seen, take_over};
use crate::app::App;
use crate::model::BotRef;
use crate::widgets::{self, Pill};

/// An address as typed, made one the browser may open: `https://` when
/// it names no scheme; `None` for any scheme but http and https.
pub fn address(typed: &str) -> Option<String> {
    let typed = typed.trim();
    let lower = typed.to_lowercase();
    if typed.is_empty() || typed.contains(char::is_whitespace) {
        None
    } else if lower.starts_with("https://") || lower.starts_with("http://") {
        Some(typed.to_owned())
    } else if typed.contains("://") || lower.starts_with("javascript:") {
        None
    } else {
        Some(format!("https://{typed}"))
    }
}

/// Where a point of the view falls on a picture of `frame` pixels drawn in
/// it as large as fits, centred. Outside the picture: `None`, or with
/// `clamp` its nearest edge, for a drag that left it.
pub fn to_frame(
    view: (f64, f64),
    frame: (u32, u32),
    at: (f64, f64),
    clamp: bool,
) -> Option<(i32, i32)> {
    let (fw, fh) = (f64::from(frame.0), f64::from(frame.1));
    if view.0 <= 0.0 || view.1 <= 0.0 || fw <= 0.0 || fh <= 0.0 {
        return None;
    }
    let scale = (view.0 / fw).min(view.1 / fh);
    let x = (at.0 - (view.0 - fw * scale) / 2.0) / scale;
    let y = (at.1 - (view.1 - fh * scale) / 2.0) / scale;
    if clamp {
        Some((x.clamp(0.0, fw - 1.0) as i32, y.clamp(0.0, fh - 1.0) as i32))
    } else if (0.0..fw).contains(&x) && (0.0..fh).contains(&y) {
        Some((x as i32, y as i32))
    } else {
        None
    }
}

/// The keys the hub can press, as the web names them.
const KEYS: &[(gdk::Key, &str)] = &[
    (gdk::Key::Return, "Enter"),
    (gdk::Key::KP_Enter, "Enter"),
    (gdk::Key::ISO_Enter, "Enter"),
    (gdk::Key::BackSpace, "Backspace"),
    (gdk::Key::Tab, "Tab"),
    (gdk::Key::KP_Tab, "Tab"),
    (gdk::Key::Escape, "Escape"),
    (gdk::Key::Delete, "Delete"),
    (gdk::Key::KP_Delete, "Delete"),
    (gdk::Key::Left, "ArrowLeft"),
    (gdk::Key::KP_Left, "ArrowLeft"),
    (gdk::Key::Right, "ArrowRight"),
    (gdk::Key::KP_Right, "ArrowRight"),
    (gdk::Key::Up, "ArrowUp"),
    (gdk::Key::KP_Up, "ArrowUp"),
    (gdk::Key::Down, "ArrowDown"),
    (gdk::Key::KP_Down, "ArrowDown"),
    (gdk::Key::Home, "Home"),
    (gdk::Key::KP_Home, "Home"),
    (gdk::Key::End, "End"),
    (gdk::Key::KP_End, "End"),
    (gdk::Key::Page_Up, "PageUp"),
    (gdk::Key::KP_Page_Up, "PageUp"),
    (gdk::Key::Page_Down, "PageDown"),
    (gdk::Key::KP_Page_Down, "PageDown"),
];

fn key_name(key: gdk::Key) -> Option<&'static str> {
    KEYS.iter().find(|(k, _)| *k == key).map(|(_, name)| *name)
}

/// What the pointer did last, for drags and double clicks.
#[derive(Clone, Copy, Default)]
struct Pointer {
    /// Where it is, in the view.
    at: (f64, f64),
    /// The button held down.
    held: Option<PointerButton>,
    /// The last press: when, where, with what, and its count.
    pressed: Option<(Instant, (f64, f64), PointerButton, u32)>,
}

/// The browser in a bot's chat: what page it shows, the picture, and Take
/// over or Hand back. While taken over, the picture takes the pointer and
/// the keyboard, and an address field stands where the page's address is.
pub struct BrowserView {
    pub root: gtk::Box,
    bot: BotRef,
    title: gtk::Label,
    url: gtk::Label,
    top: gtk::Stack,
    address: gtk::Entry,
    take: gtk::Button,
    stage: gtk::Stack,
    picture: gtk::Picture,
    note_spinner: gtk::Spinner,
    note_text: gtk::Label,
    error: gtk::Label,
    /// The picture drawn, and the size input is measured in.
    shown: Cell<Option<(u64, u32, u32)>>,
    held: Cell<bool>,
    pointer: Cell<Pointer>,
    app: Weak<App>,
}

impl BrowserView {
    pub fn new(app: &Rc<App>, bot: &BotRef) -> Rc<Self> {
        let root = widgets::vbox(0);
        root.add_css_class("browser");

        let bar = widgets::hbox(12);
        bar.set_margin_start(24);
        bar.set_margin_end(24);
        bar.set_margin_top(8);
        bar.set_margin_bottom(8);
        let lines = widgets::vbox(0);
        lines.set_valign(gtk::Align::Center);
        let title = widgets::label("", &["name"]);
        title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        let url = widgets::label("", &["detail"]);
        url.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        url.set_selectable(true);
        url.set_focusable(false);
        lines.append(&title);
        lines.append(&url);
        let address = widgets::entry("Address");
        address.set_valign(gtk::Align::Center);
        address.set_input_purpose(gtk::InputPurpose::Url);
        widgets::name(&address, "Address");
        let top = gtk::Stack::new();
        top.set_hhomogeneous(true);
        top.set_vhomogeneous(true);
        top.set_hexpand(true);
        top.add_named(&lines, Some("page"));
        top.add_named(&address, Some("address"));
        bar.append(&top);
        let take = widgets::small_pill("Take over", Pill::Normal);
        bar.append(&take);
        root.append(&bar);

        let picture = gtk::Picture::new();
        picture.set_content_fit(gtk::ContentFit::Contain);
        picture.set_can_shrink(true);
        picture.set_focusable(true);
        picture.set_vexpand(true);
        picture.set_hexpand(true);
        widgets::name(&picture, "The bot's browser");
        let note = widgets::vbox(0);
        note.set_valign(gtk::Align::Center);
        note.set_halign(gtk::Align::Center);
        let line = widgets::hbox(8);
        let note_spinner = widgets::spinner();
        let note_text = widgets::label("", &["detail"]);
        line.append(&note_spinner);
        line.append(&note_text);
        note.append(&line);
        let stage = gtk::Stack::new();
        stage.add_css_class("stage");
        stage.set_vexpand(true);
        stage.set_margin_start(24);
        stage.set_margin_end(24);
        stage.add_named(&picture, Some("picture"));
        stage.add_named(&note, Some("note"));
        root.append(&stage);

        let error = widgets::error_line("");
        error.set_margin_start(24);
        error.set_margin_end(24);
        error.set_margin_top(8);
        error.set_visible(false);
        root.append(&error);

        let view = Rc::new(Self {
            root,
            bot: bot.clone(),
            title,
            url,
            top,
            address,
            take,
            stage,
            picture,
            note_spinner,
            note_text,
            error,
            shown: Cell::new(None),
            held: Cell::new(false),
            pointer: Cell::new(Pointer::default()),
            app: Rc::downgrade(app),
        });
        view.connect(app);
        view
    }

    fn connect(self: &Rc<Self>, app: &Rc<App>) {
        let (weak, bot) = (Rc::downgrade(app), self.bot.clone());
        self.take.connect_clicked(move |_| {
            let Some(app) = weak.upgrade() else { return };
            let held = app.state.borrow().browser.as_ref().is_some_and(|w| w.held);
            if held {
                hand_back(&app);
            } else {
                take_over(&app, &bot);
            }
        });

        let view = Rc::downgrade(self);
        self.address.connect_activate(move |entry| {
            let Some(view) = view.upgrade() else { return };
            let Some(app) = view.app.upgrade() else {
                return;
            };
            match address(&entry.text()) {
                Some(url) => {
                    view.error.set_visible(false);
                    put(&app, BrowserInput::Navigate { url });
                    view.picture.grab_focus();
                }
                None => {
                    view.error
                        .set_text("Only http and https addresses can be opened.");
                    view.error.set_visible(true);
                }
            }
        });

        // The pointer: presses, releases and moves as they come, so that a
        // drag selects and a double click counts.
        let pointer = gtk::EventControllerLegacy::new();
        let view = Rc::downgrade(self);
        pointer.connect_event(move |_, event| match view.upgrade() {
            Some(view) if view.held.get() => view.pointer_event(event),
            _ => glib::Propagation::Proceed,
        });
        self.picture.add_controller(pointer);

        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
        let view = Rc::downgrade(self);
        scroll.connect_scroll(move |controller, dx, dy| match view.upgrade() {
            Some(view) if view.held.get() => view.scroll(controller.unit(), dx, dy),
            _ => glib::Propagation::Proceed,
        });
        self.picture.add_controller(scroll);

        // The keyboard: text through the input method, so composed and
        // non-Latin text arrives whole; the keys it leaves by name.
        let im = gtk::IMMulticontext::new();
        im.set_client_widget(Some(&self.picture));
        let view = Rc::downgrade(self);
        im.connect_commit(move |_, text| {
            if let Some(view) = view.upgrade()
                && view.held.get()
                && let Some(app) = view.app.upgrade()
            {
                // A space by itself also presses what has the focus.
                put(
                    &app,
                    if text == " " {
                        BrowserInput::Key { key: " ".into() }
                    } else {
                        BrowserInput::Text { text: text.into() }
                    },
                );
            }
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_im_context(Some(&im));
        let view = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, modifiers| {
            let Some(view) = view.upgrade() else {
                return glib::Propagation::Proceed;
            };
            if !view.held.get() {
                return glib::Propagation::Proceed;
            }
            view.key(key, modifiers)
        });
        self.picture.add_controller(keys);
        let focus = gtk::EventControllerFocus::new();
        let (entered, left) = (im.clone(), im);
        focus.connect_enter(move |_| entered.focus_in());
        focus.connect_leave(move |_| left.focus_out());
        self.picture.add_controller(focus);
    }

    /// Where an event happened, in the picture's own coordinates.
    fn position_of(&self, event: &gdk::Event) -> Option<(f64, f64)> {
        let (x, y) = event.position()?;
        let native = self.picture.native()?;
        let (sx, sy) = native.surface_transform();
        let point = native.compute_point(
            &self.picture,
            &gtk::graphene::Point::new((x - sx) as f32, (y - sy) as f32),
        )?;
        Some((f64::from(point.x()), f64::from(point.y())))
    }

    fn in_frame(&self, at: (f64, f64), clamp: bool) -> Option<(i32, i32)> {
        let (_, width, height) = self.shown.get()?;
        let view = (
            f64::from(self.picture.width()),
            f64::from(self.picture.height()),
        );
        to_frame(view, (width, height), at, clamp)
    }

    fn pointer_event(&self, event: &gdk::Event) -> glib::Propagation {
        let Some(app) = self.app.upgrade() else {
            return glib::Propagation::Proceed;
        };
        let kind = event.event_type();
        if !matches!(
            kind,
            gdk::EventType::ButtonPress
                | gdk::EventType::ButtonRelease
                | gdk::EventType::MotionNotify
        ) {
            return glib::Propagation::Proceed;
        }
        let Some(at) = self.position_of(event) else {
            return glib::Propagation::Proceed;
        };
        let mut pointer = self.pointer.get();
        pointer.at = at;
        let button_of =
            |event: &gdk::Event| match event.downcast_ref::<gdk::ButtonEvent>().map(|b| b.button())
            {
                Some(1) => Some(PointerButton::Left),
                Some(2) => Some(PointerButton::Middle),
                Some(3) => Some(PointerButton::Right),
                _ => None,
            };
        let input = match kind {
            gdk::EventType::ButtonPress => {
                self.picture.grab_focus();
                let (Some(button), Some((x, y))) = (button_of(event), self.in_frame(at, false))
                else {
                    self.pointer.set(pointer);
                    return glib::Propagation::Proceed;
                };
                let settings = gtk::Settings::default();
                let (time, distance) = settings.map_or((400, 5), |s| {
                    (s.gtk_double_click_time(), s.gtk_double_click_distance())
                });
                let now = Instant::now();
                let clicks = match pointer.pressed {
                    Some((when, (px, py), with, 1))
                        if with == button
                            && now.duration_since(when)
                                <= Duration::from_millis(time.max(0) as u64)
                            && (px - at.0).abs() <= f64::from(distance)
                            && (py - at.1).abs() <= f64::from(distance) =>
                    {
                        2
                    }
                    _ => 1,
                };
                pointer.pressed = Some((now, at, button, clicks));
                pointer.held = Some(button);
                BrowserInput::Pointer {
                    action: PointerAction::Down,
                    x,
                    y,
                    button,
                    clicks,
                }
            }
            gdk::EventType::ButtonRelease => {
                let Some(button) = pointer.held.take() else {
                    self.pointer.set(pointer);
                    return glib::Propagation::Proceed;
                };
                let Some((x, y)) = self.in_frame(at, true) else {
                    self.pointer.set(pointer);
                    return glib::Propagation::Proceed;
                };
                let clicks = pointer.pressed.map_or(1, |(.., clicks)| clicks);
                BrowserInput::Pointer {
                    action: PointerAction::Up,
                    x,
                    y,
                    button,
                    clicks,
                }
            }
            _ => {
                let dragging = pointer.held.is_some();
                let Some((x, y)) = self.in_frame(at, dragging) else {
                    self.pointer.set(pointer);
                    return glib::Propagation::Proceed;
                };
                BrowserInput::Pointer {
                    action: PointerAction::Move,
                    x,
                    y,
                    button: pointer.held.unwrap_or(PointerButton::None),
                    clicks: 1,
                }
            }
        };
        self.pointer.set(pointer);
        put(&app, input);
        glib::Propagation::Stop
    }

    fn scroll(&self, unit: gdk::ScrollUnit, dx: f64, dy: f64) -> glib::Propagation {
        let (Some(app), Some((_, width, height))) = (self.app.upgrade(), self.shown.get()) else {
            return glib::Propagation::Proceed;
        };
        let at = self.pointer.get().at;
        let Some((x, y)) = self.in_frame(at, true) else {
            return glib::Propagation::Proceed;
        };
        // A wheel's step is about 100 pixels in a browser; a touchpad's
        // move is in the view's pixels, larger in the picture's.
        let factor = if unit == gdk::ScrollUnit::Wheel {
            100.0
        } else {
            let view = f64::from(self.picture.width()).max(1.0);
            let shown =
                (view / f64::from(width)).min(f64::from(self.picture.height()) / f64::from(height));
            1.0 / shown.max(f64::EPSILON)
        };
        let (dx, dy) = ((dx * factor).round() as i32, (dy * factor).round() as i32);
        if dx != 0 || dy != 0 {
            put(&app, BrowserInput::Wheel { x, y, dx, dy });
        }
        glib::Propagation::Stop
    }

    fn key(&self, key: gdk::Key, modifiers: gdk::ModifierType) -> glib::Propagation {
        let Some(app) = self.app.upgrade() else {
            return glib::Propagation::Proceed;
        };
        if modifiers.contains(gdk::ModifierType::CONTROL_MASK) {
            // Pasting is typing what was copied; other shortcuts stay the
            // app's.
            if key.to_lower() != gdk::Key::v {
                return glib::Propagation::Proceed;
            }
            let (clipboard, weak) = (self.picture.clipboard(), Rc::downgrade(&app));
            glib::spawn_future_local(async move {
                if let Ok(Some(text)) = clipboard.read_text_future().await
                    && let Some(app) = weak.upgrade()
                {
                    put(&app, BrowserInput::Text { text: text.into() });
                }
            });
            return glib::Propagation::Stop;
        }
        match key_name(key) {
            Some(name) => {
                put(&app, BrowserInput::Key { key: name.into() });
                glib::Propagation::Stop
            }
            None => glib::Propagation::Proceed,
        }
    }

    /// Forgets what was shown, for the next time the browser is watched.
    pub fn reset(&self) {
        self.shown.set(None);
        self.held.set(false);
        self.pointer.set(Pointer::default());
        self.picture.set_paintable(gdk::Paintable::NONE);
        self.top.set_visible_child_name("page");
        self.error.set_visible(false);
    }

    /// Draws what the watch holds now. A new picture is drawn, and the hub
    /// told once it is on screen.
    pub fn update(&self, app: &Rc<App>, watch: &Watch, control: bool, connected: bool) {
        let (title, url) = watch
            .frame
            .as_ref()
            .map_or(("", ""), |f| (f.title.as_str(), f.url.as_str()));
        self.title
            .set_text(if title.is_empty() { "Browser" } else { title });
        self.url.set_text(if url.is_empty() { " " } else { url });

        // A blank page has no address worth editing.
        let address = if url == "about:blank" { "" } else { url };
        let was_held = self.held.replace(watch.held);
        let typing = self
            .address
            .state_flags()
            .contains(gtk::StateFlags::FOCUS_WITHIN);
        if watch.held && !was_held {
            self.address.set_text(address);
            self.top.set_visible_child_name("address");
            // Where to go first, unless the page is already somewhere.
            if address.is_empty() {
                self.address.grab_focus();
            } else {
                self.picture.grab_focus();
            }
        } else if watch.held && !typing && self.address.text() != address {
            self.address.set_text(address);
        } else if !watch.held && was_held {
            self.top.set_visible_child_name("page");
            self.pointer.set(Pointer::default());
        }

        self.take.set_visible(control);
        self.take
            .set_label(if watch.held { "Hand back" } else { "Take over" });
        widgets::name(
            &self.take,
            if watch.held {
                "Hand the browser back to the bot"
            } else {
                "Take over the browser"
            },
        );
        self.take.set_sensitive(connected && !watch.asking);

        match &watch.frame {
            Some(frame) => {
                self.stage.set_visible_child_name("picture");
                if self.shown.get().map(|(seq, ..)| seq) != Some(frame.seq) {
                    self.shown.set(Some((frame.seq, frame.width, frame.height)));
                    self.picture.set_paintable(Some(&frame.texture));
                    self.after_paint(app, frame.seq);
                }
            }
            None => {
                self.shown.set(None);
                self.picture.set_paintable(gdk::Paintable::NONE);
                self.stage.set_visible_child_name("note");
                let opening = watch.phase == Phase::Opening;
                self.note_spinner.set_visible(opening);
                self.note_spinner.set_spinning(opening);
                self.note_text.set_text(match (opening, control) {
                    (true, _) => "Opening the browser",
                    (false, true) => {
                        "The browser is closed. It opens when the bot uses it, or when you take it over."
                    }
                    (false, false) => "The browser is closed. It opens when the bot uses it.",
                });
            }
        }
        match &watch.error {
            Some(why) => {
                self.error.set_text(why);
                self.error.set_visible(true);
            }
            None => self.error.set_visible(false),
        }
    }

    /// Tells the hub the picture `seq` was seen once it is painted, so the
    /// next comes only as fast as this screen draws them.
    fn after_paint(&self, app: &Rc<App>, seq: u64) {
        let Some(clock) = self.picture.frame_clock() else {
            seen(app, &self.bot, seq);
            return;
        };
        let handler: Rc<RefCell<Option<glib::SignalHandlerId>>> = Rc::default();
        let (once, weak, bot) = (handler.clone(), Rc::downgrade(app), self.bot.clone());
        let id = clock.connect_after_paint(move |clock| {
            if let Some(id) = once.borrow_mut().take() {
                clock.disconnect(id);
            }
            if let Some(app) = weak.upgrade() {
                seen(&app, &bot, seq);
            }
        });
        *handler.borrow_mut() = Some(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn points_map_to_the_picture_as_it_is_letterboxed() {
        // A 1280 x 720 page in a 640 x 480 view: half size, 60 px bands
        // above and below.
        assert_eq!(
            to_frame((640.0, 480.0), (1280, 720), (320.0, 240.0), false),
            Some((640, 360))
        );
        assert_eq!(
            to_frame((640.0, 480.0), (1280, 720), (0.0, 60.0), false),
            Some((0, 0))
        );
        assert_eq!(
            to_frame((640.0, 480.0), (1280, 720), (10.0, 30.0), false),
            None
        );
        assert_eq!(
            to_frame((640.0, 480.0), (1280, 720), (700.0, 30.0), true),
            Some((1279, 0))
        );
        // Taller than wide: bands at the sides, and drawn larger.
        assert_eq!(
            to_frame((1000.0, 400.0), (400, 200), (300.0, 100.0), false),
            Some((100, 50))
        );
    }

    #[test]
    fn typed_addresses_open_only_on_the_web() {
        assert_eq!(
            address(" shop.example/quote "),
            Some("https://shop.example/quote".into())
        );
        assert_eq!(
            address("http://127.0.0.1:8000/"),
            Some("http://127.0.0.1:8000/".into())
        );
        assert_eq!(address("file:///etc/passwd"), None);
        assert_eq!(address("javascript:alert(1)"), None);
        assert_eq!(address("two words"), None);
        assert_eq!(address(""), None);
    }
}
