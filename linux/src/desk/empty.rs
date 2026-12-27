//! A window without a view yet: which keys start something, that a session
//! is on its way, or why it did not start.

use std::cell::RefCell;
use std::rc::Rc;

use gtk::pango;
use gtk::prelude::*;
use mphant_desk::{CommandInfo, Window};

use super::icon::Icon;
use super::{Callback, label};
use crate::l10n::tr;

/// What there is to do in an empty window, the likeliest first.
const COMMANDS: [&str; 7] = [
    "agent.new",
    "session.resume",
    "terminal.new",
    "session.find",
    "waiting.next",
    "help.commands",
    "help.keys",
];

pub struct EmptyWindow {
    pub root: gtk::Widget,
    mark: Icon,
    starting: gtk::Box,
    problem: gtk::Label,
    /// The same with keys in it, a sentence on each line.
    told: gtk::Box,
    tells: RefCell<String>,
    commands: gtk::Grid,
    shown: RefCell<Vec<CommandInfo>>,
    on_run: Callback<dyn Fn(&str)>,
}

/// A text by its sentences. A name may have a dot in it.
fn sentences(text: &str) -> Vec<&str> {
    let mut sentences = Vec::new();
    let mut rest = text;
    while let Some(end) = [". ", "。"]
        .iter()
        .filter_map(|end| Some(rest.find(end)? + end.len()))
        .min()
        .filter(|end| *end < rest.len())
    {
        let (sentence, after) = rest.split_at(end);
        sentences.push(sentence);
        rest = after;
    }
    sentences.push(rest);
    sentences
}

impl EmptyWindow {
    pub fn new() -> Rc<Self> {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 16);
        root.add_css_class("desk-empty");
        root.set_halign(gtk::Align::Center);
        root.set_valign(gtk::Align::Center);
        let mark = Icon::new("miniphant", 72);
        mark.add_css_class("desk-empty-mark");
        root.append(&mark);
        let starting = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        starting.set_halign(gtk::Align::Center);
        starting.append(&Icon::spinner());
        let says = label(&["desk-empty-starting"], pango::EllipsizeMode::End);
        says.set_text(tr("Starting the session", "セッションを起動しています"));
        starting.append(&says);
        root.append(&starting);
        let problem = label(&["desk-empty-problem", "error"], pango::EllipsizeMode::None);
        problem.set_wrap(true);
        problem.set_wrap_mode(pango::WrapMode::WordChar);
        problem.set_max_width_chars(56);
        problem.set_justify(gtk::Justification::Center);
        problem.set_xalign(0.5);
        problem.set_selectable(true);
        problem.set_focusable(false);
        root.append(&problem);
        let told = gtk::Box::new(gtk::Orientation::Vertical, 4);
        told.add_css_class("desk-empty-told");
        told.set_visible(false);
        root.append(&told);
        let commands = gtk::Grid::new();
        commands.set_halign(gtk::Align::Center);
        commands.set_column_spacing(4);
        commands.set_row_spacing(4);
        root.append(&commands);
        Rc::new(Self {
            root: root.upcast(),
            mark,
            starting,
            problem,
            told,
            tells: RefCell::default(),
            commands,
            shown: RefCell::default(),
            on_run: RefCell::default(),
        })
    }

    /// A command was clicked: its name.
    pub fn on_run(&self, action: impl Fn(&str) + 'static) {
        *self.on_run.borrow_mut() = Some(Box::new(action));
    }

    fn show_problem(&self, text: &str, keys: &[(u32, u32)]) {
        let has_keys = !keys.is_empty();
        super::set_or_hide(&self.problem, if has_keys { "" } else { text });
        self.told.set_visible(has_keys);
        if !has_keys || *self.tells.borrow() == text {
            return;
        }
        crate::widgets::clear(&self.told);
        let mut first = 0;
        for sentence in sentences(text) {
            let end = first + sentence.chars().count() as u32;
            let within = keys.iter().filter(|key| first <= key.0 && key.1 <= end);
            let within: Vec<_> = within.map(|key| (key.0 - first, key.1 - first)).collect();
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            line.set_halign(gtk::Align::Center);
            super::sentence(&line, sentence, &within);
            self.told.append(&line);
            first = end;
        }
        self.tells.replace(text.to_owned());
    }

    /// `commands` is all of `Desk::commands`. Nothing but a problem is said
    /// under the open picker (`picking`).
    pub fn show(self: &Rc<Self>, window: &Window, commands: &[CommandInfo], picking: bool) {
        self.starting.set_visible(window.starting);
        let offers = !window.starting && !picking;
        self.mark.set_visible(offers);
        self.commands.set_visible(offers);
        let problem = window.problem.as_deref().unwrap_or("");
        self.show_problem(problem, &window.problem_keys);
        let offered: Vec<CommandInfo> = COMMANDS
            .iter()
            .filter_map(|name| commands.iter().find(|command| command.name == *name))
            .cloned()
            .collect();
        if *self.shown.borrow() == offered {
            return;
        }
        while let Some(child) = self.commands.first_child() {
            self.commands.remove(&child);
        }
        for (row, command) in (0..).zip(&offered) {
            if let Some(keys) = command.shown.first() {
                self.commands.attach(&super::keys(keys), 0, row, 1, 1);
            }
            self.commands.attach(&self.button(command), 1, row, 1, 1);
        }
        self.shown.replace(offered);
    }

    fn button(self: &Rc<Self>, command: &CommandInfo) -> gtk::Button {
        let title = label(&[], pango::EllipsizeMode::End);
        title.set_text(&command.title);
        let button = gtk::Button::new();
        button.set_child(Some(&title));
        button.add_css_class("desk-empty-command");
        // The keyboard has the keys themselves.
        button.set_focusable(false);
        let weak = Rc::downgrade(self);
        let name = command.name.clone();
        button.connect_clicked(move |_| {
            if let Some(empty) = weak.upgrade()
                && let Some(run) = &*empty.on_run.borrow()
            {
                run(&name);
            }
        });
        button
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_sentence_has_a_line() {
        assert_eq!(
            sentences("site.org has ended. ␣bu opens it again"),
            ["site.org has ended. ", "␣bu opens it again"]
        );
        assert_eq!(
            sentences("終了しました。␣bu で開き直せます。"),
            ["終了しました。", "␣bu で開き直せます。"]
        );
    }
}
