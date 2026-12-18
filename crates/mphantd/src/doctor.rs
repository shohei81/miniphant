//! `mphd doctor`: which engines known by name could answer on this
//! machine, and how to fix the ones that cannot. It only looks: it writes
//! nothing, not even the hub's home, unlocks no secret and reaches no
//! network. A harness asked for its version may set up its own cache
//! directories, as OpenCode does.
//!
//! A harness needs its program on `PATH`. A model provider or remote agent
//! needs its key in the hub's vault, under the engine's name; whether one is
//! stored is told from the vault's list of names, so no secret is read.
//!
//! Two things a harness may run without and still be warned about: Grok
//! Build without herdr's hook, which tells herdr the session in a pane, and
//! a hub service — the launch agent or systemd user unit the hub was
//! installed as — whose PATH lacks a harness this shell finds.
//!
//! After the engines, the relay and remote MCP as the hub's home records
//! them: a relay the hub has not registered at, remote MCP turned on for a
//! relay that carries none or with no client to use it, and a client left
//! behind by a bot that is gone. Only the files are read, never the relay.

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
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
use crate::{bots, mcp, oauth_server, relay};

/// How long a harness has to print its version.
const VERSION_TIMEOUT: Duration = Duration::from_secs(3);

/// Harnesses not asked for `--version`, which may do more than print it:
/// Grok Build updates itself when it starts unless told not to, and Hermes
/// looks for a newer release.
const NO_VERSION: &[&str] = &["grok", "hermes"];

/// The most of a `--version` answer read.
const VERSION_BYTES: u64 = 4096;

/// The script `herdr integration install grok` writes in Grok's `hooks`
/// directory, beside the `herdr.json` that registers it.
const GROK_HOOK: &str = "herdr-agent-state.sh";

/// The launch agent `packaging/install.sh` writes.
const SCRIPT_LABEL: &str = "dev.miniphant.hub";
/// The launch agent the Mac app writes: in `LaunchAgents` when the hub
/// starts at login, in the app's support directory when it does not.
const APP_LABEL: &str = "dev.miniphant.app.hub";
/// The systemd user unit `packaging/install.sh` writes.
const UNIT: &str = "mphd.service";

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
    /// What may go wrong even though the engine could answer.
    warnings: Vec<Warning>,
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
}

#[derive(Serialize)]
struct Report {
    home: PathBuf,
    engines: Vec<Check>,
    services: Vec<Service>,
    remote: Remote,
}

/// The relay and remote MCP, as the files in the hub's home record them.
#[derive(Debug, Serialize)]
struct Remote {
    /// The relay the hub uses (`mphd relay <host>`).
    relay: Option<String>,
    /// Whether the hub last said it is registered at that relay; none when
    /// it has not reported on it.
    registered: Option<bool>,
    /// Whether remote MCP through the relay is on (`mphd relay mcp on`).
    mcp: bool,
    /// The remote agents allowed to call a bot's tools.
    clients: Vec<McpClient>,
    warnings: Vec<Warning>,
}

#[derive(Debug, Serialize)]
struct McpClient {
    name: String,
    bot: String,
    /// `token` (`mphd mcp token new`) or `oauth` (`mphd mcp oauth new`).
    kind: &'static str,
    /// Why the hub refuses it, as the hub's log says (`bots::bound`): its
    /// bot is gone or another bot of that name; none while it is accepted.
    refused: Option<String>,
    /// The refusal in the hub's words, with the commands that make it
    /// again for the bot there now.
    #[serde(skip)]
    refusal: Option<mcp::Refusal>,
}

impl McpClient {
    /// A client as the hub sees it: refused by the very rule the hub
    /// applies to each request, so the two never disagree.
    #[allow(clippy::too_many_arguments)]
    fn read(
        home: &Path,
        kind: &'static str,
        name: String,
        bot: String,
        incarnation: Option<&str>,
        created: u64,
        tools: &[String],
        redirects: &[String],
        secret: bool,
    ) -> Self {
        let refusal = bots::bound(home, &bot, incarnation, created)
            .err()
            .map(|e| {
                mcp::refused(
                    home,
                    &mcp::Registration {
                        kind,
                        name: &name,
                        bot: &bot,
                        tools,
                        redirects,
                        secret,
                    },
                    format!("{e:#}"),
                )
            });
        Self {
            refused: refusal.as_ref().map(|r| r.reason.clone()),
            name,
            bot,
            kind,
            refusal,
        }
    }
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
    /// Grok Build's config directory, where herdr installs its hook.
    grok: Option<PathBuf>,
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
    let user_home = var("HOME");
    // Where herdr looks for it, in its order.
    let grok = var("GROK_CONFIG_DIR")
        .or_else(|| var("GROK_HOME"))
        .or_else(|| user_home.as_ref().map(|h| h.join(".grok")));
    let services = match &user_home {
        Some(user_home) => services(user_home, var("XDG_CONFIG_HOME").as_deref()),
        None => Vec::new(),
    };
    let machine = Machine {
        path: std::env::var_os("PATH"),
        keys,
        env,
        version_timeout: VERSION_TIMEOUT,
        grok,
        services,
    };
    let engines = check(&machine).await;
    let remote = remote(&home);
    let report = Report {
        home,
        engines,
        services: machine.services,
        remote,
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
            warnings: Vec::new(),
        };
        match find(machine.path.as_deref(), program) {
            Found::Runnable(path) => {
                if !NO_VERSION.contains(&harness.name) {
                    check.version = version(&path, machine.version_timeout).await;
                }
                if harness.name == "grok"
                    && let Some(problem) = machine.grok.as_deref().and_then(grok_hook_problem)
                {
                    check.warnings.push(Warning {
                        problem,
                        hint: "herdr integration install grok".to_owned(),
                    });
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
            warnings: Vec::new(),
        }
    }));
    checks
}

/// What keeps herdr's Grok hook from running, looked at as
/// `herdr integration status` does: its script in `<grok>/hooks`, and
/// `hooks/herdr.json` naming it for the start of a session.
fn grok_hook_problem(grok: &Path) -> Option<String> {
    let hooks = grok.join("hooks");
    let script = hooks.join(GROK_HOOK);
    if !script.is_file() {
        return Some(format!(
            "herdr's Grok hook is not installed (no `{}`), so herdr cannot tell the Grok session in a pane",
            script.display()
        ));
    }
    let config = hooks.join("herdr.json");
    let registered = std::fs::read(&config)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .is_some_and(|config| {
            config["hooks"]["SessionStart"]
                .as_array()
                .into_iter()
                .flatten()
                .flat_map(|entry| entry["hooks"].as_array().into_iter().flatten())
                .filter_map(|hook| hook["command"].as_str())
                .any(|command| command.contains(GROK_HOOK))
        });
    (!registered).then(|| {
        format!(
            "herdr's Grok hook is not registered in `{}`, so herdr cannot tell the Grok session in a pane",
            config.display()
        )
    })
}

/// What the hub's home says about its relay and its remote MCP clients,
/// with a warning for each thing that keeps a device or a remote agent
/// from getting through. Only reads files; the relay is not asked.
fn remote(home: &Path) -> Remote {
    let mut warnings = Vec::new();
    let mut warn = |problem: String, hint: String| warnings.push(Warning { problem, hint });
    let settings = relay::configured(home).and_then(|host| Ok((host, relay::mcp_on(home)?)));
    let (relay_host, mcp_on) = match settings {
        Ok(settings) => settings,
        Err(error) => {
            warn(
                format!("{error:#}"),
                "point the hub at its relay again with `mphd relay <host>`, or `mphd relay off`"
                    .to_owned(),
            );
            (None, false)
        }
    };
    let mut clients = Vec::new();
    let mut all_read = true;
    match mcp::list(home) {
        Ok(tokens) => clients.extend(tokens.into_iter().map(|c| {
            let incarnation = c.bot_incarnation.as_deref();
            McpClient::read(
                home,
                "token",
                c.name,
                c.bot,
                incarnation,
                c.created,
                &c.tools,
                &[],
                false,
            )
        })),
        Err(error) => {
            all_read = false;
            warn(
                format!("{error:#}; no client's token is accepted while it cannot be read"),
                "restore it from a backup, or move it away and make the tokens again with `mphd mcp token new`"
                    .to_owned(),
            )
        }
    }
    match oauth_server::load(home) {
        Ok(kept) => clients.extend(kept.clients.into_iter().map(|c| {
            let incarnation = c.bot_incarnation.as_deref();
            let secret = c.secret_sha256.is_some();
            McpClient::read(
                home,
                "oauth",
                c.name,
                c.bot,
                incarnation,
                c.created,
                &c.tools,
                &c.redirect_uris,
                secret,
            )
        })),
        Err(error) => {
            all_read = false;
            warn(
                format!("{error:#}; no OAuth client can sign in while it cannot be read"),
                "restore it from a backup, or move it away and register the clients again with `mphd mcp oauth new`"
                    .to_owned(),
            )
        }
    }
    let mut registered = None;
    if let Some(host) = &relay_host {
        let state = relay::state(home).filter(|state| state.host == *host);
        match &state {
            None => warn(
                format!("the hub has not reported on the relay {host}, so devices cannot reach it there; is the hub running?"),
                "start the hub, which follows `mphd relay <host>` within a second, then `mphd relay status`".to_owned(),
            ),
            Some(state) if !state.registered => warn(
                format!(
                    "the hub is not registered at {host}: {}",
                    state.reason.as_deref().unwrap_or("no reason given")
                ),
                "the relay must be up and list this hub's id (`mphd relay id`) in its HUBS (relay/README.md); `mphd relay status` says since when".to_owned(),
            ),
            Some(state) if mcp_on && !state.mcp => warn(
                format!("remote MCP is on, but {host} did not say when the hub registered that it is a relay you deployed yourself, so it carries no MCP"),
                "deploy it again with relay/deploy.sh, which marks it SELF_DEPLOYED with this hub in HUBS; or `mphd relay mcp off`".to_owned(),
            ),
            Some(_) => {}
        }
        registered = state.map(|state| state.registered);
    }
    if mcp_on && clients.is_empty() && all_read {
        warn(
            "remote MCP is on, but no client has a token or an OAuth registration, so no agent can call a tool".to_owned(),
            "make a token with `mphd mcp token new <client> --bot <bot> --tools <tool,…>`, or register a client that signs in with `mphd mcp oauth new`".to_owned(),
        );
    }
    for client in &clients {
        let Some(refusal) = &client.refusal else {
            continue;
        };
        let problem = if !refusal.gone {
            format!(
                "the hub refuses the MCP client `{}` ({}): {}",
                client.name, client.kind, refusal.reason
            )
        } else {
            format!(
                "the MCP client `{}` is for the bot `{}`, which no longer exists: the hub refuses its calls, and a bot made again under that name will refuse it too",
                client.name, client.bot
            )
        };
        let anew = match client.kind {
            "oauth" => "its new client id",
            _ => "its new token",
        };
        // The same fix the hub's log gives, deleted bot or not.
        warn(
            problem,
            format!(
                "to {}",
                refusal.fix_then(&format!(", and give the agent {anew}"))
            ),
        );
    }
    Remote {
        relay: relay_host,
        registered,
        mcp: mcp_on,
        clients,
        warnings,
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
            let state = match (check.ok, check.warnings.is_empty()) {
                (false, _) => "missing",
                (true, true) => "ok",
                (true, false) => "warn",
            };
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
            for warning in &check.warnings {
                let _ = writeln!(out, "  {:<8} warning: {}", "", warning.problem);
                let _ = writeln!(out, "  {:<8} fix: {}", "", warning.hint);
            }
        }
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
    remote_text(&mut out, &report.remote);
    out
}

fn remote_text(out: &mut String, remote: &Remote) {
    use std::fmt::Write;

    if remote.relay.is_none() && remote.clients.is_empty() && remote.warnings.is_empty() {
        out.push_str("\nRelay and remote MCP: none set up\n");
        return;
    }
    out.push_str("\nRelay and remote MCP\n");
    let relay = match (&remote.relay, remote.registered) {
        (None, _) => "none".to_owned(),
        (Some(host), None) => format!("{host}: not reported on by the hub"),
        (Some(host), Some(false)) => format!("{host}: not registered"),
        (Some(host), Some(true)) => format!("{host}: registered"),
    };
    let _ = writeln!(out, "  {:<8} {relay}", "relay");
    let mcp = if remote.mcp { "on" } else { "off" };
    let _ = writeln!(out, "  {:<8} through the relay: {mcp}", "mcp");
    let clients = match remote.clients.is_empty() {
        true => "none".to_owned(),
        false => remote
            .clients
            .iter()
            .map(|c| match c.refused {
                None => format!("{} ({}, bot {})", c.name, c.kind, c.bot),
                Some(_) => format!("{} ({}, bot {}, refused)", c.name, c.kind, c.bot),
            })
            .collect::<Vec<_>>()
            .join(", "),
    };
    let _ = writeln!(out, "  {:<8} {clients}", "clients");
    for warning in &remote.warnings {
        let _ = writeln!(out, "  {:<8} warning: {}", "", warning.problem);
        let _ = writeln!(out, "  {:<8} fix: {}", "", warning.hint);
    }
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

    fn machine(path: &[&Path], keys: &[&str], env: &[&str]) -> Machine {
        Machine {
            path: Some(std::env::join_paths(path).unwrap()),
            keys: keys.iter().map(|k| (*k).to_owned()).collect(),
            env: env.iter().map(|k| (*k).to_owned()).collect(),
            version_timeout: Duration::from_millis(500),
            grok: None,
            services: Vec::new(),
        }
    }

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// What `herdr integration install grok` (herdr 0.9.5) writes in the
    /// directory `grok`.
    fn install_grok_hook(grok: &Path) {
        let script = grok.join("hooks").join(GROK_HOOK);
        write(
            &script,
            "#!/bin/sh\n# installed by herdr\n# HERDR_INTEGRATION_ID=grok\n",
        );
        let config = serde_json::json!({"hooks": {"SessionStart": [{"hooks": [{
            "command": format!("sh '{}' session", script.display()),
            "timeout": 10,
            "type": "command",
        }]}]}});
        write(&grok.join("hooks/herdr.json"), &config.to_string());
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

    #[tokio::test]
    async fn grok_on_path_without_herdrs_hook_is_warned_about() {
        let bin = temp("grok-bin");
        let grok = temp("grok-dir");
        script(&bin, "grok", "exit 1", 0o755);
        let mut machine = machine(&[&bin], &[], &[]);
        machine.grok = Some(grok.clone());

        let checks = check(&machine).await;
        let grok_check = get(&checks, "grok");
        assert!(grok_check.ok);
        assert_eq!(grok_check.warnings.len(), 1);
        assert!(
            grok_check.warnings[0].problem.contains("not installed"),
            "{:?}",
            grok_check.warnings
        );
        assert_eq!(
            grok_check.warnings[0].hint,
            "herdr integration install grok"
        );
        let text = text(&Report {
            home: grok.clone(),
            engines: checks,
            services: Vec::new(),
            remote: remote(&grok),
        });
        assert!(text.contains("  warn     grok "), "{text}");
        assert!(
            text.contains("fix: herdr integration install grok"),
            "{text}"
        );

        // The script without its registration is what herdr calls in need
        // of repair: still not running.
        write(&grok.join("hooks").join(GROK_HOOK), "#!/bin/sh\n");
        write(&grok.join("hooks/herdr.json"), "{}");
        let checks = check(&machine).await;
        let warnings = &get(&checks, "grok").warnings;
        assert!(
            warnings[0].problem.contains("not registered"),
            "{warnings:?}"
        );

        install_grok_hook(&grok);
        assert!(get(&check(&machine).await, "grok").warnings.is_empty());

        // Without Grok on PATH there is no hook to want.
        std::fs::remove_dir_all(grok.join("hooks")).unwrap();
        machine.path = Some(OsString::new());
        let checks = check(&machine).await;
        let grok_check = get(&checks, "grok");
        assert!(!grok_check.ok && grok_check.warnings.is_empty());
        std::fs::remove_dir_all(bin).unwrap();
        std::fs::remove_dir_all(grok).unwrap();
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
        script(&shell, "kimi", "echo 1", 0o755);
        script(&service_bin, "kimi", "echo 1", 0o755);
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
        let mut machine = machine(&[&shell], &[], &[]);
        machine.services = services(&home, None);
        assert_eq!(machine.services.len(), 3);

        let checks = check(&machine).await;
        // On the service's PATH too: nothing to say about the agent.
        let kimi = get(&checks, "kimi");
        assert!(kimi.ok);
        assert_eq!(kimi.warnings.len(), 2, "{:?}", kimi.warnings);
        assert!(
            kimi.warnings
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
            engines: checks,
            services: machine.services,
            remote: remote(&home),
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
            services: Vec::new(),
            remote: remote(&dir),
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

    #[test]
    fn relay_and_remote_mcp_problems_are_read_from_the_home() {
        let home = temp("remote");
        let problems = |home: &Path| {
            remote(home)
                .warnings
                .into_iter()
                .map(|w| w.problem)
                .collect::<Vec<_>>()
        };
        let nothing = remote(&home);
        assert!(nothing.relay.is_none() && nothing.clients.is_empty());
        assert!(nothing.warnings.is_empty());
        let mut out = String::new();
        remote_text(&mut out, &nothing);
        assert_eq!(out, "\nRelay and remote MCP: none set up\n");

        // On for a relay the hub has not reported on: neither devices nor
        // agents get through, and no agent could anyway.
        write(
            &home.join("relay.toml"),
            "host = \"relay.example\"\nmcp = true\n",
        );
        let found = problems(&home);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found[0].contains("has not reported on the relay relay.example"));
        assert!(found[1].contains("no client has a token"));
        // What the hub said about another relay does not count.
        let state = home.join("relay-state");
        write(&state, "old.example\tregistered\t100\tmcp");
        assert!(problems(&home)[0].contains("has not reported"));

        write(
            &state,
            "relay.example\twaiting\t100\tthe relay did not answer",
        );
        let waiting = remote(&home);
        assert_eq!(waiting.registered, Some(false));
        assert!(
            waiting.warnings[0]
                .problem
                .ends_with("not registered at relay.example: the relay did not answer")
        );
        // Registered at a relay that is not the owner's own: no MCP there.
        write(&state, "relay.example\tregistered\t100");
        assert!(problems(&home)[0].contains("carries no MCP"));
        write(&state, "relay.example\tregistered\t100\tmcp");
        assert_eq!(problems(&home).len(), 1);

        // A client of each kind; one bot goes away and leaves its client.
        for bot in ["pal", "gone"] {
            write(&home.join("bots").join(bot).join("bot.toml"), "");
        }
        mcp::new_token(&home, "grok", "pal", &["remember".to_owned()]).unwrap();
        mcp::new_oauth_client(
            &home,
            "chatgpt",
            "gone",
            &["remember".to_owned()],
            &["https://chatgpt.com/callback".to_owned()],
            false,
        )
        .unwrap();
        assert!(remote(&home).warnings.is_empty());
        std::fs::remove_dir_all(home.join("bots/gone")).unwrap();
        let report = remote(&home);
        assert_eq!(report.warnings.len(), 1, "{:?}", report.warnings);
        assert!(
            report.warnings[0].problem.contains(
                "bot `gone`, which no longer exists: the hub refuses its calls, and a bot made again under that name will refuse it too"
            ),
            "{:?}",
            report.warnings
        );
        assert_eq!(
            report.warnings[0].hint,
            "to remove it if the bot `gone` is not coming back: `mphd mcp oauth revoke chatgpt`; or, to bring the bot back, make the bot `gone` again, then make the client again: `mphd mcp oauth revoke chatgpt`, then `mphd mcp oauth new chatgpt --bot gone --tools remember --redirect https://chatgpt.com/callback`, and give the agent its new client id"
        );
        let mut out = String::new();
        remote_text(&mut out, &report);
        assert!(
            out.contains("relay    relay.example: registered\n"),
            "{out}"
        );
        assert!(out.contains("mcp      through the relay: on\n"), "{out}");
        assert!(
            out.contains("clients  grok (token, bot pal), chatgpt (oauth, bot gone, refused)\n"),
            "{out}"
        );
        let value = serde_json::to_value(&report).unwrap();
        assert_eq!(value["registered"], true);
        assert_eq!(value["clients"][1]["kind"], "oauth");
        assert_eq!(value["clients"][0]["refused"], serde_json::Value::Null);
        assert_eq!(
            value["clients"][1]["refused"],
            "its bot `gone` no longer exists"
        );
        // A bot made again under the name does not take the client.
        write(&home.join("bots/gone/bot.toml"), "");
        let again = remote(&home);
        assert!(again.clients[1].refused.is_some());
        assert!(
            again.warnings[0]
                .problem
                .starts_with("the hub refuses the MCP client `chatgpt` (oauth): its bot `gone` was removed or replaced"),
            "{:?}",
            again.warnings
        );

        // Unreadable files are said so, without a claim that no client exists.
        write(&home.join("mcp-clients.json"), "not json");
        std::fs::remove_file(home.join("mcp-oauth.json")).unwrap();
        let found = problems(&home);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("no client's token is accepted"));
        write(&home.join("relay.toml"), "host = 3\n");
        let broken = remote(&home);
        assert!(broken.relay.is_none() && !broken.mcp);
        assert!(broken.warnings[0].problem.contains("relay.toml"));
        std::fs::remove_dir_all(home).unwrap();
    }

    /// Whether the hub itself would take each client doctor lists: doctor
    /// must say refused exactly when the hub refuses.
    fn agrees_with_the_hub(home: &Path, report: &Remote) {
        let tokens = mcp::list(home).unwrap();
        let oauth = oauth_server::load(home).unwrap().clients;
        for client in &report.clients {
            let hub = match client.kind {
                "token" => {
                    let c = tokens.iter().find(|c| c.name == client.name).unwrap();
                    let incarnation = c.bot_incarnation.as_deref();
                    mcp::bound(home, "token", &c.name, &c.bot, incarnation, c.created)
                }
                _ => oauth
                    .iter()
                    .find(|c| c.name == client.name)
                    .unwrap()
                    .bound(home),
            };
            assert_eq!(client.refused.is_none(), hub, "{client:?}");
        }
    }

    #[test]
    fn clients_of_a_bot_replaced_by_hand_are_refused_with_how_to_make_them_again() {
        let home = temp("replaced");
        write(&home.join("bots/pal/bot.toml"), "");
        mcp::new_token(&home, "grok", "pal", &["remember".to_owned()]).unwrap();
        mcp::new_oauth_client(
            &home,
            "chatgpt",
            "pal",
            &["remember".to_owned()],
            &["https://chatgpt.com/cb?a=1&b=it's".to_owned()],
            true,
        )
        .unwrap();
        let fine = remote(&home);
        assert!(fine.warnings.is_empty(), "{:?}", fine.warnings);
        agrees_with_the_hub(&home, &fine);

        // Deleted and made again by hand: the same name, another bot.
        std::fs::remove_dir_all(home.join("bots/pal")).unwrap();
        write(&home.join("bots/pal/bot.toml"), "");
        let replaced = remote(&home);
        agrees_with_the_hub(&home, &replaced);
        assert!(replaced.clients.iter().all(|c| c.refused.is_some()));
        assert_eq!(replaced.warnings.len(), 2, "{:?}", replaced.warnings);
        let reason =
            "its bot `pal` was removed or replaced since, and the bot of that name now is another";
        assert_eq!(
            replaced.warnings[0].problem,
            format!("the hub refuses the MCP client `grok` (token): {reason}")
        );
        assert_eq!(
            replaced.warnings[0].hint,
            "to let it use the bot `pal` there now, make it again: `mphd mcp token revoke grok`, \
             then `mphd mcp token new grok --bot pal --tools remember`, and give the agent its new token"
        );
        assert_eq!(
            replaced.warnings[1].problem,
            format!("the hub refuses the MCP client `chatgpt` (oauth): {reason}")
        );
        assert_eq!(
            replaced.warnings[1].hint,
            "to let it use the bot `pal` there now, make it again: `mphd mcp oauth revoke chatgpt`, \
             then `mphd mcp oauth new chatgpt --bot pal --tools remember \
             --redirect 'https://chatgpt.com/cb?a=1&b=it'\\''s' --secret`, and give the agent its new client id"
        );
        let value = serde_json::to_value(&replaced).unwrap();
        assert_eq!(value["clients"][0]["refused"], reason);
        assert_eq!(value["clients"][1]["refused"], reason);
        assert!(value["clients"][0].get("remake").is_none());
        let mut out = String::new();
        remote_text(&mut out, &replaced);
        assert!(
            out.contains(
                "clients  grok (token, bot pal, refused), chatgpt (oauth, bot pal, refused)\n"
            ),
            "{out}"
        );

        // The new bot getting an incarnation of its own does not help.
        bots::incarnation(&home, "pal").unwrap();
        let still = remote(&home);
        agrees_with_the_hub(&home, &still);
        assert_eq!(still.warnings.len(), 2, "{:?}", still.warnings);

        // Made again as the hint says, it is taken.
        mcp::revoke(&home, "grok").unwrap();
        mcp::new_token(&home, "grok", "pal", &["remember".to_owned()]).unwrap();
        let remade = remote(&home);
        agrees_with_the_hub(&home, &remade);
        assert_eq!(remade.warnings.len(), 1, "{:?}", remade.warnings);
        assert!(remade.warnings[0].problem.contains("`chatgpt` (oauth)"));
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn legacy_clients_are_refused_where_their_bot_is_newer_than_they_are() {
        let home = temp("legacy");
        write(&home.join("bots/pal/bot.toml"), "");
        let token = |name: &str, created: u64| {
            serde_json::json!({
                "name": name, "bot": "pal", "tools": ["remember"],
                "token_sha256": "00", "created": created,
            })
        };
        let oauth = |name: &str, created: u64| {
            serde_json::json!({
                "name": name, "client_id": format!("mph_client_{name}"), "bot": "pal",
                "tools": ["remember"], "redirect_uris": ["https://example.com/cb"],
                "created": created,
            })
        };
        // Made long after the bot was: the bot was there for them.
        let later = crate::unix_now() + 3600;
        write(
            &home.join("mcp-clients.json"),
            &serde_json::json!([token("old", later)]).to_string(),
        );
        write(
            &home.join("mcp-oauth.json"),
            &serde_json::json!({"clients": [oauth("web", later)]}).to_string(),
        );
        let kept = remote(&home);
        agrees_with_the_hub(&home, &kept);
        assert!(kept.warnings.is_empty(), "{:?}", kept.warnings);
        assert!(kept.clients.iter().all(|c| c.refused.is_none()));

        // Made before the bot of that name now: another bot's clients.
        write(
            &home.join("mcp-clients.json"),
            &serde_json::json!([token("old", 0)]).to_string(),
        );
        write(
            &home.join("mcp-oauth.json"),
            &serde_json::json!({"clients": [oauth("web", 0)]}).to_string(),
        );
        let refused = remote(&home);
        agrees_with_the_hub(&home, &refused);
        assert_eq!(refused.warnings.len(), 2, "{:?}", refused.warnings);
        let reason = "it was made before Miniphant told bots of one name apart, and the bot `pal` \
                      was made after it, so it is not the client's";
        assert_eq!(
            refused.warnings[0].problem,
            format!("the hub refuses the MCP client `old` (token): {reason}")
        );
        assert_eq!(
            refused.warnings[0].hint,
            "to let it use the bot `pal` there now, make it again: `mphd mcp token revoke old`, \
             then `mphd mcp token new old --bot pal --tools remember`, and give the agent its new token"
        );
        assert_eq!(
            refused.warnings[1].problem,
            format!("the hub refuses the MCP client `web` (oauth): {reason}")
        );
        assert!(
            refused.warnings[1].hint.contains(
                "`mphd mcp oauth revoke web`, then `mphd mcp oauth new web --bot pal --tools remember \
                 --redirect https://example.com/cb`, and give"
            ),
            "{}",
            refused.warnings[1].hint
        );
        let value = serde_json::to_value(&refused).unwrap();
        assert_eq!(value["clients"][0]["refused"], reason);
        assert_eq!(value["clients"][1]["refused"], reason);

        // Their bot gone, they are orphans, not replaced.
        std::fs::remove_dir_all(home.join("bots/pal")).unwrap();
        let gone = remote(&home);
        agrees_with_the_hub(&home, &gone);
        assert!(gone.warnings[0].problem.contains("which no longer exists"));
        assert!(gone.warnings[0].hint.contains(
            "make the bot `pal` again, then make the client again: `mphd mcp token revoke old`, then `mphd mcp token new old --bot pal"
        ));
        assert!(gone.warnings[1].hint.contains(
            "make the bot `pal` again, then make the client again: `mphd mcp oauth revoke web`, then `mphd mcp oauth new web --bot pal"
        ));
        std::fs::remove_dir_all(home).unwrap();
    }

    /// The commands in the hub's log line refusing `client`, read from the
    /// registries as the hub reads them.
    fn hub_commands(home: &Path, client: &McpClient) -> String {
        hub_line(home, client)
            .rsplit_once("again: ")
            .unwrap()
            .1
            .to_owned()
    }

    /// The line the hub's log gives when it refuses `client`.
    fn hub_line(home: &Path, client: &McpClient) -> String {
        let (incarnation, created) = match client.kind {
            "token" => {
                let c = mcp::list(home).unwrap();
                let c = c.into_iter().find(|c| c.name == client.name).unwrap();
                (c.bot_incarnation, c.created)
            }
            _ => {
                let c = oauth_server::load(home).unwrap().clients;
                let c = c.into_iter().find(|c| c.name == client.name).unwrap();
                (c.bot_incarnation, c.created)
            }
        };
        mcp::refusal(
            home,
            client.kind,
            &client.name,
            &client.bot,
            incarnation.as_deref(),
            created,
        )
        .unwrap()
        .to_string()
    }

    /// Doctor's fix for each refused client gives the very commands the
    /// hub's log does, whether the bot is there or gone.
    fn fixes_match_the_hub(home: &Path, report: &Remote) {
        let refused: Vec<_> = report
            .clients
            .iter()
            .filter(|c| c.refused.is_some())
            .collect();
        assert!(!refused.is_empty());
        assert_eq!(
            refused.len(),
            report.warnings.len(),
            "{:?}",
            report.warnings
        );
        for (client, warning) in refused.iter().zip(&report.warnings) {
            let hub = hub_commands(home, client);
            let (revoke, remake) = hub.split_once(", then ").unwrap();
            let revoke = revoke.trim_matches('`');
            let remake = remake.trim_matches('`');
            assert!(
                warning.hint.contains(&format!("again: {hub}, and give")),
                "{} vs {hub}",
                warning.hint
            );
            let refusal = client.refusal.as_ref().unwrap();
            // The guidance itself, word for word, in both.
            let fix = refusal.fix();
            assert_eq!(
                warning
                    .hint
                    .strip_prefix("to ")
                    .unwrap()
                    .split(", and give the agent ")
                    .next()
                    .unwrap(),
                fix
            );
            assert!(hub_line(home, client).ends_with(&format!("To {fix}")));
            assert_eq!(refusal.revoke, revoke);
            assert_eq!(refusal.remake, remake);
        }
    }

    #[test]
    fn fixes_give_the_hubs_commands_when_replaced_legacy_or_deleted() {
        let home = temp("fixes");
        write(&home.join("bots/pal/bot.toml"), "");
        let tools = ["remember".to_owned(), "share".to_owned()];
        mcp::new_token(&home, "grok", "pal", &tools).unwrap();
        mcp::new_oauth_client(
            &home,
            "gpt",
            "pal",
            &tools,
            &["https://x.example/cb?a=1&b=it's".to_owned()],
            true,
        )
        .unwrap();
        mcp::new_oauth_client(
            &home,
            "web",
            "pal",
            &tools,
            &["https://w.example/cb".to_owned()],
            false,
        )
        .unwrap();

        // Replaced by hand.
        std::fs::remove_dir_all(home.join("bots/pal")).unwrap();
        write(&home.join("bots/pal/bot.toml"), "");
        fixes_match_the_hub(&home, &remote(&home));

        // Deleted.
        std::fs::remove_dir_all(home.join("bots/pal")).unwrap();
        let deleted = remote(&home);
        fixes_match_the_hub(&home, &deleted);
        let grok = deleted
            .warnings
            .iter()
            .find(|w| w.problem.contains("`grok`"))
            .unwrap();
        assert_eq!(
            grok.hint,
            "to remove it if the bot `pal` is not coming back: `mphd mcp token revoke grok`; or, to bring the bot back, make the bot `pal` again, then make the client again: `mphd mcp token revoke grok`, then `mphd mcp token new grok --bot pal --tools remember,share`, and give the agent its new token"
        );

        // Legacy: no incarnation, made before the bot there now.
        write(&home.join("bots/pal/bot.toml"), "");
        let mut clients: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(home.join("mcp-clients.json")).unwrap())
                .unwrap();
        for c in clients.as_array_mut().unwrap() {
            c.as_object_mut().unwrap().remove("bot_incarnation");
            c["created"] = 0.into();
        }
        write(&home.join("mcp-clients.json"), &clients.to_string());
        let mut oauth: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(home.join("mcp-oauth.json")).unwrap())
                .unwrap();
        for c in oauth["clients"].as_array_mut().unwrap() {
            c.as_object_mut().unwrap().remove("bot_incarnation");
            c["created"] = 0.into();
        }
        write(&home.join("mcp-oauth.json"), &oauth.to_string());
        let legacy = remote(&home);
        assert!(
            legacy
                .warnings
                .iter()
                .all(|w| w.problem.contains("before Miniphant"))
        );
        fixes_match_the_hub(&home, &legacy);

        // Legacy and deleted.
        std::fs::remove_dir_all(home.join("bots/pal")).unwrap();
        fixes_match_the_hub(&home, &remote(&home));
        std::fs::remove_dir_all(home).unwrap();
    }
}
