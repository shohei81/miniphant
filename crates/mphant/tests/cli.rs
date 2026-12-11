//! `mph` on the command line: asking for help touches nothing.

use std::path::PathBuf;
use std::process::{Command, Output};

/// A home that does not exist yet, under a directory of the test's own.
struct Home {
    dir: PathBuf,
}

impl Home {
    fn new(test: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("mph-cli-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self { dir }
    }

    fn mphant(&self) -> PathBuf {
        self.dir.join("mphant")
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_mph"))
            .args(args)
            .env("MPHANT_HOME", self.mphant())
            .env("HOME", &self.dir)
            .env("HERDR_SOCKET_PATH", self.dir.join("herdr.sock"))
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

/// Every command the usage lists, each as the words that name it: `login`,
/// `bot new`, `connector sign-in`, …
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
    for expected in [
        &["login"][..],
        &["bot", "new"],
        &["connector", "sign-in"],
        &["deny"],
    ] {
        assert!(commands.iter().any(|c| c == expected), "{commands:?}");
    }
    for command in &commands {
        let words: Vec<&str> = command.iter().map(String::as_str).collect();
        let asked = [
            [&words[..], &["--help"]].concat(),
            [&words[..], &["-h"]].concat(),
            [&words[..], &["pal", "--help"]].concat(),
        ];
        for args in asked {
            let output = home.run(&args);
            assert!(output.status.success(), "{args:?}: {output:?}");
            assert_eq!(String::from_utf8_lossy(&output.stdout), usage, "{args:?}");
            assert!(!home.mphant().exists(), "{args:?} wrote to the home");
        }
    }
}
