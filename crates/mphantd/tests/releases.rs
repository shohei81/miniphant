//! What is in this tree with what was released: today's app on the hubs people
//! have, and their `mph` on today's hub, through what a person does and through
//! updates of the machine either way. A phone gets a new version by itself and a
//! machine when somebody thinks of it, so neither can count on the other's.
//! `scripts/releases-check.sh` brings the released programs and runs this.

mod common;
#[path = "../../mphant/tests/common/pty.rs"]
#[allow(dead_code)]
mod pty;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{Home, Hub, WAIT};
use futures_util::{SinkExt, StreamExt};
use mphant_client::circle::{Circle, CircleSink, Joining, OwnDevice, Sharing};
use mphant_client::nearby::{AskError, Found, ask};
use mphant_client::replies::{Answered, Reply};
use mphant_client::{
    Client, Connection, Device, DeviceAdded, DeviceKey, Enrolled, LinkFrom, Machine, Notice,
    Observer, PromptSink, Refusal, Route, Status, Terminal, TerminalSink, Unsent, WaitingPrompt,
    WantsIn,
};
use mphant_protocol::circle::{self, Fingerprint};
use mphant_protocol::login::{Address, Invitation, Login, Reach};
use mphant_protocol::{
    AskAnswer, ChatMessage, Command as Ask, DeviceKind, FileBody, Introduced, NewSession,
    NewWorktree, PROTOCOL_VERSION, Question, Role, ServerMessage, Session, SessionStatus,
    TerminalState, Trouble, Viewport, Why, hex,
};
use mphant_term::{Screen, Size};
use mphantd::identity::Identity;
use pty::Pty;
use serde_json::Value;
use tokio::net::TcpListener;
use tokio::runtime::Handle;
use tokio::task::spawn_blocking;
use tokio::time::{sleep, timeout};
use tokio_rustls::TlsAcceptor;
use tokio_tungstenite::tungstenite::Message;

/// The folders of the releases to check, each called as its version and with its
/// `mphd` and `mph` in it.
const RELEASES: &str = "MPHANT_RELEASES";

const TODAY: &str = env!("CARGO_BIN_EXE_mphd");

/// Since when a hub can do what one before it does not know.
const PINS: u32 = 20;
const FINDS: u32 = 21;
const KEEPS_NUMBERS: u32 = 22;
const FINDS_FOLDERS: u32 = 23;
const HAS_PAGES: u32 = 24;

/// Runs `check` for every release at once, each on a thread of its own, and names
/// each it fails for. A check waits for the programs it runs: on the threads of the
/// runtime, the more releases there are, the fewer were left for the apps in here,
/// until one did not get to its handshake with a hub within ten seconds.
async fn each<F>(check: impl Fn(PathBuf) -> F)
where
    F: Future<Output = ()> + Send + 'static,
{
    let folders = std::env::var_os(RELEASES).expect("run by scripts/releases-check.sh");
    let checks: Vec<_> = std::env::split_paths(&folders)
        .map(|folder| {
            let (version, check) = (version(&folder), check(folder));
            let runtime = Handle::current();
            (version, spawn_blocking(move || runtime.block_on(check)))
        })
        .collect();
    assert!(!checks.is_empty());
    let mut failed = Vec::new();
    for (version, check) in checks {
        if let Err(error) = check.await {
            let why = match error.try_into_panic() {
                Ok(why) => match why.downcast::<String>() {
                    Ok(why) => *why,
                    Err(why) => why.downcast_ref().map_or("it panicked", |why| *why).into(),
                },
                Err(error) => error.to_string(),
            };
            failed.push(format!("{version}: {why}"));
        }
    }
    assert!(failed.is_empty(), "\n{}\n", failed.join("\n\n"));
}

fn version(folder: &Path) -> String {
    folder.file_name().unwrap().to_str().unwrap().to_owned()
}

/// As long as it takes until `is` says so, which has a limit.
async fn until(what: &str, mut is: impl FnMut() -> bool) {
    let waits = async {
        while !is() {
            sleep(Duration::from_millis(20)).await;
        }
    };
    let there = timeout(WAIT, waits).await;
    assert!(there.is_ok(), "never: {what}");
}

/// A machine whose hub is one version now and another later.
struct Studio {
    home: Home,
    hub: Option<Hub>,
    addr: String,
    /// Nobody else looks for machines nearby here.
    port: u16,
}

impl Studio {
    async fn new(test: &str, mphd: &Path) -> Self {
        // The user's home folder is called the same but for what follows a dot.
        let home = Home::new(&format!("releases-{test}").replace('.', "-"));
        // By its notes a hub tells two agents in one folder apart.
        fs::create_dir_all(home.user().join(".claude/sessions")).unwrap();
        let project = home.project();
        fs::write(project.join("file.txt"), "one\n").unwrap();
        for args in [
            &["init", "-q", "-b", "main"][..],
            &["add", "-A"],
            &["commit", "-q", "-m", "begin"],
        ] {
            let mut git = home.run(Path::new("git"));
            git.current_dir(&project)
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(args);
            assert!(git.status().unwrap().success());
        }
        fs::write(project.join("file.txt"), "one\ntwo\n").unwrap();
        let free = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let mut studio = Self {
            home,
            hub: None,
            addr: "127.0.0.1:0".into(),
            port: free.local_addr().unwrap().port(),
        };
        studio.on(mphd).await;
        studio
    }

    async fn on(&mut self, mphd: &Path) {
        let program = self.home.run(mphd);
        let hub = Hub::nearby_at(&self.home, program, &self.addr, self.port).await;
        self.addr.clone_from(&hub.addr);
        self.hub = Some(hub);
    }

    /// As a restart and an update do it.
    fn off(&mut self) {
        self.hub.take().unwrap().stop();
    }

    /// The login this `mphd` gives whoever may run it.
    fn joins(&self, mphd: &Path, name: &str) -> Login {
        let mut join = self.home.run(mphd);
        join.args(["join", "--name", name, "--kind", "computer"]);
        let said: Value = serde_json::from_str(&output(join)).unwrap();
        said["login"].as_str().unwrap().parse().unwrap()
    }

    /// The app of whoever sits here.
    fn app(&self, mphd: &Path) -> App {
        let login = self.joins(mphd, "desktop");
        let hub = Fingerprint(login.fingerprint);
        App::start("desktop", login, phone(), Some(hub))
    }

    /// Nothing that came was taken for a broken connection.
    fn understood_all(&self) {
        let log = fs::read_to_string(self.home.0.join("hub.log")).unwrap();
        assert!(!log.contains("malformed request"), "{log}");
    }
}

fn phone() -> Arc<Device> {
    Device::new(DeviceKey::generate())
}

/// What `program` prints, once it ended well.
fn output(mut program: Command) -> String {
    let Output {
        status,
        stdout,
        stderr,
    } = program.output().unwrap();
    let said = String::from_utf8_lossy(&stderr);
    assert!(status.success(), "{program:?}: {said}");
    String::from_utf8(stdout).unwrap()
}

/// What an app was told.
#[derive(Default)]
struct Heard {
    is_up: bool,
    /// On the connection there is.
    machine: Option<Machine>,
    /// Why there was none, each time.
    troubles: Vec<(Trouble, String)>,
    added: Option<DeviceAdded>,
    /// As what it is announced to those nearby.
    visible: Option<String>,
    asked: Option<WantsIn>,
    chats: BTreeMap<String, BTreeMap<u64, ChatMessage>>,
}

struct Ears(Arc<Mutex<Heard>>);

impl Observer for Ears {
    fn status_changed(&self, status: Status) {
        let mut heard = self.0.lock().unwrap();
        heard.machine = None;
        heard.is_up = matches!(status, Status::Connected);
        if let Status::Retrying(error) | Status::Stopped(error) = status {
            heard.troubles.push((error.trouble(), error.to_string()));
        }
    }
    fn machine_changed(&self, machine: Machine) {
        self.0.lock().unwrap().machine = Some(machine);
    }
    fn session_chat_message(&self, session: String, message: ChatMessage) {
        let mut heard = self.0.lock().unwrap();
        let chat = heard.chats.entry(session).or_default();
        chat.insert(message.seq, message);
    }
    fn session_chat_cleared(&self, session: String) {
        self.0.lock().unwrap().chats.remove(&session);
    }
    fn device_added(&self, added: DeviceAdded) {
        self.0.lock().unwrap().added = Some(added);
    }
    fn login_changed(&self, _: Login) {}
    fn notice(&self, _: Notice) {}
    fn notices_seen(&self, _: Vec<u64>) {}
    fn route_changed(&self, _: Route) {}
    fn introduced(&self, _: Vec<Introduced>) {}
    fn asked(&self, ask: Option<WantsIn>) {
        self.0.lock().unwrap().asked = ask;
    }
    fn let_back(&self, _: Introduced) {}
    fn visible(&self, peer: Option<String>) {
        self.0.lock().unwrap().visible = peer;
    }
}

/// Of an app that has one machine.
struct Alone;

impl CircleSink for Alone {
    fn save(&self, _: String) {}
    fn changed(&self) {}
    fn came(&self, _: Enrolled, _: Option<String>) {}
    fn gone(&self, _: Vec<Fingerprint>) {}
    fn removed(&self, _: Option<String>) {}
    fn shut_out(&self, _: Fingerprint, _: Option<String>) {}
    fn asks_to_join(&self, _: Joining) {}
}

/// What becomes of one prompt.
#[derive(Default)]
struct Slip(Mutex<Fate>);

#[derive(Default)]
enum Fate {
    #[default]
    Waits,
    Sent,
    Returned(Unsent),
}

impl PromptSink for Slip {
    fn waiting(&self, prompts: Vec<WaitingPrompt>) {
        let mut fate = self.0.lock().unwrap();
        if prompts.is_empty() && matches!(*fate, Fate::Waits) {
            *fate = Fate::Sent;
        }
    }
    fn returned(&self, _: Vec<WaitingPrompt>, why: Unsent) {
        *self.0.lock().unwrap() = Fate::Returned(why);
    }
}

impl Slip {
    async fn sent(&self, text: &str) {
        until(&format!("{text:?} sent"), || {
            match &*self.0.lock().unwrap() {
                Fate::Waits => false,
                Fate::Sent => true,
                Fate::Returned(why) => panic!("{text:?} came back: {why:?}"),
            }
        })
        .await;
    }
}

/// A terminal on show.
struct View(Mutex<Screen>);

impl TerminalSink for View {
    fn output(&self, bytes: Vec<u8>) {
        self.0.lock().unwrap().feed(&bytes);
    }
    fn state(&self, state: TerminalState) {
        let (cols, rows) = (state.cols, state.rows);
        self.0.lock().unwrap().resize(Size { cols, rows });
    }
    fn detached(&self, _: Option<Refusal>) {}
}

struct Shown {
    terminal: Terminal,
    view: Arc<View>,
}

impl Shown {
    /// Types `line`, and waits for `row` in what is shown then.
    async fn runs(&self, line: &str, row: &str) {
        self.terminal.write(format!("{line}\r").into_bytes());
        self.has(row).await;
    }

    async fn has(&self, row: &str) {
        let rows = || self.view.0.lock().unwrap().rows();
        until(&format!("{row:?} in the terminal"), || {
            rows().iter().any(|shown| shown == row)
        })
        .await;
    }
}

const VIEWPORT: Viewport = Viewport {
    cols: 80,
    rows: 24,
    dark: true,
};

/// Today's app, on the phone or on the machine itself.
struct App {
    client: Arc<Client>,
    circle: Circle,
    heard: Arc<Mutex<Heard>>,
    hub: Fingerprint,
}

impl App {
    fn start(name: &str, login: Login, device: Arc<Device>, own: Option<Fingerprint>) -> Self {
        let hub = Fingerprint(login.fingerprint);
        let own = OwnDevice {
            name: name.to_owned(),
            kind: match own {
                Some(_) => DeviceKind::Computer,
                None => DeviceKind::Phone,
            },
            hub: own,
        };
        let circle = Circle::new(device.clone(), own, None, [hub], Arc::new(Alone));
        let heard = Arc::<Mutex<Heard>>::default();
        let client = Client::start(login, Some(device), Arc::new(Ears(heard.clone())));
        let client = Arc::new(client);
        circle.attach(&client);
        Self {
            client,
            circle,
            heard,
            hub,
        }
    }

    fn heard(&self) -> std::sync::MutexGuard<'_, Heard> {
        self.heard.lock().unwrap()
    }

    /// Connected, with the list of sessions; returns what the hub speaks.
    async fn is_there(&self) -> u32 {
        let there = timeout(WAIT, async {
            loop {
                let heard = self.heard().machine.as_ref().map(|one| one.protocol);
                match heard {
                    Some(protocol) => return protocol,
                    None => sleep(Duration::from_millis(20)).await,
                }
            }
        });
        let there = there.await;
        there.unwrap_or_else(|_| panic!("it never connected: {:?}", self.heard().troubles))
    }

    async fn is_away(&self) {
        until("the hub gone", || !self.heard().is_up).await;
    }

    /// The connection held, but for a hub that was away: that is all it may say.
    fn was_cut_only_by_updates(&self) {
        let troubles = std::mem::take(&mut self.heard().troubles);
        for (trouble, said) in troubles {
            assert_eq!(trouble, Trouble::Away, "{said}");
        }
    }

    fn was_never_cut(&self) {
        let troubles = &self.heard().troubles;
        assert!(troubles.is_empty(), "{troubles:?}");
    }

    fn session(&self, id: &str) -> Option<Session> {
        let heard = self.heard();
        let sessions = &heard.machine.as_ref()?.sessions;
        sessions.iter().find(|session| session.id == id).cloned()
    }

    /// The hub's answer, or its refusal: there is one, and the connection stands.
    async fn asks<T>(
        &self,
        what: &str,
        asked: impl Future<Output = Reply<T>>,
    ) -> Result<T, Refusal> {
        let answer = timeout(WAIT, asked).await;
        match answer.unwrap_or_else(|_| panic!("no answer to {what}")) {
            Ok(answer) => answer,
            Err(error) => {
                // Why the connection broke is told after that.
                let _ = timeout(WAIT, self.is_away()).await;
                panic!("{what}: {error}; {:?}", self.heard().troubles)
            }
        }
    }

    async fn gets<T>(&self, what: &str, asked: impl Future<Output = Reply<T>>) -> T {
        let answer = self.asks(what, asked).await;
        answer.unwrap_or_else(|refusal| panic!("{what}: {refusal}"))
    }

    /// What hubs do from the protocol `since` on. Of an older one the app says
    /// that Miniphant is to be updated there.
    async fn gets_since<T: std::fmt::Debug>(
        &self,
        since: u32,
        what: &str,
        asked: impl Future<Output = Reply<T>>,
    ) -> Option<T> {
        if self.is_there().await >= since {
            return Some(self.gets(what, asked).await);
        }
        let refusal = self.asks(what, asked).await.expect_err(what);
        assert_eq!(refusal.why, Some(Why::Outdated), "{what}: {refusal}");
        None
    }

    async fn starts(&self, new: NewSession) -> String {
        let opened = self.gets("a session", self.client.new_session(new)).await;
        assert_eq!(opened.unsent, None);
        opened.session
    }

    fn shows(&self, session: &str) -> Shown {
        let size = Size { cols: 80, rows: 24 };
        let view = Arc::new(View(Mutex::new(Screen::new(size, 1000, true))));
        let terminal = self
            .client
            .attach(session.into(), Some(VIEWPORT), view.clone());
        Shown { terminal, view }
    }

    fn writes(&self, session: &str, text: &str) -> Arc<Slip> {
        let slip = Arc::<Slip>::default();
        let sink = slip.clone();
        self.client.send_prompt(session.into(), text.into(), sink);
        slip
    }

    async fn says(&self, session: &str, text: &str) {
        self.writes(session, text).sent(text).await;
    }

    async fn follows(&self, session: &str) {
        let asked = self.client.follow_session(session.into(), 100);
        for message in self.gets("the conversation", asked).await {
            let mut heard = self.heard();
            let chat = heard.chats.entry(session.into()).or_default();
            chat.entry(message.seq).or_insert(message);
        }
    }

    /// Waits until the user and the agent said this in the conversation, once
    /// each, and nothing else.
    async fn reads(&self, session: &str, wanted: &[(Role, &str)]) {
        let said = || {
            let heard = self.heard();
            let messages = heard
                .chats
                .get(session)
                .into_iter()
                .flat_map(BTreeMap::values);
            let messages = messages.filter(|message| message.role != Role::Action);
            let said = messages.map(|message| (message.role, message.text.clone()));
            said.collect::<Vec<_>>()
        };
        let is = |(role, text): &(Role, &str)| (*role, (*text).to_owned());
        let wanted: Vec<_> = wanted.iter().map(is).collect();
        let read = timeout(WAIT, async {
            while said() != wanted {
                sleep(Duration::from_millis(20)).await;
            }
        });
        assert!(read.await.is_ok(), "read {:?}, not {wanted:?}", said());
    }

    async fn is(&self, session: &str, status: SessionStatus) {
        until(&format!("{status:?}"), || {
            self.session(session)
                .is_some_and(|one| one.status == status)
        })
        .await;
    }

    async fn question(&self, session: &str) -> Question {
        self.is(session, SessionStatus::Blocked).await;
        let asked = self.client.question(session.into());
        let question = self.gets("the question", asked).await;
        question.expect("it asks something")
    }

    async fn answers(&self, session: &str, question: &Question, choice: usize, text: Option<&str>) {
        let keys = question.choices[choice].keys.clone();
        let text = text.map(str::to_owned);
        let answer = self
            .client
            .answer(session.into(), question.seen.clone(), keys, text);
        assert_eq!(self.gets("the answer", answer).await, Answered::Pressed);
    }

    async fn terminal_says(&self, session: &str, text: &str) {
        let said = timeout(WAIT, async {
            loop {
                let read = self.client.read(session.into(), 100);
                if self.gets("the terminal", read).await.contains(text) {
                    return;
                }
                sleep(Duration::from_millis(50)).await;
            }
        });
        assert!(said.await.is_ok(), "never in the terminal: {text}");
    }
}

/// Another computer asks the one of `desktop` to be let in, and both show the same
/// digits.
async fn a_computer_nearby(desktop: &App, hub: &Address) {
    let client = &desktop.client;
    client.set_visible(true);
    let peer = || desktop.heard().visible.clone();
    until("it is visible", || peer().is_some()).await;
    let found = Found {
        id: hex::decode(&peer().unwrap()).unwrap().try_into().unwrap(),
        name: "studio".into(),
        version: String::new(),
        addrs: vec![SocketAddr::new(hub.ips[0], hub.port)],
    };
    let laptop = phone();
    let ask = || {
        ask(
            &laptop,
            &found,
            "laptop".into(),
            DeviceKind::Computer,
            false,
        )
    };
    // The digits have two seconds, which a busy machine may miss once.
    let asking = match ask().await {
        Err(AskError::Unreachable(_)) => ask().await,
        asked => asked,
    };
    let mut asking = asking.unwrap();
    until("it asks", || desktop.heard().asked.is_some()).await;
    let card = desktop.heard().asked.take().unwrap();
    assert_eq!((&*card.name, &*card.number), ("laptop", asking.digits()));
    let allowed = client.answer_ask(card.ask, AskAnswer::Allow);
    desktop.gets("the answer", allowed).await;
    timeout(WAIT, asking.answered()).await.unwrap().unwrap();
    let let_in = asking.accept(None, false).await.unwrap().enrolled;
    let app = App::start("laptop", let_in.login, laptop, None);
    app.is_there().await;
    app.was_never_cut();
    let gone = client.revoke_device("laptop".into());
    desktop.gets("its removal", gone).await;
    client.set_visible(false);
}

/// The agent ends while the phone is away, and what waits for it there runs in
/// no shell.
async fn an_agent_that_ended(app: &App, device: &Device, desktop: &App, project: &Path) {
    let id = app.starts(claude(project)).await;
    app.says(&id, "hello").await;
    device.sleep();
    app.is_away().await;
    let slip = app.writes(&id, "touch leaked");
    // It may end before the hub has seen that it took that.
    let quit = desktop.client.prompt(id.clone(), "quit".into());
    let _ = desktop.asks("its end", quit).await;
    until("the shell", || {
        desktop.session(&id).is_some_and(|one| one.agent.is_none())
    })
    .await;
    // An older hub remembers that one ended for five seconds.
    sleep(Duration::from_secs(6)).await;
    device.wake();
    app.is_there().await;
    until("the prompt back", || {
        !matches!(*slip.0.lock().unwrap(), Fate::Waits)
    })
    .await;
    match &*slip.0.lock().unwrap() {
        Fate::Returned(Unsent::Refused { reason }) => {
            assert_eq!(reason.why, Some(Why::NoSession), "{reason}");
        }
        Fate::Returned(why) => panic!("{why:?}"),
        _ => panic!("the shell got what was meant for the agent"),
    }
    let close = app.client.close_session(id, false);
    app.gets("the end", close).await;
    app.was_cut_only_by_updates();
}

fn claude(folder: &Path) -> NewSession {
    NewSession {
        cwd: folder.to_str().unwrap().into(),
        harness: Some("claude".into()),
        viewport: Some(VIEWPORT),
        ..NewSession::default()
    }
}

/// What a person does with an agent, from its start to its end. `holder` is what
/// the hub spoke that started the process which holds the terminals: that one
/// goes on when the hub is replaced.
async fn a_day(app: &App, studio: &Studio, holder: u32) {
    let client = &app.client;
    let project = studio.home.project();
    let options = timeout(WAIT, async {
        loop {
            let asked = client.start_options();
            let options = app.gets("what there is to start", asked).await;
            if !options.more {
                return options;
            }
            sleep(Duration::from_millis(100)).await;
        }
    });
    let options = options.await.expect("the agents never answered");
    let installed = options.harnesses.iter().filter(|one| one.installed);
    let installed: Vec<_> = installed.map(|one| one.name.as_str()).collect();
    assert_eq!(installed, ["claude"]);
    let folders = app.gets("the folders", client.folders("~".into())).await;
    assert!(folders.folders.iter().any(|folder| folder.name == "proj"));
    let found = client.find_folders("pro".into(), 10);
    if let Some(found) = app.gets_since(FINDS_FOLDERS, "a folder", found).await {
        assert!(found.folders[0].path.ends_with("/proj"), "{found:?}");
    }
    app.gets_since(HAS_PAGES, "the pages", client.pages(None))
        .await;

    let id = app.starts(claude(&project)).await;
    let session = || id.clone();
    app.follows(&id).await;
    app.says(&id, "hello").await;
    let mut said = vec![(Role::User, "hello"), (Role::Agent, "you said hello")];
    app.reads(&id, &said).await;
    app.says(&id, "list").await;
    said.extend([(Role::User, "list"), (Role::Agent, "listed")]);
    app.reads(&id, &said).await;
    let step = app.heard().chats[&id]
        .values()
        .find_map(|message| message.step.is_some().then_some(message.seq))
        .expect("the agent did something");
    let step = app
        .gets("a step", client.step_detail(session(), step))
        .await;
    assert_eq!(
        (&*step.input, step.output.as_deref()),
        ("ls", Some("file.txt"))
    );

    let folder = app
        .gets("the files", client.files(session(), String::new()))
        .await;
    assert_eq!(folder.entries[0].name, "file.txt");
    let file = client.read_file(session(), "file.txt".into());
    let FileBody::Text { text } = app.gets("a file", file).await.body else {
        panic!("it is text");
    };
    assert_eq!(text, "one\ntwo\n");
    let found = client.find_files(session(), "file".into(), 10);
    assert_eq!(app.gets("files by name", found).await.files, ["file.txt"]);
    let found = client.find_text(session(), "two".into(), 10);
    assert_eq!(app.gets("text in files", found).await.matches.len(), 1);
    let changes = app.gets("the changes", client.diff(session(), None)).await;
    assert_eq!((changes.files[0].added, changes.files[0].removed), (1, 0));
    let bytes = vec![7; 100_000];
    let there = client.upload("photo.png".into(), bytes.clone());
    let there = app.gets("a file sent", there).await;
    let back = client.download(session(), there);
    assert!(app.gets("a file fetched", back).await == bytes);

    app.says(&id, "permit").await;
    let question = app.question(&id).await;
    let labels: Vec<_> = question.choices.iter().map(|one| &*one.label).collect();
    assert_eq!(labels, ["Yes", "No"]);
    let meanwhile = client.prompt(session(), "never mind".into());
    let refused = app.asks("a prompt while it asks", meanwhile).await;
    assert!(refused.is_err(), "it was typed into the question");
    app.answers(&id, &question, 0, None).await;
    app.terminal_says(&id, "picked 1").await;
    app.says(&id, "ask").await;
    let question = app.question(&id).await;
    app.answers(&id, &question, 1, Some("blue")).await;
    app.terminal_says(&id, "picked 2, wrote blue").await;

    app.says(&id, "work").await;
    app.is(&id, SessionStatus::Working).await;
    app.gets("the stop", client.stop(session())).await;
    app.terminal_says(&id, "interrupted").await;
    app.says(&id, "more").await;
    said.extend([
        (Role::User, "work"),
        (Role::User, "more"),
        (Role::Agent, "you said more"),
    ]);
    app.reads(&id, &said).await;

    let name = client.rename_session(session(), Some("web".into()));
    app.gets("a name", name).await;
    assert_eq!(app.session(&id).unwrap().name, "web");
    app.gets("the usage", client.usage(None)).await;
    let pinned = app
        .gets_since(PINS, "a pin", client.pin_session(session(), true))
        .await;
    assert_eq!(app.session(&id).unwrap().pinned, pinned.is_some());
    let agents = client.subagents(session());
    app.gets_since(FINDS, "its agents", agents).await;
    let mut apart = claude(&project);
    apart.worktree = Some(NewWorktree::default());
    let apart = client.new_session(apart);
    if let Some(apart) = app.gets_since(FINDS, "a tree of its own", apart).await {
        let close = client.close_session(apart.session, true);
        app.gets("its end with the tree", close).await;
    }
    let diagnosis = timeout(WAIT, client.diagnose()).await.unwrap();
    match (app.is_there().await >= FINDS, diagnosis.refused) {
        (true, refused) => assert!(diagnosis.hub.is_some(), "{refused:?}"),
        (false, refused) => {
            let trouble = refused.unwrap().trouble;
            assert_eq!(trouble, Trouble::Refused(Some(Why::Outdated)));
        }
    }

    let ended = app.session(&id).unwrap();
    app.gets("the end", client.close_session(session(), false))
        .await;
    until("it ended", || app.session(&id).is_none()).await;
    let kept = app.gets("earlier ones", client.conversations(100)).await;
    let is_it = |id: &str| Some(id) == ended.conversation.as_deref();
    assert!(kept.iter().any(|one| is_it(&one.id)), "{kept:?}");
    let found = client.find_conversations("you said more".into(), 100);
    if let Some(found) = app.gets_since(FINDS, "what was said", found).await {
        assert!(found.found.iter().any(|one| is_it(&one.conversation.id)));
    }
    let mut again = claude(&project);
    again.resume.clone_from(&ended.conversation);
    again.was = Some(session());
    let again = app.starts(again).await;
    let both = holder.min(app.is_there().await);
    assert_eq!(again == id, both >= KEEPS_NUMBERS);
    app.follows(&again).await;
    app.reads(&again, &said).await;
    app.gets("the end", client.close_session(again, false))
        .await;
    app.was_never_cut();
}

/// The hub is `first`, then `second` in its place, then `first` again, and once
/// more, with a phone that goes on all the while.
async fn todays_app(release: PathBuf, test: &str, first: PathBuf, second: PathBuf) {
    let mut studio = Studio::new(&format!("{test}-{}", version(&release)), &first).await;
    let desktop = studio.app(&first);
    desktop.is_there().await;
    let invited = desktop.gets("a code", desktop.client.invite(true)).await;
    let code: Invitation = invited.link.parse().unwrap();
    let device = phone();
    let enrolled = device
        .enroll(&code, LinkFrom::User, "Pixel", DeviceKind::Phone)
        .await
        .unwrap();
    until("the phone let in", || {
        let ticket = desktop.heard().added.as_ref().and_then(|one| one.ticket);
        ticket == Some(invited.ticket)
    })
    .await;
    let Reach::Peer(address) = enrolled.login.reach.clone() else {
        panic!("it is on another machine");
    };
    let app = App::start("Pixel", enrolled.login, device.clone(), None);
    let holder = app.is_there().await;
    let names = app.gets("the devices", app.client.devices()).await;
    let names: Vec<_> = names.iter().map(|device| &*device.name).collect();
    assert_eq!(names, ["desktop", "Pixel"]);
    // Whose devices are whose is asked of no hub that cannot know.
    if holder < circle::SINCE {
        assert_eq!(app.circle.sharing(app.hub), None::<Sharing>);
    }
    a_day(&app, &studio, holder).await;
    a_computer_nearby(&desktop, &address).await;

    let project = studio.home.project();
    an_agent_that_ended(&app, &device, &desktop, &project).await;
    let shell = NewSession {
        harness: None,
        ..claude(&project)
    };
    let shell = app.starts(shell).await;
    let shown = app.shows(&shell);
    shown.runs("kept=yes; echo $((6 * 7))", "42").await;
    // One that was spoken to and one that was not yet.
    let agent = app.starts(claude(&project)).await;
    let fresh = app.starts(claude(&project)).await;
    app.follows(&agent).await;
    app.says(&agent, "hello").await;
    let named = app
        .client
        .rename_session(agent.clone(), Some("mine".into()));
    app.gets("a name", named).await;
    let mut said = vec![
        (Role::User, "hello".to_owned()),
        (Role::Agent, "you said hello".to_owned()),
    ];
    let numbers = [&shell, &agent, &fresh].map(Clone::clone);
    let rounds = [&first, &second, &first, &second, &first];
    for (round, mphd) in rounds.into_iter().enumerate() {
        studio.off();
        app.is_away().await;
        let text = format!("back {round}");
        let waits = app.writes(&agent, &text);
        let also = (round == 1).then(|| app.writes(&fresh, "first"));
        studio.on(mphd).await;
        app.client.reconnect();
        app.is_there().await;
        waits.sent(&text).await;
        if let Some(also) = also {
            also.sent("first").await;
            app.terminal_says(&fresh, "you said first").await;
        }
        said.push((Role::User, text.clone()));
        said.push((Role::Agent, format!("you said {text}")));
        let wanted: Vec<_> = said.iter().map(|(role, text)| (*role, &**text)).collect();
        app.reads(&agent, &wanted).await;
        for id in &numbers {
            let session = app.session(id).expect("it goes on");
            assert_eq!(session.agent.is_none(), *id == shell);
            assert_eq!(session.name == "mine", *id == agent);
        }
        let line = format!("echo {round}-$kept");
        shown.runs(&line, &format!("{round}-yes")).await;
        app.was_cut_only_by_updates();
        desktop.is_there().await;
        desktop.was_cut_only_by_updates();
    }
    a_day(&app, &studio, holder).await;
    an_agent_that_ended(&app, &device, &desktop, &project).await;
    studio.off();
    app.is_away().await;
    studio.on(&second).await;
    app.client.reconnect();
    app.is_there().await;
    app.was_cut_only_by_updates();
    a_day(&app, &studio, holder).await;
    studio.understood_all();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "scripts/releases-check.sh brings the released programs"]
async fn todays_app_works_released_hubs_and_goes_on_when_they_are_updated() {
    each(|release| {
        let mphd = release.join("mphd");
        todays_app(release, "from", mphd, TODAY.into())
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "scripts/releases-check.sh brings the released programs"]
async fn todays_app_goes_on_when_todays_hub_makes_way_for_a_released_one() {
    each(|release| {
        let mphd = release.join("mphd");
        todays_app(release, "to", TODAY.into(), mphd)
    })
    .await;
}

/// The hub is updated, and later the computer loses its power: what a released hub
/// started goes on through the first, and comes back after the second.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "scripts/releases-check.sh brings the released programs"]
async fn sessions_of_released_hubs_come_back_once_those_are_updated() {
    each(|release| async move {
        let mphd = release.join("mphd");
        let mut studio = Studio::new(&format!("back-{}", version(&release)), &mphd).await;
        let app = studio.app(&mphd);
        app.is_there().await;
        let agent = app.starts(claude(&studio.home.project())).await;
        app.follows(&agent).await;
        app.says(&agent, "hello").await;
        app.reads(
            &agent,
            &[(Role::User, "hello"), (Role::Agent, "you said hello")],
        )
        .await;
        let conversation = || app.session(&agent)?.conversation;
        until("its conversation", || conversation().is_some()).await;
        let before = conversation();

        studio.off();
        studio.on(Path::new(TODAY)).await;
        until("it is written down", || {
            let place = studio.home.0.join("terminals/sessions.json");
            let written = fs::read_to_string(place).unwrap_or_default();
            written.contains(r#""said":true"#)
        })
        .await;
        let host = mphant_term::running(&studio.home.0).await.unwrap().unwrap();
        // SAFETY: only sends a signal to a process that this test started.
        unsafe { libc::kill(host.pid as libc::pid_t, libc::SIGKILL) };
        drop(studio.hub.take());

        studio.on(Path::new(TODAY)).await;
        app.client.reconnect();
        app.is_there().await;
        app.says(&agent, "again").await;
        let said = [
            (Role::User, "hello"),
            (Role::Agent, "you said hello"),
            (Role::User, "again"),
            (Role::Agent, "you said again"),
        ];
        app.reads(&agent, &said).await;
        until("the same one", || conversation() == before).await;
        let new = mphant_term::running(&studio.home.0).await.unwrap().unwrap();
        assert_ne!(new.pid, host.pid);
        studio.understood_all();
    })
    .await;
}

/// A released `mph`, on the machine itself or on another.
struct Mph {
    program: PathBuf,
    /// Where it keeps its login.
    folder: PathBuf,
    user: PathBuf,
    project: String,
}

impl Mph {
    fn of(release: &Path, home: &Home, folder: PathBuf) -> Self {
        Self {
            program: release.join("mph"),
            folder,
            user: home.user(),
            project: home.project().to_str().unwrap().into(),
        }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut mph = Command::new(&self.program);
        mph.env_clear()
            .env("MPHANT_HOME", &self.folder)
            .env("HOME", &self.user)
            .env("LANG", "en_US.UTF-8")
            .env("TERM", "xterm-256color")
            .stdin(Stdio::null())
            .args(args);
        mph
    }

    fn says(&self, args: &[&str]) -> String {
        output(self.command(args))
    }

    fn json(&self, args: &[&str]) -> Value {
        serde_json::from_str(&self.says(args)).unwrap()
    }

    fn session(&self, id: &str) -> Value {
        let listed = self.json(&["sessions", "--json"]);
        let mut sessions = listed["sessions"].as_array().unwrap().iter();
        let session = sessions.find(|session| session["session"] == id);
        session.cloned().unwrap_or(Value::Null)
    }

    async fn shows(&self, id: &str, text: &str) {
        until(text, || self.says(&["read", id]).contains(text)).await;
    }

    async fn is(&self, id: &str, status: &str) {
        until(status, || self.session(id)["status"] == status).await;
    }

    async fn day(&self) {
        let agents = self.json(&["agents", "--json"]);
        let agents = agents["agents"].as_array().unwrap().iter();
        let installed = agents.filter(|agent| agent["installed"] == true);
        assert_eq!(installed.count(), 1);
        let id = self.says(&["new", "claude", &self.project]);
        let id = id.trim();
        assert_eq!(self.session(id)["agent"], "claude");
        self.says(&["prompt", id, "hello"]);
        self.shows(id, "you said hello").await;
        self.says(&["prompt", id, "permit"]);
        self.is(id, "blocked").await;
        assert!(self.says(&["inbox"]).contains("rm -rf target"));
        self.says(&["keys", id, "1"]);
        self.shows(id, "picked 1").await;
        self.says(&["prompt", id, "work"]);
        self.is(id, "working").await;
        self.says(&["stop", id]);
        self.shows(id, "interrupted").await;
        assert_eq!(self.says(&["files", id, "file.txt"]), "one\ntwo\n");
        assert!(self.says(&["diff", id]).contains("+two"));
        self.says(&["model", id]);
        self.says(&["usage", "--json"]);
        self.says(&["rename", id, "web"]);
        assert_eq!(self.session(id)["name"], "web");
        let history = self.says(&["history", "--json"]);
        assert!(history.contains("hello"), "{history}");
        self.says(&["close", id]);
        until("its end", || self.session(id).is_null()).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "scripts/releases-check.sh brings the released programs"]
async fn a_released_mph_works_todays_hub_and_goes_on_when_that_is_replaced() {
    each(|release| async move {
        let (old, today) = (release.join("mphd"), PathBuf::from(TODAY));
        let test = format!("mph-{}", version(&release));
        let mut studio = Studio::new(&test, &today).await;
        let desktop = studio.app(&today);
        desktop.is_there().await;
        let invited = desktop.gets("a code", desktop.client.invite(true)).await;
        let there = Mph::of(&release, &studio.home, studio.home.user().join("elsewhere"));
        let said = there.says(&["login", &invited.link]);
        assert!(said.starts_with("Logged in to "), "{said}");
        there.day().await;
        // The `mphd` beside it gives it the login.
        let here = Mph::of(&release, &studio.home, studio.home.0.clone());
        here.says(&["login"]);
        here.day().await;

        let id = there.says(&["new", &there.project]);
        let id = id.trim();
        let mut pty = Pty::start(there.command(&["attach", id]));
        pty.press(b"kept=yes; echo $((6 * 7))-first\r");
        pty.shows("42-first").await;
        for (round, mphd) in [&today, &old, &today, &old, &today].into_iter().enumerate() {
            studio.off();
            desktop.is_away().await;
            studio.on(mphd).await;
            let line = format!("echo {round}-$kept\r");
            let there = format!("{round}-yes");
            // What is typed before it is back goes nowhere.
            until(&there, || {
                pty.press(line.as_bytes());
                std::thread::sleep(Duration::from_millis(200));
                pty.text().contains(&there)
            })
            .await;
            desktop.client.reconnect();
            desktop.is_there().await;
        }
        assert_eq!(desktop.is_there().await, PROTOCOL_VERSION);
        there.day().await;
        here.day().await;
        pty.press(b"\x15exit\r");
        pty.ended(&format!("[session {id} ended]")).await;
        studio.understood_all();
    })
    .await;
}

/// All that today's hub said to one who asked it whatever the first of the
/// releases knows how to ask.
struct Talk {
    hub: Connection,
    said: Vec<ServerMessage>,
}

impl Talk {
    async fn hears(&mut self) -> ServerMessage {
        let message = timeout(WAIT, self.hub.recv()).await;
        let message = message.expect("the hub says no more").unwrap();
        self.said.push(message.clone());
        message
    }

    async fn asks(&mut self, command: Ask) -> ServerMessage {
        let id = self.hub.send(command).await.unwrap();
        loop {
            let message = self.hears().await;
            if message.reply_id() == Some(id) {
                return message;
            }
        }
    }

    /// Waits for one that `is` it among what was said after the first `from`: it
    /// may have come before the answer to what brought it about.
    async fn until(&mut self, mut from: usize, is: impl Fn(&ServerMessage) -> bool) {
        while !self.said[from..].iter().any(&is) {
            from = self.said.len();
            self.hears().await;
        }
    }

    /// Waits until the hub says after the first `from` whether an agent asks.
    async fn until_blocked(&mut self, from: usize, blocked: bool) {
        self.until(from, |message| match message {
            ServerMessage::Sessions { sessions, .. } => {
                let mut all = sessions.iter().map(|one| one.status);
                all.any(|status| status == SessionStatus::Blocked) == blocked
            }
            _ => false,
        })
        .await;
    }

    async fn day(&mut self, project: &Path) {
        while let ServerMessage::StartOptions { more: true, .. } =
            self.asks(Ask::StartOptions).await
        {
            sleep(Duration::from_millis(100)).await;
        }
        let path = "~".to_owned();
        self.asks(Ask::Folders { path }).await;
        let opened = self.asks(Ask::NewSession(claude(project))).await;
        let ServerMessage::SessionOpened { session, .. } = opened else {
            panic!("{opened:?}");
        };
        let id = || session.clone();
        self.asks(Ask::Attach {
            session: id(),
            channel: 1,
            viewport: Some(VIEWPORT),
        })
        .await;
        let limit = 100;
        self.asks(Ask::SessionChat {
            session: id(),
            limit,
        })
        .await;
        let prompt = |text: &str| Ask::Prompt {
            session: id(),
            text: text.into(),
            key: None,
        };
        for (text, answer) in [
            ("hello", "you said hello"),
            ("list", "listed"),
            ("delegate", "delegated"),
        ] {
            let from = self.said.len();
            self.asks(prompt(text)).await;
            self.until(from, |message| match message {
                ServerMessage::SessionChat { message, .. } => message.text == answer,
                _ => false,
            })
            .await;
        }
        self.asks(Ask::SessionChat {
            session: id(),
            limit,
        })
        .await;
        let steps = self.said.iter().filter_map(|message| match message {
            ServerMessage::SessionChat { message, .. } => {
                message.step.as_ref().map(|_| message.seq)
            }
            _ => None,
        });
        for seq in BTreeSet::from_iter(steps) {
            self.asks(Ask::StepDetail { session: id(), seq }).await;
        }
        for text in ["permit", "ask"] {
            let from = self.said.len();
            self.asks(prompt(text)).await;
            self.until_blocked(from, true).await;
            self.asks(prompt("never mind")).await;
            let asked = self.asks(Ask::Question { session: id() }).await;
            let ServerMessage::Question {
                question: Some(question),
                ..
            } = asked
            else {
                panic!("{asked:?}");
            };
            let answer = |seen: &str| Ask::Answer {
                session: id(),
                seen: seen.into(),
                keys: question.choices[1].keys.clone(),
                text: question.choices[1].writes.then(|| "blue".into()),
            };
            self.asks(answer("another")).await;
            let from = self.said.len();
            self.asks(answer(&question.seen)).await;
            self.until_blocked(from, false).await;
        }
        let path = String::new;
        let query = || "t".to_owned();
        for command in [
            Ask::Files {
                session: id(),
                path: path(),
            },
            Ask::Files {
                session: id(),
                path: "..".into(),
            },
            Ask::ReadFile {
                session: id(),
                path: "file.txt".into(),
            },
            Ask::FindFiles {
                session: id(),
                query: query(),
                limit,
            },
            Ask::FindText {
                session: id(),
                query: query(),
                limit,
            },
            Ask::Diff {
                session: id(),
                turn: None,
            },
            Ask::Diff {
                session: id(),
                turn: Some(1),
            },
            Ask::Download {
                session: id(),
                path: "file.txt".into(),
                channel: 2,
                part: None,
                page: None,
            },
            Ask::Read {
                session: id(),
                lines: 10,
            },
            Ask::AgentCommands { session: id() },
            Ask::WriteConversation { session: id() },
            Ask::SetModel {
                session: id(),
                model: Some("none".into()),
                effort: None,
            },
            Ask::Conversations { limit },
            Ask::Usage { zone: None },
            Ask::Notify {
                title: "Build".into(),
                body: "done".into(),
                session: Some(id()),
            },
            Ask::Seen { session: id() },
            Ask::Devices,
            Ask::Visible { on: true },
            Ask::Invite { control: true },
            Ask::RenameSession {
                session: id(),
                name: Some("web".into()),
            },
            Ask::CloseSession {
                session: id(),
                remove_worktree: false,
            },
            Ask::Read {
                session: id(),
                lines: 10,
            },
        ] {
            self.asks(command).await;
        }
        let is_over = |message: &ServerMessage| matches!(message, ServerMessage::Detached { .. });
        while !self.said.iter().any(is_over) {
            self.hears().await;
        }
    }
}

/// A released `mph` takes apart what a hub says with what the apps of its version
/// do. It ends when it cannot, and so would their connection, again and again.
async fn understands(mph: &Mph, identity: &Identity, message: &ServerMessage) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let login = Login {
        reach: Reach::Local(listener.local_addr().unwrap()),
        fingerprint: identity.fingerprint(),
        secret: [7; 32],
    };
    fs::write(mph.folder.join("login"), login.to_string()).unwrap();
    let mut listens = mph.command(&["notices"]);
    let listens = tokio::task::spawn_blocking(move || listens.output().unwrap());
    let says = async {
        let (tcp, _) = listener.accept().await.unwrap();
        let tls = TlsAcceptor::from(identity.server_config().unwrap());
        let tls = tls.accept(tcp).await.unwrap();
        let mut hub = tokio_tungstenite::accept_async(tls).await.unwrap();
        let welcome = ServerMessage::Welcome {
            control: true,
            protocol: PROTOCOL_VERSION,
            version: Some(env!("CARGO_PKG_VERSION").into()),
        };
        let notice = ServerMessage::Notice {
            id: 1,
            session: None,
            title: "That".into(),
            body: "was all".into(),
            returned: None,
        };
        for message in [&welcome, message, &notice] {
            let text = serde_json::to_string(message).unwrap();
            // It may be gone already.
            let _ = hub.send(Message::text(text)).await;
        }
        let _ = hub.close(None).await;
        while let Some(Ok(_)) = hub.next().await {}
    };
    timeout(WAIT, says).await.expect("it never left");
    let heard = listens.await.unwrap();
    let [heard, error] = [&heard.stdout, &heard.stderr].map(|said| String::from_utf8_lossy(said));
    // An answer it knows for one, and never asked for.
    let is_known = heard.contains("was all") || error.contains("which was never sent");
    assert!(
        is_known,
        "{error}{}",
        serde_json::to_string(message).unwrap()
    );
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "scripts/releases-check.sh brings the released programs"]
async fn released_apps_understand_all_that_todays_hub_says() {
    let studio = Studio::new("talk", Path::new(TODAY)).await;
    let login = studio.joins(Path::new(TODAY), "phone");
    let mut talk = Talk {
        hub: Connection::open(&login, None).await.unwrap(),
        said: Vec::new(),
    };
    talk.day(&studio.home.project()).await;
    let said = Arc::new(talk.said);
    each(|release| {
        let said = said.clone();
        async move {
            let home = Home::new(&format!(
                "releases-hears-{}",
                version(&release).replace('.', "-")
            ));
            let identity = Identity::load_or_create(&home.0).unwrap();
            let mph = Mph::of(&release, &home, home.user());
            for message in &*said {
                understands(&mph, &identity, message).await;
            }
        }
    })
    .await;
}
