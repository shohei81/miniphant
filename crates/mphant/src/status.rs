//! `mph status`: on one screen, what is on the hub and what waits for the
//! user, with the command that shows it. Its JSON shapes are those of every
//! `--json`: a session reads the same wherever it is printed.

use anyhow::Result;
use mphant_protocol::{Session, SessionStatus};
use serde_json::{Value, json};

use crate::{Machine, connect, machine};

/// What a new connection hears first. Nothing is asked of the hub.
pub async fn run(as_json: bool) -> Result<()> {
    let machine = machine(&mut connect().await?).await?;
    if as_json {
        println!("{}", json(&machine));
    } else {
        print!("{}", text(&machine));
    }
    Ok(())
}

/// The sessions waiting for an answer.
pub fn waiting(machine: &Machine) -> impl Iterator<Item = &Session> {
    machine
        .sessions
        .iter()
        .filter(|s| s.status == SessionStatus::Blocked)
}

/// What runs in a session, for a person to read.
pub fn agent(session: &Session) -> &str {
    session.agent.as_deref().unwrap_or("shell")
}

fn text(machine: &Machine) -> String {
    let name = &machine.name;
    let mut out = match machine.sessions.len() {
        0 => format!("{name}: no sessions. Start one with `mph new`."),
        1 => format!("{name}: 1 session"),
        count => format!("{name}: {count} sessions"),
    };
    let waiting: Vec<_> = waiting(machine).collect();
    match waiting.len() {
        0 => out.push_str("\nNothing waits for you.\n"),
        1 => out.push_str(", 1 waits for an answer: `mph inbox`\n"),
        count => out.push_str(&format!(", {count} wait for an answer: `mph inbox`\n")),
    }
    for s in waiting {
        out.push_str(&format!("  {} {} ({})\n", s.id, agent(s), s.name));
    }
    out
}

fn session(s: &Session) -> Value {
    json!({
        "session": s.id,
        "agent": s.agent,
        "name": s.name,
        "pinned": s.pinned,
        "title": s.title,
        "status": s.status,
        "cwd": s.cwd,
        "repo": s.repo,
        "branch": s.branch,
        "worktree": s.worktree,
        "subagents": s.subagents,
        "context": s.context.as_ref().map(|context| json!({
            "tokens": context.tokens,
            "window": context.window,
            "percent": context.percent(),
            "compact": context.compact,
        })),
    })
}

/// A session with the end of its terminal, `screen`, or with `error` when
/// it could not be read: `mph read --json`, and each of `mph inbox --json`.
pub fn screen(s: &Session, screen: Result<&str, &str>) -> Value {
    let mut value = session(s);
    value["screen"] = json!(screen.ok());
    value["error"] = json!(screen.err());
    value
}

/// `mph inbox --json`: the waiting sessions, each with its screen.
pub fn inbox_json(machine: &Machine, screens: &[(&Session, Result<String, String>)]) -> Value {
    let waiting: Vec<Value> = screens
        .iter()
        .map(|(s, read)| screen(s, read.as_deref().map_err(String::as_str)))
        .collect();
    json!({ "machine": machine.name, "waiting": waiting })
}

/// A notice as `mph notify --json` and each line of `mph notices --json`
/// print it.
pub fn notice_json(id: u64, session: Option<&str>, title: &str, body: &str) -> Value {
    json!({ "notice": { "id": id, "session": session, "title": title, "body": body } })
}

/// `mph sessions --json`
pub fn sessions_json(machine: &Machine) -> Value {
    let sessions: Vec<Value> = machine.sessions.iter().map(session).collect();
    json!({ "machine": machine.name, "sessions": sessions })
}

fn json(machine: &Machine) -> Value {
    let waiting: Vec<Value> = waiting(machine).map(session).collect();
    json!({
        "machine": machine.name,
        "sessions": machine.sessions.len(),
        "needs_you": !waiting.is_empty(),
        "waiting": waiting,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn machine(sessions: Value) -> Machine {
        Machine {
            name: "testbox".into(),
            sessions: serde_json::from_value(sessions).unwrap(),
        }
    }

    #[test]
    fn waiting_sessions_are_listed_with_what_shows_them() {
        let machine = machine(json!([
            { "id": "1", "name": "api", "status": "working" },
            { "id": "4", "agent": "claude", "name": "web", "status": "blocked", "branch": "main",
              "context": { "tokens": 170_000, "window": 200_000, "compact": "/compact" } },
        ]));
        assert_eq!(
            text(&machine),
            "testbox: 2 sessions, 1 waits for an answer: `mph inbox`\n  4 claude (web)\n",
        );
        let summary = json(&machine);
        assert_eq!(
            summary,
            json!({
                "machine": "testbox",
                "sessions": 2,
                "needs_you": true,
                "waiting": [{
                    "session": "4",
                    "agent": "claude",
                    "name": "web",
                    "pinned": false,
                    "title": null,
                    "status": "blocked",
                    "cwd": null,
                    "repo": null,
                    "branch": "main",
                    "worktree": false,
                    "subagents": 0,
                    "context": {
                        "tokens": 170_000,
                        "window": 200_000,
                        "percent": 85,
                        "compact": "/compact",
                    },
                }],
            })
        );
        // The list prints each the same as the summary does; a shell has no
        // agent.
        let listed = sessions_json(&machine);
        assert_eq!(listed["sessions"][1], summary["waiting"][0]);
        assert_eq!(listed["sessions"][0]["agent"], Value::Null);
        assert_eq!(listed["sessions"][0]["context"], Value::Null);
    }

    #[test]
    fn a_quiet_hub_says_so() {
        assert_eq!(
            text(&machine(json!([]))),
            "testbox: no sessions. Start one with `mph new`.\nNothing waits for you.\n",
        );
        assert_eq!(json(&machine(json!([])))["needs_you"], false);
    }
}
