//! `mph status`: a real hub, the real `mph`, and a request that waits for
//! the user.

use std::path::{Path, PathBuf};
use std::process::{Command as Process, Output};
use std::time::Duration;

use mphant_client::Connection;
use mphant_protocol::{Command, PairingCode, PairingLink, ServerMessage};
use mphantd::transcript::Roots;
use mphantd::vault::Backend;
use mphantd::{Config, devices};
use tokio::net::TcpListener;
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
        browser: None,
        mcp_listen: None,
    };
    tokio::spawn(async move { mphantd::run(config, listener).await });
    addr
}

#[tokio::test(flavor = "multi_thread")]
async fn status_shows_the_hub_and_what_waits_with_the_commands_that_answer() {
    let home = Home(std::env::temp_dir().join(format!("mph-status-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&home.0);
    let hub_home = home.0.join("hub");
    let client = home.0.join("client");
    std::fs::create_dir_all(&hub_home).unwrap();
    std::fs::create_dir_all(&client).unwrap();
    std::fs::write(hub_home.join("fake_app.py"), FAKE_APP).unwrap();
    let apps = format!(
        "[[app]]\nname = \"mail\"\ncommand = [\"python3\", {:?}]\n",
        hub_home.join("fake_app.py"),
    );
    std::fs::write(hub_home.join("apps.toml"), apps).unwrap();

    let addr = start_hub(&hub_home).await;
    let code = PairingCode {
        fingerprint: mphantd::fingerprint(&hub_home).unwrap(),
        secret: devices::pair(&hub_home, "laptop", true).unwrap(),
    };
    let link = PairingLink {
        addr: addr.clone(),
        relay: None,
        code: code.clone(),
    };
    std::fs::write(client.join("login"), link.to_string()).unwrap();
    let mph = |args: &[&str]| -> Output {
        Process::new(env!("CARGO_BIN_EXE_mph"))
            .args(args)
            .env("MPHANT_HOME", &client)
            .env("HOME", &home.0)
            .env("HERDR_SOCKET_PATH", home.0.join("herdr.sock"))
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap()
    };
    let ok = |args: &[&str]| -> String {
        let out = mph(args);
        assert!(out.status.success(), "{args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap()
    };

    // A new hub: no herdr, no bots, nothing waiting.
    assert_eq!(
        ok(&["status"]),
        "testbox: herdr is not running, so no sessions\n\
         No bots. Create one with `mph bot new <name> <engine>`.\n\
         Nothing waits for you.\n",
    );

    let mut user = Connection::connect(&addr, &code).await.unwrap();
    let create = Command::CreateBot {
        name: "pal".into(),
        title: "Pal".into(),
        engine: "opencode".into(),
        model: None,
        cwd: None,
        instructions: "Help.".into(),
    };
    let made = user.call(create).await.unwrap();
    assert!(matches!(made, ServerMessage::Done { .. }), "{made:?}");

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

    let shown = ok(&["status"]);
    assert_eq!(
        shown,
        format!(
            "testbox: herdr is not running, so no sessions\n\
             1 bot\n\
             1 request waits for approval: `mph approvals`, then `mph approve <id>` or `mph deny <id>`\n  \
             #{} a device: mail: send_mail\n",
            approval.id
        ),
    );
    let summary: serde_json::Value = serde_json::from_str(&ok(&["status", "--json"])).unwrap();
    assert_eq!(
        summary,
        serde_json::json!({
            "machine": "testbox",
            "herdr": false,
            "sessions": 0,
            "bots": 1,
            "busy": [],
            "needs_you": true,
            "waiting": [],
            "approvals": [{
                "id": approval.id,
                "bot": null,
                "title": "mail: send_mail",
                "detail": approval.detail,
            }],
        }),
    );

    // Answered, it is gone from the summary.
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
    assert!(ok(&["status"]).ends_with("1 bot\nNothing waits for you.\n"));

    // Anything else after `status` is a misuse, not a summary.
    let misused = mph(&["status", "--yaml"]);
    assert_eq!(misused.status.code(), Some(2), "{misused:?}");
}
