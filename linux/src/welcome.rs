//! The first start: one page in the windows' place, with everything there is
//! to decide and nothing that must be. Every row counts at once and is in the
//! settings, too.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use mphant_desk::{Code, Key};

use crate::app::App;
use crate::desk::icon::Icon;
use crate::desk::{keys, set_class, set_keys};
use crate::form::{Control, Form, Row, Section};
use crate::l10n::tr;
use crate::model::Machine;
use crate::settings::pages;
use crate::widgets::{self, Pill};

pub struct Welcome {
    pub root: gtk::Box,
    form: Rc<Form>,
    /// Why it cannot be started yet.
    says: gtk::Label,
    start: gtk::Button,
    keys: gtk::Box,
    /// The hub here was being set up when it was drawn last.
    sets_up: Cell<bool>,
}

impl Welcome {
    pub fn new(app: &Rc<App>) -> Self {
        let root = widgets::vbox(0);
        root.add_css_class("welcome");
        root.set_visible(false);
        let narrow = |child: &gtk::Widget| {
            let clamp = adw::Clamp::new();
            clamp.set_maximum_size(640);
            clamp.set_tightening_threshold(640);
            clamp.set_margin_start(24);
            clamp.set_margin_end(24);
            clamp.set_child(Some(child));
            clamp
        };

        let page = widgets::vbox(24);
        page.set_margin_top(24);
        page.set_margin_bottom(24);
        let hello = widgets::hbox(12);
        hello.append(&Icon::new("miniphant", 32));
        let words = widgets::vbox(0);
        let title = widgets::label(
            tr("Welcome to Miniphant", "Miniphantへようこそ"),
            &["title"],
        );
        title.set_accessible_role(gtk::AccessibleRole::Heading);
        words.append(&title);
        words.append(&widgets::label(
            tr(
                "Set up what you like now, the rest at any time in Settings.",
                "必要なものだけ設定してください。残りはいつでも「設定」で変更できます。",
            ),
            &["detail"],
        ));
        hello.append(&words);
        page.append(&hello);
        let weak = Rc::downgrade(app);
        let form = Form::new(move |id, act| {
            if let Some(app) = weak.upgrade() {
                let form = app.welcome_form();
                pages::act(&app, &form, id, &act);
            }
        });
        page.append(&form.root);
        let scroller = gtk::ScrolledWindow::new();
        scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        scroller.set_vexpand(true);
        scroller.set_child(Some(&narrow(page.upcast_ref())));
        root.append(&scroller);

        let foot = widgets::hbox(12);
        foot.add_css_class("welcome-foot");
        let says = widgets::label("", &["detail"]);
        says.set_ellipsize(gtk::pango::EllipsizeMode::End);
        says.set_hexpand(true);
        foot.append(&says);
        let content = widgets::hbox(8);
        content.append(&widgets::label(tr("Start", "はじめる"), &[]));
        let cap = keys("");
        content.append(&cap);
        let start = widgets::pill("", Pill::Primary);
        start.set_child(Some(&content));
        widgets::name(&start, tr("Start", "はじめる"));
        let weak = Rc::downgrade(app);
        start.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.leave_welcome();
                app.run("agent.new");
            }
        });
        foot.append(&start);
        let bar = widgets::vbox(0);
        bar.add_css_class("welcome-bar");
        bar.append(&narrow(foot.upcast_ref()));
        root.append(&bar);
        Self {
            root,
            form,
            says,
            start,
            keys: cap,
            sets_up: Cell::new(false),
        }
    }

    pub fn form(&self) -> Rc<Form> {
        self.form.clone()
    }

    pub fn update(&self, app: &Rc<App>) {
        let state = app.state.borrow();
        let here = Section::new(
            tr("This computer", "このパソコン"),
            vec![pages::here(
                app,
                tr(
                    "They go on when Miniphant is closed",
                    "Miniphantを閉じても動き続けます",
                ),
            )],
        );
        let agents = Section::new(tr("Agents", "エージェント"), pages::agents_here(app));
        let sets_up = state.here.setting_up;
        let is_here = state.machines.iter().any(Machine::is_local);
        let is_ready = state.machines.iter().any(|m| m.shown && m.connected());
        drop(state);
        let of_the_desk = |keys: [&str; 2]| -> Vec<Row> {
            let rows = keys.into_iter().filter_map(|key| pages::setting(app, key));
            // What is set here for the first time needs no way back.
            rows.map(|row| Row { reset: None, ..row }).collect()
        };
        let mut look = of_the_desk(["appearance.colors", "appearance.theme"]);
        look.extend(pages::import_offer(app));
        let typing = of_the_desk(["agents.vim", "leader"]);
        let add = |command: &str, icon, title, detail| {
            Row::new(
                &format!("run:{command}"),
                icon,
                title,
                detail,
                Control::Keys(app.keys_of(command)),
            )
        };
        let sections = [
            Some(here),
            Some(agents),
            pages::broken(app),
            Some(Section::new(tr("Appearance", "外観"), look)),
            Some(Section::new(tr("Keys", "キー"), typing)),
            Some(Section::new(
                tr("Permissions", "権限"),
                vec![
                    pages::notifications_row(app),
                    Row {
                        detail: tr(
                            "Computers on the same network see each other",
                            "同じネットワークのパソコンと互いに見つけられます",
                        )
                        .into(),
                        ..pages::nearby_row(app)
                    },
                ],
            )),
            Some(Section::new(
                tr("Other devices", "ほかのデバイス"),
                vec![
                    add(
                        "device.add",
                        "smartphone",
                        tr("Add a phone", "スマートフォンを追加"),
                        tr(
                            "Go on with your sessions from there",
                            "セッションの続きをスマートフォンで",
                        ),
                    ),
                    add(
                        "machine.add",
                        "server",
                        tr("Add a machine", "マシンを追加"),
                        tr(
                            "A computer whose sessions show here",
                            "ほかのパソコンのセッションをここに表示",
                        ),
                    ),
                ],
            )),
        ];
        let sections: Vec<Section> = sections.into_iter().flatten().collect();
        self.form.show(&sections);
        // A second `<CR>` would ask whether to stop it again.
        if self.sets_up.replace(sets_up) && !sets_up && is_here {
            self.form.pass("here");
        }
        self.start.set_sensitive(is_ready);
        set_class(&self.start, "primary", is_ready);
        set_keys(&self.keys, &app.keys_of("agent.new"));
        self.says.set_text(if is_ready {
            ""
        } else {
            tr(
                "Run agents on this computer, or add a machine, to start.",
                "このパソコンでエージェントを動かすか、マシンを追加すると始められます。",
            )
        });
    }

    /// Takes a key of the page's own; the others are the app's as ever.
    pub fn key(&self, app: &Rc<App>, key: Key) -> bool {
        if self.start.has_focus() {
            return match key.code {
                Code::Tab | Code::Up | Code::Char('k') if !key.ctrl => {
                    self.form.focus();
                    true
                }
                Code::Enter => {
                    self.start.emit_clicked();
                    true
                }
                _ => false,
            };
        }
        match key.code {
            Code::Tab if self.start.is_sensitive() => self.start.grab_focus(),
            Code::Tab => true,
            // It can be left once there is something to go to.
            Code::Esc if app.state.borrow().machines.iter().any(is_shown) => {
                app.leave_welcome();
                true
            }
            _ => self.form.key(key),
        }
    }
}

fn is_shown(machine: &Machine) -> bool {
    machine.shown
}
