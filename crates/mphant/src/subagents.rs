//! `mph subagents`: the agents that a session's agent started to work for it.

use std::fmt::Write;

use anyhow::Result;
use mphant_client::replies;
use mphant_protocol::{Command, Subagent, SubagentStatus};
use serde_json::{Value, json};

use crate::explain::misuse;
use crate::history::{age, now};
use crate::{connect, find, reply, take_json};

/// `subagents <session> [--json]`, given the words after `subagents`.
pub async fn run(args: &[&str]) -> Result<()> {
    let (words, as_json) = take_json(args)?;
    let id = match *words {
        [] => return Err(misuse("missing <session>")),
        [id] => id,
        [_, odd, ..] => return Err(misuse(format!("unexpected `{odd}`"))),
    };
    let mut hub = connect().await?;
    let session = find(&mut hub, id).await?.id;
    let list = Command::Subagents { session };
    let list = reply(replies::subagents(hub.call(list).await?))?;
    if as_json {
        let list: Vec<Value> = list.iter().map(value).collect();
        println!("{}", json!({ "subagents": list }));
    } else if list.is_empty() {
        println!("The agent started no others in this conversation.");
    } else {
        for line in lines(&list, now()) {
            println!("{line}");
        }
    }
    Ok(())
}

fn value(one: &Subagent) -> Value {
    json!({
        "id": one.id,
        "title": one.title,
        "role": one.role,
        "status": one.status,
        "step": one.step,
        "started_at": one.started_at,
        "ended_at": one.ended_at,
        "parent": one.parent,
    })
}

/// A line for each: how long ago it ended, or began if it goes on.
fn lines(list: &[Subagent], now: u64) -> Vec<String> {
    let id = list.iter().map(|one| one.id.chars().count());
    let id = id.max().unwrap_or(0);
    let line = |one: &Subagent| {
        let status = match one.status {
            SubagentStatus::Working => "working",
            SubagentStatus::Done => "done",
            SubagentStatus::Failed => "failed",
            SubagentStatus::Unknown => "unknown",
        };
        let at = one.ended_at.or(one.started_at);
        let age = at.map_or(String::new(), |at| age(now.saturating_sub(at)));
        let mut line = format!("{age:>4}  {status:7}  {:id$}  {}", one.id, one.title);
        if let Some(role) = &one.role {
            let _ = write!(line, " ({role})");
        }
        if let Some(parent) = &one.parent {
            let _ = write!(line, ", for {parent}");
        }
        if let Some(step) = &one.step {
            let _ = write!(line, " · {}", step.title);
            if let Some(target) = &step.target {
                let _ = write!(line, ": {target}");
            }
        }
        line
    };
    list.iter().map(line).collect()
}
