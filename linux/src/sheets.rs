//! The dialogs over the window: pairing, a bot's definition, its routines,
//! a key a problem asks for, a problem's details, and the confirmations.

mod bot;
mod bot_field;
mod confirm;
mod machine;
mod pairing;
mod problem;
mod routine;

use std::rc::Rc;

use adw::prelude::*;

use crate::app::App;
use crate::widgets::{self, Pill, Sheet};

pub use bot::bot_sheet;
pub use confirm::{forget_browser, new_conversation, remove_bot, remove_machine, revoke_device};
pub use machine::{check, relay, rename};
pub use pairing::{pair_phone, pairing};
pub use problem::{add_key, problem_detail};
pub use routine::new_routine;

/// A hub's refusal or failure, in its own words, for an action that has no
/// form to show it in.
pub fn failure(app: &Rc<App>, message: &str) {
    let sheet = Sheet::new("The hub did not do that", "", 380);
    sheet.content.append(&widgets::error_line(message));
    let ok = widgets::pill("OK", Pill::Primary);
    let dialog = sheet.dialog.clone();
    ok.connect_clicked(move |_| {
        dialog.close();
    });
    sheet.actions.append(&ok);
    sheet.present(&app.window);
}
