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
use crate::sidepane::{self, SidePaneView};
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
    /// The centre and, beside it, the session's right pane.
    pub root: gtk::Paned,
    session: SessionRef,
    name: gtk::Label,
    detail: gtk::Label,
    pane_button: gtk::Button,
    /// The window's own buttons in the centre's header; the pane's header
    /// has them while the pane is open.
    window_controls: gtk::Widget,
    centre: gtk::Box,
    /// Holds the conversation, or the terminal without one.
    content: gtk::Box,
    pane: Rc<SidePaneView>,
    view: View,
    /// Made when the conversation is first shown; following it ends with it.
    chat: RefCell<Option<Rc<SessionChat>>>,
    /// Whether the terminal sits in the pane, beside the conversation.
    terminal_in_pane: Cell<Option<bool>>,
    /// Set while the divider is moved from here, not by the user.
    placing: Cell<bool>,
}

enum View {
    Terminal(Rc<Terminal>),
    Remote(Rc<Remote>),
}

impl View {
    fn root(&self) -> &gtk::Box {
        match self {
            View::Terminal(terminal) => &terminal.root,
            View::Remote(remote) => &remote.root,
        }
    }
}

impl SessionPage {
    pub fn new(app: &Rc<App>, session: &SessionRef, local: bool) -> Rc<Self> {
        let centre = widgets::vbox(0);
        let pane_button = widgets::icon_button("sidebar-show-right-symbolic", "Show pane");
        pane_button.add_css_class("toggle");
        let header = widgets::pane_header("", "", &[pane_button.clone().upcast()]);
        let strip = header.child().and_downcast::<gtk::Box>().expect("a strip");
        let name = strip
            .first_child()
            .and_downcast::<gtk::Label>()
            .expect("a name");
        let detail = name
            .next_sibling()
            .and_downcast::<gtk::Label>()
            .expect("a detail");
        let window_controls = strip.last_child().expect("the window's buttons");
        centre.append(&header);
        let content = widgets::vbox(0);
        content.set_vexpand(true);
        centre.append(&content);
        let (pane_id, socket) = {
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
                View::Terminal(Terminal::new(app, session, herdr, pane_id, socket))
            }
            (true, None) => View::Remote(Remote::new(
                app,
                session,
                Some(
                    "herdr was not found on this computer, so this shows the hub's view of the terminal.",
                ),
            )),
            (false, _) => View::Remote(Remote::new(app, session, None)),
        };
        let pane = SidePaneView::new(app, session);
        let root = gtk::Paned::new(gtk::Orientation::Horizontal);
        root.add_css_class("pane-split");
        root.set_start_child(Some(&centre));
        root.set_end_child(Some(&pane.root));
        root.set_resize_start_child(true);
        root.set_resize_end_child(false);
        root.set_shrink_start_child(false);
        root.set_shrink_end_child(false);
        root.set_vexpand(true);
        let page = Rc::new(Self {
            root,
            session: session.clone(),
            name,
            detail,
            pane_button,
            window_controls,
            centre,
            content,
            pane,
            view,
            chat: RefCell::new(None),
            terminal_in_pane: Cell::new(None),
            placing: Cell::new(false),
        });
        let (weak, back) = (Rc::downgrade(app), Rc::downgrade(&page));
        page.pane_button.connect_clicked(move |_| {
            if let (Some(app), Some(page)) = (weak.upgrade(), back.upgrade()) {
                app.update_side_pane(&page.session, |pane| pane.open = !pane.open);
            }
        });
        let (weak, back) = (Rc::downgrade(app), Rc::downgrade(&page));
        page.pane.close.connect_clicked(move |_| {
            if let (Some(app), Some(page)) = (weak.upgrade(), back.upgrade()) {
                app.update_side_pane(&page.session, |pane| pane.open = false);
            }
        });
        let (weak, back) = (Rc::downgrade(app), Rc::downgrade(&page));
        page.pane.fill.connect_clicked(move |_| {
            if let (Some(app), Some(page)) = (weak.upgrade(), back.upgrade()) {
                app.fill_side_pane(&page.session);
            }
        });
        // The divider follows the pane's share as the window resizes, and
        // a drag sets the share.
        let (weak, back) = (Rc::downgrade(app), Rc::downgrade(&page));
        page.root
            .connect_notify_local(Some("max-position"), move |_, _| {
                if let (Some(app), Some(page)) = (weak.upgrade(), back.upgrade()) {
                    page.place(&app);
                }
            });
        let (weak, back) = (Rc::downgrade(app), Rc::downgrade(&page));
        page.root.connect_position_notify(move |split| {
            let (Some(app), Some(page)) = (weak.upgrade(), back.upgrade()) else {
                return;
            };
            let total = split.width();
            if page.placing.get() || total <= 0 || !page.pane.root.is_visible() {
                return;
            }
            let wanted = sidepane::width(
                f64::from(total - split.position()) / f64::from(total),
                total,
            );
            let share = f64::from(wanted) / f64::from(total);
            let mut state = app.state.borrow_mut();
            let pane = state.side_panes.entry(page.session.clone()).or_default();
            if (pane.share - share).abs() > 0.001 {
                pane.share = share;
                drop(state);
                app.save();
            }
        });
        page.update(app);
        page
    }

    /// Moves the divider to where the pane's share puts it.
    fn place(&self, app: &Rc<App>) {
        let total = self.root.width();
        if total <= 0 || !self.pane.root.is_visible() || !self.centre.is_visible() {
            return;
        }
        let share = app.side_pane(&self.session).share;
        let position = total - sidepane::width(share, total);
        if self.root.position() != position {
            self.placing.set(true);
            self.root.set_position(position);
            self.placing.set(false);
        }
    }

    /// Puts the terminal beside the conversation in the pane, or in the
    /// centre when there is no conversation to show.
    fn arrange(self: &Rc<Self>, app: &Rc<App>, chat: bool) {
        if self.terminal_in_pane.get() == Some(chat) {
            return;
        }
        self.terminal_in_pane.set(Some(chat));
        let terminal = self.view.root();
        if terminal.parent().is_some() {
            terminal.unparent();
        }
        widgets::clear(&self.content);
        if chat {
            let view = self
                .chat
                .borrow_mut()
                .get_or_insert_with(|| SessionChat::new(app, &self.session))
                .clone();
            self.content.append(&view.root);
            self.pane.terminal.append(terminal);
            view.update(app);
            view.focus();
        } else {
            self.content.append(terminal);
            if let View::Terminal(terminal) = &self.view {
                terminal.vte.grab_focus();
            }
        }
    }

    pub fn update(self: &Rc<Self>, app: &Rc<App>) {
        let (chat, protocol) = {
            let state = app.state.borrow();
            let Some(machine) = state.machine(&self.session.machine) else {
                return;
            };
            let Some(session) = machine.session(&self.session.session) else {
                return;
            };
            self.name.set_text(&model::session_name(session));
            self.detail
                .set_text(&model::session_detail(session, &machine.name()));
            if let View::Remote(remote) = &self.view {
                remote.update(machine, session);
            }
            (session.chat, machine.protocol)
        };
        self.arrange(app, chat);
        let pane = app.side_pane(&self.session);
        let filled = pane.open && app.state.borrow().filled_pane.as_ref() == Some(&self.session);
        self.pane.root.set_visible(pane.open);
        self.centre.set_visible(!filled);
        self.window_controls.set_visible(!pane.open);
        if pane.open {
            self.pane_button.add_css_class("on");
        } else {
            self.pane_button.remove_css_class("on");
        }
        let label = if pane.open { "Hide pane" } else { "Show pane" };
        self.pane_button.set_tooltip_text(Some(label));
        widgets::name(&self.pane_button, label);
        self.pane.fill.set_tooltip_text(Some(if filled {
            "Show the conversation"
        } else {
            "Fill the window"
        }));
        if pane.open {
            self.pane.show(app, &pane, chat, protocol);
            self.place(app);
        }
        if let Some(view) = self.chat.borrow().as_ref().filter(|_| chat) {
            view.update(app);
        }
    }

    pub fn find(&self, step: i32) {
        if let Some(chat) = self.chat.borrow().as_ref()
            && self.terminal_in_pane.get() == Some(true)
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
        session: &SessionRef,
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
        if app.state.borrow().unsent.contains_key(session) {
            page.root.append(&unsent_dock(app, session));
        }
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
            ("#f5f5f5", "#151517")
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

/// Puts the first message the session did not take when it opened back in
/// `composer`, and why in `note`.
pub fn take_unsent(
    app: &App,
    session: &SessionRef,
    composer: &widgets::Composer,
    note: &gtk::Label,
) {
    let state = app.state.borrow();
    let held = state.unsent.get(session);
    if let Some(held) = held
        && composer.draft().is_empty()
    {
        composer.set_draft(&held.text);
    }
    note.set_text(held.map_or("", |h| h.note.as_str()));
    note.set_visible(held.is_some());
}

/// A message reached the session: its first one waits no longer.
pub fn sent(app: &App, session: &SessionRef, note: &gtk::Label) {
    app.state.borrow_mut().unsent.remove(session);
    note.set_visible(false);
}

/// Under the terminal, the first message the session did not take when it
/// opened, until it is sent: the terminal answers what the harness asks
/// first, this sends the message after.
fn unsent_dock(app: &Rc<App>, session: &SessionRef) -> gtk::Widget {
    let agent = app
        .state
        .borrow()
        .machine(&session.machine)
        .and_then(|m| m.session(&session.session))
        .map(|s| s.agent.clone())
        .unwrap_or_default();
    let composer = widgets::Composer::new(&format!("Message {agent}"));
    let failure = widgets::error_line("");
    failure.set_visible(false);
    let note = widgets::label("", &["detail"]);
    take_unsent(app, session, &composer, &note);
    let dock = widgets::vbox(8);
    dock.append(&composer.root);
    dock.append(&failure);
    dock.append(&note);
    dock.set_margin_bottom(18);
    let clamp = widgets::reading_clamp(&dock, 32);
    let (weak, to, held) = (
        Rc::downgrade(app),
        session.clone(),
        Rc::downgrade(&composer),
    );
    let (gone, failed) = (clamp.downgrade(), failure.clone());
    composer.on_send(move |text| {
        let Some(app) = weak.upgrade() else { return };
        let command = Command::Prompt {
            session: to.session.clone(),
            text: text.clone(),
        };
        let (to, held, gone, failed, note) = (
            to.clone(),
            held.clone(),
            gone.clone(),
            failed.clone(),
            note.clone(),
        );
        app.call(
            &to.machine.clone(),
            command,
            move |app, answer| match answer {
                Ok(_) => {
                    sent(app, &to, &note);
                    if let Some(dock) = gone.upgrade() {
                        dock.set_visible(false);
                    }
                }
                Err(why) => {
                    if let Some(composer) = held.upgrade()
                        && composer.draft().is_empty()
                    {
                        composer.set_draft(&text);
                    }
                    failed.set_text(&why);
                    failed.set_visible(true);
                }
            },
        );
    });
    // The dock holds its composer for as long as it is shown.
    clamp.connect_destroy(move |_| {
        let _ = &composer;
    });
    clamp.upcast()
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
            widgets::name(&button, key);
            keys.append(&button);
        }
        let failure = widgets::error_line("");
        failure.set_visible(false);
        let unsent = widgets::label("", &["detail"]);
        take_unsent(app, session, &composer, &unsent);
        let controls = widgets::vbox(8);
        controls.append(&composer.root);
        controls.append(&keys);
        controls.append(&failure);
        controls.append(&unsent);
        controls.set_margin_bottom(18);
        let clamp = widgets::reading_clamp(&controls, 32);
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
            let (back, unsent, to) = (Rc::downgrade(&page), unsent.clone(), to.clone());
            app.call(
                &to.machine.clone(),
                Command::Prompt {
                    session: to.session.clone(),
                    text,
                },
                move |app, answer| {
                    if let Some(page) = back.upgrade() {
                        if answer.is_err() && page.composer.draft().is_empty() {
                            page.composer.set_draft(&said);
                        }
                        if answer.is_ok() {
                            sent(app, &to, &unsent);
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
        ("#f5f5f5", "#151517", "#373739")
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
