//! The dialogs over the window: a device's name, a check of a machine, and
//! the confirmations.

mod confirm;
mod machine;

use std::rc::Rc;

use adw::prelude::*;

use crate::app::App;
use crate::l10n::tr;
use crate::widgets::{self, Pill, Sheet};

pub use confirm::{for_all, remove, remove_machine, rename, rename_machine, stop_here, take_away};
pub use machine::check;

/// A hub's refusal or failure, in its own words, for an action that has no
/// form to show it in.
pub fn failure(app: &Rc<App>, message: &str) {
    let sheet = Sheet::new(
        tr("The hub did not do that", "ハブが実行できませんでした"),
        "",
        380,
    );
    sheet.content.append(&widgets::error_line(message));
    let ok = widgets::pill("OK", Pill::Primary);
    let dialog = sheet.dialog.clone();
    ok.connect_clicked(move |_| {
        dialog.close();
    });
    sheet.actions.append(&ok);
    sheet.present(&app.window);
}
