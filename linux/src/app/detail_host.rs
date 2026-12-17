//! The detail host: the pane beside the sidebar, and the page it shows for
//! what is selected there.

use std::rc::Rc;

use adw::prelude::*;

use super::App;
use crate::model::{BotRef, ConnState, MachineId, SessionRef, Tab};
use crate::notify::{self, Target};
use crate::sidepane::SidePane;
use crate::{browser, chat, inbox, localhub, newsession, session, widgets};

/// What the pane beside the sidebar shows. A new key builds a new page; the
/// same key updates the page in place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PaneKey {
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

/// The pane beside the sidebar, and the page in it.
pub(super) struct DetailHost {
    pub(super) pane: gtk::Box,
    key: Option<PaneKey>,
    page: Page,
}

impl DetailHost {
    pub(super) fn new() -> Self {
        let pane = widgets::vbox(0);
        pane.set_hexpand(true);
        Self {
            pane,
            key: None,
            page: Page::Other,
        }
    }
}

impl App {
    pub(super) fn pane_key(&self) -> PaneKey {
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

    pub(super) fn update_pane(self: &Rc<Self>) {
        let key = self.pane_key();
        let current = {
            let ui = self.ui.borrow();
            let ui = ui.as_ref().expect("built");
            if ui.detail.key.as_ref() == Some(&key) {
                match &ui.detail.page {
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
            match &ui.as_ref().expect("built").detail.page {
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
        widgets::clear(&ui.detail.pane);
        ui.detail.pane.append(&widget);
        ui.detail.key = Some(key);
        ui.detail.page = page;
    }

    /// Draws the newest picture of the browser in the chat that shows it;
    /// false when no chat on screen does.
    pub fn show_browser_frame(self: &Rc<Self>) -> bool {
        let page = match &self.ui.borrow().as_ref().expect("built").detail.page {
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
    pub(super) fn withdraw_shown(&self) {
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
}
