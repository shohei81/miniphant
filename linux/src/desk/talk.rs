//! A window with a conversation: the messages, what the agent does now, and
//! the field, all in one column, and the agent's own terminal where it opens
//! something of its own.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, gio, glib, graphene, gsk, pango};
use mphant_desk::{Click, Message, Part, Scroll, Window, WindowId};

use super::asked::Asked;
use super::composer::{Composer, Given};
use super::icon::{self, Icon};
use super::question::QuestionCard;
use super::rows::{Kind, Rows};
use super::{Callback, label, set_class};
use crate::l10n::tr;
use crate::markdown::LoadImage;

/// Between a card's edge and the terminal in it.
const INSET: i32 = 12;
/// The popup's row over the terminal.
const TITLE: i32 = 32;
/// Between the pieces, and around them.
const GAP: i32 = 12;
const MARGIN: i32 = 16;
/// How many offers are on show.
const OFFERS: usize = 8;

/// The width of everything in a window this wide.
pub fn column(width: i32) -> i32 {
    let share = (f64::from(width) * 0.64).round() as i32;
    share.clamp(700, 880).min(width - 2 * MARGIN).max(1)
}

/// The size of the agent's terminal in a window of a size, so that no card
/// cuts a row.
pub fn inside(width: i32, height: i32) -> (i32, i32) {
    let wide = (column(width) - 2 * INSET).max(1);
    (
        wide,
        (height * 3 / 4)
            .min(height - TITLE - INSET - 2 * MARGIN)
            .max(1),
    )
}

/// A quiet line that leads somewhere, and its words.
fn leading(icon: &str) -> (gtk::Button, gtk::Label) {
    let line = gtk::Button::new();
    line.add_css_class("desk-crew");
    line.set_focusable(false);
    line.set_halign(gtk::Align::Start);
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    content.append(&Icon::new(icon, icon::SMALL));
    let words = label(&[], pango::EllipsizeMode::End);
    content.append(&words);
    content.append(&Icon::new("chevron-right", 14));
    line.set_child(Some(&content));
    (line, words)
}

pub struct Talk {
    pub root: gtk::Widget,
    place: Place,
    terminal: gtk::Widget,
    composer: Rc<Composer>,
    question: Rc<QuestionCard>,
    offers: Rc<Rows>,
    activity: gtk::Label,
    /// How many subagents are at work.
    crew: gtk::Label,
    /// What is served for the session, to open beside it.
    served: gtk::Label,
    notice: gtk::Box,
    noticed: RefCell<Option<Message>>,
    mark: Icon,
    title: gtk::Label,
    /// The keys that lead out of the agent's terminal.
    leave: gtk::Button,
    leaves: RefCell<String>,
    window: Cell<WindowId>,
    on_click: Callback<dyn Fn(Click)>,
    on_written: Callback<super::Written>,
    on_files: Callback<dyn Fn(Vec<gio::File>)>,
    on_image: Callback<dyn Fn(gdk::Texture)>,
}

impl Talk {
    /// `messages` get the window's whole width. `terminal` is as large as
    /// the rows of it that are on show.
    pub fn new(messages: &impl IsA<gtk::Widget>, terminal: &impl IsA<gtk::Widget>) -> Rc<Self> {
        let doing = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        doing.add_css_class("desk-activity");
        doing.append(&Icon::spinner());
        let activity = label(&[], pango::EllipsizeMode::End);
        activity.set_accessible_role(gtk::AccessibleRole::Status);
        doing.append(&activity);

        let (crew_line, crew) = leading("bot");
        let (served_line, served) = leading("globe");
        served_line.set_tooltip_text(Some(tr("Open the page", "ページを開く")));

        // That the agent shows something of its own, and the key that opens it.
        let notice_line = gtk::Button::new();
        notice_line.add_css_class("desk-crew");
        notice_line.set_focusable(false);
        notice_line.set_halign(gtk::Align::Start);
        let notice = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        notice_line.set_child(Some(&notice));

        let composer = Composer::new();
        let question = QuestionCard::new();
        let offers = Rows::new(OFFERS, Kind::Offer);
        for class in ["desk-panel", "floats", "desk-offers"] {
            offers.root.add_css_class(class);
        }

        let popup = gtk::Box::new(gtk::Orientation::Vertical, 0);
        for class in ["desk-panel", "floats", "desk-popup"] {
            popup.add_css_class(class);
        }
        popup.set_overflow(gtk::Overflow::Hidden);
        popup.set_accessible_role(gtk::AccessibleRole::Dialog);
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        top.add_css_class("desk-popup-top");
        let mark = Icon::new("agent-shell", 14);
        top.append(&mark);
        let title = label(&["desk-popup-title"], pango::EllipsizeMode::End);
        title.set_hexpand(true);
        top.append(&title);
        let says = tr("Leave the agent’s screen", "エージェントの画面から抜ける");
        let leave = gtk::Button::builder()
            .child(&super::keys(""))
            .focusable(false)
            .valign(gtk::Align::Center)
            .tooltip_text(says)
            .css_classes(["desk-quiet"])
            .build();
        crate::widgets::name(&leave, says);
        top.append(&leave);
        popup.append(&top);

        let place: Place = glib::Object::new();
        let parts = place::Parts {
            messages: messages.clone().upcast(),
            activity: doing.upcast(),
            crew: crew_line.clone().upcast(),
            served: served_line.clone().upcast(),
            notice: notice_line.clone().upcast(),
            composer: composer.root.clone().upcast(),
            question: question.root.clone(),
            offers: offers.root.clone().upcast(),
            popup: popup.upcast(),
        };
        for part in parts.all() {
            part.set_parent(&place);
            part.set_visible(part == &parts.messages);
        }
        let _ = place.imp().parts.set(parts);

        let talk = Rc::new(Self {
            root: place.clone().upcast(),
            place,
            terminal: terminal.clone().upcast(),
            composer,
            question,
            offers,
            activity,
            crew,
            served,
            notice,
            noticed: RefCell::default(),
            mark,
            title,
            leave,
            leaves: RefCell::default(),
            window: Cell::new(0),
            on_click: RefCell::default(),
            on_written: RefCell::default(),
            on_files: RefCell::default(),
            on_image: RefCell::default(),
        });
        let weak = Rc::downgrade(&talk);
        crew_line.connect_clicked(move |_| {
            if let Some(talk) = weak.upgrade() {
                let window = talk.window.get();
                talk.click(Click::Subagents { window });
            }
        });
        let weak = Rc::downgrade(&talk);
        served_line.connect_clicked(move |_| {
            // It goes once the page is there: not while it is still at work.
            let weak = weak.clone();
            glib::idle_add_local_once(move || {
                if let Some(talk) = weak.upgrade() {
                    let window = talk.window.get();
                    talk.click(Click::Served { window });
                }
            });
        });
        let weak = Rc::downgrade(&talk);
        notice_line.connect_clicked(move |_| {
            // It goes once that is open: not while it is still at work.
            let weak = weak.clone();
            glib::idle_add_local_once(move || {
                if let Some(talk) = weak.upgrade() {
                    let window = talk.window.get();
                    talk.click(Click::Screen { window });
                }
            });
        });
        let weak = Rc::downgrade(&talk);
        talk.leave.connect_clicked(move |_| {
            // The popup goes with it: not while its button is still at work.
            let weak = weak.clone();
            glib::idle_add_local_once(move || {
                if let Some(talk) = weak.upgrade() {
                    talk.click(Click::Away);
                }
            });
        });
        talk.listen();
        talk
    }

    /// Everything the mouse does here, but for the messages.
    pub fn on_click(&self, action: impl Fn(Click) + 'static) {
        *self.on_click.borrow_mut() = Some(Box::new(action));
    }

    /// The text or the cursor of the native field changed.
    pub fn on_written(&self, action: impl Fn(&str, u32) + 'static) {
        *self.on_written.borrow_mut() = Some(Box::new(action));
    }

    /// Files were pasted or dropped.
    pub fn on_files(&self, action: impl Fn(Vec<gio::File>) + 'static) {
        *self.on_files.borrow_mut() = Some(Box::new(action));
    }

    /// A picture was, which is no file.
    pub fn on_image(&self, action: impl Fn(gdk::Texture) + 'static) {
        *self.on_image.borrow_mut() = Some(Box::new(action));
    }

    /// Where the pictures in the field's tiles come from.
    pub fn set_images(&self, images: LoadImage) {
        self.composer.set_images(images);
    }

    pub fn field(&self) -> gtk::TextView {
        self.composer.field()
    }

    /// An input method composes in the field: its keys are its own.
    pub fn composing(&self) -> bool {
        self.composer.composing()
    }

    /// Copies what is selected in the field. False when nothing is.
    pub fn copy(&self) -> bool {
        let field = self.field();
        let has_any = field.buffer().has_selection();
        if has_any {
            field.emit_copy_clipboard();
        }
        has_any
    }

    /// The system's paste, for its keys while the field has no keyboard.
    pub fn paste(&self) {
        self.composer.paste();
    }

    /// All of what the agent asks about is to be shown.
    pub fn on_whole(&self, action: impl Fn() + 'static) {
        self.question.on_whole(action);
    }

    /// Scrolls what the agent asks about.
    /// See [`Asked::on_view`].
    pub fn on_card_view(&self, action: impl Fn(&str, bool) + 'static) {
        self.question.root.on_view(action);
    }

    pub fn scroll_card(&self, by: Scroll) {
        self.question.root.scroll(by);
    }

    pub fn show_leave(&self, keys: &str) {
        if *self.leaves.borrow() != keys {
            self.leave.set_child(Some(&super::keys(keys)));
            self.leaves.replace(keys.to_owned());
        }
        self.leave.set_visible(!keys.is_empty());
    }

    /// `agent` is the mark of who the conversation is with. `keyed`: something
    /// in this window has the keyboard.
    pub fn show(&self, window: &Window, agent: Option<&str>, keyed: bool) {
        self.window.set(window.id);
        let Some(parts) = self.place.imp().parts.get() else {
            return;
        };
        let doing = window.activity.as_deref();
        self.activity.set_text(doing.unwrap_or(""));
        parts.activity.set_visible(doing.is_some());
        for (line, label, says) in [
            (&parts.crew, &self.crew, &window.subagents),
            (&parts.served, &self.served, &window.served),
        ] {
            let text = says.as_deref().unwrap_or("");
            if label.text() != text {
                label.set_text(text);
                crate::widgets::name(line, text);
            }
            line.set_visible(says.is_some());
        }
        if *self.noticed.borrow() != window.notice {
            if let Some(notice) = &window.notice {
                super::sentence(&self.notice, &notice.text, &notice.keys);
                let says = super::spoken(&notice.text);
                crate::widgets::name(&parts.notice, &says);
                crate::widgets::announce(&parts.notice, &says);
            }
            self.noticed.replace(window.notice.clone());
        }
        parts.notice.set_visible(window.notice.is_some());

        match &window.question {
            Some(question) => self.question.show(question),
            None => self.question.leave(),
        }
        parts.question.set_visible(window.question.is_some());
        let composer = window.composer.as_ref();
        if let Some(composer) = composer {
            let solid = keyed && window.part == Part::Composer;
            self.composer.show(composer, agent, solid);
        }
        let writes = composer.is_some() && window.question.as_ref().is_none_or(|q| q.writing);
        let has = |part| keyed && window.part == part;
        set_class(&parts.composer, "keyed", has(Part::Composer));
        set_class(&parts.question, "keyed", has(Part::Composer) && !writes);
        set_class(&parts.popup, "keyed", has(Part::Terminal));
        parts.composer.set_visible(writes);
        let offers = composer.and_then(|composer| composer.offers.as_ref());
        match offers {
            Some(offers) => self.offers.show(&offers.rows, offers.chosen, OFFERS),
            None => self.offers.leave(),
        }
        parts
            .offers
            .set_visible(writes && offers.is_some_and(|offers| !offers.rows.is_empty()));

        if let Some(popup) = &window.popup {
            self.mark.set_or_hide(agent);
            self.title.set_text(&popup.title);
            parts
                .popup
                .update_property(&[gtk::accessible::Property::Label(&popup.title)]);
            self.place.imp().whole.set(popup.whole);
        }
        self.hold_terminal(window.popup.as_ref().map(|_| &parts.popup));
        parts.popup.set_visible(window.popup.is_some());
        self.place.queue_allocate();
    }

    /// Moves the terminal into the popup, or out of it.
    fn hold_terminal(&self, holder: Option<&gtk::Widget>) {
        if self.terminal.parent().as_ref() == holder {
            return;
        }
        if let Some(old) = self.terminal.parent().and_downcast::<gtk::Box>() {
            old.remove(&self.terminal);
        }
        if let Some(holder) = holder.and_then(|holder| holder.downcast_ref::<gtk::Box>()) {
            holder.append(&self.terminal);
        }
    }

    fn click(&self, click: Click) {
        if let Some(action) = &*self.on_click.borrow() {
            action(click);
        }
    }

    /// A press anywhere in the composer or on the agent's terminal gives
    /// that the keyboard.
    fn focus_at(&self, place: &graphene::Point) {
        let Some(parts) = self.place.imp().parts.get() else {
            return;
        };
        let part = [
            (&parts.popup, Part::Terminal),
            (&parts.composer, Part::Composer),
            (parts.question.upcast_ref(), Part::Composer),
        ]
        .into_iter()
        .filter(|(widget, _)| widget.is_visible())
        .find(|(widget, _)| {
            let bounds = widget.compute_bounds(&self.root);
            bounds.is_some_and(|bounds| bounds.contains_point(place))
        });
        if let Some((_, part)) = part {
            let window = self.window.get();
            self.click(Click::Window { window, part });
        }
    }

    fn listen(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let with = move |act: fn(&Talk, WindowId, u32)| {
            let weak = weak.clone();
            move |index: u32| {
                if let Some(talk) = weak.upgrade() {
                    act(&talk, talk.window.get(), index);
                }
            }
        };
        self.offers.on_pick(with(|talk, window, index| {
            talk.click(Click::Offer { window, index });
        }));
        self.question.on_pick(with(|talk, window, index| {
            talk.click(Click::Choice { window, index });
        }));
        self.composer.on_detach(with(|talk, window, index| {
            talk.click(Click::Detach { window, index });
        }));
        let weak = Rc::downgrade(self);
        self.composer.on_run(move |part| {
            if let Some(talk) = weak.upgrade() {
                let window = talk.window.get();
                talk.click(Click::Run { window, part });
            }
        });
        let weak = Rc::downgrade(self);
        self.composer.on_compact(move || {
            if let Some(talk) = weak.upgrade() {
                let window = talk.window.get();
                talk.click(Click::Compact { window });
            }
        });
        let weak = Rc::downgrade(self);
        self.composer.on_open(move |path| {
            if let Some(talk) = weak.upgrade() {
                let window = talk.window.get();
                talk.click(Click::Attachment { window, path });
            }
        });
        let send = with(|talk, window, _| talk.click(Click::Send { window }));
        self.composer.on_send(move || send(0));
        let attach = with(|talk, window, _| talk.click(Click::Attach { window }));
        self.composer.on_attach(move || attach(0));
        let weak = Rc::downgrade(self);
        self.composer.on_compose(move |at, extend| {
            if let Some(talk) = weak.upgrade() {
                let window = talk.window.get();
                talk.click(Click::Compose { window, at, extend });
            }
        });
        let weak = Rc::downgrade(self);
        self.composer.on_written(move |text, cursor| {
            if let Some(talk) = weak.upgrade()
                && let Some(written) = &*talk.on_written.borrow()
            {
                written(text, cursor);
            }
        });
        let weak = Rc::downgrade(self);
        self.composer.on_given(move |given| {
            let Some(talk) = weak.upgrade() else {
                return;
            };
            match given {
                Given::Files(files) => {
                    if let Some(take) = &*talk.on_files.borrow() {
                        take(files);
                    }
                }
                Given::Picture(picture) => {
                    if let Some(take) = &*talk.on_image.borrow() {
                        take(picture);
                    }
                }
            }
        });
        let beside = gtk::GestureClick::new();
        beside.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        beside.connect_pressed(move |gesture, _, x, y| {
            let place = graphene::Point::new(x as f32, y as f32);
            let hides = weak.upgrade().is_some_and(|talk| {
                let popup = talk.place.imp().parts.get().map(|parts| &parts.popup);
                popup
                    .filter(|popup| popup.is_visible())
                    .is_some_and(|popup| {
                        let bounds = popup.compute_bounds(&talk.root);
                        bounds.is_some_and(|bounds| !bounds.contains_point(&place))
                    })
            });
            if !hides && let Some(talk) = weak.upgrade() {
                talk.focus_at(&place);
            }
            gesture.set_state(if hides {
                gtk::EventSequenceState::Claimed
            } else {
                gtk::EventSequenceState::Denied
            });
        });
        let weak = Rc::downgrade(self);
        beside.connect_released(move |_, _, _, _| {
            if let Some(talk) = weak.upgrade() {
                talk.click(Click::Away);
            }
        });
        self.root.add_controller(beside);

        let composer = self.composer.clone();
        self.place
            .imp()
            .resized
            .replace(Some(Box::new(move |height| composer.set_room(height))));
    }
}

glib::wrapper! {
    /// Where the pieces stand.
    pub struct Place(ObjectSubclass<place::Place>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

mod place {
    use std::cell::OnceCell;

    use super::*;

    pub struct Parts {
        pub messages: gtk::Widget,
        pub activity: gtk::Widget,
        pub crew: gtk::Widget,
        pub served: gtk::Widget,
        pub notice: gtk::Widget,
        pub composer: gtk::Widget,
        pub question: Asked,
        pub offers: gtk::Widget,
        pub popup: gtk::Widget,
    }

    impl Parts {
        /// The last one on top.
        pub fn all(&self) -> [&gtk::Widget; 9] {
            [
                &self.messages,
                &self.activity,
                &self.crew,
                &self.served,
                &self.notice,
                &self.composer,
                self.question.upcast_ref(),
                &self.offers,
                &self.popup,
            ]
        }
    }

    type Resized = Box<dyn Fn(i32)>;

    #[derive(Default)]
    pub struct Place {
        pub parts: OnceCell<Parts>,
        /// The popup has the agent's whole screen.
        pub whole: Cell<bool>,
        /// Called with the window's height before it is laid out.
        pub resized: RefCell<Option<Resized>>,
        height: Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Place {
        const NAME: &'static str = "MphTalk";
        type Type = super::Place;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("desk-talk");
        }
    }

    impl ObjectImpl for Place {
        fn constructed(&self) {
            self.parent_constructed();
            self.obj().set_overflow(gtk::Overflow::Hidden);
        }

        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Place {
        fn measure(&self, _: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            (0, 0, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _: i32) {
            let Some(parts) = self.parts.get() else {
                return;
            };
            if self.height.replace(height) != height
                && let Some(resized) = &*self.resized.borrow()
            {
                resized(height);
            }
            let wide = column(width);
            let x = (width - wide) / 2;
            // From the bottom up; the messages get what is left.
            let bottom = height - MARGIN;
            let mut top = bottom;
            let lines = [&parts.notice, &parts.served, &parts.crew, &parts.activity];
            let over: i32 = lines
                .into_iter()
                .filter(|part| part.should_layout())
                .map(|part| tall(part, wide) + GAP)
                .sum();
            for part in [
                &parts.composer,
                parts.question.upcast_ref(),
                &parts.notice,
                &parts.served,
                &parts.crew,
                &parts.activity,
            ] {
                if !part.should_layout() {
                    continue;
                }
                let tall = if part == &parts.question {
                    let whole = (top - MARGIN - over).max(1);
                    let most = (height * 3 / 4).min(whole);
                    parts.question.tall(wide, most, whole)
                } else {
                    tall(part, wide)
                };
                put(part, x, top - tall, wide, tall);
                top -= tall + GAP;
            }
            put(&parts.messages, 0, 0, width, top.max(0));
            if parts.offers.should_layout() {
                let tall = tall(&parts.offers, wide);
                let under = tall_of(&parts.composer, wide);
                put(&parts.offers, x, bottom - under - 6 - tall, wide, tall);
            }
            if parts.popup.should_layout() {
                let tall = tall(&parts.popup, wide);
                let y = if self.whole.get() {
                    (height - tall) / 2
                } else {
                    bottom - tall
                };
                put(&parts.popup, x, y.max(0), wide, tall);
            }
        }
    }

    fn tall_of(part: &gtk::Widget, wide: i32) -> i32 {
        if part.should_layout() {
            tall(part, wide)
        } else {
            0
        }
    }

    fn tall(part: &gtk::Widget, wide: i32) -> i32 {
        part.measure(gtk::Orientation::Vertical, wide).1
    }

    fn put(part: &gtk::Widget, x: i32, y: i32, width: i32, height: i32) {
        // GTK insists on being asked, whatever comes of it.
        part.measure(gtk::Orientation::Horizontal, -1);
        let to = gsk::Transform::new().translate(&graphene::Point::new(x as f32, y as f32));
        part.allocate(width, height, -1, Some(to));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_has_the_width_of_the_column() {
        assert_eq!(column(1400), 880);
        assert_eq!(column(1200), 768);
        assert_eq!(column(900), 700);
        assert_eq!(column(500), 468);
    }

    #[test]
    fn a_popup_with_the_whole_screen_fits_into_its_window() {
        assert_eq!(inside(1200, 800), (744, 600));
        let (_, tall) = inside(400, 180);
        assert!(tall + TITLE + INSET <= 180);
    }
}
