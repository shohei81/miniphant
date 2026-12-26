//! The actions menus, buttons and notifications name. Whatever the keyboard
//! does is a command of the desk's instead.

use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};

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

pub fn install(app: &Rc<App>) {
    let window = &app.window;
    action(app, window, "close-settings", App::close_settings);
    action_with(app, window, "run", |app, command| app.run(&command));
    action_with(app, window, "end-session", |app, target| {
        let session = Target::decode(&target).and_then(|target| target.session());
        // The row with the menu goes with it: not while that is at work.
        let app = Rc::downgrade(app);
        glib::idle_add_local_once(move || {
            if let (Some(app), Some(session)) = (app.upgrade(), session) {
                app.click(mphant_desk::Click::End { session });
            }
        });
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
