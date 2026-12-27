//! Every key press comes here first, before the widget with the keyboard:
//! the desk says whether it is the app's.

use std::collections::VecDeque;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, glib};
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
        let mouse = gtk::GestureClick::new();
        mouse.set_button(0);
        mouse.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        mouse.connect_pressed(move |gesture, _, x, y| {
            let command = match gesture.current_button() {
                BACK => "jump.back",
                FORWARD => "jump.forward",
                _ => return,
            };
            gesture.set_state(gtk::EventSequenceState::Claimed);
            if let Some(app) = weak.upgrade()
                && !app.is_covered()
            {
                app.jump(command, x, y);
            }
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

    fn key_pressed(self: &Rc<Self>, event: gdk::Event) -> glib::Propagation {
        use glib::Propagation::{Proceed, Stop};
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
            && ui.welcome.key(self, key)
        {
            return Stop;
        }
        // Switches an input method on and off, which the field knows.
        if writing.is_some() && inserts && press.key.is_some_and(|key| key == Key::ctrl(' ')) {
            return Proceed;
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
        let (terminal, composer, mode) = {
            let shown = self.shown.borrow();
            let Some(shown) = shown.as_ref() else {
                return Proceed;
            };
            (self.typing_into(shown), self.composer(shown), shown.mode)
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
        if let Some(terminal) = terminal
            && !of_the_window(&terminal, &press)
        {
            terminal.type_key(&press, input);
        }
        Stop
    }

    /// Hands keys the desk held to a window's terminal.
    pub(super) fn pass(&self, window: WindowId, events: &[u64]) {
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

/// Ctrl+V, Ctrl+Shift+V: the system's paste.
fn pastes(key: Key) -> bool {
    key.ctrl && !key.alt && !key.cmd && matches!(key.code, Code::Char('v' | 'V'))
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
