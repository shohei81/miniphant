//! What the hub tests share: test homes, the hub and its pairing, the
//! scripted herdr, the recording observer and the fake engines.

use super::*;

pub(crate) const WAIT: Duration = Duration::from_secs(5);
/// For what a machine busy with other work may take long over, such as a
/// client backing off between attempts. A wait ends as soon as what it
/// waits for is seen, so only a failure waits this out.
pub(crate) const LONG_WAIT: Duration = Duration::from_secs(60);

/// A private directory removed when the test ends.
pub(crate) struct Home(pub(crate) PathBuf);

impl Home {
    pub(crate) fn new(test: &str) -> Self {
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

pub(crate) fn config(home: &Path) -> Config {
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
            grok: home.join("user/.grok/agent-host/sessions"),
            claude_state: home.join("user/.claude.json"),
        },
        // Written by the tests that open a bot's browser.
        browser: Some(home.join("fake-chrome")),
        mcp_listen: None,
    }
}

/// Starts a hub and returns its address.
pub(crate) async fn start_hub(home: &Path) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let config = config(home);
    tokio::spawn(async move { mphantd::run(config, listener).await });
    addr
}

/// A link to the hub at `addr` without a relay.
pub(crate) fn direct(addr: String, code: PairingCode) -> PairingLink {
    PairingLink {
        addr,
        relay: None,
        code,
    }
}

pub(crate) fn pair(home: &Path, name: &str, control: bool) -> PairingCode {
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
pub(crate) fn start_herdr(home: &Path) -> mpsc::UnboundedReceiver<Value> {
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

pub(crate) fn write_file(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

pub(crate) fn append(path: &Path, text: &str) {
    let mut file = std::fs::OpenOptions::new().append(true).open(path).unwrap();
    std::io::Write::write_all(&mut file, text.as_bytes()).unwrap();
}

pub(crate) fn agent(terminal: &str, harness: &str, status: &str, session: Value) -> Value {
    json!({
        "agent": harness, "agent_status": status, "workspace_id": "w1",
        "pane_id": format!("w1:{terminal}"), "terminal_id": terminal, "cwd": "/work/proj",
        "agent_session": session,
    })
}

pub(crate) async fn online_sessions(hub: &mut Connection) -> Vec<Session> {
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

pub(crate) async fn online_session_id(hub: &mut Connection) -> String {
    online_sessions(hub).await.remove(0).id
}

/// Forwards everything a [`Client`] reports.
pub(crate) struct Recorder(pub(crate) mpsc::UnboundedSender<Seen>);

#[derive(Debug)]
pub(crate) enum Seen {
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

pub(crate) async fn wait_for(
    seen: &mut mpsc::UnboundedReceiver<Seen>,
    wanted: impl Fn(&Seen) -> bool,
) {
    loop {
        let next = timeout(WAIT, seen.recv()).await.unwrap().unwrap();
        if wanted(&next) {
            return;
        }
    }
}

pub(crate) async fn observed(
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

pub(crate) async fn refusal(client: &Client, command: Command) -> String {
    match client.call(command).await.unwrap() {
        ServerMessage::Failed { message, .. } => message,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

pub(crate) fn create_bot(name: &str, engine: &str, cwd: Option<&str>) -> Command {
    Command::CreateBot {
        name: name.into(),
        title: "Mail bot".into(),
        engine: engine.into(),
        model: None,
        cwd: cwd.map(str::to_owned),
        instructions: "Sort my inbox.".into(),
    }
}

/// An MCP server with four tools that logs every call it receives and
/// answers with the secret it was started with.
pub(crate) const FAKE_APP: &str = r#"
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
pub(crate) fn install_app(home: &Path) {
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
pub(crate) fn app_calls(home: &Path) -> String {
    std::fs::read_to_string(home.join("calls.log")).unwrap_or_default()
}

pub(crate) fn app_call(tool: &str, arguments: &str) -> Command {
    Command::AppCall {
        app: "mail".into(),
        tool: tool.into(),
        arguments: arguments.into(),
    }
}

pub(crate) async fn waiting_approval(seen: &mut mpsc::UnboundedReceiver<Seen>) -> Approval {
    loop {
        if let Seen::Approvals(mut approvals) = timeout(WAIT, seen.recv()).await.unwrap().unwrap()
            && let Some(approval) = approvals.pop()
        {
            return approval;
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
pub(crate) const FAKE_AGENT: &str = r#"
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
pub(crate) async fn create_fake_bot(client: &Client, home: &Path) {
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
pub(crate) fn point_at_fake_agent(home: &Path, extra: &str) {
    point_at_fake_agent_as(home, "fake", extra);
}

/// Makes the fake harness the bot's engine under the name `engine`.
pub(crate) fn point_at_fake_agent_as(home: &Path, engine: &str, extra: &str) {
    let manifest = format!(
        "title = \"Pal\"\nengine = {engine:?}\ncommand = [\"python3\", {:?}, {:?}, {extra:?}]\n",
        home.join("fake_agent.py"),
        home.join("agent.log"),
    );
    std::fs::write(home.join("bots/pal/bot.toml"), manifest).unwrap();
}

/// Makes the fake harness the bot's engine, declared to ask before acting
/// in its mode `careful`.
pub(crate) fn point_at_careful_fake_agent(home: &Path, extra: &str) {
    point_at_fake_agent(home, extra);
    let path = home.join("bots/pal/bot.toml");
    let manifest = std::fs::read_to_string(&path).unwrap();
    std::fs::write(path, manifest + "asking_mode = \"careful\"\n").unwrap();
}

/// What the fake harness was asked, one entry per request.
pub(crate) fn agent_log(home: &Path) -> Vec<Vec<String>> {
    std::fs::read_to_string(home.join("agent.log"))
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

pub(crate) fn say(text: &str) -> Command {
    Command::Say {
        bot: "pal".into(),
        text: text.into(),
    }
}

/// Everything the bot shows until it has answered, as `role: text` lines
/// for all but its own words.
pub(crate) async fn bot_says(seen: &mut mpsc::UnboundedReceiver<Seen>) -> Vec<String> {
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
pub(crate) async fn last_problem(client: &Client) -> (ChatMessage, Problem) {
    let last = history(client).await.pop().unwrap();
    assert_eq!(last.role, Role::Problem, "{last:?}");
    let problem = last.problem.clone().expect("the problem has a kind");
    (last, problem)
}

pub(crate) async fn details(client: &Client, problem: Option<u64>) -> String {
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
pub(crate) async fn retry(client: &Client, problem: Option<u64>) -> u64 {
    let again = Command::Retry {
        bot: "pal".into(),
        problem,
    };
    match client.call(again).await.unwrap() {
        ServerMessage::Retrying { seq, .. } => seq,
        other => panic!("expected a retry, got {other:?}"),
    }
}

pub(crate) async fn history(client: &Client) -> Vec<ChatMessage> {
    let history = Command::History {
        bot: "pal".into(),
        limit: 100,
    };
    match client.call(history).await.unwrap() {
        ServerMessage::History { messages, .. } => messages,
        other => panic!("expected the conversation, got {other:?}"),
    }
}

/// A model provider with OpenAI's streaming chat completions. It logs each
/// request and answers by keyword, calling a tool where the words ask for it.
/// The model `thinker` reasons apart from its answers the way DeepSeek does,
/// and like it refuses a conversation that comes back without the reasoning.
/// Other words make it fail the ways providers do; "flaky" and "wobbly" fail
/// only the first time they are said.
pub(crate) const FAKE_PROVIDER: &str = r#"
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
pub(crate) async fn fake_provider(home: &Path) -> (tokio::process::Child, String) {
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
pub(crate) async fn create_model_bot(client: &Client, home: &Path) -> tokio::process::Child {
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
pub(crate) fn provider_log(home: &Path) -> Vec<Value> {
    std::fs::read_to_string(home.join("provider.log"))
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

/// What the model provider was last asked: the model, and its messages.
pub(crate) fn last_request(home: &Path) -> (String, Vec<(String, String)>) {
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

pub(crate) fn text(reply: ServerMessage) -> String {
    match reply {
        ServerMessage::Text { text, .. } => text,
        other => panic!("expected text, got {other:?}"),
    }
}

pub(crate) async fn import(
    client: &Client,
    file: &Path,
    choices: ImportChoices,
) -> Result<Imported, TransferError> {
    let mut hub = client;
    mphant_client::import_bot(&mut hub, file, choices, &mut |_, _| {}).await
}

/// The start of a Python script that writes a zip archive the way no
/// honest exporter would. `add` takes a name, the content and, for an entry
/// that claims to be something else than a file, its Unix mode.
pub(crate) const ZIP_MAKER: &str = r#"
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

/// Says where every connector stands, by name.
pub(crate) async fn connectors(client: &Client) -> Vec<Connector> {
    match client.call(Command::Connectors).await.unwrap() {
        ServerMessage::Connectors { connectors, .. } => connectors,
        other => panic!("connectors were not listed: {other:?}"),
    }
}

pub(crate) async fn connector(client: &Client, name: &str) -> Connector {
    connectors(client)
        .await
        .into_iter()
        .find(|c| c.name == name)
        .unwrap()
}

/// The vault's file, and the stand-ins' own scripts and logs.
pub(crate) fn is_test_own(path: &Path) -> bool {
    let name = path.file_name().unwrap().to_string_lossy();
    name == "vault-secrets.json" || name.starts_with("fake_") || name.ends_with(".log")
}

/// Every file under `dir` that holds `planted`, except the vault's and the
/// stand-ins' own.
pub(crate) fn files_holding(dir: &Path, planted: &str) -> Vec<PathBuf> {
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

pub(crate) fn service_log(home: &Path) -> Vec<Value> {
    std::fs::read_to_string(home.join("service.log"))
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

pub(crate) async fn roles(client: &Client) -> Vec<mphant_protocol::BotRole> {
    match client.call(Command::Roles).await.unwrap() {
        ServerMessage::Roles { roles, .. } => roles,
        other => panic!("expected roles, got {other:?}"),
    }
}
