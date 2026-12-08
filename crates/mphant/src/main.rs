use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result, anyhow};
use mphant_protocol::{DEFAULT_ADDR, ServerMessage};
use serde::{Deserialize, Serialize};
use tungstenite::Message;
use tungstenite::client::IntoClientRequest;
use tungstenite::http::{StatusCode, header::AUTHORIZATION};

fn print(machine: &str, sessions: &[mphant_protocol::Session]) {
    println!("{machine}");
    let mut workspace = None;
    for s in sessions {
        if workspace != Some(&s.workspace) {
            println!("  {}", s.workspace);
            workspace = Some(&s.workspace);
        }
        println!(
            "    [{}] {} ({}) {}",
            s.status,
            s.agent,
            s.pane_id,
            s.title.as_deref().unwrap_or("")
        );
    }
}

#[derive(Serialize, Deserialize)]
struct Login {
    hub: String,
    token: String,
}

fn login_path() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("MPHANT_HOME") {
        return Ok(PathBuf::from(dir).join("client.json"));
    }
    let home = std::env::var_os("HOME").context("HOME is not set")?;
    Ok(PathBuf::from(home).join(".mphant/client.json"))
}

/// Saves the hub address and this device's token, readable by the owner only.
fn login(token: &str, hub: Option<&str>) -> Result<()> {
    let path = login_path()?;
    let dir = path.parent().context("login path has no directory")?;
    fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    let login = Login {
        hub: hub.map_or_else(|| format!("ws://{DEFAULT_ADDR}"), str::to_owned),
        token: token.to_owned(),
    };
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&path)?;
    file.write_all(&serde_json::to_vec_pretty(&login)?)?;
    Ok(())
}

/// Prints the hub's session list as machine → workspace → session.
/// With `watch`, keeps printing each update until the hub goes away.
fn sessions(watch: bool) -> Result<()> {
    let path = login_path()?;
    let bytes = fs::read(&path).context("not logged in; run `mphant login <token>`")?;
    let Login { hub: url, token } = serde_json::from_slice(&bytes)
        .with_context(|| format!("{} is not valid", path.display()))?;
    let mut request = url.as_str().into_client_request()?;
    request
        .headers_mut()
        .insert(AUTHORIZATION, format!("Bearer {token}").parse()?);
    let (mut hub, _) = tungstenite::connect(request).map_err(|e| match e {
        tungstenite::Error::Http(r) if r.status() == StatusCode::UNAUTHORIZED => {
            anyhow!("mphantd at {url} rejected this device's token; pair again")
        }
        e => anyhow!(e).context(format!("cannot reach mphantd at {url}")),
    })?;
    loop {
        let Message::Text(text) = hub.read().context("lost connection to mphantd")? else {
            continue;
        };
        let ServerMessage::Sessions { machine, sessions } =
            serde_json::from_str(&text).context("unexpected message from mphantd")?;
        print(&machine, &sessions);
        if !watch {
            return Ok(());
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args[..] {
        ["sessions"] => sessions(false),
        ["sessions", "--watch"] => sessions(true),
        ["login", token] => login(token, None),
        ["login", token, hub] => login(token, Some(hub)),
        _ => {
            eprintln!("usage: mphant sessions [--watch] | login <token> [ws://host:port]");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("mphant: {e:#}");
            ExitCode::FAILURE
        }
    }
}
