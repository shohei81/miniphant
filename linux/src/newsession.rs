//! A session with nothing said yet, in the place of a session: where it
//! works (`machine · folder`) and what runs in it as two selects above a
//! composer in the middle, a little above half height. The first send opens
//! the session in herdr with that message; the session then shows as any
//! other, with the composer at the bottom.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use mphant_protocol::{Command, ServerMessage};

use crate::app::App;
use crate::model::{MachineId, SESSION_HARNESSES, SessionRef, Unsent, session_folders};
use crate::widgets;

/// How many lines tall the composer starts.
const LINES: i32 = 4;
/// How far above the middle the composer sits, twice.
const LIFT: i32 = 96;

/// Where the session is to work.
#[derive(Clone)]
struct Place {
    machine: MachineId,
    name: String,
    folder: String,
}

/// What the selects show: `name · folder`, or what is missing.
pub fn place_title(name: &str, folder: &str) -> String {
    if folder.is_empty() {
        format!("{name} · Choose a folder")
    } else {
        format!("{name} · {folder}")
    }
}

/// The machines a session can open on: connected, with control, each with
/// the folders it offers.
fn machines(app: &Rc<App>) -> Vec<(MachineId, String, Vec<String>)> {
    let state = app.state.borrow();
    state
        .machines
        .iter()
        .filter(|m| m.connected() && m.control)
        .map(|m| {
            let folders = session_folders(
                &m.folders,
                m.sessions.iter().filter_map(|s| s.cwd.as_deref()),
            );
            (m.id.clone(), m.name(), folders)
        })
        .collect()
}

pub fn page(app: &Rc<App>) -> gtk::Widget {
    let root = widgets::vbox(0);
    root.append(&widgets::pane_header("", "", &[]));
    let offered = machines(app);
    let selected = app.state.borrow().selected_machine().map(|m| m.id.clone());
    let first = offered
        .iter()
        .find(|(id, ..)| Some(id) == selected.as_ref())
        .or(offered.first());
    let Some((id, name, folders)) = first else {
        root.append(&widgets::empty_note(
            "No machine this device may open a session on is connected.",
            None,
        ));
        return root.upcast();
    };
    let place = Rc::new(RefCell::new(Place {
        machine: id.clone(),
        name: name.clone(),
        folder: folders.first().cloned().unwrap_or_default(),
    }));
    let harness = Rc::new(RefCell::new(SESSION_HARNESSES[0]));

    let column = widgets::vbox(12);
    let selects = widgets::hbox(8);
    selects.set_halign(gtk::Align::Center);
    let where_ = Rc::new(widgets::Select::new("Where the session works"));
    let what = Rc::new(widgets::Select::new("What runs in the session"));
    for select in [&where_, &what] {
        select.button.add_css_class("filled");
        selects.append(&select.button);
    }
    column.append(&selects);
    let composer = widgets::Composer::new("Message claude");
    composer.set_min_lines(LINES);
    column.append(&composer.root);
    let failure = widgets::error_line("");
    failure.set_visible(false);
    column.append(&failure);
    let clamp = widgets::reading_clamp(&column, 32);
    clamp.set_vexpand(true);
    clamp.set_valign(gtk::Align::Center);
    clamp.set_margin_bottom(LIFT);
    root.append(&clamp);

    let typed = widgets::entry("/path/to/repository");
    // Fills both selects from what is chosen now.
    let refill: Rc<RefCell<Box<dyn Fn()>>> = Rc::new(RefCell::new(Box::new(|| {})));
    let fill = {
        let (where_, what, place, harness, refill) = (
            where_.clone(),
            what.clone(),
            place.clone(),
            harness.clone(),
            Rc::downgrade(&refill),
        );
        let composer = Rc::downgrade(&composer);
        let typed = typed.clone();
        move || {
            let chosen = place.borrow().clone();
            where_.set_title(&place_title(&chosen.name, &chosen.folder));
            where_.clear();
            for (id, name, folders) in &offered {
                where_.header(name);
                for folder in folders {
                    let (place, refill, id, name, folder) = (
                        place.clone(),
                        refill.clone(),
                        id.clone(),
                        name.clone(),
                        folder.clone(),
                    );
                    let on = chosen.machine == id && chosen.folder == folder;
                    where_.item(&folder.clone(), on, move || {
                        *place.borrow_mut() = Place {
                            machine: id.clone(),
                            name: name.clone(),
                            folder: folder.clone(),
                        };
                        if let Some(refill) = refill.upgrade() {
                            (refill.borrow())();
                        }
                    });
                }
                let (place, refill, id, name, typed) = (
                    place.clone(),
                    refill.clone(),
                    id.clone(),
                    name.clone(),
                    typed.clone(),
                );
                where_.item("Other folder…", false, move || {
                    let mut chosen = place.borrow_mut();
                    if chosen.machine != id {
                        *chosen = Place {
                            machine: id.clone(),
                            name: name.clone(),
                            folder: String::new(),
                        };
                    }
                    typed.set_text(&chosen.folder);
                    drop(chosen);
                    if let Some(refill) = refill.upgrade() {
                        (refill.borrow())();
                    }
                    typed.set_visible(true);
                    typed.grab_focus();
                });
            }
            let current = *harness.borrow();
            what.set_title(current.unwrap_or("Shell"));
            what.clear();
            for choice in SESSION_HARNESSES {
                let (harness, refill) = (harness.clone(), refill.clone());
                what.item(choice.unwrap_or("Shell"), choice == current, move || {
                    *harness.borrow_mut() = choice;
                    if let Some(refill) = refill.upgrade() {
                        (refill.borrow())();
                    }
                });
            }
            if let Some(composer) = composer.upgrade() {
                composer.set_placeholder(&match current {
                    Some(agent) => format!("Message {agent}"),
                    None => "Return opens a shell".to_owned(),
                });
                // A shell takes no message.
                composer.set_sends_empty(current.is_none());
            }
        }
    };
    *refill.borrow_mut() = Box::new(fill);
    (refill.borrow())();

    // A folder typed for any machine, under the selects.
    typed.set_visible(false);
    typed.set_halign(gtk::Align::Center);
    typed.set_size_request(360, -1);
    column.insert_child_after(&typed, Some(&selects));
    {
        let (place, refill, composer) = (place.clone(), refill.clone(), Rc::downgrade(&composer));
        typed.connect_activate(move |entry| {
            place.borrow_mut().folder = entry.text().trim().to_owned();
            entry.set_visible(false);
            (refill.borrow())();
            if let Some(composer) = composer.upgrade() {
                composer.view.grab_focus();
            }
        });
    }

    let weak = Rc::downgrade(app);
    let (held, failure, typed) = (Rc::downgrade(&composer), failure.clone(), typed.clone());
    composer.on_send(move |text| {
        let (Some(app), Some(composer)) = (weak.upgrade(), held.upgrade()) else {
            return;
        };
        if WidgetExt::is_visible(&typed) {
            place.borrow_mut().folder = typed.text().trim().to_owned();
        }
        let chosen = place.borrow().clone();
        let agent = *harness.borrow();
        if chosen.folder.is_empty() {
            composer.set_draft(&text);
            failure.set_text("Choose a folder for the session");
            failure.set_visible(true);
            return;
        }
        failure.set_visible(false);
        composer.set_enabled(false);
        let first = agent.map(|_| text.clone());
        let whole = Command::NewSession {
            cwd: chosen.folder.clone(),
            harness: agent.map(str::to_owned),
            text: first.clone(),
        };
        let protocol = app
            .state
            .borrow()
            .machine(&chosen.machine)
            .map_or(0, |m| m.protocol);
        // A hub that would drop the message gets it as a prompt after.
        let (command, after) = match whole.since() <= protocol {
            true => (whole, None),
            false => (
                Command::NewSession {
                    cwd: chosen.folder.clone(),
                    harness: agent.map(str::to_owned),
                    text: None,
                },
                first,
            ),
        };
        let (held, failure) = (Rc::downgrade(&composer), failure.clone());
        app.call(&chosen.machine.clone(), command, move |app, answer| {
            let (session, unsent) = match answer {
                Ok(ServerMessage::SessionOpened {
                    session, unsent, ..
                }) => (session, unsent),
                answer => {
                    failed(&held, &failure, &text, answer.err());
                    return;
                }
            };
            if let Some(m) = app.state.borrow_mut().machine_mut(&chosen.machine) {
                m.folders = crate::model::remembering_folder(&chosen.folder, &m.folders);
            }
            app.save();
            let opened = SessionRef {
                machine: chosen.machine.clone(),
                session: session.clone(),
            };
            if agent.is_none() {
                app.close_new_session();
                return;
            }
            let Some(text) = after else {
                // Open either way: sent again, the message would open a
                // second session.
                if let Some(note) = unsent {
                    app.state
                        .borrow_mut()
                        .unsent
                        .insert(opened.clone(), Unsent { text, note });
                }
                app.select_session(opened);
                return;
            };
            // herdr answers once the agent takes input.
            let prompt = Command::Prompt {
                session,
                text: text.clone(),
            };
            app.call(&chosen.machine, prompt, move |app, answer| {
                if let Err(note) = answer {
                    app.state
                        .borrow_mut()
                        .unsent
                        .insert(opened.clone(), Unsent { text, note });
                }
                app.select_session(opened);
            });
        });
    });
    // The page's widgets hold what it needs for as long as they are shown.
    let keep = (composer, refill, where_, what);
    root.connect_destroy(move |_| {
        let _ = &keep;
    });
    root.upcast()
}

/// Gives the message back to the composer, with why it did not go.
fn failed(
    composer: &std::rc::Weak<widgets::Composer>,
    failure: &gtk::Label,
    text: &str,
    why: Option<String>,
) {
    if let Some(composer) = composer.upgrade() {
        composer.set_enabled(true);
        composer.set_draft(text);
    }
    failure.set_text(&why.unwrap_or_else(|| "The hub answered with something else.".to_owned()));
    failure.set_visible(true);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_place_says_when_no_folder_is_chosen_yet() {
        assert_eq!(place_title("studio", ""), "studio · Choose a folder");
        assert_eq!(place_title("studio", "/src/app"), "studio · /src/app");
    }
}
