//! A question in the middle of the window with numbered answers: what becomes
//! of the working tree of a session that is to end, and what the user is asked
//! or told about their devices.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;
use mphant_desk::ChoiceKind;

use super::connect::{answer, words};
use super::icon::{self, Icon};
use super::{Callback, keys, on_ground, set_class};
use crate::l10n::tr;
use crate::widgets;

/// How wide the text gets, in characters.
const WIDTH: i32 = 46;
/// More lines than these scroll: the names of many sessions.
const LINES: usize = 10;

pub struct AskCard {
    /// Covers the window; hidden while nothing is asked.
    pub root: gtk::Box,
    card: gtk::Box,
    /// It can be left without an answer.
    cancels: bool,
    shown: RefCell<Option<mphant_desk::AskCard>>,
    on_answer: Rc<Callback<dyn Fn(Option<u32>)>>,
}

impl AskCard {
    pub fn new(cancels: bool) -> Self {
        let root = widgets::vbox(0);
        root.add_css_class("scrim");
        root.set_visible(false);
        let card = widgets::vbox(10);
        for class in ["desk-panel", "floats", "desk-ending"] {
            card.add_css_class(class);
        }
        card.set_accessible_role(gtk::AccessibleRole::AlertDialog);
        card.set_halign(gtk::Align::Center);
        card.set_valign(gtk::Align::Center);
        card.set_vexpand(true);
        root.append(&card);
        let asking = Self {
            root,
            card,
            cancels,
            shown: RefCell::new(None),
            on_answer: Rc::default(),
        };
        if cancels {
            let leave = asking.answers(None);
            on_ground(&asking.root, asking.card.upcast_ref(), leave);
        }
        asking
    }

    /// An answer was clicked, by its place from 0; or none, and the question is
    /// left.
    pub fn on_answer(&self, action: impl Fn(Option<u32>) + 'static) {
        *self.on_answer.borrow_mut() = Some(Box::new(action));
    }

    fn answers(&self, answer: Option<u32>) -> impl Fn() + 'static {
        let on_answer = self.on_answer.clone();
        move || {
            // The button goes with it: not while it is still at work.
            let on_answer = on_answer.clone();
            gtk::glib::idle_add_local_once(move || {
                if let Some(say) = &*on_answer.borrow() {
                    say(answer);
                }
            });
        }
    }

    pub fn show(&self, sheet: Option<&mphant_desk::AskCard>) {
        if self.shown.borrow().as_ref() == sheet {
            return;
        }
        let before = self.shown.replace(sheet.cloned());
        self.root.set_visible(sheet.is_some());
        widgets::clear(&self.card);
        let Some(sheet) = sheet else { return };
        widgets::name(&self.card, &sheet.title);
        let title = widgets::hbox(8);
        let icon = Icon::new(&sheet.icon, icon::LARGE);
        icon.set_valign(gtk::Align::Start);
        title.append(&icon);
        let line = widgets::label(&sheet.title, &["desk-connect-title"]);
        line.set_wrap(true);
        line.set_max_width_chars(WIDTH);
        title.append(&line);
        self.card.append(&title);
        if let Some(text) = &sheet.text {
            let lines = text.lines().count();
            let text = words(text);
            text.set_max_width_chars(WIDTH);
            if lines > LINES {
                let rows = gtk::ScrolledWindow::new();
                rows.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
                rows.set_min_content_height(LINES as i32 * 22);
                rows.set_child(Some(&text));
                self.card.append(&rows);
            } else {
                self.card.append(&text);
            }
        }
        if before.is_none_or(|before| before.title != sheet.title) {
            let text = sheet.text.as_deref().unwrap_or_default();
            widgets::announce(&self.card, &format!("{} {text}", sheet.title));
        }
        let list = widgets::vbox(0);
        list.add_css_class("desk-answers");
        for (at, choice) in (0..).zip(&sheet.choices) {
            let detail = choice.detail.as_deref().unwrap_or_default();
            let danger = choice.kind == ChoiceKind::Deny;
            let row = answer(
                at + 1,
                &choice.label,
                detail,
                danger,
                self.answers(Some(at)),
            );
            set_class(&row, "chosen", Some(at) == sheet.chosen);
            list.append(&row);
        }
        self.card.append(&list);
        if !self.cancels {
            return;
        }

        let content = widgets::hbox(6);
        content.append(&keys("esc"));
        let cancel = tr("Cancel", "キャンセル");
        content.append(&widgets::label(cancel, &[]));
        let button = gtk::Button::builder().child(&content).build();
        button.add_css_class("desk-connect-button");
        button.set_halign(gtk::Align::End);
        button.set_focusable(false);
        widgets::name(&button, cancel);
        let leave = self.answers(None);
        button.connect_clicked(move |_| leave());
        self.card.append(&button);
    }
}
