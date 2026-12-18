//! `mph voice`, `mph engines`, `mph roles`, `mph chat`, `mph bot retry`
//! and `mph bot new --role` against a real hub: what each prints, and that a
//! refusal fails in the hub's words with exit code 1. An answer of another
//! kind fails too (see the unit tests in `main.rs`); a valid empty one
//! succeeds and prints nothing.

use std::path::PathBuf;
use std::process::{Command as Process, Output, Stdio};
use std::time::Duration;

use mphant_client::Connection;
use mphant_protocol::{Command, PairingCode, PairingLink, ServerMessage};
use mphantd::transcript::Roots;
use mphantd::vault::Backend;
use mphantd::{Config, devices};
use tokio::net::TcpListener;

/// A private directory removed when the test ends, with a hub's home and a
/// device's.
struct Home(PathBuf);

impl Home {
    fn new(test: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("mph-answers-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("hub")).unwrap();
        std::fs::create_dir_all(dir.join("client")).unwrap();
        Self(dir)
    }

    fn mph(&self, args: &[&str]) -> Output {
        Process::new(env!("CARGO_BIN_EXE_mph"))
            .args(args)
            .env("MPHANT_HOME", self.0.join("client"))
            .env("HOME", &self.0)
            .env("CARGO_HOME", real_home_dir("CARGO_HOME", ".cargo"))
            .env("RUSTUP_HOME", real_home_dir("RUSTUP_HOME", ".rustup"))
            .env("HERDR_SOCKET_PATH", self.0.join("herdr.sock"))
            .stdin(Stdio::null())
            .output()
            .unwrap()
    }

    /// What `args` print, after checking they succeeded and printed no
    /// error.
    fn ok(&self, args: &[&str]) -> String {
        let out = self.mph(args);
        assert!(out.status.success(), "{args:?}: {out:?}");
        assert!(out.stderr.is_empty(), "{args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap()
    }

    /// What `args` print on standard error, after checking they failed
    /// with exit code 1 and printed nothing else.
    fn failed(&self, args: &[&str]) -> String {
        let out = self.mph(args);
        assert_eq!(out.status.code(), Some(1), "{args:?}: {out:?}");
        assert!(out.stdout.is_empty(), "{args:?}: {out:?}");
        String::from_utf8(out.stderr).unwrap()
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

/// Starts a hub and logs the device in; returns the hub's address and the
/// pairing code.
async fn start_hub(home: &Home) -> (String, PairingCode) {
    let hub = home.0.join("hub");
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

#[tokio::test(flavor = "multi_thread")]
async fn readings_print_what_the_hub_answers_and_fail_in_its_words() {
    let home = Home::new("readings");
    let (addr, code) = start_hub(&home).await;

    // The voice: none, one chosen, a refused one, none again.
    assert_eq!(
        home.ok(&["voice"]),
        "No voice model is chosen; calls cannot be placed.\n"
    );
    assert_eq!(home.ok(&["voice", "openai", "gpt-realtime", "marin"]), "");
    assert_eq!(home.ok(&["voice"]), "openai\tgpt-realtime\tmarin\n");
    let refused = home.failed(&["voice", "nope", "m", "v"]);
    assert!(refused.starts_with("mph: "), "{refused}");
    assert!(refused.contains("nope"), "{refused}");
    assert_eq!(home.ok(&["voice"]), "openai\tgpt-realtime\tmarin\n");
    assert_eq!(home.ok(&["voice", "off"]), "");
    assert_eq!(
        home.ok(&["voice"]),
        "No voice model is chosen; calls cannot be placed.\n"
    );

    // Engines: one line each, four columns, the harness opencode among them.
    let engines = home.ok(&["engines"]);
    assert!(!engines.is_empty());
    for line in engines.lines() {
        assert_eq!(line.split('\t').count(), 4, "{line}");
    }
    assert!(
        engines
            .lines()
            .any(|l| l.starts_with("opencode\tharness\t")),
        "{engines}"
    );

    // Roles: name, title and summary, the first one the hub's first.
    let roles = home.ok(&["roles"]);
    assert!(!roles.is_empty());
    for line in roles.lines() {
        assert_eq!(line.split('\t').count(), 3, "{line}");
    }
    let refused = home.failed(&["bot", "new", "aide", "--role", "no-such-role"]);
    assert!(refused.starts_with("mph: "), "{refused}");
    assert!(refused.contains("no-such-role"), "{refused}");

    // A bot's conversation: empty for a new bot; a refusal for none.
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
    assert_eq!(home.ok(&["chat", "pal"]), "");
    // Commands the hub answers with nothing succeed and print nothing.
    assert_eq!(home.ok(&["bot", "stop", "pal"]), "");
    assert_eq!(home.ok(&["bot", "reset", "pal"]), "");
    assert_eq!(home.ok(&["chat", "pal"]), "");
    let refused = home.failed(&["bot", "stop", "ghost"]);
    assert!(refused.contains("ghost"), "{refused}");
    let refused = home.failed(&["chat", "ghost"]);
    assert!(refused.starts_with("mph: "), "{refused}");
    assert!(refused.contains("ghost"), "{refused}");
    // Nothing to answer again is the hub's refusal too.
    let refused = home.failed(&["bot", "retry", "pal"]);
    assert!(refused.starts_with("mph: "), "{refused}");
    let refused = home.failed(&["bot", "retry", "ghost"]);
    assert!(refused.contains("ghost"), "{refused}");
}
