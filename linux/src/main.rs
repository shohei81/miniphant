//! Miniphant for Linux: the sessions and bots of every paired machine, in
//! one GTK window.

mod actions;
mod app;
mod approval;
mod assistant;
mod audio;
mod browser;
mod call;
mod chat;
mod connectors;
mod conversation;
mod host;
mod hub;
mod inbox;
mod localhub;
mod markdown;
mod model;
mod newsession;
mod notify;
mod session;
mod sessionchat;
mod settings;
mod sheets;
mod sidebar;
mod sidepane;
mod store;
mod transfer;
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
    // `miniphant mphant://…`, or a pairing link opened with the app.
    application.connect_open(move |application, files, _| {
        let app = ensure(application);
        app.present();
        if let Some(link) = files
            .iter()
            .map(|f| f.uri().to_string())
            .find(|u| u.starts_with("mphant://"))
        {
            sheets::pairing(&app, None, Some(link));
        }
    });
    let status = application.run();
    drop(shared);
    drop(runtime);
    status
}
