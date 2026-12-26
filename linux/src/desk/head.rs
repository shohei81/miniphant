//! The line on top of a window while its tab has several: whose it is and
//! what it shows, and under the pointer the buttons that split and close it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::pango;
use gtk::prelude::*;
use mphant_desk::{Click, Head, Part, View, Window, WindowId};

use super::icon::{self, Icon};
use super::{Callback, label, set_class};
use crate::l10n::tr;

pub struct WindowHead {
    pub root: gtk::Widget,
    icon: Icon,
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
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        root.add_css_class("desk-head");
        let icon = Icon::new("agent-shell", 14);
        root.append(&icon);
        let name = label(&["desk-head-name"], pango::EllipsizeMode::End);
        root.append(&name);
        let detail = label(&["desk-head-detail"], pango::EllipsizeMode::Middle);
        detail.set_hexpand(true);
        root.append(&detail);
        let split = icon::button("columns-2", 14, tr("Split right", "右に分割"));
        let below = icon::button("rows-2", 14, tr("Split below", "下に分割"));
        let close = icon::button("x", 14, tr("Close window", "ウィンドウを閉じる"));
        for button in [&split, &below, &close] {
            button.add_css_class("desk-head-button");
            button.set_focusable(false);
            root.append(button);
        }

        let head = Rc::new(Self {
            root: root.upcast(),
            icon,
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

    pub fn show(&self, window: &Window, head: &Head) {
        self.window.set((window.id, window.part));
        set_class(&self.root, "focused", window.focused);
        if self.shown.borrow().as_ref() == Some(head) {
            return;
        }
        self.icon.set_or_hide(head.icon.as_deref());
        self.name.set_text(&head.name);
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
