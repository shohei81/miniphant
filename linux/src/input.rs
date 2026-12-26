//! What is typed into a terminal: keys as the program wants them, and text
//! through the desktop's input method. VTE has an input method of its own,
//! but it cannot be turned off, nor asked whether it composes; and the desk
//! needs both.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::gdk;
use gtk::prelude::*;

use crate::keys::Press;
use crate::terminal::Terminal;

pub struct Input {
    method: gtk::IMMulticontext,
    /// Where what is typed goes, while the input method is on.
    terminal: RefCell<Option<Rc<Terminal>>>,
    /// The text that is not written yet, and the cursor in it.
    composed: RefCell<String>,
    /// The terminal's font and colours, with what is composed.
    pub preedit: gtk::Label,
    on: Cell<bool>,
    placed: Box<dyn Fn()>,
}

impl Input {
    /// `placed` is called when the text being composed changed, for whoever
    /// puts [`preedit`](Self::preedit) at the cursor.
    pub fn new(placed: impl Fn() + 'static) -> Rc<Self> {
        let preedit = gtk::Label::new(None);
        preedit.add_css_class("preedit");
        preedit.set_can_target(false);
        preedit.set_visible(false);
        let input = Rc::new(Self {
            method: gtk::IMMulticontext::new(),
            terminal: RefCell::new(None),
            composed: RefCell::default(),
            preedit,
            on: Cell::new(false),
            placed: Box::new(placed),
        });
        input.method.set_use_preedit(true);
        let weak = Rc::downgrade(&input);
        input.method.connect_commit(move |_, text| {
            if let Some(input) = weak.upgrade()
                && let Some(terminal) = &*input.terminal.borrow()
            {
                terminal.commit(text);
            }
        });
        let weak = Rc::downgrade(&input);
        input.method.connect_preedit_changed(move |method| {
            if let Some(input) = weak.upgrade() {
                let (text, looks, _) = method.preedit_string();
                input.preedit.set_text(&text);
                input.preedit.set_attributes(Some(&looks));
                input.preedit.set_visible(!text.is_empty());
                input.composed.replace(text.into());
                (input.placed)();
            }
        });
        input
    }

    /// Text goes through the input method to `terminal` from now on; with
    /// none the input method is off, and every key is a key.
    pub fn attend(&self, terminal: Option<&Rc<Terminal>>) {
        let same = match (&*self.terminal.borrow(), terminal) {
            (Some(now), Some(next)) => Rc::ptr_eq(now, next),
            (None, None) => true,
            _ => false,
        };
        if same && self.on.get() == terminal.is_some() {
            return;
        }
        if self.on.replace(false) {
            self.method.reset();
            self.method.focus_out();
        }
        self.terminal.replace(terminal.cloned());
        self.method
            .set_client_widget(terminal.map(|terminal| &terminal.vte));
        if terminal.is_some() {
            self.on.set(true);
            self.method.focus_in();
        }
        self.composed.borrow_mut().clear();
        self.preedit.set_visible(false);
    }

    /// The desktop gave the window's keyboard to VTE, whose own input
    /// method came with it: this one takes over again.
    pub fn refocus(&self) {
        if self.on.get() {
            self.method.focus_in();
        } else {
            self.method.focus_out();
        }
    }

    /// Text is being composed: the keys are the input method's.
    pub fn composing(&self) -> bool {
        !self.composed.borrow().is_empty()
    }

    /// Lets the input method have a key, pressed or released; true when it
    /// took it.
    pub fn filter(&self, event: &gdk::Event) -> bool {
        self.on.get() && self.method.filter_keypress(event)
    }

    /// Where the cursor is, for the list of candidates.
    pub fn set_cursor(&self, area: &gdk::Rectangle) {
        self.method.set_cursor_location(area);
    }
}

impl Terminal {
    /// Types a key. In an agent's Normal mode the input method is off, and
    /// what counts is the key's Latin character.
    pub fn type_key(&self, press: &Press, input: &Input) {
        if input.filter(&press.event) {
            return;
        }
        if let Some(name) = press.name(!input.on.get()) {
            self.press(&name);
        }
    }

    /// Types text the input method made. A single character is a key as
    /// far as the program is concerned.
    fn commit(&self, text: &str) {
        let mut characters = text.chars();
        match (characters.next(), characters.next()) {
            (Some(' '), None) => self.press("space"),
            (Some(_), None) => self.press(text),
            _ => self.write(text.as_bytes().to_vec()),
        }
    }
}
