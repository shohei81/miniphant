//! A long column of rows of which only those near the window are widgets. How
//! tall a row was is remembered when its widget goes, and the rows that never
//! had one are measured once there is time. What is on show stays where it is
//! while the others come, go and turn out to be taller.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::Hash;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use crate::desk::talk;
use crate::panes::put;

/// What stands in a row.
pub trait Content: PartialEq + 'static {
    /// What it is known by when the rows around it, or it, become others.
    type Key: Eq + Hash;
    /// Its widget, and what belongs to that.
    type Made;

    fn key(&self) -> Self::Key;
    /// Between it and the row before.
    fn gap(&self) -> i32;
    /// How tall it may be in a column this wide.
    fn guess(&self, width: i32) -> i32;
    /// Rows with the same number are as tall as each other, at any width.
    fn alike(&self) -> Option<u8>;
    fn widget(made: &Self::Made) -> &gtk::Widget;
    /// Shows itself with the widget of `old`, which has its key, if it can.
    fn adopt(&self, old: &Self, made: &Self::Made) -> bool;
    /// Its widget would not be the same made again, so it is kept.
    fn stays(made: &Self::Made) -> bool;
}

struct Slot<C: Content> {
    content: C,
    height: i32,
    /// It was measured, at the width of now.
    exact: bool,
    made: Option<C::Made>,
}

impl<C: Content> Slot<C> {
    fn let_go(&mut self) {
        if let Some(made) = self.made.take() {
            C::widget(&made).unparent();
        }
    }
}

/// What stays where it is while everything else changes.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Place {
    End,
    /// The top of a row, and how far that is below the top of the window.
    Row(usize, f64),
}

/// Around a row that is brought into view.
const AROUND: f64 = 16.0;
/// The end is on show when no more than this is below.
const END: f64 = 4.0;
/// How long rows are measured before others have their turn.
const TURN: Duration = Duration::from_millis(4);

type Make<C> = Box<dyn Fn(&C) -> <C as Content>::Made>;

pub struct Reel<C: Content> {
    pub root: gtk::ScrolledWindow,
    /// All of it for a screen reader, which can have the keyboard.
    pub roll: Roll,
    /// Where rows are measured that nobody has seen yet. A screen reader is not
    /// told that they come and go.
    unseen: gtk::Box,
    /// Over all rows and under them, always there.
    ends: [gtk::Widget; 2],
    /// Over the first of those, and under the last.
    margins: [i32; 2],
    /// Fewer rows than fill the window stand at its bottom.
    rests: bool,
    slots: RefCell<Vec<Slot<C>>>,
    /// The heights of rows that are alike.
    alike: RefCell<HashMap<u8, i32>>,
    place: Cell<Place>,
    /// To be brought into view with the next layout.
    wanted: Cell<Option<usize>>,
    /// The width of the column, the height of the window, and how tall `ends`
    /// are, as they were laid out last.
    width: Cell<i32>,
    page: Cell<i32>,
    tall: Cell<[i32; 2]>,
    /// The scrollbar's value as it was when `place` was right for it.
    value: Cell<f64>,
    /// The scrolling under way is the reel's own.
    placing: Cell<bool>,
    measuring: Cell<bool>,
    make: Make<C>,
    /// The user scrolled.
    moved: Box<dyn Fn()>,
}

impl<C: Content> Reel<C> {
    pub fn new(
        role: gtk::AccessibleRole,
        ends: [gtk::Widget; 2],
        margins: [i32; 2],
        rests: bool,
        make: impl Fn(&C) -> C::Made + 'static,
        moved: impl Fn() + 'static,
    ) -> Rc<Self> {
        let roll: Roll = glib::Object::builder()
            .property("accessible-role", role)
            .property("focusable", true)
            .build();
        for end in &ends {
            end.set_parent(&roll);
        }
        let unseen: gtk::Box = glib::Object::builder()
            .property("accessible-role", gtk::AccessibleRole::Presentation)
            .build();
        unseen.set_child_visible(false);
        unseen.set_parent(&roll);
        let root = gtk::ScrolledWindow::new();
        root.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        root.set_child(Some(&roll));
        let reel = Rc::new(Self {
            root,
            roll,
            unseen,
            ends,
            margins,
            rests,
            slots: RefCell::default(),
            alike: RefCell::default(),
            place: Cell::new(Place::End),
            wanted: Cell::new(None),
            width: Cell::new(0),
            page: Cell::new(0),
            tall: Cell::new([0; 2]),
            value: Cell::new(0.0),
            placing: Cell::new(false),
            measuring: Cell::new(false),
            make: Box::new(make),
            moved: Box::new(moved),
        });
        let weak = Rc::downgrade(&reel);
        let _ = reel.roll.imp().laid.set(Box::new(move |width, height| {
            if let Some(reel) = weak.upgrade() {
                reel.lay_out(width, height);
            }
        }));
        let weak = Rc::downgrade(&reel);
        reel.root
            .vadjustment()
            .connect_value_changed(move |scrollbar| {
                let Some(reel) = weak.upgrade() else { return };
                if !reel.placing.get() {
                    let by = scrollbar.value() - reel.value.replace(scrollbar.value());
                    reel.go(reel.now() + by);
                    (reel.moved)();
                }
            });
        reel
    }

    /// Has something drawn over the rows, each time they are drawn.
    pub fn draw_over(&self, draw: impl Fn(&gtk::Snapshot) + 'static) {
        let _ = self.roll.imp().over.set(Box::new(draw));
    }

    // ── The rows ───────────────────────────────────────────────────────

    pub fn len(&self) -> usize {
        self.slots.borrow().len()
    }

    /// The last row that is one of those looked for.
    pub fn rfind(&self, is: impl Fn(&C) -> bool) -> Option<usize> {
        let slots = self.slots.borrow();
        slots.iter().rposition(|slot| is(&slot.content))
    }

    pub fn get<T>(&self, row: usize, of: impl FnOnce(&C) -> T) -> Option<T> {
        let slots = self.slots.borrow();
        slots.get(row).map(|slot| of(&slot.content))
    }

    /// Goes through the rows from one on, or back from it, until something is
    /// found.
    pub fn find_map<T>(&self, from: usize, find: impl FnMut(&C) -> Option<T>) -> Option<T> {
        let slots = self.slots.borrow();
        let after = slots.iter().skip(from);
        after.map(|slot| &slot.content).find_map(find)
    }

    pub fn rfind_map<T>(&self, from: usize, find: impl FnMut(&C) -> Option<T>) -> Option<T> {
        let slots = self.slots.borrow();
        let before = slots.iter().take(from + 1).rev();
        before.map(|slot| &slot.content).find_map(find)
    }

    /// How many rows are those of `fresh`, from the first on.
    pub fn same_until<T>(
        &self,
        fresh: &mut std::iter::Peekable<impl Iterator<Item = T>>,
        is: impl Fn(&T, &C) -> bool,
    ) -> usize {
        let slots = self.slots.borrow();
        let same = |slot: &&Slot<C>| fresh.next_if(|new| is(new, &slot.content)).is_some();
        slots.iter().take_while(same).count()
    }

    /// The same from the last on, where the first `before` are not looked at.
    pub fn same_after<T>(&self, before: usize, fresh: &[T], is: impl Fn(&T, &C) -> bool) -> usize {
        let slots = self.slots.borrow();
        let both = slots[before..].iter().rev().zip(fresh.iter().rev());
        both.take_while(|(slot, new)| is(new, &slot.content))
            .count()
    }

    pub fn each_made(&self, mut act: impl FnMut(&C, &C::Made)) {
        for slot in &*self.slots.borrow() {
            if let Some(made) = &slot.made {
                act(&slot.content, made);
            }
        }
    }

    /// All rows in order, also those without a widget.
    pub fn each(&self, mut act: impl FnMut(&C, Option<&C::Made>)) {
        for slot in &*self.slots.borrow() {
            act(&slot.content, slot.made.as_ref());
        }
    }

    /// Puts `fresh` in the place of `count` rows from `at` on.
    pub fn splice(&self, at: usize, count: usize, fresh: Vec<C>) {
        let added = fresh.len();
        let mut slots = self.slots.borrow_mut();
        let mut old: HashMap<C::Key, (usize, Slot<C>)> = (at..)
            .zip(slots.drain(at..at + count))
            .map(|(was, slot)| (slot.content.key(), (was, slot)))
            .collect();
        let mut now_at: HashMap<usize, usize> = HashMap::new();
        let alike = self.alike.borrow();
        let fresh: Vec<Slot<C>> = (at..)
            .zip(fresh)
            .map(|(now, content)| {
                let known = content.alike().and_then(|kind| alike.get(&kind).copied());
                let Some((was, mut slot)) = old.remove(&content.key()) else {
                    return Slot {
                        height: known.unwrap_or_else(|| content.guess(self.width.get())),
                        exact: known.is_some(),
                        content,
                        made: None,
                    };
                };
                now_at.insert(was, now);
                if slot.content != content {
                    let made = slot.made.as_ref();
                    if !made.is_some_and(|made| content.adopt(&slot.content, made)) {
                        slot.let_go();
                    }
                    slot.exact = known.is_some();
                    slot.height = known.unwrap_or(slot.height);
                    slot.content = content;
                }
                slot
            })
            .collect();
        for (_, slot) in old.values_mut() {
            slot.let_go();
        }
        slots.splice(at..at, fresh);
        let all = slots.len();
        let moved = |row: usize| {
            if row < at {
                row
            } else if row >= at + count {
                row - count + added
            } else {
                let near = at + (row - at).min(added.saturating_sub(1));
                *now_at.get(&row).unwrap_or(&near)
            }
        };
        self.place.set(match self.place.get() {
            Place::Row(row, y) if moved(row) < all => Place::Row(moved(row), y),
            _ => Place::End,
        });
        let wanted = self.wanted.get().map(moved);
        self.wanted.set(wanted.filter(|row| *row < all));
        drop(slots);
        self.roll.queue_allocate();
    }

    // ── Scrolling ──────────────────────────────────────────────────────

    /// Whether the end is on show, and stays so while more comes.
    pub fn follows(&self) -> bool {
        self.place.get() == Place::End
    }

    pub fn to_end(&self) {
        self.go(f64::MAX);
        self.place.set(Place::End);
        self.show_value();
    }

    pub fn to_top(&self) {
        self.go(0.0);
        self.stay();
        self.show_value();
    }

    /// What is on show stays there, whatever comes below it.
    pub fn stay(&self) {
        if self.follows() && self.len() > 0 {
            self.place.set(self.place_at(self.now()));
        }
    }

    /// Scrolls so far, and answers whether there was anywhere to go.
    pub fn scroll(&self, by: f64) -> bool {
        let before = self.now();
        self.go(before + by);
        self.show_value();
        let has_moved = (self.now() - before).abs() > 0.5;
        if has_moved {
            (self.moved)();
        }
        has_moved
    }

    /// Brings a row into view, moving as little as it can.
    pub fn reveal(&self, row: usize) {
        self.wanted.set(Some(row));
        self.roll.queue_allocate();
    }

    pub fn page(&self) -> f64 {
        self.page.get().into()
    }

    /// The last row that begins above the middle of the window.
    pub fn middle(&self) -> Option<usize> {
        let middle = self.now() + self.page() / 2.0;
        let slots = self.slots.borrow();
        let mut top = self.head();
        let mut above = 0;
        for (row, slot) in slots.iter().enumerate() {
            top += gap(&slots, row);
            if top > middle {
                break;
            }
            above = row;
            top += f64::from(slot.height);
        }
        (!slots.is_empty()).then_some(above)
    }

    /// What is above the first row.
    fn head(&self) -> f64 {
        f64::from(self.margins[0] + self.tall.get()[0])
    }

    /// The top of a row in the column; of the one behind the last, where the
    /// rows end.
    fn above(&self, slots: &[Slot<C>], row: usize) -> f64 {
        let before = slots[..row].iter().enumerate();
        let tall = before.map(|(row, slot)| gap(slots, row) + f64::from(slot.height));
        self.head() + tall.sum::<f64>() + gap(slots, row)
    }

    fn whole(&self, slots: &[Slot<C>]) -> f64 {
        self.above(slots, slots.len()) + f64::from(self.margins[1] + self.tall.get()[1])
    }

    /// How far into the column the top of the window is: less than nothing
    /// where fewer rows than fill it stand at its bottom.
    fn now(&self) -> f64 {
        let slots = self.slots.borrow();
        match self.place.get() {
            Place::End => self.whole(&slots) - self.page(),
            Place::Row(row, y) => self.above(&slots, row) - y,
        }
    }

    /// The first row that is on show when the window is so far down.
    fn place_at(&self, top: f64) -> Place {
        let slots = self.slots.borrow();
        let mut edge = self.head();
        for (row, slot) in slots.iter().enumerate() {
            edge += gap(&slots, row);
            let end = edge + f64::from(slot.height);
            if end > top || row + 1 == slots.len() {
                return Place::Row(row, edge - top);
            }
            edge = end;
        }
        Place::End
    }

    fn go(&self, to: f64) {
        let last = self.whole(&self.slots.borrow()) - self.page();
        if last <= 0.0 {
            return;
        }
        let to = to.clamp(0.0, last);
        self.place.set(if to >= last - END {
            Place::End
        } else {
            self.place_at(to)
        });
        self.roll.queue_allocate();
    }

    /// The scrollbar goes where the rows went, also before the next layout.
    fn show_value(&self) {
        let scrollbar = self.root.vadjustment();
        self.placing.set(true);
        scrollbar.set_value(self.now());
        self.placing.set(false);
        self.value.set(scrollbar.value());
    }

    // ── Layout ─────────────────────────────────────────────────────────

    /// Makes a row's widget if there is none, and measures it.
    fn have(&self, slots: &mut [Slot<C>], row: usize, is_seen: bool) {
        let slot = &mut slots[row];
        let made = slot.made.get_or_insert_with(|| (self.make)(&slot.content));
        let widget = C::widget(made).clone();
        if !is_seen {
            if widget.parent().is_none() {
                widget.set_parent(&self.unseen);
            }
        } else if !self.is_in_place(&widget) {
            if widget.parent().is_some() {
                widget.unparent();
            }
            // In the order one reads them in: a screen reader goes by it.
            let placed = |slot: &Slot<C>| {
                let made = slot.made.as_ref()?;
                Some(C::widget(made).clone()).filter(|widget| self.is_in_place(widget))
            };
            if let Some(next) = slots.get(row + 1).and_then(placed) {
                widget.insert_before(&self.roll, Some(&next));
            } else {
                let before = slots[..row].iter().rev().find_map(placed);
                widget.insert_after(&self.roll, before.as_ref().or(Some(&self.ends[0])));
            }
        }
        let height = tall(&widget, self.width.get());
        let slot = &mut slots[row];
        slot.height = height;
        slot.exact = true;
        if let Some(kind) = slot.content.alike()
            && self.alike.borrow_mut().insert(kind, height) != Some(height)
        {
            for slot in slots.iter_mut() {
                if slot.made.is_none() && slot.content.alike() == Some(kind) {
                    slot.height = height;
                    slot.exact = true;
                }
            }
        }
    }

    fn is_in_place(&self, widget: &gtk::Widget) -> bool {
        widget.parent().as_ref() == Some(self.roll.upcast_ref())
    }

    /// Has the rows that fill the window and a part of what is beyond it, where
    /// what stands at `place` stays there unless that would leave a hole at
    /// either end. Answers with the first of them, the one behind the last,
    /// and where the first is.
    fn fill(&self, slots: &mut [Slot<C>], place: Place) -> (usize, usize, f64) {
        let page = self.page();
        let beyond = page / 2.0;
        let under = f64::from(self.margins[1] + self.tall.get()[1]);
        let (mut first, mut y) = match place {
            Place::End => (slots.len(), page - under),
            Place::Row(row, y) => (row, y),
        };
        let down = |slots: &mut [Slot<C>], first: usize, y: f64| {
            let (mut row, mut edge) = (first, y);
            while row < slots.len() && edge < page + beyond {
                self.have(slots, row, true);
                edge += f64::from(slots[row].height);
                row += 1;
                edge += gap(slots, row);
            }
            // How much is missing at the bottom, once all are there.
            let hole = (row == slots.len()).then_some(page - under - edge);
            (row, hole.unwrap_or(0.0).max(0.0))
        };
        let (mut end, hole) = down(slots, first, y);
        y += hole;
        while first > 0 && y > -beyond {
            y -= gap(slots, first);
            first -= 1;
            self.have(slots, first, true);
            y -= f64::from(slots[first].height);
        }
        if first == 0 && y > self.head() {
            let (last, hole) = down(slots, first, self.head());
            end = last;
            y = self.head() + if self.rests { hole } else { 0.0 };
        }
        (first, end, y)
    }

    fn lay_out(self: &Rc<Self>, width: i32, height: i32) {
        let column = talk::column(width);
        let left = (width - column) / 2;
        let mut slots = self.slots.borrow_mut();
        if self.width.replace(column) != column {
            for slot in slots.iter_mut() {
                slot.exact &= slot.content.alike().is_some();
            }
        }
        self.page.set(height);
        self.tall
            .set([0, 1].map(|end| tall(&self.ends[end], column)));

        let place = self.place.get();
        let (mut first, mut end, mut y) = self.fill(&mut slots, place);
        let wanted = self.wanted.take();
        if let Some(row) = wanted {
            self.have(&mut slots, row, true);
            let tall = f64::from(slots[row].height);
            let top = self.above(&slots, row) - self.above(&slots, first) + y;
            let to = if row < first || top < 0.0 || tall > self.page() {
                Some(AROUND)
            } else if row >= end || top + tall > self.page() {
                Some(self.page() - AROUND - tall)
            } else {
                None
            };
            if let Some(to) = to {
                (first, end, y) = self.fill(&mut slots, Place::Row(row, to));
            }
        }
        // Those just outside stay for a while: the user may turn back.
        while first > 0 && slots[first - 1].made.is_some() && y > -self.page() {
            y -= gap(&slots, first);
            first -= 1;
            self.have(&mut slots, first, true);
            y -= f64::from(slots[first].height);
        }

        let top = self.above(&slots, first) - y;
        let mut held: Option<(usize, f64)> = None;
        let mut edge = y;
        for row in 0..slots.len() {
            let is_near = (first..end).contains(&row)
                || row == end && slots[row].made.is_some() && edge < 2.0 * self.page();
            if !is_near {
                let slot = &mut slots[row];
                match &slot.made {
                    Some(made) if C::stays(made) => {
                        slot.height = tall(C::widget(made), column);
                        slot.exact = true;
                        C::widget(made).set_child_visible(false);
                    }
                    _ => slot.let_go(),
                }
                continue;
            }
            if row == end {
                self.have(&mut slots, row, true);
                end = row + 1;
            }
            if row > first {
                edge += gap(&slots, row);
            }
            let slot = &slots[row];
            if let Some(made) = &slot.made {
                let widget = C::widget(made);
                widget.set_child_visible(true);
                put(widget, left, edge.round() as i32, column, slot.height);
            }
            // One that only ends in the window may grow out of its top.
            if held.is_none_or(|(_, y)| y < 0.0) && edge < self.page() {
                held = Some((row, edge));
            }
            edge += f64::from(slot.height);
        }
        let whole = self.whole(&slots);
        let [over, under] = self.tall.get();
        let ends = [
            f64::from(self.margins[0]),
            whole - f64::from(self.margins[1] + under),
        ];
        for ((end, at), tall) in self.ends.iter().zip(ends).zip([over, under]) {
            if end.is_visible() {
                put(end, left, (at - top).round() as i32, column, tall);
            }
        }
        if wanted.is_some() && top >= whole - self.page() - END {
            self.place.set(Place::End);
        } else if let Some((row, y)) = held
            && (wanted.is_some() || place != Place::End)
        {
            self.place.set(Place::Row(row, y));
        }
        let is_exact = slots.iter().all(|slot| slot.exact);
        drop(slots);

        let page = self.page();
        let scrollbar = self.root.vadjustment();
        self.placing.set(true);
        scrollbar.configure(
            top.max(0.0),
            0.0,
            whole.max(page),
            page * 0.1,
            page * 0.9,
            page,
        );
        self.placing.set(false);
        self.value.set(scrollbar.value());
        if !is_exact && !self.measuring.replace(true) {
            let weak = Rc::downgrade(self);
            glib::idle_add_local_full(glib::Priority::LOW, move || {
                let Some(reel) = weak.upgrade() else {
                    return glib::ControlFlow::Break;
                };
                let goes_on = reel.measure_some();
                reel.measuring.set(goes_on);
                if goes_on {
                    glib::ControlFlow::Continue
                } else {
                    glib::ControlFlow::Break
                }
            });
        }
    }

    /// Measures rows that nobody has seen yet, from what is on show on up and
    /// then down. Answers whether there are more.
    fn measure_some(&self) -> bool {
        // Without a window it does not have its look.
        if !self.roll.is_mapped() {
            return false;
        }
        let begun = Instant::now();
        let mut slots = self.slots.borrow_mut();
        let here = match self.place.get() {
            Place::End => slots.len(),
            Place::Row(row, _) => row,
        };
        let mut goes_on = false;
        for row in (0..here).rev().chain(here..slots.len()) {
            if slots[row].exact {
                continue;
            }
            if begun.elapsed() > TURN {
                goes_on = true;
                break;
            }
            self.have(&mut slots, row, false);
            let slot = &mut slots[row];
            if !slot.made.as_ref().is_some_and(C::stays) {
                slot.let_go();
            }
        }
        self.roll.queue_allocate();
        goes_on
    }
}

/// Between a row and the one before it.
fn gap<C: Content>(slots: &[Slot<C>], row: usize) -> f64 {
    match slots.get(row) {
        Some(slot) if row > 0 => slot.content.gap().into(),
        _ => 0.0,
    }
}

fn tall(widget: &gtk::Widget, width: i32) -> i32 {
    widget.measure(gtk::Orientation::Vertical, width).1
}

glib::wrapper! {
    /// Where the rows are; [`Reel`] says which and where.
    pub struct Roll(ObjectSubclass<imp::Roll>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Scrollable;
}

mod imp {
    use std::cell::OnceCell;

    use super::*;

    type Draw = Box<dyn Fn(&gtk::Snapshot)>;

    #[derive(glib::Properties)]
    #[properties(wrapper_type = super::Roll)]
    pub struct Roll {
        #[property(get, set, nullable, override_interface = gtk::Scrollable)]
        hadjustment: RefCell<Option<gtk::Adjustment>>,
        #[property(get, set, nullable, override_interface = gtk::Scrollable)]
        vadjustment: RefCell<Option<gtk::Adjustment>>,
        #[property(get, set, override_interface = gtk::Scrollable)]
        hscroll_policy: Cell<gtk::ScrollablePolicy>,
        #[property(get, set, override_interface = gtk::Scrollable)]
        vscroll_policy: Cell<gtk::ScrollablePolicy>,
        /// Called with the size it is laid out with.
        pub laid: OnceCell<Box<dyn Fn(i32, i32)>>,
        /// Draws over the rows.
        pub over: OnceCell<Draw>,
    }

    impl Default for Roll {
        fn default() -> Self {
            Self {
                hadjustment: RefCell::default(),
                vadjustment: RefCell::default(),
                hscroll_policy: Cell::new(gtk::ScrollablePolicy::Minimum),
                vscroll_policy: Cell::new(gtk::ScrollablePolicy::Minimum),
                laid: OnceCell::new(),
                over: OnceCell::new(),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Roll {
        const NAME: &'static str = "MphRoll";
        type Type = super::Roll;
        type ParentType = gtk::Widget;
        type Interfaces = (gtk::Scrollable,);
    }

    #[glib::derived_properties]
    impl ObjectImpl for Roll {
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

    impl WidgetImpl for Roll {
        fn measure(&self, orientation: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            match orientation {
                gtk::Orientation::Horizontal => (0, talk::column(i32::MAX), -1, -1),
                _ => (0, 0, -1, -1),
            }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            self.parent_snapshot(snapshot);
            if let Some(over) = self.over.get() {
                over(snapshot);
            }
        }

        fn size_allocate(&self, width: i32, height: i32, _: i32) {
            if let Some(across) = &*self.hadjustment.borrow() {
                let width = f64::from(width);
                across.configure(0.0, 0.0, width, 0.0, 0.0, width);
            }
            if let Some(laid) = self.laid.get() {
                laid(width, height);
            }
        }
    }

    impl ScrollableImpl for Roll {}
}
