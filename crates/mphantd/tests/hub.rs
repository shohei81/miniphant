//! End-to-end tests: a real hub on a loopback port, a real client, and a
//! scripted stand-in for herdr.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use mphant_client::{Client, Connection, Error, Machine, Notice, Observer, Status};
use mphant_protocol::{
    Approval, Bot, Command, PairingCode, PairingLink, Routine, ServerMessage, Session,
};
use mphantd::vault::{Backend, Vault};
use mphantd::{Config, devices};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, UnixListener};
use tokio::sync::{broadcast, mpsc};
use tokio::time::timeout;

const WAIT: Duration = Duration::from_secs(5);

/// A private directory removed when the test ends.
struct Home(PathBuf);

impl Home {
    fn new(test: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("mphantd-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn config(home: &Path) -> Config {
    Config {
        home: home.to_owned(),
        herdr_socket: home.join("herdr.sock"),
        machine: "testbox".into(),
        cli: "/opt/mphant/bin/mphant".into(),
        routine_tick: Duration::from_millis(100),
        vault: Backend::File,
    }
}

/// Starts a hub and returns its address.
async fn start_hub(home: &Path) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let config = config(home);
    tokio::spawn(async move { mphantd::run(config, listener).await });
    addr
}

fn pair(home: &Path, name: &str, control: bool) -> PairingCode {
    PairingCode {
        fingerprint: mphantd::fingerprint(home).unwrap(),
        secret: devices::pair(home, name, control).unwrap(),
    }
}

/// Answers like herdr with two agents in one workspace, and forwards every
/// control request it receives. Starting an agent adds a third one in a new
/// workspace, announced to event subscribers; the kind `nonsense` is refused.
/// The latest event subscription is kept in `subscription.json`.
fn start_herdr(home: &Path) -> mpsc::UnboundedReceiver<Value> {
    let listener = UnixListener::bind(home.join("herdr.sock")).unwrap();
    let subscription = home.join("subscription.json");
    let (seen, requests) = mpsc::unbounded_channel();
    let started = Arc::new(AtomicBool::new(false));
    let (changes, _) = broadcast::channel::<()>(8);
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let seen = seen.clone();
            let started = started.clone();
            let changes = changes.clone();
            let subscription = subscription.clone();
            tokio::spawn(async move {
                let mut stream = BufReader::new(stream);
                let mut line = String::new();
                stream.read_line(&mut line).await.unwrap();
                let request: Value = serde_json::from_str(&line).unwrap();
                let method = request["method"].as_str().unwrap();
                let mut events = (method == "events.subscribe").then(|| changes.subscribe());
                let outcome = match method {
                    "events.subscribe" => {
                        std::fs::write(&subscription, request["params"].to_string()).unwrap();
                        Ok(json!({ "type": "subscription_started" }))
                    }
                    "session.snapshot" => {
                        let mut workspaces = vec![json!({ "workspace_id": "w1", "label": "api" })];
                        let mut agents = vec![
                            json!({
                                "agent": "codex", "agent_status": "blocked",
                                "workspace_id": "w1", "pane_id": "w1:p2",
                                "terminal_id": "term_a",
                                "terminal_title_stripped": "fix tests", "cwd": "/src",
                            }),
                            // Still launching: herdr has not detected a harness yet.
                            json!({
                                "name": "helper", "agent_status": "unknown",
                                "workspace_id": "w1", "pane_id": "w1:p3",
                                "terminal_id": "term_b", "launch_pending": true,
                            }),
                        ];
                        if started.load(Ordering::SeqCst) {
                            workspaces.push(json!({ "workspace_id": "w2", "label": "Mail bot" }));
                            agents.push(json!({
                                "agent": "opencode", "name": "mail", "agent_status": "idle",
                                "workspace_id": "w2", "pane_id": "w2:p1",
                                "terminal_id": "term_bot", "interactive_ready": true,
                            }));
                        }
                        Ok(json!({ "snapshot": { "workspaces": workspaces, "agents": agents } }))
                    }
                    // A busy full-screen agent has no scrollback to read.
                    "agent.read"
                        if request["params"]["target"] == "w1:p3"
                            && request["params"]["source"] == "recent" =>
                    {
                        Err(json!({ "code": "agent_not_idle", "message": "cannot read while busy" }))
                    }
                    "agent.read" if request["params"]["target"] == "w1:p3" => {
                        Ok(json!({ "read": { "text": "what is on screen\n" } }))
                    }
                    "agent.read" => {
                        seen.send(request.clone()).unwrap();
                        Ok(json!({ "read": { "text": "Allow? 1. Yes 2. No\n" } }))
                    }
                    "workspace.create" => {
                        seen.send(request.clone()).unwrap();
                        Ok(json!({ "root_pane": {
                            "pane_id": "w2:p1", "terminal_id": "term_bot", "workspace_id": "w2",
                        }}))
                    }
                    "agent.start" if request["params"]["kind"] == "nonsense" => {
                        Err(json!({ "code": "unknown_kind", "message": "no such agent kind" }))
                    }
                    "agent.start" => {
                        seen.send(request.clone()).unwrap();
                        started.store(true, Ordering::SeqCst);
                        let _ = changes.send(());
                        Ok(json!({ "type": "agent_started" }))
                    }
                    _ => {
                        seen.send(request.clone()).unwrap();
                        Ok(json!({ "type": "ok" }))
                    }
                };
                let reply = match outcome {
                    Ok(result) => json!({ "id": request["id"], "result": result }),
                    Err(error) => json!({ "id": request["id"], "error": error }),
                };
                let stream = stream.get_mut();
                stream
                    .write_all(format!("{reply}\n").as_bytes())
                    .await
                    .unwrap();
                // Event subscriptions stay open and hear about every change.
                while let Some(events) = &mut events
                    && events.recv().await.is_ok()
                {
                    let _ = stream.write_all(b"{\"event\":\"pane_updated\"}\n").await;
                }
            });
        }
    });
    requests
}

async fn online_sessions(hub: &mut Connection) -> Vec<Session> {
    loop {
        match timeout(WAIT, hub.recv()).await.unwrap().unwrap() {
            ServerMessage::Sessions {
                online: true,
                sessions,
                ..
            } => return sessions,
            _ => continue,
        }
    }
}

async fn online_session_id(hub: &mut Connection) -> String {
    online_sessions(hub).await.remove(0).id
}

#[tokio::test]
async fn launching_agent_without_a_harness_is_listed_by_name() {
    let home = Home::new("launching");
    let _herdr = start_herdr(&home.0);
    let addr = start_hub(&home.0).await;
    let code = pair(&home.0, "phone", false);
    let mut hub = Connection::connect(&addr, &code).await.unwrap();

    let sessions = online_sessions(&mut hub).await;
    let agents: Vec<_> = sessions.iter().map(|s| s.agent.as_str()).collect();
    assert_eq!(agents, ["codex", "helper"]);

    // The launching agent is busy, so its screen is read instead of its history.
    let read = Command::Read {
        session: sessions[1].id.clone(),
        lines: 20,
    };
    let ServerMessage::Text { text, .. } = hub.call(read).await.unwrap() else {
        panic!("read of a busy agent did not return its screen");
    };
    assert_eq!(text, "what is on screen\n");
}

#[tokio::test]
async fn paired_device_sees_offline_machine_without_herdr() {
    let home = Home::new("offline");
    let addr = start_hub(&home.0).await;
    let code = pair(&home.0, "phone", true);

    let mut hub = Connection::connect(&addr, &code).await.unwrap();
    let first = timeout(WAIT, hub.recv()).await.unwrap().unwrap();
    assert_eq!(
        first,
        ServerMessage::Sessions {
            machine: "testbox".into(),
            online: false,
            sessions: vec![],
        }
    );
}

#[tokio::test]
async fn unknown_secret_is_rejected() {
    let home = Home::new("rejected");
    let addr = start_hub(&home.0).await;
    let mut code = pair(&home.0, "phone", true);
    code.secret = "0".repeat(64);

    let result = Connection::connect(&addr, &code).await;
    assert!(matches!(result, Err(Error::Rejected)), "{:?}", result.err());
}

#[tokio::test]
async fn hub_with_another_certificate_is_not_trusted() {
    let home = Home::new("pinned");
    let impostor = Home::new("impostor");
    let code = pair(&home.0, "phone", true);
    // The impostor accepts the same secret but holds a different identity.
    std::fs::copy(
        home.0.join("devices.json"),
        impostor.0.join("devices.json"),
    )
    .unwrap();
    let addr = start_hub(&impostor.0).await;

    let result = Connection::connect(&addr, &code).await;
    assert!(matches!(result, Err(Error::Untrusted(_))), "{:?}", result.err());
}

#[tokio::test]
async fn revoking_a_device_closes_its_connection() {
    let home = Home::new("revoked");
    let addr = start_hub(&home.0).await;
    let code = pair(&home.0, "phone", true);
    let mut hub = Connection::connect(&addr, &code).await.unwrap();
    timeout(WAIT, hub.recv()).await.unwrap().unwrap();

    devices::revoke(&home.0, "phone").unwrap();

    // Whatever the hub had already sent still arrives; then it hangs up.
    let closed = loop {
        if let Err(e) = timeout(WAIT, hub.recv()).await.unwrap() {
            break e;
        }
    };
    assert!(matches!(closed, Error::Closed(_)), "{closed:?}");
    let again = Connection::connect(&addr, &code).await;
    assert!(matches!(again, Err(Error::Rejected)), "{:?}", again.err());
}

#[tokio::test]
async fn control_device_drives_the_session_by_pane() {
    let home = Home::new("control");
    let mut herdr = start_herdr(&home.0);
    let addr = start_hub(&home.0).await;
    let code = pair(&home.0, "laptop", true);
    let mut hub = Connection::connect(&addr, &code).await.unwrap();
    let session = online_session_id(&mut hub).await;
    assert_eq!(session, "term_a");

    let keys = Command::Keys {
        session: session.clone(),
        keys: vec!["1".into(), "enter".into()],
    };
    assert!(matches!(
        hub.call(keys).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    let sent = timeout(WAIT, herdr.recv()).await.unwrap().unwrap();
    assert_eq!(sent["method"], "agent.send_keys");
    assert_eq!(sent["params"], json!({ "target": "w1:p2", "keys": ["1", "enter"] }));

    let prompt = Command::Prompt {
        session: session.clone(),
        text: "run the tests".into(),
    };
    assert!(matches!(
        hub.call(prompt).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    let sent = timeout(WAIT, herdr.recv()).await.unwrap().unwrap();
    assert_eq!(sent["method"], "agent.prompt");
    assert_eq!(sent["params"]["text"], "run the tests");

    let read = Command::Read { session, lines: 5 };
    let ServerMessage::Text { text, .. } = hub.call(read).await.unwrap() else {
        panic!("read did not return a screen");
    };
    assert_eq!(text, "Allow? 1. Yes 2. No\n");

    let missing = Command::Read {
        session: "term_gone".into(),
        lines: 5,
    };
    let ServerMessage::Failed { message, .. } = hub.call(missing).await.unwrap() else {
        panic!("unknown session did not fail");
    };
    assert_eq!(message, "no such session");
}

#[tokio::test]
async fn read_only_device_can_read_but_not_control() {
    let home = Home::new("readonly");
    let mut herdr = start_herdr(&home.0);
    let addr = start_hub(&home.0).await;
    let code = pair(&home.0, "tablet", false);
    let mut hub = Connection::connect(&addr, &code).await.unwrap();
    let session = online_session_id(&mut hub).await;

    for refused in [
        Command::Prompt {
            session: session.clone(),
            text: "rm -rf".into(),
        },
        Command::Keys {
            session: session.clone(),
            keys: vec!["enter".into()],
        },
    ] {
        let ServerMessage::Failed { message, .. } = hub.call(refused).await.unwrap() else {
            panic!("read-only device was allowed to control");
        };
        assert_eq!(message, "this device is paired read-only");
    }

    let read = Command::Read { session, lines: 5 };
    assert!(matches!(
        hub.call(read).await.unwrap(),
        ServerMessage::Text { .. }
    ));
    // Only the read reached herdr.
    let sent = timeout(WAIT, herdr.recv()).await.unwrap().unwrap();
    assert_eq!(sent["method"], "agent.read");
    assert!(herdr.try_recv().is_err());
}

/// Forwards everything a [`Client`] reports.
struct Recorder(mpsc::UnboundedSender<Seen>);

#[derive(Debug)]
enum Seen {
    Status(Status),
    Machine(Machine),
    Bots(Vec<Bot>),
    Approvals(Vec<Approval>),
    Notice(Notice),
}

impl Observer for Recorder {
    fn status_changed(&self, status: Status) {
        let _ = self.0.send(Seen::Status(status));
    }

    fn machine_changed(&self, machine: Machine) {
        let _ = self.0.send(Seen::Machine(machine));
    }

    fn bots_changed(&self, bots: Vec<Bot>) {
        let _ = self.0.send(Seen::Bots(bots));
    }

    fn approvals_changed(&self, approvals: Vec<Approval>) {
        let _ = self.0.send(Seen::Approvals(approvals));
    }

    fn notice(&self, notice: Notice) {
        let _ = self.0.send(Seen::Notice(notice));
    }
}

async fn wait_for(seen: &mut mpsc::UnboundedReceiver<Seen>, wanted: impl Fn(&Seen) -> bool) {
    loop {
        let next = timeout(WAIT, seen.recv()).await.unwrap().unwrap();
        if wanted(&next) {
            return;
        }
    }
}

#[tokio::test]
async fn client_connects_once_the_hub_appears() {
    let home = Home::new("late");
    let code = pair(&home.0, "phone", true);
    // Reserve a port, then leave it closed until the client has failed once.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);

    let (events, mut seen) = mpsc::unbounded_channel();
    let _client = Client::start(addr.to_string(), code, Arc::new(Recorder(events)));
    wait_for(&mut seen, |s| {
        matches!(s, Seen::Status(Status::Retrying(Error::Unreachable(_))))
    })
    .await;

    let config = config(&home.0);
    let listener = TcpListener::bind(addr).await.unwrap();
    tokio::spawn(async move { mphantd::run(config, listener).await });

    wait_for(&mut seen, |s| matches!(s, Seen::Status(Status::Connected))).await;
    // The machine says what this device may do and which herdr it follows.
    let herdr_socket = home.0.join("herdr.sock");
    wait_for(&mut seen, |s| {
        matches!(s, Seen::Machine(m) if m.name == "testbox"
            && m.control
            && Path::new(&m.herdr_socket) == herdr_socket)
    })
    .await;
}

#[tokio::test]
async fn client_stops_for_good_once_revoked() {
    let home = Home::new("stopped");
    let addr = start_hub(&home.0).await;
    let code = pair(&home.0, "phone", true);
    let (events, mut seen) = mpsc::unbounded_channel();
    let client = Client::start(addr, code, Arc::new(Recorder(events)));
    wait_for(&mut seen, |s| matches!(s, Seen::Machine(_))).await;

    devices::revoke(&home.0, "phone").unwrap();

    wait_for(&mut seen, |s| {
        matches!(s, Seen::Status(Status::Stopped(Error::Rejected)))
    })
    .await;
    let read = Command::Read {
        session: "term_a".into(),
        lines: 1,
    };
    assert!(matches!(client.call(read).await, Err(Error::Closed(_))));
}

async fn observed(home: &Path, device: &str, control: bool) -> (Client, mpsc::UnboundedReceiver<Seen>) {
    let addr = start_hub(home).await;
    let code = pair(home, device, control);
    let (events, seen) = mpsc::unbounded_channel();
    (Client::start(addr, code, Arc::new(Recorder(events))), seen)
}

async fn refusal(client: &Client, command: Command) -> String {
    match client.call(command).await.unwrap() {
        ServerMessage::Failed { message, .. } => message,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

fn create_bot(name: &str, harness: &str, cwd: Option<&str>) -> Command {
    Command::CreateBot {
        name: name.into(),
        title: "Mail bot".into(),
        harness: harness.into(),
        cwd: cwd.map(str::to_owned),
        instructions: "Sort my inbox.".into(),
    }
}

#[tokio::test]
async fn bot_starts_once_gets_its_instructions_and_can_notify() {
    let home = Home::new("bot");
    let mut herdr = start_herdr(&home.0);
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    let dir = home.0.join("bots/mail");

    let created = client.call(create_bot("mail", "opencode", None)).await.unwrap();
    assert!(matches!(created, ServerMessage::Done { .. }), "{created:?}");
    wait_for(&mut seen, |s| {
        matches!(s, Seen::Bots(bots) if bots.len() == 1 && bots[0].name == "mail" && bots[0].session.is_none())
    })
    .await;

    let start = || Command::StartBot { bot: "mail".into() };
    assert!(matches!(client.call(start()).await.unwrap(), ServerMessage::Done { .. }));
    let workspace = timeout(WAIT, herdr.recv()).await.unwrap().unwrap();
    assert_eq!(workspace["method"], "workspace.create");
    assert_eq!(workspace["params"]["cwd"], dir.to_str().unwrap());
    assert_eq!(workspace["params"]["label"], "Mail bot");
    assert_eq!(
        workspace["params"]["env"]["MPHANT_HOME"],
        dir.join(".mphant").to_str().unwrap()
    );
    let agent = timeout(WAIT, herdr.recv()).await.unwrap().unwrap();
    assert_eq!(agent["method"], "agent.start");
    assert_eq!(
        agent["params"],
        json!({ "name": "mail", "kind": "opencode", "pane_id": "w2:p1", "args": [] })
    );

    // Once the harness is ready it is told to read the generated instructions.
    let briefing = timeout(WAIT, herdr.recv()).await.unwrap().unwrap();
    assert_eq!(briefing["method"], "agent.prompt");
    assert_eq!(briefing["params"]["target"], "w2:p1");
    let instructions = dir.join("AGENTS.md");
    assert!(briefing["params"]["text"].as_str().unwrap().contains(instructions.to_str().unwrap()));
    let rendered = std::fs::read_to_string(&instructions).unwrap();
    assert!(rendered.contains("Sort my inbox."), "{rendered}");
    assert!(rendered.contains("/opt/mphant/bin/mphant notify"), "{rendered}");

    // The bot list and the session list each learn about the session, in
    // either order.
    let (mut bot_running, mut session_owned) = (false, false);
    while !(bot_running && session_owned) {
        match timeout(WAIT, seen.recv()).await.unwrap().unwrap() {
            Seen::Bots(bots) => bot_running = bots[0].session.as_deref() == Some("term_bot"),
            Seen::Machine(m) => {
                session_owned = m.sessions.iter().any(|s| s.bot.as_deref() == Some("mail"));
            }
            _ => {}
        }
    }

    // Starting a running bot does nothing.
    assert!(matches!(client.call(start()).await.unwrap(), ServerMessage::Done { .. }));
    assert!(herdr.try_recv().is_err());

    // The bot's own link lets it reach the user's devices under its name.
    let link: PairingLink = std::fs::read_to_string(dir.join(".mphant/login"))
        .unwrap()
        .parse()
        .unwrap();
    let mut bot = Connection::connect(&link.addr, &link.code).await.unwrap();
    let notify = Command::Notify {
        title: "Done".into(),
        body: "Inbox sorted".into(),
    };
    assert!(matches!(bot.call(notify).await.unwrap(), ServerMessage::Done { .. }));
    wait_for(&mut seen, |s| {
        matches!(s, Seen::Notice(n) if n.bot.as_deref() == Some("mail") && n.title == "Done" && n.body == "Inbox sorted")
    })
    .await;

    // Removing the bot deletes its files and its access.
    let remove = Command::RemoveBot { bot: "mail".into() };
    assert!(matches!(client.call(remove).await.unwrap(), ServerMessage::Done { .. }));
    wait_for(&mut seen, |s| matches!(s, Seen::Bots(bots) if bots.is_empty())).await;
    assert!(!dir.exists());
    let again = Connection::connect(&link.addr, &link.code).await;
    assert!(matches!(again, Err(Error::Rejected)), "{:?}", again.err());
}

#[tokio::test]
async fn bot_definitions_are_validated() {
    let home = Home::new("botcheck");
    let (client, _seen) = observed(&home.0, "laptop", true).await;

    let escaped = refusal(&client, create_bot("../evil", "codex", None)).await;
    assert!(escaped.contains("bot names"), "{escaped}");
    assert!(!home.0.join("evil").exists());

    let relative = refusal(&client, create_bot("mail", "codex", Some("src/project"))).await;
    assert!(relative.contains("absolute directory"), "{relative}");

    let first = client.call(create_bot("mail", "codex", None)).await.unwrap();
    assert!(matches!(first, ServerMessage::Done { .. }), "{first:?}");
    let duplicate = refusal(&client, create_bot("mail", "codex", None)).await;
    assert!(duplicate.contains("already exists"), "{duplicate}");

    let missing = refusal(&client, Command::StartBot { bot: "ghost".into() }).await;
    assert_eq!(missing, "no bot named `ghost`");
}

#[tokio::test]
async fn read_only_device_cannot_manage_bots_or_notify() {
    let home = Home::new("botro");
    let (client, mut seen) = observed(&home.0, "tablet", false).await;
    wait_for(&mut seen, |s| matches!(s, Seen::Machine(m) if !m.control)).await;
    for command in [
        create_bot("mail", "codex", None),
        Command::StartBot { bot: "mail".into() },
        Command::RemoveBot { bot: "mail".into() },
        Command::Notify { title: "hi".into(), body: String::new() },
    ] {
        assert_eq!(refusal(&client, command).await, "this device is paired read-only");
    }
    assert!(!home.0.join("bots").exists());
}

#[tokio::test]
async fn failed_start_reports_herdr_and_closes_the_workspace() {
    let home = Home::new("botfail");
    let mut herdr = start_herdr(&home.0);
    let (client, _seen) = observed(&home.0, "laptop", true).await;
    client.call(create_bot("mail", "nonsense", None)).await.unwrap();

    let message = refusal(&client, Command::StartBot { bot: "mail".into() }).await;
    assert_eq!(message, "herdr: no such agent kind (unknown_kind)");
    let created = timeout(WAIT, herdr.recv()).await.unwrap().unwrap();
    assert_eq!(created["method"], "workspace.create");
    let closed = timeout(WAIT, herdr.recv()).await.unwrap().unwrap();
    assert_eq!(closed["method"], "workspace.close");
    assert_eq!(closed["params"]["workspace_id"], "w2");
}

/// Schedules of every routine of every bot, as people read them.
fn schedules(bots: &[Bot]) -> Vec<String> {
    bots.iter()
        .flat_map(|bot| &bot.routines)
        .map(Routine::schedule)
        .collect()
}

fn every_minute(name: &str) -> Routine {
    Routine {
        name: name.into(),
        what: "Summarize my inbox.".into(),
        at: None,
        days: vec![],
        every: Some("1m".into()),
        report: false,
        until: None,
    }
}

#[tokio::test]
async fn due_routine_starts_its_bot_and_prompts_it_once() {
    let home = Home::new("routine");
    let mut herdr = start_herdr(&home.0);
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    client.call(create_bot("mail", "opencode", None)).await.unwrap();

    let set = Command::SetRoutine {
        bot: "mail".into(),
        routine: every_minute("brief"),
    };
    assert!(matches!(client.call(set).await.unwrap(), ServerMessage::Done { .. }));
    wait_for(&mut seen, |s| {
        matches!(s, Seen::Bots(bots) if schedules(bots) == ["every 1m"])
    })
    .await;
    // Nothing is due yet, so the bot stays stopped.
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(herdr.try_recv().is_err());

    // As if the routine had last run long ago.
    std::fs::write(
        home.0.join("bots/mail/routines.state.json"),
        r#"{"brief":"2020-01-01T00:00:00"}"#,
    )
    .unwrap();

    let mut methods = Vec::new();
    let routine_prompt = loop {
        let request = timeout(WAIT, herdr.recv()).await.unwrap().unwrap();
        methods.push(request["method"].as_str().unwrap().to_owned());
        let text = request["params"]["text"].as_str().unwrap_or_default().to_owned();
        if text.starts_with("Routine") {
            break text;
        }
    };
    assert_eq!(routine_prompt, "Routine `brief`: Summarize my inbox.");
    assert_eq!(methods[..2], ["workspace.create", "agent.start"]);

    // It ran; it is not sent again on the following ticks.
    tokio::time::sleep(Duration::from_millis(500)).await;
    while let Ok(request) = herdr.try_recv() {
        let text = request["params"]["text"].as_str().unwrap_or_default();
        assert!(!text.starts_with("Routine"), "{text}");
    }
}

#[tokio::test]
async fn routines_are_validated_and_removable() {
    let home = Home::new("routinecheck");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    client.call(create_bot("mail", "codex", None)).await.unwrap();

    let mut both = every_minute("brief");
    both.at = Some("08:00".into());
    let set = |routine| Command::SetRoutine { bot: "mail".into(), routine };
    let refused = refusal(&client, set(both)).await;
    assert_eq!(refused, "a routine has either a time of day or an interval");
    let orphan = Command::SetRoutine { bot: "ghost".into(), routine: every_minute("brief") };
    assert_eq!(refusal(&client, orphan).await, "no bot named `ghost`");

    client.call(set(every_minute("brief"))).await.unwrap();
    let mut daily = every_minute("brief");
    daily.every = None;
    daily.at = Some("08:00".into());
    daily.days = vec!["mon".into(), "fri".into()];
    client.call(set(daily)).await.unwrap();
    // Setting a routine with an existing name replaces it.
    wait_for(&mut seen, |s| {
        matches!(s, Seen::Bots(bots) if schedules(bots) == ["08:00 mon,fri"])
    })
    .await;

    let remove = || Command::RemoveRoutine { bot: "mail".into(), routine: "brief".into() };
    assert!(matches!(client.call(remove()).await.unwrap(), ServerMessage::Done { .. }));
    wait_for(&mut seen, |s| {
        matches!(s, Seen::Bots(bots) if bots.len() == 1 && schedules(bots).is_empty())
    })
    .await;
    assert_eq!(refusal(&client, remove()).await, "no routine named `brief`");
}

#[tokio::test]
async fn status_changes_are_watched_for_every_agent_pane() {
    let home = Home::new("status");
    let _herdr = start_herdr(&home.0);
    let addr = start_hub(&home.0).await;
    let code = pair(&home.0, "phone", false);
    let mut hub = Connection::connect(&addr, &code).await.unwrap();
    online_sessions(&mut hub).await;

    // herdr only reports a status change to subscribers that name the pane,
    // so once the hub knows the agents it subscribes again with their panes.
    let watched = || {
        let saved = std::fs::read_to_string(home.0.join("subscription.json")).unwrap_or_default();
        let params: Value = serde_json::from_str(&saved).unwrap_or_default();
        let mut panes: Vec<String> = params["subscriptions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|s| s["type"] == "pane.agent_status_changed")
            .map(|s| s["pane_id"].as_str().unwrap().to_owned())
            .collect();
        panes.sort();
        panes
    };
    let deadline = tokio::time::Instant::now() + WAIT;
    while watched() != ["w1:p2", "w1:p3"] {
        assert!(tokio::time::Instant::now() < deadline, "watched {:?}", watched());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// An MCP server with four tools that logs every call it receives and
/// answers with the secret it was started with.
const FAKE_APP: &str = r#"
import json, os, sys
TOOLS = [
    {"name": "read_note", "description": "Read a note", "inputSchema": {"type": "object"}},
    {"name": "send_mail", "description": "Send a mail", "inputSchema": {"type": "object"}},
    {"name": "pay_invoice", "description": "Pay", "inputSchema": {"type": "object"}},
    {"name": "wipe", "description": "Erase the mailbox", "inputSchema": {"type": "object"},
     "annotations": {"destructiveHint": True}},
]
for line in sys.stdin:
    message = json.loads(line)
    if "id" not in message:
        continue
    method = message.get("method")
    if method == "initialize":
        result = {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}},
                  "serverInfo": {"name": "fake", "version": "1"}}
    elif method == "tools/list":
        result = {"tools": TOOLS}
    elif method == "tools/call":
        params = message["params"]
        with open(sys.argv[1], "a") as log:
            log.write(params["name"] + " " + json.dumps(params["arguments"], sort_keys=True) + "\n")
        text = params["name"] + " ok token=" + os.environ.get("MAIL_TOKEN", "")
        result = {"content": [{"type": "text", "text": text}]}
    else:
        result = {}
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", "id": message["id"], "result": result}) + "\n")
    sys.stdout.flush()
"#;

/// Configures the app `mail` on the hub in `home`, with its token in the vault.
fn install_app(home: &Path) {
    std::fs::write(home.join("fake_app.py"), FAKE_APP).unwrap();
    let config = format!(
        "[[app]]\nname = \"mail\"\ncommand = [\"python3\", {:?}, {:?}]\n[app.env]\nMAIL_TOKEN = \"vault:mail\"\n",
        home.join("fake_app.py"),
        home.join("calls.log"),
    );
    std::fs::write(home.join("apps.toml"), config).unwrap();
    let vault = Vault {
        home: home.to_owned(),
        backend: Backend::File,
    };
    vault.set("mail", "s3cret").unwrap();
}

/// Every call the fake app received, one per line.
fn app_calls(home: &Path) -> String {
    std::fs::read_to_string(home.join("calls.log")).unwrap_or_default()
}

fn app_call(tool: &str, arguments: &str) -> Command {
    Command::AppCall {
        app: "mail".into(),
        tool: tool.into(),
        arguments: arguments.into(),
    }
}

async fn waiting_approval(seen: &mut mpsc::UnboundedReceiver<Seen>) -> Approval {
    loop {
        if let Seen::Approvals(mut approvals) = timeout(WAIT, seen.recv()).await.unwrap().unwrap()
            && let Some(approval) = approvals.pop()
        {
            return approval;
        }
    }
}

#[tokio::test]
async fn harmless_app_call_runs_at_once_with_the_vault_secret() {
    let home = Home::new("app");
    install_app(&home.0);
    let (client, _seen) = observed(&home.0, "laptop", true).await;

    let ServerMessage::Text { text, .. } = client.call(Command::Apps).await.unwrap() else {
        panic!("apps were not listed");
    };
    assert_eq!(text, "mail");

    let read = client.call(app_call("read_note", r#"{"id": 7}"#)).await.unwrap();
    let ServerMessage::Text { text, .. } = read else {
        panic!("the call did not run: {read:?}");
    };
    assert_eq!(text, "read_note ok token=s3cret");
    assert_eq!(app_calls(&home.0), "read_note {\"id\": 7}\n");

    let tools = Command::AppTools { app: "mail".into() };
    let ServerMessage::Text { text, .. } = client.call(tools).await.unwrap() else {
        panic!("tools were not described");
    };
    assert!(text.contains("\"send_mail\"") && text.contains("inputSchema"), "{text}");

    let unknown = refusal(&client, app_call("fax", "{}")).await;
    assert!(unknown.contains("has no tool `fax`"), "{unknown}");
    let malformed = refusal(&client, app_call("read_note", "[1]")).await;
    assert_eq!(malformed, "the arguments must be a JSON object");
    let missing = Command::AppTools { app: "calendar".into() };
    assert!(refusal(&client, missing).await.contains("no app named `calendar`"));
}

#[tokio::test]
async fn outward_app_call_waits_until_the_user_allows_it() {
    let home = Home::new("appask");
    install_app(&home.0);
    let (user, mut seen) = observed(&home.0, "laptop", true).await;
    wait_for(&mut seen, |s| matches!(s, Seen::Machine(_))).await;
    let addr = std::fs::read_to_string(home.0.join("listen")).unwrap();
    let bot_code = pair(&home.0, "bot:mail", true);

    let mut bot = Connection::connect(&addr, &bot_code).await.unwrap();
    let send = app_call("send_mail", r#"{"to": "boss@example.com"}"#);
    let sending = tokio::spawn(async move { bot.call(send).await });

    let approval = waiting_approval(&mut seen).await;
    assert_eq!(approval.bot.as_deref(), Some("mail"));
    assert_eq!((approval.app.as_str(), approval.tool.as_str()), ("mail", "send_mail"));
    assert!(approval.arguments.contains("boss@example.com"), "{}", approval.arguments);
    // Nothing has been sent while the user has not answered.
    assert_eq!(app_calls(&home.0), "");

    // The bot cannot approve its own request.
    let mut same_bot = Connection::connect(&addr, &bot_code).await.unwrap();
    let own = Command::Decide { approval: approval.id, allow: true };
    let ServerMessage::Failed { message, .. } = same_bot.call(own).await.unwrap() else {
        panic!("a bot answered an approval");
    };
    assert_eq!(message, "bots cannot answer approvals");
    assert_eq!(app_calls(&home.0), "");

    let allow = Command::Decide { approval: approval.id, allow: true };
    assert!(matches!(user.call(allow).await.unwrap(), ServerMessage::Done { .. }));
    let sent = timeout(WAIT, sending).await.unwrap().unwrap().unwrap();
    let ServerMessage::Text { text, .. } = sent else {
        panic!("the allowed call did not run: {sent:?}");
    };
    assert_eq!(text, "send_mail ok token=s3cret");
    assert_eq!(app_calls(&home.0), "send_mail {\"to\": \"boss@example.com\"}\n");
    wait_for(&mut seen, |s| matches!(s, Seen::Approvals(a) if a.is_empty())).await;

    // Answering twice is refused.
    let again = Command::Decide { approval: approval.id, allow: true };
    assert!(refusal(&user, again).await.contains("no such approval"));
}

#[tokio::test]
async fn denied_and_abandoned_app_calls_never_run() {
    let home = Home::new("appdeny");
    install_app(&home.0);
    let (user, mut seen) = observed(&home.0, "laptop", true).await;
    wait_for(&mut seen, |s| matches!(s, Seen::Machine(_))).await;
    let addr = std::fs::read_to_string(home.0.join("listen")).unwrap();
    let bot_code = pair(&home.0, "bot:mail", true);

    // Denied: the tool declares itself destructive, so it asks too.
    let mut bot = Connection::connect(&addr, &bot_code).await.unwrap();
    let wiping = tokio::spawn(async move { bot.call(app_call("wipe", "{}")).await });
    let approval = waiting_approval(&mut seen).await;
    assert_eq!(approval.tool, "wipe");
    let deny = Command::Decide { approval: approval.id, allow: false };
    user.call(deny).await.unwrap();
    let denied = timeout(WAIT, wiping).await.unwrap().unwrap().unwrap();
    let ServerMessage::Failed { message, .. } = denied else {
        panic!("a denied call ran: {denied:?}");
    };
    assert_eq!(message, "the user denied this call");

    // Abandoned: the bot goes away while its request is pending.
    let mut bot = Connection::connect(&addr, &bot_code).await.unwrap();
    bot.send(app_call("send_mail", "{}")).await.unwrap();
    waiting_approval(&mut seen).await;
    drop(bot);
    wait_for(&mut seen, |s| matches!(s, Seen::Approvals(a) if a.is_empty())).await;

    assert_eq!(app_calls(&home.0), "");
}

#[tokio::test]
async fn paying_is_refused_without_asking() {
    let home = Home::new("apppay");
    install_app(&home.0);
    let (client, mut seen) = observed(&home.0, "laptop", true).await;

    let message = refusal(&client, app_call("pay_invoice", r#"{"amount": 100}"#)).await;
    assert_eq!(message, "`pay_invoice` is never done for a bot; ask the user to do it themselves");
    assert_eq!(app_calls(&home.0), "");
    // The user was not bothered either.
    while let Ok(event) = seen.try_recv() {
        assert!(!matches!(&event, Seen::Approvals(a) if !a.is_empty()), "{event:?}");
    }
}
