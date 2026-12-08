use std::process::{Command, ExitCode};

use anyhow::{Context, Result, bail};
use serde::Deserialize;

#[derive(Deserialize)]
struct Response {
    result: ResultBody,
}

#[derive(Deserialize)]
struct ResultBody {
    snapshot: Snapshot,
}

#[derive(Deserialize)]
struct Snapshot {
    workspaces: Vec<Workspace>,
    agents: Vec<Agent>,
}

#[derive(Deserialize)]
struct Workspace {
    workspace_id: String,
    label: String,
}

#[derive(Deserialize)]
struct Agent {
    agent: String,
    agent_status: String,
    workspace_id: String,
    pane_id: String,
    terminal_title_stripped: Option<String>,
}

fn run(program: &str, args: &[&str]) -> Result<Vec<u8>> {
    let out = Command::new(program)
        .args(args)
        .output()
        .with_context(|| format!("failed to run `{program}`"))?;
    if !out.status.success() {
        bail!(
            "`{program} {}` failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(out.stdout)
}

/// Lists this machine's herdr agents as machine → workspace → session.
fn sessions() -> Result<()> {
    let machine = String::from_utf8(run("hostname", &["-s"])?)?;
    let raw = run("herdr", &["api", "snapshot"])?;
    let snapshot = serde_json::from_slice::<Response>(&raw)
        .context("unexpected `herdr api snapshot` output")?
        .result
        .snapshot;

    println!("{}", machine.trim());
    for ws in &snapshot.workspaces {
        println!("  {}", ws.label);
        for a in snapshot
            .agents
            .iter()
            .filter(|a| a.workspace_id == ws.workspace_id)
        {
            let title = a.terminal_title_stripped.as_deref().unwrap_or("");
            println!(
                "    [{}] {} ({}) {}",
                a.agent_status, a.agent, a.pane_id, title
            );
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("sessions") => sessions(),
        _ => {
            eprintln!("usage: mphant sessions");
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
