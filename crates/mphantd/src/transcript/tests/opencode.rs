use rusqlite::params;

use super::*;

pub(super) fn opencode_db(path: &Path) -> (Connection, Value) {
    let fixture: Value = serde_json::from_str(&fixture("opencode.json")).unwrap();
    let db = Connection::open(path).unwrap();
    db.execute_batch(
        "PRAGMA journal_mode=WAL;
         CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT NOT NULL,
           time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL, data TEXT NOT NULL);
         CREATE TABLE part (id TEXT PRIMARY KEY, message_id TEXT NOT NULL, session_id TEXT NOT NULL,
           time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL, data TEXT NOT NULL);
         CREATE INDEX part_session_idx ON part (session_id);",
    )
    .unwrap();
    (db, fixture)
}

pub(super) fn insert(db: &Connection, table: &str, row: &Value) {
    let data = row["data"].to_string();
    if table == "message" {
        db.execute(
            "INSERT OR REPLACE INTO message VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                row["id"].as_str(),
                row["session_id"].as_str(),
                row["time_created"].as_i64(),
                row["time_updated"].as_i64(),
                data
            ],
        )
        .unwrap();
    } else {
        db.execute(
            "INSERT OR REPLACE INTO part VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                row["id"].as_str(),
                row["message_id"].as_str(),
                row["session_id"].as_str(),
                row["time_created"].as_i64(),
                row["time_updated"].as_i64(),
                data
            ],
        )
        .unwrap();
    }
}

#[test]
fn opencode_session_reads_as_a_chat_and_follows_updates() {
    let dir = std::env::temp_dir().join(format!("mphantd-opencode-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("opencode.db");
    let (db, fixture) = opencode_db(&path);
    let session = fixture["session"].as_str().unwrap().to_owned();
    let parts = fixture["parts"].as_array().unwrap();
    for message in fixture["messages"].as_array().unwrap() {
        insert(&db, "message", message);
    }
    // The permission prompt: the outside read was still running.
    let outside = parts
        .iter()
        .position(|p| p["data"]["state"]["input"]["filePath"] == "/work/outside.txt")
        .unwrap();
    for part in &parts[..outside] {
        insert(&db, "part", part);
    }
    let mut running = parts[outside].clone();
    running["data"]["state"] =
        serde_json::json!({ "status": "running", "input": { "filePath": "/work/outside.txt" } });
    running["time_updated"] = running["time_created"].clone();
    insert(&db, "part", &running);

    let mut follow = Follow::new(Source::Opencode {
        db: path.clone(),
        session,
    });
    let mut transcript = Transcript::default();
    let before = follow.read(&mut transcript).unwrap().changed();
    assert_eq!(
        shown(&before),
        [
            line(Role::User, "Reply with exactly: hello"),
            line(Role::Agent, "hello"),
            line(Role::User, "Read notes.txt and tell me its first line."),
            line(Role::Action, "read: /work/proj/notes.txt"),
            line(Role::Agent, "alpha line one"),
            line(
                Role::User,
                "Read the file /work/outside.txt and tell me what"
            ),
            (Role::Action, "read: /work/outside.txt".into(), false, false),
        ]
    );

    // Answered: the same step ends, and the rest follows.
    for part in &parts[outside..] {
        insert(&db, "part", part);
    }
    let after = follow.read(&mut transcript).unwrap().changed();
    assert_eq!(after[0].seq, before[6].seq);
    assert!(after[0].done);
    assert_eq!(
        shown(&after[1..]),
        [
            line(Role::Agent, "outside file"),
            line(
                Role::User,
                "In English, list the numbers one to sixty as wor"
            ),
            line(
                Role::Agent,
                "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\nten"
            ),
        ]
    );
    assert_eq!(follow.read(&mut transcript).unwrap().changed(), []);

    // A reply still streaming, then grown and ended.
    let mut streaming = parts.last().unwrap().clone();
    streaming["id"] = "prt_zz_streaming".into();
    streaming["time_created"] = 1796951099000i64.into();
    streaming["time_updated"] = 1796951099000i64.into();
    streaming["data"] = serde_json::json!({ "type": "text", "text": "Once", "time": { "start": 1796951099000i64 } });
    insert(&db, "part", &streaming);
    let first = follow.read(&mut transcript).unwrap().changed();
    assert_eq!(shown(&first), [(Role::Agent, "Once".into(), false, false)]);
    streaming["time_updated"] = 1796951099500i64.into();
    streaming["data"] = serde_json::json!({ "type": "text", "text": "Once upon a time", "time": { "start": 1796951099000i64, "end": 1796951099500i64 } });
    insert(&db, "part", &streaming);
    let grown = follow.read(&mut transcript).unwrap().changed();
    assert_eq!(
        (grown[0].seq, grown[0].text.as_str(), grown[0].done),
        (first[0].seq, "Once upon a time", true)
    );

    drop(db);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_opencode_text_written_after_its_step_still_stands_before_it() {
    let dir = std::env::temp_dir().join(format!("mphantd-opencode-late-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("opencode.db");
    let (db, _) = opencode_db(&path);
    let message = |id: &str, role: &str, at: i64| {
        let data = serde_json::json!({ "role": role });
        let row = serde_json::json!({ "id": id, "session_id": "ses_1",
            "time_created": at, "time_updated": at, "data": data });
        insert(&db, "message", &row);
    };
    let part = |id: &str, of: &str, created: i64, updated: i64, data: Value| {
        let row = serde_json::json!({ "id": id, "message_id": of, "session_id": "ses_1",
            "time_created": created, "time_updated": updated, "data": data });
        insert(&db, "part", &row);
    };
    let text = |text: &str| serde_json::json!({ "type": "text", "text": text, "time": { "start": 1, "end": 2 } });
    let bash = |status: &str| {
        serde_json::json!({ "type": "tool", "tool": "bash",
            "state": { "status": status, "input": { "command": "touch made" } } })
    };
    let mut follow = Follow::new(Source::Opencode {
        db: path.clone(),
        session: "ses_1".into(),
    });
    let mut transcript = Transcript::default();
    let user = line(Role::User, "make it");
    let said = line(Role::Agent, "I will make the file.");
    let step = |done| (Role::Action, "bash: touch made".to_owned(), done, false);

    // The text's row is there, still empty, as its step begins.
    message("msg_1", "user", 1000);
    part("prt_1", "msg_1", 1000, 1000, text("make it"));
    message("msg_2", "assistant", 2000);
    part("prt_2", "msg_2", 2001, 2001, text(""));
    part("prt_3", "msg_2", 2002, 2002, bash("running"));
    follow.read(&mut transcript).unwrap();
    assert_eq!(shown(&transcript.last(KEPT)), [user.clone(), step(false)]);

    part("prt_2", "msg_2", 2001, 2003, text("I will make the file."));
    assert_eq!(follow.read(&mut transcript).unwrap(), Read::Replaced);
    assert_eq!(
        shown(&transcript.last(KEPT)),
        [user.clone(), said.clone(), step(false)]
    );
    part("prt_3", "msg_2", 2002, 2004, bash("completed"));
    let ended = follow.read(&mut transcript).unwrap().changed();
    assert_eq!(shown(&ended), [step(true)]);

    // A whole message between two reads, its text updated last.
    message("msg_3", "assistant", 3000);
    part("prt_4", "msg_3", 3001, 3009, text("Now again."));
    part("prt_5", "msg_3", 3002, 3005, bash("completed"));
    let added = follow.read(&mut transcript).unwrap().changed();
    assert_eq!(shown(&added), [line(Role::Agent, "Now again."), step(true)]);
    assert_eq!(follow.read(&mut transcript).unwrap().changed(), []);

    drop(db);
    fs::remove_dir_all(dir).unwrap();
}
