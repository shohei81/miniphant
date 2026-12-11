//! Everything that waits for the user, across machines, as a column of
//! cards: approvals to give or deny, and sessions that need an answer.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::glib;
use mphant_protocol::{Command, ServerMessage};

use crate::app::App;
use crate::model::{self, InboxItem, SessionRef};
use crate::widgets::{self, Pill};

/// The keys that answer what an agent asks, as the protocol names them.
pub const ANSWERS: [(&str, &str); 7] = [
    ("1", "1"),
    ("2", "2"),
    ("3", "3"),
    ("y", "y"),
    ("n", "n"),
    ("enter", "Enter"),
    ("esc", "Esc"),
];

pub struct InboxPage {
    pub root: gtk::Box,
    column: gtk::Box,
    scroller: gtk::ScrolledWindow,
    empty: gtk::Box,
    drawn: Cell<u64>,
    cards: RefCell<HashMap<InboxItem, gtk::Widget>>,
    /// What each waiting session's terminal ends with, read every 2 seconds.
    excerpts: Rc<RefCell<HashMap<SessionRef, String>>>,
    focus: RefCell<Option<InboxItem>>,
}

impl InboxPage {
    pub fn new(app: &Rc<App>) -> Rc<Self> {
        let root = widgets::vbox(0);
        root.append(&widgets::pane_header("Inbox", "", &[]));
        let column = widgets::vbox(12);
        column.set_margin_start(24);
        column.set_margin_end(24);
        column.set_margin_bottom(14);
        let clamp = adw::Clamp::new();
        clamp.set_maximum_size(728);
        clamp.set_tightening_threshold(728);
        clamp.set_child(Some(&column));
        let scroller = gtk::ScrolledWindow::new();
        scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        scroller.set_vexpand(true);
        scroller.set_child(Some(&clamp));
        let empty = widgets::empty_note("Nothing waits for you", None);
        root.append(&empty);
        root.append(&scroller);
        let page = Rc::new(Self {
            root,
            column,
            scroller,
            empty,
            drawn: Cell::new(0),
            cards: RefCell::new(HashMap::new()),
            excerpts: Rc::new(RefCell::new(HashMap::new())),
            focus: RefCell::new(None),
        });
        page.poll(app);
        page.update(app);
        page
    }

    /// Reads the end of every waiting session's terminal while the page is
    /// on show.
    fn poll(self: &Rc<Self>, app: &Rc<App>) {
        let (page, app) = (Rc::downgrade(self), Rc::downgrade(app));
        let read = move || {
            let (Some(page), Some(app)) = (page.upgrade(), app.upgrade()) else {
                return glib::ControlFlow::Break;
            };
            let waiting: Vec<(SessionRef, bool)> = app
                .state
                .borrow()
                .waiting()
                .iter()
                .map(|(m, s)| {
                    (
                        SessionRef {
                            machine: m.id.clone(),
                            session: s.id.clone(),
                        },
                        m.connected(),
                    )
                })
                .collect();
            for (session, connected) in waiting {
                if !connected {
                    continue;
                }
                let (weak, at) = (Rc::downgrade(&page), session.clone());
                let command = Command::Read {
                    session: session.session.clone(),
                    lines: 40,
                };
                app.call(&session.machine, command, move |app, answer| {
                    let (Some(page), Ok(ServerMessage::Text { text, .. })) =
                        (weak.upgrade(), answer)
                    else {
                        return;
                    };
                    // The question is at the end; blank lines after it say nothing.
                    let lines: Vec<&str> = text.trim_end().lines().collect();
                    let end = lines[lines.len().saturating_sub(12)..].join("\n");
                    let old = page.excerpts.borrow_mut().insert(at, end.clone());
                    if old.as_deref() != Some(end.as_str()) {
                        page.drawn.set(0);
                        page.update(app);
                    }
                });
            }
            glib::ControlFlow::Continue
        };
        let first = read.clone();
        glib::idle_add_local_once(move || {
            first();
        });
        glib::timeout_add_local(Duration::from_secs(2), read);
    }

    pub fn update(&self, app: &Rc<App>) {
        let state = app.state.borrow();
        let approvals = state.approvals();
        let waiting = state.waiting();
        let excerpts = self.excerpts.borrow();
        let signature = {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            for (machine, approval) in &approvals {
                (
                    &machine.id,
                    approval.id,
                    &approval.title,
                    machine.control,
                    machine.name(),
                )
                    .hash(&mut hasher);
                // Whether a browser approval offers to watch.
                let bot = approval.bot.as_deref();
                (
                    bot.and_then(|b| machine.bot(b)).is_some_and(|b| b.browser),
                    state.browser.as_ref().is_some_and(|w| {
                        w.bot.machine == machine.id && Some(w.bot.bot.as_str()) == bot
                    }),
                )
                    .hash(&mut hasher);
                state
                    .deciding
                    .contains(&(machine.id.clone(), approval.id))
                    .hash(&mut hasher);
            }
            for (machine, session) in &waiting {
                (
                    &machine.id,
                    &session.id,
                    &session.workspace,
                    machine.control,
                )
                    .hash(&mut hasher);
            }
            for (key, value) in excerpts.iter() {
                (key, value).hash(&mut hasher);
            }
            hasher.finish()
        };
        self.empty
            .set_visible(approvals.is_empty() && waiting.is_empty());
        self.scroller.set_visible(!self.empty.is_visible());
        if self.drawn.replace(signature) != signature {
            widgets::clear(&self.column);
            let mut cards = self.cards.borrow_mut();
            cards.clear();
            for (index, (machine, approval)) in approvals.iter().enumerate() {
                let card =
                    crate::chat::approval_card(app, &state, machine, approval, index == 0, true);
                self.column.append(&card);
                cards.insert(
                    InboxItem::Approval(machine.id.clone(), approval.id),
                    card.upcast(),
                );
            }
            for (machine, session) in &waiting {
                let r = SessionRef {
                    machine: machine.id.clone(),
                    session: session.id.clone(),
                };
                let card = waiting_card(
                    app,
                    machine,
                    session,
                    excerpts.get(&r).map(String::as_str).unwrap_or(""),
                );
                self.column.append(&card);
                cards.insert(InboxItem::Session(r), card.upcast());
            }
        }
        // The list beside the pane points at a card.
        let focus = state.inbox_focus.clone();
        if *self.focus.borrow() != focus {
            *self.focus.borrow_mut() = focus.clone();
            if let Some(card) = focus.and_then(|f| self.cards.borrow().get(&f).cloned()) {
                let scroller = self.scroller.clone();
                glib::idle_add_local_once(move || {
                    if let Some(child) = scroller.child()
                        && let Some(point) =
                            card.compute_point(&child, &gtk::graphene::Point::new(0.0, 0.0))
                    {
                        scroller.vadjustment().set_value(point.y() as f64);
                    }
                });
            }
        }
    }
}

/// A session that waits for an answer: the end of its terminal, the way to
/// the session, and the keys that answer most questions.
fn waiting_card(
    app: &Rc<App>,
    machine: &model::Machine,
    session: &mphant_protocol::Session,
    excerpt: &str,
) -> gtk::Box {
    let card = widgets::card();
    card.append(&widgets::card_title(
        &model::session_name(session),
        &format!(
            "{} on {} waits for an answer",
            session.agent,
            machine.name()
        ),
    ));
    if !excerpt.is_empty() {
        card.append(&widgets::well(excerpt));
    }
    let actions = widgets::hbox(8);
    let open = widgets::pill("Open session", Pill::Plain);
    let r = SessionRef {
        machine: machine.id.clone(),
        session: session.id.clone(),
    };
    let (weak, to) = (Rc::downgrade(app), r.clone());
    open.connect_clicked(move |_| {
        if let Some(app) = weak.upgrade() {
            app.select_session(to.clone());
        }
    });
    actions.append(&open);
    if !machine.control {
        actions.append(&widgets::label(
            "This device is paired read-only",
            &["detail"],
        ));
    }
    actions.append(&widgets::spacer());
    let failure = widgets::error_line("");
    failure.set_visible(false);
    for (key, text) in ANSWERS {
        let button = widgets::pill(text, Pill::Normal);
        button.set_tooltip_text(Some(&format!("Press {key} in the session")));
        button.update_property(&[gtk::accessible::Property::Label(key)]);
        button.set_sensitive(machine.control);
        let (weak, to, failed) = (Rc::downgrade(app), r.clone(), failure.clone());
        button.connect_clicked(move |_| {
            let Some(app) = weak.upgrade() else { return };
            let failed = failed.clone();
            let command = Command::Keys {
                session: to.session.clone(),
                keys: vec![key.to_owned()],
            };
            app.call(&to.machine, command, move |_, answer| match answer {
                Ok(_) => failed.set_visible(false),
                Err(why) => {
                    failed.set_text(&why);
                    failed.set_visible(true);
                }
            });
        });
        actions.append(&button);
    }
    card.append(&actions);
    card.append(&failure);
    card.update_property(&[gtk::accessible::Property::Label(&format!(
        "{} waits for an answer",
        model::session_name(session)
    ))]);
    card
}
