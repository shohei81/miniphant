//! The line on top of a window while its tab has several, or while it shows
//! something one went to: the way back, whose it is and what it shows, and
//! under the pointer the buttons that split and close it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::pango;
use gtk::prelude::*;
use mphant_desk::{Click, Head, Part, View, WayBack, Window, WindowId};

use super::icon::{self, Icon};
use super::moment::Saying;
use super::status::shows;
use super::{Callback, label, set_class};
use crate::l10n::tr;

/// A head narrower than this has no room for the key of the way back.
const NARROW: f64 = 400.0;
/// The way back is cut only when it is longer than this, in characters, or
/// than what leaves a word's room for what is on show.
const LONG: f64 = 28.0;
const WORD: f64 = 130.0;

pub struct WindowHead {
    pub root: gtk::Widget,
    /// Where one came from, and the line behind it.
    way: gtk::Box,
    back: gtk::Button,
    /// Of the session that is there.
    from: gtk::Label,
    place: gtk::Label,
    key: gtk::Box,
    icon: Icon,
    machine: gtk::Label,
    number: gtk::Label,
    name: gtk::Label,
    detail: gtk::Label,
    window: Cell<(WindowId, Part)>,
    shown: RefCell<Option<Head>>,
    on_act: Callback<dyn Fn(Act)>,
}

/// What a head is there for.
pub enum Act {
    Click(Click),
    /// One of the desk's commands, once the window has the keyboard.
    Run(&'static str),
}

impl WindowHead {
    pub fn new() -> Rc<Self> {
        let root = gtk::Box::builder()
            .spacing(6)
            .accessible_role(gtk::AccessibleRole::Toolbar)
            .css_classes(["desk-head"])
            .build();
        let way = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        content.append(&Icon::new("chevron-left", 14));
        let from = label(&["desk-number"], pango::EllipsizeMode::None);
        content.append(&from);
        let place = label(&[], pango::EllipsizeMode::End);
        content.append(&place);
        let key = super::keys("");
        content.append(&key);
        let back = gtk::Button::builder()
            .child(&content)
            .focusable(false)
            .valign(gtk::Align::Center)
            .css_classes(["desk-head-back"])
            .build();
        way.append(&back);
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        line.add_css_class("desk-head-line");
        line.set_valign(gtk::Align::Center);
        way.append(&line);
        root.append(&way);
        let icon = Icon::new("agent-shell", 14);
        root.append(&icon);
        let machine = super::machine();
        root.append(&machine);
        let number = label(&["desk-number"], pango::EllipsizeMode::None);
        root.append(&number);
        let name = label(&["desk-head-name"], pango::EllipsizeMode::End);
        let detail = label(&["desk-head-detail"], pango::EllipsizeMode::Middle);
        let says = Saying::new(&[name.upcast_ref(), detail.upcast_ref()], 6, 36);
        says.set_hexpand(true);
        root.append(&says);
        let split = icon::button("columns-2", 14, tr("Split right", "右に分割"));
        let below = icon::button("rows-2", 14, tr("Split below", "下に分割"));
        let close = icon::button("x", 14, tr("Close window", "ウィンドウを閉じる"));
        let buttons = [split.clone(), below.clone(), close.clone()];
        for button in &buttons {
            button.add_css_class("desk-head-button");
            button.set_focusable(false);
            button.set_visible(false);
            root.append(button);
        }
        // Else they take the room of the words.
        let pointer = gtk::EventControllerMotion::new();
        pointer.connect_contains_pointer_notify(move |pointer| {
            for button in &buttons {
                button.set_visible(pointer.contains_pointer());
            }
        });
        root.add_controller(pointer);

        let head = Rc::new(Self {
            root: root.upcast(),
            way,
            back,
            from,
            place,
            key,
            icon,
            machine,
            number,
            name,
            detail,
            window: Cell::new((0, Part::Reading)),
            shown: RefCell::default(),
            on_act: RefCell::default(),
        });
        let does = |act: fn(WindowId, Part) -> Act| {
            let weak = Rc::downgrade(&head);
            move || {
                if let Some(head) = weak.upgrade()
                    && let Some(does) = &*head.on_act.borrow()
                {
                    let (window, part) = head.window.get();
                    does(act(window, part));
                }
            }
        };
        let act = does(|window, _| Act::Click(Click::Back { window }));
        head.back.connect_clicked(move |_| act());
        let act = does(|window, _| Act::Click(Click::Split { window }));
        split.connect_clicked(move |_| act());
        // The press below gave the window the keyboard.
        let act = does(|_, _| Act::Run("window.split"));
        below.connect_clicked(move |_| act());
        let act = does(|window, _| Act::Click(Click::CloseWindow { window }));
        close.connect_clicked(move |_| act());
        let act = does(|window, part| Act::Click(Click::Window { window, part }));
        let press = gtk::GestureClick::new();
        press.set_propagation_phase(gtk::PropagationPhase::Capture);
        press.connect_pressed(move |_, _, _, _| act());
        head.root.add_controller(press);
        head
    }

    pub fn on_act(&self, action: impl Fn(Act) + 'static) {
        *self.on_act.borrow_mut() = Some(Box::new(action));
    }

    fn show_back(&self, back: Option<&WayBack>, width: f64) {
        self.way.set_visible(back.is_some());
        set_class(&self.root, "away", back.is_some());
        let Some(back) = back else { return };
        let is_number = |text: &str| text.chars().all(|c| c.is_ascii_digit());
        let numbered = back.text.split_once(' ');
        let (number, place) = numbered
            .filter(|(number, _)| is_number(number))
            .unwrap_or(("", &back.text));
        super::set_or_hide(&self.from, number);
        self.place.set_text(place);
        let long = place.chars().count() as i32;
        let room = ((width - WORD) / 7.0).clamp(5.0, LONG) as i32;
        let is_cut = long > room;
        let most = if is_cut { room } else { -1 };
        self.place.set_width_chars(most);
        self.place.set_max_width_chars(most);
        self.place.set_ellipsize(if is_cut {
            pango::EllipsizeMode::End
        } else {
            pango::EllipsizeMode::None
        });
        super::set_keys(&self.key, &back.key);
        self.key
            .set_visible(!back.key.is_empty() && width >= NARROW);
        let says = tr(
            format!("Back to {}", back.text),
            format!("{}に戻る", back.text),
        );
        crate::widgets::name(&self.back, &says);
        let keys = if back.key.is_empty() {
            says
        } else {
            format!("{says}  {}", back.key)
        };
        self.back.set_tooltip_text(Some(&keys));
    }

    /// `keyed`: its window has the keyboard, which is worth a word only where
    /// there are others.
    pub fn show(&self, window: &Window, head: &Head, keyed: bool) {
        self.window.set((window.id, window.part));
        set_class(&self.root, "focused", window.focused);
        set_class(&self.root, "keyed", keyed);
        if self.shown.borrow().as_ref() == Some(head) {
            return;
        }
        self.show_back(head.back.as_ref(), head.frame.width);
        // The way back names the session already.
        let number = head.number.as_deref().unwrap_or("");
        let is_named = head
            .back
            .as_ref()
            .is_some_and(|back| back.text == format!("{number} {}", head.name));
        let shown = shows(&window.view).filter(|_| is_named);
        self.icon.set_or_hide(shown.or(head.icon.as_deref()));
        let is_named = shown.is_some();
        super::name_machine(&self.machine, head.machine.as_deref());
        super::set_or_hide(&self.number, if is_named { "" } else { number });
        super::set_or_hide(&self.name, if is_named { "" } else { &head.name });
        set_class(&self.detail, "alone", is_named);
        // A session's title is in the sidebar already; what it works on is
        // not.
        let detail = match (&window.view, &head.branch) {
            (View::Session { .. }, Some(branch)) => branch,
            _ => &head.detail,
        };
        self.detail.set_text(detail);
        self.shown.replace(Some(head.clone()));
    }
}
