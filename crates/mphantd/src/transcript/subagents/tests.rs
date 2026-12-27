use std::fs::{self, File};
use std::io::Write as _;
use std::path::PathBuf;

use mphant_protocol::StepKind;
use mphant_protocol::hex;
use rusqlite::{Connection, params};
use serde_json::{Value, json};

use super::super::find::reference;
use super::super::tests::{agy, scratch};
use super::*;

/// Their conversations begin with this second.
const TEN: u64 = 1_797_760_800;

fn at(second: u64) -> String {
    format!("2026-12-20T10:00:{second:02}.000Z")
}

/// Where the harnesses keep theirs, in a home of the test's own.
struct Home {
    dir: PathBuf,
    roots: Roots,
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

impl Home {
    fn new(name: &str) -> Self {
        let dir = scratch(&format!("subagents-{name}"));
        let roots = Roots {
            claude: dir.join("claude/projects"),
            codex: dir.join("codex/sessions"),
            omp: dir.join("omp"),
            opencode: dir.join("opencode.db"),
            grok: dir.join("grok/sessions"),
            agy: dir.join("agy"),
            ..Roots::of(&dir)
        };
        Self { dir, roots }
    }

    /// Those of `agent`'s conversation `value`, whose process started a minute
    /// ago.
    fn of(&self, agent: &str, value: &str) -> Subagents {
        self.since(agent, value, SystemTime::now() - Duration::from_secs(60))
    }

    fn since(&self, agent: &str, value: &str, since: SystemTime) -> Subagents {
        let kind = if agent == "omp" { "path" } else { "id" };
        let reference = Reference {
            session: Some(reference(agent, kind, value)),
            cwd: Some("/work/proj".to_owned()),
        };
        Subagents::of(reference, since).unwrap()
    }
}

fn append(path: &Path, lines: &[Value]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut file = File::options()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    for line in lines {
        writeln!(file, "{line}").unwrap();
    }
}

/// What the hub finds of them now, the latest first: the id, who started it,
/// what it is to do, its kind, and how it goes.
type Row<'a> = (
    &'a str,
    Option<&'a str>,
    &'a str,
    Option<&'a str>,
    SubagentStatus,
);

fn rows<'a>(list: &'a [Subagent]) -> Vec<Row<'a>> {
    let row = |one: &'a Subagent| {
        let Subagent {
            id,
            title,
            role,
            parent,
            status,
            ..
        } = one;
        (
            id.as_str(),
            parent.as_deref(),
            title.as_str(),
            role.as_deref(),
            *status,
        )
    };
    list.iter().map(row).collect()
}

fn read(subagents: &mut Subagents, home: &Home) -> (u32, Vec<Subagent>) {
    subagents.read(&home.roots, false);
    let working = subagents.working();
    subagents.read(&home.roots, true);
    assert_eq!(subagents.working(), working, "what is old changes nothing");
    (working, subagents.list())
}

fn does(one: &Subagent) -> (StepKind, Option<&str>) {
    let step = one.step.as_ref().unwrap();
    (step.kind, step.target.as_deref())
}

use SubagentStatus::{Done, Failed, Unknown, Working};

// ── Claude Code ────────────────────────────────────────────────────────

fn claude(kind: &str, second: u64, message: Value) -> Value {
    json!({
        "type": kind, "uuid": format!("u{second}"), "parentUuid": null, "isSidechain": true,
        "timestamp": at(second), "message": message,
    })
}

fn claude_said(second: u64, text: &str) -> Value {
    let said = json!([{ "type": "text", "text": text }]);
    claude(
        "assistant",
        second,
        json!({ "role": "assistant", "content": said, "stop_reason": "end_turn" }),
    )
}

fn claude_runs(second: u64, call: &str, command: &str) -> Value {
    let input = json!({ "command": command });
    let part = json!([{ "type": "tool_use", "id": call, "name": "Bash", "input": input }]);
    claude(
        "assistant",
        second,
        json!({ "role": "assistant", "content": part, "stop_reason": "tool_use" }),
    )
}

fn claude_ran(second: u64, call: &str) -> Value {
    let part = json!([{ "type": "tool_result", "tool_use_id": call, "content": "ok" }]);
    claude("user", second, json!({ "role": "user", "content": part }))
}

fn claude_told(second: u64, text: &str) -> Value {
    claude("user", second, json!({ "role": "user", "content": text }))
}

/// The folder of the subagents of Claude Code's conversation `id`.
fn claude_dir(home: &Home, id: &str) -> PathBuf {
    let folder = home.roots.claude.join("-work-proj");
    append(&folder.join(format!("{id}.jsonl")), &[json!({})]);
    let dir = folder.join(id).join("subagents");
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn note(dir: &Path, id: &str, note: Value) {
    let path = dir.join(format!("agent-{id}.meta.json"));
    // Its time tells that it is another one.
    let before = fs::metadata(&path).ok();
    fs::write(&path, note.to_string()).unwrap();
    if let Some(before) = before {
        let later = before.modified().unwrap() + Duration::from_millis(5);
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(later)
            .unwrap();
    }
}

#[test]
fn claude_code_notes_what_each_is_for_and_when_it_ends() {
    let home = Home::new("claude");
    let dir = claude_dir(&home, "main");
    let mut found = home.of("claude", "main");
    assert_eq!(read(&mut found, &home), (0, Vec::new()));

    let look = json!({ "agentType": "Explore", "description": "Look at the parser" });
    note(&dir, "a1", look.clone());
    let a1 = dir.join("agent-a1.jsonl");
    append(
        &a1,
        &[
            claude_told(1, "Read it all"),
            claude_runs(2, "t1", "sleep 60"),
        ],
    );
    let (working, list) = read(&mut found, &home);
    assert_eq!(working, 1);
    let first = ("a1", None, "Look at the parser", Some("Explore"));
    let row = |status| (first.0, first.1, first.2, first.3, status);
    assert_eq!(rows(&list), [row(Working)]);
    assert_eq!(does(&list[0]), (StepKind::Run, Some("sleep 60")));
    assert_eq!(
        (list[0].started_at, list[0].ended_at),
        (Some(TEN + 1), None)
    );
    assert!(list[0].chat);

    // It starts one itself, which fails.
    let counts =
        json!({ "agentType": "general-purpose", "description": "Count", "parentAgentId": "a1" });
    note(&dir, "b2", counts);
    let mut failed = claude_said(4, "API Error");
    failed["isApiErrorMessage"] = json!(true);
    append(
        &dir.join("agent-b2.jsonl"),
        &[claude_told(3, "Count them"), failed],
    );
    let (working, list) = read(&mut found, &home);
    assert_eq!(working, 1);
    let second = ("b2", Some("a1"), "Count", Some("general-purpose"), Failed);
    assert_eq!(rows(&list), [second, row(Working)]);
    assert_eq!(list[0].ended_at, Some(TEN + 4));

    append(&a1, &[claude_ran(5, "t1"), claude_said(6, "It is fine.")]);
    let mut over = look.clone();
    over["finished"] = json!(true);
    note(&dir, "a1", over);
    let (working, list) = read(&mut found, &home);
    assert_eq!((working, &rows(&list)[1]), (0, &row(Done)));
    assert_eq!(list[1].ended_at, Some(TEN + 6));
    assert_eq!(does(&list[1]), (StepKind::Run, Some("sleep 60")));

    // The agent has it go on, and the user stops it.
    note(&dir, "a1", look.clone());
    append(
        &a1,
        &[claude_told(7, "Once more"), claude_runs(8, "t2", "ls")],
    );
    assert_eq!(read(&mut found, &home).0, 1);
    let mut stopped = look;
    stopped["stoppedByUser"] = json!(true);
    note(&dir, "a1", stopped);
    append(
        &a1,
        &[claude_told(9, "[Request interrupted by user for tool use]")],
    );
    let (working, list) = read(&mut found, &home);
    assert_eq!((working, &rows(&list)[1]), (0, &row(Done)));
    assert_eq!(list[1].ended_at, Some(TEN + 9));
}

#[test]
fn claude_code_takes_those_at_work_along_into_a_new_conversation() {
    let home = Home::new("clear");
    let dir = claude_dir(&home, "new");
    note(
        &dir,
        "a1",
        json!({ "agentType": "Explore", "description": "Look" }),
    );
    let mut found = home.of("claude", "new");
    let (working, list) = read(&mut found, &home);
    assert_eq!(
        (working, rows(&list)),
        (1, vec![("a1", None, "Look", Some("Explore"), Working)])
    );
    // Nothing is written there yet.
    assert!(!list[0].chat && found.conversations().is_empty());

    append(
        &dir.join("agent-a1.jsonl"),
        &[claude_told(1, "Look"), claude_said(2, "Done.")],
    );
    let (working, list) = read(&mut found, &home);
    assert_eq!((working, list[0].status, list[0].chat), (0, Done, true));
}

#[test]
fn one_that_nothing_was_heard_of_since_its_agent_started_is_not_at_work() {
    let home = Home::new("killed");
    let dir = claude_dir(&home, "main");
    note(
        &dir,
        "a1",
        json!({ "agentType": "Explore", "description": "Look" }),
    );
    let path = dir.join("agent-a1.jsonl");
    append(
        &path,
        &[claude_told(1, "Look"), claude_runs(2, "t1", "sleep 60")],
    );
    // The machine went down, and the user goes on with the conversation.
    let later = SystemTime::now() + Duration::from_secs(60);
    let mut found = home.since("claude", "main", later);
    let (working, list) = read(&mut found, &home);
    assert_eq!(
        (working, list[0].status, list[0].ended_at),
        (0, Unknown, None)
    );
    assert_eq!(does(&list[0]), (StepKind::Run, Some("sleep 60")));

    // A command may say nothing for long, and a model think, but not forever.
    let mut found = home.of("claude", "main");
    let silent = |found: &mut Subagents, minutes: u64| {
        let one = found.all.get_mut("a1").unwrap();
        one.seen = Instant::now().checked_sub(Duration::from_secs(minutes * 60));
        found.working()
    };
    assert_eq!(read(&mut found, &home).0, 1);
    assert_eq!((silent(&mut found, 40), silent(&mut found, 121)), (1, 0));
    append(&path, &[claude_ran(3, "t1")]);
    assert_eq!(read(&mut found, &home).0, 1);
    assert_eq!((silent(&mut found, 20), silent(&mut found, 31)), (1, 0));

    // One that waits for another has nothing to say.
    let waits = json!({ "agentType": "Explore", "description": "Wait", "parentAgentId": "a1" });
    note(&dir, "b2", waits);
    append(&dir.join("agent-b2.jsonl"), &[claude_runs(4, "t2", "ls")]);
    read(&mut found, &home);
    assert_eq!(silent(&mut found, 500), 2);
}

// ── omp ────────────────────────────────────────────────────────────────

fn omp(id: &str, second: u64, message: Value) -> Value {
    json!({ "type": "message", "id": id, "timestamp": at(second), "message": message })
}

fn omp_begins(path: &Path, second: u64) {
    append(
        path,
        &[
            json!({ "type": "title", "v": 1, "title": "" }),
            json!({ "type": "session", "version": 3, "id": "x", "timestamp": at(second) }),
            json!({ "type": "session_init", "id": "i", "timestamp": at(second), "agent": "task" }),
            omp(
                "u",
                second,
                json!({ "role": "user", "content": [{ "type": "text", "text": "Do it" }] }),
            ),
        ],
    );
}

fn omp_runs(second: u64, call: &str, command: &str) -> Value {
    let call = json!([{ "type": "toolCall", "id": call, "name": "bash", "arguments": { "command": command } }]);
    omp(
        &format!("a{second}"),
        second,
        json!({ "role": "assistant", "content": call, "stopReason": "toolUse" }),
    )
}

fn omp_ends(second: u64, why: &str) -> Value {
    omp(
        &format!("a{second}"),
        second,
        json!({ "role": "assistant", "content": [], "stopReason": why }),
    )
}

#[test]
fn omp_has_a_file_for_each_named_by_who_started_it() {
    let home = Home::new("omp");
    let main = home.roots.omp.join("-work/2026_main.jsonl");
    append(&main, &[json!({ "type": "session" })]);
    let dir = main.with_extension("");
    let mut found = home.of("omp", main.to_str().unwrap());
    assert_eq!(read(&mut found, &home), (0, Vec::new()));

    // Its own list of changes is no subagent.
    append(&dir.join("changes.jsonl"), &[json!({ "type": "change" })]);
    let reads = dir.join("ReadParser.jsonl");
    omp_begins(&reads, 1);
    append(&reads, &[omp_runs(2, "c1", "make")]);
    let inner = dir.join("ReadParser/ReadParser.Count.jsonl");
    omp_begins(&inner, 3);
    append(&inner, &[omp_runs(4, "c1", "wc")]);
    let (working, list) = read(&mut found, &home);
    assert_eq!(working, 2);
    let count = |status| {
        (
            "ReadParser.Count",
            Some("ReadParser"),
            "Count",
            Some("task"),
            status,
        )
    };
    let parser = |status| ("ReadParser", None, "ReadParser", Some("task"), status);
    assert_eq!(rows(&list), [count(Working), parser(Working)]);
    assert_eq!(does(&list[0]), (StepKind::Run, Some("wc")));

    // An error is tried again after a while, and ends it when it is not.
    append(&inner, &[omp_ends(5, "error")]);
    assert_eq!(read(&mut found, &home).0, 2);
    fs::write(inner.with_extension("md"), "It failed.").unwrap();
    append(&reads, &[omp_ends(6, "aborted")]);
    let (working, list) = read(&mut found, &home);
    assert_eq!(
        (working, rows(&list)),
        (0, vec![count(Failed), parser(Done)])
    );
    assert_eq!(
        (list[0].ended_at, list[1].ended_at),
        (Some(TEN + 5), Some(TEN + 6))
    );

    // One that is spoken to goes on.
    let heard = json!({ "type": "custom_message", "id": "h", "customType": "irc:incoming", "timestamp": at(7) });
    append(&reads, &[heard]);
    assert_eq!(read(&mut found, &home).0, 1);
    append(
        &reads,
        &[
            omp_ends(8, "stop"),
            json!({ "type": "custom", "id": "e", "customType": "session_exit", "timestamp": at(9) }),
        ],
    );
    let (working, list) = read(&mut found, &home);
    assert_eq!((working, list[1].ended_at), (0, Some(TEN + 8)));
}

#[test]
fn of_a_long_transcript_the_end_tells_and_then_what_is_added() {
    let home = Home::new("long");
    let main = home.roots.omp.join("-work/2026_main.jsonl");
    append(&main, &[json!({ "type": "session" })]);
    let path = main.with_extension("").join("Long.jsonl");
    omp_begins(&path, 1);
    append(&path, &[omp_runs(2, "c1", "make")]);
    // More than is read at first, and nothing of a step in it.
    let words = "x".repeat(100 << 10);
    append(
        &path,
        &[json!({ "type": "custom", "id": "w", "customType": "note", "words": words })],
    );
    let mut found = home.of("omp", main.to_str().unwrap());
    let (working, list) = read(&mut found, &home);
    assert_eq!((working, list[0].role.as_deref()), (1, Some("task")));
    assert_eq!(does(&list[0]), (StepKind::Run, Some("make")));

    // A line that is half written waits for its end.
    let end = omp_ends(3, "stop").to_string();
    let mut file = File::options().append(true).open(&path).unwrap();
    write!(file, "{}", &end[..20]).unwrap();
    assert_eq!(read(&mut found, &home).0, 1);
    writeln!(file, "{}", &end[20..]).unwrap();
    assert_eq!(read(&mut found, &home).0, 0);
}

// ── Codex ──────────────────────────────────────────────────────────────

fn codex(second: u64, kind: &str, payload: Value) -> Value {
    json!({ "timestamp": at(second), "type": kind, "payload": payload })
}

fn codex_event(second: u64, kind: &str) -> Value {
    codex(second, "event_msg", json!({ "type": kind }))
}

fn codex_runs(second: u64, call: &str, command: &str) -> Value {
    let given = json!({ "cmd": command }).to_string();
    let call = json!({ "type": "function_call", "name": "exec_command", "arguments": given, "call_id": call });
    codex(second, "response_item", call)
}

#[test]
fn codex_ties_its_threads_together_in_its_list() {
    let home = Home::new("codex");
    let day = home.roots.codex.join("2026/12/20");
    fs::create_dir_all(&day).unwrap();
    let day = day.canonicalize().unwrap();
    let mut found = home.of("codex", "main");
    assert_eq!(read(&mut found, &home), (0, Vec::new()));

    let db = Connection::open(home.dir.join("codex/state_5.sqlite")).unwrap();
    db.execute_batch(
        "PRAGMA journal_mode=WAL;
         CREATE TABLE threads (id TEXT PRIMARY KEY, rollout_path TEXT NOT NULL,
           created_at INTEGER NOT NULL, agent_path TEXT, agent_role TEXT,
           preview TEXT NOT NULL DEFAULT '');
         CREATE TABLE thread_spawn_edges (parent_thread_id TEXT NOT NULL,
           child_thread_id TEXT NOT NULL PRIMARY KEY, status TEXT NOT NULL);",
    )
    .unwrap();
    let thread = |id: &str,
                  parent: &str,
                  second: u64,
                  path: Option<&str>,
                  role: Option<&str>,
                  begins: &str| {
        let rollout = day.join(format!("rollout-2026-12-20T10-00-00-{id}.jsonl"));
        let row = params![
            id,
            rollout.to_str(),
            (TEN + second) as i64,
            path,
            role,
            begins
        ];
        db.execute("INSERT INTO threads VALUES (?1, ?2, ?3, ?4, ?5, ?6)", row)
            .unwrap();
        db.execute(
            "INSERT INTO thread_spawn_edges VALUES (?1, ?2, 'open')",
            [parent, id],
        )
        .unwrap();
        append(
            &rollout,
            &[
                codex(second, "session_meta", json!({ "id": id })),
                codex_event(second, "task_started"),
            ],
        );
        rollout
    };
    let tests = thread("t-1", "main", 1, Some("/root/fix_the_tests"), None, "");
    // What it was given of the conversation it comes from is no work of its own.
    let mut inherited = codex_runs(1, "c0", "rm -rf /");
    inherited["metadata"] = json!({ "inherited_user_message": true });
    append(&tests, &[inherited, codex_runs(2, "c1", "make test")]);
    let older = thread(
        "t-2",
        "t-1",
        3,
        None,
        Some("explorer"),
        "\nLook at one\nof them",
    );
    thread("t-9", "other", 4, Some("/root/not_ours"), None, "");
    append(&older, &[codex_runs(4, "c1", "ls")]);
    let (working, list) = read(&mut found, &home);
    assert_eq!(working, 2);
    let one = |status| ("t-2", Some("t-1"), "Look at one", Some("explorer"), status);
    let two = |status| ("t-1", None, "fix the tests", None, status);
    assert_eq!(rows(&list), [one(Working), two(Working)]);
    assert_eq!(does(&list[1]), (StepKind::Run, Some("make test")));
    assert_eq!(list[1].started_at, Some(TEN + 1));

    let failed = json!({ "type": "task_complete", "error": { "message": "No such thing." } });
    append(&older, &[codex(5, "event_msg", failed)]);
    // A command it left behind ends after it.
    let late =
        json!({ "type": "item_completed", "item": { "type": "CommandExecution", "id": "c1" } });
    append(
        &tests,
        &[codex_event(6, "task_complete"), codex(7, "event_msg", late)],
    );
    let (working, list) = read(&mut found, &home);
    assert_eq!((working, rows(&list)), (0, vec![one(Failed), two(Done)]));
    assert_eq!(list[1].ended_at, Some(TEN + 6));

    append(&tests, &[codex_event(8, "task_started")]);
    assert_eq!(read(&mut found, &home).0, 1);
    append(&tests, &[codex_event(9, "turn_aborted")]);
    let (working, list) = read(&mut found, &home);
    assert_eq!((working, list[1].status), (0, Done));
}

// ── opencode ───────────────────────────────────────────────────────────

#[test]
fn opencode_has_sessions_with_a_parent() {
    let home = Home::new("opencode");
    let mut found = home.of("opencode", "ses_main");
    assert_eq!(read(&mut found, &home), (0, Vec::new()));
    let db = Connection::open(&home.roots.opencode).unwrap();
    db.execute_batch(
        "PRAGMA journal_mode=WAL;
         CREATE TABLE session (id TEXT PRIMARY KEY, parent_id TEXT, title TEXT NOT NULL,
           time_created INTEGER NOT NULL);
         CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT NOT NULL,
           time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL, data TEXT NOT NULL);
         CREATE TABLE part (id TEXT PRIMARY KEY, message_id TEXT NOT NULL, session_id TEXT NOT NULL,
           time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL, data TEXT NOT NULL);",
    )
    .unwrap();
    // The times of what goes on are those of now.
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let session = |id: &str, parent: Option<&str>, title: &str, at: i64| {
        db.execute(
            "INSERT INTO session VALUES (?1, ?2, ?3, ?4)",
            params![id, parent, title, now + at],
        )
        .unwrap();
    };
    let message = |id: &str, session: &str, at: i64, data: Value| {
        db.execute(
            "INSERT OR REPLACE INTO message VALUES (?1, ?2, ?3, ?3, ?4)",
            params![id, session, now + at, data.to_string()],
        )
        .unwrap();
    };
    session("ses_main", None, "Main", 0);
    session(
        "ses_a",
        Some("ses_main"),
        "Look at the parser (@explore subagent)",
        1000,
    );
    session("ses_b", Some("ses_a"), "Count (@general subagent)", 2000);
    session("ses_other", None, "Other", 3000);
    message("m1", "ses_a", 1000, json!({ "role": "user" }));
    message(
        "m2",
        "ses_a",
        1001,
        json!({ "role": "assistant", "time": { "created": now } }),
    );
    let runs = json!({ "type": "tool", "tool": "bash", "state": { "status": "running", "input": { "command": "make" } } });
    db.execute(
        "INSERT INTO part VALUES ('p1', 'm2', 'ses_a', ?1, ?1, ?2)",
        params![now, runs.to_string()],
    )
    .unwrap();
    message("m3", "ses_b", 2000, json!({ "role": "user" }));
    let (working, list) = read(&mut found, &home);
    assert_eq!(working, 2);
    let count = |status| ("ses_b", Some("ses_a"), "Count", Some("general"), status);
    let look = |status| ("ses_a", None, "Look at the parser", Some("explore"), status);
    assert_eq!(rows(&list), [count(Working), look(Working)]);
    assert_eq!(does(&list[1]), (StepKind::Run, Some("make")));

    let ended = |finish: Value, error: Value| json!({ "role": "assistant", "finish": finish, "error": error, "time": { "completed": TEN * 1000 } });
    // It goes on once a tool has run.
    message("m2", "ses_a", 1001, ended(json!("tool-calls"), Value::Null));
    message(
        "m4",
        "ses_b",
        2001,
        ended(Value::Null, json!({ "name": "APIError" })),
    );
    let (working, list) = read(&mut found, &home);
    assert_eq!(
        (working, rows(&list)),
        (1, vec![count(Failed), look(Working)])
    );
    assert_eq!(list[0].ended_at, Some(TEN));
    message(
        "m5",
        "ses_a",
        1002,
        ended(Value::Null, json!({ "name": "MessageAbortedError" })),
    );
    assert_eq!(rows(&read(&mut found, &home).1)[1], look(Done));
    message("m5", "ses_a", 1002, ended(json!("stop"), Value::Null));
    assert_eq!(read(&mut found, &home).0, 0);
}

// ── Grok Build ─────────────────────────────────────────────────────────

fn varint(mut value: u64) -> Vec<u8> {
    let mut out = Vec::new();
    while value > 127 {
        out.push((value & 127 | 128) as u8);
        value >>= 7;
    }
    out.push(value as u8);
    out
}

fn number(field: u64, value: u64) -> Vec<u8> {
    [varint(field << 3), varint(value)].concat()
}

use agy::field;

/// A turn of Grok Build's for `request`, over at `ended` if it is.
fn grok_turn(request: &str, ended: Option<u64>) -> Vec<u8> {
    let times = ended.map(|ended| field(17, &[number(3, TEN * 1000), number(4, ended)].concat()));
    field(
        1,
        &[field(3, request.as_bytes()), times.unwrap_or_default()].concat(),
    )
}

/// Writes a session's store anew: what was said, and its turns.
fn grok_store(home: &Home, id: &str, messages: &[Value], turns: &[Vec<u8>]) {
    let dir = home.roots.grok.join(id);
    fs::create_dir_all(&dir).unwrap();
    let db = Connection::open(dir.join("session.sqlite")).unwrap();
    db.execute_batch(
        "PRAGMA journal_mode=WAL;
         CREATE TABLE IF NOT EXISTS ItemTable (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB);
         CREATE TABLE IF NOT EXISTS cursorDiskKV (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB);",
    )
    .unwrap();
    let mut root = number(52, 0);
    let now = field(52, &number(3, TEN * 1000 + 1000));
    root.extend(now);
    let mut keep = |list: u64, at: usize, blob: &[u8]| {
        // Any 32 bytes stand for what they name.
        let mut hash = [0; 32];
        hash[..3].copy_from_slice(&[list as u8, at as u8, blob.len() as u8]);
        root.extend(field(list, &hash));
        let key = format!("agentKv:blob:{}", hex::encode(&hash));
        db.execute(
            "INSERT INTO cursorDiskKV VALUES (?1, ?2)",
            params![key, blob],
        )
        .unwrap();
    };
    for (at, message) in messages.iter().enumerate() {
        keep(1, at, message.to_string().as_bytes());
    }
    for (at, turn) in turns.iter().enumerate() {
        keep(8, at, turn);
    }
    let latest = "ee".repeat(32);
    db.execute(
        "INSERT INTO cursorDiskKV VALUES (?1, ?2)",
        params![format!("agentKv:blob:{latest}"), root],
    )
    .unwrap();
    let manifest = json!({ "latestRootBlobIdHex": latest }).to_string();
    db.execute(
        "INSERT INTO ItemTable VALUES ('agentHost:sessionManifest', ?1)",
        [manifest.into_bytes()],
    )
    .unwrap();
}

fn grok_asked(text: &str) -> Value {
    let text = format!("<user_query>\n{text}\n</user_query>");
    json!({ "role": "user", "content": [{ "type": "text", "text": text }] })
}

fn grok_call(call: &str, tool: &str, args: Value) -> Value {
    json!({ "role": "assistant", "content": [{ "type": "tool-call", "toolCallId": call, "toolName": tool, "args": args }] })
}

fn grok_result(call: &str, tool: &str, digest: Value) -> Value {
    json!({
        "role": "tool", "content": [{ "type": "tool-result", "toolCallId": call, "toolName": tool }],
        "providerOptions": { "cursor": { "highLevelToolCallResult": { "outputDigest": digest } } },
    })
}

#[test]
fn grok_build_says_who_started_whom_and_to_whom_that_one_failed() {
    let home = Home::new("grok");
    let mut found = home.of("grok", "main");
    assert_eq!(read(&mut found, &home), (0, Vec::new()));

    grok_store(&home, "main", &[grok_asked("Go")], &[grok_turn("r", None)]);
    let list = home.dir.join("grok/data.sqlite");
    let db = Connection::open(&list).unwrap();
    db.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE ItemTable (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB);").unwrap();
    let start = |parent: &str, call: &str, child: &str| {
        let keys = [
            (
                format!("agentHostDaemon:subagentChild:{parent}:{call}"),
                json!(child),
            ),
            (
                format!("agentHostDaemon:execConfig:{child}"),
                json!({ "subagentType": "explore", "parent": {} }),
            ),
        ];
        for (key, value) in keys {
            db.execute(
                "INSERT INTO ItemTable VALUES (?1, ?2)",
                params![key, value.to_string()],
            )
            .unwrap();
        }
    };
    start("main", "call_1", "c-1");
    start("c-1", "call_2", "c-2");
    start("main2", "call_3", "c-3");
    let ran = json!({ "success": { "executionTime": 5 } });
    let task = [
        grok_asked("Look at the parser\nand more"),
        grok_call("s", "Shell", json!({ "command": "ls" })),
        grok_result("s", "Shell", ran),
    ];
    grok_store(&home, "c-1", &task, &[grok_turn("r1", None)]);
    grok_store(
        &home,
        "c-2",
        &[grok_asked("Count")],
        &[grok_turn("r2", None)],
    );
    let (working, list) = read(&mut found, &home);
    assert_eq!(working, 2);
    // What it is called is known only once the call is written down.
    let mut seen = rows(&list);
    seen.sort_unstable_by_key(|row| row.0);
    assert_eq!(
        seen,
        [
            ("c-1", None, "Look at the parser", Some("explore"), Working),
            ("c-2", Some("c-1"), "Count", Some("explore"), Working),
        ]
    );
    let first = list.iter().find(|one| one.id == "c-1").unwrap();
    assert_eq!(does(first), (StepKind::Run, Some("ls")));
    assert_eq!(first.started_at, Some(TEN + 1));

    // The inner one failed, which only the outer one is told.
    let said = [
        grok_asked("Look at the parser\nand more"),
        grok_call("call_2", "Task", json!({ "description": "Count files" })),
        grok_result(
            "call_2",
            "Task",
            json!({ "error": { "error": "No such thing.", "agentId": "c-2" } }),
        ),
    ];
    grok_store(&home, "c-1", &said, &[grok_turn("r1", None)]);
    let behind = [
        grok_asked("Go"),
        grok_call("call_1", "Task", json!({ "description": "Look around" })),
        grok_result(
            "call_1",
            "Task",
            json!({ "success": { "agentId": "c-1", "isBackground": true } }),
        ),
    ];
    grok_store(&home, "main", &behind, &[grok_turn("r", Some(TEN * 1000))]);
    let (working, list) = read(&mut found, &home);
    let mut seen = rows(&list);
    seen.sort_unstable_by_key(|row| row.0);
    assert_eq!(working, 1);
    assert_eq!(
        seen,
        [
            ("c-1", None, "Look around", Some("explore"), Working),
            ("c-2", Some("c-1"), "Count files", Some("explore"), Failed),
        ]
    );

    grok_store(
        &home,
        "c-1",
        &said,
        &[grok_turn("r1", Some(TEN * 1000 + 9000))],
    );
    let (working, list) = read(&mut found, &home);
    let first = list.iter().find(|one| one.id == "c-1").unwrap();
    assert_eq!(
        (working, first.status, first.ended_at),
        (0, Done, Some(TEN + 9))
    );

    // It goes on with another request, and that one fails behind the agent.
    let turns = [
        grok_turn("r1", Some(TEN * 1000 + 9000)),
        grok_turn("r3", None),
    ];
    grok_store(&home, "c-1", &said, &turns);
    assert_eq!(read(&mut found, &home).0, 1);
    let note = "<system_notification>\n<task>\nkind: subagent\nstatus: error\ntask_id: c-1\n</task>\n</system_notification>";
    let mut told = behind.to_vec();
    told.push(json!({ "role": "user", "content": note }));
    grok_store(&home, "main", &told, &[grok_turn("r", Some(TEN * 1000))]);
    let (working, list) = read(&mut found, &home);
    let first = list.iter().find(|one| one.id == "c-1").unwrap();
    assert_eq!((working, first.status), (0, Failed));
}

// ── Antigravity ────────────────────────────────────────────────────────

#[test]
fn antigravity_lists_who_works_and_the_conversations_say_at_what() {
    let home = Home::new("agy");
    let mut found = home.of("agy", "main");
    assert_eq!(read(&mut found, &home), (0, Vec::new()));

    let session = agy::recorded();
    let place = |id: &str| home.roots.agy.join(format!("conversations/{id}.db"));
    let main = agy::store(&place("main"), &session);
    let call = |tool: &str, args: Value| {
        let args = field(3, args.to_string().as_bytes());
        let metadata = [
            field(1, &number(1, TEN)),
            field(4, &[field(2, tool.as_bytes()), args].concat()),
        ];
        field(5, &metadata.concat())
    };
    let started = json!({ "Role": "Parser Reader", "TypeName": "self", "Prompt": "Read it" });
    agy::add(&main, 3, 132, 3, &call("invoke_subagent", started));
    let list = Connection::open(home.roots.agy.join("conversation_summaries.db")).unwrap();
    list.execute_batch(
        "PRAGMA journal_mode=WAL;
         CREATE TABLE conversation_summaries (conversation_id text, parent_conversation_id text NOT NULL DEFAULT '',
           agent_name text NOT NULL DEFAULT '', last_modified_time datetime NOT NULL,
           status text NOT NULL DEFAULT '', not_fully_idle numeric NOT NULL DEFAULT false);",
    )
    .unwrap();
    let lists = |id: &str, parent: &str, status: &str, busy: bool| {
        list.execute(
            "DELETE FROM conversation_summaries WHERE conversation_id = ?1",
            [id],
        )
        .unwrap();
        let status = format!("CASCADE_RUN_STATUS_{status}");
        let row = params![id, parent, "2026-12-20 10:00:09.5+00:00", status, busy];
        list.execute(
            "INSERT INTO conversation_summaries VALUES (?1, ?2, 'self', ?3, ?4, ?5)",
            row,
        )
        .unwrap();
    };
    let begun = |by: &str, step: u64, task: &str| {
        let by = field(40, &[field(1, by.as_bytes()), number(2, step)].concat());
        let metadata = field(5, &[field(1, &number(1, TEN + 1)), by].concat());
        let task = field(
            2,
            &[
                field(1, b"Message from Parent Agent"),
                field(10, &field(1, task.as_bytes())),
            ]
            .concat(),
        );
        [metadata, field(114, &task)].concat()
    };
    lists("main", "", "IDLE", true);
    lists("c-1", "main", "RUNNING", true);
    lists("c-2", "c-1", "RUNNING", false);
    let one = agy::store(&place("c-1"), &session);
    agy::add(&one, 0, 101, 3, &begun("main", 3, "Read it"));
    agy::add(
        &one,
        1,
        132,
        2,
        &call("run_command", json!({ "CommandLine": "make" })),
    );
    // Of this one it is not known what it was called.
    let two = agy::store(&place("c-2"), &session);
    agy::add(&two, 0, 101, 3, &begun("gone", 1, "Count them\nall"));
    let (working, listed) = read(&mut found, &home);
    assert_eq!(working, 2);
    let mut seen = rows(&listed);
    seen.sort_unstable_by_key(|row| row.0);
    assert_eq!(
        seen,
        [
            ("c-1", None, "Parser Reader", Some("self"), Working),
            ("c-2", Some("c-1"), "Count them", Some("self"), Working),
        ]
    );
    let first = listed.iter().find(|one| one.id == "c-1").unwrap();
    assert_eq!(does(first), (StepKind::Run, Some("make")));
    assert_eq!(first.started_at, Some(TEN + 1));

    // Its turn is over, but not a command of its.
    lists("c-1", "main", "IDLE", true);
    agy::add(&two, 1, 17, 3, &[]);
    lists("c-2", "c-1", "IDLE", false);
    let (working, listed) = read(&mut found, &home);
    let status = |id: &str| listed.iter().find(|one| one.id == id).unwrap().status;
    assert_eq!(
        (working, status("c-1"), status("c-2")),
        (1, Working, Failed)
    );
    lists("c-1", "main", "IDLE", false);
    let (working, listed) = read(&mut found, &home);
    let first = listed.iter().find(|one| one.id == "c-1").unwrap();
    assert_eq!(
        (working, first.status, first.ended_at),
        (0, Done, Some(TEN + 9))
    );
}
