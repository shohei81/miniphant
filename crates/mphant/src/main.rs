use std::process::ExitCode;

use anyhow::{Context, Result};
use mphant_protocol::{DEFAULT_ADDR, ServerMessage};
use tungstenite::Message;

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

/// Prints the hub's session list as machine → workspace → session.
/// With `watch`, keeps printing each update until the hub goes away.
fn sessions(watch: bool) -> Result<()> {
    let url = std::env::var("MPHANT_HUB").unwrap_or_else(|_| format!("ws://{DEFAULT_ADDR}"));
    let (mut hub, _) =
        tungstenite::connect(&url).with_context(|| format!("cannot reach mphantd at {url}"))?;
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
        _ => {
            eprintln!("usage: mphant sessions [--watch]");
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
