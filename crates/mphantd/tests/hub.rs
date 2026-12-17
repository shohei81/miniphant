//! End-to-end tests: a real hub on a loopback port, a real client, and a
//! scripted stand-in for herdr.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use mphant_client::{
    Client, Connection, Error, ImportChoices, Imported, KeepAlive, Machine, Notice, Observer,
    Status, TransferError,
};
use mphant_protocol::{
    Approval, Bot, ChatMessage, Command, Connector, ConnectorState, Fix, MAX_ARCHIVE_BYTES,
    MAX_NOTES_BYTES, Mark, PairingCode, PairingLink, Problem, ProblemKind, Refusal, Role, Routine,
    ServerMessage, Session,
};
use mphantd::transcript::Roots;
use mphantd::vault::{Backend, Vault};
use mphantd::{Config, devices};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, UnixListener};
use tokio::sync::{broadcast, mpsc};
use tokio::time::timeout;

#[path = "hub/browser.rs"]
mod browser;
#[path = "hub/conformance.rs"]
mod conformance;
#[path = "hub/connectors.rs"]
mod connectors;
#[path = "hub/grok_bot.rs"]
mod grok_bot;
#[path = "hub/mcp_http.rs"]
mod mcp_http;
#[path = "hub/relay_mcp.rs"]
mod relay_mcp;
#[path = "hub/remote.rs"]
mod remote;

const WAIT: Duration = Duration::from_secs(5);
/// For what a machine busy with other work may take long over, such as a
/// client backing off between attempts. A wait ends as soon as what it
/// waits for is seen, so only a failure waits this out.
const LONG_WAIT: Duration = Duration::from_secs(60);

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
        herdr_socket: common::herdr_socket(home),
        machine: "testbox".into(),
        cli: "/opt/mphant/bin/mph".into(),
        routine_tick: Duration::from_millis(100),
        vault: Backend::File,
        transcripts: Roots {
            claude: home.join("user/.claude/projects"),
            codex: home.join("user/.codex/sessions"),
            omp: home.join("user/.omp/agent/sessions"),
            opencode: home.join("user/.local/share/opencode/opencode.db"),
            claude_state: home.join("user/.claude.json"),
        },
        // Written by the tests that open a bot's browser.
        browser: Some(home.join("fake-chrome")),
        mcp_listen: None,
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

/// A link to the hub at `addr` without a relay.
fn direct(addr: String, code: PairingCode) -> PairingLink {
    PairingLink {
        addr,
        relay: None,
        code,
    }
}

fn pair(home: &Path, name: &str, control: bool) -> PairingCode {
    PairingCode {
        fingerprint: mphantd::fingerprint(home).unwrap(),
        secret: devices::pair(home, name, control).unwrap(),
    }
}

/// Answers like herdr with two agents in one workspace, and forwards every
/// control request it receives. Starting an agent adds a third one in a new
/// workspace, announced to event subscribers; the kind `nonsense` and the
/// taken agent name `helper` are refused.
/// The latest event subscription is kept in `subscription.json`.
fn start_herdr(home: &Path) -> mpsc::UnboundedReceiver<Value> {
    let listener = UnixListener::bind(common::herdr_socket(home)).unwrap();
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
                        Err(
                            json!({ "code": "agent_not_idle", "message": "cannot read while busy" }),
                        )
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
                    "agent.start" if request["params"]["name"] == "helper" => {
                        Err(json!({ "code": "agent_name_taken", "message": "name used" }))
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

/// Answers like herdr with the agents in `agents`, and tells event
/// subscribers whenever `changed` fires.
fn start_herdr_with(home: &Path, agents: Arc<std::sync::Mutex<Value>>) -> broadcast::Sender<()> {
    let listener = UnixListener::bind(common::herdr_socket(home)).unwrap();
    let (changes, _) = broadcast::channel::<()>(8);
    let changed = changes.clone();
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let agents = agents.clone();
            let mut events = changes.subscribe();
            tokio::spawn(async move {
                let mut stream = BufReader::new(stream);
                let mut line = String::new();
                stream.read_line(&mut line).await.unwrap();
                let request: Value = serde_json::from_str(&line).unwrap();
                let result = match request["method"].as_str().unwrap() {
                    "session.snapshot" => json!({ "snapshot": {
                        "workspaces": [{ "workspace_id": "w1", "label": "work" }],
                        "agents": agents.lock().unwrap().clone(),
                    }}),
                    _ => json!({ "type": "ok" }),
                };
                let reply = json!({ "id": request["id"], "result": result });
                let stream = stream.get_mut();
                stream
                    .write_all(format!("{reply}\n").as_bytes())
                    .await
                    .unwrap();
                if request["method"] == "events.subscribe" {
                    while events.recv().await.is_ok() {
                        let _ = stream.write_all(b"{\"event\":\"pane_updated\"}\n").await;
                    }
                }
            });
        }
    });
    changed
}

fn fixture(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/sessions")
        .join(name);
    std::fs::read_to_string(path).unwrap()
}

/// The fixture up to the end of the line holding `marker`, and the rest.
fn split_after<'a>(text: &'a str, marker: &str) -> (&'a str, &'a str) {
    let at = text.find(marker).unwrap();
    text.split_at(text[at..].find('\n').unwrap() + at + 1)
}

fn write_file(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn append(path: &Path, text: &str) {
    let mut file = std::fs::OpenOptions::new().append(true).open(path).unwrap();
    std::io::Write::write_all(&mut file, text.as_bytes()).unwrap();
}

fn agent(terminal: &str, harness: &str, status: &str, session: Value) -> Value {
    json!({
        "agent": harness, "agent_status": status, "workspace_id": "w1",
        "pane_id": format!("w1:{terminal}"), "terminal_id": terminal, "cwd": "/work/proj",
        "agent_session": session,
    })
}

async fn next_session_chat(seen: &mut mpsc::UnboundedReceiver<Seen>) -> Seen {
    loop {
        match timeout(WAIT, seen.recv()).await.unwrap().unwrap() {
            update @ (Seen::SessionChat(..) | Seen::SessionCleared(_)) => return update,
            _ => continue,
        }
    }
}

#[tokio::test]
async fn a_session_reads_as_a_chat_that_follows_its_transcript() {
    let home = Home::new("session-chat");
    let omp_file = home
        .0
        .join("user/.omp/agent/sessions/-work-proj/2026_s1.jsonl");
    let omp = fixture("omp.jsonl");
    let (asked, answered) = split_after(&omp, r#""name":"ask""#);
    write_file(&omp_file, asked);
    let claude_dir = home.0.join("user/.claude/projects/-work-proj");
    let claude = fixture("claude.jsonl");
    write_file(&claude_dir.join("first.jsonl"), &claude);
    let (said, _) = split_after(&claude, "Reply with exactly: hello");
    write_file(&claude_dir.join("second.jsonl"), said);

    let reference = |agent: &str, kind: &str, value: &str| json!({ "agent": agent, "kind": kind, "value": value });
    let agents = Arc::new(std::sync::Mutex::new(json!([
        agent(
            "omp1",
            "omp",
            "blocked",
            reference("omp", "path", omp_file.to_str().unwrap())
        ),
        agent(
            "claude1",
            "claude",
            "idle",
            reference("claude", "id", "first")
        ),
        agent("gemini1", "gemini", "idle", Value::Null),
    ])));
    let changed = start_herdr_with(&home.0, agents.clone());
    // Reading a session's conversation is reading: a read-only device may.
    let (client, mut seen) = observed(&home.0, "phone", false).await;
    let sessions = loop {
        if let Seen::Machine(machine) = timeout(WAIT, seen.recv()).await.unwrap().unwrap()
            && machine.online
        {
            break machine.sessions;
        }
    };
    let chats: Vec<_> = sessions.iter().map(|s| (s.id.as_str(), s.chat)).collect();
    assert_eq!(
        chats,
        [("omp1", true), ("claude1", true), ("gemini1", false)]
    );

    // The latest messages; the question the agent waits on is still open.
    let open = Command::SessionChat {
        session: "omp1".into(),
        limit: 3,
    };
    let ServerMessage::SessionHistory {
        session, messages, ..
    } = client.call(open).await.unwrap()
    else {
        panic!("no history");
    };
    assert_eq!(session, "omp1");
    let shown: Vec<_> = messages
        .iter()
        .map(|m| (m.role, m.text.as_str(), m.done))
        .collect();
    assert_eq!(
        shown,
        [
            (
                Role::Bot,
                "The first line of `notes.txt` is:\n\n`alpha line one`",
                true
            ),
            (
                Role::User,
                "Use your ask tool to ask me whether to create out.txt (options: yes, no). If I say yes, create out.txt containing the word done.",
                true
            ),
            (Role::Action, "ask", false),
        ]
    );
    let question = messages[2].seq;

    // The user answered in the terminal: the question closes, the rest
    // follows as it is written.
    append(&omp_file, answered);
    let Seen::SessionChat(session, closed) = next_session_chat(&mut seen).await else {
        panic!("cleared instead of updated");
    };
    assert_eq!(
        (session.as_str(), closed.seq, closed.done),
        ("omp1", question, true)
    );
    let Seen::SessionChat(_, step) = next_session_chat(&mut seen).await else {
        panic!("cleared instead of updated");
    };
    assert_eq!(
        (step.role, step.text.as_str(), step.seq),
        (Role::Action, "write: out.txt", question + 1)
    );

    // A second session on the same connection; then its terminal starts
    // another conversation.
    let open = Command::SessionChat {
        session: "claude1".into(),
        limit: 500,
    };
    let ServerMessage::SessionHistory { messages, .. } = client.call(open).await.unwrap() else {
        panic!("no history");
    };
    assert_eq!(messages.len(), 12);
    agents.lock().unwrap()[1] = agent(
        "claude1",
        "claude",
        "idle",
        reference("claude", "id", "second"),
    );
    changed.send(()).unwrap();
    loop {
        match next_session_chat(&mut seen).await {
            Seen::SessionCleared(session) if session == "claude1" => break,
            _ => continue,
        }
    }
    loop {
        if let Seen::SessionChat(session, message) = next_session_chat(&mut seen).await
            && session == "claude1"
        {
            assert_eq!(
                (message.seq, message.text.as_str()),
                (1, "Reply with exactly: hello")
            );
            break;
        }
    }

    // Sessions whose transcript the hub cannot read stay terminals.
    for (session, refusal) in [
        (
            "gemini1",
            "this session's conversation cannot be read; read its terminal instead",
        ),
        ("term_gone", "no such session"),
    ] {
        let open = Command::SessionChat {
            session: session.into(),
            limit: 10,
        };
        let ServerMessage::Failed { message, .. } = client.call(open).await.unwrap() else {
            panic!("{session} has a chat");
        };
        assert_eq!(message, refusal);
    }
    let leave = Command::LeaveSessionChat {
        session: "omp1".into(),
    };
    assert!(matches!(
        client.call(leave).await.unwrap(),
        ServerMessage::Done { .. }
    ));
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
    std::fs::copy(home.0.join("devices.json"), impostor.0.join("devices.json")).unwrap();
    let addr = start_hub(&impostor.0).await;

    let result = Connection::connect(&addr, &code).await;
    assert!(
        matches!(result, Err(Error::Untrusted(_))),
        "{:?}",
        result.err()
    );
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
    assert_eq!(
        sent["params"],
        json!({ "target": "w1:p2", "keys": ["1", "enter"] })
    );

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
async fn a_shell_opens_beside_the_session_in_its_folder() {
    let home = Home::new("open-pane");
    let mut herdr = start_herdr(&home.0);
    let addr = start_hub(&home.0).await;
    let code = pair(&home.0, "laptop", true);
    let mut hub = Connection::connect(&addr, &code).await.unwrap();
    let session = online_session_id(&mut hub).await;

    let open = Command::OpenPane { session };
    let ServerMessage::Done { .. } = hub.call(open).await.unwrap() else {
        panic!("the pane did not open");
    };
    let sent = timeout(WAIT, herdr.recv()).await.unwrap().unwrap();
    assert_eq!(sent["method"], "pane.split");
    assert_eq!(
        sent["params"],
        json!({ "target_pane_id": "w1:p2", "direction": "right", "cwd": "/src", "focus": true })
    );

    let gone = Command::OpenPane {
        session: "term_gone".into(),
    };
    let ServerMessage::Failed { message, .. } = hub.call(gone).await.unwrap() else {
        panic!("a pane opened beside no session");
    };
    assert_eq!(message, "no such session");
}

#[tokio::test]
async fn a_new_session_opens_in_herdr_with_its_harness() {
    let home = Home::new("new-session");
    let mut herdr = start_herdr(&home.0);
    let addr = start_hub(&home.0).await;
    let folder = home.0.join("proj");
    std::fs::create_dir_all(&folder).unwrap();
    let cwd = folder.to_str().unwrap().to_owned();

    // Watching is not opening.
    let watcher = pair(&home.0, "tablet", false);
    let mut watcher = Connection::connect(&addr, &watcher).await.unwrap();
    let open = |harness: &str| Command::NewSession {
        cwd: cwd.clone(),
        harness: Some(harness.into()),
        text: None,
    };
    let ServerMessage::Failed { message, .. } = watcher.call(open("claude")).await.unwrap() else {
        panic!("a read-only device opened a session");
    };
    assert_eq!(message, "this device is paired read-only");

    let code = pair(&home.0, "laptop", true);
    let mut hub = Connection::connect(&addr, &code).await.unwrap();
    online_sessions(&mut hub).await;
    let elsewhere = Command::NewSession {
        cwd: "relative/proj".into(),
        harness: None,
        text: None,
    };
    let ServerMessage::Failed { message, .. } = hub.call(elsewhere).await.unwrap() else {
        panic!("a relative folder was opened");
    };
    assert_eq!(message, "`relative/proj` is not a folder on this machine");

    // A harness herdr does not know leaves no workspace behind.
    let ServerMessage::Failed { message, .. } = hub.call(open("nonsense")).await.unwrap() else {
        panic!("an unknown harness was started");
    };
    assert!(message.contains("no such agent kind"), "{message}");
    let sent = timeout(WAIT, herdr.recv()).await.unwrap().unwrap();
    assert_eq!(sent["method"], "workspace.create");
    assert_eq!(
        sent["params"],
        json!({ "cwd": cwd, "label": "proj", "focus": true })
    );
    let sent = timeout(WAIT, herdr.recv()).await.unwrap().unwrap();
    assert_eq!(sent["method"], "workspace.close");
    assert_eq!(sent["params"], json!({ "workspace_id": "w2" }));

    // A live agent is already called `helper`, so the new one is not.
    let ServerMessage::SessionOpened { session, .. } = hub.call(open("helper")).await.unwrap()
    else {
        panic!("the session did not open");
    };
    assert_eq!(session, "term_bot");
    timeout(WAIT, herdr.recv()).await.unwrap().unwrap();
    let sent = timeout(WAIT, herdr.recv()).await.unwrap().unwrap();
    assert_eq!(sent["method"], "agent.start");
    assert_eq!(
        sent["params"],
        json!({ "name": "helper-2", "kind": "helper", "pane_id": "w2:p1", "args": [] })
    );
    // It is listed by the time it opens, so a first message sent at once
    // reaches it.
    let first = Command::Prompt {
        session: session.clone(),
        text: "hello".into(),
    };
    let ServerMessage::Done { .. } = hub.call(first).await.unwrap() else {
        panic!("the first message did not reach the new session");
    };
    let sent = timeout(WAIT, herdr.recv()).await.unwrap().unwrap();
    assert_eq!(sent["method"], "agent.prompt");
    assert_eq!(sent["params"]["text"], "hello");
}

/// What the stand-in for herdr behind [`start_asking_herdr`] shows.
struct Asking {
    /// herdr's status of the one agent, once it is started.
    status: &'static str,
    /// Its screen; `None` when reading it fails.
    screen: Option<String>,
    started: bool,
}

const TRUST: &str = "\
────────────────────────────────────────
 Do you trust the files in this folder?

 /work/proj

 ❯ 1. Yes, proceed
   2. No, exit

 Enter to confirm · Esc to exit
";

/// Answers like herdr whose one agent, a stand-in for claude, stops on a
/// question as it starts: herdr refuses to start it as ready
/// (`agent_not_ready`) and refuses prompts while it is blocked. Forwards
/// every request but snapshots, reads and subscriptions.
fn start_asking_herdr(
    home: &Path,
    shown: Arc<std::sync::Mutex<Asking>>,
) -> (mpsc::UnboundedReceiver<Value>, broadcast::Sender<()>) {
    let listener = UnixListener::bind(common::herdr_socket(home)).unwrap();
    let (seen, requests) = mpsc::unbounded_channel();
    let (changes, _) = broadcast::channel::<()>(8);
    let changed = changes.clone();
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let (seen, shown, changes) = (seen.clone(), shown.clone(), changes.clone());
            tokio::spawn(async move {
                let mut stream = BufReader::new(stream);
                let mut line = String::new();
                stream.read_line(&mut line).await.unwrap();
                let request: Value = serde_json::from_str(&line).unwrap();
                let method = request["method"].as_str().unwrap();
                let mut events = (method == "events.subscribe").then(|| changes.subscribe());
                let outcome = {
                    let mut shown = shown.lock().unwrap();
                    match method {
                        "events.subscribe" => Ok(json!({ "type": "subscription_started" })),
                        "session.snapshot" => {
                            let agents = match shown.started {
                                true => vec![json!({
                                    "agent": "claude", "agent_status": shown.status,
                                    "workspace_id": "w1", "pane_id": "w1:p1",
                                    "terminal_id": "term_new", "cwd": "/work/proj",
                                })],
                                false => Vec::new(),
                            };
                            Ok(json!({ "snapshot": {
                                "workspaces": [{ "workspace_id": "w1", "label": "proj" }],
                                "agents": agents,
                            }}))
                        }
                        "agent.read" => match &shown.screen {
                            Some(text) => Ok(json!({ "read": { "text": text } })),
                            None => Err(json!({ "code": "pane_gone", "message": "no such pane" })),
                        },
                        "workspace.create" => {
                            seen.send(request.clone()).unwrap();
                            Ok(json!({ "root_pane": {
                                "pane_id": "w1:p1", "terminal_id": "term_new", "workspace_id": "w1",
                            }}))
                        }
                        "agent.start" => {
                            seen.send(request.clone()).unwrap();
                            shown.started = true;
                            let _ = changes.send(());
                            Err(
                                json!({ "code": "agent_not_ready", "message": "blocked at startup" }),
                            )
                        }
                        "agent.prompt" if shown.status == "blocked" => {
                            seen.send(request.clone()).unwrap();
                            Err(json!({ "code": "agent_blocked", "message": "agent is blocked" }))
                        }
                        _ => {
                            seen.send(request.clone()).unwrap();
                            Ok(json!({ "type": "ok" }))
                        }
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
                while let Some(events) = &mut events
                    && events.recv().await.is_ok()
                {
                    let _ = stream.write_all(b"{\"event\":\"pane_updated\"}\n").await;
                }
            });
        }
    });
    (requests, changed)
}

#[tokio::test]
async fn a_first_message_a_new_session_cannot_take_yet_leaves_it_open_and_named() {
    let home = Home::new("asks-first");
    let shown = Arc::new(std::sync::Mutex::new(Asking {
        status: "blocked",
        screen: Some(TRUST.into()),
        started: false,
    }));
    let (mut herdr, _changed) = start_asking_herdr(&home.0, shown.clone());
    let addr = start_hub(&home.0).await;
    let folder = home.0.join("proj");
    std::fs::create_dir_all(&folder).unwrap();
    let code = pair(&home.0, "laptop", true);
    let mut hub = Connection::connect(&addr, &code).await.unwrap();
    online_sessions(&mut hub).await;

    let open = Command::NewSession {
        cwd: folder.to_str().unwrap().into(),
        harness: Some("claude".into()),
        text: Some("fix the tests".into()),
    };
    let ServerMessage::SessionOpened {
        session, unsent, ..
    } = hub.call(open).await.unwrap()
    else {
        panic!("the opened session was not named");
    };
    assert_eq!(session, "term_new");
    assert_eq!(
        unsent.as_deref(),
        Some("It is asking something first. Answer it, then send.")
    );
    let methods: Vec<_> = [(); 3]
        .iter()
        .map(|()| herdr.try_recv().unwrap()["method"].clone())
        .collect();
    assert_eq!(
        methods,
        ["workspace.create", "agent.start", "agent.prompt"],
        "one session, and the message tried once"
    );

    // Once it is answered, a first message goes as one.
    shown.lock().unwrap().status = "idle";
    let ServerMessage::SessionOpened { unsent, .. } = hub
        .call(Command::NewSession {
            cwd: folder.to_str().unwrap().into(),
            harness: Some("claude".into()),
            text: Some("fix the tests".into()),
        })
        .await
        .unwrap()
    else {
        panic!("the session did not open");
    };
    assert_eq!(unsent, None);
}

#[tokio::test]
async fn an_answer_reaches_only_the_question_it_was_meant_for() {
    let home = Home::new("answer");
    let shown = Arc::new(std::sync::Mutex::new(Asking {
        status: "blocked",
        screen: Some(TRUST.into()),
        started: true,
    }));
    let (mut herdr, _changed) = start_asking_herdr(&home.0, shown.clone());
    let addr = start_hub(&home.0).await;
    let session = || "term_new".to_owned();

    // Seeing what it asks is reading; answering is not.
    let watcher = pair(&home.0, "tablet", false);
    let mut watcher = Connection::connect(&addr, &watcher).await.unwrap();
    let ServerMessage::Question {
        question: Some(asked),
        ..
    } = watcher
        .call(Command::Question { session: session() })
        .await
        .unwrap()
    else {
        panic!("the question was not read");
    };
    assert_eq!(
        asked.text,
        "Do you trust the files in this folder?\n\n/work/proj"
    );
    let choices: Vec<_> = asked
        .choices
        .iter()
        .map(|c| (c.key.as_str(), c.label.as_str()))
        .collect();
    assert_eq!(choices, [("1", "Yes, proceed"), ("2", "No, exit")]);
    let answer = |seen: &str| Command::Answer {
        session: session(),
        seen: seen.into(),
        keys: vec!["1".into()],
    };
    let ServerMessage::Failed { message, .. } = watcher.call(answer(&asked.seen)).await.unwrap()
    else {
        panic!("a read-only device answered");
    };
    assert_eq!(message, "this device is paired read-only");

    let code = pair(&home.0, "laptop", true);
    let mut hub = Connection::connect(&addr, &code).await.unwrap();
    let mut refreshed = async |seen: &str| match hub.call(answer(seen)).await.unwrap() {
        ServerMessage::Question { question, .. } => question,
        other => panic!("keys were pressed: {other:?}"),
    };

    // Answered elsewhere, and now asking something else.
    let other = TRUST.replace("trust the files in this folder", "allow `rm -rf target`");
    shown.lock().unwrap().screen = Some(other);
    let now = refreshed(&asked.seen).await.unwrap();
    assert!(now.text.contains("rm -rf target"), "{}", now.text);
    assert_ne!(now.seen, asked.seen);
    // A screen that cannot be read cannot be checked.
    shown.lock().unwrap().screen = None;
    assert_eq!(refreshed(&now.seen).await, None);
    // Nor is there anything to answer once it went on working.
    shown.lock().unwrap().screen = Some(TRUST.into());
    shown.lock().unwrap().status = "working";
    assert_eq!(refreshed(&asked.seen).await, None);
    assert!(herdr.try_recv().is_err(), "keys reached a changed question");

    // The same question as seen is answered.
    shown.lock().unwrap().status = "blocked";
    let ServerMessage::Done { .. } = hub.call(answer(&asked.seen)).await.unwrap() else {
        panic!("the answer was not pressed");
    };
    let sent = timeout(WAIT, herdr.recv()).await.unwrap().unwrap();
    assert_eq!(sent["method"], "agent.send_keys");
    assert_eq!(sent["params"], json!({ "target": "w1:p1", "keys": ["1"] }));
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

#[tokio::test]
async fn usage_is_read_from_what_the_engines_recorded() {
    let home = Home::new("usage");
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/usage");
    let user = home.0.join("user");
    let sessions = user.join(".codex/sessions/2026/12/11");
    std::fs::create_dir_all(&sessions).unwrap();
    std::fs::copy(fixtures.join("claude.json"), user.join(".claude.json")).unwrap();
    let rollout = "rollout-2026-12-11T06-45-45-00000000-0000-0000-0000-000000000002.jsonl";
    std::fs::copy(
        fixtures.join("codex/2026/12/11").join(rollout),
        sessions.join(rollout),
    )
    .unwrap();
    let addr = start_hub(&home.0).await;
    // Reading usage is no control.
    let code = pair(&home.0, "tablet", false);
    let mut hub = Connection::connect(&addr, &code).await.unwrap();

    let ServerMessage::Usage { engines, .. } = hub.call(Command::Usage).await.unwrap() else {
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
            ("claude", vec![300, 10_080, 10_080]),
            ("codex", vec![300, 10_080])
        ]
    );
}

/// Forwards everything a [`Client`] reports.
struct Recorder(mpsc::UnboundedSender<Seen>);

#[derive(Debug)]
enum Seen {
    Status(Status),
    Machine(Machine),
    Bots(Vec<Bot>),
    Approvals(Vec<Approval>),
    Chat(String, ChatMessage),
    Answered(String),
    Cleared(String),
    SessionChat(String, ChatMessage),
    SessionCleared(String),
    CallAudio(Vec<u8>),
    CallInterrupted,
    CallEnded(Option<String>),
    Notice(Notice),
    Viewed(String, u64),
    NoticesViewed(Vec<u64>),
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

    fn chat_message(&self, bot: String, message: ChatMessage) {
        let _ = self.0.send(Seen::Chat(bot, message));
    }

    fn chat_answered(&self, bot: String, _seq: u64) {
        let _ = self.0.send(Seen::Answered(bot));
    }

    fn chat_cleared(&self, bot: String) {
        let _ = self.0.send(Seen::Cleared(bot));
    }

    fn session_chat_message(&self, session: String, message: ChatMessage) {
        let _ = self.0.send(Seen::SessionChat(session, message));
    }

    fn session_chat_cleared(&self, session: String) {
        let _ = self.0.send(Seen::SessionCleared(session));
    }

    fn call_audio(&self, audio: Vec<u8>) {
        let _ = self.0.send(Seen::CallAudio(audio));
    }

    fn call_interrupted(&self) {
        let _ = self.0.send(Seen::CallInterrupted);
    }

    fn call_ended(&self, reason: Option<String>) {
        let _ = self.0.send(Seen::CallEnded(reason));
    }

    fn notice(&self, notice: Notice) {
        let _ = self.0.send(Seen::Notice(notice));
    }

    fn chat_seen(&self, bot: String, seq: u64) {
        let _ = self.0.send(Seen::Viewed(bot, seq));
    }

    fn notices_seen(&self, notices: Vec<u64>) {
        let _ = self.0.send(Seen::NoticesViewed(notices));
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

/// Like [`wait_for`], within [`LONG_WAIT`] in all.
async fn wait_long(seen: &mut mpsc::UnboundedReceiver<Seen>, wanted: impl Fn(&Seen) -> bool) {
    timeout(LONG_WAIT, async {
        while !wanted(&seen.recv().await.unwrap()) {}
    })
    .await
    .expect("never seen");
}

#[tokio::test]
async fn client_connects_once_the_hub_appears() {
    let home = Home::new("late");
    let code = pair(&home.0, "phone", true);
    // A port bound without listening refuses the client until the hub
    // listens on it. One merely left free could be taken by another test
    // meanwhile, and the client would meet that one instead.
    let port = tokio::net::TcpSocket::new_v4().unwrap();
    port.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let addr = port.local_addr().unwrap();

    let (events, mut seen) = mpsc::unbounded_channel();
    let _client = Client::start(direct(addr.to_string(), code), Arc::new(Recorder(events)));
    wait_long(&mut seen, |s| {
        matches!(s, Seen::Status(Status::Retrying(Error::Unreachable(_))))
    })
    .await;

    let config = config(&home.0);
    let listener = port.listen(1024).unwrap();
    tokio::spawn(async move { mphantd::run(config, listener).await });

    // After its backoff, which may be several attempts on a busy machine.
    wait_long(&mut seen, |s| matches!(s, Seen::Status(Status::Connected))).await;
    // The machine says what this device may do and which herdr it follows.
    let herdr_socket = common::herdr_socket(&home.0);
    wait_long(&mut seen, |s| {
        matches!(s, Seen::Machine(m) if m.name == "testbox"
            && m.protocol == mphant_protocol::PROTOCOL_VERSION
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
    let client = Client::start(direct(addr, code), Arc::new(Recorder(events)));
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

async fn observed(
    home: &Path,
    device: &str,
    control: bool,
) -> (Client, mpsc::UnboundedReceiver<Seen>) {
    let addr = start_hub(home).await;
    let code = pair(home, device, control);
    let (events, seen) = mpsc::unbounded_channel();
    (
        Client::start(direct(addr, code), Arc::new(Recorder(events))),
        seen,
    )
}

async fn refusal(client: &Client, command: Command) -> String {
    match client.call(command).await.unwrap() {
        ServerMessage::Failed { message, .. } => message,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

fn create_bot(name: &str, engine: &str, cwd: Option<&str>) -> Command {
    Command::CreateBot {
        name: name.into(),
        title: "Mail bot".into(),
        engine: engine.into(),
        model: None,
        cwd: cwd.map(str::to_owned),
        instructions: "Sort my inbox.".into(),
    }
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

    let unknown = refusal(&client, create_bot("mail", "emacs", None)).await;
    assert!(unknown.contains("unknown engine `emacs`"), "{unknown}");
    // A provider cannot answer without knowing which model to call.
    let modelless = refusal(&client, create_bot("mail", "openai", None)).await;
    assert_eq!(modelless, "the engine `openai` needs a model");
    assert!(!home.0.join("bots/mail").exists());

    let first = client
        .call(create_bot("mail", "codex", None))
        .await
        .unwrap();
    assert!(matches!(first, ServerMessage::Done { .. }), "{first:?}");
    let duplicate = refusal(&client, create_bot("mail", "codex", None)).await;
    assert!(duplicate.contains("already exists"), "{duplicate}");

    let say = Command::Say {
        bot: "ghost".into(),
        text: "hi".into(),
    };
    assert_eq!(refusal(&client, say).await, "no bot named `ghost`");
    let empty = Command::Say {
        bot: "mail".into(),
        text: "  ".into(),
    };
    assert!(
        refusal(&client, empty)
            .await
            .starts_with("a message has 1 to")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn bots_created_at_the_same_moment_are_all_made() {
    let home = Home::new("botsmany");
    let addr = start_hub(&home.0).await;
    // One device each: a device's commands are answered one at a time.
    let mut clients = Vec::new();
    for n in 0..8 {
        let (events, _) = mpsc::unbounded_channel();
        let code = pair(&home.0, &format!("device{n}"), true);
        let client = Client::start(direct(addr.clone(), code), Arc::new(Recorder(events)));
        // Connected before the bots are asked for, so they are asked at once.
        let engines = client.call(Command::Engines).await.unwrap();
        assert!(
            matches!(engines, ServerMessage::Engines { .. }),
            "{engines:?}"
        );
        clients.push(client);
    }
    let created = futures_util::future::join_all(
        clients
            .iter()
            .enumerate()
            .map(|(n, client)| client.call(create_bot(&format!("bot{n}"), "codex", None))),
    )
    .await;
    for (n, reply) in created.into_iter().enumerate() {
        assert!(
            matches!(reply.unwrap(), ServerMessage::Done { .. }),
            "bot{n}"
        );
        assert!(
            home.0.join(format!("bots/bot{n}/bot.toml")).is_file(),
            "bot{n}"
        );
    }
    let left: Vec<_> = std::fs::read_dir(&home.0)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .filter(|name| name.to_string_lossy().contains(".tmp."))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn devices_paired_at_once_are_all_kept() {
    let home = Home::new("pairmany");
    // Bots log in as devices of their own, so several may pair at once,
    // with each other and with `mphantd pair`.
    const DEVICES: usize = 32;
    let start = std::sync::Barrier::new(DEVICES);
    std::thread::scope(|scope| {
        for n in 0..DEVICES {
            let (home, start) = (&home.0, &start);
            scope.spawn(move || {
                start.wait();
                devices::pair(home, &format!("bot:b{n}"), true).unwrap();
            });
        }
    });
    let paired = devices::list(&home.0).unwrap();
    assert_eq!(paired.len(), DEVICES, "{paired:?}");

    // Revoking at once loses none either.
    let start = std::sync::Barrier::new(DEVICES / 2);
    std::thread::scope(|scope| {
        for n in 0..DEVICES / 2 {
            let (home, start) = (&home.0, &start);
            scope.spawn(move || {
                start.wait();
                devices::revoke(home, &format!("bot:b{n}")).unwrap();
            });
        }
    });
    assert_eq!(devices::list(&home.0).unwrap().len(), DEVICES / 2);
}

#[tokio::test]
async fn read_only_device_can_read_a_chat_but_not_take_part() {
    let home = Home::new("botro");
    let (client, mut seen) = observed(&home.0, "tablet", false).await;
    wait_for(&mut seen, |s| matches!(s, Seen::Machine(m) if !m.control)).await;
    for command in [
        create_bot("mail", "codex", None),
        Command::RemoveBot { bot: "mail".into() },
        Command::Say {
            bot: "mail".into(),
            text: "hi".into(),
        },
        Command::Stop { bot: "mail".into() },
        Command::NewChat { bot: "mail".into() },
        Command::Notify {
            title: "hi".into(),
            body: String::new(),
        },
    ] {
        assert_eq!(
            refusal(&client, command).await,
            "this device is paired read-only"
        );
    }
    assert!(!home.0.join("bots").exists());
    // Reading is allowed; there is just no such bot.
    let history = Command::History {
        bot: "mail".into(),
        limit: 10,
    };
    assert_eq!(refusal(&client, history).await, "no bot named `mail`");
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
async fn due_routine_is_said_in_the_bots_conversation_once() {
    let home = Home::new("routine");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    create_fake_bot(&client, &home.0).await;

    let set = Command::SetRoutine {
        bot: "pal".into(),
        routine: every_minute("brief"),
    };
    assert!(matches!(
        client.call(set).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::Bots(bots) if schedules(bots) == ["every 1m"]),
    )
    .await;
    // Nothing is due yet, so the bot stays quiet.
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(agent_log(&home.0), Vec::<Vec<String>>::new());

    // As if the routine had last run long ago.
    std::fs::write(
        home.0.join("bots/pal/routines.state.json"),
        r#"{"brief":"2020-01-01T00:00:00"}"#,
    )
    .unwrap();

    // The chat shows the user's words; the bot is told a routine asks.
    let said = next_chat(&mut seen).await;
    assert_eq!(
        (said.role, said.text.as_str()),
        (Role::Routine, "Summarize my inbox.")
    );
    let answer = bot_says(&mut seen).await;
    assert_eq!(
        answer.last().unwrap(),
        "You said: Routine `brief`: Summarize my inbox."
    );

    // It ran; it is not said again on the following ticks.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let prompts = agent_log(&home.0)
        .into_iter()
        .filter(|entry| entry[0] == "prompt")
        .count();
    assert_eq!(prompts, 1);
}

#[tokio::test]
async fn routines_are_validated_and_removable() {
    let home = Home::new("routinecheck");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    client
        .call(create_bot("mail", "codex", None))
        .await
        .unwrap();

    let mut both = every_minute("brief");
    both.at = Some("08:00".into());
    let set = |routine| Command::SetRoutine {
        bot: "mail".into(),
        routine,
    };
    let refused = refusal(&client, set(both)).await;
    assert_eq!(refused, "a routine has either a time of day or an interval");
    let orphan = Command::SetRoutine {
        bot: "ghost".into(),
        routine: every_minute("brief"),
    };
    assert_eq!(refusal(&client, orphan).await, "no bot named `ghost`");

    client.call(set(every_minute("brief"))).await.unwrap();
    let mut daily = every_minute("brief");
    daily.every = None;
    daily.at = Some("08:00".into());
    daily.days = vec!["mon".into(), "fri".into()];
    client.call(set(daily)).await.unwrap();
    // Setting a routine with an existing name replaces it.
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::Bots(bots) if schedules(bots) == ["08:00 mon,fri"]),
    )
    .await;

    let remove = || Command::RemoveRoutine {
        bot: "mail".into(),
        routine: "brief".into(),
    };
    assert!(matches!(
        client.call(remove()).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::Bots(bots) if bots.len() == 1 && schedules(bots).is_empty()),
    )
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
        assert!(
            tokio::time::Instant::now() < deadline,
            "watched {:?}",
            watched()
        );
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
    {"name": "list_folders", "description": "List folders", "inputSchema": {"type": "object"}},
    {"name": "create_folder", "description": "Create a folder", "inputSchema": {"type": "object"}},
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
        text += "\u00e9" * params["arguments"].get("pad", 0)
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

    let read = client
        .call(app_call("read_note", r#"{"id": 7}"#))
        .await
        .unwrap();
    let ServerMessage::Text { text, .. } = read else {
        panic!("the call did not run: {read:?}");
    };
    assert_eq!(text, "read_note ok token=[hidden]");
    assert_eq!(app_calls(&home.0), "read_note {\"id\": 7}\n");

    let tools = Command::AppTools { app: "mail".into() };
    let ServerMessage::Text { text, .. } = client.call(tools).await.unwrap() else {
        panic!("tools were not described");
    };
    assert!(
        text.contains("\"send_mail\"") && text.contains("inputSchema"),
        "{text}"
    );

    let unknown = refusal(&client, app_call("fax", "{}")).await;
    assert!(unknown.contains("has no tool `fax`"), "{unknown}");
    let malformed = refusal(&client, app_call("read_note", "[1]")).await;
    assert_eq!(malformed, "the arguments must be a JSON object");
    let missing = Command::AppTools {
        app: "calendar".into(),
    };
    assert!(
        refusal(&client, missing)
            .await
            .contains("no app named `calendar`")
    );
}

#[tokio::test]
async fn outward_app_call_waits_until_the_user_allows_it() {
    let home = Home::new("appask");
    install_app(&home.0);
    let (user, mut seen) = observed(&home.0, "laptop", true).await;
    wait_for(&mut seen, |s| matches!(s, Seen::Machine(_))).await;
    let addr = std::fs::read_to_string(home.0.join("listen")).unwrap();
    // Apps are reached as a bot that exists.
    user.call(create_bot("mail", "opencode", None))
        .await
        .unwrap();
    let bot_code = pair(&home.0, "bot:mail", true);

    let mut bot = Connection::connect(&addr, &bot_code).await.unwrap();
    let send = app_call("send_mail", r#"{"to": "boss@example.com"}"#);
    let sending = tokio::spawn(async move { bot.call(send).await });

    let approval = waiting_approval(&mut seen).await;
    assert_eq!(approval.bot.as_deref(), Some("mail"));
    assert_eq!(approval.title, "mail: send_mail");
    assert!(
        approval.detail.contains("boss@example.com"),
        "{}",
        approval.detail
    );
    // Nothing has been sent while the user has not answered.
    assert_eq!(app_calls(&home.0), "");

    // The bot cannot approve its own request.
    let mut same_bot = Connection::connect(&addr, &bot_code).await.unwrap();
    let own = Command::Decide {
        approval: approval.id,
        allow: true,
    };
    let ServerMessage::Failed { message, .. } = same_bot.call(own).await.unwrap() else {
        panic!("a bot answered an approval");
    };
    assert_eq!(message, "bots cannot answer approvals");
    assert_eq!(app_calls(&home.0), "");

    let allow = Command::Decide {
        approval: approval.id,
        allow: true,
    };
    assert!(matches!(
        user.call(allow).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    let sent = timeout(WAIT, sending).await.unwrap().unwrap().unwrap();
    let ServerMessage::Text { text, .. } = sent else {
        panic!("the allowed call did not run: {sent:?}");
    };
    assert_eq!(text, "send_mail ok token=[hidden]");
    assert_eq!(
        app_calls(&home.0),
        "send_mail {\"to\": \"boss@example.com\"}\n"
    );
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::Approvals(a) if a.is_empty()),
    )
    .await;

    // Answering twice is refused.
    let again = Command::Decide {
        approval: approval.id,
        allow: true,
    };
    assert!(refusal(&user, again).await.contains("no such approval"));
}

#[tokio::test]
async fn hand_added_app_asks_before_creating_but_lists_at_once() {
    let home = Home::new("appcreate");
    install_app(&home.0);
    let (user, mut seen) = observed(&home.0, "laptop", true).await;
    wait_for(&mut seen, |s| matches!(s, Seen::Machine(_))).await;
    let addr = std::fs::read_to_string(home.0.join("listen")).unwrap();
    user.call(create_bot("mail", "opencode", None))
        .await
        .unwrap();
    let bot_code = pair(&home.0, "bot:mail", true);
    let mut bot = Connection::connect(&addr, &bot_code).await.unwrap();

    let listed = bot.call(app_call("list_folders", "{}")).await.unwrap();
    let ServerMessage::Text { text, .. } = listed else {
        panic!("listing did not run at once: {listed:?}");
    };
    assert_eq!(text, "list_folders ok token=[hidden]");

    let creating = tokio::spawn(async move {
        bot.call(app_call("create_folder", r#"{"name": "x"}"#))
            .await
    });
    let approval = waiting_approval(&mut seen).await;
    assert_eq!(approval.title, "mail: create_folder");
    assert_eq!(app_calls(&home.0), "list_folders {}\n");

    let allow = Command::Decide {
        approval: approval.id,
        allow: true,
    };
    user.call(allow).await.unwrap();
    let created = timeout(WAIT, creating).await.unwrap().unwrap().unwrap();
    assert!(
        matches!(&created, ServerMessage::Text { text, .. } if text == "create_folder ok token=[hidden]"),
        "{created:?}"
    );
    assert_eq!(
        app_calls(&home.0),
        "list_folders {}\ncreate_folder {\"name\": \"x\"}\n"
    );
}

#[tokio::test]
async fn denied_and_abandoned_app_calls_never_run() {
    let home = Home::new("appdeny");
    install_app(&home.0);
    let (user, mut seen) = observed(&home.0, "laptop", true).await;
    wait_for(&mut seen, |s| matches!(s, Seen::Machine(_))).await;
    let addr = std::fs::read_to_string(home.0.join("listen")).unwrap();
    user.call(create_bot("mail", "opencode", None))
        .await
        .unwrap();
    let bot_code = pair(&home.0, "bot:mail", true);

    // Denied: the tool declares itself destructive, so it asks too.
    let mut bot = Connection::connect(&addr, &bot_code).await.unwrap();
    let wiping = tokio::spawn(async move { bot.call(app_call("wipe", "{}")).await });
    let approval = waiting_approval(&mut seen).await;
    assert_eq!(approval.title, "mail: wipe");
    let deny = Command::Decide {
        approval: approval.id,
        allow: false,
    };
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
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::Approvals(a) if a.is_empty()),
    )
    .await;

    assert_eq!(app_calls(&home.0), "");
}

#[tokio::test]
async fn paying_is_refused_without_asking() {
    let home = Home::new("apppay");
    install_app(&home.0);
    let (client, mut seen) = observed(&home.0, "laptop", true).await;

    let message = refusal(&client, app_call("pay_invoice", r#"{"amount": 100}"#)).await;
    assert_eq!(
        message,
        "`pay_invoice` is never done for a bot; ask the user to do it themselves"
    );
    assert_eq!(app_calls(&home.0), "");
    // The user was not bothered either.
    while let Ok(event) = seen.try_recv() {
        assert!(
            !matches!(&event, Seen::Approvals(a) if !a.is_empty()),
            "{event:?}"
        );
    }
}

#[tokio::test]
async fn a_bot_toml_written_in_place_keeps_the_bot_meanwhile() {
    let home = Home::new("appedit");
    install_app(&home.0);
    let (user, mut seen) = observed(&home.0, "laptop", true).await;
    wait_for(&mut seen, |s| matches!(s, Seen::Machine(_))).await;
    let addr = std::fs::read_to_string(home.0.join("listen")).unwrap();
    user.call(create_bot("mail", "opencode", None))
        .await
        .unwrap();
    wait_for(&mut seen, |s| matches!(s, Seen::Bots(b) if b.len() == 1)).await;
    let mut bot = Connection::connect(&addr, &pair(&home.0, "bot:mail", true))
        .await
        .unwrap();
    let read = bot.call(app_call("read_note", "{}")).await.unwrap();
    assert!(matches!(read, ServerMessage::Text { .. }), "{read:?}");

    // Written in place, in pieces slower than the hub rereads it, so the
    // hub reads it empty and half there while the bot calls its app.
    let path = home.0.join("bots/mail/bot.toml");
    let manifest = std::fs::read_to_string(&path)
        .unwrap()
        .replace("Mail bot", "Post bot");
    assert!(manifest.contains("Post bot"), "{manifest}");
    let writing = tokio::task::spawn_blocking(move || {
        use std::io::Write;
        let mut file = std::fs::File::create(&path).unwrap();
        for piece in manifest.as_bytes().chunks(manifest.len().div_ceil(3)) {
            std::thread::sleep(Duration::from_millis(400));
            file.write_all(piece).unwrap();
        }
    });
    while !writing.is_finished() {
        let read = bot.call(app_call("read_note", "{}")).await.unwrap();
        assert!(matches!(read, ServerMessage::Text { .. }), "{read:?}");
    }
    writing.await.unwrap();

    // No list sent to devices left the bot out, and the finished file counts.
    loop {
        let next = timeout(WAIT, seen.recv()).await.unwrap().unwrap();
        if let Seen::Bots(bots) = next {
            let titles: Vec<&str> = bots.iter().map(|b| b.title.as_str()).collect();
            assert_eq!(titles.len(), 1, "{titles:?}");
            if titles == ["Post bot"] {
                break;
            }
        }
    }
}

/// A harness speaking ACP. It logs what it is asked and answers by keyword:
/// "slow" waits to be cancelled, "danger" asks for permission first, "jot"
/// asks for approval in a form, as omp does before it writes a file,
/// "drift" leaves its mode, and "refuse", "tiny", "fumble" and "explode"
/// end the turn badly. Started with the extra argument `locked` it wants
/// the user to sign in first, with `forgetful` it cannot load a session it
/// had before, with `stubborn` it refuses to change its mode, and with
/// `fickle` it changes it only once.
const FAKE_AGENT: &str = r#"
import json, sys

def note(*parts):
    with open(sys.argv[1], "a") as log:
        log.write(json.dumps(parts) + "\n")

def send(message):
    sys.stdout.write(json.dumps(message) + "\n")
    sys.stdout.flush()

def opened(method, params):
    # What a session is opened with, beside the log the tests count.
    with open(sys.argv[1] + ".open", "a") as log:
        log.write(json.dumps({"method": method, "mcpServers": params.get("mcpServers"),
                              "_meta": params.get("_meta")}) + "\n")

forgetful = sys.argv[2:] == ["forgetful"]
mode_changes = {"stubborn": 0, "fickle": 1}.get(sys.argv[2], 99) if sys.argv[2:] else 99

def set_mode(message):
    global mode_changes
    params = message["params"]
    note("mode", params["sessionId"], params["modeId"])
    if mode_changes == 0:
        send({"jsonrpc": "2.0", "id": message["id"],
              "error": {"code": -32602, "message": "Invalid params", "data": "no such mode"}})
        return
    mode_changes -= 1
    update(params["sessionId"], {"sessionUpdate": "current_mode_update",
                                 "currentModeId": params["modeId"]})
    send({"jsonrpc": "2.0", "id": message["id"], "result": {}})

def read():
    line = sys.stdin.readline()
    if not line:
        sys.exit(0)
    return json.loads(line)

def update(session, body):
    send({"jsonrpc": "2.0", "method": "session/update",
          "params": {"sessionId": session, "update": body}})

def chunk(session, text):
    update(session, {"sessionUpdate": "agent_message_chunk",
                     "content": {"type": "text", "text": text}})

while True:
    message = read()
    method, params = message.get("method"), message.get("params", {})
    def reply(result):
        send({"jsonrpc": "2.0", "id": message["id"], "result": result})
    if method == "initialize":
        # What it was offered, apart from the requests, for the conformance suite.
        with open(sys.argv[1] + ".init", "w") as offered:
            json.dump(params.get("clientCapabilities"), offered)
        reply({"protocolVersion": 1, "agentCapabilities": {"loadSession": not forgetful}})
    elif method in ("session/new", "session/load") and sys.argv[2:] == ["locked"]:
        send({"jsonrpc": "2.0", "id": message["id"],
              "error": {"code": -32000, "message": "Authentication required"}})
    elif method == "session/new":
        opened(method, params)
        note("new", params["cwd"])
        reply({"sessionId": "first-session", "modes": {
            "currentModeId": "loose",
            "availableModes": [{"id": "careful", "name": "Careful"}, {"id": "loose", "name": "Loose"}]}})
    elif method == "session/set_mode":
        set_mode(message)
    elif method == "session/load":
        opened(method, params)
        note("load", params["sessionId"])
        chunk(params["sessionId"], "an old message, replayed")
        reply({})
    elif method == "session/prompt":
        session = params["sessionId"]
        texts = [block["text"] for block in params["prompt"]]
        note("prompt", *texts)
        # What it is told before the message is not the message.
        said = texts[-1].split("\n)\n\n")[-1]
        if "slow" in said:
            chunk(session, "starting")
            while read().get("method") != "session/cancel":
                pass
            note("cancelled")
            reply({"stopReason": "cancelled"})
        elif "refuse" in said:
            reply({"stopReason": "refusal"})
        elif "signin" in said:
            send({"jsonrpc": "2.0", "id": message["id"],
                  "error": {"code": -32000, "message": "Authentication required"}})
        elif "offline" in said:
            send({"jsonrpc": "2.0", "id": message["id"],
                  "error": {"code": -32603, "message": "Internal error: network unreachable"}})
        elif "tiny" in said:
            chunk(session, "Once upon")
            reply({"stopReason": "max_tokens"})
        elif "fumble" in said:
            update(session, {"sessionUpdate": "tool_call", "toolCallId": "t2",
                             "title": "open the door", "kind": "execute", "status": "pending"})
            update(session, {"sessionUpdate": "tool_call_update", "toolCallId": "t2",
                             "status": "failed"})
            reply({"stopReason": "end_turn"})
        elif "limit" in said:
            # claude-agent-acp says a usage limit as a message, then fails.
            words = "You've hit your limit · resets 5pm"
            chunk(session, words)
            send({"jsonrpc": "2.0", "id": message["id"],
                  "error": {"code": -32603, "message": "Internal error: " + words}})
        elif "explode" in said:
            send({"jsonrpc": "2.0", "id": message["id"],
                  "error": {"code": -32603, "message": "internal error", "data": "token=abc123def456"}})
        elif "drift" in said:
            update(session, {"sessionUpdate": "current_mode_update", "currentModeId": "loose"})
            asked = read()
            if asked.get("method") == "session/set_mode":
                set_mode(asked)
            chunk(session, "still here")
            reply({"stopReason": "end_turn"})
        elif "jot" in said:
            update(session, {"sessionUpdate": "tool_call", "toolCallId": "t3",
                             "title": "write: notes.txt", "kind": "edit", "status": "pending",
                             "rawInput": {"path": "notes.txt", "content": "hi"}})
            # A form that asks the user something else comes first.
            send({"jsonrpc": "2.0", "id": 901, "method": "elicitation/create",
                  "params": {"mode": "form", "sessionId": session, "message": "Which file?",
                             "requestedSchema": {"type": "object", "properties": {
                                 "value": {"type": "string", "enum": ["notes.txt", "todo.txt"]}}}}})
            note("question", read()["result"]["action"])
            send({"jsonrpc": "2.0", "id": 902, "method": "elicitation/create",
                  "params": {"mode": "form", "sessionId": session,
                             "message": "Allow tool: write\nPath: notes.txt\nContent:\nhi",
                             "requestedSchema": {"type": "object", "properties": {"value": {
                                 "type": "string",
                                 "enum": ["Approve", "Approve write for this session", "Deny"]}},
                                 "required": ["value"]}}})
            answer = read()["result"]
            allowed = answer.get("content", {}).get("value") == "Approve"
            if allowed:
                open("notes.txt", "w").write("hi")
            update(session, {"sessionUpdate": "tool_call_update", "toolCallId": "t3",
                             "status": "completed" if allowed else "failed"})
            chunk(session, "written" if allowed else "not written")
            reply({"stopReason": "end_turn"})
        elif "danger" in said:
            update(session, {"sessionUpdate": "tool_call", "toolCallId": "t1",
                             "title": "rm -rf build", "kind": "execute", "status": "pending",
                             "rawInput": {"command": "rm -rf build"}})
            send({"jsonrpc": "2.0", "id": 900, "method": "session/request_permission",
                  "params": {"sessionId": session, "toolCall": {"toolCallId": "t1"},
                             "options": [
                                 {"optionId": "yes", "name": "Allow", "kind": "allow_once"},
                                 {"optionId": "no", "name": "Reject", "kind": "reject_once"}]}})
            outcome = read()["result"]["outcome"]
            allowed = outcome.get("optionId") == "yes"
            if allowed:
                open("danger.done", "w").close()
            if not allowed and "give up" in said:
                # Codex ends the turn on a denial.
                reply({"stopReason": "cancelled"})
                continue
            update(session, {"sessionUpdate": "tool_call_update", "toolCallId": "t1",
                             "status": "completed" if allowed else "failed"})
            # OpenCode fails the step and says nothing more; others go on.
            if allowed or "fail" not in said:
                chunk(session, "deleted" if allowed else "kept")
            reply({"stopReason": "end_turn"})
        else:
            chunk(session, "Hello ")
            chunk(session, "there")
            update(session, {"sessionUpdate": "tool_call", "toolCallId": "t0",
                             "title": "look around", "kind": "read", "status": "pending"})
            update(session, {"sessionUpdate": "tool_call_update", "toolCallId": "t0",
                             "status": "completed"})
            chunk(session, "You said: " + said)
            reply({"stopReason": "end_turn"})
"#;

/// Creates the bot `pal`, answered by the fake harness.
async fn create_fake_bot(client: &Client, home: &Path) {
    let created = client
        .call(create_bot("pal", "opencode", None))
        .await
        .unwrap();
    assert!(matches!(created, ServerMessage::Done { .. }), "{created:?}");
    std::fs::write(home.join("fake_agent.py"), FAKE_AGENT).unwrap();
    point_at_fake_agent(home, "");
}

/// Makes the fake harness the bot's engine. A different `extra` argument
/// makes the hub start it anew; it is still the same engine to the user.
fn point_at_fake_agent(home: &Path, extra: &str) {
    point_at_fake_agent_as(home, "fake", extra);
}

/// Makes the fake harness the bot's engine under the name `engine`.
fn point_at_fake_agent_as(home: &Path, engine: &str, extra: &str) {
    let manifest = format!(
        "title = \"Pal\"\nengine = {engine:?}\ncommand = [\"python3\", {:?}, {:?}, {extra:?}]\n",
        home.join("fake_agent.py"),
        home.join("agent.log"),
    );
    std::fs::write(home.join("bots/pal/bot.toml"), manifest).unwrap();
}

/// Makes the fake harness the bot's engine, declared to ask before acting
/// in its mode `careful`.
fn point_at_careful_fake_agent(home: &Path, extra: &str) {
    point_at_fake_agent(home, extra);
    let path = home.join("bots/pal/bot.toml");
    let manifest = std::fs::read_to_string(&path).unwrap();
    std::fs::write(path, manifest + "asking_mode = \"careful\"\n").unwrap();
}

/// Waits for the line that says another engine answers now.
async fn now_answered_by(seen: &mut mpsc::UnboundedReceiver<Seen>) -> String {
    loop {
        if let Seen::Chat(_, message) = timeout(WAIT, seen.recv()).await.unwrap().unwrap()
            && message.mark == Some(Mark::EngineChanged)
        {
            assert_eq!((message.role, message.done), (Role::Action, true));
            return message.text;
        }
    }
}

/// What the fake harness was asked, one entry per request.
fn agent_log(home: &Path) -> Vec<Vec<String>> {
    std::fs::read_to_string(home.join("agent.log"))
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn say(text: &str) -> Command {
    Command::Say {
        bot: "pal".into(),
        text: text.into(),
    }
}

/// The next finished message of the conversation with `pal`.
async fn next_chat(seen: &mut mpsc::UnboundedReceiver<Seen>) -> ChatMessage {
    loop {
        if let Seen::Chat(bot, message) = timeout(WAIT, seen.recv()).await.unwrap().unwrap()
            && bot == "pal"
            && message.done
        {
            return message;
        }
    }
}

/// Everything the bot shows until it has answered, as `role: text` lines
/// for all but its own words.
async fn bot_says(seen: &mut mpsc::UnboundedReceiver<Seen>) -> Vec<String> {
    let mut said = Vec::new();
    loop {
        match timeout(WAIT, seen.recv()).await.unwrap().unwrap() {
            Seen::Chat(bot, message) if bot == "pal" && message.done => {
                said.push(match message.role {
                    Role::Bot => message.text,
                    role if message.failed => format!("{role:?}: {} (failed)", message.text),
                    role => format!("{role:?}: {}", message.text),
                })
            }
            Seen::Answered(bot) if bot == "pal" => return said,
            _ => {}
        }
    }
}

/// The last message of the conversation, which must be a problem, with
/// what the hub says can be done about it.
async fn last_problem(client: &Client) -> (ChatMessage, Problem) {
    let last = history(client).await.pop().unwrap();
    assert_eq!(last.role, Role::Problem, "{last:?}");
    let problem = last.problem.clone().expect("the problem has a kind");
    (last, problem)
}

async fn details(client: &Client, problem: Option<u64>) -> String {
    let ask = Command::ProblemDetail {
        bot: "pal".into(),
        problem,
    };
    match client.call(ask).await.unwrap() {
        ServerMessage::Text { text, .. } => text,
        other => panic!("expected the details, got {other:?}"),
    }
}

/// Asks for the turn behind `problem` to be answered again and returns the
/// message the bot is answering.
async fn retry(client: &Client, problem: Option<u64>) -> u64 {
    let again = Command::Retry {
        bot: "pal".into(),
        problem,
    };
    match client.call(again).await.unwrap() {
        ServerMessage::Retrying { seq, .. } => seq,
        other => panic!("expected a retry, got {other:?}"),
    }
}

async fn history(client: &Client) -> Vec<ChatMessage> {
    let history = Command::History {
        bot: "pal".into(),
        limit: 100,
    };
    match client.call(history).await.unwrap() {
        ServerMessage::History { messages, .. } => messages,
        other => panic!("expected the conversation, got {other:?}"),
    }
}

#[tokio::test]
async fn harness_bot_answers_in_a_conversation_the_hub_keeps() {
    let home = Home::new("chat");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    create_fake_bot(&client, &home.0).await;

    assert!(matches!(
        client.call(say("hi")).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    let said = bot_says(&mut seen).await;
    assert_eq!(
        said,
        [
            "User: hi",
            "Hello there",
            "Action: look around",
            "You said: hi"
        ]
    );

    // The first prompt of a session tells the harness who the bot is and how
    // to reach the hub; the session is remembered for later.
    let log = agent_log(&home.0);
    let bot_dir = home.0.join("bots/pal");
    assert_eq!(log[0], ["new", bot_dir.to_str().unwrap()]);
    assert_eq!(log[1].len(), 3, "{:?}", log[1]);
    assert!(
        log[1][1].contains("# Pal") && log[1][1].contains("Sort my inbox."),
        "{}",
        log[1][1]
    );
    assert!(
        log[1][1].contains("/opt/mphant/bin/mph notify"),
        "{}",
        log[1][1]
    );
    assert_eq!(log[1][2], "hi");
    assert_eq!(
        std::fs::read_to_string(bot_dir.join("session")).unwrap(),
        "first-session"
    );

    // Later prompts carry only what was said.
    client.call(say("and again")).await.unwrap();
    assert_eq!(
        bot_says(&mut seen).await.last().unwrap(),
        "You said: and again"
    );
    assert_eq!(agent_log(&home.0)[2], ["prompt", "and again"]);

    // Any device can read the whole conversation, in order.
    let kept = history(&client).await;
    let texts: Vec<&str> = kept.iter().map(|m| m.text.as_str()).collect();
    let expected = [
        "hi",
        "Hello there",
        "look around",
        "You said: hi",
        "and again",
        "Hello there",
        "look around",
        "You said: and again",
    ];
    assert_eq!(texts, expected);
    assert!(kept.windows(2).all(|pair| pair[0].seq < pair[1].seq));
    assert!(kept.iter().all(|m| m.done));

    // A harness that was restarted continues its session: it is not told who
    // it is again, and what it replays is not shown twice.
    point_at_fake_agent(&home.0, "restarted");
    client.call(say("still there?")).await.unwrap();
    assert_eq!(
        bot_says(&mut seen).await,
        [
            "User: still there?",
            "Hello there",
            "Action: look around",
            "You said: still there?"
        ]
    );
    let log = agent_log(&home.0);
    assert_eq!(
        log[3..],
        [
            vec!["load", "first-session"],
            vec!["prompt", "still there?"]
        ]
    );

    // The harness reaches the hub as the bot, with a link of its own, and
    // loses it when the bot is removed.
    let link: mphant_protocol::PairingLink = std::fs::read_to_string(bot_dir.join(".mphant/login"))
        .unwrap()
        .parse()
        .unwrap();
    let mut bot = Connection::connect(&link.addr, &link.code).await.unwrap();
    let notify = Command::Notify {
        title: "Done".into(),
        body: "Inbox sorted".into(),
    };
    assert!(matches!(
        bot.call(notify).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::Notice(n) if n.bot.as_deref() == Some("pal") && n.title == "Done"),
    )
    .await;
    let remove = Command::RemoveBot { bot: "pal".into() };
    assert!(matches!(
        client.call(remove).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::Bots(bots) if bots.is_empty()),
    )
    .await;
    assert!(!bot_dir.exists());
    let again = Connection::connect(&link.addr, &link.code).await;
    assert!(matches!(again, Err(Error::Rejected)), "{:?}", again.err());
}

/// The next report of what was seen on some device, skipping the rest.
async fn next_seen(seen: &mut mpsc::UnboundedReceiver<Seen>) -> Seen {
    loop {
        if let report @ (Seen::Viewed(..) | Seen::NoticesViewed(_)) =
            timeout(WAIT, seen.recv()).await.unwrap().unwrap()
        {
            return report;
        }
    }
}

/// The id of the next notice titled `title`.
async fn notice_id(seen: &mut mpsc::UnboundedReceiver<Seen>, title: &str) -> u64 {
    loop {
        if let Seen::Notice(notice) = timeout(WAIT, seen.recv()).await.unwrap().unwrap()
            && notice.title == title
        {
            assert!(notice.id > 0);
            return notice.id;
        }
    }
}

#[tokio::test]
async fn what_one_device_saw_clears_the_notifications_of_all() {
    let home = Home::new("seen");
    let (laptop, mut on_laptop) = observed(&home.0, "laptop", true).await;
    create_fake_bot(&laptop, &home.0).await;
    let addr = std::fs::read_to_string(home.0.join("listen")).unwrap();
    let watch = |device: &str, control: bool| {
        let (events, seen) = mpsc::unbounded_channel();
        let code = pair(&home.0, device, control);
        let client = Client::start(direct(addr.clone(), code), Arc::new(Recorder(events)));
        (client, seen)
    };
    // Seeing is reading: a read-only phone may say what it showed.
    let (phone, mut on_phone) = watch("phone", false);
    wait_for(&mut on_phone, |s| matches!(s, Seen::Approvals(_))).await;

    laptop.call(say("hi")).await.unwrap();
    bot_says(&mut on_laptop).await;
    let last = history(&laptop).await.last().unwrap().seq;
    let seen_to = |seq| Command::Seen {
        bot: "pal".into(),
        seq,
    };

    // The phone showed the chat to its end. Every device hears how far,
    // and no further than what was said.
    assert!(matches!(
        phone.call(seen_to(last + 10)).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    for events in [&mut on_laptop, &mut on_phone] {
        let report = next_seen(events).await;
        assert!(
            matches!(&report, Seen::Viewed(bot, seq) if bot == "pal" && *seq == last),
            "{report:?}"
        );
    }
    // Having seen less, or the same, again is no news.
    phone.call(seen_to(1)).await.unwrap();
    phone.call(seen_to(last)).await.unwrap();

    // A notice opened on one device is seen on all of them, once.
    let notify = |title: &str| Command::Notify {
        title: title.into(),
        body: String::new(),
    };
    laptop.call(notify("Backup done")).await.unwrap();
    let backup = notice_id(&mut on_phone, "Backup done").await;
    assert_eq!(notice_id(&mut on_laptop, "Backup done").await, backup);
    let opened = Command::SeenNotice { notice: backup };
    assert!(matches!(
        phone.call(opened.clone()).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    for events in [&mut on_laptop, &mut on_phone] {
        let report = next_seen(events).await;
        assert!(
            matches!(&report, Seen::NoticesViewed(ids) if *ids == [backup]),
            "{report:?}"
        );
    }
    phone.call(opened).await.unwrap();

    // A bot's notice is seen with its conversation, even when nothing new
    // was said there since.
    let link: PairingLink = std::fs::read_to_string(home.0.join("bots/pal/.mphant/login"))
        .unwrap()
        .parse()
        .unwrap();
    let mut bot = Connection::connect(&link.addr, &link.code).await.unwrap();
    bot.call(notify("Inbox sorted")).await.unwrap();
    let sorted = notice_id(&mut on_laptop, "Inbox sorted").await;
    laptop.call(seen_to(last)).await.unwrap();
    let report = next_seen(&mut on_laptop).await;
    assert!(
        matches!(&report, Seen::NoticesViewed(ids) if *ids == [sorted]),
        "{report:?}"
    );
    // Only the user says what the user saw, and only of what exists.
    let ServerMessage::Failed { message, .. } = bot.call(seen_to(last)).await.unwrap() else {
        panic!("a bot said what the user saw");
    };
    assert_eq!(message, "bots cannot say what the user has seen");
    let elsewhere = Command::Seen {
        bot: "nobody".into(),
        seq: 1,
    };
    assert!(matches!(
        laptop.call(elsewhere).await.unwrap(),
        ServerMessage::Failed { .. }
    ));

    // A device that connects later hears what was seen before it came.
    let (_tablet, mut on_tablet) = watch("tablet", true);
    let report = next_seen(&mut on_tablet).await;
    assert!(
        matches!(&report, Seen::Viewed(bot, seq) if bot == "pal" && *seq == last),
        "{report:?}"
    );
    let report = next_seen(&mut on_tablet).await;
    assert!(
        matches!(&report, Seen::NoticesViewed(ids) if *ids == [backup, sorted]),
        "{report:?}"
    );

    // A conversation started over has not been seen.
    laptop
        .call(Command::NewChat { bot: "pal".into() })
        .await
        .unwrap();
    wait_for(
        &mut on_laptop,
        |s| matches!(s, Seen::Cleared(bot) if bot == "pal"),
    )
    .await;
    let (_watch, mut on_watch) = watch("watch", false);
    let report = next_seen(&mut on_watch).await;
    assert!(matches!(report, Seen::NoticesViewed(_)), "{report:?}");
}

/// Passes bytes between clients and the hub at `hub`. Once `cut` is set,
/// the connections open until then carry nothing more either way but stay
/// open, as when a NAT or a Wi-Fi network forgets them; new ones work.
async fn start_forgetful_network(hub: String, cut: Arc<AtomicBool>) -> String {
    use std::sync::atomic::AtomicU64;
    use tokio::io::AsyncReadExt;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let accepted = Arc::new(AtomicU64::new(0));
    let forgotten_below = Arc::new(AtomicU64::new(0));
    tokio::spawn(async move {
        loop {
            let (client, _) = listener.accept().await.unwrap();
            let number = accepted.fetch_add(1, Ordering::SeqCst);
            let server = tokio::net::TcpStream::connect(&hub).await.unwrap();
            let (cut, accepted, forgotten_below) =
                (cut.clone(), accepted.clone(), forgotten_below.clone());
            let forgotten = move || {
                if cut.swap(false, Ordering::SeqCst) {
                    forgotten_below.store(accepted.load(Ordering::SeqCst), Ordering::SeqCst);
                }
                number < forgotten_below.load(Ordering::SeqCst)
            };
            let pass = move |mut from: tokio::net::tcp::OwnedReadHalf,
                             mut to: tokio::net::tcp::OwnedWriteHalf| async move {
                let mut buffer = vec![0; 16 * 1024];
                loop {
                    let n = match from.read(&mut buffer).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => n,
                    };
                    if !forgotten() && to.write_all(&buffer[..n]).await.is_err() {
                        return;
                    }
                }
            };
            let (from_client, to_client) = client.into_split();
            let (from_hub, to_hub) = server.into_split();
            tokio::spawn(pass.clone()(from_client, to_hub));
            tokio::spawn(pass(from_hub, to_client));
        }
    });
    addr
}

#[tokio::test]
async fn a_connection_the_network_dropped_silently_is_noticed_and_made_again() {
    let home = Home::new("keepalive");
    let hub = start_hub(&home.0).await;
    let cut = Arc::new(AtomicBool::new(false));
    let addr = start_forgetful_network(hub, cut.clone()).await;
    let keep_alive = KeepAlive {
        after: Duration::from_millis(300),
        within: Duration::from_millis(300),
    };
    let (events, mut seen) = mpsc::unbounded_channel();
    let code = pair(&home.0, "phone", true);
    let client = Client::start_with(direct(addr, code), Arc::new(Recorder(events)), keep_alive);
    wait_for(&mut seen, |s| matches!(s, Seen::Approvals(_))).await;

    // A quiet connection that works stays up, ping after ping.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    while let Ok(event) = seen.try_recv() {
        assert!(!matches!(event, Seen::Status(_)), "{event:?}");
    }

    // The network forgets it: no error, no close, just nothing.
    cut.store(true, Ordering::SeqCst);
    let lost = tokio::time::Instant::now();
    wait_for(&mut seen, |s| {
        matches!(s, Seen::Status(Status::Retrying(Error::Unreachable(why)))
            if why == "the hub stopped answering")
    })
    .await;
    // Within the bound, give or take a check that had just been made.
    let noticed = lost.elapsed();
    assert!(noticed < Duration::from_millis(1200), "{noticed:?}");

    // A new connection is made, and works.
    wait_for(&mut seen, |s| matches!(s, Seen::Status(Status::Connected))).await;
    assert!(matches!(
        client.call(Command::Engines).await.unwrap(),
        ServerMessage::Engines { .. }
    ));
}

#[tokio::test]
async fn harness_permission_request_is_decided_by_the_user() {
    let home = Home::new("chatask");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    create_fake_bot(&client, &home.0).await;

    for (allow, outcome) in [
        (false, ["Action: You denied rm -rf build", "kept"]),
        (true, ["Action: rm -rf build", "deleted"]),
    ] {
        client.call(say("do the danger thing")).await.unwrap();
        let approval = waiting_approval(&mut seen).await;
        assert_eq!(approval.bot.as_deref(), Some("pal"));
        assert_eq!(approval.title, "rm -rf build");
        assert!(
            approval.detail.contains("rm -rf build"),
            "{}",
            approval.detail
        );
        let decide = Command::Decide {
            approval: approval.id,
            allow,
        };
        assert!(matches!(
            client.call(decide).await.unwrap(),
            ServerMessage::Done { .. }
        ));
        let said = bot_says(&mut seen).await;
        assert_eq!(said[said.len() - 2..], outcome);
    }

    // A harness that ends the turn on a denial, or fails the step and says
    // nothing more, shows the user's decision and no problem.
    for asked in ["danger, then give up", "danger, then fail"] {
        client.call(say(asked)).await.unwrap();
        let approval = waiting_approval(&mut seen).await;
        let decide = Command::Decide {
            approval: approval.id,
            allow: false,
        };
        client.call(decide).await.unwrap();
        assert_eq!(
            bot_says(&mut seen).await,
            ["Action: You denied rm -rf build"],
            "{asked}"
        );
    }
    // Marked, so an engine taking over reads it as the user's decision.
    let denials = history(&client)
        .await
        .into_iter()
        .filter(|m| m.text.starts_with("You denied"));
    assert!(denials.clone().count() == 3 && denials.clone().all(|m| m.mark == Some(Mark::Denied)));
    let problems: Vec<_> = history(&client)
        .await
        .into_iter()
        .filter(|m| m.role == Role::Problem)
        .collect();
    assert!(problems.is_empty(), "{problems:?}");
    // The conversation goes on with the same harness.
    client.call(say("hi")).await.unwrap();
    assert_eq!(bot_says(&mut seen).await.last().unwrap(), "You said: hi");
    assert_eq!(
        agent_log(&home.0)
            .iter()
            .filter(|entry| entry[0] == "new")
            .count(),
        1
    );
}

#[tokio::test]
async fn harness_approval_form_is_decided_by_the_user() {
    let home = Home::new("chatform");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    create_fake_bot(&client, &home.0).await;

    for (allow, outcome) in [
        (
            false,
            ["Action: You denied write: notes.txt", "not written"],
        ),
        (true, ["Action: write: notes.txt", "written"]),
    ] {
        client.call(say("jot it down")).await.unwrap();
        let approval = waiting_approval(&mut seen).await;
        assert_eq!(approval.bot.as_deref(), Some("pal"));
        assert_eq!(approval.title, "write: notes.txt");
        // What the call is given, rather than the form's words.
        assert!(
            approval.detail.contains("\"content\": \"hi\""),
            "{}",
            approval.detail
        );
        let decide = Command::Decide {
            approval: approval.id,
            allow,
        };
        client.call(decide).await.unwrap();
        let said = bot_says(&mut seen).await;
        assert_eq!(said[said.len() - 2..], outcome);
        let written = home.0.join("bots/pal/notes.txt").exists();
        assert_eq!(written, allow);
    }
    // A form asking anything else is declined, the user never asked.
    let questions: Vec<_> = agent_log(&home.0)
        .into_iter()
        .filter(|entry| entry[0] == "question")
        .collect();
    assert_eq!(
        questions,
        [["question", "decline"], ["question", "decline"]]
    );
}

#[tokio::test]
async fn harness_is_put_in_the_mode_in_which_it_asks_on_every_session() {
    let home = Home::new("chatmode");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    create_fake_bot(&client, &home.0).await;
    point_at_careful_fake_agent(&home.0, "");

    // Before it is given anything to do.
    client.call(say("hi")).await.unwrap();
    assert_eq!(bot_says(&mut seen).await.last().unwrap(), "You said: hi");
    let log = agent_log(&home.0);
    assert_eq!(log[1], ["mode", "first-session", "careful"]);
    assert_eq!(log[2][0], "prompt");

    // A continued session may have been left in another mode.
    point_at_careful_fake_agent(&home.0, "restarted");
    client.call(say("still there?")).await.unwrap();
    bot_says(&mut seen).await;
    let log = agent_log(&home.0);
    assert_eq!(
        log[3..5],
        [
            vec!["load", "first-session"],
            vec!["mode", "first-session", "careful"]
        ]
    );

    // One that leaves it in the middle of a turn is put back at once.
    client.call(say("drift away")).await.unwrap();
    assert_eq!(bot_says(&mut seen).await.last().unwrap(), "still here");
    assert_eq!(
        agent_log(&home.0).last().unwrap(),
        &["mode", "first-session", "careful"]
    );
}

#[tokio::test]
async fn harness_that_will_not_ask_is_given_nothing_to_do() {
    let home = Home::new("chatstubborn");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    create_fake_bot(&client, &home.0).await;
    point_at_careful_fake_agent(&home.0, "stubborn");

    client.call(say("delete everything")).await.unwrap();
    let said = bot_says(&mut seen).await;
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(
        said[1].starts_with("Problem: Something went wrong"),
        "{said:?}"
    );
    let log = agent_log(&home.0);
    assert!(log.iter().all(|entry| entry[0] != "prompt"), "{log:?}");
    assert_eq!(log.last().unwrap(), &["mode", "first-session", "careful"]);
    let why = details(&client, None).await;
    assert!(
        why.contains("would not switch to its mode `careful`"),
        "{why}"
    );
    // The session is not kept, so the next one is told who the bot is.
    assert!(!home.0.join("bots/pal/session").exists());

    // One that gives in once and then leaves the mode for good is shut
    // down in the middle of its turn.
    point_at_careful_fake_agent(&home.0, "fickle");
    client.call(say("drift away")).await.unwrap();
    let said = bot_says(&mut seen).await;
    assert!(said.last().unwrap().starts_with("Problem: "), "{said:?}");
    assert!(!said.iter().any(|s| s == "still here"), "{said:?}");
    let why = details(&client, None).await;
    assert!(why.contains("would not go back to `careful`"), "{why}");
}

#[tokio::test]
async fn an_engine_that_cannot_be_made_to_ask_says_so() {
    let home = Home::new("unasked");
    let (client, _seen) = observed(&home.0, "laptop", true).await;
    let ServerMessage::Engines { engines, .. } = client.call(Command::Engines).await.unwrap()
    else {
        panic!("expected the engines");
    };
    let asks = |name: &str| {
        engines
            .iter()
            .find(|e| e.name == name)
            .unwrap()
            .capabilities
            .asks_before_acting
    };
    for name in ["opencode", "codex", "claude", "omp", "openai"] {
        assert!(asks(name), "{name}");
    }
    assert!(!asks("gemini"));

    let warning = "Gemini CLI does not ask before it acts: what this bot runs, changes, sends or \
                   deletes will not wait for your approval.";
    let created = client
        .call(create_bot("mail", "gemini", None))
        .await
        .unwrap();
    assert!(
        matches!(&created, ServerMessage::Text { text, .. } if text == warning),
        "{created:?}"
    );
    let edit = |engine: &str| Command::EditBot {
        bot: "mail".into(),
        title: "Mail bot".into(),
        engine: engine.into(),
        model: None,
        cwd: None,
        instructions: "Sort my inbox.".into(),
    };
    let asking = client.call(edit("codex")).await.unwrap();
    assert!(matches!(asking, ServerMessage::Done { .. }), "{asking:?}");
    let unasked = client.call(edit("hermes")).await.unwrap();
    assert!(
        matches!(&unasked, ServerMessage::Text { text, .. } if text.starts_with("Hermes does not ask")),
        "{unasked:?}"
    );
}

#[tokio::test]
async fn bot_can_be_stopped_and_its_conversation_started_over() {
    let home = Home::new("chatstop");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    create_fake_bot(&client, &home.0).await;

    client.call(say("be slow")).await.unwrap();
    // The bot is seen writing before it is done, and is busy meanwhile.
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::Chat(bot, m) if bot == "pal" && m.text == "starting" && !m.done),
    )
    .await;
    let unfinished = history(&client).await;
    assert_eq!(
        unfinished.last().map(|m| (m.text.as_str(), m.done)),
        Some(("starting", false))
    );

    let stop = Command::Stop { bot: "pal".into() };
    assert!(matches!(
        client.call(stop).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    // The chat says how the turn ended, and the same turn can be had again.
    assert_eq!(
        bot_says(&mut seen).await,
        [
            "starting",
            "Problem: The bot was stopped before it finished."
        ]
    );
    assert!(agent_log(&home.0).contains(&vec!["cancelled".to_owned()]));
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::Bots(bots) if !bots[0].busy),
    )
    .await;
    let (_, stopped) = last_problem(&client).await;
    assert_eq!(
        (stopped.kind, stopped.retry, stopped.fix),
        (ProblemKind::Stopped, true, None)
    );

    // Starting over empties the conversation and the harness's session; the
    // bot is told who it is again.
    let over = Command::NewChat { bot: "pal".into() };
    assert!(matches!(
        client.call(over).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::Cleared(bot) if bot == "pal"),
    )
    .await;
    assert_eq!(history(&client).await, []);
    client.call(say("hello again")).await.unwrap();
    assert_eq!(
        bot_says(&mut seen).await.last().unwrap(),
        "You said: hello again"
    );
    let log = agent_log(&home.0);
    let fresh = &log[log.len() - 2..];
    assert_eq!(fresh[0][0], "new");
    assert_eq!((fresh[1].len(), fresh[1][2].as_str()), (3, "hello again"));
    assert_eq!(history(&client).await.len(), 4);
}

#[tokio::test]
async fn missing_harness_is_told_plainly_and_the_turn_can_be_had_again() {
    let home = Home::new("chatmissing");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    create_fake_bot(&client, &home.0).await;
    let manifest = "title = \"Pal\"\nengine = \"codex\"\ncommand = [\"/nonexistent/harness\"]\n";
    std::fs::write(home.0.join("bots/pal/bot.toml"), manifest).unwrap();

    // The chat names the engine the way people do and says what to do. No
    // path and no error text.
    client.call(say("hi")).await.unwrap();
    let said = bot_says(&mut seen).await;
    let sentence = "Codex is not installed on the computer this bot runs on. \
                    Install it there, or choose another engine for this bot.";
    assert_eq!(
        said,
        ["User: hi".to_owned(), format!("Problem: {sentence}")]
    );
    let (message, problem) = last_problem(&client).await;
    assert_eq!(
        problem,
        Problem {
            kind: ProblemKind::NotInstalled,
            retry: false,
            fix: Some(Fix::Install),
            secret: None,
            voice: false,
        }
    );

    // What the hub saw is kept behind the message, for whoever asks.
    for which in [None, Some(message.seq)] {
        let detail = details(&client, which).await;
        assert!(
            detail.contains("cannot run `/nonexistent/harness`"),
            "{detail}"
        );
        assert!(detail.contains("No such file"), "{detail}");
    }
    let other = Command::ProblemDetail {
        bot: "pal".into(),
        problem: Some(1),
    };
    assert_eq!(
        refusal(&client, other).await,
        "no details were kept for that message"
    );

    // Once the harness is there, the same message is answered without being
    // said again: no second line from the user.
    point_at_fake_agent_as(&home.0, "codex", "");
    let asked = history(&client).await[0].seq;
    assert_eq!(retry(&client, None).await, asked);
    assert_eq!(
        bot_says(&mut seen).await,
        ["Hello there", "Action: look around", "You said: hi"]
    );
    assert_eq!(agent_log(&home.0)[1].last().unwrap(), "hi");
    let roles: Vec<Role> = history(&client).await.iter().map(|m| m.role).collect();
    assert_eq!(
        roles,
        [
            Role::User,
            Role::Problem,
            Role::Bot,
            Role::Action,
            Role::Bot
        ]
    );
}

#[tokio::test]
async fn harness_turns_that_end_badly_say_which_way() {
    let home = Home::new("chatbad");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    create_fake_bot(&client, &home.0).await;

    for (said, kind, retry, starts) in [
        (
            "refuse this",
            ProblemKind::Refused,
            false,
            "fake declined to answer this.",
        ),
        (
            "a tiny reply",
            ProblemKind::CutShort,
            false,
            "The reply was cut short",
        ),
        (
            "fumble it",
            ProblemKind::Tool,
            true,
            "Something the bot tried to do failed",
        ),
        (
            "explode",
            ProblemKind::Unknown,
            true,
            "Something went wrong and the bot could not answer.",
        ),
    ] {
        client.call(say(said)).await.unwrap();
        bot_says(&mut seen).await;
        let (message, problem) = last_problem(&client).await;
        assert_eq!(
            (problem.kind, problem.retry, problem.fix),
            (kind, retry, None),
            "{said}"
        );
        assert!(message.text.starts_with(starts), "{}", message.text);
    }
    // What an engine reports may carry a token; the details do not.
    let detail = details(&client, None).await;
    assert_eq!(detail, "internal error: token=[hidden]");

    // An engine that says its error as a message too: the problem takes
    // that message's place rather than following it.
    client.call(say("over the limit")).await.unwrap();
    let mut seqs = Vec::new();
    loop {
        match timeout(WAIT, seen.recv()).await.unwrap().unwrap() {
            Seen::Chat(_, message) => {
                assert!(message.role != Role::Bot || !message.done, "{message:?}");
                seqs.push((message.seq, message.role));
            }
            Seen::Answered(_) => break,
            _ => {}
        }
    }
    let (message, problem) = last_problem(&client).await;
    assert_eq!(
        (problem.kind, problem.fix),
        (ProblemKind::Quota, Some(Fix::ChangeEngine))
    );
    assert!(
        message
            .text
            .starts_with("Your fake account has run out of credit or reached its usage limit.")
    );
    // One message after the user's, whether or not its words were seen.
    let (asked, _) = seqs[0];
    assert!(seqs.iter().all(|(seq, _)| *seq <= asked + 1), "{seqs:?}");
    assert_eq!(message.seq, asked + 1);
    let earlier = history(&client).await;
    assert!(
        earlier.iter().all(|m| !m.text.contains("You've hit")),
        "{earlier:?}"
    );

    // A harness that wants the user to sign in says so with ACP's own code.
    point_at_fake_agent(&home.0, "locked");
    client.call(say("hi")).await.unwrap();
    bot_says(&mut seen).await;
    let (message, problem) = last_problem(&client).await;
    assert_eq!(
        (problem.kind, problem.retry, problem.fix),
        (ProblemKind::SignIn, false, Some(Fix::SignIn))
    );
    assert!(
        message.text.starts_with("fake needs you to sign in."),
        "{}",
        message.text
    );
    assert!(
        details(&client, None)
            .await
            .contains("Authentication required")
    );
}

#[tokio::test]
async fn failed_routine_says_why_and_can_be_run_again() {
    let home = Home::new("routinefail");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    create_fake_bot(&client, &home.0).await;
    let manifest = "title = \"Pal\"\nengine = \"opencode\"\ncommand = [\"/nonexistent/harness\"]\n";
    std::fs::write(home.0.join("bots/pal/bot.toml"), manifest).unwrap();
    let set = Command::SetRoutine {
        bot: "pal".into(),
        routine: every_minute("brief"),
    };
    client.call(set).await.unwrap();
    std::fs::write(
        home.0.join("bots/pal/routines.state.json"),
        r#"{"brief":"2020-01-01T00:00:00"}"#,
    )
    .unwrap();

    let said = bot_says(&mut seen).await;
    assert_eq!(said[0], "Routine: Summarize my inbox.");
    assert!(
        said[1].starts_with("Problem: OpenCode is not installed"),
        "{}",
        said[1]
    );
    let (_, problem) = last_problem(&client).await;
    assert_eq!(problem.kind, ProblemKind::NotInstalled);

    // Trying again gives the engine what the routine gave it.
    point_at_fake_agent_as(&home.0, "opencode", "");
    retry(&client, None).await;
    assert_eq!(
        bot_says(&mut seen).await.last().unwrap(),
        "You said: Routine `brief`: Summarize my inbox."
    );
}

/// A model provider with OpenAI's streaming chat completions. It logs each
/// request and answers by keyword, calling a tool where the words ask for it.
/// The model `thinker` reasons apart from its answers the way DeepSeek does,
/// and like it refuses a conversation that comes back without the reasoning.
/// Other words make it fail the ways providers do; "flaky" and "wobbly" fail
/// only the first time they are said.
const FAKE_PROVIDER: &str = r#"
import json, sys, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

def call(name, arguments):
    half = len(arguments) // 2
    start = {"index": 0, "id": "call_" + name, "type": "function",
             "function": {"name": name, "arguments": arguments[:half]}}
    rest = {"index": 0, "function": {"arguments": arguments[half:]}}
    return [{"tool_calls": [start]}, {"tool_calls": [rest]}]

seen = {}

class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def refuse(self, status, error):
        self.send_response(status)
        self.end_headers()
        self.wfile.write(json.dumps({"error": error}).encode())

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        with open(sys.argv[1], "a") as log:
            entry = {"path": self.path, "auth": self.headers.get("Authorization"), "body": body}
            log.write(json.dumps(entry) + "\n")
        last = body["messages"][-1]
        # What it is told before the message is not the message.
        said = (last.get("content") or "").split("\n)\n\n")[-1]
        finish = "stop"
        thinks = body["model"] == "thinker"
        forgot = [m for m in body["messages"]
                  if m["role"] == "assistant" and not m.get("reasoning_content")]
        if thinks and forgot:
            self.send_response(400)
            self.end_headers()
            error = {"message": "Missing `reasoning_content` field in the assistant message"}
            self.wfile.write(json.dumps({"error": error}).encode())
            return
        if last["role"] == "tool":
            deltas = [{"content": "Result: "}, {"content": said}]
        elif "broken" in said:
            # Some providers quote what they were sent.
            auth = self.headers.get("Authorization")
            return self.refuse(401, {"message": "bad key: " + auth})
        elif "empty" in said:
            return self.refuse(429, {"code": "insufficient_quota",
                                     "message": "You exceeded your current quota."})
        elif "busy" in said:
            return self.refuse(429, {"code": "rate_limit_exceeded",
                                     "message": "Rate limit reached. See your billing page."})
        elif "timeout" in said:
            return self.refuse(408, {"message": "Request timed out"})
        elif "slow" in said:
            # Starts, then takes its time until the hub hangs up.
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.end_headers()
            event = {"choices": [{"index": 0, "delta": {"content": "starting"}}]}
            self.wfile.write(("data: " + json.dumps(event) + "\n\n").encode())
            self.wfile.flush()
            for _ in range(300):
                time.sleep(0.1)
                try:
                    self.wfile.write(b": still thinking\n\n")
                    self.wfile.flush()
                except OSError:
                    return
            return
        elif "fumble" in said:
            deltas = call("routine_remove", '{"name": "no-such-routine"}')
        elif "nomodel" in said:
            return self.refuse(404, {"message": "The model `test-model` does not exist"})
        elif "flaky" in said or "wobbly" in said:
            seen[said] = seen.get(said, 0) + 1
            if seen[said] == 1:
                return self.refuse(500, {"message": "internal error"})
            deltas = [{"content": "Better now"}]
        elif "essay" in said:
            deltas = [{"content": "It was a dark and"}]
            finish = "length"
        elif "taboo" in said:
            deltas = [{"content": "I"}]
            finish = "content_filter"
        elif "bulky" in said:
            deltas = call("mail__read_note", '{"id": 7, "pad": 40000}')
        elif "note" in said:
            deltas = call("mail__read_note", '{"id": 7}')
        elif "send" in said:
            deltas = call("mail__send_mail", '{"to": "boss@example.com"}')
        elif "remember" in said:
            deltas = call("remember", '{"fact": "likes hojicha"}')
        else:
            deltas = [{"content": "Hi "}, {"content": "there"}]
        if thinks:
            deltas = [{"content": None, "reasoning_content": "SECRET THOUGHT: "},
                      {"content": "", "reasoning_content": "what do they want?"}] + deltas
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        for delta in deltas:
            event = {"choices": [{"index": 0, "delta": delta}]}
            self.wfile.write(("data: " + json.dumps(event) + "\n\n").encode())
            self.wfile.flush()
        last = {"choices": [{"index": 0, "delta": {}, "finish_reason": finish}]}
        self.wfile.write(("data: " + json.dumps(last) + "\n\n").encode())
        self.wfile.write(b"data: [DONE]\n\n")

server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
server.daemon_threads = True
print(server.server_address[1], flush=True)
server.serve_forever()
"#;

/// Starts the fake provider, which logs what it receives to `provider.log`,
/// and answers its port. It stops when the returned child drops.
async fn fake_provider(home: &Path) -> (tokio::process::Child, String) {
    std::fs::write(home.join("fake_provider.py"), FAKE_PROVIDER).unwrap();
    let mut provider = tokio::process::Command::new("python3")
        .arg(home.join("fake_provider.py"))
        .arg(home.join("provider.log"))
        .stdout(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut port = String::new();
    let mut stdout = BufReader::new(provider.stdout.take().unwrap());
    timeout(WAIT, stdout.read_line(&mut port))
        .await
        .unwrap()
        .unwrap();
    (provider, port.trim().to_owned())
}

/// Starts the fake provider and creates the bot `pal` answered by it, with
/// its key in the vault. The provider stops when the returned child drops.
async fn create_model_bot(client: &Client, home: &Path) -> tokio::process::Child {
    let (provider, port) = fake_provider(home).await;
    let created = client
        .call(create_bot("pal", "opencode", None))
        .await
        .unwrap();
    assert!(matches!(created, ServerMessage::Done { .. }), "{created:?}");
    let manifest = format!(
        "title = \"Pal\"\nengine = \"mine\"\nmodel = \"test-model\"\nkey = \"llm\"\nbase_url = \"http://127.0.0.1:{port}/v1\"\n"
    );
    std::fs::write(home.join("bots/pal/bot.toml"), manifest).unwrap();
    let vault = Vault {
        home: home.to_owned(),
        backend: Backend::File,
    };
    vault.set("llm", "sk-test").unwrap();
    provider
}

/// The requests the fake provider received.
fn provider_log(home: &Path) -> Vec<Value> {
    std::fs::read_to_string(home.join("provider.log"))
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[tokio::test]
async fn meta_bot_calls_the_model_api_with_its_own_key() {
    let home = Home::new("meta");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    let meta = || async {
        match client.call(Command::Engines).await.unwrap() {
            ServerMessage::Engines { engines, .. } => {
                engines.into_iter().find(|e| e.name == "meta").unwrap()
            }
            other => panic!("expected the engines, got {other:?}"),
        }
    };
    let listed = meta().await;
    assert_eq!(
        (listed.kind, listed.ready),
        (mphant_protocol::EngineKind::Provider, false)
    );
    let secret = Command::SetSecret {
        name: "meta".into(),
        secret: "mk-test".into(),
    };
    assert!(matches!(
        client.call(secret).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    assert!(meta().await.ready);

    // Meta's address replaced by the fake's, keeping the name's key.
    let (_provider, port) = fake_provider(&home.0).await;
    let created = client
        .call(create_bot("pal", "opencode", None))
        .await
        .unwrap();
    assert!(matches!(created, ServerMessage::Done { .. }), "{created:?}");
    let manifest = format!(
        "title = \"Pal\"\nengine = \"meta\"\nmodel = \"muse-spark-1.3\"\nkey = \"meta\"\nbase_url = \"http://127.0.0.1:{port}/v1\"\n"
    );
    std::fs::write(home.0.join("bots/pal/bot.toml"), manifest).unwrap();

    client.call(say("hello")).await.unwrap();
    assert_eq!(bot_says(&mut seen).await, ["User: hello", "Hi there"]);
    let request = &provider_log(&home.0)[0];
    assert_eq!(request["path"], "/v1/chat/completions");
    assert_eq!(request["auth"], "Bearer mk-test");
    let body = &request["body"];
    assert_eq!(body["model"], "muse-spark-1.3");
    assert_eq!(body["stream"], true);
    let messages = body["messages"].as_array().unwrap();
    assert_eq!(messages[0]["role"], "system");
    let last = messages.last().unwrap();
    assert_eq!(last["role"], "user");
    assert!(
        last["content"].as_str().unwrap().ends_with("hello"),
        "{last}"
    );
    assert!(
        body["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tool| tool["function"]["name"] == "remember"),
        "{body}"
    );
}

#[tokio::test]
async fn model_bot_answers_with_the_tools_the_hub_gives_it() {
    let home = Home::new("model");
    install_app(&home.0);
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    let _provider = create_model_bot(&client, &home.0).await;

    client.call(say("hello")).await.unwrap();
    assert_eq!(bot_says(&mut seen).await, ["User: hello", "Hi there"]);
    let request = &provider_log(&home.0)[0];
    assert_eq!(request["path"], "/v1/chat/completions");
    assert_eq!(request["auth"], "Bearer sk-test");
    assert_eq!(request["body"]["model"], "test-model");
    let system = request["body"]["messages"][0]["content"].as_str().unwrap();
    assert!(
        system.contains("# Pal") && system.contains("Sort my inbox."),
        "{system}"
    );
    // It is offered its own tools and the app's, and nothing like a shell.
    let offered: Vec<&str> = request["body"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["function"]["name"].as_str().unwrap())
        .collect();
    let expected = [
        "remember",
        "notify",
        "routine_set",
        "routine_remove",
        "routine_list",
        "session_list",
        "session_read",
        "session_prompt",
        "mail__read_note",
        "mail__send_mail",
        "mail__pay_invoice",
        "mail__wipe",
        "mail__list_folders",
        "mail__create_folder",
    ];
    assert_eq!(offered, expected);

    // A harmless app tool runs at once and its result goes back to the model.
    client.call(say("read the note")).await.unwrap();
    assert_eq!(
        bot_says(&mut seen).await,
        [
            "User: read the note",
            "Action: mail: read_note",
            "Result: read_note ok token=[hidden]"
        ]
    );
    assert_eq!(app_calls(&home.0), "read_note {\"id\": 7}\n");
    // The model saw the earlier exchange again.
    let log = provider_log(&home.0);
    let replayed: Vec<&str> = log[1]["body"]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .skip(1)
        .map(|m| m["content"].as_str().unwrap())
        .collect();
    assert_eq!(replayed, ["hello", "Hi there", "read the note"]);

    // What it remembers is in its instructions from then on.
    client.call(say("remember my tea")).await.unwrap();
    assert_eq!(
        bot_says(&mut seen).await[1..],
        ["Action: Remember a fact", "Result: Remembered."]
    );
    let memory = std::fs::read_to_string(home.0.join("bots/pal/MEMORY.md")).unwrap();
    assert_eq!(memory, "- likes hojicha\n");
    client.call(say("hello")).await.unwrap();
    bot_says(&mut seen).await;
    let log = provider_log(&home.0);
    let system = log.last().unwrap()["body"]["messages"][0]["content"]
        .as_str()
        .unwrap();
    assert!(system.contains("- likes hojicha"), "{system}");
}

#[tokio::test]
async fn reasoning_sent_apart_stays_out_of_the_chat_and_goes_back_to_the_model() {
    let home = Home::new("modelthinks");
    install_app(&home.0);
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    let _provider = create_model_bot(&client, &home.0).await;
    let manifest = home.0.join("bots/pal/bot.toml");
    let thinking = std::fs::read_to_string(&manifest)
        .unwrap()
        .replace("test-model", "thinker");
    std::fs::write(&manifest, thinking).unwrap();

    // The model reasons before the tool call and again before its answer.
    // Neither is shown, and the provider, which refuses a tool result whose
    // call comes back without its reasoning, takes the second request.
    client.call(say("read the note")).await.unwrap();
    assert_eq!(
        bot_says(&mut seen).await,
        [
            "User: read the note",
            "Action: mail: read_note",
            "Result: read_note ok token=[hidden]"
        ]
    );
    client.call(say("hello")).await.unwrap();
    assert_eq!(bot_says(&mut seen).await, ["User: hello", "Hi there"]);
    assert!(
        history(&client)
            .await
            .iter()
            .all(|m| !m.text.contains("THOUGHT"))
    );

    // Every message of the model went back with the reasoning that led to it.
    let log = provider_log(&home.0);
    let returned: Vec<(&str, &str)> = log[2]["body"]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["role"] == "assistant")
        .map(|m| {
            (
                m["content"].as_str().unwrap_or("(a tool call)"),
                m["reasoning_content"].as_str().unwrap(),
            )
        })
        .collect();
    let thought = "SECRET THOUGHT: what do they want?";
    assert_eq!(
        returned,
        [
            ("(a tool call)", thought),
            ("Result: read_note ok token=[hidden]", thought)
        ]
    );
}

#[tokio::test]
async fn model_bot_cannot_send_without_the_user() {
    let home = Home::new("modelask");
    install_app(&home.0);
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    let _provider = create_model_bot(&client, &home.0).await;

    client.call(say("send it")).await.unwrap();
    let approval = waiting_approval(&mut seen).await;
    assert_eq!(
        (approval.bot.as_deref(), approval.title.as_str()),
        (Some("pal"), "mail: send_mail")
    );
    assert!(
        approval.detail.contains("boss@example.com"),
        "{}",
        approval.detail
    );
    let deny = Command::Decide {
        approval: approval.id,
        allow: false,
    };
    client.call(deny).await.unwrap();
    // The model is told, and nothing was sent. The line is the user's
    // decision, as with a harness bot, not a failed action or a problem.
    assert_eq!(
        bot_says(&mut seen).await,
        [
            "Action: You denied mail: send_mail",
            "Result: error: the user denied this call"
        ]
    );
    assert_eq!(app_calls(&home.0), "");
    let kept = history(&client).await;
    assert!(
        kept.iter().all(|m| !m.failed && m.role != Role::Problem),
        "{kept:?}"
    );
}

#[tokio::test]
async fn provider_failure_is_told_plainly_and_forgotten() {
    let home = Home::new("modelfail");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    let _provider = create_model_bot(&client, &home.0).await;

    client.call(say("broken")).await.unwrap();
    let said = bot_says(&mut seen).await;
    let sentence = "mine did not accept the key. Check it or add a new one, then try again.";
    assert_eq!(
        said,
        ["User: broken".to_owned(), format!("Problem: {sentence}")]
    );
    let (_, problem) = last_problem(&client).await;
    let add_key = Problem {
        kind: ProblemKind::KeyRefused,
        retry: false,
        fix: Some(Fix::AddKey),
        secret: Some("llm".into()),
        voice: false,
    };
    assert_eq!(problem, add_key);
    // The details have the provider's answer, but not the key it quoted.
    let detail = details(&client, None).await;
    assert_eq!(
        detail,
        "the API key was refused: the provider answered 401 Unauthorized: \
         {\"error\": {\"message\": \"bad key: Bearer [hidden]\"}}"
    );
    let on_disk = std::fs::read_to_string(home.0.join("bots/pal/problems.jsonl")).unwrap();
    assert!(
        !on_disk.contains("sk-test") && !said.concat().contains("sk-test"),
        "{on_disk}"
    );

    // The failed turn is not part of what the model is shown next.
    client.call(say("hello")).await.unwrap();
    assert_eq!(bot_says(&mut seen).await, ["User: hello", "Hi there"]);
    let log = provider_log(&home.0);
    assert_eq!(log[1]["body"]["messages"].as_array().unwrap().len(), 2);

    // Each way a provider fails has its own words and its own way out.
    for (said, kind, retry, fix, starts) in [
        (
            "empty",
            ProblemKind::Quota,
            false,
            Some(Fix::ChangeEngine),
            "Your mine account has run out of credit",
        ),
        (
            "busy",
            ProblemKind::RateLimited,
            true,
            None,
            "mine is getting too many requests right now.",
        ),
        (
            "nomodel",
            ProblemKind::UnknownModel,
            false,
            Some(Fix::ChangeEngine),
            "mine does not know the model",
        ),
        (
            "taboo",
            ProblemKind::Refused,
            false,
            None,
            "mine declined to answer this.",
        ),
    ] {
        client.call(say(said)).await.unwrap();
        bot_says(&mut seen).await;
        let (message, problem) = last_problem(&client).await;
        assert_eq!(
            (problem.kind, problem.retry, problem.fix),
            (kind, retry, fix),
            "{said}"
        );
        assert!(message.text.starts_with(starts), "{}", message.text);
    }
    // A reply that ran into the length limit is still what the model said.
    client.call(say("essay")).await.unwrap();
    let cut = bot_says(&mut seen).await;
    assert_eq!(cut[1], "It was a dark and");
    assert!(
        cut[2].starts_with("Problem: The reply was cut short"),
        "{}",
        cut[2]
    );
    client.call(say("hello")).await.unwrap();
    bot_says(&mut seen).await;
    let log = provider_log(&home.0);
    let shown: Vec<&str> = log.last().unwrap()["body"]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["content"].as_str())
        .collect();
    assert!(
        shown.contains(&"It was a dark and") && !shown.contains(&"taboo"),
        "{shown:?}"
    );

    // A provider nobody answers at is a matter of the network.
    let manifest = home.0.join("bots/pal/bot.toml");
    let reachable = std::fs::read_to_string(&manifest).unwrap();
    let port = reachable
        .split("127.0.0.1:")
        .nth(1)
        .unwrap()
        .split('/')
        .next()
        .unwrap();
    std::fs::write(&manifest, reachable.replace(port, "1")).unwrap();
    client.call(say("hello")).await.unwrap();
    bot_says(&mut seen).await;
    let (message, problem) = last_problem(&client).await;
    assert_eq!((problem.kind, problem.retry), (ProblemKind::Network, true));
    assert!(
        message.text.starts_with("mine could not be reached."),
        "{}",
        message.text
    );
    std::fs::write(&manifest, reachable).unwrap();

    // Without its key the bot says which key to add.
    std::fs::remove_file(home.0.join("vault-secrets.json")).unwrap();
    client.call(say("hello")).await.unwrap();
    let said = bot_says(&mut seen).await;
    assert_eq!(
        said[1],
        "Problem: There is no key for mine yet. Add your mine key, then try again."
    );
    let (_, problem) = last_problem(&client).await;
    assert_eq!(
        problem,
        Problem {
            kind: ProblemKind::KeyMissing,
            ..add_key
        }
    );
}

#[tokio::test]
async fn trying_again_answers_the_failed_message_where_it_belongs() {
    let home = Home::new("retry");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    let _provider = create_model_bot(&client, &home.0).await;

    // The provider fails once. While the problem is the last thing in the
    // conversation, trying again answers the message in place.
    client.call(say("flaky")).await.unwrap();
    bot_says(&mut seen).await;
    let (_, problem) = last_problem(&client).await;
    assert_eq!(
        (problem.kind, problem.retry),
        (ProblemKind::Unavailable, true)
    );
    let asked = history(&client).await[0].seq;
    assert_eq!(retry(&client, None).await, asked);
    assert_eq!(bot_says(&mut seen).await, ["Better now"]);

    // After more was said, the failed message is repeated at the end, so
    // its answer does not stand under another question.
    client.call(say("wobbly")).await.unwrap();
    bot_says(&mut seen).await;
    let (failed, _) = last_problem(&client).await;
    client.call(say("hello")).await.unwrap();
    assert_eq!(bot_says(&mut seen).await, ["User: hello", "Hi there"]);
    let repeated = retry(&client, Some(failed.seq)).await;
    assert_eq!(bot_says(&mut seen).await, ["User: wobbly", "Better now"]);
    let kept = history(&client).await;
    let texts: Vec<&str> = kept.iter().map(|m| m.text.as_str()).collect();
    assert_eq!(
        texts[texts.len() - 4..],
        ["hello", "Hi there", "wobbly", "Better now"]
    );
    assert_eq!(kept[kept.len() - 2].seq, repeated);
    // The model was asked the same thing both times, and nothing else.
    let asked: Vec<&str> = provider_log(&home.0)
        .iter()
        .map(|request| {
            request["body"]["messages"]
                .as_array()
                .unwrap()
                .last()
                .unwrap()["content"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .map(|said| if said == "wobbly" { "wobbly" } else { "other" })
        .collect();
    assert_eq!(asked.iter().filter(|said| **said == "wobbly").count(), 2);

    // Reading the details is reading; trying again is taking part.
    let addr = std::fs::read_to_string(home.0.join("listen")).unwrap();
    let mut tablet = Connection::connect(&addr, &pair(&home.0, "tablet", false))
        .await
        .unwrap();
    let detail = Command::ProblemDetail {
        bot: "pal".into(),
        problem: Some(failed.seq),
    };
    let ServerMessage::Text { text, .. } = tablet.call(detail).await.unwrap() else {
        panic!("a read-only device could not read the details");
    };
    assert!(text.contains("the provider answered 500"), "{text}");
    let again = Command::Retry {
        bot: "pal".into(),
        problem: None,
    };
    let ServerMessage::Failed { message, .. } = tablet.call(again).await.unwrap() else {
        panic!("a read-only device had the bot try again");
    };
    assert_eq!(message, "this device is paired read-only");

    // A new conversation has no problems to look back at.
    let over = Command::NewChat { bot: "pal".into() };
    client.call(over).await.unwrap();
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::Cleared(bot) if bot == "pal"),
    )
    .await;
    let none = Command::Retry {
        bot: "pal".into(),
        problem: None,
    };
    assert_eq!(
        refusal(&client, none).await,
        "this bot has had no problem in this conversation"
    );
}

/// What the model provider was last asked: the model, and its messages.
fn last_request(home: &Path) -> (String, Vec<(String, String)>) {
    let request = provider_log(home).pop().unwrap();
    let messages = request["body"]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| {
            (
                m["role"].as_str().unwrap().to_owned(),
                m["content"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    (
        request["body"]["model"].as_str().unwrap().to_owned(),
        messages,
    )
}

#[tokio::test]
async fn a_bot_stays_the_same_bot_when_its_engine_or_model_changes() {
    let home = Home::new("handover");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    let _provider = create_model_bot(&client, &home.0).await;
    let manifest = home.0.join("bots/pal/bot.toml");
    let on_provider = std::fs::read_to_string(&manifest).unwrap();

    client.call(say("remember my tea")).await.unwrap();
    bot_says(&mut seen).await;
    client.call(say("hello")).await.unwrap();
    assert_eq!(bot_says(&mut seen).await, ["User: hello", "Hi there"]);
    let so_far = "User: remember my tea\nYou did: Remember a fact\nYou: Result: Remembered.\n\
                  User: hello\nYou: Hi there";

    // Model to model. The chat says so in one line, and the new model is
    // handed the conversation: not the old model's context, but what was
    // said, in front of the message it is to answer.
    std::fs::write(&manifest, on_provider.replace("test-model", "other-model")).unwrap();
    assert_eq!(
        now_answered_by(&mut seen).await,
        "Now answered by mine (other-model)."
    );
    client.call(say("and you are?")).await.unwrap();
    assert_eq!(
        bot_says(&mut seen).await,
        ["User: and you are?", "Hi there"]
    );
    let (model, messages) = last_request(&home.0);
    assert_eq!((model.as_str(), messages.len()), ("other-model", 2));
    // Instructions and memory were never the engine's to keep.
    assert!(
        messages[0].1.contains("# Pal") && messages[0].1.contains("- likes hojicha"),
        "{}",
        messages[0].1
    );
    let told = &messages[1].1;
    assert!(
        told.starts_with("(You are the same bot as before"),
        "{told}"
    );
    assert!(
        told.ends_with(&format!("{so_far}\n)\n\nand you are?")),
        "{told}"
    );
    // The second message to the same model is just the message.
    client.call(say("hello")).await.unwrap();
    bot_says(&mut seen).await;
    let (_, messages) = last_request(&home.0);
    assert_eq!((messages.len(), messages[3].1.as_str()), (4, "hello"));
    let so_far = format!("{so_far}\nUser: and you are?\nYou: Hi there\nUser: hello\nYou: Hi there");

    // Provider to harness. A new session, told who the bot is, what it
    // remembers, and the conversation so far.
    std::fs::write(home.0.join("fake_agent.py"), FAKE_AGENT).unwrap();
    point_at_fake_agent(&home.0, "");
    assert_eq!(now_answered_by(&mut seen).await, "Now answered by fake.");
    client.call(say("still you?")).await.unwrap();
    assert_eq!(
        bot_says(&mut seen).await.last().unwrap(),
        "You said: still you?"
    );
    let log = agent_log(&home.0);
    assert_eq!((log.len(), log[0][0].as_str(), log[1].len()), (2, "new", 3));
    assert!(
        log[1][1].contains("# Pal") && log[1][1].contains("- likes hojicha"),
        "{}",
        log[1][1]
    );
    assert!(
        log[1][2].ends_with(&format!("{so_far}\n)\n\nstill you?")),
        "{}",
        log[1][2]
    );
    let so_far = format!(
        "{so_far}\nUser: still you?\nYou: Hello there\nYou did: look around\nYou: You said: still you?"
    );

    // Harness to harness. The other harness could not load the first one's
    // session, so it is not asked to: it gets a new one and the transcript.
    point_at_fake_agent_as(&home.0, "other", "");
    assert_eq!(now_answered_by(&mut seen).await, "Now answered by other.");
    client.call(say("and now?")).await.unwrap();
    assert_eq!(
        bot_says(&mut seen).await.last().unwrap(),
        "You said: and now?"
    );
    let log = agent_log(&home.0);
    assert_eq!((log.len(), log[2][0].as_str(), log[3].len()), (4, "new", 3));
    assert!(
        log[3][2].ends_with(&format!("{so_far}\n)\n\nand now?")),
        "{}",
        log[3][2]
    );

    // Harness to provider, the one from the beginning. What it knew then is
    // out of date and is not what it is shown: it gets the transcript too.
    std::fs::write(&manifest, &on_provider).unwrap();
    assert_eq!(
        now_answered_by(&mut seen).await,
        "Now answered by mine (test-model)."
    );
    client.call(say("back again")).await.unwrap();
    assert_eq!(bot_says(&mut seen).await, ["User: back again", "Hi there"]);
    let (model, messages) = last_request(&home.0);
    assert_eq!((model.as_str(), messages.len()), ("test-model", 2));
    let told = &messages[1].1;
    assert!(
        told.contains("User: still you?\nYou: Hello there"),
        "{told}"
    );
    assert!(told.ends_with("User: and now?\nYou: Hello there\nYou did: look around\nYou: You said: and now?\n)\n\nback again"), "{told}");

    // An edit from an app says so at once, before anything is said.
    let edit = Command::EditBot {
        bot: "pal".into(),
        title: "Pal".into(),
        engine: "ollama".into(),
        model: Some("llama3".into()),
        cwd: None,
        instructions: "Sort my inbox.".into(),
    };
    assert!(matches!(
        client.call(edit).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    assert_eq!(
        now_answered_by(&mut seen).await,
        "Now answered by Ollama (llama3)."
    );

    // It was one conversation all along, with a quiet line at each change.
    let kept = history(&client).await;
    let changes = kept
        .iter()
        .filter(|m| m.mark == Some(Mark::EngineChanged))
        .count();
    assert_eq!(changes, 5);
    assert_eq!(kept[0].text, "remember my tea");
    assert!(kept.windows(2).all(|pair| pair[0].seq < pair[1].seq));
    assert!(
        !home.0.join("bots/pal/chats").exists(),
        "the conversation was never started over"
    );
}

#[tokio::test]
async fn a_harness_that_lost_its_session_is_told_the_conversation_again() {
    let home = Home::new("handoverlost");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    create_fake_bot(&client, &home.0).await;
    point_at_fake_agent(&home.0, "forgetful");

    client.call(say("my cat is Miso")).await.unwrap();
    bot_says(&mut seen).await;
    // The harness dies, and what it starts as next cannot load the session.
    client.call(say("explode")).await.unwrap();
    bot_says(&mut seen).await;
    client.call(say("who is my cat?")).await.unwrap();
    assert_eq!(
        bot_says(&mut seen).await.last().unwrap(),
        "You said: who is my cat?"
    );

    // Same engine, so the chat has no line about a change; but the new
    // session starts from what was said. The turn that failed is not in it.
    let log = agent_log(&home.0);
    let (opened, prompt) = (&log[log.len() - 2], &log[log.len() - 1]);
    assert_eq!((opened[0].as_str(), prompt.len()), ("new", 3));
    let told = "\nThe latest messages, word for word:\n\
                User: my cat is Miso\nYou: Hello there\nYou did: look around\n\
                You: You said: my cat is Miso\n)\n\nwho is my cat?";
    assert!(prompt[2].ends_with(told), "{}", prompt[2]);
    assert!(history(&client).await.iter().all(|m| m.mark.is_none()));
}

#[tokio::test]
async fn bot_engine_can_be_changed_once_its_key_is_stored() {
    let home = Home::new("edit");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    client
        .call(create_bot("mail", "codex", None))
        .await
        .unwrap();

    let engines = || async {
        match client.call(Command::Engines).await.unwrap() {
            ServerMessage::Engines { engines, .. } => engines,
            other => panic!("expected the engines, got {other:?}"),
        }
    };
    let ready = |engines: &[mphant_protocol::EngineChoice], name: &str| {
        engines.iter().find(|e| e.name == name).map(|e| e.ready)
    };
    let before = engines().await;
    assert_eq!(ready(&before, "openai"), Some(false));
    // A local provider needs no key.
    assert_eq!(ready(&before, "ollama"), Some(true));
    // The Chinese model families are listed like the others: providers by
    // both of their platforms, and Kimi's command line as a harness.
    for provider in ["deepseek", "zhipu", "zhipu-cn", "moonshot", "moonshot-cn"] {
        let listed = before.iter().find(|e| e.name == provider).unwrap();
        assert_eq!(
            (listed.kind, listed.ready),
            (mphant_protocol::EngineKind::Provider, false)
        );
    }
    let kimi = before.iter().find(|e| e.name == "kimi").unwrap();
    assert_eq!(kimi.kind, mphant_protocol::EngineKind::Harness);
    // What each can do is said, not left to the apps to guess by name.
    assert!(kimi.capabilities.shell && kimi.capabilities.resumes);
    let openai = before.iter().find(|e| e.name == "openai").unwrap();
    assert!(
        !openai.capabilities.shell && !openai.capabilities.files && !openai.capabilities.resumes
    );

    let secret = Command::SetSecret {
        name: "openai".into(),
        secret: "sk-live".into(),
    };
    assert!(matches!(
        client.call(secret).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    assert_eq!(ready(&engines().await, "openai"), Some(true));

    let edit = |engine: &str, model: Option<&str>| Command::EditBot {
        bot: "mail".into(),
        title: "Post".into(),
        engine: engine.into(),
        model: model.map(str::to_owned),
        cwd: None,
        instructions: "Answer letters.".into(),
    };
    assert_eq!(
        refusal(&client, edit("openai", None)).await,
        "the engine `openai` needs a model"
    );
    let edited = client.call(edit("openai", Some("gpt-5"))).await.unwrap();
    assert!(matches!(edited, ServerMessage::Done { .. }), "{edited:?}");
    wait_for(&mut seen, |s| {
        matches!(s, Seen::Bots(bots) if bots.first().is_some_and(|bot| {
            bot.title == "Post" && bot.engine == "openai" && bot.model.as_deref() == Some("gpt-5")
        }))
    })
    .await;
    let read = Command::Instructions { bot: "mail".into() };
    let ServerMessage::Text { text, .. } = client.call(read).await.unwrap() else {
        panic!("the instructions were not returned");
    };
    assert_eq!(text, "Answer letters.\n");

    // A bot cannot replace a key, and nothing reads one back.
    let addr = std::fs::read_to_string(home.0.join("listen")).unwrap();
    let mut bot = Connection::connect(&addr, &pair(&home.0, "bot:mail", true))
        .await
        .unwrap();
    let steal = Command::SetSecret {
        name: "openai".into(),
        secret: "sk-other".into(),
    };
    let ServerMessage::Failed { message, .. } = bot.call(steal).await.unwrap() else {
        panic!("a bot changed a secret");
    };
    assert_eq!(message, "bots cannot change secrets");
    let vault = Vault {
        home: home.0.clone(),
        backend: Backend::File,
    };
    assert_eq!(vault.get("openai").unwrap(), "sk-live");
}

/// A speech-to-speech provider speaking the Realtime protocol. It records
/// what it is sent and plays a scripted call: audio that reads "hello" is
/// answered with speech and a call to `remember`, "work" with a call to
/// `work`, "oops" with an error, and "bye" by hanging up.
async fn start_voice_provider(log: Arc<std::sync::Mutex<Vec<Value>>>) -> u16 {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD as BASE64;
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let log = log.clone();
            tokio::spawn(async move {
                let note = |entry: Value| log.lock().unwrap().push(entry);
                let dialled = |request: &Request, response: Response| {
                    let key = request
                        .headers()
                        .get("authorization")
                        .and_then(|v| v.to_str().ok());
                    note(json!({"dialled": request.uri().to_string(), "auth": key}));
                    Ok(response)
                };
                let mut socket = tokio_tungstenite::accept_hdr_async(stream, dialled)
                    .await
                    .unwrap();
                let event = |body: Value| Message::text(body.to_string());
                let speech = |bytes: &str| BASE64.encode(bytes);
                while let Some(Ok(Message::Text(text))) = socket.next().await {
                    let message: Value = serde_json::from_str(&text).unwrap();
                    let said = match message["type"].as_str().unwrap() {
                        "input_audio_buffer.append" => {
                            let audio = BASE64.decode(message["audio"].as_str().unwrap()).unwrap();
                            String::from_utf8(audio).unwrap()
                        }
                        kind => {
                            note(message.clone());
                            kind.to_owned()
                        }
                    };
                    let answers = match said.as_str() {
                        "hello" => vec![
                            json!({"type": "input_audio_buffer.speech_started"}),
                            json!({"type": "conversation.item.input_audio_transcription.completed",
                                   "transcript": "what do I like"}),
                            json!({"type": "response.output_audio_transcript.delta", "delta": "You like "}),
                            json!({"type": "response.output_audio.delta", "delta": speech("VOICE1")}),
                            json!({"type": "response.function_call_arguments.done", "call_id": "c1",
                                   "name": "remember", "arguments": "{\"fact\": \"likes hojicha\"}"}),
                        ],
                        "response.create" => vec![
                            json!({"type": "response.output_audio_transcript.delta", "delta": "tea."}),
                            json!({"type": "response.output_audio.delta", "delta": speech("VOICE2")}),
                            json!({"type": "response.output_audio_transcript.done", "transcript": "You like tea."}),
                        ],
                        "work" => vec![
                            json!({"type": "response.function_call_arguments.done", "call_id": "c2",
                                   "name": "work", "arguments": "{\"task\": \"say hi\"}"}),
                        ],
                        "oops" => vec![
                            json!({"type": "error", "error": {"code": "rate_limit_exceeded",
                                   "message": "slow down, sk-voice"}}),
                        ],
                        "bye" => {
                            let _ = socket.close(None).await;
                            break;
                        }
                        _ => vec![],
                    };
                    for answer in answers {
                        socket.send(event(answer)).await.unwrap();
                    }
                }
            });
        }
    });
    port
}

/// The next `count` finished chat messages, as `bot_says` writes them.
async fn chat_lines(seen: &mut mpsc::UnboundedReceiver<Seen>, count: usize) -> Vec<String> {
    let mut lines = Vec::new();
    while lines.len() < count {
        if let Seen::Chat(_, message) = timeout(WAIT, seen.recv()).await.unwrap().unwrap()
            && message.done
        {
            lines.push(match message.role {
                Role::Bot => message.text,
                role => format!("{role:?}: {}", message.text),
            });
        }
    }
    lines
}

#[tokio::test]
async fn voice_call_connects_the_device_to_a_speech_model_that_acts_as_the_bot() {
    use mphant_protocol::VoiceSettings;

    let home = Home::new("call");
    let (client, mut seen) = observed(&home.0, "phone", true).await;
    create_fake_bot(&client, &home.0).await;
    let start = || Command::StartCall { bot: "pal".into() };
    let voice = |engine: &str| VoiceSettings {
        engine: engine.into(),
        model: "voice-model".into(),
        voice: "marin".into(),
    };

    // No model, no call; and only providers with such a model can be chosen.
    let unset = refusal(&client, start()).await;
    assert!(
        unset.starts_with("no voice model is chosen for this machine"),
        "{unset}"
    );
    let wrong = refusal(
        &client,
        Command::SetVoice {
            voice: Some(voice("groq")),
        },
    )
    .await;
    assert!(
        wrong.starts_with("`groq` has no voice model known here"),
        "{wrong}"
    );
    let chosen = client
        .call(Command::SetVoice {
            voice: Some(voice("openai")),
        })
        .await
        .unwrap();
    assert!(matches!(chosen, ServerMessage::Done { .. }), "{chosen:?}");
    let ServerMessage::Voice { voice: saved, .. } = client.call(Command::Voice).await.unwrap()
    else {
        panic!("the voice settings were not returned");
    };
    assert_eq!(saved, Some(voice("openai")));
    // Without the provider's key nothing is dialled. The caller is told in
    // plain words, and the chat has the same with the key to add.
    let keyless = refusal(&client, start()).await;
    assert_eq!(
        keyless,
        "There is no key for OpenAI yet. Add your OpenAI key, then try again."
    );
    let (message, problem) = last_problem(&client).await;
    assert_eq!(message.text, keyless);
    let add_key = Problem {
        kind: ProblemKind::KeyMissing,
        retry: false,
        fix: Some(Fix::AddKey),
        secret: Some("openai".into()),
        voice: true,
    };
    assert_eq!(problem, add_key);
    // A call ended no message, so there is nothing to send again.
    let again = Command::Retry {
        bot: "pal".into(),
        problem: None,
    };
    let nothing = refusal(&client, again).await;
    assert!(
        nothing.starts_with("that problem did not end a message"),
        "{nothing}"
    );

    // A provider of the user's own, as `voice.toml` allows.
    let log = Arc::new(std::sync::Mutex::new(Vec::new()));
    let port = start_voice_provider(log.clone()).await;
    let config = format!(
        "engine = \"mine\"\nmodel = \"voice-model\"\nvoice = \"marin\"\ntranscribe = \"stt-test\"\n\
         base_url = \"http://127.0.0.1:{port}/v1\"\nkey = \"voice-key\"\n"
    );
    std::fs::write(home.0.join("voice.toml"), config).unwrap();
    let vault = Vault {
        home: home.0.clone(),
        backend: Backend::File,
    };
    vault.set("voice-key", "sk-voice").unwrap();

    // The bot's engine has its own memory of the chat before the call.
    client.call(say("hi")).await.unwrap();
    bot_says(&mut seen).await;
    assert!(matches!(
        client.call(start()).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    client.send_audio(b"hello".to_vec());

    // The user cut in, was written down, and the model answered in its own
    // voice, using one of the bot's tools on the way.
    wait_for(&mut seen, |s| matches!(s, Seen::CallInterrupted)).await;
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::CallAudio(audio) if audio == b"VOICE1"),
    )
    .await;
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::CallAudio(audio) if audio == b"VOICE2"),
    )
    .await;
    let memory = std::fs::read_to_string(home.0.join("bots/pal/MEMORY.md")).unwrap();
    assert_eq!(memory, "- likes hojicha\n");
    let kept: Vec<String> = history(&client)
        .await
        .into_iter()
        .map(|m| match m.role {
            Role::Bot => m.text,
            role => format!("{role:?}: {}", m.text),
        })
        .collect();
    assert_eq!(
        kept[kept.len() - 4..],
        [
            "User: what do I like",
            "You like ",
            "Action: Remember a fact",
            "tea."
        ]
    );

    // The session was set up as the bot, with its tools and one that reaches
    // its engine, and the key went only to the provider.
    {
        let log = log.lock().unwrap();
        assert_eq!(
            log[0],
            json!({"dialled": "/v1/realtime?model=voice-model", "auth": "Bearer sk-voice"})
        );
        let session = &log[1]["session"];
        assert_eq!(
            (&log[1]["type"], &session["type"]),
            (&json!("session.update"), &json!("realtime"))
        );
        let told = session["instructions"].as_str().unwrap();
        assert!(
            told.contains("# Pal") && told.contains("This is a voice call"),
            "{told}"
        );
        assert_eq!(session["audio"]["output"]["voice"], "marin");
        assert_eq!(
            session["audio"]["input"]["format"],
            json!({"type": "audio/pcm", "rate": 24000})
        );
        let offered: Vec<&str> = session["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| {
                assert_eq!(tool["type"], "function");
                tool["name"].as_str().unwrap()
            })
            .collect();
        assert!(
            offered.contains(&"remember") && offered.last() == Some(&"work"),
            "{offered:?}"
        );
        assert_eq!(
            log[2]["session"]["audio"]["input"]["transcription"]["model"],
            "stt-test"
        );
        let result =
            json!({"type": "function_call_output", "call_id": "c1", "output": "Remembered."});
        assert_eq!(log[3]["item"], result);
        assert_eq!(log[4]["type"], "response.create");
    }

    // Real work goes to the bot's engine, which is told what was said on the
    // call it did not hear, and its answer goes back to the model.
    client.send_audio(b"work".to_vec());
    let worked = chat_lines(&mut seen, 4).await;
    assert_eq!(
        worked,
        [
            "Action: From the call: say hi",
            "Hello there",
            "Action: look around",
            "You said: say hi"
        ]
        .map(|line| line.replace("You said: say hi", &worked[3]))
    );
    let prompt = agent_log(&home.0).pop().unwrap().pop().unwrap();
    assert!(
        prompt.contains("User: what do I like\nYou: You like tea."),
        "{prompt}"
    );
    assert!(prompt.ends_with("\n\nsay hi"), "{prompt}");
    let deadline = tokio::time::Instant::now() + WAIT;
    let handed_back = loop {
        let found = log
            .lock()
            .unwrap()
            .iter()
            .find(|e| e["item"]["call_id"] == "c2")
            .cloned();
        match found {
            Some(entry) => break entry,
            None => assert!(
                tokio::time::Instant::now() < deadline,
                "the result never went back"
            ),
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    let output = handed_back["item"]["output"].as_str().unwrap();
    assert!(output.starts_with("Hello thereYou said: "), "{output}");

    // What the provider reports during a call is told the same plain way,
    // without the key it may quote.
    client.send_audio(b"oops".to_vec());
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::Chat(_, m) if m.role == Role::Problem),
    )
    .await;
    let (message, problem) = last_problem(&client).await;
    assert_eq!(
        message.text,
        "mine is getting too many requests right now. Wait a moment and try again."
    );
    assert_eq!(
        (problem.kind, problem.retry),
        (ProblemKind::RateLimited, false)
    );
    let detail = details(&client, None).await;
    assert!(
        detail.contains("slow down, [hidden]") && !detail.contains("sk-voice"),
        "{detail}"
    );

    // When the provider hangs up, the device is told why.
    client.send_audio(b"bye".to_vec());
    wait_for(&mut seen, |s| {
        matches!(s, Seen::CallEnded(Some(reason)) if reason == "the voice provider ended the call")
    })
    .await;

    // Calls are for people: not for bots, not for devices that only watch.
    let addr = std::fs::read_to_string(home.0.join("listen")).unwrap();
    for (device, control, refused) in [
        ("bot:caller", true, "bots cannot place calls"),
        ("tablet", false, "this device is paired read-only"),
    ] {
        let mut other = Connection::connect(&addr, &pair(&home.0, device, control))
            .await
            .unwrap();
        let ServerMessage::Failed { message, .. } = other.call(start()).await.unwrap() else {
            panic!("{device} placed a call");
        };
        assert_eq!(message, refused);
    }
    let mut bot = Connection::connect(&addr, &pair(&home.0, "bot:x", true))
        .await
        .unwrap();
    let ServerMessage::Failed { message, .. } =
        bot.call(Command::SetVoice { voice: None }).await.unwrap()
    else {
        panic!("a bot changed the voice settings");
    };
    assert_eq!(message, "bots cannot change the voice settings");
}

#[tokio::test]
async fn hanging_up_ends_the_call_at_the_provider() {
    let home = Home::new("hangup");
    let (client, mut seen) = observed(&home.0, "phone", true).await;
    create_fake_bot(&client, &home.0).await;
    let log = Arc::new(std::sync::Mutex::new(Vec::new()));
    let port = start_voice_provider(log.clone()).await;
    // This one takes its settings the way xAI does and needs no key.
    let config = format!(
        "engine = \"mine\"\nmodel = \"grok voice\"\nvoice = \"eve\"\ndialect = \"xai\"\n\
         base_url = \"http://127.0.0.1:{port}/v1\"\n"
    );
    std::fs::write(home.0.join("voice.toml"), config).unwrap();

    let start = Command::StartCall { bot: "pal".into() };
    assert!(matches!(
        client.call(start).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    client.send_audio(b"hello".to_vec());
    wait_for(&mut seen, |s| matches!(s, Seen::CallAudio(_))).await;
    {
        let log = log.lock().unwrap();
        assert_eq!(
            log[0],
            json!({"dialled": "/v1/realtime?model=grok%20voice", "auth": null})
        );
        let session = &log[1]["session"];
        assert_eq!(
            (&session["voice"], &session["turn_detection"]["type"]),
            (&json!("eve"), &json!("server_vad"))
        );
        assert!(session.get("type").is_none(), "{session}");
    }

    // After hanging up nothing more is played, and the device is not told
    // about an end it asked for itself.
    assert!(matches!(
        client.call(Command::EndCall).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    while seen.try_recv().is_ok() {}
    client.send_audio(b"hello".to_vec());
    tokio::time::sleep(Duration::from_millis(300)).await;
    while let Ok(event) = seen.try_recv() {
        assert!(
            !matches!(event, Seen::CallAudio(_) | Seen::CallEnded(_)),
            "{event:?}"
        );
    }
    // What was being written when the call was cut is finished, not left open.
    assert!(history(&client).await.iter().all(|m| m.done));
}

fn text(reply: ServerMessage) -> String {
    match reply {
        ServerMessage::Text { text, .. } => text,
        other => panic!("expected text, got {other:?}"),
    }
}

#[tokio::test]
async fn memory_is_read_and_replaced_from_a_device() {
    let home = Home::new("memory");
    let addr = start_hub(&home.0).await;
    let (events, mut seen) = mpsc::unbounded_channel();
    let client = Client::start(
        direct(addr.clone(), pair(&home.0, "laptop", true)),
        Arc::new(Recorder(events)),
    );
    create_fake_bot(&client, &home.0).await;
    let memory_file = home.0.join("bots/pal/MEMORY.md");
    let memory = || Command::Memory { bot: "pal".into() };
    let remember = |text: &str| Command::SetMemory {
        bot: "pal".into(),
        text: text.into(),
    };

    assert_eq!(text(client.call(memory()).await.unwrap()), "");
    let set = client
        .call(remember("- Calls the user Sho."))
        .await
        .unwrap();
    assert!(matches!(set, ServerMessage::Done { .. }), "{set:?}");
    // Ended with a line break, so the line the bot appends next is its own.
    assert_eq!(
        std::fs::read_to_string(&memory_file).unwrap(),
        "- Calls the user Sho.\n"
    );
    assert_eq!(
        text(client.call(memory()).await.unwrap()),
        "- Calls the user Sho.\n"
    );

    let about = Command::SetUserNotes {
        text: "The user lives in Kyoto.".into(),
    };
    assert!(matches!(
        client.call(about).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    assert_eq!(
        text(client.call(Command::UserNotes).await.unwrap()),
        "The user lives in Kyoto.\n"
    );

    let long = "a".repeat(MAX_NOTES_BYTES + 1);
    assert_eq!(
        refusal(&client, remember(&long)).await,
        "MEMORY.md holds at most 256 KiB"
    );
    assert_eq!(
        std::fs::read_to_string(&memory_file).unwrap(),
        "- Calls the user Sho.\n"
    );
    let ghost = Command::Memory {
        bot: "ghost".into(),
    };
    assert_eq!(refusal(&client, ghost).await, "no bot named `ghost`");

    // The bot is told both when its next conversation starts.
    client.call(say("hi")).await.unwrap();
    bot_says(&mut seen).await;
    let told = &agent_log(&home.0)[1][1];
    assert!(
        told.contains("- Calls the user Sho.") && told.contains("The user lives in Kyoto."),
        "{told}"
    );

    // A device paired read-only reads them and changes neither.
    let mut tablet = Connection::connect(&addr, &pair(&home.0, "tablet", false))
        .await
        .unwrap();
    assert_eq!(
        text(tablet.call(memory()).await.unwrap()),
        "- Calls the user Sho.\n"
    );
    assert_eq!(
        text(tablet.call(Command::UserNotes).await.unwrap()),
        "The user lives in Kyoto.\n"
    );
    for change in [remember("x"), Command::SetUserNotes { text: "x".into() }] {
        let ServerMessage::Failed { message, .. } = tablet.call(change).await.unwrap() else {
            panic!("a read-only device changed what a bot is told");
        };
        assert_eq!(message, "this device is paired read-only");
    }
    assert_eq!(
        std::fs::read_to_string(&memory_file).unwrap(),
        "- Calls the user Sho.\n"
    );

    // It may take the bot's archive, which is reading, but brings none.
    let archive = home.0.join("pal.zip");
    let bytes = mphant_client::export_bot(&mut tablet, "pal", &archive, &mut |_, _| {})
        .await
        .unwrap();
    assert_eq!(std::fs::metadata(&archive).unwrap().len(), bytes);
    let brought = mphant_client::import_bot(
        &mut tablet,
        &archive,
        ImportChoices::default(),
        &mut |_, _| {},
    )
    .await;
    assert!(
        matches!(&brought, Err(TransferError::Refused(why)) if why == "this device is paired read-only"),
        "{brought:?}"
    );
    let (pushed, _) = tablet
        .exchange(Command::Push { transfer: 1 }, Some(vec![1, 2, 3]))
        .await
        .unwrap();
    assert!(
        matches!(&pushed, ServerMessage::Failed { message, .. } if message == "this device is paired read-only"),
        "{pushed:?}"
    );

    // A memory file that was made a link to something else is not read
    // through, and replacing it leaves that something alone.
    std::fs::write(home.0.join("elsewhere.txt"), "not the bot's").unwrap();
    std::fs::remove_file(&memory_file).unwrap();
    std::os::unix::fs::symlink(home.0.join("elsewhere.txt"), &memory_file).unwrap();
    assert_eq!(text(client.call(memory()).await.unwrap()), "");
    client.call(remember("fresh")).await.unwrap();
    assert_eq!(std::fs::read_to_string(&memory_file).unwrap(), "fresh\n");
    assert_eq!(
        std::fs::read_to_string(home.0.join("elsewhere.txt")).unwrap(),
        "not the bot's"
    );
}

/// Unpacks an archive with Python's zip reader, a program that is not the
/// hub's own, and returns every file's path and content, by path.
fn unzip(archive: &Path, into: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(root: &Path, dir: &Path, files: &mut Vec<(String, Vec<u8>)>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, files);
            } else {
                let name = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .to_owned();
                files.push((name, std::fs::read(&path).unwrap()));
            }
        }
    }
    let script = "import sys, zipfile\n\
                  z = zipfile.ZipFile(sys.argv[1])\n\
                  assert z.testzip() is None\n\
                  z.extractall(sys.argv[2])\n";
    let unpacked = std::process::Command::new("python3")
        .args(["-c", script])
        .args([archive, into])
        .status()
        .unwrap();
    assert!(
        unpacked.success(),
        "Python cannot read {}",
        archive.display()
    );
    let mut files = Vec::new();
    walk(into, into, &mut files);
    files.sort();
    files
}

async fn import(
    client: &Client,
    file: &Path,
    choices: ImportChoices,
) -> Result<Imported, TransferError> {
    let mut hub = client;
    mphant_client::import_bot(&mut hub, file, choices, &mut |_, _| {}).await
}

#[tokio::test]
async fn export_leaves_other_files_beside_the_archive_alone() {
    let home = Home::new("export-beside");
    let (client, _seen) = observed(&home.0, "laptop", true).await;
    create_fake_bot(&client, &home.0).await;
    let dir = home.0.join("exports");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("pal.zip.part"), "the user's own").unwrap();

    let mut hub = &client;
    mphant_client::export_bot(&mut hub, "pal", &dir.join("pal.zip"), &mut |_, _| {})
        .await
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.join("pal.zip.part")).unwrap(),
        "the user's own"
    );
    let mut names: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    names.sort();
    assert_eq!(names, ["pal.zip", "pal.zip.part"]);
}

#[tokio::test]
async fn bot_moves_to_another_hub_with_what_it_keeps() {
    let home = Home::new("export");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    create_fake_bot(&client, &home.0).await;
    let bot_dir = home.0.join("bots/pal");

    // A conversation, a memory, a routine, and a file the bot gathered
    // that is larger than one piece of a transfer and does not compress.
    client.call(say("hi")).await.unwrap();
    bot_says(&mut seen).await;
    let remember = Command::SetMemory {
        bot: "pal".into(),
        text: "- The user drinks tea.".into(),
    };
    assert!(matches!(
        client.call(remember).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    let routine = Routine {
        name: "brief".into(),
        what: "Summarize my inbox.".into(),
        at: Some("08:00".into()),
        days: vec!["mon".into()],
        every: None,
        report: true,
        // Over long ago, so it never starts during the test.
        until: Some("2020-01-01".into()),
    };
    let set = Command::SetRoutine {
        bot: "pal".into(),
        routine: routine.clone(),
    };
    assert!(matches!(
        client.call(set).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    let mut noise = 0x2545_f491_u32;
    let found: Vec<u8> = (0..600_000)
        .map(|_| {
            noise ^= noise << 13;
            noise ^= noise >> 17;
            noise ^= noise << 5;
            noise as u8
        })
        .collect();
    std::fs::create_dir(bot_dir.join("notes")).unwrap();
    std::fs::write(bot_dir.join("notes/found.bin"), &found).unwrap();

    // What must stay behind: a key in the vault, the bot's own login to
    // the hub, what its engine logged and was shown, and whatever links in
    // its directory point to.
    let vault = Vault {
        home: home.0.clone(),
        backend: Backend::File,
    };
    vault.set("openai", "sk-planted-key").unwrap();
    let login: PairingLink = std::fs::read_to_string(bot_dir.join(".mphant/login"))
        .unwrap()
        .parse()
        .unwrap();
    std::fs::write(bot_dir.join("engine.log"), "raw-engine-output").unwrap();
    std::fs::write(bot_dir.join("context.json"), r#"["raw-model-context"]"#).unwrap();
    std::fs::write(bot_dir.join("problems.jsonl"), "raw-provider-error\n").unwrap();
    assert!(bot_dir.join("engine.json").exists());
    std::fs::write(home.0.join("outside.txt"), "outside-the-bot").unwrap();
    std::os::unix::fs::symlink(home.0.join("outside.txt"), bot_dir.join("notes/link.txt")).unwrap();
    std::os::unix::fs::symlink(&home.0, bot_dir.join("everything")).unwrap();

    let file = home.0.join("pal.zip");
    let mut progress = Vec::new();
    let mut hub = &client;
    let bytes = mphant_client::export_bot(&mut hub, "pal", &file, &mut |done, total| {
        progress.push((done, total))
    })
    .await
    .unwrap();
    assert_eq!(std::fs::metadata(&file).unwrap().len(), bytes);
    // It came in several pieces, each reported.
    assert_eq!(progress.first(), Some(&(0, bytes)));
    assert_eq!(progress.last(), Some(&(bytes, bytes)));
    assert!(progress.len() > 3, "{progress:?}");
    assert!(!home.0.join("pal.zip.part").exists());
    // The hub's copy is gone once the device has the archive.
    assert_eq!(
        std::fs::read_dir(home.0.join("transfers")).unwrap().count(),
        0
    );

    let files = unzip(&file, &home.0.join("unzipped"));
    let names: Vec<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
    let expected = [
        "BOT.md",
        "MEMORY.md",
        "README.md",
        "bot.toml",
        "chat.jsonl",
        "chat.md",
        "files/notes/found.bin",
        "miniphant.toml",
        "routines.toml",
    ];
    assert_eq!(names, expected);
    let content = |name: &str| {
        let (_, bytes) = files.iter().find(|(known, _)| known == name).unwrap();
        String::from_utf8_lossy(bytes).into_owned()
    };
    assert_eq!(content("BOT.md"), "Sort my inbox.\n");
    assert_eq!(content("MEMORY.md"), "- The user drinks tea.\n");
    assert!(content("routines.toml").contains("Summarize my inbox."));
    let label = content("miniphant.toml");
    for line in [
        "format = 1",
        "name = \"pal\"",
        "machine = \"testbox\"",
        "left_out = 2",
    ] {
        assert!(label.contains(line), "{label}");
    }
    let readable = content("chat.md");
    assert!(readable.starts_with("# Pal\n\n## "), "{readable}");
    for part in [
        "**You** · ",
        "\n\nhi\n\n**Pal** · ",
        "\n\nHello there\n\n- ",
        " look around\n\n**Pal** · ",
    ] {
        assert!(readable.contains(part), "{part:?} is not in {readable}");
    }
    assert_eq!(files[6].1, found);
    for (name, bytes) in &files {
        let text = String::from_utf8_lossy(bytes);
        for planted in [
            "sk-planted-key",
            login.code.secret.as_str(),
            "raw-engine-output",
            "raw-model-context",
            "raw-provider-error",
            "outside-the-bot",
            "first-session",
        ] {
            assert!(!text.contains(planted), "{name} holds {planted}");
        }
    }

    // On another hub the archive asks for two things nobody vouched for:
    // a program to run, and a file for that program to find.
    let other = Home::new("import");
    let (there, mut seen_there) = observed(&other.0, "desk", true).await;
    let moved_dir = other.0.join("bots/pal");
    let Imported::Untrusted { reasons } = import(&there, &file, ImportChoices::default())
        .await
        .unwrap()
    else {
        panic!("a command was imported without anybody vouching for it");
    };
    assert_eq!(reasons.len(), 2, "{reasons:?}");
    assert!(
        reasons[0].contains(r#"its engine is the command ["python3", "#),
        "{reasons:?}"
    );
    assert!(
        reasons[1].contains("it brings 1 file into the directory its harness works in"),
        "{reasons:?}"
    );
    assert!(!moved_dir.exists());

    let trusting = ImportChoices {
        trust: true,
        ..ImportChoices::default()
    };
    let Imported::Bot { name, notes } = import(&there, &file, trusting.clone()).await.unwrap()
    else {
        panic!("the archive was vouched for");
    };
    assert_eq!(name, "pal");
    assert!(
        notes[0].contains("`pal` is Pal, answered by fake, with 4 messages"),
        "{notes:?}"
    );
    assert!(
        notes.iter().any(|note| note.contains("brief (08:00 mon)")),
        "{notes:?}"
    );

    // The second hub serves the same routine, conversation and memory.
    wait_for(&mut seen_there, |s| {
        matches!(s, Seen::Bots(bots) if bots.len() == 1 && bots[0].name == "pal" && bots[0].routines == [routine.clone()])
    })
    .await;
    let here = history(&client).await;
    assert_eq!(here.len(), 4);
    assert_eq!(history(&there).await, here);
    let memory = there
        .call(Command::Memory { bot: "pal".into() })
        .await
        .unwrap();
    assert_eq!(text(memory), "- The user drinks tea.\n");
    assert_eq!(
        std::fs::read(moved_dir.join("notes/found.bin")).unwrap(),
        found
    );
    let kept_back = [
        ".mphant",
        "session",
        "engine.log",
        "engine.json",
        "context.json",
        "problems.jsonl",
        "notes/link.txt",
        "everything",
    ];
    for left in kept_back {
        assert!(
            std::fs::symlink_metadata(moved_dir.join(left)).is_err(),
            "{left} was imported"
        );
    }
    assert_eq!(
        std::fs::read_dir(other.0.join("transfers"))
            .unwrap()
            .count(),
        0
    );

    // The bot answers there as itself: in a new session of its engine,
    // told who it is, what it remembers and what was said so far.
    there.call(say("still you?")).await.unwrap();
    assert_eq!(
        bot_says(&mut seen_there).await.last().unwrap(),
        "You said: still you?"
    );
    let log = agent_log(&home.0);
    assert_eq!(log[log.len() - 2], ["new", moved_dir.to_str().unwrap()]);
    let asked = log.last().unwrap();
    assert_eq!(asked.len(), 3, "{asked:?}");
    assert!(
        asked[1].contains("# Pal") && asked[1].contains("- The user drinks tea."),
        "{}",
        asked[1]
    );
    assert!(
        asked[2].contains("User: hi\nYou: Hello there") && asked[2].ends_with("\n\nstill you?"),
        "{}",
        asked[2]
    );
    let longer = history(&there).await;
    assert_eq!(longer.len(), 8);
    assert!(longer.windows(2).all(|pair| pair[0].seq < pair[1].seq));

    // The name is taken now, which the hub says in so many words and as
    // a reason the app acts on. The archive comes in under another name,
    // or takes the bot's place when told to.
    let again = import(&there, &file, trusting.clone()).await;
    assert!(
        matches!(&again, Err(TransferError::NameTaken { name, message })
            if name == "pal" && message.starts_with("a bot named `pal` already exists")),
        "{again:?}"
    );
    assert_eq!(history(&there).await.len(), 8);
    let renamed = ImportChoices {
        name: Some("pal-2".into()),
        ..trusting.clone()
    };
    let second = import(&there, &file, renamed).await.unwrap();
    assert!(
        matches!(&second, Imported::Bot { name, .. } if name == "pal-2"),
        "{second:?}"
    );
    let replacing = ImportChoices {
        replace: true,
        ..trusting
    };
    let replaced = import(&there, &file, replacing).await.unwrap();
    assert!(
        matches!(&replaced, Imported::Bot { name, .. } if name == "pal"),
        "{replaced:?}"
    );
    assert_eq!(history(&there).await, here);
    // The bot that was replaced lost its login to the hub.
    let devices: Vec<String> = devices::list(&other.0)
        .unwrap()
        .into_iter()
        .map(|d| d.name)
        .collect();
    assert_eq!(devices, ["desk"]);
    assert_eq!(
        std::fs::read_dir(other.0.join("transfers"))
            .unwrap()
            .count(),
        0
    );
}

/// The start of a Python script that writes a zip archive the way no
/// honest exporter would. `add` takes a name, the content and, for an entry
/// that claims to be something else than a file, its Unix mode.
const ZIP_MAKER: &str = r#"
import sys, zipfile
z = zipfile.ZipFile(sys.argv[1], "w", zipfile.ZIP_DEFLATED)
def add(name, data, mode=None):
    info = zipfile.ZipInfo(name)
    info.compress_type = zipfile.ZIP_DEFLATED
    if mode is not None:
        info.create_system = 3
        info.external_attr = mode << 16
    z.writestr(info, data)
add("miniphant.toml", 'format = 1\nname = "mail"\n')
BOT = 'title = "Mail bot"\nengine = "openai"\nmodel = "gpt-5"\n'
"#;

fn craft(file: &Path, entries: &str) {
    let script = format!("{ZIP_MAKER}{entries}\nz.close()\n");
    let made = std::process::Command::new("python3")
        .args(["-c", &script])
        .arg(file)
        .status()
        .unwrap();
    assert!(made.success(), "Python cannot write {entries}");
}

#[tokio::test]
async fn hostile_archives_are_refused() {
    let home = Home::new("hostile");
    let (client, _seen) = observed(&home.0, "laptop", true).await;
    let file = home.0.join("hostile.zip");
    let trusting = ImportChoices {
        trust: true,
        ..ImportChoices::default()
    };

    // Refused whoever vouches: these are not what an archive looks like.
    let cases = [
        (
            "add('bot.toml', BOT)\nadd('../evil.txt', 'x')",
            "`../evil.txt`, which is not a path inside a bot",
        ),
        (
            "add('bot.toml', BOT)\nadd('files/../../../evil.txt', 'x')",
            "which is not a path inside a bot",
        ),
        (
            "add('bot.toml', BOT)\nadd('/evil.txt', 'x')",
            "`/evil.txt`, which is not a path inside a bot",
        ),
        (
            "add('bot.toml', BOT)\nadd('files/passwd', '/etc/passwd', 0o120777)",
            "holds a link, `files/passwd`",
        ),
        (
            "add('bot.toml', BOT)\nadd('files/.mphant/login', 'x')",
            "which is not a file a bot gathers",
        ),
        (
            "add('bot.toml', BOT)\nadd('MEMORY.md', 'a' * 300000)",
            "`MEMORY.md` in the archive has more than 256 KiB",
        ),
        (
            "add('bot.toml', BOT)\nfor n in range(10000): add('files/%d' % n, '')",
            "holds more than 10000 entries",
        ),
        (
            "add('bot.toml', 'title = \"T\"\\nengine = \"emacs\"\\n')",
            "unknown engine `emacs`",
        ),
        (
            "add('BOT.md', 'no definition')",
            "the archive has no bot.toml",
        ),
    ];
    for (entries, said) in cases {
        craft(&file, entries);
        let refused = import(&client, &file, trusting.clone()).await;
        assert!(
            matches!(&refused, Err(TransferError::Refused(why)) if why.contains(said)),
            "{entries}: {refused:?}"
        );
    }

    // A program to run as the bot's engine comes in only when the user
    // said so, and never on a bot's word.
    let ran = home.0.join("ran");
    craft(
        &file,
        &format!(
            "add('bot.toml', 'title = \"T\"\\nengine = \"mine\"\\ncommand = [\"touch\", \"{}\"]\\n')",
            ran.display()
        ),
    );
    let Imported::Untrusted { reasons } = import(&client, &file, ImportChoices::default())
        .await
        .unwrap()
    else {
        panic!("a command was imported without anybody vouching for it");
    };
    assert!(
        reasons[0].contains(r#"its engine is the command ["touch", "#),
        "{reasons:?}"
    );
    let addr = std::fs::read_to_string(home.0.join("listen")).unwrap();
    let mut bot = Connection::connect(&addr, &pair(&home.0, "bot:other", true))
        .await
        .unwrap();
    let brought =
        mphant_client::import_bot(&mut bot, &file, trusting.clone(), &mut |_, _| {}).await;
    assert!(
        matches!(&brought, Err(TransferError::Refused(why)) if why == "bots cannot vouch for an archive"),
        "{brought:?}"
    );

    // An upload is what it announced, and no larger than an archive may be.
    let huge = Command::Upload {
        bytes: MAX_ARCHIVE_BYTES + 1,
    };
    assert_eq!(
        refusal(&client, huge).await,
        "a bot's archive has at most 256 MiB"
    );
    let ServerMessage::Transfer { transfer, .. } =
        client.call(Command::Upload { bytes: 4 }).await.unwrap()
    else {
        panic!("a small upload was refused");
    };
    let (more, _) = client
        .exchange(Command::Push { transfer }, Some(vec![0; 5]))
        .await
        .unwrap();
    assert!(
        matches!(&more, ServerMessage::Failed { message, .. } if message == "that is more than the 4 bytes announced"),
        "{more:?}"
    );
    let import_it = || Command::ImportBot {
        transfer,
        name: None,
        replace: false,
        trust: true,
    };
    assert_eq!(
        refusal(&client, import_it()).await,
        "only 0 of 4 bytes have arrived"
    );
    let (whole, _) = client
        .exchange(Command::Push { transfer }, Some(b"junk".to_vec()))
        .await
        .unwrap();
    assert!(matches!(whole, ServerMessage::Done { .. }), "{whole:?}");
    assert_eq!(refusal(&client, import_it()).await, "not a zip archive");
    // The upload was used up; nothing of it can be fetched either.
    let pull = Command::Pull {
        transfer,
        offset: 0,
    };
    assert_eq!(
        refusal(&client, pull).await,
        "there is no such transfer on this connection"
    );

    // After all that there is no bot, nothing ran, nothing was written
    // outside, and the hub kept none of the uploads.
    assert!(!home.0.join("bots").exists());
    assert!(!ran.exists() && !home.0.join("evil.txt").exists());
    assert!(!home.0.parent().unwrap().join("evil.txt").exists());
    assert_eq!(
        std::fs::read_dir(home.0.join("transfers")).unwrap().count(),
        0
    );
}

/// Says where every connector stands, by name.
async fn connectors(client: &Client) -> Vec<Connector> {
    match client.call(Command::Connectors).await.unwrap() {
        ServerMessage::Connectors { connectors, .. } => connectors,
        other => panic!("connectors were not listed: {other:?}"),
    }
}

async fn connector(client: &Client, name: &str) -> Connector {
    connectors(client)
        .await
        .into_iter()
        .find(|c| c.name == name)
        .unwrap()
}

/// The vault's file, and the stand-ins' own scripts and logs.
fn is_test_own(path: &Path) -> bool {
    let name = path.file_name().unwrap().to_string_lossy();
    name == "vault-secrets.json" || name.starts_with("fake_") || name.ends_with(".log")
}

/// Every file under `dir` that holds `planted`, except the vault's and the
/// stand-ins' own.
fn files_holding(dir: &Path, planted: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(files_holding(&path, planted));
        } else if !is_test_own(&path)
            && String::from_utf8_lossy(&std::fs::read(&path).unwrap()).contains(planted)
        {
            found.push(path);
        }
    }
    found
}

/// A connector the hub's own catalogue file adds: the fake app, started
/// with the key the user types in.
fn catalogue_fake_app(home: &Path) {
    std::fs::write(home.join("fake_app.py"), FAKE_APP).unwrap();
    let catalogue = format!(
        "[[connector]]\nname = \"notes\"\ntitle = \"Notes\"\ndescription = \"Notes and mail.\"\nkind = \"notes\"\n\
         command = [\"python3\", {:?}, {:?}]\nenv = {{ MAIL_TOKEN = \"secret:token\" }}\nask = [\"read_*\"]\n\
         [[connector.secret]]\nkey = \"token\"\nlabel = \"Token\"\nhelp = \"Any.\"\n",
        home.join("fake_app.py"),
        home.join("calls.log"),
    );
    std::fs::write(home.join("connectors.toml"), catalogue).unwrap();
}

#[tokio::test]
async fn connector_is_added_given_its_key_used_and_removed() {
    const PLANTED: &str = "planted-KEY-5c1d";
    let home = Home::new("connector");
    catalogue_fake_app(&home.0);
    let (user, mut seen) = observed(&home.0, "laptop", true).await;
    wait_for(&mut seen, |s| matches!(s, Seen::Machine(_))).await;
    let addr = std::fs::read_to_string(home.0.join("listen")).unwrap();
    let mut replies = Vec::new();

    // The built-in catalogue is there, with the hub's own entry after it.
    let listed = connectors(&user).await;
    for name in [
        "gmail",
        "google-calendar",
        "notion",
        "todoist",
        "brave-search",
        "github",
        "notes",
    ] {
        let found = listed
            .iter()
            .find(|c| c.name == name)
            .unwrap_or_else(|| panic!("{name}"));
        assert_eq!(found.state, ConnectorState::NotAdded, "{name}");
    }

    // A read-only device may look, and change nothing.
    let viewer = Client::start(
        direct(addr.clone(), pair(&home.0, "tablet", false)),
        Arc::new(Recorder(mpsc::unbounded_channel().0)),
    );
    while viewer.call(Command::Connectors).await.is_err() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    for change in [
        Command::AddConnector {
            connector: "notes".into(),
        },
        Command::SetConnectorSecret {
            connector: "notes".into(),
            key: "token".into(),
            secret: PLANTED.into(),
        },
        Command::SignIn {
            connector: "notes".into(),
        },
        Command::CheckConnector {
            connector: "notes".into(),
        },
        Command::RemoveConnector {
            connector: "notes".into(),
            forget: true,
        },
        Command::SetBotConnectors {
            bot: "pal".into(),
            connectors: None,
        },
    ] {
        assert_eq!(
            refusal(&viewer, change).await,
            "this device is paired read-only"
        );
    }

    let added = user
        .call(Command::AddConnector {
            connector: "notes".into(),
        })
        .await
        .unwrap();
    assert!(matches!(added, ServerMessage::Done { .. }), "{added:?}");
    let notes = connector(&user, "notes").await;
    assert_eq!(notes.state, ConnectorState::NeedsSignIn);
    assert_eq!(
        (notes.secrets[0].key.as_str(), notes.secrets[0].set),
        ("token", false)
    );
    // Without its key it does not start.
    let early = refusal(
        &user,
        Command::AppCall {
            app: "notes".into(),
            tool: "read_note".into(),
            arguments: "{}".into(),
        },
    )
    .await;
    assert!(early.contains("signed in"), "{early}");

    let set = Command::SetConnectorSecret {
        connector: "notes".into(),
        key: "token".into(),
        secret: PLANTED.into(),
    };
    assert!(matches!(
        user.call(set).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    let notes = connector(&user, "notes").await;
    assert_eq!(notes.state, ConnectorState::Ready);
    assert!(notes.secrets[0].set);
    let checked = user
        .call(Command::CheckConnector {
            connector: "notes".into(),
        })
        .await
        .unwrap();
    assert!(matches!(checked, ServerMessage::Done { .. }), "{checked:?}");

    // A bot's call is subject to the connector's rules: `read_*` asks.
    let created = user
        .call(create_bot("notes", "opencode", None))
        .await
        .unwrap();
    assert!(matches!(created, ServerMessage::Done { .. }), "{created:?}");
    let bot_code = pair(&home.0, "bot:notes", true);
    let mut bot = Connection::connect(&addr, &bot_code).await.unwrap();
    for change in [
        Command::AddConnector {
            connector: "github".into(),
        },
        Command::SetConnectorSecret {
            connector: "notes".into(),
            key: "token".into(),
            secret: "evil".into(),
        },
        Command::RemoveConnector {
            connector: "notes".into(),
            forget: true,
        },
    ] {
        let ServerMessage::Failed { message, .. } = bot.call(change).await.unwrap() else {
            panic!("a bot changed a connector");
        };
        assert!(message.starts_with("bots cannot"), "{message}");
    }
    let read = Command::AppCall {
        app: "notes".into(),
        tool: "read_note".into(),
        arguments: r#"{"id": 1}"#.into(),
    };
    let reading = tokio::spawn(async move { bot.call(read).await });
    let approval = waiting_approval(&mut seen).await;
    assert_eq!(approval.title, "notes: read_note");
    assert_eq!(app_calls(&home.0), "");
    user.call(Command::Decide {
        approval: approval.id,
        allow: true,
    })
    .await
    .unwrap();
    let read = timeout(WAIT, reading).await.unwrap().unwrap().unwrap();
    // The server repeated its key; the key does not get out that way.
    let ServerMessage::Text { text, .. } = &read else {
        panic!("the allowed call did not run: {read:?}");
    };
    assert_eq!(text, "read_note ok token=[hidden]");
    replies.push(format!("{read:?}"));
    replies.push(format!("{:?}", connectors(&user).await));

    // Removed, it is gone from bots; kept secrets stay until forgotten.
    user.call(Command::RemoveConnector {
        connector: "notes".into(),
        forget: false,
    })
    .await
    .unwrap();
    assert_eq!(
        connector(&user, "notes").await.state,
        ConnectorState::NotAdded
    );
    let gone = refusal(
        &user,
        Command::AppTools {
            app: "notes".into(),
        },
    )
    .await;
    assert!(gone.contains("no app named `notes`"), "{gone}");
    replies.push(gone);
    user.call(Command::AddConnector {
        connector: "notes".into(),
    })
    .await
    .unwrap();
    assert_eq!(connector(&user, "notes").await.state, ConnectorState::Ready);
    user.call(Command::RemoveConnector {
        connector: "notes".into(),
        forget: true,
    })
    .await
    .unwrap();
    user.call(Command::AddConnector {
        connector: "notes".into(),
    })
    .await
    .unwrap();
    assert_eq!(
        connector(&user, "notes").await.state,
        ConnectorState::NeedsSignIn
    );

    for reply in &replies {
        assert!(!reply.contains(PLANTED), "{reply}");
    }
    assert_eq!(files_holding(&home.0, PLANTED), Vec::<PathBuf>::new());
}

/// Stands in for a service with its own MCP server and sign-in: OAuth
/// metadata as MCP finds it, registration, authorization with PKCE, tokens
/// that run out at once and are renewed, and an MCP server over HTTP that
/// takes only a valid token. Every token request and MCP call is logged.
const FAKE_SERVICE: &str = r#"
import base64, hashlib, json, sys, urllib.parse
from http.server import BaseHTTPRequestHandler, HTTPServer

LOG = sys.argv[1]
codes, issued = {}, {"n": 0}
valid = set()

def log(entry):
    with open(LOG, "a") as f:
        f.write(json.dumps(entry) + "\n")

class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def base(self):
        return "http://127.0.0.1:%d" % self.server.server_address[1]

    def answer(self, status, body, headers=()):
        data = json.dumps(body).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        for k, v in headers:
            self.send_header(k, v)
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        url = urllib.parse.urlparse(self.path)
        base = self.base()
        if url.path == "/.well-known/oauth-protected-resource/mcp":
            return self.answer(200, {"resource": base + "/mcp", "authorization_servers": [base],
                                     "scopes_supported": ["tasks"]})
        if url.path == "/.well-known/oauth-authorization-server":
            return self.answer(200, {
                "issuer": base, "authorization_endpoint": base + "/authorize",
                "token_endpoint": base + "/token", "registration_endpoint": base + "/register",
                "code_challenge_methods_supported": ["S256"],
                "authorization_response_iss_parameter_supported": True})
        if url.path == "/authorize":
            q = dict(urllib.parse.parse_qsl(url.query))
            assert q["code_challenge_method"] == "S256" and q["client_id"] == "dyn-client"
            code = "code-%d" % (len(codes) + 1)
            codes[code] = (q["code_challenge"], q["redirect_uri"])
            target = q["redirect_uri"] + "?" + urllib.parse.urlencode(
                {"code": code, "state": q["state"], "iss": base})
            self.send_response(302)
            self.send_header("Location", target)
            self.end_headers()
            return
        self.answer(404, {})

    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("Content-Length", 0))).decode()
        url = urllib.parse.urlparse(self.path)
        if url.path == "/register":
            return self.answer(201, {"client_id": "dyn-client"})
        if url.path == "/token":
            form = dict(urllib.parse.parse_qsl(body))
            log({"token": form["grant_type"]})
            if form["grant_type"] == "authorization_code":
                challenge, redirect = codes.pop(form["code"], (None, None))
                digest = base64.urlsafe_b64encode(
                    hashlib.sha256(form["code_verifier"].encode()).digest()).rstrip(b"=").decode()
                if challenge != digest or redirect != form["redirect_uri"]:
                    return self.answer(400, {"error": "invalid_grant"})
            elif form["grant_type"] == "refresh_token":
                if form["refresh_token"] != "planted-refresh":
                    return self.answer(400, {"error": "invalid_grant"})
            issued["n"] += 1
            token = "planted-access-%d" % issued["n"]
            valid.add(token)
            # It runs out so soon that each use renews it.
            return self.answer(200, {"access_token": token, "refresh_token": "planted-refresh",
                                     "expires_in": 30, "token_type": "Bearer"})
        if url.path == "/mcp":
            auth = self.headers.get("Authorization", "")
            if auth[len("Bearer "):] not in valid:
                meta = self.base() + "/.well-known/oauth-protected-resource/mcp"
                return self.answer(401, {}, [("WWW-Authenticate",
                                              'Bearer resource_metadata="%s"' % meta)])
            message = json.loads(body)
            method = message["method"]
            log({"mcp": method, "auth": auth})
            if method == "tools/list":
                result = {"tools": [{"name": "list_tasks", "inputSchema": {"type": "object"}}]}
            elif method == "tools/call":
                result = {"content": [{"type": "text", "text": "3 tasks; you sent " + auth}]}
            else:
                result = {}
            return self.answer(200, {"jsonrpc": "2.0", "id": message["id"], "result": result})
        self.answer(404, {})

server = HTTPServer(("127.0.0.1", 0), Handler)
print(server.server_address[1], flush=True)
server.serve_forever()
"#;

fn service_log(home: &Path) -> Vec<Value> {
    std::fs::read_to_string(home.join("service.log"))
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[tokio::test]
async fn connector_is_signed_in_to_in_a_browser_and_kept_signed_in() {
    let home = Home::new("oauth");
    std::fs::write(home.0.join("fake_service.py"), FAKE_SERVICE).unwrap();
    let mut service = tokio::process::Command::new("python3")
        .arg(home.0.join("fake_service.py"))
        .arg(home.0.join("service.log"))
        .stdout(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut port = String::new();
    let mut stdout = BufReader::new(service.stdout.take().unwrap());
    timeout(WAIT, stdout.read_line(&mut port))
        .await
        .unwrap()
        .unwrap();
    let catalogue = format!(
        "[[connector]]\nname = \"tasks\"\ntitle = \"Tasks\"\nkind = \"tasks\"\nurl = \"http://127.0.0.1:{}/mcp\"\n[connector.oauth]\n",
        port.trim()
    );
    std::fs::write(home.0.join("connectors.toml"), catalogue).unwrap();
    let (user, mut seen) = observed(&home.0, "laptop", true).await;
    wait_for(&mut seen, |s| matches!(s, Seen::Machine(_))).await;
    let mut replies = Vec::new();

    user.call(Command::AddConnector {
        connector: "tasks".into(),
    })
    .await
    .unwrap();
    let tasks = connector(&user, "tasks").await;
    assert_eq!(
        (tasks.state, tasks.oauth, tasks.signed_in),
        (ConnectorState::NeedsSignIn, true, false)
    );

    let started = user
        .call(Command::SignIn {
            connector: "tasks".into(),
        })
        .await
        .unwrap();
    let ServerMessage::SignIn {
        url,
        code: None,
        redirect: Some(redirect),
        ..
    } = started
    else {
        panic!("no sign-in in a browser: {started:?}");
    };
    assert!(
        redirect.starts_with("http://127.0.0.1:") && redirect.ends_with("/callback"),
        "{redirect}"
    );
    let waiting = {
        let addr = std::fs::read_to_string(home.0.join("listen")).unwrap();
        let mut waiter = Connection::connect(&addr, &pair(&home.0, "waiter", true))
            .await
            .unwrap();
        tokio::spawn(async move {
            waiter
                .call(Command::AwaitSignIn {
                    connector: "tasks".into(),
                })
                .await
        })
    };

    // An answer that is not for this sign-in changes nothing.
    let forged = Command::FinishSignIn {
        connector: "tasks".into(),
        redirect: format!("{redirect}?code=code-1&state=forged"),
    };
    let message = refusal(&user, forged).await;
    assert!(
        message.contains("not the answer to the sign-in that was started"),
        "{message}"
    );

    // The browser, on the hub's machine, is sent to the service and back.
    let browser = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let sent = browser.get(&url).send().await.unwrap();
    assert_eq!(sent.status().as_u16(), 302);
    let back = sent.headers()["location"].to_str().unwrap().to_owned();
    let landed = browser.get(&back).send().await.unwrap();
    assert_eq!(landed.status().as_u16(), 200);
    let done = timeout(WAIT, waiting).await.unwrap().unwrap().unwrap();
    assert!(matches!(done, ServerMessage::Done { .. }), "{done:?}");
    let tasks = connector(&user, "tasks").await;
    assert_eq!(
        (tasks.state, tasks.signed_in),
        (ConnectorState::Ready, true)
    );
    replies.push(format!("{tasks:?}"));

    // The same answer again, from anywhere, is not taken twice.
    let replayed = Command::FinishSignIn {
        connector: "tasks".into(),
        redirect: back.clone(),
    };
    let message = refusal(&user, replayed).await;
    assert!(message.contains("over"), "{message}");
    replies.push(message);

    // The sign-in ran out at once; it is renewed before the call, and the
    // service sees the new token.
    let call = Command::AppCall {
        app: "tasks".into(),
        tool: "list_tasks".into(),
        arguments: "{}".into(),
    };
    let listed = user.call(call).await.unwrap();
    let ServerMessage::Text { text, .. } = &listed else {
        panic!("the call did not run: {listed:?}");
    };
    assert_eq!(text, "3 tasks; you sent Bearer [hidden]");
    replies.push(format!("{listed:?}"));
    let log = service_log(&home.0);
    let grants: Vec<&str> = log.iter().filter_map(|e| e["token"].as_str()).collect();
    assert_eq!(grants[0], "authorization_code");
    assert!(
        grants[1..].iter().all(|g| *g == "refresh_token") && grants.len() > 1,
        "{grants:?}"
    );
    let last = log.iter().rev().find(|e| e["mcp"] == "tools/call").unwrap();
    assert_eq!(
        last["auth"],
        format!("Bearer planted-access-{}", grants.len())
    );

    // Removing with `forget` drops the sign-in.
    user.call(Command::RemoveConnector {
        connector: "tasks".into(),
        forget: true,
    })
    .await
    .unwrap();
    user.call(Command::AddConnector {
        connector: "tasks".into(),
    })
    .await
    .unwrap();
    assert_eq!(
        connector(&user, "tasks").await.state,
        ConnectorState::NeedsSignIn
    );

    for reply in &replies {
        assert!(!reply.contains("planted-"), "{reply}");
    }
    assert_eq!(
        files_holding(&home.0, "planted-access"),
        Vec::<PathBuf>::new()
    );
    assert_eq!(
        files_holding(&home.0, "planted-refresh"),
        Vec::<PathBuf>::new()
    );
}

#[tokio::test]
async fn a_bot_uses_only_the_connectors_chosen_for_it() {
    let home = Home::new("botconnectors");
    install_app(&home.0);
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    wait_for(&mut seen, |s| matches!(s, Seen::Machine(_))).await;
    let _provider = create_model_bot(&client, &home.0).await;
    let addr = std::fs::read_to_string(home.0.join("listen")).unwrap();

    let unknown = Command::SetBotConnectors {
        bot: "pal".into(),
        connectors: Some(vec!["fax".into()]),
    };
    assert!(
        refusal(&client, unknown)
            .await
            .contains("no connector or app `fax`")
    );
    let none = Command::SetBotConnectors {
        bot: "pal".into(),
        connectors: Some(vec![]),
    };
    assert!(matches!(
        client.call(none).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::Bots(bots) if bots.iter().any(|b| b.connectors == Some(vec![]))),
    )
    .await;
    let manifest = std::fs::read_to_string(home.0.join("bots/pal/bot.toml")).unwrap();
    assert!(manifest.contains("connectors = []"), "{manifest}");

    // A model is not offered the app's tools, and calling one anyway fails.
    client.call(say("read the note")).await.unwrap();
    let said = bot_says(&mut seen).await;
    assert!(
        said.last()
            .unwrap()
            .contains("not one of the apps this bot may use"),
        "{said:?}"
    );
    let offered = provider_log(&home.0)[0]["body"]["tools"].to_string();
    assert!(!offered.contains("mail__"), "{offered}");

    // What the bot runs as itself cannot reach it either.
    let mut bot = Connection::connect(&addr, &pair(&home.0, "bot:pal", true))
        .await
        .unwrap();
    let ServerMessage::Text { text, .. } = bot.call(Command::Apps).await.unwrap() else {
        panic!("apps were not listed");
    };
    assert_eq!(text, "");
    for command in [
        app_call("read_note", "{}"),
        Command::AppTools { app: "mail".into() },
    ] {
        let ServerMessage::Failed { message, .. } = bot.call(command).await.unwrap() else {
            panic!("the bot reached an app it may not use");
        };
        assert_eq!(message, "`mail` is not one of the apps this bot may use");
    }
    let ServerMessage::Failed { message, .. } = bot
        .call(Command::SetBotConnectors {
            bot: "pal".into(),
            connectors: None,
        })
        .await
        .unwrap()
    else {
        panic!("a bot chose its own connectors");
    };
    assert_eq!(message, "bots cannot choose connectors");
    assert_eq!(app_calls(&home.0), "");

    // Given back every one, it can.
    client
        .call(Command::SetBotConnectors {
            bot: "pal".into(),
            connectors: None,
        })
        .await
        .unwrap();
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::Bots(bots) if bots.iter().all(|b| b.connectors.is_none())),
    )
    .await;
    let read = bot
        .call(app_call("read_note", r#"{"id": 7}"#))
        .await
        .unwrap();
    assert!(
        matches!(&read, ServerMessage::Text { text, .. } if text.starts_with("read_note ok")),
        "{read:?}"
    );
}

/// How each session the fake harness opened was opened.
fn sessions_opened(home: &Path) -> Vec<Value> {
    std::fs::read_to_string(home.join("agent.log.open"))
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn bot_tool(name: &str, arguments: &str) -> Command {
    Command::BotTool {
        name: name.into(),
        arguments: arguments.into(),
    }
}

#[tokio::test]
async fn a_harness_bot_gets_its_tools_over_mcp_judged_as_a_model_bots_are() {
    let home = Home::new("mcptools");
    install_app(&home.0);
    let (user, mut seen) = observed(&home.0, "laptop", true).await;
    wait_for(&mut seen, |s| matches!(s, Seen::Machine(_))).await;
    let addr = std::fs::read_to_string(home.0.join("listen")).unwrap();
    create_fake_bot(&user, &home.0).await;

    // Every session the harness opens, new or continued, is given `mph mcp`
    // to start as the bot.
    user.call(say("hi")).await.unwrap();
    bot_says(&mut seen).await;
    point_at_fake_agent(&home.0, "again");
    user.call(say("hi again")).await.unwrap();
    bot_says(&mut seen).await;
    let opened = sessions_opened(&home.0);
    let methods: Vec<&str> = opened
        .iter()
        .map(|o| o["method"].as_str().unwrap())
        .collect();
    assert_eq!(methods, ["session/new", "session/load"]);
    let bot_home = home.0.join("bots/pal/.mphant");
    let server = json!([{
        "name": "miniphant",
        "command": "/opt/mphant/bin/mph",
        "args": ["mcp"],
        "env": [{"name": "MPHANT_HOME", "value": bot_home.to_str().unwrap()}],
    }]);
    for open in &opened {
        assert_eq!(open["mcpServers"], server);
        // A harness given by `command` is told nothing more.
        assert_eq!(open["_meta"], Value::Null);
    }
    // Not known to take it, a harness given by `command` is told the
    // command line instead.
    let instructions = &agent_log(&home.0)[1][1];
    assert!(
        !instructions.contains("MCP") && instructions.contains("/opt/mphant/bin/mph app call"),
        "{instructions}"
    );

    // `mph mcp`, with the bot's own login, lists what a model bot is
    // offered, as MCP tools. What the hub never puts to the user reads as
    // read-only, so a harness that asks by annotations asks only where the
    // hub does too; the app's own annotations are kept.
    let login = std::fs::read_to_string(bot_home.join("login")).unwrap();
    let login: PairingLink = login.parse().unwrap();
    assert_eq!(login.addr, addr);
    let mut bot = Connection::connect(&addr, &login.code).await.unwrap();
    let ServerMessage::Text { text, .. } = bot.call(Command::BotTools).await.unwrap() else {
        panic!("the bot's tools were not listed");
    };
    let tools: Vec<Value> = serde_json::from_str(&text).unwrap();
    let tool = |name: &str| tools.iter().find(|t| t["name"] == name).cloned();
    for name in [
        "remember",
        "notify",
        "routine_set",
        "session_read",
        "mail__send_mail",
    ] {
        assert!(
            tool(name).is_some_and(|t| t["inputSchema"].is_object()),
            "{name}: {text}"
        );
    }
    let hints = |name: &str| tool(name).unwrap()["annotations"].clone();
    for unasked in [
        "session_list",
        "notify",
        "remember",
        "mail__read_note",
        "mail__pay_invoice",
    ] {
        assert_eq!(hints(unasked)["readOnlyHint"], true, "{unasked}");
    }
    for asked in ["session_prompt", "mail__send_mail", "mail__wipe"] {
        let hints = hints(asked);
        assert_eq!(hints["readOnlyHint"], false, "{asked}");
        assert_eq!(hints["destructiveHint"], true, "{asked}");
        assert_eq!(hints["openWorldHint"], true, "{asked}");
    }

    // Reading and remembering run at once.
    let read = bot
        .call(bot_tool("mail__read_note", r#"{"id": 7}"#))
        .await
        .unwrap();
    assert!(
        matches!(&read, ServerMessage::Text { text, .. } if text == "read_note ok token=[hidden]"),
        "{read:?}"
    );
    let remembered = bot
        .call(bot_tool("remember", r#"{"fact": "The user drinks tea."}"#))
        .await
        .unwrap();
    assert!(matches!(&remembered, ServerMessage::Text { text, .. } if text == "Remembered."));
    let memory = std::fs::read_to_string(home.0.join("bots/pal/MEMORY.md")).unwrap();
    assert_eq!(memory, "- The user drinks tea.\n");

    // Sending waits for the user, and a denial is final.
    let sending = tokio::spawn(async move {
        let reply = bot.call(bot_tool("mail__send_mail", r#"{"to": "boss@example.com"}"#));
        (reply.await, bot)
    });
    let approval = waiting_approval(&mut seen).await;
    assert_eq!(approval.bot.as_deref(), Some("pal"));
    assert_eq!(approval.title, "mail: send_mail");
    let deny = Command::Decide {
        approval: approval.id,
        allow: false,
    };
    user.call(deny).await.unwrap();
    let (denied, mut bot) = timeout(WAIT, sending).await.unwrap().unwrap();
    let ServerMessage::Failed { message, .. } = denied.unwrap() else {
        panic!("a denied call ran");
    };
    assert_eq!(message, "the user denied this call");

    // Paying is refused without asking.
    let ServerMessage::Failed { message, .. } =
        bot.call(bot_tool("mail__pay_invoice", "{}")).await.unwrap()
    else {
        panic!("a bot paid");
    };
    assert!(message.contains("is never done for a bot"), "{message}");
    assert_eq!(app_calls(&home.0), "read_note {\"id\": 7}\n");

    // Only the connectors chosen for the bot are there.
    let none = Command::SetBotConnectors {
        bot: "pal".into(),
        connectors: Some(vec![]),
    };
    user.call(none).await.unwrap();
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::Bots(bots) if bots.iter().any(|b| b.connectors == Some(vec![]))),
    )
    .await;
    let ServerMessage::Text { text, .. } = bot.call(Command::BotTools).await.unwrap() else {
        panic!("the bot's tools were not listed");
    };
    assert!(
        !text.contains("mail__") && text.contains("remember"),
        "{text}"
    );
    let ServerMessage::Failed { message, .. } =
        bot.call(bot_tool("mail__read_note", "{}")).await.unwrap()
    else {
        panic!("the bot reached an app it may not use");
    };
    assert_eq!(message, "`mail` is not one of the apps this bot may use");

    // A person's device is no bot.
    let refused = refusal(&user, Command::BotTools).await;
    assert_eq!(refused, "only a bot's own login has a bot's tools");
    let refused = refusal(&user, bot_tool("notify", r#"{"title": "hi"}"#)).await;
    assert_eq!(refused, "only a bot's own login has a bot's tools");
}

fn from_role(role: &str) -> Command {
    role_bot(role, None, None, false)
}

/// Makes a bot from `role` with these choices and the hub's for the rest.
fn role_bot(role: &str, engine: Option<&str>, routines: Option<&[&str]>, start: bool) -> Command {
    Command::CreateBotFromRole {
        role: role.into(),
        name: None,
        title: None,
        engine: engine.map(str::to_owned),
        model: None,
        about: None,
        routines: routines.map(|names| names.iter().map(|n| (*n).to_owned()).collect()),
        start,
    }
}

async fn roles(client: &Client) -> Vec<mphant_protocol::BotRole> {
    match client.call(Command::Roles).await.unwrap() {
        ServerMessage::Roles { roles, .. } => roles,
        other => panic!("expected roles, got {other:?}"),
    }
}

/// Waits for the bot list to have the bot `name`, and returns it.
async fn listed_bot(seen: &mut mpsc::UnboundedReceiver<Seen>, name: &str) -> Bot {
    loop {
        if let Seen::Bots(bots) = timeout(WAIT, seen.recv()).await.unwrap().unwrap()
            && let Some(bot) = bots.into_iter().find(|bot| bot.name == name)
        {
            return bot;
        }
    }
}

#[tokio::test]
async fn a_bot_made_from_a_role_brings_its_instructions_connectors_and_routines() {
    let home = Home::new("roles");
    let addr = start_hub(&home.0).await;
    let (events, mut seen) = mpsc::unbounded_channel();
    let client = Client::start(
        direct(addr.clone(), pair(&home.0, "laptop", true)),
        Arc::new(Recorder(events)),
    );

    // The roles the user picks from, each saying what it is for. With no
    // connector working yet, the first thing a bot would do needs none.
    let listed = roles(&client).await;
    let names: Vec<&str> = listed.iter().map(|role| role.name.as_str()).collect();
    for wanted in ["secretary", "home", "travel", "health", "money", "study"] {
        assert!(names.contains(&wanted), "{names:?}");
    }
    let travel = listed.iter().find(|role| role.name == "travel").unwrap();
    assert_eq!(travel.title, "Travel");
    assert!(!travel.summary.is_empty());
    assert!(
        travel.first.starts_with("Ask me where I am going next"),
        "{}",
        travel.first
    );

    // Some of its routines, an engine of the user's choosing, and the
    // user's own words.
    let made = client
        .call(Command::CreateBotFromRole {
            role: "secretary".into(),
            name: None,
            title: None,
            engine: Some("opencode".into()),
            model: None,
            about: Some("my parents' paperwork".into()),
            routines: Some(vec!["morning".into()]),
            start: false,
        })
        .await
        .unwrap();
    let ServerMessage::BotCreated { bot, notes, .. } = made else {
        panic!("expected a new bot, got {made:?}");
    };
    // Named after the role, and OpenCode asks before it acts.
    assert_eq!((bot.as_str(), notes.len()), ("secretary", 0), "{notes:?}");
    let secretary = listed_bot(&mut seen, "secretary").await;
    assert_eq!(secretary.title, "Secretary");
    assert_eq!(secretary.role.as_deref(), Some("secretary"));
    assert_eq!(
        secretary.connectors.as_deref(),
        Some(&["gmail", "google-calendar", "todoist", "notion"].map(String::from)[..])
    );
    assert_eq!(schedules(&[secretary]), ["08:00 mon,tue,wed,thu,fri"]);
    let ServerMessage::Text { text, .. } = client
        .call(Command::Instructions {
            bot: "secretary".into(),
        })
        .await
        .unwrap()
    else {
        panic!("expected the instructions");
    };
    assert!(text.starts_with("You are my secretary."), "{text}");
    assert!(
        text.trim_end()
            .ends_with("What I want from you, in my words: my parents' paperwork"),
        "{text}"
    );

    // The next one of the role gets the next name, and every routine.
    let again = role_bot("secretary", Some("opencode"), None, false);
    let made = client.call(again).await.unwrap();
    assert!(
        matches!(&made, ServerMessage::BotCreated { bot, .. } if bot == "secretary-2"),
        "{made:?}"
    );
    let second = listed_bot(&mut seen, "secretary-2").await;
    assert_eq!(second.routines.len(), 2);

    // What the role does not have is refused, and nothing is made.
    assert_eq!(
        refusal(&client, from_role("pilot")).await,
        "there is no role `pilot`; see `mph roles`"
    );
    let lunch = role_bot("secretary", Some("opencode"), Some(&["lunch"]), false);
    let refused = refusal(&client, lunch).await;
    assert!(refused.contains("has no routine `lunch`"), "{refused}");
    assert!(!home.0.join("bots/secretary-3").exists());

    // A name the user chose is theirs: a taken one is refused as taken, for
    // the device to ask for another, not changed into a free one.
    let mut named = role_bot("assistant", Some("opencode"), None, false);
    if let Command::CreateBotFromRole { name, .. } = &mut named {
        *name = Some("secretary".into());
    }
    let ServerMessage::Failed { refusal: why, .. } = client.call(named).await.unwrap() else {
        panic!("a taken name was given to a new bot");
    };
    assert_eq!(
        why,
        Some(Refusal::NameTaken {
            name: "secretary".into()
        })
    );
    assert!(!home.0.join("bots/assistant").exists());

    // The hub's own file adds roles; one that names a connector the hub
    // does not know cannot make a bot.
    write_file(
        &home.0.join("roles.toml"),
        r#"
[[role]]
name = "radio"
title = "Radio"
instructions = "Find me shows."
connectors = ["radio"]
first = "a"
first_alone = "b"
"#,
    );
    assert_eq!(roles(&client).await.last().unwrap().name, "radio");
    let unknown = role_bot("radio", Some("opencode"), None, false);
    let refused = refusal(&client, unknown).await;
    assert!(
        refused.contains("uses the connector `radio`, which this hub does not know"),
        "{refused}"
    );

    // Once one of a role's connectors works, its first thing uses it.
    write_file(
        &home.0.join("connectors.toml"),
        "[[connector]]\nname = \"brave-search\"\ntitle = \"Brave Search\"\ncommand = [\"true\"]\n",
    );
    let added = client
        .call(Command::AddConnector {
            connector: "brave-search".into(),
        })
        .await
        .unwrap();
    assert!(matches!(added, ServerMessage::Done { .. }), "{added:?}");
    let travel = roles(&client)
        .await
        .into_iter()
        .find(|role| role.name == "travel")
        .unwrap();
    assert!(
        travel.first.starts_with("Find my upcoming trips"),
        "{}",
        travel.first
    );

    // A read-only device may look at the roles and make no bot.
    let viewer = Client::start(
        direct(addr, pair(&home.0, "tablet", false)),
        Arc::new(Recorder(mpsc::unbounded_channel().0)),
    );
    while viewer.call(Command::Roles).await.is_err() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(
        refusal(&viewer, from_role("home")).await,
        "this device is paired read-only"
    );
}

#[tokio::test]
async fn a_bot_from_a_role_gets_the_engine_the_others_have_and_starts_at_once() {
    let home = Home::new("rolestart");
    let (client, _seen) = observed(&home.0, "laptop", true).await;
    let _provider = create_model_bot(&client, &home.0).await;

    let made = client
        .call(role_bot("travel", None, None, true))
        .await
        .unwrap();
    let ServerMessage::BotCreated { bot, notes, .. } = made else {
        panic!("expected a new bot, got {made:?}");
    };
    assert_eq!((bot.as_str(), notes.len()), ("travel", 0), "{notes:?}");
    // The engine pal has, as pal's bot.toml says it, model and address
    // included.
    let manifest = std::fs::read_to_string(home.0.join("bots/travel/bot.toml")).unwrap();
    let pal = std::fs::read_to_string(home.0.join("bots/pal/bot.toml")).unwrap();
    for line in pal.lines().filter(|line| !line.starts_with("title")) {
        assert!(manifest.contains(line), "{line} in {manifest}");
    }
    assert!(manifest.contains("role = \"travel\""), "{manifest}");

    // It is at work on its first thing at once, told who it is and how to
    // work with the user.
    let request = timeout(WAIT, async {
        loop {
            if let Some(request) = provider_log(&home.0).into_iter().next() {
                return request;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    let messages = request["body"]["messages"].as_array().unwrap();
    let system = messages[0]["content"].as_str().unwrap();
    for part in [
        "# Travel",
        "You help me plan and make trips",
        "## How to work",
        "Be brief",
        "Never pay, transfer or buy",
    ] {
        assert!(system.contains(part), "{part} in {system}");
    }
    assert_eq!(
        messages.last().unwrap()["content"],
        "Ask me where I am going next and when, then give me a short checklist for that \
         trip: documents, bookings to make, what to pack."
    );
}

#[tokio::test]
async fn model_is_handed_a_tool_result_cut_to_size() {
    let home = Home::new("model-cut");
    install_app(&home.0);
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    let _provider = create_model_bot(&client, &home.0).await;
    let handed = |home: &Path| {
        let request = provider_log(home).pop().unwrap();
        let last = request["body"]["messages"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()
            .clone();
        assert_eq!(last["role"], "tool");
        last["content"].as_str().unwrap().to_owned()
    };

    // A small result goes as it is.
    client.call(say("read the note")).await.unwrap();
    bot_says(&mut seen).await;
    assert_eq!(handed(&home.0), "read_note ok token=[hidden]");

    // 80 000 bytes of two-byte characters after the prefix are cut at 64 KiB.
    client.call(say("bulky")).await.unwrap();
    bot_says(&mut seen).await;
    let content = handed(&home.0);
    let prefix = "read_note ok token=[hidden]";
    let total = prefix.len() + 80_000;
    let (kept, note) = content.split_once("\n\n").unwrap();
    assert!(kept.starts_with(prefix), "{}", &kept[..40]);
    assert!(kept.len() <= 64 * 1024 && kept.len() > 64 * 1024 - 2);
    assert_eq!(
        note,
        format!(
            "[The result was cut here: {} more bytes were left out.]",
            total - kept.len()
        )
    );
}

fn git(dir: &Path, args: &[&str]) {
    let status = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}

#[tokio::test]
async fn a_session_shows_its_files_and_what_each_turn_changed() {
    let home = Home::new("worktree");
    let repo = home.0.join("proj");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.email", "t@example.com"]);
    git(&repo, &["config", "user.name", "t"]);
    write_file(&repo.join("src/call.rs"), "one\ntwo\n");
    write_file(&repo.join(".gitignore"), "target/\n");
    write_file(&repo.join("target/out"), "built\n");
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-qm", "start"]);
    write_file(&repo.join("notes.txt"), "before the turn\n");

    let cwd = repo.to_str().unwrap();
    let agent = |status: &str| {
        json!([{
            "agent": "claude", "agent_status": status, "workspace_id": "w1",
            "pane_id": "w1:p1", "terminal_id": "term_a", "cwd": cwd,
        }])
    };
    let agents = Arc::new(std::sync::Mutex::new(agent("idle")));
    let changed = start_herdr_with(&home.0, agents.clone());
    let addr = start_hub(&home.0).await;
    // A read-only device may look.
    let code = pair(&home.0, "tablet", false);
    let mut hub = Connection::connect(&addr, &code).await.unwrap();
    let session = online_session_id(&mut hub).await;

    let files = |path: &str| Command::Files {
        session: session.clone(),
        path: path.into(),
    };
    let ServerMessage::Files { entries, .. } = hub.call(files("")).await.unwrap() else {
        panic!("no listing");
    };
    let names: Vec<_> = entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["src", ".gitignore", "notes.txt"]);
    for outside in ["..", "/etc", "src/../.."] {
        let ServerMessage::Failed { message, .. } = hub.call(files(outside)).await.unwrap() else {
            panic!("`{outside}` was listed");
        };
        assert_eq!(
            message,
            format!("`{outside}` is not inside the session's folder")
        );
    }
    let read = Command::ReadFile {
        session: session.clone(),
        path: "src/call.rs".into(),
    };
    let ServerMessage::FileText { size, body, .. } = hub.call(read).await.unwrap() else {
        panic!("no text");
    };
    assert_eq!(size, 8);
    assert_eq!(
        body,
        mphant_protocol::FileBody::Text {
            text: "one\ntwo\n".into()
        }
    );

    // A turn: the agent goes to work, changes a file, and stops.
    *agents.lock().unwrap() = agent("working");
    changed.send(()).unwrap();
    let diff = |turn: Option<u32>| Command::Diff {
        session: session.clone(),
        turn,
    };
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let ServerMessage::Diff { turns, .. } = hub.call(diff(None)).await.unwrap() else {
            panic!("no diff");
        };
        if !turns.is_empty() {
            assert_eq!((turns[0].number, turns[0].files), (1, None));
            break;
        }
        assert!(tokio::time::Instant::now() < deadline, "no turn began");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    write_file(&repo.join("src/call.rs"), "one\n2\n");
    *agents.lock().unwrap() = agent("idle");
    changed.send(()).unwrap();
    let turn = loop {
        let ServerMessage::Diff { files, turns, .. } = hub.call(diff(None)).await.unwrap() else {
            panic!("no diff");
        };
        if turns[0].files.is_some() {
            // The working tree: the turn's change and the file from before.
            let paths: Vec<_> = files.iter().map(|f| f.path.as_str()).collect();
            assert_eq!(paths, ["notes.txt", "src/call.rs"]);
            break turns[0].clone();
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the turn did not end"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert_eq!(turn.files, Some(1));
    let ServerMessage::Diff { files, .. } = hub.call(diff(Some(1))).await.unwrap() else {
        panic!("no turn diff");
    };
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, "src/call.rs");
    assert_eq!((files[0].added, files[0].removed), (1, 1));
    assert_eq!(files[0].hunks[0].lines, [" one", "-two", "+2"]);
    let ServerMessage::Failed { message, .. } = hub.call(diff(Some(7))).await.unwrap() else {
        panic!("an unknown turn was shown");
    };
    assert_eq!(message, "no such turn");
}
