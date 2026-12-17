//! A paired machine: its name, the relay it is reached through, and a check
//! of the connection to it.

use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use mphant_client::Route;
use mphant_client::check::{Checked, Hint};

use crate::app::App;
use crate::connectors;
use crate::widgets::{self, Pill, Sheet};

pub fn rename(app: &Rc<App>, machine: &str) {
    let current = app
        .state
        .borrow()
        .machine(machine)
        .and_then(|m| m.custom_name.clone())
        .unwrap_or_default();
    let sheet = Sheet::new(
        "Rename machine",
        "The name is only used in this app. Leave it empty to use the hub's name.",
        380,
    );
    let name = widgets::entry("");
    name.set_text(&current);
    sheet.content.append(&widgets::field("Name", &name, None));
    sheet.cancel("Cancel");
    let button = widgets::pill("Rename", Pill::Primary);
    let (weak, dialog, id) = (Rc::downgrade(app), sheet.dialog.clone(), machine.to_owned());
    let renaming = name.clone();
    button.connect_clicked(move |_| {
        if let Some(app) = weak.upgrade() {
            app.rename(&id, &renaming.text());
        }
        dialog.close();
    });
    widgets::submits(&button, &[name.upcast_ref()]);
    sheet.actions.append(&button);
    sheet.present(&app.window);
}

/// The relay this computer reaches a machine through when its address does
/// not answer: the one its hub names, or one chosen here.
pub fn relay(app: &Rc<App>, machine: &str) {
    let (current, hubs) = app
        .state
        .borrow()
        .machine(machine)
        .map(|m| (m.relay.clone(), m.hub_relay.clone()))
        .unwrap_or_default();
    let sheet = Sheet::new(
        "Relay",
        "Its hub tells this computer which relay it uses. If it moved to another one while this computer could not reach it, give that one here. Leave it empty to follow the hub again.",
        420,
    );
    let host = widgets::entry(hubs.as_deref().unwrap_or("relay.example.workers.dev"));
    host.set_text(current.as_deref().unwrap_or_default());
    let note = match &hubs {
        Some(hubs) => format!("The hub's: {hubs}"),
        None => "The hub names no relay.".to_owned(),
    };
    sheet
        .content
        .append(&widgets::field("Relay host", &host, Some(note.as_str())));
    let error = widgets::error_line("");
    error.set_visible(false);
    sheet.content.append(&error);
    sheet.cancel("Cancel");
    let button = widgets::pill("Save", Pill::Primary);
    let (weak, dialog, id) = (Rc::downgrade(app), sheet.dialog.clone(), machine.to_owned());
    let typed = host.clone();
    button.connect_clicked(move |_| {
        let Some(app) = weak.upgrade() else { return };
        match app.set_relay(&id, &typed.text()) {
            Ok(()) => {
                dialog.close();
            }
            Err(why) => {
                error.set_text(&why);
                error.set_visible(true);
            }
        }
    });
    widgets::submits(&button, &[host.upcast_ref()]);
    sheet.actions.append(&button);
    sheet.present(&app.window);
}

/// Connects to a machine once from the network this computer is on now and
/// says whether that reached the paired hub, by which route and with what
/// access, or what to check.
pub fn check(app: &Rc<App>, machine: &str) {
    let Some((name, address, relay)) = app.state.borrow().machine(machine).map(|m| {
        (
            m.name(),
            m.address.clone().unwrap_or_default(),
            m.relay
                .clone()
                .or_else(|| m.hub_relay.clone())
                .unwrap_or_default(),
        )
    }) else {
        return;
    };
    let sheet = Sheet::new(&format!("Connection to “{name}”"), "", 440);
    // What the check found comes in after the sheet opened.
    connectors::growing(&sheet, 440);
    let body = widgets::vbox(12);
    sheet.content.append(&body);
    sheet.cancel("Done");
    let again = widgets::pill("Check again", Pill::Normal);
    sheet.actions.prepend(&again);
    let place = Place {
        name,
        address,
        relay,
    };
    // Weak: the button's own handler holds this.
    let run: Rc<dyn Fn()> = Rc::new({
        let (weak, id) = (Rc::downgrade(app), machine.to_owned());
        let (body, again) = (body.downgrade(), again.downgrade());
        move || {
            let (Some(app), Some(body), Some(again)) =
                (weak.upgrade(), body.upgrade(), again.upgrade())
            else {
                return;
            };
            while let Some(child) = body.first_child() {
                body.remove(&child);
            }
            let Some(checking) = app.check_connection(&id) else {
                body.append(&widgets::error_line(
                    "This machine has no pairing link to check.",
                ));
                return;
            };
            body.append(&widgets::loading_line(
                "Connecting from the network this computer is on now…",
            ));
            again.set_sensitive(false);
            let (body, again, place) = (body.clone(), again.clone(), place.clone());
            glib::spawn_future_local(async move {
                let checked = checking.await;
                while let Some(child) = body.first_child() {
                    body.remove(&child);
                }
                for line in check_lines(&checked, &place) {
                    body.append(&line);
                }
                again.set_sensitive(true);
            });
        }
    });
    again.connect_clicked({
        let run = run.clone();
        move |_| run()
    });
    run();
    sheet.present(&app.window);
}

/// The machine a check is about, as its sheet names it.
#[derive(Clone)]
struct Place {
    name: String,
    address: String,
    relay: String,
}

fn check_lines(checked: &Checked, place: &Place) -> Vec<gtk::Widget> {
    let wrapped =
        |text: &str, classes: &[&str]| widgets::text(text, classes).upcast::<gtk::Widget>();
    match checked {
        Checked::Reached { route, control } => {
            let route = match route {
                Route::Direct => format!("Direct, at {}", place.address),
                Route::Relay => format!("Through the relay {}", place.relay),
            };
            let access = if *control {
                "Control: this computer can type into sessions and manage bots."
            } else {
                "Read-only: this computer can watch and read, not type."
            };
            vec![
                wrapped(
                    &format!(
                        "Reached “{}”: the same hub this computer was paired with, by the certificate it showed.",
                        place.name
                    ),
                    &["body"],
                ),
                widgets::field("Route", &widgets::text(&route, &["body"]), None).upcast(),
                widgets::field("Access", &widgets::text(access, &["body"]), None).upcast(),
                wrapped(
                    &format!(
                        "To end this computer's access, revoke it on “{}” in Settings › Devices.",
                        place.name
                    ),
                    &["detail"],
                ),
            ]
        }
        Checked::Unreached(unreached) => {
            let hints = unreached.hints();
            let mut lines = if hints == [Hint::Revoked] {
                vec![widgets::error_line(&hint_text(Hint::Revoked, place)).upcast()]
            } else {
                let mut lines: Vec<gtk::Widget> = vec![
                    widgets::error_line(&format!("Could not reach “{}”. Check:", place.name))
                        .upcast(),
                ];
                lines.extend(
                    hints
                        .iter()
                        .map(|hint| wrapped(&format!("• {}", hint_text(*hint, place)), &["body"])),
                );
                lines
            };
            lines.push(wrapped(&unreached.detail, &["detail"]));
            lines
        }
    }
}

/// What to check, for one hint of a failed check. None says to pair again
/// or to trust another certificate.
fn hint_text(hint: Hint, place: &Place) -> String {
    let Place {
        name,
        address,
        relay,
    } = place;
    match hint {
        Hint::Revoked => {
            format!("“{name}” no longer admits this computer: it was revoked there in Settings › Devices.")
        }
        Hint::OtherHub => format!(
            "Who answers at {address}. It is not the paired hub, and nothing was sent to it."
        ),
        Hint::HubAwake => format!("That “{name}” is awake and its hub is running."),
        Hint::NoRelay => "That a relay is set. Away from the machine's network nothing else leads to it: set one on the machine, or here with Relay.".to_owned(),
        Hint::RelayReachable => {
            format!("That the relay {relay} is right and reachable from this network.")
        }
        Hint::HubOnRelay => format!(
            "That the hub on “{name}” uses this relay. The relay is up but has not heard from it."
        ),
        Hint::NotAdmitted => format!(
            "That this computer is still listed in Settings › Devices on “{name}”. The relay does not let it through."
        ),
        Hint::RelayBusy => {
            "That the relay is within its limits. It is busy now; try again later.".to_owned()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_failed_check_says_never_asks_to_pair_again_or_to_trust_another_certificate() {
        let place = Place {
            name: "studio".into(),
            address: "192.168.1.20:47186".into(),
            relay: "relay.example".into(),
        };
        for hint in [
            Hint::Revoked,
            Hint::OtherHub,
            Hint::HubAwake,
            Hint::NoRelay,
            Hint::RelayReachable,
            Hint::HubOnRelay,
            Hint::NotAdmitted,
            Hint::RelayBusy,
        ] {
            let text = hint_text(hint, &place).to_lowercase();
            for advice in [
                "pair again",
                "pair it again",
                "re-pair",
                "new pairing",
                "certificate",
                "turn off",
                "disable",
            ] {
                assert!(!text.contains(advice), "{hint:?}: {text}");
            }
        }
        assert!(hint_text(Hint::RelayReachable, &place).contains("relay.example"));
        assert!(hint_text(Hint::OtherHub, &place).contains("192.168.1.20:47186"));
    }
}
