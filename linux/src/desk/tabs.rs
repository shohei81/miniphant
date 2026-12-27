//! The tabs over the windows, there once there are two. Those there is no
//! room for are counted at the bar's ends.

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;

use gtk::subclass::prelude::*;
use gtk::{glib, pango, prelude::*};
use mphant_desk::{MoreTabs, Tab};

use super::icon::{self, Icon};
use super::{Callback, label, set_class};
use crate::l10n::tr;
use crate::{list, panes, widgets};

/// How wide a tab is.
const LEAST: i32 = 120;
const MOST: i32 = 220;
/// Between two of them.
const GAP: i32 = 4;
/// What stands at an end when there are more takes this much of the bar.
const END: i32 = 48;

pub struct TabBar {
    pub root: gtk::Widget,
    bar: Bar,
    /// For the tabs before those on show, and for the ones after them.
    ends: [End; 2],
    /// All tabs, on show or not.
    tabs: RefCell<Vec<Tab>>,
    /// The index of the first one on show.
    first: Cell<u32>,
    items: RefCell<Vec<Item>>,
    /// How wide the bar is, and how many tabs it was last said to have room
    /// for.
    width: Cell<i32>,
    told: Cell<u32>,
    on_tab: Callback<dyn Fn(u32)>,
    on_close: Callback<dyn Fn(u32)>,
    on_room: Callback<dyn Fn(u32)>,
}

struct Item {
    root: gtk::Box,
    icon: Icon,
    number: gtk::Label,
    title: gtk::Label,
    slot: gtk::Stack,
    pointer: gtk::EventControllerMotion,
}

/// The tabs one side has no room for: `‹ 12`, `57 ›`.
struct End {
    button: gtk::Button,
    count: gtk::Label,
    dot: gtk::Box,
}

/// How many tabs a bar has room for, each wide enough to be read, when there
/// are `count`.
fn room(width: i32, count: usize) -> u32 {
    let fit = |width: i32| ((width + GAP) / (LEAST + GAP)).max(1) as u32;
    let all = fit(width);
    if count <= all as usize {
        all
    } else {
        fit(width - 2 * END)
    }
}

impl TabBar {
    pub fn new() -> Rc<Self> {
        let bar: Bar = glib::Object::new();
        bar.add_css_class("desk-tabs");
        bar.set_visible(false);
        let ends = [
            End::new("chevron-left", true),
            End::new("chevron-right", false),
        ];
        for end in &ends {
            end.button.set_parent(&bar);
        }
        let _ = bar.imp().ends.set([0, 1].map(|at| ends[at].button.clone()));
        let this = Rc::new(Self {
            root: bar.clone().upcast(),
            bar,
            ends,
            tabs: RefCell::default(),
            first: Cell::new(0),
            items: RefCell::default(),
            width: Cell::new(0),
            told: Cell::new(0),
            on_tab: RefCell::default(),
            on_close: RefCell::default(),
            on_room: RefCell::default(),
        });
        let weak = Rc::downgrade(&this);
        let resized = move |width| {
            if let Some(bar) = weak.upgrade() {
                bar.width.set(width);
                bar.tell_room();
            }
        };
        let _ = this.bar.imp().resized.set(Box::new(resized));
        this.listen_to_ends();
        this
    }

    /// A tab was clicked: its index.
    pub fn on_tab(&self, action: impl Fn(u32) + 'static) {
        *self.on_tab.borrow_mut() = Some(Box::new(action));
    }

    /// A tab's close button was clicked, or the tab with the middle button.
    pub fn on_close(&self, action: impl Fn(u32) + 'static) {
        *self.on_close.borrow_mut() = Some(Box::new(action));
    }

    /// There is room for another number of tabs. Called while the bar is laid
    /// out, too.
    pub fn on_room(&self, action: impl Fn(u32) + 'static) {
        *self.on_room.borrow_mut() = Some(Box::new(action));
    }

    fn tell_room(&self) {
        let count = self.tabs.borrow().len();
        // One alone is not drawn, and there is no width before the first
        // layout.
        if count < 2 || self.width.get() == 0 {
            return;
        }
        let room = room(self.width.get(), count);
        if self.told.replace(room) != room
            && let Some(tell) = &*self.on_room.borrow()
        {
            tell(room);
        }
    }

    /// Of `tabs`, all there are, those are drawn that are [`Tab::shown`];
    /// `before` and `after` count the others.
    pub fn show(self: &Rc<Self>, tabs: &[Tab], before: MoreTabs, after: MoreTabs) {
        if *self.tabs.borrow() == tabs {
            return;
        }
        self.tabs.replace(tabs.to_vec());
        self.root.set_visible(tabs.len() > 1);
        let first = tabs.iter().position(|tab| tab.shown).unwrap_or(0);
        self.first.set(first as u32);
        let on_show = tabs.iter().filter(|tab| tab.shown).count();
        // Taken out: GTK may tell of the pointer while tabs come and go.
        let mut items = self.items.take();
        for gone in items.drain(on_show.min(items.len())..) {
            gone.root.unparent();
        }
        for at in items.len()..on_show {
            let item = self.item(at);
            item.root
                .insert_before(&self.bar, Some(&self.ends[1].button));
            items.push(item);
        }
        for (item, tab) in items.iter().zip(&tabs[first..]) {
            item.show(tab);
        }
        self.items.replace(items);
        for (end, more) in self.ends.iter().zip([before, after]) {
            end.show(more);
        }
        self.tell_room();
    }

    fn listen_to_ends(self: &Rc<Self>) {
        for (at, end) in self.ends.iter().enumerate() {
            let weak = Rc::downgrade(self);
            end.button.connect_clicked(move |_| {
                let Some(bar) = weak.upgrade() else { return };
                let hidden = bar.hidden(at);
                // The nearest one.
                let to = if at == 0 {
                    hidden.last()
                } else {
                    hidden.first()
                };
                if let Some((index, _)) = to {
                    bar.go(*index);
                }
            });
            let click = gtk::GestureClick::new();
            click.set_button(gtk::gdk::BUTTON_SECONDARY);
            let weak = Rc::downgrade(self);
            click.connect_pressed(move |gesture, _, _, _| {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                if let Some(bar) = weak.upgrade() {
                    bar.list(at);
                }
            });
            end.button.add_controller(click);
        }
    }

    /// The tabs there is no room for at an end, with their indices.
    fn hidden(&self, end: usize) -> Vec<(u32, Tab)> {
        let first = self.first.get();
        let tabs = self.tabs.borrow();
        let all = (0..).zip(tabs.iter()).filter(|(_, tab)| !tab.shown);
        all.filter(|(index, _)| (*index < first) == (end == 0))
            .map(|(index, tab)| (index, tab.clone()))
            .collect()
    }

    /// Lists the hidden tabs of an end, to go to one.
    fn list(self: &Rc<Self>, end: usize) {
        let hidden = self.hidden(end);
        let nearest = if end == 0 {
            hidden.len().saturating_sub(1)
        } else {
            0
        };
        let (indices, items): (Vec<u32>, Vec<list::Item>) = hidden
            .into_iter()
            .map(|(index, tab)| {
                let item = list::Item {
                    title: name(&tab),
                    icon: tab.icon,
                    ..list::Item::default()
                };
                (index, item)
            })
            .unzip();
        if items.is_empty() {
            return;
        }
        let weak = Rc::downgrade(self);
        let button = self.ends[end].button.upcast_ref();
        list::open(button, &items, nearest, 304, move |chose| {
            let Some(bar) = weak.upgrade() else { return };
            match chose {
                list::Chose::Moved(_) => {}
                list::Chose::Took(at) => bar.go(indices[at]),
                list::Chose::Left => widgets::give_keyboard_back(&bar.root),
            }
        });
    }

    fn go(&self, index: u32) {
        if let Some(go) = &*self.on_tab.borrow() {
            go(index);
        }
    }

    /// Closes the tab at a place. It goes with it: not while a button is still
    /// down on it, or GTK would lose the next click.
    fn close_soon(self: &Rc<Self>, at: usize) {
        let weak = Rc::downgrade(self);
        let index = self.first.get() + at as u32;
        gtk::glib::idle_add_local_once(move || {
            if let Some(bar) = weak.upgrade()
                && let Some(close) = &*bar.on_close.borrow()
            {
                close(index);
            }
        });
    }

    /// The tab at a place among those on show.
    fn item(self: &Rc<Self>, at: usize) -> Item {
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        root.add_css_class("desk-tab");
        root.set_accessible_role(gtk::AccessibleRole::Tab);
        let middle = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        middle.set_hexpand(true);
        middle.set_halign(gtk::Align::Center);
        let icon = Icon::new("agent-shell", 14);
        middle.append(&icon);
        let number = label(&["desk-number"], pango::EllipsizeMode::None);
        middle.append(&number);
        let title = label(&[], pango::EllipsizeMode::End);
        title.set_max_width_chars(20);
        middle.append(&title);
        root.append(&middle);

        let slot = gtk::Stack::new();
        slot.set_valign(gtk::Align::Center);
        let nothing = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        slot.add_named(&nothing, Some("none"));
        slot.add_named(&widgets::dot(), Some("dot"));
        let close = icon::button("x", 14, tr("Close tab", "タブを閉じる"));
        close.add_css_class("desk-tab-close");
        close.set_focusable(false);
        slot.add_named(&close, Some("close"));
        root.append(&slot);

        let weak = Rc::downgrade(self);
        close.connect_clicked(move |_| {
            if let Some(bar) = weak.upgrade() {
                bar.close_soon(at);
            }
        });
        // The close button takes the dot's place under the pointer.
        let pointer = gtk::EventControllerMotion::new();
        let weak = Rc::downgrade(self);
        pointer.connect_contains_pointer_notify(move |_| {
            if let Some(bar) = weak.upgrade()
                && let (Some(item), Some(tab)) = (
                    bar.items.borrow().get(at),
                    bar.tabs.borrow().get(bar.first.get() as usize + at),
                )
            {
                item.show(tab);
            }
        });
        root.add_controller(pointer.clone());
        let click = gtk::GestureClick::new();
        click.set_button(0);
        let weak = Rc::downgrade(self);
        click.connect_pressed(move |gesture, _, _, _| {
            let Some(bar) = weak.upgrade() else {
                return;
            };
            if gesture.current_button() == gtk::gdk::BUTTON_PRIMARY {
                bar.go(bar.first.get() + at as u32);
            }
        });
        let weak = Rc::downgrade(self);
        click.connect_released(move |gesture, _, _, _| {
            if gesture.current_button() == gtk::gdk::BUTTON_MIDDLE
                && let Some(bar) = weak.upgrade()
            {
                bar.close_soon(at);
            }
        });
        root.add_controller(click);
        Item {
            root,
            icon,
            number,
            title,
            slot,
            pointer,
        }
    }
}

impl Item {
    fn show(&self, tab: &Tab) {
        self.icon.set_or_hide(tab.icon.as_deref());
        super::set_or_hide(&self.number, tab.number.as_deref().unwrap_or(""));
        self.title.set_text(&tab.title);
        set_class(&self.root, "current", tab.current);
        let pointed = self.pointer.contains_pointer();
        self.slot.set_visible_child_name(if pointed {
            "close"
        } else if tab.waiting {
            "dot"
        } else {
            "none"
        });
        self.root
            .update_property(&[gtk::accessible::Property::Label(&says(
                &name(tab),
                tab.waiting,
            ))]);
        self.root
            .update_state(&[gtk::accessible::State::Selected(Some(tab.current))]);
    }
}

/// Its title, after its session's number where another has the same.
fn name(tab: &Tab) -> String {
    match &tab.number {
        Some(number) => format!("{number} {}", tab.title),
        None => tab.title.clone(),
    }
}

/// What a tab is to those who do not see the dot on it.
fn says(title: &str, waiting: bool) -> String {
    if waiting {
        let waits = tr("waits for you", "あなたを待っています");
        format!("{title}, {waits}")
    } else {
        title.to_owned()
    }
}

impl End {
    /// `before`: its icon stands before the number.
    fn new(name: &str, before: bool) -> Self {
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        content.set_halign(gtk::Align::Center);
        let count = label(&[], pango::EllipsizeMode::None);
        let icon = Icon::new(name, 14);
        if before {
            content.append(&icon);
            content.append(&count);
        } else {
            content.append(&count);
            content.append(&icon);
        }
        let dot = widgets::dot();
        dot.set_halign(gtk::Align::End);
        dot.set_valign(gtk::Align::Start);
        dot.set_can_target(false);
        dot.add_css_class("on-icon");
        let both = gtk::Overlay::new();
        both.set_child(Some(&content));
        both.add_overlay(&dot);
        let button = gtk::Button::builder()
            .child(&both)
            .focusable(false)
            .visible(false)
            .css_classes(["desk-more-tabs"])
            .build();
        Self { button, count, dot }
    }

    fn show(&self, more: MoreTabs) {
        let count = more.count;
        self.button.set_visible(count > 0);
        self.count.set_text(&count.to_string());
        self.dot.set_visible(more.waiting);
        let title = tr(
            format!("{count} more tab{}", if count == 1 { "" } else { "s" }),
            format!("ほか{count}個のタブ"),
        );
        self.button.set_tooltip_text(Some(&title));
        self.button
            .update_property(&[gtk::accessible::Property::Label(&says(
                &title,
                more.waiting,
            ))]);
    }
}

glib::wrapper! {
    /// Shares its width among the tabs, between what stands at its ends.
    pub struct Bar(ObjectSubclass<bar::Bar>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

mod bar {
    use super::*;

    type Resized = Box<dyn Fn(i32)>;

    #[derive(Default)]
    pub struct Bar {
        /// The first and the last child; the tabs are between them.
        pub ends: OnceCell<[gtk::Button; 2]>,
        /// Called with another width while the bar is laid out.
        pub resized: OnceCell<Resized>,
        width: Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Bar {
        const NAME: &'static str = "MphTabBar";
        type Type = super::Bar;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_accessible_role(gtk::AccessibleRole::TabList);
        }
    }

    impl Bar {
        fn children(&self) -> impl Iterator<Item = gtk::Widget> {
            std::iter::successors(self.obj().first_child(), gtk::Widget::next_sibling)
        }
    }

    impl ObjectImpl for Bar {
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

    impl WidgetImpl for Bar {
        fn measure(&self, orientation: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            // It takes the width there is, whatever stands in it: how many
            // tabs do is decided by that width.
            if orientation == gtk::Orientation::Horizontal {
                return (0, 0, -1, -1);
            }
            let tall = self
                .children()
                .map(|child| child.measure(orientation, -1).1);
            let tall = tall.max().unwrap_or(0);
            (tall, tall, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _: i32) {
            if self.width.replace(width) != width
                && let Some(resized) = self.resized.get()
            {
                resized(width);
            }
            let Some([before, after]) = self.ends.get() else {
                return;
            };
            let (mut x, mut end) = (0, width);
            if before.should_layout() {
                panes::put(before, 0, 0, END - GAP, height);
                x = END;
            }
            if after.should_layout() {
                end -= END;
                panes::put(after, end + GAP, 0, END - GAP, height);
            }
            let is_end = |child: &gtk::Widget| {
                let ends: [&gtk::Widget; 2] = [before.upcast_ref(), after.upcast_ref()];
                ends.contains(&child)
            };
            let tabs: Vec<_> = self.children().filter(|child| !is_end(child)).collect();
            let count = tabs.len() as i32;
            if count == 0 {
                return;
            }
            let share = ((end - x + GAP) / count - GAP).min(MOST);
            for tab in tabs {
                let least = tab.measure(gtk::Orientation::Horizontal, -1).0;
                let wide = share.max(least);
                panes::put(&tab, x, 0, wide, height);
                x += wide + GAP;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_stands_at_the_ends_takes_its_room_only_when_there_are_more() {
        assert_eq!(room(1000, 3), 8);
        assert_eq!(room(1000, 8), 8);
        assert_eq!(room(1000, 9), 7);
        // The current one is always there.
        assert_eq!(room(100, 5), 1);
    }
}
