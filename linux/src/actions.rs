//! The app's actions and their keys. Menus, buttons and notifications name
//! these; a target with several parts is joined by `app::target`.

use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};

use crate::app::{self, App};
use crate::model::{BotRef, Tab};
use crate::notify::Target;
use crate::sheets;

fn action(
    app: &Rc<App>,
    group: &impl IsA<gio::ActionMap>,
    name: &str,
    run: impl Fn(&Rc<App>) + 'static,
) {
    let action = gio::SimpleAction::new(name, None);
    let weak = Rc::downgrade(app);
    action.connect_activate(move |_, _| {
        if let Some(app) = weak.upgrade() {
            run(&app);
        }
    });
    group.add_action(&action);
}

fn action_with(
    app: &Rc<App>,
    group: &impl IsA<gio::ActionMap>,
    name: &str,
    run: impl Fn(&Rc<App>, String) + 'static,
) {
    let action = gio::SimpleAction::new(name, Some(glib::VariantTy::STRING));
    let weak = Rc::downgrade(app);
    action.connect_activate(move |_, value| {
        if let (Some(app), Some(value)) = (weak.upgrade(), value.and_then(|v| v.get::<String>())) {
            run(&app, value);
        }
    });
    group.add_action(&action);
}

fn bot_ref(value: &str) -> Option<BotRef> {
    let parts = app::parts(value);
    let [machine, bot] = parts.as_slice() else {
        return None;
    };
    Some(BotRef {
        machine: machine.clone(),
        bot: bot.clone(),
    })
}

pub fn install(app: &Rc<App>) {
    let window = &app.window;
    action(app, window, "new-bot", crate::assistant::new_bot);
    action(app, window, "new-session", |app| app.open_new_session());
    action(app, window, "add-machine", |app| {
        sheets::pairing(app, None, None)
    });
    action(app, window, "settings", |app| app.reopen_settings());
    action(app, window, "close-settings", |app| app.close_settings());
    action(app, window, "toggle-sidebar", |app| app.toggle_sidebar());
    action(app, window, "find", |app| app.find(0));
    action(app, window, "find-next", |app| app.find(1));
    action(app, window, "find-previous", |app| app.find(-1));
    action_with(app, window, "tab", |app, tab| {
        let tab = match tab.as_str() {
            "bots" => Tab::Bots,
            "inbox" => Tab::Inbox,
            _ => Tab::Sessions,
        };
        app.show_tab(tab);
    });
    action_with(app, window, "pair-again", |app, machine| {
        app.pair_again(&machine)
    });
    action_with(app, window, "rename-machine", |app, machine| {
        sheets::rename(app, &machine)
    });
    action_with(app, window, "remove-machine", |app, machine| {
        sheets::remove_machine(app, &machine)
    });
    action_with(app, window, "machine-relay", |app, machine| {
        sheets::relay(app, &machine)
    });
    action_with(app, window, "check-machine", |app, machine| {
        sheets::check(app, &machine)
    });
    action_with(app, window, "machine-voice", |app, machine| {
        app.show_voice_settings(&machine, false)
    });
    action_with(app, window, "edit-bot", |app, bot| {
        if let Some(bot) = bot_ref(&bot) {
            sheets::bot_sheet(app, Some(bot));
        }
    });
    action_with(app, window, "new-conversation", |app, bot| {
        if let Some(bot) = bot_ref(&bot) {
            sheets::new_conversation(app, bot);
        }
    });
    action(app, window, "import-bot", |app| {
        crate::transfer::import(app)
    });
    action_with(app, window, "export-bot", |app, bot| {
        if let Some(bot) = bot_ref(&bot) {
            crate::transfer::export(app, bot);
        }
    });
    action_with(app, window, "bot-memory", |app, bot| {
        if let Some(bot) = bot_ref(&bot) {
            crate::transfer::memory(app, bot);
        }
    });
    action_with(app, window, "user-notes", |app, machine| {
        crate::transfer::user_notes(app, &machine)
    });
    action_with(app, window, "remove-bot", |app, bot| {
        if let Some(bot) = bot_ref(&bot) {
            sheets::remove_bot(app, bot);
        }
    });
    action_with(app, window, "bot-page", |app, bot| {
        if let Some(bot) = bot_ref(&bot) {
            crate::assistant::bot_page(app, bot);
        }
    });

    let application = &app.app;
    action_with(app, application, "open", |app, target| {
        app.open(Target::decode(&target))
    });
    action_with(app, application, "decide", |app, value| {
        let parts = app::parts(&value);
        if let [machine, id, answer] = parts.as_slice()
            && let Ok(id) = id.parse()
        {
            app.decide(machine, id, answer == "allow");
        }
    });

    for (name, keys) in [
        ("win.find", &["<Control>f"][..]),
        ("win.find-next", &["<Control>g"]),
        ("win.find-previous", &["<Control><Shift>g"]),
        ("win.new-bot", &["<Control>n"]),
        ("win.settings", &["<Control>comma"]),
        ("win.close-settings", &["<Control>w"]),
        ("win.toggle-sidebar", &["<Control><Shift>s"]),
    ] {
        application.set_accels_for_action(name, keys);
    }
    for (index, tab) in ["sessions", "bots", "inbox"].iter().enumerate() {
        let name = format!("win.tab::{tab}");
        application.set_accels_for_action(&name, &[&format!("<Control>{}", index + 1)]);
    }
}
