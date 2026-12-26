//! What an agent asks, in the composer's place: whether it may do something,
//! or a question of its own, and the answers with their numbers.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::pango;
use gtk::prelude::*;
use mphant_desk::{CardChoice, ChoiceKind, QuestionKind};

use super::icon::{self, Icon};
use super::{Callback, label, set_class, set_or_hide};
use crate::l10n::tr;

pub struct QuestionCard {
    pub root: gtk::Box,
    icon: Icon,
    title: gtk::Label,
    text: gtk::Label,
    code: gtk::Label,
    choices: gtk::Box,
    quiet: gtk::Box,
    dialog: gtk::Label,
    mark: Icon,
    agent: gtk::Label,
    shown: RefCell<Option<mphant_desk::QuestionCard>>,
    on_pick: Callback<dyn Fn(u32)>,
}

impl QuestionCard {
    pub fn new() -> Rc<Self> {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("desk-panel");
        root.add_css_class("desk-question");
        root.set_accessible_role(gtk::AccessibleRole::Group);
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        top.add_css_class("desk-question-top");
        let icon = Icon::new("message-circle-question", icon::LARGE);
        top.append(&icon);
        let title = label(&["desk-question-title"], pango::EllipsizeMode::End);
        title.set_hexpand(true);
        top.append(&title);
        let who = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        who.add_css_class("desk-quiet");
        let mark = Icon::new("agent-shell", 14);
        who.append(&mark);
        let agent = label(&[], pango::EllipsizeMode::None);
        who.append(&agent);
        top.append(&who);
        root.append(&top);
        let text = wrapped(&["desk-question-words"]);
        root.append(&text);
        let code = wrapped(&["desk-question-code"]);
        root.append(&code);
        let choices = gtk::Box::new(gtk::Orientation::Vertical, 0);
        choices.add_css_class("desk-question-choices");
        choices.set_accessible_role(gtk::AccessibleRole::ListBox);
        root.append(&choices);
        let quiet = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        quiet.add_css_class("desk-quiet");
        quiet.add_css_class("foot");
        quiet.set_halign(gtk::Align::End);
        quiet.append(&super::keys("⇥"));
        let dialog = label(&[], pango::EllipsizeMode::None);
        quiet.append(&dialog);
        root.append(&quiet);
        Rc::new(Self {
            root,
            icon,
            title,
            text,
            code,
            choices,
            quiet,
            dialog,
            mark,
            agent,
            shown: RefCell::default(),
            on_pick: RefCell::default(),
        })
    }

    /// An answer was clicked: its index.
    pub fn on_pick(&self, action: impl Fn(u32) + 'static) {
        *self.on_pick.borrow_mut() = Some(Box::new(action));
    }

    pub fn show(self: &Rc<Self>, card: &mphant_desk::QuestionCard) {
        let old = self.shown.replace(Some(card.clone()));
        if old.as_ref() == Some(card) {
            return;
        }
        self.mark.set(&card.agent_icon);
        self.agent.set_text(&card.agent);
        self.dialog.set_text(&tr(
            format!("{}’s own screen", card.agent),
            format!("{}の画面", card.agent),
        ));
        self.icon.set(&card.icon);
        let approves = card.kind == QuestionKind::Approval;
        set_class(&self.icon, "attention", approves);
        let title = card.title.as_deref().unwrap_or(if approves {
            tr("May the agent do this?", "実行してよいですか？")
        } else {
            tr("The agent asks", "エージェントからの質問")
        });
        self.title.set_text(title);
        self.root
            .update_property(&[gtk::accessible::Property::Label(title)]);
        set_or_hide(&self.text, card.text.trim());
        set_or_hide(&self.code, card.code.as_deref().unwrap_or("").trim_end());
        // The field for the user's own words has its own row at the bottom.
        self.quiet.set_visible(!card.writing);
        if old.as_ref().is_none_or(|old| old.choices != card.choices) {
            while let Some(child) = self.choices.first_child() {
                self.choices.remove(&child);
            }
            for (index, choice) in card.choices.iter().enumerate() {
                self.choices.append(&self.row(index, choice));
            }
        }
        let mut next = self.choices.first_child();
        let mut index = 0;
        while let Some(row) = next {
            let chosen = index == card.chosen;
            set_class(&row, "chosen", chosen);
            row.update_state(&[gtk::accessible::State::Selected(Some(chosen))]);
            next = row.next_sibling();
            index += 1;
        }
    }

    fn row(self: &Rc<Self>, index: usize, choice: &CardChoice) -> gtk::Box {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        row.add_css_class("desk-row");
        row.set_accessible_role(gtk::AccessibleRole::Option);
        let detail = choice.detail.as_deref().unwrap_or("");
        let says = [choice.label.as_str(), detail]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(", ");
        row.update_property(&[gtk::accessible::Property::Label(&says)]);
        // Only nine have a key of their own.
        let key = super::keys(&(index + 1).to_string());
        key.set_valign(gtk::Align::Start);
        key.set_opacity(if index < 9 { 1.0 } else { 0.0 });
        row.append(&key);
        let lines = gtk::Box::new(gtk::Orientation::Vertical, 0);
        lines.set_hexpand(true);
        let first = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let text = wrapped(&["desk-row-text"]);
        text.set_selectable(false);
        let (words, recommended) = recommended(&choice.label);
        text.set_text(words);
        first.append(&text);
        if recommended {
            let tag = label(&["desk-tag"], pango::EllipsizeMode::None);
            tag.set_text(tr("Recommended", "おすすめ"));
            tag.set_valign(gtk::Align::Center);
            first.append(&tag);
        }
        lines.append(&first);
        if !detail.is_empty() {
            let text = wrapped(&["desk-row-detail"]);
            text.set_selectable(false);
            text.set_text(detail);
            lines.append(&text);
        }
        row.append(&lines);
        set_class(&row, "danger", choice.kind == ChoiceKind::Deny);
        set_class(&row, "writes", choice.writes);
        let click = gtk::GestureClick::new();
        let weak = Rc::downgrade(self);
        click.connect_released(move |_, _, _, _| {
            if let Some(card) = weak.upgrade()
                && let Some(pick) = &*card.on_pick.borrow()
            {
                pick(index as u32);
            }
        });
        row.add_controller(click);
        row
    }
}

/// An answer without the remark some agents put behind the one they would
/// give, and whether it was there.
fn recommended(label: &str) -> (&str, bool) {
    const REMARK: &str = "(recommended)";
    let split = label.len().checked_sub(REMARK.len());
    match split.and_then(|at| label.split_at_checked(at)) {
        Some((words, remark)) if remark.eq_ignore_ascii_case(REMARK) => (words.trim_end(), true),
        _ => (label, false),
    }
}

/// Text that can be selected and goes over several lines.
fn wrapped(classes: &[&str]) -> gtk::Label {
    let text = label(classes, pango::EllipsizeMode::None);
    text.set_wrap(true);
    text.set_wrap_mode(pango::WrapMode::WordChar);
    text.set_selectable(true);
    text.set_focusable(false);
    text
}
