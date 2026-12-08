use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use mphant_client::Connection;
use mphant_protocol::{Command, DEFAULT_ADDR, PairingCode, ServerMessage, Session};
use serde::{Deserialize, Serialize};

const USAGE: &str = "usage: mphant <command>
  login <code> [host:port]   save a pairing code from `mphantd pair`
  sessions [--watch]         list sessions
  inbox                      show sessions waiting for an answer
  read <session> [lines]     print the end of a session's terminal
  prompt <session> <text>    send a prompt
  keys <session> <key>...    press keys, e.g. `enter`, `esc`, `1`
<session> is the pane shown in `sessions`, e.g. w1:p1";

/// Lines of terminal shown per waiting session in `inbox`.
const INBOX_LINES: u32 = 15;
const DEFAULT_READ_LINES: u32 = 40;

#[derive(Serialize, Deserialize)]
struct Login {
    hub: String,
    code: String,
}

fn login_path() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("MPHANT_HOME") {
        return Ok(PathBuf::from(dir).join("client.json"));
    }
    let home = std::env::var_os("HOME").context("HOME is not set")?;
    Ok(PathBuf::from(home).join(".mphant/client.json"))
}

/// Saves the hub address and this device's pairing code, readable by the
/// owner only.
fn login(code: &str, hub: Option<&str>) -> Result<()> {
    code.parse::<PairingCode>()?;
    let path = login_path()?;
    let dir = path.parent().context("login path has no directory")?;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let login = Login {
        hub: hub.unwrap_or(DEFAULT_ADDR).to_owned(),
        code: code.to_owned(),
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

async fn connect() -> Result<Connection> {
    let path = login_path()?;
    let bytes = fs::read(&path).context("not logged in; run `mphant login <code>`")?;
    let invalid = || format!("{} is not valid", path.display());
    let login: Login = serde_json::from_slice(&bytes).with_context(invalid)?;
    let code: PairingCode = login.code.parse().with_context(invalid)?;
    Connection::connect(&login.hub, &code)
        .await
        .with_context(|| format!("hub at {}", login.hub))
}

struct Machine {
    name: String,
    online: bool,
    sessions: Vec<Session>,
}

async fn machine(hub: &mut Connection) -> Result<Machine> {
    loop {
        if let ServerMessage::Sessions {
            machine,
            online,
            sessions,
        } = hub.recv().await?
        {
            return Ok(Machine {
                name: machine,
                online,
                sessions,
            });
        }
    }
}

fn print(machine: &Machine) {
    if !machine.online {
        println!("{} (herdr is not running)", machine.name);
        return;
    }
    println!("{}", machine.name);
    let mut workspace = None;
    for s in &machine.sessions {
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

/// Prints the session list as machine → workspace → session. With `watch`,
/// keeps printing each update until the hub goes away.
async fn sessions(watch: bool) -> Result<()> {
    let mut hub = connect().await?;
    loop {
        print(&machine(&mut hub).await?);
        if !watch {
            return Ok(());
        }
    }
}

/// Runs one command against the session whose pane is `pane` and returns the
/// terminal text, if the command produces any.
async fn run(hub: &mut Connection, pane: &str, command: impl FnOnce(String) -> Command) -> Result<Option<String>> {
    let machine = machine(hub).await?;
    let session = machine
        .sessions
        .into_iter()
        .find(|s| s.pane_id == pane)
        .with_context(|| format!("no session at `{pane}`; see `mphant sessions`"))?;
    match hub.call(command(session.id)).await? {
        ServerMessage::Screen { text, .. } => Ok(Some(text)),
        ServerMessage::Failed { message, .. } => bail!(message),
        _ => Ok(None),
    }
}

async fn inbox() -> Result<()> {
    let mut hub = connect().await?;
    let machine = machine(&mut hub).await?;
    let waiting: Vec<_> = machine
        .sessions
        .iter()
        .filter(|s| s.status == "blocked")
        .collect();
    if waiting.is_empty() {
        println!("Nothing is waiting on {}.", machine.name);
    }
    for s in waiting {
        println!("── {} · {} ({}) ──", s.workspace, s.agent, s.pane_id);
        let read = Command::Read {
            session: s.id.clone(),
            lines: INBOX_LINES,
        };
        match hub.call(read).await? {
            ServerMessage::Screen { text, .. } => println!("{}", text.trim_end()),
            ServerMessage::Failed { message, .. } => println!("(cannot read: {message})"),
            _ => {}
        }
    }
    Ok(())
}

async fn dispatch(args: &[&str]) -> Result<Option<()>> {
    match *args {
        ["login", code] => login(code, None)?,
        ["login", code, hub] => login(code, Some(hub))?,
        ["sessions"] => sessions(false).await?,
        ["sessions", "--watch"] => sessions(true).await?,
        ["inbox"] => inbox().await?,
        ["read", pane] | ["read", pane, _] => {
            let lines = match args.get(2) {
                Some(n) => n.parse().context("lines must be a number")?,
                None => DEFAULT_READ_LINES,
            };
            let mut hub = connect().await?;
            let read = |session| Command::Read { session, lines };
            if let Some(text) = run(&mut hub, pane, read).await? {
                println!("{}", text.trim_end());
            }
        }
        ["prompt", pane, ref words @ ..] if !words.is_empty() => {
            let text = words.join(" ");
            let mut hub = connect().await?;
            run(&mut hub, pane, |session| Command::Prompt { session, text }).await?;
        }
        ["keys", pane, ref keys @ ..] if !keys.is_empty() => {
            let keys = keys.iter().map(|k| (*k).to_owned()).collect();
            let mut hub = connect().await?;
            run(&mut hub, pane, |session| Command::Keys { session, keys }).await?;
        }
        _ => return Ok(None),
    }
    Ok(Some(()))
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match dispatch(&args).await {
        Ok(Some(())) => ExitCode::SUCCESS,
        Ok(None) => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
        Err(e) => {
            eprintln!("mphant: {e:#}");
            ExitCode::FAILURE
        }
    }
}
