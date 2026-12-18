//! A bot's definition: the form that makes a bot or changes one.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use mphant_protocol::{Command, EngineChoice, EngineKind, ServerMessage};

use super::bot_field::{BotField, Kind};
use super::failure;
use crate::app::App;
use crate::model::BotRef;
use crate::widgets::{self, Pill, Sheet};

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
    let connectors_field = BotField::new(
        Kind::Connectors,
        edited.as_ref().and_then(|b| b.connectors.clone()),
    );
    sheet.content.append(&connectors_field.root);
    let skills_field = BotField::new(Kind::Skills, edited.as_ref().and_then(|b| b.skills.clone()));
    sheet.content.append(&skills_field.root);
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
        let (machine_id, editing, connectors_field, skills_field) = (
            machine_id.clone(),
            editing.clone(),
            connectors_field.clone(),
            skills_field.clone(),
        );
        move || {
            let Some(app) = app.upgrade() else { return };
            let Some(machine) = machine_id() else { return };
            connectors_field.load(&app, &machine);
            skills_field.load(&app, &machine);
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
        // What it may use and follow, where the hub offers that choice.
        let bot_name = editing
            .as_ref()
            .map_or_else(|| created.bot.clone(), |b| b.bot.clone());
        let choices: Vec<Command> = [&connectors_field, &skills_field]
            .iter()
            .filter_map(|f| f.change(&bot_name, editing.is_none()))
            .collect();
        let make = move |app: &Rc<App>| {
            let (target, hub) = (machine.clone(), machine.clone());
            app.call(&target, command, move |app, answer| match answer {
                Ok(answer) => {
                    // The bot was made or changed all the same; what the hub
                    // warned stays above its conversation until dismissed.
                    let warning = match answer {
                        ServerMessage::Text { text, .. } => Some(text),
                        _ => None,
                    };
                    let warned = editing.as_ref().unwrap_or(&created);
                    if let Some(m) = app.state.borrow_mut().machine_mut(&warned.machine) {
                        m.chat(&warned.bot).warning = warning;
                    }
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
                    then_close(app, hub, choices, sheet, button);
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

/// Sends what follows a saved bot one after another, then closes the form;
/// a refusal stays on it.
fn then_close(
    app: &Rc<App>,
    hub: String,
    mut commands: Vec<Command>,
    sheet: Rc<Sheet>,
    button: gtk::Button,
) {
    if commands.is_empty() {
        sheet.dialog.close();
        return;
    }
    let command = commands.remove(0);
    let target = hub.clone();
    app.call(&target, command, move |app, answer| match answer {
        Ok(_) => then_close(app, hub, commands, sheet, button),
        Err(why) => {
            sheet.fail(&why);
            button.set_sensitive(true);
        }
    });
}
