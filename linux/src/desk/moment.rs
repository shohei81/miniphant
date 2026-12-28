//! The keys that count now, at the right end of the status line, and what
//! stands left of them: they share the room there is.

use std::cell::{Cell, RefCell};

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{glib, pango};
use mphant_desk::MomentKey;

use super::{Callback, label, set_class};
use crate::panes;

/// Between two keys, and before the first.
const GAP: i32 = 14;

glib::wrapper! {
    pub struct Moment(ObjectSubclass<imp::Moment>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Moment {
    /// `beside` gets the room the keys leave.
    pub fn new(beside: &impl IsA<gtk::Widget>) -> Self {
        let moment: Self = glib::Object::new();
        beside.set_parent(&moment);
        let _ = moment.imp().beside.set(beside.clone().upcast());
        moment
    }

    /// A key was clicked: the command it runs.
    pub fn on_run(&self, action: impl Fn(&str) + 'static) {
        *self.imp().on_run.borrow_mut() = Some(Box::new(action));
    }

    /// Runs a command that something else in the status line stands for.
    pub fn run(&self, command: &str) {
        if let Some(run) = &*self.imp().on_run.borrow() {
            run(command);
        }
    }

    /// `first`: what stands beside the keys keeps its whole length before any
    /// key but the way back has a place.
    pub fn show(&self, keys: &[MomentKey], first: bool) {
        let imp = self.imp();
        if imp.first.replace(first) != first {
            self.queue_allocate();
        }
        if imp.shown.borrow().iter().eq(keys) {
            return;
        }
        for gone in imp.keys.take() {
            gone.unparent();
        }
        let items = keys.iter().map(|key| {
            let item = self.key(key);
            item.set_parent(self);
            item
        });
        imp.keys.replace(items.collect());
        imp.shown.replace(keys.to_vec());
        self.queue_resize();
    }

    /// One of them, as the status line draws it anywhere.
    pub fn key(&self, key: &MomentKey) -> gtk::Widget {
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        if !key.shown.is_empty() {
            content.append(&super::keys(&key.shown));
        }
        let text = label(&[], pango::EllipsizeMode::None);
        text.set_text(&key.text);
        content.append(&text);
        let button = gtk::Button::builder()
            .child(&content)
            .focusable(false)
            .valign(gtk::Align::Center)
            .css_classes(["desk-moment"])
            .build();
        let says = if key.shown.is_empty() {
            key.text.clone()
        } else {
            format!("{}, {}", key.text, super::spoken(&key.shown))
        };
        crate::widgets::name(&button, &says);
        // Some only a key can do.
        set_class(&button, "says", key.command.is_empty());
        button.set_can_target(!key.command.is_empty());
        let (weak, command) = (self.downgrade(), key.command.clone());
        button.connect_clicked(move |_| {
            // The button may go with it: not while it is still at work.
            let (weak, command) = (weak.clone(), command.clone());
            glib::idle_add_local_once(move || {
                if let Some(moment) = weak.upgrade()
                    && let Some(run) = &*moment.imp().on_run.borrow()
                {
                    run(&command);
                }
            });
        });
        button.upcast()
    }
}

glib::wrapper! {
    /// What a line says, the most important first: what comes last goes first
    /// where there is no room for all.
    pub struct Saying(ObjectSubclass<saying::Saying>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Saying {
    /// With `gap` between two of them. One that would have less than `few` is
    /// left out, since a letter or two of it say nothing.
    pub fn new(parts: &[&gtk::Widget], gap: i32, few: i32) -> Self {
        let saying: Self = glib::Object::new();
        saying.imp().sizes.set((gap, few));
        for part in parts {
            part.set_parent(&saying);
        }
        saying
    }
}

/// How wide each part gets, from what it needs at least and what it would like:
/// none for those without room. The first is always there.
fn shares(parts: &[(i32, i32)], width: i32, (gap, few): (i32, i32)) -> Vec<Option<i32>> {
    let mut room = width;
    let mut goes_on = true;
    (0..)
        .zip(parts)
        .map(|(at, (least, natural))| {
            let gap = if at == 0 { 0 } else { gap };
            goes_on &= at == 0 || natural.min(&few).max(least) + gap <= room;
            let wide = goes_on.then(|| (*natural).min(room - gap).max(*least));
            room -= wide.map_or(0, |wide| wide + gap);
            wide
        })
        .collect()
}

mod saying {
    use super::*;

    #[derive(Default)]
    pub struct Saying {
        /// The gap, and how little of a part is too little.
        pub sizes: Cell<(i32, i32)>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Saying {
        const NAME: &'static str = "MphSaying";
        type Type = super::Saying;
        type ParentType = gtk::Widget;
    }

    impl Saying {
        fn parts(&self) -> Vec<gtk::Widget> {
            let all = std::iter::successors(self.obj().first_child(), gtk::Widget::next_sibling);
            all.filter(|part| part.is_visible()).collect()
        }
    }

    impl ObjectImpl for Saying {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Saying {
        fn measure(&self, orientation: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            let sizes = self.parts().into_iter();
            let sizes: Vec<_> = sizes.map(|part| part.measure(orientation, -1)).collect();
            if orientation == gtk::Orientation::Vertical {
                let tall = sizes.iter().map(|size| size.1).max().unwrap_or(0);
                return (tall, tall, -1, -1);
            }
            let gap = self.sizes.get().0;
            let least = sizes.first().map_or(0, |size| size.0);
            let all: i32 = sizes.iter().map(|size| size.1 + gap).sum();
            (least, (all - gap).max(least), -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _: i32) {
            let parts = self.parts();
            let sizes = parts.iter();
            let sizes = sizes.map(|part| part.measure(gtk::Orientation::Horizontal, -1));
            let sizes: Vec<(i32, i32)> = sizes.map(|size| (size.0, size.1)).collect();
            let mut x = 0;
            let gap = self.sizes.get().0;
            for (part, share) in parts.iter().zip(shares(&sizes, width, self.sizes.get())) {
                part.set_child_visible(share.is_some());
                if let Some(wide) = share {
                    panes::put(part, x, 0, wide, height);
                    x += wide + gap;
                }
            }
        }
    }
}

/// Which keys of these widths have a place beside something that would like to
/// be `beside` wide and is never less than `least`: from the first on, and
/// those that lead back in any case.
fn fitting(keys: &[(i32, bool)], width: i32, beside: i32, least: i32) -> Vec<bool> {
    let back: i32 = keys.iter().filter(|key| key.1).map(|key| key.0 + GAP).sum();
    let mut room = width - back - beside.min(width - back).max(least);
    let mut goes_on = true;
    keys.iter()
        .map(|(wide, is_back)| {
            if *is_back {
                return true;
            }
            goes_on &= wide + GAP <= room;
            if goes_on {
                room -= wide + GAP;
            }
            goes_on
        })
        .collect()
}

mod imp {
    use std::cell::OnceCell;

    use super::*;

    #[derive(Default)]
    pub struct Moment {
        pub beside: OnceCell<gtk::Widget>,
        pub keys: RefCell<Vec<gtk::Widget>>,
        pub shown: RefCell<Vec<MomentKey>>,
        pub first: Cell<bool>,
        pub on_run: Callback<dyn Fn(&str)>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Moment {
        const NAME: &'static str = "MphMoment";
        type Type = super::Moment;
        type ParentType = gtk::Widget;
    }

    fn wide(widget: &gtk::Widget) -> i32 {
        widget.measure(gtk::Orientation::Horizontal, -1).1
    }

    impl ObjectImpl for Moment {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Moment {
        fn measure(&self, orientation: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            let beside = self
                .beside
                .get()
                .map(|beside| beside.measure(orientation, -1));
            let (least, natural, ..) = beside.unwrap_or_default();
            let keys = self.keys.borrow();
            if orientation == gtk::Orientation::Vertical {
                let tall = keys.iter().map(|key| key.measure(orientation, -1).1);
                let tall = tall.max().unwrap_or(0).max(natural);
                return (tall, tall, -1, -1);
            }
            let shown = self.shown.borrow();
            let back = keys.iter().zip(&*shown).filter(|(_, key)| key.back);
            let back: i32 = back.map(|(key, _)| wide(key) + GAP).sum();
            let all: i32 = keys.iter().map(|key| wide(key) + GAP).sum();
            (least + back, natural + all, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _: i32) {
            let Some(beside) = self.beside.get() else {
                return;
            };
            let (least, natural, ..) = beside.measure(gtk::Orientation::Horizontal, -1);
            let keys = self.keys.borrow();
            let shown = self.shown.borrow();
            let widths: Vec<(i32, bool)> = keys
                .iter()
                .zip(&*shown)
                .map(|(key, moment)| (wide(key), moment.back))
                .collect();
            // A long name leaves half of the line to the keys.
            let wanted = if self.first.get() {
                natural
            } else {
                natural.min(width / 2)
            };
            let fits = fitting(&widths, width, wanted, least);
            let mut x = width;
            for ((key, (wide, _)), fits) in keys.iter().zip(&widths).zip(&fits).rev() {
                key.set_child_visible(*fits);
                if *fits {
                    x -= wide;
                    panes::put(key, x, 0, *wide, height);
                    x -= GAP;
                }
            }
            panes::put(beside, 0, 0, x.max(least), height);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_has_its_room_before_what_comes_after_it() {
        let parts = [(40, 90), (40, 80), (50, 50)];
        let shares = |width| shares(&parts, width, (14, 72));
        assert_eq!(shares(300), [Some(90), Some(80), Some(50)]);
        assert_eq!(shares(200), [Some(90), Some(80), None]);
        // A branch of three letters is none.
        assert_eq!(shares(160), [Some(90), None, None]);
        assert_eq!(shares(60), [Some(60), None, None]);
        assert_eq!(shares(20), [Some(40), None, None]);
    }

    #[test]
    fn keys_leave_from_the_end_and_the_way_back_stays() {
        let keys = [(40, true), (50, false), (60, false), (20, false)];
        assert_eq!(fitting(&keys, 400, 100, 20), [true; 4]);
        // The last one would fit, but the one before it does not.
        assert_eq!(fitting(&keys, 230, 100, 20), [true, true, false, false]);
        assert_eq!(fitting(&keys, 120, 100, 20), [true, false, false, false]);
        assert_eq!(fitting(&keys, 30, 100, 20), [true, false, false, false]);
    }
}
