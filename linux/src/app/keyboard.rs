//! Every key press comes here first, before the widget with the keyboard:
//! the desk says whether it is the app's.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, glib};
use mphant_desk::config::Keyboard;
use mphant_desk::{Click, Code, Key, Mode, Rect, SettingValue, Shown, WindowId};

use super::App;
use crate::input::Input;
use crate::keys::Press;
use crate::terminal::Terminal;

/// The buttons of a mouse beside its wheel's.
const BACK: u32 = 8;
const FORWARD: u32 = 9;

/// The last key presses, by the numbers the desk knows them by: it may hand
/// some back for the terminal.
#[derive(Default)]
pub(super) struct Held {
    last: u64,
    presses: VecDeque<(u64, Press)>,
}

impl Held {
    /// The desk holds a few keys for a moment, never this many.
    const MOST: usize = 64;

    fn put(&mut self, press: Press) -> u64 {
        self.last += 1;
        if self.presses.len() == Self::MOST {
            self.presses.pop_front();
        }
        self.presses.push_back((self.last, press));
        self.last
    }

    fn take(&mut self, number: u64) -> Option<Press> {
        let at = self.presses.iter().position(|(n, _)| *n == number)?;
        Some(self.presses.remove(at)?.1)
    }
}

/// Key presses that are taken again, one after the other.
#[derive(Default)]
pub(super) struct Retyping {
    on: bool,
    waiting: VecDeque<gdk::Event>,
    /// The one that is taken now.
    now: Option<gdk::Event>,
}

impl Retyping {
    /// Whether `event` has to wait for those typed before it.
    fn holds(&mut self, event: &gdk::Event) -> bool {
        let now = self.now.as_ref().map(gdk::Event::as_ptr);
        let waits = self.on && now != Some(event.as_ptr());
        if waits {
            self.waiting.push_back(event.clone());
        }
        waits
    }
}

impl App {
    pub(super) fn listen_to_keys(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let input = Input::new(move || {
            if let Some(app) = weak.upgrade() {
                app.place_preedit();
            }
        });
        let _ = self.input.set(input);
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |keys, _, _, _| {
            match (weak.upgrade(), keys.current_event()) {
                (Some(app), Some(event)) => app.key_pressed(event),
                _ => glib::Propagation::Proceed,
            }
        });
        let weak = Rc::downgrade(self);
        keys.connect_key_released(move |keys, _, _, _| {
            // Some input methods act on it, such as one that a key alone
            // switches on.
            if let (Some(app), Some(event)) = (weak.upgrade(), keys.current_event())
                && let Some(input) = app.input.get()
            {
                input.filter(&event);
            }
        });
        self.window.add_controller(keys);
        let mouse = gtk::EventControllerLegacy::new();
        mouse.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        // The last press and release of another button.
        let last: RefCell<[Option<gdk::Event>; 2]> = RefCell::default();
        // There was none yet when one was needed.
        let (lost, first) = (Cell::new(false), RefCell::new(None));
        mouse.connect_event(move |_, event| {
            use glib::Propagation::{Proceed, Stop};
            let Some(button) = event.downcast_ref::<gdk::ButtonEvent>() else {
                return Proceed;
            };
            let is_release = event.event_type() == gdk::EventType::ButtonRelease;
            let command = match button.button() {
                BACK => "jump.back",
                FORWARD => "jump.forward",
                // The first of all: it ends that, and is done once more.
                _ if lost.get() => {
                    if let Some(press) = first.replace(Some(event.clone()))
                        && is_release
                    {
                        lost.set(false);
                        put_again([&press, event]);
                    }
                    return Stop;
                }
                _ => {
                    let kept = &mut last.borrow_mut()[usize::from(is_release)];
                    let before = kept.replace(event.clone());
                    let again = before.is_some_and(|before| before.as_ptr() == event.as_ptr());
                    return if again { Stop } else { Proceed };
                }
            };
            if !is_release {
                return Stop;
            }
            // GTK takes no notice when these two are let go: all that the pointer
            // does goes on to what they were pressed on, and the next click and
            // the wheel are lost. A click of another button, which comes no
            // further than here, ends that.
            match &*last.borrow() {
                [Some(press), Some(release)] => put_again([press, release]),
                _ => lost.set(true),
            }
            if let Some((x, y)) = event.position() {
                let weak = weak.clone();
                // What is under the pointer may go with it: not while GTK is
                // still at it.
                glib::idle_add_local_once(move || {
                    if let Some(app) = weak.upgrade()
                        && !app.is_covered()
                    {
                        let (left, top) = app.window.surface_transform();
                        app.jump(command, x - left, y - top);
                    }
                });
            }
            Stop
        });
        self.window.add_controller(mouse);
    }

    /// Back or forward in the window under the pointer.
    fn jump(self: &Rc<Self>, command: &str, x: f64, y: f64) {
        let place = gtk::graphene::Point::new(x as f32, y as f32);
        let place = self.window.compute_point(&self.ui().area, &place);
        let under = self.shown.borrow().as_ref().and_then(|shown| {
            let (x, y) = place.map(|at| (f64::from(at.x()), f64::from(at.y())))?;
            let holds = |frame: Rect| {
                (frame.x..frame.x + frame.width).contains(&x)
                    && (frame.y..frame.y + frame.height).contains(&y)
            };
            let mut windows = shown.windows.iter();
            let window = windows
                .find(|w| holds(w.frame) || w.head.as_ref().is_some_and(|h| holds(h.frame)))?;
            (!window.focused).then_some((window.id, window.part))
        });
        if let Some((window, part)) = under {
            self.click(Click::Window { window, part });
        }
        self.run(command);
    }

    fn has_standard_keys(&self) -> bool {
        self.desk.borrow().options().keyboard == Keyboard::Standard
    }

    /// The pointer selected something in the conversation that has the keyboard.
    fn selects_in_conversation(&self) -> bool {
        let shown = self.shown.borrow();
        let mut windows = shown.iter().flat_map(|shown| &shown.windows);
        windows.any(|window| window.focused && window.selects)
    }

    /// A letter is no key of the app's own pages with the standard keyboard.
    fn is_text(&self, key: Key) -> bool {
        let is_letter = matches!(key.code, Code::Char(c) if c != ' ');
        is_letter && !(key.ctrl || key.alt || key.cmd) && self.has_standard_keys()
    }

    fn key_pressed(self: &Rc<Self>, event: gdk::Event) -> glib::Propagation {
        use glib::Propagation::{Proceed, Stop};
        if self.is_passed(&event) {
            return Proceed;
        }
        if self.retyping.borrow_mut().holds(&event) {
            return Stop;
        }
        let awaited = self.awaited.borrow().clone();
        if let Some(setting) = awaited {
            let Some(key) = Press::new(event).and_then(|press| press.key) else {
                return Stop;
            };
            self.awaited.take();
            if key != Code::Esc.into() {
                let value = SettingValue::Text(key.to_string());
                self.change(|desk| desk.set_setting(&setting, value));
            }
            self.changed();
            return Stop;
        }
        // A sheet and a menu have the keyboard to themselves.
        if self.window.visible_dialog().is_some() || self.in_menu() {
            return Proceed;
        }
        let ui = self.ui();
        let input = self.input.get().expect("built");
        let setup = self.setup.borrow().clone();
        if let Some(setup) = setup {
            if input.composing() {
                input.filter(&event);
            } else if let Some(press) = Press::new(event)
                && !self.setup_key(&setup, press.key)
                && !of_the_window(setup.terminal(), &press)
            {
                setup.terminal().type_key(&press, input);
            }
            return Stop;
        }
        let asked = {
            let shown = self.shown.borrow();
            let is_asked = |shown: &Shown| shown.request.is_some() || shown.asks.is_some();
            shown.as_ref().is_some_and(is_asked)
        };
        let settings = ui.settings.borrow().clone();
        if let Some(settings) = settings {
            let press = Press::new(event);
            let Some(key) = press.and_then(|press| press.key) else {
                return Proceed;
            };
            let answered = asked.then(|| self.desk.borrow_mut().card_key(key));
            match answered.flatten() {
                Some(response) => self.respond(response),
                None if self.is_text(key) => {}
                None => settings.key(self, key),
            }
            return Stop;
        }
        // While an input method composes, its keys are its own, also those it
        // does nothing with.
        if input.composing() {
            input.filter(&event);
            return Stop;
        }
        let (writing, inserts) = {
            let shown = self.shown.borrow();
            let writing = shown.as_ref().and_then(|shown| self.composer(shown));
            let inserts = shown.as_ref().is_some_and(|s| s.mode == Mode::Insert);
            (writing, inserts)
        };
        if ui.picker.composing()
            || ui.status.composing()
            || writing.as_ref().is_some_and(|talk| talk.composing())
        {
            return Proceed;
        }
        let Some(press) = Press::new(event) else {
            return Proceed;
        };
        // The first start has a few keys of its own while no command is typed.
        let is_free = {
            let shown = self.shown.borrow();
            shown.as_ref().is_some_and(|shown| {
                shown.mode == Mode::Normal
                    && shown.status.pending.is_empty()
                    && !shown.sidebar.focused
                    && shown.sheet.is_none()
                    && shown.request.is_none()
                    && shown.asks.is_none()
            })
        };
        if ui.welcome.root.is_visible()
            && is_free
            && let Some(key) = press.key
            && !self.is_text(key)
            && ui.welcome.key(self, key)
        {
            return Stop;
        }
        // Switches an input method on and off, which the field knows.
        if writing.is_some() && inserts && press.key.is_some_and(|key| key == Key::ctrl(' ')) {
            return Proceed;
        }
        // As in a terminal: Vim's keyboard has a meaning for Ctrl+C.
        if press
            .key
            .is_some_and(|key| copies(key) && key.code == Code::Char('C'))
        {
            let page = self
                .shown
                .borrow()
                .as_ref()
                .and_then(|s| self.page_with_keys(s));
            if let Some((page, _)) = page {
                page.copy();
                return Stop;
            }
            if self.selects_in_conversation() {
                self.run("read.copy");
                return Stop;
            }
        }
        // With the standard keyboard, Ctrl+C copies what is selected.
        if let Some(talk) = writing.filter(|_| inserts)
            && press.key.is_some_and(copies)
            && self.has_standard_keys()
            && talk.copy()
        {
            return Stop;
        }
        if let Some(key) = press.key {
            let number = self.held.borrow_mut().put(press.clone());
            let response = self.desk.borrow_mut().key(key, number);
            let consumed = response.consumed;
            if !consumed {
                self.held.borrow_mut().take(number);
            }
            self.respond(response);
            if consumed {
                return Stop;
            }
        }
        let (terminal, composer, page, mode) = {
            let shown = self.shown.borrow();
            let Some(shown) = shown.as_ref() else {
                return Proceed;
            };
            (
                self.typing_into(shown),
                self.composer(shown),
                self.page_with_keys(shown),
                shown.mode,
            )
        };
        // A command's name is letters as in Normal mode, whatever is typed.
        if mode == Mode::Pick
            && let Some(Key {
                code: Code::Char(letter),
                ctrl: false,
                alt: false,
                cmd: false,
                ..
            }) = press.key
            && ui.picker.type_name(letter)
        {
            return Stop;
        }
        // The native field has it.
        if matches!(mode, Mode::Pick | Mode::Prompt) {
            return Proceed;
        }
        if let Some(talk) = composer {
            if mode == Mode::Insert {
                return Proceed;
            }
            // The clipboard's keys work in every mode.
            if press.key.is_some_and(pastes) {
                talk.paste();
            }
            return Stop;
        }
        if let Some((page, is_typed)) = page {
            if is_typed {
                page.is_used();
                return Proceed;
            }
            return Stop;
        }
        if let Some(terminal) = terminal
            && !of_the_window(&terminal, &press)
        {
            terminal.type_key(&press, input);
        }
        Stop
    }

    /// Hands keys the desk held to a window's terminal or its page.
    pub(super) fn pass(&self, window: WindowId, events: &[u64]) {
        if self.has_page(window) {
            let mut held = self.held.borrow_mut();
            let presses = events.iter().filter_map(|number| held.take(*number));
            let events: Vec<gdk::Event> = presses.map(|press| press.event).collect();
            drop(held);
            return self.pass_to_page(events);
        }
        let Some(pane) = self.session_pane(window) else {
            return;
        };
        let terminal = pane.terminal();
        let input = self.input.get().expect("built");
        for number in events {
            let press = self.held.borrow_mut().take(*number);
            if let Some(press) = press {
                terminal.type_key(&press, input);
            }
        }
    }

    /// Takes keys the desk held as if they were pressed now.
    pub(super) fn retype(self: &Rc<Self>, events: &[u64]) {
        let mut retyping = self.retyping.borrow_mut();
        for number in events {
            let press = self.held.borrow_mut().take(*number);
            retyping.waiting.extend(press.map(|press| press.event));
        }
        if !retyping.on && !retyping.waiting.is_empty() {
            retyping.on = true;
            self.retype_soon();
        }
    }

    /// The next one, once the one before it and the text it wrote are dealt
    /// with: both come before an idle of this priority.
    fn retype_soon(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        glib::idle_add_local_full(glib::Priority::HIGH_IDLE, move || {
            if let Some(app) = weak.upgrade() {
                app.retype_next();
            }
            glib::ControlFlow::Break
        });
    }

    fn retype_next(self: &Rc<Self>) {
        let event = {
            let mut retyping = self.retyping.borrow_mut();
            let event = retyping.waiting.pop_front();
            retyping.on = event.is_some();
            retyping.now.clone_from(&event);
            event
        };
        let Some(event) = event else { return };
        // The keyboard goes to what is on show now.
        self.show();
        // Nothing else has a key go the whole way again, through the input
        // method and the field's own keys.
        #[allow(deprecated)]
        if let Some(display) = event.display() {
            display.put_event(&event);
        }
        self.retype_soon();
    }

    pub(super) fn drop_keys(&self, events: &[u64]) {
        let mut held = self.held.borrow_mut();
        for number in events {
            held.take(*number);
        }
    }
}

/// Has events go the whole way again.
fn put_again(events: [&gdk::Event; 2]) {
    for event in events {
        #[allow(deprecated)]
        if let Some(display) = event.display() {
            display.put_event(event);
        }
    }
}

/// Ctrl+V, Ctrl+Shift+V: the system's paste.
fn pastes(key: Key) -> bool {
    key.ctrl && !key.alt && !key.cmd && matches!(key.code, Code::Char('v' | 'V'))
}

/// Ctrl+C, Ctrl+Shift+C: the system's copy.
fn copies(key: Key) -> bool {
    key.ctrl && !key.alt && !key.cmd && matches!(key.code, Code::Char('c' | 'C'))
}

/// The keys every terminal on Linux keeps for itself: the clipboard's, and
/// the scrollback's. True when this was one.
fn of_the_window(terminal: &Rc<Terminal>, press: &Press) -> bool {
    let Some(key) = press.key else { return false };
    if key.alt || key.cmd {
        return false;
    }
    match (key.code, key.ctrl, key.shift) {
        (Code::Char('V'), true, _) => terminal.paste(),
        (Code::Char('C'), true, _) => {
            terminal.copy();
        }
        // A program with the whole screen has no scrollback.
        (Code::PageUp, false, true) => terminal.scroll(-1.0),
        (Code::PageDown, false, true) => terminal.scroll(1.0),
        _ => return false,
    }
    true
}
