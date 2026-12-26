//! `mph history`: what the agents on the hub's machine kept of earlier
//! conversations, to go on with one.

use std::fmt::Write;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use mphant_client::{Connection, replies};
use mphant_protocol::{Command, Conversation, MAX_CONVERSATIONS};
use serde_json::{Value, json};

use crate::explain::misuse;
use crate::{connect, reply, take_json};

/// How many are printed for a person.
const SHOWN: u32 = 50;

/// `history [--json]`, given the words after `history`.
pub async fn run(args: &[&str]) -> Result<()> {
    let (words, as_json) = take_json(args)?;
    if let Some(odd) = words.first() {
        return Err(misuse(format!("unexpected `{odd}`")));
    }
    let limit = if as_json { MAX_CONVERSATIONS } else { SHOWN };
    let kept = list(&mut connect().await?, limit).await?;
    if as_json {
        let kept: Vec<Value> = kept.iter().map(value).collect();
        println!("{}", json!({ "conversations": kept }));
    } else if kept.is_empty() {
        println!("No agent kept a conversation.");
    } else {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        print!("{}", text(&kept, now.map_or(0, |now| now.as_secs())));
    }
    Ok(())
}

async fn list(hub: &mut Connection, limit: u32) -> Result<Vec<Conversation>> {
    reply(replies::conversations(
        hub.call(Command::Conversations { limit }).await?,
    ))
}

/// The harness and the folder of the conversation `id`, which have to be those
/// that are given.
pub async fn find(
    hub: &mut Connection,
    id: &str,
    harness: Option<&str>,
    folder: Option<&str>,
) -> Result<(String, String)> {
    let kept = list(hub, MAX_CONVERSATIONS).await?;
    let one = kept
        .into_iter()
        .find(|one| one.id == id && harness.is_none_or(|harness| one.agent == harness))
        .with_context(|| match harness {
            Some(harness) => format!("{harness} has no conversation `{id}`; see `mph history`"),
            None => format!("no conversation `{id}`; see `mph history`"),
        })?;
    if folder.is_some_and(|folder| folder != one.cwd) {
        bail!("this conversation goes on in {}", one.cwd);
    }
    Ok((one.agent, one.cwd))
}

fn value(one: &Conversation) -> Value {
    json!({
        "agent": one.agent,
        "id": one.id,
        "title": one.title,
        "cwd": one.cwd,
        "used_at": one.used_at,
        "session": one.session,
    })
}

/// A conversation a line. What can be long comes last.
fn text(kept: &[Conversation], now: u64) -> String {
    let width = |of: fn(&Conversation) -> &str| {
        let widths = kept.iter().map(|one| of(one).chars().count());
        widths.max().unwrap_or(0)
    };
    let (agent, id) = (width(|one| &one.agent), width(|one| &one.id));
    let mut out = String::new();
    for one in kept {
        let age = age(now.saturating_sub(one.used_at));
        let _ = write!(
            out,
            "{age:>4}  {:agent$}  {:id$}  {} ({})",
            one.agent, one.id, one.title, one.cwd
        );
        if let Some(session) = &one.session {
            let _ = write!(out, ", open in session {session}");
        }
        out.push('\n');
    }
    out
}

fn age(seconds: u64) -> String {
    match seconds {
        0..60 => "now".to_owned(),
        60..3600 => format!("{}m", seconds / 60),
        3600..86400 => format!("{}h", seconds / 3600),
        _ => format!("{}d", seconds / 86400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conversation_is_printed_with_its_age_and_the_session_that_has_it() {
        let one = |agent: &str, id: &str, used_at, session: Option<&str>| Conversation {
            agent: agent.to_owned(),
            id: id.to_owned(),
            title: "Fix the login".to_owned(),
            cwd: "/work/web".to_owned(),
            used_at,
            session: session.map(str::to_owned),
        };
        let now = 100_000_000;
        let kept = [
            one("claude", "a-1", now + 5, Some("3")),
            one("omp", "b-22", now - 7200, None),
            one("omp", "c", now - 90 * 86400, None),
        ];
        assert_eq!(
            text(&kept, now),
            " now  claude  a-1   Fix the login (/work/web), open in session 3\n  \
             2h  omp     b-22  Fix the login (/work/web)\n \
             90d  omp     c     Fix the login (/work/web)\n"
        );
    }
}
