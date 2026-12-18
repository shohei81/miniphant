//! What a problem message asks for: a key to store, or its details.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use mphant_protocol::{Command, ServerMessage};

use crate::app::App;
use crate::model::BotRef;
use crate::widgets::{self, Pill, Sheet};

/// Takes the key a problem asks for and stores it in the hub's vault. The
/// key goes to the hub and nowhere else, and is not kept.
pub fn add_key(app: &Rc<App>, machine: &str, bot: &str, sentence: &str, secret: &str) {
    let name = app
        .state
        .borrow()
        .machine(machine)
        .map(|m| m.name())
        .unwrap_or_default();
    let sheet = Rc::new(Sheet::new("Add key", sentence, 380));
    let key = gtk::PasswordEntry::new();
    key.set_show_peek_icon(true);
    sheet.content.append(&widgets::field(
        "API key",
        &key,
        Some(&format!(
            "Goes to the vault of the hub on “{name}” as “{secret}”, not kept on this computer"
        )),
    ));
    sheet.cancel("Cancel");
    let add = widgets::pill("Add", Pill::Primary);
    add.set_sensitive(false);
    sheet.actions.append(&add);
    widgets::submits(&add, &[key.upcast_ref()]);
    let button = add.clone();
    key.connect_changed(move |key| button.set_sensitive(!key.text().trim().is_empty()));
    let (weak, held, machine, bot, secret) = (
        Rc::downgrade(app),
        sheet.clone(),
        machine.to_owned(),
        bot.to_owned(),
        secret.to_owned(),
    );
    let typed = key.clone();
    add.connect_clicked(move |button| {
        let Some(app) = weak.upgrade() else { return };
        button.set_sensitive(false);
        let command = Command::SetSecret {
            name: secret.clone(),
            secret: typed.text().trim().to_owned(),
        };
        let (sheet, button, machine_id, bot, secret) = (
            held.clone(),
            button.clone(),
            machine.clone(),
            bot.clone(),
            secret.clone(),
        );
        app.call(&machine, command, move |app, answer| match answer {
            Ok(_) => {
                if let Some(m) = app.state.borrow_mut().machine_mut(&machine_id) {
                    m.chat(&bot).key_stored(&secret);
                }
                app.pane_changed();
                sheet.dialog.close();
            }
            Err(why) => {
                sheet.fail(&why);
                button.set_sensitive(true);
            }
        });
    });
    sheet.present(&app.window);
    key.grab_focus();
}

/// The error behind a problem message, as the hub kept it.
pub fn problem_detail(app: &Rc<App>, bot: &BotRef, seq: u64) {
    let sheet = Rc::new(Sheet::new(
        "Details",
        "The error as the hub recorded it, with keys and tokens removed.",
        520,
    ));
    let body = widgets::vbox(0);
    body.append(&widgets::loading_line("Fetching"));
    sheet.content.append(&body);
    let copy = widgets::pill("Copy", Pill::Normal);
    copy.set_sensitive(false);
    sheet.actions.append(&copy);
    sheet.cancel("Close");
    let detail: Rc<RefCell<String>> = Rc::default();
    let held = detail.clone();
    copy.connect_clicked(move |button| button.clipboard().set_text(&held.borrow()));
    let (button, sheet_held) = (copy.clone(), sheet.clone());
    app.call(
        &bot.machine,
        Command::ProblemDetail {
            bot: bot.bot.clone(),
            problem: Some(seq),
        },
        move |_, answer| {
            widgets::clear(&body);
            match answer {
                Ok(ServerMessage::Text { text, .. }) if text.trim().is_empty() => {
                    body.append(&widgets::quiet_line(
                        "The machine kept no details for this.",
                    ));
                }
                Ok(ServerMessage::Text { text, .. }) => {
                    body.append(&widgets::wrapping_well(&text));
                    *detail.borrow_mut() = text;
                    button.set_sensitive(true);
                }
                Ok(_) => {}
                Err(why) => sheet_held.fail(&why),
            }
        },
    );
    sheet.present(&app.window);
}
