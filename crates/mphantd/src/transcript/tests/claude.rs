use super::*;

#[test]
fn claude_code_transcript_reads_as_a_chat() {
    let messages = read_all(Format::Claude, &fixture("claude.jsonl"));
    assert_eq!(
        shown(&messages)[..9],
        [
            line(Role::User, "Reply with exactly: hello"),
            line(Role::Agent, "hello"),
            line(Role::User, "Read notes.txt and tell me its first line."),
            line(Role::Action, "Read: /work/proj/notes.txt"),
            line(
                Role::Agent,
                "notes.txt の最初の行は `alpha line one` です。"
            ),
            line(
                Role::User,
                "Create a file named out.txt containing the word "
            ),
            line(Role::Action, "Write: /work/proj/out.txt"),
            line(
                Role::Agent,
                "`/work/proj/out.txt` を作成し、中身として `done` を書き込みました。"
            ),
            line(
                Role::User,
                "In English, list the numbers one to sixty as wor"
            ),
        ]
    );
    let long = &messages[9];
    assert_eq!((long.role, long.done), (Role::Agent, true));
    assert!(
        long.text.starts_with("One\nTwo\n") && long.text.ends_with("Sixty"),
        "{}",
        long.text
    );
    // Thinking is not shown; the story after it is.
    assert_eq!(messages.len(), 12);
    assert!(messages.iter().all(|m| !m.text.contains("(thinking)")));
    assert!(messages.windows(2).all(|w| w[0].seq < w[1].seq));
}

#[test]
fn claude_code_shows_what_the_agent_tells_between_steps_and_not_its_thoughts() {
    // The heads of recorded signatures.
    const THOUGHT: &str = "CAQSjJ4BChAIExgCOAFCCHRoaW5raW5nEgxZbbJHgEDaXNHOXdEaDPRc7GRAZJQT";
    const TOLD: &str = "CAQS+AcKEQgTGAI4AUIJbmFycmF0aW9uEgxWDpPLNsAdeinwHVQaDIjfehd8uOpe";
    let block = |uuid: &str, text: &str, signature: &str| {
        serde_json::json!({
            "type": "assistant",
            "uuid": uuid,
            "timestamp": "2026-12-18T10:00:00.000Z",
            "message": {"role": "assistant", "content": [
                {"type": "thinking", "thinking": text, "signature": signature},
            ]},
        })
        .to_string()
    };
    let lines = [
        block("a1", "The user asks what is left.", THOUGHT),
        block("a2", "Two tests are left.\n\n", &format!("{TOLD}+/A=")),
        block("a3", "", TOLD),
    ];
    assert_eq!(
        shown(&read_all(Format::Claude, &lines.join("\n"))),
        [line(Role::Agent, "Two tests are left.")]
    );
}

#[test]
fn a_claude_code_rewind_takes_out_what_came_after_it() {
    // Recorded: three prompts, `/rewind` to the second and a new one,
    // `/compact`, then "Summarize from here" and "Summarize up to
    // here", which summarize and keep what was shown.
    assert_eq!(
        texts(&read_all(Format::Claude, &fixture("claude-rewind.jsonl"))),
        [
            "say one",
            "one.",
            "say four",
            "four.",
            "compact: manual",
            "/compact",
            "say five",
            "five.",
            "say six",
            "six.",
            "compact: manual",
            "say five",
            "five.",
            "say seven",
            "seven.",
            "compact: manual",
        ]
    );
    // Recorded: two reads at once, whose results branch off the
    // conversation by themselves, then a rewind to before them.
    assert_eq!(
        texts(&read_all(
            Format::Claude,
            &fixture("claude-rewind-tools.jsonl")
        )),
        ["say zero", "zero.", "say nine", "nine."]
    );
    // Recorded: the first prompt interrupted before a reply, which
    // Claude Code takes back, then a rewind to the first prompt.
    assert_eq!(
        texts(&read_all(
            Format::Claude,
            &fixture("claude-rewind-first.jsonl")
        )),
        ["say again", "again."]
    );
}

#[test]
fn compactions_mid_turn_and_odd_lines_keep_the_conversation() {
    // Claude Code compacts while a tool runs; its result follows the
    // call from before the boundary. Then a second compaction, and a
    // line that is not JSON.
    let lines = [
        r#"{"type":"user","uuid":"u1","parentUuid":null,"message":{"role":"user","content":"Fix the parser"}}"#,
        r#"{"type":"assistant","uuid":"a1","parentUuid":"u1","message":{"role":"assistant","content":[{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"make"}}]}}"#,
        r#"{"type":"system","subtype":"compact_boundary","uuid":"b1","parentUuid":null,"logicalParentUuid":"a1","compactMetadata":{"trigger":"auto"}}"#,
        r#"{"type":"user","uuid":"s1","parentUuid":"b1","isCompactSummary":true,"message":{"role":"user","content":"Summary."}}"#,
        r#"{"type":"user","uuid":"r1","parentUuid":"a1","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","is_error":false}]}}"#,
        r#"{"type":"assistant","uuid":"a2","parentUuid":"r1","message":{"role":"assistant","content":[{"type":"text","text":"Built."}]}}"#,
        r#"{"type":"user","uuid":"u2","parentUuid":"a2","message":{"role":"user","content":"Now test it"}}"#,
        "{not json",
        r#"{"type":"system","subtype":"compact_boundary","uuid":"b2","parentUuid":null,"logicalParentUuid":"u2","compactMetadata":{"trigger":"manual"}}"#,
        r#"{"type":"user","uuid":"s2","parentUuid":"b2","isCompactSummary":true,"message":{"role":"user","content":"Summary again."}}"#,
        r#"{"type":"assistant","uuid":"a3","parentUuid":"s2","message":{"role":"assistant","content":[{"type":"text","text":"Tested."}]}}"#,
    ];
    assert_eq!(
        shown(&read_all(Format::Claude, &lines.join("\n"))),
        [
            line(Role::User, "Fix the parser"),
            line(Role::Action, "Bash: make"),
            line(Role::Action, "compact: auto"),
            line(Role::Agent, "Built."),
            line(Role::User, "Now test it"),
            line(Role::Action, "compact: manual"),
            line(Role::Agent, "Tested."),
        ]
    );
}
