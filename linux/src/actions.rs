//! The actions menus, buttons and notifications name. Whatever the keyboard
//! does is a command of the desk's instead.

use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};
use mphant_desk::{Click, SessionRef};

use crate::app::App;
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

/// One on the session whose menu it is in.
fn action_on_session(app: &Rc<App>, name: &str, run: fn(&Rc<App>, SessionRef)) {
    action_with(app, &app.window, name, move |app, target| {
        let session = Target::decode(&target).and_then(|target| target.session());
        // The row with the menu may go with it: not while that is at work.
        let app = Rc::downgrade(app);
        glib::idle_add_local_once(move || {
            if let (Some(app), Some(session)) = (app.upgrade(), session) {
                run(&app, session);
            }
        });
    });
}

pub fn install(app: &Rc<App>) {
    let window = &app.window;
    action(app, window, "close-settings", App::close_settings);
    // A menu has closed: the keyboard goes back to what the desk says has it.
    action(app, window, "focus", App::changed);
    action_with(app, window, "run", |app, command| app.run(&command));
    action_on_session(app, "open-beside", |app, session| {
        app.click(Click::Session {
            session,
            split: true,
        });
    });
    // The desk asks for the name in the status line.
    action_on_session(app, "rename-session", |app, session| {
        app.click(Click::Session {
            session,
            split: false,
        });
        app.run("session.rename");
    });
    action_on_session(app, "pin-session", |app, session| {
        app.click(Click::Pin { session });
    });
    action_on_session(app, "end-session", |app, session| {
        app.click(Click::End { session });
    });
    action_with(app, window, "connect-again", |app, machine| {
        app.connect_again(&machine);
    });
    action_with(app, window, "rename-machine", |app, machine| {
        sheets::rename_machine(app, &machine);
    });
    action_with(app, window, "remove-machine", |app, machine| {
        sheets::remove_machine(app, &machine);
    });
    action_with(app, window, "check-machine", |app, machine| {
        sheets::check(app, &machine);
    });
    action_with(app, &app.app, "open", |app, target| {
        app.open(Target::decode(&target));
    });
}
