//! The dialogs over the window: pairing, a bot's definition, its routines,
//! a key a problem asks for, a problem's details, and the confirmations.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use mphant_client::Route;
use mphant_client::check::{Checked, Hint};
use mphant_protocol::{Command, EngineChoice, EngineKind, PairingLink, Routine, ServerMessage};

use crate::app::App;
use crate::model::BotRef;
use crate::widgets::{self, Pill, Sheet};
use crate::{connectors, localhub};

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

/// Defines a bot on a machine this device may control, or changes one. What
/// answers for it is chosen from the engines its hub offers.
pub fn bot_sheet(app: &Rc<App>, editing: Option<BotRef>) {
    let state = app.state.borrow();
    let choices: Vec<(String, String)> = state
        .machines
        .iter()
        .filter(|m| m.connected() && m.control)
        .map(|m| (m.id.clone(), m.name()))
        .collect();
    let edited = editing
        .as_ref()
        .and_then(|r| state.machine(&r.machine))
        .and_then(|m| editing.as_ref().and_then(|r| m.bot(&r.bot)).cloned());
    let preferred = state.selected_machine().map(|m| m.id.clone());
    drop(state);
    if editing.is_none() && choices.is_empty() {
        failure(
            app,
            "No machine this device may make a bot on is connected.",
        );
        return;
    }
    let heading = match &edited {
        Some(bot) => format!("Edit “{}”", bot.title),
        None => "New bot".to_owned(),
    };
    let sheet = Rc::new(Sheet::new(
        &heading,
        "A bot keeps its instructions, memory and conversation whichever engine answers for it.",
        520,
    ));
    let machine_select = widgets::select(
        &choices.iter().map(|(_, n)| n.clone()).collect::<Vec<_>>(),
        0,
    );
    if editing.is_none() && choices.len() > 1 {
        if let Some(index) = preferred.and_then(|p| choices.iter().position(|(id, _)| *id == p)) {
            machine_select.set_selected(index as u32);
        }
        sheet
            .content
            .append(&widgets::field("Machine", &machine_select, None));
    }
    let name = widgets::entry("a-z, 0-9 and -");
    if editing.is_none() {
        sheet.content.append(&widgets::field("Name", &name, None));
    }
    let title = widgets::entry("How the bot is shown, e.g. Mail bot");
    sheet.content.append(&widgets::field("Title", &title, None));
    let engine = widgets::select(&[], 0);
    engine.set_hexpand(true);
    sheet
        .content
        .append(&widgets::field("Engine", &engine, None));
    let model = widgets::entry("The provider's name for it");
    let model_field = widgets::field("Model", &model, None);
    sheet.content.append(&model_field);
    let key = gtk::PasswordEntry::new();
    key.set_show_peek_icon(true);
    let key_field = widgets::field(
        "API key",
        &key,
        Some("Goes to the hub's vault, not kept on this computer"),
    );
    sheet.content.append(&key_field);
    let cwd = widgets::entry("");
    sheet.content.append(&widgets::field(
        "Working directory",
        &cwd,
        Some("Optional; the bot's own directory otherwise"),
    ));
    let (instructions_box, instructions) = widgets::text_area("", 120);
    sheet
        .content
        .append(&widgets::field("Instructions", &instructions_box, None));
    let connectors_field =
        connectors::BotField::new(edited.as_ref().and_then(|b| b.connectors.clone()));
    sheet.content.append(&connectors_field.root);
    let spinner = widgets::spinner();
    sheet.actions.append(&spinner);
    sheet.cancel("Cancel");
    let submit = widgets::pill(
        if editing.is_some() { "Save" } else { "Create" },
        Pill::Primary,
    );
    sheet.actions.append(&submit);
    widgets::submits(
        &submit,
        &[
            name.upcast_ref(),
            title.upcast_ref(),
            model.upcast_ref(),
            key.upcast_ref(),
            cwd.upcast_ref(),
        ],
    );
    if let Some(bot) = &edited {
        title.set_text(&bot.title);
        model.set_text(bot.model.as_deref().unwrap_or(""));
        cwd.set_text(bot.cwd.as_deref().unwrap_or(""));
    }

    let engines: Rc<RefCell<Vec<EngineChoice>>> = Rc::default();
    let names: Rc<RefCell<Vec<String>>> = Rc::default();
    let machine_id = {
        let (choices, editing, machine_select) =
            (choices.clone(), editing.clone(), machine_select.clone());
        move || match &editing {
            Some(r) => Some(r.machine.clone()),
            None => choices
                .get(machine_select.selected() as usize)
                .map(|(id, _)| id.clone()),
        }
    };
    let selected = {
        let (engines, names, engine) = (engines.clone(), names.clone(), engine.clone());
        move || {
            let name = names
                .borrow()
                .get(engine.selected() as usize)
                .cloned()
                .unwrap_or_default();
            let choice = engines.borrow().iter().find(|e| e.name == name).cloned();
            (name, choice)
        }
    };
    let was_provider = edited.as_ref().is_some_and(|b| b.model.is_some());
    let refresh = {
        let (selected, model_field, key_field, submit, name, title, model) = (
            selected.clone(),
            model_field.clone(),
            key_field.clone(),
            submit.clone(),
            name.clone(),
            title.clone(),
            model.clone(),
        );
        let creating = editing.is_none();
        move || {
            let (engine, choice) = selected();
            let provider = choice
                .as_ref()
                .map_or(was_provider, |c| c.kind != EngineKind::Harness);
            model_field.set_visible(provider);
            key_field.set_visible(provider && choice.as_ref().is_some_and(|c| !c.ready));
            let named = !creating || !name.text().trim().is_empty();
            let modelled = !provider || !model.text().trim().is_empty();
            submit.set_sensitive(
                named && modelled && !engine.is_empty() && !title.text().trim().is_empty(),
            );
        }
    };
    for entry in [&name, &title, &model] {
        let refresh = refresh.clone();
        entry.connect_changed(move |_| refresh());
    }
    let again = refresh.clone();
    engine.connect_selected_notify(move |_| again());

    // The hub's engines, and an edited bot's instructions.
    let load = {
        let (app, sheet, engines, names, engine, refresh, spinner, instructions, edited_engine) = (
            Rc::downgrade(app),
            sheet.clone(),
            engines.clone(),
            names.clone(),
            engine.clone(),
            refresh.clone(),
            spinner.clone(),
            instructions.clone(),
            edited.as_ref().map(|b| b.engine.clone()),
        );
        let (machine_id, editing, connectors_field) = (
            machine_id.clone(),
            editing.clone(),
            connectors_field.clone(),
        );
        move || {
            let Some(app) = app.upgrade() else { return };
            let Some(machine) = machine_id() else { return };
            connectors_field.load(&app, &machine);
            spinner.set_visible(true);
            let instructions_sheet = sheet.clone();
            let (sheet, engines, names, engine, refresh, spinner, edited_engine) = (
                sheet.clone(),
                engines.clone(),
                names.clone(),
                engine.clone(),
                refresh.clone(),
                spinner.clone(),
                edited_engine.clone(),
            );
            let machine_name = app
                .state
                .borrow()
                .machine(&machine)
                .map(|m| m.name())
                .unwrap_or_default();
            app.call(&machine, Command::Engines, move |_, answer| {
                spinner.set_visible(false);
                let list = match answer {
                    Ok(ServerMessage::Engines { engines, .. }) => engines,
                    Ok(_) => Vec::new(),
                    Err(why) => {
                        sheet.fail(&why);
                        return;
                    }
                };
                // Harnesses first, then model providers and remote agents,
                // which take a model and a key alike; an engine the hub does
                // not offer by name stays as it was typed.
                let mut ordered: Vec<EngineChoice> = list
                    .iter()
                    .filter(|e| e.kind == EngineKind::Harness)
                    .cloned()
                    .collect();
                ordered.extend(
                    list.iter()
                        .filter(|e| e.kind != EngineKind::Harness)
                        .cloned(),
                );
                let mut labels: Vec<String> = ordered
                    .iter()
                    .map(|c| match (c.ready, c.kind) {
                        (true, _) => c.name.clone(),
                        (false, EngineKind::Provider | EngineKind::Remote) => {
                            format!("{} — needs an API key", c.name)
                        }
                        (false, EngineKind::Harness) => {
                            format!("{} — not installed on {machine_name}", c.name)
                        }
                    })
                    .collect();
                let mut keys: Vec<String> = ordered.iter().map(|c| c.name.clone()).collect();
                if let Some(custom) = &edited_engine
                    && !keys.contains(custom)
                {
                    keys.push(custom.clone());
                    labels.push(custom.clone());
                }
                let chosen = match &edited_engine {
                    Some(e) => keys.iter().position(|k| k == e),
                    None => ordered
                        .iter()
                        .position(|c| c.ready && c.kind == EngineKind::Harness),
                }
                .unwrap_or(0);
                *engines.borrow_mut() = ordered;
                *names.borrow_mut() = keys;
                let strings: Vec<&str> = labels.iter().map(String::as_str).collect();
                engine.set_model(Some(&gtk::StringList::new(&strings)));
                engine.set_selected(chosen as u32);
                refresh();
            });
            if let Some(bot) = &editing {
                let (sheet, instructions) = (instructions_sheet, instructions.clone());
                app.call(
                    &machine,
                    Command::Instructions {
                        bot: bot.bot.clone(),
                    },
                    move |_, answer| match answer {
                        Ok(ServerMessage::Text { text, .. }) => {
                            instructions.buffer().set_text(&text)
                        }
                        Ok(_) => {}
                        Err(why) => sheet.fail(&why),
                    },
                );
            }
        }
    };
    load();
    let reload = load.clone();
    machine_select.connect_selected_notify(move |_| reload());
    refresh();

    let first_field = if editing.is_some() {
        title.clone()
    } else {
        name.clone()
    };
    let (weak, held) = (Rc::downgrade(app), sheet.clone());
    submit.connect_clicked(move |button| {
        let Some(app) = weak.upgrade() else { return };
        let Some(machine) = machine_id() else { return };
        let (engine_name, choice) = selected();
        let provider = choice
            .as_ref()
            .map_or(was_provider, |c| c.kind != EngineKind::Harness);
        let model_name = model.text().trim().to_owned();
        let cwd_text = cwd.text().trim().to_owned();
        let typed_key = key.text().trim().to_owned();
        let title_text = title.text().trim().to_owned();
        let name_text = name.text().trim().to_owned();
        let instructions_text = widgets::text_of(&instructions);
        let model_value = provider.then_some(model_name);
        let cwd_value = (!cwd_text.is_empty()).then_some(cwd_text);
        let command = match &editing {
            Some(bot) => Command::EditBot {
                bot: bot.bot.clone(),
                title: title_text,
                engine: engine_name.clone(),
                model: model_value,
                cwd: cwd_value,
                instructions: instructions_text,
            },
            None => Command::CreateBot {
                name: name_text.clone(),
                title: title_text,
                engine: engine_name.clone(),
                model: model_value,
                cwd: cwd_value,
                instructions: instructions_text,
            },
        };
        button.set_sensitive(false);
        let (sheet, button, editing) = (held.clone(), button.clone(), editing.clone());
        let created = BotRef {
            machine: machine.clone(),
            bot: name_text,
        };
        let connectors_choice = connectors_field.change(editing.is_none());
        let make = move |app: &Rc<App>| {
            let (target, hub) = (machine.clone(), machine.clone());
            app.call(&target, command, move |app, answer| match answer {
                Ok(_) => {
                    let bot = editing
                        .as_ref()
                        .map_or_else(|| created.bot.clone(), |b| b.bot.clone());
                    match &editing {
                        // The bot was given another engine or model: what
                        // failed for want of one can be tried again.
                        Some(bot) => {
                            if let Some(m) = app.state.borrow_mut().machine_mut(&bot.machine) {
                                m.chat(&bot.bot).engine_changed();
                            }
                            app.pane_changed();
                        }
                        None => app.select_bot(created.clone()),
                    }
                    // What it may use, where the hub offers that choice.
                    match connectors_choice.clone() {
                        Some(connectors) => {
                            let (sheet, button) = (sheet.clone(), button.clone());
                            let command = Command::SetBotConnectors { bot, connectors };
                            app.call(&hub, command, move |_, answer| match answer {
                                Ok(_) => {
                                    sheet.dialog.close();
                                }
                                Err(why) => {
                                    sheet.fail(&why);
                                    button.set_sensitive(true);
                                }
                            });
                        }
                        None => {
                            sheet.dialog.close();
                        }
                    }
                }
                Err(why) => {
                    sheet.fail(&why);
                    button.set_sensitive(true);
                }
            });
        };
        if provider && choice.as_ref().is_some_and(|c| !c.ready) && !typed_key.is_empty() {
            let (sheet, target) = (held.clone(), machine_id().unwrap_or_default());
            app.call(
                &target,
                Command::SetSecret {
                    name: engine_name,
                    secret: typed_key,
                },
                move |app, answer| match answer {
                    Ok(_) => make(app),
                    Err(why) => sheet.fail(&why),
                },
            );
        } else {
            make(&app);
        }
    });
    sheet.present(&app.window);
    first_field.grab_focus();
}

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

/// A routine: its name, what to do, at a time of day (on some weekdays) or
/// on an interval, whether to only report, and until when.
pub fn new_routine(app: &Rc<App>, bot: BotRef, title: String) {
    let sheet = Rc::new(Sheet::new("New routine", &format!("For {title}"), 520));
    let name = widgets::entry("a-z, 0-9 and -");
    sheet.content.append(&widgets::field("Name", &name, None));
    let (what_box, what) = widgets::text_area("", 72);
    sheet
        .content
        .append(&widgets::field("What", &what_box, None));
    let timing = widgets::select(
        &["At a time of day".to_owned(), "On an interval".to_owned()],
        0,
    );
    sheet.content.append(&widgets::field("Runs", &timing, None));
    let time = widgets::entry("HH:MM");
    time.set_text("08:00");
    let time_field = widgets::field("Time", &time, None);
    sheet.content.append(&time_field);
    let days = widgets::hbox(6);
    const DAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
    let toggles: Vec<gtk::ToggleButton> = DAYS
        .iter()
        .map(|day| {
            let toggle = gtk::ToggleButton::with_label(
                &day[..1]
                    .to_uppercase()
                    .chars()
                    .chain(day[1..].chars())
                    .collect::<String>(),
            );
            toggle.add_css_class("pill");
            toggle.add_css_class("small");
            days.append(&toggle);
            toggle
        })
        .collect();
    let days_field = widgets::field("Days", &days, Some("Every day when none is chosen"));
    sheet.content.append(&days_field);
    let every_row = widgets::hbox(8);
    let every = gtk::SpinButton::with_range(1.0, 999.0, 1.0);
    every.set_value(30.0);
    let unit = widgets::select(&["minutes".to_owned(), "hours".to_owned()], 0);
    every_row.append(&every);
    every_row.append(&unit);
    let every_field = widgets::field("Every", &every_row, None);
    every_field.set_visible(false);
    sheet.content.append(&every_field);
    let report = gtk::Switch::new();
    let until = widgets::entry("YYYY-MM-DD");
    let group = widgets::vbox(0);
    group.add_css_class("group");
    group.append(&widgets::settings_row(
        "Report only",
        "Change nothing; only tell me what it found",
        Some(report.upcast_ref()),
    ));
    group.append(&widgets::settings_row(
        "Last day",
        "Optional",
        Some(until.upcast_ref()),
    ));
    sheet.content.append(&group);
    let (time_field_held, days_held, every_held) =
        (time_field.clone(), days_field.clone(), every_field.clone());
    timing.connect_selected_notify(move |timing| {
        let interval = timing.selected() == 1;
        time_field_held.set_visible(!interval);
        days_held.set_visible(!interval);
        every_held.set_visible(interval);
    });
    sheet.cancel("Cancel");
    let add = widgets::pill("Add", Pill::Primary);
    sheet.actions.append(&add);
    widgets::submits(
        &add,
        &[name.upcast_ref(), time.upcast_ref(), until.upcast_ref()],
    );
    let (weak, held) = (Rc::downgrade(app), sheet.clone());
    add.connect_clicked(move |button| {
        let Some(app) = weak.upgrade() else { return };
        let interval = timing.selected() == 1;
        let routine = Routine {
            name: name.text().trim().to_owned(),
            what: widgets::text_of(&what).trim().to_owned(),
            at: (!interval).then(|| time.text().trim().to_owned()),
            days: if interval {
                Vec::new()
            } else {
                DAYS.iter()
                    .zip(&toggles)
                    .filter(|(_, t)| t.is_active())
                    .map(|(d, _)| d.to_string())
                    .collect()
            },
            every: interval.then(|| {
                format!(
                    "{}{}",
                    every.value() as u32,
                    if unit.selected() == 1 { "h" } else { "m" }
                )
            }),
            report: report.is_active(),
            until: Some(until.text().trim().to_owned()).filter(|u| !u.is_empty()),
        };
        button.set_sensitive(false);
        let (sheet, button) = (held.clone(), button.clone());
        app.call(
            &bot.machine,
            Command::SetRoutine {
                bot: bot.bot.clone(),
                routine,
            },
            move |_, answer| match answer {
                Ok(_) => {
                    sheet.dialog.close();
                }
                Err(why) => {
                    sheet.fail(&why);
                    button.set_sensitive(true);
                }
            },
        );
    });
    sheet.present(&app.window);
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

    #[test]
    fn a_pairing_code_keeps_four_light_modules_on_each_side() {
        // A version-1 code is 21 modules; 29 with its quiet zone.
        let cell = qr_cell(290, 21);
        assert_eq!(cell, 10.0);
        assert_eq!(QR_QUIET as f64 * cell, 40.0);
    }
}
