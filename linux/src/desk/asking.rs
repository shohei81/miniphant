//! A question in the middle of the window with numbered answers: what becomes
//! of the working tree of a session that is to end, and what the user is asked
//! or told about their devices.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;
use mphant_desk::{ChoiceKind, Scroll};

use super::asked::{Asked, Over};
use super::connect::{answer, words, wrapped};
use super::icon::{self, Icon};
use super::{Callback, keys, on_ground, set_class};
use crate::l10n::tr;
use crate::widgets;

pub struct AskCard {
    /// Covers the window; hidden while nothing is asked.
    pub root: Over,
    card: Asked,
    /// Its title and its text.
    about: gtk::Box,
    list: gtk::Box,
    /// It can be left without an answer.
    cancels: bool,
    shown: RefCell<Option<mphant_desk::AskCard>>,
    on_answer: Rc<Callback<dyn Fn(Option<u32>)>>,
}

impl AskCard {
    pub fn new(cancels: bool) -> Self {
        let about = widgets::vbox(10);
        let list = widgets::vbox(0);
        let card = Asked::new(&about, &list, [16, 16, 12]);
        card.add_css_class("desk-panel");
        card.add_css_class("floats");
        card.set_accessible_role(gtk::AccessibleRole::AlertDialog);
        let root = Over::new(&card);
        root.set_visible(false);
        let asking = Self {
            root,
            card,
            about,
            list,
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
        widgets::clear(&self.about);
        widgets::clear(&self.list);
        let Some(sheet) = sheet else { return };
        widgets::name(&self.card, &sheet.title);
        let title = widgets::hbox(8);
        let icon = Icon::new(&sheet.icon, icon::LARGE);
        icon.set_valign(gtk::Align::Start);
        title.append(&icon);
        title.append(&wrapped(&sheet.title, &["desk-connect-title"]));
        self.about.append(&title);
        if let Some(text) = &sheet.text {
            self.about.append(&words(text));
        }
        self.card.set_keys(&sheet.scroll_keys);
        let text = sheet.text.as_deref().unwrap_or_default();
        self.card
            .update_property(&[gtk::accessible::Property::Description(text)]);
        let answers = (0..).zip(&sheet.choices);
        let mut answers = answers.map(|(at, choice)| {
            let detail = choice.detail.as_deref().unwrap_or_default();
            (
                Some(at),
                [&format!("{}: {}", at + 1, choice.label), detail].join(" "),
            )
        });
        if (before.as_ref()).is_none_or(|before| before.title != sheet.title) {
            self.card.begin();
            let answers: Vec<String> = answers.map(|(_, answer)| answer).collect();
            let all = [&sheet.title, text, &answers.join("\n")].join("\n");
            widgets::announce(&self.card, &all);
        } else if before.is_some_and(|before| before.chosen != sheet.chosen)
            && let Some((_, answer)) = answers.find(|(at, _)| *at == sheet.chosen)
        {
            widgets::announce(&self.card, &answer);
        }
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
            let chosen = Some(at) == sheet.chosen;
            set_class(&row, "chosen", chosen);
            self.list.append(&row);
            if chosen {
                self.card.keep(row.upcast_ref());
            }
        }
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
        self.card.set_ends(None, Some(button.upcast_ref()));
    }

    pub fn scroll(&self, by: Scroll) {
        self.card.scroll(by);
    }
}
