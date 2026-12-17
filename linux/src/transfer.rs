//! A bot in and out of a hub as one archive (#21), and the plain files a
//! bot and its hub keep about the user: a bot's `MEMORY.md` and the hub's
//! `USER.md`.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use adw::prelude::*;
use gtk::{gio, glib};
use mphant_client::{Answer, Client, ImportChoices, Imported, TransferError, Transport};
use mphant_protocol::{Command, ServerMessage};
use tokio::sync::Notify;

use crate::app::App;
use crate::hub;
use crate::model::BotRef;
use crate::widgets::{self, Pill, Sheet};

fn client(app: &Rc<App>, machine: &str) -> Option<Arc<Client>> {
    app.state
        .borrow()
        .machine(machine)
        .filter(|m| m.connected())
        .and_then(|m| m.client.clone())
}

fn worded(error: &TransferError) -> String {
    hub::sentence(&error.to_string())
}

/// A bar that shows how far a transfer is, and the words under it.
fn progress_bar() -> (gtk::ProgressBar, gtk::Label) {
    let bar = gtk::ProgressBar::new();
    let words = widgets::label("", &["detail"]);
    (bar, words)
}

fn megabytes(bytes: u64) -> String {
    if bytes < 1_000_000 {
        format!("{} KB", bytes.div_ceil(1000))
    } else {
        format!("{:.1} MB", bytes as f64 / 1_000_000.0)
    }
}

/// Where a transfer is: moving bytes, which the user may stop; having the
/// hub make the bot from an upload, which cannot be taken back; or stopped.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Phase {
    #[default]
    Moving,
    Committing,
    Stopped,
}

/// The user's Cancel, as the transfer sees it.
#[derive(Default)]
struct Stop {
    phase: Mutex<Phase>,
    asked: Notify,
}

impl Stop {
    /// Stops the transfer, unless the hub is already making the bot.
    /// Returns whether it stopped.
    fn stop(&self) -> bool {
        let mut phase = self.phase.lock().expect("transfer phase");
        if *phase == Phase::Committing {
            return false;
        }
        *phase = Phase::Stopped;
        self.asked.notify_waiters();
        true
    }

    fn stopped(&self) -> bool {
        *self.phase.lock().expect("transfer phase") == Phase::Stopped
    }
}

/// The hub, for a transfer the user may stop: once stopped, the piece on
/// the way is given up and no more is sent, nor is the import asked for;
/// only the end of the transfer, which frees what the hub holds for it.
struct Stoppable<T> {
    hub: T,
    stop: Arc<Stop>,
}

impl<T: Transport> Transport for Stoppable<T> {
    async fn exchange(
        &mut self,
        command: Command,
        data: Option<Vec<u8>>,
    ) -> mphant_client::Result<Answer> {
        let stopped = || mphant_client::Error::Closed("the transfer was cancelled".into());
        let asked = self.stop.asked.notified();
        tokio::pin!(asked);
        asked.as_mut().enable();
        let stoppable = {
            let mut phase = self.stop.phase.lock().expect("transfer phase");
            match (&command, *phase) {
                (Command::EndTransfer { .. }, _) => false,
                (_, Phase::Stopped) => return Err(stopped()),
                (Command::ImportBot { .. }, _) => {
                    *phase = Phase::Committing;
                    false
                }
                (_, Phase::Committing) => false,
                (_, Phase::Moving) => true,
            }
        };
        if !stoppable {
            return self.hub.exchange(command, data).await;
        }
        tokio::select! {
            answer = self.hub.exchange(command, data) => answer,
            () = asked => Err(stopped()),
        }
    }
}

/// Runs a transfer on the hub's runtime; `progress` hears how many of how
/// many bytes have moved, on the main loop, until the transfer is done.
/// Closing `sheet`, with its Cancel or otherwise, stops the transfer; while
/// the hub makes a bot from an upload the sheet stays, and `done` hears
/// how that ended. A stopped transfer leaves nothing behind: a download's
/// file goes, and an upload never becomes a bot.
fn run_transfer<T: Send + 'static>(
    app: &Rc<App>,
    sheet: &Sheet,
    work: impl FnOnce(
        Stoppable<Arc<Client>>,
        async_channel::Sender<(u64, u64)>,
    ) -> std::pin::Pin<Box<dyn Future<Output = T> + Send>>,
    client: Arc<Client>,
    progress: impl Fn(u64, u64) + 'static,
    done: impl FnOnce(T) + 'static,
) {
    let stop = Arc::new(Stop::default());
    let dialog = sheet.dialog.clone();
    dialog.set_can_close(false);
    let asked = stop.clone();
    let attempt = dialog.connect_close_attempt(move |dialog| {
        if asked.stop() {
            dialog.force_close();
        }
    });
    let (moved, heard) = async_channel::unbounded();
    let hub = Stoppable {
        hub: client,
        stop: stop.clone(),
    };
    let task = app.rt.spawn(work(hub, moved));
    glib::spawn_future_local(async move {
        while let Ok((done, total)) = heard.recv().await {
            progress(done, total);
        }
        let result = task.await;
        dialog.disconnect(attempt);
        dialog.set_can_close(true);
        if let Ok(result) = result
            && !stop.stopped()
        {
            done(result);
        }
    });
}

impl Stoppable<Arc<Client>> {
    /// The transport over the client this owns.
    fn borrowed(&self) -> Stoppable<&Client> {
        Stoppable {
            hub: &self.hub,
            stop: self.stop.clone(),
        }
    }
}

// MARK: - Export

pub fn export(app: &Rc<App>, bot: BotRef) {
    let title = app
        .state
        .borrow()
        .machine(&bot.machine)
        .and_then(|m| m.bot(&bot.bot))
        .map(|b| b.title.clone())
        .unwrap_or_else(|| bot.bot.clone());
    let dialog = gtk::FileDialog::new();
    dialog.set_title(&format!("Export “{title}”"));
    dialog.set_initial_name(Some(&format!("{}.zip", bot.bot)));
    let weak = Rc::downgrade(app);
    dialog.save(Some(&app.window), None::<&gio::Cancellable>, move |file| {
        let (Some(app), Ok(file)) = (weak.upgrade(), file) else {
            return;
        };
        let Some(path) = file.path() else {
            return crate::sheets::failure(&app, "That place cannot be written to from here.");
        };
        export_to(&app, bot, title, path);
    });
}

fn export_to(app: &Rc<App>, bot: BotRef, title: String, path: PathBuf) {
    let sheet = Rc::new(Sheet::new(
        &format!("Exporting “{title}”"),
        "Its instructions, memory, routines, conversations and files, as one archive. Keys stay in the hub's vault.",
        420,
    ));
    let (bar, words) = progress_bar();
    words.set_text("Packing on the hub");
    sheet.content.append(&bar);
    sheet.content.append(&words);
    let close = sheet.cancel("Cancel");
    sheet.present(&app.window);
    let Some(client) = client(app, &bot.machine) else {
        sheet.fail("The machine is not connected.");
        close.set_label("Close");
        return;
    };
    let name = bot.bot.clone();
    let to = path.clone();
    let (shown, said) = (bar.clone(), words.clone());
    let finished = sheet.clone();
    run_transfer(
        app,
        &sheet,
        move |owned, moved| {
            Box::pin(async move {
                let mut hub = owned.borrowed();
                mphant_client::export_bot(&mut hub, &name, &to, &mut |done, total| {
                    let _ = moved.try_send((done, total));
                })
                .await
            })
        },
        client,
        move |done, total| {
            shown.set_fraction(done as f64 / total.max(1) as f64);
            said.set_text(&format!("{} of {}", megabytes(done), megabytes(total)));
        },
        move |result| match result {
            Ok(bytes) => {
                bar.set_fraction(1.0);
                words.set_text(&format!("Saved {} to {}", megabytes(bytes), path.display()));
                close.set_label("Done");
                close.add_css_class("primary");
            }
            Err(e) => {
                finished.fail(&worded(&e));
                close.set_label("Close");
            }
        },
    );
}

// MARK: - Import

pub fn import(app: &Rc<App>) {
    let dialog = gtk::FileDialog::new();
    dialog.set_title("Import a bot");
    let filter = gtk::FileFilter::new();
    filter.set_name(Some("Bot archives"));
    filter.add_suffix("zip");
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    filters.append(&filter);
    dialog.set_filters(Some(&filters));
    let weak = Rc::downgrade(app);
    dialog.open(Some(&app.window), None::<&gio::Cancellable>, move |file| {
        if let (Some(app), Ok(file)) = (weak.upgrade(), file)
            && let Some(path) = file.path()
        {
            import_from(&app, path);
        }
    });
}

/// Where the archive goes, under which name, and whether it may take the
/// place of a bot with that name.
fn import_from(app: &Rc<App>, path: PathBuf) {
    let machines: Vec<(String, String)> = {
        let state = app.state.borrow();
        let first = state.selected_machine().map(|m| m.id.clone());
        let mut found: Vec<_> = state
            .machines
            .iter()
            .filter(|m| m.connected() && m.control)
            .map(|m| (m.id.clone(), m.name()))
            .collect();
        // The machine in front first.
        found.sort_by_key(|(id, _)| Some(id) != first.as_ref());
        found
    };
    let file = path
        .file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_default();
    let sheet = Rc::new(Sheet::new(
        "Import a bot",
        &format!("From {file}. Keys do not travel with a bot: add them again if it asks."),
        420,
    ));
    if machines.is_empty() {
        sheet.fail("No machine this device may change is connected.");
        sheet.cancel("Close");
        sheet.present(&app.window);
        return;
    }
    let names: Vec<String> = machines.iter().map(|(_, n)| n.clone()).collect();
    let target = widgets::select(&names, 0);
    if machines.len() > 1 {
        sheet
            .content
            .append(&widgets::field("Machine", &target, None));
    }
    let name = widgets::entry("The name in the archive");
    sheet.content.append(&widgets::field(
        "Name",
        &name,
        Some("Optional; 1 to 32 of a–z, 0–9 and -"),
    ));
    let replace = gtk::CheckButton::with_label("Replace a bot with the same name");
    sheet.content.append(&replace);
    // Always there, so that the sheet keeps its size as the import goes.
    let (bar, words) = progress_bar();
    sheet.content.append(&bar);
    sheet.content.append(&words);
    let close = sheet.cancel("Cancel");
    let start = widgets::pill("Import", Pill::Primary);
    sheet.actions.append(&start);
    widgets::submits(&start, &[name.upcast_ref()]);
    let weak = Rc::downgrade(app);
    let held = sheet.clone();
    start.connect_clicked(move |start| {
        let Some(app) = weak.upgrade() else { return };
        let (machine, _) = machines[target.selected() as usize].clone();
        let typed = name.text().trim().to_owned();
        let choices = ImportChoices {
            name: (!typed.is_empty()).then_some(typed),
            replace: replace.is_active(),
            trust: false,
        };
        let parts = ImportParts {
            sheet: held.clone(),
            start: start.clone(),
            close: close.clone(),
            bar: bar.clone(),
            words: words.clone(),
            form: vec![
                target.clone().upcast(),
                name.clone().upcast(),
                replace.clone().upcast(),
            ],
        };
        send(&app, machine, path.clone(), choices, parts);
    });
    sheet.present(&app.window);
}

#[derive(Clone)]
struct ImportParts {
    sheet: Rc<Sheet>,
    start: gtk::Button,
    close: gtk::Button,
    bar: gtk::ProgressBar,
    words: gtk::Label,
    form: Vec<gtk::Widget>,
}

fn send(app: &Rc<App>, machine: String, path: PathBuf, choices: ImportChoices, parts: ImportParts) {
    parts.sheet.fail("");
    let Some(client) = client(app, &machine) else {
        parts.sheet.fail("The machine is not connected.");
        return;
    };
    parts.start.set_sensitive(false);
    for widget in &parts.form {
        widget.set_sensitive(false);
    }
    parts.bar.set_fraction(0.0);
    parts.words.set_text("Sending");
    let (from, sent) = (path.clone(), choices.clone());
    let (bar, words, cancel) = (parts.bar.clone(), parts.words.clone(), parts.close.clone());
    let weak = Rc::downgrade(app);
    run_transfer(
        app,
        &parts.sheet.clone(),
        move |owned, moved| {
            Box::pin(async move {
                let mut hub = owned.borrowed();
                mphant_client::import_bot(&mut hub, &from, sent, &mut |done, total| {
                    let _ = moved.try_send((done, total));
                })
                .await
            })
        },
        client,
        move |done, total| {
            bar.set_fraction(done as f64 / total.max(1) as f64);
            if done < total {
                words.set_text(&format!("{} of {}", megabytes(done), megabytes(total)));
            } else {
                // The hub makes the bot now, which cannot be cancelled.
                words.set_text("Checking the archive on the hub");
                cancel.set_sensitive(false);
            }
        },
        move |result| {
            let Some(app) = weak.upgrade() else { return };
            parts.close.set_sensitive(true);
            match result {
                Ok(Imported::Bot { name, notes }) => {
                    imported(&app, &machine, &name, &notes, &parts)
                }
                Ok(Imported::Untrusted { reasons }) => {
                    ask_trust(&app, machine, path, choices, reasons, parts)
                }
                Err(e) => {
                    parts.sheet.fail(&worded(&e));
                    parts.bar.set_fraction(0.0);
                    parts.words.set_text("");
                    parts.start.set_sensitive(true);
                    for widget in &parts.form {
                        widget.set_sensitive(true);
                    }
                }
            }
        },
    );
}

/// Under the form, beside the sheet's failure line: the sheet grows with
/// it, where its scrolling content would keep its first height.
fn below_form(sheet: &Sheet, widget: &impl IsA<gtk::Widget>) {
    if let Some(body) = sheet.failure.parent() {
        widget.insert_before(&body, Some(&sheet.failure));
    }
}

fn imported(app: &Rc<App>, machine: &str, name: &str, notes: &[String], parts: &ImportParts) {
    parts.bar.set_fraction(1.0);
    parts
        .words
        .set_text(&format!("“{name}” is on the hub now."));
    for note in notes {
        below_form(
            &parts.sheet,
            &widgets::text(&hub::sentence(note), &["body"]),
        );
    }
    parts.start.set_visible(false);
    let open = widgets::pill("Open", Pill::Primary);
    let (weak, dialog, bot) = (
        Rc::downgrade(app),
        parts.sheet.dialog.clone(),
        BotRef {
            machine: machine.to_owned(),
            bot: name.to_owned(),
        },
    );
    open.connect_clicked(move |_| {
        if let Some(app) = weak.upgrade() {
            app.select_bot(bot.clone());
        }
        dialog.close();
    });
    parts.close.set_label("Close");
    parts.sheet.actions.append(&open);
}

/// The archive asks for what only the user can vouch for: says what, and
/// sends it again with the user's word if they give it.
fn ask_trust(
    app: &Rc<App>,
    machine: String,
    path: PathBuf,
    choices: ImportChoices,
    reasons: Vec<String>,
    parts: ImportParts,
) {
    parts.bar.set_fraction(0.0);
    parts.words.set_text("");
    let question = widgets::card();
    question.append(&widgets::card_title(
        "This bot asks for more than a bot usually may",
        "Import it only if you trust where the archive comes from",
    ));
    for reason in &reasons {
        question.append(&widgets::text(&hub::sentence(reason), &["body"]));
    }
    // The question in the form's place, where the sheet has room for it.
    parts.sheet.content.set_visible(false);
    below_form(&parts.sheet, &question);
    parts.start.set_visible(false);
    let trust = widgets::pill("Trust and import", Pill::Primary);
    parts.sheet.actions.append(&trust);
    let weak = Rc::downgrade(app);
    trust.connect_clicked(move |trust| {
        let Some(app) = weak.upgrade() else { return };
        trust.set_visible(false);
        question.set_visible(false);
        parts.sheet.content.set_visible(true);
        let choices = ImportChoices {
            trust: true,
            ..choices.clone()
        };
        let parts = ImportParts {
            start: trust.clone(),
            ..parts.clone()
        };
        send(&app, machine.clone(), path.clone(), choices, parts);
    });
}

// MARK: - Memory and USER.md

/// A plain text file on the hub, read and written whole: what a bot
/// remembers, or what every bot on a hub is told about the user.
fn notes_sheet(
    app: &Rc<App>,
    machine: &str,
    title: &str,
    message: &str,
    read: Command,
    write: impl Fn(String) -> Command + 'static,
) {
    let sheet = Rc::new(Sheet::new(title, message, 560));
    let (area, view) = widgets::text_area("", 320);
    view.set_monospace(true);
    view.set_sensitive(false);
    let loading = widgets::loading_line("Reading");
    sheet.content.append(&loading);
    sheet.content.append(&area);
    sheet.cancel("Cancel");
    let save = widgets::pill("Save", Pill::Primary);
    save.set_sensitive(false);
    sheet.actions.append(&save);
    let control = app
        .state
        .borrow()
        .machine(machine)
        .is_some_and(|m| m.control);
    let (held, shown, button) = (sheet.clone(), view.clone(), save.clone());
    app.call(machine, read, move |_, answer| {
        loading.set_visible(false);
        match answer {
            Ok(ServerMessage::Text { text, .. }) => {
                shown.buffer().set_text(&text);
                shown.set_sensitive(true);
                shown.set_editable(control);
                button.set_sensitive(control);
                if !control {
                    held.fail("This device is paired read-only.");
                }
                shown.grab_focus();
            }
            Ok(_) => held.fail("The hub answered with something else."),
            Err(why) => held.fail(&why),
        }
    });
    let (weak, id, held) = (Rc::downgrade(app), machine.to_owned(), sheet.clone());
    save.connect_clicked(move |save| {
        let Some(app) = weak.upgrade() else { return };
        save.set_sensitive(false);
        let (sheet, button) = (held.clone(), save.clone());
        app.call(
            &id,
            write(widgets::text_of(&view)),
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

pub fn memory(app: &Rc<App>, bot: BotRef) {
    let title = app
        .state
        .borrow()
        .machine(&bot.machine)
        .and_then(|m| m.bot(&bot.bot))
        .map(|b| b.title.clone())
        .unwrap_or_else(|| bot.bot.clone());
    let name = bot.bot.clone();
    notes_sheet(
        app,
        &bot.machine,
        &format!("What “{title}” remembers"),
        "The bot writes this itself, and reads it at the start of every conversation. A change reaches it with its next conversation or message.",
        Command::Memory {
            bot: bot.bot.clone(),
        },
        move |text| Command::SetMemory {
            bot: name.clone(),
            text,
        },
    );
}

pub fn user_notes(app: &Rc<App>, machine: &str) {
    let name = app
        .state
        .borrow()
        .machine(machine)
        .map(|m| m.name())
        .unwrap_or_default();
    notes_sheet(
        app,
        machine,
        "About you",
        &format!(
            "What every bot on “{name}” is told about you: your name, how you like to be answered, what you work on."
        ),
        Command::UserNotes,
        |text| Command::SetUserNotes { text },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A hub that keeps what it was asked, and lets the test stop the
    /// transfer when it is asked for the piece `stop_at`.
    struct Hub {
        asked: Vec<&'static str>,
        stop: Arc<Stop>,
        stop_at: usize,
        /// Whether stopping was refused, by the time it was tried.
        refused: Option<bool>,
    }

    impl Transport for &mut Hub {
        async fn exchange(
            &mut self,
            command: Command,
            _: Option<Vec<u8>>,
        ) -> mphant_client::Result<Answer> {
            let id = 1;
            let (name, answer, data) = match command {
                Command::Upload { bytes } => (
                    "upload",
                    ServerMessage::Transfer {
                        id,
                        transfer: 7,
                        bytes,
                    },
                    Vec::new(),
                ),
                Command::ExportBot { .. } => (
                    "export",
                    ServerMessage::Transfer {
                        id,
                        transfer: 7,
                        bytes: 3 * 1000,
                    },
                    Vec::new(),
                ),
                Command::Push { .. } => {
                    ("push", ServerMessage::Done { id, notice: None }, Vec::new())
                }
                Command::Pull { .. } => (
                    "pull",
                    ServerMessage::Chunk { id, bytes: 1000 },
                    vec![1; 1000],
                ),
                Command::ImportBot { .. } => (
                    "import",
                    ServerMessage::Imported {
                        id,
                        bot: "pal".into(),
                        notes: Vec::new(),
                    },
                    Vec::new(),
                ),
                Command::EndTransfer { .. } => {
                    ("end", ServerMessage::Done { id, notice: None }, Vec::new())
                }
                other => panic!("{other:?}"),
            };
            self.asked.push(name);
            if self.asked.len() == self.stop_at {
                self.refused = Some(!self.stop.stop());
                if !self.refused.unwrap() {
                    // The answer is on the way when the user cancels.
                    std::future::pending::<()>().await;
                }
            }
            Ok((answer, data))
        }
    }

    fn fake_hub(stop_at: usize) -> (Hub, Arc<Stop>) {
        let stop = Arc::new(Stop::default());
        let hub = Hub {
            asked: Vec::new(),
            stop: stop.clone(),
            stop_at,
            refused: None,
        };
        (hub, stop)
    }

    fn scratch(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mphant-linux-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[tokio::test]
    async fn a_cancelled_upload_never_becomes_a_bot() {
        let dir = scratch("upload");
        let archive = dir.join("pal.zip");
        std::fs::write(&archive, vec![0; 3 * mphant_protocol::TRANSFER_CHUNK_BYTES]).unwrap();
        // Cancelled while the second piece is on the way.
        let (mut fake, stop) = fake_hub(3);
        let mut hub = Stoppable {
            hub: &mut fake,
            stop,
        };
        let imported =
            mphant_client::import_bot(&mut hub, &archive, ImportChoices::default(), &mut |_, _| {})
                .await;
        assert!(imported.is_err());
        assert_eq!(fake.asked, ["upload", "push", "push", "end"]);
        assert_eq!(fake.refused, Some(false));

        // Once the hub makes the bot, Cancel cannot stop it.
        let (mut fake, stop) = fake_hub(5);
        let mut hub = Stoppable {
            hub: &mut fake,
            stop: stop.clone(),
        };
        let imported =
            mphant_client::import_bot(&mut hub, &archive, ImportChoices::default(), &mut |_, _| {})
                .await;
        assert!(matches!(imported, Ok(Imported::Bot { .. })));
        assert_eq!(
            fake.asked,
            ["upload", "push", "push", "push", "import", "end"]
        );
        assert_eq!(fake.refused, Some(true));
        assert!(!stop.stopped());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn a_cancelled_download_leaves_no_file() {
        let dir = scratch("download");
        let to = dir.join("pal.zip");
        let (mut fake, stop) = fake_hub(3);
        let mut hub = Stoppable {
            hub: &mut fake,
            stop,
        };
        let exported = mphant_client::export_bot(&mut hub, "pal", &to, &mut |_, _| {}).await;
        assert!(exported.is_err());
        assert_eq!(fake.asked, ["export", "pull", "pull", "end"]);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
