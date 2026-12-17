//! `mphd` on the command line: asking for help touches nothing.

use std::path::PathBuf;
use std::process::{Command, Output};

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
            .env("HERDR_SOCKET_PATH", self.dir.join("herdr.sock"))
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
    for expected in ["pair", "revoke", "devices", "relay", "vault"] {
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
fn a_device_name_that_reads_as_an_option_is_refused() {
    let home = Home::new("dash");
    for name in ["-x", "--read-only"] {
        let output = home.run(&["pair", name]);
        assert!(!output.status.success(), "{name}: {output:?}");
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(said.contains("cannot be empty or start with `-`"), "{said}");
        assert!(
            !home.mphant().join("devices.json").exists(),
            "{name} was paired"
        );
    }
}

#[test]
fn devices_lists_every_paired_device_under_the_name_it_was_given_last() {
    let home = Home::new("rename");
    for args in [
        &["pair", "phone", "--addr", "127.0.0.1:4747"][..],
        &["pair", "tablet", "--read-only", "--addr", "127.0.0.1:4747"],
        &["rename", "phone", "pixel"],
    ] {
        let output = home.run(args);
        assert!(output.status.success(), "{args:?}: {output:?}");
    }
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
fn relay_mcp_status_lists_token_and_oauth_clients_without_credentials() {
    let home = Home::new("mcpstatus");
    std::fs::create_dir_all(home.mphant().join("bots/ops")).unwrap();
    std::fs::write(
        home.mphant().join("bots/ops/bot.toml"),
        "engine = \"opencode\"\n",
    )
    .unwrap();
    let ok = |args: &[&str]| {
        let output = home.run(args);
        assert!(output.status.success(), "{args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let token = ok(&[
        "mcp", "token", "new", "ci", "--bot", "ops", "--tools", "remember",
    ]);
    let token = token.trim();
    let oauth = |name: &str, secret: bool| {
        let mut args = vec![
            "mcp", "oauth", "new", name, "--bot", "ops", "--tools", "remember",
        ];
        args.extend(["--redirect", "https://agent.example/cb"]);
        if secret {
            args.push("--secret");
        }
        ok(&args)
    };
    let public = oauth("claude", false);
    let confidential = oauth("server", true);

    let human = ok(&["relay", "mcp", "status"]);
    assert!(human.contains("the hub uses no relay"), "{human}");
    for line in [
        "ci\tops\ttoken",
        "claude\tops\toauth\t0 grants\tpublic",
        "server\tops\toauth\t0 grants\tsecret",
    ] {
        assert!(human.contains(line), "{line}: {human}");
    }
    let json = ok(&["relay", "mcp", "status", "--json"]);
    let status: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(status["on"], false);
    let kinds: Vec<(&str, &str)> = status["clients"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["name"].as_str().unwrap(), c["kind"].as_str().unwrap()))
        .collect();
    assert_eq!(
        kinds,
        [("ci", "token"), ("claude", "oauth"), ("server", "oauth")]
    );
    assert_eq!(status["clients"][2]["secret"], true);
    // No credential, nor its digest, is ever shown.
    let stored = std::fs::read_to_string(home.mphant().join("mcp-clients.json")).unwrap();
    let digest = serde_json::from_str::<serde_json::Value>(&stored).unwrap()[0]["token_sha256"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut secrets = vec![token.to_owned(), digest];
    secrets.extend(
        public
            .split_whitespace()
            .chain(confidential.split_whitespace())
            .map(str::to_owned),
    );
    for out in [&human, &json] {
        for secret in secrets.iter().filter(|s| s.len() >= 16) {
            assert!(!out.contains(secret.as_str()), "{secret} leaked: {out}");
        }
    }
}
