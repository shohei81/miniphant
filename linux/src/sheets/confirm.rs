//! The confirmations, a question with two answers before something ends, and
//! a device's name.

use std::rc::Rc;

use adw::prelude::*;
use mphant_protocol::Command;

use super::failure;
use crate::app::App;
use crate::l10n::tr;
use crate::settings::devices::{self, Known};
use crate::widgets::{self, Pill, Sheet};

/// A question with two answers. The confirming button is the only place a
/// destructive action is red, and has the keyboard.
fn confirm(
    app: &Rc<App>,
    title: &str,
    message: &str,
    action: &str,
    run: impl Fn(&Rc<App>) + 'static,
) {
    let sheet = Sheet::new(title, message, 380);
    sheet.cancel(tr("Cancel", "キャンセル"));
    let button = widgets::pill(action, Pill::Danger);
    let (weak, dialog) = (Rc::downgrade(app), sheet.dialog.clone());
    button.connect_clicked(move |_| {
        if let Some(app) = weak.upgrade() {
            run(&app);
        }
        dialog.close();
    });
    sheet.actions.append(&button);
    sheet.dialog.set_focus(Some(&button));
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
    let known = devices::known(&app.state.borrow().machines);
    let mut known = known.into_iter();
    known.find(|known| known.machine.as_deref() == Some(machine))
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
