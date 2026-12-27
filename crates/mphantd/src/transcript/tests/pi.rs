use std::collections::HashSet;
use std::time::SystemTime;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

use super::*;
use crate::transcript::find::{Writer, find, pi_folder};

const ANSWER: &str = "Hi there. This is **bold**.\n\n1. one\n2. two\n3. th";

#[test]
fn a_transcript_of_pis_reads_as_a_chat() {
    let messages = read_all(Format::Omp, &until("pi.jsonl", "57dc515a"));
    let shown = shown(&messages);
    let failed = |text: &str| (Role::Action, text.to_owned(), true, true);
    assert_eq!(
        shown[..2],
        [line(Role::User, "hello"), line(Role::Agent, ANSWER)]
    );
    assert_eq!(shown[3], line(Role::Action, "read: notes.txt"));
    assert_eq!(
        shown[12..],
        [
            failed("bash: echo out; exit 3"),
            line(Role::Agent, ANSWER),
            // The user's own command, and a skill of theirs.
            line(Role::Action, "bash: echo mine"),
            line(Role::User, "/skill:my-skill now"),
            line(Role::Agent, ANSWER),
            line(Role::User, "slow"),
            line(Role::Agent, "word word "),
            line(Role::Stopped, "Stopped."),
            line(Role::User, "fail"),
            line(Role::Problem, "400: {\"message\":\"No such thing.\"}"),
            line(Role::Action, "compact"),
            line(Role::User, "after it"),
            line(Role::Agent, ANSWER),
        ]
    );
}

#[test]
fn going_on_from_an_earlier_message_in_pi_leaves_the_rest_behind() {
    // `/tree` writes nothing itself; the next prompt names what it follows.
    let texts = texts(&read_all(Format::Omp, &fixture("pi.jsonl")));
    let last: Vec<&str> = texts.iter().rev().take(3).map(String::as_str).collect();
    assert_eq!(last[1..], ["another way", texts[1].as_str()]);
    assert!(!texts.iter().any(|text| text == "slow" || text == "compact"));
}

#[test]
fn what_a_model_tells_between_steps_is_known_by_the_signature_pi_keeps() {
    let part = |kind: &str| {
        let head = [b"\x0a\x02ab\x42", &[kind.len() as u8][..], kind.as_bytes()].concat();
        serde_json::json!({
            "type": "thinking", "thinking": format!("A {kind}."),
            "thinkingSignature": STANDARD.encode([&head[..], &[0; 40]].concat()),
        })
    };
    let entry = serde_json::json!({
        "type": "message", "id": "a", "parentId": null, "message": {
            "role": "assistant", "content": [part("thinking"), part("narration")],
        },
    });
    let messages = read_all(Format::Omp, &entry.to_string());
    assert_eq!(texts(&messages), ["A narration."]);
}

#[test]
fn files_given_to_pi_with_its_command_line_stand_beside_the_words() {
    let said = |text: &str| {
        let entry = serde_json::json!({
            "type": "message", "id": "a", "parentId": null,
            "message": { "role": "user", "content": [
                { "type": "text", "text": text },
                { "type": "image", "mimeType": "image/png", "data": "" },
            ] },
        });
        read_all(Format::Omp, &entry.to_string()).remove(0)
    };
    let message = said(
        "<file name=\"/work/a.png\"></file>\n<file name=\"/work/n.txt\">\none\n</file>\nCompare",
    );
    let names: Vec<_> = message.files.iter().map(|file| &*file.name).collect();
    assert_eq!(
        (&*message.text, &names[..]),
        ("Compare", &["a.png", "n.txt"][..])
    );
    assert_eq!(said("<file name> is what?").text, "<file name> is what?");
}

#[test]
fn the_conversation_of_a_pi_started_by_hand_is_the_one_written_in_its_folder() {
    let home = scratch("pi-find");
    let cwd = home.join("proj");
    fs::create_dir_all(&cwd).unwrap();
    let cwd = cwd.canonicalize().unwrap();
    let mut roots = Roots {
        pi: home.join("sessions"),
        ..Roots::of(&home)
    };
    let session = |dir: &Path, id: &str, cwd: &Path| {
        fs::create_dir_all(dir).unwrap();
        let head = serde_json::json!({ "type": "session", "id": id, "cwd": cwd });
        fs::write(dir.join(format!("2026_{id}.jsonl")), format!("{head}\n")).unwrap();
    };
    let nobody = HashSet::new();
    let found = |roots: &Roots| {
        let writer = Writer {
            agent: "pi",
            pid: 1,
            cwd: &cwd,
            started: SystemTime::now() - Duration::from_secs(60),
            tty: None,
            given: None,
            turn: None,
            sent: None,
            watched: false,
            title: "",
            resumed: &[],
            named: None,
            seen: None,
        };
        find(roots, &writer, None, &nobody).map(|found| found.session.value)
    };
    let folder = roots.pi.join(pi_folder(&cwd.to_string_lossy()));
    session(&folder, "a-1", &cwd);
    assert_eq!(found(&roots).as_deref(), Some("a-1"));
    // Its settings may name a place where all lie side by side.
    roots.pi = home.join("mine");
    session(&roots.pi, "b-2", &cwd);
    session(&roots.pi, "c-3", &home);
    assert_eq!(found(&roots).as_deref(), Some("b-2"));
    let at = |id: &str| AgentSession {
        agent: "pi".into(),
        kind: "id".into(),
        value: id.into(),
    };
    assert!(locate(&roots, &at("c-3"), None).is_some());
    assert!(locate(&roots, &at("a-1"), None).is_none());

    let agent = home.join(".pi/agent");
    assert_eq!(pi_sessions(&agent, &home), agent.join("sessions"));
    fs::create_dir_all(&agent).unwrap();
    for (set, dir) in [
        ("~/mine", home.join("mine")),
        ("rel", agent.join("sessions")),
    ] {
        let settings = serde_json::json!({ "sessionDir": set }).to_string();
        fs::write(agent.join("settings.json"), settings).unwrap();
        assert_eq!(pi_sessions(&agent, &home), dir);
    }
    fs::remove_dir_all(home).unwrap();
}
