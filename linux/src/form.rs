//! Rows of settings, as the settings and the first start show them: grouped,
//! each with one control, and worked from the keyboard. A row has the
//! keyboard as a whole; the controls in it are for the pointer.
//!
//! `j` `k` go from row to row, `h` `l` change a value, `l` opens what a row
//! leads to, `Enter` acts, `x` goes back to the default, `p` plays a sound.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;
use mphant_desk::{Code, Key, Swatch};

use crate::desk::icon::{self, Icon};
use crate::desk::{keys, set_class};
use crate::l10n::tr;
use crate::list;
use crate::widgets::{self, Pill};

/// Rows under a title.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Section {
    pub title: String,
    pub rows: Vec<Row>,
    /// A quiet sentence under them.
    pub note: String,
}

impl Section {
    pub fn new(title: &str, rows: Vec<Row>) -> Self {
        Self {
            title: title.into(),
            rows,
            note: String::new(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Row {
    /// What [`Form::new`]'s action knows it by.
    pub id: String,
    pub icon: String,
    pub title: String,
    /// A second line; empty for none.
    pub detail: String,
    /// The second line says what is wrong.
    pub wrong: bool,
    /// Nothing is known of it yet.
    pub quiet: bool,
    pub control: Control,
    /// Whether it can go back to its default; none for one that never can.
    pub reset: Option<bool>,
    /// Colours in small, before the control.
    pub swatches: Vec<Swatch>,
}

impl Row {
    pub fn new(id: &str, icon: &str, title: &str, detail: &str, control: Control) -> Self {
        Self {
            id: id.into(),
            icon: icon.into(),
            title: title.into(),
            detail: detail.into(),
            control,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub enum Control {
    #[default]
    None,
    /// A quiet word.
    Says(String),
    Switch(bool),
    /// One of a few, by the value of each and its title.
    Choice {
        options: Vec<(String, String)>,
        chosen: String,
    },
    /// The three themes, as pictures of themselves.
    Tiles {
        options: Vec<(String, String)>,
        chosen: String,
    },
    Slider {
        min: f64,
        max: f64,
        step: f64,
        value: f64,
        shown: String,
    },
    /// A number between two buttons.
    Stepper(String),
    /// What is chosen from a list that opens.
    Menu(String),
    /// A key; `awaited` while the next one pressed takes its place.
    Key {
        shown: String,
        awaited: bool,
    },
    Button(String),
    /// A button that ends something.
    Danger(String),
    /// A file that can be played, once there is one.
    Sound(bool),
    /// It leads to a page of its own.
    Leads(String),
    /// The row itself does something, and these keys do the same.
    Keys(String),
    /// The row adds something.
    Add,
    /// An address as a code for a phone's camera.
    Code(&'static str),
}

impl Control {
    /// Of a row that runs a command: its keys, or the mark of a row that leads
    /// somewhere when it has none.
    pub fn runs(keys: String) -> Self {
        if keys.is_empty() {
            Self::Leads(keys)
        } else {
            Self::Keys(keys)
        }
    }

    /// All of the row is a button.
    fn is_row(&self) -> bool {
        matches!(self, Self::Leads(_) | Self::Keys(_) | Self::Add)
    }

    /// It does one thing, and so does a click anywhere on its row. Beside
    /// segments or a slider a click means nothing: it must not turn to the next
    /// of them.
    fn is_one(&self) -> bool {
        matches!(
            self,
            Self::Switch(_)
                | Self::Menu(_)
                | Self::Key { .. }
                | Self::Button(_)
                | Self::Danger(_)
                | Self::Sound(_)
        )
    }
}

/// What the user did with a row.
#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    /// `Enter`, or a click on its button: a switch goes the other way, a list
    /// opens.
    Go,
    /// `h` and `l`.
    Step(i32),
    Switch(bool),
    Number(f64),
    Choose(String),
    Reset,
    Play,
}

type OnAct = Rc<dyn Fn(&str, Act)>;

pub struct Form {
    pub root: gtk::Box,
    shown: RefCell<Vec<Section>>,
    rows: RefCell<Vec<Rc<View>>>,
    on_act: OnAct,
    /// The row that had the keyboard last.
    last: RefCell<String>,
}

impl Form {
    /// `on_act` gets the row's id. It is never called while a widget is still
    /// at work, so it may show other rows.
    pub fn new(on_act: impl Fn(&str, Act) + 'static) -> Rc<Self> {
        let on_act = Rc::new(on_act);
        Rc::new(Self {
            root: widgets::vbox(24),
            shown: RefCell::default(),
            rows: RefCell::default(),
            on_act: Rc::new(move |id: &str, act| {
                let (on_act, id) = (on_act.clone(), id.to_owned());
                glib::idle_add_local_full(glib::Priority::HIGH, move || {
                    on_act(&id, act.clone());
                    glib::ControlFlow::Break
                });
            }),
            last: RefCell::default(),
        })
    }

    /// Draws the sections. Where only what is in the rows changed they stay,
    /// and a slider can be dragged on.
    pub fn show(self: &Rc<Self>, sections: &[Section]) {
        let same = {
            let shown = self.shown.borrow();
            if *shown == sections {
                return;
            }
            let shape = |sections: &[Section]| -> Vec<(String, String, usize)> {
                let of = |s: &Section| (s.title.clone(), s.note.clone(), s.rows.len());
                sections.iter().map(of).collect()
            };
            let rows = self.rows.borrow();
            shape(&shown) == shape(sections)
                && rows
                    .iter()
                    .zip(sections.iter().flat_map(|section| &section.rows))
                    .all(|(view, row)| view.fits(row))
        };
        self.shown.replace(sections.to_vec());
        if same {
            let rows = self.rows.borrow();
            let sections = sections.iter().flat_map(|section| &section.rows);
            for (view, row) in rows.iter().zip(sections) {
                view.show(row);
            }
            return;
        }
        let had = self.row_with_keyboard();
        widgets::clear(&self.root);
        let mut views = Vec::new();
        for section in sections {
            let part = widgets::vbox(8);
            if !section.title.is_empty() {
                let title = widgets::label(&section.title, &["label"]);
                title.set_accessible_role(gtk::AccessibleRole::Heading);
                part.append(&title);
            }
            let group = widgets::vbox(0);
            let is_card = !section
                .rows
                .iter()
                .any(|row| matches!(row.control, Control::Tiles { .. }));
            if is_card {
                group.add_css_class("group");
            }
            for row in &section.rows {
                let view = View::new(row, &self.on_act);
                let weak = Rc::downgrade(self);
                let focus = gtk::EventControllerFocus::new();
                let id = row.id.clone();
                focus.connect_enter(move |_| {
                    if let Some(form) = weak.upgrade() {
                        form.last.replace(id.clone());
                    }
                });
                view.root.add_controller(focus);
                group.append(&view.root);
                views.push(view);
            }
            part.append(&group);
            if !section.note.is_empty() {
                part.append(&widgets::text(&section.note, &["detail"]));
            }
            self.root.append(&part);
        }
        self.rows.replace(views);
        if had.is_some() {
            self.focus();
        }
    }

    /// Gives the keyboard to the row that had it last, or to the first one.
    /// False when there is none.
    pub fn focus(&self) -> bool {
        let row = {
            let (rows, last) = (self.rows.borrow(), self.last.borrow());
            let row = rows.iter().find(|row| row.id == *last);
            row.or(rows.first()).cloned()
        };
        row.is_some_and(|row| row.root.grab_focus())
    }

    /// Gives the keyboard to a row; to the first one when it is not there.
    pub fn focus_on(&self, id: &str) -> bool {
        self.last.replace(id.to_owned());
        self.focus()
    }

    /// What this row is for is done: the keyboard goes on from it to the next.
    pub fn pass(&self, id: &str) {
        let at = self.row_with_keyboard();
        let at = at.filter(|at| self.rows.borrow()[*at].id == id);
        if let Some(at) = at {
            self.go(at, 1);
        }
    }

    /// Another page's rows come: the keyboard starts at the first of them.
    pub fn forget(&self) {
        self.last.borrow_mut().clear();
    }

    /// Moves the page the rows are on by halves of what is on show of it.
    /// Always true: the key is used up, also at an end.
    pub fn scroll(&self, halves: f64) -> bool {
        if let Some(place) = self.place() {
            place.set_value(place.value() + halves * place.page_size() / 2.0);
        }
        true
    }

    /// Where the page the rows are on is scrolled to.
    fn place(&self) -> Option<gtk::Adjustment> {
        let page = self.root.ancestor(gtk::ScrolledWindow::static_type());
        Some(page.and_downcast::<gtk::ScrolledWindow>()?.vadjustment())
    }

    /// Where a list opens for a row.
    pub fn control(&self, id: &str) -> Option<gtk::Widget> {
        let rows = self.rows.borrow();
        let row = rows.iter().find(|row| row.id == id)?;
        Some(row.control.clone())
    }

    fn row_with_keyboard(&self) -> Option<usize> {
        self.rows.borrow().iter().position(|row| {
            let on = row.root.root().and_then(|root| root.focus());
            on.is_some_and(|on| on == row.root || on.is_ancestor(&row.root))
        })
    }

    /// A key while a row, or something in it, has the keyboard. True when it
    /// did something.
    pub fn key(&self, key: Key) -> bool {
        let Some(at) = self.row_with_keyboard() else {
            // The rows came only after the keyboard did.
            let moves = matches!(
                key.code,
                Code::Char('j' | 'k') | Code::Down | Code::Up | Code::Enter
            );
            return moves && !key.alt && !key.cmd && self.focus();
        };
        let row = self.rows.borrow()[at].clone();
        let awaited = matches!(&*row.shown.borrow(), Control::Key { awaited: true, .. });
        if awaited {
            // The next key is the answer, whatever it is.
            return false;
        }
        let act = |act| {
            (self.on_act)(&row.id, act);
            true
        };
        if key.alt || key.cmd {
            return false;
        }
        match key.code {
            Code::Char('n' | 'j') if key.ctrl => self.go(at, 1),
            Code::Char('p' | 'k') if key.ctrl => self.go(at, -1),
            Code::Char('d') if key.ctrl => self.scroll(1.0),
            Code::Char('u') if key.ctrl => self.scroll(-1.0),
            _ if key.ctrl => false,
            Code::PageDown => self.scroll(1.0),
            Code::PageUp => self.scroll(-1.0),
            Code::Char('j') | Code::Down => self.go(at, 1),
            Code::Char('k') | Code::Up => self.go(at, -1),
            Code::Char('G') | Code::End => self.go(at, i32::MAX),
            Code::Char('g') | Code::Home => self.go(at, i32::MIN),
            Code::Char('h') | Code::Left if row.steps() => act(Act::Step(-1)),
            Code::Char('l') | Code::Right if row.steps() => act(Act::Step(1)),
            Code::Char('l') | Code::Right if row.opens() => act(Act::Go),
            Code::Char('x') if row.resets.get() => act(Act::Reset),
            Code::Char('p') if matches!(&*row.shown.borrow(), Control::Sound(true)) => {
                act(Act::Play)
            }
            Code::Enter => act(Act::Go),
            _ => false,
        }
    }

    fn go(&self, from: usize, by: i32) -> bool {
        let rows = self.rows.borrow();
        let to = (from as i64 + i64::from(by)).clamp(0, rows.len() as i64 - 1) as usize;
        let row = rows[to].clone();
        drop(rows);
        row.root.grab_focus();
        // What stands over the first row is seen again with it.
        if to == 0
            && let Some(place) = self.place()
        {
            place.set_value(place.lower());
        }
        true
    }
}

/// A row as it is drawn.
struct View {
    id: String,
    /// It has the keyboard for all that is in it.
    root: gtk::Widget,
    icon: Icon,
    title: gtk::Label,
    detail: gtk::Label,
    reset: Option<gtk::Button>,
    resets: Cell<bool>,
    control: gtk::Widget,
    parts: Parts,
    shown: RefCell<Control>,
    /// The app itself changes the control.
    filling: Rc<Cell<bool>>,
}

/// What changes in a control.
enum Parts {
    None,
    Label(gtk::Label),
    Switch(gtk::Switch),
    Choice(Vec<(String, gtk::ToggleButton)>),
    Slider(gtk::Scale, gtk::Label),
    Button(gtk::Button),
    Menu(gtk::Label),
    Sound(gtk::Button),
    Keys(gtk::Box),
}

impl View {
    fn new(row: &Row, on_act: &OnAct) -> Rc<Self> {
        let content = widgets::hbox(12);
        content.add_css_class("settings-inner");
        let icon = Icon::new(&row.icon, icon::LARGE);
        let lines = widgets::vbox(2);
        lines.set_valign(gtk::Align::Center);
        lines.set_hexpand(true);
        lines.set_margin_top(6);
        lines.set_margin_bottom(6);
        let title = widgets::text(&row.title, &["body"]);
        title.set_selectable(false);
        lines.append(&title);
        let detail = widgets::text("", &["detail"]);
        detail.set_selectable(false);
        lines.append(&detail);

        let act = |act: Act| {
            let (on_act, id) = (on_act.clone(), row.id.clone());
            move || on_act(&id, act.clone())
        };
        let filling = Rc::new(Cell::new(false));
        let (control, parts) = control(row, on_act, &filling);

        let is_tiles = matches!(row.control, Control::Tiles { .. });
        if is_tiles {
            content.append(&control);
        } else {
            content.append(&icon);
            content.append(&lines);
        }
        if let (Control::Sound(_), Parts::Sound(play)) = (&row.control, &parts) {
            content.append(play);
        }
        let reset = row.reset.map(|_| {
            let reset = small_button("rotate-ccw", tr("Reset", "デフォルトに戻す"));
            reset.set_tooltip_text(Some(tr("Reset (x)", "デフォルトに戻す（x）")));
            let act = act(Act::Reset);
            reset.connect_clicked(move |_| act());
            content.append(&reset);
            reset
        });
        for swatch in &row.swatches {
            content.append(&list::in_small(swatch));
        }
        if control.parent().is_none() {
            content.append(&control);
        }

        let root: gtk::Widget = if row.control.is_row() {
            let button = gtk::Button::builder().child(&content).build();
            let act = act(Act::Go);
            button.connect_clicked(move |_| act());
            button.upcast()
        } else {
            let root: gtk::Box = glib::Object::builder()
                .property("accessible-role", gtk::AccessibleRole::Group)
                .build();
            content.set_hexpand(true);
            root.append(&content);
            root.set_focusable(true);
            // A click gives it the keyboard, wherever it lands.
            let click = gtk::GestureClick::new();
            let weak = root.downgrade();
            click.connect_pressed(move |_, _, _, _| {
                if let Some(root) = weak.upgrade() {
                    root.grab_focus();
                }
            });
            if row.control.is_one() {
                root.add_css_class("acts");
                let act = act(Act::Go);
                let weak = root.downgrade();
                click.connect_released(move |_, _, x, y| {
                    if weak.upgrade().is_some_and(|root| !on_control(&root, x, y)) {
                        act();
                    }
                });
            }
            root.add_controller(click);
            root.upcast()
        };
        root.add_css_class("settings-row");
        set_class(&root, "tiles", is_tiles);
        set_class(&root, "act", row.control == Control::Add);
        let view = Rc::new(Self {
            id: row.id.clone(),
            root,
            icon,
            title,
            detail,
            reset,
            resets: Cell::new(false),
            control,
            parts,
            shown: RefCell::new(row.control.clone()),
            filling,
        });
        view.show(row);
        view
    }

    /// Whether the row is this one with other values.
    fn fits(&self, row: &Row) -> bool {
        let options = |control: &Control| match control {
            Control::Choice { options, .. } | Control::Tiles { options, .. } => options.clone(),
            _ => Vec::new(),
        };
        let shown = self.shown.borrow();
        self.id == row.id
            && std::mem::discriminant(&*shown) == std::mem::discriminant(&row.control)
            && options(&shown) == options(&row.control)
            && self.reset.is_some() == row.reset.is_some()
    }

    /// Whether `h` and `l` change something.
    fn steps(&self) -> bool {
        matches!(
            &*self.shown.borrow(),
            Control::Switch(_)
                | Control::Choice { .. }
                | Control::Tiles { .. }
                | Control::Slider { .. }
                | Control::Stepper(_)
        )
    }

    /// Whether there is something behind it to go into: a list or a page.
    fn opens(&self) -> bool {
        matches!(
            &*self.shown.borrow(),
            Control::Menu(_) | Control::Leads(_) | Control::Add
        )
    }

    fn show(&self, row: &Row) {
        self.filling.set(true);
        self.icon.set(&row.icon);
        self.title.set_text(&row.title);
        if self.detail.text() != row.detail {
            self.detail.set_text(&row.detail);
        }
        self.detail.set_visible(!row.detail.is_empty());
        set_class(&self.detail, "error", row.wrong);
        set_class(&self.root, "quiet-row", row.quiet);
        let resets = row.reset == Some(true);
        self.resets.set(resets);
        if let Some(reset) = &self.reset {
            // Its room stays, so that nothing moves.
            reset.set_opacity(if resets { 1.0 } else { 0.0 });
            reset.set_can_target(resets);
            reset.update_state(&[gtk::accessible::State::Hidden(!resets)]);
        }
        let mut says = String::new();
        match (&self.parts, &row.control) {
            (Parts::Label(label), Control::Says(text) | Control::Leads(text)) => {
                label.set_text(text);
                says.clone_from(text);
            }
            (Parts::Label(label), Control::Stepper(text)) => {
                label.set_text(text);
                says.clone_from(text);
            }
            (Parts::Switch(switch), Control::Switch(on)) => {
                switch.set_active(*on);
                widgets::name(switch, &row.title);
                says = on_off(*on).into();
            }
            (
                Parts::Choice(buttons),
                Control::Choice { chosen, options } | Control::Tiles { chosen, options },
            ) => {
                for (value, button) in buttons {
                    button.set_active(value == chosen);
                }
                let chosen = options.iter().find(|(value, _)| value == chosen);
                says = chosen.map(|(_, title)| title.clone()).unwrap_or_default();
            }
            (Parts::Slider(scale, label), Control::Slider { value, shown, .. }) => {
                scale.set_value(*value);
                widgets::name(scale, &row.title);
                label.set_text(shown);
                says.clone_from(shown);
            }
            (Parts::Menu(label), Control::Menu(text)) => {
                label.set_text(text);
                says.clone_from(text);
            }
            (Parts::Button(button), Control::Button(title) | Control::Danger(title)) => {
                button.set_label(title);
                widgets::name(button, &format!("{title}: {}", row.title));
            }
            (Parts::Button(button), Control::Key { shown, awaited }) => {
                button.set_label(if *awaited {
                    tr("Press a key…", "キーを押してください…")
                } else {
                    shown
                });
                set_class(button, "awaits", *awaited);
                says = button.label().map(String::from).unwrap_or_default();
            }
            (Parts::Sound(play), Control::Sound(plays)) => {
                play.set_opacity(if *plays { 1.0 } else { 0.0 });
                play.set_can_target(*plays);
            }
            (Parts::Keys(cap), Control::Keys(shown)) => crate::desk::set_keys(cap, shown),
            _ => {}
        }
        widgets::name(&self.root, &row.title);
        let parts = [says.as_str(), row.detail.as_str()];
        let parts: Vec<&str> = parts.into_iter().filter(|part| !part.is_empty()).collect();
        self.root
            .update_property(&[gtk::accessible::Property::Description(&parts.join(", "))]);
        self.shown.replace(row.control.clone());
        self.filling.set(false);
    }
}

/// Whether a place in a row is on a button or a switch, which acts itself.
fn on_control(row: &gtk::Box, x: f64, y: f64) -> bool {
    let hit = row.pick(x, y, gtk::PickFlags::DEFAULT);
    std::iter::successors(hit, gtk::Widget::parent)
        .take_while(|widget| widget != row)
        .any(|widget| widget.is::<gtk::Button>() || widget.is::<gtk::Switch>())
}

fn on_off(on: bool) -> &'static str {
    if on {
        tr("on", "オン")
    } else {
        tr("off", "オフ")
    }
}

/// A button of 24 with an icon of 14.
fn small_button(name: &str, says: &str) -> gtk::Button {
    let button = icon::button(name, 14, says);
    button.add_css_class("icon");
    button.add_css_class("small");
    button.set_focusable(false);
    button.set_valign(gtk::Align::Center);
    button
}

/// The control at the right of a row, and what changes in it.
fn control(row: &Row, on_act: &OnAct, filling: &Rc<Cell<bool>>) -> (gtk::Widget, Parts) {
    let tell = {
        let (on_act, id, filling) = (on_act.clone(), row.id.clone(), filling.clone());
        Rc::new(move |act: Act| {
            if !filling.get() {
                on_act(&id, act);
            }
        })
    };
    let switch = || {
        let switch = gtk::Switch::new();
        switch.set_focusable(false);
        switch.set_valign(gtk::Align::Center);
        let tell = tell.clone();
        switch.connect_active_notify(move |switch| tell(Act::Switch(switch.is_active())));
        switch
    };
    let go = |button: &gtk::Button| {
        let tell = tell.clone();
        button.set_focusable(false);
        button.connect_clicked(move |_| tell(Act::Go));
    };
    match &row.control {
        Control::None => (widgets::hbox(0).upcast(), Parts::None),
        Control::Says(_) => {
            let label = widgets::label("", &["says"]);
            (label.clone().upcast(), Parts::Label(label))
        }
        Control::Switch(_) => {
            let switch = switch();
            (switch.clone().upcast(), Parts::Switch(switch))
        }
        Control::Choice { options, .. } => {
            let titles: Vec<&str> = options.iter().map(|(_, title)| title.as_str()).collect();
            let (root, buttons) = widgets::segments(&row.title, &titles);
            root.set_valign(gtk::Align::Center);
            root.set_homogeneous(false);
            let values = options.iter().map(|(value, _)| value.clone());
            (root.upcast(), choice(values.zip(buttons), &tell))
        }
        Control::Tiles { options, .. } => {
            let root = widgets::hbox(8);
            root.set_homogeneous(true);
            root.set_hexpand(true);
            root.set_accessible_role(gtk::AccessibleRole::RadioGroup);
            let mut buttons: Vec<(String, gtk::ToggleButton)> = Vec::new();
            for (value, title) in options {
                let face = widgets::vbox(6);
                let letters = widgets::label("Aa", &["theme-face", value]);
                letters.set_xalign(0.5);
                face.append(&letters);
                let name = widgets::label(title, &["body"]);
                name.set_xalign(0.5);
                face.append(&name);
                let tile = gtk::ToggleButton::new();
                tile.set_child(Some(&face));
                tile.set_group(buttons.first().map(|(_, button)| button));
                tile.add_css_class("theme-tile");
                widgets::name(&tile, title);
                root.append(&tile);
                buttons.push((value.clone(), tile));
            }
            (root.upcast(), choice(buttons.into_iter(), &tell))
        }
        Control::Slider { min, max, step, .. } => {
            let both = widgets::hbox(12);
            let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, *min, *max, *step);
            scale.set_draw_value(false);
            scale.set_focusable(false);
            scale.set_size_request(152, -1);
            scale.set_valign(gtk::Align::Center);
            let (min, max, step) = (*min, *max, *step);
            let tell = tell.clone();
            scale.connect_change_value(move |scale, _, value| {
                let value = snapped(value, min, max, step);
                if scale.value() != value {
                    scale.set_value(value);
                    tell(Act::Number(value));
                }
                glib::Propagation::Stop
            });
            both.append(&scale);
            let label = widgets::label("", &["says", "amount"]);
            label.set_xalign(1.0);
            both.append(&label);
            (both.upcast(), Parts::Slider(scale, label))
        }
        Control::Stepper(_) => {
            let root = widgets::hbox(0);
            root.add_css_class("stepper");
            root.set_valign(gtk::Align::Center);
            let button = |name, says, by| {
                let button = small_button(name, says);
                let tell = tell.clone();
                button.connect_clicked(move |_| tell(Act::Step(by)));
                button
            };
            root.append(&button("minus", tr("Less", "減らす"), -1));
            let label = widgets::label("", &["number"]);
            label.set_xalign(0.5);
            root.append(&label);
            root.append(&button("plus", tr("More", "増やす"), 1));
            (root.upcast(), Parts::Label(label))
        }
        Control::Menu(_) => {
            let content = widgets::hbox(6);
            let label = widgets::label("", &[]);
            label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            label.set_max_width_chars(24);
            content.append(&label);
            content.append(&Icon::new("chevrons-up-down", 14));
            let button = widgets::small_pill("", Pill::Normal);
            button.set_child(Some(&content));
            widgets::name(&button, &row.title);
            go(&button);
            (button.upcast(), Parts::Menu(label))
        }
        Control::Key { .. } | Control::Button(_) => {
            let button = widgets::small_pill("", Pill::Normal);
            go(&button);
            (button.clone().upcast(), Parts::Button(button))
        }
        Control::Danger(_) => {
            let button = widgets::small_pill("", Pill::Danger);
            go(&button);
            (button.clone().upcast(), Parts::Button(button))
        }
        Control::Sound(_) => {
            let play = small_button("play", tr("Play", "再生"));
            play.set_tooltip_text(Some(tr("Play (p)", "再生（p）")));
            let told = tell.clone();
            play.connect_clicked(move |_| told(Act::Play));
            let button = widgets::small_pill(tr("Choose…", "選択…"), Pill::Normal);
            go(&button);
            widgets::name(
                &button,
                &format!("{}: {}", tr("Choose…", "選択…"), row.title),
            );
            (button.upcast(), Parts::Sound(play))
        }
        Control::Leads(_) => {
            let both = widgets::hbox(8);
            let label = widgets::label("", &["says"]);
            both.append(&label);
            let chevron = Icon::new("chevron-right", 14);
            chevron.add_css_class("leads");
            both.append(&chevron);
            (both.upcast(), Parts::Label(label))
        }
        Control::Keys(shown) => {
            let cap = keys(shown);
            (cap.clone().upcast(), Parts::Keys(cap))
        }
        Control::Code(address) => {
            let code = crate::desk::invite::small_code(address);
            (code.upcast(), Parts::None)
        }
        Control::Add => {
            let icon = Icon::new("chevrons-up-down", 14);
            icon.add_css_class("leads");
            (icon.upcast(), Parts::None)
        }
    }
}

/// Buttons of which one is on, each for a value.
fn choice(
    buttons: impl Iterator<Item = (String, gtk::ToggleButton)>,
    tell: &Rc<impl Fn(Act) + 'static>,
) -> Parts {
    let buttons: Vec<(String, gtk::ToggleButton)> = buttons.collect();
    for (value, button) in &buttons {
        button.set_focusable(false);
        let (tell, value) = (tell.clone(), value.clone());
        button.connect_toggled(move |button| {
            if button.is_active() {
                tell(Act::Choose(value.clone()));
            }
        });
    }
    Parts::Choice(buttons)
}

/// The step of a slider that is nearest to where it was dragged.
fn snapped(value: f64, min: f64, max: f64, step: f64) -> f64 {
    let value = min + ((value - min) / step).round() * step;
    // Without what the steps add up to.
    ((value * 100.0).round() / 100.0).clamp(min, max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slider_stops_at_its_steps() {
        assert_eq!(snapped(0.874, 0.5, 1.0, 0.05), 0.85);
        assert_eq!(snapped(0.99, 0.5, 1.0, 0.05), 1.0);
        assert_eq!(snapped(-4.0, 0.0, 60.0, 5.0), 0.0);
        assert_eq!(snapped(23.0, 0.0, 60.0, 5.0), 25.0);
    }

    #[gtk::test]
    fn a_row_without_a_key_leads_somewhere_instead_of_showing_an_empty_cap() {
        assert_eq!(Control::runs(String::new()), Control::Leads(String::new()));
        assert_eq!(Control::runs("F1".into()), Control::Keys("F1".into()));
        let cap = keys("");
        assert!(!cap.get_visible());
        crate::desk::set_keys(&cap, "F1");
        assert!(cap.get_visible());
    }

    #[gtk::test]
    fn the_keyboard_goes_on_from_a_row_that_is_done() {
        let form = Form::new(|_, _| ());
        let row = |id| Row::new(id, "file", id, "", Control::Switch(true));
        form.show(&[Section::new(
            "",
            vec![row("here"), row("next"), row("last")],
        )]);
        let window = gtk::Window::new();
        window.set_child(Some(&form.root));
        window.present();
        form.focus();
        form.pass("next");
        assert_eq!(form.row_with_keyboard(), Some(0), "it was on another");
        form.pass("here");
        assert_eq!(form.row_with_keyboard(), Some(1));
        window.destroy();
    }

    #[gtk::test]
    fn rows_are_worked_with_keys() {
        let acts: Rc<RefCell<Vec<(String, Act)>>> = Rc::default();
        let told = acts.clone();
        let form = Form::new(move |id, act| told.borrow_mut().push((id.to_owned(), act)));
        let switch = |on| {
            vec![Section::new(
                "Vim",
                vec![
                    Row {
                        reset: Some(on),
                        ..Row::new("vim", "keyboard", "Vim mode", "", Control::Switch(on))
                    },
                    Row::new("open", "file", "File", "", Control::Button("Open".into())),
                    Row::new("font", "type", "Font", "", Control::Menu("Mono".into())),
                ],
            )]
        };
        form.show(&switch(false));
        let window = gtk::Window::new();
        window.set_child(Some(&form.root));
        window.present();
        assert!(form.focus());
        // There is nothing to go back from yet.
        assert!(!form.key('x'.into()));
        assert!(form.key('l'.into()));
        form.show(&switch(true));
        assert!(form.key('x'.into()));
        assert!(form.key('j'.into()) && form.key(Code::Enter.into()));
        // A button has no other value.
        assert!(!form.key('l'.into()));
        // A list has something to go into, and nothing to go back to.
        assert!(form.key('j'.into()) && form.key('l'.into()));
        assert!(!form.key('h'.into()));
        while glib::MainContext::default().iteration(false) {}
        let expected = [
            ("vim", Act::Step(1)),
            ("vim", Act::Reset),
            ("open", Act::Go),
            ("font", Act::Go),
        ];
        let acts: Vec<(String, Act)> = acts.take();
        assert_eq!(acts, expected.map(|(id, act)| (id.to_owned(), act)));
        window.destroy();
    }
}
