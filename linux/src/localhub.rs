//! The hub on this computer, as far as the app deals with it other than over
//! its connection: being let in, and where other machines find it, through its
//! own `mphd` command; inside a Flatpak, the host's.

use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};

use mphant_protocol::login::Login;
use serde::Deserialize;

use crate::l10n::tr;
use crate::{host, hub};

/// Where devices of other machines find the hub.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Reach {
    pub port: u16,
    /// What this computer is called on its own network.
    pub name: Option<String>,
    /// Its addresses there.
    pub ips: Vec<IpAddr>,
    /// The one it has on Tailscale; none while that is off here.
    pub tailscale: Option<IpAddr>,
    pub warning: Option<Warning>,
}

/// What keeps others from it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Warning {
    pub problem: String,
    pub hint: String,
}

/// What `mphd join` answers.
#[derive(Deserialize)]
struct Joined {
    login: Option<String>,
    #[serde(default)]
    machine: String,
    problem: Option<String>,
}

/// `mphd` on this computer, where install.sh or cargo put it.
pub fn mphd() -> Option<PathBuf> {
    host::find("mphd")
}

/// Runs `mphd`. Its answer, and whether it did what it was asked to.
fn run(args: &[&str]) -> Result<(String, Result<(), String>), String> {
    let mphd = mphd().ok_or_else(|| {
        tr(
            "Turn on “Run agents on this computer”: that installs mphd.",
            "「このパソコンでエージェントを動かす」をオンにすると、mphdがインストールされます。",
        )
    })?;
    let output = host::command(&mphd)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| {
            tr(
                format!("Cannot run mphd: {e}"),
                format!("mphdを実行できません: {e}"),
            )
        })?;
    let said = String::from_utf8_lossy(&output.stderr);
    let done = output
        .status
        .success()
        .then_some(())
        .ok_or_else(|| hub::sentence(said.trim().trim_start_matches("Error: ")));
    Ok((String::from_utf8_lossy(&output.stdout).into_owned(), done))
}

/// The answer among whatever else was printed.
fn answer<T: for<'de> Deserialize<'de>>(printed: &str) -> Option<T> {
    let mut lines = printed.lines().rev();
    lines.find_map(|line| serde_json::from_str(line.trim()).ok())
}

fn unknown() -> String {
    tr(
        "Update mphd on this computer: its answer is of another version.",
        "このパソコンのmphdを更新してください。別のバージョンの応答です。",
    )
    .to_owned()
}

/// Has the hub here let this app in as `name`; starts it if need be. The
/// login, and what the hub calls the machine.
pub fn join(name: &str) -> Result<(Login, String), String> {
    let (printed, done) = run(&["join", "--name", name, "--kind", "computer"])?;
    let Some(joined) = answer::<Joined>(&printed) else {
        return Err(done.err().unwrap_or_else(unknown));
    };
    if let Some(problem) = joined.problem {
        return Err(hub::sentence(&problem));
    }
    let login = joined.login.and_then(|login| login.parse().ok());
    Ok((login.ok_or_else(unknown)?, joined.machine))
}

/// What puts Miniphant on a machine, as it runs there.
pub const INSTALL: &str =
    "curl -fsSL https://shohei81.github.io/miniphant/install.sh | sh -s -- --no-app";

/// As [`join`], with the hub installed first when there is none, and set to
/// start at login where install.sh had it do so.
pub fn set_up(name: &str) -> Result<(Login, String), String> {
    if mphd().is_none() {
        let output = host::command(Path::new("sh"))
            .args(["-c", INSTALL])
            .stdin(Stdio::null())
            .output()
            .map_err(|e| hub::sentence(&e.to_string()))?;
        if !output.status.success() {
            let said = String::from_utf8_lossy(&output.stderr);
            let last = said.lines().rfind(|line| !line.trim().is_empty());
            let why = last.unwrap_or_default().trim_start_matches("install.sh: ");
            return Err(tr(
                format!("Turn it on again to install the hub once more: {why}"),
                format!("もう一度オンにすると、ハブのインストールをやり直します: {why}"),
            ));
        }
    } else if at_login() == Some(false) {
        start_at_login(true)?;
    }
    join(name)
}

/// The service install.sh makes.
const SERVICE: &str = "mphd.service";

fn systemctl(args: &[&str]) -> Option<Output> {
    let systemctl = host::find("systemctl")?;
    host::command(&systemctl)
        .arg("--user")
        .args(args)
        .arg(SERVICE)
        .stdin(Stdio::null())
        .output()
        .ok()
}

/// Whether the hub starts at login. None when it is no service here.
pub fn at_login() -> Option<bool> {
    let output = systemctl(&["is-enabled"])?;
    match String::from_utf8_lossy(&output.stdout).trim() {
        "enabled" => Some(true),
        "disabled" => Some(false),
        _ => None,
    }
}

pub fn start_at_login(on: bool) -> Result<(), String> {
    told(systemctl(&[if on { "enable" } else { "disable" }]))
}

/// Ends the hub, now and at the next login. The process that holds the
/// sessions goes on. One that is no service only loses this app.
pub fn stop() -> Result<(), String> {
    match at_login() {
        Some(_) => told(systemctl(&["disable", "--now"])),
        None => Ok(()),
    }
}

fn told(output: Option<Output>) -> Result<(), String> {
    match output {
        Some(output) if output.status.success() => Ok(()),
        Some(output) => Err(hub::sentence(&String::from_utf8_lossy(&output.stderr))),
        None => Err(tr(
            "systemctl could not be run.",
            "systemctlを実行できませんでした。",
        )
        .to_owned()),
    }
}

pub fn reach() -> Result<Reach, String> {
    // One of an earlier version knows no such command, and only says how it
    // is used.
    let (printed, _) = run(&["reach", "--json"])?;
    answer(&printed).ok_or_else(unknown)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_found_among_other_words() {
        let printed = r#"Welcome
{"port":4748,"name":"studio.local","ips":["192.168.1.20"],"tailscale":"100.101.102.103","warning":null}
"#;
        let reach: Reach = answer(printed).unwrap();
        assert_eq!((reach.port, reach.ips.len()), (4748, 1));
        assert!(reach.tailscale.is_some() && reach.warning.is_none());
        assert!(answer::<Reach>("usage: mphd [command]").is_none());
    }
}
