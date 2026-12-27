//! The confirmations, a question with two answers before something ends, and
//! a device's name.

use std::rc::Rc;

use adw::prelude::*;
use mphant_desk::CircleAct;
use mphant_protocol::Command;

use super::failure;
use crate::app::App;
use crate::l10n::tr;
use crate::model;
use crate::settings::devices::Known;
use crate::widgets::{self, Pill, Sheet};

/// A question with two answers. The confirming button is the only place a
/// destructive action is red. *Cancel* has the keyboard: a second `<CR>` out of
/// habit ends nothing.
fn confirm(
    app: &Rc<App>,
    title: &str,
    message: &str,
    action: &str,
    run: impl Fn(&Rc<App>) + 'static,
) {
    let sheet = Sheet::new(title, message, 380);
    let cancel = sheet.cancel(tr("Cancel", "キャンセル"));
    let button = widgets::pill(action, Pill::Danger);
    let (weak, dialog) = (Rc::downgrade(app), sheet.dialog.clone());
    button.connect_clicked(move |_| {
        if let Some(app) = weak.upgrade() {
            run(&app);
        }
        dialog.close();
    });
    sheet.actions.append(&button);
    sheet.dialog.set_focus(Some(&cancel));
    sheet.present(&app.window);
}

fn removes(name: &str) -> String {
    tr(
        format!("Remove “{name}”?"),
        format!("「{name}」を削除しますか？"),
    )
}

/// Ends everything there is with a device.
pub fn remove(app: &Rc<App>, known: &Known) {
    let of = known.clone();
    confirm(
        app,
        &removes(&known.name),
        &known.what_ends(),
        tr("Remove", "削除"),
        move |app| app.remove_known(&of),
    );
}

pub fn remove_machine(app: &Rc<App>, machine: &str) {
    if let Some(known) = known_as(app, machine) {
        remove(app, &known);
    }
}

fn known_as(app: &App, machine: &str) -> Option<Known> {
    let known = app.known_devices(&app.state.borrow().machines);
    let mut known = known.into_iter();
    known.find(|known| known.machine.as_deref() == Some(machine))
}

/// What ends something on all of the user's devices, asked first; the rest is
/// done at once.
pub fn for_all(app: &Rc<App>, act: &CircleAct) {
    let Some(asked) = app.circle_confirm(act) else {
        return app.circle_act(act, &[], false);
    };
    let sheet = Sheet::new(&asked.title, &asked.text, 420);
    let switch = |list: &gtk::Box, icon: &str, title: &str, detail: &str| {
        let switch = gtk::Switch::new();
        switch.set_active(true);
        widgets::name(&switch, title);
        let row = widgets::settings_row(icon, title, detail, Some(switch.upcast_ref()));
        list.append(&row);
        switch
    };
    let group = || {
        let list = widgets::vbox(0);
        list.add_css_class("group");
        list
    };
    let mut keeps = Vec::new();
    if !asked.let_in.is_empty() {
        let title = widgets::text(&asked.let_in_title, &["body"]);
        sheet.content.append(&title);
        let list = group();
        for device in &asked.let_in {
            let since = device.since.map(model::day_of).unwrap_or_default();
            let keep = switch(&list, &device.icon, &device.name, &since);
            keeps.push((device.id.clone(), keep));
        }
        sheet.content.append(&list);
    }
    let machine = asked.its_machine.as_ref().map(|title| {
        let list = group();
        let machine = switch(&list, "server", title, "");
        sheet.content.append(&list);
        machine
    });
    let cancel = sheet.cancel(tr("Cancel", "キャンセル"));
    let button = widgets::pill(&asked.button, Pill::Danger);
    let (weak, dialog, act) = (Rc::downgrade(app), sheet.dialog.clone(), act.clone());
    button.connect_clicked(move |_| {
        if let Some(app) = weak.upgrade() {
            let keep = keeps.iter().filter(|(_, keep)| keep.is_active());
            let keep: Vec<String> = keep.map(|(id, _)| id.clone()).collect();
            let its_machine = machine.as_ref().is_some_and(gtk::Switch::is_active);
            app.circle_act(&act, &keep, its_machine);
        }
        dialog.close();
    });
    sheet.actions.append(&button);
    sheet.dialog.set_focus(Some(&cancel));
    sheet.present(&app.window);
}

/// The hub on this computer is to end.
pub fn stop_here(app: &Rc<App>) {
    confirm(
        app,
        tr(
            "Stop running agents on this computer?",
            "このパソコンでエージェントを動かすのをやめますか？",
        ),
        tr(
            "Your devices can no longer reach it. Its sessions go on, and show again when you turn it on.",
            "デバイスからつながらなくなります。セッションは続き、もう一度オンにすると表示されます。",
        ),
        tr("Turn off", "オフにする"),
        App::stop_here,
    );
}

/// Takes one machine away from a device.
pub fn take_away(app: &Rc<App>, known: &Known, machine: &str) {
    let Some(used) = known.uses.iter().find(|used| used.machine == machine) else {
        return;
    };
    let (name, from) = (&known.name, &used.machine_name);
    let (id, device) = (used.machine.clone(), used.name.clone());
    confirm(
        app,
        &tr(
            format!("Take {from} away from “{name}”?"),
            format!("「{name}」から{from}の許可を取り消しますか？"),
        ),
        &tr(
            format!("It does not reach {from} any more until it is added again."),
            format!("もう一度追加するまで、{from}につながらなくなります。"),
        ),
        tr("Take away", "許可を取り消す"),
        move |app| {
            let name = device.clone();
            app.change_devices(&id, Command::RevokeDevice { name }, says_failure);
        },
    );
}

fn says_failure(app: &Rc<App>, done: Result<(), String>) {
    if let Err(why) = done {
        failure(app, &why);
    }
}

/// Asks for another name; an empty one is only taken where `empty` says what
/// that means.
fn ask_name(
    app: &Rc<App>,
    now: &str,
    empty: Option<&str>,
    done: impl Fn(&Rc<App>, &str) + 'static,
) {
    let title = tr("Rename", "名前を変更");
    let sheet = Sheet::new(title, empty.unwrap_or_default(), 380);
    let entry = widgets::entry("");
    entry.set_text(now);
    sheet
        .content
        .append(&widgets::field(tr("Name", "名前"), &entry, None));
    sheet.cancel(tr("Cancel", "キャンセル"));
    let button = widgets::pill(tr("Rename", "変更"), Pill::Primary);
    let (weak, dialog) = (Rc::downgrade(app), sheet.dialog.clone());
    let (typed, before, may_empty) = (entry.clone(), now.to_owned(), empty.is_some());
    button.connect_clicked(move |_| {
        let name = typed.text().trim().to_owned();
        if let Some(app) = weak.upgrade()
            && name != before
            && (may_empty || !name.is_empty())
        {
            done(&app, &name);
        }
        dialog.close();
    });
    widgets::submits(&button, &[entry.upcast_ref()]);
    sheet.actions.append(&button);
    sheet.dialog.set_focus(Some(&entry));
    sheet.present(&app.window);
}

/// Gives a device another name, here and on each machine it uses.
pub fn rename(app: &Rc<App>, known: &Known) {
    let of = known.clone();
    ask_name(app, &known.name, None, move |app, name| {
        if let Some(machine) = &of.machine {
            app.rename(machine, name);
        }
        for used in &of.uses {
            let command = Command::RenameDevice {
                from: used.name.clone(),
                to: name.to_owned(),
            };
            app.change_devices(&used.machine, command, says_failure);
        }
    });
}

/// The same from the sidebar, also for this computer.
pub fn rename_machine(app: &Rc<App>, machine: &str) {
    if let Some(known) = known_as(app, machine) {
        return rename(app, &known);
    }
    let now = {
        let state = app.state.borrow();
        let machine = state.machine(machine);
        machine.and_then(|m| m.custom_name.clone())
    };
    let id = machine.to_owned();
    let empty = tr(
        "The name is only used in this app. Leave it empty to use the hub's name.",
        "名前はこのアプリの中だけで使います。空にするとハブの名前になります。",
    );
    ask_name(
        app,
        &now.unwrap_or_default(),
        Some(empty),
        move |app, name| {
            app.rename(&id, name);
        },
    );
}
