//! Signing a connector in to its service in a browser, on this computer
//! or another, with the address the browser ends on brought back.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};
use mphant_protocol::{Command, ServerMessage};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::growing;
use crate::app::App;
use crate::widgets::{self, Pill, Sheet};

/// Opens a page in this computer's browser.
fn open_page(app: &Rc<App>, url: &str, failed: impl FnOnce(String) + 'static) {
    gtk::UriLauncher::new(url).launch(
        Some(&app.window),
        None::<&gio::Cancellable>,
        move |result| {
            if let Err(e) = result {
                failed(format!("The browser did not open: {e}"));
            }
        },
    );
}

/// What to do once a sign-in has ended, however it ended.
pub type Done = Rc<dyn Fn(&Rc<App>)>;

/// Signs in to a connector's service in this computer's browser. The hub
/// is the client and the service sends the browser back to an address on
/// the hub's machine. A hub on this computer takes it there itself; for one
/// elsewhere the app answers on the same port here while the browser is
/// open and hands the address on, or the user pastes it where that port
/// cannot be had.
pub fn sign_in(app: &Rc<App>, machine: &str, connector: &str, title: &str, done: Done) {
    let sheet = Rc::new(Sheet::new(&format!("Sign in to {title}"), "", 440));
    growing(&sheet, 440);
    let status = widgets::vbox(12);
    status.append(&widgets::loading_line("Asking the hub where to sign in"));
    sheet.content.append(&status);
    sheet.cancel("Cancel");
    // What answers the browser here, while the sheet is open.
    let catcher: Rc<RefCell<Option<tokio::task::JoinHandle<()>>>> = Rc::default();
    // The sheet holds itself while it is open.
    let held = (catcher.clone(), RefCell::new(Some(sheet.clone())));
    sheet.dialog.connect_closed(move |_| {
        if let Some(task) = held.0.borrow_mut().take() {
            task.abort();
        }
        held.1.borrow_mut().take();
    });
    sheet.present(&app.window);
    let local = app
        .state
        .borrow()
        .machine(machine)
        .is_some_and(|m| m.is_local());
    let (machine, connector, title) = (machine.to_owned(), connector.to_owned(), title.to_owned());
    let start = Command::SignIn {
        connector: connector.clone(),
    };
    let sheet_held = sheet.clone();
    app.call(&machine.clone(), start, move |app, answer| {
        let sheet = sheet_held;
        let (url, code, redirect) = match answer {
            Ok(ServerMessage::SignIn {
                url, code, redirect, ..
            }) => (url, code, redirect),
            Ok(_) => {
                widgets::clear(&status);
                sheet.fail("The hub answered with something else.");
                return;
            }
            Err(why) => {
                widgets::clear(&status);
                sheet.fail(&why);
                return;
            }
        };
        let failing = Rc::downgrade(&sheet);
        let fail = move |why: String| {
            if let Some(sheet) = failing.upgrade() {
                sheet.fail(&why);
            }
        };
        open_page(app, &url, fail.clone());
        widgets::clear(&status);
        let hand_back = |redirect: &str| -> Option<(String, bool)> {
            if local {
                return None;
            }
            Some((redirect.to_owned(), listen(app, &machine, &connector, redirect, &sheet, &catcher)))
        };
        match (&code, redirect.as_deref().and_then(hand_back)) {
            (Some(code), _) => {
                status.append(&widgets::text(
                    "Enter this code on the page that opened in the browser.",
                    &["body"],
                ));
                let shown = widgets::label(code, &["title", "mono"]);
                shown.set_selectable(true);
                status.append(&shown);
            }
            (None, Some((_, listening))) => {
                status.append(&widgets::text(
                    if listening {
                        "Finish in the browser. When it is done, it comes back here by itself."
                    } else {
                        "Finish in the browser. It ends on a page that does not load: copy that page's whole address and paste it here."
                    },
                    &["body"],
                ));
                status.append(&paste_field(app, &machine, &connector, &sheet));
            }
            (None, None) => status.append(&widgets::text(
                "Finish in the browser. When it is done, it comes back here by itself.",
                &["body"],
            )),
        }
        let again = widgets::small_pill("Open the page again", Pill::Normal);
        again.set_halign(gtk::Align::Start);
        let app_weak = Rc::downgrade(app);
        again.connect_clicked(move |_| {
            if let Some(app) = app_weak.upgrade() {
                open_page(&app, &url, fail.clone());
            }
        });
        status.append(&again);

        // However it ends: the hub says when it holds the sign-in.
        let (back, done) = (Rc::downgrade(&sheet), done.clone());
        let wait = Command::AwaitSignIn {
            connector: connector.clone(),
        };
        app.call(&machine, wait, move |app, answer| {
            match answer {
                Ok(_) => {
                    if let Some(sheet) = back.upgrade() {
                        sheet.dialog.close();
                    }
                }
                Err(why) => {
                    if let Some(sheet) = back.upgrade() {
                        sheet.fail(&format!("Sign-in to {title} did not work: {why}"));
                    }
                }
            }
            done(app);
        });
    });
}

/// The field for the address the browser ended on, for when it cannot
/// come back by itself.
fn paste_field(app: &Rc<App>, machine: &str, connector: &str, sheet: &Rc<Sheet>) -> gtk::Box {
    let entry = widgets::entry("http://127.0.0.1:…/callback?…");
    let use_it = widgets::small_pill("Use address", Pill::Normal);
    use_it.set_sensitive(false);
    let button = use_it.clone();
    entry.connect_changed(move |e| button.set_sensitive(e.text().contains("state=")));
    widgets::submits(&use_it, &[entry.upcast_ref()]);
    let (app_weak, sheet_weak, machine, connector, typed) = (
        Rc::downgrade(app),
        Rc::downgrade(sheet),
        machine.to_owned(),
        connector.to_owned(),
        entry.clone(),
    );
    use_it.connect_clicked(move |_| {
        if let (Some(app), Some(sheet)) = (app_weak.upgrade(), sheet_weak.upgrade()) {
            finish(
                &app,
                &machine,
                &connector,
                typed.text().trim().to_owned(),
                &sheet,
            );
        }
    });
    let line = widgets::hbox(8);
    entry.set_hexpand(true);
    line.append(&entry);
    line.append(&use_it);
    widgets::field(
        "Address the browser ended on",
        &line,
        Some("Only needed if the browser does not come back by itself."),
    )
}

fn finish(app: &Rc<App>, machine: &str, connector: &str, redirect: String, sheet: &Rc<Sheet>) {
    sheet.fail("");
    let weak = Rc::downgrade(sheet);
    let command = Command::FinishSignIn {
        connector: connector.to_owned(),
        redirect,
    };
    app.call(machine, command, move |_, answer| {
        if let (Err(why), Some(sheet)) = (answer, weak.upgrade()) {
            sheet.fail(&why);
        }
    });
}

/// Answers on the redirect's port on this computer while the sheet is open,
/// and hands what the browser came back with to the hub. False where the
/// port cannot be had here.
fn listen(
    app: &Rc<App>,
    machine: &str,
    connector: &str,
    redirect: &str,
    sheet: &Rc<Sheet>,
    catcher: &Rc<RefCell<Option<tokio::task::JoinHandle<()>>>>,
) -> bool {
    let Some(port) = redirect_port(redirect) else {
        return false;
    };
    let Ok(listener) = std::net::TcpListener::bind(("127.0.0.1", port)) else {
        return false;
    };
    if listener.set_nonblocking(true).is_err() {
        return false;
    }
    let (found, came_back) = async_channel::bounded::<String>(1);
    *catcher.borrow_mut() = Some(app.rt.spawn(catch(listener, port, found)));
    let (app_weak, sheet_weak, machine, connector) = (
        Rc::downgrade(app),
        Rc::downgrade(sheet),
        machine.to_owned(),
        connector.to_owned(),
    );
    glib::spawn_future_local(async move {
        if let Ok(address) = came_back.recv().await
            && let (Some(app), Some(sheet)) = (app_weak.upgrade(), sheet_weak.upgrade())
        {
            finish(&app, &machine, &connector, address, &sheet);
        }
    });
    true
}

/// Takes the browser's request for the callback and passes on the address
/// it was sent to.
async fn catch(listener: std::net::TcpListener, port: u16, found: async_channel::Sender<String>) {
    let Ok(listener) = tokio::net::TcpListener::from_std(listener) else {
        return;
    };
    loop {
        let Ok((mut stream, _)) = listener.accept().await else {
            return;
        };
        let mut request = vec![0u8; 16 * 1024];
        let read = stream.read(&mut request).await.unwrap_or(0);
        let request = String::from_utf8_lossy(&request[..read]).into_owned();
        let mut words = request.split_whitespace();
        let target = match (words.next(), words.next()) {
            (Some("GET"), Some(target)) if target.starts_with("/callback") => Some(target),
            _ => None,
        };
        let page = if target.is_some() {
            "Done. Go back to Miniphant."
        } else {
            "Nothing here. Go back to Miniphant."
        };
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
            page.len()
        );
        let _ = stream.write_all(response.as_bytes()).await;
        if let Some(target) = target {
            let _ = found.send(format!("http://127.0.0.1:{port}{target}")).await;
            return;
        }
    }
}

/// The port of `http://127.0.0.1:<port>/…`.
fn redirect_port(address: &str) -> Option<u16> {
    let rest = address.strip_prefix("http://127.0.0.1:")?;
    rest.split('/').next()?.parse().ok()
}
