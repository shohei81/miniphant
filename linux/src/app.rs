//! The app: its state, the window, and the desk, which decides what the
//! window shows and what a key means. Everything the user does ends in
//! [`App::respond`]; everything on screen comes from [`App::show`].

mod adding;
mod circle;
mod effects;
mod events;
mod here;
mod keyboard;
mod machines;
mod pages;
mod setup;
mod updates;
mod windows;

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use gtk::pango::FontDescription;
use gtk::{gio, glib};
use mphant_client::Device;
use mphant_client::circle::Circle;
use mphant_client::nearby::{Found, Nearby};
use mphant_client::usage::UsageOverview;
use mphant_desk::config::Options;
use mphant_desk::palette::{self, TerminalColors};
use mphant_desk::{
    Click, CommandInfo, ConnectState, Desk, Effect, HarnessRow, ImportOffer, ImportSheet, Mode,
    Part, Response, Scroll, SessionRef, Setting, SettingValue, Sheet, SheetAction, Shown, View,
    WindowId,
};
use mphant_protocol::hex;

use crate::conversation::Told;
use crate::desk::asking::AskCard;
use crate::desk::connect::RequestCard;
use crate::desk::head::WindowHead;
use crate::desk::hints::Hints;
use crate::desk::icon;
use crate::desk::invite::InviteSheet;
use crate::desk::picker::Picker;
use crate::desk::set_class;
use crate::desk::status::StatusBar;
use crate::desk::tabs::TabBar;
use crate::desk::theme;
use crate::form::Form;
use crate::hub::Envelope;
use crate::input::Input;
use crate::l10n::{japanese, tr};
use crate::model::{self, Machine, MachineId, Tells};
use crate::notify::{self, Target};
use crate::panes::Area;
use crate::terminal::{Manner, Metrics};
use crate::welcome::Welcome;
use crate::{actions, config, import, settings, sidebar, store, widgets};
use here::Here;
use keyboard::{Held, Retyping};
use pages::Paged;
use updates::Updates;
use windows::{Pane, SessionPane};

/// How often the agents' limits are asked for, and how often what was told is
/// looked at again.
const USAGE: Duration = Duration::from_secs(300);
const COUNT: Duration = Duration::from_secs(60);

/// The pages of the settings, and those below them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsPage {
    General,
    Agents,
    Appearance,
    Keys,
    Notifications,
    Devices,
    Permissions,
    About,
    /// Below Appearance: what another terminal has.
    Import,
    /// Below Devices: how this computer is reached.
    Reach,
    /// Below Devices: one of them, by its `Known::id`.
    Device(String),
}

impl SettingsPage {
    /// By the desk's id.
    pub fn of(id: &str) -> Option<Self> {
        [
            Self::General,
            Self::Agents,
            Self::Appearance,
            Self::Keys,
            Self::Notifications,
            Self::Devices,
            Self::Permissions,
            Self::About,
        ]
        .into_iter()
        .find(|page| page.id() == id)
    }

    pub fn id(&self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Agents => "agents",
            Self::Appearance | Self::Import => "appearance",
            Self::Keys => "keys",
            Self::Notifications => "notifications",
            Self::Devices | Self::Reach | Self::Device(_) => "devices",
            Self::Permissions => "permissions",
            Self::About => "about",
        }
    }

    /// Whether another page leads there.
    pub fn is_below(&self) -> bool {
        matches!(self, Self::Reach | Self::Device(_))
    }

    /// The page the list has for it.
    pub fn listed(&self) -> Self {
        match self {
            Self::Import => Self::Appearance,
            Self::Reach | Self::Device(_) => Self::Devices,
            listed => listed.clone(),
        }
    }
}

pub struct State {
    pub machines: Vec<Machine>,
    pub here: Here,
    pub tells: Tells,
    /// The width the user dragged the sidebar to, within its bounds.
    pub sidebar_width: i32,
    /// Other computers on the network do not see this one, nor it them.
    pub hidden: bool,
    pub updates: Updates,
    /// The settings page on show; `None` while the settings are closed.
    pub settings: Option<SettingsPage>,
    /// What is wrong in the configuration file, a sentence each.
    pub problems: Vec<String>,
}

impl State {
    pub fn machine(&self, id: &str) -> Option<&Machine> {
        self.machines.iter().find(|m| m.id == id)
    }

    /// What the machine `id`, whose hub says it is called `says`, is listed
    /// as.
    pub fn listed_as(&self, id: &str, says: &str) -> String {
        let others = self.machines.iter().filter(|m| m.id != id);
        let others: Vec<String> = others.map(Machine::name).collect();
        let now = self.machine(id).and_then(|m| m.hub_name.as_deref());
        model::listed_as(says, now, &others)
    }

    /// Whether there is more than one machine to tell apart.
    pub fn has_several(&self) -> bool {
        self.machines.iter().filter(|m| m.shown).count() > 1
    }

    pub fn machine_mut(&mut self, id: &str) -> Option<&mut Machine> {
        self.machines.iter_mut().find(|m| m.id == id)
    }

    pub fn session(&self, at: &SessionRef) -> Option<(&Machine, &mphant_protocol::Session)> {
        let machine = self.machine(&at.machine)?;
        Some((machine, machine.session(&at.session)?))
    }
}

/// Brings a hidden sidebar back, and says while it is hidden that a session
/// waits.
struct Unfold {
    root: gtk::Overlay,
    button: gtk::Button,
    dot: gtk::Box,
}

impl Unfold {
    fn new() -> Self {
        let button = widgets::icon_button("panel-left", tr("Show sidebar", "サイドバーを表示"));
        let root = gtk::Overlay::new();
        root.set_valign(gtk::Align::Center);
        root.set_child(Some(&button));
        let dot = widgets::dot();
        dot.set_halign(gtk::Align::End);
        dot.set_valign(gtk::Align::Start);
        dot.set_can_target(false);
        dot.add_css_class("on-icon");
        root.add_overlay(&dot);
        Self { root, button, dot }
    }

    fn show(&self, right: bool, waiting: bool, keys: &str) {
        let mut says = tr("Show sidebar", "サイドバーを表示").to_owned();
        if waiting {
            says += tr(
                ", a session waits for you",
                "（セッションがあなたを待っています）",
            );
        }
        icon::set_button(&self.button, sidebar::side_icon(right), &says);
        if !keys.is_empty() {
            self.button
                .set_tooltip_text(Some(&format!("{says}  {keys}")));
        }
        self.dot.set_visible(waiting);
    }
}

/// What the windows show.
fn views(shown: &Shown) -> Vec<View> {
    let windows = shown.windows.iter();
    windows.map(|window| window.view.clone()).collect()
}

struct Ui {
    overlay: gtk::Overlay,
    /// The sidebar and the windows, side by side.
    split: gtk::Paned,
    /// The windows with the bar over them and the status line.
    main: gtk::Box,
    sidebar: Rc<sidebar::Sidebar>,
    unfold: Unfold,
    /// The desktop's buttons at both ends of the bar over the windows.
    controls: [gtk::WindowControls; 2],
    tabs: Rc<TabBar>,
    /// The bar over the windows: the tabs or, with one, what the window with
    /// the keyboard shows, and the desktop's buttons.
    bar: gtk::WindowHandle,
    detail: gtk::Label,
    area: Area,
    welcome: Welcome,
    status: Rc<StatusBar>,
    picker: Rc<Picker>,
    hints: Hints,
    invite: InviteSheet,
    ending: AskCard,
    request: RequestCard,
    asks: AskCard,
    settings: RefCell<Option<Rc<settings::Settings>>>,
}

pub struct App {
    pub app: adw::Application,
    pub window: adw::ApplicationWindow,
    pub rt: tokio::runtime::Handle,
    events: async_channel::Sender<Envelope>,
    pub state: RefCell<State>,
    /// What is left of the limits of all machines' agents.
    pub usage: RefCell<UsageOverview>,
    desk: RefCell<Desk>,
    /// What [`show`](Self::show) last drew.
    shown: RefCell<Option<Shown>>,
    commands: RefCell<Vec<CommandInfo>>,
    ui: OnceCell<Ui>,
    input: OnceCell<Rc<Input>>,
    metrics: RefCell<Metrics>,
    /// The colours of the terminals, which the app's own are made from.
    colors: RefCell<TerminalColors>,
    /// Of the ground.
    opacity: Cell<f64>,
    /// [`store::Saved::own_look`].
    own_look: Cell<bool>,
    /// The pictures that were sent, in small, by their paths.
    thumbnails: RefCell<HashMap<(SessionRef, String), gtk::gdk::Texture>>,
    /// The windows on show that are no session's.
    panes: RefCell<HashMap<WindowId, Pane>>,
    /// The pages whose web views the desk keeps, on show or not, by their number.
    pages: RefCell<HashMap<u64, Rc<Paged>>>,
    /// What the pages of each machine keep.
    stores: RefCell<HashMap<MachineId, webkit6::NetworkSession>>,
    /// Keys that the desk held for a page and that go to it now.
    passed: RefCell<Vec<gtk::gdk::Event>>,
    /// WebKit can make its sandbox here; not known before the first page.
    sandboxed: Cell<bool>,
    /// By how much the user's font is larger than the desktop's.
    zoom: Cell<f64>,
    /// The windows that sessions are on their way to, and from which machine.
    starts: RefCell<HashMap<WindowId, MachineId>>,
    /// The sessions of every tab's windows, on show or not, so that each is
    /// there at once when its turn comes.
    sessions: RefCell<Vec<Rc<SessionPane>>>,
    /// What the desk was told of each conversation last, for as long as it
    /// remembers that.
    handed: RefCell<HashMap<SessionRef, Told>>,
    /// The lines between the windows on show, by their number.
    dividers: RefCell<Vec<(u32, gtk::Widget)>>,
    /// The lines on top of them.
    heads: RefCell<Vec<(WindowId, Rc<WindowHead>)>>,
    held: RefCell<Held>,
    retyping: RefCell<Retyping>,
    /// Runs [`Desk::timeout`].
    waiting: RefCell<Option<glib::SourceId>>,
    /// The machines that are asked for their agents again in a moment.
    asking: RefCell<HashSet<MachineId>>,
    refresh_queued: Cell<bool>,
    save_queued: Cell<bool>,
    /// What [`save_soon`](Self::save_soon) looks at, as it was written last:
    /// the width of the sidebar and the desk.
    saved: RefCell<(i32, String)>,
    generations: Cell<u64>,
    /// This end of every connection to another machine; none without the key
    /// it is known by.
    device: RefCell<Option<Arc<Device>>>,
    /// The user's devices; there with `device`.
    circle: RefCell<Option<Arc<Circle>>>,
    logins: store::Logins,
    /// The machine without a login that the user connects again.
    again: RefCell<Option<MachineId>>,
    adding: RefCell<adding::Adding>,
    /// An agent is being installed or signed in to, over the settings or the
    /// first start.
    setup: setup::Setup,
    /// The setting the next key pressed is for.
    awaited: RefCell<Option<String>>,
    /// The first start is on show, over these windows: it goes when others
    /// come.
    welcoming: RefCell<Option<Vec<View>>>,
    /// It was finished before.
    welcomed: Cell<bool>,
    /// Looks for machines nearby while it is there.
    nearby: RefCell<Option<Nearby>>,
    found: RefCell<Vec<Found>>,
    /// The key this computer's own hub is seen by nearby.
    own_peer: RefCell<Option<String>>,
    /// Word of changes to the configuration file.
    watching: RefCell<Vec<gio::FileMonitor>>,
    /// What the app itself wrote into it, until it is read again.
    written: RefCell<Option<String>>,
    /// The files of the user's own themes, as they were read last.
    themes: RefCell<Vec<mphant_desk::ThemeFile>>,
}

impl App {
    pub fn new(app: &adw::Application, rt: tokio::runtime::Handle) -> Rc<Self> {
        let saved = store::load();
        let was_used = saved.was_used();
        let (width, height) = saved.size.unwrap_or((1180, 760));
        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("Miniphant")
            .default_width(width)
            .default_height(height)
            .width_request(480)
            .height_request(320)
            .build();
        let (events, received) = async_channel::unbounded();
        let machines = saved
            .machines
            .iter()
            .map(|r| {
                let mut machine = Machine::new(r.id.clone(), r.name.clone());
                machine.hub_name = r.hub_name.clone();
                machine.answered = r.answered;
                machine.ssh = r.ssh.clone();
                machine.here = r.here;
                machine.shown = !r.away;
                machine.fingerprint = r
                    .hub
                    .as_deref()
                    .and_then(|hub| hex::decode(hub)?.try_into().ok());
                machine
            })
            .collect();
        let sidebar_width = sidebar::width(saved.sidebar_width.unwrap_or(sidebar::DEFAULT));
        let mut desk = Desk::new(saved.desk.as_deref());
        desk.set_japanese(japanese());
        desk.set_symbols(false);
        let this = Rc::new(Self {
            app: app.clone(),
            window,
            rt,
            events,
            state: RefCell::new(State {
                machines,
                here: Here::default(),
                tells: saved.tells,
                sidebar_width,
                hidden: saved.hidden,
                updates: Updates::new(saved.updates_off, saved.updates_checked),
                settings: None,
                problems: Vec::new(),
            }),
            usage: RefCell::default(),
            desk: RefCell::new(desk),
            shown: RefCell::new(None),
            commands: RefCell::default(),
            ui: OnceCell::new(),
            input: OnceCell::new(),
            metrics: RefCell::new(Metrics::of(Manner::of(
                FontDescription::new(),
                &Options::default(),
            ))),
            colors: RefCell::new(palette::own(false)),
            opacity: Cell::new(1.0),
            own_look: Cell::new(saved.own_look),
            thumbnails: RefCell::default(),
            panes: RefCell::default(),
            pages: RefCell::default(),
            stores: RefCell::default(),
            passed: RefCell::default(),
            sandboxed: Cell::new(false),
            zoom: Cell::new(1.0),
            starts: RefCell::default(),
            sessions: RefCell::default(),
            handed: RefCell::default(),
            dividers: RefCell::default(),
            heads: RefCell::default(),
            held: RefCell::default(),
            retyping: RefCell::default(),
            waiting: RefCell::new(None),
            asking: RefCell::default(),
            refresh_queued: Cell::new(false),
            save_queued: Cell::new(false),
            saved: RefCell::new((sidebar_width, saved.desk.unwrap_or_default())),
            generations: Cell::new(0),
            device: RefCell::new(None),
            circle: RefCell::new(None),
            logins: store::Logins::new(),
            again: RefCell::new(None),
            adding: RefCell::default(),
            setup: RefCell::new(None),
            awaited: RefCell::new(None),
            welcoming: RefCell::new(None),
            welcomed: Cell::new(saved.welcomed),
            nearby: RefCell::new(None),
            found: RefCell::default(),
            own_peer: RefCell::new(None),
            watching: RefCell::default(),
            written: RefCell::new(None),
            themes: RefCell::default(),
        });
        this.read_config();
        this.build();
        if !was_used {
            let first = this.desk.borrow_mut().first_start();
            this.respond(first);
            this.own_look.set(true);
        } else if !this.own_look.get() {
            this.adopt();
        }
        actions::install(&this);
        this.watch_config();
        // Events from every hub, applied in order on the main loop.
        let weak = Rc::downgrade(&this);
        glib::spawn_future_local(async move {
            while let Ok(envelope) = received.recv().await {
                let Some(app) = weak.upgrade() else { return };
                app.handle(envelope);
            }
        });
        if this.state.borrow().machines.is_empty() && !this.welcomed.get() {
            this.show_welcome();
        }
        this.load_logins();
        this.look_here();
        this.watch_updates();
        // The agents record their limits as they work.
        let weak = Rc::downgrade(&this);
        glib::timeout_add_local(USAGE, move || match weak.upgrade() {
            Some(app) => {
                app.load_usage();
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });
        let weak = Rc::downgrade(&this);
        glib::timeout_add_local(COUNT, move || match weak.upgrade() {
            Some(app) => {
                app.count_usage();
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });
        // A connection waiting out its backoff tries again when the
        // network comes back.
        let weak = Rc::downgrade(&this);
        gio::NetworkMonitor::default().connect_network_changed(move |_, available| {
            if available && let Some(app) = weak.upgrade() {
                app.reconnect_all();
            }
        });
        this.changed();
        this
    }

    fn build(self: &Rc<Self>) {
        let sidebar = sidebar::Sidebar::new(self);
        let tabs = TabBar::new();
        let status = StatusBar::new();
        let picker = Picker::new();
        let hints = Hints::new();
        let invite = InviteSheet::new();
        let ending = AskCard::new(true);
        let request = RequestCard::new();
        let asks = AskCard::new(false);

        let strip = widgets::hbox(8);
        strip.add_css_class("strip");
        strip.add_css_class("top");
        let controls = [gtk::PackType::Start, gtk::PackType::End].map(gtk::WindowControls::new);
        strip.append(&controls[0]);
        let unfold = Unfold::new();
        sidebar::runs(self, &unfold.button, "sidebar.toggle");
        strip.append(&unfold.root);
        let detail = widgets::label("", &["detail"]);
        detail.set_ellipsize(gtk::pango::EllipsizeMode::End);
        // Either of them is there, and has all of the room.
        detail.set_hexpand(true);
        strip.append(&detail);
        tabs.root.set_hexpand(true);
        strip.append(&tabs.root);
        strip.append(&controls[1]);
        let bar = gtk::WindowHandle::new();
        bar.set_child(Some(&strip));

        let weak = Rc::downgrade(self);
        let area = Area::new(move |width, height| {
            weak.upgrade()
                .map(|app| app.area_resized(width, height))
                .unwrap_or_default()
        });
        // The keyboard's place while no terminal and no field has it.
        area.set_focusable(true);
        area.set_overflow(gtk::Overflow::Hidden);
        area.set_hexpand(true);
        area.set_vexpand(true);
        let welcome = Welcome::new(self);
        let windows = gtk::Overlay::new();
        windows.set_child(Some(&area));
        windows.add_overlay(&welcome.root);
        windows.add_overlay(&hints);
        windows.add_overlay(&picker.root);

        let main = widgets::vbox(0);
        main.append(&bar);
        main.append(&windows);
        main.append(&status.root);
        let split = gtk::Paned::new(gtk::Orientation::Horizontal);
        split.add_css_class("sidebar-split");
        split.set_focusable(false);
        split.set_shrink_start_child(false);
        split.set_shrink_end_child(false);
        let weak = Rc::downgrade(self);
        split.connect_max_position_notify(move |_| {
            if let Some(app) = weak.upgrade() {
                app.place_sidebar();
            }
        });
        let weak = Rc::downgrade(self);
        split.connect_position_notify(move |split| {
            if let Some(app) = weak.upgrade() {
                app.sidebar_dragged(split);
            }
        });
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&split));
        overlay.add_overlay(&invite.root);
        overlay.add_overlay(&ending.root);
        overlay.add_overlay(&request.root);
        overlay.add_overlay(&asks.root);
        self.window.set_content(Some(&overlay));

        self.listen(&tabs, &status, &picker);
        let weak = Rc::downgrade(self);
        invite.on_act(move |action| {
            if let Some(app) = weak.upgrade() {
                app.click(action.map_or(Click::Away, |action| Click::Sheet { action }));
            }
        });
        let weak = Rc::downgrade(self);
        ending.on_answer(move |answer| {
            if let Some(app) = weak.upgrade() {
                let answer = answer.map(|index| SheetAction::Answer { index });
                let action = answer.unwrap_or(SheetAction::Close);
                app.click(Click::Sheet { action });
            }
        });
        let weak = Rc::downgrade(self);
        asks.on_answer(move |answer| {
            if let (Some(app), Some(index)) = (weak.upgrade(), answer) {
                app.click(Click::Answer { index });
            }
        });
        let weak = Rc::downgrade(self);
        request.on_answer(move |hub, id, answer| {
            if let Some(app) = weak.upgrade() {
                app.click(Click::Request { hub, id, answer });
            }
        });
        let _ = self.ui.set(Ui {
            overlay,
            split,
            main,
            sidebar,
            unfold,
            controls,
            tabs,
            bar,
            detail,
            area,
            welcome,
            status,
            picker,
            hints,
            invite,
            ending,
            request,
            asks,
            settings: RefCell::new(None),
        });
        self.listen_to_keys();
        self.listen_to_window();
    }

    fn listen(self: &Rc<Self>, tabs: &TabBar, status: &StatusBar, picker: &Picker) {
        let with = |action: fn(&Rc<App>, Click)| {
            let weak = Rc::downgrade(self);
            move |click| {
                if let Some(app) = weak.upgrade() {
                    action(&app, click);
                }
            }
        };
        let click = with(App::click);
        tabs.on_tab(move |index| click(Click::Tab { index }));
        let click = with(App::click);
        tabs.on_close(move |index| click(Click::CloseTab { index }));
        let weak = Rc::downgrade(self);
        tabs.on_room(move |count| {
            if let Some(app) = weak.upgrade() {
                app.desk.borrow_mut().set_tabs_room(count);
                // Once GTK is through with the bar.
                app.changed();
            }
        });
        let click = with(App::click);
        picker.on_pick(move |index| click(Click::Pick { index }));
        let click = with(App::click);
        picker.on_strip(move |part| click(Click::Strip { part }));
        let click = with(App::click);
        picker.on_away(move || click(Click::Away));
        let click = with(App::click);
        picker.on_connect(move |answer| click(Click::Connect { answer }));
        for on_typed in [true, false] {
            let weak = Rc::downgrade(self);
            // The answer may change the field's text, which it takes only
            // once it is through with this change; before the next key.
            let typed = move |text: &str| {
                let (weak, text) = (weak.clone(), text.to_owned());
                glib::idle_add_local_full(glib::Priority::HIGH, move || {
                    if let Some(app) = weak.upgrade() {
                        let response = app.desk.borrow_mut().typed(&text);
                        app.respond(response);
                    }
                    glib::ControlFlow::Break
                });
            };
            if on_typed {
                picker.on_typed(typed);
            } else {
                status.on_typed(typed);
            }
        }
        let weak = Rc::downgrade(self);
        status.on_run(move |command| {
            if let Some(app) = weak.upgrade() {
                // What is set up lies over all that the commands are about.
                if !app.close_setup() {
                    app.run(command);
                }
            }
        });
        let weak = Rc::downgrade(self);
        status.on_menu(move |button| {
            if let Some(app) = weak.upgrade() {
                let keyboard = app.desk.borrow().options().keyboard;
                crate::desk::menu::open(button, &app.commands.borrow(), keyboard);
            }
        });
        let weak = Rc::downgrade(self);
        status.on_waiting(move || {
            if let Some(app) = weak.upgrade() {
                app.run("waiting.next");
            }
        });
    }

    fn listen_to_window(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.window.connect_is_active_notify(move |window| {
            let Some(app) = weak.upgrade() else { return };
            if window.is_active() {
                // What arrived while the window was away is seen now, and
                // the user looks at the terminals here, not elsewhere.
                app.claim_terminals();
                app.changed();
            }
        });
        let weak = Rc::downgrade(self);
        self.window.connect_close_request(move |_| {
            if let Some(app) = weak.upgrade() {
                app.save();
            }
            glib::Propagation::Proceed
        });
        let look = adw::StyleManager::default();
        let weak = Rc::downgrade(self);
        look.connect_dark_notify(move |_| {
            if let Some(app) = weak.upgrade() {
                app.dress();
            }
        });
        let weak = Rc::downgrade(self);
        look.connect_monospace_font_name_notify(move |_| {
            if let Some(app) = weak.upgrade() {
                app.dress();
            }
        });
    }

    pub fn present(&self) {
        self.window.present();
    }

    // MARK: - The desk

    /// Carries out what the desk asks for and draws what it is now.
    fn respond(self: &Rc<Self>, response: Response) {
        if let Some(source) = self.waiting.take() {
            source.remove();
        }
        if let Some(wait) = response.wait_ms {
            let weak = Rc::downgrade(self);
            let after = Duration::from_millis(wait.into());
            let source = glib::timeout_add_local_once(after, move || {
                if let Some(app) = weak.upgrade() {
                    app.waiting.take();
                    let response = app.desk.borrow_mut().timeout();
                    app.respond(response);
                }
            });
            self.waiting.replace(Some(source));
        }
        // What is brought into view may stand in a conversation that is only
        // now on show.
        let (after, now): (Vec<_>, Vec<_>) = response
            .effects
            .into_iter()
            .partition(|effect| matches!(effect, Effect::Reveal { .. }));
        for effect in now {
            self.carry_out(effect);
        }
        self.show();
        for effect in after {
            self.carry_out(effect);
        }
    }

    /// Runs one of the desk's commands, for buttons.
    pub fn run(self: &Rc<Self>, command: &str) {
        let response = self.desk.borrow_mut().run(command);
        self.respond(response);
    }

    /// The first keys a command has, in symbols.
    pub fn keys_of(&self, command: &str) -> String {
        let commands = self.commands.borrow();
        let found = commands.iter().find(|known| known.name == command);
        let keys = found.and_then(|command| command.shown.first());
        keys.cloned().unwrap_or_default()
    }

    pub fn click(self: &Rc<Self>, click: Click) {
        let response = self.desk.borrow_mut().click(click);
        self.respond(response);
    }

    /// Says something in the status line.
    pub fn say(self: &Rc<Self>, text: &str, error: bool) {
        self.desk.borrow_mut().say(text, error);
        self.changed();
    }

    /// The windows have this much space now; answers with their places.
    fn area_resized(
        self: &Rc<Self>,
        width: i32,
        height: i32,
    ) -> Vec<(gtk::Widget, mphant_desk::Rect)> {
        let (cell_width, cell_height) = self.metrics.borrow().cell;
        let shown = {
            let mut desk = self.desk.borrow_mut();
            desk.set_area(
                width.into(),
                height.into(),
                cell_width.into(),
                cell_height.into(),
            );
            desk.shown()
        };
        // Everything else that follows is drawn once GTK is through.
        self.changed();
        self.places(&shown)
    }

    /// Everything is drawn again on the next idle.
    pub fn changed(self: &Rc<Self>) {
        if self.refresh_queued.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        glib::idle_add_local_full(glib::Priority::HIGH_IDLE, move || {
            if let Some(app) = weak.upgrade() {
                app.refresh_queued.set(false);
                app.show();
                let settings = app.ui().settings.borrow().clone();
                if let Some(settings) = settings {
                    settings.update(&app);
                }
                if app.welcoming.borrow().is_some() {
                    app.ui().welcome.update(&app);
                }
            }
            glib::ControlFlow::Break
        });
    }

    fn ui(&self) -> &Ui {
        self.ui.get().expect("built")
    }

    /// Draws what the desk shows now.
    fn show(self: &Rc<Self>) {
        let ui = self.ui();
        let mut shown = self.desk.borrow().shown();
        self.show_windows(&shown);
        self.turns_over(&shown);
        ui.area.set(self.places(&shown));
        let focused = shown.windows.iter().find(|w| w.focused);
        let session = focused.and_then(|w| match &w.view {
            View::Session { session, .. }
            | View::Files { session, .. }
            | View::File { session, .. }
            | View::Diff { session, .. }
            | View::Execution { session }
            | View::Subagents { session }
            | View::Subagent { session, .. }
            | View::Page { session, .. } => Some(session),
            View::Empty | View::Help | View::Overview | View::Diagnosis { .. } => None,
        });

        self.set_side(shown.sidebar.right);
        ui.sidebar.root.set_visible(shown.sidebar.visible);
        set_class(&ui.split, "keyed", shown.sidebar.focused);
        let hidden = !shown.sidebar.visible;
        ui.unfold.root.set_visible(hidden);
        if hidden {
            let keys = self.keys_of("sidebar.toggle");
            ui.unfold
                .show(shown.sidebar.right, shown.status.waiting > 0, &keys);
        }
        // Over the sidebar are those of its own side.
        let [start, end] = &ui.controls;
        start.set_visible(hidden || shown.sidebar.right);
        end.set_visible(hidden || !shown.sidebar.right);
        ui.sidebar.show(self, &shown.sidebar, session);
        ui.sidebar.show_keys(&self.commands.borrow());
        ui.status.show_keys(|command| self.keys_of(command));
        ui.tabs
            .show(&shown.tabs, shown.tabs_before, shown.tabs_after);
        let one = shown.tabs.len() < 2;
        ui.bar
            .set_visible(!one || hidden || self.has_buttons(shown.sidebar.right));
        ui.detail.set_visible(one);
        {
            let state = self.state.borrow();
            let detail = session
                .and_then(|session| state.session(session))
                .map(|(machine, session)| {
                    let machine = state.has_several().then(|| machine.name());
                    model::session_detail(session, machine.as_deref())
                })
                .unwrap_or_default();
            if ui.detail.text() != detail {
                ui.detail.set_text(&detail);
            }
        }
        let is_left = {
            let over = self.welcoming.borrow();
            over.as_ref().is_some_and(|over| *over != views(&shown))
        };
        if is_left {
            self.leave_welcome();
        }
        let welcomes = self.welcoming.borrow().is_some();
        ui.welcome.root.set_visible(welcomes);
        ui.area.set_opacity(if welcomes { 0.0 } else { 1.0 });
        let title = match shown.status.name.as_str() {
            "" => "Miniphant",
            title => title,
        };
        if self.window.title().as_deref() != Some(title) {
            self.window.set_title(Some(title));
        }
        let view = focused.map_or(&View::Empty, |window| &window.view);
        ui.status
            .show(&shown.status, view, shown.mode, shown.prompt.as_ref());
        if self.setup.borrow().is_some() {
            ui.status.gives_keys_away();
        }
        // What a new session can start with may have changed since.
        let opening = shown.picker.is_some()
            && self
                .shown
                .borrow()
                .as_ref()
                .is_none_or(|before| before.picker.is_none());
        if self.state.borrow().hidden
            && let Some(picker) = &mut shown.picker
        {
            // Nobody looks for them.
            picker.looking = None;
        }
        let within = shown.picker.as_ref().and_then(|picker| {
            let window = shown.windows.iter().find(|w| Some(w.id) == picker.window)?;
            Some(window.frame)
        });
        ui.picker.show(shown.picker.as_ref(), within);
        ui.hints.show(&shown.hints);
        let (invite, ending) = match &shown.sheet {
            Some(Sheet::Invite(invite)) => (Some(invite), None),
            Some(Sheet::End(ending)) => (None, Some(ending)),
            None => (None, None),
        };
        let is_here = invite.is_some_and(|sheet| {
            let state = self.state.borrow();
            let mut machines = state.machines.iter();
            machines.any(|m| m.is_local() && m.name() == sheet.machine)
        });
        ui.invite.show(invite, is_here, self.window.height());
        ui.ending.show(ending);
        ui.request.show(shown.request.as_ref());
        ui.asks.show(shown.asks.as_ref());
        if shown.picker.is_none() {
            self.stop_finding();
        }
        self.shown.replace(Some(shown));
        self.focus();
        self.report_seen();
        self.save_soon();
        if opening {
            self.load_start_options();
        }
    }

    /// Whether the desktop puts buttons such as Close where the sidebar is
    /// not: at the window's left when that is at the `right`. A tiling one
    /// has none.
    fn has_buttons(&self, right: bool) -> bool {
        gtk::Settings::default()
            .and_then(|settings| settings.gtk_decoration_layout())
            .is_some_and(|layout| {
                let (start, end) = layout.split_once(':').unwrap_or((&layout, ""));
                !if right { start } else { end }.is_empty()
            })
    }

    /// Whether a menu or a list is open, which has the keyboard until it
    /// closes. GTK may leave it in one that is not on show any more.
    fn in_menu(&self) -> bool {
        let on = gtk::prelude::GtkWindowExt::focus(&self.window);
        on.and_then(|on| on.ancestor(gtk::Popover::static_type()))
            .is_some_and(|menu| menu.is_visible())
    }

    /// Gives the keyboard to what the desk says has it.
    fn focus(self: &Rc<Self>) {
        let ui = self.ui();
        let shown = self.shown.borrow();
        let Some(shown) = shown.as_ref() else { return };
        let terminal = self.typing_into(shown);
        let input = self.input.get().expect("built");
        if self.in_menu() {
            input.attend(None);
            return;
        }
        if let Some(setup) = &*self.setup.borrow() {
            let terminal = setup.terminal();
            input.attend(Some(terminal));
            if !terminal.vte.has_focus() {
                terminal.vte.grab_focus();
                let weak = Rc::downgrade(input);
                glib::idle_add_local_once(move || {
                    if let Some(input) = weak.upgrade() {
                        input.refocus();
                    }
                });
            }
            return;
        }
        // In an agent's Normal mode keys are commands, whatever the user
        // writes in.
        let writes = matches!(shown.mode, Mode::Insert | Mode::Program);
        input.attend(terminal.as_ref().filter(|_| writes));
        if self.is_covered() {
            return;
        }
        // What only takes keys has no field.
        let is_asked = shown.picker.as_ref().is_some_and(|picker| {
            let connect = picker.connect.as_ref();
            connect.is_some_and(|connect| connect.state != ConnectState::Connecting)
        });
        if shown.sheet.is_some() || is_asked {
            input.attend(None);
            ui.area.grab_focus();
            return;
        }
        let field = match shown.mode {
            Mode::Pick => Some(ui.picker.field()),
            Mode::Prompt => Some(ui.status.field()),
            _ => None,
        };
        let now = gtk::prelude::GtkWindowExt::focus(&self.window);
        if let Some(field) = field {
            if now.as_ref() != Some(field.upcast_ref()) {
                field.grab_focus_without_selecting();
            }
            return;
        }
        if ui.welcome.root.is_visible() && !shown.sidebar.focused {
            if now.is_none_or(|now| !now.is_ancestor(&ui.welcome.root)) {
                ui.welcome.form().focus();
            }
            return;
        }
        let field = self.composer(shown).map(|talk| talk.field());
        let wanted: gtk::Widget = match (&terminal, field) {
            (Some(terminal), _) => terminal.vte.clone().upcast(),
            (None, Some(field)) => field.upcast(),
            (None, None) => match self.page_with_keys(shown) {
                Some((page, is_typed)) => {
                    page.set_typed(is_typed);
                    page.view.clone().upcast()
                }
                None => (self.reader(shown)).unwrap_or_else(|| ui.area.clone().upcast()),
            },
        };
        if now.as_ref() != Some(&wanted) {
            wanted.grab_focus();
            let weak = Rc::downgrade(input);
            glib::idle_add_local_once(move || {
                if let Some(input) = weak.upgrade() {
                    input.refocus();
                }
            });
        }
    }

    /// The terminal with the keyboard, when one has it.
    fn typing_into(&self, shown: &Shown) -> Option<Rc<crate::terminal::Terminal>> {
        if shown.sidebar.focused || matches!(shown.mode, Mode::Pick | Mode::Prompt) {
            return None;
        }
        let window = shown.windows.iter().find(|w| w.focused)?;
        if window.part != Part::Terminal || window.frozen {
            return None;
        }
        self.session_pane(window.id).map(|pane| pane.terminal())
    }

    /// The text or the messages that are read with the keyboard: a screen reader
    /// goes by what has it, though the desk takes the keys.
    fn reader(&self, shown: &Shown) -> Option<gtk::Widget> {
        let window = shown.windows.iter().find(|w| w.focused)?;
        if shown.sidebar.focused || window.part != Part::Reading {
            return None;
        }
        self.text(window.id)
            .map(|text| text.upcast())
            .or_else(|| match window.view {
                View::Session { chat: false, .. } => None,
                _ => Some(self.conversation(window.id)?.reader().clone()),
            })
    }

    /// The conversation whose own field has the keyboard.
    fn composer(&self, shown: &Shown) -> Option<Rc<crate::desk::talk::Talk>> {
        if shown.sidebar.focused || matches!(shown.mode, Mode::Pick | Mode::Prompt) {
            return None;
        }
        let window = shown.windows.iter().find(|w| w.focused)?;
        let writes = window.part == Part::Composer
            && window.composer.is_some()
            && window.question.as_ref().is_none_or(|q| q.writing);
        self.talk(window.id).filter(|_| writes)
    }

    /// Scrolls the card in a window, or without one that over them all.
    fn scroll_card(&self, window: Option<WindowId>, by: Scroll) {
        let ui = self.ui();
        match window {
            Some(window) => {
                if let Some(talk) = self.talk(window) {
                    talk.scroll_card(by);
                }
            }
            None if ui.request.root.is_visible() => ui.request.scroll(by),
            None if ui.asks.root.is_visible() => ui.asks.scroll(by),
            None => ui.ending.scroll(by),
        }
    }

    /// Whether the settings or a sheet lies over the window, with the
    /// keyboard.
    fn is_covered(&self) -> bool {
        self.window.visible_dialog().is_some() || self.ui().settings.borrow().is_some()
    }

    // MARK: - What the user looks at

    /// Whether the session is on screen in the focused window.
    fn is_in_front(&self, session: &SessionRef) -> bool {
        self.window.is_active()
            && self.shown.borrow().as_ref().is_some_and(|shown| {
                shown.windows.iter().any(
                    |w| matches!(&w.view, View::Session { session: shown, .. } if shown == session),
                )
            })
    }

    /// Tells the hubs of finished sessions that are on screen, and takes the
    /// notifications of the ones on screen away.
    fn report_seen(self: &Rc<Self>) {
        if !self.window.is_active() {
            return;
        }
        let sessions: Vec<SessionRef> = self
            .shown
            .borrow()
            .iter()
            .flat_map(|shown| &shown.windows)
            .filter_map(|w| match &w.view {
                View::Session { session, .. } => Some(session.clone()),
                _ => None,
            })
            .collect();
        for session in sessions {
            let is_news = {
                let mut state = self.state.borrow_mut();
                let machine = state.machine_mut(&session.machine);
                machine.is_some_and(|machine| machine.see(&session.session))
            };
            if is_news {
                notify::withdraw(&self.app, &notify::session_id(&session));
                let command = mphant_protocol::Command::Seen {
                    session: session.session.clone(),
                };
                self.call(&session.machine, command, |_, _| {});
            }
        }
    }

    /// Opens what a notification is about.
    pub fn open(self: &Rc<Self>, target: Option<Target>) {
        self.close_settings();
        if let Some(Target::Notice(machine, notice, _)) = &target {
            self.seen_notice(machine, *notice);
        }
        if let Some(session) = target.and_then(|target| target.session()) {
            notify::withdraw(&self.app, &notify::session_id(&session));
            let response = self.desk.borrow_mut().open(session);
            self.respond(response);
        }
        self.present();
    }

    // MARK: - Settings over the window

    pub fn open_settings(self: &Rc<Self>, page: SettingsPage) {
        self.awaited.take();
        self.state.borrow_mut().settings = Some(page);
        let ui = self.ui();
        if ui.settings.borrow().is_none() {
            let settings = settings::Settings::new(self);
            ui.overlay.add_overlay(&settings.root);
            // Whoever wants in stands over everything.
            settings
                .root
                .insert_before(&ui.overlay, Some(&ui.request.root));
            // What lies under the sheet keeps its state, out of reach of the
            // pointer and of Tab meanwhile.
            ui.split.set_can_target(false);
            ui.split.set_can_focus(false);
            settings.update(self);
            settings.focus();
            ui.settings.replace(Some(settings));
        }
        self.changed();
    }

    pub fn close_settings(self: &Rc<Self>) {
        self.awaited.take();
        self.desk.borrow_mut().leave_import();
        self.state.borrow_mut().settings = None;
        let ui = self.ui();
        if let Some(settings) = ui.settings.take() {
            ui.overlay.remove_overlay(&settings.root);
            ui.split.set_can_target(true);
            ui.split.set_can_focus(true);
        }
        self.changed();
    }

    /// Reads the configuration file.
    fn read_config(self: &Rc<Self>) {
        self.written.take();
        self.read_themes();
        let problems = match config::read() {
            Ok(text) => {
                let mut desk = self.desk.borrow_mut();
                desk.set_config_file(&config::path().to_string_lossy());
                desk.configure(&text)
            }
            Err(e) => {
                eprintln!("miniphant: cannot read the configuration file: {e}");
                let why = tr(
                    "Make config.toml readable for you",
                    "config.toml を読めるようにしてください",
                );
                self.desk.borrow_mut().say(why, true);
                vec![why.to_owned()]
            }
        };
        self.commands.replace(self.desk.borrow().commands());
        self.state.borrow_mut().problems = problems;
        self.dress();
    }

    /// Whether the user's themes are others now.
    fn read_themes(&self) -> bool {
        let now = mphant_desk::theme_files(&config::themes());
        let is_new = *self.themes.borrow() != now;
        if is_new {
            self.state.borrow_mut().problems = self.desk.borrow_mut().set_themes(&now);
            self.themes.replace(now);
        }
        is_new
    }

    /// Reads the configuration file, unless it says what the app itself wrote
    /// into it, which counts already.
    fn config_changed(self: &Rc<Self>) {
        if self.read_themes() {
            self.dress();
        }
        let is_own = {
            let written = self.written.borrow();
            let is = |own: &String| config::read().is_ok_and(|text| text == *own);
            written.as_ref().is_some_and(is)
        };
        if !is_own {
            self.read_config();
        }
    }

    fn watch_config(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let watching = config::watch(move || {
            if let Some(app) = weak.upgrade() {
                app.config_changed();
            }
        });
        self.watching.replace(watching);
    }

    /// Once, where the app was used before it had a look of its own: writes down
    /// what it wore of Ghostty's configuration until then.
    fn adopt(self: &Rc<Self>) {
        let Some(response) = self.desk.borrow_mut().adopt(import::ghostty()) else {
            return;
        };
        let writes = |effect: &Effect| matches!(effect, Effect::WriteConfig(_));
        let writes = response.effects.iter().any(writes);
        self.respond(response);
        if !writes || self.written.borrow().is_some() {
            self.own_look.set(true);
            self.save();
        }
    }

    // MARK: - The settings of the configuration file

    pub fn settings(&self) -> mphant_desk::Settings {
        self.desk.borrow().settings()
    }

    /// What a machine can run agents with; nothing until it has said.
    pub fn harnesses(&self, machine: &str) -> Vec<HarnessRow> {
        self.desk.borrow().harnesses(machine)
    }

    /// One of them, by its key.
    pub fn setting(&self, key: &str) -> Option<Setting> {
        let pages = self.settings().pages.into_iter();
        let mut rows = pages
            .flat_map(|page| page.groups)
            .flat_map(|group| group.rows);
        rows.find(|setting| setting.key == key)
    }

    /// Changes one with the desk, over what the file says now.
    pub fn change(self: &Rc<Self>, change: impl FnOnce(&mut Desk) -> Response) {
        self.config_changed();
        let response = change(&mut self.desk.borrow_mut());
        self.respond(response);
        // What was tried out before is over, also when nothing is written.
        self.dress();
    }

    /// Puts on what the desk changed in the configuration.
    fn use_config(self: &Rc<Self>) {
        self.commands.replace(self.desk.borrow().commands());
        self.dress();
    }

    /// What another terminal has, to choose from.
    pub fn import_sheet(&self) -> Option<ImportSheet> {
        self.desk.borrow().import_sheet()
    }

    pub fn turn_import(self: &Rc<Self>, id: &str, on: bool) {
        self.desk.borrow_mut().turn_import(id, on);
        self.changed();
    }

    /// The row of the first start that leads to an import.
    pub fn import_offer(&self) -> Option<ImportOffer> {
        self.desk.borrow().import_offer()
    }

    pub fn import_to_undo(&self) -> Option<String> {
        self.desk.borrow().import_to_undo()
    }

    /// Wears a setting without keeping it; with none, what is kept.
    pub fn preview(self: &Rc<Self>, key: &str, value: Option<SettingValue>) {
        match value {
            Some(value) => self.desk.borrow_mut().preview_setting(key, value),
            None => self.desk.borrow_mut().end_preview(),
        }
        self.dress();
    }

    /// While colours are tried out nothing lies between them and the user.
    pub fn show_true_colours(&self, on: bool) {
        if let Some(settings) = &*self.ui().settings.borrow() {
            set_class(&settings.root, "clear", on);
        }
    }

    /// The next key pressed is the setting's.
    pub fn await_key(self: &Rc<Self>, key: &str) {
        self.awaited.replace(Some(key.to_owned()));
        self.changed();
    }

    pub fn awaits(&self, key: &str) -> bool {
        self.awaited.borrow().as_deref() == Some(key)
    }

    pub fn set_tells(self: &Rc<Self>, tells: Tells) {
        self.state.borrow_mut().tells = tells;
        self.save();
        self.changed();
    }

    /// Puts the colours and the font on that count now.
    fn dress(self: &Rc<Self>) {
        let look = adw::StyleManager::default();
        let theme = self.desk.borrow().options().theme;
        // With nothing borrowed: it says at once that the colours are others,
        // and all of this runs in the middle of it, which leaves nothing to do.
        look.set_color_scheme(match theme {
            mphant_desk::config::Theme::System => adw::ColorScheme::Default,
            mphant_desk::config::Theme::Light => adw::ColorScheme::ForceLight,
            mphant_desk::config::Theme::Dark => adw::ColorScheme::ForceDark,
        });
        let own = FontDescription::from_string(&look.monospace_font_name());
        let size = f64::from(own.size()) / f64::from(gtk::pango::SCALE);
        let worn = {
            let mut desk = self.desk.borrow_mut();
            desk.set_usual_font(None, size);
            desk.look(look.is_dark())
        };
        let mut font = own;
        if let Some(family) = &worn.font {
            font.set_family(family);
        }
        font.set_size((worn.font_size * f64::from(gtk::pango::SCALE)) as i32);
        self.zoom.set(if size > 0.0 {
            worn.font_size / size
        } else {
            1.0
        });
        theme::set(&worn.palette, worn.opacity, &font);
        if *self.colors.borrow() != worn.colors || self.opacity.get() != worn.opacity {
            self.colors.replace(worn.colors);
            self.opacity.set(worn.opacity);
            self.use_colors();
        }
        let manner = Manner::of(font, self.desk.borrow().options());
        if self.metrics.borrow().manner != manner {
            self.metrics.replace(Metrics::of(manner));
            self.use_metrics();
            if let Some(ui) = self.ui.get() {
                self.area_resized(ui.area.width(), ui.area.height());
            }
        }
        self.changed();
    }

    // MARK: - The first start

    pub fn show_welcome(self: &Rc<Self>) {
        self.close_settings();
        let over = views(&self.desk.borrow().shown());
        self.welcoming.replace(Some(over));
        self.look_here();
        self.load_start_options();
        self.find_imports();
        self.ui().welcome.update(self);
        self.welcome_form().focus_on("here");
        self.changed();
    }

    /// It is finished once there is a machine to work on.
    pub fn leave_welcome(self: &Rc<Self>) {
        self.welcoming.take();
        if !self.state.borrow().machines.is_empty() && !self.welcomed.replace(true) {
            self.save();
        }
        self.changed();
    }

    pub fn welcome_form(&self) -> Rc<Form> {
        self.ui().welcome.form()
    }

    /// Puts the sidebar at the left or the right of the windows.
    fn set_side(self: &Rc<Self>, right: bool) {
        let ui = self.ui();
        let sidebar: &gtk::Widget = ui.sidebar.root.upcast_ref();
        let (split, main) = (&ui.split, ui.main.upcast_ref());
        let (first, last) = if right {
            (main, sidebar)
        } else {
            (sidebar, main)
        };
        if split.start_child().as_ref() == Some(first) {
            return;
        }
        split.set_start_child(gtk::Widget::NONE);
        split.set_end_child(gtk::Widget::NONE);
        split.set_start_child(Some(first));
        split.set_end_child(Some(last));
        split.set_resize_start_child(right);
        split.set_resize_end_child(!right);
        ui.sidebar.set_side(right);
        let (unfold, strip) = (&ui.unfold.root, ui.unfold.root.parent());
        if let Some(strip) = strip.and_downcast::<gtk::Box>() {
            let [start, end] = &ui.controls;
            // Beside the desktop's buttons, which stay at the window's edge.
            let before = if right {
                end.prev_sibling().filter(|before| before != unfold)
            } else {
                Some(start.clone().upcast())
            };
            if before.is_some() {
                strip.reorder_child_after(unfold, before.as_ref());
            }
        }
        self.place_sidebar();
    }

    /// How wide the sidebar is while the line beside it stands at 0; counted
    /// from the other end when it is at the right.
    fn sidebar_edge(&self) -> Option<i32> {
        let split = &self.ui.get()?.split;
        let right = split.end_child().as_ref() == Some(self.ui().sidebar.root.upcast_ref());
        // As far right as the line goes, the sidebar has its least width.
        right.then(|| split.max_position().saturating_add(sidebar::LEAST))
    }

    /// Gives the sidebar the width the user gave it.
    fn place_sidebar(&self) {
        let Some(ui) = self.ui.get() else { return };
        let width = self.state.borrow().sidebar_width;
        ui.split.set_position(match self.sidebar_edge() {
            // Not laid out yet.
            Some(edge) if ui.split.width() == 0 || edge < width => return,
            Some(edge) => edge - width,
            None => width,
        });
    }

    /// Keeps a dragged sidebar within its bounds and remembers its width.
    fn sidebar_dragged(self: &Rc<Self>, split: &gtk::Paned) {
        if split.width() == 0 || self.ui.get().is_none() {
            return;
        }
        let now = self
            .sidebar_edge()
            .map_or(split.position(), |edge| edge - split.position());
        let wanted = sidebar::width(now);
        if now != wanted {
            split.set_position(
                split.position()
                    + if self.sidebar_edge().is_some() {
                        now - wanted
                    } else {
                        wanted - now
                    },
            );
            return;
        }
        if self.state.borrow().sidebar_width != wanted {
            self.state.borrow_mut().sidebar_width = wanted;
            self.save_soon();
        }
    }

    // MARK: - What is kept

    /// Writes the state down in a moment, when it changed: at most once a
    /// second, however much is typed.
    fn save_soon(self: &Rc<Self>) {
        if self.save_queued.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(Duration::from_secs(1), move || {
            if let Some(app) = weak.upgrade() {
                app.save_queued.set(false);
                let now = (app.state.borrow().sidebar_width, app.desk.borrow().save());
                if *app.saved.borrow() != now {
                    app.write_down(now.1);
                }
            }
        });
    }

    pub fn save(&self) {
        let desk = self.desk.borrow().save();
        self.write_down(desk);
    }

    /// `desk` is what [`Desk::save`] says now.
    fn write_down(&self, desk: String) {
        let state = self.state.borrow();
        let saved = store::Saved {
            tells: state.tells.clone(),
            welcomed: self.welcomed.get(),
            own_look: self.own_look.get(),
            machines: state
                .machines
                .iter()
                .map(|m| store::Record {
                    id: m.id.clone(),
                    name: m.custom_name.clone(),
                    hub_name: m.hub_name.clone(),
                    answered: if m.connected() {
                        Some(model::now())
                    } else {
                        m.answered
                    },
                    ssh: m.ssh.clone(),
                    hub: m.fingerprint.map(|hub| hex::encode(&hub)),
                    here: m.is_local(),
                    away: !m.shown,
                })
                .collect(),
            hidden: state.hidden,
            updates_off: state.updates.off,
            updates_checked: state.updates.checked,
            sidebar_width: Some(state.sidebar_width),
            size: Some(self.window.default_size()),
            desk: Some(desk),
        };
        if let Err(e) = store::save(&saved) {
            eprintln!("miniphant: cannot save the app's state: {e}");
        }
        self.saved
            .replace((state.sidebar_width, saved.desk.unwrap_or_default()));
    }
}
