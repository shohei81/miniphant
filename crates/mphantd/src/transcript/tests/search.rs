use std::sync::atomic::AtomicBool;

use mphant_protocol::{Conversation, FoundConversation};
use rusqlite::params;
use serde_json::json;

use super::agy::{add, answer, field, prompt, recorded, store};
use super::grok::grok_store;
use super::past::{Harnesses, TEN, codex_threads, minute, omp_said, said, write};
use super::*;

static GO: AtomicBool = AtomicBool::new(false);

fn soon() -> Instant {
    Instant::now() + Duration::from_secs(60)
}

fn search(has: &Harnesses, query: &str) -> Vec<FoundConversation> {
    let (found, truncated) = has.past().search(query, 100, soon(), &GO).unwrap();
    assert!(!truncated, "{query}");
    found
}

fn ids(found: &[FoundConversation]) -> Vec<&str> {
    let ids = found.iter().map(|one| one.conversation.id.as_str());
    ids.collect()
}

// What the user says in a conversation of each harness, what a tool puts out
// then, and what the agent makes of it.
const ASKED: &str = "Why does the loom stop?";
const PUT_OUT: &str = "spindle 7 jammed";
const ANSWERED: &str = "The shuttle is stuck.";

fn claude_lines(at: u64) -> Vec<Value> {
    let agent = |part: Value| said("assistant", at, json!([part]));
    vec![
        said("user", at, ASKED),
        agent(json!({ "type": "thinking", "thinking": "Maybe the treadle?", "signature": "" })),
        agent(
            json!({ "type": "tool_use", "id": "t1", "name": "Bash", "input": { "command": "look" } }),
        ),
        said(
            "user",
            at,
            json!([{ "type": "tool_result", "tool_use_id": "t1", "content": PUT_OUT }]),
        ),
        agent(json!({ "type": "text", "text": ANSWERED })),
    ]
}

fn omp_lines(at: u64) -> Vec<Value> {
    let head = json!({ "type": "session", "version": 3, "timestamp": minute(0), "cwd": "/work" });
    let output = json!({
        "type": "message", "timestamp": minute(at),
        "message": {
            "role": "toolResult", "toolCallId": "t1",
            "content": [{ "type": "text", "text": PUT_OUT }],
        },
    });
    let entries = [
        omp_said("user", at, ASKED),
        output,
        omp_said("assistant", at, ANSWERED),
    ];
    let chained = entries.into_iter().enumerate().map(|(n, mut entry)| {
        entry["id"] = n.to_string().into();
        entry["parentId"] = match n {
            0 => Value::Null,
            n => (n - 1).to_string().into(),
        };
        entry
    });
    [head].into_iter().chain(chained).collect()
}

/// Codex's threads: one with its rollout, and one that is packed, of which
/// only Codex's own history is left.
fn codex(has: &Harnesses, (id, at): (&str, u64), (packed, packed_at): (&str, u64)) {
    codex_threads(
        has,
        &[
            (id, None, ASKED, "cli", at, false),
            (packed, None, ASKED, "cli", packed_at, false),
        ],
    );
    let line = |kind: &str, payload: Value| json!({ "timestamp": minute(at), "type": kind, "payload": payload });
    let item = |kind: &str, text: &str| {
        let content = [json!({ "type": "text", "text": text })];
        let item = json!({ "type": kind, "id": kind, "content": content });
        line(
            "event_msg",
            json!({ "type": "item_completed", "item": item }),
        )
    };
    write(
        &has.roots.codex.join(format!("rollout-{id}.jsonl")),
        [
            line("session_meta", json!({ "id": id })),
            item("UserMessage", ASKED),
            line(
                "response_item",
                json!({ "type": "function_call_output", "call_id": "t1", "output": PUT_OUT }),
            ),
            item("AgentMessage", ANSWERED),
        ],
    );

    let history = has.roots.codex.with_file_name("thread_history_1.sqlite");
    let history = Connection::open(history).unwrap();
    history
        .execute_batch(
            "PRAGMA journal_mode=WAL;
             CREATE TABLE thread_items (thread_id TEXT NOT NULL, turn_id TEXT NOT NULL,
               item_id TEXT NOT NULL, rollout_ordinal INTEGER NOT NULL,
               item_json TEXT NOT NULL, item_type TEXT NOT NULL DEFAULT '');",
        )
        .unwrap();
    let items = [
        json!({ "type": "userMessage", "id": "1", "content": [{ "type": "text", "text": ASKED }] }),
        json!({ "type": "commandExecution", "id": "2", "aggregatedOutput": PUT_OUT }),
        json!({ "type": "agentMessage", "id": "3", "text": ANSWERED }),
    ];
    for (at, item) in items.iter().enumerate() {
        history
            .execute(
                "INSERT INTO thread_items VALUES (?1, 'turn', ?2, ?2, ?3, ?4)",
                params![packed, at as i64, item.to_string(), item["type"].as_str()],
            )
            .unwrap();
    }
}

fn opencode(has: &Harnesses, id: &str, at: u64) {
    fs::create_dir_all(has.roots.opencode.parent().unwrap()).unwrap();
    let db = Connection::open(&has.roots.opencode).unwrap();
    db.execute_batch(
        "PRAGMA journal_mode=WAL;
         CREATE TABLE session (id TEXT PRIMARY KEY, parent_id TEXT, directory TEXT NOT NULL,
           title TEXT NOT NULL, permission TEXT, time_archived INTEGER);
         CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT NOT NULL,
           time_created INTEGER NOT NULL, data TEXT NOT NULL);
         CREATE TABLE part (id TEXT PRIMARY KEY, message_id TEXT NOT NULL, data TEXT NOT NULL);",
    )
    .unwrap();
    let session = "INSERT INTO session VALUES (?1, NULL, '/work', 'The loom', NULL, NULL)";
    db.execute(session, [id]).unwrap();
    let text = |text: &str| json!({ "type": "text", "text": text });
    let mut own = text("From opencode: the loom, the shuttle, the treadle.");
    own["synthetic"] = true.into();
    let ran = json!({ "status": "completed", "input": {}, "output": PUT_OUT });
    let ran = json!({ "type": "tool", "tool": "bash", "state": ran });
    for (message, role, parts) in [
        ("m1", "user", [own, text(ASKED)]),
        ("m2", "assistant", [ran, text(ANSWERED)]),
    ] {
        let at = (TEN + at * 60) as i64 * 1000;
        let data = json!({ "role": role }).to_string();
        db.execute(
            "INSERT INTO message VALUES (?1, ?2, ?3, ?4)",
            params![message, id, at, data],
        )
        .unwrap();
        for (n, part) in parts.iter().enumerate() {
            db.execute(
                "INSERT INTO part VALUES (?1 || ?2, ?1, ?3)",
                params![message, n as i64, part.to_string()],
            )
            .unwrap();
        }
    }
}

fn grok(has: &Harnesses, id: &str, at: u64) {
    has.grok(
        id,
        json!({
            "title": "The loom", "updatedAtMs": (TEN + at * 60) * 1000,
            "workspacePaths": ["/work/grok"],
        }),
    );
    let part = |kind: &str, text: &str| json!([{ "type": kind, "text": text }]);
    let message = |role: &str, content: Value| json!({ "role": role, "content": content });
    let asked = format!("<user_query>\n{ASKED}\n</user_query>");
    let reminded = "<system_reminder>Mind the treadle.</system_reminder>";
    let result = json!([{ "type": "tool-result", "toolCallId": "t1", "result": PUT_OUT }]);
    let messages = [
        message("user", part("text", reminded)),
        message("user", part("text", &asked)),
        message("tool", result),
        message("assistant", part("text", ANSWERED)),
        // It is in the store, but a rewind took it out.
        message("assistant", part("text", "Mind the treadle.")),
    ];
    let hash = |n: usize| format!("{:064x}", n + 1);
    let listed = (0..4).flat_map(|n| {
        let mut hash = [0; 32];
        hash[31] = n + 1;
        field(1, &hash)
    });
    let listed: Vec<u8> = listed.collect();
    let blobs = messages.iter().enumerate();
    let blobs = blobs.map(|(n, message)| (hash(n), message.to_string().into()));
    let root = hash(99);
    let fixture = json!({
        "messages": blobs.collect::<serde_json::Map<_, _>>(),
        "protos": { &root: mphant_protocol::hex::encode(&listed) },
    });
    let path = has.roots.grok.join(id).join("session.sqlite");
    grok_store(&path, &fixture, &root);
}

fn antigravity(has: &Harnesses, id: &str, at: u64) {
    fs::create_dir_all(&has.roots.agy).unwrap();
    let list = Connection::open(has.roots.agy.join("conversation_summaries.db")).unwrap();
    list.execute_batch(
        "CREATE TABLE conversation_summaries (conversation_id text, title text, preview text,
           step_count integer, last_modified_time datetime, workspace_uris text,
           parent_conversation_id text, raw_summary blob, non_top_level numeric);",
    )
    .unwrap();
    list.execute(
        "INSERT INTO conversation_summaries VALUES
         (?1, 'The loom', '', 3, ?2, '[\"file:///work/agy\"]', '', NULL, false)",
        params![id, minute(at)],
    )
    .unwrap();
    let path = has.roots.agy.join(format!("conversations/{id}.db"));
    let db = store(&path, &recorded());
    add(&db, 0, 14, 3, &prompt(1, "t", ASKED));
    add(&db, 1, 132, 3, &field(140, &field(2, PUT_OUT.as_bytes())));
    add(&db, 2, 15, 3, &answer(2, "t", ANSWERED));
}

#[test]
fn what_the_user_or_the_agent_said_is_found_with_every_harness() {
    let has = Harnesses::new("search-all");
    has.claude("claude", "/work/web", &claude_lines(8));
    has.omp("omp", &omp_lines(7));
    write(&has.roots.pi.join("--work--/2026_pi.jsonl"), omp_lines(6));
    codex(&has, ("codex", 5), ("packed", 4));
    opencode(&has, "opencode", 3);
    grok(&has, "grok", 2);
    antigravity(&has, "agy", 1);
    // Not on the list: a subagent's, and one without a user.
    write(
        &has.roots.omp.join("--work--/2026_omp/2026_sub.jsonl"),
        omp_lines(9),
    );
    let mut alone = claude_lines(9);
    for line in &mut alone {
        line["entrypoint"] = "sdk-cli".into();
    }
    has.claude("alone", "/work", &alone);

    let listed = has.past().list(100);
    let order = [
        "claude", "omp", "pi", "codex", "packed", "opencode", "grok", "agy",
    ];
    let named: Vec<_> = listed.iter().map(|one| one.id.as_str()).collect();
    assert_eq!(named, order);
    for (query, role, text) in [
        ("the loom", Role::User, ASKED),
        ("Shuttle is", Role::Agent, ""),
        ("shuttle is", Role::Agent, ANSWERED),
        ("spindle", Role::Agent, ""),
        ("treadle", Role::Agent, ""),
    ] {
        let found = search(&has, query);
        let expected = listed.iter().filter(|_| !text.is_empty());
        let expected = expected.map(|one: &Conversation| FoundConversation {
            conversation: one.clone(),
            text: text.to_owned(),
            role,
            messages: 1,
        });
        assert_eq!(found, expected.collect::<Vec<_>>(), "{query}");
    }
    // Harnesses' databases are left as they were.
    assert!(!has.roots.opencode.with_extension("db-wal").exists());
}

#[test]
fn words_are_found_however_a_transcript_writes_them() {
    let has = Harnesses::new("search-words");
    let text = "say \"hi\" to C:\\temp\\new\nand Über 東京タワー 🚀 a/b";
    has.claude("plain", "/work", &[said("user", 2, text)]);
    // As Python writes JSON.
    let path = has.claude("escaped", "/work", &[said("user", 1, text)]);
    let line = fs::read_to_string(&path).unwrap();
    let ascii = line.chars().map(|c| match c {
        '/' => "\\/".to_owned(),
        '\0'..='\x7f' => c.to_string(),
        c => {
            let units = c.encode_utf16(&mut [0; 2]).to_vec();
            units.iter().map(|unit| format!("\\u{unit:04X}")).collect()
        }
    });
    fs::write(&path, ascii.collect::<String>()).unwrap();

    let first = "say \"hi\" to C:\\temp\\new";
    let second = "and Über 東京タワー 🚀 a/b";
    for (query, shown) in [
        ("say \"hi\"", first),
        ("c:\\temp\\new", first),
        ("C:\\t", first),
        ("new\nand", first),
        ("über", second),
        ("Über", second),
        ("京タ", second),
        ("🚀 a/b", second),
    ] {
        let found = search(&has, query);
        assert_eq!(ids(&found), ["plain", "escaped"], "{query}");
        assert!(found.iter().all(|one| one.text == shown), "{query}");
    }
    for query in ["Say", "ÜBER", "hi to", "new and", "\\u", "u6771", "", "."] {
        assert_eq!(ids(&search(&has, query)), [""; 0], "{query}");
    }
}

#[test]
fn what_is_not_in_the_conversation_any_more_is_not_found() {
    let has = Harnesses::new("search-gone");
    let entry = |id: &str, parent: Option<&str>, role: &str, text: &str| {
        let mut entry = said(role, 1, json!([{ "type": "text", "text": text }]));
        entry["uuid"] = id.into();
        entry["parentUuid"] = parent.into();
        entry
    };
    let mut summary = entry("s", Some("a3"), "user", "They spoke of a heron.");
    summary["isCompactSummary"] = true.into();
    has.claude(
        "rewound",
        "/work",
        &[
            entry("u1", None, "user", "Look at the pond."),
            entry("a1", Some("u1"), "assistant", "The pond is calm."),
            entry("u2", Some("a1"), "user", "Is there a heron?"),
            entry("a2", Some("u2"), "assistant", "A heron, yes."),
            entry("u3", Some("a1"), "user", "And the pond's depth?"),
            entry("a3", Some("u3"), "assistant", "Two metres."),
            summary,
        ],
    );
    assert_eq!(ids(&search(&has, "heron")), [""; 0]);
    // The last of several is shown.
    let found = search(&has, "pond");
    assert_eq!(ids(&found), ["rewound"]);
    assert_eq!(
        (found[0].text.as_str(), found[0].role, found[0].messages),
        ("And the pond's depth?", Role::User, 3)
    );
}

#[test]
fn as_many_messages_are_found_as_the_conversation_shows() {
    for (name, format) in [
        ("claude.jsonl", Format::Claude),
        ("claude-rewind.jsonl", Format::Claude),
        ("claude-rewind-tools.jsonl", Format::Claude),
        ("omp.jsonl", Format::Omp),
        ("omp-tree.jsonl", Format::Omp),
        ("omp-clear.jsonl", Format::Omp),
    ] {
        let has = Harnesses::new("search-shown");
        // The folder it is in was left out when some of them were recorded.
        let folder = json!({ "type": "mode", "cwd": "/work" });
        let text = format!("{folder}\n{}", fixture(name));
        let path = match format {
            Format::Claude => has.claude("one", "/work", &[]),
            _ => has.omp("one", &[]),
        };
        fs::write(&path, &text).unwrap();
        let mut transcript = Transcript::whole(None);
        let mut follow = Follow::new(Source::File(format, path));
        follow.read(&mut transcript).unwrap();
        let shown: Vec<&ChatMessage> = transcript
            .all()
            .filter(|message| matches!(message.role, Role::User | Role::Agent))
            .collect();

        // Words of all of it, also of tools and of what was taken out.
        let words = text.split(|c: char| !c.is_ascii_alphabetic());
        let mut words: Vec<_> = words.filter(|word| word.len() > 4).collect();
        words.sort_unstable();
        words.dedup();
        let past = has.past();
        for word in words.iter().step_by(5) {
            let word = word.to_lowercase();
            let has_it = |message: &&&ChatMessage| message.text.to_lowercase().contains(&word);
            let expected = shown.iter().filter(has_it).count();
            let (found, _) = past.search(&word, 1, soon(), &GO).unwrap();
            let messages = found.first().map_or(0, |one| one.messages as usize);
            assert_eq!(messages, expected, "{word} in {name}");
        }
        assert_eq!(past.list(1).len(), 1, "{name}");
    }
}

#[test]
fn the_ones_used_last_are_found_first_until_there_is_enough_or_no_time() {
    let has = Harnesses::new("search-limit");
    for at in 1..=5 {
        has.claude(&format!("c-{at}"), "/work", &[said("user", at, "a needle")]);
    }
    let past = has.past();
    let some = |limit| {
        let (found, truncated) = past.search("needle", limit, soon(), &GO).unwrap();
        let ids = found.into_iter().map(|one| one.conversation.id);
        (ids.collect::<Vec<_>>().join(" "), truncated)
    };
    assert_eq!(some(2), ("c-5 c-4".to_owned(), true));
    assert_eq!(some(5), ("c-5 c-4 c-3 c-2 c-1".to_owned(), false));

    let late = past.search("needle", 5, Instant::now(), &GO).unwrap();
    assert_eq!(late, (Vec::new(), true));
    let given_up = AtomicBool::new(true);
    assert!(past.search("needle", 5, soon(), &given_up).is_err());
}

#[test]
fn long_lines_and_broken_files_do_not_end_a_search() {
    let has = Harnesses::new("search-long");
    let agent = |at, text: String| {
        let mut entry = said("assistant", at, json!([{ "type": "text", "text": text }]));
        entry["uuid"] = "a".into();
        entry["parentUuid"] = format!("u{at}").into();
        entry
    };
    // Longer than what is read at once.
    let long = "é ".repeat(1 << 20);
    let long = agent(3, format!("{long}needle {long}"));
    has.claude("long", "/work", &[said("user", 3, "hello"), long]);
    // Longer than any that is shown.
    let longest = agent(2, format!("needle {}", "x".repeat(MAX_LINE * 2)));
    let hello = said("user", 2, "hello");
    has.claude("longest", "/work", &[hello.clone(), longest.clone()]);
    let mut after = said("user", 2, "another needle");
    after["parentUuid"] = "u2".into();
    after["uuid"] = "b".into();
    has.claude("after", "/work", &[hello, longest, after]);
    // Still being written.
    let half = has.claude("half", "/work", &[said("user", 1, "hello")]);
    let begun = said("user", 1, "needle").to_string();
    fs::write(&half, fs::read_to_string(&half).unwrap() + &begun).unwrap();
    // No databases.
    codex_threads(&has, &[("packed", None, "needle", "cli", 4, false)]);
    fs::write(
        has.roots.codex.with_file_name("thread_history_1.sqlite"),
        "none",
    )
    .unwrap();
    has.grok(
        "broken",
        json!({ "title": "needle", "workspacePaths": ["/work"] }),
    );

    let found = search(&has, "needle");
    assert_eq!(ids(&found), ["long", "after"]);
    assert!(found[0].text.contains("é needle é") && found[0].text.chars().count() <= 402);
    assert_eq!(
        (found[1].text.as_str(), found[1].messages),
        ("another needle", 1)
    );
}
