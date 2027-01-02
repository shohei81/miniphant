//! The line on top of a window while its tab has several, or while it shows
//! something one went to: the way back, whose it is and what it shows, and
//! under the pointer the buttons that split and close it. Over a page are always those
//! for what one does with it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::pango;
use gtk::prelude::*;
use mphant_desk::{Click, Head, PageShown, Part, View, WayBack, Window, WindowId};

use super::icon::{self, Icon};
use super::moment::Saying;
use super::status::shows;
use super::{Callback, label, set_class};
use crate::l10n::tr;
use crate::widgets::{self, MenuItem};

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
    page: PageTools,
    /// Split, split below and close.
    buttons: [gtk::Button; 3],
    icon: Icon,
    machine: gtk::Label,
    number: gtk::Label,
    name: gtk::Label,
    detail: gtk::Label,
    window: Cell<(WindowId, Part)>,
    shown: RefCell<Option<Head>>,
    on_act: Callback<dyn Fn(Act)>,
}

/// The buttons over a page.
struct PageTools {
    shown: Rc<RefCell<Option<PageShown>>>,
    /// Back in the page.
    back: gtk::Button,
    rest: gtk::Box,
    reload: gtk::Button,
    phone: gtk::Button,
    tell: gtk::Button,
    more: gtk::Button,
}

impl PageTools {
    fn new() -> Self {
        let button = |icon: &str| {
            let button = icon::button(icon, 14, "");
            button.add_css_class("desk-head-button");
            button.set_focusable(false);
            button
        };
        let tools = Self {
            shown: Rc::default(),
            back: button("chevron-left"),
            rest: gtk::Box::new(gtk::Orientation::Horizontal, 0),
            reload: button("refresh-cw"),
            phone: button("smartphone"),
            tell: button("message-square"),
            more: button("ellipsis"),
        };
        for button in [&tools.reload, &tools.phone, &tools.tell, &tools.more] {
            tools.rest.append(button);
        }
        icon::set_button(&tools.more, "ellipsis", tr("More", "その他"));
        tools.back.set_visible(false);
        tools.rest.set_visible(false);
        let shown = tools.shown.clone();
        tools.more.connect_clicked(move |more| {
            if let Some(page) = &*shown.borrow() {
                widgets::open_menu(more, less_needed(page));
            }
        });
        tools
    }

    fn show(&self, page: Option<&PageShown>, keys: impl Fn(&str) -> String) {
        if self.shown.borrow().as_ref() == page {
            return;
        }
        self.back.set_visible(page.is_some_and(|page| page.back));
        self.rest.set_visible(page.is_some());
        if let Some(page) = page {
            for (button, icon, says, command) in [
                (
                    &self.back,
                    "chevron-left",
                    tr("Back in the page", "ページを戻る"),
                    "page.back",
                ),
                (
                    &self.reload,
                    "refresh-cw",
                    tr("Reload", "再読み込み"),
                    "page.reload",
                ),
                (
                    &self.phone,
                    "smartphone",
                    tr("As on a phone", "スマホの幅で表示"),
                    "page.phone",
                ),
                (
                    &self.tell,
                    "message-square",
                    tr("Tell the agent", "エージェントに伝える"),
                    "read.quote",
                ),
            ] {
                icon::set_button(button, icon, says);
                let keys = keys(command);
                if !keys.is_empty() {
                    button.set_tooltip_text(Some(&format!("{says}  {keys}")));
                }
            }
            set_class(&self.phone, "on", page.phone);
            self.phone
                .update_state(&[gtk::accessible::State::Pressed(if page.phone {
                    gtk::AccessibleTristate::True
                } else {
                    gtk::AccessibleTristate::False
                })]);
            self.tell.set_sensitive(page.here);
        }
        self.shown.replace(page.cloned());
    }
}

fn less_needed(page: &PageShown) -> Vec<MenuItem> {
    let item = |icon, text: &str, command| MenuItem::new(icon, text, "win.run", command);
    let browser = tr("Open in the browser", "ブラウザで開く");
    let items = [
        page.forward
            .then(|| item("arrow-right", tr("Forward", "進む"), "page.forward")),
        Some(item("external-link", browser, "read.link")),
        Some(item(
            "copy",
            tr("Copy the address", "アドレスをコピー"),
            "read.copy_line",
        )),
        page.file.then(|| {
            item(
                "code-xml",
                tr("Show the source", "ソースを表示"),
                "read.open",
            )
        }),
        Some(item(
            "columns-2",
            tr("Split right", "右に分割"),
            "window.vsplit",
        )),
        Some(item(
            "rows-2",
            tr("Split below", "下に分割"),
            "window.split",
        )),
    ];
    items.into_iter().flatten().collect()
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
        let page = PageTools::new();
        root.append(&page.back);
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
        root.append(&page.rest);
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
        let over = page.rest.clone();
        pointer.connect_contains_pointer_notify(move |pointer| {
            // A page's menu has the splits.
            if !over.is_visible() {
                for button in &buttons {
                    button.set_visible(pointer.contains_pointer());
                }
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
            page,
            buttons: [split.clone(), below.clone(), close.clone()],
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
        for (button, command) in [
            (&head.page.back, "page.back"),
            (&head.page.reload, "page.reload"),
            (&head.page.phone, "page.phone"),
            (&head.page.tell, "read.quote"),
        ] {
            let weak = Rc::downgrade(&head);
            button.connect_clicked(move |_| {
                if let Some(head) = weak.upgrade()
                    && let Some(does) = &*head.on_act.borrow()
                {
                    does(Act::Run(command));
                }
            });
        }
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

    /// With the page that is under it; `keys` tells those of a command.
    pub fn show_page(&self, page: Option<&PageShown>, keys: impl Fn(&str) -> String) {
        if self.page.rest.is_visible() != page.is_some() {
            let [split, below, close] = &self.buttons;
            split.set_visible(false);
            below.set_visible(false);
            close.set_visible(page.is_some());
        }
        self.page.show(page, keys);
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
