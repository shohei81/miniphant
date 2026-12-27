//! The line under the windows: the mode on a ground of its colour, whose the
//! focused window is with its branch and its changes; at the right the keys
//! typed so far, who waits and the place in the text. A prompt's native
//! field takes the place of what the window is.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::pango;
use gtk::prelude::*;
use mphant_desk::{Mode, Prompt, StatusLine, View};

use super::icon::Icon;
use super::picker::watch_composing;
use super::{Callback, Counts, label, set_class, set_or_hide};
use crate::l10n::tr;
use crate::widgets;

pub struct StatusBar {
    pub root: gtk::Widget,
    mode: gtk::Label,
    middle: gtk::Stack,
    icon: Icon,
    name: gtk::Label,
    /// Which file or view of the session's is on show.
    detail: gtk::Box,
    detail_icon: Icon,
    detail_text: gtk::Label,
    branch: gtk::Box,
    branch_name: gtk::Label,
    counts: Counts,
    message_icon: Icon,
    message: gtk::Label,
    prompt: gtk::Label,
    field: gtk::Text,
    pending: gtk::Box,
    typed: RefCell<String>,
    ruler: gtk::Label,
    waiting: gtk::Button,
    count: gtk::Label,
    prompted: RefCell<Option<Prompt>>,
    composing: Rc<Cell<bool>>,
    /// The app itself changes the field.
    filling: Cell<bool>,
    on_typed: Callback<dyn Fn(&str)>,
    on_waiting: Callback<dyn Fn()>,
}

/// The icon of what a window shows of a session, when that is not the
/// session itself.
fn shows(view: &View) -> Option<&'static str> {
    match view {
        View::Empty | View::Session { .. } => None,
        View::Files { .. } => Some("folder"),
        View::File { path, .. } => Some(mphant_desk::icon::file(path)),
        View::Diff { .. } => Some("file-diff"),
        View::Execution { .. } => Some("activity"),
        View::Help => Some("keyboard"),
        View::Diagnosis { .. } => Some("info"),
        View::Overview => Some("list-tree"),
        View::Subagents { .. } | View::Subagent { .. } => Some("bot"),
    }
}

/// The classes of the modes' grounds.
const GROUNDS: [&str; 4] = ["normal", "insert", "visual", "program"];

fn ground(mode: Mode) -> &'static str {
    match mode {
        Mode::Normal | Mode::Prompt | Mode::Pick => "normal",
        Mode::Insert => "insert",
        Mode::Visual | Mode::VisualLine => "visual",
        Mode::Program => "program",
    }
}

impl StatusBar {
    pub fn new() -> Rc<Self> {
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 14);
        root.add_css_class("desk-status");
        let mode = label(&["desk-status-mode"], pango::EllipsizeMode::None);
        mode.set_xalign(0.5);
        root.append(&mode);

        let middle = gtk::Stack::new();
        middle.set_hexpand(true);
        middle.set_hhomogeneous(false);
        let about = gtk::Box::new(gtk::Orientation::Horizontal, 14);
        let session = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let icon = Icon::new("agent-shell", 14);
        session.append(&icon);
        let name = label(&["desk-status-name"], pango::EllipsizeMode::End);
        session.append(&name);
        about.append(&session);
        let detail = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let detail_icon = Icon::new("file", 14);
        detail.append(&detail_icon);
        let detail_text = label(&[], pango::EllipsizeMode::Middle);
        detail.append(&detail_text);
        about.append(&detail);
        let (branch, branch_name) = super::branch();
        about.append(&branch);
        let counts = Counts::new();
        about.append(&counts.root);
        middle.add_named(&about, Some("about"));
        let saying = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let message_icon = Icon::new("info", 14);
        saying.append(&message_icon);
        let message = label(&["desk-status-message"], pango::EllipsizeMode::End);
        saying.append(&message);
        middle.add_named(&saying, Some("message"));
        let typing = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let prompt = label(&["desk-status-prompt"], pango::EllipsizeMode::None);
        typing.append(&prompt);
        let field = gtk::Text::new();
        field.set_hexpand(true);
        typing.append(&field);
        middle.add_named(&typing, Some("prompt"));
        root.append(&middle);

        let pending = super::keys("");
        pending.add_css_class("bare");
        root.append(&pending);
        let count = label(&["desk-status-count"], pango::EllipsizeMode::None);
        let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        dot.add_css_class("dot");
        dot.set_valign(gtk::Align::Center);
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        content.append(&dot);
        content.append(&count);
        let waiting = gtk::Button::new();
        waiting.set_child(Some(&content));
        waiting.add_css_class("desk-status-waiting");
        waiting.set_focusable(false);
        waiting.set_valign(gtk::Align::Center);
        waiting.set_visible(false);
        root.append(&waiting);
        let ruler = label(&["desk-status-ruler"], pango::EllipsizeMode::None);
        ruler.set_xalign(1.0);
        root.append(&ruler);

        let bar = Rc::new(Self {
            root: root.upcast(),
            mode,
            middle,
            icon,
            name,
            detail,
            detail_icon,
            detail_text,
            branch,
            branch_name,
            counts,
            message_icon,
            message,
            prompt,
            field,
            pending,
            typed: RefCell::default(),
            ruler,
            waiting,
            count,
            prompted: RefCell::new(None),
            composing: Rc::default(),
            filling: Cell::new(false),
            on_typed: RefCell::new(None),
            on_waiting: RefCell::new(None),
        });
        let weak = Rc::downgrade(&bar);
        bar.field.connect_changed(move |field| {
            if let Some(bar) = weak.upgrade()
                && !bar.filling.get()
                && let Some(typed) = &*bar.on_typed.borrow()
            {
                typed(&field.text());
            }
        });
        watch_composing(&bar.field, &bar.composing, || ());
        let weak = Rc::downgrade(&bar);
        bar.waiting.connect_clicked(move |_| {
            if let Some(bar) = weak.upgrade()
                && let Some(go) = &*bar.on_waiting.borrow()
            {
                go();
            }
        });
        bar
    }

    /// The field a prompt is typed in.
    pub fn field(&self) -> &gtk::Text {
        &self.field
    }

    /// An input method composes in the field: its keys are its own.
    pub fn composing(&self) -> bool {
        self.composing.get()
    }

    /// The prompt's text changed by typing.
    pub fn on_typed(&self, action: impl Fn(&str) + 'static) {
        *self.on_typed.borrow_mut() = Some(Box::new(action));
    }

    /// The number of sessions that wait was clicked.
    pub fn on_waiting(&self, action: impl Fn() + 'static) {
        *self.on_waiting.borrow_mut() = Some(Box::new(action));
    }

    /// `view` is what the focused window shows.
    fn show_mode(&self, name: &str, mode: Mode) {
        self.mode.set_text(name);
        let now = ground(mode);
        for ground in GROUNDS {
            set_class(&self.mode, ground, ground == now);
        }
    }

    /// Every key goes to a program that the desk does not know of.
    pub fn gives_keys_away(&self) {
        self.show_mode("PROGRAM", Mode::Program);
    }

    pub fn show(&self, status: &StatusLine, view: &View, mode: Mode, prompt: Option<&Prompt>) {
        self.show_mode(&status.mode, mode);
        self.icon.set_or_hide(status.icon.as_deref());
        self.name.set_text(&status.name);
        // The branch of the session itself, or what of it is on show.
        let shows = shows(view).filter(|_| !status.detail.is_empty());
        self.detail_icon.set_or_hide(shows);
        self.detail_text.set_text(&status.detail);
        self.detail.set_visible(shows.is_some());
        self.branch_name
            .set_text(status.branch.as_deref().unwrap_or(""));
        self.branch
            .set_visible(shows.is_none() && status.branch.is_some());
        if shows.is_none() {
            self.counts.show(status.added, status.removed);
        } else {
            self.counts.show(None, None);
        }
        if let Some(message) = &status.message {
            if self.message.text() != message.text {
                self.message.set_text(&message.text);
                // Nobody looks here when something is said.
                widgets::announce(&self.message, &message.text);
            }
            set_class(&self.message, "error", message.error);
            set_class(&self.message_icon, "error", message.error);
            self.message_icon.set(if message.error {
                "circle-alert"
            } else {
                "info"
            });
        }
        if self.prompted.borrow().as_ref() != prompt {
            if let Some(prompt) = prompt {
                self.prompt.set_text(&prompt.label);
                self.field
                    .update_property(&[gtk::accessible::Property::Label(&prompt.label)]);
            }
            // From here on the field has the text.
            self.filling.set(true);
            self.field
                .set_text(prompt.map_or("", |prompt| prompt.text.as_str()));
            self.field.set_position(-1);
            self.filling.set(false);
            self.prompted.replace(prompt.cloned());
        }
        self.middle.set_visible_child_name(if prompt.is_some() {
            "prompt"
        } else if status.message.is_some() {
            "message"
        } else {
            "about"
        });
        if *self.typed.borrow() != status.pending {
            super::set_keys(&self.pending, &status.pending);
            self.typed.replace(status.pending.clone());
        }
        self.pending.set_visible(!status.pending.is_empty());
        set_or_hide(&self.ruler, &status.ruler);
        if self.count.text() != status.waiting.to_string() {
            self.count.set_text(&status.waiting.to_string());
            let waiting = status.waiting;
            let says = tr(
                format!("{waiting} waiting for you"),
                format!("{waiting}件があなたを待っています"),
            );
            self.waiting.set_tooltip_text(Some(&says));
            self.waiting
                .update_property(&[gtk::accessible::Property::Label(&says)]);
        }
        self.waiting.set_visible(status.waiting > 0);
    }
}
