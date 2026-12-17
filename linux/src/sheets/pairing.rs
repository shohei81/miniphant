//! Pairing: a machine from the link `mphd pair` prints, and a phone from a
//! code this computer shows.

use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use mphant_protocol::PairingLink;

use crate::app::App;
use crate::widgets::{self, Pill, Sheet};
use crate::{connectors, localhub};

/// Pairs a new machine with a link from `mphd pair`, or gives `repair` a
/// new one.
pub fn pairing(app: &Rc<App>, repair: Option<String>, link: Option<String>) {
    let name_of = repair
        .as_ref()
        .and_then(|id| app.state.borrow().machine(id).map(|m| m.name()));
    let (title, message) = match &name_of {
        Some(name) => (
            format!("Pair “{name}” again"),
            "Run “mphd pair <name>” on that machine and paste the link it prints.".to_owned(),
        ),
        None => (
            "Add machine".to_owned(),
            "Run “mphd pair <name>” on the machine (with --read-only for a computer that only watches) and paste the link it prints. The machine knows this computer by that name, with that access, and revokes it in its Settings › Devices. The link is a credential: it goes to this computer's keyring.".to_owned(),
        ),
    };
    let sheet = Sheet::new(&title, &message, 440);
    let link_entry = gtk::PasswordEntry::new();
    link_entry.set_show_peek_icon(true);
    link_entry.set_hexpand(true);
    widgets::name(&link_entry, "Pairing link");
    if let Some(link) = &link {
        link_entry.set_text(link);
    }
    let paste = widgets::pill("Paste", Pill::Normal);
    let line = widgets::hbox(8);
    line.append(&link_entry);
    line.append(&paste);
    sheet
        .content
        .append(&widgets::field("Pairing link", &line, None));
    let address = widgets::label("Shown once a link is pasted", &["detail"]);
    sheet
        .content
        .append(&widgets::field("Hub address", &address, None));
    let name = widgets::entry("");
    if repair.is_none() {
        sheet.content.append(&widgets::field(
            "Name",
            &name,
            Some("Optional; the hub's name otherwise"),
        ));
    }
    sheet.cancel("Cancel");
    let pair = widgets::pill(
        if repair.is_some() {
            "Pair again"
        } else {
            "Add"
        },
        Pill::Primary,
    );
    pair.set_sensitive(false);
    sheet.actions.append(&pair);
    widgets::submits(&pair, &[link_entry.upcast_ref(), name.upcast_ref()]);

    let check = {
        let (address, pair) = (address.clone(), pair.clone());
        move |text: &str| match text.trim().parse::<PairingLink>() {
            Ok(link) => {
                address.set_text(&link.addr);
                address.remove_css_class("error");
                pair.set_sensitive(true);
            }
            Err(_) if text.trim().is_empty() => {
                address.set_text("Shown once a link is pasted");
                address.remove_css_class("error");
                pair.set_sensitive(false);
            }
            Err(_) => {
                address.set_text("Not a Miniphant pairing link");
                address.add_css_class("error");
                pair.set_sensitive(false);
            }
        }
    };
    check(&link_entry.text());
    let checking = check.clone();
    link_entry.connect_changed(move |entry| checking(&entry.text()));
    let (entry, focus) = (link_entry.clone(), link_entry.clone());
    paste.connect_clicked(move |button| {
        let entry = entry.clone();
        button
            .clipboard()
            .read_text_async(None::<&gtk::gio::Cancellable>, move |text| {
                if let Ok(Some(text)) = text {
                    entry.set_text(text.trim());
                }
            });
    });
    let sheet = Rc::new(sheet);
    let (weak, held) = (Rc::downgrade(app), sheet.clone());
    pair.connect_clicked(move |button| {
        let Some(app) = weak.upgrade() else { return };
        button.set_sensitive(false);
        let link = link_entry.text().trim().to_owned();
        let named = name.text().trim().to_owned();
        let (sheet, button) = (held.clone(), button.clone());
        let done = move |result: Result<(), String>| match result {
            Ok(()) => {
                sheet.dialog.close();
            }
            Err(why) => {
                sheet.fail(&why);
                button.set_sensitive(true);
            }
        };
        match &repair {
            Some(id) => app.repair(id, link, done),
            None => app.add_machine(link, (!named.is_empty()).then_some(named), done),
        }
    });
    sheet.present(&app.window);
    focus.grab_focus();
}

/// Pairs a phone with the hub on this computer: asks for its name, then
/// shows the code the Android app scans, and the link.
pub fn pair_phone(app: &Rc<App>) {
    let sheet = Rc::new(Sheet::new(
        "Pair a phone",
        "The phone has to reach this computer at the address in the code: on the same network, or over Tailscale.",
        440,
    ));
    // The code comes in below the form once the hub prints it.
    connectors::growing(&sheet, 440);
    let name = widgets::entry("phone");
    name.set_text("phone");
    sheet.content.append(&widgets::field(
        "Device name",
        &name,
        Some("What the hub calls the device, here and when you revoke it"),
    ));
    let access = widgets::select(&["Can control".to_owned(), "Read-only".to_owned()], 0);
    widgets::name(&access, "Access");
    sheet
        .content
        .append(&widgets::field("Access", &access, None));
    let code_box = widgets::vbox(12);
    sheet.content.append(&code_box);
    sheet.cancel("Close");
    let show = widgets::pill("Show code", Pill::Primary);
    sheet.actions.append(&show);
    widgets::submits(&show, &[name.upcast_ref()]);
    let (weak, held) = (Rc::downgrade(app), sheet.clone());
    show.connect_clicked(move |button| {
        let Some(app) = weak.upgrade() else { return };
        button.set_sensitive(false);
        let device = name.text().trim().to_owned();
        let control = access.selected() == 0;
        let paired = paired_text(&device, control);
        let task = app
            .rt
            .spawn_blocking(move || localhub::pair(&device, control, None));
        let (sheet, code_box, button) = (held.clone(), code_box.clone(), button.clone());
        glib::spawn_future_local(async move {
            match task.await.unwrap_or_else(|e| Err(e.to_string())) {
                Ok(link) => {
                    sheet.fail("");
                    widgets::clear(&code_box);
                    code_box.append(&qr_code(&link));
                    let copy = widgets::pill("Copy link", Pill::Normal);
                    copy.set_halign(gtk::Align::Center);
                    copy.connect_clicked(move |button| button.clipboard().set_text(&link));
                    code_box.append(&copy);
                    code_box.append(&widgets::text(&paired, &["body"]));
                    code_box.append(&widgets::text(
                        "The code and the link are a credential, shown once.",
                        &["detail"],
                    ));
                    button.set_visible(false);
                }
                Err(why) => {
                    sheet.fail(&why);
                    button.set_sensitive(true);
                }
            }
        });
    });
    sheet.present(&app.window);
}

/// Which device a pairing code is for, what it may do, and where it is
/// revoked.
fn paired_text(device: &str, control: bool) -> String {
    let access = if control {
        "which can control sessions and bots"
    } else {
        "read-only: it can watch and read, not type"
    };
    format!("This code pairs “{device}”, {access}. Revoke it in Settings › Devices.")
}

/// A QR code for a camera to read. Dark on light in either theme: not every
/// scanner reads a code that is light on dark.
fn qr_code(text: &str) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.set_content_width(220);
    area.set_content_height(220);
    area.set_halign(gtk::Align::Center);
    widgets::name(&area, "Pairing code");
    let Ok(code) = qrcode::QrCode::new(text.as_bytes()) else {
        return area;
    };
    let width = code.width();
    let dark: Vec<bool> = code
        .to_colors()
        .iter()
        .map(|c| *c == qrcode::Color::Dark)
        .collect();
    area.set_draw_func(move |_, cairo, w, h| {
        let quiet = QR_QUIET as f64;
        let cell = qr_cell(w.min(h), width);
        cairo.set_source_rgb(1.0, 1.0, 1.0);
        cairo.paint().ok();
        cairo.set_source_rgb(0.0, 0.0, 0.0);
        for (index, on) in dark.iter().enumerate() {
            if *on {
                let (x, y) = ((index % width) as f64, (index / width) as f64);
                cairo.rectangle((x + quiet) * cell, (y + quiet) * cell, cell, cell);
            }
        }
        cairo.fill().ok();
    });
    area
}

/// The light margin around a QR code, in modules: the four the standard asks
/// for, without which some phone cameras never find the code.
const QR_QUIET: usize = 4;

/// The side of one module when a code `width` modules wide, with its quiet
/// zone on both sides, fills `side` pixels.
fn qr_cell(side: i32, width: usize) -> f64 {
    side as f64 / (width + 2 * QR_QUIET) as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pairing_code_names_the_device_its_access_and_where_to_revoke_it() {
        assert_eq!(
            paired_text("phone", false),
            "This code pairs “phone”, read-only: it can watch and read, not type. Revoke it in Settings › Devices."
        );
        assert!(paired_text("tablet", true).contains("“tablet”, which can control"));
    }

    #[test]
    fn a_pairing_code_keeps_four_light_modules_on_each_side() {
        // A version-1 code is 21 modules; 29 with its quiet zone.
        let cell = qr_cell(290, 21);
        assert_eq!(cell, 10.0);
        assert_eq!(QR_QUIET as f64 * cell, 40.0);
    }
}
