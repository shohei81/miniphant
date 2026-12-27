//! The agents that an agent starts itself: listed, followed, and part of what
//! their session is said to do.

use std::cell::RefCell;
use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

use mphant_protocol::diagnostics::{SessionReport, StatusFrom};
use mphant_protocol::{
    ChatMessage, Command, Role, ServerMessage, SessionStatus, StepKind, Subagent, SubagentStatus,
};

use crate::common::{Home, Hub};
use crate::diagnostics::once;
use crate::sessions::{Device, prompt};

/// Where the stand-in keeps those of its only conversation.
fn folder(home: &Home) -> PathBuf {
    let projects = fs::read_dir(home.user().join(".claude/projects")).unwrap();
    let inside = projects.flat_map(|project| fs::read_dir(project.unwrap().path()).unwrap());
    let mut dirs = inside.map(|entry| entry.unwrap().path().join("subagents"));
    dirs.find(|dir| dir.is_dir()).unwrap()
}

fn line(n: u32, role: &str, part: &str, stop: &str) -> String {
    format!(
        r#"{{"type":"{role}","uuid":"s{n}","parentUuid":"s{}","isSidechain":true,"timestamp":"2026-12-25T00:00:0{n}Z","message":{{"role":"{role}","content":[{part}],"stop_reason":{stop}}}}}"#,
        n - 1
    )
}

async fn listed(device: &mut Device, session: &str) -> Vec<Subagent> {
    let session = session.to_owned();
    match device.ask(Command::Subagents { session }).await {
        ServerMessage::Subagents { subagents, .. } => subagents,
        answer => panic!("{answer:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_works_until_its_subagents_are_done_and_they_are_followed() {
    let home = Home::new("subagents");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let mut tablet = Device::connect(&home, &hub, "tablet", false).await;
    let session = laptop.open(&home.project(), Some("claude")).await;
    assert_eq!(listed(&mut tablet, &session).await, []);

    // The turn that starts it is over at once.
    laptop.done(prompt(&session, "delegate")).await;
    let statuses = RefCell::new(Vec::new());
    let see = |d: &Device| {
        let seen = d.session(&session).map(|s| (s.status, s.subagents));
        let mut statuses = statuses.borrow_mut();
        if statuses.last() != seen.as_ref() {
            statuses.extend(seen);
        }
        seen
    };
    let works = Some((SessionStatus::Working, 1));
    laptop
        .until("a subagent at work", |d| see(d) == works)
        .await;

    // What only they do is told from what it does itself.
    let theirs = |of: &SessionReport| of.status_from == StatusFrom::Subagents;
    once(&mut laptop, &session, theirs).await;

    let one = &listed(&mut tablet, &session).await[0];
    assert_eq!((&*one.id, &*one.title), ("a1", "Look at the parser"));
    assert_eq!(one.role.as_deref(), Some("Explore"));
    assert_eq!((one.status, one.chat), (SubagentStatus::Working, true));

    // The step that started it says so.
    let chat = |of: String| Command::SessionChat {
        session: of,
        limit: 10,
    };
    let ServerMessage::SessionHistory { messages, .. } = tablet.ask(chat(session.clone())).await
    else {
        panic!("no history");
    };
    let started = messages.iter().find_map(|message| message.step.clone());
    let started = started.unwrap();
    assert_eq!(
        (started.kind, started.subagents),
        (StepKind::Agent, vec!["a1".to_owned()])
    );

    let its = format!("{session}/a1");
    let ServerMessage::SessionHistory { messages, .. } = tablet.ask(chat(its.clone())).await else {
        panic!("no history");
    };
    let said = |message: &ChatMessage| (message.role, message.text.clone());
    assert_eq!(
        messages.iter().map(said).collect::<Vec<_>>(),
        [(Role::User, "Read it".into())]
    );
    for other in ["a2", "../a1", ""] {
        let refused = tablet.refused(chat(format!("{session}/{other}"))).await;
        assert_eq!(refused, "no such subagent");
    }

    // What it does is heard while its agent has nothing to say.
    let mut transcript = File::options()
        .append(true)
        .open(folder(&home).join("agent-a1.jsonl"))
        .unwrap();
    let call =
        r#"{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"wc -l parser.rs"}}"#;
    writeln!(
        transcript,
        "{}",
        line(2, "assistant", call, r#""tool_use""#)
    )
    .unwrap();
    let ran = |m: &&ChatMessage| m.text == "Bash: wc -l parser.rs";
    tablet
        .until("its step", |d| d.chat.iter().any(|m| ran(&m) && !m.done))
        .await;
    let result = r#"{"type":"tool_result","tool_use_id":"t1","content":"214 parser.rs"}"#;
    writeln!(transcript, "{}", line(3, "user", result, "null")).unwrap();
    tablet
        .until("the end of its step", |d| {
            d.chat.iter().any(|m| ran(&m) && m.done)
        })
        .await;
    let seq = tablet.chat.iter().find(ran).unwrap().seq;
    let detail = Command::StepDetail { session: its, seq };
    let ServerMessage::StepDetail { output, .. } = tablet.ask(detail).await else {
        panic!("no step");
    };
    assert_eq!(output.as_deref(), Some("214 parser.rs"));

    // Its agent takes a prompt meanwhile.
    laptop.done(prompt(&session, "hello")).await;
    let answered = |d: &Device| d.chat.iter().any(|m| m.text == "you said hello");
    tablet.until("the answer", answered).await;
    // Long enough for the turn to count as over.
    let _ = tokio::time::timeout(
        Duration::from_millis(2500),
        laptop.until("nothing", |d| see(d) != works),
    )
    .await;
    assert_eq!(statuses.borrow().last(), works.as_ref());

    let text = r#"{"type":"text","text":"It has 214 lines."}"#;
    writeln!(
        transcript,
        "{}",
        line(4, "assistant", text, r#""end_turn""#)
    )
    .unwrap();
    let note = r#"{"agentType":"Explore","description":"Look at the parser","finished":true}"#;
    fs::write(folder(&home).join("agent-a1.meta.json"), note).unwrap();
    let done = Some((SessionStatus::Done, 0));
    laptop.until("the end", |d| see(d) == done).await;
    let told = statuses
        .borrow()
        .iter()
        .filter(|(status, _)| *status == SessionStatus::Done)
        .count();
    assert_eq!(told, 1, "{:?}", statuses.borrow());
    let one = &listed(&mut tablet, &session).await[0];
    assert_eq!(
        (one.status, one.ended_at.is_some()),
        (SubagentStatus::Done, true)
    );
}
