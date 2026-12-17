//! The app: its state, the window, and every action the user can take. The
//! window holds the sidebar host and the detail host side by side, with the
//! settings over both; the screens are built in their own modules and
//! redrawn from here when the state they show changes.

mod commands;
mod detail_host;
mod events;
mod machines;
mod sidebar_host;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};
use mphant_protocol::Approval;

use crate::call::Call;
use crate::hub::Envelope;
use crate::model::{BotRef, InboxItem, Machine, MachineId, SessionRef, Tab, Theme};
use crate::notify::{self, Target};
use crate::sidepane::SidePane;
use crate::{browser, settings, sidebar, store, widgets};
use detail_host::DetailHost;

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

struct Ui {
    overlay: gtk::Overlay,
    /// The sidebar and the detail pane, side by side.
    split: gtk::Paned,
    sidebar: Rc<sidebar::Sidebar>,
    detail: DetailHost,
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
        let detail = DetailHost::new();
        let main = self.sidebar_split(&sidebar, &detail.pane);
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&main));
        self.window.set_content(Some(&overlay));
        *self.ui.borrow_mut() = Some(Ui {
            overlay,
            split: main.clone(),
            sidebar,
            detail,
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
