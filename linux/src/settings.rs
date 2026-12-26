//! The settings: a sheet over the window, on a scrim, with the pages at the
//! left and the chosen page at the right. Esc and the close button close it;
//! the window under it stays as it was. Keys and sounds are the
//! configuration file's, which is opened from here.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::glib;

use crate::app::{App, SettingsPage};
use crate::desk::icon::{self, Icon};
use crate::desk::set_class;
use crate::l10n::tr;
use crate::localhub::{Choice, Relay};
use crate::model::{self, ConnState, Theme};
use crate::widgets::{self, MenuItem, Pill};
use crate::{config, localhub, sidebar};
use mphant_protocol::login;
use mphant_protocol::{DeviceInfo, DeviceKind};

/// What a page is drawn from; it is drawn again only when that changed, so
/// the keyboard stays where it is.
#[derive(Debug, Clone, PartialEq)]
struct Look {
    page: SettingsPage,
    theme: Theme,
    /// The configuration file says the theme.
    theme_set: bool,
    /// The user's terminal has colours of its own; whether they are left
    /// aside.
    own_colors: Option<bool>,
    machines: Vec<Paired>,
    problems: Vec<String>,
    /// Other computers on the network do not see this one.
    hidden: bool,
    keys: [String; 2],
    relay: Option<Result<Relay, String>>,
    /// Chosen, but not yet in use: it needs an address first.
    picked: Option<Choice>,
}

/// A paired machine, as far as the settings show it.
#[derive(Debug, Clone, PartialEq)]
struct Paired {
    id: String,
    name: String,
    way: &'static str,
    local: bool,
    control: bool,
    state: ConnState,
    no_answer: String,
    sessions: usize,
    devices: Vec<DeviceInfo>,
}

/// A device, on every machine that knows one of its name and kind: hubs tell
/// each other nothing of theirs.
#[derive(Debug, Clone, PartialEq)]
struct Known {
    device: DeviceInfo,
    /// The machines' ids and names.
    on: Vec<(String, String)>,
}

fn known(machines: &[Paired]) -> Vec<Known> {
    let mut all: Vec<Known> = Vec::new();
    for machine in machines {
        let at = (machine.id.clone(), machine.name.clone());
        // This app itself is no other device.
        for device in machine.devices.iter().filter(|device| !device.this) {
            let same = |k: &&mut Known| {
                k.device.name == device.name
                    && k.device.kind == device.kind
                    && k.on.iter().all(|(id, _)| *id != machine.id)
            };
            match all.iter_mut().find(same) {
                Some(known) => {
                    known.on.push(at.clone());
                    known.device.connected |= device.connected;
                    known.device.control |= device.control;
                    known.device.last_seen = known.device.last_seen.max(device.last_seen);
                }
                None => all.push(Known {
                    device: device.clone(),
                    on: vec![at.clone()],
                }),
            }
        }
    }
    all
}

pub struct Settings {
    pub root: gtk::Box,
    nav: Vec<(SettingsPage, gtk::Button)>,
    title: gtk::Label,
    content: gtk::Box,
    shown: RefCell<Option<Look>>,
    relay: RefCell<Option<Result<Relay, String>>>,
    picked: Cell<Option<Choice>>,
    /// The page the hubs or `mphd` were last asked for.
    asked: Cell<Option<SettingsPage>>,
}

impl Settings {
    pub fn new(app: &Rc<App>) -> Rc<Self> {
        let root = widgets::vbox(0);
        root.add_css_class("scrim");
        root.set_hexpand(true);
        root.set_vexpand(true);
        let sheet = widgets::hbox(0);
        sheet.add_css_class("settings-sheet");
        sheet.set_hexpand(true);
        sheet.set_vexpand(true);
        let clamp = |orientation, size, child: &gtk::Widget| {
            let clamp = adw::Clamp::new();
            clamp.set_orientation(orientation);
            clamp.set_maximum_size(size);
            clamp.set_tightening_threshold(size);
            clamp.set_child(Some(child));
            clamp
        };
        let tall = clamp(gtk::Orientation::Vertical, 660, sheet.upcast_ref());
        let wide = clamp(gtk::Orientation::Horizontal, 840, tall.upcast_ref());
        wide.set_margin_top(24);
        wide.set_margin_bottom(24);
        wide.set_margin_start(24);
        wide.set_margin_end(24);
        wide.set_vexpand(true);
        root.append(&wide);

        let list = widgets::vbox(0);
        list.add_css_class("settings-list");
        list.set_size_request(208, -1);
        let mut nav = Vec::new();
        for page in SettingsPage::ALL {
            let content = widgets::hbox(10);
            content.append(&Icon::new(page.icon(), icon::SMALL));
            content.append(&widgets::label(page.title(), &["name"]));
            let button = gtk::Button::new();
            button.set_child(Some(&content));
            button.add_css_class("row");
            widgets::name(&button, page.title());
            let weak = Rc::downgrade(app);
            button.connect_clicked(move |_| {
                if let Some(app) = weak.upgrade() {
                    app.open_settings(page);
                }
            });
            list.append(&button);
            nav.push((page, button));
        }
        sheet.append(&list);

        let column = widgets::vbox(20);
        column.add_css_class("settings-page");
        let top = widgets::hbox(8);
        let title = widgets::label("", &["title"]);
        title.set_accessible_role(gtk::AccessibleRole::Heading);
        title.set_hexpand(true);
        top.append(&title);
        let close = widgets::icon_button("x", tr("Close settings", "設定を閉じる"));
        close.set_action_name(Some("win.close-settings"));
        top.append(&close);
        column.append(&top);
        let content = widgets::vbox(24);
        column.append(&content);
        let scroller = gtk::ScrolledWindow::new();
        scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        scroller.set_hexpand(true);
        scroller.set_vexpand(true);
        scroller.set_child(Some(&column));
        sheet.append(&scroller);
        // Esc closes the settings, wherever in them the keyboard is, unless
        // a sheet lies over them.
        let keys = gtk::EventControllerKey::new();
        let weak = Rc::downgrade(app);
        keys.connect_key_pressed(move |_, key, _, _| {
            let in_menu = |app: &Rc<App>| {
                let on = gtk::prelude::GtkWindowExt::focus(&app.window);
                on.is_some_and(|on| on.ancestor(gtk::Popover::static_type()).is_some())
            };
            if key == gtk::gdk::Key::Escape
                && let Some(app) = weak.upgrade()
                && !in_menu(&app)
            {
                app.close_settings();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        root.add_controller(keys);
        Rc::new(Self {
            root,
            nav,
            title,
            content,
            shown: RefCell::new(None),
            relay: RefCell::new(None),
            picked: Cell::new(None),
            asked: Cell::new(None),
        })
    }

    /// The keyboard starts on the list of pages.
    pub fn focus(&self) {
        let shown = self.shown.borrow().as_ref().map(|look| look.page);
        if let Some((_, button)) = self.nav.iter().find(|(page, _)| Some(*page) == shown) {
            button.grab_focus();
        }
    }

    /// Asks for what a page shows that nobody tells the app by itself.
    fn ask(self: &Rc<Self>, app: &Rc<App>, page: SettingsPage) {
        if self.asked.replace(Some(page)) == Some(page) {
            return;
        }
        self.picked.set(None);
        match page {
            SettingsPage::Devices => app.load_all_devices(),
            SettingsPage::Relay if localhub::mphd().is_some() => self.load_relay(app),
            _ => {}
        }
    }

    fn load_relay(self: &Rc<Self>, app: &Rc<App>) {
        let task = app.rt.spawn_blocking(localhub::relay);
        self.takes_relay(app, task);
    }

    fn set_relay(self: &Rc<Self>, app: &Rc<App>, choice: Choice, url: String, token: String) {
        let task = app.rt.spawn_blocking(move || {
            localhub::set_relay(choice, &url, &token)?;
            localhub::relay()
        });
        self.takes_relay(app, task);
    }

    fn takes_relay(
        self: &Rc<Self>,
        app: &Rc<App>,
        task: tokio::task::JoinHandle<Result<Relay, String>>,
    ) {
        let (weak, settings) = (Rc::downgrade(app), Rc::downgrade(self));
        glib::spawn_future_local(async move {
            let relay = task.await.unwrap_or_else(|e| Err(e.to_string()));
            if let (Some(app), Some(settings)) = (weak.upgrade(), settings.upgrade()) {
                let looks = relay.as_ref().is_ok_and(looks_for_relay);
                settings.picked.set(None);
                settings.relay.replace(Some(relay));
                settings.update(&app);
                if looks {
                    let weak = weak.clone();
                    glib::timeout_add_local_once(LOOK_AGAIN, move || {
                        if let Some(app) = weak.upgrade()
                            && settings.picked.get().is_none()
                            && settings.asked.get() == Some(SettingsPage::Relay)
                            && settings.root.parent().is_some()
                        {
                            settings.load_relay(&app);
                        }
                    });
                }
            }
        });
    }

    pub fn update(self: &Rc<Self>, app: &Rc<App>) {
        let look = {
            let state = app.state.borrow();
            let Some(page) = state.settings else { return };
            Look {
                page,
                theme: app.theme(),
                theme_set: app.theme() != state.theme,
                own_colors: app.has_terminal_colors().then_some(state.own_colors),
                machines: state
                    .machines
                    .iter()
                    .map(|m| Paired {
                        id: m.id.clone(),
                        name: m.name(),
                        way: m.way(),
                        local: m.is_local(),
                        control: m.control,
                        state: m.state.clone(),
                        no_answer: m.no_answer(),
                        sessions: m.sessions.len(),
                        devices: m.devices.clone().unwrap_or_default(),
                    })
                    .collect(),
                problems: state.problems.clone(),
                hidden: state.hidden,
                keys: ["machine.add", "device.add"].map(|command| app.keys_of(command)),
                relay: self.relay.borrow().clone(),
                picked: self.picked.get(),
            }
        };
        self.ask(app, look.page);
        if self.shown.borrow().as_ref() == Some(&look) {
            return;
        }
        for (page, button) in &self.nav {
            let on = *page == look.page;
            set_class(button, "selected", on);
            button.update_state(&[gtk::accessible::State::Selected(Some(on))]);
        }
        self.title.set_text(look.page.title());
        let on = gtk::prelude::GtkWindowExt::focus(&app.window);
        let loses_focus = on.is_some_and(|on| on.is_ancestor(&self.content));
        widgets::clear(&self.content);
        match look.page {
            SettingsPage::General => self.general(app, &look),
            SettingsPage::Machines => self.machines(app, &look),
            SettingsPage::Devices => self.devices(app, &look),
            SettingsPage::Relay => self.relay(app, &look),
            SettingsPage::About => self.about(),
        }
        self.shown.replace(Some(look));
        // It would go on to what lies behind the settings.
        if loses_focus {
            self.focus();
        }
    }

    fn general(&self, app: &Rc<App>, look: &Look) {
        let appearance = widgets::vbox(8);
        appearance.append(&widgets::label(tr("Theme", "テーマ"), &["label"]));
        let tiles = theme_tiles(app, look.theme);
        tiles.set_sensitive(!look.theme_set);
        appearance.append(&tiles);
        if look.theme_set {
            appearance.append(&widgets::text(
                tr(
                    "Set in the configuration file",
                    "設定ファイルで指定されています",
                ),
                &["detail"],
            ));
        }
        self.content.append(&appearance);
        if let Some(own) = look.own_colors {
            let switch = gtk::Switch::new();
            switch.set_active(!own);
            let title = tr("Colours of my terminal", "ターミナルの配色を使う");
            widgets::name(&switch, title);
            let weak = Rc::downgrade(app);
            switch.connect_active_notify(move |switch| {
                if let Some(app) = weak.upgrade() {
                    app.set_own_colors(!switch.is_active());
                }
            });
            let row = widgets::settings_row(
                "palette",
                title,
                tr(
                    "From Ghostty's configuration; else Miniphant's own",
                    "Ghosttyの設定から。オフにするとMiniphantの配色になります",
                ),
                Some(switch.upcast_ref()),
            );
            self.content
                .append(&widgets::settings_section(tr("Colours", "配色"), &[row]));
        }

        let open = widgets::small_pill(tr("Open", "開く"), Pill::Normal);
        widgets::name(
            &open,
            tr("Open the configuration file", "設定ファイルを開く"),
        );
        let weak = Rc::downgrade(app);
        open.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.open_config();
            }
        });
        let mut rows = vec![widgets::settings_row(
            "file-text",
            tr("Keys, agents and sounds", "キー、エージェント、音"),
            &config::path().to_string_lossy(),
            Some(open.upcast_ref()),
        )];
        rows.extend(look.problems.iter().map(|problem| {
            let row = widgets::hbox(12);
            row.add_css_class("settings-row");
            let icon = Icon::new("circle-alert", icon::LARGE);
            icon.add_css_class("error");
            row.append(&icon);
            let line = widgets::error_line(problem);
            line.set_hexpand(true);
            row.append(&line);
            row.upcast()
        }));
        self.content.append(&widgets::settings_section(
            tr("Configuration file", "設定ファイル"),
            &rows,
        ));
    }

    fn machines(&self, app: &Rc<App>, look: &Look) {
        let mut rows: Vec<gtk::Widget> = look.machines.iter().map(machine_row).collect();
        rows.push(add_row(
            app,
            tr("Add a machine", "マシンを追加"),
            "machine.add",
            &look.keys[0],
        ));
        self.content.append(&widgets::settings_section(
            tr("Your machines", "登録したマシン"),
            &rows,
        ));
        if !look.machines.iter().any(|machine| machine.local) {
            return;
        }
        let switch = gtk::Switch::new();
        switch.set_active(!look.hidden);
        let title = tr("Visible nearby", "近くのパソコンに表示");
        widgets::name(&switch, title);
        let weak = Rc::downgrade(app);
        switch.connect_active_notify(move |switch| {
            if let Some(app) = weak.upgrade() {
                app.set_hidden(!switch.is_active());
            }
        });
        let row = widgets::settings_row(
            "radio",
            title,
            tr(
                "Computers on the same network find it while Miniphant is open, and may ask to connect",
                "Miniphantを開いているあいだ、同じネットワークのパソコンから見つけて接続を求められます",
            ),
            Some(switch.upcast_ref()),
        );
        self.content.append(&widgets::settings_section(
            tr("This computer", "このパソコン"),
            &[row],
        ));
    }

    /// The relay of the hub on this computer. Which one another machine uses
    /// is set there.
    fn relay(self: &Rc<Self>, app: &Rc<App>, look: &Look) {
        self.content.append(&widgets::text(
            tr(
                "Devices connect directly where they can. Where they cannot, from another network for example, a relay passes their data along. It is encrypted: no relay can read it.",
                "デバイスは、できるかぎり直接つながります。別のネットワークなどで直接つながらないときは、中継サーバーがデータを受け渡します。暗号化されているため、中継サーバーは中身を読めません。",
            ),
            &["body", "detail"],
        ));
        let relay = match &look.relay {
            Some(Ok(relay)) => relay,
            Some(Err(why)) => return self.content.append(&widgets::error_line(why)),
            None if localhub::mphd().is_none() => {
                return self.content.append(&widgets::text(
                    tr(
                        "There is no hub on this computer. The relay of another machine is set there, with “mphd relay”.",
                        "このパソコンにはハブがありません。ほかのマシンの中継は、そのマシンの「mphd relay」で設定します。",
                    ),
                    &["body"],
                ));
            }
            None => {
                let line = widgets::loading_line(tr("Asking the hub", "ハブに確認しています"));
                return self.content.append(&line);
            }
        };
        let chosen = look.picked.unwrap_or(relay.choice);
        let group = widgets::vbox(0);
        group.add_css_class("group");
        group.set_accessible_role(gtk::AccessibleRole::RadioGroup);
        for (choice, title, detail) in [
            (
                Choice::Public,
                tr("Public", "公開の中継"),
                tr(
                    "Free, run by n0. It sees the addresses of your devices, when they talk and how much, never what.",
                    "無料。n0が運営しています。デバイスのアドレスと、通信の時刻と量は見えますが、中身は見えません。",
                ),
            ),
            (
                Choice::Own,
                tr("My own", "自分の中継"),
                tr(
                    "Only this one is used, and no public service is asked for the way",
                    "この中継だけを使い、公開サービスには問い合わせません",
                ),
            ),
            (
                Choice::Off,
                tr("Off", "使わない"),
                tr(
                    "Only direct ways. From some networks your devices will not reach this computer.",
                    "直接の接続だけを使います。ネットワークによっては、このパソコンにつながりません。",
                ),
            ),
        ] {
            let mark = widgets::hbox(0);
            mark.add_css_class("radio");
            mark.set_valign(gtk::Align::Center);
            set_class(&mark, "on", choice == chosen);
            let lines = widgets::vbox(2);
            lines.set_hexpand(true);
            lines.set_valign(gtk::Align::Center);
            lines.set_margin_top(8);
            lines.set_margin_bottom(8);
            for (text, class) in [(title, "body"), (detail, "detail")] {
                let line = widgets::label(text, &[class]);
                line.set_wrap(true);
                lines.append(&line);
            }
            let content = widgets::hbox(12);
            content.append(&mark);
            content.append(&lines);
            // All of the row chooses, not only its mark.
            let button = gtk::Button::builder()
                .accessible_role(gtk::AccessibleRole::Radio)
                .child(&content)
                .build();
            button.add_css_class("settings-row");
            button.add_css_class("choice");
            widgets::name(&button, title);
            let is_on = if choice == chosen {
                gtk::AccessibleTristate::True
            } else {
                gtk::AccessibleTristate::False
            };
            button.update_state(&[gtk::accessible::State::Checked(is_on)]);
            let (weak, settings) = (Rc::downgrade(app), Rc::downgrade(self));
            button.connect_clicked(move |_| {
                let (Some(app), Some(settings)) = (weak.upgrade(), settings.upgrade()) else {
                    return;
                };
                if choice == chosen {
                    return;
                }
                settings.picked.set(Some(choice));
                if choice != Choice::Own {
                    settings.set_relay(&app, choice, String::new(), String::new());
                }
                app.changed();
            });
            group.append(&button);
            if choice == Choice::Own && chosen == Choice::Own {
                group.append(&self.own_relay(app, relay));
            }
        }
        let section = widgets::vbox(8);
        let own = look.machines.iter().find(|machine| machine.local);
        let name = own.map_or_else(
            || tr("this computer", "このパソコン").to_owned(),
            |machine| machine.name.clone(),
        );
        section.append(&widgets::label(
            &tr(format!("Relay of {name}"), format!("{name}の中継")),
            &["label"],
        ));
        section.append(&group);
        if looks_for_relay(relay) {
            section.append(&widgets::loading_line(tr("Connecting…", "接続中…")));
        }
        if let Some(problem) = &relay.problem {
            section.append(&widgets::error_line(problem));
        }
        self.content.append(&section);
    }

    /// The address and the token of one's own relay.
    fn own_relay(self: &Rc<Self>, app: &Rc<App>, relay: &Relay) -> gtk::Box {
        let fields = widgets::vbox(6);
        fields.add_css_class("own-relay");
        let line = widgets::hbox(8);
        let url = widgets::entry("https://relay.example.net");
        url.set_text(relay.url.as_deref().unwrap_or_default());
        url.set_hexpand(true);
        widgets::name(&url, tr("Address of the relay", "中継のアドレス"));
        line.append(&url);
        let token = widgets::entry(if relay.token {
            tr("Token, as before", "トークン（変更なし）")
        } else {
            tr("Token, if it has one", "トークン（あれば）")
        });
        token.set_visibility(false);
        token.set_input_purpose(gtk::InputPurpose::Password);
        token.set_width_chars(18);
        widgets::name(&token, tr("Token", "トークン"));
        line.append(&token);
        let save = widgets::small_pill(tr("Save", "保存"), Pill::Normal);
        line.append(&save);
        fields.append(&line);
        let error = widgets::error_line("");
        error.set_visible(false);
        fields.append(&error);
        widgets::submits(&save, &[url.upcast_ref(), token.upcast_ref()]);
        let (weak, settings) = (Rc::downgrade(app), Rc::downgrade(self));
        save.connect_clicked(move |save| {
            let secret = token.text();
            let secret = secret.trim();
            let wrong = match login::relay_url(&url.text()) {
                None => Some(tr(
                    "This is no address of a relay.",
                    "中継のアドレスではありません。",
                )),
                Some(_) if !secret.is_empty() && !login::valid_token(secret) => Some(tr(
                    "This is no token.",
                    "トークンとして使えない文字があります。",
                )),
                Some(address) => {
                    if let (Some(app), Some(settings)) = (weak.upgrade(), settings.upgrade()) {
                        save.set_sensitive(false);
                        settings.set_relay(&app, Choice::Own, address, secret.to_owned());
                    }
                    None
                }
            };
            error.set_text(wrong.unwrap_or_default());
            error.set_visible(wrong.is_some());
        });
        fields
    }

    fn about(&self) {
        let open = |address: &'static str, title: &str| {
            let button = widgets::small_pill(tr("Open", "開く"), Pill::Normal);
            widgets::name(&button, title);
            button.connect_clicked(move |button| {
                let window = button.root().and_downcast::<gtk::Window>();
                widgets::open_link(address, window.as_ref());
            });
            button
        };
        let version = concat!("Version ", env!("CARGO_PKG_VERSION"));
        let source = tr("Source code", "ソースコード");
        let address = "https://github.com/shohei81/miniphant";
        self.content.append(&widgets::settings_section(
            "Miniphant",
            &[
                widgets::settings_row(
                    "info",
                    "Miniphant",
                    tr(version, concat!("バージョン ", env!("CARGO_PKG_VERSION"))),
                    None,
                ),
                widgets::settings_row(
                    "code-xml",
                    source,
                    "github.com/shohei81/miniphant",
                    Some(open(address, source).upcast_ref()),
                ),
            ],
        ));
        self.content.append(&widgets::settings_section(
            tr("Licences", "ライセンス"),
            &[
                widgets::settings_row("scale", "Miniphant", "Apache-2.0", None),
                widgets::settings_row(
                    "palette",
                    tr("Icons", "アイコン"),
                    tr(
                        "Lucide, under the ISC licence. The agents' marks belong to their owners.",
                        "Lucide（ISCライセンス）。エージェントのマークはそれぞれの権利者のものです。",
                    ),
                    None,
                ),
            ],
        ));
    }

    fn devices(&self, app: &Rc<App>, look: &Look) {
        let mut rows: Vec<gtk::Widget> = known(&look.machines).iter().map(device_row).collect();
        rows.push(add_row(
            app,
            tr("Add a phone or computer", "スマートフォンやパソコンを追加"),
            "device.add",
            &look.keys[1],
        ));
        self.content.append(&widgets::settings_section(
            tr("What may reach your machines", "マシンに接続できるデバイス"),
            &rows,
        ));
        let silent = |m: &&Paired| m.state != ConnState::Connected || !m.control;
        let silent: Vec<&str> = look
            .machines
            .iter()
            .filter(silent)
            .map(|m| m.name.as_str())
            .collect();
        if !silent.is_empty() {
            let names = silent.join(", ");
            self.content.append(&widgets::text(
                &tr(
                    format!("Not listed, for they do not tell this computer now: the devices of {names}."),
                    format!("{names}のデバイスは、現在確認できないため表示していません。"),
                ),
                &["detail"],
            ));
        }
    }
}

/// How long until the hub is asked again whether it has reached its relay.
const LOOK_AGAIN: Duration = Duration::from_secs(4);

/// The hub is not connected to its relay yet, and nothing is wrong so far.
fn looks_for_relay(relay: &Relay) -> bool {
    relay.connected == Some(false) && relay.problem.is_none()
}

/// The last row of a list, which adds one.
fn add_row(app: &Rc<App>, title: &str, command: &'static str, keys: &str) -> gtk::Widget {
    let content = widgets::hbox(12);
    content.append(&Icon::new("plus", icon::LARGE));
    let name = widgets::label(title, &["body"]);
    name.set_hexpand(true);
    content.append(&name);
    if !keys.is_empty() {
        content.append(&crate::desk::keys(keys));
    }
    let button = gtk::Button::builder().child(&content).build();
    button.add_css_class("settings-row");
    button.add_css_class("act");
    widgets::name(&button, title);
    let weak = Rc::downgrade(app);
    button.connect_clicked(move |_| {
        if let Some(app) = weak.upgrade() {
            app.close_settings();
            app.run(command);
        }
    });
    button.upcast()
}

fn device_row(known: &Known) -> gtk::Widget {
    let device = &known.device;
    let names: Vec<&str> = known.on.iter().map(|(_, name)| name.as_str()).collect();
    let names = names.join(", ");
    let detail = if device.control {
        names
    } else {
        tr(
            format!("{names} · only watches"),
            format!("{names} · 表示のみ"),
        )
    };
    let controls = widgets::hbox(8);
    let seen = if device.connected {
        tr("Connected", "接続中").to_owned()
    } else {
        device.last_seen.map(model::day_of).unwrap_or_default()
    };
    controls.append(&widgets::label(&seen, &["detail"]));
    let mut items = vec![MenuItem::new(
        "pencil",
        tr("Rename", "名前を変更"),
        "win.rename-device",
        &device.name,
    )];
    let several = known.on.len() > 1;
    for (id, name) in &known.on {
        let text = tr(format!("Remove from {name}"), format!("{name}から削除"));
        let target = format!("{}\n{id}", device.name);
        items.push(MenuItem::new("trash-2", text, "win.remove-device", target).danger());
    }
    if several {
        let text = tr("Remove everywhere", "すべてのマシンから削除");
        items.push(MenuItem::new("trash-2", text, "win.remove-device", &device.name).danger());
    }
    let says = tr(
        format!("More for {}", device.name),
        format!("{}の操作", device.name),
    );
    controls.append(&widgets::menu_button(&says, items));
    let icon = match device.kind {
        DeviceKind::Phone => "smartphone",
        DeviceKind::Tablet => "tablet",
        DeviceKind::Computer => "laptop",
    };
    widgets::settings_row(icon, &device.name, &detail, Some(controls.upcast_ref()))
}

fn machine_row(machine: &Paired) -> gtk::Widget {
    let sessions = machine.sessions;
    let detail = match &machine.state {
        ConnState::Connected if machine.control => tr(
            format!("{sessions} session{}", if sessions == 1 { "" } else { "s" }),
            format!("{sessions}セッション"),
        ),
        ConnState::Connected => tr("Only watches", "表示のみ").to_owned(),
        ConnState::Connecting => tr("Connecting…", "接続中…").to_owned(),
        ConnState::Retrying => machine.no_answer.clone(),
        ConnState::Outdated(why) => why.clone(),
        ConnState::Rejected | ConnState::NoLogin(None) => tr(
            "This computer has to be added there again",
            "このパソコンをもう一度追加する必要があります",
        )
        .to_owned(),
        ConnState::NoLogin(Some(why)) => why.clone(),
        ConnState::SignIn => tr("It wants you to sign in", "サインインが必要です").to_owned(),
        ConnState::Untrusted(_) => tr(
            "Another hub answers there than the one that was added",
            "追加したときとは別のハブが応答しています",
        )
        .to_owned(),
    };
    let controls = widgets::hbox(8);
    if !machine.local && machine.state != ConnState::Connected {
        let name = &machine.name;
        let check = widgets::small_pill(tr("Check", "確認"), Pill::Normal);
        check.set_action_name(Some("win.check-machine"));
        check.set_action_target_value(Some(&machine.id.to_variant()));
        widgets::name(
            &check,
            &tr(
                format!("Check the connection to {name}"),
                format!("{name}への接続を確認"),
            ),
        );
        controls.append(&check);
    }
    controls.append(&widgets::label(machine.way, &["detail"]));
    controls.append(&widgets::menu_button(
        &tr(
            format!("More for {}", machine.name),
            format!("{}の操作", machine.name),
        ),
        sidebar::machine_menu(&machine.id, machine.local),
    ));
    let icon = if machine.local { "laptop" } else { "server" };
    widgets::settings_row(icon, &machine.name, &detail, Some(controls.upcast_ref()))
}

/// System, Light and Dark as tiles, each with letters on its ground; the
/// chosen one outlined.
fn theme_tiles(app: &Rc<App>, chosen: Theme) -> gtk::Box {
    let tiles = widgets::hbox(8);
    tiles.set_homogeneous(true);
    for (theme, title, class) in [
        (Theme::System, tr("Automatic", "自動"), "system"),
        (Theme::Light, tr("Light", "ライト"), "light"),
        (Theme::Dark, tr("Dark", "ダーク"), "dark"),
    ] {
        let face = widgets::vbox(6);
        let letters = widgets::label("Aa", &["theme-face", class]);
        letters.set_xalign(0.5);
        face.append(&letters);
        let name = widgets::label(title, &["body"]);
        name.set_xalign(0.5);
        face.append(&name);
        let tile = gtk::Button::new();
        tile.set_child(Some(&face));
        tile.add_css_class("theme-tile");
        tile.set_hexpand(true);
        widgets::name(&tile, title);
        if theme == chosen {
            tile.add_css_class("selected");
            tile.update_state(&[gtk::accessible::State::Selected(Some(true))]);
        }
        let weak = Rc::downgrade(app);
        tile.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade()
                && app.state.borrow().theme != theme
            {
                app.set_theme(theme);
            }
        });
        tiles.append(&tile);
    }
    tiles
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_of_several_machines_is_listed_once() {
        let device = |name: &str, seen| DeviceInfo {
            name: name.into(),
            kind: DeviceKind::Phone,
            platform: None,
            control: true,
            last_seen: Some(seen),
            connected: false,
            this: false,
        };
        let app = DeviceInfo {
            this: true,
            ..device("laptop", 9)
        };
        let machine = |id: &str, devices| Paired {
            id: id.into(),
            name: id.to_uppercase(),
            way: "",
            local: false,
            control: true,
            state: ConnState::Connected,
            no_answer: String::new(),
            sessions: 0,
            devices,
        };
        let all = known(&[
            machine("a", vec![app, device("iPhone", 1)]),
            machine("b", vec![device("iPhone", 5), device("iPad", 2)]),
        ]);
        let on = |at: usize| -> Vec<&str> { all[at].on.iter().map(|(id, _)| &**id).collect() };
        assert_eq!(all.len(), 2);
        assert_eq!((on(0), on(1)), (vec!["a", "b"], vec!["b"]));
        assert_eq!(all[0].device.last_seen, Some(5));
    }
}
