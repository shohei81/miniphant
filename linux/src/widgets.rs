//! The app's pieces, shared by every screen. Their look is in style.css;
//! here they are put together.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use crate::model::Mark;

pub fn label(text: &str, classes: &[&str]) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_xalign(0.0);
    for class in classes {
        label.add_css_class(class);
    }
    label
}

/// Text that wraps, can be selected and copied.
pub fn text(text: &str, classes: &[&str]) -> gtk::Label {
    let label = label(text, classes);
    label.set_wrap(true);
    label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    label.set_selectable(true);
    label.set_focusable(false);
    label
}

pub fn hbox(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Horizontal, spacing)
}

/// The reading column in a centre `centre` wide: 64 % of it between 680
/// and 880, never wider than the centre minus 48 (docs/visual-design.md).
pub fn column_width(centre: i32) -> i32 {
    let share = (f64::from(centre) * 0.64).round() as i32;
    share.clamp(680, 880).min(centre - 48).max(0)
}

/// Centres `child` in the reading column, `extra` wider (the composer's
/// overhang). The column follows the width the clamp is given.
pub fn reading_clamp(child: &impl IsA<gtk::Widget>, extra: i32) -> adw::Clamp {
    let margin = (24 - extra / 2).max(0);
    child.set_margin_start(margin);
    child.set_margin_end(margin);
    let clamp = adw::Clamp::new();
    clamp.set_child(Some(child));
    let fit = move |clamp: &adw::Clamp| {
        let size = column_width(clamp.width()) + extra + 2 * margin;
        if clamp.maximum_size() != size {
            clamp.set_maximum_size(size);
            clamp.set_tightening_threshold(size);
        }
    };
    fit(&clamp);
    // GTK does not announce a new width; look once a frame, which costs a
    // comparison while nothing changes.
    clamp.add_tick_callback(move |clamp, _| {
        fit(clamp);
        glib::ControlFlow::Continue
    });
    clamp
}

pub fn vbox(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, spacing)
}

pub fn spacer() -> gtk::Box {
    let spacer = hbox(0);
    spacer.set_hexpand(true);
    spacer
}

pub fn clear(container: &gtk::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}

pub fn spinner() -> gtk::Spinner {
    let spinner = gtk::Spinner::new();
    spinner.set_spinning(true);
    spinner.set_size_request(13, 13);
    spinner.set_valign(gtk::Align::Center);
    spinner
}

/// The attention dot by itself.
pub fn dot() -> gtk::Box {
    let dot = hbox(0);
    dot.add_css_class("dot");
    dot.set_valign(gtk::Align::Center);
    dot.set_halign(gtk::Align::Center);
    dot.set_size_request(8, 8);
    dot
}

/// A mark in the slot reserved for it, which keeps its size whatever it
/// holds, so a change of state never moves what is beside it.
pub fn mark(mark: Mark) -> gtk::Box {
    let slot = hbox(0);
    slot.add_css_class("mark");
    slot.set_size_request(14, 14);
    slot.set_valign(gtk::Align::Center);
    // What it holds is centred in it; the slot itself never grows.
    slot.set_hexpand(false);
    match mark {
        Mark::None => {}
        Mark::Working => {
            let spinner = spinner();
            spinner.set_hexpand(true);
            slot.append(&spinner);
            slot.update_property(&[gtk::accessible::Property::Description("working")]);
        }
        Mark::Attention | Mark::Unseen => {
            let dot = dot();
            dot.set_hexpand(true);
            if mark == Mark::Unseen {
                dot.add_css_class("unseen");
            }
            slot.append(&dot);
            let says = if mark == Mark::Attention {
                "waits for you"
            } else {
                "finished"
            };
            slot.update_property(&[gtk::accessible::Property::Description(says)]);
        }
    }
    slot
}

/// A row of a list: a name, a second line, and one trailing mark. The same
/// height in every state.
pub fn row(
    name: &str,
    mark_of: Mark,
    active_at: Option<u64>,
    selected: bool,
    dimmed: bool,
) -> gtk::Button {
    let button = gtk::Button::new();
    button.add_css_class("row");
    if selected {
        button.add_css_class("selected");
    }
    let content = hbox(8);
    let name_label = label(name, &["name"]);
    name_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    name_label.set_hexpand(true);
    content.append(&name_label);
    // One trailing slot: the mark, or else the age.
    let age = (mark_of == Mark::None)
        .then_some(active_at)
        .flatten()
        .map(crate::model::age_of);
    let slot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    slot.add_css_class("slot");
    slot.set_halign(gtk::Align::End);
    match &age {
        Some(age) => {
            let text = label(age, &["quiet"]);
            text.set_hexpand(true);
            text.set_xalign(1.0);
            slot.append(&text);
        }
        None => {
            let shown = mark(mark_of);
            shown.set_hexpand(true);
            shown.set_halign(gtk::Align::End);
            slot.append(&shown);
        }
    }
    content.append(&slot);
    if dimmed {
        content.add_css_class("dimmed");
    }
    button.set_child(Some(&content));
    self::name(
        &button,
        &match &age {
            Some(age) => format!("{name}, {age}"),
            None => name.to_owned(),
        },
    );
    if selected {
        button.update_state(&[gtk::accessible::State::Selected(Some(true))]);
    }
    button
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Pill {
    /// The usual button, on a fill.
    Normal,
    /// The one thing a view is for, in ink. At most one per view.
    Primary,
    /// Ends a call, or confirms something destructive.
    Danger,
    /// Text only, for what leads elsewhere.
    Plain,
    /// The background with a hairline: only the sidebar's New button.
    Outline,
}

pub fn pill(text: &str, kind: Pill) -> gtk::Button {
    let button = gtk::Button::with_label(text);
    button.add_css_class("pill");
    match kind {
        Pill::Normal => {}
        Pill::Primary => button.add_css_class("primary"),
        Pill::Danger => button.add_css_class("danger"),
        Pill::Plain => button.add_css_class("plain"),
        Pill::Outline => button.add_css_class("outline"),
    }
    button.set_valign(gtk::Align::Center);
    button
}

/// Gives a control `label` as its accessible name. A button with text is
/// labelled by that text, which screen readers prefer to a label set on
/// it, so that relation goes; `set_label` brings it back, so call this
/// after it.
pub fn name(control: &impl IsA<gtk::Accessible>, label: &str) {
    control.reset_relation(gtk::AccessibleRelation::LabelledBy);
    control.update_property(&[gtk::accessible::Property::Label(label)]);
}

pub fn small_pill(text: &str, kind: Pill) -> gtk::Button {
    let button = pill(text, kind);
    button.add_css_class("small");
    button
}

/// A control of the composer's lower row that opens a list of choices: its
/// title in secondary with a `⌄`, or an icon; a fill on hover.
pub struct Select {
    pub button: gtk::MenuButton,
    list: gtk::Box,
    popover: gtk::Popover,
}

impl Select {
    /// `tooltip` says what it chooses.
    pub fn new(tooltip: &str) -> Self {
        let select = Self::bare(tooltip);
        select.button.set_always_show_arrow(true);
        select
    }

    pub fn icon(icon: &str, tooltip: &str) -> Self {
        let select = Self::bare(tooltip);
        select.button.set_icon_name(icon);
        select
    }

    fn bare(tooltip: &str) -> Self {
        let button = gtk::MenuButton::new();
        button.add_css_class("composer-control");
        button.set_tooltip_text(Some(tooltip));
        name(&button, tooltip);
        button.set_valign(gtk::Align::Center);
        let list = vbox(0);
        list.add_css_class("menu-list");
        let popover = gtk::Popover::new();
        popover.set_child(Some(&list));
        popover.set_has_arrow(false);
        button.set_popover(Some(&popover));
        Self {
            button,
            list,
            popover,
        }
    }

    pub fn set_title(&self, title: &str) {
        if self.button.label().as_deref() != Some(title) {
            self.button.set_label(title);
        }
    }

    pub fn clear(&self) {
        while let Some(child) = self.list.first_child() {
            self.list.remove(&child);
        }
    }

    /// A word above the items that follow.
    pub fn header(&self, text: &str) {
        let header = label(text, &["detail"]);
        header.add_css_class("menu-header");
        self.list.append(&header);
    }

    /// One choice; `on` marks the chosen one. Choosing it closes the list.
    pub fn item(&self, text: &str, on: bool, action: impl Fn() + 'static) {
        let item = gtk::Button::with_label(text);
        item.add_css_class("flat");
        item.add_css_class("menu-item");
        if on {
            item.add_css_class("on");
            item.update_state(&[gtk::accessible::State::Checked(
                gtk::AccessibleTristate::True,
            )]);
        }
        let popover = self.popover.clone();
        item.connect_clicked(move |_| {
            popover.popdown();
            action();
        });
        self.list.append(&item);
    }
}

/// A round button that is only an icon; `tooltip` says what it does.
pub fn icon_button(icon: &str, tooltip: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name(icon);
    button.add_css_class("icon");
    button.set_tooltip_text(Some(tooltip));
    name(&button, tooltip);
    button.set_valign(gtk::Align::Center);
    button
}

/// An icon button that opens a menu under itself.
pub fn icon_menu(icon: &str, tooltip: &str, menu: &gtk::gio::Menu) -> gtk::MenuButton {
    let button = gtk::MenuButton::new();
    button.set_icon_name(icon);
    button.add_css_class("icon");
    button.set_tooltip_text(Some(tooltip));
    name(&button, tooltip);
    button.set_menu_model(Some(menu));
    if let Some(popover) = button.popover().and_downcast::<gtk::PopoverMenu>() {
        name_menu_items(&popover);
    }
    button.set_valign(gtk::Align::Center);
    if let Some(inner) = button.first_child() {
        inner.add_css_class("icon");
    }
    button
}

/// Gives each item of a menu its label as its accessible name: GTK builds
/// the items of a menu model without one, so a screen reader could not tell
/// them apart. They are named as the menu is made, before anything reads
/// them, and again each time it opens, for items the model gained since.
pub fn name_menu_items(popover: &gtk::PopoverMenu) {
    fn name_items(popover: &gtk::PopoverMenu) {
        let mut widgets = vec![popover.clone().upcast::<gtk::Widget>()];
        while let Some(widget) = widgets.pop() {
            if widget.type_().name() == "GtkModelButton"
                && let Some(text) = widget.property::<Option<String>>("text")
            {
                // GTK names it after the label inside, which it hides from
                // assistive technologies.
                name(&widget, &text);
            }
            let mut child = widget.first_child();
            while let Some(found) = child {
                child = found.next_sibling();
                widgets.push(found);
            }
        }
    }
    name_items(popover);
    popover.connect_map(name_items);
}

/// A hairline box around something that asks for a decision.
pub fn card() -> gtk::Box {
    let card = vbox(12);
    card.add_css_class("card");
    card
}

/// The top of a card: what it is about, and who asks.
pub fn card_title(title: &str, detail: &str) -> gtk::Box {
    let top = vbox(2);
    let title = text(title, &["card-title"]);
    top.append(&title);
    if !detail.is_empty() {
        top.append(&text(detail, &["card-detail"]));
    }
    top
}

/// The patch that machine text sits in: code, JSON, a terminal's last lines.
/// It scrolls sideways rather than wrap what a machine laid out.
pub fn well(content: &str) -> gtk::ScrolledWindow {
    let label = label(content, &["mono"]);
    label.set_selectable(true);
    label.set_focusable(false);
    label.set_valign(gtk::Align::Start);
    let scroller = gtk::ScrolledWindow::new();
    scroller.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Never);
    scroller.set_child(Some(&label));
    scroller.add_css_class("well");
    scroller.set_propagate_natural_height(true);
    scroller
}

/// A well whose text wraps, for prose a machine wrote.
pub fn wrapping_well(content: &str) -> gtk::Label {
    let label = text(content, &["mono", "well"]);
    label.set_valign(gtk::Align::Start);
    label
}

/// Where there is nothing to show: one short line, optionally one button.
pub fn empty_note(text_of: &str, action: Option<gtk::Button>) -> gtk::Box {
    let note = vbox(12);
    note.set_valign(gtk::Align::Center);
    note.set_halign(gtk::Align::Center);
    note.set_vexpand(true);
    note.set_hexpand(true);
    let line = text(text_of, &["body"]);
    line.add_css_class("detail");
    line.set_justify(gtk::Justification::Center);
    line.set_xalign(0.5);
    line.set_max_width_chars(60);
    note.append(&line);
    if let Some(action) = action {
        action.set_halign(gtk::Align::Center);
        note.append(&action);
    }
    note
}

/// One direct sentence about what failed, under the thing that failed.
pub fn error_line(message: &str) -> gtk::Label {
    text(message, &["error"])
}

/// Something is being fetched: a spinner leading the line it belongs to.
pub fn loading_line(what: &str) -> gtk::Box {
    let line = hbox(8);
    line.append(&spinner());
    line.append(&label(what, &["detail"]));
    line
}

/// Something Miniphant notes between two turns of a conversation: one small
/// centred line, drawn as lightly as text gets.
pub fn quiet_line(what: &str) -> gtk::Label {
    let line = text(what, &["quiet"]);
    line.set_xalign(0.5);
    line.set_justify(gtk::Justification::Center);
    line.set_halign(gtk::Align::Center);
    line
}

/// The strip at the top of a pane: a name in semibold, a secondary line
/// beside it, the pane's buttons, and the window's own at the end. It also
/// moves the window.
pub fn pane_header(name: &str, detail: &str, trailing: &[gtk::Widget]) -> gtk::WindowHandle {
    let strip = hbox(8);
    strip.add_css_class("strip");
    strip.set_margin_start(20);
    strip.set_margin_end(12);
    let name_label = label(name, &["pane-name"]);
    name_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    name_label.set_accessible_role(gtk::AccessibleRole::Heading);
    strip.append(&name_label);
    let detail_label = label(detail, &["pane-detail"]);
    detail_label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    detail_label.set_hexpand(true);
    strip.append(&detail_label);
    for widget in trailing {
        strip.append(widget);
    }
    strip.append(&gtk::WindowControls::new(gtk::PackType::End));
    let handle = gtk::WindowHandle::new();
    handle.set_child(Some(&strip));
    handle
}

/// A section of a settings page: a label above a hairline group of rows.
pub fn settings_section(title: &str, rows: &[gtk::Widget]) -> gtk::Box {
    let section = vbox(8);
    let heading = label(title, &["label"]);
    heading.set_margin_start(4);
    section.append(&heading);
    let group = vbox(0);
    group.add_css_class("group");
    for row in rows {
        group.append(row);
    }
    section.append(&group);
    section
}

/// A row of a settings group: a label, optionally a second line, and one
/// control at the right.
pub fn settings_row(title: &str, detail: &str, control: Option<&gtk::Widget>) -> gtk::Widget {
    let row = hbox(12);
    row.add_css_class("settings-row");
    let lines = vbox(2);
    lines.set_valign(gtk::Align::Center);
    lines.set_hexpand(true);
    lines.set_margin_top(8);
    lines.set_margin_bottom(8);
    lines.append(&text(title, &["body"]));
    if !detail.is_empty() {
        lines.append(&text(detail, &["detail"]));
    }
    row.append(&lines);
    if let Some(control) = control {
        control.set_valign(gtk::Align::Center);
        row.append(control);
    }
    row.upcast()
}

/// A control with its label above it and, optionally, a note below.
pub fn field(title: &str, control: &impl IsA<gtk::Widget>, note: Option<&str>) -> gtk::Box {
    let field = vbox(6);
    field.append(&label(title, &["label"]));
    field.append(control);
    if let Some(note) = note {
        field.append(&text(note, &["detail"]));
    }
    field
}

pub fn entry(placeholder: &str) -> gtk::Entry {
    let entry = gtk::Entry::new();
    entry.set_placeholder_text(Some(placeholder));
    entry
}

/// Return in a sheet's field presses its primary button, while that can be
/// pressed; for a text field or a password field.
pub fn submits(button: &gtk::Button, fields: &[&gtk::Widget]) {
    for field in fields {
        let button = button.downgrade();
        field.connect_local("activate", false, move |_| {
            if let Some(button) = button.upgrade()
                && button.is_sensitive()
            {
                button.emit_clicked();
            }
            None
        });
    }
}

/// A text field of several lines, in a hairline box.
pub fn text_area(initial: &str, height: i32) -> (gtk::ScrolledWindow, gtk::TextView) {
    let view = gtk::TextView::new();
    view.buffer().set_text(initial);
    view.set_wrap_mode(gtk::WrapMode::WordChar);
    view.set_left_margin(8);
    view.set_right_margin(8);
    view.set_top_margin(6);
    view.set_bottom_margin(6);
    let scroller = gtk::ScrolledWindow::new();
    scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scroller.set_min_content_height(height);
    scroller.set_child(Some(&view));
    scroller.add_css_class("field");
    (scroller, view)
}

pub fn text_of(view: &gtk::TextView) -> String {
    let buffer = view.buffer();
    buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), false)
        .to_string()
}

/// A choice among a few options; returns the control and its index.
pub fn select(options: &[String], chosen: usize) -> gtk::DropDown {
    let strings: Vec<&str> = options.iter().map(String::as_str).collect();
    let dropdown = gtk::DropDown::from_strings(&strings);
    dropdown.set_selected(chosen as u32);
    dropdown.set_valign(gtk::Align::Center);
    dropdown
}

/// A dialog over the window: a title, what it is for, its content, and the
/// buttons at the bottom right. Esc cancels.
pub struct Sheet {
    pub dialog: adw::Dialog,
    pub content: gtk::Box,
    pub actions: gtk::Box,
    pub failure: gtk::Label,
}

impl Sheet {
    pub fn new(title: &str, message: &str, width: i32) -> Self {
        let dialog = adw::Dialog::new();
        dialog.set_title(title);
        dialog.set_content_width(width);
        let body = vbox(16);
        body.add_css_class("sheet");
        let heading = label(title, &["sheet-title"]);
        heading.set_accessible_role(gtk::AccessibleRole::Heading);
        body.append(&heading);
        if !message.is_empty() {
            body.append(&text(message, &["body", "detail"]));
        }
        let content = vbox(14);
        let scroller = gtk::ScrolledWindow::new();
        scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        scroller.set_propagate_natural_height(true);
        scroller.set_max_content_height(560);
        scroller.set_child(Some(&content));
        body.append(&scroller);
        let failure = error_line("");
        failure.set_visible(false);
        body.append(&failure);
        let actions = hbox(8);
        actions.set_halign(gtk::Align::End);
        body.append(&actions);
        dialog.set_child(Some(&body));
        Self {
            dialog,
            content,
            actions,
            failure,
        }
    }

    pub fn fail(&self, message: &str) {
        self.failure.set_text(message);
        self.failure.set_visible(!message.is_empty());
    }

    /// A Cancel button that closes the sheet.
    pub fn cancel(&self, text_of: &str) -> gtk::Button {
        let cancel = pill(text_of, Pill::Normal);
        let dialog = self.dialog.clone();
        cancel.connect_clicked(move |_| {
            dialog.close();
        });
        self.actions.append(&cancel);
        cancel
    }

    /// A Back control above the title, for a sheet that is a page of its
    /// own: it closes the sheet, as Esc does.
    pub fn back(&self) {
        let content = adw::ButtonContent::builder()
            .icon_name("go-previous-symbolic")
            .label("Back")
            .build();
        let back = gtk::Button::builder()
            .child(&content)
            .halign(gtk::Align::Start)
            .css_classes(["flat"])
            .tooltip_text("Back (Esc)")
            .build();
        let dialog = self.dialog.clone();
        back.connect_clicked(move |_| {
            dialog.close();
        });
        if let Some(body) = self.dialog.child().and_downcast::<gtk::Box>() {
            body.prepend(&back);
        }
    }

    pub fn present(&self, parent: &impl IsA<gtk::Widget>) {
        self.dialog.present(Some(parent));
    }
}

/// What the composer does with a message.
type OnSend = Rc<dyn Fn(String)>;

/// The pill at the bottom of a conversation: a field that grows with what
/// is typed, and the round button that sends, or stops a running turn.
pub struct Composer {
    pub root: gtk::Box,
    pub view: gtk::TextView,
    pub button: gtk::Button,
    /// `+`: what it offers is filled in by the chat; hidden while empty.
    pub more: Select,
    /// At the left of the control row after `+`: a permission switch.
    pub leading: gtk::Box,
    /// At the right of the control row before the button: model, effort.
    pub trailing: gtk::Box,
    placeholder: gtk::Label,
    /// Whether the button stops instead of sending while nothing is typed.
    can_stop: Cell<bool>,
    enabled: Cell<bool>,
    /// Whether the button sends while nothing is typed.
    sends_empty: Cell<bool>,
    on_send: RefCell<Option<OnSend>>,
    on_stop: RefCell<Option<Rc<dyn Fn()>>>,
}

impl Composer {
    pub fn new(placeholder: &str) -> Rc<Self> {
        // One raised card of two rows: the field, then the controls.
        let root = vbox(0);
        root.add_css_class("composer");
        let view = gtk::TextView::new();
        view.set_wrap_mode(gtk::WrapMode::WordChar);
        view.set_accepts_tab(false);
        view.set_valign(gtk::Align::Center);
        name(&view, placeholder);
        let scroller = gtk::ScrolledWindow::new();
        // No scrollbar: one would give the field its own minimum height.
        scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::External);
        scroller.set_propagate_natural_height(true);
        // Ten lines of 14 / 24 text, then it scrolls.
        scroller.set_max_content_height(240);
        scroller.set_hexpand(true);
        scroller.set_valign(gtk::Align::Center);
        scroller.set_child(Some(&view));
        let placeholder_label = label(placeholder, &["placeholder", "chat"]);
        placeholder_label.set_can_target(false);
        placeholder_label.set_valign(gtk::Align::Center);
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&scroller));
        overlay.add_overlay(&placeholder_label);
        overlay.set_hexpand(true);
        overlay.add_css_class("composer-field");
        placeholder_label.set_valign(gtk::Align::Start);
        root.append(&overlay);
        let controls = hbox(4);
        controls.add_css_class("composer-controls");
        let more = Select::icon("mph-plus-symbolic", "More");
        more.button.set_visible(false);
        controls.append(&more.button);
        let leading = hbox(4);
        controls.append(&leading);
        let trailing = hbox(4);
        trailing.set_hexpand(true);
        trailing.set_halign(gtk::Align::End);
        controls.append(&trailing);
        let button = gtk::Button::from_icon_name("mph-send-symbolic");
        button.add_css_class("send");
        button.set_valign(gtk::Align::Center);
        controls.append(&button);
        root.append(&controls);
        let composer = Rc::new(Self {
            root,
            view,
            button,
            more,
            leading,
            trailing,
            placeholder: placeholder_label,
            can_stop: Cell::new(false),
            enabled: Cell::new(true),
            sends_empty: Cell::new(false),
            on_send: RefCell::new(None),
            on_stop: RefCell::new(None),
        });
        let weak = Rc::downgrade(&composer);
        composer.view.buffer().connect_changed(move |_| {
            if let Some(composer) = weak.upgrade() {
                composer.sync();
            }
        });
        let weak = Rc::downgrade(&composer);
        composer.button.connect_clicked(move |_| {
            if let Some(composer) = weak.upgrade() {
                composer.press();
            }
        });
        // Return sends; Shift+Return starts a new line.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(&composer);
        keys.connect_key_pressed(move |_, key, _, state| {
            let Some(composer) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let enter = matches!(key, gtk::gdk::Key::Return | gtk::gdk::Key::KP_Enter);
            if enter && !state.contains(gtk::gdk::ModifierType::SHIFT_MASK) {
                composer.send();
                return glib::Propagation::Stop;
            }
            if key == gtk::gdk::Key::Escape && composer.can_stop.get() {
                composer.stop();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        composer.view.add_controller(keys);
        composer.sync();
        composer
    }

    pub fn on_send(&self, action: impl Fn(String) + 'static) {
        *self.on_send.borrow_mut() = Some(Rc::new(action));
    }

    pub fn on_stop(&self, action: impl Fn() + 'static) {
        *self.on_stop.borrow_mut() = Some(Rc::new(action));
    }

    pub fn draft(&self) -> String {
        text_of(&self.view)
    }

    pub fn set_draft(&self, draft: &str) {
        self.view.buffer().set_text(draft);
    }

    pub fn set_placeholder(&self, placeholder: &str) {
        self.placeholder.set_text(placeholder);
    }

    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.set(enabled);
        self.view.set_editable(enabled);
        self.view.set_cursor_visible(enabled);
        self.sync();
    }

    pub fn set_sends_empty(&self, sends_empty: bool) {
        if self.sends_empty.replace(sends_empty) != sends_empty {
            self.sync();
        }
    }

    /// Keeps the field this many lines of 14 / 24 text tall while it holds less.
    pub fn set_min_lines(&self, lines: i32) {
        self.view.set_size_request(-1, 24 * lines);
    }

    pub fn set_can_stop(&self, can_stop: bool) {
        if self.can_stop.replace(can_stop) != can_stop {
            self.sync();
        }
    }

    pub fn focus(&self) {
        self.view.grab_focus();
    }

    fn sync(&self) {
        let typed = !self.draft().trim().is_empty();
        self.placeholder.set_visible(self.draft().is_empty());
        let stop = self.can_stop.get() && !typed;
        self.button.set_icon_name(if stop {
            "mph-stop-symbolic"
        } else {
            "mph-send-symbolic"
        });
        let says = if stop { "Stop" } else { "Send" };
        self.button.set_tooltip_text(Some(says));
        name(&self.button, says);
        self.button
            .set_sensitive(self.enabled.get() && (typed || stop || self.sends_empty.get()));
    }

    fn press(&self) {
        if self.can_stop.get() && self.draft().trim().is_empty() {
            self.stop();
        } else {
            self.send();
        }
    }

    fn send(&self) {
        let text = self.draft().trim().to_owned();
        if (text.is_empty() && !self.sends_empty.get()) || !self.enabled.get() {
            return;
        }
        let action = self.on_send.borrow().clone();
        if let Some(action) = action {
            self.set_draft("");
            action(text);
        }
    }

    fn stop(&self) {
        let action = self.on_stop.borrow().clone();
        if let Some(action) = action {
            action();
        }
    }
}

/// The field a search of what a pane shows is typed into: a pill with the
/// words, how much was found, and the two ways through it. Return and the
/// upward button go to the match before, Shift+Return and the downward one
/// come back, and Esc ends the search.
pub struct SearchField {
    pub root: gtk::Box,
    pub entry: gtk::Entry,
    count: gtk::Label,
}

impl SearchField {
    pub fn new(
        on_change: impl Fn(String) + 'static,
        on_step: impl Fn(i32) + 'static,
        on_close: impl Fn() + 'static,
    ) -> Self {
        let root = hbox(2);
        root.add_css_class("search");
        root.set_halign(gtk::Align::End);
        root.set_valign(gtk::Align::Start);
        root.set_margin_top(12);
        root.set_margin_end(12);
        let entry = entry("Search");
        entry.set_width_chars(20);
        name(&entry, "Search");
        let count = label("", &["detail"]);
        count.set_margin_end(4);
        let previous = icon_button("mph-up-symbolic", "Previous match");
        let next = icon_button("mph-down-symbolic", "Next match");
        let close = icon_button("mph-close-symbolic", "End the search");
        root.append(&entry);
        root.append(&count);
        root.append(&previous);
        root.append(&next);
        root.append(&close);
        let on_step = Rc::new(on_step);
        let on_close = Rc::new(on_close);
        entry.connect_changed(move |entry| on_change(entry.text().to_string()));
        let step = on_step.clone();
        previous.connect_clicked(move |_| step(1));
        let step = on_step.clone();
        next.connect_clicked(move |_| step(-1));
        let closing = on_close.clone();
        close.connect_clicked(move |_| closing());
        // Before the field's own text: it takes Return for itself.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let step = on_step.clone();
        let closing = on_close.clone();
        keys.connect_key_pressed(move |_, key, _, state| match key {
            gtk::gdk::Key::Return | gtk::gdk::Key::KP_Enter => {
                step(if state.contains(gtk::gdk::ModifierType::SHIFT_MASK) {
                    -1
                } else {
                    1
                });
                glib::Propagation::Stop
            }
            gtk::gdk::Key::Escape => {
                closing();
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        });
        entry.add_controller(keys);
        Self { root, entry, count }
    }

    /// Shows how many places were found, and which one the search is at,
    /// counted from the newest.
    pub fn show_count(&self, total: usize, current: Option<usize>) {
        let text = match (total, current) {
            (0, _) if self.entry.text().is_empty() => String::new(),
            (0, _) => "None".to_owned(),
            (total, Some(at)) => format!("{} of {total}", at + 1),
            (total, None) => total.to_string(),
        };
        self.count.set_text(&text);
    }
}

/// Every place `needle` stands in `haystack`, ignoring case, as byte ranges.
pub fn find_all(haystack: &str, needle: &str) -> Vec<(usize, usize)> {
    if needle.is_empty() {
        return Vec::new();
    }
    let hay = haystack.to_lowercase();
    let needle = needle.to_lowercase();
    // Lowercasing can change byte lengths; only then is the text searched
    // as it is.
    if hay.len() != haystack.len() {
        return haystack
            .match_indices(&needle)
            .map(|(at, m)| (at, at + m.len()))
            .collect();
    }
    hay.match_indices(&needle)
        .map(|(at, m)| (at, at + m.len()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn column_follows_the_centre_between_its_bounds() {
        assert_eq!(column_width(900), 680);
        assert_eq!(column_width(1200), 768);
        assert_eq!(column_width(2000), 880);
        assert_eq!(column_width(600), 552);
        assert_eq!(column_width(20), 0);
    }

    #[test]
    fn search_ignores_case() {
        assert_eq!(
            find_all("Mail mail MAIL", "mail"),
            [(0, 4), (5, 9), (10, 14)]
        );
        assert_eq!(find_all("abc", ""), []);
    }

    /// Needs a display, as in linux/test/session.sh. The only test that
    /// starts GTK, which then belongs to its thread.
    #[test]
    fn a_named_button_is_named_by_its_label_not_its_text() {
        gtk::init().unwrap();
        let open = small_pill("Open", Pill::Normal);
        assert!(gtk::test_accessible_has_relation(
            &open,
            gtk::AccessibleRelation::LabelledBy
        ));
        name(&open, "Sign in to a site for this bot");
        assert!(!gtk::test_accessible_has_relation(
            &open,
            gtk::AccessibleRelation::LabelledBy
        ));
        assert!(gtk::test_accessible_has_property(
            &open,
            gtk::AccessibleProperty::Label
        ));
    }
}
