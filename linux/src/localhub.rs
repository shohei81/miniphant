//! The hub on this computer, as far as the app deals with it other than over
//! its connection: being let in, and the relay it uses, through its own `mphd`
//! command; inside a Flatpak, the host's.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};

use mphant_protocol::login::Login;
use serde::Deserialize;

use crate::l10n::tr;
use crate::{host, hub};

/// Which relay a hub uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Choice {
    Public,
    Own,
    Off,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Relay {
    #[serde(rename = "relay")]
    pub choice: Choice,
    /// Of one's own.
    pub url: Option<String>,
    /// It has a token.
    #[serde(default)]
    pub token: bool,
    /// None while there is nothing to reach the hub for.
    pub connected: Option<bool>,
    pub problem: Option<String>,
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

/// Runs `mphd`, with `input` on its standard input. Its answer, and whether it
/// did what it was asked to.
fn run(args: &[&str], input: &str) -> Result<(String, Result<(), String>), String> {
    let failed = |e: std::io::Error| {
        tr(
            format!("Cannot run mphd: {e}"),
            format!("mphdを実行できません: {e}"),
        )
    };
    let mphd = mphd().ok_or_else(|| {
        tr(
            "mphd is not installed on this computer.",
            "このパソコンにmphdがインストールされていません。",
        )
    })?;
    let mut child = host::command(&mphd)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(failed)?;
    if let Some(mut stdin) = child.stdin.take() {
        // One that does not read it says why itself.
        let _ = stdin.write_all(input.as_bytes());
    }
    let output = child.wait_with_output().map_err(failed)?;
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
        "The mphd on this computer gave another answer. Update it.",
        "このパソコンのmphdの答えを読めません。mphdを更新してください。",
    )
    .to_owned()
}

/// Has the hub here let this app in as `name`; starts it if need be. The
/// login, and what the hub calls the machine.
pub fn join(name: &str) -> Result<(Login, String), String> {
    let (printed, done) = run(&["join", "--name", name, "--kind", "computer"], "")?;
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
                format!("Miniphant's hub could not be installed: {why}"),
                format!("Miniphantのハブをインストールできませんでした: {why}"),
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

pub fn relay() -> Result<Relay, String> {
    let (printed, done) = run(&["relay", "status", "--json"], "")?;
    done?;
    answer(&printed).ok_or_else(unknown)
}

/// Has the hub use the relay at `url`, one's own, or what `choice` says.
pub fn set_relay(choice: Choice, url: &str, token: &str) -> Result<(), String> {
    let done = match choice {
        Choice::Public => run(&["relay", "public"], ""),
        Choice::Off => run(&["relay", "off"], ""),
        Choice::Own if token.is_empty() => run(&["relay", url], ""),
        // Not among the arguments, which every user of the machine can see.
        Choice::Own => run(&["relay", url, "--token-stdin"], &format!("{token}\n")),
    };
    done?.1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_found_among_other_words() {
        let printed = r#"Welcome
{"relay":"own","url":"https://relay.example.org","token":true,"connected":null,"problem":null}
"#;
        let relay: Relay = answer(printed).unwrap();
        assert_eq!(relay.choice, Choice::Own);
        assert!(relay.token && relay.connected.is_none());
        assert!(answer::<Relay>("No relay.").is_none());
    }
}
