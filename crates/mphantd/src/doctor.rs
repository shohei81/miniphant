//! `mphd doctor`: which engines known by name could answer on this
//! machine, and how to fix the ones that cannot. It only looks: it writes
//! nothing, not even the hub's home, unlocks no secret and reaches no
//! network. A harness asked for its version may set up its own cache
//! directories, as OpenCode does.
//!
//! A harness needs its program on `PATH`. A model provider or remote agent
//! needs its key in the hub's vault, under the engine's name; whether one is
//! stored is told from the vault's list of names, so no secret is read.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::Serialize;
use tokio::io::AsyncReadExt;
use tokio::process::Command;

use crate::engines::{HARNESSES, PROVIDERS, REMOTES};
use crate::family::Family;
use crate::vault::{Backend, Vault};

/// How long a harness has to print its version.
const VERSION_TIMEOUT: Duration = Duration::from_secs(3);

/// Harnesses not asked for `--version`, which may do more than print it:
/// Grok Build updates itself when it starts unless told not to, and Hermes
/// looks for a newer release.
const NO_VERSION: &[&str] = &["grok", "hermes"];

/// The most of a `--version` answer read.
const VERSION_BYTES: u64 = 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Harness,
    Provider,
    Remote,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
enum Key {
    Present,
    Absent,
    NotNeeded,
}

/// What was found for one engine.
#[derive(Debug, Serialize)]
struct Check {
    name: &'static str,
    title: &'static str,
    kind: Kind,
    ok: bool,
    /// The program a harness is started with.
    #[serde(skip_serializing_if = "Option::is_none")]
    program: Option<&'static str>,
    /// Where that program was found on `PATH`.
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<PathBuf>,
    /// The first line it printed for `--version`, when asked.
    #[serde(skip_serializing_if = "Option::is_none")]
    version: Option<String>,
    /// Whether the vault holds the key of a provider or remote agent.
    #[serde(skip_serializing_if = "Option::is_none")]
    key: Option<Key>,
    /// What is wrong, when something is.
    problem: Option<String>,
    /// One line on how to fix it.
    hint: Option<String>,
}

#[derive(Serialize)]
struct Report {
    home: PathBuf,
    engines: Vec<Check>,
}

/// What the checks look at, so the tests can bring their own.
struct Machine {
    /// `PATH`, as the hub would search it.
    path: Option<OsString>,
    /// The names of the secrets in the vault.
    keys: BTreeSet<String>,
    /// The environment variables set, of those that might hold a key. Only
    /// their names: nothing reads their values beyond whether they are empty.
    env: BTreeSet<String>,
    version_timeout: Duration,
}

/// The hub's home as `store::default_home` finds it, without creating it.
fn home() -> Result<PathBuf> {
    match std::env::var_os("MPHANT_HOME") {
        Some(dir) => Ok(PathBuf::from(dir)),
        None => {
            Ok(PathBuf::from(std::env::var_os("HOME").context("HOME is not set")?).join(".mphant"))
        }
    }
}

pub async fn run(args: &[&str]) -> Result<()> {
    let mut json = false;
    for arg in args {
        match *arg {
            "--json" => json = true,
            other => bail!("unknown option `{other}`; usage: mphd doctor [--json]"),
        }
    }
    let home = home()?;
    let vault = Vault {
        home: home.clone(),
        backend: Backend::from_env(),
    };
    let keys = vault
        .names()
        .context("cannot tell which keys the vault holds")?;
    let env = PROVIDERS
        .iter()
        .map(|p| p.name)
        .chain(REMOTES.iter().map(|r| r.name))
        .flat_map(env_names)
        .filter(|var| std::env::var_os(var).is_some_and(|v| !v.is_empty()))
        .collect();
    let machine = Machine {
        path: std::env::var_os("PATH"),
        keys,
        env,
        version_timeout: VERSION_TIMEOUT,
    };
    let report = Report {
        home,
        engines: check(&machine).await,
    };
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        print!("{}", text(&report));
    }
    Ok(())
}

async fn check(machine: &Machine) -> Vec<Check> {
    let harnesses = HARNESSES.iter().map(|harness| async move {
        let program = harness.command[0];
        let mut check = Check {
            name: harness.name,
            title: harness.title,
            kind: Kind::Harness,
            ok: false,
            program: Some(program),
            path: None,
            version: None,
            key: None,
            problem: None,
            hint: None,
        };
        match find(machine.path.as_deref(), program) {
            Found::Runnable(path) => {
                if !NO_VERSION.contains(&harness.name) {
                    check.version = version(&path, machine.version_timeout).await;
                }
                check.ok = true;
                check.path = Some(path);
            }
            Found::NotExecutable(path) => {
                check.problem = Some(format!("`{}` is not executable", path.display()));
                check.hint = Some(format!("chmod +x {}", path.display()));
                check.path = Some(path);
            }
            Found::Nothing => {
                check.problem = Some(format!("`{program}` is not on PATH"));
                check.hint = Some(install_hint(harness.name, harness.title, program));
            }
        }
        check
    });
    let mut checks = futures_util::future::join_all(harnesses).await;
    let keyed = PROVIDERS
        .iter()
        .map(|p| (p.name, p.title, Kind::Provider, p.needs_key))
        .chain(
            REMOTES
                .iter()
                .map(|r| (r.name, r.title, Kind::Remote, true)),
        );
    checks.extend(keyed.map(|(name, title, kind, needs_key)| {
        let key = match (needs_key, machine.keys.contains(name)) {
            (false, _) => Key::NotNeeded,
            (true, true) => Key::Present,
            (true, false) => Key::Absent,
        };
        let (problem, hint) = match key {
            Key::Absent => {
                let set = env_names(name).find(|var| machine.env.contains(var));
                let hint = match &set {
                    // Piped, so the key is never on the command line or
                    // the screen.
                    Some(var) => format!(
                        "{var} is set, but the hub reads keys from its vault only: printenv {var} | mphd vault set {name}"
                    ),
                    None => format!("mphd vault set {name}"),
                };
                (Some(format!("no key `{name}` in the vault")), Some(hint))
            }
            Key::Present | Key::NotNeeded => (None, None),
        };
        Check {
            name,
            title,
            kind,
            ok: key != Key::Absent,
            program: None,
            path: None,
            version: None,
            key: Some(key),
            problem,
            hint,
        }
    }));
    checks
}

/// The environment variables people usually keep the key of the engine
/// `name` in: `<NAME>_API_KEY`, and Gemini's own for Google.
fn env_names(name: &str) -> impl Iterator<Item = String> {
    let usual = format!("{}_API_KEY", name.to_ascii_uppercase().replace('-', "_"));
    let gemini = (name == "google").then(|| "GEMINI_API_KEY".to_owned());
    std::iter::once(usual).chain(gemini)
}

fn install_hint(name: &str, title: &str, program: &str) -> String {
    match (name, program) {
        (_, "npx") => format!(
            "install Node.js, which brings npx; the hub fetches {title}'s ACP adapter with it"
        ),
        ("opencode", _) => "npm install -g opencode-ai".to_owned(),
        ("gemini", _) => "npm install -g @google/gemini-cli".to_owned(),
        ("kimi", _) => "uv tool install kimi-cli".to_owned(),
        _ => format!("install {title} and put `{program}` on the PATH the hub runs with"),
    }
}

enum Found {
    Runnable(PathBuf),
    /// A file of that name, but none that may be run.
    NotExecutable(PathBuf),
    Nothing,
}

/// Where `program` would be started from, searched like `execvp` does:
/// the first executable file of that name in `path`.
fn find(path: Option<&std::ffi::OsStr>, program: &str) -> Found {
    let mut found = Found::Nothing;
    for dir in path.map(std::env::split_paths).into_iter().flatten() {
        // An empty entry is the current directory, which the hub does not
        // start programs from.
        if dir.as_os_str().is_empty() {
            continue;
        }
        let candidate = dir.join(program);
        let Ok(meta) = std::fs::metadata(&candidate) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        if meta.permissions().mode() & 0o111 != 0 {
            return Found::Runnable(candidate);
        }
        if matches!(found, Found::Nothing) {
            found = Found::NotExecutable(candidate);
        }
    }
    found
}

/// The first line `program --version` prints, if it answers in time and
/// succeeds. Whatever it started is killed with it.
async fn version(program: &Path, timeout: Duration) -> Option<String> {
    let mut command = Command::new(program);
    command
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut family = Family::spawn(&mut command).ok()?;
    let mut stdout = family.child.stdout.take()?.take(VERSION_BYTES);
    let mut stderr = family.child.stderr.take()?.take(VERSION_BYTES);
    let answer = async {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let (read_out, read_err) =
            tokio::join!(stdout.read_to_end(&mut out), stderr.read_to_end(&mut err));
        read_out.ok()?;
        read_err.ok()?;
        if !family.child.wait().await.ok()?.success() {
            return None;
        }
        first_line(&out).or_else(|| first_line(&err))
    };
    tokio::time::timeout(timeout, answer).await.ok().flatten()
}

/// The first line with something on it, without control characters, which
/// could otherwise drive the terminal.
fn first_line(bytes: &[u8]) -> Option<String> {
    String::from_utf8_lossy(bytes)
        .lines()
        .map(|line| {
            line.chars()
                .filter(|c| !c.is_control())
                .take(120)
                .collect::<String>()
        })
        .map(|line| line.trim().to_owned())
        .find(|line| !line.is_empty())
}

fn text(report: &Report) -> String {
    use std::fmt::Write;

    let mut out = format!(
        "Engines on this machine (hub home {})\n",
        report.home.display()
    );
    for (kind, heading) in [
        (Kind::Harness, "Harnesses: the program on PATH"),
        (
            Kind::Provider,
            "Model providers: the key in the hub's vault",
        ),
        (Kind::Remote, "Remote agents: the key in the hub's vault"),
    ] {
        let _ = write!(out, "\n{heading}\n");
        for check in report.engines.iter().filter(|c| c.kind == kind) {
            let state = if check.ok { "ok" } else { "missing" };
            let detail = match (&check.problem, &check.path, check.key) {
                (Some(problem), _, _) => problem.clone(),
                (None, Some(path), _) => match &check.version {
                    Some(version) => format!("{} ({version})", path.display()),
                    None => path.display().to_string(),
                },
                (None, None, Some(Key::NotNeeded)) => "needs no key".to_owned(),
                (None, None, _) => "key present".to_owned(),
            };
            let _ = writeln!(
                out,
                "  {state:<8} {:<14} {:<22} {detail}",
                check.name, check.title
            );
            if let Some(hint) = &check.hint {
                let _ = writeln!(out, "  {:<8} fix: {hint}", "");
            }
        }
    }
    out.push_str(
        "\nPATH is this command's: a hub started by the Mac app or a service may run with another.\n",
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn script(dir: &Path, name: &str, body: &str, mode: u32) {
        let path = dir.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mphd-doctor-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn machine(path: &[&Path], keys: &[&str], env: &[&str]) -> Machine {
        Machine {
            path: Some(std::env::join_paths(path).unwrap()),
            keys: keys.iter().map(|k| (*k).to_owned()).collect(),
            env: env.iter().map(|k| (*k).to_owned()).collect(),
            version_timeout: Duration::from_millis(500),
        }
    }

    fn get<'a>(checks: &'a [Check], name: &str) -> &'a Check {
        checks.iter().find(|c| c.name == name).unwrap()
    }

    #[tokio::test]
    async fn harnesses_are_found_on_path_with_their_version() {
        let first = temp("path-first");
        let second = temp("path-second");
        // Not executable in the first directory, executable in the second:
        // started from the second, as execvp would.
        script(&first, "opencode", "echo wrong", 0o644);
        script(
            &second,
            "opencode",
            "printf '\\n  opencode 1.2.3\\033[0m\\n'",
            0o755,
        );
        script(&second, "npx", "echo 10.9.2 >&2", 0o755);
        // Grok is never asked: its version would fail the test.
        script(&second, "grok", "exit 1", 0o755);
        script(&second, "omp", "exit 3", 0o755);
        script(&first, "kimi", "echo 1", 0o600);
        let checks = check(&machine(&[&first, &second], &[], &[])).await;

        let opencode = get(&checks, "opencode");
        assert!(opencode.ok);
        assert_eq!(
            opencode.path.as_deref(),
            Some(second.join("opencode").as_path())
        );
        assert_eq!(opencode.version.as_deref(), Some("opencode 1.2.3[0m"));
        for npx in ["codex", "claude"] {
            assert_eq!(get(&checks, npx).version.as_deref(), Some("10.9.2"));
        }
        let grok = get(&checks, "grok");
        assert!(grok.ok && grok.version.is_none());
        // On PATH but its version failed: usable all the same.
        let omp = get(&checks, "omp");
        assert!(omp.ok && omp.version.is_none());

        let kimi = get(&checks, "kimi");
        assert!(!kimi.ok);
        assert_eq!(
            kimi.hint.as_deref(),
            Some(format!("chmod +x {}", first.join("kimi").display()).as_str())
        );
        let gemini = get(&checks, "gemini");
        assert!(!gemini.ok && gemini.path.is_none());
        assert_eq!(gemini.problem.as_deref(), Some("`gemini` is not on PATH"));
        assert_eq!(
            gemini.hint.as_deref(),
            Some("npm install -g @google/gemini-cli")
        );
        std::fs::remove_dir_all(first).unwrap();
        std::fs::remove_dir_all(second).unwrap();
    }

    #[tokio::test]
    async fn a_harness_that_hangs_on_version_is_cut_off() {
        let dir = temp("hang");
        script(&dir, "opencode", "sleep 30", 0o755);
        let started = std::time::Instant::now();
        let checks = check(&machine(&[&dir], &[], &[])).await;
        assert!(started.elapsed() < Duration::from_secs(5));
        let opencode = get(&checks, "opencode");
        assert!(opencode.ok && opencode.version.is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn keys_are_told_present_or_absent_from_the_vault_only() {
        let checks = check(&machine(
            &[],
            &["openai", "openai-agents"],
            &["ANTHROPIC_API_KEY", "GEMINI_API_KEY"],
        ))
        .await;

        let openai = get(&checks, "openai");
        assert!(openai.ok && openai.problem.is_none());
        assert_eq!(openai.key, Some(Key::Present));
        assert_eq!(get(&checks, "openai-agents").key, Some(Key::Present));
        assert_eq!(get(&checks, "openai-agents").kind, Kind::Remote);
        let ollama = get(&checks, "ollama");
        assert!(ollama.ok);
        assert_eq!(ollama.key, Some(Key::NotNeeded));

        // In the environment only: still absent, the hub does not read it.
        let anthropic = get(&checks, "anthropic");
        assert!(!anthropic.ok);
        assert_eq!(anthropic.key, Some(Key::Absent));
        assert_eq!(
            anthropic.hint.as_deref(),
            Some(
                "ANTHROPIC_API_KEY is set, but the hub reads keys from its vault only: printenv ANTHROPIC_API_KEY | mphd vault set anthropic"
            )
        );
        assert!(
            get(&checks, "google")
                .hint
                .as_deref()
                .unwrap()
                .starts_with("GEMINI_API_KEY is set")
        );
        let zhipu = get(&checks, "zhipu-cn");
        assert_eq!(
            zhipu.problem.as_deref(),
            Some("no key `zhipu-cn` in the vault")
        );
        assert_eq!(zhipu.hint.as_deref(), Some("mphd vault set zhipu-cn"));
    }

    #[tokio::test]
    async fn every_engine_is_reported_once() {
        let checks = check(&machine(&[], &[], &[])).await;
        let names: BTreeSet<_> = checks.iter().map(|c| c.name).collect();
        assert_eq!(names.len(), checks.len());
        assert_eq!(
            checks.len(),
            HARNESSES.len() + PROVIDERS.len() + REMOTES.len()
        );
        assert!(checks.iter().all(|c| c.ok || c.hint.is_some()));
    }

    #[tokio::test]
    async fn the_report_shows_presence_never_a_key() {
        let dir = temp("report");
        let vault = Vault {
            home: dir.clone(),
            backend: Backend::File,
        };
        vault.set("openai", "sk-doctor-secret-value").unwrap();
        let mut machine = machine(&[], &[], &[]);
        machine.keys = vault.names().unwrap();
        let report = Report {
            home: dir.clone(),
            engines: check(&machine).await,
        };
        let json = serde_json::to_string(&report).unwrap();
        let text = text(&report);
        for shown in [&json, &text] {
            assert!(!shown.contains("sk-doctor"), "{shown}");
        }
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        let openai = value["engines"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["name"] == "openai")
            .unwrap();
        assert_eq!(openai["key"], "present");
        assert!(text.contains("openai         OpenAI                 key present"));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
