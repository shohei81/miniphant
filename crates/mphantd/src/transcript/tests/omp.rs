use super::*;
use crate::transcript::messages::put;

#[test]
fn omp_transcript_reads_as_a_chat() {
    let messages = read_all(Format::Omp, &fixture("omp.jsonl"));
    assert_eq!(
        shown(&messages)[..10],
        [
            line(Role::User, "Reply with exactly: hello"),
            line(Role::Agent, "hello"),
            line(Role::User, "Read notes.txt and tell me its first line."),
            line(Role::Action, "read: notes.txt:1"),
            line(
                Role::Agent,
                "The first line of `notes.txt` is:\n\n`alpha line o"
            ),
            line(
                Role::User,
                "Use your ask tool to ask me whether to create ou"
            ),
            line(Role::Action, "ask"),
            line(Role::Action, "write: out.txt"),
            line(
                Role::Agent,
                "You answered yes, so I created `out.txt` with th"
            ),
            line(
                Role::User,
                "In English, list the numbers one to sixty as wor"
            ),
        ]
    );
    assert_eq!(messages.len(), 13);
}

/// The fixture's lines up to and including the one with `id`.
fn omp_tree_until(id: &str) -> String {
    omp_until("omp-tree.jsonl", id)
}

/// The lines of fixture `name` up to and including the one with `id`.
fn omp_until(name: &str, id: &str) -> String {
    let text = fixture(name);
    let at = text.find(&format!(r#""id":"{id}""#)).unwrap();
    let end = text[at..].find('\n').unwrap() + at + 1;
    text[..end].to_owned()
}

#[test]
fn omp_shows_only_the_branch_it_is_on() {
    // A read of notes.txt, then `/tree` back to "one." with a summary
    // and "say two", a late model call written on the first branch,
    // then back to where the first branch ended and "say three".
    let first = [
        line(Role::User, "say one"),
        line(Role::Agent, "one."),
        line(Role::User, "read notes.txt"),
        line(Role::Action, "read: notes.txt"),
        line(Role::Agent, "It says alpha line one."),
    ];
    let read = |id| shown(&read_all(Format::Omp, &omp_tree_until(id)));
    assert_eq!(read("a0000007"), first);
    let second = [
        line(Role::User, "say one"),
        line(Role::Agent, "one."),
        line(Role::Action, "branch summary"),
        line(Role::User, "say two"),
        line(Role::Agent, "two."),
    ];
    assert_eq!(read("a000000a"), second);
    // The late call keeps the branch the user is on.
    assert_eq!(read("a000000b"), second);
    let mut last = first.to_vec();
    last.extend([line(Role::User, "say three"), line(Role::Agent, "three.")]);
    assert_eq!(read("a000000d"), last);
}

#[test]
fn omp_shows_compactions_as_steps_and_starts_over_after_a_clear() {
    // "say one", a compaction, "say two", `/clear` and "say three",
    // then `/tree` back to "two." with a summary and "say four".
    let read = |id| shown(&read_all(Format::Omp, &omp_until("omp-clear.jsonl", id)));
    let before = [
        line(Role::User, "say one"),
        line(Role::Agent, "one."),
        line(Role::Action, "compact"),
        line(Role::User, "say two"),
        line(Role::Agent, "two."),
    ];
    assert_eq!(read("c0000006"), before);
    assert_eq!(read("c0000007"), []);
    assert_eq!(
        read("c0000009"),
        [line(Role::User, "say three"), line(Role::Agent, "three.")]
    );
    // Back on a branch without the `/clear`, what came before it is
    // the conversation again.
    let mut after = before.to_vec();
    after.extend([
        line(Role::Action, "branch summary"),
        line(Role::User, "say four"),
        line(Role::Agent, "four."),
    ]);
    assert_eq!(read("c000000c"), after);
}

#[test]
fn an_omp_clear_takes_out_messages_whose_entries_were_forgotten() {
    // A message the tree no longer knows (its entry forgotten, or read
    // before), then a `/clear` after an entry that said nothing.
    let mut transcript = Transcript::default();
    transcript.apply(put("old".into(), 0, Role::User, "long ago".into()));
    let mut reader = Reader::new(Format::Omp);
    let mut events = Vec::new();
    let text = omp_until("omp-clear.jsonl", "c0000009");
    let says = |line: &str| line.contains(r#""type":"message""#) || line.contains("compaction");
    for line in text.lines().filter(|line| {
        !says(line) || line.contains(r#""id":"c0000008""#) || line.contains(r#""id":"c0000009""#)
    }) {
        reader.parse(line.as_bytes(), &NOWHERE, &mut events);
    }
    let mut changes = Changes::default();
    for event in events {
        changes.apply(&mut transcript, event);
    }
    assert_eq!(changes.read(), Read::Replaced);
    assert_eq!(
        shown(&transcript.last(KEPT)),
        [line(Role::User, "say three"), line(Role::Agent, "three.")]
    );
}

#[test]
fn an_omp_clear_reaches_a_follower_as_cleared_then_what_follows() {
    let home = scratch("omp-clear-follow");
    let roots = Roots {
        omp: home.join("omp/sessions"),
        ..Roots::of(&home)
    };
    let path = roots.omp.join("-work-proj/2026_01c4d5e6.jsonl");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let text = omp_until("omp-clear.jsonl", "c0000009");
    let cut = omp_until("omp-clear.jsonl", "c0000006").len();
    fs::write(&path, &text[..cut]).unwrap();
    let reference = Reference {
        session: Some(AgentSession {
            agent: "omp".into(),
            kind: "path".into(),
            value: path.to_str().unwrap().into(),
        }),
        cwd: Some("/work/proj".into()),
    };
    let follower = Follower::default();
    let mut heard = Vec::new();
    follower.poll(Some(&reference), &roots, |rev, update| {
        heard.push((rev, update))
    });
    assert_eq!(follower.history(KEPT).1.len(), 5);
    heard.clear();

    let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
    std::io::Write::write_all(&mut file, &text.as_bytes()[cut..]).unwrap();
    follower.poll(Some(&reference), &roots, |rev, update| {
        heard.push((rev, update))
    });
    let (cleared, rest) = heard.split_first().unwrap();
    assert!(matches!(cleared.1, Update::Cleared));
    let after: Vec<ChatMessage> = rest
        .iter()
        .map(|(_, update)| match update {
            Update::Message(message) => message.clone(),
            Update::Cleared => panic!("cleared twice"),
        })
        .collect();
    assert_eq!(texts(&after), ["say three", "three."]);
    assert_eq!(follower.history(KEPT).1, after);
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn an_omp_branch_switch_reaches_a_follower_as_cleared_then_the_kept_messages() {
    let home = scratch("omp-tree-follow");
    let roots = Roots {
        omp: home.join("omp/sessions"),
        ..Roots::of(&home)
    };
    let path = roots.omp.join("-work-proj/2026_01b3c4d5.jsonl");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let text = fixture("omp-tree.jsonl");
    let cut = omp_tree_until("a0000007").len();
    fs::write(&path, &text[..cut]).unwrap();
    let reference = Reference {
        session: Some(AgentSession {
            agent: "omp".into(),
            kind: "path".into(),
            value: path.to_str().unwrap().into(),
        }),
        cwd: Some("/work/proj".into()),
    };
    let follower = Follower::default();
    let mut heard = Vec::new();
    follower.poll(Some(&reference), &roots, |rev, update| {
        heard.push((rev, update))
    });
    assert!(
        heard
            .drain(..)
            .all(|(_, update)| matches!(update, Update::Message(_)))
    );
    let before = follower.history(KEPT).1;
    assert_eq!(before.len(), 5);

    let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
    std::io::Write::write_all(&mut file, &text.as_bytes()[cut..]).unwrap();
    follower.poll(Some(&reference), &roots, |rev, update| {
        heard.push((rev, update))
    });
    let (cleared, rest) = heard.split_first().unwrap();
    assert!(matches!(cleared.1, Update::Cleared));
    let after: Vec<ChatMessage> = rest
        .iter()
        .map(|(_, update)| match update {
            Update::Message(message) => message.clone(),
            Update::Cleared => panic!("cleared twice"),
        })
        .collect();
    assert_eq!(
        texts(&after),
        [
            "say one",
            "one.",
            "read notes.txt",
            "read: notes.txt",
            "It says alpha line one.",
            "say three",
            "three.",
        ]
    );
    // The first branch's read shows finished again.
    assert!(after[3].done && !after[3].failed);
    // What was kept keeps its numbers; what is said again counts on.
    assert_eq!(after[..2], before[..2]);
    assert!(after[2].seq > before[4].seq);
    assert!(heard.windows(2).all(|w| w[0].0 + 1 == w[1].0));
    let (rev, history) = follower.history(KEPT);
    assert_eq!((rev, history), (heard.last().unwrap().0, after));
    fs::remove_dir_all(home).unwrap();
}

/// An omp entry: a message, or another `type` with `fields`.
fn omp_line(id: &str, parent: Option<&str>, kind: &str, fields: Value) -> String {
    let mut entry = serde_json::json!({
        "type": kind,
        "id": id,
        "parentId": parent,
        "timestamp": "2026-12-18T10:00:00.000Z",
    });
    let (Value::Object(entry_fields), Value::Object(more)) = (&mut entry, fields) else {
        panic!("fields of an entry");
    };
    entry_fields.extend(more);
    entry.to_string()
}

fn omp_said(id: &str, parent: Option<&str>, role: &str, text: &str) -> String {
    let message = serde_json::json!({
        "message": {"role": role, "content": [{"type": "text", "text": text}]},
    });
    omp_line(id, parent, "message", message)
}

#[test]
fn omp_shows_what_the_agent_tells_between_steps_and_not_its_thoughts() {
    let thought = |text: &str| serde_json::json!({"type": "thinking", "thinking": text});
    let mut told = thought("Two tests are left.\n\n");
    told["narration"] = true.into();
    let message = serde_json::json!({"message": {"role": "assistant", "content": [
        thought("The user asks what is left."),
        told,
        {"type": "toolCall", "id": "t1", "name": "read", "arguments": {"path": "a.txt"}},
    ]}});
    let lines = [
        omp_said("u1", None, "user", "What is left?"),
        omp_line("b1", Some("u1"), "message", message),
    ];
    assert_eq!(
        shown(&read_all(Format::Omp, &lines.join("\n"))),
        [
            line(Role::User, "What is left?"),
            line(Role::Agent, "Two tests are left."),
            (Role::Action, "read: a.txt".to_owned(), false, false),
        ]
    );
}

#[test]
fn omp_entries_off_the_tree_keep_the_conversation() {
    let read = |lines: &[String]| texts(&read_all(Format::Omp, &lines.join("\n")));
    let usage = |id: &str, parent: &str, leaf: Value| {
        omp_line(
            id,
            Some(parent),
            "model_usage",
            serde_json::json!({"activeLeafId": leaf, "purpose": "composer-prediction"}),
        )
    };
    let mut lines = vec![
        omp_said("u1", None, "user", "say one"),
        omp_said("b1", Some("u1"), "assistant", "one."),
        // Its parent is a line that was skipped: it follows the leaf.
        omp_said("u2", Some("gone0000"), "user", "say two"),
        omp_said("b2", Some("u2"), "assistant", "two."),
        // An id read already is left out.
        omp_said("b1", Some("u2"), "assistant", "once more."),
    ];
    assert_eq!(read(&lines), ["say one", "one.", "say two", "two."]);
    // A late call while the user was back on "one.".
    lines.push(usage("x1", "b2", "b1".into()));
    assert_eq!(read(&lines), ["say one", "one."]);
    // The leaf it names is not known: the latest entry that names
    // none is the leaf.
    lines.push(usage("x2", "b1", "nowhere1".into()));
    assert_eq!(read(&lines), ["say one", "one.", "say two", "two."]);
    // No leaf, then a new root.
    lines.push(usage("x3", "b2", Value::Null));
    assert_eq!(read(&lines), Vec::<String>::new());
    lines.push(omp_said("u3", None, "user", "say again"));
    assert_eq!(read(&lines), ["say again"]);

    // Back to a tool call whose result is on the branch left: the call
    // shows unfinished again.
    let call = serde_json::json!({"message": {"role": "assistant", "content": [
        {"type": "toolCall", "id": "toolu_1", "name": "read", "arguments": {"path": "a.txt"}}
    ]}});
    let result = serde_json::json!({"message": {
        "role": "toolResult", "toolCallId": "toolu_1", "toolName": "read",
        "content": [{"type": "text", "text": "a"}], "isError": false,
    }});
    let mut lines = vec![
        omp_said("u1", None, "user", "read a.txt"),
        omp_line("c1", Some("u1"), "message", call),
        omp_line("r1", Some("c1"), "message", result),
        omp_said("b1", Some("r1"), "assistant", "It says a."),
    ];
    let read = |lines: &[String]| shown(&read_all(Format::Omp, &lines.join("\n")));
    assert_eq!(
        read(&lines),
        [
            line(Role::User, "read a.txt"),
            line(Role::Action, "read: a.txt"),
            line(Role::Agent, "It says a."),
        ]
    );
    lines.push(omp_line(
        "k1",
        Some("c1"),
        "custom",
        serde_json::json!({"customType": "session_activation"}),
    ));
    assert_eq!(
        read(&lines),
        [
            line(Role::User, "read a.txt"),
            (Role::Action, "read: a.txt".to_owned(), false, false),
        ]
    );
}
