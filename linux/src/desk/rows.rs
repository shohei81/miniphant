//! Rows to choose from, as many as fit of any number: the picker's and the
//! composer's offers.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{glib, pango};
use mphant_desk::PickerRow;
use unicode_segmentation::UnicodeSegmentation;

use super::icon::{self, Icon};
use super::{Callback, Mark, label, set_class, theme};
use crate::l10n::tr;
use crate::widgets;

/// Narrower than this, a session's row is its name alone; and narrower than
/// that, no row has its keys.
const NARROW: i32 = 480;
const NARROWER: i32 = 290;
/// The rows of one click of a wheel.
const WHEEL: f64 = 3.0;

/// How a row is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// What was found: a place or a name, a quiet word at the right.
    Found,
    /// A command and what it does.
    Offer,
}

pub struct Rows {
    pub root: gtk::Box,
    kind: Kind,
    rows: Vec<Row>,
    shown: RefCell<Listed>,
    /// How many rows there is room for, and the first one on show.
    room: Cell<usize>,
    first: Cell<usize>,
    turned: Cell<f64>,
    /// How wide the rows are, once somebody has said.
    width: Cell<i32>,
    on_pick: Callback<dyn Fn(u32)>,
}

/// What a list shows.
#[derive(Default, PartialEq)]
struct Listed {
    rows: Vec<PickerRow>,
    chosen: usize,
    /// How many of the first rows only tell something.
    quiet: usize,
    /// Something is under way with the chosen one.
    busy: bool,
}

struct Row {
    /// Over the first row of a group.
    group: gtk::Label,
    root: gtk::Box,
    spinner: Icon,
    icon: Icon,
    /// A session's, in a column of its own.
    number: gtk::Label,
    text: gtk::Label,
    why: gtk::Label,
    detail: gtk::Label,
    mark: Mark,
    /// Beside the choice in force; the others keep its room.
    tick: Icon,
    /// In its place, on one that has to be set up first.
    enter: gtk::Box,
    /// What does the same, at the right end.
    keys: gtk::Box,
    drawn: RefCell<String>,
}

impl Rows {
    /// At most `most` are on show at once.
    pub fn new(most: usize, kind: Kind) -> Rc<Self> {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.set_accessible_role(gtk::AccessibleRole::ListBox);
        let names = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
        let numbers = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
        let rows: Vec<Row> = (0..most).map(|_| Row::new(kind)).collect();
        for row in &rows {
            root.append(&row.group);
            root.append(&row.root);
            numbers.add_widget(&row.number);
            if kind == Kind::Offer {
                names.add_widget(&row.text);
            }
        }
        let list = Rc::new(Self {
            root,
            kind,
            rows,
            shown: RefCell::default(),
            room: Cell::new(most),
            first: Cell::new(0),
            turned: Cell::new(0.0),
            width: Cell::new(i32::MAX),
            on_pick: RefCell::default(),
        });
        list.listen();
        list
    }

    /// A row was clicked: its index.
    pub fn on_pick(&self, action: impl Fn(u32) + 'static) {
        *self.on_pick.borrow_mut() = Some(Box::new(action));
    }

    /// Rows with little room leave out where a session is, and then the keys.
    pub fn set_width(&self, width: i32) {
        let fits = |width: i32| (width >= NARROW, width >= NARROWER);
        if fits(self.width.replace(width)) != fits(width) {
            self.draw();
        }
    }

    pub fn show(&self, rows: &[PickerRow], chosen: u32, room: usize) {
        self.show_with(None, rows, chosen, false, room);
    }

    /// With a row before the others that only tells something, and whether
    /// something is under way with the chosen one.
    pub fn show_with(
        &self,
        quiet: Option<&PickerRow>,
        rows: &[PickerRow],
        chosen: u32,
        busy: bool,
        room: usize,
    ) {
        let room = room.clamp(1, self.rows.len());
        let before = usize::from(quiet.is_some());
        let listed = Listed {
            rows: quiet.into_iter().chain(rows).cloned().collect(),
            chosen: chosen as usize + before,
            quiet: before,
            busy,
        };
        let (chosen, count) = (listed.chosen, listed.rows.len());
        if self.room.replace(room) == room && *self.shown.borrow() == listed {
            return;
        }
        // The field has the keyboard, and a screen reader hears nothing of what
        // the keys choose below it.
        let now = listed.rows.get(chosen).map(spoken);
        let before = self.shown.replace(listed);
        if let Some(now) = now
            && before.rows.get(before.chosen).map(spoken).as_ref() != Some(&now)
        {
            let (name, detail) = now;
            let words = [name, detail].into_iter().filter(|part| !part.is_empty());
            widgets::announce(&self.root, &words.collect::<Vec<_>>().join(", "));
        }
        self.first
            .set(first_on_show(self.first.get(), room, chosen, count));
        self.draw();
    }

    /// They are not on show any more, and are said again when they are.
    pub fn leave(&self) {
        self.shown.take();
    }

    /// The chosen row, for the field that has the keyboard.
    pub fn chosen(&self) -> Option<gtk::Accessible> {
        let index = self.shown.borrow().chosen.checked_sub(self.first.get())?;
        let row = self.rows.get(index)?;
        row.root.is_visible().then(|| row.root.clone().upcast())
    }

    fn draw(&self) {
        let shown = self.shown.borrow();
        let (rows, chosen) = (&shown.rows, shown.chosen);
        let first = self.first.get();
        // One slot for all rows, so that names stay on one line.
        let marks = rows.iter().any(|row| row.status.is_some());
        let numbers = rows.iter().any(|row| row.number.is_some());
        let icons = rows.iter().any(|row| row.icon.is_some());
        let ticks = rows.iter().any(|row| row.current || row.action.is_some());
        for (index, row) in self.rows.iter().enumerate() {
            let content = rows.get(first + index).filter(|_| index < self.room.get());
            row.root.set_visible(content.is_some());
            let group = content.map_or("", |content| content.group.as_str());
            // The first on show names its group too, wherever that begins.
            let goes_on = index > 0
                && (rows.get(first + index - 1)).is_some_and(|before| before.group == group);
            let heads = !group.is_empty() && !goes_on;
            super::set_or_hide(&row.group, if heads { group } else { "" });
            if let Some(content) = content {
                let is_chosen = first + index == chosen;
                row.show(content, self.kind, marks, is_chosen);
                row.number.set_visible(numbers);
                let width = self.width.get();
                let is_session = content.number.is_some();
                row.detail.set_visible(!is_session || width >= NARROW);
                row.keys
                    .set_visible(!content.keys.is_empty() && width >= NARROWER);
                // One without an icon keeps the slot.
                row.icon
                    .set_or_hide(content.icon.as_deref().or(icons.then_some("")));
                let acts = content.action.is_some() && is_chosen;
                row.tick.set_visible(ticks && !acts);
                row.tick
                    .set_opacity(if content.current { 1.0 } else { 0.0 });
                let busy = shown.busy && is_chosen;
                row.spinner.set_visible(busy);
                if busy {
                    row.icon.set_visible(false);
                }
                set_class(&row.root, "quiet", first + index < shown.quiet);
            }
        }
    }

    fn listen(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        // The matched letters have their colour from here, not from a style.
        theme::watch(&self.root, move |_| {
            if let Some(list) = weak.upgrade() {
                list.draw();
            }
        });
        for (index, row) in self.rows.iter().enumerate() {
            let click = gtk::GestureClick::new();
            let weak = Rc::downgrade(self);
            click.connect_released(move |_, _, _, _| {
                if let Some(list) = weak.upgrade()
                    && let Some(pick) = &*list.on_pick.borrow()
                {
                    // What is picked may draw the list anew.
                    let quiet = list.shown.borrow().quiet;
                    if let Some(at) = (list.first.get() + index).checked_sub(quiet) {
                        pick(at as u32);
                    }
                }
            });
            row.root.add_controller(click);
        }
        let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        let weak = Rc::downgrade(self);
        wheel.connect_scroll(move |wheel, _, by| {
            if let Some(list) = weak.upgrade() {
                list.turn(match wheel.unit() {
                    gtk::gdk::ScrollUnit::Surface => {
                        by / f64::from(list.rows[0].root.height().max(1))
                    }
                    _ => by * WHEEL,
                });
            }
            glib::Propagation::Stop
        });
        self.root.add_controller(wheel);
    }

    /// The wheel moves the rows, not the choice.
    fn turn(&self, rows: f64) {
        let turned = self.turned.get() + rows;
        self.turned.set(turned.fract());
        let last = self
            .shown
            .borrow()
            .rows
            .len()
            .saturating_sub(self.room.get()) as i64;
        let first = (self.first.get() as i64 + turned.trunc() as i64).clamp(0, last) as usize;
        if first != self.first.replace(first) {
            self.draw();
        }
    }
}

impl Row {
    fn new(kind: Kind) -> Self {
        let group = label(&["desk-row-group"], pango::EllipsizeMode::End);
        group.set_visible(false);
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        root.add_css_class("desk-row");
        root.set_accessible_role(gtk::AccessibleRole::Option);
        let spinner = Icon::spinner();
        spinner.set_visible(false);
        root.append(&spinner);
        let icon = Icon::new("file", icon::SMALL);
        root.append(&icon);
        let number = label(&["desk-number"], pango::EllipsizeMode::None);
        number.set_xalign(1.0);
        number.set_visible(false);
        let named = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        named.append(&number);
        let cut = match kind {
            Kind::Found => pango::EllipsizeMode::Middle,
            Kind::Offer => pango::EllipsizeMode::End,
        };
        let text = label(&["desk-row-text"], cut);
        named.append(&text);
        root.append(&named);
        let why = label(&["desk-row-detail"], pango::EllipsizeMode::End);
        why.set_visible(false);
        root.append(&why);
        let detail = label(&["desk-row-detail"], cut);
        detail.set_hexpand(true);
        match kind {
            Kind::Found => detail.set_xalign(1.0),
            Kind::Offer => {
                text.set_width_chars(8);
                text.set_max_width_chars(28);
                detail.add_css_class("offer");
            }
        }
        root.append(&detail);
        let mark = Mark::new();
        root.append(&mark.root);
        let enter = super::keys("⏎");
        enter.set_visible(false);
        root.append(&enter);
        let tick = Icon::new("check", icon::SMALL);
        root.append(&tick);
        let keys = super::keys("");
        root.append(&keys);
        Self {
            group,
            root,
            spinner,
            icon,
            number,
            text,
            why,
            detail,
            mark,
            tick,
            enter,
            keys,
            drawn: RefCell::default(),
        }
    }

    fn show(&self, row: &PickerRow, kind: Kind, marks: bool, chosen: bool) {
        self.text.set_ellipsize(match kind {
            Kind::Found if !row.prose && row.number.is_none() => pango::EllipsizeMode::Middle,
            _ => pango::EllipsizeMode::End,
        });
        self.number.set_text(row.number.as_deref().unwrap_or(""));
        if *self.drawn.borrow() != row.keys {
            super::set_keys(&self.keys, &row.keys);
            self.drawn.replace(row.keys.clone());
        }
        self.text.set_text(&row.text);
        self.text
            .set_attributes(Some(&matched(&row.text, &row.matched, theme::now().ink)));
        // Without a query nothing is told apart, and a command is never
        // quiet.
        let told_apart = !row.matched.is_empty() && kind != Kind::Offer;
        set_class(&self.text, "matched", told_apart);
        self.detail.set_text(&row.detail);
        self.mark.root.set_visible(marks);
        self.mark.set(row.status);
        set_class(&self.root, "chosen", chosen);
        set_class(&self.root, "away", row.quiet);
        // Why it cannot be used stands beside its name, what to do about it
        // at the right.
        self.why.set_text(&row.detail);
        self.why.set_visible(row.action.is_some());
        if let Some(action) = &row.action {
            self.detail.set_text(action);
        }
        self.enter.set_visible(row.action.is_some() && chosen);
        self.root
            .update_state(&[gtk::accessible::State::Selected(Some(chosen))]);
        let (says, detail) = spoken(row);
        self.root.update_property(&[
            gtk::accessible::Property::Label(&says),
            gtk::accessible::Property::Description(&detail),
        ]);
    }
}

/// A row as it is read out: its name, and what else there is to know of it.
fn spoken(row: &PickerRow) -> (String, String) {
    let number = row.number.iter().map(String::as_str);
    let says: Vec<&str> = number.chain([row.text.as_str()]).collect();
    let detail = if row.current {
        tr("in force", "現在の設定").to_owned()
    } else if row.detail.is_empty() {
        super::spoken(&row.keys)
    } else {
        row.detail.clone()
    };
    (says.join(" "), detail)
}

/// The matched characters semibold in ink; `desk.css` makes the others
/// quieter.
fn matched(text: &str, columns: &[u32], ink: gtk::gdk::RGBA) -> pango::AttrList {
    let attributes = pango::AttrList::new();
    if columns.is_empty() {
        return attributes;
    }
    let units = [ink.red(), ink.green(), ink.blue()].map(|part| (part * 65535.0) as u16);
    for (column, (at, character)) in text.grapheme_indices(true).enumerate() {
        if columns.contains(&(column as u32)) {
            let (start, end) = (at as u32, (at + character.len()) as u32);
            let mut bold = pango::AttrInt::new_weight(pango::Weight::Semibold);
            let mut colour = pango::AttrColor::new_foreground(units[0], units[1], units[2]);
            bold.set_start_index(start);
            bold.set_end_index(end);
            colour.set_start_index(start);
            colour.set_end_index(end);
            attributes.insert(bold);
            attributes.insert(colour);
        }
    }
    attributes
}

/// The first row on show so that the chosen one is, moving as little as it
/// can.
fn first_on_show(first: usize, on_show: usize, chosen: usize, rows: usize) -> usize {
    let first = first.min(rows.saturating_sub(on_show));
    if chosen < first {
        chosen
    } else {
        first.max((chosen + 1).saturating_sub(on_show))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chosen_row_is_on_show() {
        assert_eq!(first_on_show(0, 12, 11, 40), 0);
        assert_eq!(first_on_show(0, 12, 12, 40), 1);
        assert_eq!(first_on_show(20, 12, 5, 40), 5);
        // Fewer rows than before: from the top again.
        assert_eq!(first_on_show(20, 12, 0, 3), 0);
    }

    #[test]
    fn matches_are_marked_by_character() {
        let marked = matched("設定.rs", &[1, 3], gtk::gdk::RGBA::BLACK);
        let ranges: Vec<(u32, u32)> = marked
            .attributes()
            .iter()
            .filter(|a| a.type_() == pango::AttrType::Weight)
            .map(|a| (a.start_index(), a.end_index()))
            .collect();
        assert_eq!(ranges, [(3, 6), (7, 8)]);
    }
}
