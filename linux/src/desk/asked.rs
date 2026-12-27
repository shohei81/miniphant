//! A card that asks. It never grows out of its window, and nothing in it is
//! cut: what it is about scrolls when it is long, and the answers stay.

use std::cell::{Cell, OnceCell, RefCell};

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{glib, pango};
use mphant_desk::{Scroll, ScrollKeys};

use super::label;
use crate::l10n::tr;
use crate::panes;

/// Six lines of what it is about are worth a taller card; less than three say
/// too little.
const ENOUGH: i32 = 132;
const LEAST: i32 = 66;
/// A line of text.
const LINE: i32 = 22;
/// The card in the middle of the app's window, and around it.
const WIDE: i32 = 420;
const MARGIN: i32 = 16;

glib::wrapper! {
    /// From the top: a heading, what it is about, the sign that there is more
    /// of that, the answers, and a foot.
    pub struct Asked(ObjectSubclass<imp::Asked>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Asked {
    /// `about` and `answers` have the card's whole width. `pad` is what it
    /// keeps free at the sides, at the top and at the bottom.
    pub fn new(
        about: &impl IsA<gtk::Widget>,
        answers: &impl IsA<gtk::Widget>,
        pad: [i32; 3],
    ) -> Self {
        let card: Self = glib::Object::new();
        let imp = card.imp();
        imp.pad.set(pad);
        let scrolls = |child: &gtk::Widget| {
            let place = gtk::ScrolledWindow::new();
            // A scrollbar would give it a least height of its own.
            place.set_policy(gtk::PolicyType::Never, gtk::PolicyType::External);
            place.set_propagate_natural_height(true);
            place.set_focusable(false);
            place.set_child(Some(child));
            place.set_parent(&card);
            place
        };
        let about = scrolls(about.upcast_ref());
        let answers = scrolls(answers.upcast_ref());
        // Their grounds reach beyond their words.
        answers.add_css_class("desk-answers");

        let content = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let cap = super::keys("");
        content.append(&cap);
        let says = label(&[], pango::EllipsizeMode::End);
        content.append(&says);
        let more = gtk::Button::builder()
            .child(&content)
            .focusable(false)
            .css_classes(["desk-more"])
            .build();
        more.set_parent(&card);
        let weak = card.downgrade();
        more.connect_clicked(move |_| {
            if let Some(card) = weak.upgrade() {
                let more = hidden(&card.parts().about) > 0;
                let by = if more { 1 } else { -1 };
                card.scroll(Scroll::HalfPages(by));
            }
        });
        let others = label(&["desk-more-answers"], pango::EllipsizeMode::End);
        others.set_parent(&card);
        let weak = card.downgrade();
        let tells = move || {
            if let Some(card) = weak.upgrade() {
                card.tell_soon();
            }
        };
        for place in [about.vadjustment(), answers.vadjustment()] {
            let moved = tells.clone();
            place.connect_value_changed(move |_| moved());
            let changed = tells.clone();
            place.connect_changed(move |_| changed());
        }
        let _ = imp.parts.set(imp::Parts {
            about,
            more,
            cap,
            says,
            answers,
            others,
        });
        card
    }

    /// What stands over it all and what under it, always on show.
    pub fn set_ends(&self, heading: Option<&gtk::Widget>, foot: Option<&gtk::Widget>) {
        let imp = self.imp();
        for (place, part) in [(&imp.heading, heading), (&imp.foot, foot)] {
            if let Some(gone) = place.replace(part.cloned()) {
                gone.unparent();
            }
            if let Some(part) = part {
                part.set_parent(self);
            }
        }
    }

    pub fn set_keys(&self, keys: &ScrollKeys) {
        if *self.imp().keys.borrow() != *keys {
            self.imp().keys.replace(keys.clone());
            self.tell();
        }
    }

    /// Which question it is now, for [`on_view`](Self::on_view).
    pub fn set_ask(&self, ask: &str) {
        let imp = self.imp();
        if *imp.ask.borrow() != ask {
            imp.ask.replace(ask.to_owned());
            // How it lies now is how the last one lay.
            imp.laid.set(false);
            self.queue_allocate();
        }
    }

    /// Told with the question whether the end of what it is about is on show,
    /// whenever it was laid out or scrolled.
    pub fn on_view(&self, action: impl Fn(&str, bool) + 'static) {
        *self.imp().on_view.borrow_mut() = Some(Box::new(action));
    }

    /// Something else is asked.
    pub fn begin(&self) {
        let parts = self.parts();
        for place in [&parts.about, &parts.answers] {
            place.vadjustment().set_value(0.0);
        }
    }

    /// Whether it is about anything beside its heading.
    pub fn set_says(&self, says: bool) {
        self.parts().about.set_visible(says);
    }

    /// Brings an answer into view.
    pub fn keep(&self, answer: &gtk::Widget) {
        let answers = self.parts().answers.clone();
        let answer = answer.downgrade();
        // Once it is laid out.
        glib::idle_add_local_once(move || {
            let content = answers.child().and_then(|port| port.first_child());
            if let Some(bounds) = answer
                .upgrade()
                .zip(content)
                .and_then(|(answer, content)| answer.compute_bounds(&content))
            {
                let (top, tall) = (bounds.y().into(), f64::from(bounds.height()));
                answers.vadjustment().clamp_page(top, top + tall);
            }
        });
    }

    pub fn scroll(&self, by: Scroll) {
        let parts = self.parts();
        let place = parts.about.vadjustment();
        let place = if place.upper() > place.page_size() {
            place
        } else {
            parts.answers.vadjustment()
        };
        let by = match by {
            Scroll::Lines(lines) => f64::from(lines * LINE),
            Scroll::HalfPages(halves) => {
                f64::from(halves) * (place.page_size() / 2.0).max(LINE.into())
            }
            Scroll::Top => -place.upper(),
            Scroll::Bottom => place.upper(),
        };
        place.set_value(place.value() + by);
    }

    /// How tall it is at this width. Nothing scrolls that fits into `whole`;
    /// else it is `most`, and more where the answers leave too little room.
    pub fn tall(&self, wide: i32, most: i32, whole: i32) -> i32 {
        let [sides, top, bottom] = self.imp().pad.get();
        let heights = self.heights(wide - 2 * sides);
        top + bottom + heights.card(most - top - bottom, whole - top - bottom)
    }

    fn parts(&self) -> &imp::Parts {
        self.imp().parts.get().expect("they are set in new")
    }

    fn heights(&self, wide: i32) -> Heights {
        let imp = self.imp();
        let parts = self.parts();
        let tall = |part: &gtk::Widget| {
            let is_there = part.is_visible();
            is_there.then(|| part.measure(gtk::Orientation::Vertical, wide).1)
        };
        let end = |part: &RefCell<Option<gtk::Widget>>| part.borrow().as_ref().and_then(tall);
        Heights {
            heading: end(&imp.heading),
            about: tall(parts.about.upcast_ref()),
            more: tall(parts.more.upcast_ref()).unwrap_or(0),
            // The scroller is wider than the words in it.
            answers: tall(parts.answers.upcast_ref()).unwrap_or(0),
            foot: end(&imp.foot),
        }
    }

    /// It changes while the card is laid out.
    fn tell_soon(&self) {
        let weak = self.downgrade();
        glib::idle_add_local_once(move || {
            let Some(card) = weak.upgrade() else { return };
            card.tell();
            let imp = card.imp();
            if imp.laid.get()
                && let Some(tell) = &*imp.on_view.borrow()
            {
                let ends = hidden(&card.parts().about) == 0;
                tell(&imp.ask.borrow(), ends);
            }
        });
    }

    fn tell(&self) {
        let parts = self.parts();
        let keys = self.imp().keys.borrow();
        let others = if hidden(&parts.answers) > 0 {
            tr("More answers below", "下にも回答があります")
        } else {
            tr("More answers above", "上にも回答があります")
        };
        if parts.others.text() != others {
            parts.others.set_text(others);
        }
        let lines = (hidden(&parts.about) + LINE - 1) / LINE;
        let (mut text, mut key) = match lines {
            0 => (tr("The end", "ここまで").to_owned(), &keys.up),
            1 => (tr("1 more line", "あと1行").to_owned(), &keys.down),
            _ => (
                tr(format!("{lines} more lines"), format!("あと{lines}行")),
                &keys.down,
            ),
        };
        if lines > 0 && !keys.on.is_empty() {
            text = tr(format!("read on · {text}"), format!("続きを読む · {text}"));
            key = &keys.on;
        }
        if parts.says.text() == text && *self.imp().told.borrow() == *key {
            return;
        }
        parts.says.set_text(&text);
        super::set_keys(&parts.cap, key);
        parts.cap.set_visible(!key.is_empty());
        self.imp().told.replace(key.clone());
        crate::widgets::name(&parts.more, &text);
    }
}

/// How much of it is below.
fn hidden(place: &gtk::ScrolledWindow) -> i32 {
    let place = place.vadjustment();
    let hidden = place.upper() - place.page_size() - place.value();
    // Half a point is no line.
    (hidden - 0.5).ceil().max(0.0) as i32
}

/// What the pieces need at some width; none for one that is not there.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Heights {
    heading: Option<i32>,
    about: Option<i32>,
    more: i32,
    answers: i32,
    foot: Option<i32>,
}

/// Between two pieces.
const GAP: i32 = 10;

impl Heights {
    /// Without what it is about and the answers.
    fn fixed(&self) -> i32 {
        let others = [self.heading, self.about.map(|_| 0), self.foot];
        others.iter().flatten().map(|tall| tall + GAP).sum()
    }

    fn all(&self) -> i32 {
        self.fixed() + self.about.unwrap_or(0) + self.answers
    }

    fn card(&self, most: i32, whole: i32) -> i32 {
        if self.all() <= whole {
            return self.all();
        }
        let about = self.about.unwrap_or(0).min(ENOUGH);
        let enough = self.fixed() + about + self.more + self.answers;
        most.max(enough).min(whole)
    }

    /// How tall what it is about is in a card of this height, whether there is
    /// more of it, and how tall the answers are. When that is less than they
    /// need, the sign for it has its room already.
    fn shares(&self, card: i32) -> (i32, bool, i32) {
        let about = self.about.unwrap_or(0);
        let room = (card - self.fixed()).max(0);
        if about + self.answers <= room {
            return (about, false, self.answers);
        }
        // One sign is as tall as the other.
        let (about, is_more, room) = if about <= LEAST {
            (about, false, room - about)
        } else {
            let room = room - self.more;
            let about = LEAST.max(room - self.answers);
            (about, true, room - about)
        };
        if room >= self.answers {
            return (about, is_more, self.answers);
        }
        (about, is_more, (room - self.more).max(0))
    }
}

mod imp {
    use super::*;

    /// What it is about, and whether the end of that is on show.
    pub type OnView = Box<dyn Fn(&str, bool)>;

    pub struct Parts {
        pub about: gtk::ScrolledWindow,
        pub more: gtk::Button,
        pub cap: gtk::Box,
        pub says: gtk::Label,
        pub answers: gtk::ScrolledWindow,
        pub others: gtk::Label,
    }

    #[derive(Default)]
    pub struct Asked {
        pub parts: OnceCell<Parts>,
        pub heading: RefCell<Option<gtk::Widget>>,
        pub foot: RefCell<Option<gtk::Widget>>,
        pub pad: Cell<[i32; 3]>,
        pub keys: RefCell<ScrollKeys>,
        /// The key the sign has.
        pub told: RefCell<String>,
        pub ask: RefCell<String>,
        /// It was laid out since that is asked.
        pub laid: Cell<bool>,
        pub on_view: RefCell<Option<OnView>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Asked {
        const NAME: &'static str = "MphAsked";
        type Type = super::Asked;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Asked {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Asked {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, wide: i32) -> (i32, i32, i32, i32) {
            // Whoever holds it asks for `tall`, and gives it that.
            let [sides, top, bottom] = self.pad.get();
            if orientation == gtk::Orientation::Horizontal {
                return (2 * sides, WIDE, -1, -1);
            }
            let wide = if wide < 0 { WIDE } else { wide };
            let all = self.obj().heights(wide - 2 * sides).all();
            (0, top + all + bottom, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _: i32) {
            let card = self.obj();
            let parts = card.parts();
            let [x, top, bottom] = self.pad.get();
            let wide = width - 2 * x;
            let heights = card.heights(wide);
            let (about, is_more, answers) = heights.shares(height - top - bottom);
            let mut y = top;
            let mut put = |part: &gtk::Widget, tall: i32, gap: i32| {
                panes::put(part, x, y, wide, tall);
                y += tall + gap;
            };
            if let (Some(heading), Some(tall)) = (&*self.heading.borrow(), heights.heading) {
                put(heading, tall, GAP);
            }
            if heights.about.is_some() {
                put(
                    parts.about.upcast_ref(),
                    about,
                    if is_more { 0 } else { GAP },
                );
            }
            parts.more.set_child_visible(is_more);
            if is_more {
                put(parts.more.upcast_ref(), heights.more, GAP);
            }
            let is_less = answers < heights.answers;
            put(
                parts.answers.upcast_ref(),
                answers,
                if is_less { 0 } else { GAP },
            );
            parts.others.set_child_visible(is_less);
            if is_less {
                put(parts.others.upcast_ref(), heights.more, GAP);
            }
            if let (Some(foot), Some(tall)) = (&*self.foot.borrow(), heights.foot) {
                put(foot, tall, 0);
            }
            self.laid.set(true);
            card.tell_soon();
        }
    }
}

glib::wrapper! {
    /// A card over everything, in the middle.
    pub struct Over(ObjectSubclass<over::Over>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Over {
    pub fn new(card: &Asked) -> Self {
        let over: Self = glib::Object::new();
        over.add_css_class("scrim");
        card.set_parent(&over);
        over
    }
}

mod over {
    use super::*;

    #[derive(Default)]
    pub struct Over;

    #[glib::object_subclass]
    impl ObjectSubclass for Over {
        const NAME: &'static str = "MphOver";
        type Type = super::Over;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Over {
        fn dispose(&self) {
            if let Some(card) = self.obj().first_child() {
                card.unparent();
            }
        }
    }

    impl WidgetImpl for Over {
        fn measure(&self, _: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            (0, 0, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _: i32) {
            let Some(card) = self.obj().first_child().and_downcast::<Asked>() else {
                return;
            };
            let wide = WIDE.min(width - 2 * MARGIN).max(1);
            let tall = card.tall(wide, height * 3 / 4, height - 2 * MARGIN).max(1);
            panes::put(&card, (width - wide) / 2, (height - tall) / 2, wide, tall);
        }
    }
}

glib::wrapper! {
    /// Words that wrap, and something beside them that is never cut.
    pub struct Beside(ObjectSubclass<beside::Beside>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

/// What becomes of it where there is no room for both in one line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Else {
    /// It stands at the right end, or is not there.
    #[default]
    Gone,
    /// It stands right behind the words, or below them.
    Below,
    /// It stands at the right end, or below them.
    Under,
}

impl Beside {
    pub fn new(
        words: &impl IsA<gtk::Widget>,
        other: &impl IsA<gtk::Widget>,
        or_else: Else,
    ) -> Self {
        let beside: Self = glib::Object::new();
        beside.imp().or_else.set(or_else);
        words.set_parent(&beside);
        other.set_parent(&beside);
        beside
    }
}

mod beside {
    use super::*;

    const GAP: i32 = 8;
    /// Between the words and what is below them.
    const ROW: i32 = 4;

    #[derive(Default)]
    pub struct Beside {
        pub or_else: Cell<Else>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Beside {
        const NAME: &'static str = "MphBeside";
        type Type = super::Beside;
        type ParentType = gtk::Widget;
    }

    impl Beside {
        fn both(&self) -> Option<(gtk::Widget, gtk::Widget)> {
            self.obj().first_child().zip(self.obj().last_child())
        }
    }

    fn wide(part: &gtk::Widget) -> i32 {
        part.measure(gtk::Orientation::Horizontal, -1).1
    }

    fn tall(part: &gtk::Widget, wide: i32) -> i32 {
        part.measure(gtk::Orientation::Vertical, wide).1
    }

    impl ObjectImpl for Beside {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Beside {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, room: i32) -> (i32, i32, i32, i32) {
            let Some((words, other)) = self.both() else {
                return (0, 0, -1, -1);
            };
            let both = wide(&words) + GAP + wide(&other);
            if orientation == gtk::Orientation::Horizontal {
                let least = words.measure(orientation, -1).0;
                return (least, both, -1, -1);
            }
            let high = if room < 0 || both <= room {
                tall(&words, -1).max(tall(&other, -1))
            } else if self.or_else.get() != Else::Gone {
                tall(&words, room) + ROW + tall(&other, -1)
            } else {
                // No lower than with it: GTK takes narrow for tall.
                tall(&words, room).max(tall(&other, -1))
            };
            (high, high, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _: i32) {
            let Some((words, other)) = self.both() else {
                return;
            };
            let (first, second) = (wide(&words), wide(&other));
            let fits = first + GAP + second <= width;
            let or_else = self.or_else.get();
            let below = or_else != Else::Gone;
            other.set_child_visible(fits || below);
            if !fits {
                let high = tall(&words, width);
                panes::put(&words, 0, 0, width, high);
                if below {
                    let top = high + ROW;
                    panes::put(&other, 0, top, second.min(width), height - top);
                }
            } else {
                panes::put(&words, 0, 0, first, height);
                let x = if or_else == Else::Below {
                    first + GAP
                } else {
                    width - second
                };
                panes::put(&other, x, 0, second, height);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CARD: Heights = Heights {
        heading: Some(20),
        about: Some(1000),
        more: 21,
        answers: 90,
        foot: Some(20),
    };

    /// Until nothing is left to lay out.
    fn settle() {
        let context = glib::MainContext::default();
        let mut quiet = std::time::Instant::now();
        while quiet.elapsed().as_millis() < 200 {
            if context.iteration(false) {
                quiet = std::time::Instant::now();
            }
        }
    }

    #[gtk::test]
    fn it_is_told_once_the_end_of_what_is_asked_was_on_show() {
        let words = gtk::Label::new(None);
        words.set_text(&"A line of a long command\n".repeat(60));
        let answers = gtk::Box::new(gtk::Orientation::Vertical, 0);
        answers.append(&gtk::Label::new(Some("Yes")));
        let card = Asked::new(&words, &answers, [14, 14, 12]);
        let told = std::rc::Rc::new(RefCell::new(Vec::new()));
        let tells = told.clone();
        card.on_view(move |ask, ends| {
            let now = (ask.to_owned(), ends);
            if tells.borrow().last() != Some(&now) {
                tells.borrow_mut().push(now);
            }
        });
        let keys = |on: &str| ScrollKeys {
            down: "^d".into(),
            up: "^u".into(),
            on: on.into(),
        };
        card.set_ask("a");
        card.set_keys(&keys("↩"));
        let window = gtk::Window::new();
        window.set_default_size(420, 400);
        window.set_child(Some(&Over::new(&card)));
        window.present();
        settle();
        assert_eq!(told.take(), [("a".to_owned(), false)]);
        let says = card.parts().says.text();
        assert!(says.starts_with("read on · "), "{says}");
        assert_eq!(*card.imp().told.borrow(), "↩");
        card.scroll(Scroll::HalfPages(2));
        settle();
        assert_eq!(told.take(), [("a".to_owned(), false)]);
        card.scroll(Scroll::Bottom);
        card.set_keys(&keys(""));
        settle();
        assert_eq!(told.take(), [("a".to_owned(), true)]);
        // The next one is laid out anew before anything is said of it.
        card.set_ask("b");
        card.begin();
        settle();
        assert_eq!(told.take(), [("b".to_owned(), false)]);
        words.set_text("rm x");
        card.set_ask("c");
        settle();
        assert_eq!(told.take(), [("c".to_owned(), true)]);
        window.destroy();
    }

    #[test]
    fn a_long_question_leaves_the_answers_their_room() {
        let card = CARD.card(450, 568);
        assert_eq!(card, 450);
        let (about, is_more, answers) = CARD.shares(card);
        assert!(is_more);
        assert_eq!(answers, 90);
        assert_eq!(20 + about + 21 + 90 + 20 + 3 * GAP, 450);
    }

    #[test]
    fn a_short_one_is_as_tall_as_it_needs() {
        let short = Heights {
            about: Some(60),
            ..CARD
        };
        assert_eq!(short.card(450, 568), short.all());
        assert_eq!(short.shares(short.all()), (60, false, 90));
        let whole = Heights {
            about: Some(400),
            ..CARD
        };
        assert_eq!(whole.card(450, 568), whole.all(), "nothing has to scroll");
    }

    #[test]
    fn a_low_window_gives_the_card_all_it_has_and_then_scrolls_the_answers() {
        assert_eq!(CARD.card(200, 320), CARD.fixed() + ENOUGH + 21 + 90);
        assert_eq!(CARD.card(200, 268), 268);
        assert_eq!(CARD.shares(268).2, 90);
        let (about, is_more, answers) = CARD.shares(200);
        assert_eq!((about, is_more), (LEAST, true));
        assert_eq!(answers, 200 - CARD.fixed() - LEAST - 2 * 21);
    }
}
