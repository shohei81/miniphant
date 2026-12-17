//! The left rail: the strip with the fold button, the New button, the
//! three tabs, the chosen tab's list grouped by machine, and the Settings
//! row. Folded, a narrow strip that brings it back.

use std::rc::Rc;

use adw::prelude::*;
use gtk::gio;

use crate::app::{self, App};
use crate::model::{self, BotRef, ConnState, InboxItem, Machine, Mark, SessionRef, Tab};
use crate::widgets;

pub struct Sidebar {
    /// The sidebar in the window's split: the full sidebar or, folded, the
    /// strip that brings it back.
    pub root: gtk::Stack,
    tabs: Vec<(Tab, gtk::Button, gtk::Box)>,
    new_session: gtk::Button,
    new_bot: gtk::Button,
    list: gtk::Box,
}

/// The strip the folded sidebar leaves.
pub const STRIP: i32 = 52;
pub const DEFAULT: i32 = 280;
/// Below this window width the sidebar folds away by itself.
pub const FOLD_WIDTH: i32 = 1024;

/// A sidebar width the user dragged to, kept within 264 to 420.
pub fn width(dragged: i32) -> i32 {
    dragged.clamp(264, 420)
}

impl Sidebar {
    pub fn new(app: &Rc<App>) -> Rc<Self> {
        let full = widgets::vbox(0);
        full.add_css_class("sidebar");
        let inner = widgets::vbox(0);
        inner.set_margin_start(10);
        inner.set_margin_end(10);
        inner.set_margin_bottom(10);
        inner.set_vexpand(true);

        let strip = widgets::hbox(0);
        strip.add_css_class("strip");
        strip.append(&gtk::WindowControls::new(gtk::PackType::Start));
        strip.append(&widgets::spacer());
        let fold = widgets::icon_button("mph-sidebar-symbolic", "Hide sidebar");
        fold.set_action_name(Some("win.toggle-sidebar"));
        strip.append(&fold);
        let handle = gtk::WindowHandle::new();
        handle.set_child(Some(&strip));
        inner.append(&handle);

        // New session on the Sessions tab, New bot on the Bots tab; the
        // inbox keeps the place so the tabs stay where they are.
        let new_row = gtk::Stack::new();
        new_row.set_hhomogeneous(true);
        new_row.set_vhomogeneous(true);
        new_row.set_margin_bottom(10);
        let new_session = widgets::pill("New session", widgets::Pill::Outline);
        new_session.set_action_name(Some("win.new-session"));
        let new_bot = widgets::pill("New bot", widgets::Pill::Outline);
        new_bot.set_action_name(Some("win.new-bot"));
        new_row.add_child(&new_session);
        new_row.add_child(&new_bot);
        new_row.add_child(&gtk::Box::new(gtk::Orientation::Horizontal, 0));
        inner.append(&new_row);

        let tab_row = widgets::hbox(2);
        tab_row.set_homogeneous(true);
        tab_row.set_margin_bottom(10);
        let mut tabs = Vec::new();
        for tab in Tab::ALL {
            let button = gtk::Button::new();
            button.add_css_class("tab");
            let content = widgets::hbox(6);
            content.set_halign(gtk::Align::Center);
            content.append(&gtk::Label::new(Some(tab.title())));
            let dot = widgets::dot();
            dot.set_visible(false);
            content.append(&dot);
            button.set_child(Some(&content));
            let weak = Rc::downgrade(app);
            button.connect_clicked(move |_| {
                if let Some(app) = weak.upgrade() {
                    app.show_tab(tab);
                }
            });
            tab_row.append(&button);
            tabs.push((tab, button, dot));
        }
        inner.append(&tab_row);

        let list = widgets::vbox(0);
        let scroller = gtk::ScrolledWindow::new();
        scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        scroller.set_vexpand(true);
        scroller.set_child(Some(&list));
        inner.append(&scroller);

        let settings = widgets::pill("Settings", widgets::Pill::Plain);
        settings.set_action_name(Some("win.settings"));
        settings.set_halign(gtk::Align::Start);
        settings.set_margin_start(8);
        settings.set_margin_top(6);
        inner.append(&settings);
        full.append(&inner);

        let folded = widgets::vbox(0);
        folded.add_css_class("sidebar");
        let unfold = widgets::icon_button("mph-sidebar-symbolic", "Show sidebar");
        unfold.set_action_name(Some("win.toggle-sidebar"));
        unfold.set_halign(gtk::Align::Center);
        let top = widgets::vbox(0);
        top.add_css_class("strip");
        let handle = gtk::WindowHandle::new();
        handle.set_child(Some(&top));
        folded.append(&handle);
        folded.append(&unfold);

        let root = gtk::Stack::new();
        root.set_hhomogeneous(false);
        root.set_hexpand(false);
        root.add_named(&full, Some("full"));
        root.add_named(&folded, Some("folded"));
        Rc::new(Self {
            root,
            tabs,
            new_session,
            new_bot,
            list,
        })
    }

    /// Folds the sidebar to its strip, or opens it again.
    pub fn fold(&self, folded: bool) {
        self.root
            .set_visible_child_name(if folded { "folded" } else { "full" });
    }

    pub fn update(&self, app: &Rc<App>) {
        let state = app.state.borrow();
        let waiting = state.inbox_count() > 0;
        for (tab, button, dot) in &self.tabs {
            if *tab == state.tab {
                button.add_css_class("selected");
            } else {
                button.remove_css_class("selected");
            }
            button.update_state(&[gtk::accessible::State::Selected(Some(*tab == state.tab))]);
            dot.set_visible(*tab == Tab::Inbox && waiting);
        }
        let new_row = self.new_session.parent().and_downcast::<gtk::Stack>();
        if let Some(new_row) = new_row {
            match state.tab {
                Tab::Sessions => new_row.set_visible_child(&self.new_session),
                Tab::Bots => new_row.set_visible_child(&self.new_bot),
                Tab::Inbox => {
                    if let Some(empty) = new_row.last_child() {
                        new_row.set_visible_child(&empty);
                    }
                }
            }
        }
        widgets::clear(&self.list);
        match state.tab {
            Tab::Sessions => self.sessions(app, &state),
            Tab::Bots => self.bots(app, &state),
            Tab::Inbox => self.inbox(app, &state),
        }
    }

    /// The machine's name above its rows, only when there is more than one
    /// machine to tell apart. Its menu renames, pairs again, sets the voice
    /// or removes it.
    fn header(&self, state: &app::State, machine: &Machine) {
        if state.machines.len() < 2 {
            return;
        }
        let title = if machine.connected() {
            machine.name()
        } else {
            format!("{} · offline", machine.name())
        };
        let header = widgets::label(&title, &["section-header"]);
        header.set_tooltip_text(Some(&machine.connection_detail()));
        if state.machines.first().is_some_and(|m| m.id != machine.id) {
            header.set_margin_top(6);
        }
        let menu = gio::Menu::new();
        if !machine.is_local() {
            app::menu_item(&menu, "Check connection…", "win.check-machine", &machine.id);
        }
        app::menu_item(&menu, "Rename…", "win.rename-machine", &machine.id);
        app::menu_item(&menu, "Pair again…", "win.pair-again", &machine.id);
        if machine.can_change_voice() {
            app::menu_item(&menu, "Voice…", "win.machine-voice", &machine.id);
        }
        app::menu_item(&menu, "Remove…", "win.remove-machine", &machine.id);
        app::context_menu(&header, &menu);
        self.list.append(&header);
    }

    /// What a machine lists above its sessions or bots while its hub, or
    /// herdr on it, cannot be used; nothing when it can.
    fn notice(&self, machine: &Machine, for_sessions: bool) {
        match &machine.state {
            ConnState::Connecting => {
                let line = widgets::loading_line("Connecting");
                line.add_css_class("list-note");
                self.list.append(&line);
            }
            ConnState::Rejected | ConnState::LinkMissing(_) => {
                self.note("This device must be paired again", false);
                let button = widgets::small_pill("Pair again", widgets::Pill::Normal);
                button.set_action_name(Some("win.pair-again"));
                button.set_action_target_value(Some(&machine.id.to_variant()));
                button.set_halign(gtk::Align::Start);
                button.set_margin_start(10);
                button.set_margin_bottom(6);
                self.list.append(&button);
            }
            // Pairing again stays in the machine's menu: it is only right
            // after the hub itself was checked.
            ConnState::Untrusted(_) => {
                self.note("The hub's certificate does not match the pairing link. Check the hub before pairing again.", true)
            }
            ConnState::Retrying(reason) => {
                if machine.sessions.is_empty() && machine.bots.is_empty() {
                    self.note(reason, true);
                }
            }
            ConnState::Connected => {
                if for_sessions && !machine.herdr_online {
                    self.note("herdr is not running on this machine", false);
                }
            }
        }
    }

    fn note(&self, text: &str, failed: bool) {
        let line = widgets::text(text, &[if failed { "error" } else { "detail" }]);
        line.add_css_class("list-note");
        line.set_lines(4);
        line.set_ellipsize(gtk::pango::EllipsizeMode::End);
        self.list.append(&line);
    }

    fn sessions(&self, app: &Rc<App>, state: &app::State) {
        for machine in &state.machines {
            self.header(state, machine);
            self.notice(machine, true);
            if machine.connected() && machine.herdr_online && machine.sessions.is_empty() {
                self.note("No sessions", false);
            }
            for session in &machine.sessions {
                let r = SessionRef {
                    machine: machine.id.clone(),
                    session: session.id.clone(),
                };
                let row = widgets::row(
                    &model::session_name(session),
                    model::session_mark(&session.status),
                    session.active_at,
                    state.session.as_ref() == Some(&r) && !state.new_session,
                    !machine.connected(),
                );
                let weak = Rc::downgrade(app);
                row.connect_clicked(move |_| {
                    if let Some(app) = weak.upgrade() {
                        app.select_session(r.clone());
                    }
                });
                self.list.append(&row);
            }
        }
    }

    fn bots(&self, app: &Rc<App>, state: &app::State) {
        for machine in &state.machines {
            self.header(state, machine);
            self.notice(machine, false);
            if machine.connected() && machine.bots.is_empty() {
                self.note("No bots yet", false);
            }
            for bot in &machine.bots {
                let r = BotRef {
                    machine: machine.id.clone(),
                    bot: bot.name.clone(),
                };
                // Waiting for the user says more than working, and a row has one mark.
                let mark = if machine
                    .approvals
                    .iter()
                    .any(|a| a.bot.as_deref() == Some(&bot.name))
                {
                    Mark::Attention
                } else if bot.busy {
                    Mark::Working
                } else {
                    Mark::None
                };
                let row = widgets::row(
                    &bot.title,
                    mark,
                    bot.active_at,
                    state.bot.as_ref() == Some(&r),
                    !machine.connected(),
                );
                if machine.control {
                    let target = app::target(&[&machine.id, &bot.name]);
                    let menu = gio::Menu::new();
                    app::menu_item(&menu, "About this bot…", "win.bot-page", &target);
                    app::menu_item(&menu, "Export…", "win.export-bot", &target);
                    app::menu_item(&menu, "New conversation…", "win.new-conversation", &target);
                    app::menu_item(&menu, "Remove…", "win.remove-bot", &target);
                    app::context_menu(&row, &menu);
                }
                let weak = Rc::downgrade(app);
                row.connect_clicked(move |_| {
                    if let Some(app) = weak.upgrade() {
                        app.select_bot(r.clone());
                    }
                });
                self.list.append(&row);
            }
        }
    }

    fn inbox(&self, app: &Rc<App>, state: &app::State) {
        for (machine, approval) in state.approvals() {
            let item = InboxItem::Approval(machine.id.clone(), approval.id);
            let row = widgets::row(
                &format!("{}: {}", state.asker(machine, approval), approval.title),
                Mark::None,
                approval.active_at,
                state.inbox_focus.as_ref() == Some(&item),
                false,
            );
            let weak = Rc::downgrade(app);
            row.connect_clicked(move |_| {
                if let Some(app) = weak.upgrade() {
                    app.focus_inbox(item.clone());
                }
            });
            self.list.append(&row);
        }
        for (machine, session) in state.waiting() {
            let item = InboxItem::Session(SessionRef {
                machine: machine.id.clone(),
                session: session.id.clone(),
            });
            let row = widgets::row(
                &model::session_name(session),
                Mark::None,
                session.active_at,
                state.inbox_focus.as_ref() == Some(&item),
                false,
            );
            let weak = Rc::downgrade(app);
            row.connect_clicked(move |_| {
                if let Some(app) = weak.upgrade() {
                    app.focus_inbox(item.clone());
                }
            });
            self.list.append(&row);
        }
    }
}
