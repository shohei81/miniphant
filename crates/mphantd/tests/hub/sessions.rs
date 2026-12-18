//! herdr sessions: reading them as chats, driving them, opening new ones,
//! usage, and what each turn changed.

use super::*;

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
async fn usage_is_read_from_what_the_engines_recorded() {
    use std::io::Write;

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
    let ServerMessage::Usage { engines: next, .. } = hub.call(Command::Usage).await.unwrap() else {
        panic!("no usage");
    };
    assert_eq!(next, engines);

    // A newer reading wins even when a block boundary splits its record.
    let reading = json!({"timestamp": "2026-12-11T07:00:00Z", "payload": {
        "rate_limits": {"primary": {"used_percent": 42, "window_minutes": 300}}
    }});
    writeln!(file, "{reading}").unwrap();
    writeln!(file, "{}", " ".repeat((1 << 20) - 64)).unwrap();
    let ServerMessage::Usage { engines, .. } = hub.call(Command::Usage).await.unwrap() else {
        panic!("no usage");
    };
    assert_eq!(engines[1].windows[0].used_percent, 42);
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
