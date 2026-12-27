//! Installing an agent, or signing in to it, from the settings and the first
//! start: the vendor's own command in a terminal, as a popup over the page.
//! It has every key but `Ctrl-w c`, which ends it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use mphant_desk::{Code, Key, SessionRef};
use mphant_protocol::{AgentAccount, Command, Harness, ServerMessage, SetUpStep};

use super::App;
use crate::desk::icon::Icon;
use crate::desk::{keys, theme};
use crate::l10n::tr;
use crate::panes::{Clip, Grid};
use crate::terminal::{Change, Terminal};
use crate::widgets;

/// The popup, and what is in it.
const WIDTH: i32 = 640;
const INSET: i32 = 12;
const ROWS: u16 = 20;

pub(super) struct SetUp {
    pub root: gtk::Box,
    agent: String,
    clip: Clip,
    terminal: Rc<Terminal>,
    says: gtk::Label,
    /// `Ctrl-w` was pressed.
    leaves: Cell<bool>,
    /// The command has ended.
    ended: Cell<bool>,
}

impl SetUp {
    pub fn terminal(&self) -> &Rc<Terminal> {
        &self.terminal
    }

    /// The text being composed stands at the cursor.
    pub fn place(&self, app: &App, preedit: &gtk::Widget, composing: bool) -> gtk::gdk::Rectangle {
        self.clip.set_grid(self.grid(app, composing));
        self.clip.set_preedit(Some(preedit));
        self.clip.cursor()
    }

    fn grid(&self, app: &App, composing: bool) -> Grid {
        let metrics = app.metrics.borrow();
        Grid {
            pixels: self.terminal.pixels(&metrics),
            cell: metrics.cell,
            rows: None,
            cursor: if composing {
                self.terminal.cursor()
            } else {
                (0, 0)
            },
        }
    }
}

/// Whether it can be used, as far as its hub can tell.
fn is_ready(agent: &Harness) -> bool {
    agent.installed && agent.account != AgentAccount::SignedOut
}

impl App {
    /// Does what an agent needs before it can be used.
    pub fn set_up_agent(self: &Rc<Self>, machine: &str, agent: &str) {
        if self.setup.borrow().is_some() {
            return;
        }
        let found = {
            let state = self.state.borrow();
            let agents = state.machine(machine).and_then(|m| m.agents.as_ref());
            let mut agents = agents.into_iter().flatten();
            agents.find(|known| known.name == agent).cloned()
        };
        let Some(agent) = found.filter(|agent| !is_ready(agent)) else {
            return;
        };
        let step = if agent.installed {
            SetUpStep::SignIn
        } else {
            SetUpStep::Install
        };
        if !agent.steps.contains(&step) {
            return;
        }
        let size = {
            let size = self.metrics.borrow().size(WIDTH - 2 * INSET, i32::MAX);
            mphant_term::Size { rows: ROWS, ..size }
        };
        let command = Command::SetUpAgent {
            harness: agent.name.clone(),
            step,
            viewport: Some(self.viewport_of(size)),
        };
        let of = machine.to_owned();
        self.call(machine, command, move |app, answer| match answer {
            Ok(ServerMessage::SessionOpened { session, .. }) => {
                let session = SessionRef {
                    machine: of,
                    session,
                };
                app.open_setup(session, &agent, step, size);
            }
            Ok(_) => {}
            Err(why) => crate::sheets::failure(app, &why),
        });
    }

    fn open_setup(
        self: &Rc<Self>,
        session: SessionRef,
        agent: &Harness,
        step: SetUpStep,
        size: mphant_term::Size,
    ) {
        let weak = Rc::downgrade(self);
        let terminal = {
            let (metrics, colors) = (self.metrics.borrow(), self.colors.borrow());
            Terminal::new(
                session,
                &metrics,
                (&colors, true),
                move |terminal, change| {
                    if let Some(app) = weak.upgrade() {
                        app.setup_changed(terminal, change);
                    }
                },
            )
        };
        let panel = widgets::vbox(0);
        for class in ["desk-panel", "floats", "desk-popup"] {
            panel.add_css_class(class);
        }
        panel.set_accessible_role(gtk::AccessibleRole::Dialog);
        panel.set_halign(gtk::Align::Center);
        panel.set_valign(gtk::Align::Center);
        panel.set_size_request(WIDTH, -1);
        let top = widgets::hbox(6);
        top.add_css_class("desk-popup-top");
        top.append(&Icon::new(&mphant_desk::icon::agent(Some(&agent.name)), 14));
        let name = &agent.title;
        let title = match step {
            SetUpStep::Install => tr(format!("Install {name}"), format!("{name}をインストール")),
            SetUpStep::SignIn => tr(format!("Sign in to {name}"), format!("{name}にサインイン")),
        };
        widgets::name(&panel, &title);
        top.append(&widgets::label(&title, &["desk-popup-title"]));
        let says = widgets::label("", &["detail"]);
        says.set_hexpand(true);
        says.set_xalign(1.0);
        top.append(&says);
        let leave = keys("^w c");
        leave.set_tooltip_text(Some(tr("Close", "閉じる")));
        top.append(&leave);
        panel.append(&top);
        let clip = Clip::new(&terminal.vte);
        clip.set_halign(gtk::Align::Start);
        panel.append(&clip);
        // Nothing behind it is dimmed, nor reached by the pointer.
        let root = widgets::vbox(0);
        root.set_hexpand(true);
        root.set_vexpand(true);
        panel.set_vexpand(true);
        root.append(&panel);
        theme::watch(&root, |root| root.queue_draw());
        let setup = Rc::new(SetUp {
            root,
            agent: agent.name.clone(),
            clip,
            terminal,
            says,
            leaves: Cell::new(false),
            ended: Cell::new(false),
        });
        setup.clip.set_grid(setup.grid(self, false));
        let ui = self.ui();
        // Over the page, or over the settings in the window's middle.
        if ui.settings.borrow().is_none()
            && let Some(page) = ui.main.compute_bounds(&ui.overlay)
        {
            let end = page.x() + page.width();
            setup.root.set_margin_start(page.x() as i32);
            setup.root.set_margin_end(ui.overlay.width() - end as i32);
        }
        ui.overlay.add_overlay(&setup.root);
        setup.terminal.fit(size);
        {
            let state = self.state.borrow();
            if let Some(machine) = state.machine(&setup.terminal.session.machine)
                && let Some(client) = &machine.client
            {
                setup.terminal.attach(client, machine.generation);
            }
        }
        self.setup.replace(Some(setup));
        self.show();
    }

    fn setup_changed(self: &Rc<Self>, terminal: &Rc<Terminal>, change: Change) {
        let Some(setup) = self.setup.borrow().clone() else {
            return;
        };
        if change == Change::Output {
            if self.input.get().is_some_and(|input| input.composing()) {
                self.place_preedit();
            }
            return;
        }
        setup.clip.set_grid(setup.grid(self, false));
        if terminal.detached().is_some() && !setup.ended.replace(true) {
            // What went wrong stays to be read; what went well is seen on
            // the page.
            setup.says.set_text(tr(
                "It has ended. Esc closes",
                "終了しました。Escで閉じます",
            ));
            self.load_start_options_of(&terminal.session.machine);
        }
    }

    /// The hub has told of its agents: a popup whose command has done its
    /// work goes.
    pub(super) fn setup_done(self: &Rc<Self>, machine: &str) {
        let Some(setup) = self.setup.borrow().clone() else {
            return;
        };
        let is_done = setup.ended.get() && setup.terminal.session.machine == machine && {
            let state = self.state.borrow();
            let agents = state.machine(machine).and_then(|m| m.agents.as_ref());
            let mut agents = agents.into_iter().flatten();
            agents.any(|agent| agent.name == setup.agent && is_ready(agent))
        };
        if is_done {
            self.close_setup();
        }
    }

    /// False when nothing was set up.
    pub(super) fn close_setup(self: &Rc<Self>) -> bool {
        let Some(setup) = self.setup.take() else {
            return false;
        };
        self.input.get().expect("built").attend(None);
        self.ui().overlay.remove_overlay(&setup.root);
        if !setup.ended.get() {
            let SessionRef { machine, session } = setup.terminal.session.clone();
            let of = machine.clone();
            self.call(
                &machine,
                Command::CloseSession {
                    session,
                    remove_worktree: false,
                },
                move |app, _| {
                    app.load_start_options_of(&of);
                },
            );
        }
        let settings = self.ui().settings.borrow().clone();
        if let Some(settings) = settings {
            settings.focus_row();
        }
        self.changed();
        true
    }

    /// A key while the popup is there. True when it was the popup's own.
    pub(super) fn setup_key(self: &Rc<Self>, setup: &SetUp, key: Option<Key>) -> bool {
        let Some(key) = key else { return false };
        if setup.ended.get() {
            if matches!(key.code, Code::Esc | Code::Enter | Code::Char('q')) {
                self.close_setup();
            }
            return true;
        }
        if setup.leaves.replace(false) {
            if matches!(key.code, Code::Char('c' | 'q')) {
                self.close_setup();
            }
            return true;
        }
        if key == Key::ctrl('w') {
            setup.leaves.set(true);
            return true;
        }
        false
    }
}

pub(super) type Setup = RefCell<Option<Rc<SetUp>>>;
