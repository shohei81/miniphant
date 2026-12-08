//! End-to-end tests: a real hub on a loopback port, a real client, and a
//! scripted stand-in for herdr.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use mphant_client::{Client, Connection, Error, Machine, Observer, Status};
use mphant_protocol::{Command, PairingCode, ServerMessage, Session};
use mphantd::{Config, devices};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, UnixListener};
use tokio::sync::mpsc;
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

/// Starts a hub and returns its address.
async fn start_hub(home: &Path) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let config = Config {
        home: home.to_owned(),
        herdr_socket: home.join("herdr.sock"),
        machine: "testbox".into(),
    };
    tokio::spawn(async move { mphantd::run(config, listener).await });
    addr
}

fn pair(home: &Path, name: &str, control: bool) -> PairingCode {
    PairingCode {
        fingerprint: mphantd::fingerprint(home).unwrap(),
        secret: devices::pair(home, name, control).unwrap(),
    }
}

/// Answers like herdr with one agent in one workspace, and forwards every
/// control request it receives.
fn start_herdr(home: &Path) -> mpsc::UnboundedReceiver<Value> {
    let listener = UnixListener::bind(home.join("herdr.sock")).unwrap();
    let (seen, requests) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let seen = seen.clone();
            tokio::spawn(async move {
                let mut stream = BufReader::new(stream);
                let mut line = String::new();
                stream.read_line(&mut line).await.unwrap();
                let request: Value = serde_json::from_str(&line).unwrap();
                let result = match request["method"].as_str().unwrap() {
                    "events.subscribe" => json!({ "type": "subscription_started" }),
                    "session.snapshot" => json!({ "snapshot": {
                        "workspaces": [{ "workspace_id": "w1", "label": "api" }],
                        "agents": [{
                            "agent": "codex", "agent_status": "blocked",
                            "workspace_id": "w1", "pane_id": "w1:p2",
                            "terminal_id": "term_a",
                            "terminal_title_stripped": "fix tests", "cwd": "/src",
                        }, {
                            // Still launching: herdr has not detected a harness yet.
                            "name": "helper", "agent_status": "unknown",
                            "workspace_id": "w1", "pane_id": "w1:p3",
                            "terminal_id": "term_b", "launch_pending": true,
                        }],
                    }}),
                    "agent.read" => {
                        seen.send(request.clone()).unwrap();
                        json!({ "read": { "text": "Allow? 1. Yes 2. No\n" } })
                    }
                    _ => {
                        seen.send(request.clone()).unwrap();
                        json!({ "type": "ok" })
                    }
                };
                let reply = json!({ "id": request["id"], "result": result });
                stream
                    .get_mut()
                    .write_all(format!("{reply}\n").as_bytes())
                    .await
                    .unwrap();
                // Keep event subscriptions open, as herdr does.
                let _ = stream.read_line(&mut line).await;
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

    let after = timeout(WAIT, hub.recv()).await.unwrap();
    assert!(matches!(after, Err(Error::Closed(_))), "{after:?}");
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
    let ServerMessage::Screen { text, .. } = hub.call(read).await.unwrap() else {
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
        ServerMessage::Screen { .. }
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
}

impl Observer for Recorder {
    fn status_changed(&self, status: Status) {
        let _ = self.0.send(Seen::Status(status));
    }

    fn machine_changed(&self, machine: Machine) {
        let _ = self.0.send(Seen::Machine(machine));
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

    let config = Config {
        home: home.0.clone(),
        herdr_socket: home.0.join("herdr.sock"),
        machine: "testbox".into(),
    };
    let listener = TcpListener::bind(addr).await.unwrap();
    tokio::spawn(async move { mphantd::run(config, listener).await });

    wait_for(&mut seen, |s| matches!(s, Seen::Status(Status::Connected))).await;
    wait_for(&mut seen, |s| matches!(s, Seen::Machine(m) if m.name == "testbox")).await;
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
