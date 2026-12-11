//! One session. On this computer, the real terminal: VTE running
//! `herdr agent attach` against the herdr server the hub follows. Anywhere
//! else, and on a device paired read-only, the hub's view of it: the
//! terminal's text read once a second, a composer and the answer keys.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::{gio, glib};
use mphant_protocol::{Command, ServerMessage};
use vte::prelude::*;

use crate::app::App;
use crate::host;
use crate::model::{self, SessionRef};
use crate::sessionchat::SessionChat;
use crate::widgets::{self, Pill, SearchField};

/// The keys the hub can press in a session, as its protocol names them.
pub const KEYS: [(&str, &str); 10] = [
    ("enter", "Enter"),
    ("esc", "Esc"),
    ("tab", "Tab"),
    ("up", "↑"),
    ("down", "↓"),
    ("1", "1"),
    ("2", "2"),
    ("3", "3"),
    ("y", "y"),
    ("n", "n"),
];

pub struct SessionPage {
    pub root: gtk::Box,
    session: SessionRef,
    name: gtk::Label,
    detail: gtk::Label,
    view: View,
    /// Chat and Terminal, for a session whose conversation the hub reads.
    tabs: gtk::Box,
    stack: gtk::Stack,
    /// Made when Chat is first chosen; following the conversation ends with it.
    chat: RefCell<Option<Rc<SessionChat>>>,
}

enum View {
    Terminal(Rc<Terminal>),
    Remote(Rc<Remote>),
}

impl SessionPage {
    pub fn new(app: &Rc<App>, session: &SessionRef, local: bool) -> Rc<Self> {
        let root = widgets::vbox(0);
        let header = widgets::pane_header("", "", &[]);
        let strip = header.child().and_downcast::<gtk::Box>().expect("a strip");
        let name = strip
            .first_child()
            .and_downcast::<gtk::Label>()
            .expect("a name");
        let detail = name
            .next_sibling()
            .and_downcast::<gtk::Label>()
            .expect("a detail");
        root.append(&header);
        let tabs = widgets::hbox(2);
        tabs.set_margin_start(20);
        tabs.set_margin_bottom(6);
        tabs.set_visible(false);
        root.append(&tabs);
        let stack = gtk::Stack::new();
        stack.set_vexpand(true);
        root.append(&stack);
        let (pane, socket) = {
            let state = app.state.borrow();
            let machine = state
                .machine(&session.machine)
                .expect("the page is for a known machine");
            let found = machine
                .session(&session.session)
                .expect("the page is for a known session");
            (found.pane_id.clone(), machine.herdr_socket.clone())
        };
        let view = match (local, host::find("herdr")) {
            (true, Some(herdr)) => {
                let terminal = Terminal::new(app, session, herdr, pane, socket);
                stack.add_named(&terminal.root, Some("terminal"));
                View::Terminal(terminal)
            }
            (true, None) => {
                let remote = Remote::new(
                    app,
                    session,
                    Some(
                        "herdr was not found on this computer, so this shows the hub's view of the terminal.",
                    ),
                );
                stack.add_named(&remote.root, Some("terminal"));
                View::Remote(remote)
            }
            (false, _) => {
                let remote = Remote::new(app, session, None);
                stack.add_named(&remote.root, Some("terminal"));
                View::Remote(remote)
            }
        };
        let page = Rc::new(Self {
            root,
            session: session.clone(),
            name,
            detail,
            view,
            tabs,
            stack,
            chat: RefCell::new(None),
        });
        for (title, chat) in [("Chat", true), ("Terminal", false)] {
            let button = gtk::Button::with_label(title);
            button.add_css_class("tab");
            let (weak, back) = (Rc::downgrade(app), Rc::downgrade(&page));
            button.connect_clicked(move |_| {
                if let (Some(app), Some(page)) = (weak.upgrade(), back.upgrade()) {
                    page.show_chat(&app, chat);
                }
            });
            page.tabs.append(&button);
        }
        // The terminal first, as on the Mac: on a desktop it is the real one.
        page.show_chat(app, false);
        page.update(app);
        page
    }

    fn showing_chat(&self) -> bool {
        self.stack.visible_child_name().as_deref() == Some("chat")
    }

    fn show_chat(self: &Rc<Self>, app: &Rc<App>, chat: bool) {
        if chat && self.chat.borrow().is_none() {
            let view = SessionChat::new(app, &self.session);
            self.stack.add_named(&view.root, Some("chat"));
            *self.chat.borrow_mut() = Some(view);
        }
        self.stack
            .set_visible_child_name(if chat { "chat" } else { "terminal" });
        let mut child = self.tabs.first_child();
        let mut is_chat = true;
        while let Some(button) = child {
            let selected = is_chat == chat;
            if selected {
                button.add_css_class("selected");
            } else {
                button.remove_css_class("selected");
            }
            button.update_state(&[gtk::accessible::State::Selected(Some(selected))]);
            is_chat = false;
            child = button.next_sibling();
        }
        if let Some(view) = self.chat.borrow().as_ref().filter(|_| chat) {
            view.update(app);
            view.focus();
        } else if let View::Terminal(terminal) = &self.view {
            terminal.vte.grab_focus();
        }
    }

    pub fn update(self: &Rc<Self>, app: &Rc<App>) {
        let state = app.state.borrow();
        let Some(machine) = state.machine(&self.session.machine) else {
            return;
        };
        let Some(session) = machine.session(&self.session.session) else {
            return;
        };
        self.name.set_text(&model::session_name(session));
        self.detail.set_text(&model::session_detail(session));
        self.tabs.set_visible(session.chat);
        let lost_chat = !session.chat && self.showing_chat();
        if let View::Remote(remote) = &self.view {
            remote.update(machine, session);
        }
        drop(state);
        if lost_chat {
            self.show_chat(app, false);
        }
        if let Some(chat) = self.chat.borrow().as_ref()
            && self.showing_chat()
        {
            chat.update(app);
        }
    }

    pub fn find(&self, step: i32) {
        if let Some(chat) = self.chat.borrow().as_ref()
            && self.showing_chat()
        {
            return chat.find(step);
        }
        match &self.view {
            View::Terminal(terminal) => terminal.find(step),
            View::Remote(remote) => remote.find(step),
        }
    }
}

/// The attach client for the session on screen. Closing the page ends only
/// the attach client; the agent keeps running in herdr.
struct Terminal {
    root: gtk::Box,
    vte: vte::Terminal,
    detached: gtk::Box,
    search: SearchField,
    searching: Cell<bool>,
    attach: RefCell<Option<Box<dyn Fn()>>>,
}

impl Terminal {
    fn new(
        app: &Rc<App>,
        _session: &SessionRef,
        herdr: std::path::PathBuf,
        pane: String,
        socket: String,
    ) -> Rc<Self> {
        let root = widgets::vbox(0);
        root.set_vexpand(true);
        let detached = widgets::hbox(8);
        detached.add_css_class("strip");
        detached.set_margin_start(20);
        detached.set_margin_end(12);
        let note = widgets::label("The terminal detached from this session", &["detail"]);
        note.set_hexpand(true);
        detached.append(&note);
        let reattach = widgets::pill("Reattach", Pill::Normal);
        detached.append(&reattach);
        detached.set_visible(false);
        root.append(&detached);
        let vte = vte::Terminal::new();
        vte.set_vexpand(true);
        vte.set_hexpand(true);
        vte.set_scrollback_lines(10_000);
        vte.set_margin_start(16);
        vte.set_margin_top(8);
        vte.set_font(Some(&gtk::pango::FontDescription::from_string(
            "Monospace 11",
        )));
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&vte));
        overlay.set_vexpand(true);
        root.append(&overlay);
        let page = Rc::new_cyclic(|weak: &std::rc::Weak<Terminal>| {
            let (changed, stepped, closed) = (weak.clone(), weak.clone(), weak.clone());
            let search = SearchField::new(
                move |needle| {
                    if let Some(page) = changed.upgrade() {
                        page.search_for(&needle);
                    }
                },
                move |step| {
                    if let Some(page) = stepped.upgrade() {
                        page.find(step);
                    }
                },
                move || {
                    if let Some(page) = closed.upgrade() {
                        page.end_find();
                    }
                },
            );
            search.root.set_visible(false);
            overlay.add_overlay(&search.root);
            Self {
                root,
                vte,
                detached,
                search,
                searching: Cell::new(false),
                attach: RefCell::new(None),
            }
        });
        page.follow_theme();
        let weak = Rc::downgrade(&page);
        adw::StyleManager::default().connect_dark_notify(move |_| {
            if let Some(page) = weak.upgrade() {
                page.follow_theme();
            }
        });
        let weak = Rc::downgrade(&page);
        page.vte.connect_child_exited(move |_, _| {
            if let Some(page) = weak.upgrade() {
                page.detached.set_visible(true);
            }
        });
        let weak = Rc::downgrade(&page);
        *page.attach.borrow_mut() = Some(Box::new(move || {
            if let Some(page) = weak.upgrade() {
                page.spawn(&herdr, &pane, &socket);
            }
        }));
        let weak = Rc::downgrade(&page);
        reattach.connect_clicked(move |_| {
            if let Some(page) = weak.upgrade()
                && let Some(attach) = page.attach.borrow().as_ref()
            {
                attach();
            }
        });
        if let Some(attach) = page.attach.borrow().as_ref() {
            attach();
        }
        let _ = app;
        // Typing goes to the terminal whenever it comes on screen; it cannot
        // take the focus before it is in the window.
        page.vte.connect_map(|vte| {
            vte.grab_focus();
        });
        page
    }

    /// Attaches through the herdr server the machine's hub follows, which is
    /// not necessarily the one this app's own environment points at.
    fn spawn(&self, herdr: &std::path::Path, pane: &str, socket: &str) {
        self.detached.set_visible(false);
        self.vte.reset(true, true);
        let herdr = herdr.to_string_lossy().into_owned();
        let mut argv: Vec<String> = Vec::new();
        let mut env: Vec<String> = std::env::vars().map(|(k, v)| format!("{k}={v}")).collect();
        if host::sandboxed() {
            argv.extend([
                "flatpak-spawn".into(),
                "--host".into(),
                format!("--env=HERDR_SOCKET_PATH={socket}"),
                "--env=TERM=xterm-256color".into(),
            ]);
        } else {
            env.retain(|e| !e.starts_with("HERDR_SOCKET_PATH="));
            env.push(format!("HERDR_SOCKET_PATH={socket}"));
        }
        argv.extend([herdr, "agent".into(), "attach".into(), pane.to_owned()]);
        let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
        let env: Vec<&str> = env.iter().map(String::as_str).collect();
        let weak = glib::SendWeakRef::from(self.detached.downgrade());
        self.vte.spawn_async(
            vte::PtyFlags::DEFAULT,
            None,
            &argv,
            &env,
            glib::SpawnFlags::DEFAULT,
            || {},
            -1,
            None::<&gio::Cancellable>,
            move |result| {
                if result.is_err()
                    && let Some(detached) = weak.upgrade()
                {
                    detached.set_visible(true);
                }
            },
        );
    }

    /// The terminal wears the app's two inks; the colours programs ask for
    /// are VTE's own.
    fn follow_theme(&self) {
        let dark = adw::StyleManager::default().is_dark();
        let (fg, bg) = if dark {
            ("#f5f5f5", "#000000")
        } else {
            ("#0d0d0d", "#ffffff")
        };
        let fg = gtk::gdk::RGBA::parse(fg).expect("a colour");
        let bg = gtk::gdk::RGBA::parse(bg).expect("a colour");
        self.vte.set_colors(Some(&fg), Some(&bg), &[]);
    }

    /// The terminal's own search, over the scrollback too.
    fn search_for(&self, needle: &str) {
        let pattern = regex_escape(needle);
        const PCRE2_CASELESS: u32 = 0x0000_0008;
        const PCRE2_MULTILINE: u32 = 0x0000_0400;
        let regex = (!needle.is_empty())
            .then(|| vte::Regex::for_search(&pattern, PCRE2_CASELESS | PCRE2_MULTILINE).ok())
            .flatten();
        self.vte.search_set_regex(regex.as_ref(), 0);
        self.vte.search_set_wrap_around(true);
        if regex.is_some() {
            self.vte.search_find_previous();
        }
    }

    fn find(&self, step: i32) {
        if step == 0 || !self.searching.get() {
            self.searching.set(true);
            self.search.root.set_visible(true);
            self.search.entry.grab_focus();
        } else if step > 0 {
            self.vte.search_find_previous();
        } else {
            self.vte.search_find_next();
        }
    }

    fn end_find(&self) {
        self.searching.set(false);
        self.search.entry.set_text("");
        self.search.root.set_visible(false);
        self.vte.search_set_regex(None, 0);
        self.vte.unselect_all();
        self.vte.grab_focus();
    }
}

fn regex_escape(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if "\\^$.|?*+()[]{}".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// A session reached only through its hub: the terminal's text, refreshed
/// about once a second, with a composer and the keys.
struct Remote {
    root: gtk::Box,
    session: SessionRef,
    screen: gtk::TextView,
    scroller: gtk::ScrolledWindow,
    notes: gtk::Box,
    read_error: RefCell<Option<String>>,
    composer: Rc<widgets::Composer>,
    keys: gtk::Box,
    failure: gtk::Label,
    search: SearchField,
    needle: RefCell<String>,
    at: Cell<usize>,
    searching: Cell<bool>,
}

impl Remote {
    fn new(app: &Rc<App>, session: &SessionRef, notice: Option<&str>) -> Rc<Self> {
        let root = widgets::vbox(0);
        root.set_vexpand(true);
        let notes = widgets::vbox(4);
        notes.set_margin_start(16);
        notes.set_margin_end(16);
        let notice_label = widgets::text(notice.unwrap_or(""), &["detail"]);
        notice_label.set_visible(notice.is_some());
        notes.append(&notice_label);
        let status = widgets::vbox(0);
        notes.append(&status);
        root.append(&notes);
        let screen = gtk::TextView::new();
        screen.set_editable(false);
        screen.set_cursor_visible(false);
        screen.set_monospace(true);
        screen.add_css_class("mono");
        screen.set_left_margin(16);
        screen.set_right_margin(16);
        screen.set_top_margin(14);
        screen.set_bottom_margin(14);
        let scroller = gtk::ScrolledWindow::new();
        scroller.set_vexpand(true);
        scroller.set_child(Some(&screen));
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&scroller));
        overlay.set_vexpand(true);
        root.append(&overlay);

        let composer = widgets::Composer::new("Message");
        let keys = widgets::hbox(6);
        for (key, text) in KEYS {
            let button = widgets::small_pill(text, Pill::Normal);
            button.set_tooltip_text(Some(&format!("Press {key} in the session")));
            button.update_property(&[gtk::accessible::Property::Label(key)]);
            keys.append(&button);
        }
        let failure = widgets::error_line("");
        failure.set_visible(false);
        let controls = widgets::vbox(8);
        controls.append(&composer.root);
        controls.append(&keys);
        controls.append(&failure);
        controls.set_margin_start(24);
        controls.set_margin_end(24);
        controls.set_margin_bottom(18);
        let clamp = adw::Clamp::new();
        clamp.set_maximum_size(728);
        clamp.set_tightening_threshold(728);
        clamp.set_child(Some(&controls));
        root.append(&clamp);

        let page = Rc::new_cyclic(|weak: &std::rc::Weak<Remote>| {
            let (changed, stepped, closed) = (weak.clone(), weak.clone(), weak.clone());
            let search = SearchField::new(
                move |needle| {
                    if let Some(page) = changed.upgrade() {
                        *page.needle.borrow_mut() = needle;
                        page.at.set(0);
                        page.mark();
                    }
                },
                move |step| {
                    if let Some(page) = stepped.upgrade() {
                        page.find(step);
                    }
                },
                move || {
                    if let Some(page) = closed.upgrade() {
                        page.end_find();
                    }
                },
            );
            search.root.set_visible(false);
            overlay.add_overlay(&search.root);
            Self {
                root,
                session: session.clone(),
                screen,
                scroller,
                notes: status,
                read_error: RefCell::new(None),
                composer,
                keys,
                failure,
                search,
                needle: RefCell::new(String::new()),
                at: Cell::new(0),
                searching: Cell::new(false),
            }
        });
        let buffer = page.screen.buffer();
        buffer.create_tag(Some("match"), &[]);
        buffer.create_tag(Some("current"), &[]);
        paint_matches(&buffer);
        let weak = buffer.downgrade();
        adw::StyleManager::default().connect_dark_notify(move |_| {
            if let Some(buffer) = weak.upgrade() {
                paint_matches(&buffer);
            }
        });

        let (weak, to, back) = (Rc::downgrade(app), session.clone(), Rc::downgrade(&page));
        page.composer.on_send(move |text| {
            let (Some(app), Some(page)) = (weak.upgrade(), back.upgrade()) else {
                return;
            };
            let said = text.clone();
            let back = Rc::downgrade(&page);
            app.call(
                &to.machine,
                Command::Prompt {
                    session: to.session.clone(),
                    text,
                },
                move |_, answer| {
                    if let Some(page) = back.upgrade() {
                        if answer.is_err() && page.composer.draft().is_empty() {
                            page.composer.set_draft(&said);
                        }
                        page.show_failure(answer.err());
                    }
                },
            );
        });
        let mut child = page.keys.first_child();
        for (key, _) in KEYS {
            let Some(button) = child.and_downcast::<gtk::Button>() else {
                break;
            };
            let (weak, to, back) = (Rc::downgrade(app), session.clone(), Rc::downgrade(&page));
            button.connect_clicked(move |_| {
                let Some(app) = weak.upgrade() else { return };
                let back = back.clone();
                let command = Command::Keys {
                    session: to.session.clone(),
                    keys: vec![key.to_owned()],
                };
                app.call(&to.machine, command, move |_, answer| {
                    if let Some(page) = back.upgrade() {
                        page.show_failure(answer.err());
                    }
                });
            });
            child = button.next_sibling();
        }
        page.poll(app);
        page
    }

    fn show_failure(&self, failure: Option<String>) {
        self.failure.set_text(failure.as_deref().unwrap_or(""));
        self.failure.set_visible(failure.is_some());
    }

    /// Reads the terminal once a second while the page is on show.
    fn poll(self: &Rc<Self>, app: &Rc<App>) {
        let (page, app) = (Rc::downgrade(self), Rc::downgrade(app));
        let read = move || {
            let (Some(page), Some(app)) = (page.upgrade(), app.upgrade()) else {
                return glib::ControlFlow::Break;
            };
            let connected = app
                .state
                .borrow()
                .machine(&page.session.machine)
                .is_some_and(|m| m.connected());
            if !connected {
                return glib::ControlFlow::Continue;
            }
            let back = Rc::downgrade(&page);
            let command = Command::Read {
                session: page.session.session.clone(),
                lines: 200,
            };
            app.call(&page.session.machine, command, move |app, answer| {
                let Some(page) = back.upgrade() else { return };
                match answer {
                    Ok(ServerMessage::Text { text, .. }) => {
                        *page.read_error.borrow_mut() = None;
                        // Trailing blank lines would push the last output out of view.
                        page.show(text.trim_end());
                    }
                    Ok(_) => {}
                    Err(why) => *page.read_error.borrow_mut() = Some(why),
                }
                app.pane_changed();
            });
            glib::ControlFlow::Continue
        };
        let first = read.clone();
        glib::idle_add_local_once(move || {
            first();
        });
        glib::timeout_add_local(Duration::from_secs(1), read);
    }

    fn show(&self, text: &str) {
        let buffer = self.screen.buffer();
        let old = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
        if old == text {
            return;
        }
        let adjustment = self.scroller.vadjustment();
        let at_end = adjustment.value() >= adjustment.upper() - adjustment.page_size() - 24.0;
        buffer.set_text(text);
        self.mark();
        if at_end && !self.searching.get() {
            let scroller = self.scroller.clone();
            glib::idle_add_local_once(move || {
                let adjustment = scroller.vadjustment();
                adjustment.set_value(adjustment.upper() - adjustment.page_size());
            });
        }
    }

    fn update(&self, machine: &model::Machine, session: &mphant_protocol::Session) {
        widgets::clear(&self.notes);
        match &machine.state {
            model::ConnState::Connected => {
                if let Some(why) = self.read_error.borrow().as_deref() {
                    self.notes.append(&widgets::error_line(why));
                }
            }
            model::ConnState::Connecting => self.notes.append(&widgets::loading_line("Connecting")),
            model::ConnState::Retrying(why) => self
                .notes
                .append(&widgets::error_line(&format!("Not connected: {why}"))),
            _ => {}
        }
        self.composer.set_placeholder(&if machine.control {
            format!("Message {}", session.agent)
        } else {
            "This device is paired read-only".to_owned()
        });
        self.composer.set_enabled(machine.control);
        self.keys.set_sensitive(machine.control);
    }

    fn find(&self, step: i32) {
        if step == 0 || !self.searching.get() {
            self.searching.set(true);
            self.search.root.set_visible(true);
            self.search.entry.grab_focus();
            self.mark();
            return;
        }
        let total = self.ranges().len();
        if total > 0 {
            let at = self.at.get().min(total - 1) as i32;
            self.at.set((at + step).rem_euclid(total as i32) as usize);
        }
        self.mark();
    }

    fn end_find(&self) {
        self.searching.set(false);
        self.search.entry.set_text("");
        self.search.root.set_visible(false);
        self.mark();
        self.composer.focus();
    }

    fn ranges(&self) -> Vec<(usize, usize)> {
        if !self.searching.get() {
            return Vec::new();
        }
        let buffer = self.screen.buffer();
        let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
        widgets::find_all(&text, &self.needle.borrow())
    }

    /// Marks the matches; the one the search is at, counted from the newest
    /// at the end, is scrolled to.
    fn mark(&self) {
        let buffer = self.screen.buffer();
        buffer.remove_all_tags(&buffer.start_iter(), &buffer.end_iter());
        let found = self.ranges();
        let total = found.len();
        let at = self.at.get().min(total.saturating_sub(1));
        self.search.show_count(total, (total > 0).then_some(at));
        let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
        let offset = |byte: usize| text[..byte].chars().count() as i32;
        for (index, (start, end)) in found.iter().enumerate() {
            let current = index == total - 1 - at;
            let (mut from, mut to) = (
                buffer.iter_at_offset(offset(*start)),
                buffer.iter_at_offset(offset(*end)),
            );
            buffer.apply_tag_by_name(if current { "current" } else { "match" }, &from, &to);
            if current {
                self.screen.scroll_to_iter(&mut from, 0.2, false, 0.0, 0.5);
                let _ = &mut to;
            }
        }
    }
}

/// Matches as a conversation's search draws them: the current one in paper
/// on ink, the others on a fill.
fn paint_matches(buffer: &gtk::TextBuffer) {
    let dark = adw::StyleManager::default().is_dark();
    let (ink, paper, fill) = if dark {
        ("#f5f5f5", "#000000", "#3a3a3a")
    } else {
        ("#0d0d0d", "#ffffff", "#e8e8e8")
    };
    let tags = buffer.tag_table();
    if let Some(tag) = tags.lookup("match") {
        tag.set_background(Some(fill));
    }
    if let Some(tag) = tags.lookup("current") {
        tag.set_background(Some(ink));
        tag.set_foreground(Some(paper));
    }
}
