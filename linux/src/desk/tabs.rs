//! The tabs over the windows, there once there are two.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::pango;
use gtk::prelude::*;
use mphant_desk::Tab;

use super::icon::{self, Icon};
use super::{Callback, label, set_class};
use crate::l10n::tr;

pub struct TabBar {
    pub root: gtk::Widget,
    viewport: gtk::Viewport,
    tabs: gtk::Box,
    shown: RefCell<Vec<Tab>>,
    items: RefCell<Vec<Item>>,
    on_tab: Callback<dyn Fn(u32)>,
    on_close: Callback<dyn Fn(u32)>,
}

struct Item {
    root: gtk::Box,
    icon: Icon,
    title: gtk::Label,
    slot: gtk::Stack,
}

impl TabBar {
    pub fn new() -> Rc<Self> {
        let tabs = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        tabs.set_accessible_role(gtk::AccessibleRole::TabList);
        let viewport = gtk::Viewport::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
        viewport.set_child(Some(&tabs));
        // More tabs than fit are scrolled to; a bar would be taller than they
        // are.
        let root = gtk::ScrolledWindow::new();
        root.set_policy(gtk::PolicyType::External, gtk::PolicyType::Never);
        root.set_child(Some(&viewport));
        root.add_css_class("desk-tabs");
        root.set_visible(false);
        Rc::new(Self {
            root: root.upcast(),
            viewport,
            tabs,
            shown: RefCell::default(),
            items: RefCell::default(),
            on_tab: RefCell::default(),
            on_close: RefCell::default(),
        })
    }

    /// A tab was clicked: its index.
    pub fn on_tab(&self, action: impl Fn(u32) + 'static) {
        *self.on_tab.borrow_mut() = Some(Box::new(action));
    }

    /// A tab's close button was clicked, or the tab with the middle button.
    pub fn on_close(&self, action: impl Fn(u32) + 'static) {
        *self.on_close.borrow_mut() = Some(Box::new(action));
    }

    pub fn show(self: &Rc<Self>, tabs: &[Tab]) {
        if *self.shown.borrow() == tabs {
            return;
        }
        self.shown.replace(tabs.to_vec());
        self.root.set_visible(tabs.len() > 1);
        // Taken out: GTK may tell of the pointer while tabs come and go.
        let mut items = self.items.take();
        while items.len() > tabs.len()
            && let Some(item) = items.pop()
        {
            self.tabs.remove(&item.root);
        }
        for index in items.len()..tabs.len() {
            let item = self.item(index as u32);
            self.tabs.append(&item.root);
            items.push(item);
        }
        for (item, tab) in items.iter().zip(tabs) {
            item.show(tab);
            if tab.current {
                self.viewport.scroll_to(&item.root, None);
            }
        }
        self.items.replace(items);
    }

    fn item(self: &Rc<Self>, index: u32) -> Item {
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        root.add_css_class("desk-tab");
        root.set_hexpand(false);
        root.set_accessible_role(gtk::AccessibleRole::Tab);
        let middle = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        middle.set_hexpand(true);
        middle.set_halign(gtk::Align::Center);
        let icon = Icon::new("agent-shell", 14);
        middle.append(&icon);
        let title = label(&[], pango::EllipsizeMode::End);
        title.set_max_width_chars(20);
        middle.append(&title);
        root.append(&middle);

        let slot = gtk::Stack::new();
        slot.set_valign(gtk::Align::Center);
        let nothing = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        slot.add_named(&nothing, Some("none"));
        let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        dot.add_css_class("dot");
        dot.set_halign(gtk::Align::Center);
        dot.set_valign(gtk::Align::Center);
        slot.add_named(&dot, Some("dot"));
        let close = icon::button("x", 14, tr("Close tab", "タブを閉じる"));
        close.add_css_class("desk-tab-close");
        close.set_focusable(false);
        slot.add_named(&close, Some("close"));
        root.append(&slot);

        let weak = Rc::downgrade(self);
        close.connect_clicked(move |_| {
            if let Some(bar) = weak.upgrade()
                && let Some(close) = &*bar.on_close.borrow()
            {
                close(index);
            }
        });
        // The close button takes the dot's place under the pointer.
        let pointer = gtk::EventControllerMotion::new();
        let weak = Rc::downgrade(self);
        pointer.connect_contains_pointer_notify(move |_| {
            if let Some(bar) = weak.upgrade()
                && let (Some(item), Some(tab)) = (
                    bar.items.borrow().get(index as usize),
                    bar.shown.borrow().get(index as usize),
                )
            {
                item.show(tab);
            }
        });
        root.add_controller(pointer);
        let click = gtk::GestureClick::new();
        click.set_button(0);
        let weak = Rc::downgrade(self);
        click.connect_pressed(move |gesture, _, _, _| {
            let Some(bar) = weak.upgrade() else {
                return;
            };
            let action = match gesture.current_button() {
                gtk::gdk::BUTTON_PRIMARY => &bar.on_tab,
                gtk::gdk::BUTTON_MIDDLE => &bar.on_close,
                _ => return,
            };
            if let Some(action) = &*action.borrow() {
                action(index);
            }
        });
        root.add_controller(click);
        Item {
            root,
            icon,
            title,
            slot,
        }
    }
}

impl Item {
    fn show(&self, tab: &Tab) {
        self.icon.set_or_hide(tab.icon.as_deref());
        self.title.set_text(&tab.title);
        set_class(&self.root, "current", tab.current);
        let pointed = self
            .root
            .observe_controllers()
            .iter::<gtk::glib::Object>()
            .flatten()
            .filter_map(|controller| controller.downcast::<gtk::EventControllerMotion>().ok())
            .any(|motion| motion.contains_pointer());
        self.slot.set_visible_child_name(if pointed {
            "close"
        } else if tab.waiting {
            "dot"
        } else {
            "none"
        });
        let says = if tab.waiting {
            format!(
                "{}, {}",
                tab.title,
                tr("waits for you", "あなたを待っています")
            )
        } else {
            tab.title.clone()
        };
        self.root
            .update_property(&[gtk::accessible::Property::Label(&says)]);
        self.root
            .update_state(&[gtk::accessible::State::Selected(Some(tab.current))]);
    }
}
