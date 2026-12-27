use super::*;

#[test]
fn codex_rollout_reads_as_a_chat() {
    let messages = read_all(Format::Codex, &fixture("codex.jsonl"));
    assert_eq!(
        shown(&messages)[..12],
        [
            line(Role::User, "Reply with exactly: hello"),
            line(Role::Agent, "hello"),
            line(Role::User, "Read notes.txt and tell me its first line."),
            line(Role::Agent, "I’ll read the first line of `notes.txt`."),
            line(Role::Action, "exec: head -n 1 notes.txt"),
            line(Role::Agent, "alpha line one"),
            line(
                Role::User,
                "Create a file named out.txt containing the word "
            ),
            line(
                Role::Agent,
                "I’ll write `done` to `out.txt` and verify the co"
            ),
            line(Role::Action, "exec: printf '%s\\n' done > out.txt"),
            line(Role::Action, "exec: cat out.txt"),
            line(
                Role::Agent,
                "Created [out.txt](/work/proj/out.txt) and verifi"
            ),
            line(
                Role::User,
                "In English, list the numbers one to sixty as wor"
            ),
        ]
    );
    // The environment Codex adds to the first turn is not the user's.
    assert!(
        messages
            .iter()
            .all(|m| !m.text.contains("environment_context"))
    );
    // The interrupted story ends the chat as stopped.
    let last = messages.last().unwrap();
    assert_eq!(last.role, Role::Stopped);
}

#[test]
fn a_codex_turn_that_failed_ends_in_its_error() {
    // As 0.178.0 writes it, without an `error` event.
    let lines = [
        r#"{"timestamp":"2026-12-27T15:33:21.123Z","ordinal":8,"type":"event_msg","payload":{"type":"item_completed","turn_id":"t1","item":{"type":"UserMessage","id":"u1","content":[{"type":"text","text":"hello","text_elements":[]}]}}}"#,
        r#"{"timestamp":"2026-12-27T15:33:21.146Z","ordinal":9,"type":"event_msg","payload":{"type":"task_complete","turn_id":"t1","last_agent_message":null,"error":{"message":"No such thing.","codex_error_info":"other"},"duration_ms":99}}"#,
        r#"{"timestamp":"2026-12-27T15:34:02.004Z","ordinal":15,"type":"event_msg","payload":{"type":"item_completed","turn_id":"t2","item":{"type":"UserMessage","id":"u2","content":[{"type":"text","text":"again","text_elements":[]}]}}}"#,
        r#"{"timestamp":"2026-12-27T15:34:05.310Z","ordinal":19,"type":"event_msg","payload":{"type":"task_complete","turn_id":"t2","last_agent_message":"Hi.","error":null,"duration_ms":3306}}"#,
    ];
    assert_eq!(
        shown(&read_all(Format::Codex, &lines.join("\n"))),
        [
            line(Role::User, "hello"),
            line(Role::Problem, "No such thing."),
            line(Role::User, "again"),
        ]
    );
}

/// Makes the follow look for a newer Codex rollout on its next read.
fn look_now(follow: &mut Follow) {
    if let Follow::Lines(lines) = follow {
        lines.looked = Instant::now().checked_sub(LOOK_AGAIN).unwrap();
    }
}

#[test]
fn a_codex_rewind_goes_on_in_a_new_rollout() {
    let home = scratch("codex-rewind");
    let roots = Roots {
        codex: home.join("sessions"),
        ..Roots::of(&home)
    };
    let day = roots.codex.join("2026/12/18");
    fs::create_dir_all(&day).unwrap();
    let recorded =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sessions/codex-rewind");
    let mut files: Vec<PathBuf> = fs::read_dir(&recorded)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    files.sort();
    let add = |file: &Path| fs::copy(file, day.join(file.file_name().unwrap())).unwrap();
    let session = AgentSession {
        agent: "codex".into(),
        kind: "id".into(),
        value: "01a2858c-0cdf-7af2-b6d9-d4b5e414db6b".into(),
    };

    // Recorded: four prompts, then a rewind to the second.
    add(&files[0]);
    let mut follow = Follow::new(locate(&roots, &session, None).unwrap());
    let mut transcript = Transcript::default();
    assert_eq!(
        texts(&follow.read(&mut transcript).unwrap().changed()),
        [
            "say one",
            "one.",
            "say two",
            "two.",
            "say three",
            "three.",
            "say four",
            "four."
        ]
    );
    look_now(&mut follow);
    assert_eq!(follow.read(&mut transcript).unwrap().changed(), []);

    // Codex goes on in a rollout that holds the first turn of this one.
    add(&files[1]);
    look_now(&mut follow);
    assert_eq!(follow.read(&mut transcript).unwrap(), Read::Again);
    let mut follow = follow.again();
    let mut transcript = Transcript::default();
    assert_eq!(
        texts(&follow.read(&mut transcript).unwrap().changed()),
        ["say one", "one.", "say five", "five.", "say six", "six."]
    );

    // Rewound again, to before "say five", then compacted.
    add(&files[2]);
    assert_eq!(
        locate(&roots, &session, None),
        Some(Source::File(
            Format::Codex,
            day.join(files[2].file_name().unwrap())
                .canonicalize()
                .unwrap()
        ))
    );
    look_now(&mut follow);
    assert_eq!(follow.read(&mut transcript).unwrap(), Read::Again);
    let mut follow = follow.again();
    let mut transcript = Transcript::default();
    assert_eq!(
        texts(&follow.read(&mut transcript).unwrap().changed()),
        [
            "say one",
            "one.",
            "say seven",
            "seven.",
            "compact",
            "say eight",
            "eight."
        ]
    );
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_codex_rollback_takes_out_the_last_turns() {
    let user = |id: &str, text: &str| {
        format!(
            r#"{{"timestamp":"2026-12-18T10:00:00Z","type":"event_msg","payload":{{"type":"item_completed","item":{{"type":"UserMessage","id":"{id}","content":[{{"type":"text","text":"{text}"}}]}}}}}}"#
        )
    };
    let agent = |id: &str, text: &str| {
        format!(
            r#"{{"timestamp":"2026-12-18T10:00:01Z","type":"event_msg","payload":{{"type":"item_completed","item":{{"type":"AgentMessage","id":"{id}","content":[{{"type":"Text","text":"{text}"}}]}}}}}}"#
        )
    };
    let back = |turns: u32| {
        format!(
            r#"{{"timestamp":"2026-12-18T10:00:02Z","type":"event_msg","payload":{{"type":"thread_rolled_back","num_turns":{turns}}}}}"#
        )
    };
    let lines = [
        user("u1", "one"),
        agent("a1", "One."),
        user("u2", "two"),
        agent("a2", "Two."),
        user("u3", "three"),
        agent("a3", "Three."),
        back(2),
        user("u4", "four"),
        agent("a4", "Four."),
        back(0),
        back(9),
        user("u5", "five"),
    ];
    assert_eq!(
        texts(&read_all(Format::Codex, &lines[..9].join("\n"))),
        ["one", "One.", "four", "Four."]
    );
    // Back past everything read: nothing is left.
    assert_eq!(texts(&read_all(Format::Codex, &lines.join("\n"))), ["five"]);
}
