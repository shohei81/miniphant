//! `mph` on the command line: asking for help touches nothing, and a
//! command given the wrong words says why with its own usage only.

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
            .env("CARGO_HOME", cargo_home())
            .env("RUSTUP_HOME", rustup_home())
            .env_remove("MPHANT_SESSION")
            .env_remove("MPHANT_TERMINAL_SOCKET")
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap()
    }
}

/// The real toolchain homes, so nothing run under a test's `HOME` looks
/// for them there.
fn cargo_home() -> PathBuf {
    std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap()).join(".cargo"))
}

fn rustup_home() -> PathBuf {
    std::env::var_os("RUSTUP_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap()).join(".rustup"))
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Every command the usage lists.
fn commands(usage: &str) -> Vec<&str> {
    usage
        .lines()
        .skip(1)
        // Commands are indented by two spaces, their descriptions by more.
        .filter_map(|line| line.strip_prefix("  ").filter(|l| !l.starts_with(' ')))
        .filter_map(|line| line.split_whitespace().next())
        .collect()
}

/// Runs `args`, which misuse a command, and returns what it said: on
/// standard error, nothing on standard output, exit code 2, nothing written.
fn misused(home: &Home, args: &[&str]) -> String {
    let output = home.run(args);
    assert_eq!(output.status.code(), Some(2), "{args:?}: {output:?}");
    assert!(output.stdout.is_empty(), "{args:?}: {output:?}");
    assert!(!home.mphant().exists(), "{args:?} wrote to the home");
    String::from_utf8(output.stderr).unwrap()
}

#[test]
fn the_version_is_told_without_a_hub_and_nothing_written() {
    let home = Home::new("version");
    for asked in ["--version", "-V", "version"] {
        let output = home.run(&[asked]);
        assert!(output.status.success(), "{asked}: {output:?}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            concat!("mph ", env!("CARGO_PKG_VERSION"), "\n")
        );
    }
    assert!(!home.mphant().exists(), "wrote to the home");
    let said = misused(&home, &["--version", "3"]);
    assert!(said.starts_with("mph --version: unexpected `3`"), "{said}");
}

#[test]
fn a_misused_listing_shows_its_own_usage_and_why() {
    let home = Home::new("misuse-lists");
    for command in ["status", "sessions", "inbox", "notices", "usage"] {
        let said = misused(&home, &[command, "--yaml"]);
        let mut lines = said.lines();
        assert_eq!(
            lines.next().unwrap(),
            format!("mph {command}: unknown option `--yaml`")
        );
        assert_eq!(lines.next(), Some("usage:"));
        let own = lines.next().unwrap();
        assert!(own.starts_with(&format!("  {command} [")), "{said}");
        assert!(own.contains("--json") || said.contains("--json"), "{said}");
        // Only its own lines: its synopsis and what describes it.
        assert!(
            lines.all(|l| l.starts_with(&" ".repeat(20))),
            "{command}: {said}"
        );
        assert!(!said.contains("login [link]"), "{said}");

        let said = misused(&home, &[command, "now"]);
        assert!(
            said.starts_with(&format!(
                "mph {command}: unexpected `now`\nusage:\n  {command} ["
            )),
            "{said}"
        );
        let said = misused(&home, &[command, "--json", "--json"]);
        assert!(
            said.starts_with(&format!("mph {command}: unexpected `--json`\n")),
            "{said}"
        );
    }
    let said = misused(&home, &["sessions", "--watch", "--json"]);
    assert!(
        said.starts_with("mph sessions: --json prints one answer, so not with --watch\nusage:\n  sessions [--watch | --json]\n"),
        "{said}"
    );
    misused(&home, &["sessions", "--json", "--watch"]);
}

#[test]
fn a_misused_command_says_why_with_its_own_lines() {
    let home = Home::new("misuse");
    let first_line = |args: &[&str]| misused(&home, args).lines().next().unwrap().to_owned();
    for (args, said) in [
        (&["login", "a", "b"][..], "mph login: unexpected `b`"),
        (&["login", "--fast"], "mph login: unknown option `--fast`"),
        (&["read"], "mph read: missing <session>"),
        (&["read", "3", "many"], "mph read: lines must be a number"),
        (&["read", "3", "4", "5"], "mph read: unexpected `5`"),
        (
            &["read", "3", "--yaml"],
            "mph read: unknown option `--yaml`",
        ),
        (
            &["read", "3", "--json", "4", "--json"],
            "mph read: unexpected `--json`",
        ),
        (&["read", "--json"], "mph read: missing <session>"),
        (&["notify"], "mph notify: missing <title>"),
        (&["notify", "--json"], "mph notify: missing <title>"),
        (&["keys", "3"], "mph keys: missing <key>"),
        (&["prompt", "3"], "mph prompt: missing <text>"),
        (&["new", "--fast"], "mph new: unknown option `--fast`"),
        (&["new", "codex", "--text"], "mph new: --text needs a value"),
        (&["new", "codex", ".", "x"], "mph new: unexpected `x`"),
        (&["attach"], "mph attach: missing <session>"),
        (&["attach", "3", "4"], "mph attach: unexpected `4`"),
        (&["attach", "--now"], "mph attach: unknown option `--now`"),
        (&["close"], "mph close: missing <session>"),
        (&["rename"], "mph rename: missing <session>"),
        (&["stop"], "mph stop: missing <session>"),
        (&["commands"], "mph commands: missing <session>"),
        (&["commands", "3", "4"], "mph commands: unexpected `4`"),
        (&["model"], "mph model: missing <session>"),
        (&["model", "3", "a", "b"], "mph model: unexpected `b`"),
        (
            &["model", "3", "--effort"],
            "mph model: --effort needs a value",
        ),
        (
            &["model", "3", "--fast"],
            "mph model: unknown option `--fast`",
        ),
        (
            &["model", "3", "opus", "--json"],
            "mph model: --json prints what it uses, so not with another model or effort",
        ),
        (&["files"], "mph files: missing <session>"),
        (&["files", "3", "a", "b"], "mph files: unexpected `b`"),
        (&["diff", "3", "last"], "mph diff: turn must be a number"),
    ] {
        assert_eq!(first_line(args), said, "{args:?}");
    }

    assert_eq!(
        misused(&home, &["fly"]),
        "mph: there is no command `fly`; `mph --help` lists them\n"
    );
    // Nothing at all: the whole usage.
    let usage = home.run(&["--help"]).stdout;
    assert_eq!(misused(&home, &[]).as_bytes(), &usage[..]);
}

#[test]
fn a_well_formed_command_without_a_hub_fails_but_is_no_misuse() {
    let home = Home::new("no-hub");
    for args in [&["sessions", "--json"][..], &["new"], &["diff", "3"]] {
        let output = home.run(args);
        assert_eq!(output.status.code(), Some(1), "{args:?}: {output:?}");
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(
            said.starts_with("mph: run `mph login` first"),
            "{args:?}: {said}"
        );
        assert!(output.stdout.is_empty());
    }
}

#[test]
fn showing_a_session_needs_a_terminal() {
    let home = Home::new("no-tty");
    for args in [&["attach", "3"][..], &["new", "--attach"]] {
        let output = home.run(args);
        assert_eq!(output.status.code(), Some(1), "{args:?}: {output:?}");
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(
            said.starts_with("mph: attaching needs a terminal"),
            "{said}"
        );
    }
}

#[test]
fn help_after_any_command_shows_the_usage_and_writes_nothing() {
    let home = Home::new("help");
    let usage = home.run(&["--help"]);
    assert!(usage.status.success());
    let usage = String::from_utf8(usage.stdout).unwrap();
    let commands = commands(&usage);
    for expected in ["login", "new", "attach", "usage"] {
        assert!(commands.contains(&expected), "{commands:?}");
    }
    for command in commands {
        for args in [
            &[command, "--help"][..],
            &[command, "-h"],
            &[command, "3", "--help"],
        ] {
            let output = home.run(args);
            assert!(output.status.success(), "{args:?}: {output:?}");
            assert_eq!(String::from_utf8_lossy(&output.stdout), usage, "{args:?}");
            assert!(!home.mphant().exists(), "{args:?} wrote to the home");
        }
    }
}
