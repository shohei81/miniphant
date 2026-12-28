//! What an agent asks, in the composer's place: whether it may do something,
//! or a question of its own, and the answers with their numbers.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::pango;
use gtk::prelude::*;
use mphant_desk::{CardChoice, ChoiceKind, QuestionKind};

use super::asked::{Asked, Beside, Else};
use super::icon::{self, Icon};
use super::{Callback, label, set_class, set_or_hide};
use crate::l10n::tr;
use crate::widgets::{self, Pill};

pub struct QuestionCard {
    pub root: Asked,
    icon: Icon,
    title: gtk::Label,
    /// The offer to show all of it, on the agent's own screen.
    whole: gtk::Box,
    on_whole: Rc<Callback<dyn Fn()>>,
    text: gtk::Label,
    code: gtk::Label,
    choices: gtk::Box,
    quiet: gtk::Button,
    dialog: gtk::Label,
    mark: Icon,
    agent: gtk::Label,
    shown: RefCell<Option<mphant_desk::QuestionCard>>,
    on_pick: Callback<dyn Fn(u32)>,
}

impl QuestionCard {
    pub fn new() -> Rc<Self> {
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        top.add_css_class("desk-question-top");
        let icon = Icon::new("message-circle-question", icon::LARGE);
        icon.set_valign(gtk::Align::Start);
        top.append(&icon);
        let title = wrapped(&["desk-question-title"]);
        title.set_selectable(false);
        title.set_valign(gtk::Align::Start);
        let who = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        who.add_css_class("desk-quiet");
        let mark = Icon::new("agent-shell", 14);
        who.append(&mark);
        let agent = label(&[], pango::EllipsizeMode::None);
        who.append(&agent);
        who.set_valign(gtk::Align::Start);
        let named = Beside::new(&title, &who, Else::Gone);
        named.set_hexpand(true);
        top.append(&named);
        let whole = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        whole.add_css_class("desk-question-whole");
        let asks = wrapped(&["desk-row-text"]);
        asks.set_selectable(false);
        asks.set_text(tr("Show all of it?", "全体を表示しますか？"));
        asks.set_valign(gtk::Align::Center);
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let does = tr("Show all", "全体を表示");
        content.append(&widgets::label(does, &[]));
        content.append(&super::keys("⇥"));
        let shows = widgets::small_pill("", Pill::Normal);
        shows.set_child(Some(&content));
        shows.set_focusable(false);
        widgets::name(&shows, does);
        let on_whole: Rc<Callback<dyn Fn()>> = Rc::default();
        let show = on_whole.clone();
        let show = move |_: &gtk::Button| {
            // The card goes with it: not while its button is still at work.
            let show = show.clone();
            gtk::glib::idle_add_local_once(move || {
                if let Some(show) = &*show.borrow() {
                    show();
                }
            });
        };
        shows.connect_clicked(show.clone());
        let offer = Beside::new(&asks, &shows, Else::Under);
        offer.set_hexpand(true);
        whole.append(&offer);
        // It never scrolls away.
        let heading = gtk::Box::new(gtk::Orientation::Vertical, 10);
        heading.append(&top);
        heading.append(&whole);
        let about = gtk::Box::new(gtk::Orientation::Vertical, 10);
        let text = wrapped(&["desk-question-words"]);
        about.append(&text);
        let code = wrapped(&["desk-question-code"]);
        about.append(&code);
        let choices = gtk::Box::new(gtk::Orientation::Vertical, 0);
        choices.set_accessible_role(gtk::AccessibleRole::ListBox);
        let foot = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        foot.append(&super::keys("⇥"));
        let dialog = wrapped(&[]);
        dialog.set_selectable(false);
        foot.append(&dialog);
        let quiet = gtk::Button::builder()
            .child(&foot)
            .focusable(false)
            .halign(gtk::Align::End)
            .css_classes(["desk-quiet"])
            .build();
        quiet.connect_clicked(show);
        let root = Asked::new(&about, &choices, [14, 14, 12]);
        root.add_css_class("desk-panel");
        root.add_css_class("desk-question");
        root.set_accessible_role(gtk::AccessibleRole::Alert);
        root.set_ends(Some(heading.upcast_ref()), Some(quiet.upcast_ref()));
        Rc::new(Self {
            root,
            icon,
            title,
            whole,
            on_whole,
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

    /// All of it is to be shown.
    pub fn on_whole(&self, action: impl Fn() + 'static) {
        *self.on_whole.borrow_mut() = Some(Box::new(action));
    }

    /// Nothing is asked any more. The same may be asked again, and is another
    /// question then.
    pub fn leave(&self) {
        self.shown.take();
    }

    pub fn show(self: &Rc<Self>, card: &mphant_desk::QuestionCard) {
        let old = self.shown.replace(Some(card.clone()));
        if old.as_ref() == Some(card) {
            return;
        }
        self.mark.set(&card.agent_icon);
        self.agent.set_text(&card.agent);
        let dialog = tr(
            format!("{}’s own screen", card.agent),
            format!("{}の画面", card.agent),
        );
        self.dialog.set_text(&dialog);
        widgets::name(&self.quiet, &dialog);
        self.icon.set(&card.icon);
        let approves = card.kind == QuestionKind::Approval;
        set_class(&self.icon, "attention", approves);
        let title = card.title.as_deref().unwrap_or(if approves {
            tr("May the agent do this?", "実行してよいですか？")
        } else {
            tr("The agent asks", "エージェントからの質問")
        });
        self.title.set_text(title);
        self.whole.set_visible(card.cut);
        set_class(&self.whole, "chosen", card.whole);
        let (text, code) = (card.text.trim(), card.code.as_deref().unwrap_or(""));
        set_or_hide(&self.text, text);
        set_or_hide(&self.code, code.trim_end());
        let about = [text, code.trim_end()].into_iter();
        let about: Vec<&str> = about.filter(|part| !part.is_empty()).collect();
        self.root.set_says(!about.is_empty());
        let about = about.join("\n");
        self.root.update_property(&[
            gtk::accessible::Property::Label(title),
            gtk::accessible::Property::Description(&about),
        ]);
        self.root.set_keys(&card.scroll_keys);
        self.root.set_ask(&card.ask);
        if old.as_ref().is_none_or(|old| {
            (&old.title, &old.text, &old.code) != (&card.title, &card.text, &card.code)
        }) {
            self.root.begin();
            let answers = (1..).zip(&card.choices);
            let answers = answers.map(|(number, choice)| said(number, choice));
            let head = [title.to_owned(), about].into_iter();
            let all = head.chain(answers).filter(|part| !part.is_empty());
            widgets::announce(&self.root, &all.collect::<Vec<_>>().join("\n"));
        } else if (old.as_ref())
            .is_some_and(|old| (old.whole, old.chosen) != (card.whole, card.chosen))
        {
            let chosen = card.choices.get(card.chosen as usize);
            let words = match chosen.filter(|_| !card.whole) {
                Some(choice) => Some(said(card.chosen + 1, choice)),
                None => (card.whole).then(|| tr("Show all", "全体を表示").to_owned()),
            };
            if let Some(words) = words {
                widgets::announce(&self.root, &words);
            }
        }
        // The field for the user's own words has its own row at the bottom, and
        // the offer to show all of it leads to the same place.
        self.quiet.set_visible(!card.writing && !card.cut);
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
            let chosen = !card.whole && index == card.chosen;
            set_class(&row, "chosen", chosen);
            if chosen {
                self.root.keep(&row);
            }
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
        let says = said(index as u32 + 1, choice);
        row.update_property(&[gtk::accessible::Property::Label(&says)]);
        // Only nine have a key of their own.
        let key = super::keys(&(index + 1).to_string());
        key.set_valign(gtk::Align::Start);
        key.set_opacity(if index < 9 { 1.0 } else { 0.0 });
        row.append(&key);
        let lines = gtk::Box::new(gtk::Orientation::Vertical, 0);
        lines.set_hexpand(true);
        let text = wrapped(&["desk-row-text"]);
        text.set_selectable(false);
        let (words, recommended) = recommended(&choice.label);
        text.set_text(words);
        if recommended {
            let tag = label(&["desk-tag"], pango::EllipsizeMode::None);
            tag.set_text(tr("Recommended", "おすすめ"));
            tag.set_valign(gtk::Align::Center);
            lines.append(&Beside::new(&text, &tag, Else::Below));
        } else {
            lines.append(&text);
        }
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

/// An answer as it is read out: `1: Yes, and do not ask again`.
fn said(number: u32, choice: &CardChoice) -> String {
    let detail = choice.detail.as_deref().unwrap_or("");
    let detail = if detail.is_empty() {
        String::new()
    } else {
        format!(", {detail}")
    };
    format!("{number}: {}{detail}", choice.label)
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
    widgets::wrap(&text);
    text.set_selectable(true);
    text.set_focusable(false);
    text
}
