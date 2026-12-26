//! What may follow the keys typed so far, in columns over the status line.

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{glib, pango};
use mphant_desk::Hint;

use super::icon::{self, Icon};
use super::{label, set_class};

glib::wrapper! {
    pub struct Hints(ObjectSubclass<imp::Hints>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Hints {
    pub fn new() -> Self {
        glib::Object::new()
    }

    /// Hides itself while there are none.
    pub fn show(&self, hints: &[Hint]) {
        if *self.imp().shown.borrow() == hints {
            return;
        }
        self.imp().shown.replace(hints.to_vec());
        while let Some(child) = self.first_child() {
            child.unparent();
        }
        // The names stand under each other in all columns.
        let names = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
        let icons = hints.iter().any(|hint| hint.icon.is_some());
        for hint in hints {
            let item = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            let place = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            let keys = super::keys(&hint.shown);
            keys.set_hexpand(true);
            // Else the slot would take the place left of the text, too.
            place.set_hexpand(false);
            place.append(&keys);
            names.add_widget(&place);
            item.append(&place);
            if icons {
                // One without an icon keeps the slot.
                let icon = Icon::new(hint.icon.as_deref().unwrap_or(""), icon::SMALL);
                item.append(&icon);
            }
            let text = label(&["desk-hint-text"], pango::EllipsizeMode::End);
            // More keys follow.
            text.set_text(&if hint.group {
                format!("{}…", hint.text)
            } else {
                hint.text.clone()
            });
            set_class(&text, "more", hint.group);
            item.append(&text);
            item.set_parent(self);
        }
        self.set_visible(!hints.is_empty());
    }
}

/// How many columns `items` of a width fit into a space, and how many rows
/// they take.
fn columns(items: usize, item: i32, space: i32) -> (usize, usize) {
    let fit = ((space + GAP) / (item + GAP)).max(1) as usize;
    let columns = fit.min(items).max(1);
    let rows = items.div_ceil(columns);
    // Without the columns that stay empty once each is filled to the end.
    (items.div_ceil(rows.max(1)), rows)
}

/// Between two columns.
const GAP: i32 = 24;

mod imp {
    use std::cell::RefCell;

    use super::*;

    #[derive(Default)]
    pub struct Hints {
        pub shown: RefCell<Vec<Hint>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Hints {
        const NAME: &'static str = "MphHints";
        type Type = super::Hints;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("desk-hints");
            class.set_accessible_role(gtk::AccessibleRole::List);
        }
    }

    impl Hints {
        fn items(&self) -> Vec<gtk::Widget> {
            let mut items = Vec::new();
            let mut next = self.obj().first_child();
            while let Some(item) = next {
                next = item.next_sibling();
                items.push(item);
            }
            items
        }

        /// The size every item gets.
        fn item(items: &[gtk::Widget]) -> (i32, i32) {
            let size = |orientation| {
                let sizes = items.iter().map(|item| item.measure(orientation, -1).1);
                sizes.max().unwrap_or(0)
            };
            (
                size(gtk::Orientation::Horizontal),
                size(gtk::Orientation::Vertical),
            )
        }
    }

    impl ObjectImpl for Hints {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().set_visible(false);
            self.obj().set_valign(gtk::Align::End);
        }

        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Hints {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, space: i32) -> (i32, i32, i32, i32) {
            let items = self.items();
            let (width, height) = Self::item(&items);
            if orientation == gtk::Orientation::Horizontal {
                let all = (width + GAP) * items.len() as i32 - GAP;
                return (0, all.max(0), -1, -1);
            }
            let space = if space < 0 { i32::MAX - GAP } else { space };
            let (_, rows) = columns(items.len(), width, space);
            (height * rows as i32, height * rows as i32, -1, -1)
        }

        fn size_allocate(&self, space: i32, _: i32, _: i32) {
            let items = self.items();
            let (width, height) = Self::item(&items);
            let (_, rows) = columns(items.len(), width, space);
            let width = width.min(space);
            for (index, item) in items.iter().enumerate() {
                let (column, row) = ((index / rows) as i32, (index % rows) as i32);
                let place =
                    gtk::Allocation::new(column * (width + GAP), row * height, width, height);
                // What does not fit even in one column is cut.
                item.measure(gtk::Orientation::Horizontal, -1);
                item.size_allocate(&place, -1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hints_fill_as_many_columns_as_fit() {
        assert_eq!(columns(10, 176, 1000), (5, 2));
        // Six would fit, five are filled.
        assert_eq!(columns(9, 142, 1000), (5, 2));
        assert_eq!(columns(3, 176, 1000), (3, 1));
        assert_eq!(columns(3, 176, 100), (1, 3));
        assert_eq!(columns(0, 0, 100), (0, 0));
    }
}
