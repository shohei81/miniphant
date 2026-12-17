//! `mph connector add` and `mph connector check` for every catalogue entry,
//! and `scripts/connectors-drift.sh` dry-run against the same stand-ins: a
//! real hub, the real `mph`, and the hub tests' scripted server serving
//! each entry's own tool names (see `crates/mphantd/tests/hub/connectors.rs`
//! for the sign-ins and calls).

#[path = "../../mphantd/tests/fakes/mod.rs"]
mod fakes;

use std::path::{Path, PathBuf};
use std::process::{Command as Process, Output};
use std::time::Duration;

use mphant_client::Connection;
use mphant_protocol::{Command, PairingCode, PairingLink, ServerMessage};
use mphantd::transcript::Roots;
use mphantd::vault::Backend;
use mphantd::{Config, devices};
use tokio::net::TcpListener;

const CATALOGUE: &str = include_str!("../../mphantd/connectors.toml");
const DRIFT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../scripts/connectors-drift.sh"
);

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
        browser: Some(home.join("fake-chrome")),
        mcp_listen: None,
    };
    tokio::spawn(async move { mphantd::run(config, listener).await });
    addr
}

fn strings(table: &toml::Table, key: &str) -> Vec<String> {
    table
        .get(key)
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|value| value.as_str().map(str::to_owned))
        .collect()
}

/// A tool the catalogue names by a pattern, as a server could call it.
fn concrete(tool: &str) -> String {
    tool.replace('*', "issue")
}

fn files_under(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files_under(&path, found);
        } else {
            found.push(path);
        }
    }
}

/// The tests run the repository's own scripts too, so those need nothing
/// but the system's shell and awk either: no script a test names may start
/// another language's interpreter.
#[test]
fn no_script_the_tests_run_starts_another_interpreter() {
    // Spelled apart, so this file does not name it.
    let interpreter = ["py", "thon"].concat();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut tests = Vec::new();
    for entry in std::fs::read_dir(root.join("crates")).unwrap() {
        let dir = entry.unwrap().path().join("tests");
        if dir.is_dir() {
            files_under(&dir, &mut tests);
        }
    }
    let mut scripts: Vec<String> = Vec::new();
    for test in &tests {
        let text = String::from_utf8_lossy(&std::fs::read(test).unwrap()).into_owned();
        for (at, _) in text.match_indices("scripts/") {
            let name: String = text[at + "scripts/".len()..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
                .collect();
            if name.ends_with(".sh") && !scripts.contains(&name) {
                scripts.push(name);
            }
        }
    }
    // It found the scripts the tests run: this file runs the drift check.
    assert!(
        scripts.iter().any(|name| name == "connectors-drift.sh"),
        "{scripts:?}"
    );
    let named: Vec<&String> = scripts
        .iter()
        .filter(|name| {
            String::from_utf8_lossy(&std::fs::read(root.join("scripts").join(name)).unwrap())
                .to_lowercase()
                .contains(&interpreter)
        })
        .collect();
    assert!(
        named.is_empty(),
        "these scripts the tests run name {interpreter}; write them in sh and awk: {named:?}"
    );
}

async fn done(hub: &mut Connection, command: Command) {
    let reply = hub.call(command).await.unwrap();
    assert!(matches!(reply, ServerMessage::Done { .. }), "{reply:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn every_catalogue_entry_is_added_checked_and_compared_through_mph() {
    let home = Home(std::env::temp_dir().join(format!("mph-connectors-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&home.0);
    let hub_home = home.0.join("hub");
    let client = home.0.join("client");
    std::fs::create_dir_all(&hub_home).unwrap();
    std::fs::create_dir_all(&client).unwrap();
    fakes::install_chrome(&hub_home);

    // Every entry the hub does not serve itself is served by the scripted
    // server, which lists its tools; one of them has drifted: a read is
    // gone and a tool the catalogue does not know has come.
    let catalogue: toml::Table = toml::from_str(CATALOGUE).unwrap();
    let entries: Vec<toml::Table> = catalogue["connector"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry.as_table().unwrap().clone())
        .collect();
    let drifted = entries
        .iter()
        .find(|e| strings(e, "reads").len() > 1 && e.get("hub").is_none())
        .unwrap();
    let drifted_name = drifted["name"].as_str().unwrap().to_owned();
    let dropped = strings(drifted, "reads")[0].clone();
    let mut over = Vec::new();
    for entry in &entries {
        let name = entry["name"].as_str().unwrap();
        if entry.get("hub").and_then(toml::Value::as_bool) == Some(true) {
            continue;
        }
        let mut tools: Vec<_> = strings(entry, "reads")
            .iter()
            .map(|t| serde_json::json!({"name": concrete(t), "read": true}))
            .chain(
                strings(entry, "outward")
                    .iter()
                    .map(|t| serde_json::json!({"name": concrete(t), "read": false})),
            )
            .collect();
        // The browser's server lists every tool of its table.
        if let Some(screen) = entry.get("screen").and_then(toml::Value::as_table) {
            for key in ["free", "judged", "refuse"] {
                for tool in strings(screen, key) {
                    if !tools.iter().any(|t| t["name"] == tool.as_str()) {
                        tools.push(serde_json::json!({"name": tool, "read": false}));
                    }
                }
            }
            for tool in strings(entry, "ask") {
                if !tools.iter().any(|t| t["name"] == tool.as_str()) {
                    tools.push(serde_json::json!({"name": tool, "read": false}));
                }
            }
        }
        if name == drifted_name {
            tools.retain(|t| t["name"] != dropped.as_str());
            tools.push(serde_json::json!({"name": "brand_new_tool", "read": false}));
        }
        let config = hub_home.join(format!("fake_{name}.json"));
        let described = serde_json::json!({
            "log": hub_home.join("service.log"), "path": "/mcp", "tools": tools,
        });
        std::fs::write(&config, described.to_string()).unwrap();
        let mut table = entry.clone();
        for key in ["url", "headers", "env", "oauth", "secret", "requires"] {
            table.remove(key);
        }
        let command = fakes::command("service", &[config.display().to_string().as_str(), "stdio"]);
        table.insert("command".into(), command.into());
        over.push(toml::Value::Table(table));
    }
    let mut file = toml::Table::new();
    file.insert("connector".into(), over.into());
    std::fs::write(
        hub_home.join("connectors.toml"),
        toml::to_string(&file).unwrap(),
    )
    .unwrap();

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
    let mph = |args: &[&str]| -> Output {
        Process::new(env!("CARGO_BIN_EXE_mph"))
            .args(args)
            .env("MPHANT_HOME", &client)
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap()
    };

    // The hub's own connector takes what the user types in; the others
    // need nothing here. Then `mph` adds and checks each one.
    for entry in &entries {
        let name = entry["name"].as_str().unwrap();
        if entry.get("hub").and_then(toml::Value::as_bool) == Some(true) {
            done(
                &mut hub,
                Command::AddConnector {
                    connector: name.into(),
                },
            )
            .await;
            for secret in entry["secret"].as_array().unwrap() {
                let key = secret["key"].as_str().unwrap();
                let value = match key {
                    "url" => "http://127.0.0.1:9/webhook".to_owned(),
                    _ => format!("planted-{key}"),
                };
                let set = Command::SetConnectorSecret {
                    connector: name.into(),
                    key: key.into(),
                    secret: value,
                };
                done(&mut hub, set).await;
            }
        }
        let added = mph(&["connector", "add", name]);
        assert!(added.status.success(), "{name}: {added:?}");
        let checked = mph(&["connector", "check", name]);
        assert!(checked.status.success(), "{name}: {checked:?}");
        assert_eq!(
            String::from_utf8_lossy(&checked.stdout),
            "It works.\n",
            "{name}"
        );
    }

    // The drift check, as the owner runs it signed in; one connector is
    // taken out first, so it cannot be reached.
    let gone = entries
        .iter()
        .map(|e| e["name"].as_str().unwrap())
        .find(|name| *name != drifted_name)
        .unwrap();
    done(
        &mut hub,
        Command::RemoveConnector {
            connector: gone.into(),
            forget: false,
        },
    )
    .await;
    let drift = Process::new("bash")
        .arg(DRIFT)
        .env("MPH", env!("CARGO_BIN_EXE_mph"))
        .env("MPHANT_HOME", &client)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&drift.stdout);
    assert_eq!(drift.status.code(), Some(1), "{said}{drift:?}");
    let lines: Vec<&str> = said.lines().collect();
    for entry in &entries {
        let name = entry["name"].as_str().unwrap();
        let first = lines
            .iter()
            .position(|line| line.starts_with(&format!("{name}: ")))
            .unwrap_or_else(|| panic!("{name} is not in\n{said}"));
        if name == gone {
            assert!(
                lines[first].starts_with(&format!("{name}: not checked: ")),
                "{said}"
            );
        } else if name == drifted_name {
            assert!(
                lines[first].starts_with(&format!("{name}: differs")),
                "{said}"
            );
            assert_eq!(
                lines[first + 1],
                "  listed, not in reads or outward: brand_new_tool"
            );
            assert_eq!(
                lines[first + 2],
                format!("  in the catalogue, not listed: {dropped}")
            );
        } else {
            assert!(
                lines[first].starts_with(&format!("{name}: matches the catalogue")),
                "{said}"
            );
        }
    }

    // Named, it checks only those, and without drift it exits 0.
    let steady = entries
        .iter()
        .map(|e| e["name"].as_str().unwrap())
        .find(|name| *name != gone && *name != drifted_name)
        .unwrap();
    let one = Process::new("bash")
        .arg(DRIFT)
        .arg(steady)
        .env("MPH", env!("CARGO_BIN_EXE_mph"))
        .env("MPHANT_HOME", &client)
        .output()
        .unwrap();
    assert!(one.status.success(), "{one:?}");
    let said = String::from_utf8_lossy(&one.stdout);
    assert!(
        said.starts_with(&format!("{steady}: matches the catalogue (")),
        "{said}"
    );
    assert_eq!(said.lines().count(), 1, "{said}");
}
