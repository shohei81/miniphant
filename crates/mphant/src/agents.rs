//! `mph agents`: which agents the hub's machine has, and with which models
//! and efforts a session can be started there.

use std::fmt::Write;
use std::time::Duration;

use anyhow::{Result, bail};
use mphant_client::{StartOptions, replies};
use mphant_protocol::{AgentAccount, Command, Harness};
use serde_json::{Value, json};
use tokio::time::{Instant, sleep};

use crate::explain::misuse;
use crate::{connect, reply, take_json};

/// How long the agents may take to say what they have.
const PATIENCE: Duration = Duration::from_secs(40);
/// The most models listed of an agent that was not named.
const MOST: usize = 20;

/// `agents [agent] [--json]`, given the words after `agents`.
pub async fn run(args: &[&str]) -> Result<()> {
    let (words, as_json) = take_json(args)?;
    let named = match *words {
        [] => None,
        [name] => Some(name),
        [_, odd, ..] => return Err(misuse(format!("unexpected `{odd}`"))),
    };
    let mut harnesses = options().await?.harnesses;
    if let Some(name) = named {
        harnesses.retain(|harness| harness.name == name);
        if harnesses.is_empty() {
            bail!("no agent named `{name}`; see `mph agents`");
        }
    }
    if as_json {
        let agents: Vec<Value> = harnesses.iter().map(value).collect();
        println!("{}", json!({ "agents": agents }));
    } else {
        print!("{}", text(&harnesses, named.is_some()));
    }
    Ok(())
}

/// What the hub says once every agent was heard, or took too long.
async fn options() -> Result<StartOptions> {
    let mut hub = connect().await?;
    let until = Instant::now() + PATIENCE;
    loop {
        let options = reply(replies::start_options(
            hub.call(Command::StartOptions).await?,
        ))?;
        if !options.more || Instant::now() >= until {
            return Ok(options);
        }
        sleep(Duration::from_millis(200)).await;
    }
}

fn value(harness: &Harness) -> Value {
    let (signed_in, account) = match &harness.account {
        AgentAccount::Unknown => (None, None),
        AgentAccount::SignedOut => (Some(false), None),
        AgentAccount::SignedIn { with } => (Some(true), Some(with).filter(|with| !with.is_empty())),
    };
    let models: Vec<Value> = harness
        .models
        .iter()
        .map(|model| {
            json!({
                "id": model.id,
                "title": model.title,
                "detail": model.detail,
                "efforts": model.efforts,
                "default_effort": model.default_effort,
            })
        })
        .collect();
    json!({
        "agent": harness.name,
        "title": harness.title,
        "installed": harness.installed,
        "version": harness.version,
        "signed_in": signed_in,
        "account": account,
        "default_model": harness.default_model,
        "default_effort": harness.default_effort,
        "models": models,
        "detail": harness.detail,
    })
}

fn text(harnesses: &[Harness], whole: bool) -> String {
    let mut out = String::new();
    for harness in harnesses {
        let _ = write!(out, "{}  {}", harness.name, harness.title);
        if let Some(version) = &harness.version {
            let _ = write!(out, " {version}");
        }
        let state = match &harness.account {
            _ if !harness.installed => ", not installed",
            AgentAccount::Unknown => "",
            AgentAccount::SignedOut => ", not signed in",
            AgentAccount::SignedIn { with } if with.is_empty() => ", signed in",
            AgentAccount::SignedIn { with } => &format!(", signed in: {with}"),
        };
        out.push_str(state);
        out.push('\n');
        if let Some(detail) = &harness.detail {
            let _ = writeln!(out, "  {detail}");
        }
        if let Some(model) = &harness.default_model {
            let effort = harness.default_effort.as_deref();
            let effort = effort.map_or(String::new(), |effort| format!(" with effort {effort}"));
            let _ = writeln!(out, "  uses {model}{effort} unless told otherwise");
        }
        let shown = if whole { harness.models.len() } else { MOST };
        let models = &harness.models[..shown.min(harness.models.len())];
        let width = |of: fn(&mphant_protocol::AgentModel) -> &str| {
            let widths = models.iter().map(|model| of(model).chars().count());
            widths.max().unwrap_or(0)
        };
        let (id, title) = (width(|m| &m.id), width(|m| &m.title));
        for model in models {
            let line = format!(
                "  {:id$}  {:title$}  {}",
                model.id,
                model.title,
                model.efforts.join(" ")
            );
            out.push_str(line.trim_end());
            out.push('\n');
        }
        let more = harness.models.len() - models.len();
        if more > 0 {
            let _ = writeln!(out, "  and {more} more: `mph agents {}`", harness.name);
        }
    }
    out
}
