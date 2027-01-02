//! Miniphant for Linux: the coding agents and shells of every paired
//! machine, in one window worked from the keyboard.

mod actions;
mod app;
mod config;
mod conversation;
mod desk;
mod form;
mod host;
mod hub;
mod import;
mod input;
mod keys;
mod l10n;
mod list;
mod localhub;
mod markdown;
mod model;
mod notify;
mod page;
mod panes;
mod reel;
mod selecting;
mod settings;
mod sheets;
mod sidebar;
mod sound;
mod store;
mod terminal;
mod texts;
mod usage;
mod welcome;
mod widgets;

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};

pub const APP_ID: &str = "dev.miniphant.Miniphant";

fn main() -> glib::ExitCode {
    gio::resources_register_include!("resources.gresource")
        .expect("the app's resources are built in");
    // The hub connections run here; the interface stays on GTK's thread.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .thread_name("hub")
        .build()
        .expect("a Tokio runtime");
    let handle = runtime.handle().clone();

    let application = adw::Application::builder()
        .application_id(APP_ID)
        .resource_base_path("/dev/miniphant/Miniphant")
        .flags(gio::ApplicationFlags::HANDLES_OPEN)
        .build();
    let shared: Rc<RefCell<Option<Rc<app::App>>>> = Rc::default();
    let ensure = {
        let shared = shared.clone();
        move |application: &adw::Application| -> Rc<app::App> {
            shared
                .borrow_mut()
                .get_or_insert_with(|| app::App::new(application, handle.clone()))
                .clone()
        }
    };
    let activate = ensure.clone();
    application.connect_activate(move |application| activate(application).present());
    // `miniphant mphant://…`, or a link opened with the app.
    application.connect_open(move |application, files, _| {
        let app = ensure(application);
        app.present();
        if let Some(link) = files
            .iter()
            .map(|f| f.uri().to_string())
            .find(|u| u.starts_with("mphant://"))
        {
            app.follow_link(&link);
        }
    });
    let status = application.run();
    drop(shared);
    drop(runtime);
    status
}
