//! A machine's connectors as a bot's page opens them: those in use first,
//! each with what it still needs.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use adw::prelude::*;
use mphant_protocol::{Command, Connector, ConnectorState, ServerMessage};

use super::detail::Detail;
use super::{growing, missing_keys};
use crate::app::App;
use crate::model::MachineId;
use crate::widgets::{self, Pill, Sheet};

/// What the hub said its connectors are.
enum Listed {
    Loading,
    Failed(String),
    Got(Vec<Connector>),
}

/// What runs when a connector's sheet closes.
type Closed = Box<dyn Fn()>;

/// The connectors of one machine, in the sheet a bot's page opens.
pub struct Page {
    pub root: gtk::Box,
    pub machine: MachineId,
    listed: RefCell<Listed>,
    /// Bumped with every answer, so a redraw happens only for news.
    version: Cell<u64>,
    drawn: Cell<Option<(u64, bool, bool)>>,
    /// The connector's sheet that is open, refilled with every answer.
    pub(super) detail: RefCell<Weak<Detail>>,
    /// A connector whose sheet opens once the list is in, and what to do
    /// when that sheet closes.
    opening: RefCell<Option<(String, Closed)>>,
}

impl Page {
    pub fn new(app: &Rc<App>, machine: &str) -> Rc<Self> {
        let page = Self::new_unloaded(machine);
        page.load(app);
        page
    }

    fn new_unloaded(machine: &str) -> Rc<Self> {
        Rc::new(Self {
            root: widgets::vbox(24),
            machine: machine.to_owned(),
            listed: RefCell::new(Listed::Loading),
            version: Cell::new(0),
            drawn: Cell::new(None),
            detail: RefCell::new(Weak::new()),
            opening: RefCell::new(None),
        })
    }

    /// Asks the hub again, and shows what it says here and in the sheet.
    pub fn load(self: &Rc<Self>, app: &Rc<App>) {
        let connected = app
            .state
            .borrow()
            .machine(&self.machine)
            .is_some_and(|m| m.connected());
        if !connected {
            self.update(app);
            return;
        }
        let weak = Rc::downgrade(self);
        // A page that only opens a connector's sheet lives in that sheet,
        // and until then in this call.
        let opening = self.opening.borrow().is_some().then(|| self.clone());
        app.call(&self.machine, Command::Connectors, move |app, answer| {
            let Some(page) = weak.upgrade().or(opening) else {
                return;
            };
            *page.listed.borrow_mut() = match answer {
                Ok(ServerMessage::Connectors { connectors, .. }) => Listed::Got(connectors),
                Ok(_) => Listed::Failed("The hub answered with something else.".to_owned()),
                Err(why) => Listed::Failed(why),
            };
            page.version.set(page.version.get() + 1);
            page.update(app);
            let opening = page.opening.borrow_mut().take();
            if let Some((name, closed)) = opening {
                if let Some(detail) = Detail::open(app, &page, &name) {
                    detail.sheet.dialog.connect_closed(move |_| closed());
                }
                return;
            }
            let open = page.detail.borrow().upgrade();
            if let Some(detail) = open
                && let Listed::Got(list) = &*page.listed.borrow()
            {
                match list.iter().find(|c| c.name == detail.name) {
                    Some(connector) => detail.fill(app, connector),
                    None => {
                        detail.sheet.dialog.close();
                    }
                }
            }
        });
    }

    pub fn update(self: &Rc<Self>, app: &Rc<App>) {
        let (connected, control, name) = {
            let state = app.state.borrow();
            let Some(machine) = state.machine(&self.machine) else {
                return;
            };
            (machine.connected(), machine.control, machine.name())
        };
        let signature = (self.version.get(), connected, control);
        let previous = self.drawn.replace(Some(signature));
        if previous == Some(signature) {
            return;
        }
        // Back from offline: what the hub has may have changed meanwhile.
        if connected && previous.is_some_and(|(_, was, _)| !was) {
            self.load(app);
        }
        widgets::clear(&self.root);
        if !connected {
            self.root.append(&widgets::label(
                &format!("“{name}” is not connected"),
                &["detail"],
            ));
            return;
        }
        let listed = self.listed.borrow();
        let list = match &*listed {
            Listed::Loading => {
                self.root
                    .append(&widgets::loading_line("Asking the hub for its connectors"));
                return;
            }
            Listed::Failed(why) => {
                self.root.append(&widgets::error_line(why));
                return;
            }
            Listed::Got(list) => list,
        };
        let row = |connector: &Connector| {
            let button = control.then(|| {
                let (text, label) =
                    if connector.state == ConnectorState::NotAdded && !connector.custom {
                        ("Add", format!("Add {}", connector.title))
                    } else {
                        ("Manage", format!("Manage {}", connector.title))
                    };
                let button = widgets::small_pill(text, Pill::Normal);
                widgets::name(&button, &label);
                let (app, page, name) = (
                    Rc::downgrade(app),
                    Rc::downgrade(self),
                    connector.name.clone(),
                );
                button.connect_clicked(move |_| {
                    if let (Some(app), Some(page)) = (app.upgrade(), page.upgrade()) {
                        Detail::open(&app, &page, &name);
                    }
                });
                button.upcast::<gtk::Widget>()
            });
            widgets::settings_row(&connector.title, &standing(connector), button.as_ref())
        };
        let in_use: Vec<gtk::Widget> = list
            .iter()
            .filter(|c| c.custom || c.state != ConnectorState::NotAdded)
            .map(row)
            .collect();
        let more: Vec<gtk::Widget> = list
            .iter()
            .filter(|c| !c.custom && c.state == ConnectorState::NotAdded)
            .map(row)
            .collect();
        let in_use = if in_use.is_empty() {
            vec![widgets::settings_row("None yet", "", None)]
        } else {
            in_use
        };
        self.root
            .append(&widgets::settings_section("In use", &in_use));
        if !more.is_empty() {
            self.root
                .append(&widgets::settings_section("More to add", &more));
        }
        let note = if control {
            format!(
                "Connectors run on “{name}”, and its bots reach them there. Keys and sign-ins stay in that machine's vault."
            )
        } else {
            "This device is paired read-only: it sees the connectors, and a device that may control the machine adds and changes them.".to_owned()
        };
        let note = widgets::text(&note, &["detail"]);
        note.set_margin_start(4);
        self.root.append(&note);
    }

    pub(super) fn listed(&self, name: &str) -> Option<Connector> {
        match &*self.listed.borrow() {
            Listed::Got(list) => list.iter().find(|c| c.name == name).cloned(),
            _ => None,
        }
    }
}

/// Opens a connector's sheet away from Settings, e.g. from the first run
/// of a bot or its page; `closed` runs when the sheet closes.
pub fn open(app: &Rc<App>, machine: &str, name: &str, closed: impl Fn() + 'static) {
    let page = Page::new_unloaded(machine);
    *page.opening.borrow_mut() = Some((name.to_owned(), Box::new(closed)));
    page.load(app);
}

/// Where a connector stands, in a few words; nothing more for one that is
/// simply ready, as the default state is not drawn.
fn standing(connector: &Connector) -> String {
    if connector.custom {
        return "Set up by hand in apps.toml".to_owned();
    }
    match connector.state {
        ConnectorState::NeedsSignIn if missing_keys(connector) => "Needs a key".to_owned(),
        ConnectorState::NeedsSignIn => "Needs sign-in".to_owned(),
        ConnectorState::Failing => match &connector.problem {
            Some(problem) => format!("Not working: {problem}"),
            None => "Not working".to_owned(),
        },
        _ => connector.description.clone(),
    }
}

/// The connectors of `machine`, which every bot on it shares: added, set
/// up and removed here. `closed` runs when the sheet closes.
pub fn machine_sheet(app: &Rc<App>, machine: &str, title: &str, closed: impl Fn() + 'static) {
    let sheet = Sheet::new(&format!("Connectors on “{title}”"), "", 560);
    growing(&sheet, 560);
    let page = Page::new(app, machine);
    sheet.content.append(&page.root);
    sheet.cancel("Done");
    let held = RefCell::new(Some(page));
    sheet.dialog.connect_closed(move |_| {
        held.borrow_mut().take();
        closed();
    });
    sheet.present(&app.window);
}
