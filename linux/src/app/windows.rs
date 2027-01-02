//! The windows of the current tab as widgets: a session's with its terminal
//! and conversation, a text's, an empty one's.

use std::borrow::Cow;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use gtk::prelude::*;
use gtk::{gdk, glib};
use mphant_desk::{
    AgentField, Click, Divider, InputArea, Part, Rect, SessionRef, Shown, TerminalInfo, View,
    Window, WindowId,
};
use mphant_protocol::{ChatMessage, Command, Role, ServerMessage, SessionStatus};

use super::App;
use crate::conversation::{Act, Conversation, Images, file_link};
use crate::desk::empty::EmptyWindow;
use crate::desk::head::{self, WindowHead};
use crate::desk::icon::{self, Icon};
use crate::desk::set_class;
use crate::desk::talk::{self, Talk};
use crate::desk::text::TextView;
use crate::l10n::tr;
use crate::markdown::LoadImage;
use crate::model::{ConnState, Machine};
use crate::panes::{Clip, Grid, INSET, Stage};
use crate::terminal::{Change, Terminal};
use crate::widgets;

/// How many of a conversation's last messages are read.
const MESSAGES: u32 = 500;

pub(super) enum Pane {
    Text(TextView),
    /// A text below a button that copies all of it.
    Diagnosis(gtk::Box, TextView),
    Empty(Rc<EmptyWindow>),
    /// An agent that starts: what is written waits for it.
    Starting(Rc<Talk>),
    /// A conversation to read, or, when true, its steps alone.
    Steps(SessionRef, bool, Rc<Conversation>),
    /// A picture of a session's folder, or one that was sent.
    Picture(gtk::Widget, gtk::Picture),
}

pub(super) struct SessionPane {
    pub window: WindowId,
    pub session: SessionRef,
    pub stage: Stage,
    /// The terminal, or the rows of it that are on show, wherever that is.
    clip: Clip,
    terminal: Rc<Terminal>,
    /// Made when the session is first shown as a conversation.
    talk: OnceCell<(Rc<Talk>, Rc<Conversation>)>,
    /// A shell's text, in place of the terminal.
    frozen: RefCell<Option<TextView>>,
    note: Note,
    /// A new size is told once it lasts.
    resizing: RefCell<Option<glib::SourceId>>,
    space: Cell<(i32, i32)>,
    /// The conversation is on show.
    chat: Cell<bool>,
    /// The rows of the terminal over or in the conversation: the first, and
    /// how many.
    rows: Cell<Option<(i32, i32)>>,
}

/// A sentence over a window, e.g. why its machine is not reached.
pub(super) struct Note {
    pub root: gtk::Box,
    spinner: Icon,
    icon: Icon,
    text: gtk::Label,
}

impl Note {
    pub fn new() -> Self {
        let root = widgets::hbox(8);
        root.add_css_class("note");
        root.set_can_target(false);
        let spinner = Icon::spinner();
        root.append(&spinner);
        let icon = Icon::new("wifi-off", icon::SMALL);
        root.append(&icon);
        let text = widgets::label("", &[]);
        text.set_wrap(true);
        root.append(&text);
        Self {
            root,
            spinner,
            icon,
            text,
        }
    }

    /// `comes`: it goes away by itself in a moment.
    pub fn show(&self, text: &str, comes: bool) {
        if self.text.text() != text {
            self.text.set_text(text);
        }
        self.spinner.set_visible(comes);
        self.icon.set_visible(!comes);
        set_class(&self.root, "trouble", !comes);
    }
}

impl SessionPane {
    pub fn terminal(&self) -> Rc<Terminal> {
        self.terminal.clone()
    }

    /// The conversation, while it is on show.
    pub fn talk(&self) -> Option<&(Rc<Talk>, Rc<Conversation>)> {
        self.talk.get().filter(|_| self.chat.get())
    }

    /// Whether a place in a conversation is on its field, a card or the
    /// popup, which know themselves what a press there does.
    fn on_panel(&self, x: f64, y: f64) -> bool {
        let mut at = self.stage.pick(x, y, gtk::PickFlags::DEFAULT);
        while let Some(widget) = at {
            if widget.has_css_class("desk-panel") {
                return true;
            }
            at = widget.parent();
        }
        false
    }
}

/// How long a window keeps a size before its terminal takes it.
const SETTLED: Duration = Duration::from_millis(50);
/// How long until a terminal the hub refused is asked for again.
const AGAIN: Duration = Duration::from_secs(5);

impl App {
    fn has_popup(&self, window: WindowId) -> bool {
        self.shown.borrow().as_ref().is_some_and(|shown| {
            let mut windows = shown.windows.iter();
            windows.any(|w| w.id == window && w.popup.is_some())
        })
    }

    pub(super) fn session_pane(&self, window: WindowId) -> Option<Rc<SessionPane>> {
        let session = self.shown.borrow().as_ref().and_then(|shown| {
            let window = shown.windows.iter().find(|w| w.id == window)?;
            session_of(window).cloned()
        })?;
        self.kept_pane(window, &session)
    }

    fn kept_pane(&self, window: WindowId, session: &SessionRef) -> Option<Rc<SessionPane>> {
        self.sessions
            .borrow()
            .iter()
            .find(|pane| pane.window == window && pane.session == *session)
            .cloned()
    }

    /// Makes, changes and lets go of the windows' widgets.
    pub(super) fn show_windows(self: &Rc<Self>, shown: &Shown) {
        let keyed = |window: &Window| window.focused && has_keys(shown);
        let held: HashSet<(WindowId, &SessionRef)> = shown
            .tabs
            .iter()
            .flat_map(|tab| &tab.held)
            .map(|held| (held.window, &held.session))
            .chain(
                shown
                    .windows
                    .iter()
                    .filter_map(|w| Some((w.id, session_of(w)?))),
            )
            .collect();
        self.sessions
            .borrow_mut()
            .retain(|pane| held.contains(&(pane.window, &pane.session)));
        self.panes.borrow_mut().retain(|id, _| {
            shown
                .windows
                .iter()
                .any(|w| w.id == *id && session_of(w).is_none() && w.page.is_none())
        });
        self.keep_pages(shown);
        // Before those on show are asked for: the hub has room for so many.
        self.leave_conversations(shown);
        for window in &shown.windows {
            match &window.view {
                View::Session { session, chat } => {
                    let pane = self.kept_pane(window.id, session).unwrap_or_else(|| {
                        let pane = self.new_session_pane(window.id, session);
                        self.sessions.borrow_mut().push(pane.clone());
                        pane
                    });
                    self.show_session(&pane, window, *chat, keyed(window));
                }
                View::Empty if window.composer.is_some() => {
                    self.show_starting(window, keyed(window));
                }
                View::Empty => self.show_empty(window, shown.picker.is_some()),
                View::Execution { session } if window.problem.is_none() => {
                    self.show_steps(window, session, session, true, keyed(window));
                }
                View::Subagent { session, id } if window.problem.is_none() => {
                    let of = session.subagent(id);
                    self.show_steps(window, session, &of, false, keyed(window));
                }
                View::Execution { .. } | View::Subagent { .. } => self.show_empty(window, false),
                View::Diagnosis { .. } if window.problem.is_none() => {
                    self.show_diagnosis(window, keyed(window));
                }
                View::Diagnosis { .. } => self.show_empty(window, false),
                View::Page { .. } => self.show_page(window),
                View::Files { .. }
                | View::File { .. }
                | View::Diff { .. }
                | View::Help
                | View::Overview
                | View::Subagents { .. } => {
                    let picture = matches!(&window.view, View::File { path, .. } if is_picture(path))
                            // Those say what to do with one that cannot be drawn.
                            && window.lines == 0;
                    if window.problem.is_some() {
                        self.show_empty(window, false);
                    } else if picture {
                        self.show_picture(window.id);
                    } else {
                        self.show_text(window, keyed(window));
                    }
                }
            }
        }
        let mut heads = self.heads.borrow_mut();
        let has_head = |id: WindowId| shown.windows.iter().any(|w| w.id == id && w.head.is_some());
        heads.retain(|(id, _)| has_head(*id));
        for window in &shown.windows {
            let Some(head) = &window.head else { continue };
            let known = heads.iter().position(|(id, _)| *id == window.id);
            let at = known.unwrap_or_else(|| {
                heads.push((window.id, self.new_head()));
                heads.len() - 1
            });
            // One alone has no other to be told from.
            let is_told = keyed(window) && shown.windows.len() > 1;
            heads[at].1.show(window, head, is_told);
            let page = window.page.as_ref();
            heads[at].1.show_page(page, |command| self.keys_of(command));
        }
    }

    /// Has the hubs send no more of the conversations that are neither on show
    /// nor of a tab the user was in lately.
    fn leave_conversations(self: &Rc<Self>, shown: &Shown) {
        let held = shown.tabs.iter().flat_map(|tab| &tab.held);
        let on_show: Vec<SessionRef> = shown.windows.iter().filter_map(conversation_of).collect();
        let kept: Vec<&SessionRef> = held.map(|held| &held.session).chain(&on_show).collect();
        let mut left = Vec::new();
        for machine in &mut self.state.borrow_mut().machines {
            // One that is away hears of it once it is back.
            if machine.connected() {
                let sessions = machine.leave_others(&kept).into_iter();
                left.extend(sessions.map(|session| (machine.id.clone(), session)));
            }
        }
        for (machine, session) in left {
            self.call(&machine, Command::LeaveSessionChat { session }, |_, _| {});
        }
    }

    fn new_head(self: &Rc<Self>) -> Rc<WindowHead> {
        let head = WindowHead::new();
        let weak = Rc::downgrade(self);
        head.on_act(move |act| {
            // The head may be gone after it: not while it is still at work.
            let weak = weak.clone();
            glib::idle_add_local_full(glib::Priority::HIGH, move || {
                if let Some(app) = weak.upgrade() {
                    match &act {
                        head::Act::Click(click) => app.click(click.clone()),
                        head::Act::Run(command) => app.run(command),
                    }
                }
                glib::ControlFlow::Break
            });
        });
        head
    }

    /// A conversation of a session to read: the steps alone of its own, or that
    /// of a subagent.
    fn show_steps(
        self: &Rc<Self>,
        window: &Window,
        session: &SessionRef,
        conversation: &SessionRef,
        only_steps: bool,
        keyed: bool,
    ) {
        self.follow(conversation);
        let mut panes = self.panes.borrow_mut();
        let known = match panes.get(&window.id) {
            Some(Pane::Steps(of, all, steps)) if of == conversation && *all == only_steps => {
                Some(steps.clone())
            }
            _ => None,
        };
        let steps = known.unwrap_or_else(|| {
            let steps = self.new_conversation(window.id, session, only_steps);
            self.focuses(steps.root.upcast_ref(), window.id);
            let pane = Pane::Steps(conversation.clone(), only_steps, steps.clone());
            panes.insert(window.id, pane);
            steps
        });
        drop(panes);
        self.show_log(&steps, conversation, window, keyed);
    }

    fn show_empty(self: &Rc<Self>, window: &Window, picking: bool) {
        let mut panes = self.panes.borrow_mut();
        let known = match panes.get(&window.id) {
            Some(Pane::Empty(empty)) => Some(empty.clone()),
            _ => None,
        };
        let empty = known.unwrap_or_else(|| {
            let empty = EmptyWindow::new();
            let weak = Rc::downgrade(self);
            empty.on_run(move |command| {
                if let Some(app) = weak.upgrade() {
                    app.run(command);
                }
            });
            self.focuses(&empty.root, window.id);
            panes.insert(window.id, Pane::Empty(empty.clone()));
            empty
        });
        drop(panes);
        empty.show(window, &self.commands.borrow(), picking);
    }

    fn show_starting(self: &Rc<Self>, window: &Window, keyed: bool) {
        let mut panes = self.panes.borrow_mut();
        let known = match panes.get(&window.id) {
            Some(Pane::Starting(talk)) => Some(talk.clone()),
            _ => None,
        };
        let talk = known.unwrap_or_else(|| {
            let note = widgets::loading_line(tr("Starting", "起動しています"));
            note.set_halign(gtk::Align::Center);
            note.set_valign(gtk::Align::Center);
            // There is no terminal yet.
            let nothing = gtk::Box::new(gtk::Orientation::Vertical, 0);
            let talk = self.new_talk(window.id, &note, &nothing);
            panes.insert(window.id, Pane::Starting(talk.clone()));
            talk
        });
        drop(panes);
        talk.show(window, None, keyed);
    }

    /// The conversation on show in a window, or the one that begins there.
    pub(super) fn talk(&self, window: WindowId) -> Option<Rc<Talk>> {
        if let Some(Pane::Starting(talk)) = self.panes.borrow().get(&window) {
            return Some(talk.clone());
        }
        Some(self.session_pane(window)?.talk()?.0.clone())
    }

    fn show_text(self: &Rc<Self>, window: &Window, keyed: bool) {
        let mut panes = self.panes.borrow_mut();
        let known = match panes.get(&window.id) {
            Some(Pane::Text(text)) => Some(text.clone()),
            _ => None,
        };
        let text = known.unwrap_or_else(|| {
            let text = self.new_text(window.id);
            panes.insert(window.id, Pane::Text(text.clone()));
            text
        });
        drop(panes);
        text.set_name(text_name(&window.view));
        text.show(window, keyed);
    }

    fn show_diagnosis(self: &Rc<Self>, window: &Window, keyed: bool) {
        let mut panes = self.panes.borrow_mut();
        let known = match panes.get(&window.id) {
            Some(Pane::Diagnosis(_, text)) => Some(text.clone()),
            _ => None,
        };
        let text = known.unwrap_or_else(|| {
            let text = self.new_text(window.id);
            let copy = widgets::small_pill(tr("Copy", "コピー"), widgets::Pill::Normal);
            copy.set_tooltip_text(Some(tr("Copy the whole text", "テキスト全体をコピー")));
            // The keyboard stays with the text.
            copy.set_focusable(false);
            copy.set_halign(gtk::Align::End);
            let weak = Rc::downgrade(self);
            let window = window.id;
            copy.connect_clicked(move |_| {
                if let Some(app) = weak.upgrade() {
                    let part = Part::Reading;
                    app.click(Click::Window { window, part });
                    app.run("read.copy_all");
                }
            });
            let all = widgets::vbox(0);
            all.add_css_class("desk-diagnosis");
            all.append(&copy);
            text.set_vexpand(true);
            all.append(&text);
            panes.insert(window, Pane::Diagnosis(all, text.clone()));
            text
        });
        drop(panes);
        text.set_name(text_name(&window.view));
        text.show(window, keyed);
    }

    fn show_picture(self: &Rc<Self>, window: WindowId) {
        let mut panes = self.panes.borrow_mut();
        if matches!(panes.get(&window), Some(Pane::Picture(..))) {
            return;
        }
        let picture = gtk::Picture::new();
        picture.set_content_fit(gtk::ContentFit::ScaleDown);
        let around = gtk::Box::new(gtk::Orientation::Vertical, 0);
        around.add_css_class("desk-picture");
        picture.set_vexpand(true);
        around.append(&picture);
        self.focuses(around.upcast_ref(), window);
        panes.insert(window, Pane::Picture(around.upcast(), picture));
    }

    /// What a window that shows a picture was waiting for.
    pub(super) fn set_picture(&self, window: WindowId, texture: &gdk::Texture) {
        if let Some(Pane::Picture(_, picture)) = self.panes.borrow().get(&window) {
            picture.set_paintable(Some(texture));
        }
    }

    /// A press anywhere in it gives the window the keyboard.
    fn focuses(self: &Rc<Self>, widget: &gtk::Widget, window: WindowId) {
        let click = gtk::GestureClick::new();
        click.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        click.connect_pressed(move |_, _, _, _| {
            if let Some(app) = weak.upgrade() {
                app.click(Click::Window {
                    window,
                    part: Part::Reading,
                });
            }
        });
        widget.add_controller(click);
    }

    fn new_text(self: &Rc<Self>, window: WindowId) -> TextView {
        let weak = Rc::downgrade(self);
        let text = TextView::new(move |window, first, count| {
            weak.upgrade()
                .map(|app| app.desk.borrow().lines(window, first, count))
                .unwrap_or_default()
        });
        let metrics = self.metrics.borrow();
        text.set_metrics(
            &metrics.manner.font,
            metrics.cell.0.into(),
            metrics.cell.1.into(),
        );
        let weak = Rc::downgrade(self);
        text.on_click(move |line, column, extend| {
            if let Some(app) = weak.upgrade() {
                app.click(Click::Text {
                    window,
                    line,
                    column,
                    extend,
                });
            }
        });
        let weak = Rc::downgrade(self);
        text.on_open(move || {
            // The click put the cursor there.
            if let Some(app) = weak.upgrade() {
                app.run("read.open");
            }
        });
        let weak = Rc::downgrade(self);
        text.on_view(move |window, top, rows| {
            if let Some(app) = weak.upgrade() {
                app.desk.borrow_mut().set_view(window, top, rows);
                app.show();
            }
        });
        text
    }

    fn new_session_pane(
        self: &Rc<Self>,
        window: WindowId,
        session: &SessionRef,
    ) -> Rc<SessionPane> {
        let terminal = self.new_terminal(session);
        let weak = Rc::downgrade(self);
        terminal.on_link(move |link| {
            if let Some(app) = weak.upgrade() {
                let link = link.to_owned();
                app.follow_soon(Click::Link { window, link });
            }
        });
        Rc::new_cyclic(|pane: &std::rc::Weak<SessionPane>| {
            let (app, back) = (Rc::downgrade(self), pane.clone());
            let stage = Stage::new(move |width, height| {
                if let (Some(app), Some(pane)) = (app.upgrade(), back.upgrade()) {
                    pane.space.set((width, height));
                    app.fit_soon(&pane);
                }
            });
            let clip = Clip::new(&terminal.vte);
            let press = gtk::GestureClick::new();
            press.set_button(0);
            press.set_propagation_phase(gtk::PropagationPhase::Capture);
            let (app, back) = (Rc::downgrade(self), pane.clone());
            press.connect_pressed(move |_, _, x, y| {
                if let (Some(app), Some(pane)) = (app.upgrade(), back.upgrade()) {
                    app.pressed(&pane, x, y);
                }
            });
            stage.add_controller(press);
            SessionPane {
                window,
                session: session.clone(),
                stage,
                clip,
                terminal,
                talk: OnceCell::new(),
                frozen: RefCell::new(None),
                note: Note::new(),
                resizing: RefCell::new(None),
                space: Cell::new((0, 0)),
                chat: Cell::new(false),
                rows: Cell::new(None),
            }
        })
    }

    /// A press anywhere in a session's window gives that part the keyboard.
    fn pressed(self: &Rc<Self>, pane: &SessionPane, x: f64, y: f64) {
        let part = if pane.talk().is_some() {
            if pane.on_panel(x, y) {
                return;
            }
            if self.has_popup(pane.window) {
                return self.click(Click::Away);
            }
            Part::Reading
        } else if pane.frozen.borrow().is_some() {
            Part::Reading
        } else {
            Part::Terminal
        };
        self.click(Click::Window {
            window: pane.window,
            part,
        });
    }

    fn new_terminal(self: &Rc<Self>, session: &SessionRef) -> Rc<Terminal> {
        let weak = Rc::downgrade(self);
        let (metrics, colors) = (self.metrics.borrow(), self.colors.borrow());
        Terminal::new(
            session.clone(),
            &metrics,
            (&colors, self.opacity.get() >= 1.0),
            move |terminal, change| {
                if let Some(app) = weak.upgrade() {
                    app.terminal_changed(terminal, change);
                }
            },
        )
    }

    fn terminal_changed(self: &Rc<Self>, terminal: &Rc<Terminal>, change: Change) {
        match change {
            // What is being composed stays at the cursor.
            Change::Output => {
                if self.input.get().is_some_and(|input| input.composing()) {
                    self.place_preedit();
                }
            }
            Change::State => {
                if terminal.detached().is_some() {
                    self.attach_again(terminal);
                    self.changed();
                    return;
                }
                let info = info(terminal.state());
                let response = self.desk.borrow_mut().set_terminal(&terminal.session, info);
                self.respond(response);
            }
        }
    }

    /// The hub does not show the terminal now; for as long as its session
    /// is there, that can change.
    fn attach_again(self: &Rc<Self>, terminal: &Rc<Terminal>) {
        let (app, terminal) = (Rc::downgrade(self), Rc::downgrade(terminal));
        glib::timeout_add_local_once(AGAIN, move || {
            if let (Some(app), Some(terminal)) = (app.upgrade(), terminal.upgrade())
                && app.state.borrow().session(&terminal.session).is_some()
            {
                app.attach(&terminal);
            }
        });
    }

    /// Shows the terminal on its machine's connection, once it is known how
    /// large it can be here.
    fn attach(&self, terminal: &Rc<Terminal>) {
        let state = self.state.borrow();
        if let Some(machine) = state.machine(&terminal.session.machine)
            && let Some(client) = &machine.client
            && (terminal.sized() || !machine.control)
        {
            terminal.attach(client, machine.generation);
        }
    }

    /// The first size counts at once, others when they last: a window that
    /// is being dragged has many.
    fn fit_soon(self: &Rc<Self>, pane: &Rc<SessionPane>) {
        if let Some(before) = pane.resizing.take() {
            before.remove();
        }
        if !pane.terminal.sized() {
            self.fit(pane);
            return;
        }
        let (app, back) = (Rc::downgrade(self), Rc::downgrade(pane));
        let source = glib::timeout_add_local_once(SETTLED, move || {
            if let (Some(app), Some(pane)) = (app.upgrade(), back.upgrade()) {
                pane.resizing.take();
                app.fit(&pane);
            }
        });
        pane.resizing.replace(Some(source));
    }

    fn fit(&self, pane: &SessionPane) {
        let (width, height) = pane.space.get();
        if width == 0 {
            return;
        }
        let terminal = pane.terminal();
        let control = self
            .state
            .borrow()
            .machine(&pane.session.machine)
            .is_some_and(|m| m.control);
        if control {
            terminal.fit(self.terminal_size(width, height, pane.chat.get()));
        }
        self.attach(&terminal);
    }

    /// How large a terminal is in a window of a size: as large as the window,
    /// or, for a conversation, as the popup's inside.
    pub(super) fn terminal_size(&self, width: i32, height: i32, chat: bool) -> mphant_term::Size {
        let (width, height) = if chat {
            talk::inside(width, height)
        } else {
            (width - 2 * INSET, height)
        };
        self.metrics.borrow().size(width, height)
    }

    fn show_session(
        self: &Rc<Self>,
        pane: &Rc<SessionPane>,
        window: &Window,
        chat: bool,
        keyed: bool,
    ) {
        let terminal = pane.terminal();
        let (chat, note, comes) = {
            let state = self.state.borrow();
            let machine = state.machine(&pane.session.machine);
            let session = machine.and_then(|m| m.session(&pane.session.session));
            if let Some(session) = session {
                terminal.set_name(&session.name);
            }
            let away = machine.and_then(away);
            let detached = || terminal.detached().filter(|_| machine.is_some());
            let (note, comes) = away.unwrap_or_else(|| (detached().unwrap_or_default(), false));
            (chat && session.is_some_and(|s| s.chat), note, comes)
        };
        let turns = terminal.set_follows(window.follows);
        // One the hub refused waits for its turn (`attach_again`).
        let generation = self
            .state
            .borrow()
            .machine(&pane.session.machine)
            .map_or(0, |m| m.generation);
        if !terminal.refused(generation) {
            self.attach(&terminal);
        }
        if pane.chat.replace(chat) != chat || turns {
            // What is on show from now on has its size at once.
            self.fit(pane);
        }
        // Moves between the two ways to show a session, and stays the same
        // terminal in both.
        let parent = pane.clip.parent();
        if chat {
            pane.stage.set_terminal(None);
            let rows = window.popup.as_ref().map(|popup| popup.rows);
            pane.rows.set(rows.map(|rows| {
                let first = rows.top as i32;
                (first, rows.bottom as i32 + 1 - first)
            }));
            self.set_grid(pane);
            self.show_conversation(pane, window, keyed);
        } else {
            if let Some(card) = parent.and_downcast::<gtk::Box>() {
                card.remove(&pane.clip);
            }
            pane.rows.set(None);
            self.set_grid(pane);
            if !window.frozen {
                pane.stage.set_cover(None);
            }
            pane.stage.set_terminal(Some(&pane.clip));
        }
        if window.frozen {
            let frozen = pane
                .frozen
                .borrow_mut()
                .get_or_insert_with(|| {
                    let text = self.new_text(window.id);
                    text.set_name(text_name(&window.view));
                    // Where the live terminal's text stood.
                    text.set_margin_start(INSET);
                    text.set_margin_end(INSET);
                    text
                })
                .clone();
            frozen.show(window, keyed);
            pane.stage.set_cover(Some(frozen.upcast_ref()));
        } else if pane.frozen.take().is_some() {
            pane.stage.set_cover(None);
        }
        // Its text takes its place, not its ground.
        pane.clip.set_opacity(if window.frozen { 0.0 } else { 1.0 });
        pane.note.show(&note, comes);
        pane.stage
            .set_note((!note.is_empty()).then_some(pane.note.root.upcast_ref()));
    }

    /// Where the terminal's cells are on screen, and which of them.
    fn set_grid(&self, pane: &SessionPane) {
        let metrics = self.metrics.borrow();
        let terminal = pane.terminal();
        let cursor = terminal.cursor();
        let composing = self.input.get().is_some_and(|input| input.composing());
        if pane.rows.get().is_some() {
            // The rows count from the top of the screen, not of the
            // scrollback.
            terminal.scroll_to_end();
        }
        pane.clip.set_grid(Grid {
            pixels: terminal.pixels(&metrics),
            cell: metrics.cell,
            rows: pane.rows.get(),
            cursor: if composing { cursor } else { (0, 0) },
        });
    }

    fn show_conversation(self: &Rc<Self>, pane: &Rc<SessionPane>, window: &Window, keyed: bool) {
        self.follow(&pane.session);
        let (talk, conversation) = pane.talk.get_or_init(|| {
            let conversation = self.new_conversation(pane.window, &pane.session, false);
            let talk = self.new_talk(pane.window, &conversation.root, &pane.clip);
            talk.set_images(self.thumbnails(&pane.session));
            (talk, conversation)
        });
        pane.stage.set_cover(Some(&talk.root));
        let mark = self
            .state
            .borrow()
            .session(&pane.session)
            .and_then(|(_, session)| session.agent.as_deref())
            .map(|harness| mphant_desk::icon::agent(Some(harness)));
        // On the standard keyboard the key that opens it closes it.
        let leaves = self.keys_of("terminal.leave");
        let leaves = Some(leaves).filter(|keys| !keys.is_empty());
        talk.show_leave(&leaves.unwrap_or_else(|| self.keys_of("agent.chat")));
        talk.show(window, mark.as_deref(), keyed);
        self.show_log(conversation, &pane.session, window, keyed);
    }

    /// Draws a session's conversation, or its steps, as far as it is read.
    fn show_log(
        &self,
        conversation: &Rc<Conversation>,
        session: &SessionRef,
        window: &Window,
        keyed: bool,
    ) {
        let state = self.state.borrow();
        let Some(machine) = state.machine(&session.machine) else {
            return;
        };
        let Some(log) = machine.chats.get(&session.session) else {
            return;
        };
        if let Some((_, of)) = state.session(session) {
            conversation.set_name(&of.name);
        }
        let running = self.turn_runs(session);
        let reading = window.focused && window.part == Part::Reading;
        set_class(&conversation.root, "keyed", keyed && reading);
        let desk = self.desk.borrow();
        let detail = |seq| desk.step_detail(session, seq);
        conversation.show(log, running, window, reading, &detail);
    }

    fn new_talk(
        self: &Rc<Self>,
        window: WindowId,
        messages: &impl IsA<gtk::Widget>,
        terminal: &impl IsA<gtk::Widget>,
    ) -> Rc<Talk> {
        let talk = Talk::new(messages, terminal);
        let weak = Rc::downgrade(self);
        talk.on_click(move |click| {
            if let Some(app) = weak.upgrade() {
                app.click(click);
            }
        });
        let weak = Rc::downgrade(self);
        talk.on_written(move |text, cursor| {
            if let Some(app) = weak.upgrade() {
                app.written(window, text, cursor);
            }
        });
        let weak = Rc::downgrade(self);
        talk.on_card_view(move |ask, ends| {
            if let Some(app) = weak.upgrade() {
                let changes = app.desk.borrow_mut().set_card_view(window, ask, ends);
                if changes {
                    app.show();
                }
            }
        });
        let weak = Rc::downgrade(self);
        talk.on_whole(move || {
            if let Some(app) = weak.upgrade() {
                app.run("card.dialog");
            }
        });
        let weak = Rc::downgrade(self);
        talk.on_files(move |files| {
            if let Some(app) = weak.upgrade() {
                app.give_files(window, files);
            }
        });
        let weak = Rc::downgrade(self);
        talk.on_image(move |picture| {
            if let Some(app) = weak.upgrade() {
                app.give_picture(window, picture);
            }
        });
        talk
    }

    fn new_conversation(
        self: &Rc<Self>,
        window: WindowId,
        session: &SessionRef,
        only_steps: bool,
    ) -> Rc<Conversation> {
        let (weak, of) = (Rc::downgrade(self), session.clone());
        let images = Images {
            whole: self.images(session),
            small: self.thumbnails(session),
        };
        Conversation::new(images, only_steps, move |act| {
            let Some(app) = weak.upgrade() else { return };
            match act {
                Act::Block { seq, fold } => app.click(Click::Block { window, seq, fold }),
                Act::Step(seq) => app.click(Click::Step {
                    window,
                    seq,
                    open: true,
                }),
                Act::Link(link) => app.open_link(window, &of, link),
                Act::File(path) => app.click(Click::Attachment { window, path }),
                Act::Follow(seq) => app.click(Click::Follow { window, seq }),
                Act::TakeBack(key) => app.click(Click::TakeBack { window, key }),
                Act::Select { seq, text } => app.click(Click::Select { window, seq, text }),
                Act::Say(words) => widgets::announce(&app.window, words),
                Act::Middle(seq) => {
                    app.desk.borrow_mut().scrolled(window, seq);
                    app.changed();
                }
            }
        })
    }

    /// The conversation or the steps on show in a window.
    pub(super) fn conversation(&self, window: WindowId) -> Option<Rc<Conversation>> {
        if let Some(Pane::Steps(_, _, steps)) = self.panes.borrow().get(&window) {
            return Some(steps.clone());
        }
        Some(self.session_pane(window)?.talk()?.1.clone())
    }

    /// The text on show in a window.
    pub(super) fn text(&self, window: WindowId) -> Option<TextView> {
        match self.panes.borrow().get(&window) {
            Some(Pane::Text(text) | Pane::Diagnosis(_, text)) => Some(text.clone()),
            Some(_) => None,
            None => self.session_pane(window)?.frozen.borrow().clone(),
        }
    }

    /// A link in a conversation: a file of the session and a page of its machine open in
    /// a window here, any other address in the browser.
    fn open_link(self: &Rc<Self>, window: WindowId, session: &SessionRef, link: &str) {
        let cwd = self
            .state
            .borrow()
            .session(session)
            .and_then(|(_, s)| s.cwd.clone());
        self.follow_soon(match file_link(link, cwd.as_deref()) {
            Some((path, line)) => Click::File { window, path, line },
            None => Click::Link {
                window,
                link: link.into(),
            },
        });
    }

    /// After the press on what it is in, which gives that the keyboard.
    fn follow_soon(self: &Rc<Self>, click: Click) {
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(app) = weak.upgrade() {
                app.click(click);
            }
        });
    }

    /// Pictures a message names in the session's folder, through its hub.
    /// One from the network stays a link: a message must not make this
    /// computer call anyone.
    pub(super) fn images(self: &Rc<Self>, session: &SessionRef) -> LoadImage {
        self.loads(session, |bytes| {
            gdk::Texture::from_bytes(&glib::Bytes::from_owned(bytes)).ok()
        })
    }

    /// The files that go with messages, as small as their tiles show them.
    /// Each is fetched once.
    fn thumbnails(self: &Rc<Self>, session: &SessionRef) -> LoadImage {
        let load = self.loads(session, thumbnail);
        let (weak, session) = (Rc::downgrade(self), session.clone());
        Rc::new(move |path: &str, done| {
            let Some(app) = weak.upgrade() else { return };
            let key = (session.clone(), path.to_owned());
            if let Some(known) = app.thumbnails.borrow().get(&key) {
                return done(Some(known.clone()));
            }
            let weak = weak.clone();
            load(
                path,
                Box::new(move |picture| {
                    if let (Some(app), Some(picture)) = (weak.upgrade(), &picture) {
                        app.thumbnails.borrow_mut().insert(key, picture.clone());
                    }
                    done(picture);
                }),
            );
        })
    }

    /// Fetches files through a session's hub; `read` makes the picture, away
    /// from the interface.
    fn loads(
        self: &Rc<Self>,
        session: &SessionRef,
        read: fn(Vec<u8>) -> Option<gdk::Texture>,
    ) -> LoadImage {
        let (weak, session) = (Rc::downgrade(self), session.clone());
        Rc::new(move |path: &str, done| {
            let client = weak.upgrade().and_then(|app| {
                let state = app.state.borrow();
                let client = state.machine(&session.machine)?.client.clone()?;
                Some((app.rt.clone(), client))
            });
            let (Some((rt, client)), false) = (client, path.contains("://")) else {
                done(None);
                return;
            };
            let loading = rt.spawn({
                let (session, path) = (session.session.clone(), path.to_owned());
                async move {
                    let bytes = client.download(session, path).await.ok()?.ok()?;
                    read(bytes)
                }
            });
            glib::spawn_future_local(async move {
                done(loading.await.ok().flatten());
            });
        })
    }

    /// Reads a session's conversation, unless it is there or on its way.
    fn follow(self: &Rc<Self>, session: &SessionRef) {
        let generation = {
            let mut state = self.state.borrow_mut();
            let Some(machine) = state.machine_mut(&session.machine) else {
                return;
            };
            if !machine.follow(&session.session) {
                return;
            }
            machine.generation
        };
        let command = Command::SessionChat {
            session: session.session.clone(),
            limit: MESSAGES,
        };
        let of = session.clone();
        self.call(&session.machine, command, move |app, answer| {
            if let Some(log) = app
                .state
                .borrow_mut()
                .machine_mut(&of.machine)
                .and_then(|m| m.chats.get_mut(&of.session))
                .filter(|log| log.generation == generation)
            {
                match answer {
                    Ok(ServerMessage::SessionHistory { mut messages, .. }) => {
                        for message in &mut messages {
                            app.number(&of, message);
                        }
                        log.finish_loading(messages);
                    }
                    Ok(_) => log.finish_loading(Vec::new()),
                    Err(why) => log.fail_loading(why),
                }
            }
            app.chat_changed(&of);
        });
    }

    /// The desk's cursor walks through what the conversation is now. It gets
    /// only what is another than before.
    pub(super) fn chat_changed(self: &Rc<Self>, session: &SessionRef) {
        let (same, blocks) = {
            let state = self.state.borrow();
            let machine = state.machine(&session.machine);
            let Some(log) = machine.and_then(|m| m.chats.get(&session.session)) else {
                return;
            };
            let running = self.turn_runs(session);
            let mut handed = self.handed.borrow_mut();
            let told = handed.entry(session.clone()).or_default();
            let Some((same, blocks)) = log.tell(told, running) else {
                drop((handed, state));
                // That it was read, or could not be, is drawn all the same.
                return self.changed();
            };
            (same as u32, blocks)
        };
        let response = self.desk.borrow_mut().set_blocks(session, same, blocks);
        self.respond(response);
    }

    /// What the user said names other sessions by the numbers they have here.
    pub(super) fn number(&self, session: &SessionRef, message: &mut ChatMessage) {
        if message.role == Role::User
            && let Cow::Owned(text) = self.desk.borrow().numbered(session, &message.text)
        {
            message.text = text;
        }
    }

    /// The last turn of a conversation goes on, a subagent's too: its agent
    /// works, or waits for an answer.
    fn turn_runs(&self, conversation: &SessionRef) -> bool {
        let state = self.state.borrow();
        let session = state.session(conversation).map(|(_, session)| session);
        session.is_some_and(|session| session.status == SessionStatus::Blocked)
            || self.desk.borrow().works(conversation)
    }

    /// A conversation's last turn folds when the agent stops, and opens when it
    /// goes on: the desk hears of it.
    pub(super) fn turns_over(self: &Rc<Self>, shown: &Shown) {
        for window in &shown.windows {
            let Some(session) = conversation_of(window) else {
                continue;
            };
            let handed = self.handed.borrow();
            let runs = self.turn_runs(&session);
            let is_other = handed.get(&session).is_some_and(|h| h.running != runs);
            drop(handed);
            if is_other {
                let weak = Rc::downgrade(self);
                glib::idle_add_local_full(glib::Priority::HIGH, move || {
                    if let Some(app) = weak.upgrade() {
                        app.chat_changed(&session);
                    }
                    glib::ControlFlow::Break
                });
            }
        }
    }

    /// Where the windows and the lines between them stand, by their widgets.
    pub(super) fn places(self: &Rc<Self>, shown: &Shown) -> Vec<(gtk::Widget, Rect)> {
        let panes = self.panes.borrow();
        let mut places: Vec<(gtk::Widget, Rect)> = shown
            .windows
            .iter()
            .filter_map(|window| {
                if let Some(page) = self.page_place(window) {
                    return Some((page, window.frame));
                }
                let widget = match (session_of(window), panes.get(&window.id)) {
                    (Some(session), _) => {
                        self.kept_pane(window.id, session)?.stage.clone().upcast()
                    }
                    (None, Some(Pane::Text(text))) => text.clone().upcast(),
                    (None, Some(Pane::Diagnosis(all, _))) => all.clone().upcast(),
                    (None, Some(Pane::Empty(empty))) => empty.root.clone(),
                    (None, Some(Pane::Starting(talk))) => talk.root.clone(),
                    (None, Some(Pane::Steps(_, _, steps))) => steps.root.clone().upcast(),
                    (None, Some(Pane::Picture(around, _))) => around.clone(),
                    (None, None) => return None,
                };
                Some((widget, window.frame))
            })
            .collect();
        let heads = self.heads.borrow();
        places.extend(shown.windows.iter().filter_map(|window| {
            let (_, head) = heads.iter().find(|(id, _)| *id == window.id)?;
            Some((head.root.clone(), window.head.as_ref()?.frame))
        }));
        let mut lines = self.dividers.borrow_mut();
        lines.retain(|(id, _)| shown.dividers.iter().any(|d| d.id == *id));
        for divider in &shown.dividers {
            let known = lines.iter().find(|(id, _)| *id == divider.id);
            let line = known.map(|(_, line)| line.clone()).unwrap_or_else(|| {
                let line = self.new_divider(divider);
                lines.push((divider.id, line.clone()));
                line
            });
            places.push((line, handle(divider)));
        }
        places.extend(self.pages_off_show(shown));
        places
    }

    /// The line between two windows, with room around it to take hold of.
    fn new_divider(self: &Rc<Self>, divider: &Divider) -> gtk::Widget {
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        line.add_css_class("divider");
        line.add_css_class(if divider.upright { "upright" } else { "level" });
        line.set_cursor_from_name(Some(if divider.upright {
            "col-resize"
        } else {
            "row-resize"
        }));
        let rule = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        rule.add_css_class("rule");
        rule.set_hexpand(!divider.upright);
        rule.set_vexpand(divider.upright);
        if divider.upright {
            rule.set_halign(gtk::Align::Center);
            rule.set_hexpand(true);
        } else {
            rule.set_valign(gtk::Align::Center);
            rule.set_vexpand(true);
        }
        line.append(&rule);
        let id = divider.id;
        let drag = gtk::GestureDrag::new();
        let weak = Rc::downgrade(self);
        drag.connect_drag_update(move |drag, dx, dy| {
            let Some(app) = weak.upgrade() else { return };
            let area = &app.ui().area;
            let place = drag
                .start_point()
                .zip(drag.widget())
                .and_then(|(start, line)| {
                    let at =
                        gtk::graphene::Point::new((start.0 + dx) as f32, (start.1 + dy) as f32);
                    line.compute_point(area, &at)
                });
            let known = app.shown.borrow().as_ref().and_then(|shown| {
                let divider = shown.dividers.iter().find(|d| d.id == id)?;
                Some((divider.upright, divider.area))
            });
            let (Some(place), Some((upright, area))) = (place, known) else {
                return;
            };
            let ratio = if upright {
                (f64::from(place.x()) - area.x) / area.width
            } else {
                (f64::from(place.y()) - area.y) / area.height
            };
            app.click(Click::Divider { id, ratio });
        });
        line.add_controller(drag);
        let twice = gtk::GestureClick::new();
        let weak = Rc::downgrade(self);
        twice.connect_pressed(move |_, presses, _, _| {
            if presses == 2
                && let Some(app) = weak.upgrade()
            {
                app.click(Click::Equalize);
            }
        });
        line.add_controller(twice);
        line.upcast()
    }

    /// Terminals another device sized while the user was there take this
    /// one's size again.
    pub(super) fn claim_terminals(&self) {
        let shown = self.shown.borrow();
        for window in shown.iter().flat_map(|shown| &shown.windows) {
            if let Some(session) = session_of(window)
                && let Some(pane) = self.kept_pane(window.id, session)
            {
                pane.terminal().claim();
            }
        }
    }

    pub(super) fn use_colors(&self) {
        for pane in self.sessions.borrow().iter() {
            pane.terminal
                .set_colors(&self.colors.borrow(), self.opacity.get() >= 1.0);
        }
    }

    /// The font is another one.
    pub(super) fn use_metrics(&self) {
        let metrics = self.metrics.borrow();
        let set = |text: &TextView| {
            text.set_metrics(
                &metrics.manner.font,
                metrics.cell.0.into(),
                metrics.cell.1.into(),
            );
        };
        for pane in self.panes.borrow().values() {
            if let Pane::Text(text) | Pane::Diagnosis(_, text) = pane {
                set(text);
            }
        }
        for pane in self.sessions.borrow().iter() {
            pane.terminal().set_metrics(&metrics);
            if let Some(text) = &*pane.frozen.borrow() {
                set(text);
            }
            self.fit(pane);
        }
    }

    /// Puts what is being composed at the cursor of the terminal it goes
    /// to, and the list of candidates beside it.
    pub(super) fn place_preedit(&self) {
        let Some(input) = self.input.get() else {
            return;
        };
        if let Some(setup) = &*self.setup.borrow() {
            let cursor = setup.place(self, input.preedit.upcast_ref(), input.composing());
            return input.set_cursor(&cursor);
        }
        let window = self.shown.borrow().as_ref().and_then(|shown| {
            let window = shown.windows.iter().find(|w| w.focused)?;
            Some(window.id)
        });
        let pane = window.and_then(|window| self.session_pane(window));
        let preedit: &gtk::Widget = input.preedit.upcast_ref();
        for other in self.sessions.borrow().iter() {
            if pane.as_ref().is_none_or(|pane| !Rc::ptr_eq(pane, other)) {
                other.clip.set_preedit(None);
            }
        }
        if let Some(pane) = pane {
            self.set_grid(&pane);
            pane.clip.set_preedit(Some(preedit));
            input.set_cursor(&pane.clip.cursor());
        }
    }
}

/// Whether the keyboard is in a window: not in the sidebar, nor in anything
/// that is typed or asked over them.
fn has_keys(shown: &Shown) -> bool {
    !shown.sidebar.focused
        && shown.picker.is_none()
        && shown.prompt.is_none()
        && shown.sheet.is_none()
}

/// Whether the app shows a file as a picture, by its name.
pub(super) fn is_picture(path: &str) -> bool {
    let known = [".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp", ".avif"];
    let path = path.to_lowercase();
    known.iter().any(|end| path.ends_with(end))
}

/// A picture no larger than a tile on a screen with two pixels a point.
fn thumbnail(bytes: Vec<u8>) -> Option<gdk::Texture> {
    use gtk::gdk_pixbuf::Pixbuf;
    use gtk::gio;
    let bytes = glib::Bytes::from_owned(bytes);
    let file = gio::MemoryInputStream::from_bytes(&bytes);
    let small = Pixbuf::from_stream_at_scale(&file, -1, 112, true, gio::Cancellable::NONE).ok()?;
    let small = small.apply_embedded_orientation().unwrap_or(small);
    let format = if small.has_alpha() {
        gdk::MemoryFormat::R8g8b8a8
    } else {
        gdk::MemoryFormat::R8g8b8
    };
    let rows = small.rowstride() as usize;
    let pixels = small.read_pixel_bytes();
    let texture = gdk::MemoryTexture::new(small.width(), small.height(), format, &pixels, rows);
    Some(texture.upcast())
}

/// The session whose terminal a window shows.
fn session_of(window: &Window) -> Option<&SessionRef> {
    match &window.view {
        View::Session { session, .. } => Some(session),
        _ => None,
    }
}

/// The conversation a window shows, or the steps of.
fn conversation_of(window: &Window) -> Option<SessionRef> {
    match &window.view {
        View::Session { session, .. } | View::Execution { session } => Some(session.clone()),
        View::Subagent { session, id } => Some(session.subagent(id)),
        _ => None,
    }
}

/// Why a machine is not reached, and whether it is in a moment.
pub(super) fn away(machine: &Machine) -> Option<(String, bool)> {
    let why = match &machine.state {
        ConnState::Connected => return None,
        ConnState::Connecting => tr("Connecting", "接続しています").to_owned(),
        ConnState::Outdated(why) | ConnState::Untrusted(why) => why.clone(),
        _ => machine.needs().unwrap_or_else(|| machine.reconnecting()),
    };
    Some((why, machine.state == ConnState::Connecting))
}

/// What a window is the text of, for a screen reader.
fn text_name(view: &View) -> &str {
    match view {
        View::File { path, .. } => path,
        View::Files { path, .. } if !path.is_empty() => path,
        View::Files { .. } => tr("Files", "ファイル"),
        View::Diff { .. } => tr("Changes", "変更"),
        View::Subagents { .. } => tr("Subagents", "サブエージェント"),
        View::Diagnosis { .. } => tr("Diagnostics", "診断"),
        View::Help => tr("Keys", "キーの一覧"),
        View::Overview => tr("Overview", "一覧"),
        View::Page { .. } => tr("Page", "ページ"),
        View::Session { .. } | View::Subagent { .. } | View::Execution { .. } | View::Empty => {
            tr("Text of the terminal", "ターミナルのテキスト")
        }
    }
}

/// Where the pointer takes hold of a divider.
fn handle(divider: &Divider) -> Rect {
    const AROUND: f64 = 4.0;
    let line = divider.frame;
    if divider.upright {
        Rect {
            x: line.x - AROUND,
            width: line.width + 2.0 * AROUND,
            ..line
        }
    } else {
        Rect {
            y: line.y - AROUND,
            height: line.height + 2.0 * AROUND,
            ..line
        }
    }
}

/// What the hub says of a terminal, as the desk takes it.
fn info(state: mphant_protocol::TerminalState) -> TerminalInfo {
    use mphant_protocol::Typing;
    TerminalInfo {
        typing: match state.typing {
            Typing::Shell => mphant_desk::Typing::Shell,
            Typing::Plain => mphant_desk::Typing::Plain,
            Typing::Insert => mphant_desk::Typing::Insert,
            Typing::Normal => mphant_desk::Typing::Normal,
            Typing::Program => mphant_desk::Typing::Program,
        },
        cols: state.cols.into(),
        rows: state.rows.into(),
        input: state.input.map(|input| InputArea {
            top: input.top.into(),
            bottom: input.bottom.into(),
            open: input.open,
            dialog: input.dialog,
        }),
        agent: state.agent.map(|agent| AgentField {
            rest: mphant_client::context::rest(agent.about.clone()),
            text: agent.text,
            about: agent.about,
            activity: agent.activity,
        }),
        starting: state.starting,
    }
}
