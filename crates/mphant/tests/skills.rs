//! `mph bot skills`: a real hub, the real `mph`, and skills on disk.

use std::path::{Path, PathBuf};
use std::process::{Command as Process, Output};
use std::time::Duration;

use mphant_client::Connection;
use mphant_protocol::{Command, PairingCode, PairingLink, ServerMessage};
use mphantd::transcript::Roots;
use mphantd::vault::Backend;
use mphantd::{Config, devices};
use tokio::net::TcpListener;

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

fn skill(hub: &Path, name: &str, description: &str) {
    let dir = hub.join("skills").join(name);
    std::fs::create_dir_all(&dir).unwrap();
    let text = format!("---\nname: {name}\ndescription: {description}\n---\nDo {name}.\n");
    std::fs::write(dir.join("SKILL.md"), text).unwrap();
}

/// The `skills` of the bot's `bot.toml`: `None` when absent.
fn chosen(hub: &Path) -> Option<Vec<String>> {
    let text = std::fs::read_to_string(hub.join("bots/pal/bot.toml")).unwrap();
    let manifest: toml::Table = toml::from_str(&text).unwrap();
    manifest.get("skills").map(|skills| {
        skills
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s.as_str().unwrap().to_owned())
            .collect()
    })
}

fn owned(names: &[&str]) -> Option<Vec<String>> {
    Some(names.iter().map(|n| (*n).to_owned()).collect())
}

#[tokio::test(flavor = "multi_thread")]
async fn skills_are_listed_added_removed_and_given_back() {
    let home = Home(std::env::temp_dir().join(format!("mph-skills-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&home.0);
    let hub_home = home.0.join("hub");
    let client = home.0.join("client");
    std::fs::create_dir_all(&hub_home).unwrap();
    std::fs::create_dir_all(&client).unwrap();
    skill(&hub_home, "inbox", "Triage the inbox.");
    skill(&hub_home, "weekly-report", "Write the Friday report.");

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
    let mut hub = Connection::connect(&addr, &code).await.unwrap();
    let create = Command::CreateBot {
        name: "pal".into(),
        title: "Pal".into(),
        engine: "opencode".into(),
        model: None,
        cwd: None,
        instructions: "Help.".into(),
    };
    let made = hub.call(create).await.unwrap();
    assert!(matches!(made, ServerMessage::Done { .. }), "{made:?}");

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
    let refused = |args: &[&str]| -> String {
        let out = mph(args);
        assert!(!out.status.success(), "{args:?}: {out:?}");
        String::from_utf8(out.stderr).unwrap()
    };

    // A new bot may use every skill; the list says so, and what there is.
    let listed = ok(&["bot", "skills", "list", "pal"]);
    assert!(listed.contains("pal may use every skill"), "{listed}");
    assert!(listed.contains("  inbox\tTriage the inbox."), "{listed}");
    assert!(
        listed.contains("  weekly-report\tWrite the Friday report."),
        "{listed}"
    );
    assert_eq!(chosen(&hub_home), None);

    // Adding to "every skill" changes nothing.
    ok(&["bot", "skills", "add", "pal", "inbox"]);
    assert_eq!(chosen(&hub_home), None);

    // Removing from "every skill" keeps the others there are now.
    let removed = ok(&["bot", "skills", "remove", "pal", "inbox"]);
    assert!(removed.contains("later are not given"), "{removed}");
    assert_eq!(chosen(&hub_home), owned(&["weekly-report"]));
    // Again, nothing more happens.
    ok(&["bot", "skills", "remove", "pal", "inbox"]);
    assert_eq!(chosen(&hub_home), owned(&["weekly-report"]));

    // Adding is idempotent too, and keeps the list in order.
    ok(&["bot", "skills", "add", "pal", "inbox"]);
    ok(&["bot", "skills", "add", "pal", "inbox", "weekly-report"]);
    assert_eq!(chosen(&hub_home), owned(&["inbox", "weekly-report"]));

    // Names that cannot be a skill's are refused, whatever --force says;
    // one the hub has no skill for only with --force.
    for bad in ["../etc", "Inbox", "-x", "a b", &"x".repeat(65)] {
        let said = refused(&["bot", "skills", "add", "pal", bad, "--force"]);
        assert!(said.contains("is not a skill's name"), "{bad}: {said}");
        refused(&["bot", "skills", "remove", "pal", bad]);
    }
    let said = refused(&["bot", "skills", "add", "pal", "later"]);
    assert!(said.contains("no skill `later`"), "{said}");
    assert_eq!(chosen(&hub_home), owned(&["inbox", "weekly-report"]));
    ok(&["bot", "skills", "add", "pal", "--force", "later"]);
    assert_eq!(
        chosen(&hub_home),
        owned(&["inbox", "later", "weekly-report"])
    );
    let listed = ok(&["bot", "skills", "list", "pal"]);
    assert!(
        listed.contains("  later  (no such skill on the hub)"),
        "{listed}"
    );

    // The last one gone leaves none, written down: not every one.
    ok(&[
        "bot",
        "skills",
        "remove",
        "pal",
        "inbox",
        "later",
        "weekly-report",
    ]);
    assert_eq!(chosen(&hub_home), Some(Vec::new()));
    let listed = ok(&["bot", "skills", "list", "pal"]);
    assert!(listed.contains("pal may use no skill."), "{listed}");

    // `all` gives every skill back, now and later; `none` takes them away.
    ok(&["bot", "skills", "all", "pal"]);
    assert_eq!(chosen(&hub_home), None);
    ok(&["bot", "skills", "none", "pal"]);
    assert_eq!(chosen(&hub_home), Some(Vec::new()));

    // A bot that is not there, and a hub that refuses bad names itself.
    let said = refused(&["bot", "skills", "list", "nobody"]);
    assert!(said.contains("no bot named `nobody`"), "{said}");
    let set = Command::SetBotSkills {
        bot: "pal".into(),
        skills: Some(vec!["../x".into()]),
    };
    let reply = hub.call(set).await.unwrap();
    assert!(matches!(reply, ServerMessage::Failed { .. }), "{reply:?}");
    assert_eq!(chosen(&hub_home), Some(Vec::new()));
}
