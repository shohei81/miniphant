//! A conversation as a column of lines, the same in a bot's chat and a
//! session's: what was said, the steps of a turn, and what went wrong.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use adw::prelude::*;
use gtk::{glib, pango};
use mphant_client::steps;
use mphant_protocol::{ChatMessage, Command, Fix, Role, ServerMessage};

use crate::app::App;
use crate::model::{self, BotRef, Machine};
use crate::widgets::{self, Pill};
use crate::{markdown, sheets};

/// One thing in the column: a message, the steps of a turn that runs one
/// per line, or the steps of a turn that is over folded into one line
/// (`mphant_client::steps`, the rule every app shows a conversation by). A
/// line Miniphant wrote itself, saying that another engine answers from
/// here on, is not one of the steps.
pub(crate) enum Entry<'a> {
    Message(&'a ChatMessage),
    Steps(&'a [ChatMessage]),
    Folded {
        steps: &'a [ChatMessage],
        summary: String,
        failed: bool,
    },
}

impl Entry<'_> {
    pub(crate) fn first(&self) -> u64 {
        self.messages()[0].seq
    }

    pub(crate) fn messages(&self) -> &[ChatMessage] {
        match self {
            Entry::Message(m) => std::slice::from_ref(*m),
            Entry::Steps(steps) | Entry::Folded { steps, .. } => steps,
        }
    }
}

/// `running`: the conversation's last turn still runs.
pub(crate) fn grouping(messages: &[ChatMessage], running: bool) -> Vec<Entry<'_>> {
    let lines: Vec<steps::Line> = messages
        .iter()
        .map(|m| steps::Line {
            kind: match m.role {
                Role::User | Role::Routine => steps::LineKind::Said,
                Role::Action if !model::is_engine_change(m) => steps::LineKind::Step,
                _ => steps::LineKind::Other,
            },
            done: m.done,
            failed: m.failed,
            at: m.at,
        })
        .collect();
    steps::blocks(&lines, running)
        .into_iter()
        .map(|block| match block {
            steps::Block::Message(i) => Entry::Message(&messages[i]),
            steps::Block::Steps { start, end } => Entry::Steps(&messages[start..end]),
            steps::Block::Folded {
                start,
                end,
                failed,
                seconds,
            } => Entry::Folded {
                steps: &messages[start..end],
                summary: steps::summary(end - start, failed, seconds),
                failed,
            },
        })
        .collect()
}

/// Marks every match on the pressed fill and the one at `current` in ink,
/// as a primary button is drawn.
pub(crate) fn paint(found: &[(gtk::Label, (usize, usize))], current: Option<usize>) {
    let dark = adw::StyleManager::default().is_dark();
    let (ink, fill) = if dark {
        ((0xf5f5, 0xf5f5, 0xf5f5), (0x3a3a, 0x3a3a, 0x3a3a))
    } else {
        ((0x0d0d, 0x0d0d, 0x0d0d), (0xe8e8, 0xe8e8, 0xe8e8))
    };
    let (paper,) = if dark {
        ((0, 0, 0),)
    } else {
        ((0xffff, 0xffff, 0xffff),)
    };
    let mut lists: Vec<(gtk::Label, pango::AttrList)> = Vec::new();
    for (index, (label, (start, end))) in found.iter().enumerate() {
        let list = match lists.iter().position(|(l, _)| l == label) {
            Some(i) => lists[i].1.clone(),
            None => {
                let list = pango::AttrList::new();
                lists.push((label.clone(), list.clone()));
                list
            }
        };
        let on = Some(index) == current;
        let (r, g, b) = if on { ink } else { fill };
        let mut background = pango::AttrColor::new_background(r, g, b);
        background.set_start_index(*start as u32);
        background.set_end_index(*end as u32);
        list.insert(background);
        if on {
            let mut foreground = pango::AttrColor::new_foreground(paper.0, paper.1, paper.2);
            foreground.set_start_index(*start as u32);
            foreground.set_end_index(*end as u32);
            list.insert(foreground);
        }
    }
    for (label, list) in &lists {
        label.set_attributes(Some(list));
    }
}

pub(crate) fn hash(value: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

/// What an entry is drawn from; a change draws it again.
pub(crate) fn signature(
    entry: &Entry,
    machine: &Machine,
    busy: bool,
    fixed: Option<&std::collections::HashSet<u64>>,
) -> u64 {
    let messages = entry.messages();
    let folded = matches!(entry, Entry::Folded { .. });
    let problem = messages.iter().any(|m| m.role == Role::Problem);
    hash(&(
        messages
            .iter()
            .map(|m| (m.seq, &m.text, m.done, m.failed))
            .collect::<Vec<_>>(),
        folded,
        problem && busy,
        problem && fixed.is_some_and(|f| messages.iter().any(|m| f.contains(&m.seq))),
        problem && machine.control,
        problem && machine.connected(),
    ))
}

pub(crate) fn time_of(message: &ChatMessage) -> String {
    glib::DateTime::from_unix_local(message.at)
        .and_then(|t| t.format("%e %b %Y, %H:%M"))
        .map(|t| t.trim().to_owned())
        .unwrap_or_default()
}

pub(crate) fn draw(
    app: &Rc<App>,
    machine: &Machine,
    bot: &mphant_protocol::Bot,
    entry: &Entry,
    fixed: bool,
) -> (gtk::Widget, Vec<gtk::Label>) {
    match entry {
        Entry::Message(message) if message.role == Role::Problem => {
            problem_line(app, machine, bot, message, fixed)
        }
        _ => draw_plain(entry),
    }
}

/// An entry drawn without what only a bot's chat offers: a problem is its
/// sentence alone.
pub(crate) fn draw_plain(entry: &Entry) -> (gtk::Widget, Vec<gtk::Label>) {
    match entry {
        Entry::Steps(steps) => {
            let (block, labels) = step_lines(steps);
            (block.upcast(), labels)
        }
        Entry::Folded {
            steps,
            summary,
            failed,
        } => {
            // `Worked · N steps · T ›`, opening in place to the steps; the
            // hairline under it moves under the last step.
            let block = widgets::vbox(0);
            block.add_css_class("folded");
            let fold = gtk::Button::with_label(&format!("{summary} ›"));
            fold.add_css_class("fold");
            fold.add_css_class("step");
            if *failed {
                fold.add_css_class("failed");
            }
            fold.set_halign(gtk::Align::Start);
            widgets::name(&fold, summary);
            fold.update_state(&[gtk::accessible::State::Expanded(Some(false))]);
            let (lines, labels) = step_lines(steps);
            lines.set_visible(false);
            lines.set_margin_bottom(6);
            let (shown, summary) = (lines.clone(), summary.clone());
            fold.connect_clicked(move |fold| {
                let open = !shown.is_visible();
                shown.set_visible(open);
                fold.set_label(&format!("{summary} {}", if open { "⌄" } else { "›" }));
                fold.update_state(&[gtk::accessible::State::Expanded(Some(open))]);
            });
            block.append(&fold);
            block.append(&lines);
            (block.upcast(), labels)
        }
        Entry::Message(message) => match message.role {
            Role::User => {
                let (bubble, label) = bubble(&message.text);
                (bubble.upcast(), vec![label])
            }
            Role::Routine => {
                let block = widgets::vbox(4);
                let from = widgets::label("From a routine", &["detail"]);
                from.set_halign(gtk::Align::End);
                block.append(&from);
                let (bubble, label) = bubble(&message.text);
                block.append(&bubble);
                (block.upcast(), vec![label])
            }
            Role::Bot if message.text.is_empty() && !message.done => {
                (widgets::spinner().upcast(), Vec::new())
            }
            Role::Bot => {
                let block = widgets::vbox(8);
                let mut labels = Vec::new();
                for part in markdown::blocks(&message.text) {
                    let (widget, label) = markdown::render(&part);
                    block.append(&widget);
                    labels.extend(label);
                }
                if message.done {
                    // Copy, drawn only while the pointer is over the reply
                    // or it has the keyboard: the reply as Markdown.
                    block.add_css_class("reply");
                    let copy = widgets::icon_button("edit-copy-symbolic", "Copy");
                    copy.add_css_class("copy");
                    copy.set_halign(gtk::Align::Start);
                    let text = message.text.clone();
                    copy.connect_clicked(move |copy| copy.clipboard().set_text(&text));
                    block.append(&copy);
                }
                (block.upcast(), labels)
            }
            Role::Action if model::is_engine_change(message) => {
                let line = widgets::quiet_line(&message.text);
                (line.clone().upcast(), vec![line])
            }
            Role::Action => {
                let (line, label) = step_line(message);
                (line.upcast(), vec![label])
            }
            Role::Problem => {
                let line = widgets::error_line(&message.text);
                line.add_css_class("chat");
                (line.clone().upcast(), vec![line])
            }
        },
    }
}

/// Steps one per line.
fn step_lines(steps: &[ChatMessage]) -> (gtk::Box, Vec<gtk::Label>) {
    let block = widgets::vbox(0);
    let labels = steps
        .iter()
        .map(|step| {
            let (line, label) = step_line(step);
            block.append(&line);
            label
        })
        .collect();
    (block, labels)
}

/// Your message: a fill bubble at the right.
fn bubble(text: &str) -> (gtk::Box, gtk::Label) {
    let label = widgets::text(text, &["chat"]);
    label.set_max_width_chars(56);
    let bubble = widgets::hbox(0);
    bubble.add_css_class("bubble");
    bubble.append(&label);
    bubble.set_halign(gtk::Align::End);
    (bubble, label)
}

/// Something the bot did, on one line of secondary text. A spinner leads it
/// while it runs; it is red if it failed.
fn step_line(message: &ChatMessage) -> (gtk::Box, gtk::Label) {
    let line = widgets::hbox(8);
    if !message.done {
        line.append(&widgets::spinner());
    }
    let label = widgets::label(&message.text, &["step"]);
    if message.failed {
        label.add_css_class("failed");
    }
    label.set_ellipsize(pango::EllipsizeMode::End);
    label.set_selectable(true);
    label.set_focusable(false);
    line.append(&label);
    let state = if !message.done {
        "working"
    } else if message.failed {
        "failed"
    } else {
        ""
    };
    line.update_property(&[gtk::accessible::Property::Description(state)]);
    (line, label)
}

/// Why a bot could not answer: the hub's sentence and, under it, what can be
/// done about it from here. Trying again, when that can help; the one fix
/// the hub names, when this app can apply it; and the error itself.
fn problem_line(
    app: &Rc<App>,
    machine: &Machine,
    bot: &mphant_protocol::Bot,
    message: &ChatMessage,
    fixed: bool,
) -> (gtk::Widget, Vec<gtk::Label>) {
    let block = widgets::vbox(8);
    let sentence = widgets::error_line(&message.text);
    sentence.add_css_class("chat");
    block.append(&sentence);
    let Some(problem) = &message.problem else {
        return (block.upcast(), vec![sentence]);
    };
    let failure = widgets::error_line("");
    failure.set_visible(false);
    let actions = widgets::hbox(8);
    let usable = machine.control && machine.connected();
    let bot_ref = BotRef {
        machine: machine.id.clone(),
        bot: bot.name.clone(),
    };
    // A problem that ended a voice call left no message to answer again,
    // and the engine it is about is the voice model.
    if !problem.voice && (problem.retry || fixed) {
        let retry = widgets::small_pill("Try again", Pill::Normal);
        retry.set_tooltip_text(Some("Have the bot answer the same message again"));
        retry.set_sensitive(usable && !bot.busy);
        let (weak, to, seq, failed) = (
            Rc::downgrade(app),
            bot_ref.clone(),
            message.seq,
            failure.clone(),
        );
        retry.connect_clicked(move |button| {
            let Some(app) = weak.upgrade() else { return };
            button.set_sensitive(false);
            let failed = failed.clone();
            app.call(
                &to.machine,
                Command::Retry {
                    bot: to.bot.clone(),
                    problem: Some(seq),
                },
                move |_, answer| match answer {
                    Ok(ServerMessage::Retrying { .. }) | Ok(_) => failed.set_visible(false),
                    Err(why) => {
                        failed.set_text(&why);
                        failed.set_visible(true);
                    }
                },
            );
        });
        actions.append(&retry);
    }
    if problem.fix == Some(Fix::AddKey)
        && let Some(secret) = problem.secret.clone()
    {
        let add = widgets::small_pill("Add key", Pill::Normal);
        add.set_tooltip_text(Some("Store the key in the hub's vault"));
        add.set_sensitive(usable);
        let (weak, id, sentence_text) =
            (Rc::downgrade(app), machine.id.clone(), message.text.clone());
        let bot_name = bot.name.clone();
        add.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                sheets::add_key(&app, &id, &bot_name, &sentence_text, &secret);
            }
        });
        actions.append(&add);
    }
    if problem.fix == Some(Fix::ChangeEngine) {
        let change = widgets::small_pill("Change engine", Pill::Normal);
        change.set_tooltip_text(Some(if problem.voice {
            "Open the voice settings"
        } else {
            "Open the bot's settings"
        }));
        change.set_sensitive(usable);
        let (weak, to, voice) = (Rc::downgrade(app), bot_ref.clone(), problem.voice);
        change.connect_clicked(move |_| {
            let Some(app) = weak.upgrade() else { return };
            if voice {
                app.show_voice_settings(&to.machine, false)
            } else {
                sheets::bot_sheet(&app, Some(to.clone()))
            }
        });
        actions.append(&change);
    }
    let details = widgets::small_pill("Details", Pill::Plain);
    details.set_tooltip_text(Some("Show the error as the hub recorded it"));
    let (weak, to, seq) = (Rc::downgrade(app), bot_ref, message.seq);
    details.connect_clicked(move |_| {
        if let Some(app) = weak.upgrade() {
            sheets::problem_detail(&app, &to, seq);
        }
    });
    actions.append(&details);
    block.append(&actions);
    block.append(&failure);
    (block.upcast(), vec![sentence])
}
