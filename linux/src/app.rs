//! The app: its state, the window, and the desk, which decides what the
//! window shows and what a key means. Everything the user does ends in
//! [`App::respond`]; everything on screen comes from [`App::show`].

mod adding;
mod effects;
mod events;
mod keyboard;
mod machines;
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
use mphant_client::nearby::{Found, Nearby};
use mphant_desk::palette::{self, TerminalColors};
use mphant_desk::{
    Click, CommandInfo, ConnectState, Desk, Mode, Part, Response, SessionRef, Shown, View, WindowId,
};

use crate::desk::connect::RequestCard;
use crate::desk::head::WindowHead;
use crate::desk::hints::Hints;
use crate::desk::invite::InviteSheet;
use crate::desk::picker::Picker;
use crate::desk::status::StatusBar;
use crate::desk::tabs::TabBar;
use crate::desk::theme;
use crate::ghostty::Ghostty;
use crate::hub::Envelope;
use crate::input::Input;
use crate::l10n::{japanese, tr};
use crate::model::{self, Machine, Theme};
use crate::notify::{self, Target};
use crate::panes::Area;
use crate::terminal::Metrics;
use crate::{actions, config, settings, sidebar, store, widgets};
use keyboard::{Held, Retyping};
use windows::{Pane, SessionPane};

/// How often the agents' limits are asked for.
const USAGE: Duration = Duration::from_secs(300);

/// The pages of the settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsPage {
    General,
    Machines,
    Devices,
    Relay,
    About,
}

impl SettingsPage {
    pub const ALL: [SettingsPage; 5] = [
        SettingsPage::General,
        SettingsPage::Machines,
        SettingsPage::Devices,
        SettingsPage::Relay,
        SettingsPage::About,
    ];

    pub fn title(self) -> &'static str {
        match self {
            SettingsPage::General => tr("General", "一般"),
            SettingsPage::Machines => tr("Machines", "マシン"),
            SettingsPage::Devices => tr("Devices", "デバイス"),
            SettingsPage::Relay => tr("Relay", "中継"),
            SettingsPage::About => tr("About", "情報"),
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            SettingsPage::General => "settings",
            SettingsPage::Machines => "server",
            SettingsPage::Devices => "smartphone",
            SettingsPage::Relay => "waypoints",
            SettingsPage::About => "info",
        }
    }
}

pub struct State {
    pub machines: Vec<Machine>,
    pub theme: Theme,
    /// Miniphant's own colours rather than the terminal's, as chosen in the
    /// settings.
    pub own_colors: bool,
    /// The width the user dragged the sidebar to, within its bounds.
    pub sidebar_width: i32,
    /// Other computers on the network do not see this one.
    pub hidden: bool,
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

    pub fn machine_mut(&mut self, id: &str) -> Option<&mut Machine> {
        self.machines.iter_mut().find(|m| m.id == id)
    }

    pub fn session(&self, at: &SessionRef) -> Option<(&Machine, &mphant_protocol::Session)> {
        let machine = self.machine(&at.machine)?;
        Some((machine, machine.session(&at.session)?))
    }
}

struct Ui {
    overlay: gtk::Overlay,
    /// The sidebar and the windows, side by side.
    split: gtk::Paned,
    sidebar: Rc<sidebar::Sidebar>,
    /// Brings a hidden sidebar back.
    unfold: gtk::Button,
    tabs: Rc<TabBar>,
    /// The bar over the windows: the tabs or, with one, what the window with
    /// the keyboard shows, and the desktop's buttons.
    bar: gtk::WindowHandle,
    detail: gtk::Label,
    area: Area,
    welcome: gtk::Box,
    status: Rc<StatusBar>,
    picker: Rc<Picker>,
    hints: Hints,
    invite: InviteSheet,
    request: RequestCard,
    settings: RefCell<Option<Rc<settings::Settings>>>,
}

pub struct App {
    pub app: adw::Application,
    pub window: adw::ApplicationWindow,
    pub rt: tokio::runtime::Handle,
    events: async_channel::Sender<Envelope>,
    pub state: RefCell<State>,
    desk: RefCell<Desk>,
    /// What [`show`](Self::show) last drew.
    shown: RefCell<Option<Shown>>,
    commands: RefCell<Vec<CommandInfo>>,
    ui: OnceCell<Ui>,
    input: OnceCell<Rc<Input>>,
    metrics: RefCell<Metrics>,
    /// The colours of the terminals, which the app's own are made from.
    colors: RefCell<TerminalColors>,
    /// What the user set for Ghostty, if they have it.
    ghostty: RefCell<Option<Ghostty>>,
    /// The windows on show that are no session's.
    panes: RefCell<HashMap<WindowId, Pane>>,
    /// The sessions of every tab's windows, on show or not, so that each is
    /// there at once when its turn comes.
    sessions: RefCell<Vec<Rc<SessionPane>>>,
    /// The lines between the windows on show, by their number.
    dividers: RefCell<Vec<(u32, gtk::Widget)>>,
    /// The lines on top of them.
    heads: RefCell<Vec<(WindowId, Rc<WindowHead>)>>,
    held: RefCell<Held>,
    retyping: RefCell<Retyping>,
    /// Runs [`Desk::timeout`].
    waiting: RefCell<Option<glib::SourceId>>,
    /// Finished sessions the hubs were told were seen.
    seen: RefCell<HashSet<SessionRef>>,
    refresh_queued: Cell<bool>,
    save_queued: Cell<bool>,
    saved_desk: RefCell<String>,
    generations: Cell<u64>,
    /// This end of every connection to another machine; none without the key
    /// it is known by.
    device: RefCell<Option<Arc<Device>>>,
    /// The keyring was asked for that key.
    is_ready: Cell<bool>,
    /// A link the app was opened with before that.
    opened_with: RefCell<Option<String>>,
    adding: RefCell<adding::Adding>,
    /// Looks for machines nearby while it is there.
    nearby: RefCell<Option<Nearby>>,
    found: RefCell<Vec<Found>>,
    /// The key this computer's own hub is seen by nearby.
    own_peer: RefCell<Option<String>>,
    /// Word of changes to the configuration file.
    watching: RefCell<Vec<gio::FileMonitor>>,
}

impl App {
    pub fn new(app: &adw::Application, rt: tokio::runtime::Handle) -> Rc<Self> {
        let saved = store::load();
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
                machine
            })
            .collect();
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
                theme: saved.theme,
                own_colors: saved.own_colors,
                sidebar_width: sidebar::width(saved.sidebar_width.unwrap_or(sidebar::DEFAULT)),
                hidden: saved.hidden,
                settings: None,
                problems: Vec::new(),
            }),
            desk: RefCell::new(desk),
            shown: RefCell::new(None),
            commands: RefCell::default(),
            ui: OnceCell::new(),
            input: OnceCell::new(),
            metrics: RefCell::new(Metrics::of(FontDescription::new())),
            colors: RefCell::new(palette::own(false)),
            ghostty: RefCell::new(None),
            panes: RefCell::default(),
            sessions: RefCell::default(),
            dividers: RefCell::default(),
            heads: RefCell::default(),
            held: RefCell::default(),
            retyping: RefCell::default(),
            waiting: RefCell::new(None),
            seen: RefCell::default(),
            refresh_queued: Cell::new(false),
            save_queued: Cell::new(false),
            saved_desk: RefCell::new(saved.desk.unwrap_or_default()),
            generations: Cell::new(0),
            device: RefCell::new(None),
            is_ready: Cell::new(false),
            opened_with: RefCell::new(None),
            adding: RefCell::default(),
            nearby: RefCell::new(None),
            found: RefCell::default(),
            own_peer: RefCell::new(None),
            watching: RefCell::default(),
        });
        this.read_config();
        this.build();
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
        this.load_logins(saved.machines.into_iter().map(|r| r.id).collect());
        // The agents record their limits as they work.
        let weak = Rc::downgrade(&this);
        glib::timeout_add_local(USAGE, move || match weak.upgrade() {
            Some(app) => {
                app.load_usage();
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
        let request = RequestCard::new();

        let strip = widgets::hbox(8);
        strip.add_css_class("strip");
        strip.add_css_class("top");
        let unfold = widgets::icon_button("panel-left", tr("Show sidebar", "サイドバーを表示"));
        sidebar::runs(self, &unfold, "sidebar.toggle");
        strip.append(&unfold);
        let detail = widgets::label("", &["detail"]);
        detail.set_ellipsize(gtk::pango::EllipsizeMode::End);
        strip.append(&detail);
        tabs.root.set_hexpand(true);
        strip.append(&tabs.root);
        strip.append(&widgets::spacer());
        strip.append(&gtk::WindowControls::new(gtk::PackType::End));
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
        let welcome = self.welcome();
        let windows = gtk::Overlay::new();
        windows.set_child(Some(&area));
        windows.add_overlay(&welcome);
        windows.add_overlay(&hints);
        windows.add_overlay(&picker.root);

        let main = widgets::vbox(0);
        main.append(&bar);
        main.append(&windows);
        main.append(&status.root);
        let split = gtk::Paned::new(gtk::Orientation::Horizontal);
        split.add_css_class("sidebar-split");
        split.set_focusable(false);
        split.set_start_child(Some(&sidebar.root));
        split.set_end_child(Some(&main));
        split.set_resize_start_child(false);
        split.set_shrink_start_child(false);
        split.set_shrink_end_child(false);
        split.set_position(self.state.borrow().sidebar_width);
        let weak = Rc::downgrade(self);
        split.connect_position_notify(move |split| {
            if let Some(app) = weak.upgrade() {
                app.sidebar_dragged(split);
            }
        });
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&split));
        overlay.add_overlay(&invite.root);
        overlay.add_overlay(&request.root);
        self.window.set_content(Some(&overlay));

        self.listen(&tabs, &status, &picker);
        let weak = Rc::downgrade(self);
        invite.on_act(move |action| {
            if let Some(app) = weak.upgrade() {
                app.click(action.map_or(Click::Away, |action| Click::Sheet { action }));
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
            sidebar,
            unfold,
            tabs,
            bar,
            detail,
            area,
            welcome,
            status,
            picker,
            hints,
            invite,
            request,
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
        let click = with(App::click);
        picker.on_pick(move |index| click(Click::Pick { index }));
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
        status.on_waiting(move || {
            if let Some(app) = weak.upgrade() {
                app.run("agent.waiting");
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

    /// What the window shows before any machine is paired.
    fn welcome(self: &Rc<Self>) -> gtk::Box {
        let page = widgets::vbox(12);
        page.add_css_class("welcome");
        page.set_visible(false);
        let column = widgets::vbox(16);
        column.set_valign(gtk::Align::Center);
        column.set_halign(gtk::Align::Center);
        column.set_vexpand(true);
        column.set_hexpand(true);
        // With a hub on this computer, it lets this app in by itself.
        let local = crate::localhub::mphd().is_some();
        let line = widgets::label(
            if local {
                tr(
                    "No machines yet. Miniphant's hub is installed on this computer.",
                    "まだマシンがありません。このパソコンにはMiniphantのハブが入っています。",
                )
            } else {
                tr("No machines yet", "まだマシンがありません")
            },
            &["body", "detail"],
        );
        line.set_xalign(0.5);
        column.append(&line);
        let buttons = widgets::hbox(8);
        buttons.set_halign(gtk::Align::Center);
        if local {
            let here = widgets::pill(
                tr("Use this computer", "このパソコンを使う"),
                widgets::Pill::Primary,
            );
            here.set_action_name(Some("win.join-local"));
            buttons.append(&here);
        }
        let add = widgets::pill(
            tr("Add a machine", "マシンを追加"),
            if local {
                widgets::Pill::Normal
            } else {
                widgets::Pill::Primary
            },
        );
        sidebar::runs(self, &add, "machine.add");
        add.set_focusable(true);
        buttons.append(&add);
        column.append(&buttons);
        page.append(&column);
        page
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
        for effect in response.effects {
            self.carry_out(effect);
        }
        self.show();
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
        let shown = self.desk.borrow().shown();
        self.show_windows(&shown);
        ui.area.set(self.places(&shown));
        let focused = shown.windows.iter().find(|w| w.focused);
        let session = focused.and_then(|w| match &w.view {
            View::Session { session, .. }
            | View::Files { session, .. }
            | View::File { session, .. }
            | View::Diff { session, .. }
            | View::Execution { session } => Some(session),
            View::Empty | View::Help => None,
        });

        ui.sidebar.root.set_visible(shown.sidebar.visible);
        ui.unfold.set_visible(!shown.sidebar.visible);
        ui.sidebar.show(self, &shown.sidebar, session);
        ui.sidebar.show_keys(&self.commands.borrow());
        ui.tabs.show(&shown.tabs);
        let one = shown.tabs.len() < 2;
        ui.bar
            .set_visible(!one || !shown.sidebar.visible || self.has_buttons());
        ui.detail.set_visible(one);
        {
            let state = self.state.borrow();
            let detail = session
                .and_then(|session| state.session(session))
                .map(|(machine, session)| {
                    let machine = (state.machines.len() > 1).then(|| machine.name());
                    model::session_detail(session, machine.as_deref())
                })
                .unwrap_or_default();
            if ui.detail.text() != detail {
                ui.detail.set_text(&detail);
            }
            let picks = shown.picker.is_some();
            ui.welcome.set_visible(state.machines.is_empty() && !picks);
        }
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
        // What a new session can start with may have changed since.
        let opening = shown.picker.is_some()
            && self
                .shown
                .borrow()
                .as_ref()
                .is_none_or(|before| before.picker.is_none());
        ui.picker.show(shown.picker.as_ref());
        ui.hints.show(&shown.hints);
        ui.invite.show(shown.sheet.as_ref());
        ui.request.show(shown.request.as_ref());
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

    /// Whether the desktop puts buttons such as Close at the window's right;
    /// a tiling one has none.
    fn has_buttons(&self) -> bool {
        gtk::Settings::default()
            .and_then(|settings| settings.gtk_decoration_layout())
            .is_some_and(|layout| {
                layout
                    .split_once(':')
                    .is_some_and(|(_, end)| !end.is_empty())
            })
    }

    /// Gives the keyboard to what the desk says has it.
    fn focus(self: &Rc<Self>) {
        let ui = self.ui();
        let shown = self.shown.borrow();
        let Some(shown) = shown.as_ref() else { return };
        let terminal = self.typing_into(shown);
        let input = self.input.get().expect("built");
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
        // Before the first machine only the welcome's buttons do anything.
        if ui.welcome.is_visible() {
            if now.is_none_or(|now| !now.is_ancestor(&ui.welcome)) {
                ui.welcome.child_focus(gtk::DirectionType::TabForward);
            }
            return;
        }
        let field = self.composer(shown).map(|talk| talk.field());
        let wanted: gtk::Widget = match (&terminal, field) {
            (Some(terminal), _) => terminal.vte.clone().upcast(),
            (None, Some(field)) => field.upcast(),
            (None, None) => ui.area.clone().upcast(),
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
            let done = self
                .state
                .borrow()
                .session(&session)
                .is_some_and(|(_, s)| s.status == mphant_protocol::SessionStatus::Done);
            if !done {
                self.seen.borrow_mut().remove(&session);
            } else if self.seen.borrow_mut().insert(session.clone()) {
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
        self.state.borrow_mut().settings = None;
        let ui = self.ui();
        if let Some(settings) = ui.settings.take() {
            ui.overlay.remove_overlay(&settings.root);
            ui.split.set_can_target(true);
            ui.split.set_can_focus(true);
        }
        self.changed();
    }

    /// Reads the configuration file, and the keys of the user's terminal,
    /// over which it wins.
    fn read_config(self: &Rc<Self>) {
        self.ghostty.replace(Ghostty::find());
        let keys = self
            .ghostty
            .borrow()
            .as_ref()
            .map(Ghostty::split_keys)
            .unwrap_or_default();
        let problems = match config::read() {
            Ok(text) => {
                let mut desk = self.desk.borrow_mut();
                desk.set_always(&keys);
                desk.configure(&text)
            }
            Err(e) => vec![tr(
                format!("The configuration file cannot be read: {e}"),
                format!("設定ファイルを読み込めません: {e}"),
            )],
        };
        self.commands.replace(self.desk.borrow().commands());
        if let Some(first) = problems.first() {
            self.desk
                .borrow_mut()
                .say(&format!("config.toml: {first}"), true);
        }
        self.state.borrow_mut().problems = problems;
        self.dress();
    }

    fn watch_config(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let watching = config::watch(move || {
            if let Some(app) = weak.upgrade() {
                app.read_config();
            }
        });
        self.watching.replace(watching);
    }

    /// The theme that counts: the configuration file's, when it has one.
    pub fn theme(&self) -> Theme {
        match self.desk.borrow().options().theme {
            mphant_desk::config::Theme::System => self.state.borrow().theme,
            mphant_desk::config::Theme::Light => Theme::Light,
            mphant_desk::config::Theme::Dark => Theme::Dark,
        }
    }

    pub fn set_theme(self: &Rc<Self>, theme: Theme) {
        self.state.borrow_mut().theme = theme;
        self.dress();
        self.save();
    }

    pub fn set_own_colors(self: &Rc<Self>, own: bool) {
        self.state.borrow_mut().own_colors = own;
        self.dress();
        self.save();
    }

    /// Whether the user's terminal sets colours, which the app then takes
    /// unless told otherwise.
    pub fn has_terminal_colors(&self) -> bool {
        self.desk.borrow().options().terminal_colors
            && self
                .ghostty
                .borrow()
                .as_ref()
                .is_some_and(|ghostty| ghostty.colors(false).is_some())
    }

    /// Puts the colours and the font on that count now: those of the user's
    /// terminal, or the app's own.
    fn dress(self: &Rc<Self>) {
        let look = adw::StyleManager::default();
        look.set_color_scheme(match self.theme() {
            Theme::System => adw::ColorScheme::Default,
            Theme::Light => adw::ColorScheme::ForceLight,
            Theme::Dark => adw::ColorScheme::ForceDark,
        });
        let dark = look.is_dark();
        let own = self.state.borrow().own_colors || !self.desk.borrow().options().terminal_colors;
        let ghostty = self.ghostty.borrow();
        let theirs = ghostty.as_ref().filter(|_| !own);
        let colors = theirs
            .and_then(|ghostty| ghostty.colors(dark))
            .unwrap_or_else(|| palette::own(dark));
        theme::set(&palette::palette(&colors));
        self.colors.replace(colors);
        let font = look.monospace_font_name();
        let font = ghostty.as_ref().map_or_else(
            || FontDescription::from_string(&font),
            |ghostty| ghostty.font(&font),
        );
        theme::set_font(&font);
        self.use_colors();
        if self.metrics.borrow().font != font {
            self.metrics.replace(Metrics::of(font));
            self.use_metrics();
            if let Some(ui) = self.ui.get() {
                self.area_resized(ui.area.width(), ui.area.height());
            }
        }
        self.changed();
    }

    /// Keeps a dragged sidebar within its bounds and remembers its width.
    fn sidebar_dragged(self: &Rc<Self>, split: &gtk::Paned) {
        let wanted = sidebar::width(split.position());
        if split.position() != wanted {
            split.set_position(wanted);
            return;
        }
        if self.state.borrow().sidebar_width != wanted {
            self.state.borrow_mut().sidebar_width = wanted;
            self.save_soon();
        }
    }

    // MARK: - What is kept

    /// Writes the state down in a moment, when it changed.
    fn save_soon(self: &Rc<Self>) {
        if self.save_queued.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(Duration::from_secs(1), move || {
            if let Some(app) = weak.upgrade() {
                app.save_queued.set(false);
                let sidebar = app.state.borrow().sidebar_width;
                let desk = format!("{sidebar} {}", app.desk.borrow().save());
                if *app.saved_desk.borrow() != desk {
                    app.save();
                    app.saved_desk.replace(desk);
                }
            }
        });
    }

    pub fn save(&self) {
        let state = self.state.borrow();
        let saved = store::Saved {
            theme: state.theme,
            own_colors: state.own_colors,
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
                })
                .collect(),
            hidden: state.hidden,
            sidebar_width: Some(state.sidebar_width),
            size: Some(self.window.default_size()),
            desk: Some(self.desk.borrow().save()),
        };
        if let Err(e) = store::save(&saved) {
            eprintln!("miniphant: cannot save the app's state: {e}");
        }
    }
}
