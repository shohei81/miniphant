//! What a session runs, under the composer's text: the agent, its model and
//! its effort, each a button that lists its others, how full its context is, and
//! what else the agent says of itself.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::subclass::prelude::*;
use gtk::{glib, pango, prelude::*};
use mphant_desk::{ContextShown, StripItem, StripPart};

use super::icon::Icon;
use super::{Callback, label};
use crate::l10n::tr;
use crate::{panes, widgets};

/// Between two of them.
const GAP: i32 = 2;

pub struct Runs {
    pub root: Line,
    /// The last child of `root`.
    about: gtk::Label,
    shown: RefCell<(Vec<StripItem>, Option<ContextShown>)>,
    on_run: Rc<Callback<dyn Fn(StripPart)>>,
    on_compact: Rc<Callback<dyn Fn()>>,
}

impl Runs {
    pub fn new() -> Self {
        let root: Line = glib::Object::new();
        root.add_css_class("desk-runs");
        root.set_hexpand(true);
        let about = label(&[], pango::EllipsizeMode::End);
        about.set_max_width_chars(1);
        about.set_margin_start(6);
        about.set_parent(&root);
        Self {
            root,
            about,
            shown: RefCell::default(),
            on_run: Rc::default(),
            on_compact: Rc::default(),
        }
    }

    pub fn on_run(&self, action: impl Fn(StripPart) + 'static) {
        *self.on_run.borrow_mut() = Some(Box::new(action));
    }

    pub fn on_compact(&self, action: impl Fn() + 'static) {
        *self.on_compact.borrow_mut() = Some(Box::new(action));
    }

    pub fn show(&self, items: &[StripItem], context: Option<&ContextShown>, about: &[String]) {
        self.about.set_text(&about.join(" · "));
        let same = |shown: &(Vec<StripItem>, Option<ContextShown>)| {
            shown.0 == items && shown.1.as_ref() == context
        };
        if same(&self.shown.borrow()) {
            return;
        }
        self.shown.replace((items.to_vec(), context.cloned()));
        while let Some(child) = self.about.prev_sibling() {
            child.unparent();
        }
        let add = |child: gtk::Widget| child.insert_before(&self.root, Some(&self.about));
        for item in items {
            add(self.button(item).upcast());
        }
        let warning = context.and_then(|context| context.warning.as_ref());
        if let Some(context) = context {
            for text in warning.into_iter().chain([&context.figure]) {
                add(self.context(context, text));
            }
        }
        self.root.imp().either.set(warning.is_some());
        let mut order: Vec<usize> = (0..items.len()).collect();
        order.sort_by_key(|at| match items[*at].part {
            StripPart::Model => 0,
            StripPart::Agent => 1,
            _ => 2,
        });
        self.root.imp().order.replace(order);
    }

    fn context(&self, context: &ContextShown, text: &str) -> gtk::Widget {
        let figure = gtk::Label::new(Some(text));
        let shown: gtk::Widget = if let Some(warning) = &context.warning {
            let content = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            content.append(&Icon::new("gauge", 14));
            content.append(&figure);
            let button = gtk::Button::builder()
                .child(&content)
                .focusable(false)
                .valign(gtk::Align::Center)
                .css_classes(["desk-run", "attention"])
                .build();
            widgets::name(&button, warning);
            let on_compact = self.on_compact.clone();
            button.connect_clicked(move |_| {
                // The button may go with it: not while it is still at work.
                let on_compact = on_compact.clone();
                glib::idle_add_local_once(move || {
                    if let Some(compact) = &*on_compact.borrow() {
                        compact();
                    }
                });
            });
            button.upcast()
        } else {
            figure.add_css_class("desk-context");
            figure.upcast()
        };
        shown.set_tooltip_text(Some(&match context.key.as_str() {
            key if context.warning.is_some() && !key.is_empty() => {
                format!("{}  {key}", context.detail)
            }
            _ => context.detail.clone(),
        }));
        shown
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
            _ => tr("Change machine", "マシンを変える"),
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
    /// All of it beside each other. The last child has what the others leave.
    /// Where there is little room the context is told in short, then the model
    /// is cut before the others are.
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
        /// The two before the last say the same, at length and in short: one
        /// is shown.
        pub either: Cell<bool>,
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

        /// How wide each has to be, and would be.
        fn sizes(children: &[gtk::Widget]) -> Vec<(i32, i32)> {
            let size = |child: &gtk::Widget| {
                let (least, best, ..) = child.measure(gtk::Orientation::Horizontal, -1);
                (least, best)
            };
            children.iter().map(size).collect()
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
            let children: Vec<gtk::Widget> = self.children().collect();
            let (least, best) = if orientation == gtk::Orientation::Horizontal {
                let mut sizes = Self::sizes(&children);
                if self.either.get() {
                    let short = sizes.remove(children.len() - 2);
                    sizes[children.len() - 3].0 = short.0;
                }
                let whole = sizes.into_iter();
                let whole = whole.reduce(|a, b| (a.0 + GAP + b.0, a.1 + GAP + b.1));
                whole.unwrap_or_default()
            } else {
                let tall = children.iter().map(|child| {
                    let (least, best, ..) = child.measure(orientation, -1);
                    (least, best)
                });
                tall.fold((0, 0), |a, b| (a.0.max(b.0), a.1.max(b.1)))
            };
            (least, best, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _: i32) {
            let mut children: Vec<gtk::Widget> = self.children().collect();
            let mut sizes = Self::sizes(&children);
            if self.either.get() {
                let long = children.len() - 3;
                let before: i32 = sizes[..=long].iter().map(|(_, best)| best + GAP).sum();
                let fits = before + sizes[long + 2].1 <= width;
                children[long].set_child_visible(fits);
                children[long + 1].set_child_visible(!fits);
                let other = if fits { long + 1 } else { long };
                children.remove(other);
                sizes.remove(other);
            }
            let gaps = GAP * (children.len() as i32 - 1).max(0);
            let mut widths = cut(&sizes, &self.order.borrow(), width - gaps);
            let last = widths.len() - 1;
            let before: i32 = widths[..last].iter().map(|wide| wide + GAP).sum();
            widths[last] = widths[last].max(width - before);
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
