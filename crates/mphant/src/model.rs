//! `mph model`: which model and effort a session's agent uses, and another
//! one for it.

use anyhow::Result;
use mphant_client::replies;
use mphant_protocol::{Command, MeantFor, Session};
use serde_json::json;

use crate::explain::misuse;
use crate::{connect, find, reply};

/// What `mph model` was asked for.
#[derive(Debug, Default, PartialEq, Eq)]
struct Asked {
    session: String,
    model: Option<String>,
    effort: Option<String>,
    as_json: bool,
}

fn parse(args: &[&str]) -> Result<Asked> {
    let mut session = None;
    let mut asked = Asked::default();
    let mut args = args.iter().copied();
    while let Some(arg) = args.next() {
        match arg {
            "--effort" => {
                let value = args
                    .next()
                    .ok_or_else(|| misuse("--effort needs a value"))?;
                asked.effort = Some(value.to_owned());
            }
            "--json" => asked.as_json = true,
            option if option.starts_with("--") => {
                return Err(misuse(format!("unknown option `{option}`")));
            }
            word if session.is_none() => session = Some(word.to_owned()),
            word if asked.model.is_none() => asked.model = Some(word.to_owned()),
            word => return Err(misuse(format!("unexpected `{word}`"))),
        }
    }
    asked.session = session.ok_or_else(|| misuse("missing <session>"))?;
    if asked.as_json && (asked.model.is_some() || asked.effort.is_some()) {
        return Err(misuse(
            "--json prints what it uses, so not with another model or effort",
        ));
    }
    Ok(asked)
}

/// `model <session> [model] [--effort E] [--json]`, given the words after
/// `model`.
pub async fn run(args: &[&str]) -> Result<()> {
    let Asked {
        session,
        model,
        effort,
        as_json,
    } = parse(args)?;
    let mut hub = connect().await?;
    let session = find(&mut hub, &session).await?;
    if model.is_some() || effort.is_some() {
        let agent = MeantFor::in_session(&session);
        let told = Command::SetModel {
            session: session.id,
            model,
            effort,
        };
        return reply(replies::done(hub.call_for(agent, told).await?));
    }
    if as_json {
        println!(
            "{}",
            json!({ "session": session.id, "model": session.model, "effort": session.effort })
        );
    } else {
        println!("{}", text(&session));
    }
    Ok(())
}

fn text(session: &Session) -> String {
    match (&session.model, &session.effort) {
        (Some(model), Some(effort)) => format!("{model} with effort {effort}"),
        (Some(model), None) => model.clone(),
        (None, _) if session.agent.is_none() => "A shell has no model.".to_owned(),
        (None, _) => "Its model is not known.".to_owned(),
    }
}
