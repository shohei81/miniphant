//! What the pointer selects in a conversation, from any text of it to any
//! other: GTK's own selection ends with each label.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use gtk::prelude::*;
use gtk::{gdk, glib, graphene, pango};

use crate::desk::theme;
use crate::markdown;

/// A label one can select in, and what stands between it and the one before:
/// a line's end or more, and the mark of an item.
pub struct Text {
    pub label: gtk::Label,
    pub gap: String,
    pub mark: String,
}

/// What a row has to be selected.
pub enum Part {
    Text(Text),
    /// What it says while it is not drawn.
    Source(String),
}

/// A character of a conversation: in which row, in the how manieth of its
/// texts, and how many characters come before it there.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Place<K> {
    row: K,
    text: usize,
    at: usize,
}

/// A row by its key, and what is in it.
pub type Rows<K> = Vec<(K, Vec<Part>)>;

/// What is selected changes with the pointer, and nothing else.
pub struct Selecting<K> {
    /// Where the drag began, and where it is.
    ends: Cell<Option<[Place<K>; 2]>>,
    /// The button went down on this, but the pointer did not move yet.
    start: Cell<Option<Place<K>>>,
    dragging: Cell<bool>,
    /// Where the pointer is, in the window over the rows.
    pointer: Cell<(f64, f64)>,
    scrolls: RefCell<Option<glib::SourceId>>,
}

impl<K> Default for Selecting<K> {
    fn default() -> Self {
        Self {
            ends: Cell::new(None),
            start: Cell::new(None),
            dragging: Cell::new(false),
            pointer: Cell::new((0.0, 0.0)),
            scrolls: RefCell::default(),
        }
    }
}

/// What a conversation does for it.
pub trait Selects: 'static {
    type Key: Copy + PartialEq + 'static;

    fn selecting(&self) -> &Selecting<Self::Key>;
    /// What scrolls, and what is scrolled.
    fn root(&self) -> &gtk::ScrolledWindow;
    fn roll(&self) -> &gtk::Widget;
    /// All of it, in the order one reads it in.
    fn rows(&self) -> Rows<Self::Key>;
    /// Whether that moved anything.
    fn scroll_by(&self, by: f64) -> bool;
    /// What is on show stays there, whatever is said meanwhile.
    fn hold(&self);
    /// The user let go: this is selected, up to that row.
    fn selected(&self, text: String, row: Self::Key);
}

/// A pointer that moved no further than this did not mean to.
const STILL: f64 = 3.0;

/// The labels in a widget that can be selected, in order.
pub fn labels(widget: &gtk::Widget) -> Vec<gtk::Label> {
    fn into(widget: &gtk::Widget, all: &mut Vec<gtk::Label>) {
        if let Some(label) = widget.downcast_ref::<gtk::Label>() {
            if label.is_selectable() {
                all.push(label.clone());
            }
            return;
        }
        let mut child = widget.first_child();
        while let Some(widget) = child {
            into(&widget, all);
            child = widget.next_sibling();
        }
    }
    let mut all = Vec::new();
    into(widget, &mut all);
    all
}

pub fn watch<S: Selects>(view: &Rc<S>) {
    let drag = gtk::GestureDrag::new();
    drag.set_button(gdk::BUTTON_PRIMARY);
    // Before the labels, whose own selection this takes the place of.
    drag.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = Rc::downgrade(view);
    drag.connect_drag_begin(move |_, x, y| {
        if let Some(view) = weak.upgrade() {
            press(&view, x as f32, y as f32);
        }
    });
    let weak = Rc::downgrade(view);
    drag.connect_drag_update(move |drag, x, y| {
        if let Some(view) = weak.upgrade()
            && let Some((from_x, from_y)) = drag.start_point()
            && (view.selecting().dragging.get() || x.hypot(y) > STILL)
            && go_on(&view, from_x + x, from_y + y)
        {
            drag.set_state(gtk::EventSequenceState::Claimed);
        }
    });
    let weak = Rc::downgrade(view);
    drag.connect_drag_end(move |_, _, _| {
        if let Some(view) = weak.upgrade() {
            end(&view);
        }
    });
    view.root().add_controller(drag);
}

/// The button goes down.
pub fn press<S: Selects>(view: &Rc<S>, x: f32, y: f32) {
    let start = view
        .root()
        .pick(x.into(), y.into(), gtk::PickFlags::DEFAULT);
    let is_text = start.is_some_and(|widget| {
        widget.is_ancestor(view.roll()) && widget.ancestor(gtk::Button::static_type()).is_none()
    });
    let place = is_text
        .then(|| nearest(&**view, x.into(), y.into()))
        .flatten();
    view.selecting().start.set(place);
}

/// The pointer is there now. Whether that selects.
pub fn go_on<S: Selects>(view: &Rc<S>, x: f64, y: f64) -> bool {
    let selecting = view.selecting();
    let Some(start) = selecting.start.get() else {
        return false;
    };
    selecting.pointer.set((x, y));
    if !selecting.dragging.replace(true) {
        for (_, parts) in view.rows() {
            for part in parts {
                if let Part::Text(text) = part {
                    // What the label began by itself.
                    text.label.select_region(0, 0);
                }
            }
        }
        view.hold();
        let weak = Rc::downgrade(view);
        let scrolls = glib::timeout_add_local(Duration::from_millis(40), move || {
            if let Some(view) = Weak::upgrade(&weak) {
                follow(&*view);
            }
            glib::ControlFlow::Continue
        });
        selecting.scrolls.replace(Some(scrolls));
    }
    extend(&**view, start);
    true
}

fn extend<S: Selects>(view: &S, start: Place<S::Key>) {
    let (x, y) = view.selecting().pointer.get();
    if let Some(now) = nearest(view, x, y) {
        view.selecting().ends.set(Some([start, now]));
        view.roll().queue_draw();
    }
}

/// Scrolls on while the pointer is beyond the edge, the faster the further.
fn follow<S: Selects>(view: &S) {
    let selecting = view.selecting();
    let (_, y) = selecting.pointer.get();
    let beyond = y.min(0.0) + (y - f64::from(view.root().height())).max(0.0);
    if beyond != 0.0
        && view.scroll_by((beyond / 2.0).clamp(-48.0, 48.0))
        && let Some(start) = selecting.start.get()
    {
        extend(view, start);
    }
}

/// The button goes up.
pub fn end<S: Selects>(view: &Rc<S>) {
    let selecting = view.selecting();
    if let Some(scrolls) = selecting.scrolls.take() {
        scrolls.remove();
    }
    let start = selecting.start.take();
    if selecting.dragging.replace(false) {
        return tell(&**view);
    }
    if start.is_none() {
        return;
    }
    // Two clicks took a word, three a line: the label has it a moment later.
    let weak = Rc::downgrade(view);
    glib::idle_add_local_once(move || {
        let Some(view) = Weak::upgrade(&weak) else {
            return;
        };
        for (row, parts) in view.rows() {
            for (text, part) in parts.iter().enumerate() {
                if let Part::Text(Text { label, .. }) = part
                    && let Some((from, to)) = label.selection_bounds()
                {
                    let [from, to] = [from, to].map(|at| Place {
                        row,
                        text,
                        at: at as usize,
                    });
                    label.select_region(0, 0);
                    view.selecting().ends.set(Some([from, to]));
                    view.roll().queue_draw();
                    return tell(&*view);
                }
            }
        }
    });
}

fn tell<S: Selects>(view: &S) {
    let text = text(view);
    if text.is_empty() {
        return clear(view);
    }
    // The middle button pastes it, as everywhere.
    view.root().primary_clipboard().set_text(&text);
    if let Some([_, to]) = view.selecting().ends.get() {
        view.selected(text, to.row);
    }
}

pub fn clear<S: Selects>(view: &S) {
    if view.selecting().ends.take().is_some() {
        view.roll().queue_draw();
    }
}

impl<K> Selecting<K> {
    pub fn is_dragging(&self) -> bool {
        self.dragging.get()
    }
}

impl<K: Copy> Selecting<K> {
    pub fn has_any(&self) -> bool {
        self.ends.get().is_some()
    }
}

/// Every part between the two ends, with the characters of it that are
/// selected; those of the last one end where it does.
fn each_selected<S: Selects>(
    view: &S,
    rows: &Rows<S::Key>,
    mut act: impl FnMut(&Part, usize, usize),
) {
    let Some(ends) = view.selecting().ends.get() else {
        return;
    };
    let find = |place: Place<S::Key>| {
        let row = rows.iter().position(|(key, _)| *key == place.row)?;
        Some((row, place.text, place.at))
    };
    let [Some(one), Some(other)] = ends.map(find) else {
        return;
    };
    let (from, to) = (one.min(other), one.max(other));
    for (row, (_, parts)) in rows.iter().enumerate().take(to.0 + 1).skip(from.0) {
        for (text, part) in parts.iter().enumerate() {
            let here = (row, text);
            if here < (from.0, from.1) || here > (to.0, to.1) {
                continue;
            }
            let begins = if here == (from.0, from.1) { from.2 } else { 0 };
            let ends = if here == (to.0, to.1) {
                to.2
            } else {
                usize::MAX
            };
            if begins < ends {
                act(part, begins, ends);
            }
        }
    }
}

/// All that is selected, as plain text.
fn text<S: Selects>(view: &S) -> String {
    let rows = view.rows();
    let mut selected = Vec::new();
    each_selected(view, &rows, |part, from, to| {
        let (gap, mark, text) = match part {
            Part::Text(text) => {
                let copied = markdown::copied(&text.label, from, to);
                (text.gap.as_str(), text.mark.as_str(), copied)
            }
            Part::Source(source) => ("\n\n", "", source.clone()),
        };
        if !text.is_empty() {
            selected.push((
                gap.to_owned(),
                if from == 0 {
                    mark.to_owned()
                } else {
                    String::new()
                },
                text,
            ));
        }
    });
    // One word of an item is that word alone.
    let has_marks = selected.len() > 1;
    let mut all = String::new();
    for (gap, mark, text) in selected {
        if !all.is_empty() {
            all += &gap;
        }
        if has_marks {
            all += &mark;
        }
        all += &text;
    }
    all
}

/// Where the text of a label begins, and the part of it on show, in `view`.
fn place_of(label: &gtk::Label, view: &gtk::Widget) -> Option<(graphene::Point, graphene::Rect)> {
    if !label.is_mapped() {
        return None;
    }
    let (left, top) = label.layout_offsets();
    let origin = label.compute_point(view, &graphene::Point::new(left as f32, top as f32))?;
    let mut shown = label.compute_bounds(view)?;
    // A wide block of code scrolls sideways.
    if let Some(around) = label.ancestor(gtk::ScrolledWindow::static_type())
        && around.is_ancestor(view)
        && let Some(bounds) = around.compute_bounds(view)
    {
        shown = shown.intersection(&bounds)?;
    }
    Some((origin, shown))
}

/// The character of the text that a point of the window is in or next to.
fn nearest<S: Selects>(view: &S, x: f64, y: f64) -> Option<Place<S::Key>> {
    let (x, y) = (x as f32, y as f32);
    let away = |at: f32, from: f32, length: f32| (from - at).max(at - from - length).max(0.0);
    let mut least = (f32::INFINITY, f32::INFINITY);
    let mut place = None;
    for (row, parts) in view.rows() {
        for (text, part) in parts.iter().enumerate() {
            let Part::Text(Text { label, .. }) = part else {
                continue;
            };
            let Some((origin, shown)) = place_of(label, view.root().upcast_ref()) else {
                continue;
            };
            let distance = (
                away(y, shown.y(), shown.height()),
                away(x, shown.x(), shown.width()),
            );
            if least <= distance {
                continue;
            }
            let layout = label.layout();
            let words = layout.text();
            let at = if y < shown.y() {
                0
            } else if y > shown.y() + shown.height() {
                words.chars().count()
            } else {
                let units = |points: f32| (points * pango::SCALE as f32) as i32;
                let (_, index, trailing) =
                    layout.xy_to_index(units(x - origin.x()), units(y - origin.y()));
                let before = words.get(..index as usize).unwrap_or(&words);
                before.chars().count() + trailing as usize
            };
            least = distance;
            place = Some(Place { row, text, at });
        }
    }
    place
}

/// Draws what is selected over the texts.
pub fn draw<S: Selects>(view: &S, snapshot: &gtk::Snapshot) {
    if !view.selecting().has_any() {
        return;
    }
    let mut colour = theme::now().accent;
    colour.set_alpha(0.28);
    let points = |units: i32| units as f32 / pango::SCALE as f32;
    let rows = view.rows();
    each_selected(view, &rows, |part, from, to| {
        let Part::Text(Text { label, .. }) = part else {
            return;
        };
        let Some((origin, shown)) = place_of(label, view.roll()) else {
            return;
        };
        let layout = label.layout();
        let words = layout.text();
        let byte = |at: usize| {
            words
                .char_indices()
                .nth(at)
                .map_or(words.len(), |(at, _)| at)
        };
        let (from, to) = (byte(from), byte(to));
        let mut lines = layout.iter();
        loop {
            if let Some(line) = lines.line_readonly() {
                let start = line.start_index() as usize;
                let (from, to) = (from.max(start), to.min(start + line.length() as usize));
                if from < to {
                    let (_, extents) = lines.line_extents();
                    let (top, bottom) = lines.line_yrange();
                    let [one, other] =
                        [from, to].map(|at| points(line.index_to_x((at) as i32, false)));
                    let place = graphene::Rect::new(
                        origin.x() + points(extents.x()) + one.min(other),
                        origin.y() + points(top),
                        (one - other).abs(),
                        points(bottom - top),
                    );
                    if let Some(place) = place.intersection(&shown) {
                        snapshot.append_color(&colour, &place);
                    }
                }
            }
            if !lines.next_line() {
                break;
            }
        }
    });
}
