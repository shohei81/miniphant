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
            .env("HERDR_SOCKET_PATH", self.dir.join("herdr.sock"))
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
fn a_misused_listing_shows_its_own_usage_and_why() {
    let home = Home::new("misuse-lists");
    for command in [
        "status",
        "sessions",
        "inbox",
        "bots",
        "notices",
        "approvals",
    ] {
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
        assert!(!said.contains("login <link>"), "{said}");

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
        (&["login"][..], "mph login: missing <link>"),
        (&["read"], "mph read: missing <session>"),
        (
            &["read", "w1:p1", "many"],
            "mph read: lines must be a number",
        ),
        (&["read", "w1:p1", "4", "5"], "mph read: unexpected `5`"),
        (
            &["read", "w1:p1", "--yaml"],
            "mph read: unknown option `--yaml`",
        ),
        (
            &["read", "w1:p1", "--json", "4", "--json"],
            "mph read: unexpected `--json`",
        ),
        (&["read", "--json"], "mph read: missing <session>"),
        (&["notify"], "mph notify: missing <title>"),
        (&["notify", "--json"], "mph notify: missing <title>"),
        (&["keys", "w1:p1"], "mph keys: missing <key>"),
        (&["prompt", "w1:p1"], "mph prompt: missing <text>"),
        (&["approve", "first"], "mph approve: not an approval number"),
        (&["deny"], "mph deny: missing <id>"),
        (
            &["voice", "openai", "gpt"],
            "mph voice: give a provider, a model and a voice, or `off`",
        ),
        (&["bot", "new", "pal"], "mph bot new: missing <engine>"),
        (
            &["bot", "new", "pal", "--role"],
            "mph bot new: --role needs a value",
        ),
        (
            &["bot", "new", "pal", "codex", "--fast", "yes"],
            "mph bot new: unknown option `--fast`",
        ),
        (
            &["bot", "engine", "pal", "codex", "--cwd", "."],
            "mph bot engine: the only option is --model M",
        ),
        (&["bot", "stop"], "mph bot stop: missing <name>"),
        (
            &["bot", "browser", "pal"],
            "mph bot browser: say --watch DIR, --take-over or --forget",
        ),
        (
            &["bot", "browser", "pal", "--frames", "x"],
            "mph bot browser: --frames needs a number",
        ),
        (
            &["bot", "skills", "add", "pal", "--force"],
            "mph bot skills add: name the skills to add",
        ),
        (
            &["bot", "import", "pal.zip", "--keep"],
            "mph bot import: unknown option `--keep`",
        ),
        (
            &["bot", "memory", "pal", "--wipe"],
            "mph bot memory: give --edit, --set <file>, or nothing to read",
        ),
        (
            &["user", "--set"],
            "mph user: give --edit, --set <file>, or nothing to read",
        ),
        (
            &["routine", "add", "pal", "tea", "--every"],
            "mph routine add: --every needs a value",
        ),
        (
            &["connector", "remove", "mail", "--now"],
            "mph connector remove: the only option is --forget",
        ),
        (
            &["connector", "remove", "mail", "--forget", "x"],
            "mph connector remove: the only option is --forget",
        ),
        (&["bot"], "mph bot: say which one"),
        (&["bot", "fly"], "mph bot: there is no command `bot fly`"),
    ] {
        assert_eq!(first_line(args), said, "{args:?}");
    }

    // Both ways of making a bot, and nothing else.
    let said = misused(&home, &["bot", "new", "pal"]);
    assert!(
        said.contains("  bot new <name> [engine] --role R"),
        "{said}"
    );
    assert!(
        said.contains("  bot new <name> <engine> [--model M]"),
        "{said}"
    );
    assert!(!said.contains("bot stop"), "{said}");

    // Half a command shows the commands it begins.
    let said = misused(&home, &["connector"]);
    assert!(said.contains("  connector add <name>"), "{said}");
    assert!(!said.contains("  connectors "), "{said}");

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
    for args in [
        &["bots", "--json"][..],
        &["sessions", "--json"],
        &["approvals", "--json"],
    ] {
        let output = home.run(args);
        assert_eq!(output.status.code(), Some(1), "{args:?}: {output:?}");
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(said.starts_with("mph: not logged in"), "{args:?}: {said}");
        assert!(output.stdout.is_empty());
    }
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
