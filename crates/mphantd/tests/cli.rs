//! `mphd` on the command line: asking for help touches nothing.

use std::path::PathBuf;
use std::process::{Command, Output};

use mphant_protocol::DeviceKind;

/// A home that does not exist yet, under a directory of the test's own.
struct Home {
    dir: PathBuf,
}

impl Home {
    fn new(test: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("mphd-cli-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self { dir }
    }

    fn mphant(&self) -> PathBuf {
        self.dir.join("mphant")
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_mphd"))
            .args(args)
            .env("MPHANT_HOME", self.mphant())
            .env("HOME", &self.dir)
            .env("MPHANT_LISTEN", "127.0.0.1:0")
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Every command the usage lists, each as the words that name it: `pair`,
/// `relay off`, … (`(none)`, running the hub, is the usage itself).
fn commands(usage: &str) -> Vec<Vec<String>> {
    let mut commands = Vec::new();
    for line in usage.lines().skip(1) {
        // Commands are indented by two spaces, their descriptions by more.
        let Some(line) = line.strip_prefix("  ").filter(|l| !l.starts_with(' ')) else {
            continue;
        };
        let synopsis = line.split("  ").next().unwrap();
        for alternative in synopsis.split(" | ") {
            let words: Vec<String> = alternative
                .split_whitespace()
                .take_while(|w| w.chars().all(|c| c.is_ascii_lowercase() || c == '-'))
                .take_while(|w| !w.starts_with('-'))
                .map(str::to_owned)
                .collect();
            if !words.is_empty() && !commands.contains(&words) {
                commands.push(words);
            }
        }
    }
    commands
}

#[test]
fn help_after_any_command_shows_the_usage_and_writes_nothing() {
    let home = Home::new("help");
    let usage = home.run(&["--help"]);
    assert!(usage.status.success());
    let usage = String::from_utf8(usage.stdout).unwrap();
    let commands = commands(&usage);
    for expected in ["pair", "revoke", "devices", "doctor", "terminals", "relay"] {
        assert!(commands.iter().any(|c| c[0] == expected), "{commands:?}");
    }
    for command in &commands {
        let words: Vec<&str> = command.iter().map(String::as_str).collect();
        let asked = [
            [&words[..], &["--help"]].concat(),
            [&words[..], &["-h"]].concat(),
            [&words[..], &["laptop", "--help"]].concat(),
        ];
        for args in asked {
            let output = home.run(&args);
            assert!(output.status.success(), "{args:?}: {output:?}");
            assert_eq!(String::from_utf8_lossy(&output.stdout), usage, "{args:?}");
            assert!(!home.mphant().exists(), "{args:?} wrote to the home");
        }
    }
}

#[test]
fn the_relay_is_chosen_and_told_as_an_app_reads_it() {
    let home = Home::new("relay");
    let status = || {
        let output = home.run(&["relay", "status", "--json"]);
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap()
    };
    let choice = |relay: &str, url: Option<&str>, token: bool| {
        serde_json::json!({
            "relay": relay, "url": url, "token": token, "connected": null, "problem": null,
        })
    };
    assert_eq!(status(), choice("public", None, false));
    for (args, chosen) in [
        (&["relay", "off"][..], choice("off", None, false)),
        (
            &["relay", "relay.example.org", "--token", "s3cret"],
            choice("own", Some("https://relay.example.org"), true),
        ),
        (
            &["relay", "http://127.0.0.1:3340"],
            choice("own", Some("http://127.0.0.1:3340"), false),
        ),
        (&["relay", "public"], choice("public", None, false)),
    ] {
        let output = home.run(args);
        assert!(output.status.success(), "{args:?}: {output:?}");
        assert_eq!(status(), chosen, "{args:?}");
    }
    for args in [
        &["relay", "http://relay.example.org"][..],
        &["relay", "relay.example.org", "--secret", "x"],
        &["relay", "off", "now"],
    ] {
        assert!(!home.run(args).status.success(), "{args:?}");
    }
    assert_eq!(status(), choice("public", None, false));
}

#[test]
fn devices_lists_every_paired_device_under_the_name_it_was_given_last() {
    let home = Home::new("rename");
    std::fs::create_dir_all(home.mphant()).unwrap();
    for (name, control) in [("phone", true), ("tablet", false)] {
        mphantd::devices::join(&home.mphant(), name, DeviceKind::Phone, control).unwrap();
    }
    let renamed = home.run(&["rename", "phone", "pixel"]);
    assert!(renamed.status.success(), "{renamed:?}");
    let taken = home.run(&["rename", "pixel", "tablet"]);
    assert!(!taken.status.success());
    assert!(String::from_utf8_lossy(&taken.stderr).contains("already paired"));

    let listed = home.run(&["devices"]);
    assert!(listed.status.success(), "{listed:?}");
    assert_eq!(
        String::from_utf8_lossy(&listed.stdout),
        "pixel\tcontrol\tnever\ntablet\tread-only\tnever\n"
    );
}

#[test]
fn stopping_the_terminals_where_none_run_succeeds_and_leaves_nothing_running() {
    let home = Home::new("stop");
    let output = home.run(&["terminals", "stop"]);
    assert!(output.status.success(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("No session"));
}
