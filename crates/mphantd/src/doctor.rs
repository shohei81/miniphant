//! `mphd doctor`: which coding agents the hub finds on this machine, and
//! what keeps its terminals, its service or its relay from working, with a
//! line on how to fix each. It only looks: it writes nothing, not even the
//! hub's home, starts no terminal host and reaches no network. A harness
//! asked for its version may set up its own cache directories, as OpenCode
//! does. What it knows of the services also starts them, for `mphd join`
//! alone ([`start_service`]).
//!
//! A harness needs its program on `PATH`. One this shell finds may still be
//! missing from the PATH of the hub's service, the launch agent or systemd
//! user unit it was installed as; that is a warning.

use std::ffi::{OsStr, OsString};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use mphant_protocol::login::RelayAt;
use mphant_term::Incompatible;
use serde::Serialize;
use tokio::io::AsyncReadExt;
use tokio::process::Command;

use crate::agents::KNOWN;
use crate::peer;

/// How long a harness has to print its version.
const VERSION_TIMEOUT: Duration = Duration::from_secs(3);

/// How long launchd or systemd has to take a service on.
const MANAGER_TIMEOUT: Duration = Duration::from_secs(20);

/// Harnesses not asked for `--version`, which may do more than print it:
/// Grok Build updates itself when it starts unless told not to, and Hermes
/// looks for a newer release.
const NO_VERSION: &[&str] = &["grok", "hermes"];

/// The most of a `--version` answer read.
const VERSION_BYTES: u64 = 4096;

/// Programs that know folders to propose for a new session, and where they
/// come from. The hub does without them.
const FOLDERS: &[(&str, &str)] = &[
    ("zoxide", "https://github.com/ajeetdsouza/zoxide"),
    ("ghq", "https://github.com/x-motemen/ghq"),
];

/// The launch agent `packaging/install.sh` writes.
const SCRIPT_LABEL: &str = "dev.miniphant.hub";
/// The launch agent the Mac app writes: in `LaunchAgents` when the hub
/// starts at login, in the app's support directory when it does not.
const APP_LABEL: &str = "dev.miniphant.app.hub";
/// The systemd user unit `packaging/install.sh` writes.
const UNIT: &str = "mphd.service";

/// What was found of one harness.
#[derive(Debug, Serialize)]
struct Check {
    name: &'static str,
    title: &'static str,
    ok: bool,
    /// The program it is started with.
    program: &'static str,
    /// Where that program was found on `PATH`.
    path: Option<PathBuf>,
    /// The first line it printed for `--version`, when asked.
    version: Option<String>,
    /// What is wrong, when something is.
    problem: Option<String>,
    /// One line on how to fix it.
    hint: Option<String>,
    /// What may go wrong even though it is there.
    warnings: Vec<Warning>,
}

/// A program whose folders the hub proposes for new sessions.
#[derive(Debug, Serialize)]
struct Source {
    name: &'static str,
    path: Option<PathBuf>,
    #[serde(skip)]
    from: &'static str,
}

#[derive(Debug, Serialize)]
struct Warning {
    problem: String,
    /// One line on how to fix it.
    hint: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Manager {
    Launchd,
    Systemd,
}

impl Manager {
    /// The PATH a hub gets when its service sets none.
    fn default_path(self) -> &'static str {
        match self {
            Manager::Launchd => "/usr/bin:/bin:/usr/sbin:/sbin",
            // The user manager's own, unless something imported another.
            Manager::Systemd => "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin",
        }
    }

    fn noun(self) -> &'static str {
        match self {
            Manager::Launchd => "launch agent",
            Manager::Systemd => "systemd user unit",
        }
    }
}

/// A hub service installed on this machine, read from its file.
#[derive(Debug, Serialize)]
struct Service {
    manager: Manager,
    /// The launch agent's label or the unit's name.
    name: &'static str,
    file: PathBuf,
    /// The PATH it sets for the hub; none means the manager's default.
    path: Option<String>,
    /// Why its PATH could not be read; then no harness is compared with it.
    problem: Option<String>,
    /// The file that set `path`: a drop-in may override the unit.
    #[serde(skip)]
    path_from: PathBuf,
}

impl Service {
    /// How to put `dir` on the PATH the hub runs with.
    fn fix(&self, dir: &Path) -> String {
        let dir = dir.display();
        let file = self.path_from.display();
        match (self.manager, self.name) {
            (Manager::Launchd, APP_LABEL) => format!(
                "put {dir} on PATH in your login shell's profile, then quit and reopen Miniphant and stop and start its hub: the app writes the agent's PATH from your login shell's"
            ),
            (Manager::Launchd, label) => format!(
                "add {dir} to PATH in the EnvironmentVariables of {file}, then: launchctl bootout gui/$(id -u)/{label}; launchctl bootstrap gui/$(id -u) {file}"
            ),
            (Manager::Systemd, unit) => format!(
                "add {dir} to PATH in an Environment= line under [Service] in {file}, then: systemctl --user daemon-reload && systemctl --user restart {unit}"
            ),
        }
    }

    /// Has its manager start the hub; whether that took it.
    async fn start(&self) -> bool {
        match self.manager {
            Manager::Launchd => {
                // SAFETY: always succeeds, and touches no memory.
                let domain = format!("gui/{}", unsafe { libc::getuid() });
                let job = format!("{domain}/{}", self.name);
                let loaded = ["kickstart".as_ref(), job.as_ref()];
                let load = ["bootstrap".as_ref(), domain.as_ref(), self.file.as_os_str()];
                // Loading it starts it. Neither works while the user is not
                // logged in at the Mac itself.
                asked("launchctl", &loaded).await || asked("launchctl", &load).await
            }
            Manager::Systemd => {
                let start = ["--user".as_ref(), "start".as_ref(), self.name.as_ref()];
                asked("systemctl", &start).await
            }
        }
    }
}

async fn asked(manager: &str, args: &[&OsStr]) -> bool {
    let mut command = Command::new(manager);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let done = tokio::time::timeout(MANAGER_TIMEOUT, command.status()).await;
    matches!(done, Ok(Ok(status)) if status.success())
}

/// Has the hub started as the service it is installed as, if it is; whether a
/// service manager took it on.
pub(crate) async fn start_service() -> bool {
    let Some(home) = var("HOME") else {
        return false;
    };
    for service in services(&home, var("XDG_CONFIG_HOME").as_deref()) {
        if service.start().await {
            return true;
        }
    }
    false
}

#[derive(Serialize)]
struct Report {
    home: PathBuf,
    harnesses: Vec<Check>,
    folders: Vec<Source>,
    terminals: Terminals,
    services: Vec<Service>,
    relay: Relay,
}

/// The process that holds the terminals.
#[derive(Debug, Default, Serialize)]
struct Terminals {
    /// Its process, when it runs.
    pid: Option<u32>,
    sessions: usize,
    warning: Option<Warning>,
}

/// The relay, as the files in the hub's home record it.
#[derive(Debug, Serialize)]
struct Relay {
    /// `public`, `off`, or the address of one of the user's own.
    relay: Option<String>,
    /// Whether the hub last said it is connected to it; none while it needs
    /// none, or does not run.
    connected: Option<bool>,
    warning: Option<Warning>,
}

/// Whether macOS's firewall is on and told to block this program. With a relay
/// that costs nothing: there the hub sends the first packet of a direct way.
async fn firewalled() -> bool {
    let Ok(program) = std::env::current_exe().and_then(std::fs::canonicalize) else {
        return false;
    };
    // Not there on other systems.
    let asked = Command::new("/usr/libexec/ApplicationFirewall/socketfilterfw")
        .args(["--getglobalstate", "--getappblocked"])
        .arg(program)
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output();
    let Ok(Ok(output)) = tokio::time::timeout(VERSION_TIMEOUT, asked).await else {
        return false;
    };
    let said = String::from_utf8_lossy(&output.stdout);
    said.contains("is enabled") && said.contains("is blocked")
}

/// What the checks look at, so the tests can bring their own.
struct Machine {
    /// `PATH`, as the hub would search it.
    path: Option<OsString>,
    version_timeout: Duration,
    /// The hub services installed, whose PATH is compared with `path`.
    services: Vec<Service>,
}

/// An environment variable that is set to something.
fn var(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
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
    let user_home = var("HOME");
    let services = match &user_home {
        Some(user_home) => services(user_home, var("XDG_CONFIG_HOME").as_deref()),
        None => Vec::new(),
    };
    let machine = Machine {
        path: std::env::var_os("PATH"),
        version_timeout: VERSION_TIMEOUT,
        services,
    };
    let mut relay = relay(&home);
    if relay.relay.as_deref() == Some("off") && firewalled().await {
        relay.warning = Some(Warning {
            problem: "the firewall of macOS drops what other machines send mphd, and without a relay they have no other way in"
                .to_owned(),
            hint: "allow incoming connections for mphd in System Settings › Network › Firewall › Options, or choose a relay with `mphd relay public`"
                .to_owned(),
        });
    }
    let report = Report {
        harnesses: check(&machine).await,
        folders: sources(machine.path.as_deref()),
        terminals: terminals(&home).await,
        services: machine.services,
        relay,
        home,
    };
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        print!("{}", text(&report));
    }
    Ok(())
}

async fn check(machine: &Machine) -> Vec<Check> {
    let harnesses = KNOWN.iter().map(|harness| async move {
        let program = harness.program;
        let mut check = Check {
            name: harness.name,
            title: harness.title,
            ok: false,
            program,
            path: None,
            version: None,
            problem: None,
            hint: None,
            warnings: Vec::new(),
        };
        match find(machine.path.as_deref(), program) {
            Found::Runnable(path) => {
                if !NO_VERSION.contains(&harness.name) {
                    check.version = version(&path, machine.version_timeout).await;
                }
                check
                    .warnings
                    .extend(service_warnings(&machine.services, program, &path));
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
    futures_util::future::join_all(harnesses).await
}

fn sources(path: Option<&OsStr>) -> Vec<Source> {
    FOLDERS
        .iter()
        .map(|&(name, from)| Source {
            name,
            path: match find(path, name) {
                Found::Runnable(path) => Some(path),
                _ => None,
            },
            from,
        })
        .collect()
}

/// What the process that holds the terminals says of itself. None is
/// started, and the hub keeps its hold on one that runs.
async fn terminals(home: &Path) -> Terminals {
    let problem = match mphant_term::running(home).await {
        Ok(None) => return Terminals::default(),
        Ok(Some(running)) => {
            return Terminals {
                pid: Some(running.pid),
                sessions: running.terminals.len(),
                warning: None,
            };
        }
        Err(e) => e,
    };
    let hint = if problem.is::<Incompatible>() {
        "finish what runs in its sessions, then end them with `mphd terminals stop`; the hub starts one of its own"
    } else {
        "end it with `mphd terminals stop`, and every session with it; the hub starts another"
    };
    Terminals {
        warning: Some(Warning {
            problem: format!("{problem:#}"),
            hint: hint.to_owned(),
        }),
        ..Terminals::default()
    }
}

/// What the hub's home says about its relay, with a warning when it keeps
/// devices from getting through. Only reads files; the relay is not asked.
fn relay(home: &Path) -> Relay {
    let (relay, own) = match peer::relay(home) {
        Ok(None) => ("off".to_owned(), false),
        Ok(Some(RelayAt::Public { .. })) => ("public".to_owned(), false),
        Ok(Some(RelayAt::Own { url, .. })) => (url, true),
        Err(error) => {
            return Relay {
                relay: None,
                connected: None,
                warning: Some(Warning {
                    problem: format!("{error:#}"),
                    hint: "choose again with `mphd relay public`, `mphd relay <url>` or `mphd relay off`"
                        .to_owned(),
                }),
            };
        }
    };
    let state = peer::relay_state(home);
    let warning = state
        .as_ref()
        .and_then(|state| state.problem.as_ref())
        .map(|problem| Warning {
            problem: format!(
                "{problem}; devices of other machines reach this one only where a direct way leads to it"
            ),
            hint: if own {
                "the relay must be up, reachable from here and take the token given with `mphd relay <url> --token <token>`"
            } else {
                "this machine may be offline, or its network keep it from the relays (docs/relay.md)"
            }
            .to_owned(),
        });
    Relay {
        relay: Some(relay),
        connected: state.map(|state| state.connected),
        warning,
    }
}

/// A warning for each readable service that would not find `program`,
/// which this shell finds at `found`.
fn service_warnings(services: &[Service], program: &str, found: &Path) -> Vec<Warning> {
    let dir = found.parent().unwrap_or(found);
    services
        .iter()
        .filter(|service| service.problem.is_none())
        .filter_map(|service| {
            let path = service
                .path
                .as_deref()
                .unwrap_or(service.manager.default_path());
            if matches!(find(Some(OsStr::new(path)), program), Found::Runnable(_)) {
                return None;
            }
            let what = service.manager.noun();
            let file = service.file.display();
            let problem = match &service.path {
                Some(_) => format!(
                    "`{program}` is on this shell's PATH but not on the PATH of the hub's {what} `{file}`"
                ),
                None => format!(
                    "the hub's {what} `{file}` sets no PATH, so the hub runs with {path}, which lacks `{program}`"
                ),
            };
            Some(Warning {
                problem,
                hint: service.fix(dir),
            })
        })
        .collect()
}

/// The hub services installed for the user whose home is `home`: the
/// launch agents of `install.sh` and of the Mac app, and the systemd user
/// unit of `install.sh`. Only read.
fn services(home: &Path, xdg_config_home: Option<&Path>) -> Vec<Service> {
    let agents = home.join("Library/LaunchAgents");
    let launchd = [
        (SCRIPT_LABEL, agents.join(format!("{SCRIPT_LABEL}.plist"))),
        (APP_LABEL, agents.join(format!("{APP_LABEL}.plist"))),
        (
            APP_LABEL,
            home.join("Library/Application Support/dev.miniphant.app")
                .join(format!("{APP_LABEL}.plist")),
        ),
    ];
    let mut found = Vec::new();
    for (label, file) in launchd {
        let (path, problem) = match std::fs::read(&file) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => (None, Some(format!("cannot read it: {error}"))),
            Ok(bytes) => match launchd_path(&bytes) {
                Ok(path) => (path, None),
                Err(problem) => (None, Some(format!("cannot read its PATH: {problem}"))),
            },
        };
        found.push(Service {
            manager: Manager::Launchd,
            name: label,
            path_from: file.clone(),
            file,
            path,
            problem,
        });
    }
    let units = xdg_config_home
        .map(Path::to_path_buf)
        .unwrap_or_else(|| home.join(".config"))
        .join("systemd/user");
    let file = units.join(UNIT);
    match std::fs::read_to_string(&file) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => found.push(Service {
            manager: Manager::Systemd,
            name: UNIT,
            path_from: file.clone(),
            file,
            path: None,
            problem: Some(format!("cannot read it: {error}")),
        }),
        Ok(text) => {
            let mut path = None;
            let mut path_from = file.clone();
            systemd_path(&text, home, &mut path);
            // Drop-ins, as `systemctl --user edit` writes them, override
            // the unit in the order of their names.
            let mut drop_ins: Vec<PathBuf> = std::fs::read_dir(units.join(format!("{UNIT}.d")))
                .into_iter()
                .flatten()
                .flatten()
                .map(|entry| entry.path())
                .filter(|p| p.extension().is_some_and(|e| e == "conf"))
                .collect();
            drop_ins.sort();
            for drop_in in drop_ins {
                if let Ok(text) = std::fs::read_to_string(&drop_in)
                    && systemd_path(&text, home, &mut path)
                {
                    path_from = drop_in;
                }
            }
            found.push(Service {
                manager: Manager::Systemd,
                name: UNIT,
                file,
                path,
                problem: None,
                path_from,
            });
        }
    }
    found
}

/// The PATH in the `EnvironmentVariables` of an XML property list, as
/// `install.sh` and the Mac app write it.
fn launchd_path(bytes: &[u8]) -> Result<Option<String>, String> {
    if bytes.starts_with(b"bplist") {
        return Err("it is a binary property list; `plutil -p` shows it".to_owned());
    }
    let text = std::str::from_utf8(bytes).map_err(|_| "it is not UTF-8 text".to_owned())?;
    let after = |within: &str, key: &str| -> Option<usize> {
        let tag = format!("<key>{key}</key>");
        within.find(&tag).map(|at| at + tag.len())
    };
    let Some(at) = after(text, "EnvironmentVariables") else {
        return Ok(None);
    };
    let rest = text[at..].trim_start();
    if rest.starts_with("<dict/>") {
        return Ok(None);
    }
    let body = rest
        .strip_prefix("<dict>")
        .and_then(|body| body.split_once("</dict>"))
        .ok_or_else(|| "its EnvironmentVariables is not a dictionary".to_owned())?
        .0;
    let Some(at) = after(body, "PATH") else {
        return Ok(None);
    };
    let value = body[at..].trim_start();
    if value.starts_with("<string/>") {
        return Ok(Some(String::new()));
    }
    let value = value
        .strip_prefix("<string>")
        .and_then(|value| value.split_once("</string>"))
        .ok_or_else(|| "its PATH is not a string".to_owned())?
        .0;
    Ok(Some(unescape_xml(value)))
}

fn unescape_xml(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let Some(end) = rest.find(';') else { break };
        let entity = &rest[1..end];
        let ch = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => entity
                .strip_prefix("#x")
                .map(|hex| u32::from_str_radix(hex, 16))
                .or_else(|| entity.strip_prefix('#').map(str::parse))
                .and_then(Result::ok)
                .and_then(char::from_u32),
        };
        match ch {
            Some(ch) => {
                out.push(ch);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Applies the `Environment=` lines of the `[Service]` section of a unit
/// or drop-in to `path`, as systemd would; whether any of them touched it.
fn systemd_path(text: &str, home: &Path, path: &mut Option<String>) -> bool {
    let mut touched = false;
    let mut service = false;
    let mut line = String::new();
    for raw in text.lines() {
        let part = raw.trim();
        if line.is_empty() && (part.starts_with('#') || part.starts_with(';')) {
            continue;
        }
        if let Some(part) = part.strip_suffix('\\') {
            line.push_str(part);
            line.push(' ');
            continue;
        }
        line.push_str(part);
        let whole = std::mem::take(&mut line);
        if whole.starts_with('[') {
            service = whole == "[Service]";
            continue;
        }
        let Some((key, value)) = whole.split_once('=') else {
            continue;
        };
        if !service || key.trim() != "Environment" {
            continue;
        }
        let value = value.trim();
        if value.is_empty() {
            // An empty assignment drops everything set before.
            touched |= path.take().is_some();
            continue;
        }
        for word in systemd_words(&systemd_specifiers(value, home)) {
            if let Some(value) = word.strip_prefix("PATH=") {
                *path = Some(value.to_owned());
                touched = true;
            }
        }
    }
    touched
}

/// `%h` and `%%` expanded; the other specifiers have no business in a PATH.
fn systemd_specifiers(value: &str, home: &Path) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        if ch != '%' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('%') => out.push('%'),
            Some('h') => out.push_str(&home.to_string_lossy()),
            Some(other) => {
                out.push('%');
                out.push(other);
            }
            None => out.push('%'),
        }
    }
    out
}

/// The words of an `Environment=` value: split at blanks, quotes removed.
fn systemd_words(value: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut started = false;
    let mut quote = None;
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        match (ch, quote) {
            ('\\', _) => {
                word.extend(chars.next());
                started = true;
            }
            (c, Some(q)) if c == q => quote = None,
            ('"' | '\'', None) => {
                quote = Some(ch);
                started = true;
            }
            (c, None) if c.is_whitespace() => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            (c, _) => {
                word.push(c);
                started = true;
            }
        }
    }
    if started {
        words.push(word);
    }
    words
}

fn install_hint(name: &str, title: &str, program: &str) -> String {
    match name {
        "claude" => "npm install -g @anthropic-ai/claude-code".to_owned(),
        "codex" => "npm install -g @openai/codex".to_owned(),
        "opencode" => "npm install -g opencode-ai".to_owned(),
        "gemini" => "npm install -g @google/gemini-cli".to_owned(),
        _ => format!("install {title} and put `{program}` on the PATH the hub runs with"),
    }
}

pub(crate) enum Found {
    Runnable(PathBuf),
    /// A file of that name, but none that may be run.
    NotExecutable(PathBuf),
    Nothing,
}

/// Where `program` would be started from, searched like `execvp` does:
/// the first executable file of that name in `path`.
pub(crate) fn find(path: Option<&std::ffi::OsStr>, program: &str) -> Found {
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
    let mut child = Command::new(program)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let group = i32::try_from(child.id()?).ok()?;
    let mut stdout = child.stdout.take()?.take(VERSION_BYTES);
    let mut stderr = child.stderr.take()?.take(VERSION_BYTES);
    let answer = async {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let (read_out, read_err) =
            tokio::join!(stdout.read_to_end(&mut out), stderr.read_to_end(&mut err));
        read_out.ok()?;
        read_err.ok()?;
        if !child.wait().await.ok()?.success() {
            return None;
        }
        first_line(&out).or_else(|| first_line(&err))
    };
    let answered = tokio::time::timeout(timeout, answer).await;
    if answered.is_err() {
        // SAFETY: the group's leader was not waited for, so its number is
        // still this group's.
        unsafe { libc::killpg(group, libc::SIGKILL) };
    }
    answered.ok().flatten()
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
        "Coding agents on this machine (hub home {})\n",
        report.home.display()
    );
    for check in &report.harnesses {
        let state = match (check.ok, check.warnings.is_empty()) {
            (false, _) => "missing",
            (true, true) => "ok",
            (true, false) => "warn",
        };
        let detail = match (&check.problem, &check.path, &check.version) {
            (Some(problem), _, _) => problem.clone(),
            (None, Some(path), Some(version)) => format!("{} ({version})", path.display()),
            (None, Some(path), None) => path.display().to_string(),
            (None, None, _) => String::new(),
        };
        let _ = writeln!(
            out,
            "  {state:<8} {:<10} {:<14} {detail}",
            check.name, check.title
        );
        if let Some(hint) = &check.hint {
            let _ = writeln!(out, "  {:<8} fix: {hint}", "");
        }
        for warning in &check.warnings {
            warned(&mut out, warning);
        }
    }
    out.push_str("\nFolders proposed for a new session, beside the recent ones\n");
    for source in &report.folders {
        let _ = match &source.path {
            Some(path) => writeln!(out, "  {:<8} {:<10} {}", "ok", source.name, path.display()),
            None => writeln!(
                out,
                "  {:<8} {:<10} not on PATH; optional: {}",
                "-", source.name, source.from
            ),
        };
    }
    out.push_str("\nTerminals: the process that keeps the sessions, apart from the hub\n");
    let terminals = &report.terminals;
    match (terminals.pid, &terminals.warning) {
        (_, Some(warning)) => warned(&mut out, warning),
        (Some(pid), None) => {
            let _ = writeln!(
                out,
                "  {:<8} process {pid}, sessions: {}",
                "ok", terminals.sessions
            );
        }
        (None, None) => out.push_str("  -        not running; the hub starts it\n"),
    }
    if report.services.is_empty() {
        out.push_str(
            "\nPATH is this command's; found no hub service to compare it with: a hub started another way may run with another.\n",
        );
    } else {
        out.push_str("\nHub services: the PATH they start the hub with, compared above\n");
    }
    for service in &report.services {
        let manager = match service.manager {
            Manager::Launchd => "launchd",
            Manager::Systemd => "systemd",
        };
        let _ = writeln!(
            out,
            "  {manager:<8} {:<22} {}",
            service.name,
            service.file.display()
        );
        let detail = match (&service.problem, &service.path) {
            (Some(problem), _) => problem.clone(),
            (None, Some(path)) => format!("PATH {path}"),
            (None, None) => format!("sets no PATH: runs with {}", service.manager.default_path()),
        };
        let _ = writeln!(out, "  {:<8} {detail}", "");
    }
    out.push_str("\nRelay\n");
    let relay = &report.relay;
    let connected = match relay.connected {
        None => "",
        Some(true) => ": connected",
        Some(false) if relay.warning.is_none() => ": connecting",
        Some(false) => ": not connected",
    };
    let _ = writeln!(
        out,
        "  {}{connected}",
        relay.relay.as_deref().unwrap_or("unknown")
    );
    if let Some(warning) = &relay.warning {
        warned(&mut out, warning);
    }
    out
}

fn warned(out: &mut String, warning: &Warning) {
    use std::fmt::Write;

    let _ = writeln!(out, "  {:<8} warning: {}", "", warning.problem);
    let _ = writeln!(out, "  {:<8} fix: {}", "", warning.hint);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn script(dir: &Path, name: &str, body: &str, mode: u32) {
        let path = dir.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn find_takes_the_first_executable_in_path_order() {
        let root = temp("find");
        let (first, second) = (root.join("a"), root.join("b"));
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        let only_first = std::env::join_paths([&first]).unwrap();
        let both = std::env::join_paths([&first, &second]).unwrap();
        let runnable = |path: &std::ffi::OsStr| match find(Some(path), "engine") {
            Found::Runnable(at) => Some(at),
            _ => None,
        };

        script(&first, "engine", "", 0o644);
        assert!(
            matches!(find(Some(&only_first), "engine"), Found::NotExecutable(at) if at == first.join("engine"))
        );
        script(&second, "engine", "", 0o755);
        assert_eq!(runnable(&both), Some(second.join("engine")));
        script(&first, "engine", "", 0o755);
        assert_eq!(runnable(&both), Some(first.join("engine")));
        assert_eq!(runnable(&only_first), Some(first.join("engine")));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn find_skips_empty_entries_and_needs_a_path() {
        let root = temp("find-empty");
        script(&root, "engine", "", 0o755);
        // An empty entry would be the current directory; it is never searched.
        assert!(matches!(
            find(Some(std::ffi::OsStr::new(":")), "engine"),
            Found::Nothing
        ));
        let mut with_empty = std::ffi::OsString::from(":");
        with_empty.push(&root);
        assert!(
            matches!(find(Some(&with_empty), "engine"), Found::Runnable(at) if at == root.join("engine"))
        );
        assert!(matches!(find(None, "engine"), Found::Nothing));
        std::fs::remove_dir_all(&root).unwrap();
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mphd-doctor-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn machine(path: &[&Path]) -> Machine {
        Machine {
            path: Some(std::env::join_paths(path).unwrap()),
            version_timeout: Duration::from_secs(20),
            services: Vec::new(),
        }
    }

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// A launch agent as `install.sh` writes it, with `path` for its PATH.
    fn agent(label: &str, path: Option<&str>) -> String {
        let path = path
            .map(|p| format!("\t\t<key>PATH</key>\n\t\t<string>{p}</string>\n"))
            .unwrap_or_default();
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\">\n<dict>\n\t<key>Label</key>\n\t<string>{label}</string>\n\t<key>EnvironmentVariables</key>\n\t<dict>\n\t\t<key>HOME</key>\n\t\t<string>/home/ann</string>\n{path}\t\t<key>MPHANT_LISTEN</key>\n\t\t<string>127.0.0.1:7777</string>\n\t</dict>\n\t<key>KeepAlive</key>\n\t<dict>\n\t\t<key>SuccessfulExit</key>\n\t\t<false/>\n\t</dict>\n</dict>\n</plist>\n"
        )
    }

    #[test]
    fn hub_services_are_read_from_their_files() {
        let home = temp("services-home");
        let xdg = temp("services-xdg");
        assert!(services(&home, None).is_empty());

        write(
            &home.join("Library/LaunchAgents/dev.miniphant.hub.plist"),
            &agent(SCRIPT_LABEL, Some("/opt/a&amp;b:/usr/bin")),
        );
        write(
            &home.join("Library/Application Support/dev.miniphant.app/dev.miniphant.app.hub.plist"),
            &agent(APP_LABEL, None),
        );
        // In the home's .config, which XDG_CONFIG_HOME moves elsewhere.
        write(
            &home.join(".config/systemd/user/mphd.service"),
            "[Service]\nEnvironment=\"PATH=/ignored\"\n",
        );
        let units = xdg.join("systemd/user");
        write(
            &units.join("mphd.service"),
            "[Unit]\nEnvironment=PATH=/not-a-service-line\n\n[Service]\nExecStart=/bin/mphd\n# Environment=PATH=/commented\nEnvironment=MPHANT_VAULT=file \\\n  \"PATH=%h/.local/bin:/with space:100%%\"\n",
        );

        let found = services(&home, Some(&xdg));
        assert_eq!(found.len(), 3, "{found:?}");
        assert_eq!(found[0].manager, Manager::Launchd);
        assert_eq!(found[0].name, SCRIPT_LABEL);
        assert_eq!(found[0].path.as_deref(), Some("/opt/a&b:/usr/bin"));
        assert_eq!(found[1].name, APP_LABEL);
        assert_eq!(found[1].path, None);
        assert!(found[1].problem.is_none());
        assert_eq!(found[2].manager, Manager::Systemd);
        assert_eq!(found[2].file, units.join("mphd.service"));
        assert_eq!(
            found[2].path.as_deref(),
            Some(format!("{}/.local/bin:/with space:100%", home.display()).as_str())
        );

        // A drop-in overrides the unit, and fixing it means editing it.
        let drop_in = units.join("mphd.service.d/override.conf");
        write(&drop_in, "[Service]\nEnvironment=PATH=/from/drop-in\n");
        let found = services(&home, Some(&xdg));
        assert_eq!(found[2].path.as_deref(), Some("/from/drop-in"));
        assert!(
            found[2]
                .fix(Path::new("/x"))
                .contains(&drop_in.display().to_string())
        );
        // An empty assignment drops it again.
        write(&drop_in, "[Service]\nEnvironment=\n");
        assert_eq!(services(&home, Some(&xdg))[2].path, None);

        // A binary property list is not compared, but said so.
        write(
            &home.join("Library/LaunchAgents/dev.miniphant.hub.plist"),
            "bplist00\u{1}",
        );
        let found = services(&home, Some(&xdg));
        assert!(found[0].problem.as_deref().unwrap().contains("binary"));
        std::fs::remove_dir_all(home).unwrap();
        std::fs::remove_dir_all(xdg).unwrap();
    }

    #[tokio::test]
    async fn harnesses_missing_from_a_service_path_are_warned_about() {
        let shell = temp("service-shell");
        let service_bin = temp("service-bin");
        let home = temp("service-home");
        script(&shell, "omp", "echo 1", 0o755);
        script(&shell, "claude", "echo 1", 0o755);
        script(&service_bin, "claude", "echo 1", 0o755);
        let plist = home.join("Library/LaunchAgents/dev.miniphant.hub.plist");
        write(
            &plist,
            &agent(SCRIPT_LABEL, Some(&service_bin.display().to_string())),
        );
        write(
            &home.join("Library/LaunchAgents/dev.miniphant.app.hub.plist"),
            &agent(APP_LABEL, None),
        );
        let unit = home.join(".config/systemd/user/mphd.service");
        write(&unit, "[Service]\nExecStart=/bin/mphd\n");
        let mut machine = machine(&[&shell]);
        machine.services = services(&home, None);
        assert_eq!(machine.services.len(), 3);

        let checks = check(&machine).await;
        // On the service's PATH too: nothing to say about the agent.
        let claude = get(&checks, "claude");
        assert!(claude.ok);
        assert_eq!(claude.warnings.len(), 2, "{:?}", claude.warnings);
        assert!(
            claude
                .warnings
                .iter()
                .all(|w| w.problem.contains("sets no PATH"))
        );

        let omp = get(&checks, "omp");
        assert!(omp.ok);
        let [script_agent, app_agent, unit_warning] = &omp.warnings[..] else {
            panic!("{:?}", omp.warnings);
        };
        assert_eq!(
            script_agent.problem,
            format!(
                "`omp` is on this shell's PATH but not on the PATH of the hub's launch agent `{}`",
                plist.display()
            )
        );
        assert!(script_agent.hint.starts_with(&format!(
            "add {} to PATH in the EnvironmentVariables of {}",
            shell.display(),
            plist.display()
        )));
        assert!(
            script_agent
                .hint
                .contains("launchctl bootout gui/$(id -u)/dev.miniphant.hub")
        );
        assert!(app_agent.problem.contains("/usr/bin:/bin:/usr/sbin:/sbin"));
        assert!(app_agent.hint.contains("reopen Miniphant"));
        assert!(unit_warning.problem.contains("systemd user unit"));
        assert!(
            unit_warning.hint.ends_with(
                "systemctl --user daemon-reload && systemctl --user restart mphd.service"
            )
        );

        let report = Report {
            home: home.clone(),
            harnesses: checks,
            folders: sources(machine.path.as_deref()),
            terminals: Terminals::default(),
            services: machine.services,
            relay: relay(&home),
        };
        let value: serde_json::Value = serde_json::to_value(&report).unwrap();
        assert_eq!(value["services"][0]["manager"], "launchd");
        assert_eq!(value["services"][0]["name"], SCRIPT_LABEL);
        assert_eq!(value["services"][1]["path"], serde_json::Value::Null);
        assert_eq!(value["services"][2]["manager"], "systemd");
        let text = text(&report);
        assert!(text.contains("Hub services"), "{text}");
        assert!(text.contains("sets no PATH: runs with /usr/bin:/bin:/usr/sbin:/sbin"));
        for dir in [shell, service_bin, home] {
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn systemd_words_unquote_like_systemd() {
        assert_eq!(
            systemd_words(r#"A=1 "PATH=/a b" 'C=x"y' D=e\ f"#),
            ["A=1", "PATH=/a b", "C=x\"y", "D=e f"]
        );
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
        script(&second, "codex", "echo 10.9.2 >&2", 0o755);
        // Grok is never asked: its version would fail the test.
        script(&second, "grok", "exit 1", 0o755);
        script(&second, "omp", "exit 3", 0o755);
        script(&first, "claude", "echo 1", 0o600);
        let checks = check(&machine(&[&first, &second])).await;

        let opencode = get(&checks, "opencode");
        assert!(opencode.ok);
        assert_eq!(
            opencode.path.as_deref(),
            Some(second.join("opencode").as_path())
        );
        assert_eq!(opencode.version.as_deref(), Some("opencode 1.2.3[0m"));
        assert_eq!(get(&checks, "codex").version.as_deref(), Some("10.9.2"));
        let grok = get(&checks, "grok");
        assert!(grok.ok && grok.version.is_none());
        // On PATH but its version failed: usable all the same.
        let omp = get(&checks, "omp");
        assert!(omp.ok && omp.version.is_none());

        let claude = get(&checks, "claude");
        assert!(!claude.ok);
        assert_eq!(
            claude.hint.as_deref(),
            Some(format!("chmod +x {}", first.join("claude").display()).as_str())
        );
        std::fs::remove_dir_all(first).unwrap();
        std::fs::remove_dir_all(second).unwrap();
    }

    #[tokio::test]
    async fn a_harness_that_hangs_on_version_is_cut_off() {
        let dir = temp("hang");
        script(&dir, "opencode", "sleep 30", 0o755);
        let started = std::time::Instant::now();
        let mut machine = machine(&[&dir]);
        machine.version_timeout = Duration::from_millis(500);
        let checks = check(&machine).await;
        assert!(started.elapsed() < Duration::from_secs(5));
        let opencode = get(&checks, "opencode");
        assert!(opencode.ok && opencode.version.is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn every_harness_is_reported_once_and_a_missing_one_with_a_fix() {
        let checks = check(&machine(&[])).await;
        assert_eq!(checks.len(), KNOWN.len());
        for check in &checks {
            let problem = format!("`{}` is not on PATH", check.program);
            assert_eq!(check.problem.as_deref(), Some(problem.as_str()));
            assert!(!check.ok && check.hint.is_some(), "{check:?}");
        }
    }

    #[test]
    fn a_relay_that_keeps_devices_out_is_read_from_the_home() {
        let home = temp("relay");
        let quiet = relay(&home);
        assert_eq!(
            (quiet.relay.as_deref(), quiet.connected),
            (Some("public"), None)
        );
        assert!(quiet.warning.is_none());

        peer::set_relay(&home, Some(&peer::own("relay.example", None).unwrap())).unwrap();
        let state = home.join("relay-state");
        write(
            &state,
            r#"{"connected":false,"problem":"the relay does not answer","since":100}"#,
        );
        let down = relay(&home);
        assert_eq!(down.relay.as_deref(), Some("https://relay.example"));
        assert_eq!(down.connected, Some(false));
        let warning = down.warning.unwrap();
        assert!(warning.problem.starts_with("the relay does not answer"));
        assert!(warning.hint.contains("--token"));

        write(
            &state,
            r#"{"url":"https://relay.example","connected":true,"problem":null,"since":100}"#,
        );
        let up = relay(&home);
        assert!(up.connected == Some(true) && up.warning.is_none());

        write(&home.join("relay.toml"), "use = 3\n");
        let broken = relay(&home).warning.unwrap();
        assert!(broken.problem.contains("relay.toml"), "{broken:?}");
        std::fs::remove_dir_all(home).unwrap();
    }
}
