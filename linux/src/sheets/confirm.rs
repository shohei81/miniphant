//! The confirmations, a question with two answers before something is
//! removed, and what is done with a device.

use std::rc::Rc;

use adw::prelude::*;
use mphant_protocol::Command;

use super::failure;
use crate::app::App;
use crate::l10n::tr;
use crate::model::Machine;
use crate::widgets::{self, Pill, Sheet};

/// A question with two answers. The confirming button is the only place a
/// destructive action is red.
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
    sheet.present(&app.window);
}

pub fn remove_machine(app: &Rc<App>, machine: &str) {
    let name = app
        .state
        .borrow()
        .machine(machine)
        .map(|m| m.name())
        .unwrap_or_default();
    let id = machine.to_owned();
    confirm(
        app,
        &tr(
            format!("Remove “{name}”?"),
            format!("「{name}」を削除しますか？"),
        ),
        tr(
            "Its sessions go on. Only this computer forgets it.",
            "セッションは続きます。このパソコンの登録だけが消えます。",
        ),
        tr("Remove", "削除"),
        move |app| app.remove_machine(&id),
    );
}

/// The machines whose hubs know a device of that name, and may be told.
fn machines_with(app: &App, device: &str) -> Vec<(String, String)> {
    let state = app.state.borrow();
    let has = |m: &&Machine| {
        let mut devices = m.devices.iter().flatten();
        m.connected() && devices.any(|d| d.name == device && !d.this)
    };
    let machines = state.machines.iter().filter(has);
    machines.map(|m| (m.id.clone(), m.name())).collect()
}

/// Takes a device off one machine, or off each that knows it.
pub fn remove_device(app: &Rc<App>, name: &str, machine: Option<&str>) {
    let mut machines = machines_with(app, name);
    machines.retain(|(id, _)| machine.is_none_or(|one| one == id));
    let names: Vec<&str> = machines.iter().map(|(_, name)| name.as_str()).collect();
    let names = names.join(", ");
    let device = name.to_owned();
    confirm(
        app,
        &tr(
            format!("Remove “{name}”?"),
            format!("「{name}」を削除しますか？"),
        ),
        &tr(
            format!("It does not reach {names} any more until it is added again."),
            format!("もう一度追加するまで、{names}につながらなくなります。"),
        ),
        tr("Remove", "削除"),
        move |app| {
            for (machine, _) in &machines {
                let name = device.clone();
                app.change_devices(machine, Command::RevokeDevice { name }, says_failure);
            }
        },
    );
}

fn says_failure(app: &Rc<App>, done: Result<(), String>) {
    if let Err(why) = done {
        failure(app, &why);
    }
}

/// Gives a device another name, on each machine that knows it.
pub fn rename_device(app: &Rc<App>, name: &str) {
    let machines = machines_with(app, name);
    let sheet = Sheet::new(tr("Rename device", "デバイスの名前を変更"), "", 380);
    let entry = widgets::entry("");
    entry.set_text(name);
    sheet
        .content
        .append(&widgets::field(tr("Name", "名前"), &entry, None));
    sheet.cancel(tr("Cancel", "キャンセル"));
    let button = widgets::pill(tr("Rename", "変更"), Pill::Primary);
    let (weak, dialog, from) = (Rc::downgrade(app), sheet.dialog.clone(), name.to_owned());
    let typed = entry.clone();
    button.connect_clicked(move |_| {
        let to = typed.text().trim().to_owned();
        if let Some(app) = weak.upgrade()
            && !to.is_empty()
            && to != from
        {
            for (machine, _) in &machines {
                let (from, to) = (from.clone(), to.clone());
                app.change_devices(machine, Command::RenameDevice { from, to }, says_failure);
            }
        }
        dialog.close();
    });
    widgets::submits(&button, &[entry.upcast_ref()]);
    sheet.actions.append(&button);
    sheet.present(&app.window);
}
