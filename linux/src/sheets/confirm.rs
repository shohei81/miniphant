//! The confirmations: a question with two answers before something is
//! removed, forgotten or started over.

use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use mphant_protocol::Command;

use super::failure;
use crate::app::App;
use crate::localhub;
use crate::model::BotRef;
use crate::widgets::{self, Pill, Sheet};

/// A question with two answers. `destructive` makes the confirming button
/// the danger one; that is the only place a destructive action is red.
fn confirm(
    app: &Rc<App>,
    title: &str,
    message: &str,
    action: &str,
    destructive: bool,
    run: impl Fn(&Rc<App>) + 'static,
) {
    let sheet = Sheet::new(title, message, 380);
    sheet.cancel("Cancel");
    let button = widgets::pill(
        action,
        if destructive {
            Pill::Danger
        } else {
            Pill::Primary
        },
    );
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
        &format!("Remove “{name}”?"),
        "This computer forgets the machine and its pairing link. The machine's bots and sessions stay where they are.",
        "Remove",
        true,
        move |app| app.remove_machine(&id),
    );
}

pub fn new_conversation(app: &Rc<App>, bot: BotRef) {
    let title = app
        .state
        .borrow()
        .machine(&bot.machine)
        .and_then(|m| m.bot(&bot.bot))
        .map(|b| b.title.clone())
        .unwrap_or_default();
    confirm(
        app,
        &format!("Start over with “{title}”?"),
        "The conversation so far is kept in the bot's directory and no longer shown. What the bot remembers stays.",
        "Start over",
        false,
        move |app| app.new_chat(&bot),
    );
}

pub fn remove_bot(app: &Rc<App>, bot: BotRef) {
    let title = app
        .state
        .borrow()
        .machine(&bot.machine)
        .and_then(|m| m.bot(&bot.bot))
        .map(|b| b.title.clone())
        .unwrap_or_default();
    confirm(
        app,
        &format!("Remove “{title}”?"),
        "Its instructions, memory, routines and conversation are deleted from the hub.",
        "Remove",
        true,
        move |app| app.remove_bot(&bot),
    );
}

pub fn forget_browser(app: &Rc<App>, bot: BotRef) {
    let title = app
        .state
        .borrow()
        .machine(&bot.machine)
        .and_then(|m| m.bot(&bot.bot))
        .map(|b| b.title.clone())
        .unwrap_or_default();
    confirm(
        app,
        &format!("Forget the browser of “{title}”?"),
        "It closes, and its profile is deleted: every site it is signed in to forgets it.",
        "Forget",
        true,
        move |app| {
            let command = Command::ForgetBrowser {
                bot: bot.bot.clone(),
            };
            app.report(&bot.machine, command);
        },
    );
}

pub fn revoke_device(app: &Rc<App>, name: &str) {
    let device = name.to_owned();
    confirm(
        app,
        &format!("Revoke “{name}”?"),
        "The device can no longer reach the hub on this computer until it is paired again.",
        "Revoke",
        true,
        move |app| {
            let task = app.rt.spawn_blocking({
                let device = device.clone();
                move || localhub::revoke(&device)
            });
            let weak = Rc::downgrade(app);
            glib::spawn_future_local(async move {
                let revoked = task.await.unwrap_or_else(|e| Err(e.to_string()));
                if let Some(app) = weak.upgrade() {
                    if let Err(why) = revoked {
                        failure(&app, &why);
                    }
                    app.changed();
                }
            });
        },
    );
}
