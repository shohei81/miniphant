//! `mph status`: on one screen, what is on the hub and what waits for the
//! user, with the command that answers each. Its JSON shapes are those of
//! every `--json`: a session, a bot and an approval read the same wherever
//! they are printed.

use anyhow::Result;
use mphant_protocol::{Approval, Bot, Session};
use serde_json::{Value, json};

use crate::{Machine, approvals, bots, connect, machine};

/// What a new connection hears first: the sessions, the bots and what waits
/// for approval, in that order. Nothing is asked of the hub.
pub async fn run(as_json: bool) -> Result<()> {
    let mut hub = connect().await?;
    let machine = machine(&mut hub).await?;
    let bots = bots(&mut hub).await?;
    let approvals = approvals(&mut hub).await?;
    if as_json {
        println!("{}", json(&machine, &bots, &approvals));
    } else {
        print!("{}", text(&machine, &bots, &approvals));
    }
    Ok(())
}

/// The sessions waiting for an answer.
pub fn waiting(machine: &Machine) -> impl Iterator<Item = &Session> {
    machine.sessions.iter().filter(|s| s.status == "blocked")
}

fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

fn text(machine: &Machine, bots: &[Bot], approvals: &[Approval]) -> String {
    let mut out = String::new();
    let mut needs_you = false;
    if machine.online {
        let waiting: Vec<_> = waiting(machine).collect();
        out.push_str(&format!(
            "{}: {}",
            machine.name,
            plural(machine.sessions.len(), "session", "sessions")
        ));
        if waiting.is_empty() {
            out.push('\n');
        } else {
            needs_you = true;
            out.push_str(&format!(
                ", {} for an answer: `mph inbox`\n",
                plural(waiting.len(), "waits", "wait")
            ));
            for s in waiting {
                out.push_str(&format!("  {} {} ({})\n", s.pane_id, s.agent, s.workspace));
            }
        }
    } else {
        out.push_str(&format!(
            "{}: herdr is not running, so no sessions\n",
            machine.name
        ));
    }
    if bots.is_empty() {
        out.push_str("No bots. Create one with `mph bot new <name> <engine>`.\n");
    } else {
        let busy: Vec<&str> = bots
            .iter()
            .filter(|b| b.busy)
            .map(|b| b.name.as_str())
            .collect();
        out.push_str(&plural(bots.len(), "bot", "bots"));
        if !busy.is_empty() {
            out.push_str(&format!(", {} busy: {}", busy.len(), busy.join(", ")));
        }
        out.push('\n');
    }
    if !approvals.is_empty() {
        needs_you = true;
        out.push_str(&format!(
            "{} for approval: `mph approvals`, then `mph approve <id>` or `mph deny <id>`\n",
            plural(approvals.len(), "request waits", "requests wait")
        ));
        for a in approvals {
            let who = a.bot.as_deref().unwrap_or("a device");
            out.push_str(&format!("  #{} {who}: {}\n", a.id, a.title));
        }
    }
    if !needs_you {
        out.push_str("Nothing waits for you.\n");
    }
    out
}

fn session(s: &Session) -> Value {
    json!({
        "session": s.pane_id,
        "agent": s.agent,
        "workspace": s.workspace,
        "title": s.title,
        "status": s.status,
        "cwd": s.cwd,
    })
}

fn bot(b: &Bot) -> Value {
    let routines: Vec<Value> = b
        .routines
        .iter()
        .map(|r| {
            json!({
                "name": r.name,
                "schedule": r.schedule(),
                "what": r.what,
                "report": r.report,
            })
        })
        .collect();
    json!({
        "name": b.name,
        "title": b.title,
        "engine": b.engine,
        "model": b.model,
        "cwd": b.cwd,
        "busy": b.busy,
        "routines": routines,
    })
}

fn approval(a: &Approval) -> Value {
    json!({ "id": a.id, "bot": a.bot, "title": a.title, "detail": a.detail })
}

/// A session with the end of its terminal, `screen`, or with `error` when
/// it could not be read: `mph read --json`, and each of `mph inbox --json`.
pub fn screen(s: &Session, screen: Result<&str, &str>) -> Value {
    let (screen, error) = match screen {
        Ok(text) => (Some(text), None),
        Err(why) => (None, Some(why)),
    };
    let mut value = session(s);
    value["screen"] = json!(screen);
    value["error"] = json!(error);
    value
}

/// `mph inbox --json`: the waiting sessions, each with its screen.
pub fn inbox_json(machine: &Machine, screens: &[(&Session, Result<String, String>)]) -> Value {
    let waiting: Vec<Value> = screens
        .iter()
        .map(|(s, read)| screen(s, read.as_deref().map_err(String::as_str)))
        .collect();
    json!({
        "machine": machine.name,
        "herdr": machine.online,
        "waiting": waiting,
    })
}

/// A notice as `mph notify --json` and each line of `mph notices --json`
/// print it.
pub fn notice_json(id: u64, bot: Option<&str>, title: &str, body: &str) -> Value {
    json!({ "notice": { "id": id, "bot": bot, "title": title, "body": body } })
}

/// `mph sessions --json`
pub fn sessions_json(machine: &Machine) -> Value {
    let sessions: Vec<Value> = machine.sessions.iter().map(session).collect();
    json!({
        "machine": machine.name,
        "herdr": machine.online,
        "sessions": sessions,
    })
}

/// `mph bots --json`
pub fn bots_json(bots: &[Bot]) -> Value {
    json!({ "bots": bots.iter().map(bot).collect::<Vec<_>>() })
}

/// `mph approvals --json`
pub fn approvals_json(approvals: &[Approval]) -> Value {
    json!({ "approvals": approvals.iter().map(approval).collect::<Vec<_>>() })
}

fn json(machine: &Machine, bots: &[Bot], approvals: &[Approval]) -> Value {
    let waiting: Vec<Value> = waiting(machine).map(session).collect();
    let busy: Vec<&str> = bots
        .iter()
        .filter(|b| b.busy)
        .map(|b| b.name.as_str())
        .collect();
    let approvals: Vec<Value> = approvals.iter().map(approval).collect();
    json!({
        "machine": machine.name,
        "herdr": machine.online,
        "sessions": machine.sessions.len(),
        "bots": bots.len(),
        "busy": busy,
        "needs_you": !waiting.is_empty() || !approvals.is_empty(),
        "waiting": waiting,
        "approvals": approvals,
    })
}

#[cfg(test)]
mod tests {
    use mphant_protocol::Session;

    use super::*;

    fn session(pane: &str, agent: &str, status: &str) -> Session {
        serde_json::from_value(json!({
            "id": format!("id-{pane}"),
            "pane_id": pane,
            "workspace": "web",
            "agent": agent,
            "status": status,
            "title": null,
            "cwd": null,
        }))
        .unwrap()
    }

    fn bot(name: &str, busy: bool) -> Bot {
        serde_json::from_value(json!({
            "name": name,
            "title": name,
            "engine": "opencode",
            "model": null,
            "cwd": null,
            "busy": busy,
            "routines": [],
        }))
        .unwrap()
    }

    fn approval(id: u64, bot: Option<&str>, title: &str) -> Approval {
        serde_json::from_value(json!({ "id": id, "bot": bot, "title": title, "detail": "{}" }))
            .unwrap()
    }

    fn machine(online: bool, sessions: Vec<Session>) -> Machine {
        Machine {
            name: "testbox".into(),
            online,
            sessions,
        }
    }

    #[test]
    fn waiting_sessions_and_approvals_are_listed_with_what_answers_them() {
        let machine = machine(
            true,
            vec![
                session("w1:p1", "codex", "working"),
                session("w1:p2", "claude", "blocked"),
            ],
        );
        let bots = [bot("pal", true), bot("scout", false)];
        let approvals = [
            approval(4, Some("pal"), "mail: send_mail"),
            approval(5, None, "rm -rf build"),
        ];
        assert_eq!(
            text(&machine, &bots, &approvals),
            "testbox: 2 sessions, 1 waits for an answer: `mph inbox`\n  \
             w1:p2 claude (web)\n\
             2 bots, 1 busy: pal\n\
             2 requests wait for approval: `mph approvals`, then `mph approve <id>` or `mph deny <id>`\n  \
             #4 pal: mail: send_mail\n  \
             #5 a device: rm -rf build\n",
        );
        let summary = json(&machine, &bots, &approvals);
        assert_eq!(summary["needs_you"], true);
        assert_eq!(summary["sessions"], 2);
        assert_eq!(summary["waiting"][0]["session"], "w1:p2");
        assert_eq!(summary["busy"], json!(["pal"]));
        assert_eq!(
            summary["approvals"][1],
            json!({ "id": 5, "bot": null, "title": "rm -rf build", "detail": "{}" })
        );
        assert_eq!(
            summary["waiting"][0],
            json!({
                "session": "w1:p2",
                "agent": "claude",
                "workspace": "web",
                "title": null,
                "status": "blocked",
                "cwd": null,
            })
        );
        // The lists print each the same as the summary does.
        assert_eq!(
            sessions_json(&machine)["sessions"][1],
            summary["waiting"][0]
        );
        assert_eq!(
            approvals_json(&approvals)["approvals"],
            summary["approvals"]
        );
        assert_eq!(
            bots_json(&bots)["bots"][0],
            json!({
                "name": "pal",
                "title": "pal",
                "engine": "opencode",
                "model": null,
                "cwd": null,
                "busy": true,
                "routines": [],
            })
        );
    }

    #[test]
    fn an_unreadable_screen_says_why_beside_the_session() {
        let blocked = session("w1:p2", "claude", "blocked");
        let machine = machine(true, vec![blocked.clone()]);
        let inbox = inbox_json(&machine, &[(&blocked, Err("pane is gone".into()))]);
        let mut expected = sessions_json(&machine)["sessions"][0].clone();
        expected["screen"] = Value::Null;
        expected["error"] = json!("pane is gone");
        assert_eq!(
            inbox,
            json!({ "machine": "testbox", "herdr": true, "waiting": [expected] })
        );
    }

    #[test]
    fn a_quiet_hub_says_nothing_waits() {
        let machine = machine(false, Vec::new());
        assert_eq!(
            text(&machine, &[], &[]),
            "testbox: herdr is not running, so no sessions\n\
             No bots. Create one with `mph bot new <name> <engine>`.\n\
             Nothing waits for you.\n",
        );
        let summary = json(&machine, &[], &[]);
        assert_eq!(summary["herdr"], false);
        assert_eq!(summary["needs_you"], false);
        assert_eq!(summary["waiting"], json!([]));
    }
}
