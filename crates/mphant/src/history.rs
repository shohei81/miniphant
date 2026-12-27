//! `mph history`: what the agents on the hub's machine kept of earlier
//! conversations, or those in which something was said, to go on with one.

use std::fmt::Write;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use mphant_client::{Connection, FoundConversations, replies};
use mphant_protocol::{
    Command, Conversation, FoundConversation, MAX_CONVERSATIONS, MAX_FOUND, Role,
};
use serde_json::{Value, json};

use crate::{connect, reply, take_json};

/// How many are printed for a person.
const SHOWN: u32 = 50;

/// `history [words] [--json]`, given the words after `history`.
pub async fn run(args: &[&str]) -> Result<()> {
    let (words, as_json) = take_json(args)?;
    if !words.is_empty() {
        return search(words.join(" "), as_json).await;
    }
    let limit = if as_json { MAX_CONVERSATIONS } else { SHOWN };
    let kept = list(&mut connect().await?, limit).await?;
    if as_json {
        let kept: Vec<Value> = kept.iter().map(value).collect();
        println!("{}", json!({ "conversations": kept }));
    } else if kept.is_empty() {
        println!("No agent kept a conversation.");
    } else {
        let kept: Vec<&Conversation> = kept.iter().collect();
        for line in lines(&kept, now()) {
            println!("{line}");
        }
    }
    Ok(())
}

/// Prints the conversations in which `query` was said, each with where.
async fn search(query: String, as_json: bool) -> Result<()> {
    let limit = if as_json { MAX_FOUND } else { SHOWN };
    let command = Command::FindConversations { query, limit };
    let answer = connect().await?.call(command).await?;
    let FoundConversations { found, truncated } = reply(replies::found_conversations(answer))?;
    if as_json {
        let found = found.iter().map(|one| {
            let mut value = value(&one.conversation);
            value["text"] = json!(one.text);
            value["role"] = json!(one.role);
            value["messages"] = json!(one.messages);
            value
        });
        let found: Vec<Value> = found.collect();
        println!(
            "{}",
            json!({ "conversations": found, "truncated": truncated })
        );
        return Ok(());
    }
    if found.is_empty() && !truncated {
        println!("Nobody said that in a conversation an agent kept.");
    }
    let kept: Vec<&Conversation> = found.iter().map(|one| &one.conversation).collect();
    for (line, one) in lines(&kept, now()).iter().zip(&found) {
        println!("{line}\n{}", said(one));
    }
    if truncated {
        println!("There may be more.");
    }
    Ok(())
}

pub fn now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |now| now.as_secs())
}

/// Where it was said, for the line below the conversation's.
fn said(one: &FoundConversation) -> String {
    let who = match one.role {
        Role::User => "you",
        _ => &one.conversation.agent,
    };
    let more = match one.messages {
        0 | 1 => String::new(),
        messages => format!(" ({messages} messages)"),
    };
    format!("      {who}: {}{more}", one.text.trim())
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

/// A line for each conversation. What can be long comes last.
fn lines(kept: &[&Conversation], now: u64) -> Vec<String> {
    let width = |of: fn(&Conversation) -> &str| {
        let widths = kept.iter().map(|one| of(one).chars().count());
        widths.max().unwrap_or(0)
    };
    let (agent, id) = (width(|one| &one.agent), width(|one| &one.id));
    let line = |one: &&Conversation| {
        let age = age(now.saturating_sub(one.used_at));
        let mut line = format!(
            "{age:>4}  {:agent$}  {:id$}  {} ({})",
            one.agent, one.id, one.title, one.cwd
        );
        if let Some(session) = &one.session {
            let _ = write!(line, ", open in session {session}");
        }
        line
    };
    kept.iter().map(line).collect()
}

pub fn age(seconds: u64) -> String {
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
            lines(&kept.each_ref(), now),
            [
                " now  claude  a-1   Fix the login (/work/web), open in session 3",
                "  2h  omp     b-22  Fix the login (/work/web)",
                " 90d  omp     c     Fix the login (/work/web)",
            ]
        );
    }
}
