//! Where the windows are on screen: the area that puts each where the desk
//! says, a session's window, and the terminal in it, whole or some rows.

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{glib, graphene, gsk};
use mphant_desk::Rect;

/// Left and right of a terminal, in pixels.
pub const INSET: i32 = 8;

glib::wrapper! {
    /// Puts its children where they are told to be.
    pub struct Area(ObjectSubclass<area::Area>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Area {
    /// `resized` is called while the area is laid out with another size,
    /// and answers with the children's new places.
    pub fn new(resized: impl Fn(i32, i32) -> Vec<(gtk::Widget, Rect)> + 'static) -> Self {
        let area: Self = glib::Object::new();
        let _ = area.imp().resized.set(Box::new(resized));
        area
    }

    /// Shows exactly these children, the last one on top.
    pub fn set(&self, children: Vec<(gtk::Widget, Rect)>) {
        let imp = self.imp();
        if *imp.children.borrow() == children {
            return;
        }
        let old = imp.children.replace(children.clone());
        for (gone, _) in &old {
            if children.iter().all(|(child, _)| child != gone) {
                gone.unparent();
            }
        }
        let mut before: Option<gtk::Widget> = None;
        for (child, _) in &children {
            child.insert_after(self, before.as_ref());
            before = Some(child.clone());
        }
        self.queue_allocate();
    }
}

mod area {
    use std::cell::{Cell, OnceCell, RefCell};

    use super::*;

    type Resized = Box<dyn Fn(i32, i32) -> Vec<(gtk::Widget, Rect)>>;

    #[derive(Default)]
    pub struct Area {
        pub children: RefCell<Vec<(gtk::Widget, Rect)>>,
        pub resized: OnceCell<Resized>,
        size: Cell<(i32, i32)>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Area {
        const NAME: &'static str = "MphArea";
        type Type = super::Area;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("area");
        }
    }

    impl ObjectImpl for Area {
        fn dispose(&self) {
            for (child, _) in self.children.take() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Area {
        fn measure(&self, _: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            (0, 0, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            if self.size.replace((width, height)) != (width, height)
                && let Some(resized) = self.resized.get()
            {
                let places = resized(width, height);
                for (child, place) in self.children.borrow_mut().iter_mut() {
                    if let Some((_, new)) = places.iter().find(|(known, _)| known == child) {
                        *place = *new;
                    }
                }
            }
            for (child, place) in self.children.borrow().iter() {
                // Neighbours share their edge, whatever it is rounded to.
                let (left, top) = (place.x.round(), place.y.round());
                let width = ((place.x + place.width).round() - left).max(0.0) as i32;
                let height = ((place.y + place.height).round() - top).max(0.0) as i32;
                put(child, left as i32, top as i32, width, height);
            }
        }
    }
}

/// Gives a child exactly this place.
pub fn put(child: &impl IsA<gtk::Widget>, x: i32, y: i32, width: i32, height: i32) {
    // GTK insists on being asked, whatever comes of it.
    child.measure(gtk::Orientation::Horizontal, -1);
    let to = gsk::Transform::new().translate(&graphene::Point::new(x as f32, y as f32));
    child.allocate(width, height, -1, Some(to));
}

glib::wrapper! {
    /// Keeps its child as wide as a conversation is, in the middle.
    pub struct Column(ObjectSubclass<column::Column>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Column {
    pub fn new(child: &impl IsA<gtk::Widget>) -> Self {
        let column: Self = glib::Object::new();
        child.set_parent(&column);
        column
    }
}

mod column {
    use super::*;
    use crate::desk::talk;

    #[derive(Default)]
    pub struct Column;

    #[glib::object_subclass]
    impl ObjectSubclass for Column {
        const NAME: &'static str = "MphColumn";
        type Type = super::Column;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Column {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Column {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, size: i32) -> (i32, i32, i32, i32) {
            let Some(child) = self.obj().first_child() else {
                return (0, 0, -1, -1);
            };
            match orientation {
                gtk::Orientation::Horizontal => (0, talk::column(i32::MAX), -1, -1),
                _ => {
                    let width = if size < 0 { size } else { talk::column(size) };
                    let (least, natural, ..) = child.measure(orientation, width);
                    (least, natural, -1, -1)
                }
            }
        }

        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            if let Some(child) = self.obj().first_child() {
                let column = talk::column(width);
                put(&child, (width - column) / 2, 0, column, height);
            }
        }
    }
}

/// What of a terminal is on show.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Grid {
    /// The whole terminal, in pixels.
    pub pixels: (i32, i32),
    pub cell: (i32, i32),
    /// The first row on show and how many; all of them without.
    pub rows: Option<(i32, i32)>,
    /// The cell of the cursor, while text is composed at it.
    pub cursor: (i32, i32),
}

impl Grid {
    /// The size of what is on show.
    fn size(&self) -> (i32, i32) {
        let height = self
            .rows
            .map_or(self.pixels.1, |(_, count)| count * self.cell.1);
        (self.pixels.0, height)
    }

    /// How far the terminal's top is above what is on show.
    fn above(&self) -> i32 {
        self.rows.map_or(0, |(first, _)| first * self.cell.1)
    }
}

glib::wrapper! {
    /// A terminal, or some of its rows. There is one for a session's window;
    /// it moves between the places that show it, and the terminal keeps its
    /// size in all of them.
    pub struct Clip(ObjectSubclass<clip::Clip>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Clip {
    pub fn new(terminal: &impl IsA<gtk::Widget>) -> Self {
        let clip: Self = glib::Object::new();
        terminal.set_parent(&clip);
        let _ = clip.imp().terminal.set(terminal.clone().upcast());
        clip
    }

    pub fn set_grid(&self, grid: Grid) {
        let old = self.imp().grid.replace(grid);
        if old.size() != grid.size() {
            self.queue_resize();
        } else if old != grid {
            self.queue_allocate();
        }
    }

    /// The text being composed at the cursor.
    pub fn set_preedit(&self, preedit: Option<&gtk::Widget>) {
        let slot = &self.imp().preedit;
        if slot.borrow().as_ref() == preedit {
            return;
        }
        if let Some(old) = slot.replace(preedit.cloned()) {
            old.unparent();
        }
        if let Some(preedit) = preedit {
            preedit.insert_after(self, self.imp().terminal.get());
        }
    }

    /// The cursor's cell in the coordinates of the terminal.
    pub fn cursor(&self) -> gtk::gdk::Rectangle {
        let grid = self.imp().grid.get();
        let (width, height) = grid.cell;
        gtk::gdk::Rectangle::new(
            grid.cursor.0 * width,
            grid.cursor.1 * height,
            width.max(1),
            height.max(1),
        )
    }
}

mod clip {
    use std::cell::{Cell, OnceCell, RefCell};

    use super::*;

    #[derive(Default)]
    pub struct Clip {
        pub terminal: OnceCell<gtk::Widget>,
        pub preedit: RefCell<Option<gtk::Widget>>,
        pub grid: Cell<Grid>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Clip {
        const NAME: &'static str = "MphClip";
        type Type = super::Clip;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("clip");
        }
    }

    impl ObjectImpl for Clip {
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

    impl WidgetImpl for Clip {
        fn measure(&self, orientation: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            let (width, height) = self.grid.get().size();
            let natural = match orientation {
                gtk::Orientation::Horizontal => width,
                _ => height,
            };
            (0, natural, -1, -1)
        }

        fn size_allocate(&self, width: i32, _height: i32, _baseline: i32) {
            let grid = self.grid.get();
            let up = -grid.above();
            if let Some(terminal) = self.terminal.get() {
                put(terminal, 0, up, grid.pixels.0, grid.pixels.1);
            }
            if let Some(preedit) = &*self.preedit.borrow() {
                let (_, wide, ..) = preedit.measure(gtk::Orientation::Horizontal, -1);
                // A long text that would leave the window begins earlier.
                let x = (grid.cursor.0 * grid.cell.0).min(width - wide).max(0);
                put(
                    preedit,
                    x,
                    up + grid.cursor.1 * grid.cell.1,
                    wide,
                    grid.cell.1,
                );
            }
        }
    }
}

glib::wrapper! {
    /// A session's window: its terminal, or something over the whole of it.
    pub struct Stage(ObjectSubclass<stage::Stage>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Stage {
    /// `resized` is called while the window is laid out with another size.
    pub fn new(resized: impl Fn(i32, i32) + 'static) -> Self {
        let stage: Self = glib::Object::new();
        let _ = stage.imp().resized.set(Box::new(resized));
        stage
    }

    fn place(&self, slot: &std::cell::RefCell<Option<gtk::Widget>>, child: Option<&gtk::Widget>) {
        if slot.borrow().as_ref() == child {
            return;
        }
        if let Some(old) = slot.replace(child.cloned()) {
            old.unparent();
        }
        self.imp().order(self);
        self.queue_allocate();
    }

    pub fn set_terminal(&self, terminal: Option<&Clip>) {
        let terminal = terminal.map(|clip| clip.upcast_ref());
        self.place(&self.imp().terminal, terminal);
    }

    /// What stands in the whole window: a conversation, or a shell's text.
    pub fn set_cover(&self, cover: Option<&gtk::Widget>) {
        self.place(&self.imp().cover, cover);
    }

    /// A sentence over the window, e.g. why the terminal is not shown.
    pub fn set_note(&self, note: Option<&gtk::Widget>) {
        self.place(&self.imp().note, note);
    }
}

mod stage {
    use std::cell::{Cell, OnceCell, RefCell};

    use super::*;

    type Resized = Box<dyn Fn(i32, i32)>;
    type Slot = RefCell<Option<gtk::Widget>>;

    #[derive(Default)]
    pub struct Stage {
        pub resized: OnceCell<Resized>,
        pub terminal: Slot,
        pub cover: Slot,
        pub note: Slot,
        size: Cell<(i32, i32)>,
    }

    impl Stage {
        /// The terminal at the back, the note in front.
        pub fn order(&self, stage: &super::Stage) {
            let mut before: Option<gtk::Widget> = None;
            for slot in [&self.terminal, &self.cover, &self.note] {
                if let Some(child) = &*slot.borrow() {
                    child.insert_after(stage, before.as_ref());
                    before = Some(child.clone());
                }
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Stage {
        const NAME: &'static str = "MphStage";
        type Type = super::Stage;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("stage");
        }
    }

    impl ObjectImpl for Stage {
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

    impl WidgetImpl for Stage {
        fn measure(&self, _: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            (0, 0, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            if self.size.replace((width, height)) != (width, height)
                && let Some(resized) = self.resized.get()
            {
                resized(width, height);
            }
            if let Some(terminal) = &*self.terminal.borrow() {
                put(terminal, INSET, 0, (width - INSET).max(1), height);
            }
            if let Some(cover) = &*self.cover.borrow() {
                put(cover, 0, 0, width, height);
            }
            if let Some(note) = &*self.note.borrow() {
                let (_, wide, ..) = note.measure(gtk::Orientation::Horizontal, -1);
                let wide = wide.min(width - 24).max(1);
                let (_, tall, ..) = note.measure(gtk::Orientation::Vertical, wide);
                put(note, (width - wide) / 2, 12, wide, tall);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clipped_terminal_is_as_high_as_its_rows() {
        let whole = Grid {
            pixels: (640, 400),
            cell: (8, 20),
            rows: None,
            cursor: (0, 0),
        };
        assert_eq!((whole.size(), whole.above()), ((640, 400), 0));
        let some = Grid {
            rows: Some((12, 5)),
            ..whole
        };
        assert_eq!((some.size(), some.above()), ((640, 100), 240));
    }
}
