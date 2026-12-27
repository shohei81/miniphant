//! The steps of each harness's transcript, and what each was given and said.

use std::io::Write as _;

use mphant_protocol::{MAX_STEP_BYTES, Step, StepKind};
use rusqlite::Connection;
use serde_json::json;

use super::*;

/// A follower of the one conversation of a harness, in `/work/proj`.
struct Followed {
    home: PathBuf,
    roots: Roots,
    reference: Reference,
    follower: Follower,
}

impl Followed {
    fn new(name: &str, agent: &str, kind: &str, value: impl Fn(&Roots) -> String) -> Self {
        let home = scratch(&format!("steps-{name}"));
        let roots = Roots {
            claude: home.join("claude/projects"),
            codex: home.join("codex/sessions"),
            omp: home.join("omp/agent/sessions"),
            pi: home.join("pi/agent/sessions"),
            opencode: home.join("opencode.db"),
            grok: home.join("grok/agent-host/sessions"),
            agy: home.join("agy"),
            claude_state: home.join("claude.json"),
        };
        let reference = Reference {
            session: Some(AgentSession {
                agent: agent.into(),
                kind: kind.into(),
                value: value(&roots),
            }),
            cwd: Some("/work/proj".into()),
        };
        Self {
            home,
            roots,
            reference,
            follower: Follower::default(),
        }
    }

    /// The path of the transcript of a harness that writes lines, which is
    /// `text` so far.
    fn lines(agent: &str, name: &str, text: &str) -> (Self, PathBuf) {
        let place = |roots: &Roots| match agent {
            "claude" => roots.claude.join("-work-proj/aaaa-1.jsonl"),
            "codex" => roots
                .codex
                .join("2026/12/11/rollout-2026-12-11T10-01-37-aaaa-1.jsonl"),
            "pi" => roots.pi.join("--work-proj--/2026_aaaa-1.jsonl"),
            _ => roots.omp.join("-work-proj/2026_aaaa-1.jsonl"),
        };
        let (kind, value): (_, fn(PathBuf) -> String) = match agent {
            "omp" => ("path", |path| path.to_str().unwrap().into()),
            _ => ("id", |_| "aaaa-1".into()),
        };
        let followed = Self::new(name, agent, kind, |roots| value(place(roots)));
        let path = place(&followed.roots);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        (followed, path)
    }

    /// The steps there are now, with their numbers.
    fn steps(&self) -> Vec<(u64, Step, bool, bool)> {
        self.follower
            .poll(Some(&self.reference), &self.roots, |_, _| {});
        let messages = self.follower.history(KEPT).1;
        for message in &messages {
            assert_eq!(message.step.is_some(), message.role == Role::Action);
        }
        messages
            .into_iter()
            .filter_map(|m| Some((m.seq, m.step?, m.done, m.failed)))
            .collect()
    }

    fn detail(&self, seq: u64) -> (String, Option<String>, bool) {
        let detail = self.follower.detail(seq).unwrap();
        (detail.input, detail.output, detail.cut)
    }

    fn gone(&self, seq: u64) {
        let refused = self.follower.detail(seq).unwrap_err().to_string();
        assert_eq!(refused, "This step is not in the conversation any more.");
    }
}

impl Drop for Followed {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.home);
    }
}

fn step(kind: StepKind, title: &str, target: &str, took_ms: Option<u64>) -> Step {
    Step {
        kind,
        title: title.into(),
        target: Some(target.into()),
        added: None,
        removed: None,
        took_ms,
        subagents: Vec::new(),
    }
}

fn edit(step: Step, added: u32, removed: u32) -> Step {
    Step {
        added: Some(added),
        removed: Some(removed),
        ..step
    }
}

const NEW_FILE: &str = "--- /dev/null\n+++ b/out.txt\n@@ -0,0 +1,1 @@\n+done";

/// The fixture as it was once the line with `mark` was written, then the
/// rest.
fn halves(name: &str, mark: &str) -> (String, String) {
    let text = fixture(name);
    let at = text.find(mark).unwrap();
    let cut = at + text[at..].find('\n').unwrap() + 1;
    (text[..cut].to_owned(), text[cut..].to_owned())
}

fn append(path: &Path, text: &str) {
    let mut file = fs::OpenOptions::new().append(true).open(path).unwrap();
    file.write_all(text.as_bytes()).unwrap();
}

#[test]
fn claude_code_steps() {
    let (before, after) = halves("claude.jsonl", r#""name":"Write""#);
    let (followed, path) = Followed::lines("claude", "claude", &before);
    let steps = followed.steps();
    let write = edit(step(StepKind::Edit, "Write", "out.txt", None), 1, 0);
    let read = step(StepKind::Read, "Read", "notes.txt", Some(29));
    assert_eq!(steps[0].1, read);
    assert_eq!((&steps[1].1, steps[1].2), (&write, false));
    // While it runs there is nothing it said.
    assert_eq!(followed.detail(steps[1].0), (NEW_FILE.into(), None, false));

    append(&path, &after);
    let steps = followed.steps();
    let write = Step {
        took_ms: Some(31_787),
        ..write
    };
    assert_eq!((&steps[1].1, steps[1].2, steps[1].3), (&write, true, false));
    assert_eq!(
        followed.detail(steps[0].0),
        (
            "file_path: /work/proj/notes.txt\nlimit: 1".into(),
            Some("1\talpha line one".into()),
            false
        )
    );
    let (input, output, _) = followed.detail(steps[1].0);
    assert_eq!(input, NEW_FILE);
    assert!(output.unwrap().starts_with("File created successfully"));

    // A message that is no step, one that never was, and a transcript that
    // went away.
    followed.gone(1);
    followed.gone(9999);
    fs::write(&path, "x".repeat(20_000)).unwrap();
    followed.gone(steps[0].0);
    fs::remove_file(&path).unwrap();
    followed.gone(steps[0].0);
}

#[test]
fn what_claude_code_notes_of_an_edit_counts_more_than_its_arguments() {
    let entry = |id: &str, kind: &str, time: &str, content: Value, result: Value| {
        json!({
            "type": kind, "uuid": id, "timestamp": format!("2026-12-18T10:00:{time}Z"),
            "message": { "role": kind, "content": [content] }, "toolUseResult": result,
        })
        .to_string()
            + "\n"
    };
    let call = |id: &str, name: &str, input: Value| json!({ "type": "tool_use", "id": id, "name": name, "input": input });
    let result = |id: &str, content: Value, failed: bool| json!({ "type": "tool_result", "tool_use_id": id, "content": content, "is_error": failed });
    let old = "a\nb\nc\nd\ne\nf\ng\nh";
    let edits = json!({ "file_path": "/work/proj/src/a.rs", "old_string": old, "new_string": old.replace('b', "B").replace('g', "G") });
    let noted = json!({
        "filePath": "/work/proj/src/a.rs",
        "structuredPatch": [
            { "oldStart": 41, "oldLines": 2, "newStart": 41, "newLines": 2, "lines": [" a", "-b", "+B"] },
            { "oldStart": 47, "oldLines": 1, "newStart": 47, "newLines": 1, "lines": ["-g", "+G"] },
        ],
    });
    let long = format!("\u{1b}[31m{}end", "line\n".repeat(MAX_STEP_BYTES));
    let png = json!([{ "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": "AAAAAAAA" } }]);
    let text = [
        entry("a1", "assistant", "00.000", call("t1", "Edit", edits.clone()), Value::Null),
        entry("u1", "user", "00.250", result("t1", "ok".into(), false), noted),
        entry("a2", "assistant", "01.000", call("t2", "Edit", edits), Value::Null),
        entry(
            "u2",
            "user",
            "01.010",
            result("t2", "<tool_use_error>String to replace not found.</tool_use_error>".into(), true),
            "Error: String to replace not found.".into(),
        ),
        entry("a3", "assistant", "02.000", call("t3", "Bash", json!({ "command": "yes" })), Value::Null),
        entry("u3", "user", "05.000", result("t3", long.into(), false), Value::Null),
        entry("a4", "assistant", "06.000", call("t4", "Read", json!({ "file_path": "/work/a.png" })), Value::Null),
        entry("u4", "user", "06.001", result("t4", png, false), Value::Null),
        json!({ "type": "system", "subtype": "compact_boundary", "uuid": "b1", "timestamp": "2026-12-18T10:00:07Z", "compactMetadata": { "trigger": "auto" } }).to_string() + "\n",
    ]
    .concat();
    let (followed, _) = Followed::lines("claude", "claude-edit", &text);
    let steps = followed.steps();
    let seqs: Vec<u64> = steps.iter().map(|step| step.0).collect();
    assert_eq!(
        steps.into_iter().map(|s| (s.1, s.3)).collect::<Vec<_>>(),
        [
            (
                edit(step(StepKind::Edit, "Edit", "src/a.rs", Some(250)), 2, 2),
                false
            ),
            // What failed changed nothing.
            (step(StepKind::Edit, "Edit", "src/a.rs", Some(10)), true),
            (step(StepKind::Run, "Bash", "yes", Some(3000)), false),
            (step(StepKind::Read, "Read", "/work/a.png", Some(1)), false),
            (step(StepKind::Compact, "compact", "auto", None), false),
        ]
    );
    assert_eq!(
        followed.detail(seqs[0]).0,
        "--- a/src/a.rs\n+++ b/src/a.rs\n@@ -41,2 +41,2 @@\n a\n-b\n+B\n@@ -47,1 +47,1 @@\n-g\n+G"
    );
    let (tried, said, _) = followed.detail(seqs[1]);
    assert!(tried.contains("-b\n") && tried.contains("+B\n"), "{tried}");
    assert_eq!(said.unwrap(), "String to replace not found.");
    let (input, output, cut) = followed.detail(seqs[2]);
    let output = output.unwrap();
    assert_eq!((input.as_str(), cut), ("yes", true));
    assert!(output.len() <= MAX_STEP_BYTES && output.starts_with("line\n"));
    assert!(output.ends_with("line\nend"));
    let picture = followed.detail(seqs[3]).1.unwrap();
    assert_eq!(picture, "[image/png, 6 bytes]");
    assert_eq!(followed.detail(seqs[4]), ("auto".into(), None, false));
}

#[test]
fn steps_taken_back_are_gone() {
    let text = fixture("claude-rewind.jsonl");
    let call = |id: &str, parent: Value| {
        json!({
            "type": "assistant", "uuid": id, "parentUuid": parent,
            "message": { "role": "assistant", "content": [{ "type": "tool_use", "id": "t1", "name": "Bash", "input": { "command": "ls" } }] },
        })
        .to_string()
            + "\n"
    };
    let user = |id: &str, parent: Value| {
        json!({ "type": "user", "uuid": id, "parentUuid": parent, "message": { "role": "user", "content": "go" } })
            .to_string()
            + "\n"
    };
    let (followed, path) = Followed::lines(
        "claude",
        "rewound",
        &(user("u1", Value::Null) + &call("a1", "u1".into())),
    );
    let seq = followed.steps()[0].0;
    assert_eq!(followed.detail(seq).0, "ls");
    append(&path, &user("u2", Value::Null));
    assert_eq!(followed.steps(), []);
    followed.gone(seq);
    // Another transcript in its place: old numbers name none of its steps.
    let before = followed.follower.history(KEPT).1;
    fs::write(&path, "").unwrap();
    followed.steps();
    append(&path, &text);
    followed.steps();
    let after = followed.follower.history(KEPT).1;
    assert!(after[0].seq > before.last().unwrap().seq);
}

#[test]
fn codex_steps() {
    let (before, after) = halves("codex.jsonl", "sandbox_permissions");
    let (followed, path) = Followed::lines("codex", "codex", &before);
    let run = |command: &str, took| step(StepKind::Run, "exec", command, took);
    let steps = followed.steps();
    assert_eq!(steps[0].1, run("head -n 1 notes.txt", Some(675)));
    let print = "printf '%s\\n' done > out.txt";
    assert_eq!((&steps[1].1, steps[1].2), (&run(print, None), false));
    assert_eq!(followed.detail(steps[1].0), (print.into(), None, false));

    append(&path, &after);
    let steps = followed.steps();
    assert_eq!(steps[1].1, run(print, Some(11_223)));
    assert_eq!(steps[2].1, run("cat out.txt", Some(101)));
    let said = |step: usize| followed.detail(steps[step].0);
    // Without what Codex tells the model about the run.
    assert_eq!(
        said(0),
        (
            "head -n 1 notes.txt".into(),
            Some("alpha line one\n".into()),
            false
        )
    );
    assert_eq!(said(1).1.unwrap(), "");
    assert_eq!(said(2).1.unwrap(), "done\n");
}

#[test]
fn codex_edits_and_failed_commands() {
    let line = |time: &str, payload: Value| {
        json!({ "timestamp": format!("2026-12-18T10:00:{time}Z"), "type": "response_item", "payload": payload })
            .to_string()
            + "\n"
    };
    let patch = "*** Begin Patch\n*** Update File: /work/proj/src/a.rs\n@@ fn a() {\n-one\n+two\n*** Add File: b.txt\n+x\n*** End Patch\n";
    let failed = "Chunk ID: 1a\nWall time: 0.1 seconds\nProcess exited with code 2\nOriginal token count: 4\nOutput:\nno rule\n";
    let text = [
        line("00", json!({ "type": "custom_tool_call", "call_id": "c1", "name": "apply_patch", "input": patch })),
        line("01", json!({ "type": "custom_tool_call_output", "call_id": "c1", "output": "Exit code: 0\nWall time: 0 seconds\nOutput:\nSuccess. Updated the following files:\nM src/a.rs\n" })),
        line("02", json!({ "type": "function_call", "call_id": "c2", "name": "exec_command", "arguments": "{\"cmd\":\"make\",\"yield_time_ms\":1000}" })),
        line("04", json!({ "type": "function_call_output", "call_id": "c2", "output": failed })),
        line("05", json!({ "type": "function_call", "call_id": "c3", "name": "view_image", "arguments": "{\"path\":\"/work/proj/a.png\"}" })),
        line("06", json!({ "type": "function_call_output", "call_id": "c3", "output": [{ "type": "input_image", "image_url": "data:image/png;base64,AAAA" }] })),
    ]
    .concat();
    let (followed, _) = Followed::lines("codex", "codex-edit", &text);
    let steps = followed.steps();
    assert_eq!(
        steps[0].1,
        edit(
            step(StepKind::Edit, "apply_patch", "src/a.rs, b.txt", Some(1000)),
            2,
            1
        )
    );
    assert_eq!(
        followed.detail(steps[0].0),
        (
            "--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1,1 +1,1 @@ fn a() {\n-one\n+two\n--- /dev/null\n+++ b/b.txt\n@@ -0,0 +1,1 @@\n+x".into(),
            Some("Success. Updated the following files:\nM src/a.rs\n".into()),
            false
        )
    );
    assert_eq!(
        (&steps[1].1, steps[1].3),
        (
            &step(StepKind::Run, "exec_command", "make", Some(2000)),
            true
        )
    );
    assert_eq!(followed.detail(steps[1].0).1.unwrap(), "no rule\n");
    assert_eq!(
        steps[2].1,
        step(StepKind::Read, "view_image", "a.png", Some(1000))
    );
    assert_eq!(
        followed.detail(steps[2].0).1.unwrap(),
        "[image/png, 3 bytes]"
    );
}

#[test]
fn a_codex_step_from_before_a_rewind_is_read_from_the_rollout_it_is_in() {
    // The first rollout ends in a call; the second goes on from there.
    let call = |id: &str, command: &str| {
        json!({ "timestamp": "2026-12-18T10:00:00Z", "type": "response_item", "payload": {
            "type": "function_call", "call_id": id, "name": "shell", "arguments": json!({ "command": ["bash", "-lc", command] }).to_string(),
        } })
        .to_string()
            + "\n"
    };
    let first =
        json!({ "type": "session_meta", "payload": { "id": "aaaa-1", "cwd": "/work/proj" } })
            .to_string()
            + "\n"
            + &call("c1", "make");
    let (followed, path) = Followed::lines(
        "codex",
        "codex-rewound",
        &(first.clone() + &call("c2", "gone")),
    );
    let second = json!({ "type": "session_meta", "payload": {
        "id": "aaaa-1", "cwd": "/work/proj", "history_base": { "thread_id": "aaaa-1", "end_byte_offset": first.len() },
    } })
    .to_string()
        + "\n"
        + &call("c3", "make test");
    fs::write(
        path.with_file_name("rollout-2026-12-11T11-01-37-aaaa-1_bbbb-2.jsonl"),
        second,
    )
    .unwrap();
    let steps = followed.steps();
    let given: Vec<String> = steps.iter().map(|step| followed.detail(step.0).0).collect();
    assert_eq!(given, ["make", "make test"]);
}

#[test]
fn omp_steps() {
    let (before, after) = halves("omp.jsonl", r#""name":"ask""#);
    let (followed, path) = Followed::lines("omp", "omp", &before);
    let steps = followed.steps();
    assert_eq!(
        steps[0].1,
        step(StepKind::Read, "Reading first line", "notes.txt:1", Some(7))
    );
    let ask = |took| {
        step(
            StepKind::Ask,
            "Asking about out.txt",
            "Create out.txt?",
            took,
        )
    };
    assert_eq!((&steps[1].1, steps[1].2), (&ask(None), false));
    assert_eq!(followed.detail(steps[1].0).1, None);

    append(&path, &after);
    let steps = followed.steps();
    assert_eq!(steps[1].1, ask(Some(12_563)));
    let write = step(StepKind::Edit, "Creating out.txt", "out.txt", Some(4));
    assert_eq!(steps[2].1, edit(write, 1, 0));
    assert_eq!(
        followed.detail(steps[0].0),
        (
            "notes.txt:1".into(),
            Some("[notes.txt#F105]\n1:alpha line one\n2:beta line two".into()),
            false
        )
    );
    assert_eq!(followed.detail(steps[2].0).0, NEW_FILE);
}

#[test]
fn pi_steps() {
    let (followed, _) = Followed::lines("pi", "pi", &until("pi.jsonl", "57dc515a"));
    let steps = followed.steps();
    let shown: Vec<_> = steps.iter().map(|(_, step, ..)| step.clone()).collect();
    assert_eq!(
        shown,
        [
            step(StepKind::Read, "read", "notes.txt", Some(4)),
            edit(step(StepKind::Edit, "edit", "notes.txt", Some(6)), 2, 1),
            edit(step(StepKind::Edit, "write", "new.txt", Some(4)), 2, 0),
            step(StepKind::Run, "bash", "echo out; exit 3", Some(14)),
            step(StepKind::Run, "bash", "echo mine", None),
            Step {
                target: None,
                ..step(StepKind::Compact, "compact", "", None)
            },
        ]
    );
    let failed: Vec<bool> = steps.iter().map(|step| step.3).collect();
    assert_eq!(failed, [false, false, false, true, false, false]);
    assert!(steps.iter().all(|step| step.2));
    let detail = |at: usize| followed.detail(steps[at].0);
    assert_eq!(
        detail(1),
        (
            "--- a/notes.txt\n+++ b/notes.txt\n@@ -1,2 +1,3 @@\n alpha line one\n-beta\n+gamma\n+delta".into(),
            Some("Successfully replaced 1 block(s) in notes.txt.".into()),
            false
        )
    );
    let said = |at: usize| detail(at).1.unwrap();
    assert_eq!(said(3), "out\n\n\nCommand exited with code 3");
    // A command of the user's own.
    assert_eq!(detail(4).0, "echo mine");
    assert_eq!(said(4).trim(), "mine");
    assert!(said(5).starts_with("Short title"));
}

#[test]
fn omp_edits_commands_and_summaries() {
    let entry = |id: &str, parent: &str, fields: Value| {
        let Value::Object(mut entry) = fields else {
            panic!("fields of an entry");
        };
        entry.insert("id".into(), id.into());
        entry.insert("parentId".into(), parent.into());
        entry.insert("timestamp".into(), "2026-12-18T10:00:00.000Z".into());
        Value::Object(entry).to_string() + "\n"
    };
    let call = |id: &str, name: &str, input: Value| {
        json!({ "type": "message", "message": { "role": "assistant", "content": [
            { "type": "toolCall", "id": id, "name": name, "arguments": input }
        ] } })
    };
    let result = |id: &str, text: &str, details: Value, failed: bool| {
        json!({ "type": "message", "message": { "role": "toolResult", "toolCallId": id, "isError": failed,
            "content": [{ "type": "text", "text": text }], "details": details } })
    };
    let input = "[src/a.rs#1A2B]\nPUT 3:\n+new";
    let text = [
        entry(
            "e1",
            "",
            call("t1", "edit", json!({ "input": input, "i": "Changing a" })),
        ),
        entry(
            "e2",
            "e1",
            result(
                "t1",
                "[src/a.rs#3C4D]",
                json!({ "path": "/work/proj/src/a.rs", "diff": " 2|a\n-3|old\n+3|new\n+4|more" }),
                false,
            ),
        ),
        entry(
            "e3",
            "e2",
            call("t2", "bash", json!({ "command": "make", "i": "Building" })),
        ),
        entry(
            "e4",
            "e3",
            result(
                "t2",
                "no rule",
                json!({ "wallTimeMs": 1234.5, "exitCode": 2 }),
                true,
            ),
        ),
        entry(
            "e5",
            "e4",
            json!({ "type": "compaction", "summary": "They built it." }),
        ),
    ]
    .concat();
    let (followed, path) = Followed::lines("omp", "omp-edit", &text);
    let steps = followed.steps();
    assert_eq!(
        steps[0].1,
        edit(
            step(StepKind::Edit, "Changing a", "src/a.rs", Some(0)),
            2,
            1
        )
    );
    assert_eq!(
        followed.detail(steps[0].0).0,
        "--- a/src/a.rs\n+++ b/src/a.rs\n@@ -2,2 +2,3 @@\n a\n-old\n+new\n+more"
    );
    assert_eq!(
        (&steps[1].1, steps[1].3),
        (&step(StepKind::Run, "Building", "make", Some(1234)), true)
    );
    assert_eq!(
        followed.detail(steps[1].0),
        ("make".into(), Some("no rule".into()), false)
    );
    assert_eq!(
        (steps[2].1.kind, &steps[2].1.target),
        (StepKind::Compact, &None)
    );
    assert_eq!(followed.detail(steps[2].0).1.unwrap(), "They built it.");

    // On another branch the same step has another number.
    append(
        &path,
        &entry(
            "e6",
            "e2",
            json!({ "type": "branch_summary", "summary": "It failed." }),
        ),
    );
    let after = followed.steps();
    assert_eq!(after.len(), 2);
    assert_eq!(after[0].0, steps[0].0);
    followed.gone(steps[1].0);
    assert_eq!(followed.detail(after[1].0).1.unwrap(), "It failed.");
}

#[test]
fn opencode_steps() {
    let followed = Followed::new("opencode", "opencode", "id", |_| "ses_1".into());
    let (db, fixture) = super::opencode::opencode_db(&followed.roots.opencode);
    let ours = |row: &Value| {
        let mut row = row.clone();
        row["session_id"] = "ses_1".into();
        row
    };
    for message in fixture["messages"].as_array().unwrap() {
        super::opencode::insert(&db, "message", &ours(message));
    }
    for part in fixture["parts"].as_array().unwrap() {
        super::opencode::insert(&db, "part", &ours(part));
    }
    let read = |path: &str, took| step(StepKind::Read, "read", path, Some(took));
    let steps = followed.steps();
    let shown: Vec<_> = steps.iter().map(|step| step.1.clone()).collect();
    let took = |n: usize| {
        let tools = fixture["parts"].as_array().unwrap().iter();
        let state = &tools
            .filter(|p| p["data"]["type"] == "tool")
            .nth(n)
            .unwrap()["data"]["state"];
        let time = |name: &str| state["time"][name].as_u64().unwrap();
        time("end") - time("start")
    };
    assert_eq!(
        shown,
        [
            read("notes.txt", took(0)),
            read("/work/outside.txt", took(1))
        ]
    );
    let (input, output, _) = followed.detail(steps[0].0);
    assert_eq!(input, "/work/proj/notes.txt");
    assert!(output.unwrap().contains("1: alpha line one"));

    let part = |id: &str, tool: &str, state: Value| {
        let row = json!({ "id": id, "message_id": fixture["messages"].as_array().unwrap().last().unwrap()["id"],
            "session_id": "ses_1", "time_created": 1_796_951_099_000i64, "time_updated": 1_796_951_099_000i64,
            "data": { "type": "tool", "tool": tool, "state": state } });
        super::opencode::insert(&db, "part", &row);
    };
    part(
        "prt_zz1",
        "edit",
        json!({
            "status": "completed", "output": "Edit applied successfully.",
            "input": { "filePath": "/work/proj/a.rs", "oldString": "one", "newString": "two" },
            "metadata": { "diff": "Index: /work/proj/a.rs\n====\n--- /work/proj/a.rs\n+++ /work/proj/a.rs\n@@ -7,1 +7,2 @@\n-one\n+two\n+three\n" },
            "time": { "start": 100, "end": 120 },
        }),
    );
    part(
        "prt_zz2",
        "bash",
        json!({
            "status": "completed", "output": "x".repeat(MAX_STEP_BYTES + 1), "input": { "command": "make" },
            "metadata": { "exit": 2 }, "time": { "start": 100, "end": 400 },
        }),
    );
    part(
        "prt_zz3",
        "read",
        json!({ "status": "error", "error": "File not found", "input": { "filePath": "/work/proj/b" }, "time": { "start": 1, "end": 2 } }),
    );
    part(
        "prt_zz4",
        "bash",
        json!({ "status": "running", "input": { "command": "sleep 9" }, "time": { "start": 1 } }),
    );
    let steps = followed.steps().split_off(2);
    assert_eq!(
        steps[0].1,
        edit(step(StepKind::Edit, "edit", "a.rs", Some(20)), 2, 1)
    );
    assert_eq!(
        followed.detail(steps[0].0).0,
        "--- a/a.rs\n+++ b/a.rs\n@@ -7,1 +7,2 @@\n-one\n+two\n+three"
    );
    assert_eq!(
        (&steps[1].1, steps[1].3),
        (&step(StepKind::Run, "bash", "make", Some(300)), true)
    );
    let (_, output, cut) = followed.detail(steps[1].0);
    assert_eq!((output.unwrap().len(), cut), (MAX_STEP_BYTES, true));
    assert!(steps[2].3);
    assert_eq!(followed.detail(steps[2].0).1.unwrap(), "File not found");
    assert_eq!((steps[3].1.took_ms, steps[3].2), (None, false));
    assert_eq!(followed.detail(steps[3].0), ("sleep 9".into(), None, false));
    db.execute("DELETE FROM part WHERE id = 'prt_zz4'", [])
        .unwrap();
    followed.gone(steps[3].0);
}

#[test]
fn grok_steps() {
    let followed = Followed::new("grok", "grok", "id", |_| "aaaa-1".into());
    let path = followed.roots.grok.join("aaaa-1/session.sqlite");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let fixture: Value = serde_json::from_str(&fixture("grok.json")).unwrap();
    let db: Connection =
        super::grok::grok_store(&path, &fixture, fixture["roots"]["end"].as_str().unwrap());
    let steps = followed.steps();
    let run = |command: &str, took| step(StepKind::Run, "Shell", command, took);
    let print = "printf 'done\\n' > out.txt";
    let shown: Vec<_> = steps.iter().map(|s| (s.1.clone(), s.3)).collect();
    assert_eq!(
        shown,
        [
            (step(StepKind::Read, "Read", "notes.txt", None), false),
            (run(print, None), true),
            // Without the 17 seconds the user took to allow it.
            (run(print, Some(88)), false),
            (run("cat missing.txt", Some(40)), true),
            (
                step(StepKind::Ask, "AskQuestion", "Create out2.txt?", None),
                false
            ),
        ]
    );
    let said = |step: usize| followed.detail(steps[step].0);
    assert_eq!(
        said(0),
        (
            "notes.txt".into(),
            Some("1→alpha line one\nbeta line two\n".into()),
            false
        )
    );
    assert!(said(1).1.unwrap().starts_with("Rejected: Ask mode"));
    assert_eq!(
        said(3),
        (
            "cat missing.txt".into(),
            Some("exit: 1\ncat: missing.txt: No such file or directory\n".into()),
            false
        )
    );
    db.execute("DELETE FROM cursorDiskKV", []).unwrap();
    followed.gone(steps[0].0);
}
