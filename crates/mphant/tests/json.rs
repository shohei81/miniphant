//! `--json` of `mph sessions`, `mph inbox`, `mph read`, `mph bots`,
//! `mph notify`, `mph notices` and `mph approvals`: a real hub, a scripted
//! herdr, the real `mph`, and the same shapes `mph status --json` prints.

use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::{Command as Process, Output, Stdio};
use std::time::Duration;

use mphant_client::Connection;
use mphant_protocol::{Command, PairingCode, PairingLink, ServerMessage, Session};
use mphantd::transcript::Roots;
use mphantd::vault::Backend;
use mphantd::{Config, devices};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, UnixListener};
use tokio::time::timeout;

const WAIT: Duration = Duration::from_secs(10);

/// An app whose one tool sends, so calling it waits for the user.
const FAKE_APP: &str = r#"
import json, sys
for line in sys.stdin:
    message = json.loads(line)
    if "id" not in message:
        continue
    method = message.get("method")
    if method == "initialize":
        result = {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}},
                  "serverInfo": {"name": "fake", "version": "1"}}
    elif method == "tools/list":
        result = {"tools": [{"name": "send_mail", "description": "Send a mail",
                             "inputSchema": {"type": "object"}}]}
    elif method == "tools/call":
        result = {"content": [{"type": "text", "text": "sent"}]}
    else:
        result = {}
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", "id": message["id"], "result": result}) + "\n")
    sys.stdout.flush()
"#;

/// A private directory removed when the test ends, with a hub's home and a
/// device's.
struct Home(PathBuf);

impl Home {
    fn new(test: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("mph-json-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("hub")).unwrap();
        std::fs::create_dir_all(dir.join("client")).unwrap();
        Self(dir)
    }

    fn hub(&self) -> PathBuf {
        self.0.join("hub")
    }

    fn command(&self, args: &[&str]) -> Process {
        let mut mph = Process::new(env!("CARGO_BIN_EXE_mph"));
        mph.args(args)
            .env("MPHANT_HOME", self.0.join("client"))
            .env("HOME", &self.0)
            .env("CARGO_HOME", real_home_dir("CARGO_HOME", ".cargo"))
            .env("RUSTUP_HOME", real_home_dir("RUSTUP_HOME", ".rustup"))
            .env("HERDR_SOCKET_PATH", self.0.join("herdr.sock"))
            .stdin(Stdio::null());
        mph
    }

    fn mph(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    /// What `args` print on standard error, after checking they failed
    /// with exit code 1 and printed nothing else.
    fn failed(&self, args: &[&str]) -> String {
        let out = self.mph(args);
        assert_eq!(out.status.code(), Some(1), "{args:?}: {out:?}");
        assert!(out.stdout.is_empty(), "{args:?}: {out:?}");
        String::from_utf8(out.stderr).unwrap()
    }

    /// The one JSON value `args` print, after checking they succeeded.
    fn json(&self, args: &[&str]) -> Value {
        let out = self.mph(args);
        assert!(out.status.success(), "{args:?}: {out:?}");
        let text = String::from_utf8(out.stdout).unwrap();
        assert_eq!(
            text.lines().count(),
            1,
            "{args:?} printed more than one line: {text}"
        );
        serde_json::from_str(&text).unwrap()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A toolchain home as resolved before a test's `HOME` replaces it.
fn real_home_dir(var: &str, default: &str) -> PathBuf {
    std::env::var_os(var)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap()).join(default))
}

/// Starts a hub whose herdr socket is in its own home, and logs the device
/// in. Returns the hub's address and the pairing code.
async fn start_hub(home: &Home) -> (String, PairingCode) {
    let hub = home.hub();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let config = Config {
        home: hub.clone(),
        herdr_socket: hub.join("herdr.sock"),
        machine: "testbox".into(),
        cli: env!("CARGO_BIN_EXE_mph").into(),
        routine_tick: Duration::from_secs(60),
        vault: Backend::File,
        transcripts: Roots {
            claude: hub.join("user/.claude/projects"),
            codex: hub.join("user/.codex/sessions"),
            omp: hub.join("user/.omp/agent/sessions"),
            opencode: hub.join("user/.local/share/opencode/opencode.db"),
            grok: hub.join("user/.grok/agent-host/sessions"),
            claude_state: hub.join("user/.claude.json"),
        },
        browser: None,
        mcp_listen: None,
    };
    tokio::spawn(async move { mphantd::run(config, listener).await });
    let code = PairingCode {
        fingerprint: mphantd::fingerprint(&hub).unwrap(),
        secret: devices::pair(&hub, "laptop", true).unwrap(),
    };
    let link = PairingLink {
        addr: addr.clone(),
        relay: None,
        code: code.clone(),
    };
    std::fs::write(home.0.join("client/login"), link.to_string()).unwrap();
    (addr, code)
}

/// What the scripted herdr shows of the waiting agent's terminal.
const SCREEN: &str = "Edit src/lib.rs?\n  1. Yes\n  2. No\n\n";

/// Answers like herdr with two agents in one workspace: one waiting for an
/// answer, one working. The waiting one's terminal reads as [`SCREEN`]; the
/// working one's cannot be read. Event subscriptions stay open and hear
/// nothing.
fn start_herdr(socket: &Path) {
    let listener = UnixListener::bind(socket).unwrap();
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let mut stream = BufReader::new(stream);
                let mut line = String::new();
                stream.read_line(&mut line).await.unwrap();
                let request: Value = serde_json::from_str(&line).unwrap();
                let result = match request["method"].as_str().unwrap() {
                    "events.subscribe" => json!({ "type": "subscription_started" }),
                    "session.snapshot" => json!({ "snapshot": {
                        "workspaces": [{ "workspace_id": "w1", "label": "api" }],
                        "agents": [
                            {
                                "agent": "codex", "agent_status": "blocked",
                                "workspace_id": "w1", "pane_id": "w1:p1",
                                "terminal_id": "term_a",
                                "terminal_title_stripped": "fix tests", "cwd": "/src",
                            },
                            {
                                "agent": "claude", "agent_status": "working",
                                "workspace_id": "w1", "pane_id": "w1:p2",
                                "terminal_id": "term_b", "cwd": "/docs",
                            },
                        ],
                    }}),
                    "agent.read" if request["params"]["target"] == "w1:p1" => {
                        json!({ "read": { "text": SCREEN } })
                    }
                    "agent.read" => Value::Null,
                    _ => json!({ "type": "ok" }),
                };
                let reply = if result.is_null() {
                    json!({ "id": request["id"], "error": {
                        "code": "pane_not_found", "message": "the pane is gone",
                    }})
                } else {
                    json!({ "id": request["id"], "result": result })
                };
                let stream = stream.get_mut();
                stream
                    .write_all(format!("{reply}\n").as_bytes())
                    .await
                    .unwrap();
                if request["method"] == "events.subscribe" {
                    std::future::pending::<()>().await;
                }
            });
        }
    });
}

async fn online_sessions(hub: &mut Connection) -> Vec<Session> {
    timeout(WAIT, async {
        loop {
            if let ServerMessage::Sessions {
                online: true,
                sessions,
                ..
            } = hub.recv().await.unwrap()
                && !sessions.is_empty()
            {
                return sessions;
            }
        }
    })
    .await
    .expect("the hub never saw herdr's sessions")
}

#[tokio::test(flavor = "multi_thread")]
async fn an_empty_hub_lists_nothing_as_json() {
    let home = Home::new("empty");
    start_hub(&home).await;

    assert_eq!(
        home.json(&["sessions", "--json"]),
        json!({ "machine": "testbox", "herdr": false, "sessions": [] }),
    );
    assert_eq!(home.json(&["bots", "--json"]), json!({ "bots": [] }));
    assert_eq!(
        home.json(&["approvals", "--json"]),
        json!({ "approvals": [] })
    );
    let summary = home.json(&["status", "--json"]);
    assert_eq!(summary["waiting"], json!([]));
    assert_eq!(summary["approvals"], json!([]));
    assert_eq!(
        home.json(&["inbox", "--json"]),
        json!({ "machine": "testbox", "herdr": false, "waiting": [] }),
    );

    // No session to read is a failure, not an empty answer.
    let said = home.failed(&["read", "w1:p1", "--json"]);
    assert!(said.starts_with("mph: no session at `w1:p1`"), "{said}");

    // A misuse is still one, with a hub to ask.
    for args in [
        &["bots", "--json", "now"][..],
        &["inbox", "--json", "now"],
        &["read", "w1:p1", "--json", "--json"],
        &["notify", "--json"],
        &["notices", "--json", "--watch"],
    ] {
        let misused = home.mph(args);
        assert_eq!(misused.status.code(), Some(2), "{args:?}: {misused:?}");
        assert!(misused.stdout.is_empty(), "{args:?}: {misused:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn notify_prints_the_notice_that_notices_streams() {
    let home = Home::new("notices");
    let (addr, code) = start_hub(&home).await;

    // A device that hears notices, as a check on what `mph` says.
    let mut device = Connection::connect(&addr, &code).await.unwrap();
    let sent = home.json(&["notify", "--json", "Build", "done", "in", "4m"]);
    let heard = timeout(WAIT, async {
        loop {
            if let ServerMessage::Notice { id, .. } = device.recv().await.unwrap() {
                return id;
            }
        }
    })
    .await
    .expect("the notice did not reach the device");
    assert_ne!(heard, 0);
    assert_eq!(
        sent,
        json!({ "notice": { "id": heard, "bot": null, "title": "Build", "body": "done in 4m" } }),
    );

    // The hub refuses an empty title: nothing printed, exit 1.
    let said = home.failed(&["notify", "--json", " "]);
    assert!(said.starts_with("mph: a notice title"), "{said}");

    // `notices --json` goes on, one object per line.
    let mut watching = home
        .command(&["notices", "--json"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let (lines, mut heard) = tokio::sync::mpsc::unbounded_channel();
    let stdout = watching.stdout.take().unwrap();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(stdout).lines() {
            if lines.send(line.unwrap()).is_err() {
                return;
            }
        }
    });
    // `mph notices` hears only what comes after it connects, so notify
    // until it has heard twice.
    let mut printed = Vec::new();
    let mut count = 0;
    timeout(WAIT, async {
        while printed.len() < 2 {
            count += 1;
            let notify = Command::Notify {
                title: format!("Tick {count}"),
                body: "on time".into(),
            };
            let done = device.call(notify).await.unwrap();
            assert!(matches!(done, ServerMessage::Done { .. }), "{done:?}");
            if let Ok(Some(line)) = timeout(Duration::from_millis(200), heard.recv()).await {
                printed.push(line);
            }
        }
    })
    .await
    .expect("`mph notices --json` printed nothing");
    // Stops the `mph` this test started, by its own pid.
    watching.kill().unwrap();
    watching.wait().unwrap();
    let mut ids = Vec::new();
    for line in &printed {
        let notice: Value = serde_json::from_str(line).unwrap();
        let id = notice["notice"]["id"].as_u64().unwrap();
        let title = notice["notice"]["title"].as_str().unwrap();
        assert!(title.starts_with("Tick "), "{line}");
        assert_eq!(
            notice,
            json!({ "notice": { "id": id, "bot": null, "title": title, "body": "on time" } }),
        );
        ids.push(id);
    }
    assert!(ids[0] < ids[1], "{printed:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn notify_prints_its_own_notice_among_others_with_the_same_words() {
    let home = Home::new("samewords");
    let (addr, _) = start_hub(&home).await;
    let phone = PairingCode {
        fingerprint: mphantd::fingerprint(&home.hub()).unwrap(),
        secret: devices::pair(&home.hub(), "phone", true).unwrap(),
    };
    let mut other = Connection::connect(&addr, &phone).await.unwrap();
    let notify = || Command::Notify {
        title: "Backup".into(),
        body: "done".into(),
    };
    async fn shown(device: &mut Connection, notice: Command) -> u64 {
        match device.call(notice).await.unwrap() {
            ServerMessage::Done {
                notice: Some(id), ..
            } => id,
            answer => panic!("the answer names no notice: {answer:?}"),
        }
    }

    // Another device shows notices with the same words before, while and
    // after `mph` shows its own: at most 400, fewer than the hub lets a
    // device fall behind by, so `mph` keeps its connection however slowly
    // it reads.
    let first = shown(&mut other, notify()).await;
    let (stop, mut stopped) = tokio::sync::watch::channel(false);
    let showing = tokio::spawn(async move {
        let mut ids = vec![first];
        while !*stopped.borrow() && ids.len() < 400 {
            ids.push(shown(&mut other, notify()).await);
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        stopped.wait_for(|stopped| *stopped).await.unwrap();
        ids.push(shown(&mut other, notify()).await);
        ids
    });
    let printed = home.json(&["notify", "--json", "Backup", "done"]);
    stop.send(true).unwrap();
    let others = showing.await.unwrap();

    // Ids count up, so the one the other device did not get is the one
    // `mph` showed.
    let (low, high) = (others[0], *others.last().unwrap());
    let mine: Vec<u64> = (low..=high).filter(|id| !others.contains(id)).collect();
    assert_eq!(mine.len(), 1, "{mine:?}");
    assert_eq!(
        printed,
        json!({ "notice": { "id": mine[0], "bot": null, "title": "Backup", "body": "done" } }),
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn sessions_bots_and_approvals_print_the_shapes_status_does() {
    let home = Home::new("full");
    let hub = home.hub();
    std::fs::write(hub.join("fake_app.py"), FAKE_APP).unwrap();
    let apps = format!(
        "[[app]]\nname = \"mail\"\ncommand = [\"python3\", {:?}]\n",
        hub.join("fake_app.py"),
    );
    std::fs::write(hub.join("apps.toml"), apps).unwrap();
    start_herdr(&hub.join("herdr.sock"));
    let (addr, code) = start_hub(&home).await;

    let mut user = Connection::connect(&addr, &code).await.unwrap();
    let sessions = online_sessions(&mut user).await;
    assert_eq!(sessions.len(), 2, "{sessions:?}");

    // Sessions: every one, each as status shows those that wait.
    let listed = home.json(&["sessions", "--json"]);
    assert_eq!(listed["machine"], "testbox");
    assert_eq!(listed["herdr"], true);
    let expected: Vec<Value> = sessions
        .iter()
        .map(|s| {
            json!({
                "session": s.pane_id,
                "agent": s.agent,
                "workspace": s.workspace,
                "title": s.title,
                "status": s.status,
                "cwd": s.cwd,
            })
        })
        .collect();
    assert_eq!(listed["sessions"], json!(expected));
    let waiting = &listed["sessions"][0];
    assert_eq!(waiting["session"], "w1:p1");
    assert_eq!(waiting["agent"], "codex");
    assert_eq!(waiting["status"], "blocked");
    assert_eq!(waiting["cwd"], "/src");
    assert_eq!(listed["sessions"][1]["session"], "w1:p2");

    // A screen is the session with the end of its terminal.
    let mut screen = expected[0].clone();
    screen["screen"] = json!(SCREEN.trim_end());
    screen["error"] = Value::Null;
    assert_eq!(home.json(&["read", "w1:p1", "--json"]), screen);
    assert_eq!(home.json(&["read", "--json", "w1:p1", "3"]), screen);
    assert_eq!(
        home.json(&["inbox", "--json"]),
        json!({ "machine": "testbox", "herdr": true, "waiting": [screen] }),
    );
    // One that cannot be read fails, as it does without --json.
    let said = home.failed(&["read", "w1:p2", "--json"]);
    assert!(said.contains("the pane is gone"), "{said}");

    // A bot with a routine.
    let create = Command::CreateBot {
        name: "pal".into(),
        title: "Pal".into(),
        engine: "opencode".into(),
        model: Some("small".into()),
        cwd: None,
        instructions: "Help.".into(),
    };
    let made = user.call(create).await.unwrap();
    assert!(matches!(made, ServerMessage::Done { .. }), "{made:?}");
    let routine = home.mph(&[
        "routine", "add", "pal", "mail", "--every", "30m", "--report", "Check", "the", "mail",
    ]);
    assert!(routine.status.success(), "{routine:?}");
    assert_eq!(
        home.json(&["bots", "--json"]),
        json!({ "bots": [{
            "name": "pal",
            "title": "Pal",
            "engine": "opencode",
            "model": "small",
            "cwd": null,
            "busy": false,
            "routines": [{
                "name": "mail",
                "schedule": "every 30m",
                "what": "Check the mail",
                "report": true,
            }],
        }]}),
    );

    // A device's call that sends waits for the user.
    let mut caller = Connection::connect(&addr, &code).await.unwrap();
    let send = Command::AppCall {
        app: "mail".into(),
        tool: "send_mail".into(),
        arguments: r#"{"to": "boss@example.com"}"#.into(),
    };
    let sending = tokio::spawn(async move { caller.call(send).await });
    let approval = timeout(WAIT, async {
        loop {
            if let ServerMessage::Approvals { mut approvals } = user.recv().await.unwrap()
                && let Some(approval) = approvals.pop()
            {
                return approval;
            }
        }
    })
    .await
    .expect("sending did not ask the user");
    let listed = home.json(&["approvals", "--json"]);
    assert_eq!(
        listed,
        json!({ "approvals": [{
            "id": approval.id,
            "bot": null,
            "title": "mail: send_mail",
            "detail": approval.detail,
        }]}),
    );

    // The summary prints the same objects.
    let summary = home.json(&["status", "--json"]);
    assert_eq!(summary["approvals"], listed["approvals"]);
    assert_eq!(summary["waiting"], json!([expected[0]]));
    assert_eq!(summary["sessions"], 2);
    assert_eq!(summary["bots"], 1);
    assert_eq!(summary["needs_you"], true);

    // The text listings still read as before.
    let text = home.mph(&["approvals"]);
    assert!(
        String::from_utf8_lossy(&text.stdout)
            .starts_with(&format!("#{}  a device: mail: send_mail\n", approval.id)),
        "{text:?}"
    );

    let deny = Command::Decide {
        approval: approval.id,
        allow: false,
    };
    assert!(matches!(
        user.call(deny).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    let denied = timeout(WAIT, sending).await.unwrap().unwrap().unwrap();
    assert!(matches!(denied, ServerMessage::Failed { .. }), "{denied:?}");
    assert_eq!(
        home.json(&["approvals", "--json"]),
        json!({ "approvals": [] })
    );
}
