//! What the desk asks of the app, and commands to the hubs.

use std::fs::File;
use std::io::{self, Write};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use mphant_client::diagnostics::{Diagnosis, HubLink, Problem};
use mphant_client::usage::MachineUsage;
use mphant_client::{Client, Refusal};
use mphant_desk::trouble::Trouble;
use mphant_desk::{
    AgentCommand, Choice, ChoiceKind, Conversation, Effect, Folder, Found, Harness, HarnessState,
    Model, PageAct, Question, QuestionKind, SessionRef, SetUpStep, StartOptions, StepDetail,
    Subagent, SubagentStatus, Text, TextLine, Unsent, View, WindowId, palette,
};
use mphant_protocol::{
    AgentAccount, Command, FileBody, MAX_TRANSFER_BYTES, NewSession, NewWorktree, ServerMessage,
    Viewport,
};

use super::windows::is_picture;
use super::{App, SettingsPage};
use crate::l10n::{japanese, tr};
use crate::settings::devices;
use crate::{config, host, hub, import, model, texts, usage};

/// How many results a search asks for.
const FOUND: u32 = 200;
/// How many earlier conversations of a machine are listed.
const CONVERSATIONS: u32 = 300;
/// How many of them a search for what was said in them asks for.
const SAID: u32 = 50;

/// There is no login that leads to the machine.
fn not_connected() -> &'static str {
    tr(
        "Connect the machine again: Settings › Devices.",
        "マシンをもう一度接続してください: 設定 › デバイス",
    )
}

/// Writes a file into the user's downloads, under a name nothing has there yet.
fn save(name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    let folder = glib::user_special_dir(glib::UserDirectory::Downloads);
    let folder = folder.unwrap_or_else(glib::home_dir);
    let (stem, ending) = match name.rsplit_once('.') {
        Some((stem, ending)) if !stem.is_empty() => (stem, format!(".{ending}")),
        _ => (name, String::new()),
    };
    let mut count = 0;
    loop {
        let name = match count {
            0 => name.to_owned(),
            count => format!("{stem} ({count}){ending}"),
        };
        let path = folder.join(name);
        match File::create_new(&path) {
            Ok(mut file) => return file.write_all(bytes).map(|()| path),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => count += 1,
            Err(e) => return Err(e),
        }
    }
}

/// A message that files are uploaded for: they belong to it wherever it is
/// once they are there.
#[derive(Clone)]
struct Message {
    /// [`mphant_desk::Composer::draft`].
    draft: u64,
    /// Of the machine its agent is on.
    client: Arc<Client>,
}

impl App {
    /// Sends a command to a machine's hub; `done` gets the answer, or the
    /// refusal or failure in words for the user.
    pub fn call(
        self: &Rc<Self>,
        machine: &str,
        command: Command,
        done: impl FnOnce(&Rc<App>, Result<ServerMessage, String>) + 'static,
    ) {
        let client = self
            .state
            .borrow()
            .machine(machine)
            .and_then(|m| m.client.clone());
        let Some(client) = client else {
            done(self, Err(not_connected().to_owned()));
            return;
        };
        let task = self.rt.spawn(async move { client.call(command).await });
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let answer = match task.await {
                Ok(Ok(ServerMessage::Failed { message, why, .. })) => {
                    Err(hub::refused(&Refusal { message, why }))
                }
                Ok(Ok(answer)) => Ok(answer),
                Ok(Err(e)) => Err(hub::message(&e)),
                Err(e) => Err(hub::other(e)),
            };
            if let Some(app) = weak.upgrade() {
                done(&app, answer);
            }
        });
    }

    /// A command whose failure is said in the status line.
    pub(super) fn report(self: &Rc<Self>, machine: &str, command: Command) {
        self.call(machine, command, |app, answer| {
            if let Err(why) = answer {
                app.say(&why, true);
            }
        });
    }

    /// The same for what the agent of a session has to take.
    fn report_agent(self: &Rc<Self>, session: SessionRef, command: Command) {
        let machine = session.machine.clone();
        self.call(&machine, command, move |app, answer| {
            if let Err(why) = answer {
                app.desk.borrow_mut().agent_refused(&session, &why);
                app.changed();
            }
        });
    }

    pub(super) fn carry_out(self: &Rc<Self>, effect: Effect) {
        match effect {
            Effect::Pass { window, events } => self.pass(window, &events),
            Effect::Retype { events } => self.retype(&events),
            Effect::Drop { events } => self.drop_keys(&events),
            Effect::Start {
                window,
                machine,
                cwd,
                harness,
                vim,
                model,
                effort,
                resume,
                worktree,
                was,
            } => {
                let new = NewSession {
                    cwd,
                    harness,
                    model,
                    effort,
                    vim,
                    resume,
                    worktree: worktree.map(|tree| NewWorktree {
                        branch: tree.branch,
                        again: tree.again,
                    }),
                    was,
                    ..NewSession::default()
                };
                self.start(window, machine, new);
            }
            Effect::SetModel {
                session,
                model,
                effort,
            } => {
                let command = Command::SetModel {
                    session: session.session.clone(),
                    model,
                    effort,
                };
                self.report_agent(session, command);
            }
            Effect::TakeAlong { draft, session } => self.take_along(draft, session),
            Effect::ListConversations { machine } => self.list_conversations(machine),
            Effect::FindConversations {
                ask,
                machine,
                query,
            } => self.find_conversations(ask, machine, query),
            Effect::SetUpAgent {
                window,
                machine,
                harness,
                step,
            } => {
                let command = Command::SetUpAgent {
                    harness,
                    step: match step {
                        SetUpStep::Install => mphant_protocol::SetUpStep::Install,
                        SetUpStep::SignIn => mphant_protocol::SetUpStep::SignIn,
                    },
                    viewport: self.viewport(window, false),
                };
                self.open_in(window, machine, command);
            }
            Effect::Close(session) => self.close(session, false),
            Effect::CloseAndRemove(session) => self.close(session, true),
            Effect::Rename { session, name } => {
                let command = Command::RenameSession {
                    session: session.session,
                    name,
                };
                self.report(&session.machine, command);
            }
            Effect::Pin {
                session: SessionRef { machine, session },
                on,
            } => {
                self.report(&machine, Command::PinSession { session, on });
            }
            Effect::Load { window, view } => self.load(window, view),
            Effect::Save { session, path } => self.save_file(session, path),
            Effect::Reconnect { machine } => {
                let state = self.state.borrow();
                let machine = state.machine(&machine);
                if let Some(client) = machine.and_then(|m| m.client.as_ref()) {
                    client.reconnect();
                }
            }
            Effect::Freeze { window } => {
                if let Some(pane) = self.session_pane(window) {
                    let (lines, line) = pane.terminal().text();
                    let lines = lines
                        .into_iter()
                        .map(|text| TextLine {
                            text,
                            ..TextLine::default()
                        })
                        .collect();
                    let text = Text { lines, line };
                    let response = self.desk.borrow_mut().set_text(window, text);
                    self.respond(response);
                }
            }
            Effect::Scroll { window, by } => {
                if let Some(conversation) = self.conversation(window) {
                    conversation.scroll(by);
                }
            }
            Effect::ScrollCard { window, by } => self.scroll_card(window, by),
            Effect::Reveal { window, seq } => {
                if let Some(conversation) = self.conversation(window) {
                    conversation.reveal(seq);
                }
            }
            Effect::ListFolders { machine, path } => self.list_folders(machine, path),
            Effect::FindFolders {
                ask,
                machine,
                query,
            } => self.find_folders(ask, &machine, query),
            Effect::Find {
                ask,
                session,
                text,
                query,
            } => self.find(ask, session, text, query),
            Effect::Send { session, text } => self.send(&session, text),
            Effect::TakeBack { session, key } => {
                let state = self.state.borrow();
                let machine = state.machine(&session.machine);
                if let Some(client) = machine.and_then(|m| m.client.clone()) {
                    self.rt
                        .spawn(async move { client.cancel_prompt(key).await });
                }
            }
            Effect::Stop(SessionRef { machine, session }) => {
                self.report(&machine, Command::Stop { session });
            }
            Effect::Press { session, keys } => {
                let command = Command::Keys {
                    session: session.session.clone(),
                    keys,
                };
                self.report_agent(session, command);
            }
            Effect::Answer {
                session,
                seen,
                keys,
                text,
            } => {
                let command = Command::Answer {
                    session: session.session.clone(),
                    seen,
                    keys,
                    text,
                };
                self.ask_question(session, command);
            }
            Effect::LoadStep { session, seq } => self.load_step(session, seq),
            Effect::AskQuestion(session) => {
                let command = Command::Question {
                    session: session.session.clone(),
                };
                self.ask_question(session, command);
            }
            Effect::AskSubagents(session) => self.ask_subagents(session),
            Effect::AskCommands(session) => self.ask_commands(session),
            Effect::Attach { window } => self.choose_files(window),
            Effect::Copy(text) => self.window.clipboard().set_text(&text),
            Effect::OpenLink(link) => {
                crate::widgets::open_link(&link, Some(self.window.upcast_ref()));
            }
            Effect::Page { page, act } => self.work_page(page, act),
            Effect::AskPages { machine, session } => self.ask_pages(machine, session),
            Effect::OpenConfig => self.open_config(),
            Effect::WriteConfig(text) => {
                let done = config::write(&text);
                self.written.replace(done.is_ok().then_some(text));
                if let Err(e) = done {
                    hub::system(&e);
                    let why = tr(
                        "Make config.toml writable, and set it again",
                        "config.toml を書き込み可能にして、もう一度設定してください",
                    );
                    self.say(why, true);
                }
                self.use_config();
            }
            Effect::Dress => self.dress(),
            Effect::WriteTheme(theme) => {
                if let Err(e) = config::write_theme(&theme) {
                    hub::system(&e);
                    let why = tr(
                        "Make the folder themes beside config.toml writable, and import again",
                        "config.toml の隣の themes フォルダを書き込み可能にして、もう一度取り込んでください",
                    );
                    self.say(why, true);
                }
            }
            Effect::RemoveTheme(name) => {
                // It may be gone already.
                let _ = config::remove_theme(&name);
            }
            Effect::FindImports => self.find_imports(),
            Effect::ChooseImport => self.choose_import(),
            Effect::ReadImport(file) => self.read_import(file),
            Effect::ShowImport => self.open_settings(SettingsPage::Import),
            Effect::Welcome => self.show_welcome(),
            Effect::Settings => {
                // The sheet with the code leads here only for how it is reached.
                let shown = self.shown.borrow();
                let page = match shown.as_ref().and_then(|shown| shown.sheet.as_ref()) {
                    Some(mphant_desk::Sheet::Invite(_)) => SettingsPage::Reach,
                    _ => SettingsPage::General,
                };
                drop(shown);
                self.open_settings(page);
            }
            Effect::Invite {
                ask,
                machine,
                control,
            } => self.invite(ask, machine, control),
            Effect::CloseInvite { machine, ticket } => self.close_invite(&machine, ticket),
            Effect::Introduce {
                machine,
                ticket,
                control,
                machines,
            } => self.introduce(machine, ticket, control, machines),
            Effect::FindMachines => self.find_machines(),
            Effect::Ask { ask, peer } => self.ask(ask, &peer),
            Effect::SshAdd { ask, host } => self.ssh_add(ask, host),
            Effect::Paste { ask, link } => self.paste_link(ask, link),
            Effect::LetJoin { machine, ticket } => self.let_join(machine, ticket),
            Effect::Join { number } => self.join(number, true),
            Effect::DeclineJoin { number } => self.join(number, false),
            Effect::Share { machine_id } => self.share(&machine_id),
            Effect::KeepHere { machine_id } => self.keep_here(&machine_id),
            Effect::StartOver => self.start_over(),
            Effect::AcceptAsk { ask, how } => self.accept_ask(ask, how),
            Effect::CancelAdd { ask } => self.cancel_add(ask),
            // Linux lets every app onto the network.
            Effect::NetworkSettings => {}
            // Which command it is was said when the need for it was.
            Effect::RunInTerminal {
                ask,
                window,
                machine,
                ..
            } => self.run_in_terminal(ask, window, machine),
            Effect::AnswerAsk {
                machine,
                id,
                answer,
            } => self.answer_ask(&machine, id, answer),
            Effect::Quit => self.window.close(),
        }
    }

    fn close(self: &Rc<Self>, session: SessionRef, remove_worktree: bool) {
        let command = Command::CloseSession {
            session: session.session.clone(),
            remove_worktree,
        };
        let machine = session.machine.clone();
        self.call(&machine, command, move |app, answer| {
            if let Err(why) = answer {
                app.desk.borrow_mut().not_ended(&session, &why);
                app.changed();
            }
        });
    }

    fn start(self: &Rc<Self>, window: WindowId, machine: String, new: NewSession) {
        let chat = new.harness.is_some() && self.desk.borrow().options().chat;
        let command = Command::NewSession(NewSession {
            viewport: self.viewport(window, chat),
            ..new
        });
        self.starts.borrow_mut().insert(window, machine.clone());
        self.open_in(window, machine, command);
    }

    /// The size a terminal gets in a window, behind a conversation or alone.
    fn viewport(&self, window: WindowId, chat: bool) -> Option<Viewport> {
        // Nobody sees it behind its conversation.
        if chat {
            return Some(self.viewport_of(mphant_term::Size::unseen(None)));
        }
        let frame = self
            .desk
            .borrow()
            .shown()
            .windows
            .iter()
            .find(|w| w.id == window)
            .map(|w| w.frame);
        frame.map(|frame| {
            let size = self.terminal_size(frame.width as i32, frame.height as i32, false);
            self.viewport_of(size)
        })
    }

    pub(super) fn viewport_of(&self, size: mphant_term::Size) -> Viewport {
        Viewport {
            cols: size.cols,
            rows: size.rows,
            dark: palette::palette(&self.colors.borrow()).dark,
        }
    }

    /// Runs a command that opens a session, which the window then shows.
    fn open_in(self: &Rc<Self>, window: WindowId, machine: String, command: Command) {
        let of = machine.clone();
        self.call(&machine, command, move |app, answer| {
            app.starts.borrow_mut().remove(&window);
            match answer {
                Ok(ServerMessage::SessionOpened { session, .. }) => {
                    let session = SessionRef {
                        machine: of,
                        session,
                    };
                    app.desk.borrow_mut().opened(window, session);
                }
                Ok(_) => {}
                Err(why) => {
                    let response = app.desk.borrow_mut().failed(window, &why);
                    app.respond(response);
                }
            }
            app.changed();
        });
    }

    /// Writes a conversation down on its machine, for the message to the
    /// agent that starts.
    fn take_along(self: &Rc<Self>, draft: u64, session: SessionRef) {
        let command = Command::WriteConversation {
            session: session.session,
        };
        self.call(&session.machine, command, move |app, answer| {
            match answer {
                Ok(ServerMessage::Uploaded { path, .. }) => {
                    app.desk.borrow_mut().took_along(draft, &path);
                }
                Ok(_) => {}
                Err(why) => app.desk.borrow_mut().say(&why, true),
            }
            app.changed();
        });
    }

    fn find_conversations(self: &Rc<Self>, ask: u32, machine: String, query: String) {
        let command = Command::FindConversations { query, limit: SAID };
        let of = machine.clone();
        self.call(&machine, command, move |app, answer| {
            let found = match answer {
                Ok(ServerMessage::FoundConversations {
                    found, truncated, ..
                }) => {
                    let found = found.into_iter().map(|one| mphant_desk::FoundConversation {
                        conversation: conversation(one.conversation),
                        text: one.text,
                        by_user: one.role == mphant_protocol::Role::User,
                    });
                    Some(mphant_desk::FoundConversations {
                        found: found.collect(),
                        truncated,
                    })
                }
                _ => None,
            };
            let mut desk = app.desk.borrow_mut();
            desk.set_found_conversations(ask, &of, found);
            drop(desk);
            app.changed();
        });
    }

    fn list_conversations(self: &Rc<Self>, machine: String) {
        let command = Command::Conversations {
            limit: CONVERSATIONS,
        };
        let of = machine.clone();
        self.call(&machine, command, move |app, answer| {
            // A hub of an earlier version knows of none.
            let conversations = match answer {
                Ok(ServerMessage::Conversations { conversations, .. }) => conversations,
                _ => Vec::new(),
            };
            let conversations = conversations.into_iter().map(conversation).collect();
            app.desk.borrow_mut().set_conversations(&of, conversations);
            app.changed();
        });
    }

    /// Hands a message to the machine's connection, which sends it now or once
    /// the machine is there again.
    fn send(&self, session: &SessionRef, text: String) {
        let state = self.state.borrow();
        let machine = state.machine(&session.machine);
        let client = machine.and_then(|m| Some((m.client.clone()?, m.generation)));
        let mut desk = self.desk.borrow_mut();
        let Some((client, generation)) = client else {
            let reason = not_connected().to_owned();
            desk.returned(session, &[], Some(Unsent::Refused { reason }));
            return;
        };
        let sink = hub::Prompts {
            session: session.session.clone(),
            forward: hub::Forward {
                machine: session.machine.clone(),
                generation,
                events: self.events.clone(),
            },
        };
        let key = client.send_prompt(session.session.clone(), text, Arc::new(sink));
        desk.sent(session, key);
    }

    /// Runs a command that says what the agent asks now, or that it asks
    /// nothing any more.
    fn ask_question(self: &Rc<Self>, session: SessionRef, command: Command) {
        let of = session.clone();
        self.call(&session.machine, command, move |app, answer| {
            let question = match answer {
                Ok(ServerMessage::Question { question, .. }) => question,
                // The answer was given.
                Ok(_) => None,
                Err(why) => {
                    app.desk.borrow_mut().agent_refused(&of, &why);
                    None
                }
            };
            app.desk.borrow_mut().set_question(&of, question.map(asked));
            app.changed();
        });
    }

    /// Reads what went into a step and what came out.
    fn load_step(self: &Rc<Self>, session: SessionRef, seq: u64) {
        let command = Command::StepDetail {
            session: session.session.clone(),
            seq,
        };
        let of = session.clone();
        self.call(&session.machine, command, move |app, answer| {
            let detail = match answer {
                Ok(ServerMessage::StepDetail {
                    input, output, cut, ..
                }) => Some(StepDetail { input, output, cut }),
                _ => None,
            };
            app.desk.borrow_mut().set_step_detail(&of, seq, detail);
            app.changed();
        });
    }

    fn ask_subagents(self: &Rc<Self>, session: SessionRef) {
        let command = Command::Subagents {
            session: session.session.clone(),
        };
        let of = session.clone();
        self.call(&session.machine, command, move |app, answer| {
            let subagents = match answer {
                Ok(ServerMessage::Subagents { subagents, .. }) => {
                    Some(subagents.into_iter().map(subagent).collect())
                }
                _ => None,
            };
            let response = app.desk.borrow_mut().set_subagents(&of, subagents);
            app.respond(response);
        });
    }

    /// There is no web view here yet: the browser shows the page.
    fn work_page(self: &Rc<Self>, page: u64, act: PageAct) {
        match act {
            PageAct::Load { .. } => {
                let text = tr("Open in the browser: gx", "ブラウザで開く: gx");
                let response = self.desk.borrow_mut().page_failed(page, Some(text));
                self.respond(response);
            }
            PageAct::Browse => {
                let shown = self.desk.borrow().shown();
                let mut pages = shown.windows.into_iter().filter_map(|window| window.page);
                if let Some(page) = pages.find(|one| one.number == page) {
                    crate::widgets::open_link(&page.link, Some(self.window.upcast_ref()));
                }
            }
            _ => {}
        }
    }

    fn ask_pages(self: &Rc<Self>, machine: String, session: Option<String>) {
        let command = Command::Pages {
            session: session.clone(),
            known: false,
        };
        let of = machine.clone();
        self.call(&machine, command, move |app, answer| {
            let pages = match answer {
                Ok(ServerMessage::Pages { pages, .. }) => pages,
                _ => Vec::new(),
            };
            let mut desk = app.desk.borrow_mut();
            desk.set_pages(&of, session.as_deref(), pages);
            drop(desk);
            app.changed();
        });
    }

    fn ask_commands(self: &Rc<Self>, session: SessionRef) {
        let command = Command::AgentCommands {
            session: session.session.clone(),
        };
        let of = session.clone();
        self.call(&session.machine, command, move |app, answer| {
            let commands = match answer {
                Ok(ServerMessage::AgentCommands { commands, .. }) => commands,
                _ => Vec::new(),
            };
            let commands = commands
                .into_iter()
                .map(|command| AgentCommand {
                    name: command.name,
                    detail: command.detail,
                })
                .collect();
            app.desk.borrow_mut().set_agent_commands(&of, commands);
            app.changed();
        });
    }

    /// The composer's text or cursor changed. The answer may change them
    /// again, which the field takes only once it is through with this
    /// change; before the next key.
    pub(super) fn written(self: &Rc<Self>, window: WindowId, text: &str, cursor: u32) {
        let (weak, text) = (Rc::downgrade(self), text.to_owned());
        glib::idle_add_local_full(glib::Priority::HIGH, move || {
            if let Some(app) = weak.upgrade() {
                let response = app.desk.borrow_mut().written(window, &text, cursor);
                app.respond(response);
            }
            glib::ControlFlow::Break
        });
    }

    /// The message that is written in a window now.
    fn message(&self, window: WindowId) -> Option<Message> {
        let shown = self.desk.borrow().shown();
        let window = shown.windows.iter().find(|w| w.id == window)?;
        let draft = window.composer.as_ref()?.draft;
        let starts = self.starts.borrow();
        let machine = match &window.view {
            View::Session { session, .. } => &session.machine,
            _ => starts.get(&window.id)?,
        };
        let client = self.state.borrow().machine(machine)?.client.clone()?;
        Some(Message { draft, client })
    }

    /// Looks for what other terminals are set to.
    pub(super) fn find_imports(self: &Rc<Self>) {
        let found = self.rt.spawn_blocking(import::find);
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            if let (Ok(all), Some(app)) = (found.await, weak.upgrade()) {
                let response = app.desk.borrow_mut().set_imports(all);
                app.respond(response);
            }
        });
    }

    fn choose_import(self: &Rc<Self>) {
        let dialog = gtk::FileDialog::builder()
            .title(tr(
                "Choose a theme, or the configuration of a terminal",
                "テーマか、ターミナルの設定ファイルを選択",
            ))
            .accept_label(tr("Choose", "選択"))
            .build();
        let weak = Rc::downgrade(self);
        dialog.open(Some(&self.window), gio::Cancellable::NONE, move |chosen| {
            let path = chosen.ok().and_then(|file| file.path());
            if let (Some(app), Some(path)) = (weak.upgrade(), path) {
                app.read_import(host::shorten(&path));
            }
        });
    }

    fn read_import(self: &Rc<Self>, file: String) {
        let path = host::expand(&file);
        let read = self.rt.spawn_blocking(move || import::open(&path));
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            if let (Ok(import), Some(app)) = (read.await, weak.upgrade()) {
                let response = app.desk.borrow_mut().offer_import(&file, import);
                app.respond(response);
            }
        });
    }

    fn choose_files(self: &Rc<Self>, window: WindowId) {
        let Some(message) = self.message(window) else {
            return;
        };
        let dialog = gtk::FileDialog::builder()
            .title(tr("Attach files", "ファイルを添付"))
            .accept_label(tr("Attach", "添付"))
            .build();
        let weak = Rc::downgrade(self);
        dialog.open_multiple(Some(&self.window), gio::Cancellable::NONE, move |chosen| {
            if let (Some(app), Ok(files)) = (weak.upgrade(), chosen) {
                let files = files.iter::<gio::File>().filter_map(Result::ok);
                app.attach_files(&message, files);
            }
        });
    }

    /// Files of this computer for the message in a window.
    pub(super) fn give_files(self: &Rc<Self>, window: WindowId, files: Vec<gio::File>) {
        if let Some(message) = self.message(window) {
            self.attach_files(&message, files);
        }
    }

    fn attach_files(
        self: &Rc<Self>,
        message: &Message,
        files: impl IntoIterator<Item = gio::File>,
    ) {
        for file in files {
            let name = file
                .basename()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            let (weak, message) = (Rc::downgrade(self), message.clone());
            glib::spawn_future_local(async move {
                let read = file.load_contents_future().await;
                let Some(app) = weak.upgrade() else { return };
                match read {
                    Ok((bytes, _)) => app.upload(message, name, bytes.to_vec()),
                    Err(e) => app.say(&format!("{name}: {}", hub::other(e.message())), true),
                }
            });
        }
    }

    /// A picture that is no file, as a screenshot is pasted.
    pub(super) fn give_picture(self: &Rc<Self>, window: WindowId, picture: gdk::Texture) {
        let Some(message) = self.message(window) else {
            return;
        };
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            // A large one takes long to write.
            let png = gio::spawn_blocking(move || picture.save_to_png_bytes().to_vec()).await;
            if let (Some(app), Ok(png)) = (weak.upgrade(), png) {
                let name = tr("picture.png", "画像.png").to_owned();
                app.upload(message, name, png);
            }
        });
    }

    /// Puts a file that goes with a message on the machine of its session,
    /// for the agent to read.
    fn upload(self: &Rc<Self>, message: Message, name: String, data: Vec<u8>) {
        let Message { draft, client } = message;
        let size = data.len() as u64;
        let task = self.rt.spawn({
            let name = name.clone();
            async move { client.upload(name, data).await }
        });
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let uploaded = match task.await {
                Ok(Ok(uploaded)) => uploaded.map_err(|why| hub::refused(&why)),
                Ok(Err(e)) => Err(hub::message(&e)),
                Err(e) => Err(hub::other(e)),
            };
            let Some(app) = weak.upgrade() else { return };
            match uploaded {
                Ok(path) => {
                    let mut desk = app.desk.borrow_mut();
                    desk.attached(draft, &name, &path, size);
                }
                Err(why) => app.desk.borrow_mut().say(&why, true),
            }
            app.changed();
        });
    }

    /// Brings a file of a session here; `read` makes of it what is needed, not
    /// on the main loop.
    fn download<T: Send + 'static>(
        self: &Rc<Self>,
        session: &SessionRef,
        path: String,
        read: impl FnOnce(Vec<u8>) -> Result<T, String> + Send + 'static,
        done: impl FnOnce(&Rc<App>, Result<T, String>) + 'static,
    ) {
        let state = self.state.borrow();
        let machine = state.machine(&session.machine);
        let Some(client) = machine.and_then(|m| m.client.clone()) else {
            drop(state);
            return done(self, Err(not_connected().to_owned()));
        };
        let session = session.session.clone();
        let task = self.rt.spawn(async move {
            match client.download(session, path).await {
                Ok(Ok(bytes)) => read(bytes),
                Ok(Err(why)) => Err(hub::refused(&why)),
                Err(e) => Err(hub::message(&e)),
            }
        });
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let read = task.await.unwrap_or_else(|e| Err(hub::other(e)));
            if let Some(app) = weak.upgrade() {
                done(&app, read);
            }
        });
    }

    /// A file that is more than a hub sends as a text comes whole.
    fn load_whole(self: &Rc<Self>, window: WindowId, session: &SessionRef, path: String) {
        let of = path.clone();
        let read = move |bytes: Vec<u8>| {
            let size = bytes.len() as u64;
            let body = match String::from_utf8(bytes) {
                Ok(text) if !text.contains('\0') => FileBody::Text { text },
                _ => FileBody::Binary,
            };
            Ok(texts::file(&of, size, &body))
        };
        self.download(session, path, read, move |app, text| {
            let response = match text {
                Ok(text) => app.desk.borrow_mut().set_text(window, text),
                Err(why) => app.desk.borrow_mut().failed(window, &why),
            };
            app.respond(response);
            app.changed();
        });
    }

    fn save_file(self: &Rc<Self>, session: SessionRef, path: String) {
        let name = path.rsplit('/').next().unwrap_or(&path).to_owned();
        let of = name.clone();
        let write = move |bytes: Vec<u8>| save(&of, &bytes).map_err(|e| hub::system(&e));
        self.download(&session, path, write, move |app, saved| match saved {
            Ok(path) => {
                let text = tr(
                    format!("“{name}” is in your downloads"),
                    format!("「{name}」をダウンロードに保存しました"),
                );
                app.say(&text, false);
                let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(path)));
                launcher.open_containing_folder(Some(&app.window), gio::Cancellable::NONE, |_| {});
            }
            Err(why) => app.say(&format!("{name}: {why}"), true),
        });
    }

    fn load(self: &Rc<Self>, window: WindowId, view: View) {
        let (session, command) = match view {
            View::Files { session, path } => {
                let of = session.session.clone();
                (session, Command::Files { session: of, path })
            }
            View::File { session, path } if is_picture(&path) => {
                return self.load_picture(window, &session, &path);
            }
            View::File { session, path } => {
                let of = session.session.clone();
                (session, Command::ReadFile { session: of, path })
            }
            View::Diff { session, turn } => {
                let of = session.session.clone();
                (session, Command::Diff { session: of, turn })
            }
            View::Diagnosis { machine } => return self.ask_diagnosis(window, &machine),
            // Steps come with the conversation.
            View::Empty
            | View::Session { .. }
            | View::Execution { .. }
            | View::Help
            | View::Overview
            | View::Subagents { .. }
            | View::Subagent { .. }
            // It has a web view.
            | View::Page { .. } => return,
        };
        let turn = match &command {
            Command::Diff { turn, .. } => *turn,
            _ => None,
        };
        let of = session.clone();
        self.call(&session.machine, command, move |app, answer| {
            let text = match answer {
                Ok(ServerMessage::FileText {
                    path,
                    size,
                    body: FileBody::TooLarge,
                    ..
                }) if size <= MAX_TRANSFER_BYTES => return app.load_whole(window, &of, path),
                Ok(ServerMessage::Files {
                    path,
                    entries,
                    truncated,
                    ..
                }) => Ok(texts::folder(&path, &entries, truncated)),
                Ok(ServerMessage::FileText {
                    path, size, body, ..
                }) => Ok(texts::file(&path, size, &body)),
                Ok(ServerMessage::Diff { files, turns, .. }) => {
                    Ok(texts::diff(&files, &turns, turn))
                }
                Ok(_) => return,
                Err(why) => Err(why),
            };
            let response = match text {
                Ok(text) => app.desk.borrow_mut().set_text(window, text),
                Err(why) => app.desk.borrow_mut().failed(window, &why),
            };
            app.respond(response);
            app.changed();
        });
    }

    /// Shows what may be wrong with a machine, in place of the settings.
    pub fn diagnose(self: &Rc<Self>, machine: &str) {
        self.close_settings();
        let response = self.desk.borrow_mut().diagnose(machine);
        self.respond(response);
    }

    fn ask_diagnosis(self: &Rc<Self>, window: WindowId, machine: &str) {
        let (client, state) = {
            let state = self.state.borrow();
            let Some(machine) = state.machine(machine) else {
                return;
            };
            (machine.client.clone(), devices::state_of(machine))
        };
        let task = self.rt.spawn(async move {
            match client {
                Some(client) => client.diagnose().await,
                // There is no login that leads to it.
                None => {
                    let problem = Problem {
                        trouble: Trouble::Other,
                        said: state,
                    };
                    let link = HubLink {
                        problem: Some(problem.clone()),
                        ..HubLink::default()
                    };
                    Diagnosis {
                        link,
                        hub: None,
                        refused: Some(problem),
                    }
                }
            }
        });
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let (Ok(diagnosis), Some(app)) = (task.await, weak.upgrade()) else {
                return;
            };
            let line = |text: &str| TextLine {
                text: text.into(),
                ..TextLine::default()
            };
            let text = diagnosis.text(japanese());
            let lines = text.lines().map(line).collect();
            let text = Text { lines, line: 0 };
            let response = app.desk.borrow_mut().set_text(window, text);
            app.respond(response);
            app.changed();
        });
    }

    fn load_picture(self: &Rc<Self>, window: WindowId, session: &SessionRef, path: &str) {
        let weak = Rc::downgrade(self);
        let of = path.to_owned();
        self.images(session)(
            path,
            Box::new(move |picture| {
                let Some(app) = weak.upgrade() else { return };
                // Nothing to move a cursor through, in a picture.
                let text = match &picture {
                    Some(_) => Text::default(),
                    None => texts::for_other_apps(&of),
                };
                let response = app.desk.borrow_mut().set_text(window, text);
                app.respond(response);
                if let Some(picture) = picture {
                    app.set_picture(window, &picture);
                }
                app.changed();
            }),
        );
    }

    fn list_folders(self: &Rc<Self>, machine: String, path: String) {
        let command = Command::Folders { path: path.clone() };
        let of = machine.clone();
        self.call(&machine, command, move |app, answer| {
            // One that cannot be listed has none to offer; starting there
            // says why.
            let folders = match answer {
                Ok(ServerMessage::Folders { folders, .. }) => folders
                    .into_iter()
                    .map(|folder| mphant_desk::ListedFolder {
                        name: folder.name,
                        repo: folder.repo,
                    })
                    .collect(),
                _ => Vec::new(),
            };
            app.desk.borrow_mut().set_folders(&of, &path, folders);
            app.changed();
        });
    }

    fn find_folders(self: &Rc<Self>, ask: u32, machine: &str, query: String) {
        let command = Command::FindFolders {
            query,
            limit: FOUND,
        };
        self.call(machine, command, move |app, answer| {
            let found = match answer {
                Ok(ServerMessage::FoundFolders {
                    folders,
                    more,
                    closed,
                    ..
                }) => Some(mphant_desk::FoundFolders {
                    folders: folders.into_iter().map(folder).collect(),
                    more,
                    closed,
                }),
                _ => None,
            };
            let response = app.desk.borrow_mut().set_found_folders(ask, found);
            app.respond(response);
            app.changed();
        });
    }

    fn find(self: &Rc<Self>, ask: u32, session: SessionRef, text: bool, query: String) {
        let of = session.session;
        let command = if text {
            Command::FindText {
                session: of,
                query,
                limit: FOUND,
            }
        } else {
            Command::FindFiles {
                session: of,
                query,
                limit: FOUND,
            }
        };
        self.call(&session.machine, command, move |app, answer| {
            let found = match answer {
                Ok(ServerMessage::FoundFiles { files, .. }) => files
                    .into_iter()
                    .map(|path| Found {
                        path,
                        line: None,
                        text: String::new(),
                    })
                    .collect(),
                Ok(ServerMessage::FoundText { matches, .. }) => matches
                    .into_iter()
                    .map(|found| Found {
                        path: found.path,
                        line: Some(found.line),
                        text: found.text,
                    })
                    .collect(),
                Ok(_) => Vec::new(),
                Err(why) => {
                    app.desk.borrow_mut().say(&why, true);
                    Vec::new()
                }
            };
            app.desk.borrow_mut().set_found(ask, found);
            app.changed();
        });
    }

    /// Asks every machine what sessions can be started with there.
    pub fn load_start_options(self: &Rc<Self>) {
        let machines: Vec<String> = self
            .state
            .borrow()
            .machines
            .iter()
            .filter(|m| m.connected() && m.control)
            .map(|m| m.id.clone())
            .collect();
        for machine in machines {
            self.load_start_options_of(&machine);
        }
    }

    /// The hub still asks the agents, and is asked again in a moment.
    fn ask_options_again(self: &Rc<Self>, machine: &str) {
        if !self.asking.borrow_mut().insert(machine.to_owned()) {
            return;
        }
        let (weak, machine) = (Rc::downgrade(self), machine.to_owned());
        glib::timeout_add_local_once(std::time::Duration::from_secs(1), move || {
            if let Some(app) = weak.upgrade() {
                app.asking.borrow_mut().remove(&machine);
                app.load_start_options_of(&machine);
            }
        });
    }

    pub(super) fn load_start_options_of(self: &Rc<Self>, machine: &str) {
        {
            let of = machine.to_owned();
            self.call(machine, Command::StartOptions, move |app, answer| {
                let Ok(ServerMessage::StartOptions {
                    home,
                    harnesses,
                    folders,
                    more,
                    ..
                }) = answer
                else {
                    return;
                };
                if more {
                    app.ask_options_again(&of);
                }
                if let Some(machine) = app.state.borrow_mut().machine_mut(&of) {
                    machine.agents = Some(harnesses.clone());
                }
                let options = StartOptions {
                    home,
                    harnesses: harnesses.into_iter().map(harness).collect(),
                    more,
                    folders: folders.into_iter().map(folder).collect(),
                };
                app.desk.borrow_mut().set_start_options(&of, options);
                app.setup_done(&of);
                app.changed();
            });
        }
    }

    /// Asks every machine how much is left of its agents' limits, and what they
    /// paid by use today.
    pub(super) fn load_usage(self: &Rc<Self>) {
        let machines: Vec<String> = self
            .state
            .borrow()
            .machines
            .iter()
            .filter(|m| m.connected())
            .map(|m| m.id.clone())
            .collect();
        let zone = glib::TimeZone::local().identifier().to_string();
        for machine in machines {
            let of = machine.clone();
            let zone = Some(zone.clone());
            self.call(&machine, Command::Usage { zone }, move |app, answer| {
                let Ok(Ok(Ok(answer))) = answer.map(mphant_client::replies::usage) else {
                    return;
                };
                if let Some(machine) = app.state.borrow_mut().machine_mut(&of) {
                    machine.usage = Some(MachineUsage {
                        machine: of,
                        answer,
                        received_at: model::now(),
                    });
                }
                app.count_usage();
            });
        }
    }

    /// Puts together what the machines told; windows start over in between.
    pub(super) fn count_usage(self: &Rc<Self>) {
        let usage = usage::count(&self.state.borrow().machines);
        self.usage.replace(usage);
        self.changed();
    }

    pub fn open_config(self: &Rc<Self>) {
        let path = match config::ensure() {
            Ok(path) => path,
            Err(e) => {
                hub::system(&e);
                let why = tr(
                    "Make the folder of config.toml writable",
                    "config.toml のフォルダを書き込み可能にしてください",
                );
                self.say(why, true);
                return;
            }
        };
        // The file may be new, or a link to elsewhere now.
        self.watch_config();
        let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(&path)));
        let weak = Rc::downgrade(self);
        launcher.launch(Some(&self.window), gio::Cancellable::NONE, move |opened| {
            if let (Err(e), Some(app)) = (opened, weak.upgrade())
                && !e.matches(gtk::DialogError::Dismissed)
            {
                hub::other(e.message());
                let path = path.display();
                let why = tr(
                    format!("Open {path} in an editor of yours"),
                    format!("{path} をお使いのエディタで開いてください"),
                );
                app.say(&why, true);
            }
        });
    }

    /// Tells the hub that a notice was seen here.
    pub(super) fn seen_notice(self: &Rc<Self>, machine: &str, notice: u64) {
        self.call(machine, Command::SeenNotice { notice }, |_, _| {});
    }
}

fn folder(known: mphant_protocol::KnownFolder) -> Folder {
    Folder {
        path: known.path,
        used_at: known.used_at,
        repo: known.repo,
    }
}

fn conversation(kept: mphant_protocol::Conversation) -> Conversation {
    Conversation {
        agent: kept.agent,
        id: kept.id,
        title: kept.title,
        cwd: kept.cwd,
        used_at: kept.used_at,
        session: kept.session,
    }
}

/// An agent a session can be started with, as the desk takes it.
fn harness(harness: mphant_protocol::Harness) -> Harness {
    let (state, account) = match harness.account {
        _ if !harness.installed => (HarnessState::NotInstalled, None),
        AgentAccount::SignedOut => (HarnessState::SignedOut, None),
        AgentAccount::SignedIn { with } => (
            HarnessState::Ready,
            Some(with).filter(|with| !with.is_empty()),
        ),
        AgentAccount::Unknown => (HarnessState::Ready, None),
    };
    Harness {
        name: harness.name,
        title: harness.title,
        state,
        version: harness.version,
        account,
        models: harness
            .models
            .into_iter()
            .map(|model| Model {
                id: model.id,
                title: model.title,
                detail: model.detail.unwrap_or_default(),
                efforts: model.efforts,
                effort: model.default_effort,
            })
            .collect(),
        model: harness.default_model,
        effort: harness.default_effort,
        detail: harness
            .why
            .and_then(|why| why.sentence(tr(false, true)))
            .or(harness.detail),
        set_up: harness.steps.iter().find_map(|step| match step {
            mphant_protocol::SetUpStep::Install if state == HarnessState::NotInstalled => {
                Some(SetUpStep::Install)
            }
            mphant_protocol::SetUpStep::SignIn if state == HarnessState::SignedOut => {
                Some(SetUpStep::SignIn)
            }
            _ => None,
        }),
        resumes: harness.resumes,
        switches: harness.switches,
    }
}

/// One of the agents that another started, as the desk takes it.
fn subagent(one: mphant_protocol::Subagent) -> Subagent {
    use mphant_protocol::SubagentStatus as Said;
    Subagent {
        id: one.id,
        title: one.title,
        role: one.role,
        status: match one.status {
            Said::Working => SubagentStatus::Working,
            Said::Done => SubagentStatus::Done,
            Said::Failed => SubagentStatus::Failed,
            Said::Unknown => SubagentStatus::Unknown,
        },
        step: one.step.map(crate::conversation::step_of),
        started_at: one.started_at,
        ended_at: one.ended_at,
        parent: one.parent,
        chat: one.chat,
    }
}

/// What an agent asks, as the desk takes it.
fn asked(question: mphant_protocol::Question) -> Question {
    use mphant_protocol::{ChoiceKind as Picks, QuestionKind as Asks};
    Question {
        kind: match question.kind {
            Asks::Approval => QuestionKind::Approval,
            Asks::Question => QuestionKind::Question,
        },
        title: question.title,
        text: question.text,
        code: question.code,
        cut: question.cut,
        choices: question
            .choices
            .into_iter()
            .map(|choice| Choice {
                label: choice.label,
                detail: choice.detail,
                kind: match choice.kind {
                    Picks::Allow => ChoiceKind::Allow,
                    Picks::AllowMore => ChoiceKind::AllowMore,
                    Picks::Deny => ChoiceKind::Deny,
                    Picks::Pick => ChoiceKind::Pick,
                },
                keys: choice.keys,
                writes: choice.writes,
            })
            .collect(),
        seen: question.seen,
    }
}
