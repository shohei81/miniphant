//! `mph commands`: what a session's agent offers under `/`.

use anyhow::Result;
use mphant_client::replies;
use mphant_protocol::{AgentCommand, Command};
use serde_json::json;

use crate::explain::misuse;
use crate::{connect, find, reply, take_json};

/// `commands <session> [--json]`, given the words after `commands`.
pub async fn run(args: &[&str]) -> Result<()> {
    let (words, as_json) = take_json(args)?;
    let id = match *words {
        [] => return Err(misuse("missing <session>")),
        [id] => id,
        [_, odd, ..] => return Err(misuse(format!("unexpected `{odd}`"))),
    };
    let mut hub = connect().await?;
    let session = find(&mut hub, id).await?.id;
    let answer = hub.call(Command::AgentCommands { session }).await?;
    let commands = reply(replies::agent_commands(answer))?;
    if as_json {
        let commands: Vec<_> = commands
            .iter()
            .map(|c| json!({ "name": c.name, "detail": c.detail }))
            .collect();
        println!("{}", json!({ "commands": commands }));
    } else if commands.is_empty() {
        println!("There are no commands to read now.");
    } else {
        print!("{}", columns(&commands));
    }
    Ok(())
}

/// The longest name that others are lined up with; a longer one pushes its
/// own detail to the right.
const WIDEST: usize = 30;

/// A command a line, the details one below the other.
fn columns(commands: &[AgentCommand]) -> String {
    let width = commands
        .iter()
        .map(|c| c.name.chars().count())
        .filter(|&width| width <= WIDEST)
        .max()
        .unwrap_or(0);
    let mut out = String::new();
    for AgentCommand { name, detail } in commands {
        out.push_str(format!("{name:width$}  {detail}").trim_end());
        out.push('\n');
    }
    out
}
