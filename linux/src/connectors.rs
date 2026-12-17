//! Connectors: the services the bots on a machine can reach. A bot's page
//! opens its machine's connectors, those in use first with what each still
//! needs; a connector's sheet adds it, takes its keys, signs in to its
//! service, checks it and removes it; the bot form chooses which a bot may
//! use. A read-only device sees the list and nothing more.

mod bot_field;
mod detail;
mod page;
mod sign_in;

use adw::prelude::*;
use mphant_protocol::Connector;

use crate::widgets::{self, Sheet};

pub use bot_field::BotField;
pub use page::{machine_sheet, open};

pub fn missing_keys(connector: &Connector) -> bool {
    connector.secrets.iter().any(|s| !s.set && !s.optional)
}

/// A sheet whose content changes while it is open: a dialog keeps the
/// height it opened with unless it follows what it holds.
pub fn growing(sheet: &Sheet, width: i32) {
    sheet.dialog.set_follows_content_size(true);
    // A sentence of the hub's, or the sheet's own message, would otherwise
    // widen it to its own length.
    sheet.failure.set_max_width_chars(width / 10);
    if let Some(body) = sheet.dialog.child() {
        body.set_width_request(width);
        let mut child = body.first_child();
        while let Some(widget) = child {
            if let Some(label) = widget.downcast_ref::<gtk::Label>() {
                label.set_max_width_chars(width / 10);
            }
            child = widget.next_sibling();
        }
    }
}

/// A group of settings rows without a label above it.
fn group(rows: &[gtk::Widget]) -> gtk::Box {
    let group = widgets::vbox(0);
    group.add_css_class("group");
    for row in rows {
        group.append(row);
    }
    group
}
