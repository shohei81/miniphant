//! A page in a window: the web view, or why there is nothing to see.

mod picture;
mod sandbox;
mod way;
pub mod web;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use mphant_desk::{PageShown, PageTrouble};

pub use picture::file as picture_file;
pub use sandbox::has_sandbox;
pub use web::{Event, Web};

use crate::desk::set_class;
use crate::widgets::{self, Pill};

/// What a page is as wide as on a phone.
const PHONE: f64 = 390.0;

/// What is pressed in the place of a page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    /// The mouse went down anywhere in it.
    Press,
    /// The agent is to start its program.
    Start,
    Again,
}

/// The place of a page, which goes with it wherever its window goes. The web view comes
/// with the first load.
pub struct PagePane {
    pub root: gtk::Overlay,
    /// Keeps the web view as narrow as a phone.
    width: adw::Clamp,
    frame: gtk::Box,
    web: RefCell<Option<Rc<Web>>>,
    progress: gtk::ProgressBar,
    trouble: gtk::Box,
    text: gtk::Label,
    start: gtk::Button,
    again: gtk::Button,
    told: RefCell<Option<PageTrouble>>,
    note: RefCell<Option<gtk::Widget>>,
    here: Cell<bool>,
}

impl PagePane {
    pub fn new(act: impl Fn(Act) + 'static) -> Rc<Self> {
        let root = gtk::Overlay::new();
        root.add_css_class("desk-page");
        root.set_overflow(gtk::Overflow::Hidden);
        let frame = widgets::hbox(0);
        frame.add_css_class("desk-page-view");
        let width = adw::Clamp::new();
        width.set_unit(adw::LengthUnit::Px);
        width.set_child(Some(&frame));
        root.set_child(Some(&width));

        let trouble = widgets::vbox(16);
        trouble.add_css_class("desk-page-trouble");
        let text = widgets::label("", &["body"]);
        widgets::wrap(&text);
        text.set_justify(gtk::Justification::Center);
        text.set_xalign(0.5);
        text.set_vexpand(true);
        text.set_valign(gtk::Align::End);
        trouble.append(&text);
        let buttons = widgets::hbox(8);
        buttons.set_halign(gtk::Align::Center);
        buttons.set_valign(gtk::Align::Start);
        buttons.set_vexpand(true);
        let start = widgets::pill("", Pill::Primary);
        let again = widgets::pill("", Pill::Normal);
        for button in [&start, &again] {
            button.set_focusable(false);
            buttons.append(button);
        }
        trouble.append(&buttons);
        trouble.set_visible(false);
        root.add_overlay(&trouble);

        let progress = gtk::ProgressBar::new();
        progress.add_css_class("desk-page-progress");
        progress.set_valign(gtk::Align::Start);
        progress.set_can_target(false);
        progress.set_visible(false);
        root.add_overlay(&progress);

        let act = Rc::new(act);
        let press = gtk::GestureClick::new();
        press.set_button(0);
        press.set_propagation_phase(gtk::PropagationPhase::Capture);
        let acts = act.clone();
        press.connect_pressed(move |_, _, _, _| acts(Act::Press));
        root.add_controller(press);
        let acts = act.clone();
        start.connect_clicked(move |_| acts(Act::Start));
        again.connect_clicked(move |_| act(Act::Again));
        Rc::new(Self {
            root,
            width,
            frame,
            web: RefCell::default(),
            progress,
            trouble,
            text,
            start,
            again,
            told: RefCell::default(),
            note: RefCell::default(),
            here: Cell::new(false),
        })
    }

    /// Its web view, which `make` makes when there is none yet.
    pub fn web_or(&self, make: impl FnOnce() -> Rc<Web>) -> Rc<Web> {
        if let Some(web) = self.web() {
            return web;
        }
        let web = make();
        web.view.set_hexpand(true);
        web.view.set_vexpand(true);
        self.frame.append(&web.view);
        let progress = self.progress.clone();
        let loads = move |view: &webkit6::WebView| {
            use webkit6::prelude::*;
            progress.set_visible(WebViewExt::is_loading(view));
            progress.set_fraction(view.estimated_load_progress().max(0.05));
        };
        {
            use webkit6::prelude::WebViewExt;
            let changed = loads.clone();
            web.view.connect_is_loading_notify(changed);
            web.view.connect_estimated_load_progress_notify(loads);
        }
        self.show_here(&web);
        self.web.replace(Some(web.clone()));
        web
    }

    pub fn web(&self) -> Option<Rc<Web>> {
        self.web.borrow().clone()
    }

    /// Its web view, while there is something of a page to see in it.
    pub fn web_here(&self) -> Option<Rc<Web>> {
        self.web().filter(|_| self.here.get())
    }

    /// What is behind a page that does not answer is out of sight, and out of reach of a
    /// screen reader. It is drawn all the same: WebKit loads nothing for one that is not.
    fn show_here(&self, web: &Web) {
        let here = self.here.get();
        web.view.set_opacity(if here { 1.0 } else { 0.0 });
        web.view.set_can_target(here);
        web.view
            .update_state(&[gtk::accessible::State::Hidden(!here)]);
    }

    /// `zoom`: see [`Web::set_zoom`]. `note` stands over the page.
    pub fn show(&self, page: &PageShown, zoom: f64, note: Option<&gtk::Widget>) {
        let is_other = self.here.replace(page.here) != page.here;
        if let Some(web) = self.web() {
            if is_other {
                self.show_here(&web);
            }
            web.set_zoom(zoom);
            web.set_phone(page.phone);
        }
        let most = if page.phone {
            // With the lines beside it.
            (PHONE * zoom).round() as i32 + 2
        } else {
            i32::MAX
        };
        if self.width.maximum_size() != most {
            self.width.set_maximum_size(most);
            self.width.set_tightening_threshold(most);
            set_class(&self.frame, "phone", page.phone);
        }
        if *self.told.borrow() != page.trouble {
            self.trouble.set_visible(page.trouble.is_some());
            if let Some(trouble) = &page.trouble {
                self.text.set_text(&trouble.text);
                widgets::announce(&self.root, &trouble.text);
                let start = trouble.start.as_deref();
                self.start.set_visible(start.is_some());
                say(&self.start, start.unwrap_or_default(), &trouble.start_key);
                say(&self.again, &trouble.again, &trouble.again_key);
            }
            self.told.replace(page.trouble.clone());
        }
        if self.note.borrow().as_ref() != note {
            if let Some(old) = self.note.replace(note.cloned()) {
                self.root.remove_overlay(&old);
            }
            if let Some(note) = note {
                note.set_halign(gtk::Align::Center);
                note.set_valign(gtk::Align::Start);
                note.set_margin_top(12);
                self.root.add_overlay(note);
            }
        }
    }
}

fn say(button: &gtk::Button, text: &str, key: &str) {
    button.set_label(text);
    let tells = match key {
        "" => text.to_owned(),
        key => format!("{text}  {key}"),
    };
    button.set_tooltip_text(Some(&tells));
}
