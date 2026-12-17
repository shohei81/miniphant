//! Everything that waits for the user, across machines, as a column of
//! cards: approvals to give or deny, and sessions that need an answer.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::time::Duration;

use adw::prelude::*;
use gtk::glib;
use mphant_protocol::{Command, Question, ServerMessage};

use crate::app::App;
use crate::model::{self, InboxItem, SessionRef};
use crate::sidepane::PaneTab;
use crate::widgets::{self, Pill};

/// How much of a waiting session's screen is read for its question, where
/// the hub is too old to read it.
const QUESTION_LINES: u32 = 40;

/// What a waiting session asks, as last read, and why the last answer was
/// not pressed.
#[derive(Default)]
struct Asked {
    question: Option<Question>,
    note: Option<String>,
}

/// What became of an answer.
enum Answered {
    Pressed,
    /// Nothing was pressed; this is what it asks now.
    Changed(Option<Question>),
}

pub struct InboxPage {
    pub root: gtk::Box,
    column: gtk::Box,
    scroller: gtk::ScrolledWindow,
    empty: gtk::Box,
    drawn: Cell<u64>,
    cards: RefCell<HashMap<InboxItem, gtk::Widget>>,
    /// What each waiting session asks, read every 2 seconds.
    asked: Rc<RefCell<HashMap<SessionRef, Asked>>>,
    focus: RefCell<Option<InboxItem>>,
    /// For the cards' answers to come back to.
    me: Weak<Self>,
}

impl InboxPage {
    pub fn new(app: &Rc<App>) -> Rc<Self> {
        let root = widgets::vbox(0);
        root.append(&widgets::pane_header("Inbox", "", &[]));
        let column = widgets::vbox(12);
        column.set_margin_bottom(14);
        let clamp = widgets::reading_clamp(&column, 0);
        let scroller = gtk::ScrolledWindow::new();
        scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        scroller.set_vexpand(true);
        scroller.set_child(Some(&clamp));
        let empty = widgets::empty_note("Nothing waits for you", None);
        root.append(&empty);
        root.append(&scroller);
        let page = Rc::new_cyclic(|me| Self {
            root,
            column,
            scroller,
            empty,
            drawn: Cell::new(0),
            cards: RefCell::new(HashMap::new()),
            asked: Rc::new(RefCell::new(HashMap::new())),
            focus: RefCell::new(None),
            me: me.clone(),
        });
        page.poll(app);
        page.update(app);
        page
    }

    /// Reads what every waiting session asks while the page is on show.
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
                ask(&app, &session, move |app, answer| {
                    let (Some(page), Ok(question)) = (weak.upgrade(), answer) else {
                        return;
                    };
                    page.show(app, at, question, None);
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

    /// Shows what the session asks now; `note` says why an answer was not
    /// pressed, and stays until the question changes again.
    fn show(
        &self,
        app: &Rc<App>,
        session: SessionRef,
        question: Option<Question>,
        note: Option<String>,
    ) {
        let mut asked = self.asked.borrow_mut();
        let entry = asked.entry(session).or_default();
        if entry.question == question && note.is_none() {
            return;
        }
        if note.is_some() || entry.question != question {
            entry.note = note;
        }
        entry.question = question;
        drop(asked);
        self.drawn.set(0);
        self.update(app);
    }

    pub fn update(&self, app: &Rc<App>) {
        let state = app.state.borrow();
        let approvals = state.approvals();
        let waiting = state.waiting();
        let asked = self.asked.borrow();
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
            for (key, value) in asked.iter() {
                (key, value.question.as_ref().map(|q| &q.seen), &value.note).hash(&mut hasher);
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
                let card = crate::approval::approval_card(
                    app,
                    &state,
                    machine,
                    approval,
                    index == 0,
                    true,
                );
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
                let card = waiting_card(app, self, machine, session, asked.get(&r));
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

/// Whether the machine's hub knows `command`.
fn knows(app: &App, machine: &str, command: &Command) -> bool {
    app.state
        .borrow()
        .machine(machine)
        .is_some_and(|m| command.since() <= m.protocol)
}

/// What the session asks now: read by its hub, or here from a hub too old
/// to read it.
fn ask(
    app: &Rc<App>,
    session: &SessionRef,
    done: impl FnOnce(&Rc<App>, Result<Option<Question>, String>) + 'static,
) {
    let command = Command::Question {
        session: session.session.clone(),
    };
    if knows(app, &session.machine, &command) {
        app.call(&session.machine, command, move |app, answer| {
            done(
                app,
                answer.map(|answer| match answer {
                    ServerMessage::Question { question, .. } => question,
                    _ => None,
                }),
            )
        });
        return;
    }
    let read = Command::Read {
        session: session.session.clone(),
        lines: QUESTION_LINES,
    };
    app.call(&session.machine, read, move |app, answer| {
        done(
            app,
            answer.map(|answer| match answer {
                ServerMessage::Text { text, .. } => mphant_protocol::question::read(&text),
                _ => None,
            }),
        )
    });
}

/// Presses `key` if the session still asks the question `seen`, which its
/// hub reads again first; a hub too old to is checked from here.
fn answer(
    app: &Rc<App>,
    session: &SessionRef,
    seen: String,
    key: String,
    done: impl FnOnce(&Rc<App>, Result<Answered, String>) + 'static,
) {
    let command = Command::Answer {
        session: session.session.clone(),
        seen: seen.clone(),
        keys: vec![key.clone()],
    };
    if knows(app, &session.machine, &command) {
        app.call(&session.machine, command, move |app, answer| {
            done(
                app,
                answer.map(|answer| match answer {
                    ServerMessage::Question { question, .. } => Answered::Changed(question),
                    _ => Answered::Pressed,
                }),
            )
        });
        return;
    }
    let to = session.clone();
    ask(app, session, move |app, now| match now {
        Ok(Some(question)) if question.seen == seen => {
            let keys = Command::Keys {
                session: to.session.clone(),
                keys: vec![key],
            };
            app.call(&to.machine, keys, move |app, answer| {
                done(app, answer.map(|_| Answered::Pressed))
            });
        }
        Ok(question) => done(app, Ok(Answered::Changed(question))),
        Err(_) => done(app, Ok(Answered::Changed(None))),
    });
}

/// The question, then its choices a line each, as the screen words them.
fn shown(question: &Question) -> String {
    let mut text = question.text.clone();
    if !question.choices.is_empty() {
        text.push('\n');
    }
    for choice in &question.choices {
        text.push_str(&format!("\n{}. {}", choice.key, choice.label));
    }
    text
}

/// The keys a card offers, as `(key, button, tooltip)`: one for each
/// choice, then Esc; Enter as well where the screen offers no choices to
/// tell apart.
fn answers(question: &Question) -> Vec<(String, String, String)> {
    let mut keys: Vec<_> = question
        .choices
        .iter()
        .map(|c| (c.key.clone(), c.key.clone(), c.label.clone()))
        .collect();
    if keys.is_empty() {
        keys.push((
            "enter".into(),
            "Enter".into(),
            "Press Enter in the session".into(),
        ));
    }
    keys.push((
        "esc".into(),
        "Esc".into(),
        "Press Esc in the session".into(),
    ));
    keys
}

/// A session that waits for an answer: on which machine, what it asks and
/// the answers its screen offers, read again on the hub before a key is
/// pressed, and the way to its changes or its terminal.
fn waiting_card(
    app: &Rc<App>,
    page: &InboxPage,
    machine: &model::Machine,
    session: &mphant_protocol::Session,
    asked: Option<&Asked>,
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
    let question = asked.and_then(|a| a.question.as_ref());
    if let Some(question) = question {
        card.append(&widgets::well(&shown(question)));
    }
    let actions = widgets::hbox(8);
    // The diff where the session works in a repository, else its terminal.
    let diff = Command::Diff {
        session: String::new(),
        turn: None,
    };
    let opens_diff = session.repo.is_some() && diff.since() <= machine.protocol;
    let open = widgets::pill(
        if opens_diff {
            "Open diff"
        } else {
            "Open terminal"
        },
        Pill::Plain,
    );
    let r = SessionRef {
        machine: machine.id.clone(),
        session: session.id.clone(),
    };
    let (weak, to, chat) = (Rc::downgrade(app), r.clone(), session.chat);
    open.connect_clicked(move |_| {
        let Some(app) = weak.upgrade() else { return };
        app.select_session(to.clone());
        // Without a conversation the session shows its terminal itself.
        if opens_diff || chat {
            app.update_side_pane(&to, |pane| {
                pane.open = true;
                pane.tab = if opens_diff {
                    PaneTab::Diff
                } else {
                    PaneTab::Terminal
                };
            });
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
    let keys = question.map(answers).unwrap_or_else(|| {
        // Nothing to answer until the question is read on the hub.
        vec![(
            "esc".into(),
            "Esc".into(),
            "Press Esc in the session".into(),
        )]
    });
    for (key, text, tooltip) in keys {
        let button = widgets::pill(&text, Pill::Normal);
        button.set_tooltip_text(Some(&tooltip));
        widgets::name(&button, &tooltip);
        button.set_sensitive(machine.control && question.is_some());
        let seen = question.map(|q| q.seen.clone()).unwrap_or_default();
        let (weak, to, failed) = (Rc::downgrade(app), r.clone(), failure.clone());
        let back = page.me.clone();
        button.connect_clicked(move |button| {
            let Some(app) = weak.upgrade() else { return };
            button.set_sensitive(false);
            let (failed, at, back, button) =
                (failed.clone(), to.clone(), back.clone(), button.clone());
            answer(
                &app,
                &to,
                seen.clone(),
                key.clone(),
                move |app, answered| {
                    button.set_sensitive(true);
                    match answered {
                        Ok(Answered::Pressed) => failed.set_visible(false),
                        Ok(Answered::Changed(now)) => {
                            let note = match now {
                                Some(_) => "It asks something else now; nothing was pressed",
                                None => "It no longer asks that; nothing was pressed",
                            };
                            if let Some(page) = back.upgrade() {
                                page.show(app, at, now, Some(note.to_owned()));
                            }
                        }
                        Err(why) => {
                            failed.set_text(&why);
                            failed.set_visible(true);
                        }
                    }
                },
            );
        });
        actions.append(&button);
    }
    card.append(&actions);
    card.append(&failure);
    if let Some(note) = asked.and_then(|a| a.note.as_deref()) {
        card.append(&widgets::label(note, &["detail"]));
    }
    widgets::name(
        &card,
        &format!("{} waits for an answer", model::session_name(session)),
    );
    card
}

#[cfg(test)]
mod tests {
    use mphant_protocol::Choice;

    use super::*;

    fn asks(choices: &[(&str, &str)]) -> Question {
        Question {
            text: "Run this?\n  ls".into(),
            choices: choices
                .iter()
                .map(|(key, label)| Choice {
                    key: (*key).into(),
                    label: (*label).into(),
                })
                .collect(),
            seen: "s".into(),
        }
    }

    #[test]
    fn a_card_offers_the_screens_choices_then_esc() {
        let question = asks(&[("1", "Yes"), ("2", "No")]);
        assert_eq!(shown(&question), "Run this?\n  ls\n\n1. Yes\n2. No");
        let keys: Vec<_> = answers(&question).into_iter().map(|a| a.0).collect();
        assert_eq!(keys, ["1", "2", "esc"]);
    }

    #[test]
    fn without_choices_a_card_offers_enter_and_esc() {
        let question = asks(&[]);
        assert_eq!(shown(&question), "Run this?\n  ls");
        let keys: Vec<_> = answers(&question).into_iter().map(|a| a.0).collect();
        assert_eq!(keys, ["enter", "esc"]);
    }
}
