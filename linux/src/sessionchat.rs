//! A session as a conversation (#28): what its harness wrote into its
//! transcript, as the hub reads it, drawn as a bot's chat is. While the
//! agent waits for an answer, the last lines of its terminal and the keys
//! that answer it stand under the open step. The composer sends to the
//! session as its terminal would.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use adw::prelude::*;
use gtk::glib;
use mphant_client::turn;
use mphant_protocol::{ChatMessage, Command, ServerMessage};

use crate::app::App;
use crate::conversation::{self, Entry};
use crate::model::SessionRef;
use crate::session::KEYS;
use crate::widgets::{self, Pill, SearchField};

struct Drawn {
    first: u64,
    signature: u64,
    widget: gtk::Widget,
    labels: Vec<gtk::Label>,
}

#[derive(Default)]
struct Search {
    on: bool,
    needle: String,
    at: usize,
}

pub struct SessionChat {
    pub root: gtk::Box,
    app: Weak<App>,
    session: SessionRef,
    scroller: gtk::ScrolledWindow,
    failure: gtk::Label,
    entries: gtk::Box,
    empty: gtk::Box,
    busy: gtk::Spinner,
    /// What the agent asks while it is blocked: its screen and the keys.
    question: gtk::Box,
    screen: gtk::Label,
    keys: gtk::Box,
    composer: Rc<widgets::Composer>,
    /// The model and effort of the next turn, where the harness takes them
    /// as slash commands. No permission switch: a harness in a terminal
    /// changes its mode only in ways the app cannot aim (docs/engines.md).
    model: widgets::Select,
    effort: widgets::Select,
    /// What the next turn was last set to from here, by label.
    chosen: RefCell<(Option<String>, Option<String>)>,
    turn_drawn: Cell<u64>,
    send_error: gtk::Label,
    drawn: RefCell<Vec<Drawn>>,
    at_bottom: Cell<bool>,
    /// Whether the screen is being read, which it is while the agent waits.
    reading: Cell<bool>,
    search: RefCell<Search>,
    search_field: SearchField,
}

impl SessionChat {
    pub fn new(app: &Rc<App>, session: &SessionRef) -> Rc<Self> {
        let root = widgets::vbox(0);
        root.set_vexpand(true);

        let failure = widgets::error_line("");
        failure.add_css_class("chat");
        failure.set_visible(false);
        let entries = widgets::vbox(14);
        let busy = widgets::spinner();
        busy.set_halign(gtk::Align::Start);
        busy.set_visible(false);

        let question = widgets::card();
        question.append(&widgets::card_title(
            "Waiting for your answer",
            "What the terminal shows",
        ));
        // The terminal's lines as it laid them out: a well that scrolls
        // sideways rather than wraps.
        let well = widgets::well("");
        // Room for the question itself; more scrolls, so the conversation
        // keeps its room on a small window.
        well.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Automatic);
        well.set_max_content_height(150);
        let screen = well
            .child()
            .and_downcast::<gtk::Viewport>()
            .and_then(|v| v.child())
            .and_downcast::<gtk::Label>()
            .expect("a well holds a label");
        question.append(&well);
        let keys = widgets::hbox(6);
        for (key, text) in KEYS {
            let button = widgets::small_pill(text, Pill::Normal);
            button.set_tooltip_text(Some(&format!("Press {key} in the session")));
            widgets::name(&button, key);
            keys.append(&button);
        }
        question.append(&keys);
        question.set_visible(false);

        let column = widgets::vbox(14);
        column.set_margin_bottom(14);
        column.append(&failure);
        column.append(&entries);
        column.append(&busy);
        let clamp = widgets::reading_clamp(&column, 0);
        // A short conversation sits at the bottom, by the composer.
        clamp.set_valign(gtk::Align::End);
        let scroller = gtk::ScrolledWindow::new();
        scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        scroller.set_vexpand(true);
        scroller.set_child(Some(&clamp));
        let empty = widgets::empty_note("Nothing said in this session yet", None);
        empty.set_visible(false);
        let middle = widgets::vbox(0);
        middle.set_vexpand(true);
        middle.append(&empty);
        middle.append(&scroller);
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&middle));
        overlay.set_vexpand(true);
        root.append(&overlay);

        let composer = widgets::Composer::new("Message");
        let model = widgets::Select::new("Model of the next turn");
        let effort = widgets::Select::new("Effort of the next turn");
        composer.trailing.append(&model.button);
        composer.trailing.append(&effort.button);
        let send_error = widgets::error_line("");
        send_error.set_visible(false);
        let unsent = widgets::label("", &["detail"]);
        crate::session::take_unsent(app, session, &composer, &unsent);
        let dock = widgets::vbox(8);
        // The question stays in view over the composer, with the keys that
        // answer it, however far the conversation is scrolled.
        dock.append(&question);
        dock.append(&composer.root);
        dock.append(&send_error);
        dock.append(&unsent);
        dock.set_margin_bottom(18);
        let dock_clamp = widgets::reading_clamp(&dock, 32);
        root.append(&dock_clamp);

        let page = Rc::new_cyclic(|weak: &Weak<SessionChat>| {
            let (changed, stepped, closed) = (weak.clone(), weak.clone(), weak.clone());
            let search_field = SearchField::new(
                move |needle| {
                    if let Some(page) = changed.upgrade() {
                        let mut search = page.search.borrow_mut();
                        search.needle = needle;
                        search.at = 0;
                        drop(search);
                        page.mark_matches(true);
                    }
                },
                move |step| {
                    if let Some(page) = stepped.upgrade() {
                        page.step(step);
                    }
                },
                move || {
                    if let Some(page) = closed.upgrade() {
                        page.end_find();
                    }
                },
            );
            search_field.root.set_visible(false);
            overlay.add_overlay(&search_field.root);
            Self {
                root,
                app: Rc::downgrade(app),
                session: session.clone(),
                scroller: scroller.clone(),
                failure,
                entries,
                empty,
                busy,
                question,
                screen,
                keys,
                composer,
                model,
                effort,
                chosen: RefCell::new((None, None)),
                turn_drawn: Cell::new(0),
                send_error,
                drawn: RefCell::new(Vec::new()),
                at_bottom: Cell::new(true),
                reading: Cell::new(false),
                search: RefCell::new(Search::default()),
                search_field,
            }
        });

        let adjustment = scroller.vadjustment();
        let weak = Rc::downgrade(&page);
        // Only scrolling decides whether the end is followed: a value that
        // changed because the conversation or the room for it did is not
        // the user moving away from the end.
        let shape = Cell::new((0.0, 0.0));
        adjustment.connect_value_changed(move |adjustment| {
            if let Some(page) = weak.upgrade() {
                let now = (adjustment.upper(), adjustment.page_size());
                if shape.replace(now) != now {
                    return;
                }
                let end = adjustment.upper() - adjustment.page_size();
                page.at_bottom.set(adjustment.value() >= end - 48.0);
            }
        });
        let weak = Rc::downgrade(&page);
        adjustment.connect_upper_notify(move |adjustment| {
            if let Some(page) = weak.upgrade()
                && page.at_bottom.get()
            {
                adjustment.set_value(adjustment.upper() - adjustment.page_size());
            }
        });
        // The question over the composer takes room from the conversation.
        let weak = Rc::downgrade(&page);
        adjustment.connect_page_size_notify(move |adjustment| {
            if let Some(page) = weak.upgrade()
                && page.at_bottom.get()
            {
                adjustment.set_value(adjustment.upper() - adjustment.page_size());
            }
        });

        let (weak, back) = (Rc::downgrade(app), Rc::downgrade(&page));
        page.composer.on_send(move |text| {
            let (Some(app), Some(page)) = (weak.upgrade(), back.upgrade()) else {
                return;
            };
            page.at_bottom.set(true);
            let (said, back) = (text.clone(), back.clone());
            let command = Command::Prompt {
                session: page.session.session.clone(),
                text,
            };
            let unsent = unsent.clone();
            app.call(&page.session.machine, command, move |app, answer| {
                let Some(page) = back.upgrade() else { return };
                match answer {
                    Ok(_) => {
                        crate::session::sent(app, &page.session, &unsent);
                        page.send_error.set_visible(false);
                    }
                    Err(why) => {
                        if page.composer.draft().is_empty() {
                            page.composer.set_draft(&said);
                        }
                        page.send_error.set_text(&why);
                        page.send_error.set_visible(true);
                    }
                }
            });
        });
        // Stops a running turn the way its terminal does: with esc.
        let (weak, back) = (Rc::downgrade(app), Rc::downgrade(&page));
        page.composer.on_stop(move || {
            let (Some(app), Some(page)) = (weak.upgrade(), back.upgrade()) else {
                return;
            };
            page.send(
                &app,
                Command::Keys {
                    session: page.session.session.clone(),
                    keys: vec!["esc".to_owned()],
                },
            );
        });
        // `+` offers the harness's own commands, typed.
        let back = Rc::downgrade(&page);
        page.composer.more.item("Command", false, move || {
            if let Some(page) = back.upgrade() {
                if page.composer.draft().is_empty() {
                    page.composer.set_draft("/");
                }
                page.composer.focus();
            }
        });
        let mut child = page.keys.first_child();
        for (key, _) in KEYS {
            let Some(button) = child.and_downcast::<gtk::Button>() else {
                break;
            };
            let (weak, back) = (Rc::downgrade(app), Rc::downgrade(&page));
            button.connect_clicked(move |_| {
                let (Some(app), Some(page)) = (weak.upgrade(), back.upgrade()) else {
                    return;
                };
                let command = Command::Keys {
                    session: page.session.session.clone(),
                    keys: vec![key.to_owned()],
                };
                let back = Rc::downgrade(&page);
                app.call(&page.session.machine, command, move |_, answer| {
                    if let Some(page) = back.upgrade() {
                        page.send_error
                            .set_text(answer.as_ref().err().map_or("", |e| e));
                        page.send_error.set_visible(answer.is_err());
                    }
                });
            });
            child = button.next_sibling();
        }
        page
    }

    pub fn focus(&self) {
        self.composer.focus();
    }

    pub fn update(self: &Rc<Self>, app: &Rc<App>) {
        let state = app.state.borrow();
        let Some(machine) = state.machine(&self.session.machine) else {
            return;
        };
        let Some(session) = machine.session(&self.session.session) else {
            return;
        };
        let Some(log) = machine.session_chats.get(&self.session.session) else {
            // Not followed yet, or forgotten with a connection that ended.
            drop(state);
            app.follow_session(&self.session.machine, &self.session.session);
            return;
        };
        let messages = &log.messages;
        let nothing = log.loaded && messages.is_empty() && log.failure.is_none();
        self.empty.set_visible(nothing);
        self.scroller.set_visible(!nothing);
        self.failure.set_visible(log.failure.is_some());
        self.failure.set_text(log.failure.as_deref().unwrap_or(""));
        self.draw_entries(messages, session.status == "working");

        let blocked = session.status == "blocked";
        self.question.set_visible(blocked && machine.connected());
        self.keys.set_sensitive(machine.control);
        // The harnesses write a reply whole when it is done: until then the
        // session's status is what says it is at work.
        self.busy
            .set_visible(session.status == "working" && messages.last().is_none_or(|m| m.done));
        self.composer.set_placeholder(&if machine.control {
            format!("Message {}", session.agent)
        } else {
            "This device is paired read-only".to_owned()
        });
        self.composer.set_enabled(machine.control);
        self.composer
            .set_can_stop(session.status == "working" && machine.control);
        self.composer.more.button.set_visible(machine.control);
        let agent = session.agent.clone();
        let control = machine.control;
        drop(state);
        self.draw_turn(app, control, &agent);
        self.follow_end();
        if blocked && !self.reading.replace(true) {
            self.read_screen(app);
        }
    }

    /// Sends `command` to the session, saying under the composer if it fails.
    fn send(self: &Rc<Self>, app: &Rc<App>, command: Command) {
        let back = Rc::downgrade(self);
        app.call(&self.session.machine, command, move |_, answer| {
            if let Some(page) = back.upgrade() {
                page.send_error
                    .set_text(answer.as_ref().err().map_or("", |e| e));
                page.send_error.set_visible(answer.is_err());
            }
        });
    }

    /// The Model and Effort menus, where the harness takes them as slash
    /// commands; the model's says what changes only in a new session.
    fn draw_turn(self: &Rc<Self>, app: &Rc<App>, control: bool, harness: &str) {
        let (models, efforts) = turn::table(harness);
        self.model.button.set_visible(control);
        self.effort
            .button
            .set_visible(control && !efforts.is_empty());
        let chosen = self.chosen.borrow().clone();
        let drawn = conversation::hash(&(control, harness, &chosen));
        if !control || self.turn_drawn.replace(drawn) == drawn {
            return;
        }
        self.model.set_title(chosen.0.as_deref().unwrap_or("Model"));
        self.effort
            .set_title(chosen.1.as_deref().unwrap_or("Effort"));
        self.model.clear();
        for (value, label) in models {
            let command = turn::model_command(harness, value);
            self.turn_item(
                app,
                &self.model,
                label,
                chosen.0.as_deref() == Some(label),
                command,
                true,
            );
        }
        if models.is_empty() {
            self.model
                .header(&format!("{harness} picks its model in its terminal"));
        }
        self.model
            .header("Provider and harness stay for this session");
        self.effort.clear();
        for (value, label) in efforts {
            let command = turn::effort_command(harness, value);
            self.turn_item(
                app,
                &self.effort,
                label,
                chosen.1.as_deref() == Some(label),
                command,
                false,
            );
        }
    }

    fn turn_item(
        self: &Rc<Self>,
        app: &Rc<App>,
        select: &widgets::Select,
        label: &'static str,
        on: bool,
        command: Option<String>,
        model: bool,
    ) {
        let (weak, back) = (Rc::downgrade(app), Rc::downgrade(self));
        select.item(label, on, move || {
            let (Some(app), Some(page), Some(text)) =
                (weak.upgrade(), back.upgrade(), command.clone())
            else {
                return;
            };
            let session = page.session.session.clone();
            let back = Rc::downgrade(&page);
            app.call(
                &page.session.machine,
                Command::Prompt { session, text },
                move |app, answer| {
                    let Some(page) = back.upgrade() else { return };
                    match answer {
                        Ok(_) => {
                            let mut chosen = page.chosen.borrow_mut();
                            if model {
                                chosen.0 = Some(label.to_owned());
                            } else {
                                chosen.1 = Some(label.to_owned());
                            }
                            drop(chosen);
                            page.send_error.set_visible(false);
                            page.update(app);
                        }
                        Err(why) => {
                            page.send_error.set_text(&why);
                            page.send_error.set_visible(true);
                        }
                    }
                },
            );
        });
    }

    /// Keeps the end in view once what grew there is laid out, unless the
    /// user scrolled up.
    fn follow_end(&self) {
        if !self.at_bottom.get() {
            return;
        }
        // After the frame that lays out what changed, which an idle callback
        // can come before.
        let scroller = self.scroller.clone();
        glib::timeout_add_local_once(Duration::from_millis(60), move || {
            scroller.emit_scroll_child(gtk::ScrollType::End, false);
            // A value reached while the view was off screen may not have
            // moved what it shows.
            if let Some(viewport) = scroller.child() {
                viewport.queue_allocate();
            }
        });
    }

    /// Reads the end of the terminal once a second while the agent waits.
    fn read_screen(self: &Rc<Self>, app: &Rc<App>) {
        let (page, app) = (Rc::downgrade(self), Rc::downgrade(app));
        let read = move || {
            let (Some(page), Some(app)) = (page.upgrade(), app.upgrade()) else {
                return glib::ControlFlow::Break;
            };
            let blocked = app
                .state
                .borrow()
                .machine(&page.session.machine)
                .and_then(|m| m.session(&page.session.session))
                .is_some_and(|s| s.status == "blocked");
            if !blocked {
                page.reading.set(false);
                return glib::ControlFlow::Break;
            }
            let command = Command::Read {
                session: page.session.session.clone(),
                lines: 10,
            };
            let back = Rc::downgrade(&page);
            app.call(&page.session.machine, command, move |_, answer| {
                if let (Some(page), Ok(ServerMessage::Text { text, .. })) = (back.upgrade(), answer)
                {
                    page.screen.set_text(text.trim_end());
                    page.follow_end();
                }
            });
            glib::ControlFlow::Continue
        };
        let first = read.clone();
        glib::idle_add_local_once(move || {
            first();
        });
        glib::timeout_add_local(Duration::from_secs(1), read);
    }

    /// `working`: the session's turn still runs.
    fn draw_entries(&self, messages: &[ChatMessage], working: bool) {
        let entries = conversation::grouping(messages, working);
        let mut drawn = self.drawn.borrow_mut();
        let mut changed = false;
        for (index, entry) in entries.iter().enumerate() {
            let signature = conversation::hash(&(
                entry
                    .messages()
                    .iter()
                    .map(|m| (m.seq, &m.text, m.done, m.failed))
                    .collect::<Vec<_>>(),
                matches!(entry, Entry::Folded { .. }),
            ));
            if drawn
                .get(index)
                .is_some_and(|d| d.first == entry.first() && d.signature == signature)
            {
                continue;
            }
            let (widget, labels) = conversation::draw_plain(entry);
            widget.set_tooltip_text(Some(&conversation::time_of(&entry.messages()[0])));
            let fresh = Drawn {
                first: entry.first(),
                signature,
                widget,
                labels,
            };
            if let Some(old) = drawn.get_mut(index) {
                self.entries
                    .insert_child_after(&fresh.widget, Some(&old.widget));
                self.entries.remove(&old.widget);
                *old = fresh;
            } else {
                self.entries.append(&fresh.widget);
                drawn.push(fresh);
            }
            changed = true;
        }
        while drawn.len() > entries.len() {
            let gone = drawn.pop().expect("longer");
            self.entries.remove(&gone.widget);
            changed = true;
        }
        drop(drawn);
        if changed && self.search.borrow().on {
            self.mark_matches(false);
        }
    }

    /// 0 opens the search; 1 and -1 go on towards older or newer matches.
    pub fn find(&self, step: i32) {
        if step == 0 || !self.search.borrow().on {
            self.search.borrow_mut().on = true;
            self.search_field.root.set_visible(true);
            self.search_field.entry.grab_focus();
            self.mark_matches(true);
        } else {
            self.step(step);
        }
    }

    fn end_find(&self) {
        *self.search.borrow_mut() = Search::default();
        self.search_field.entry.set_text("");
        self.search_field.root.set_visible(false);
        self.mark_matches(false);
        self.composer.focus();
    }

    fn step(&self, offset: i32) {
        let total = self.matches().len();
        if total == 0 {
            return;
        }
        let mut search = self.search.borrow_mut();
        let at = search.at.min(total - 1) as i32;
        search.at = (at + offset).rem_euclid(total as i32) as usize;
        drop(search);
        self.mark_matches(true);
    }

    fn matches(&self) -> Vec<(gtk::Label, (usize, usize))> {
        let search = self.search.borrow();
        if !search.on || search.needle.is_empty() {
            return Vec::new();
        }
        let mut found = Vec::new();
        for label in self.drawn.borrow().iter().flat_map(|d| d.labels.iter()) {
            let text = label.text();
            for range in widgets::find_all(&text, &search.needle) {
                found.push((label.clone(), range));
            }
        }
        found
    }

    fn mark_matches(&self, scroll: bool) {
        for label in self.drawn.borrow().iter().flat_map(|d| d.labels.iter()) {
            label.set_attributes(None);
        }
        let found = self.matches();
        let total = found.len();
        let at = self.search.borrow().at.min(total.saturating_sub(1));
        let current = (total > 0).then(|| total - 1 - at);
        self.search_field.show_count(total, current.map(|_| at));
        conversation::paint(&found, current);
        if scroll && let Some(index) = current {
            let label = found[index].0.clone();
            let scroller = self.scroller.clone();
            self.at_bottom.set(false);
            glib::idle_add_local_once(move || {
                if let Some(child) = scroller.child()
                    && let Some(point) =
                        label.compute_point(&child, &gtk::graphene::Point::new(0.0, 0.0))
                {
                    let adjustment = scroller.vadjustment();
                    adjustment
                        .set_value((point.y() as f64 - adjustment.page_size() / 3.0).max(0.0));
                }
            });
        }
    }
}

impl Drop for SessionChat {
    /// The hub stops sending the conversation once nothing shows it. Later,
    /// since the app's state may be borrowed while a page goes.
    fn drop(&mut self) {
        let (app, session) = (self.app.clone(), self.session.clone());
        glib::idle_add_local_once(move || {
            if let Some(app) = app.upgrade() {
                app.leave_session(&session.machine, &session.session);
            }
        });
    }
}
