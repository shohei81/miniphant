//! Sessions as devices have them: terminals shown, typed into and resized,
//! the agents in them, their conversations and folders, and files carried
//! to and fro.

use std::collections::HashMap;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures_util::future::join_all;
use mphant_client::{Connection, Received};
use mphant_protocol::login::Login;
use mphant_protocol::stream::{Frame, WINDOW};
use mphant_protocol::{
    AgentAccount, Changes, ChatMessage, Command, FileBody, Harness, MAX_TRANSFER_BYTES,
    MessageFile, NewSession, QuestionKind, Role, ServerMessage, Session, SessionStatus, SetUpStep,
    StepKind, TerminalState, UsageSpent, UsageSum, Viewport,
};
use mphant_term::{Screen, Size};
use serde_json::json;
use tokio::sync::mpsc::unbounded_channel;
use tokio::time::{sleep, timeout};

use crate::common::{Home, Hub, WAIT, at, pair, program};

pub const CHANNEL: u32 = 7;

/// A device as an app is one: it keeps the list of sessions, draws the
/// terminal it shows, and gives the hub room for more as it does.
pub struct Device {
    login: Login,
    hub: Connection,
    pub sessions: Vec<Session>,
    /// Every list it was sent, and every notice.
    pub lists: Vec<Vec<Session>>,
    pub notices: Vec<ServerMessage>,
    /// What the emulator of each channel shows, and its state.
    screens: HashMap<u32, (Screen, TerminalState)>,
    detached: Vec<(u32, Option<String>)>,
    pub chat: Vec<ChatMessage>,
    files: HashMap<u32, Vec<u8>>,
    /// Whether it reads terminals, or leaves the hub without room.
    reads: bool,
    taken: usize,
}

impl Device {
    pub async fn connect(home: &Home, hub: &Hub, name: &str, control: bool) -> Self {
        let login = at(&hub.addr, pair(&home.0, name, control));
        Self {
            hub: Connection::open(&login, None).await.unwrap(),
            login,
            sessions: Vec::new(),
            lists: Vec::new(),
            notices: Vec::new(),
            screens: HashMap::new(),
            detached: Vec::new(),
            chat: Vec::new(),
            files: HashMap::new(),
            reads: true,
            taken: 0,
        }
    }

    /// Comes again after its connection broke off.
    pub async fn reconnect(&mut self) {
        self.hub = Connection::open(&self.login, None).await.unwrap();
    }

    /// One more connection with the same login.
    pub async fn another(&self) -> Connection {
        Connection::open(&self.login, None).await.unwrap()
    }

    /// Takes the next thing from the hub; returns a command's answer.
    async fn step(&mut self) -> Option<ServerMessage> {
        let message = match self.hub.receive().await.unwrap() {
            Received::Data { channel, bytes } => {
                self.taken += bytes.len();
                if self.reads {
                    let credit = Frame::Credit {
                        channel,
                        bytes: bytes.len() as u32,
                    };
                    self.hub.send_frame(credit).await.unwrap();
                }
                match self.screens.get_mut(&channel) {
                    Some((screen, _)) => {
                        screen.feed(&bytes);
                    }
                    None => self.files.entry(channel).or_default().extend(bytes),
                }
                return None;
            }
            Received::Message(message) => message,
            Received::Credit { .. } | Received::End { .. } => return None,
        };
        match message {
            ServerMessage::Sessions { sessions, .. } => {
                self.lists.push(sessions.clone());
                self.sessions = sessions;
            }
            message @ (ServerMessage::Notice { .. } | ServerMessage::NoticesSeen { .. }) => {
                self.notices.push(message);
            }
            ServerMessage::Terminal { channel, state } => {
                let size = Size {
                    cols: state.cols,
                    rows: state.rows,
                };
                let (screen, held) = self
                    .screens
                    .entry(channel)
                    .or_insert_with(|| (Screen::new(size, 1000, false), TerminalState::default()));
                screen.resize(size);
                *held = state;
            }
            ServerMessage::Detached { channel, reason } => {
                self.screens.remove(&channel);
                self.detached.push((channel, reason));
            }
            ServerMessage::SessionChat { message, .. } => self.chat.push(message),
            message if message.reply_id().is_some() => return Some(message),
            _ => {}
        }
        None
    }

    pub async fn until(&mut self, what: &str, seen: impl Fn(&Self) -> bool) {
        let waited = timeout(WAIT, async {
            while !seen(self) {
                self.step().await;
            }
        })
        .await;
        if waited.is_err() {
            let shown: Vec<_> = self
                .screens
                .iter()
                .map(|(channel, (screen, state))| (channel, screen.rows(), state))
                .collect();
            panic!(
                "never saw {what}\nsessions: {:#?}\nscreens: {shown:#?}",
                self.sessions
            );
        }
    }

    pub async fn ask(&mut self, command: Command) -> ServerMessage {
        let asked = format!("{command:?}");
        timeout(WAIT, async {
            self.hub.send(command).await.unwrap();
            loop {
                if let Some(answer) = self.step().await {
                    return answer;
                }
            }
        })
        .await
        .unwrap_or_else(|_| panic!("no answer to {asked}"))
    }

    pub async fn done(&mut self, command: Command) {
        let asked = format!("{command:?}");
        let answer = self.ask(command).await;
        assert!(
            matches!(answer, ServerMessage::Done { .. }),
            "{asked}: {answer:?}"
        );
    }

    pub async fn refused(&mut self, command: Command) -> String {
        let asked = format!("{command:?}");
        match self.ask(command).await {
            ServerMessage::Failed { message, .. } => message,
            answer => panic!("{asked}: {answer:?}"),
        }
    }

    pub async fn open(&mut self, folder: &Path, harness: Option<&str>) -> String {
        let open = Command::NewSession(NewSession {
            cwd: folder.to_str().unwrap().into(),
            harness: harness.map(str::to_owned),
            viewport: Some(viewport(80, 24)),
            ..NewSession::default()
        });
        match self.ask(open).await {
            ServerMessage::SessionOpened {
                session,
                unsent: None,
                ..
            } => session,
            answer => panic!("{answer:?}"),
        }
    }

    /// What the hub says of Claude Code, once that is as `wanted`.
    async fn claude(&mut self, wanted: impl Fn(&Harness) -> bool) -> Harness {
        for _ in 0..300 {
            let ServerMessage::StartOptions { harnesses, .. } =
                self.ask(Command::StartOptions).await
            else {
                panic!("nothing to start");
            };
            let mut harnesses = harnesses.into_iter();
            let claude = harnesses.find(|harness| harness.name == "claude").unwrap();
            if wanted(&claude) {
                return claude;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("Claude Code never said it");
    }

    pub async fn attach(&mut self, session: &str, viewport: Option<Viewport>) {
        self.done(Command::Attach {
            session: session.into(),
            channel: CHANNEL,
            viewport,
        })
        .await;
        self.until("the terminal", |d| d.screens.contains_key(&CHANNEL))
            .await;
    }

    pub async fn write(&mut self, text: &str) {
        let frame = Frame::Data {
            channel: CHANNEL,
            bytes: text.as_bytes(),
        };
        self.hub.send_frame(frame).await.unwrap();
    }

    /// Waits for a row that is `text`, apart from blanks at its end.
    pub async fn row(&mut self, text: &str) {
        self.until(text, |d| d.has_row(text)).await;
    }

    /// The state of the terminal it shows.
    pub fn state(&self) -> Option<&TerminalState> {
        self.screens.get(&CHANNEL).map(|(_, state)| state)
    }

    fn has_row(&self, text: &str) -> bool {
        self.screens
            .get(&CHANNEL)
            .is_some_and(|(screen, _)| screen.rows().iter().any(|row| row.trim_end() == text))
    }

    fn size(&self) -> (u16, u16) {
        let state = &self.screens[&CHANNEL].1;
        (state.cols, state.rows)
    }

    pub fn session(&self, id: &str) -> Option<&Session> {
        self.sessions.iter().find(|s| s.id == id)
    }
}

pub fn viewport(cols: u16, rows: u16) -> Viewport {
    Viewport {
        cols,
        rows,
        dark: true,
    }
}

fn keys(session: &str, keys: &[&str]) -> Command {
    Command::Keys {
        session: session.into(),
        keys: keys.iter().map(|k| (*k).to_owned()).collect(),
    }
}

pub fn prompt(session: &str, text: &str) -> Command {
    Command::Prompt {
        session: session.into(),
        text: text.into(),
        key: None,
    }
}

/// The agent ends while no hub is there to see it, and what waited for it on a
/// device comes then.
#[tokio::test]
async fn a_shell_runs_nothing_that_was_meant_for_the_agent_it_had() {
    let home = Home::new("ended");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let session = laptop.open(&home.project(), Some("claude")).await;
    laptop.done(prompt(&session, "hello")).await;
    let run = laptop.session(&session).unwrap().run.clone().unwrap();
    let (agent, _) = run.split_once('-').unwrap();
    drop(laptop);
    drop(hub);
    let killed = std::process::Command::new("kill")
        .args(["-9", agent])
        .status();
    assert!(killed.unwrap().success());

    for _ in 0..2 {
        let hub = Hub::start(&home).await;
        let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
        let left = |d: &Device| d.session(&session).is_some_and(|s| s.agent.is_none());
        laptop.until("the shell", left).await;
        let refused = laptop.refused(prompt(&session, "touch leaked")).await;
        assert!(refused.contains("has ended"), "{refused}");
    }
    assert!(!home.project().join("leaked").exists());
}

#[tokio::test]
async fn a_shell_opens_is_typed_into_named_and_closed() {
    let home = Home::new("shell");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let refused = laptop
        .refused(Command::NewSession(NewSession {
            cwd: "relative/proj".into(),
            ..NewSession::default()
        }))
        .await;
    assert!(refused.contains("relative/proj"), "{refused}");

    let session = laptop.open(&home.project(), None).await;
    // The list with it came before the answer.
    let listed = laptop.session(&session).unwrap();
    assert_eq!((listed.name.as_str(), &listed.agent), ("proj", &None));
    assert_eq!(listed.cwd.as_deref(), home.project().to_str());

    laptop.attach(&session, Some(viewport(90, 20))).await;
    laptop.write("echo $((6 * 7)); stty size\r").await;
    laptop.row("42").await;
    laptop.row("20 90").await;

    // What runs in it is told until it is over.
    let runs = |d: &Device| d.session(&session).and_then(|s| s.program.clone());
    laptop
        .until("the first prompt", |d| runs(d).is_none())
        .await;
    laptop.write("cat\r").await;
    laptop
        .until("cat", |d| runs(d).as_deref() == Some("cat"))
        .await;
    laptop.write("\x04").await;
    laptop.until("the prompt", |d| runs(d).is_none()).await;

    laptop
        .done(Command::RenameSession {
            session: session.clone(),
            name: Some("scratch".into()),
        })
        .await;
    assert_eq!(laptop.session(&session).unwrap().name, "scratch");
    laptop
        .done(Command::CloseSession {
            session: session.clone(),
            remove_worktree: false,
        })
        .await;
    assert!(laptop.session(&session).is_none());
    laptop
        .until("the end of the terminal", |d| {
            d.detached == [(CHANNEL, None)]
        })
        .await;
    // Nobody else gets its number, but it has it again.
    let next = laptop.open(&home.project(), None).await;
    assert_ne!(next, session);
    let again = |was: &str| {
        Command::NewSession(NewSession {
            cwd: home.project().to_str().unwrap().into(),
            was: Some(was.into()),
            ..NewSession::default()
        })
    };
    let opened = laptop.ask(again(&session)).await;
    assert!(matches!(opened, ServerMessage::SessionOpened { session: id, .. } if id == session));
    laptop.attach(&session, Some(viewport(90, 20))).await;
    laptop.write("echo $((6 * 8))\r").await;
    laptop.row("48").await;
    // At once, while it still ends and is on show.
    laptop
        .done(Command::CloseSession {
            session: session.clone(),
            remove_worktree: false,
        })
        .await;
    let opened = laptop.ask(again(&session)).await;
    assert!(matches!(opened, ServerMessage::SessionOpened { session: id, .. } if id == session));
}

#[tokio::test]
async fn ending_every_session_needs_a_yes() {
    let home = Home::new("stop-all");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    laptop.open(&home.project(), None).await;
    laptop.open(&home.project(), None).await;

    let unasked = home.mphd().args(["terminals", "stop"]).output().unwrap();
    assert!(!unasked.status.success());
    let said = String::from_utf8_lossy(&unasked.stderr);
    assert!(said.contains("2 sessions will end"), "{said}");
    laptop
        .done(prompt(&laptop.sessions[0].id.clone(), "true"))
        .await;
    assert_eq!(laptop.sessions.len(), 2);

    let doctor = home.mphd().args(["doctor", "--json"]).output().unwrap();
    let report: serde_json::Value = serde_json::from_slice(&doctor.stdout).unwrap();
    assert_eq!(report["terminals"]["sessions"], 2);

    let stopped = home
        .mphd()
        .args(["terminals", "stop", "--yes"])
        .output()
        .unwrap();
    assert!(stopped.status.success(), "{stopped:?}");
    laptop
        .until("the sessions' end", |d| d.sessions.is_empty())
        .await;
}

#[tokio::test]
async fn the_device_used_last_gives_the_terminal_its_size() {
    let home = Home::new("sizes");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let mut phone = Device::connect(&home, &hub, "phone", true).await;
    let mut tablet = Device::connect(&home, &hub, "tablet", false).await;
    let session = laptop.open(&home.project(), None).await;

    laptop.attach(&session, Some(viewport(100, 30))).await;
    laptop
        .until("the laptop's size", |d| d.size() == (100, 30))
        .await;
    laptop.write("echo before\r").await;
    laptop.row("before").await;

    phone.attach(&session, Some(viewport(50, 20))).await;
    phone.row("before").await;
    assert_eq!(phone.size(), (50, 20));
    laptop
        .until("the phone's size", |d| {
            d.size() == (50, 20) && d.has_row("before")
        })
        .await;

    // Typing takes the size back.
    laptop.write("stty size\r").await;
    laptop.row("30 100").await;
    phone
        .until("the laptop's size", |d| d.size() == (100, 30))
        .await;
    phone.row("30 100").await;
    // So does saying so.
    phone
        .done(Command::Resize {
            channel: CHANNEL,
            viewport: viewport(60, 25),
        })
        .await;
    laptop
        .until("the phone's new size", |d| d.size() == (60, 25))
        .await;

    // One that may only look sees it as it is and leaves it so, whatever
    // size it names and whatever it types.
    tablet.attach(&session, Some(viewport(40, 10))).await;
    tablet.row("before").await;
    assert_eq!(tablet.size(), (60, 25));
    let refused = tablet
        .refused(Command::Resize {
            channel: CHANNEL,
            viewport: viewport(40, 10),
        })
        .await;
    assert_eq!(refused, "this device is paired read-only");
    tablet.write("echo tablet\r").await;
    laptop.write("echo laptop\r").await;
    tablet.row("laptop").await;
    assert!(!tablet.has_row("tablet"));

    // Not shown any more, it goes on.
    phone.done(Command::Detach { channel: CHANNEL }).await;
    laptop.write("echo alone\r").await;
    laptop.row("alone").await;
}

/// `mphd join` starts one when the first does not answer yet.
#[tokio::test]
async fn a_home_has_one_hub() {
    let home = Home::new("one");
    let hub = Hub::start(&home).await;
    let mut second = home.mphd();
    second.env("MPHANT_LISTEN", "127.0.0.1:0");
    let output = tokio::task::spawn_blocking(move || second.output().unwrap()).await;
    let output = output.unwrap();
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success() && said.contains("another hub runs already"),
        "{said}"
    );
    // What leads to the first one still does.
    assert_eq!(
        std::fs::read_to_string(home.0.join("listen"))
            .unwrap()
            .trim(),
        hub.addr
    );
    drop(hub);
    Hub::start(&home).await;
}

#[tokio::test]
async fn sessions_outlive_the_hub() {
    let home = Home::new("restart");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let shell = laptop.open(&home.project(), None).await;
    laptop.attach(&shell, Some(viewport(80, 24))).await;
    laptop.write("kept=yes; echo said-before\r").await;
    laptop.row("said-before").await;
    laptop
        .done(Command::RenameSession {
            session: shell.clone(),
            name: Some("kept".into()),
        })
        .await;
    let agent = laptop.open(&home.project(), Some("claude")).await;
    let chat = || Command::SessionChat {
        session: agent.clone(),
        limit: 10,
    };
    laptop.ask(chat()).await;
    laptop.done(prompt(&agent, "hello")).await;
    laptop
        .until("the agent's answer", |d| {
            d.chat.iter().any(|m| m.role == Role::Agent)
        })
        .await;

    let addr = hub.addr.clone();
    drop(hub);
    let hub = Hub::listen(&home, &addr).await;
    let mut phone = Device::connect(&home, &hub, "phone", true).await;
    phone
        .until("both sessions", |d| {
            d.session(&shell).is_some_and(|s| s.name == "kept")
                && d.session(&agent)
                    .is_some_and(|s| s.agent.as_deref() == Some("claude") && s.chat)
        })
        .await;
    phone.attach(&shell, Some(viewport(80, 24))).await;
    phone.row("said-before").await;
    phone.write("echo kept=$kept\r").await;
    phone.row("kept=yes").await;

    let ServerMessage::SessionHistory { messages, .. } = phone.ask(chat()).await else {
        panic!("the conversation was not read");
    };
    let said: Vec<_> = messages.iter().map(|m| (m.role, m.text.as_str())).collect();
    assert_eq!(
        said,
        [(Role::User, "hello"), (Role::Agent, "you said hello")]
    );
}

#[tokio::test]
async fn an_agent_is_signed_in_to_and_started_with_a_choice() {
    let home = Home::new("choice");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let claude = laptop
        .claude(|claude| claude.account != AgentAccount::Unknown && claude.version.is_some())
        .await;
    assert_eq!(claude.account, AgentAccount::SignedOut);
    assert_eq!(claude.version.as_deref(), Some("2.1.358"));
    assert_eq!(claude.steps, [SetUpStep::SignIn]);

    let signs_in = Command::SetUpAgent {
        harness: "claude".into(),
        step: SetUpStep::SignIn,
        viewport: Some(viewport(80, 24)),
    };
    let ServerMessage::SessionOpened { session, .. } = laptop.ask(signs_in).await else {
        panic!("no session to sign in");
    };
    let listed = laptop.session(&session).unwrap();
    assert_eq!(
        (listed.name.as_str(), &listed.agent),
        ("Claude Code", &None)
    );
    laptop.attach(&session, Some(viewport(80, 24))).await;
    laptop.row("Paste code here:").await;
    laptop.write("right\r").await;
    laptop
        .until("the end of it", |d| d.session(&session).is_none())
        .await;
    let claude = laptop
        .claude(|claude| claude.account != AgentAccount::SignedOut && !claude.models.is_empty())
        .await;
    let with = "Claude Max".to_owned();
    assert_eq!(claude.account, AgentAccount::SignedIn { with });

    let mut start = NewSession {
        cwd: home.project().to_str().unwrap().into(),
        harness: Some("claude".into()),
        model: Some("opus-9".into()),
        effort: Some("high".into()),
        ..NewSession::default()
    };
    let why = laptop.refused(Command::NewSession(start.clone())).await;
    let models = "Take one of the models of Claude Code, not `opus-9`. It has opus.";
    assert_eq!(why, models);
    assert!(laptop.sessions.is_empty());
    start.model = Some("opus".into());
    let answer = laptop.ask(Command::NewSession(start)).await;
    assert!(
        matches!(answer, ServerMessage::SessionOpened { .. }),
        "{answer:?}"
    );
    let with = std::fs::read_to_string(home.user().join("started-with")).unwrap();
    assert!(with.contains(" --model opus --effort high"), "{with}");
}

#[tokio::test]
async fn an_agent_is_prompted_followed_and_answered() {
    let home = Home::new("agent");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let mut tablet = Device::connect(&home, &hub, "tablet", false).await;

    let ServerMessage::StartOptions { harnesses, .. } = laptop.ask(Command::StartOptions).await
    else {
        panic!("nothing to start");
    };
    let installed: Vec<_> = harnesses
        .iter()
        .filter(|h| h.installed)
        .map(|h| h.name.as_str())
        .collect();
    assert_eq!(installed, ["claude"]);

    let session = laptop.open(&home.project(), Some("claude")).await;
    let listed = laptop.session(&session).unwrap();
    assert_eq!(listed.agent.as_deref(), Some("claude"));
    assert!(listed.chat);
    let ServerMessage::StartOptions { folders, .. } = laptop.ask(Command::StartOptions).await
    else {
        panic!("nothing to start");
    };
    assert_eq!(Some(folders[0].path.as_str()), home.project().to_str());

    // Reading the conversation is looking: the tablet may.
    let chat = |limit| Command::SessionChat {
        session: session.clone(),
        limit,
    };
    let ServerMessage::SessionHistory { messages, .. } = tablet.ask(chat(10)).await else {
        panic!("no history");
    };
    assert_eq!(messages, []);
    // What stands in its text field makes way for the prompt.
    laptop.attach(&session, Some(viewport(80, 24))).await;
    laptop.write("left over").await;
    laptop.row("❯ left over").await;
    laptop.done(prompt(&session, "hello")).await;
    tablet
        .until("the answer", |d| {
            d.chat
                .iter()
                .any(|m| m.role == Role::Agent && m.text == "you said hello")
        })
        .await;

    // What a step was given and said is read when a device asks, the one
    // that only looks as well.
    let refused = tablet
        .refused(Command::StepDetail {
            session: session.clone(),
            seq: 1,
        })
        .await;
    assert_eq!(refused, "This step is not in the conversation any more.");
    laptop.done(prompt(&session, "list")).await;
    let ran = |m: &ChatMessage| m.role == Role::Action && m.done;
    tablet.until("the step", |d| d.chat.iter().any(ran)).await;
    let message = tablet.chat.iter().find(|m| ran(m)).unwrap().clone();
    let step = message.step.unwrap();
    assert_eq!((step.kind, &*step.title), (StepKind::Run, "Bash"));
    assert_eq!(
        (step.target.as_deref(), step.took_ms),
        (Some("ls"), Some(2000))
    );
    assert_eq!(message.text, "Bash: ls");
    let ServerMessage::StepDetail {
        input, output, cut, ..
    } = tablet
        .ask(Command::StepDetail {
            session: session.clone(),
            seq: message.seq,
        })
        .await
    else {
        panic!("no step");
    };
    assert_eq!(
        (&*input, output.as_deref(), cut),
        ("ls", Some("file.txt"), false)
    );

    // It asks something; the answer reaches only that question.
    laptop.done(prompt(&session, "permit")).await;
    laptop
        .until("the question", |d| {
            d.session(&session)
                .is_some_and(|s| s.status == SessionStatus::Blocked)
        })
        .await;
    let question = Command::Question {
        session: session.clone(),
    };
    let ServerMessage::Question {
        question: Some(asked),
        ..
    } = tablet.ask(question).await
    else {
        panic!("the question was not read");
    };
    assert_eq!(asked.kind, QuestionKind::Approval);
    assert!(asked.text.contains("rm -rf target"), "{}", asked.text);
    let refused = laptop.refused(prompt(&session, "never mind")).await;
    assert!(!refused.is_empty());
    let answer = |seen: &str| Command::Answer {
        session: session.clone(),
        seen: seen.into(),
        keys: vec!["1".into()],
        text: None,
    };
    assert_eq!(
        tablet.refused(answer(&asked.seen)).await,
        "this device is paired read-only"
    );
    let ServerMessage::Question { question, .. } = laptop.ask(answer("another")).await else {
        panic!("an answer to another question was pressed");
    };
    assert_eq!(question.unwrap().seen, asked.seen);
    laptop.done(answer(&asked.seen)).await;
    laptop.row("picked 1").await;
    laptop
        .until("the question gone", |d| {
            d.session(&session)
                .is_some_and(|s| s.status != SessionStatus::Blocked)
        })
        .await;

    // One answer takes words of one's own, the others do not.
    laptop.done(prompt(&session, "ask")).await;
    laptop
        .until("the second question", |d| {
            d.session(&session)
                .is_some_and(|s| s.status == SessionStatus::Blocked)
        })
        .await;
    let ServerMessage::Question {
        question: Some(asked),
        ..
    } = laptop
        .ask(Command::Question {
            session: session.clone(),
        })
        .await
    else {
        panic!("the second question was not read");
    };
    assert_eq!(asked.title.as_deref(), Some("Colour"));
    assert_eq!(asked.choices[0].detail.as_deref(), Some("Like a rose"));
    let writes: Vec<bool> = asked.choices.iter().map(|choice| choice.writes).collect();
    assert_eq!(writes, [false, true]);
    let words = |key: &str| Command::Answer {
        session: session.clone(),
        seen: asked.seen.clone(),
        keys: vec![key.into()],
        text: Some("a deep\nblue".into()),
    };
    assert_eq!(
        laptop.refused(words("1")).await,
        "This answer takes no words."
    );
    laptop.done(words("2")).await;
    laptop.row("picked 2, wrote a deep blue").await;
    laptop
        .until("that question gone", |d| {
            d.session(&session)
                .is_some_and(|s| s.status != SessionStatus::Blocked)
        })
        .await;

    // At work it can be stopped, and at rest that does nothing.
    laptop.done(prompt(&session, "work")).await;
    laptop.row("✻ Working… (esc to interrupt)").await;
    let stop = || Command::Stop {
        session: session.clone(),
    };
    laptop.done(stop()).await;
    laptop.row("interrupted").await;

    // A shell has no conversation, and no commands of an agent's.
    let shell = laptop.open(&home.project(), None).await;
    for device in [&mut laptop, &mut tablet] {
        let commands = Command::AgentCommands {
            session: shell.clone(),
        };
        let ServerMessage::AgentCommands { commands, .. } = device.ask(commands).await else {
            panic!("no commands are no error");
        };
        assert_eq!(commands, []);
    }
    let refused = laptop
        .refused(Command::SessionChat {
            session: shell,
            limit: 10,
        })
        .await;
    assert_eq!(
        refused,
        "this session's conversation cannot be read; read its terminal instead"
    );
}

#[tokio::test]
async fn keys_typed_before_a_question_was_seen_do_not_answer_it() {
    let home = Home::new("early-keys");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let session = laptop.open(&home.project(), Some("claude")).await;
    laptop.attach(&session, Some(viewport(80, 24))).await;
    laptop.done(prompt(&session, "hello")).await;
    laptop.row("⏺ you said hello").await;
    laptop.write("permit twice\r").await;
    // `Enter` goes on, as fast as the question comes.
    for _ in 0..2 {
        laptop.row("❯ 1. Yes").await;
        for key in ["\r", "1", "\r", "y"] {
            laptop.write(key).await;
            sleep(Duration::from_millis(100)).await;
        }
        assert!(laptop.has_row("❯ 1. Yes"));
        sleep(Duration::from_millis(600)).await;
        laptop.write("1").await;
        laptop.until("the answer", |d| !d.has_row("❯ 1. Yes")).await;
    }
    laptop.row("picked 1 and 1").await;
}

#[tokio::test]
async fn a_command_taller_than_the_terminal_is_asked_about_whole() {
    let home = Home::new("tall-question");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let session = laptop.open(&home.project(), Some("claude")).await;
    laptop.attach(&session, Some(viewport(80, 24))).await;
    laptop.done(prompt(&session, "hello")).await;
    laptop.row("⏺ you said hello").await;
    laptop.write("permit long\r").await;
    laptop
        .until("the question", |d| {
            d.session(&session)
                .is_some_and(|s| s.status == SessionStatus::Blocked)
        })
        .await;
    let question = || Command::Question {
        session: session.clone(),
    };
    let answer = |seen: &str| Command::Answer {
        session: session.clone(),
        seen: seen.into(),
        keys: vec!["1".into()],
        text: None,
    };
    // None while its agent is about to draw the next one.
    let asked = |answer| match answer {
        ServerMessage::Question { question, .. } => question,
        answer => panic!("{answer:?}"),
    };
    let whole = |first: &str| {
        let steps: String = (2..200).map(|n| format!("echo step {n}\n")).collect();
        format!("rm -rf {first}\n{steps}cargo build")
    };
    let first = asked(laptop.ask(question()).await).expect("a question");
    assert_eq!(first.kind, QuestionKind::Approval);
    assert_eq!(first.code, Some(whole("one")));
    assert!(!first.cut);
    // It is the same however often one asks.
    assert_eq!(asked(laptop.ask(question()).await).as_ref(), Some(&first));

    // Of all who answer at once, one does.
    let mut phones = Vec::new();
    for n in 1..5 {
        phones.push(Device::connect(&home, &hub, &format!("phone {n}"), true).await);
    }
    let all = phones.iter_mut().chain([&mut laptop]);
    let answers = join_all(all.map(|device| device.ask(answer(&first.seen)))).await;
    let taken = |answer: &&ServerMessage| matches!(answer, ServerMessage::Done { .. });
    assert_eq!(answers.iter().filter(taken).count(), 1, "{answers:?}");

    // The next one shows the same rows, and the transcript does not have it: its
    // agent shows it whole while the hub gives it room.
    let second = async {
        loop {
            let next = asked(laptop.ask(question()).await);
            if let Some(next) = next.filter(|next| next.code == Some(whole("two"))) {
                return next;
            }
            sleep(Duration::from_millis(100)).await;
        }
    };
    // Whoever answers what was shown before answers nothing, at any moment.
    let again = join_all(phones.iter_mut().map(|phone| async {
        loop {
            asked(phone.ask(answer(&first.seen)).await);
        }
    }));
    let second = tokio::select! {
        second = timeout(WAIT, second) => second.expect("another question"),
        _ = again => unreachable!("they go on"),
    };
    assert!(!second.cut);
    assert_eq!(asked(laptop.ask(question()).await).as_ref(), Some(&second));
    let refused = asked(laptop.ask(answer(&first.seen)).await);
    assert_eq!(refused.as_ref(), Some(&second));
    // The device sees the terminal at its own size as if nothing had been.
    laptop.row(" ↑ 189 more lines").await;
    let (_, state) = &laptop.screens[&CHANNEL];
    assert_eq!((state.cols, state.rows), (80, 24));
    laptop.done(answer(&second.seen)).await;
    laptop.row("picked 1 and 1").await;
}

#[tokio::test]
async fn a_message_sent_while_its_agent_starts_arrives_once() {
    let home = Home::new("starts");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let mut phone = Device::connect(&home, &hub, "phone", true).await;
    let folder = home.project();
    std::fs::write(folder.join("slow"), "").unwrap();

    // As soon as the session is on the list, before anything runs in it.
    let opens = laptop.open(&folder, Some("claude"));
    let sends = async {
        phone.until("the session", |d| !d.sessions.is_empty()).await;
        phone.done(prompt("1", "hello early")).await;
    };
    let (session, ()) = tokio::join!(opens, sends);
    let said = |d: &Device| {
        let mut said = d.chat.iter().filter(|m| m.role == Role::Agent);
        said.any(|m| m.text == "you said hello early")
    };
    let chat = Command::SessionChat {
        session: session.clone(),
        limit: 10,
    };
    let ServerMessage::SessionHistory { messages, .. } = laptop.ask(chat).await else {
        panic!("no history");
    };
    laptop.chat = messages;
    laptop.until("the answer", said).await;
    let mine = laptop.chat.iter().filter(|m| m.role == Role::User);
    let mine: Vec<&str> = mine.map(|m| m.text.as_str()).collect();
    assert_eq!(mine, ["hello early"]);

    // With the first message given along, and right after it opened.
    for early in [true, false] {
        let open = Command::NewSession(NewSession {
            cwd: folder.to_str().unwrap().into(),
            harness: Some("claude".into()),
            text: early.then(|| "hello again".into()),
            viewport: Some(viewport(80, 24)),
            ..NewSession::default()
        });
        let ServerMessage::SessionOpened {
            session,
            unsent: None,
            ..
        } = laptop.ask(open).await
        else {
            panic!("the message was not sent");
        };
        if !early {
            laptop.done(prompt(&session, "hello again")).await;
        }
        laptop.attach(&session, Some(viewport(80, 24))).await;
        laptop.row("⏺ you said hello again").await;
        laptop.done(Command::Detach { channel: CHANNEL }).await;
    }

    // One that puts a question over its first screen: the message neither
    // disappears behind it nor answers it.
    std::fs::rename(folder.join("slow"), folder.join("curious")).unwrap();
    let session = laptop.open(&folder, Some("claude")).await;
    let refused = laptop.refused(prompt(&session, "hello")).await;
    assert_eq!(refused, "Answer what it asks first.");
    assert!(!folder.join("tour").exists());
    laptop.done(keys(&session, &["2"])).await;
    laptop.attach(&session, Some(viewport(80, 24))).await;
    // Whatever its status says so soon.
    laptop.row("  ? for shortcuts").await;
    laptop.done(prompt(&session, "hello")).await;
    laptop.row("⏺ you said hello").await;
    laptop.done(Command::Detach { channel: CHANNEL }).await;

    // One that ends before it takes anything leaves a shell, which must not
    // run the message.
    std::fs::remove_file(folder.join("curious")).unwrap();
    let ends = "#!/bin/sh\nuntil [ -e \"$HOME/ends\" ]; do sleep 0.05; done\n";
    program::write(&home.user().join("bin/claude"), ends);
    let opens = laptop.open(&folder, Some("claude"));
    let sends = async {
        phone
            .until("the last session", |d| d.sessions.len() == 5)
            .await;
        // The hub has it by then, and waits for the agent.
        let ends = async {
            sleep(Duration::from_secs(4)).await;
            std::fs::write(home.user().join("ends"), "").unwrap();
        };
        tokio::join!(phone.refused(prompt("5", "echo ran")), ends).0
    };
    let (_, refused) = tokio::join!(opens, sends);
    assert_eq!(refused, "Its terminal says why it did not start.");

    // Nor must it when the agent showed its field and ended then.
    let ends = "#!/bin/bash\nrule=$(printf '─%.0s' {1..40})\n\
        printf '\\033[H\\033[2J%s\\n❯ \\n%s\\n  ? for shortcuts\\033[2;3H' \"$rule\" \"$rule\"\n\
        until [ -e \"$HOME/breaks\" ]; do sleep 0.05; done\n\
        printf '\\033[H\\033[2Jit broke\\n'\n";
    program::write(&home.user().join("bin/claude"), ends);
    let session = laptop.open(&folder, Some("claude")).await;
    laptop.attach(&session, Some(viewport(80, 24))).await;
    std::fs::write(home.user().join("breaks"), "").unwrap();
    laptop.row("it broke").await;
    laptop
        .until("the shell", |d| {
            d.session(&session).is_some_and(|s| s.agent.is_none())
        })
        .await;
    let refused = laptop.refused(prompt(&session, "echo ran")).await;
    assert!(refused.contains("it has ended"), "{refused}");
}

#[tokio::test]
async fn ctrl_c_ends_a_flood_nobody_reads() {
    let home = Home::new("flood");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let session = laptop.open(&home.project(), None).await;
    laptop.attach(&session, Some(viewport(80, 24))).await;
    // What it read so far gave its room back.
    (laptop.reads, laptop.taken) = (false, 0);
    laptop.write("yes flooded\r").await;
    // Where the hub leaves output out, less than the whole window comes.
    let window = WINDOW as usize;
    laptop
        .until("half the window", |d| d.taken >= window / 2)
        .await;
    // Nothing comes beyond the room it gave, and typing is heard still.
    let quiet = Duration::from_millis(500);
    while timeout(quiet, laptop.step()).await.is_ok() {
        assert!(laptop.taken <= window, "more came than there was room for");
    }
    laptop.write("\x03").await;
    laptop.write("echo over\r").await;
    laptop.reads = true;
    let room = Frame::Credit {
        channel: CHANNEL,
        bytes: WINDOW,
    };
    laptop.hub.send_frame(room).await.unwrap();
    laptop.row("over").await;
}

#[tokio::test]
async fn a_folder_is_found_by_its_name_and_no_other_program() {
    let home = Home::new("folders");
    let below = |path: &str| home.user().canonicalize().unwrap().join(path);
    for folder in ["shop", "Documents/shopping"] {
        std::fs::create_dir_all(home.user().join(folder)).unwrap();
    }
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let find = async |laptop: &mut Device| loop {
        let find = Command::FindFolders {
            query: "sho".into(),
            limit: 9,
        };
        let ServerMessage::FoundFolders {
            folders,
            more,
            closed,
            ..
        } = laptop.ask(find).await
        else {
            panic!("no folders");
        };
        if !more {
            let path = |path: &str| Path::new(path).canonicalize().unwrap();
            let folders: Vec<_> = folders.iter().map(|one| path(&one.path)).collect();
            let closed: Vec<_> = closed.iter().map(|one| path(one)).collect();
            break (folders, closed);
        }
    };
    let (folders, closed) = find(&mut laptop).await;
    assert_eq!(folders[0], below("shop"));
    let asks = cfg!(target_os = "macos");
    assert_eq!(folders.len(), if asks { 1 } else { 2 });
    assert_eq!(
        closed,
        if asks {
            vec![below("Documents")]
        } else {
            vec![]
        }
    );

    // Who looks into it is asked by the system, and then the search may too.
    let path = "~/Documents".into();
    laptop.ask(Command::Folders { path }).await;
    let (folders, closed) = find(&mut laptop).await;
    assert_eq!(folders, [below("shop"), below("Documents/shopping")]);
    assert!(closed.is_empty(), "{closed:?}");
}

#[tokio::test]
async fn a_read_only_device_changes_nothing() {
    let home = Home::new("readonly");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let mut tablet = Device::connect(&home, &hub, "tablet", false).await;
    let session = laptop.open(&home.project(), None).await;
    let id = || session.clone();
    for refused in [
        Command::StartOptions,
        Command::Folders { path: "~".into() },
        Command::FindFolders {
            query: "pro".into(),
            limit: 9,
        },
        Command::NewSession(NewSession {
            cwd: "~".into(),
            ..NewSession::default()
        }),
        Command::CloseSession {
            session: id(),
            remove_worktree: true,
        },
        Command::RenameSession {
            session: id(),
            name: Some("mine".into()),
        },
        prompt(&session, "echo typed"),
        Command::Stop { session: id() },
        keys(&session, &["enter"]),
        Command::Upload {
            name: "a.txt".into(),
            size: 1,
            channel: 1,
        },
        Command::Notify {
            title: "hi".into(),
            body: String::new(),
            session: None,
        },
    ] {
        assert_eq!(
            tablet.refused(refused).await,
            "this device is paired read-only"
        );
    }
    let ServerMessage::Text { text, .. } = tablet
        .ask(Command::Read {
            session: id(),
            lines: 50,
        })
        .await
    else {
        panic!("a read-only device cannot read");
    };
    assert!(!text.contains("typed"), "{text}");
    laptop.until("the list", |d| !d.sessions.is_empty()).await;
    assert_eq!(laptop.session(&session).unwrap().name, "proj");
    let gone = Command::Read {
        session: "99".into(),
        lines: 5,
    };
    assert_eq!(tablet.refused(gone).await, "no such session");
}

#[tokio::test]
async fn a_file_taken_back_halfway_leaves_nothing() {
    let home = Home::new("takenback");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let half = vec![7; 30_000];
    let upload = Command::Upload {
        name: "photo.png".into(),
        size: 2 * half.len() as u64,
        channel: 3,
    };
    let data = Frame::Data {
        channel: 3,
        bytes: &half,
    };
    let kept = || std::fs::read_dir(home.0.join("uploads")).unwrap().count();
    laptop.hub.send(upload.clone()).await.unwrap();
    laptop.hub.send_frame(data).await.unwrap();
    laptop.ask(Command::Usage { zone: None }).await;
    assert_eq!(kept(), 1, "it is on its way");
    laptop.done(Command::Detach { channel: 3 }).await;
    assert_eq!(kept(), 0);

    // Its channel is free, also for what comes the other way.
    laptop.hub.send(upload.clone()).await.unwrap();
    laptop.hub.send_frame(data).await.unwrap();
    laptop.done(Command::Detach { channel: 3 }).await;
    let session = laptop.open(&home.project(), None).await;
    std::fs::write(home.project().join("big"), vec![7; 2 * WINDOW as usize]).unwrap();
    laptop.reads = false;
    for _ in 0..2 {
        let download = Command::Download {
            session: session.clone(),
            path: "big".into(),
            channel: 3,
            part: None,
            page: None,
        };
        let answer = laptop.ask(download).await;
        assert!(
            matches!(answer, ServerMessage::Download { .. }),
            "{answer:?}"
        );
        laptop.done(Command::Detach { channel: 3 }).await;
    }
}

#[tokio::test]
async fn files_go_to_the_hub_and_back() {
    let home = Home::new("transfer");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let mut tablet = Device::connect(&home, &hub, "tablet", false).await;
    let session = laptop.open(&home.project(), None).await;

    // Larger than the room a device gives at first.
    let photo: Vec<u8> = (0..3 * WINDOW).map(|n| (n % 251) as u8).collect();
    let upload = |size: usize| Command::Upload {
        name: "photo.PNG".into(),
        size: size as u64,
        channel: 3,
    };
    laptop.hub.send(upload(photo.len())).await.unwrap();
    for bytes in photo.chunks(30_000) {
        let frame = Frame::Data { channel: 3, bytes };
        laptop.hub.send_frame(frame).await.unwrap();
    }
    let answer = timeout(WAIT, async {
        loop {
            if let Some(answer) = laptop.step().await {
                return answer;
            }
        }
    });
    let ServerMessage::Uploaded { path, .. } = answer.await.unwrap() else {
        panic!("the file did not arrive");
    };
    assert!(
        Path::new(&path).starts_with(home.0.join("uploads")) && path.ends_with(".png"),
        "{path}"
    );
    assert_eq!(std::fs::read(&path).unwrap(), photo);
    let refused = laptop
        .refused(upload(MAX_TRANSFER_BYTES as usize + 1))
        .await;
    assert_eq!(refused, "a file has at most 32 MiB");

    // In the conversation it is a file again, called as it was.
    let wide = Command::NewSession(NewSession {
        cwd: home.project().to_str().unwrap().into(),
        harness: Some("claude".into()),
        // The stand-in's text field has one row.
        viewport: Some(viewport(250, 24)),
        ..NewSession::default()
    });
    let ServerMessage::SessionOpened {
        session: claude, ..
    } = laptop.ask(wide).await
    else {
        panic!("no session opened");
    };
    laptop.done(prompt(&claude, &path)).await;
    let chat = Command::SessionChat {
        session: claude.clone(),
        limit: 10,
    };
    let sent = timeout(WAIT, async {
        loop {
            let ServerMessage::SessionHistory { messages, .. } = laptop.ask(chat.clone()).await
            else {
                panic!("no history");
            };
            if let Some(sent) = messages.into_iter().find(|m| m.role == Role::User) {
                return sent;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    });
    let sent = sent.await.expect("the message is in the conversation");
    let file = MessageFile {
        name: "photo.PNG".into(),
        path: path.clone(),
        picture: true,
        size: Some(photo.len() as u64),
    };
    assert_eq!((sent.text.as_str(), sent.files), ("", vec![file]));

    // An absolute path only for a device that may type anyway.
    let download = |path: &str| Command::Download {
        session: session.clone(),
        path: path.into(),
        channel: 4,
        part: None,
        page: None,
    };
    let refused = tablet.refused(download(&path)).await;
    assert!(refused.contains("read-only"), "{refused}");
    std::fs::write(home.project().join("chart.svg"), &photo).unwrap();
    std::fs::write(home.user().join("private"), "x").unwrap();
    let refused = tablet.refused(download("../private")).await;
    assert!(refused.contains("not inside"), "{refused}");
    for (device, path) in [(&mut laptop, path.as_str()), (&mut tablet, "chart.svg")] {
        let ServerMessage::Download { size, .. } = device.ask(download(path)).await else {
            panic!("`{path}` was not sent");
        };
        assert_eq!(size, photo.len() as u64);
        device
            .until("the whole file", |d| {
                d.files.get(&4).is_some_and(|got| got.len() == photo.len())
            })
            .await;
        assert!(device.files[&4] == photo);
        // The channel is free again.
        device.files.clear();
        assert!(matches!(
            device.ask(download("chart.svg")).await,
            ServerMessage::Download { .. }
        ));
    }
}

fn git(dir: &Path, args: &[&str]) {
    let status = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}

#[tokio::test]
async fn a_hub_whose_path_has_no_git_still_tells_repository_and_branch() {
    let home = Home::new("no-git");
    let repo = home.project();
    git(&repo, &["init", "-q", "-b", "main"]);
    // All it finds by name is what it asks for the machine's name.
    let path = home.user().join("bin");
    std::os::unix::fs::symlink("/bin/hostname", path.join("hostname")).unwrap();
    let mut mphd = home.mphd();
    mphd.env("MPHANT_LISTEN", "127.0.0.1:0").env("PATH", path);
    let hub = Hub::run(&home, &mut mphd).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let session = laptop.open(&repo, None).await;
    laptop
        .until("the branch", |d| {
            d.session(&session).is_some_and(|s| {
                s.repo.as_deref() == Some("proj") && s.branch.as_deref() == Some("main")
            })
        })
        .await;
}

#[tokio::test]
async fn others_on_the_machine_do_not_see_what_is_read_of_a_repository() {
    let home = Home::new("shared-tmp");
    let repo = home.project();
    git(&repo, &["init", "-q", "-b", "main"]);
    // Git runs this for each file it reads, with the index it uses.
    let seen = home.user().join("seen");
    let spy = format!(
        "ls -ld \"$(dirname \"$GIT_INDEX_FILE\")\" > '{}'; cat",
        seen.display()
    );
    git(&repo, &["config", "filter.spy.clean", &spy]);
    std::fs::write(repo.join(".gitattributes"), "*.txt filter=spy\n").unwrap();
    std::fs::write(repo.join("a.txt"), "one\n").unwrap();
    // A folder for temporary files that everybody has, as on Linux.
    let shared = home.user().join("tmp");
    std::fs::create_dir(&shared).unwrap();
    std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o777)).unwrap();
    let mut mphd = home.mphd();
    mphd.env("MPHANT_LISTEN", "127.0.0.1:0")
        .env("TMPDIR", &shared);
    let hub = Hub::run(&home, &mut mphd).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let session = laptop.open(&repo, None).await;
    laptop.attach(&session, None).await;
    laptop
        .until("the changes", |d| {
            d.session(&session).is_some_and(|s| s.changes.is_some())
        })
        .await;
    let seen = std::fs::read_to_string(seen).unwrap();
    assert!(seen.starts_with("drwx------"), "{seen}");
}

#[tokio::test]
async fn a_session_shows_its_files_and_what_a_turn_changed() {
    let home = Home::new("worktree");
    let repo = home.project();
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::create_dir_all(repo.join("target")).unwrap();
    std::fs::write(repo.join("src/call.rs"), "fn Call() {}\n").unwrap();
    std::fs::write(repo.join("file.txt"), "one\n").unwrap();
    std::fs::write(repo.join("target/out"), "Call\n").unwrap();
    std::fs::write(repo.join(".gitignore"), "target/\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "start"]);
    std::fs::write(repo.join("notes.txt"), "before the turn\n").unwrap();

    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let mut tablet = Device::connect(&home, &hub, "tablet", false).await;
    let session = laptop.open(&repo, Some("claude")).await;
    laptop
        .until("the branch", |d| {
            d.session(&session).is_some_and(|s| {
                s.repo.as_deref() == Some("proj") && s.branch.as_deref() == Some("main")
            })
        })
        .await;

    let id = || session.clone();
    let files = |path: &str| Command::Files {
        session: id(),
        path: path.into(),
    };
    let ServerMessage::Files { entries, .. } = tablet.ask(files("")).await else {
        panic!("no listing");
    };
    let names: Vec<_> = entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["src", ".gitignore", "file.txt", "notes.txt"]);
    assert_eq!(
        tablet.refused(files("..")).await,
        "`..` is not inside the session's folder"
    );
    let read = Command::ReadFile {
        session: id(),
        path: "file.txt".into(),
    };
    let ServerMessage::FileText { body, .. } = tablet.ask(read).await else {
        panic!("no text");
    };
    assert_eq!(
        body,
        FileBody::Text {
            text: "one\n".into()
        }
    );
    let find = Command::FindFiles {
        session: id(),
        query: "call".into(),
        limit: 10,
    };
    let ServerMessage::FoundFiles { files, .. } = tablet.ask(find).await else {
        panic!("no files");
    };
    assert_eq!(files, ["src/call.rs"]);
    let find = Command::FindText {
        session: id(),
        query: "Call".into(),
        limit: 10,
    };
    let ServerMessage::FoundText { matches, .. } = tablet.ask(find).await else {
        panic!("no lines");
    };
    let found: Vec<_> = matches.iter().map(|m| (m.path.as_str(), m.line)).collect();
    assert_eq!(found, [("src/call.rs", 1)]);

    // Attaching is looking: the new file counts.
    let changes = |files, added| {
        Some(Changes {
            files,
            added,
            removed: 0,
        })
    };
    tablet.attach(&session, None).await;
    laptop
        .until("the changes", |d| {
            d.session(&session)
                .is_some_and(|s| s.changes == changes(1, 1))
        })
        .await;

    // A turn: the agent goes to work, changes a file, and stops.
    laptop.done(prompt(&session, "work")).await;
    laptop
        .until("the agent at work", |d| {
            d.session(&session)
                .is_some_and(|s| s.status == SessionStatus::Working)
        })
        .await;
    // What the folder was like as the turn began is read by then.
    let read = async |device: &mut Device| {
        let turn = Command::Diff {
            session: session.clone(),
            turn: Some(1),
        };
        matches!(device.ask(turn).await, ServerMessage::Diff { .. })
    };
    while !read(&mut tablet).await {
        sleep(Duration::from_millis(50)).await;
    }
    std::fs::write(home.user().join("seen-at-work"), "").unwrap();
    laptop
        .until("the end of the turn", |d| {
            d.session(&session)
                .is_some_and(|s| s.status == SessionStatus::Done)
        })
        .await;
    // Nobody looks, and what the turn changed counts all the same.
    laptop
        .until("the changes of the turn", |d| {
            d.session(&session)
                .is_some_and(|s| s.changes == changes(2, 2))
        })
        .await;
    let diff = |turn| Command::Diff {
        session: id(),
        turn,
    };
    // The folder is read as the turn ends, which takes git a moment.
    let (files, turns) = loop {
        let ServerMessage::Diff { files, turns, .. } = tablet.ask(diff(None)).await else {
            panic!("no diff");
        };
        if turns.iter().all(|turn| turn.files.is_some()) {
            break (files, turns);
        }
    };
    let paths: Vec<_> = files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["file.txt", "notes.txt"]);
    assert_eq!((turns[0].number, turns[0].files), (1, Some(1)));
    let ServerMessage::Diff { files, .. } = tablet.ask(diff(Some(1))).await else {
        panic!("no turn diff");
    };
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].hunks[0].lines, [" one", "+two"]);
    assert_eq!(tablet.refused(diff(Some(7))).await, "no such turn");

    // Seen on one device, it is idle for all.
    tablet.done(Command::Seen { session: id() }).await;
    laptop
        .until("the turn seen", |d| {
            d.session(&session)
                .is_some_and(|s| s.status == SessionStatus::Idle)
        })
        .await;
}

#[tokio::test]
async fn usage_is_read_from_what_the_engines_recorded() {
    use std::io::Write;

    let home = Home::new("usage");
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/usage");
    let sessions = home.user().join(".codex/sessions/2026/12/11");
    std::fs::create_dir_all(&sessions).unwrap();
    std::fs::copy(
        fixtures.join("claude.json"),
        home.user().join(".claude.json"),
    )
    .unwrap();
    let rollout = "rollout-2026-12-11T06-45-45-00000000-0000-0000-0000-000000000002.jsonl";
    std::fs::copy(
        fixtures.join("codex/2026/12/11").join(rollout),
        sessions.join(rollout),
    )
    .unwrap();
    let hub = Hub::start(&home).await;
    // Reading usage is no control.
    let mut tablet = Device::connect(&home, &hub, "tablet", false).await;

    let ServerMessage::Usage { engines, .. } = tablet.ask(Command::Usage { zone: None }).await
    else {
        panic!("no usage");
    };
    let read: Vec<(&str, Vec<u32>)> = engines
        .iter()
        .map(|e| {
            (
                e.engine.as_str(),
                e.windows.iter().map(|w| w.minutes).collect(),
            )
        })
        .collect();
    assert_eq!(
        read,
        [
            ("claude", vec![300, 10_080, 10_080, 10_080]),
            ("codex", vec![300, 10_080])
        ]
    );

    // Whose they are is told, by name only where the device has control.
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let mut names = Vec::new();
    for device in [&mut laptop, &mut tablet] {
        let ServerMessage::Usage { readings, .. } = device.ask(Command::Usage { zone: None }).await
        else {
            panic!("no usage");
        };
        let account = readings[0].account.clone().unwrap();
        assert!(account.user.is_some() && account.org.is_some());
        names.push((account.name, account.plan));
    }
    let ann = (Some("ann@example.com".into()), Some("Max 5x".into()));
    assert_eq!(names, [ann, (None, None)]);

    // Tool output is not a new quota reading. Even if a single entry fills
    // the end of the rollout, the next poll should still show both engines.
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(sessions.join(rollout))
        .unwrap();
    let output = json!({"type": "response_item", "payload": {
        "type": "function_call_output", "output": "x".repeat(2 << 20)
    }});
    writeln!(file, "{output}").unwrap();
    let ServerMessage::Usage { engines: next, .. } =
        tablet.ask(Command::Usage { zone: None }).await
    else {
        panic!("no usage");
    };
    assert_eq!(next, engines);

    // A newer reading wins even when a block boundary splits its record.
    let reading = json!({"timestamp": "2026-12-11T07:00:00Z", "payload": {
        "rate_limits": {"primary": {"used_percent": 42, "window_minutes": 300}}
    }});
    writeln!(file, "{reading}").unwrap();
    writeln!(file, "{}", " ".repeat((1 << 20) - 64)).unwrap();
    let ServerMessage::Usage { engines, .. } = tablet.ask(Command::Usage { zone: None }).await
    else {
        panic!("no usage");
    };
    assert_eq!(engines[1].windows[0].used_percent, 42);
}

#[tokio::test]
async fn what_a_key_paid_is_told_for_the_day_of_the_device() {
    let home = Home::new("spent");
    let pi = home.user().join(".pi/agent");
    std::fs::create_dir_all(pi.join("sessions")).unwrap();
    let auth = json!({ "openrouter": { "type": "api_key", "key": "x" } });
    std::fs::write(pi.join("auth.json"), auth.to_string()).unwrap();
    let answer = json!({
        "type": "message", "id": "a1", "timestamp": jiff::Timestamp::now().to_string(),
        "message": { "role": "assistant", "provider": "openrouter",
            "usage": { "input": 4, "output": 6, "cost": { "total": 0.25 } } }
    });
    std::fs::write(pi.join("sessions/a.jsonl"), format!("{answer}\n")).unwrap();
    let hub = Hub::start(&home).await;
    let mut tablet = Device::connect(&home, &hub, "tablet", false).await;
    let zone = Some("Asia/Tokyo".into());
    let ServerMessage::Usage { spent, .. } = tablet.ask(Command::Usage { zone }).await else {
        panic!("no usage");
    };
    let sum = UsageSum {
        cost: Some(250_000),
        tokens: 10,
        unpriced: 0,
    };
    let paid = UsageSpent {
        harness: "pi".into(),
        provider: "openrouter".into(),
        today: sum,
        month: sum,
    };
    assert_eq!(spent, [paid]);
}

/// One entry of the stand-in's transcript, the `n`th.
fn entry(n: usize) -> String {
    let (role, before) = if n % 2 == 1 {
        ("user", n - 1)
    } else {
        ("assistant", n - 1)
    };
    format!(
        r#"{{"type":"{role}","uuid":"u{n}","parentUuid":"u{before}","timestamp":"2026-12-25T00:00:00Z","message":{{"role":"{role}","content":[{{"type":"text","text":"message {n}"}}]}}}}"#
    ) + "\n"
}

/// Opened by one device, a long conversation used to be told to all of them,
/// message by message. That dropped whoever did not keep up, which came back
/// and began it anew, for days.
#[tokio::test(flavor = "multi_thread")]
async fn a_long_conversation_arrives_whole_and_drops_nobody() {
    let home = Home::new("long");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let session = laptop.open(&home.project(), Some("claude")).await;
    laptop.done(prompt(&session, "hello")).await;
    let mut transcript = std::fs::File::options()
        .append(true)
        .open(transcript(&home).await)
        .unwrap();
    // Once the hub knows where the conversation is, nobody follows it.
    let asked = Command::SessionChat {
        session: session.clone(),
        limit: 1000,
    };
    let known = async {
        loop {
            let answer = laptop.ask(asked.clone()).await;
            if matches!(answer, ServerMessage::SessionHistory { messages, .. } if messages.len() == 2)
            {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    timeout(WAIT, known).await.expect("it is not read");
    laptop.done(Command::LeaveSessionChat { session }).await;
    let long: String = (3..=2500).map(entry).collect();
    transcript.write_all(long.as_bytes()).unwrap();

    let device = async |name| Device::connect(&home, &hub, name, false).await.hub;
    let (mut reads, mut idles) = (device("reads").await, device("idles").await);
    let (heard, mut said) = unbounded_channel();
    tokio::spawn(async move {
        loop {
            let next = idles.recv().await.map(drop);
            let over = next.is_err();
            if heard.send(next).is_err() || over {
                return;
            }
        }
    });
    reads.send(asked).await.unwrap();
    // It goes on before, while and after that is answered.
    let writes = async {
        for n in 2501..=2600 {
            transcript.write_all(entry(n).as_bytes()).unwrap();
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    let mut messages = Vec::new();
    let mut again = Vec::new();
    let hears = async {
        while messages.last() != Some(&"message 2600".to_owned()) {
            match reads.recv().await.expect("it was dropped") {
                ServerMessage::SessionHistory { messages: all, .. } => {
                    assert!(messages.is_empty());
                    messages.extend(all.into_iter().map(|message| message.text));
                }
                ServerMessage::SessionChat { message, .. } if messages.contains(&message.text) => {
                    again.push(message.text);
                }
                ServerMessage::SessionChat { message, .. } => messages.push(message.text),
                _ => {}
            }
        }
    };
    let (_, heard) = tokio::join!(writes, timeout(WAIT, hears));
    heard.expect("the last message never came");
    let first = 2600 - messages.len() + 1;
    let wanted: Vec<_> = (first..=2600).map(|n| format!("message {n}")).collect();
    assert_eq!(messages, wanted);
    assert!(messages.len() >= 1000, "{}", messages.len());
    assert!(again.is_empty(), "{again:?}");
    while let Ok(heard) = said.try_recv() {
        heard.expect("the one that follows nothing was dropped");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_conversation_asked_for_again_is_followed_though_the_first_time_failed() {
    let home = Home::new("askedagain");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let shell = laptop.open(&home.project(), None).await;
    let large = MAX_TRANSFER_BYTES as usize;
    std::fs::write(home.project().join("large"), vec![7; large]).unwrap();
    let mut phone = Device::connect(&home, &hub, "phone", false).await;
    let download = Command::Download {
        session: shell.clone(),
        path: "large".into(),
        channel: 3,
        part: None,
        page: None,
    };
    phone.ask(download).await;
    // It reads nothing while more comes than the network holds, so that it is
    // told only later what became of its commands.
    let credit = Frame::Credit {
        channel: 3,
        bytes: large as u32,
    };
    phone.hub.send_frame(credit).await.unwrap();
    let moment = Duration::from_millis(500);
    tokio::time::sleep(moment).await;

    let next = shell.parse::<u64>().unwrap() + 1;
    let chat = Command::SessionChat {
        session: next.to_string(),
        limit: 10,
    };
    phone.hub.send(chat.clone()).await.unwrap();
    // The hub finds no such session before there is one.
    tokio::time::sleep(Duration::from_secs(4)).await;
    let claude = laptop.open(&home.project(), Some("claude")).await;
    assert_eq!(claude, next.to_string());
    phone.hub.send(chat).await.unwrap();
    tokio::time::sleep(moment).await;
    let mut answers = Vec::new();
    let answered = timeout(WAIT, async {
        while answers.len() < 2 {
            answers.extend(phone.step().await);
        }
    });
    answered.await.expect("no answers");
    let [first, second] = &answers[..] else {
        panic!("{answers:?}");
    };
    assert!(matches!(first, ServerMessage::Failed { .. }), "{first:?}");
    let is_history = matches!(second, ServerMessage::SessionHistory { .. });
    assert!(is_history, "{second:?}");
    laptop.done(prompt(&claude, "hello")).await;
    phone
        .until("what is said now", |d| {
            d.chat.iter().any(|said| said.text == "you said hello")
        })
        .await;
}

/// An app that sleeps while its system still takes bytes: it stays connected,
/// and what waits for it does not grow for as long as it sleeps.
#[tokio::test(flavor = "multi_thread")]
async fn a_device_that_stops_reading_stays_and_hears_only_what_it_would_keep() {
    const LAST: usize = 4000;
    let home = Home::new("stalled");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let session = laptop.open(&home.project(), Some("claude")).await;
    laptop.done(prompt(&session, "hello")).await;
    let mut transcript = std::fs::File::options()
        .append(true)
        .open(transcript(&home).await)
        .unwrap();
    let asked = Command::SessionChat {
        session: session.clone(),
        limit: 200,
    };
    let mut phone = Device::connect(&home, &hub, "phone", false).await;
    for device in [&mut laptop, &mut phone] {
        let answer = device.ask(asked.clone()).await;
        let is_history = matches!(answer, ServerMessage::SessionHistory { .. });
        assert!(is_history, "{answer:?}");
    }

    // From here on the phone reads nothing. What it is sent is far more than
    // the network holds.
    let long = "long ".repeat(1600);
    let is = |message: &ChatMessage, n: usize| message.text.ends_with(&format!("message {n}"));
    for n in 3..=LAST {
        let said = format!("message {n}");
        let entry = entry(n).replace(&said, &format!("{long}{said}"));
        transcript.write_all(entry.as_bytes()).unwrap();
        if n % 500 == 0 {
            laptop
                .until("what was written", |d| {
                    d.chat.last().is_some_and(|last| is(last, n))
                })
                .await;
        }
    }
    phone
        .until("the last message", |d| {
            d.chat.last().is_some_and(|last| is(last, LAST))
        })
        .await;
    let heard = phone.chat.len();
    assert!((1000..3000).contains(&heard), "{heard}");
    // All it needs to go on from: the latest, none left out.
    let latest = phone.chat.iter().rev().zip((3..=LAST).rev()).take(1000);
    for (message, n) in latest {
        assert!(is(message, n), "message {n} is missing");
    }
}

#[tokio::test]
async fn an_earlier_conversation_is_found_by_what_was_said_in_it() {
    let home = Home::new("found");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let mut tablet = Device::connect(&home, &hub, "tablet", false).await;
    let session = laptop.open(&home.project(), Some("claude")).await;
    laptop.done(prompt(&session, "where is the loom")).await;
    transcript(&home).await;
    laptop
        .until("the conversation", |d| {
            d.session(&session)
                .is_some_and(|s| s.conversation.is_some())
        })
        .await;

    let find = |query: &str| Command::FindConversations {
        query: query.into(),
        limit: 10,
    };
    let ServerMessage::FoundConversations {
        found, truncated, ..
    } = laptop.ask(find("the loom")).await
    else {
        panic!("nothing found");
    };
    let [one] = &found[..] else {
        panic!("{found:?}");
    };
    assert!(!truncated);
    // The stand-in says it again.
    assert_eq!(
        (one.role, one.text.as_str(), one.messages),
        (Role::Agent, "you said where is the loom", 2)
    );
    assert_eq!(one.conversation.title, "where is the loom");
    assert_eq!(one.conversation.session.as_ref(), Some(&session));
    // It looks beyond the sessions there are.
    assert_eq!(
        tablet.refused(find("the loom")).await,
        "this device is paired read-only"
    );
}

/// Where the stand-in of this home writes its only conversation.
async fn transcript(home: &Home) -> PathBuf {
    let projects = home.user().join(".claude/projects");
    let there = async {
        loop {
            let folders = std::fs::read_dir(&projects).into_iter().flatten();
            let files = folders.flat_map(|folder| std::fs::read_dir(folder.unwrap().path()));
            let mut files = files.flatten().map(|file| file.unwrap().path());
            if let Some(file) = files.next()
                && std::fs::read_to_string(&file).unwrap().lines().count() == 2
            {
                return file;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    timeout(WAIT, there).await.expect("nothing was written")
}
