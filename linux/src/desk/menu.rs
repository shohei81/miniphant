//! The menu of the button at the end of the status line, with what the Mac's
//! menu bar has: the desk's commands by their titles, each with the key that
//! runs it from anywhere, where it has a single one.

use gtk::prelude::*;
use gtk::{gio, glib};
use mphant_desk::config::Keyboard;
use mphant_desk::{Code, CommandInfo, key};

use crate::l10n::tr;
use crate::widgets::{give_keyboard_back, name};

type Groups = &'static [&'static [&'static str]];

const VIEW: Groups = &[
    &["sidebar.toggle", "sidebar.focus", "sidebar.side"],
    &[
        "agent.chat",
        "agent.steps",
        "agent.subagents",
        "diff.show",
        "file.tree",
    ],
    &[
        "page.open",
        "page.reload",
        "page.back",
        "page.forward",
        "page.phone",
    ],
    &["hints.toggle", "text.wrap", "text.numbers", "app.theme"],
];
const GO: Groups = &[
    &["jump.back", "jump.forward", "session.alternate"],
    &[
        "session.find",
        "session.overview",
        "waiting.next",
        "waiting.previous",
    ],
    &["session.previous", "session.next"],
    &["tab.previous", "tab.next", "tab.first", "tab.last"],
];
const SESSION: Groups = &[
    &[
        "session.rename",
        "session.pin",
        "agent.model",
        "agent.compact",
        "agent.take_back",
    ],
    &["agent.stop"],
    &["terminal.toggle", "terminal.kill"],
    &[
        "session.close",
        "session.close_tree",
        "session.close_others",
    ],
];
const SPLIT: Groups = &[
    &["window.vsplit", "window.split"],
    &["window.left", "window.down", "window.up", "window.right"],
    &["window.equal", "window.zoom", "window.to_tab"],
    &[
        "window.close",
        "window.only",
        "tab.close",
        "tab.only",
        "tab.rename",
    ],
];

/// Opens it over the button.
pub fn open(from: &gtk::Button, commands: &[CommandInfo], keyboard: Keyboard) {
    let popover = gtk::PopoverMenu::from_model(Some(&model(commands, keyboard)));
    popover.set_parent(from);
    name_items(popover.upcast_ref());
    popover.set_position(gtk::PositionType::Top);
    popover.set_halign(gtk::Align::End);
    popover.set_has_arrow(false);
    popover.connect_closed(|popover| {
        give_keyboard_back(popover);
        // What was chosen is still to be done.
        let popover = popover.clone();
        glib::idle_add_local_once(move || popover.unparent());
    });
    popover.popup();
}

/// GTK leaves its items without a name for a screen reader.
fn name_items(under: &gtk::Widget) {
    let mut children = std::iter::successors(under.first_child(), gtk::Widget::next_sibling);
    if under.accessible_role() == gtk::AccessibleRole::MenuItem {
        if let Some(title) = children.find_map(|child| child.downcast::<gtk::Label>().ok()) {
            name(under, &title.text());
        }
    } else {
        children.for_each(|child| name_items(&child));
    }
}

fn model(commands: &[CommandInfo], keyboard: Keyboard) -> gio::Menu {
    let section = |names: &[&str]| {
        let section = gio::Menu::new();
        for name in names {
            if let Some(command) = commands.iter().find(|command| command.name == *name) {
                section.append_item(&item(command));
            }
        }
        section
    };
    let menu = gio::Menu::new();
    menu.append_section(None, &section(&["help.commands"]));
    menu.append_section(
        None,
        &section(&[
            "agent.new",
            "terminal.new",
            "tab.new",
            "session.resume",
            "session.reopen",
        ]),
    );
    menu.append_section(None, &section(&["read.search", "file.find", "file.grep"]));
    let below = gio::Menu::new();
    for (title, groups) in [
        (tr("View", "表示"), VIEW),
        (tr("Go", "移動"), GO),
        (tr("Session", "セッション"), SESSION),
        (tr("Split", "分割"), SPLIT),
    ] {
        let one = gio::Menu::new();
        for group in groups {
            one.append_section(None, &section(group));
        }
        below.append_submenu(Some(title), &one);
    }
    menu.append_section(None, &below);
    menu.append_section(
        None,
        &section(&["machine.add", "device.add", "machine.doctor"]),
    );
    menu.append_section(
        None,
        &section(&["app.settings", "app.keyboard", "help.keys", "app.welcome"]),
    );
    if keyboard == Keyboard::Vim {
        menu.append_section(None, &section(&["help.here", "line.open"]));
    }
    menu.append_section(None, &section(&["app.quit"]));
    menu
}

fn item(command: &CommandInfo) -> gio::MenuItem {
    let item = gio::MenuItem::new(Some(&command.title), None);
    item.set_action_and_target_value(Some("win.run"), Some(&command.name.to_variant()));
    if let Some(keys) = command.keys.iter().find_map(|keys| accelerator(keys)) {
        item.set_attribute_value("accel", Some(&keys.to_variant()));
    }
    item
}

/// A key as GTK writes it; none for several in a row.
fn accelerator(keys: &str) -> Option<String> {
    let keys = key::parse(keys)?;
    let [key] = keys[..] else { return None };
    let (name, is_capital) = match key.code {
        Code::Char(',') => ("comma".into(), false),
        Code::Char(c) if c.is_ascii_alphanumeric() => {
            (c.to_ascii_lowercase().to_string(), c.is_ascii_uppercase())
        }
        Code::Enter => ("Return".into(), false),
        Code::Esc => ("Escape".into(), false),
        Code::Tab => ("Tab".into(), false),
        Code::Left => ("Left".into(), false),
        Code::Right => ("Right".into(), false),
        Code::Up => ("Up".into(), false),
        Code::Down => ("Down".into(), false),
        Code::PageUp => ("Page_Up".into(), false),
        Code::PageDown => ("Page_Down".into(), false),
        Code::F(number) => (format!("F{number}"), false),
        _ => return None,
    };
    let held = [
        (key.ctrl, "<Control>"),
        (key.shift || is_capital, "<Shift>"),
        (key.alt, "<Alt>"),
        (key.cmd, "<Super>"),
    ];
    let held = held.iter().filter(|(is, _)| *is).map(|(_, name)| *name);
    Some(held.collect::<String>() + &name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_single_key_is_drawn_as_gtk_draws_it() {
        for (keys, drawn) in [
            ("<C-S-n>", Some("<Control><Shift>n")),
            ("<C-S-CR>", Some("<Control><Shift>Return")),
            ("<C-M-Left>", Some("<Control><Alt>Left")),
            ("<C-,>", Some("<Control>comma")),
            ("<F1>", Some("F1")),
            ("<Space>an", None),
        ] {
            assert_eq!(accelerator(keys).as_deref(), drawn, "{keys}");
        }
    }

    #[test]
    fn every_command_of_the_menu_is_one_of_the_desks() {
        let desk = mphant_desk::Desk::new(None);
        let commands = desk.commands();
        let own = [
            "help.commands",
            "agent.new",
            "terminal.new",
            "tab.new",
            "session.resume",
            "session.reopen",
            "read.search",
            "file.find",
            "file.grep",
            "machine.add",
            "device.add",
            "machine.doctor",
            "app.settings",
            "app.keyboard",
            "help.keys",
            "app.welcome",
            "help.here",
            "line.open",
            "app.quit",
        ];
        let all = [VIEW, GO, SESSION, SPLIT]
            .into_iter()
            .flatten()
            .copied()
            .flatten();
        for name in all.chain(&own) {
            assert!(
                commands.iter().any(|command| command.name == *name),
                "{name}"
            );
        }
    }
}
