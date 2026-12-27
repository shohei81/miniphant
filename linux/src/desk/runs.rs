//! What a session runs, under the composer's text: the agent, its model and
//! its effort, each a button that lists its others, how full its context is, and
//! what else the agent says of itself.

use std::cell::RefCell;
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
    shown: RefCell<(Vec<StripItem>, Option<ContextShown>, Vec<String>)>,
    on_run: Rc<Callback<dyn Fn(StripPart)>>,
    on_compact: Rc<Callback<dyn Fn()>>,
}

impl Runs {
    pub fn new() -> Self {
        let root: Line = glib::Object::new();
        root.add_css_class("desk-runs");
        root.set_hexpand(true);
        Self {
            root,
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
        let now = (items.to_vec(), context.cloned(), about.to_vec());
        if *self.shown.borrow() == now {
            return;
        }
        self.shown.replace(now);
        let line = self.root.imp();
        for (gone, _) in line.pieces.take() {
            gone.unparent();
        }
        let mut pieces: Vec<(gtk::Widget, Piece)> = Vec::new();
        for item in items {
            let piece = match item.part {
                StripPart::Agent if item.icon.is_some() => Piece::Agent,
                StripPart::Model => Piece::Model,
                StripPart::Effort => Piece::Effort,
                _ => Piece::Stays,
            };
            pieces.push((self.button(item, true).upcast(), piece));
            if piece == Piece::Agent {
                pieces.push((self.button(item, false).upcast(), Piece::Mark));
            }
        }
        if let Some(context) = context {
            if let Some(warning) = &context.warning {
                pieces.push((self.context(context, warning), Piece::Warning));
            }
            pieces.push((self.context(context, &context.figure), Piece::Figure));
        }
        for (at, text) in about.iter().enumerate() {
            let said = label(&[], pango::EllipsizeMode::None);
            said.set_text(&if at == 0 {
                text.clone()
            } else {
                format!("· {text}")
            });
            said.set_margin_start(if at == 0 { 6 } else { 2 });
            pieces.push((said.upcast(), Piece::About));
        }
        for (piece, _) in &pieces {
            piece.set_parent(&self.root);
        }
        line.pieces.replace(pieces);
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

    /// The button of a part, with its words or its mark alone.
    fn button(&self, item: &StripItem, named: bool) -> gtk::Button {
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        if let Some(icon) = &item.icon {
            content.append(&Icon::new(icon, 14));
        }
        if named {
            let text = label(&[], pango::EllipsizeMode::Middle);
            text.set_text(&item.text);
            content.append(&text);
        }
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

/// The least of a model's name with what is around it: about eight letters.
const LEAST: i32 = 80;

/// What a piece of the line is. Where there is little room they go whole, in
/// this order, so that nothing is only an ellipsis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Piece {
    /// What the agent says of itself, the last of it first.
    About,
    /// The words of a warning, for the figure alone.
    Warning,
    Effort,
    /// The agent with its name, for its mark alone.
    Agent,
    Mark,
    Figure,
    /// Stays longest, cut in its middle.
    Model,
    Stays,
}

/// How wide the pieces are, each with the gap after it.
#[derive(Debug, Clone, Default)]
struct Wide {
    about: Vec<i32>,
    /// As wide as the figure where nothing is warned of.
    warning: i32,
    figure: i32,
    effort: i32,
    agent: i32,
    mark: i32,
    model: i32,
    others: i32,
}

/// What there is room for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Fits {
    about: usize,
    warning: bool,
    effort: bool,
    agent: bool,
    mark: bool,
    figure: bool,
    /// How much of the model's name is cut.
    cut: i32,
}

fn fitting(wide: &Wide, room: i32) -> Fits {
    let mut fits = Fits {
        about: wide.about.len(),
        warning: true,
        effort: true,
        agent: true,
        mark: true,
        figure: true,
        cut: 0,
    };
    let about: i32 = wide.about.iter().sum();
    let all = about + wide.warning + wide.effort + wide.agent + wide.model + wide.others;
    let mut over = all - room;
    while over > 0 && fits.about > 0 {
        fits.about -= 1;
        over -= wide.about[fits.about];
    }
    if over > 0 {
        fits.warning = false;
        over -= wide.warning - wide.figure;
    }
    if over > 0 {
        fits.effort = false;
        over -= wide.effort;
    }
    if over > 0 {
        fits.agent = false;
        over -= wide.agent - wide.mark;
    }
    let spare = (wide.model - LEAST).max(0);
    if over > spare {
        fits.mark = false;
        over -= wide.mark;
    }
    if over > spare {
        fits.figure = false;
        over -= wide.figure;
    }
    fits.cut = over.clamp(0, wide.model);
    fits
}

glib::wrapper! {
    /// All of it beside each other, as much as there is room for.
    pub struct Line(ObjectSubclass<line::Line>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

mod line {
    use super::*;

    #[derive(Default)]
    pub struct Line {
        pub(super) pieces: RefCell<Vec<(gtk::Widget, Piece)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Line {
        const NAME: &'static str = "MphRuns";
        type Type = super::Line;
        type ParentType = gtk::Widget;
    }

    fn natural(part: &impl IsA<gtk::Widget>) -> i32 {
        part.measure(gtk::Orientation::Horizontal, -1).1
    }

    impl Line {
        fn wide(&self) -> Wide {
            let mut wide = Wide::default();
            let mut warns = false;
            for (piece, what) in &*self.pieces.borrow() {
                let whole = natural(piece) + GAP;
                match what {
                    Piece::About => wide.about.push(whole),
                    Piece::Warning => (wide.warning, warns) = (whole, true),
                    Piece::Figure => wide.figure = whole,
                    Piece::Effort => wide.effort = whole,
                    Piece::Agent => wide.agent = whole,
                    Piece::Mark => wide.mark = whole,
                    Piece::Model => wide.model = whole,
                    Piece::Stays => wide.others += whole,
                }
            }
            if !warns {
                wide.warning = wide.figure;
            }
            wide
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
            if orientation == gtk::Orientation::Vertical {
                let pieces = self.pieces.borrow();
                let tall = pieces
                    .iter()
                    .map(|(piece, _)| piece.measure(orientation, -1).1);
                let tall = tall.max().unwrap_or(0);
                return (tall, tall, -1, -1);
            }
            let wide = self.wide();
            let about: i32 = wide.about.iter().sum();
            let all = about + wide.warning + wide.effort + wide.agent + wide.model + wide.others;
            // Its margin takes some of it back.
            (6, (all - GAP).max(6), -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _: i32) {
            let fits = fitting(&self.wide(), width + GAP);
            let pieces = self.pieces.borrow();
            let warns = fits.warning && pieces.iter().any(|(_, what)| *what == Piece::Warning);
            let mut about = 0;
            let mut x = 0;
            for (piece, what) in &*pieces {
                let is_there = match what {
                    Piece::About => {
                        about += 1;
                        about <= fits.about
                    }
                    Piece::Warning => warns,
                    Piece::Figure => fits.figure && !warns,
                    Piece::Effort => fits.effort,
                    Piece::Agent => fits.agent,
                    Piece::Mark => fits.mark && !fits.agent,
                    Piece::Model | Piece::Stays => true,
                };
                piece.set_child_visible(is_there);
                if is_there {
                    let cut = if *what == Piece::Model { fits.cut } else { 0 };
                    let wide = (natural(piece) - cut).max(1);
                    panes::put(piece, x, 0, wide, height);
                    x += wide + GAP;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Fits = Fits {
        about: 2,
        warning: true,
        effort: true,
        agent: true,
        mark: true,
        figure: true,
        cut: 0,
    };

    #[test]
    fn what_has_no_room_goes_whole_and_the_model_stays() {
        let wide = Wide {
            about: vec![90, 40],
            warning: 180,
            figure: 60,
            effort: 60,
            agent: 110,
            mark: 45,
            model: 90,
            others: 0,
        };
        let one = Fits { about: 1, ..ALL };
        let none = Fits { about: 0, ..ALL };
        let short = Fits {
            warning: false,
            ..none
        };
        let effortless = Fits {
            effort: false,
            ..short
        };
        let marked = Fits {
            agent: false,
            ..effortless
        };
        let alone = Fits {
            mark: false,
            ..marked
        };
        let last = Fits {
            figure: false,
            ..alone
        };
        for (room, fits) in [
            (570, ALL),
            (569, one),
            (440, none),
            (439, short),
            (320, short),
            (319, effortless),
            (259, marked),
            (185, Fits { cut: 10, ..marked }),
            (184, alone),
            (139, last),
            (50, Fits { cut: 40, ..last }),
        ] {
            assert_eq!(fitting(&wide, room), fits, "{room}");
        }
    }
}
