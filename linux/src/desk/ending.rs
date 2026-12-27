//! The question what becomes of the working tree of a session that is to end.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;
use mphant_desk::{ChoiceKind, EndSheet, SheetAction};

use super::connect::{answer, title, words};
use super::{Callback, keys, on_ground, set_class};
use crate::l10n::tr;
use crate::widgets;

pub struct EndCard {
    /// Covers the window; hidden while nothing is asked.
    pub root: gtk::Box,
    card: gtk::Box,
    shown: RefCell<Option<EndSheet>>,
    on_act: Rc<Callback<dyn Fn(SheetAction)>>,
}

impl EndCard {
    pub fn new() -> Self {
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
        let ending = Self {
            root,
            card,
            shown: RefCell::new(None),
            on_act: Rc::default(),
        };
        let act = ending.act(SheetAction::Close);
        on_ground(&ending.root, ending.card.upcast_ref(), act);
        ending
    }

    /// An answer was clicked, or beside the card.
    pub fn on_act(&self, action: impl Fn(SheetAction) + 'static) {
        *self.on_act.borrow_mut() = Some(Box::new(action));
    }

    fn act(&self, action: SheetAction) -> impl Fn() + 'static {
        let on_act = self.on_act.clone();
        move || {
            // The button goes with it: not while it is still at work.
            let on_act = on_act.clone();
            gtk::glib::idle_add_local_once(move || {
                if let Some(act) = &*on_act.borrow() {
                    act(action);
                }
            });
        }
    }

    pub fn show(&self, sheet: Option<&EndSheet>) {
        if self.shown.borrow().as_ref() == sheet {
            return;
        }
        self.shown.replace(sheet.cloned());
        self.root.set_visible(sheet.is_some());
        widgets::clear(&self.card);
        let Some(sheet) = sheet else { return };
        widgets::name(&self.card, &sheet.title);
        self.card.append(&title(&sheet.icon, &sheet.title, ""));
        if let Some(text) = &sheet.text {
            self.card.append(&words(text));
        }
        let list = widgets::vbox(0);
        list.add_css_class("desk-answers");
        let actions = [SheetAction::Keep, SheetAction::Remove];
        for (at, (choice, action)) in (0..).zip(sheet.choices.iter().zip(actions)) {
            let detail = choice.detail.as_deref().unwrap_or_default();
            let danger = choice.kind == ChoiceKind::Deny;
            let row = answer(at + 1, &choice.label, detail, danger, self.act(action));
            set_class(&row, "chosen", at == sheet.chosen);
            list.append(&row);
        }
        self.card.append(&list);

        let content = widgets::hbox(6);
        content.append(&keys("esc"));
        let cancel = tr("Cancel", "キャンセル");
        content.append(&widgets::label(cancel, &[]));
        let button = gtk::Button::builder().child(&content).build();
        button.add_css_class("desk-connect-button");
        button.set_halign(gtk::Align::End);
        button.set_focusable(false);
        widgets::name(&button, cancel);
        let act = self.act(SheetAction::Close);
        button.connect_clicked(move |_| act());
        self.card.append(&button);
    }
}
