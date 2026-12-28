//! The settings: a sheet over the window, on a scrim, with the pages at the
//! left and the chosen page at the right. All of it is worked from the
//! keyboard: `j` `k` move in the pages and in the page, `l` goes into what is
//! at the right and `h` back, `Tab` from one to the other; in the page `h` `l`
//! change a value where a row has one ([`crate::form`]). `Esc` goes back and
//! closes. What the user changes is the configuration file's, or the app's own
//! state.

pub mod devices;
pub mod pages;
pub mod reach;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::glib;
use mphant_desk::{Code, Key};

use crate::app::{App, SettingsPage};
use crate::desk::icon::{self, Icon};
use crate::desk::set_class;
use crate::form::{Act, Control, Form, Row, Section};
use crate::l10n::tr;
use crate::model::Machine;
use crate::{sheets, widgets};

/// How long until the hub is asked again how it is reached.
const LOOK_AGAIN: Duration = Duration::from_secs(4);

pub struct Settings {
    pub root: gtk::Box,
    /// By the pages the list names; one below another keeps that chosen.
    nav: Vec<(SettingsPage, gtk::Button)>,
    back: gtk::Button,
    title: gtk::Label,
    /// Over the rows: what a page is about.
    intro: gtk::Box,
    form: Rc<Form>,
    scroller: gtk::ScrolledWindow,
    shown: RefCell<Option<SettingsPage>>,
    /// [`look_again`](Self::look_again) goes on.
    looking: Cell<bool>,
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
        for margin in ["margin-top", "margin-bottom", "margin-start", "margin-end"] {
            wide.set_property(margin, 24);
        }
        wide.set_vexpand(true);
        root.append(&wide);

        let list = widgets::vbox(0);
        list.add_css_class("settings-list");
        list.set_size_request(208, -1);
        let mut nav = Vec::new();
        for known in app.settings().pages {
            let Some(page) = SettingsPage::of(&known.id) else {
                continue;
            };
            let content = widgets::hbox(10);
            content.append(&Icon::new(&known.icon, icon::SMALL));
            content.append(&widgets::label(&known.title, &["name"]));
            let button = gtk::Button::new();
            button.set_child(Some(&content));
            button.add_css_class("row");
            widgets::name(&button, &known.title);
            let (weak, to) = (Rc::downgrade(app), page.clone());
            button.connect_clicked(move |_| {
                if let Some(app) = weak.upgrade() {
                    app.open_settings(to.clone());
                }
            });
            list.append(&button);
            nav.push((page, button));
        }
        sheet.append(&list);

        let column = widgets::vbox(20);
        column.add_css_class("settings-page");
        let top = widgets::hbox(6);
        let back = widgets::icon_button("chevron-left", tr("Back", "戻る"));
        back.set_focusable(false);
        back.add_css_class("back");
        let weak = Rc::downgrade(app);
        back.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.open_settings(SettingsPage::Devices);
            }
        });
        top.append(&back);
        let title = widgets::label("", &["title"]);
        title.set_accessible_role(gtk::AccessibleRole::Heading);
        title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        title.set_hexpand(true);
        top.append(&title);
        let close = widgets::icon_button("x", tr("Close settings", "設定を閉じる"));
        close.set_focusable(false);
        close.set_action_name(Some("win.close-settings"));
        top.append(&close);
        column.append(&top);
        let intro = widgets::vbox(0);
        column.append(&intro);
        let (weak, settings): (_, Rc<RefCell<std::rc::Weak<Self>>>) =
            (Rc::downgrade(app), Rc::default());
        let of = settings.clone();
        let form = Form::new(move |id, act| {
            if let (Some(app), Some(settings)) = (weak.upgrade(), of.borrow().upgrade()) {
                settings.act(&app, id, &act);
            }
        });
        column.append(&form.root);
        let scroller = gtk::ScrolledWindow::new();
        scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        scroller.set_hexpand(true);
        scroller.set_vexpand(true);
        scroller.set_child(Some(&column));
        sheet.append(&scroller);
        let this = Rc::new(Self {
            root,
            nav,
            back,
            title,
            intro,
            form,
            scroller,
            shown: RefCell::new(None),
            looking: Cell::new(false),
        });
        settings.replace(Rc::downgrade(&this));
        this
    }

    /// The keyboard starts on the list of pages, or in a page below one.
    pub fn focus(&self) {
        let shown = self.shown.borrow().clone();
        let nav = self
            .nav
            .iter()
            .find(|(page, _)| Some(page) == shown.as_ref());
        match nav {
            Some((_, button)) => {
                button.grab_focus();
            }
            // Mostly all of it is wanted, and `<CR>` is enough.
            None if shown == Some(SettingsPage::Import) => {
                self.form.focus_on(pages::IMPORT);
            }
            None => {
                self.form.focus();
            }
        }
    }

    /// Something over the settings is gone: back to the row it came from.
    pub fn focus_row(&self) {
        self.form.focus();
    }

    /// Where the keyboard is in the list of pages.
    fn on_nav(&self) -> Option<usize> {
        self.nav.iter().position(|(_, button)| button.has_focus())
    }

    /// Takes a key.
    pub fn key(self: &Rc<Self>, app: &Rc<App>, key: Key) {
        // Space does what Enter does, as everywhere in a form.
        let key = if key == ' '.into() {
            Code::Enter.into()
        } else {
            key
        };
        if let Some(at) = self.on_nav() {
            let last = self.nav.len() - 1;
            let scroll = |halves| {
                self.form.scroll(halves);
            };
            let to = match key.code {
                _ if key.alt || key.cmd => return,
                Code::Char('n' | 'j') if key.ctrl => (at + 1).min(last),
                Code::Char('p' | 'k') if key.ctrl => at.saturating_sub(1),
                Code::Char('d') if key.ctrl => return scroll(1.0),
                Code::Char('u') if key.ctrl => return scroll(-1.0),
                _ if key.ctrl => return,
                Code::Char('j') | Code::Down => (at + 1).min(last),
                Code::Char('k') | Code::Up => at.saturating_sub(1),
                Code::Char('g') | Code::Home => 0,
                Code::Char('G') | Code::End => last,
                Code::PageDown => return scroll(1.0),
                Code::PageUp => return scroll(-1.0),
                Code::Tab | Code::Enter | Code::Right | Code::Char('l') => {
                    self.form.focus();
                    return;
                }
                Code::Esc | Code::Char('q') => return app.close_settings(),
                _ => return,
            };
            let (page, button) = &self.nav[to];
            button.grab_focus();
            return app.open_settings(page.clone());
        }
        if self.form.key(key) {
            return;
        }
        let is_below = self
            .shown
            .borrow()
            .as_ref()
            .is_some_and(SettingsPage::is_below);
        match key.code {
            _ if key.ctrl || key.alt || key.cmd => {}
            // To the row that led here.
            Code::Esc | Code::Left | Code::Char('h') if is_below => {
                app.open_settings(SettingsPage::Devices);
            }
            Code::Esc | Code::Char('q') => app.close_settings(),
            Code::Tab | Code::Left | Code::Char('h') => self.focus_nav(),
            _ => {}
        }
    }

    fn focus_nav(&self) {
        let shown = self.shown.borrow();
        let on = shown.as_ref().map(SettingsPage::listed);
        if let Some((_, button)) = self.nav.iter().find(|(page, _)| Some(page) == on.as_ref()) {
            button.grab_focus();
        }
    }

    pub fn update(self: &Rc<Self>, app: &Rc<App>) {
        let Some(page) = app.state.borrow().settings.clone() else {
            return;
        };
        let sections = self.sections(app, &page);
        let Some((title, mut sections)) = sections else {
            // The device is gone, or what was imported.
            return app.open_settings(page.listed());
        };
        if app.settings().broken.is_some() && !page.is_below() {
            sections.splice(0..0, pages::broken(app));
        }
        let before = self.shown.replace(Some(page.clone()));
        let is_new = before.as_ref() != Some(&page);
        if is_new {
            let listed = page.listed();
            for (known, button) in &self.nav {
                let on = *known == listed;
                set_class(button, "selected", on);
                button.update_state(&[gtk::accessible::State::Selected(Some(on))]);
            }
            self.introduce(&page);
            self.scroller.vadjustment().set_value(0.0);
        }
        self.back.set_visible(page.is_below());
        self.title.set_text(&title);
        let on_nav = self.on_nav().is_some();
        if is_new {
            self.form.forget();
        }
        self.form.show(&sections);
        // From a row to the page below it, and back to that row.
        if is_new && !on_nav && before.is_some() {
            match before {
                Some(SettingsPage::Device(id)) => {
                    self.form.focus_on(&format!("known:{id}"));
                }
                Some(SettingsPage::Reach) => {
                    self.form.focus_on("reach");
                }
                _ => self.focus(),
            }
        }
        if is_new {
            self.ask(app, &page);
        }
    }

    /// Asks for what a page shows that nobody tells the app by itself.
    fn ask(self: &Rc<Self>, app: &Rc<App>, page: &SettingsPage) {
        match page {
            SettingsPage::Devices => {
                app.load_all_devices();
                app.look_here();
                app.forget_awake();
                app.load_awake(None);
                self.look_again(app);
            }
            SettingsPage::Permissions => app.look_here(),
            SettingsPage::Agents => app.load_start_options(),
            SettingsPage::Reach => {
                app.load_reach();
                self.look_again(app);
            }
            _ => {}
        }
    }

    /// How the hub is reached, and whether it keeps this computer awake, is
    /// asked for as long as the page shows it: this computer goes to another
    /// network, Tailscale is turned on, an agent goes to work.
    fn look_again(self: &Rc<Self>, app: &Rc<App>) {
        if self.looking.replace(true) {
            return;
        }
        let (weak, settings) = (Rc::downgrade(app), Rc::downgrade(self));
        glib::timeout_add_local(LOOK_AGAIN, move || {
            let (Some(app), Some(settings)) = (weak.upgrade(), settings.upgrade()) else {
                return glib::ControlFlow::Break;
            };
            let page = settings.shown.borrow().clone();
            let on_show = matches!(page, Some(SettingsPage::Reach | SettingsPage::Devices));
            if !on_show || settings.root.parent().is_none() {
                settings.looking.set(false);
                return glib::ControlFlow::Break;
            }
            match page {
                Some(SettingsPage::Reach) => app.load_reach(),
                _ => app.load_awake(None),
            }
            glib::ControlFlow::Continue
        });
    }

    /// A page's title and rows; none for a device that is not there any more.
    fn sections(&self, app: &Rc<App>, page: &SettingsPage) -> Option<(String, Vec<Section>)> {
        let id = page.id();
        let title = || {
            let mut pages = app.settings().pages.into_iter();
            let page = pages.find(|page| page.id == id);
            page.map(|page| page.title).unwrap_or_default()
        };
        let sections = match page {
            SettingsPage::General => pages::general(app),
            SettingsPage::Agents => {
                let mut agents = pages::agents(app);
                agents.extend(pages::of_the_desk(app, id));
                agents
            }
            SettingsPage::Appearance => {
                let mut groups = pages::of_the_desk(app, id);
                for row in groups.iter_mut().flat_map(|group| &mut group.rows) {
                    if row.id == "set:appearance.theme"
                        && let Control::Choice { options, chosen } = &row.control
                    {
                        row.control = Control::Tiles {
                            options: options.clone(),
                            chosen: chosen.clone(),
                        };
                        row.reset = None;
                    }
                }
                let is_look = |group: &&mut Section| {
                    let mut rows = group.rows.iter();
                    rows.any(|row| row.id == "set:appearance.colors")
                };
                if let Some(look) = groups.iter_mut().find(is_look) {
                    look.rows.extend(pages::import_rows(app));
                }
                groups
            }
            SettingsPage::Keys => {
                let mut groups = pages::of_the_desk(app, id);
                if let Some(group) = groups.last_mut() {
                    group.rows.extend([
                        Row::new(
                            "run:help.keys",
                            "list-filter",
                            tr("All keys", "キーの一覧"),
                            "",
                            Control::Keys(app.keys_of("help.keys")),
                        ),
                        Row::new(
                            "config",
                            "file-text",
                            tr("Your own keys", "キーの変更"),
                            tr(
                                "Each mode has a section in the configuration file",
                                "設定ファイルに、モードごとのセクションがあります",
                            ),
                            Control::Button(tr("Open", "開く").into()),
                        ),
                    ]);
                }
                groups
            }
            SettingsPage::Notifications => {
                let mut groups = vec![pages::tells(app)];
                groups.extend(pages::of_the_desk(app, id));
                groups
            }
            SettingsPage::Devices => pages::devices(app),
            SettingsPage::Permissions => pages::permissions(app),
            SettingsPage::About => about(),
            SettingsPage::Import => {
                let sheet = app.import_sheet()?;
                let sections = pages::import(&sheet);
                return Some((sheet.title, sections));
            }
            SettingsPage::Reach => {
                let state = app.state.borrow();
                let sections = reach::sections(state.here.reach.as_ref());
                return Some((tr("How it is reached", "接続方法").into(), sections));
            }
            SettingsPage::Device(device) => {
                let state = app.state.borrow();
                let known = app.known_devices(&state.machines);
                let known = known.iter().find(|known| known.id == *device)?;
                let machine_id = known.machine(&state.machines);
                let machine_id = machine_id.and_then(Machine::machine_id);
                let circle = app.circle_rows(machine_id.as_deref(), known.member.as_deref());
                let sections = known.sections(&state.machines, circle);
                return Some((known.name.clone(), sections));
            }
        };
        Some((title(), sections))
    }

    /// What stands over the rows of a page.
    fn introduce(&self, page: &SettingsPage) {
        widgets::clear(&self.intro);
        match page {
            SettingsPage::Reach => self.intro.append(&widgets::text(
                tr(
                    "Your devices come to this computer directly, on the network both are on or over Tailscale. Everything is encrypted, and only devices you let in get an answer.",
                    "デバイスは、同じネットワークかTailscaleで、このパソコンに直接つながります。通信はすべて暗号化され、許可したデバイスだけがつながります。",
                ),
                &["body", "secondary"],
            )),
            SettingsPage::About => {
                let hello = widgets::vbox(12);
                hello.set_margin_top(8);
                hello.set_halign(gtk::Align::Center);
                let mark = Icon::new("miniphant", 72);
                mark.set_halign(gtk::Align::Center);
                hello.append(&mark);
                let words = widgets::vbox(0);
                let name = widgets::label("Miniphant", &["title"]);
                name.set_xalign(0.5);
                words.append(&name);
                let version = widgets::label(
                    tr(
                        concat!("Version ", env!("CARGO_PKG_VERSION")),
                        concat!("バージョン", env!("CARGO_PKG_VERSION")),
                    ),
                    &["detail"],
                );
                version.set_xalign(0.5);
                words.append(&version);
                hello.append(&words);
                self.intro.append(&hello);
            }
            _ => {}
        }
        self.intro.set_visible(self.intro.first_child().is_some());
    }

    fn act(self: &Rc<Self>, app: &Rc<App>, id: &str, act: &Act) {
        let page = self.shown.borrow().clone();
        if let Some(SettingsPage::Device(device)) = page {
            return act_on_device(app, &device, id, act);
        }
        if id == "source" {
            let window = app.window.upcast_ref();
            return widgets::open_link(SOURCE, Some(window));
        }
        pages::act(app, &self.form, id, act);
    }
}

const SOURCE: &str = "https://github.com/shohei81/miniphant";

fn about() -> Vec<Section> {
    vec![
        Section::new(
            "",
            vec![
                Row::new(
                    "run:app.welcome",
                    "app-window",
                    tr("First start", "初期設定"),
                    tr(
                        "Agents, colours and permissions on one page",
                        "エージェント、配色、権限をまとめて設定",
                    ),
                    Control::Button(tr("Open", "開く").into()),
                ),
                Row::new(
                    "source",
                    "code-xml",
                    tr("Source", "ソースコード"),
                    "github.com/shohei81/miniphant",
                    Control::Button(tr("Open", "開く").into()),
                ),
            ],
        ),
        Section::new(
            tr("Licences", "ライセンス"),
            vec![
                Row::new(
                    "licence",
                    "scale",
                    "Miniphant",
                    "",
                    Control::Says("Apache-2.0".into()),
                ),
                Row::new(
                    "icons",
                    "palette",
                    tr("Icons", "アイコン"),
                    tr(
                        "Lucide, under the ISC licence. The agents' marks belong to their owners.",
                        "Lucide（ISCライセンス）。エージェントのマークはそれぞれの権利者のものです。",
                    ),
                    Control::None,
                ),
                Row::new(
                    "themes",
                    "sun-moon",
                    tr("Colour themes", "配色テーマ"),
                    tr(
                        "iTerm2-Color-Schemes, under the MIT licence",
                        "iTerm2-Color-Schemes（MITライセンス）",
                    ),
                    Control::None,
                ),
            ],
        ),
    ]
}

/// What is done on a device's own page.
fn act_on_device(app: &Rc<App>, device: &str, id: &str, act: &Act) {
    let known = {
        let state = app.state.borrow();
        let known = app.known_devices(&state.machines);
        known.into_iter().find(|known| known.id == device)
    };
    let Some(known) = known else { return };
    let (kind, rest) = id.split_once(':').unwrap_or((id, ""));
    if kind != "shown" && *act != Act::Go {
        return;
    }
    let machine = known.machine.as_deref();
    match kind {
        "rename" => sheets::rename(app, &known),
        "check" => {
            if let Some(machine) = machine {
                sheets::check(app, machine);
            }
        }
        "again" => {
            if let Some(machine) = machine {
                app.close_settings();
                app.connect_again(machine);
            }
        }
        "shown" => {
            if let Some(machine) = machine {
                let on = app.state.borrow().machine(machine).is_some_and(|m| m.shown);
                let wanted = match act {
                    Act::Step(by) => *by > 0,
                    Act::Switch(on) => *on,
                    _ => !on,
                };
                if wanted != on {
                    app.show_machine(machine, wanted);
                }
            }
        }
        "doctor" => {
            if let Some(machine) = machine {
                app.diagnose(machine);
            }
        }
        "circle" => sheets::for_all(app, &devices::act_of(rest)),
        "take" => sheets::take_away(app, &known, rest),
        "remove" => sheets::remove(app, &known),
        _ => {}
    }
}
