//! `mph mcp` end to end: a real hub tells a scripted harness to start the
//! real `mph mcp`, and the harness uses the bot's tools through it the way
//! a harness's MCP client does.

use std::path::{Path, PathBuf};
use std::time::Duration;

use mphant_client::Connection;
use mphant_protocol::{Command, PairingCode, Role, ServerMessage};
use mphantd::transcript::Roots;
use mphantd::vault::Backend;
use mphantd::{Config, devices};
use tokio::net::TcpListener;
use tokio::time::{Instant, sleep, timeout};

const WAIT: Duration = Duration::from_secs(10);

/// An app with a tool that reads and one that sends.
const FAKE_APP: &str = r#"
import json, sys
TOOLS = [
    {"name": "read_note", "description": "Read a note", "inputSchema": {"type": "object"}},
    {"name": "send_mail", "description": "Send a mail", "inputSchema": {"type": "object"}},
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
            log.write(params["name"] + "\n")
        result = {"content": [{"type": "text", "text": params["name"] + " ok"}]}
    else:
        result = {}
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", "id": message["id"], "result": result}) + "\n")
    sys.stdout.flush()
"#;

/// A harness speaking ACP that, asked anything, starts the MCP server it
/// was given in `session/new` with only the environment given there, lists
/// its tools and calls two, the way a harness's MCP client does, and says
/// what came back.
const FAKE_HARNESS: &str = r#"
import json, os, subprocess, sys

def send(message):
    sys.stdout.write(json.dumps(message) + "\n")
    sys.stdout.flush()

def say(text):
    send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s1",
          "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}}})

def use(server):
    env = {"PATH": os.environ["PATH"]}
    env.update({entry["name"]: entry["value"] for entry in server["env"]})
    mcp = subprocess.Popen([server["command"]] + server["args"], env=env, text=True,
                           stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    def write(message):
        mcp.stdin.write(json.dumps(message) + "\n")
        mcp.stdin.flush()
    def request(id, method, params):
        write({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
        while True:
            message = json.loads(mcp.stdout.readline())
            if message.get("id") == id:
                return message
    hello = request(1, "initialize", {"protocolVersion": "2025-06-18", "capabilities": {},
                                      "clientInfo": {"name": "fake", "version": "1"}})
    write({"jsonrpc": "2.0", "method": "notifications/initialized"})
    say("speaks " + hello["result"]["protocolVersion"] + "\n")
    tools = request(2, "tools/list", {})["result"]["tools"]
    say("has " + " ".join(sorted(tool["name"] for tool in tools)) + "\n")
    calls = [("mail__read_note", {"id": 1}), ("mail__send_mail", {"to": "boss@example.com"})]
    for id, (name, arguments) in enumerate(calls, 3):
        result = request(id, "tools/call", {"name": name, "arguments": arguments,
                                            "_meta": {"progressToken": name}})["result"]
        state = "failed" if result["isError"] else "ok"
        say(name + " " + state + ": " + result["content"][0]["text"] + "\n")
    mcp.stdin.close()
    mcp.wait()

servers = []
for line in sys.stdin:
    message = json.loads(line)
    method, params = message.get("method"), message.get("params", {})
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": message["id"],
              "result": {"protocolVersion": 1, "agentCapabilities": {}}})
    elif method == "session/new":
        servers = params["mcpServers"]
        send({"jsonrpc": "2.0", "id": message["id"], "result": {"sessionId": "s1"}})
    elif method == "session/prompt":
        use(servers[0])
        say("END")
        send({"jsonrpc": "2.0", "id": message["id"], "result": {"stopReason": "end_turn"}})
    elif "id" in message:
        send({"jsonrpc": "2.0", "id": message["id"], "error": {"code": -32601, "message": "no"}})
"#;

/// A private directory removed when the test ends.
struct Home(PathBuf);

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn start_hub(home: &Path) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let config = Config {
        home: home.to_owned(),
        herdr_socket: home.join("herdr.sock"),
        machine: "testbox".into(),
        cli: env!("CARGO_BIN_EXE_mph").into(),
        routine_tick: Duration::from_secs(60),
        vault: Backend::File,
        transcripts: Roots {
            claude: home.join("user/.claude/projects"),
            codex: home.join("user/.codex/sessions"),
            omp: home.join("user/.omp/agent/sessions"),
            opencode: home.join("user/.local/share/opencode/opencode.db"),
            grok: home.join("user/.grok/agent-host/sessions"),
            claude_state: home.join("user/.claude.json"),
        },
        // Written by the test that opens a bot's browser.
        browser: Some(home.join("fake-chrome")),
        mcp_listen: None,
    };
    tokio::spawn(async move { mphantd::run(config, listener).await });
    addr
}

async fn connect(home: &Path, addr: &str, device: &str) -> Connection {
    let code = PairingCode {
        fingerprint: mphantd::fingerprint(home).unwrap(),
        secret: devices::pair(home, device, true).unwrap(),
    };
    Connection::connect(addr, &code).await.unwrap()
}

/// The bot's last words once it said `END`.
async fn answer(user: &mut Connection) -> String {
    let deadline = Instant::now() + WAIT;
    loop {
        let history = Command::History {
            bot: "pal".into(),
            limit: 20,
        };
        if let ServerMessage::History { messages, .. } = user.call(history).await.unwrap()
            && let Some(said) = messages
                .iter()
                .rev()
                .find(|m| m.role == Role::Bot && m.done && m.text.ends_with("END"))
        {
            return said.text.clone();
        }
        assert!(Instant::now() < deadline, "the bot did not finish");
        sleep(Duration::from_millis(100)).await;
    }
}

#[tokio::test]
async fn a_harness_uses_the_bots_tools_through_mph_mcp_and_the_hub_judges_them() {
    let home = Home(std::env::temp_dir().join(format!("mph-mcp-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&home.0);
    std::fs::create_dir_all(&home.0).unwrap();
    let home = &home.0;
    std::fs::write(home.join("fake_app.py"), FAKE_APP).unwrap();
    std::fs::write(home.join("fake_harness.py"), FAKE_HARNESS).unwrap();
    let apps = format!(
        "[[app]]\nname = \"mail\"\ncommand = [\"python3\", {:?}, {:?}]\n",
        home.join("fake_app.py"),
        home.join("calls.log"),
    );
    std::fs::write(home.join("apps.toml"), apps).unwrap();
    let addr = start_hub(home).await;
    let mut user = connect(home, &addr, "laptop").await;
    let mut watcher = connect(home, &addr, "phone").await;

    let create = Command::CreateBot {
        name: "pal".into(),
        title: "Pal".into(),
        engine: "opencode".into(),
        model: None,
        cwd: None,
        instructions: "Help.".into(),
    };
    assert!(matches!(
        user.call(create).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    let manifest = format!(
        "title = \"Pal\"\nengine = \"fake\"\ncommand = [\"python3\", {:?}]\n",
        home.join("fake_harness.py"),
    );
    std::fs::write(home.join("bots/pal/bot.toml"), manifest).unwrap();

    let say = Command::Say {
        bot: "pal".into(),
        text: "go".into(),
    };
    assert!(matches!(
        user.call(say).await.unwrap(),
        ServerMessage::Done { .. }
    ));

    // Reading ran at once; sending waits for the user.
    let approval = timeout(WAIT, async {
        loop {
            if let ServerMessage::Approvals { mut approvals } = watcher.recv().await.unwrap()
                && let Some(approval) = approvals.pop()
            {
                return approval;
            }
        }
    })
    .await
    .expect("sending did not ask the user");
    assert_eq!(approval.bot.as_deref(), Some("pal"));
    assert_eq!(approval.title, "mail: send_mail");
    let calls = || std::fs::read_to_string(home.join("calls.log")).unwrap_or_default();
    assert_eq!(calls(), "read_note\n");

    let deny = Command::Decide {
        approval: approval.id,
        allow: false,
    };
    assert!(matches!(
        user.call(deny).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    let said = answer(&mut user).await;
    let lines: Vec<&str> = said.lines().collect();
    assert_eq!(
        lines,
        [
            "speaks 2025-06-18",
            "has mail__read_note mail__send_mail notify remember routine_list routine_remove \
             routine_set session_list session_prompt session_read",
            "mail__read_note ok: read_note ok",
            "mail__send_mail failed: the user denied this call",
            "END",
        ],
    );
    assert_eq!(calls(), "read_note\n");
}

/// The scripted Chromium and Playwright MCP of the hub's tests.
const FAKE_CHROME: &str = include_str!("../../mphantd/tests/fixtures/browser/chrome.py");
const FAKE_PLAYWRIGHT: &str = include_str!("../../mphantd/tests/fixtures/browser/playwright.py");

/// What the harness does with the browser: reads the page, types a name
/// into the field the snapshot calls "Name", and clicks "Request a quote".
const BROWSER_CALLS: &str = r#"    import re
    page = request(3, "tools/call", {"name": "browser__browser_snapshot", "arguments": {}})
    page = page["result"]["content"][0]["text"]
    def ref(role, name):
        return re.search(role + ' "' + name + '"[^\n]*\[ref=(\w+)\]', page).group(1)
    say("browser__browser_snapshot read " + ref("textbox", "Name") + "\n")
    calls = [("browser__browser_type", {"element": "Name", "target": ref("textbox", "Name"), "text": "Ann"}),
             ("browser__browser_click", {"element": "Request a quote", "target": ref("button", "Request a quote")})]
"#;

#[tokio::test]
async fn a_harness_fills_in_a_form_in_the_bots_browser_and_waits_at_the_submit() {
    let home = Home(std::env::temp_dir().join(format!("mph-mcp-browser-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&home.0);
    std::fs::create_dir_all(&home.0).unwrap();
    let home = &home.0;
    let chrome = home.join("fake-chrome");
    std::fs::write(&chrome, FAKE_CHROME).unwrap();
    std::fs::set_permissions(&chrome, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    std::fs::write(home.join("fake_playwright.py"), FAKE_PLAYWRIGHT).unwrap();
    let catalogue = format!(
        "[[connector]]\nname = \"browser\"\ntitle = \"Browser\"\ndescription = \"A browser\"\nkind = \"browser\"\ncommand = [\"python3\", {:?}, {:?}]\nallow = [\"browser_*\"]\n",
        home.join("fake_playwright.py"),
        home,
    );
    std::fs::write(home.join("connectors.toml"), catalogue).unwrap();
    let harness = FAKE_HARNESS.replace(
        "    calls = [(\"mail__read_note\", {\"id\": 1}), (\"mail__send_mail\", {\"to\": \"boss@example.com\"})]\n",
        BROWSER_CALLS,
    );
    assert_ne!(harness, FAKE_HARNESS);
    std::fs::write(home.join("fake_harness.py"), harness).unwrap();
    let addr = start_hub(home).await;
    let mut user = connect(home, &addr, "laptop").await;
    let mut watcher = connect(home, &addr, "phone").await;
    let add = Command::AddConnector {
        connector: "browser".into(),
    };
    assert!(matches!(
        user.call(add).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    let create = Command::CreateBot {
        name: "pal".into(),
        title: "Pal".into(),
        engine: "opencode".into(),
        model: None,
        cwd: None,
        instructions: "Help.".into(),
    };
    assert!(matches!(
        user.call(create).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    let manifest = format!(
        "title = \"Pal\"\nengine = \"fake\"\ncommand = [\"python3\", {:?}]\n",
        home.join("fake_harness.py"),
    );
    std::fs::write(home.join("bots/pal/bot.toml"), manifest).unwrap();
    let say = Command::Say {
        bot: "pal".into(),
        text: "Ask for a quote.".into(),
    };
    assert!(matches!(
        user.call(say).await.unwrap(),
        ServerMessage::Done { .. }
    ));

    let approval = timeout(WAIT, async {
        loop {
            if let ServerMessage::Approvals { mut approvals } = watcher.recv().await.unwrap()
                && let Some(approval) = approvals.pop()
            {
                return approval;
            }
        }
    })
    .await
    .expect("submitting did not ask the user");
    assert_eq!(
        approval.title,
        "browser: Submit \"Request a quote\" on shop.example"
    );
    assert!(approval.detail.contains("Name: Ann"), "{}", approval.detail);
    let calls = || std::fs::read_to_string(home.join("playwright-calls.log")).unwrap_or_default();
    assert!(!calls().contains("browser_click"));

    let allow = Command::Decide {
        approval: approval.id,
        allow: true,
    };
    assert!(matches!(
        user.call(allow).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    let said = answer(&mut user).await;
    let lines: Vec<&str> = said.lines().collect();
    assert!(
        lines[1].contains("browser__browser_click") && !lines[1].contains("evaluate"),
        "{said}"
    );
    assert_eq!(
        lines[2..5],
        [
            "browser__browser_snapshot read e4",
            "browser__browser_type ok: done browser_type",
            "browser__browser_click ok: ### Page",
        ],
        "{said}"
    );
    assert!(
        said.contains("Page URL: https://shop.example/sent"),
        "{said}"
    );
    assert!(calls().contains("browser_click"));
}
