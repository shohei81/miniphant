//! The app: its state, the window, and every action the user can take. The
//! screens are built in their own modules and redrawn from here when the
//! state they show changes.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use gtk::{gio, glib};
use mphant_client::check::{Checked, Unreached};
use mphant_client::{Client, Connection, Status};
use mphant_protocol::{Approval, Command, PairingLink, ServerMessage};

use crate::call::Call;
use crate::hub::{self, Envelope, Event, Forward};
use crate::model::{BotRef, ConnState, InboxItem, Machine, MachineId, SessionRef, Tab, Theme};
use crate::notify::{self, Target};
use crate::sidepane::SidePane;
use crate::{
    browser, chat, inbox, localhub, newsession, session, settings, sheets, sidebar, store, widgets,
};

/// The pages of the settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsPage {
    General,
    Voice,
    Devices,
}

impl SettingsPage {
    pub const ALL: [SettingsPage; 3] = [
        SettingsPage::General,
        SettingsPage::Voice,
        SettingsPage::Devices,
    ];

    pub fn title(self) -> &'static str {
        match self {
            SettingsPage::General => "General",
            SettingsPage::Voice => "Voice",
            SettingsPage::Devices => "Devices",
        }
    }
}

pub struct State {
    pub machines: Vec<Machine>,
    pub tab: Tab,
    /// The session the Sessions tab shows.
    pub session: Option<SessionRef>,
    /// The bot the Bots tab shows.
    pub bot: Option<BotRef>,
    /// The entry of the inbox its list points at.
    pub inbox_focus: Option<InboxItem>,
    pub theme: Theme,
    /// The width the user dragged the sidebar to, within its bounds.
    pub sidebar_width: i32,
    /// Each session's right pane, as the user left it.
    pub side_panes: HashMap<SessionRef, SidePane>,
    /// The session whose right pane fills the window, hiding the centre.
    pub filled_pane: Option<SessionRef>,
    /// Folded by the user.
    pub sidebar_folded: bool,
    /// Opened by the user while the window is too narrow for it by default.
    pub sidebar_opened_narrow: bool,
    /// Approvals whose decision is on its way to the hub.
    pub deciding: HashSet<(MachineId, u64)>,
    /// The voice call under way; there is one microphone, so one call.
    pub call: Option<Call>,
    /// True while the Sessions tab shows a new session, with nothing said
    /// in it yet, in the place of a session.
    pub new_session: bool,
    /// The settings page on show; `None` while the settings are closed.
    pub settings: Option<SettingsPage>,
    /// The page the settings were last on, where they open again.
    pub last_settings: SettingsPage,
    /// The machine the Voice page is about.
    pub voice_machine: Option<MachineId>,
    /// True when a call the hub has no voice model for led to the Voice page.
    pub voice_for_call: bool,
    /// The bot's browser on show, in its chat.
    pub browser: Option<browser::Watch>,
    /// First messages new sessions did not take yet.
    pub unsent: HashMap<SessionRef, crate::model::Unsent>,
}

impl State {
    pub fn machine(&self, id: &str) -> Option<&Machine> {
        self.machines.iter().find(|m| m.id == id)
    }

    pub fn machine_mut(&mut self, id: &str) -> Option<&mut Machine> {
        self.machines.iter_mut().find(|m| m.id == id)
    }

    /// Who asks for an approval: the bot's title, or a device paired with the hub.
    pub fn asker(&self, machine: &Machine, approval: &Approval) -> String {
        match &approval.bot {
            Some(bot) => machine
                .bot(bot)
                .map(|b| b.title.clone())
                .unwrap_or_else(|| bot.clone()),
            None => "A device".to_owned(),
        }
    }

    /// Sessions that wait for an answer, on every machine.
    pub fn waiting(&self) -> Vec<(&Machine, &mphant_protocol::Session)> {
        self.machines
            .iter()
            .flat_map(|m| {
                m.sessions
                    .iter()
                    .filter(|s| s.status == "blocked")
                    .map(move |s| (m, s))
            })
            .collect()
    }

    pub fn approvals(&self) -> Vec<(&Machine, &Approval)> {
        self.machines
            .iter()
            .flat_map(|m| m.approvals.iter().map(move |a| (m, a)))
            .collect()
    }

    pub fn inbox_count(&self) -> usize {
        self.waiting().len() + self.approvals().len()
    }

    /// True while nothing has been made yet: a hub is reached, and no
    /// machine has a bot or a session.
    pub fn is_new(&self) -> bool {
        self.machines.iter().any(Machine::connected)
            && self
                .machines
                .iter()
                .all(|m| m.bots.is_empty() && m.sessions.is_empty())
    }

    /// The machine of the selected session or bot.
    pub fn selected_machine(&self) -> Option<&Machine> {
        match self.tab {
            Tab::Sessions => self.session.as_ref().and_then(|r| self.machine(&r.machine)),
            Tab::Bots => self.bot.as_ref().and_then(|r| self.machine(&r.machine)),
            Tab::Inbox => None,
        }
    }
}

/// What the pane beside the sidebar shows. A new key builds a new page; the
/// same key updates the page in place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaneKey {
    Inbox,
    Session {
        session: SessionRef,
        local: bool,
    },
    Bot(BotRef),
    Stopped(MachineId),
    Connecting(MachineId),
    NoMachines,
    New,
    /// A machine this device may make bots on has none yet.
    NoBots,
    /// A session with nothing said yet.
    NewSession,
    Note(String),
}

enum Page {
    Inbox(Rc<inbox::InboxPage>),
    Session(Rc<session::SessionPage>),
    Bot(Rc<chat::ChatPage>),
    Other,
}

struct Ui {
    overlay: gtk::Overlay,
    split: gtk::Paned,
    sidebar: Rc<sidebar::Sidebar>,
    pane: gtk::Box,
    key: Option<PaneKey>,
    page: Page,
    settings: Option<Rc<settings::Settings>>,
}

const SIDEBAR: u8 = 1;
const PANE: u8 = 2;
const SETTINGS: u8 = 4;
const EVERYTHING: u8 = SIDEBAR | PANE | SETTINGS;

pub struct App {
    pub app: adw::Application,
    pub window: adw::ApplicationWindow,
    pub rt: tokio::runtime::Handle,
    events: async_channel::Sender<Envelope>,
    pub state: RefCell<State>,
    ui: RefCell<Option<Ui>>,
    dirty: Cell<u8>,
    refresh_queued: Cell<bool>,
    generations: Cell<u64>,
}

impl App {
    pub fn new(app: &adw::Application, rt: tokio::runtime::Handle) -> Rc<Self> {
        let saved = store::load();
        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("Miniphant")
            .default_width(1180)
            .default_height(760)
            .width_request(760)
            .height_request(480)
            .build();
        let (events, received) = async_channel::unbounded();
        let machines = saved
            .machines
            .iter()
            .map(|r| {
                let mut machine = Machine::new(r.id.clone(), r.name.clone());
                machine.relay = r.relay.clone();
                machine.folders = r.folders.clone();
                machine
            })
            .collect();
        let this = Rc::new(Self {
            app: app.clone(),
            window,
            rt,
            events,
            state: RefCell::new(State {
                machines,
                tab: saved.tab,
                session: saved.session.clone(),
                bot: saved.bot.clone(),
                inbox_focus: None,
                theme: saved.theme,
                sidebar_width: sidebar::width(saved.sidebar_width.unwrap_or(sidebar::DEFAULT)),
                side_panes: saved.side_panes.iter().cloned().collect(),
                filled_pane: None,
                sidebar_folded: false,
                sidebar_opened_narrow: false,
                deciding: HashSet::new(),
                call: None,
                new_session: false,
                settings: None,
                last_settings: SettingsPage::General,
                voice_machine: None,
                voice_for_call: false,
                browser: None,
                unsent: HashMap::new(),
            }),
            ui: RefCell::new(None),
            dirty: Cell::new(0),
            refresh_queued: Cell::new(false),
            generations: Cell::new(0),
        });
        this.apply_theme();
        this.build();
        this.lay_out_sidebar();
        crate::actions::install(&this);
        // Events from every hub, applied in order on the main loop.
        let weak = Rc::downgrade(&this);
        glib::spawn_future_local(async move {
            while let Ok(envelope) = received.recv().await {
                let Some(app) = weak.upgrade() else { return };
                app.handle(envelope);
            }
        });
        for record in saved.machines {
            this.load_link(record.id);
        }
        // A connection waiting out its backoff tries again when the
        // network comes back.
        let weak = Rc::downgrade(&this);
        gio::NetworkMonitor::default().connect_network_changed(move |_, available| {
            if available && let Some(app) = weak.upgrade() {
                app.reconnect_all();
            }
        });
        this.mark(EVERYTHING);
        this
    }

    fn build(self: &Rc<Self>) {
        let sidebar = sidebar::Sidebar::new(self);
        let pane = widgets::vbox(0);
        pane.set_hexpand(true);
        let main = gtk::Paned::new(gtk::Orientation::Horizontal);
        main.add_css_class("sidebar-split");
        main.set_start_child(Some(&sidebar.root));
        main.set_end_child(Some(&pane));
        main.set_resize_start_child(false);
        main.set_shrink_start_child(false);
        main.set_shrink_end_child(false);
        let weak = Rc::downgrade(self);
        main.connect_position_notify(move |split| {
            if let Some(app) = weak.upgrade() {
                app.sidebar_dragged(split);
            }
        });
        let weak = Rc::downgrade(self);
        self.window.connect_default_width_notify(move |_| {
            if let Some(app) = weak.upgrade() {
                app.lay_out_sidebar();
            }
        });
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&main));
        self.window.set_content(Some(&overlay));
        *self.ui.borrow_mut() = Some(Ui {
            overlay,
            split: main.clone(),
            sidebar,
            pane,
            key: None,
            page: Page::Other,
            settings: None,
        });
        let weak = Rc::downgrade(self);
        self.window.connect_is_active_notify(move |window| {
            // What arrived while the window was away is seen now.
            if window.is_active()
                && let Some(app) = weak.upgrade()
            {
                app.withdraw_shown();
                // A chat at its end is seen now: other devices hear of it.
                app.pane_changed();
            }
        });
    }

    pub fn present(&self) {
        self.window.present();
    }

    // MARK: - Redrawing

    fn mark(self: &Rc<Self>, what: u8) {
        self.dirty.set(self.dirty.get() | what);
        if self.refresh_queued.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(app) = weak.upgrade() {
                app.refresh_queued.set(false);
                app.refresh();
            }
        });
    }

    /// Everything that shows the state is drawn again on the next idle.
    pub fn changed(self: &Rc<Self>) {
        self.mark(EVERYTHING);
    }

    pub fn pane_changed(self: &Rc<Self>) {
        self.mark(PANE);
    }

    fn refresh(self: &Rc<Self>) {
        let dirty = self.dirty.replace(0);
        let (sidebar, settings) = {
            let ui = self.ui.borrow();
            let ui = ui.as_ref().expect("built");
            (ui.sidebar.clone(), ui.settings.clone())
        };
        if dirty & SIDEBAR != 0 {
            sidebar.update(self);
        }
        if dirty & PANE != 0 {
            self.update_pane();
        }
        if dirty & SETTINGS != 0
            && let Some(settings) = settings
        {
            settings.update(self);
        }
        self.update_settings_visibility();
    }

    pub fn pane_key(&self) -> PaneKey {
        let state = self.state.borrow();
        let nothing = |text: &str| {
            if state.machines.is_empty() {
                PaneKey::NoMachines
            } else if state.tab != Tab::Inbox && state.is_new() {
                PaneKey::New
            } else {
                PaneKey::Note(text.to_owned())
            }
        };
        match state.tab {
            Tab::Inbox => PaneKey::Inbox,
            Tab::Sessions if state.new_session => PaneKey::NewSession,
            Tab::Sessions => {
                let Some(r) = &state.session else {
                    return nothing("No session selected");
                };
                let Some(machine) = state.machine(&r.machine) else {
                    return nothing("No session selected");
                };
                if machine.is_stopped() {
                    PaneKey::Stopped(machine.id.clone())
                } else if machine.session(&r.session).is_some() {
                    PaneKey::Session {
                        session: r.clone(),
                        local: machine.is_local() && machine.control,
                    }
                } else if !machine.herdr_online {
                    PaneKey::Note(format!("herdr is not running on “{}”", machine.name()))
                } else if machine.connected() {
                    PaneKey::Note("This session has ended".to_owned())
                } else {
                    PaneKey::Connecting(machine.id.clone())
                }
            }
            Tab::Bots => {
                let Some(r) = &state.bot else {
                    let none = state
                        .machines
                        .iter()
                        .any(|m| m.connected() && m.control && m.bots.is_empty());
                    if none && !state.is_new() {
                        return PaneKey::NoBots;
                    }
                    return nothing("No bot selected");
                };
                let Some(machine) = state.machine(&r.machine) else {
                    return nothing("No bot selected");
                };
                if machine.is_stopped() {
                    PaneKey::Stopped(machine.id.clone())
                } else if machine.bot(&r.bot).is_some() {
                    PaneKey::Bot(r.clone())
                } else if machine.connected() {
                    PaneKey::Note("This bot was removed".to_owned())
                } else {
                    PaneKey::Connecting(machine.id.clone())
                }
            }
        }
    }

    fn update_pane(self: &Rc<Self>) {
        let key = self.pane_key();
        let current = {
            let ui = self.ui.borrow();
            let ui = ui.as_ref().expect("built");
            if ui.key.as_ref() == Some(&key) {
                match &ui.page {
                    Page::Inbox(page) => Some(Page::Inbox(page.clone())),
                    Page::Session(page) => Some(Page::Session(page.clone())),
                    Page::Bot(page) => Some(Page::Bot(page.clone())),
                    Page::Other => Some(Page::Other),
                }
            } else {
                None
            }
        };
        match current {
            Some(Page::Inbox(page)) => page.update(self),
            Some(Page::Session(page)) => page.update(self),
            Some(Page::Bot(page)) => {
                page.update(self);
                page.report_seen();
            }
            Some(Page::Other) => {
                // A note about a machine says what it says now.
                if matches!(key, PaneKey::Stopped(_) | PaneKey::Connecting(_)) {
                    self.replace_page(key);
                }
            }
            None => self.replace_page(key),
        }
    }

    /// The search of what the pane shows: 0 opens it, 1 and -1 go on to
    /// the match before or after.
    pub fn find(self: &Rc<Self>, step: i32) {
        let page = {
            let ui = self.ui.borrow();
            match &ui.as_ref().expect("built").page {
                Page::Bot(page) => Some(Page::Bot(page.clone())),
                Page::Session(page) => Some(Page::Session(page.clone())),
                _ => None,
            }
        };
        match page {
            Some(Page::Bot(page)) => page.find(step),
            Some(Page::Session(page)) => page.find(step),
            _ => {}
        }
    }

    fn replace_page(self: &Rc<Self>, key: PaneKey) {
        // A browser is shown in its bot's chat only.
        let watched = self.state.borrow().browser.as_ref().map(|w| w.bot.clone());
        if watched.is_some_and(|bot| key != PaneKey::Bot(bot)) {
            browser::leave(self);
        }
        let (widget, page): (gtk::Widget, Page) = match &key {
            PaneKey::Inbox => {
                let page = inbox::InboxPage::new(self);
                (page.root.clone().upcast(), Page::Inbox(page))
            }
            PaneKey::Session { session, local } => {
                let page = session::SessionPage::new(self, session, *local);
                (page.root.clone().upcast(), Page::Session(page))
            }
            PaneKey::Bot(bot) => {
                let page = chat::ChatPage::new(self, bot);
                (page.root.clone().upcast(), Page::Bot(page))
            }
            PaneKey::Stopped(machine) => (self.stopped_page(machine), Page::Other),
            PaneKey::Connecting(machine) => (self.connecting_page(machine), Page::Other),
            PaneKey::NewSession => (newsession::page(self), Page::Other),
            PaneKey::NoMachines => {
                // With a hub on this computer, this app pairs with it by itself.
                let local = localhub::mphd().is_some() && localhub::address().is_some();
                let add = widgets::pill(
                    "Add machine",
                    if local {
                        widgets::Pill::Plain
                    } else {
                        widgets::Pill::Primary
                    },
                );
                add.set_action_name(Some("win.add-machine"));
                let note = if local {
                    let note =
                        widgets::empty_note("No machines yet. A hub runs on this computer.", None);
                    let buttons = widgets::hbox(8);
                    buttons.set_halign(gtk::Align::Center);
                    let here =
                        widgets::pill("Use the hub on this computer", widgets::Pill::Primary);
                    let weak = Rc::downgrade(self);
                    here.connect_clicked(move |button| {
                        if let Some(app) = weak.upgrade() {
                            button.set_sensitive(false);
                            app.pair_local();
                        }
                    });
                    buttons.append(&add);
                    buttons.append(&here);
                    note.append(&buttons);
                    note
                } else {
                    widgets::empty_note(
                        "No machines yet. Pair one with the link “mphd pair” prints on it.",
                        Some(add),
                    )
                };
                (self.note_page(note), Page::Other)
            }
            PaneKey::New => {
                let new = widgets::pill("New bot", widgets::Pill::Primary);
                new.set_action_name(Some("win.new-bot"));
                let note = widgets::empty_note(
                    "Nothing here yet. Make a bot to talk to, or start a coding agent in herdr on a paired machine and it shows under Sessions.",
                    Some(new),
                );
                (self.note_page(note), Page::Other)
            }
            PaneKey::NoBots => {
                let new = widgets::pill("New bot", widgets::Pill::Primary);
                new.set_action_name(Some("win.new-bot"));
                let note = widgets::empty_note(
                    "No bots yet. A bot helps with mail, the calendar, errands or research, and does some of it by itself.",
                    Some(new),
                );
                (self.note_page(note), Page::Other)
            }
            PaneKey::Note(text) => (self.note_page(widgets::empty_note(text, None)), Page::Other),
        };
        let mut ui = self.ui.borrow_mut();
        let ui = ui.as_mut().expect("built");
        widgets::clear(&ui.pane);
        ui.pane.append(&widget);
        ui.key = Some(key);
        ui.page = page;
    }

    /// Draws the newest picture of the browser in the chat that shows it;
    /// false when no chat on screen does.
    pub fn show_browser_frame(self: &Rc<Self>) -> bool {
        let page = match &self.ui.borrow().as_ref().expect("built").page {
            Page::Bot(page) => page.clone(),
            _ => return false,
        };
        page.update_browser(self)
    }

    /// A pane with nothing but a note under an empty strip, which carries
    /// the window's buttons.
    fn note_page(&self, note: gtk::Box) -> gtk::Widget {
        let page = widgets::vbox(0);
        page.append(&widgets::pane_header("", "", &[]));
        page.append(&note);
        page.upcast()
    }

    fn connecting_page(&self, id: &str) -> gtk::Widget {
        let state = self.state.borrow();
        let Some(machine) = state.machine(id) else {
            return self.note_page(widgets::empty_note("", None));
        };
        let note = widgets::vbox(8);
        note.set_valign(gtk::Align::Center);
        note.set_halign(gtk::Align::Center);
        note.set_vexpand(true);
        note.append(&widgets::loading_line(&format!(
            "Connecting to “{}”",
            machine.name()
        )));
        if let ConnState::Retrying(reason) = &machine.state {
            let line = widgets::error_line(reason);
            line.set_max_width_chars(60);
            note.append(&line);
        }
        self.note_page(note)
    }

    /// Why a machine's hub connection ended for good, and what to do.
    fn stopped_page(&self, id: &str) -> gtk::Widget {
        let state = self.state.borrow();
        let Some(machine) = state.machine(id) else {
            return self.note_page(widgets::empty_note("", None));
        };
        let name = machine.name();
        let pair_again = || {
            let button = widgets::pill("Pair again", widgets::Pill::Primary);
            button.set_action_name(Some("win.pair-again"));
            button.set_action_target_value(Some(&id.to_variant()));
            button
        };
        let note = match &machine.state {
            // No button here on purpose: pairing again without checking the
            // hub would accept whatever answered in its place.
            ConnState::Untrusted(reason) => {
                let note = widgets::vbox(8);
                note.set_valign(gtk::Align::Center);
                note.set_halign(gtk::Align::Center);
                note.set_vexpand(true);
                let error =
                    widgets::error_line(&format!("“{name}” is not the hub you paired with"));
                error.set_xalign(0.5);
                note.append(&error);
                let explanation = widgets::text(
                    &format!(
                        "The hub's certificate is not the one from the pairing link: its identity was reset, or something sits between this computer and the hub. Check the hub on its machine first. Only if you reset it yourself, pair again from the machine's menu in the sidebar.\n\n{reason}"
                    ),
                    &["body", "detail"],
                );
                explanation.set_justify(gtk::Justification::Center);
                explanation.set_max_width_chars(60);
                note.append(&explanation);
                note
            }
            ConnState::Rejected => widgets::empty_note(
                "The hub no longer knows this device, for example after “mphd revoke”",
                Some(pair_again()),
            ),
            ConnState::LinkMissing(why) => {
                let text = match why {
                    Some(why) => format!("The pairing link for “{name}” could not be read. {why}"),
                    None => format!("The pairing link for “{name}” is missing from the keyring"),
                };
                widgets::empty_note(&text, Some(pair_again()))
            }
            _ => widgets::empty_note("", None),
        };
        self.note_page(note)
    }

    /// Whether the user looks at `target` right now.
    pub fn is_in_front(&self, target: &Target) -> bool {
        if !self.window.is_active() || self.state.borrow().settings.is_some() {
            return false;
        }
        let key = self.pane_key();
        match (target, &key) {
            (Target::Session(r), PaneKey::Session { session, .. }) => r == session,
            (Target::Bot(r), PaneKey::Bot(bot)) => r == bot,
            (Target::Notice(machine, _, Some(from)), PaneKey::Bot(bot)) => {
                &bot.machine == machine && &bot.bot == from
            }
            (Target::Approval(..), PaneKey::Inbox) => true,
            (Target::Approval(machine, id), PaneKey::Bot(bot)) => {
                let state = self.state.borrow();
                state
                    .machine(machine)
                    .and_then(|m| m.approvals.iter().find(|a| a.id == *id))
                    .and_then(|a| a.bot.as_ref())
                    == Some(&bot.bot)
                    && &bot.machine == machine
            }
            _ => false,
        }
    }

    /// Notifications about what the window shows now are of no more use.
    fn withdraw_shown(&self) {
        match self.pane_key() {
            PaneKey::Bot(bot) => {
                notify::withdraw(&self.app, &notify::reply_id(&bot.machine, &bot.bot))
            }
            PaneKey::Session { session, .. } => notify::withdraw(
                &self.app,
                &notify::blocked_id(&session.machine, &session.session),
            ),
            _ => {}
        }
    }

    // MARK: - Settings over the window

    fn update_settings_visibility(self: &Rc<Self>) {
        let page = self.state.borrow().settings;
        let built = {
            let mut ui = self.ui.borrow_mut();
            let ui = ui.as_mut().expect("built");
            match (page, &ui.settings) {
                (Some(_), None) => {
                    let settings = settings::Settings::new(self);
                    ui.overlay.add_overlay(&settings.root);
                    // What lies under the sheet keeps its state, out of
                    // reach of the pointer and of Tab meanwhile.
                    ui.split.set_can_target(false);
                    ui.split.set_can_focus(false);
                    ui.settings = Some(settings.clone());
                    Some(settings)
                }
                (None, Some(settings)) => {
                    ui.overlay.remove_overlay(&settings.root);
                    ui.split.set_can_target(true);
                    ui.split.set_can_focus(true);
                    ui.settings = None;
                    None
                }
                _ => None,
            }
        };
        if let Some(settings) = built {
            settings.update(self);
            // The keyboard comes along, so Esc reaches the settings; what had
            // it under them is hidden now.
            settings.focus_close();
        }
    }

    pub fn open_settings(self: &Rc<Self>, page: SettingsPage) {
        let mut state = self.state.borrow_mut();
        state.settings = Some(page);
        state.last_settings = page;
        drop(state);
        self.mark(SETTINGS);
    }

    /// Opens the settings on the page they were left on.
    pub fn reopen_settings(self: &Rc<Self>) {
        let page = self.state.borrow().last_settings;
        self.open_settings(page);
    }

    pub fn close_settings(self: &Rc<Self>) {
        let mut state = self.state.borrow_mut();
        state.settings = None;
        state.voice_for_call = false;
        drop(state);
        self.changed();
    }

    pub fn show_voice_settings(self: &Rc<Self>, machine: &str, for_call: bool) {
        let mut state = self.state.borrow_mut();
        state.voice_machine = Some(machine.to_owned());
        state.voice_for_call = for_call;
        state.settings = Some(SettingsPage::Voice);
        state.last_settings = SettingsPage::Voice;
        drop(state);
        self.mark(SETTINGS);
    }

    // MARK: - Selection

    pub fn show_tab(self: &Rc<Self>, tab: Tab) {
        self.state.borrow_mut().tab = tab;
        self.save();
        self.mark(SIDEBAR | PANE);
    }

    pub fn select_session(self: &Rc<Self>, session: SessionRef) {
        notify::withdraw(
            &self.app,
            &notify::blocked_id(&session.machine, &session.session),
        );
        let mut state = self.state.borrow_mut();
        state.session = Some(session);
        state.new_session = false;
        state.tab = Tab::Sessions;
        drop(state);
        self.save();
        self.mark(SIDEBAR | PANE);
    }

    /// Shows a new session, with nothing said yet, on the Sessions tab.
    pub fn open_new_session(self: &Rc<Self>) {
        let mut state = self.state.borrow_mut();
        state.new_session = true;
        state.tab = Tab::Sessions;
        drop(state);
        self.mark(SIDEBAR | PANE);
    }

    /// Back to the session that was on show, as after opening a shell.
    pub fn close_new_session(self: &Rc<Self>) {
        self.state.borrow_mut().new_session = false;
        self.mark(SIDEBAR | PANE);
    }

    pub fn select_bot(self: &Rc<Self>, bot: BotRef) {
        notify::withdraw(&self.app, &notify::reply_id(&bot.machine, &bot.bot));
        let mut state = self.state.borrow_mut();
        state.bot = Some(bot);
        state.tab = Tab::Bots;
        drop(state);
        self.save();
        self.mark(SIDEBAR | PANE);
    }

    pub fn focus_inbox(self: &Rc<Self>, item: InboxItem) {
        let mut state = self.state.borrow_mut();
        state.inbox_focus = Some(item);
        state.tab = Tab::Inbox;
        drop(state);
        self.mark(SIDEBAR | PANE);
    }

    /// Opens what a notification is about.
    pub fn open(self: &Rc<Self>, target: Option<Target>) {
        self.close_settings();
        match target {
            Some(Target::Session(session)) => self.select_session(session),
            Some(Target::Bot(bot)) => self.select_bot(bot),
            Some(Target::Approval(machine, id)) => {
                self.focus_inbox(InboxItem::Approval(machine, id))
            }
            Some(Target::Notice(machine, id, bot)) => {
                self.seen_notice(&machine, id);
                if let Some(bot) = bot {
                    self.select_bot(BotRef { machine, bot });
                }
            }
            None => {}
        }
        self.present();
    }

    pub fn set_theme(self: &Rc<Self>, theme: Theme) {
        self.state.borrow_mut().theme = theme;
        self.apply_theme();
        self.save();
        self.changed();
    }

    fn apply_theme(&self) {
        let scheme = match self.state.borrow().theme {
            Theme::System => adw::ColorScheme::Default,
            Theme::Light => adw::ColorScheme::ForceLight,
            Theme::Dark => adw::ColorScheme::ForceDark,
        };
        adw::StyleManager::default().set_color_scheme(scheme);
    }

    /// Whether the sidebar shows folded: folded by the user, or the window
    /// is narrower than 1024 and the user did not open it there.
    fn sidebar_folded(&self) -> bool {
        let state = self.state.borrow();
        state.sidebar_folded
            || (self.window.default_width() < sidebar::FOLD_WIDTH && !state.sidebar_opened_narrow)
    }

    /// Shows the sidebar folded or open at its width.
    fn lay_out_sidebar(&self) {
        if self.window.default_width() >= sidebar::FOLD_WIDTH {
            self.state.borrow_mut().sidebar_opened_narrow = false;
        }
        let folded = self.sidebar_folded();
        let width = self.state.borrow().sidebar_width;
        let ui = self.ui.borrow();
        let Some(ui) = ui.as_ref() else { return };
        ui.sidebar.fold(folded);
        ui.split
            .set_position(if folded { sidebar::STRIP } else { width });
    }

    pub fn toggle_sidebar(&self) {
        let folded = self.sidebar_folded();
        {
            let mut state = self.state.borrow_mut();
            state.sidebar_folded = !folded;
            state.sidebar_opened_narrow =
                folded && self.window.default_width() < sidebar::FOLD_WIDTH;
        }
        self.lay_out_sidebar();
    }

    /// Keeps a dragged sidebar within its bounds and remembers its width.
    fn sidebar_dragged(&self, split: &gtk::Paned) {
        let folded = self.sidebar_folded();
        let wanted = if folded {
            sidebar::STRIP
        } else {
            sidebar::width(split.position())
        };
        if split.position() != wanted {
            split.set_position(wanted);
            return;
        }
        if !folded && self.state.borrow().sidebar_width != wanted {
            self.state.borrow_mut().sidebar_width = wanted;
            self.save();
        }
    }

    pub fn save(&self) {
        let state = self.state.borrow();
        let saved = store::Saved {
            theme: state.theme,
            tab: state.tab,
            machines: state
                .machines
                .iter()
                .map(|m| store::Record {
                    id: m.id.clone(),
                    name: m.custom_name.clone(),
                    relay: m.relay.clone(),
                    folders: m.folders.clone(),
                })
                .collect(),
            session: state.session.clone(),
            bot: state.bot.clone(),
            sidebar_width: Some(state.sidebar_width),
            side_panes: state
                .side_panes
                .iter()
                .map(|(session, pane)| (session.clone(), pane.clone()))
                .collect(),
        };
        if let Err(e) = store::save(&saved) {
            eprintln!("miniphant: cannot save the app's state: {e}");
        }
    }

    // MARK: - Machines

    fn load_link(self: &Rc<Self>, id: MachineId) {
        let task = self.rt.spawn(store::link(id.clone()));
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let found = task.await.unwrap_or_else(|e| Err(e.to_string()));
            let Some(app) = weak.upgrade() else { return };
            match found {
                // A stored link that no longer parses is as good as none.
                Ok(Some(link)) => {
                    if app.connect(&id, &link).is_err() {
                        app.set_state(&id, ConnState::LinkMissing(None));
                    }
                }
                Ok(None) => app.set_state(&id, ConnState::LinkMissing(None)),
                Err(why) => app.set_state(&id, ConnState::LinkMissing(Some(why))),
            }
        });
    }

    fn set_state(self: &Rc<Self>, id: &str, state: ConnState) {
        if let Some(machine) = self.state.borrow_mut().machine_mut(id) {
            machine.state = state;
        }
        self.changed();
    }

    /// Replaces a machine's hub connection with one for `link`.
    fn connect(self: &Rc<Self>, id: &str, link: &str) -> Result<(), String> {
        let link: PairingLink = link
            .parse()
            .map_err(|_| "Not a Miniphant pairing link.".to_owned())?;
        let generation = self.generations.get() + 1;
        self.generations.set(generation);
        let mut state = self.state.borrow_mut();
        let machine = state
            .machine_mut(id)
            .ok_or("The machine is no longer paired.")?;
        let forward = Forward {
            machine: id.to_owned(),
            generation,
            events: self.events.clone(),
            player: machine.player.clone(),
        };
        let client = {
            let _inside = self.rt.enter();
            Arc::new(Client::start(link.clone(), Arc::new(forward)))
        };
        if machine.relay.is_some() {
            client.set_relay(machine.relay.clone());
        }
        machine.reset_for(&link, client, generation);
        drop(state);
        self.changed();
        Ok(())
    }

    /// Pairs a new machine. The link goes to the keyring before anything
    /// connects, so a machine never exists without its stored credential.
    pub fn add_machine(
        self: &Rc<Self>,
        link: String,
        name: Option<String>,
        done: impl FnOnce(Result<(), String>) + 'static,
    ) {
        let Ok(parsed) = link.parse::<PairingLink>() else {
            done(Err("Not a Miniphant pairing link.".to_owned()));
            return;
        };
        let id = store::new_id();
        let label = name.clone().unwrap_or_else(|| parsed.addr.clone());
        let task = self
            .rt
            .spawn(store::store_link(id.clone(), label, link.clone()));
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let stored = task.await.unwrap_or_else(|e| Err(e.to_string()));
            let Some(app) = weak.upgrade() else { return };
            if let Err(why) = stored {
                done(Err(why));
                return;
            }
            app.state
                .borrow_mut()
                .machines
                .push(Machine::new(id.clone(), name));
            let connected = app.connect(&id, &link);
            app.save();
            done(connected);
        });
    }

    /// Gives an existing machine a new pairing link, e.g. after a revoke.
    pub fn repair(
        self: &Rc<Self>,
        id: &str,
        link: String,
        done: impl FnOnce(Result<(), String>) + 'static,
    ) {
        if link.parse::<PairingLink>().is_err() {
            done(Err("Not a Miniphant pairing link.".to_owned()));
            return;
        }
        let name = self
            .state
            .borrow()
            .machine(id)
            .map(Machine::name)
            .unwrap_or_default();
        let task = self
            .rt
            .spawn(store::store_link(id.to_owned(), name, link.clone()));
        let weak = Rc::downgrade(self);
        let id = id.to_owned();
        glib::spawn_future_local(async move {
            let stored = task.await.unwrap_or_else(|e| Err(e.to_string()));
            let Some(app) = weak.upgrade() else { return };
            done(stored.and_then(|()| app.connect(&id, &link)));
        });
    }

    pub fn rename(self: &Rc<Self>, id: &str, name: &str) {
        let name = name.trim();
        if let Some(machine) = self.state.borrow_mut().machine_mut(id) {
            machine.custom_name = (!name.is_empty()).then(|| name.to_owned());
        }
        self.save();
        self.changed();
    }

    /// Reaches the machine through the relay `host` instead of the one its
    /// hub names, or, with an empty `host`, through that one again.
    pub fn set_relay(self: &Rc<Self>, id: &str, host: &str) -> Result<(), String> {
        let host = match host.trim() {
            "" => None,
            typed => Some(
                mphant_protocol::relay::host(typed)
                    .ok_or_else(|| format!("“{typed}” is not a relay host."))?,
            ),
        };
        if let Some(machine) = self.state.borrow_mut().machine_mut(id) {
            if let Some(client) = &machine.client {
                client.set_relay(host.clone());
            }
            machine.relay = host;
        }
        self.save();
        self.changed();
        Ok(())
    }

    /// Connects to the machine once more, apart from its live connection,
    /// from whatever network this computer is on now, through the relay
    /// chosen here if there is one. `None` when there is no link to try. A
    /// success also retries the live connection at once.
    pub fn check_connection(
        self: &Rc<Self>,
        id: &str,
    ) -> Option<impl Future<Output = Checked> + use<>> {
        let (link, client) = {
            let state = self.state.borrow();
            let machine = state.machine(id)?;
            let mut link = machine.link.clone()?;
            if machine.relay.is_some() {
                link.relay = machine.relay.clone();
            }
            (link, machine.client.clone())
        };
        let task = self.rt.spawn(async move { Connection::check(&link).await });
        Some(async move {
            let checked = task.await.unwrap_or_else(|e| {
                Checked::Unreached(Unreached {
                    direct: None,
                    relay: None,
                    detail: e.to_string(),
                })
            });
            if matches!(checked, Checked::Reached { .. })
                && let Some(client) = client
            {
                client.reconnect();
            }
            checked
        })
    }

    pub fn remove_machine(self: &Rc<Self>, id: &str) {
        let mut state = self.state.borrow_mut();
        let Some(index) = state.machines.iter().position(|m| m.id == id) else {
            return;
        };
        if state.call.as_ref().is_some_and(|c| c.machine == id) {
            drop(state);
            self.end_call();
            state = self.state.borrow_mut();
        }
        let machine = state.machines.remove(index);
        for session in &machine.sessions {
            notify::withdraw(&self.app, &notify::blocked_id(id, &session.id));
        }
        for approval in &machine.approvals {
            notify::withdraw(&self.app, &notify::approval_id(id, approval.id));
        }
        if state.session.as_ref().is_some_and(|s| s.machine == id) {
            state.session = None;
        }
        if state.bot.as_ref().is_some_and(|b| b.machine == id) {
            state.bot = None;
        }
        if state.voice_machine.as_deref() == Some(id) {
            state.voice_machine = None;
        }
        drop(state);
        drop(machine);
        self.rt.spawn(store::remove_link(id.to_owned()));
        self.save();
        self.changed();
    }

    /// Pairs a machine again with a link the user brings.
    pub fn pair_again(self: &Rc<Self>, id: &str) {
        sheets::pairing(self, Some(id.to_owned()), None);
    }

    /// Pairs this app with the hub on this computer through its `mphd`,
    /// as a device named after the computer.
    pub fn pair_local(self: &Rc<Self>) {
        let Some(addr) = localhub::address() else {
            sheets::failure(self, "The hub on this computer is not running.");
            return;
        };
        let host: String = glib::host_name()
            .to_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .take(24)
            .collect();
        let task = self.rt.spawn_blocking(move || {
            // A name already paired is taken by an earlier install of the app.
            let mut last = Err(String::new());
            for n in 1..10 {
                let name = if n == 1 {
                    format!("{host}-app")
                } else {
                    format!("{host}-app-{n}")
                };
                last = localhub::pair(&name, true, Some(&addr));
                if !last.as_ref().is_err_and(|e| e.contains("already paired")) {
                    break;
                }
            }
            last
        });
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let paired = task.await.unwrap_or_else(|e| Err(e.to_string()));
            let Some(app) = weak.upgrade() else { return };
            match paired {
                Ok(link) => app.add_machine(link, None, {
                    let weak = Rc::downgrade(&app);
                    move |result| {
                        if let (Err(why), Some(app)) = (result, weak.upgrade()) {
                            sheets::failure(&app, &why);
                        }
                    }
                }),
                Err(why) => {
                    sheets::failure(&app, &why);
                    app.changed();
                }
            }
        });
    }

    pub fn reconnect_all(&self) {
        for machine in &self.state.borrow().machines {
            if let Some(client) = &machine.client {
                client.reconnect();
            }
        }
    }

    /// A session's right pane as the user left it.
    pub fn side_pane(&self, session: &SessionRef) -> SidePane {
        self.state
            .borrow()
            .side_panes
            .get(session)
            .cloned()
            .unwrap_or_default()
    }

    /// Changes a session's right pane, keeps it, and shows it.
    pub fn update_side_pane(
        self: &Rc<Self>,
        session: &SessionRef,
        change: impl FnOnce(&mut SidePane),
    ) {
        {
            let mut state = self.state.borrow_mut();
            let pane = state.side_panes.entry(session.clone()).or_default();
            change(pane);
            if !pane.open && state.filled_pane.as_ref() == Some(session) {
                state.filled_pane = None;
            }
        }
        self.save();
        self.pane_changed();
    }

    /// Fills the window with a session's right pane, or gives the centre
    /// back.
    pub fn fill_side_pane(self: &Rc<Self>, session: &SessionRef) {
        {
            let mut state = self.state.borrow_mut();
            state.filled_pane = if state.filled_pane.as_ref() == Some(session) {
                None
            } else {
                Some(session.clone())
            };
        }
        self.pane_changed();
    }

    // MARK: - Hub commands

    /// Sends a command to a machine's hub; `done` gets the answer, or the
    /// refusal or failure in words for the user.
    pub fn call(
        self: &Rc<Self>,
        machine: &str,
        command: Command,
        done: impl FnOnce(&Rc<App>, Result<ServerMessage, String>) + 'static,
    ) {
        let client = self
            .state
            .borrow()
            .machine(machine)
            .and_then(|m| m.client.clone());
        let Some(client) = client else {
            done(
                self,
                Err("This device is not paired with the machine.".to_owned()),
            );
            return;
        };
        let task = self.rt.spawn(async move { client.call(command).await });
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let answer = match task.await {
                Ok(Ok(ServerMessage::Failed { message, .. })) => Err(hub::sentence(&message)),
                Ok(Ok(answer)) => Ok(answer),
                Ok(Err(e)) => Err(hub::message(&e)),
                Err(e) => Err(e.to_string()),
            };
            if let Some(app) = weak.upgrade() {
                done(&app, answer);
            }
        });
    }

    /// A command whose failure has no form to be shown in: it is shown in
    /// a dialog of its own.
    pub fn report(self: &Rc<Self>, machine: &str, command: Command) {
        self.call(machine, command, |app, answer| {
            if let Err(why) = answer {
                sheets::failure(app, &why);
            }
        });
    }

    /// Fetches the end of a bot's conversation, now and after every
    /// reconnect from here on; live messages are applied on top.
    pub fn load_history(self: &Rc<Self>, machine: &str, bot: &str) {
        let mut state = self.state.borrow_mut();
        let Some(m) = state.machine_mut(machine) else {
            return;
        };
        let chat = m.chat(bot);
        chat.followed = true;
        if !m.connected() {
            return;
        }
        m.chat(bot).begin_loading();
        drop(state);
        let (id, name) = (machine.to_owned(), bot.to_owned());
        self.call(
            machine,
            Command::History {
                bot: bot.to_owned(),
                limit: 200,
            },
            move |app, answer| {
                if let Some(m) = app.state.borrow_mut().machine_mut(&id) {
                    match answer {
                        Ok(ServerMessage::History { messages, .. }) => {
                            m.chat(&name).finish_loading(messages)
                        }
                        Ok(_) => m.chat(&name).finish_loading(Vec::new()),
                        Err(why) => m.chat(&name).fail_loading(why),
                    }
                }
                app.pane_changed();
            },
        );
    }

    /// Reads a session's conversation and follows it on this connection,
    /// now and after every reconnect, until [`leave_session`](Self::leave_session).
    pub fn follow_session(self: &Rc<Self>, machine: &str, session: &str) {
        let mut state = self.state.borrow_mut();
        let Some(m) = state.machine_mut(machine) else {
            return;
        };
        let connected = m.connected();
        let chat = m.session_chats.entry(session.to_owned()).or_default();
        chat.followed = true;
        if !connected {
            return;
        }
        chat.begin_loading();
        drop(state);
        let (id, name) = (machine.to_owned(), session.to_owned());
        self.call(
            machine,
            Command::SessionChat {
                session: session.to_owned(),
                limit: 200,
            },
            move |app, answer| {
                if let Some(chat) = app
                    .state
                    .borrow_mut()
                    .machine_mut(&id)
                    .and_then(|m| m.session_chats.get_mut(&name))
                {
                    match answer {
                        Ok(ServerMessage::SessionHistory { messages, .. }) => {
                            chat.finish_loading(messages)
                        }
                        Ok(_) => chat.finish_loading(Vec::new()),
                        Err(why) => chat.fail_loading(why),
                    }
                }
                app.pane_changed();
            },
        );
    }

    /// Stops following a session's conversation and forgets it.
    pub fn leave_session(self: &Rc<Self>, machine: &str, session: &str) {
        let connected = {
            let mut state = self.state.borrow_mut();
            let Some(m) = state.machine_mut(machine) else {
                return;
            };
            if m.session_chats.remove(session).is_none() {
                return;
            }
            m.connected()
        };
        if connected {
            let command = Command::LeaveSessionChat {
                session: session.to_owned(),
            };
            // Following also ends with the connection; nothing to tell.
            self.call(machine, command, |_, _| {});
        }
    }

    /// Tells the hub that the conversation with `bot` is on screen down to
    /// `seq`, so other devices take their notifications of it away (#33).
    pub fn seen(self: &Rc<Self>, bot: &BotRef, seq: u64) {
        let command = Command::Seen {
            bot: bot.bot.clone(),
            seq,
        };
        // A hub too old to know it has nothing to tell other devices.
        self.call(&bot.machine, command, |_, _| {});
    }

    /// Tells the hub that a notice was seen here.
    pub fn seen_notice(self: &Rc<Self>, machine: &str, notice: u64) {
        if notice != 0 {
            self.call(machine, Command::SeenNotice { notice }, |_, _| {});
        }
    }

    pub fn decide(self: &Rc<Self>, machine: &str, approval: u64, allow: bool) {
        let key = (machine.to_owned(), approval);
        if !self.state.borrow_mut().deciding.insert(key.clone()) {
            return;
        }
        self.changed();
        self.call(
            machine,
            Command::Decide { approval, allow },
            move |app, answer| {
                app.state.borrow_mut().deciding.remove(&key);
                if let Err(why) = answer {
                    sheets::failure(app, &why);
                }
                app.changed();
            },
        );
    }

    pub fn stop_bot(self: &Rc<Self>, bot: &BotRef) {
        self.report(
            &bot.machine,
            Command::Stop {
                bot: bot.bot.clone(),
            },
        );
    }

    pub fn new_chat(self: &Rc<Self>, bot: &BotRef) {
        self.report(
            &bot.machine,
            Command::NewChat {
                bot: bot.bot.clone(),
            },
        );
    }

    pub fn remove_bot(self: &Rc<Self>, bot: &BotRef) {
        let removed = bot.clone();
        self.call(
            &bot.machine,
            Command::RemoveBot {
                bot: bot.bot.clone(),
            },
            move |app, answer| match answer {
                Ok(_) => {
                    let mut state = app.state.borrow_mut();
                    if state.bot.as_ref() == Some(&removed) {
                        state.bot = None;
                    }
                    drop(state);
                    app.save();
                    app.changed();
                }
                Err(why) => sheets::failure(app, &why),
            },
        );
    }

    // MARK: - Calls

    pub fn start_call(self: &Rc<Self>, bot: BotRef) {
        {
            let state = self.state.borrow();
            let Some(machine) = state.machine(&bot.machine) else {
                return;
            };
            if !machine.connected() || !machine.control {
                return;
            }
        }
        self.end_call();
        self.state.borrow_mut().call = Some(Call::new(&bot));
        self.changed();
        let wanted = bot.clone();
        self.call(&bot.machine, Command::Voice, move |app, answer| {
            // Unless the user has moved on while the hub answered.
            let current = app
                .state
                .borrow()
                .call
                .as_ref()
                .is_some_and(|c| c.bot == wanted);
            if !current {
                return;
            }
            match answer {
                Ok(ServerMessage::Voice { voice: Some(_), .. }) => crate::call::start(app, &wanted),
                Ok(_) => {
                    app.end_call();
                    app.show_voice_settings(&wanted.machine, true);
                }
                Err(why) => crate::call::finish(app, Some(why)),
            }
        });
    }

    pub fn end_call(self: &Rc<Self>) {
        crate::call::end(self);
    }

    // MARK: - Hub events

    fn handle(self: &Rc<Self>, (id, generation, event): Envelope) {
        let mut state = self.state.borrow_mut();
        let Some(machine) = state.machine_mut(&id) else {
            return;
        };
        if machine.generation != generation
            || machine.client.is_none() && !matches!(event, Event::Status(_))
        {
            return;
        }
        let mut redraw = EVERYTHING;
        match event {
            Event::Status(Status::Connecting) => machine.state = ConnState::Connecting,
            Event::Status(Status::Connected) => {
                machine.state = ConnState::Connected;
                // What was said while the connection was down is only in
                // the history.
                let followed: Vec<String> = machine
                    .chats
                    .iter()
                    .filter(|(_, c)| c.followed)
                    .map(|(b, _)| b.clone())
                    .collect();
                // The hub forgets what a connection followed when it ends.
                let sessions: Vec<String> = machine
                    .session_chats
                    .iter()
                    .filter(|(_, c)| c.followed)
                    .map(|(s, _)| s.clone())
                    .collect();
                drop(state);
                for bot in followed {
                    self.load_history(&id, &bot);
                }
                for session in sessions {
                    self.follow_session(&id, &session);
                }
                self.changed();
                return;
            }
            Event::Status(Status::Retrying(e)) => {
                machine.state = ConnState::Retrying(hub::message(&e))
            }
            Event::Status(Status::Stopped(e)) => {
                let stopped = match e {
                    mphant_client::Error::Untrusted(why) => ConnState::Untrusted(why),
                    _ => ConnState::Rejected,
                };
                let change = machine.stop(stopped);
                let watched = state
                    .browser
                    .as_ref()
                    .filter(|w| w.bot.machine == id)
                    .map(|w| w.bot.bot.clone());
                drop(state);
                if let Some(bot) = watched {
                    browser::closed(self, &id, &bot);
                }
                for session in change.ended {
                    notify::withdraw(&self.app, &notify::blocked_id(&id, &session));
                }
                self.changed();
                return;
            }
            Event::Machine(snapshot) => {
                let change = machine.apply_machine(snapshot);
                let name = machine.name();
                drop(state);
                self.announce_blocked(&id, &name, change);
                self.changed();
                return;
            }
            Event::Bots(bots) => {
                machine.apply_bots(bots);
                let lost = state.call.as_ref().is_some_and(|c| {
                    c.machine == id
                        && state
                            .machine(&id)
                            .is_some_and(|m| m.bot(&c.bot.bot).is_none())
                });
                drop(state);
                // A call cannot go on without its bot.
                if lost {
                    self.end_call();
                }
                self.changed();
                browser::bots_changed(self, &id);
                return;
            }
            Event::Approvals(approvals) => {
                let (added, removed) = machine.apply_approvals(approvals);
                drop(state);
                self.announce_approvals(&id, added, removed);
                self.changed();
                return;
            }
            Event::Notice(notice) => {
                let subtitle = match &notice.bot {
                    Some(bot) => machine
                        .bot(bot)
                        .map(|b| b.title.clone())
                        .unwrap_or_else(|| bot.clone()),
                    None => machine.name(),
                };
                let target = Target::Notice(id.clone(), notice.id, notice.bot.clone());
                drop(state);
                // Shown in front, in the chat of the bot that sent it: seen.
                if notice.bot.is_some() && self.is_in_front(&target) {
                    self.seen_notice(&id, notice.id);
                    return;
                }
                notify::post(
                    self,
                    &notify::notice_id(&id, notice.id),
                    &notice.title,
                    &subtitle,
                    &notice.body,
                    Some(target),
                    false,
                );
                return;
            }
            Event::Chat(bot, message) => {
                machine.chat(&bot).apply(message);
                redraw = PANE;
            }
            Event::Answered(bot) => {
                drop(state);
                self.announce_reply(&id, &bot);
                return;
            }
            Event::Cleared(bot) => {
                machine.chat(&bot).clear();
                redraw = PANE;
            }
            Event::SessionChat(session, message) => {
                if let Some(chat) = machine.session_chats.get_mut(&session) {
                    chat.apply(message);
                }
                redraw = PANE;
            }
            Event::SessionCleared(session) => {
                if let Some(chat) = machine.session_chats.get_mut(&session) {
                    chat.clear();
                }
                redraw = PANE;
            }
            Event::ChatSeen(bot, seq) => {
                let seen = machine
                    .notified_replies
                    .get(&bot)
                    .is_some_and(|notified| *notified <= seq);
                if seen {
                    machine.notified_replies.remove(&bot);
                    drop(state);
                    notify::withdraw(&self.app, &notify::reply_id(&id, &bot));
                }
                return;
            }
            Event::NoticesSeen(notices) => {
                drop(state);
                for notice in notices {
                    notify::withdraw(&self.app, &notify::notice_id(&id, notice));
                }
                return;
            }
            // The hub moved to another relay: its link is kept with it, so
            // the next start goes there too.
            Event::RelayChanged(link) => {
                machine.hub_relay = link.relay.clone();
                machine.link = Some(link.clone());
                let name = machine.name();
                drop(state);
                self.rt
                    .spawn(store::store_link(id.clone(), name, link.to_string()));
                self.changed();
                return;
            }
            Event::CallEnded(reason) => {
                let ours = state.call.as_ref().is_some_and(|c| c.machine == id);
                drop(state);
                if ours {
                    crate::call::finish_from_hub(self, reason);
                }
                return;
            }
            Event::BrowserFrame(frame, texture) => {
                drop(state);
                browser::frame(self, &id, frame, texture);
                return;
            }
            Event::BrowserClosed(bot) => {
                drop(state);
                browser::closed(self, &id, &bot);
                return;
            }
        }
        drop(state);
        self.mark(redraw);
    }

    fn announce_blocked(
        self: &Rc<Self>,
        machine: &str,
        machine_name: &str,
        change: crate::model::BlockedChange,
    ) {
        for session in change.ended {
            notify::withdraw(&self.app, &notify::blocked_id(machine, &session));
        }
        for session in change.began {
            let target = Target::Session(SessionRef {
                machine: machine.to_owned(),
                session: session.id.clone(),
            });
            notify::post(
                self,
                &notify::blocked_id(machine, &session.id),
                &format!("{} is waiting for you", session.agent),
                &format!("{machine_name} · {}", session.workspace),
                &crate::model::session_title(&session),
                Some(target),
                false,
            );
        }
    }

    fn announce_approvals(self: &Rc<Self>, machine: &str, added: Vec<Approval>, removed: Vec<u64>) {
        for approval in removed {
            notify::withdraw(&self.app, &notify::approval_id(machine, approval));
        }
        let state = self.state.borrow();
        let Some(m) = state.machine(machine) else {
            return;
        };
        let posts: Vec<_> = added
            .iter()
            .map(|a| {
                (
                    a.id,
                    format!("{} asks: {}", state.asker(m, a), a.title),
                    m.name(),
                    a.detail.clone(),
                    m.control,
                )
            })
            .collect();
        drop(state);
        for (id, title, subtitle, body, control) in posts {
            let target = Target::Approval(machine.to_owned(), id);
            // A read-only device can look but not answer.
            notify::post(
                self,
                &notify::approval_id(machine, id),
                &title,
                &subtitle,
                &body,
                Some(target),
                control,
            );
        }
    }

    fn announce_reply(self: &Rc<Self>, machine: &str, bot: &str) {
        let bot_ref = BotRef {
            machine: machine.to_owned(),
            bot: bot.to_owned(),
        };
        // On a call with the bot the user hears what comes of it.
        if self
            .state
            .borrow()
            .call
            .as_ref()
            .is_some_and(|c| c.bot == bot_ref)
        {
            return;
        }
        if self.is_in_front(&Target::Bot(bot_ref.clone())) {
            return;
        }
        let mut state = self.state.borrow_mut();
        let Some(m) = state.machine_mut(machine) else {
            return;
        };
        let Some((reply, seq)) = m.chat(bot).last_reply().map(|r| (r.text.clone(), r.seq)) else {
            return;
        };
        m.notified_replies.insert(bot.to_owned(), seq);
        let title = m
            .bot(bot)
            .map(|b| b.title.clone())
            .unwrap_or_else(|| bot.to_owned());
        let subtitle = m.name();
        drop(state);
        let body = crate::markdown::plain(&reply, 240);
        notify::post(
            self,
            &notify::reply_id(machine, bot),
            &title,
            &subtitle,
            &body,
            Some(Target::Bot(bot_ref)),
            false,
        );
    }
}

/// `parts` joined into one action target.
pub fn target(parts: &[&str]) -> String {
    parts.join("\u{1f}")
}

pub fn parts(target: &str) -> Vec<String> {
    target.split('\u{1f}').map(str::to_owned).collect()
}

/// Shows `widget`'s menu on a right click.
pub fn context_menu(widget: &impl IsA<gtk::Widget>, menu: &gio::Menu) {
    let popover = gtk::PopoverMenu::from_model(Some(menu));
    widgets::name_menu_items(&popover);
    popover.set_parent(widget);
    popover.set_has_arrow(false);
    // A popover is not let go of with the widget it hangs from.
    let held = popover.clone();
    widget.connect_destroy(move |_| held.unparent());
    let click = gtk::GestureClick::new();
    click.set_button(3);
    click.connect_pressed(move |gesture, _, x, y| {
        popover.set_pointing_to(Some(&gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        popover.popup();
        gesture.set_state(gtk::EventSequenceState::Claimed);
    });
    widget.add_controller(click);
}

pub fn menu_item(menu: &gio::Menu, label: &str, action: &str, target_value: &str) {
    let item = gio::MenuItem::new(Some(label), None);
    item.set_action_and_target_value(Some(action), Some(&target_value.to_variant()));
    menu.append_item(&item);
}
