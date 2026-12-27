//! The picker over the windows, or in the one that was just split: one line to
//! type in and what it finds. The field is a native one, so input methods work
//! in it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{glib, pango};
use mphant_desk::{ConnectAnswer, ConnectState, PickerRow, Rect, StripItem, StripPart};

use super::icon::{self, Icon};
use super::rows::{Kind, Rows};
use super::{Callback, label, set_class};
use crate::l10n::tr;
use crate::widgets;

/// How many rows are on show at most.
const ROWS: usize = 12;
/// How many there are over what a new session starts with, whose place the
/// list keeps also while it has fewer.
const HELD: usize = 8;

pub struct Picker {
    /// Covers the windows; hidden while nothing is picked.
    pub root: gtk::Widget,
    area: Area,
    glass: Icon,
    /// The `:` before the field.
    prefix: gtk::Label,
    field: gtk::Text,
    title: gtk::Label,
    ghost: gtk::Label,
    spinner: Icon,
    top: gtk::Box,
    list: gtk::Box,
    rows: Rc<Rows>,
    none: gtk::Label,
    /// What a new session starts with, each with its key.
    strip: gtk::Box,
    /// Whether it gets a working tree of its own, and on which branch.
    tree: gtk::Box,
    footnote: gtk::Label,
    /// A machine that is being added, in place of the field and the rows.
    connect: gtk::Box,
    shown: RefCell<Option<mphant_desk::Picker>>,
    composing: Rc<Cell<bool>>,
    /// The app itself changes the field.
    filling: Cell<bool>,
    on_typed: Callback<dyn Fn(&str)>,
    on_away: Callback<dyn Fn()>,
    on_strip: Rc<Callback<dyn Fn(StripPart)>>,
    on_connect: Rc<Callback<dyn Fn(ConnectAnswer)>>,
}

impl Picker {
    pub fn new() -> Rc<Self> {
        let card = gtk::Box::new(gtk::Orientation::Vertical, 0);
        card.add_css_class("desk-panel");
        card.add_css_class("floats");

        let title = label(&["desk-picker-title"], pango::EllipsizeMode::End);
        card.append(&title);
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        top.add_css_class("desk-picker-top");
        let glass = Icon::new("search", icon::SMALL);
        glass.add_css_class("desk-picker-glass");
        top.append(&glass);
        let prefix = label(&["desk-picker-prefix"], pango::EllipsizeMode::None);
        prefix.set_xalign(1.0);
        top.append(&prefix);
        let field = widgets::bare_field();
        let ghost = label(&["desk-picker-ghost"], pango::EllipsizeMode::End);
        ghost.set_can_target(false);
        ghost.set_halign(gtk::Align::Start);
        let typing = gtk::Overlay::new();
        typing.set_child(Some(&field));
        typing.add_overlay(&ghost);
        typing.set_clip_overlay(&ghost, true);
        top.append(&typing);
        let spinner = Icon::spinner();
        top.append(&spinner);
        card.append(&top);

        let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
        list.add_css_class("desk-picker-rows");
        let rows = Rows::new(ROWS, Kind::Found);
        // The way from the field to the row that is chosen: GTK does not pass
        // the active descendant on.
        field.update_relation(&[gtk::accessible::Relation::Controls(&[rows
            .root
            .upcast_ref()])]);
        list.append(&rows.root);
        let none = label(&["desk-picker-none"], pango::EllipsizeMode::End);
        none.set_text(tr("No matches", "一致なし"));
        list.append(&none);
        card.append(&list);
        let strip = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        strip.add_css_class("desk-strip");
        card.append(&strip);
        let tree = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        tree.add_css_class("desk-strip");
        tree.add_css_class("below");
        card.append(&tree);
        let footnote = widgets::text("", &["desk-footnote"]);
        card.append(&footnote);
        let connect = gtk::Box::new(gtk::Orientation::Vertical, 0);
        card.append(&connect);

        let area: Area = glib::Object::new();
        card.set_parent(&area);
        area.set_visible(false);

        let picker = Rc::new(Self {
            root: area.clone().upcast(),
            area,
            glass,
            prefix,
            field,
            title,
            ghost,
            spinner,
            top,
            list,
            rows,
            none,
            strip,
            tree,
            footnote,
            connect,
            shown: RefCell::new(None),
            composing: Rc::default(),
            filling: Cell::new(false),
            on_typed: RefCell::new(None),
            on_away: RefCell::new(None),
            on_strip: Rc::default(),
            on_connect: Rc::default(),
        });
        picker.listen(&card);
        picker
    }

    /// The field the query is typed in.
    pub fn field(&self) -> &gtk::Text {
        &self.field
    }

    /// An input method composes in the field: its keys are its own.
    pub fn composing(&self) -> bool {
        self.composing.get()
    }

    /// Types a letter of a command's name past the input method, and any digit
    /// of a command. False when the field is to have the key itself.
    pub fn type_name(&self, letter: char) -> bool {
        if !self.is_line() || self.composing() || !past_method(&self.before(), letter) {
            return false;
        }
        self.field.delete_selection();
        let mut at = self.field.position();
        self.field.insert_text(&letter.to_string(), &mut at);
        self.field.set_position(at);
        true
    }

    /// It is the line after `:`.
    fn is_line(&self) -> bool {
        let shown = self.shown.borrow();
        shown.as_ref().is_some_and(|picker| picker.prefix == ":")
    }

    /// What stands before the cursor, or before what is selected.
    fn before(&self) -> String {
        let at = match self.field.selection_bounds() {
            Some((from, _)) => from,
            None => self.field.position(),
        };
        self.field.text().chars().take(at as usize).collect()
    }

    /// On Wayland an input method has the keys before the app does, so it is
    /// off while a command's name is typed. Elsewhere it stays, as it may
    /// forget whether it was on.
    fn switch_method(&self) {
        if self.composing() || !self.field.display().backend().is_wayland() {
            return;
        }
        let off = self.is_line() && past_method(&self.before(), 'a');
        let method = off.then_some("gtk-im-context-simple");
        if self.field.im_module().as_deref() != method {
            self.field.set_im_module(method);
        }
    }

    /// The field's text changed by typing.
    pub fn on_typed(&self, action: impl Fn(&str) + 'static) {
        *self.on_typed.borrow_mut() = Some(Box::new(action));
    }

    /// A row was clicked.
    pub fn on_pick(&self, action: impl Fn(u32) + 'static) {
        self.rows.on_pick(action);
    }

    /// The click was beside the picker.
    pub fn on_away(&self, action: impl Fn() + 'static) {
        *self.on_away.borrow_mut() = Some(Box::new(action));
    }

    /// One of the choices below the rows was clicked.
    pub fn on_strip(&self, action: impl Fn(StripPart) + 'static) {
        *self.on_strip.borrow_mut() = Some(Box::new(action));
    }

    fn show_strips(&self, picker: &mphant_desk::Picker) {
        let before = self.shown.borrow();
        let before = before.as_ref();
        if before.is_none_or(|before| before.strip != picker.strip) {
            self.fill_strip(&self.strip, &picker.strip);
        }
        if before.is_none_or(|before| before.tree != picker.tree) {
            self.fill_strip(&self.tree, &picker.tree);
        }
        super::set_or_hide(&self.footnote, &picker.footnote);
    }

    fn fill_strip(&self, strip: &gtk::Box, items: &[StripItem]) {
        widgets::clear(strip);
        for item in items {
            let content = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            content.append(&super::keys(&item.key));
            if let Some(on) = item.on {
                content.append(&tick_box(on));
            }
            if let Some(icon) = &item.icon {
                content.append(&Icon::new(icon, 14));
            }
            let text = label(&[], pango::EllipsizeMode::End);
            text.set_text(&item.text);
            content.append(&text);
            let button = gtk::Button::builder()
                .child(&content)
                .focusable(false)
                .valign(gtk::Align::Center)
                .css_classes(["desk-strip-item"])
                .build();
            set_class(&button, "open", item.open);
            let says = match item.part {
                StripPart::Agent => tr("Agent", "エージェント"),
                StripPart::Model => tr("Model", "モデル"),
                StripPart::Effort => tr("Effort", "エフォート"),
                StripPart::Machine => tr("Machine", "マシン"),
                StripPart::Branch => tr("Branch", "ブランチ"),
                StripPart::Worktree => "",
            };
            if let Some(on) = item.on {
                let state = if on {
                    tr("on", "オン")
                } else {
                    tr("off", "オフ")
                };
                widgets::name(&button, &format!("{}: {state}", item.text));
            } else {
                widgets::name(&button, &format!("{says}: {}", item.text));
                button.update_state(&[gtk::accessible::State::Expanded(Some(item.open))]);
            }
            let (part, on_strip) = (item.part, self.on_strip.clone());
            button.connect_clicked(move |_| {
                // The button goes with it: not while it is still at work.
                let on_strip = on_strip.clone();
                glib::idle_add_local_once(move || {
                    if let Some(open) = &*on_strip.borrow() {
                        open(part);
                    }
                });
            });
            strip.append(&button);
        }
        strip.set_visible(!items.is_empty());
    }

    /// The user goes on with a machine that is being added, or gives up.
    pub fn on_connect(&self, action: impl Fn(ConnectAnswer) + 'static) {
        *self.on_connect.borrow_mut() = Some(Box::new(action));
    }

    fn show_connect(&self, connect: Option<&mphant_desk::Connect>) {
        while let Some(child) = self.connect.first_child() {
            self.connect.remove(&child);
        }
        // While it only connects, the rows stay.
        let connect = connect.filter(|connect| connect.state != ConnectState::Connecting);
        self.connect.set_visible(connect.is_some());
        self.top.set_visible(connect.is_none());
        let Some(connect) = connect else { return };
        let on_connect = self.on_connect.clone();
        let go: Rc<dyn Fn(ConnectAnswer)> = Rc::new(move |answer| {
            // The button may go with it: not while it is still at work.
            let on_connect = on_connect.clone();
            glib::idle_add_local_once(move || {
                if let Some(go) = &*on_connect.borrow() {
                    go(answer);
                }
            });
        });
        self.connect.append(&super::connect::view(connect, &go));
    }

    /// `within`: where its window stands, if it is for one.
    pub fn show(&self, picker: Option<&mphant_desk::Picker>, within: Option<Rect>) {
        let is_moved = self.area.imp().within.replace(within) != within;
        if is_moved {
            self.root.queue_allocate();
        }
        if !is_moved && self.shown.borrow().as_ref() == picker {
            return;
        }
        let before = self.shown.borrow().as_ref().map(|p| p.connect.clone());
        let connect = picker.map(|picker| picker.connect.clone());
        if before != connect {
            self.show_connect(connect.flatten().as_ref());
        }
        let Some(picker) = picker else {
            self.shown.replace(None);
            self.rows.leave();
            self.root.set_visible(false);
            self.fill("");
            return;
        };
        self.show_strips(picker);
        self.prefix.set_text(&picker.prefix);
        self.prefix.set_visible(!picker.prefix.is_empty());
        self.glass.set_visible(picker.prefix.is_empty());
        set_class(&self.top, "line", !picker.prefix.is_empty());
        self.title.set_text(&picker.title);
        self.field.set_placeholder_text(Some(&picker.placeholder));
        for named in [
            self.field.upcast_ref::<gtk::Widget>(),
            self.rows.root.upcast_ref(),
        ] {
            named.update_property(&[gtk::accessible::Property::Label(&picker.title)]);
        }
        self.spinner.set_visible(picker.busy);
        if !self.composing() {
            self.fill(&picker.query);
        }
        self.shown.replace(Some(picker.clone()));
        self.switch_method();
        let height = within.map_or_else(
            || self.root.parent().map_or(0, |area| area.height()),
            |window| window.height as i32,
        );
        self.rows.set_width(match (within, self.root.width()) {
            // Not laid out yet.
            (None, 0) => area::WIDTH,
            (within, width) => area::wide(within, width),
        });
        let all = picker.looking.iter().chain(&picker.rows);
        let mut groups: Vec<&str> = all.map(|row| row.group.as_str()).collect();
        groups.dedup();
        groups.retain(|group| !group.is_empty());
        let heads = groups.len() as i32 * area::GROUP;
        // What stands under the rows never moves.
        let (strip, most) = if picker.strip.is_empty() {
            (0, ROWS)
        } else {
            (area::STRIP + area::TREE, HELD)
        };
        let room = room(if height > 0 {
            (height - heads - strip).max(1)
        } else {
            0
        })
        .min(most);
        let state = picker.connect.as_ref().map(|connect| &connect.state);
        let connects = state == Some(&ConnectState::Connecting);
        // No error tells of a firewall that keeps the others' words out.
        let looking = picker.looking.clone().map(|row| PickerRow {
            detail: tr(
                "Allow mDNS (UDP 5353) in this computer's firewall",
                "ファイアウォールでmDNS（UDP 5353）を許可",
            )
            .to_owned(),
            ..row
        });
        let looking = looking.as_ref();
        self.rows
            .show_with(looking, &picker.rows, picker.chosen, connects, room);
        // A footnote says that something may have been missed.
        let nothing = picker.rows.is_empty()
            && !picker.busy
            && !picker.query.is_empty()
            && (picker.footnote.is_empty() || !picker.strip.is_empty());
        self.none.set_visible(nothing);
        let has_rows = looking.is_some() || !picker.rows.is_empty();
        let holds = !picker.strip.is_empty();
        // In a low window what stands under the rows comes first.
        set_class(&self.list, "holds", holds && room == HELD);
        self.list
            .set_visible((state.is_none() || connects) && (nothing || has_rows || holds));
        self.name_chosen();
        self.root.set_visible(true);
        self.place_ghost();
    }

    fn fill(&self, query: &str) {
        if self.field.text() == query {
            return;
        }
        self.filling.set(true);
        self.field.set_text(query);
        self.field.set_position(-1);
        self.filling.set(false);
    }

    /// Puts the rest of the likeliest completion right behind the query.
    fn place_ghost(&self) {
        let shown = self.shown.borrow();
        let rest = shown.as_ref().map_or("", |picker| picker.ghost.as_str());
        let length = self.field.text_length();
        // Behind the text only: not while the cursor is inside of it, nor
        // while the text composed there is not in the query yet.
        let behind = !self.composing() && self.field.position() == i32::from(length);
        self.ghost.set_text(if behind { rest } else { "" });
        if behind && !rest.is_empty() {
            let (end, _) = self.field.compute_cursor_extents(usize::from(length));
            self.ghost.set_margin_start(end.x().round().max(0.0) as i32);
        }
    }

    /// Tells assistive technologies which row the keys would open.
    fn name_chosen(&self) {
        match self.rows.chosen() {
            Some(row) => self
                .field
                .update_relation(&[gtk::accessible::Relation::ActiveDescendant(&row)]),
            None => self
                .field
                .reset_relation(gtk::AccessibleRelation::ActiveDescendant),
        }
    }

    fn listen(self: &Rc<Self>, card: &gtk::Box) {
        let weak = Rc::downgrade(self);
        self.field.connect_changed(move |field| {
            if let Some(picker) = weak.upgrade() {
                if !picker.filling.get()
                    && let Some(typed) = &*picker.on_typed.borrow()
                {
                    typed(&field.text());
                }
                picker.switch_method();
                picker.place_ghost();
            }
        });
        let weak = Rc::downgrade(self);
        self.field.connect_cursor_position_notify(move |_| {
            if let Some(picker) = weak.upgrade()
                && !picker.filling.get()
            {
                picker.switch_method();
                picker.place_ghost();
            }
        });
        let weak = Rc::downgrade(self);
        watch_composing(&self.field, &self.composing, move || {
            if let Some(picker) = weak.upgrade() {
                picker.place_ghost();
            }
        });

        let away = gtk::GestureClick::new();
        let weak = Rc::downgrade(self);
        let inside = card.clone();
        away.connect_pressed(move |gesture, _, x, y| {
            let place = gtk::graphene::Point::new(x as f32, y as f32);
            let on_card = weak
                .upgrade()
                .and_then(|picker| inside.compute_bounds(&picker.root))
                .is_some_and(|card| card.contains_point(&place));
            gesture.set_state(if on_card {
                gtk::EventSequenceState::Denied
            } else {
                gtk::EventSequenceState::Claimed
            });
        });
        let weak = Rc::downgrade(self);
        // Only now: what is under the picker would get the release alone.
        away.connect_released(move |_, _, _, _| {
            if let Some(picker) = weak.upgrade()
                && let Some(away) = &*picker.on_away.borrow()
            {
                away();
            }
        });
        self.root.add_controller(away);
    }
}

/// A box to tick, for what is on or off.
fn tick_box(on: bool) -> gtk::Box {
    let tick = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    tick.add_css_class("desk-tick");
    tick.set_valign(gtk::Align::Center);
    if on {
        tick.add_css_class("on");
        tick.append(&Icon::new("check", 10));
    }
    tick
}

/// Whether a letter typed behind `before` in the line after `:` is the Latin one
/// on its key: in the command's name. What follows the first space may be a name
/// in any script, but its digits are digits.
fn past_method(before: &str, letter: char) -> bool {
    letter.is_ascii_digit() || !before.contains(' ')
}

/// How many rows fit under the picker's field in an area of a height; all
/// while that is not known yet.
fn room(height: i32) -> usize {
    if height <= 0 {
        return ROWS;
    }
    let rows = (height - area::top(height) - area::HEAD) / area::ROW;
    (rows.max(1) as usize).min(ROWS)
}

/// Keeps `composing` true while an input method composes in a field, and
/// calls `changed` with each step of it.
pub(super) fn watch_composing(
    field: &gtk::Text,
    composing: &Rc<Cell<bool>>,
    changed: impl Fn() + 'static,
) {
    let composing = composing.clone();
    field.connect_local("preedit-changed", false, move |values| {
        let text = values.get(1).and_then(|text| text.get::<&str>().ok());
        composing.set(text.is_some_and(|text| !text.is_empty()));
        changed();
        None
    });
}

glib::wrapper! {
    /// Places the card in the middle, its top where it stays while the rows
    /// under it change.
    pub struct Area(ObjectSubclass<area::Area>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

mod area {
    use super::*;

    pub const WIDTH: i32 = 640;
    const MARGIN: i32 = 24;
    /// Between the card and the edges of the window it is for.
    const INSIDE: i32 = 12;
    /// With less than this no name can be read: then it is wider than its
    /// window.
    const LEAST: i32 = 280;
    /// What stands over the rows and around the card, as `desk.css` sizes
    /// it, and a row.
    pub const HEAD: i32 = 110;
    pub const ROW: i32 = 32;
    /// The heading of a group of rows.
    pub const GROUP: i32 = 32;
    /// The choices of a new session, and what stands below them at most.
    pub const STRIP: i32 = 45;
    pub const TREE: i32 = 60;

    pub fn top(height: i32) -> i32 {
        (height * 14 / 100).max(MARGIN)
    }

    /// How wide the card is in windows of a width, or for one of them.
    pub fn wide(within: Option<Rect>, width: i32) -> i32 {
        let whole = width - 2 * MARGIN;
        let room = within.map_or(whole, |window| {
            (window.width as i32 - 2 * INSIDE).max(LEAST.min(width))
        });
        room.min(WIDTH)
    }

    #[derive(Default)]
    pub struct Area {
        /// The window the card is for.
        pub within: Cell<Option<Rect>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Area {
        const NAME: &'static str = "MphPickerArea";
        type Type = super::Area;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Area {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Area {
        fn measure(&self, _: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            // The windows under it decide the size.
            if let Some(card) = self.obj().first_child() {
                card.measure(gtk::Orientation::Horizontal, -1);
            }
            (0, 0, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _: i32) {
            let Some(card) = self.obj().first_child() else {
                return;
            };
            let (least, ..) = card.measure(gtk::Orientation::Horizontal, -1);
            let within = self.within.get();
            let wide = wide(within, width).max(least);
            let window = within.unwrap_or(Rect {
                x: 0.0,
                y: 0.0,
                width: width.into(),
                height: height.into(),
            });
            let height = window.height as i32;
            let (short, tall, ..) = card.measure(gtk::Orientation::Vertical, wide);
            let y = top(height);
            let tall = tall.min(height - y).max(short);
            let x = (window.x + (window.width - f64::from(wide)) / 2.0) as i32;
            let x = x.min(width - wide - INSIDE).max(0);
            let place = gtk::Allocation::new(x, window.y as i32 + y, wide, tall);
            card.size_allocate(&place, -1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_low_window_has_room_for_fewer_rows() {
        assert_eq!(room(0), 12);
        assert_eq!(room(1000), 12);
        assert_eq!(room(400), 7);
        assert_eq!(room(90), 1);
    }

    #[test]
    fn a_commands_name_and_its_digits_go_past_the_input_method() {
        for (before, letter, past) in [
            ("", 'q', true),
            ("", ' ', true),
            ("tabe", '!', true),
            ("e ", 'n', false),
            ("e ", ' ', false),
            ("b 日本", '3', true),
        ] {
            assert_eq!(past_method(before, letter), past, "{before:?} {letter:?}");
        }
    }
}
