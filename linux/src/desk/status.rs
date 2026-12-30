//! The line under the windows: the mode on a ground of its colour, whose the
//! focused window is with its branch and its changes; at the right the keys
//! typed so far, the keys that count now, the place in the text and who waits.
//! A prompt's native field takes the place of what the window is.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::pango;
use gtk::prelude::*;
use mphant_desk::{Message, Mode, MomentKey, Prompt, StatusLine, View};

use super::icon::Icon;
use super::moment::{Moment, Saying};
use super::picker::watch_composing;
use super::{Callback, Counts, label, set_class, set_or_hide};
use crate::l10n::tr;
use crate::widgets;

pub struct StatusBar {
    pub root: gtk::Widget,
    mode: gtk::Label,
    /// The way out of a program, right beside the mode.
    leave: gtk::Box,
    leaves: RefCell<Option<MomentKey>>,
    middle: gtk::Stack,
    moment: Moment,
    icon: Icon,
    machine: gtk::Label,
    number: gtk::Label,
    name: gtk::Label,
    /// Which file or view of the session's is on show.
    detail: gtk::Box,
    detail_icon: Icon,
    detail_text: gtk::Label,
    branch: gtk::Box,
    branch_name: gtk::Label,
    counts: Counts,
    /// Those two: what changed.
    changes: gtk::Button,
    /// What has no other place for the pointer.
    ends: [gtk::Button; 2],
    message_icon: Icon,
    message: gtk::Box,
    said: RefCell<Option<Message>>,
    prompt: gtk::Label,
    field: gtk::Text,
    pending: gtk::Box,
    typed: RefCell<String>,
    ruler: gtk::Label,
    waiting: gtk::Button,
    count: gtk::Label,
    /// The keys that lead to the next one that waits.
    next: gtk::Box,
    nexts: RefCell<String>,
    prompted: RefCell<Option<Prompt>>,
    composing: Rc<Cell<bool>>,
    /// The app itself changes the field.
    filling: Cell<bool>,
    on_typed: Callback<dyn Fn(&str)>,
    on_waiting: Callback<dyn Fn()>,
    on_menu: Callback<dyn Fn(&gtk::Button)>,
}

/// What the buttons run: the one with the branch, and those at the end.
const CHANGES: &str = "diff.show";
const ENDS: [&str; 2] = ["window.vsplit", MENU];
/// No command: it opens the menu.
const MENU: &str = "";

fn says(command: &str) -> &'static str {
    match command {
        CHANGES => tr("Show the changes", "変更を表示"),
        "window.vsplit" => tr("Split to the right", "右に分割"),
        _ => tr("Menu", "メニュー"),
    }
}

/// The icon of what a window shows of a session, when that is not the
/// session itself.
pub(super) fn shows(view: &View) -> Option<&'static str> {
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
        View::Page { .. } => Some("globe"),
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
        let leave = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        leave.set_visible(false);
        root.append(&leave);

        let middle = gtk::Stack::new();
        middle.set_hhomogeneous(false);
        let session = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let icon = Icon::new("agent-shell", 14);
        session.append(&icon);
        let machine = super::machine();
        session.append(&machine);
        let number = label(&["desk-number"], pango::EllipsizeMode::None);
        session.append(&number);
        let name = label(&["desk-status-name"], pango::EllipsizeMode::End);
        session.append(&name);
        let detail = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let detail_icon = Icon::new("file", 14);
        detail.append(&detail_icon);
        let detail_text = label(&[], pango::EllipsizeMode::Middle);
        detail.append(&detail_text);
        let (branch, branch_name) = super::branch();
        let counts = Counts::new();
        let both = gtk::Box::new(gtk::Orientation::Horizontal, 14);
        both.append(&branch);
        both.append(&counts.root);
        let changes = gtk::Button::builder()
            .child(&both)
            .focusable(false)
            .valign(gtk::Align::Center)
            .css_classes(["desk-status-changes"])
            .build();
        let parts = [
            session.upcast_ref(),
            detail.upcast_ref(),
            changes.upcast_ref(),
        ];
        let about = Saying::new(&parts, 14, 72);
        middle.add_named(&about, Some("about"));
        let saying = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let message_icon = Icon::new("info", 14);
        saying.append(&message_icon);
        let message = gtk::Box::builder()
            .spacing(6)
            .accessible_role(gtk::AccessibleRole::Status)
            .css_classes(["desk-status-message"])
            .build();
        saying.append(&message);
        middle.add_named(&saying, Some("message"));
        let typing = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let prompt = label(&["desk-status-prompt"], pango::EllipsizeMode::None);
        typing.append(&prompt);
        let field = widgets::bare_field();
        typing.append(&field);
        middle.add_named(&typing, Some("prompt"));
        let pending = super::keys("");
        pending.add_css_class("bare");
        // What is typed stands beside the keys that count, which stay where
        // they are.
        let beside = gtk::Box::new(gtk::Orientation::Horizontal, 14);
        middle.set_hexpand(true);
        beside.append(&middle);
        beside.append(&pending);
        let moment = Moment::new(&beside);
        moment.set_hexpand(true);
        root.append(&moment);
        let ruler = label(&["desk-status-ruler"], pango::EllipsizeMode::None);
        ruler.set_xalign(1.0);
        // So that no step of the cursor moves the keys.
        ruler.set_width_chars(11);
        root.append(&ruler);
        let count = label(&["desk-status-count"], pango::EllipsizeMode::None);
        let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        dot.add_css_class("dot");
        dot.set_valign(gtk::Align::Center);
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        content.append(&dot);
        content.append(&count);
        let next = super::keys("");
        content.append(&next);
        let waiting = gtk::Button::new();
        waiting.set_child(Some(&content));
        waiting.add_css_class("desk-status-waiting");
        waiting.set_focusable(false);
        waiting.set_valign(gtk::Align::Center);
        waiting.set_visible(false);
        root.append(&waiting);
        let ends = ["columns-2", "ellipsis"].map(|icon| {
            gtk::Button::builder()
                .child(&Icon::new(icon, 14))
                .focusable(false)
                .valign(gtk::Align::Center)
                .css_classes(["desk-status-end"])
                .build()
        });
        let end = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        end.add_css_class("desk-status-ends");
        for button in &ends {
            end.append(button);
        }
        root.append(&end);

        let bar = Rc::new(Self {
            root: root.upcast(),
            mode,
            leave,
            leaves: RefCell::default(),
            middle,
            moment,
            icon,
            machine,
            number,
            name,
            detail,
            detail_icon,
            detail_text,
            branch,
            branch_name,
            counts,
            changes,
            ends,
            message_icon,
            message,
            said: RefCell::default(),
            prompt,
            field,
            pending,
            typed: RefCell::default(),
            ruler,
            waiting,
            count,
            next,
            nexts: RefCell::default(),
            prompted: RefCell::new(None),
            composing: Rc::default(),
            filling: Cell::new(false),
            on_typed: RefCell::new(None),
            on_waiting: RefCell::new(None),
            on_menu: RefCell::new(None),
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
        // What a message offers is done by a click on it.
        let click = gtk::GestureClick::new();
        let weak = Rc::downgrade(&bar);
        click.connect_released(move |_, _, _, _| {
            let weak = weak.clone();
            // The message goes with it: not while it still hears of the click.
            gtk::glib::idle_add_local_once(move || {
                let Some(bar) = weak.upgrade() else { return };
                let said = bar.said.borrow().as_ref().map(|said| said.command.clone());
                if let Some(command) = said.filter(|command| !command.is_empty()) {
                    bar.moment.run(&command);
                }
            });
        });
        bar.message.add_controller(click);
        for (button, command) in bar.buttons() {
            let weak = Rc::downgrade(&bar);
            button.connect_clicked(move |_| {
                let Some(bar) = weak.upgrade() else { return };
                if command != MENU {
                    bar.moment.run(command);
                } else if let Some(open) = &*bar.on_menu.borrow() {
                    open(&bar.ends[1]);
                }
            });
        }
        bar.show_keys(|_| String::new());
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

    fn buttons(&self) -> impl Iterator<Item = (&gtk::Button, &'static str)> {
        let all = std::iter::once(&self.changes).chain(&self.ends);
        all.zip(std::iter::once(CHANGES).chain(ENDS))
    }

    /// The keys of the commands that have a button here.
    pub fn show_keys(&self, keys: impl Fn(&str) -> String) {
        for (button, command) in self.buttons() {
            let says = says(command);
            let whole = format!("{says}  {}", keys(command));
            let whole = whole.trim_end();
            if button.tooltip_text().as_deref() != Some(whole) {
                button.set_tooltip_text(Some(whole));
                widgets::name(button, says);
            }
        }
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

    /// The button of the menu was clicked, which opens over it.
    pub fn on_menu(&self, action: impl Fn(&gtk::Button) + 'static) {
        *self.on_menu.borrow_mut() = Some(Box::new(action));
    }

    /// A key of the moment was clicked: the command it runs.
    pub fn on_run(&self, action: impl Fn(&str) + 'static) {
        self.moment.on_run(action);
    }

    /// The number of sessions that wait was clicked.
    pub fn on_waiting(&self, action: impl Fn() + 'static) {
        *self.on_waiting.borrow_mut() = Some(Box::new(action));
    }

    /// `view` is what the focused window shows.
    fn show_mode(&self, name: &str, mode: Mode) {
        self.mode.set_text(name);
        // Without Vim there are no modes to name.
        self.mode.set_visible(!name.is_empty());
        let now = ground(mode);
        for ground in GROUNDS {
            set_class(&self.mode, ground, ground == now);
        }
    }

    /// Every key goes to a program that the desk does not know of, but those
    /// that close it.
    pub fn gives_keys_away(&self) {
        self.show_mode("PROGRAM", Mode::Program);
        self.show_leave(Some(&MomentKey {
            shown: "^w c".into(),
            text: tr("close", "閉じる").into(),
            command: "window.close".into(),
            ..MomentKey::default()
        }));
        self.moment.show(&[], false);
    }

    fn show_leave(&self, key: Option<&MomentKey>) {
        if self.leaves.borrow().as_ref() == key {
            return;
        }
        widgets::clear(&self.leave);
        if let Some(key) = key {
            self.leave.append(&self.moment.key(key));
        }
        self.leave.set_visible(key.is_some());
        self.leaves.replace(key.cloned());
    }

    fn show_moment(&self, keys: &[MomentKey], mode: Mode, first: bool) {
        let leaves = |key: &MomentKey| key.command == "terminal.leave";
        let leave = keys
            .first()
            .filter(|key| mode == Mode::Program && leaves(key));
        self.show_leave(leave);
        self.moment
            .show(&keys[usize::from(leave.is_some())..], first);
    }

    pub fn show(&self, status: &StatusLine, view: &View, mode: Mode, prompt: Option<&Prompt>) {
        self.show_mode(&status.mode, mode);
        self.icon.set_or_hide(status.icon.as_deref());
        super::name_machine(&self.machine, status.machine.as_deref());
        set_or_hide(&self.number, status.number.as_deref().unwrap_or(""));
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
        self.changes
            .set_visible(self.branch.get_visible() || self.counts.root.get_visible());
        if let Some(message) = &status.message
            && self.said.borrow().as_ref() != Some(message)
        {
            super::sentence(&self.message, &message.text, &message.keys);
            let offers = !message.command.is_empty();
            self.message
                .set_cursor_from_name(offers.then_some("pointer"));
            // Nobody looks here when something is said.
            widgets::announce(&self.message, &super::spoken(&message.text));
            self.said.replace(Some(message.clone()));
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
                let says = match prompt.label.as_str() {
                    "/" | "?" => tr("Search", "検索"),
                    label => label,
                };
                self.field
                    .update_property(&[gtk::accessible::Property::Label(says)]);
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
        let first = prompt.is_some() || status.message.is_some();
        self.show_moment(&status.moment, mode, first);
        set_or_hide(&self.ruler, &status.ruler);
        if *self.nexts.borrow() != status.waiting_key {
            super::set_keys(&self.next, &status.waiting_key);
            self.nexts.replace(status.waiting_key.clone());
        }
        self.next.set_visible(!status.waiting_key.is_empty());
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
