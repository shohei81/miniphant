//! What a session runs, under the composer's text: the agent, its model and
//! its effort, each a button that lists its others.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::subclass::prelude::*;
use gtk::{glib, pango, prelude::*};
use mphant_desk::{StripItem, StripPart};

use super::icon::Icon;
use super::{Callback, label};
use crate::l10n::tr;
use crate::{panes, widgets};

/// Between two of them.
const GAP: i32 = 2;

pub struct Runs {
    pub root: Line,
    shown: RefCell<Vec<StripItem>>,
    on_run: Rc<Callback<dyn Fn(StripPart)>>,
}

impl Runs {
    pub fn new() -> Self {
        let root: Line = glib::Object::new();
        root.add_css_class("desk-runs");
        root.set_visible(false);
        Self {
            root,
            shown: RefCell::default(),
            on_run: Rc::default(),
        }
    }

    pub fn on_run(&self, action: impl Fn(StripPart) + 'static) {
        *self.on_run.borrow_mut() = Some(Box::new(action));
    }

    pub fn show(&self, items: &[StripItem]) {
        if *self.shown.borrow() == items {
            return;
        }
        self.shown.replace(items.to_vec());
        while let Some(child) = self.root.first_child() {
            child.unparent();
        }
        for item in items {
            self.button(item).set_parent(&self.root);
        }
        let mut order: Vec<usize> = (0..items.len()).collect();
        order.sort_by_key(|at| match items[*at].part {
            StripPart::Model => 0,
            StripPart::Agent => 1,
            StripPart::Effort | StripPart::Machine => 2,
        });
        self.root.imp().order.replace(order);
        self.root.set_visible(!items.is_empty());
    }

    fn button(&self, item: &StripItem) -> gtk::Button {
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        if let Some(icon) = &item.icon {
            content.append(&Icon::new(icon, 14));
        }
        let text = label(&[], pango::EllipsizeMode::End);
        text.set_text(&item.text);
        content.append(&text);
        content.append(&Icon::new("chevron-down", 12));
        let button = gtk::Button::builder()
            .child(&content)
            .focusable(false)
            .valign(gtk::Align::Center)
            .css_classes(["desk-run"])
            .build();
        let does = match item.part {
            StripPart::Agent => tr("Change agent", "エージェントを変える"),
            StripPart::Model => tr("Change model", "モデルを変える"),
            StripPart::Effort => tr("Change effort", "エフォートを変える"),
            StripPart::Machine => tr("Change machine", "マシンを変える"),
        };
        widgets::name(&button, &format!("{does}: {}", item.text));
        button.set_tooltip_text(Some(&match item.key.as_str() {
            "" => does.to_owned(),
            key => format!("{does}  {key}"),
        }));
        let (part, on_run) = (item.part, self.on_run.clone());
        button.connect_clicked(move |_| {
            // The button may go with it: not while it is still at work.
            let on_run = on_run.clone();
            glib::idle_add_local_once(move || {
                if let Some(run) = &*on_run.borrow() {
                    run(part);
                }
            });
        });
        button
    }
}

/// The widths of what needs at least and at best `sizes`, in a room of
/// `width`: those that are first in `order` give way first.
fn cut(sizes: &[(i32, i32)], order: &[usize], width: i32) -> Vec<i32> {
    let mut widths: Vec<i32> = sizes.iter().map(|(_, best)| *best).collect();
    let mut over = widths.iter().sum::<i32>() - width;
    for at in order {
        let less = over.clamp(0, sizes[*at].1 - sizes[*at].0);
        widths[*at] -= less;
        over -= less;
    }
    widths
}

glib::wrapper! {
    /// The buttons beside each other. Where there is little room the model is
    /// cut before the others are.
    pub struct Line(ObjectSubclass<line::Line>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

mod line {
    use super::*;

    #[derive(Default)]
    pub struct Line {
        /// The children by their places, the one that gives way first first.
        pub order: RefCell<Vec<usize>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Line {
        const NAME: &'static str = "MphRuns";
        type Type = super::Line;
        type ParentType = gtk::Widget;
    }

    impl Line {
        fn children(&self) -> impl Iterator<Item = gtk::Widget> {
            std::iter::successors(self.obj().first_child(), gtk::Widget::next_sibling)
        }
    }

    impl ObjectImpl for Line {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Line {
        fn measure(&self, orientation: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            let sizes = self.children().map(|child| {
                let (least, best, ..) = child.measure(orientation, -1);
                (least, best)
            });
            let (least, best) = if orientation == gtk::Orientation::Horizontal {
                let whole = sizes.reduce(|a, b| (a.0 + GAP + b.0, a.1 + GAP + b.1));
                whole.unwrap_or_default()
            } else {
                sizes.fold((0, 0), |a, b| (a.0.max(b.0), a.1.max(b.1)))
            };
            (least, best, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _: i32) {
            let children: Vec<gtk::Widget> = self.children().collect();
            let sizes: Vec<(i32, i32)> = children
                .iter()
                .map(|child| {
                    let (least, best, ..) = child.measure(gtk::Orientation::Horizontal, -1);
                    (least, best)
                })
                .collect();
            let gaps = GAP * (children.len() as i32 - 1).max(0);
            let widths = cut(&sizes, &self.order.borrow(), width - gaps);
            let mut x = 0;
            for (child, wide) in children.iter().zip(widths) {
                panes::put(child, x, 0, wide, height);
                x += wide + GAP;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_model_is_cut_before_the_agent() {
        let sizes = [(30, 100), (30, 80), (30, 60)];
        let order = [1, 0, 2];
        assert_eq!(cut(&sizes, &order, 300), [100, 80, 60]);
        assert_eq!(cut(&sizes, &order, 220), [100, 60, 60]);
        assert_eq!(cut(&sizes, &order, 170), [80, 30, 60]);
        assert_eq!(cut(&sizes, &order, 10), [30, 30, 30]);
    }
}
