//! The app's pieces, shared by every screen. Their look is in style.css;
//! here they are put together.

use adw::prelude::*;

use crate::desk::icon::{self, Icon};
use crate::desk::set_class;

pub fn label(text: &str, classes: &[&str]) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_xalign(0.0);
    for class in classes {
        label.add_css_class(class);
    }
    label
}

/// Goes on below at any width, within a word that has no room, too.
pub fn wrap(label: &gtk::Label) {
    label.set_wrap(true);
    label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    label.set_attributes(Some(&unhyphenated()));
}

/// Nothing is put where a word breaks: in a command or a path it would read as
/// a part of it.
pub fn unhyphenated() -> gtk::pango::AttrList {
    let attributes = gtk::pango::AttrList::new();
    attributes.insert(gtk::pango::AttrInt::new_insert_hyphens(false));
    attributes
}

/// Text that wraps, can be selected and copied.
pub fn text(text: &str, classes: &[&str]) -> gtk::Label {
    let label = label(text, classes);
    wrap(&label);
    label.set_selectable(true);
    label.set_focusable(false);
    label
}

pub fn hbox(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Horizontal, spacing)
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

/// Whether the user has selected some of the text in a widget.
pub fn has_selection(widget: &gtk::Widget) -> bool {
    let label = widget.downcast_ref::<gtk::Label>();
    if label.is_some_and(|label| label.selection_bounds().is_some()) {
        return true;
    }
    let mut child = widget.first_child();
    while let Some(widget) = child {
        if has_selection(&widget) {
            return true;
        }
        child = widget.next_sibling();
    }
    false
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Pill {
    /// The usual button, on a fill.
    Normal,
    /// The one thing a view is for, in ink. At most one per view.
    Primary,
    /// Confirms something destructive.
    Danger,
}

pub fn pill(text: &str, kind: Pill) -> gtk::Button {
    let button = gtk::Button::with_label(text);
    button.add_css_class("pill");
    match kind {
        Pill::Normal => {}
        Pill::Primary => button.add_css_class("primary"),
        Pill::Danger => button.add_css_class("danger"),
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

/// Draws the cursor on a widget, or takes it away, and has a screen reader know
/// `named` for the one that is chosen.
pub fn choose(look: &impl IsA<gtk::Widget>, named: &impl IsA<gtk::Accessible>, chosen: bool) {
    if look.has_css_class("cursor") != chosen {
        set_class(look, "cursor", chosen);
        named.update_state(&[gtk::accessible::State::Selected(Some(chosen))]);
    }
}

/// Has a screen reader say `text`, which belongs to a widget. The window says
/// it: of a widget nobody has asked the bus for yet, GTK sends nothing. Without
/// an accessibility bus it gives a widget its context for tests, which cannot
/// announce: up to GTK 4.22 it calls a null pointer there, and nobody listens
/// anyway.
pub fn announce(widget: &impl IsA<gtk::Widget>, text: &str) {
    use gtk::glib::translate::{ToGlibPtr, from_glib_full};

    let Some(window) = widget.root() else { return };
    let window = window.upcast_ref::<gtk::Widget>();
    // SAFETY: the window lives through the call, which hands over a
    // reference, or null with GTK_A11Y=none; `at_context` does not allow null.
    let context: Option<gtk::ATContext> = unsafe {
        from_glib_full(gtk::ffi::gtk_accessible_get_at_context(
            window.upcast_ref::<gtk::Accessible>().to_glib_none().0,
        ))
    };
    if context.is_some_and(|context| context.type_().name() != "GtkTestATContext") {
        window.announce(text, gtk::AccessibleAnnouncementPriority::Medium);
    }
}

pub fn small_pill(text: &str, kind: Pill) -> gtk::Button {
    let button = pill(text, kind);
    button.add_css_class("small");
    button
}

/// A button that is only an icon; `tooltip` says what it does.
pub fn icon_button(name: &str, tooltip: &str) -> gtk::Button {
    let button = icon::button(name, icon::LARGE, tooltip);
    button.add_css_class("icon");
    button
}

/// A line of a menu: its icon, what it does, whether it ends something, and
/// the window's action it runs on a target.
pub struct MenuItem {
    icon: &'static str,
    text: String,
    danger: bool,
    action: &'static str,
    target: String,
}

impl MenuItem {
    pub fn new(
        icon: &'static str,
        text: impl Into<String>,
        action: &'static str,
        target: impl Into<String>,
    ) -> Self {
        Self {
            icon,
            text: text.into(),
            danger: false,
            action,
            target: target.into(),
        }
    }

    pub fn danger(self) -> Self {
        Self {
            danger: true,
            ..self
        }
    }
}

/// The arrow keys move in it, Esc closes it.
fn menu(items: Vec<MenuItem>) -> gtk::Popover {
    let popover = gtk::Popover::new();
    popover.add_css_class("menu");
    popover.set_has_arrow(false);
    let list = vbox(0);
    list.set_accessible_role(gtk::AccessibleRole::Menu);
    for item in items {
        let content = hbox(10);
        content.append(&Icon::new(item.icon, icon::SMALL));
        content.append(&label(&item.text, &[]));
        let button = gtk::Button::builder()
            .accessible_role(gtk::AccessibleRole::MenuItem)
            .child(&content)
            .build();
        button.add_css_class("row");
        if item.danger {
            button.add_css_class("danger");
        }
        name(&button, &item.text);
        let (closing, target) = (popover.downgrade(), item.target.to_variant());
        let action = item.action;
        button.connect_clicked(move |button| {
            if let Some(popover) = closing.upgrade() {
                popover.popdown();
            }
            // Only fails for an action there is none of.
            let _ = button.activate_action(action, Some(&target));
        });
        list.append(&button);
    }
    popover.set_child(Some(&list));
    popover.connect_closed(give_keyboard_back);
    popover
}

/// Opens a menu under a button.
pub fn open_menu(from: &gtk::Button, items: Vec<MenuItem>) {
    let popover = menu(items);
    popover.set_parent(from);
    popover.set_halign(gtk::Align::End);
    popover.connect_closed(|popover| {
        // What was chosen is still to be done.
        let popover = popover.clone();
        gtk::glib::idle_add_local_once(move || popover.unparent());
    });
    popover.popup();
}

/// Something that opened over the window, and had the keyboard, has closed:
/// the next key is for what had it before.
pub fn give_keyboard_back(from: &impl IsA<gtk::Widget>) {
    // Only fails in a window that is not the app's.
    let _ = from.activate_action("win.focus", None);
}

/// Shows a menu on a right click on a widget.
pub fn context_menu(widget: &impl IsA<gtk::Widget>, items: Vec<MenuItem>) {
    let popover = menu(items);
    popover.set_parent(widget);
    // A popover is not let go of with the widget it hangs from.
    let held = popover.clone();
    widget.connect_destroy(move |_| held.unparent());
    let click = gtk::GestureClick::new();
    click.set_button(gtk::gdk::BUTTON_SECONDARY);
    click.connect_pressed(move |gesture, _, x, y| {
        popover.set_pointing_to(Some(&gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        popover.popup();
        gesture.set_state(gtk::EventSequenceState::Claimed);
    });
    widget.add_controller(click);
}

/// One direct sentence about what failed, under the thing that failed.
pub fn error_line(message: &str) -> gtk::Label {
    text(message, &["error"])
}

/// Opens an address that came with a text, in the browser or the mail program.
/// Whoever wrote the text chose it, so nothing else on this computer is
/// started with it, nor is a machine added.
pub fn open_link(link: &str, parent: Option<&gtk::Window>) {
    if is_for_everyone(link) {
        gtk::UriLauncher::new(link).launch(parent, gtk::gio::Cancellable::NONE, |_| {});
    }
}

/// Whether a link has one of the few schemes that only show something.
fn is_for_everyone(link: &str) -> bool {
    let scheme = link.split_once(':').map(|(scheme, _)| scheme);
    let shows = |scheme: &str| {
        let known = ["http", "https", "mailto"];
        known.iter().any(|known| scheme.eq_ignore_ascii_case(known))
    };
    scheme.is_some_and(shows) && !link.contains(char::is_control)
}

/// Something is being fetched: a spinner leading the line it belongs to.
pub fn loading_line(what: &str) -> gtk::Box {
    let line = hbox(8);
    line.append(&Icon::spinner());
    line.append(&label(what, &["detail"]));
    line
}

/// A row of a settings group: an icon, a label, optionally a second line, and
/// one control at the right.
pub fn settings_row(
    icon: &str,
    title: &str,
    detail: &str,
    control: Option<&gtk::Widget>,
) -> gtk::Widget {
    let row = hbox(12);
    row.add_css_class("settings-inner");
    row.append(&Icon::new(icon, icon::LARGE));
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
    row.set_hexpand(true);
    let around = hbox(0);
    around.add_css_class("settings-row");
    around.append(&row);
    around.upcast()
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

/// A field without a frame. By itself GTK takes it for a part of an entry, and
/// no screen reader hears of it.
pub fn bare_field() -> gtk::Text {
    gtk::glib::Object::builder()
        .property("accessible-role", gtk::AccessibleRole::TextBox)
        .property("hexpand", true)
        .build()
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

/// A choice between a few things, side by side, the first one chosen.
pub fn segments(says: &str, options: &[&str]) -> (gtk::Box, Vec<gtk::ToggleButton>) {
    let root = hbox(2);
    root.add_css_class("segments");
    root.set_homogeneous(true);
    root.set_halign(gtk::Align::Start);
    root.set_accessible_role(gtk::AccessibleRole::RadioGroup);
    name(&root, says);
    let mut buttons: Vec<gtk::ToggleButton> = Vec::new();
    for option in options {
        let button = gtk::ToggleButton::with_label(option);
        button.set_group(buttons.first());
        button.set_active(buttons.is_empty());
        root.append(&button);
        buttons.push(button);
    }
    (root, buttons)
}

/// A dialog over the window: a title, what it is for, its content, and the
/// buttons at the bottom right. Esc cancels.
pub struct Sheet {
    pub dialog: adw::Dialog,
    pub content: gtk::Box,
    pub actions: gtk::Box,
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
        let actions = hbox(8);
        actions.set_halign(gtk::Align::End);
        body.append(&actions);
        dialog.set_child(Some(&body));
        Self {
            dialog,
            content,
            actions,
        }
    }

    /// A Cancel button that closes the sheet.
    pub fn cancel(&self, text_of: &str) -> gtk::Button {
        let cancel = pill(text_of, Pill::Normal);
        let dialog = self.dialog.downgrade();
        cancel.connect_clicked(move |_| {
            if let Some(dialog) = dialog.upgrade() {
                dialog.close();
            }
        });
        self.actions.append(&cancel);
        cancel
    }

    /// Lets the sheet's height follow what it holds, for one whose content
    /// changes while it is open.
    pub fn grows(&self, width: i32) {
        self.dialog.set_follows_content_size(true);
        // The sheet's own message would otherwise widen it to its own length.
        if let Some(body) = self.dialog.child() {
            body.set_width_request(width);
            let mut child = body.first_child();
            while let Some(widget) = child {
                if let Some(label) = widget.downcast_ref::<gtk::Label>() {
                    label.set_max_width_chars(width / 10);
                }
                child = widget.next_sibling();
            }
        }
    }

    pub fn present(&self, parent: &impl IsA<gtk::Widget>) {
        self.dialog.present(Some(parent));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_opens_only_the_web_and_mail() {
        for link in [
            "https://a.example/x",
            "HTTP://a.example",
            "mailto:ann@a.example",
        ] {
            assert!(is_for_everyone(link), "{link}");
        }
        for link in [
            "mphant://pair/AQ",
            "file:///usr/share/applications/x.desktop",
            "smb://a.example/share",
            "javascript:alert(1)",
            " https://a.example",
            "https",
            "https://a.example/\nfile:///x",
        ] {
            assert!(!is_for_everyone(link), "{link}");
        }
    }

    #[gtk::test]
    fn a_named_button_is_named_by_its_label_not_its_text() {
        let open = small_pill("Open", Pill::Normal);
        assert!(gtk::test_accessible_has_relation(
            &open,
            gtk::AccessibleRelation::LabelledBy
        ));
        name(&open, "Open the settings of studio");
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
