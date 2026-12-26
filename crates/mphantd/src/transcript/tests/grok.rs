use rusqlite::params;

use super::*;
use crate::transcript::grok::{hashes, proto};

/// A Grok Build session store holding the fixture's blobs, its root at
/// `root`.
pub(super) fn grok_store(path: &Path, fixture: &Value, root: &str) -> Connection {
    let db = Connection::open(path).unwrap();
    db.execute_batch(
        "PRAGMA journal_mode=WAL;
         CREATE TABLE ItemTable (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB);
         CREATE TABLE cursorDiskKV (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB);",
    )
    .unwrap();
    let blob = |hash: &str, value: Vec<u8>| {
        db.execute(
            "INSERT INTO cursorDiskKV VALUES (?1, ?2)",
            params![format!("agentKv:blob:{hash}"), value],
        )
        .unwrap();
    };
    for (hash, text) in fixture["messages"].as_object().unwrap() {
        blob(hash, text.as_str().unwrap().as_bytes().to_vec());
    }
    for (hash, hex) in fixture["protos"].as_object().unwrap() {
        let hex = hex.as_str().unwrap();
        let bytes = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        blob(hash, bytes);
    }
    // A session before its first prompt: the root is the empty blob.
    blob(EMPTY, Vec::new());
    grok_point(&db, fixture, root);
    db
}

const EMPTY: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

/// Points the store at another root, as Grok does after each step.
fn grok_point(db: &Connection, fixture: &Value, root: &str) {
    let manifest = serde_json::json!({
        "sessionId": fixture["session"],
        "origin": "host-native",
        "manifestVersion": 1,
        "latestRootBlobIdHex": root,
    });
    db.execute(
        "INSERT INTO ItemTable VALUES ('agentHost:sessionManifest', ?1)",
        params![manifest.to_string().into_bytes()],
    )
    .unwrap();
}

#[test]
fn grok_session_reads_as_a_chat_and_follows_its_store() {
    let fixture: Value = serde_json::from_str(&fixture("grok.json")).unwrap();
    let dir = std::env::temp_dir().join(format!("mphantd-grok-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("session.sqlite");
    let db = grok_store(&path, &fixture, EMPTY);
    let mut follow = Follow::new(Source::Grok { db: path.clone() });
    let mut transcript = Transcript::default();
    assert_eq!(follow.read(&mut transcript).unwrap().changed(), []);

    // Waiting for permission: Grok stores the step only once it ran.
    grok_point(&db, &fixture, fixture["roots"]["blocked"].as_str().unwrap());
    let before = follow.read(&mut transcript).unwrap().changed();
    assert_eq!(
        shown(&before),
        [
            line(Role::User, "Reply with exactly: hello"),
            line(Role::Agent, "hello"),
            line(Role::User, "Read notes.txt and tell me its first line."),
            line(Role::Action, "Read: notes.txt"),
            line(
                Role::Agent,
                "The first line of notes.txt is `alpha line one`."
            ),
            // Grok's reminders of the mode are not the user's.
            line(
                Role::User,
                "Create a file named out.txt containing the word "
            ),
            // Ask mode refused it.
            (
                Role::Action,
                "Shell: printf 'done\\n' > out.txt".into(),
                true,
                true
            ),
            line(Role::Agent, "Created out.txt containing `done`."),
            line(
                Role::User,
                "Now really create the file out.txt containing th"
            ),
        ]
    );
    // Messages carry the time their turn started.
    assert_eq!(before[0].at, 1797529624);
    assert_eq!(follow.read(&mut transcript).unwrap().changed(), []);

    grok_point(&db, &fixture, fixture["roots"]["end"].as_str().unwrap());
    let after = follow.read(&mut transcript).unwrap().changed();
    assert_eq!(
        shown(&after),
        [
            line(Role::Action, "Shell: printf 'done\\n' > out.txt"),
            line(Role::Agent, "Created out.txt containing `done`."),
            line(Role::User, "Run cat missing.txt and tell me what it says."),
            (Role::Action, "Shell: cat missing.txt".into(), true, true),
            line(Role::Agent, "That file does not exist."),
            line(
                Role::User,
                "Use your question tool to ask me whether to crea"
            ),
            line(Role::Action, "AskQuestion"),
            line(
                Role::Agent,
                "You answered: \"User questions responses:\\nQuesti"
            ),
            line(
                Role::User,
                "In English, list the numbers one to sixty as wor"
            ),
            line(Role::Agent, "1\n2\n3\n4\n5\n"),
            line(Role::Stopped, "Stopped."),
            line(Role::User, "fail please"),
            line(Role::Stopped, "Stopped."),
            line(Role::User, "fail please once more"),
            line(
                Role::Problem,
                "API error (status 400 Bad Request): invalid_requ"
            ),
        ]
    );
    assert!(after.windows(2).all(|w| w[0].seq < w[1].seq));
    assert_eq!(follow.read(&mut transcript).unwrap().changed(), []);

    // Read whole from the start, the store says the same; only the turn
    // that was running when it was first read got the time it was read.
    let mut again = Transcript::default();
    Follow::new(Source::Grok { db: path })
        .read(&mut again)
        .unwrap();
    assert_eq!(shown(&again.last(KEPT)), shown(&transcript.last(KEPT)));

    drop(db);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_grok_rewind_takes_out_what_its_root_no_longer_lists() {
    let fixture: Value = serde_json::from_str(&fixture("grok.json")).unwrap();
    let dir = scratch("grok-rewind");
    let path = dir.join("session.sqlite");
    let end = fixture["roots"]["end"].as_str().unwrap();
    let db = grok_store(&path, &fixture, end);
    let mut follow = Follow::new(Source::Grok { db: path.clone() });
    let mut transcript = Transcript::default();
    follow.read(&mut transcript).unwrap().changed();

    let hex = |text: &str| -> Vec<u8> {
        (0..text.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
            .collect()
    };
    let top = hex(fixture["protos"][end].as_str().unwrap());
    let fields = proto(&top);
    let listed: Vec<String> = hashes(&fields, 1).collect();
    let turns: Vec<String> = hashes(&fields, 8).collect();
    let blob = |hash: &str, value: &[u8]| {
        db.execute(
            "INSERT INTO cursorDiskKV VALUES (?1, ?2)",
            params![format!("agentKv:blob:{hash}"), value],
        )
        .unwrap();
    };
    let point = |messages: &[&String], root: &str| {
        let mut top = Vec::new();
        for (number, hash) in messages
            .iter()
            .map(|h| (1u8, *h))
            .chain(turns.iter().map(|h| (8u8, h)))
        {
            top.extend([number << 3 | 2, 32]);
            top.extend(hex(hash));
        }
        blob(root, &top);
        grok_point(&db, &fixture, root);
    };
    // Rewound to before the third prompt, and a new one.
    let third = listed
        .iter()
        .position(|h| {
            fixture["messages"][h]
                .as_str()
                .unwrap()
                .contains("01990003-")
        })
        .unwrap();
    let again = "ab".repeat(32);
    blob(
        &again,
        br#"{"role":"user","content":[{"type":"text","text":"<user_query>\nTry again\n</user_query>"}],"providerOptions":{"cursor":{"requestId":"01990010-0000-7000-8000-000000000010"}}}"#,
    );
    let rewound: Vec<&String> = listed[..third].iter().chain([&again]).collect();
    point(&rewound, &"cd".repeat(32));
    assert_eq!(follow.read(&mut transcript).unwrap(), Read::Replaced);
    assert_eq!(
        texts(&transcript.last(KEPT)),
        [
            "Reply with exactly: hello",
            "hello",
            "Read notes.txt and tell me its first line.",
            "Read: notes.txt",
            "The first line of notes.txt is `alpha line one`.",
            "Try again",
        ]
    );

    // A root that keeps the start and lists a summary in place of the
    // rest is not a rewind: nothing is taken out.
    let summary = "ef".repeat(32);
    blob(
        &summary,
        br#"{"role":"user","content":[{"type":"text","text":"Summary of the conversation so far."}]}"#,
    );
    let before = transcript.last(KEPT);
    point(&[&listed[0], &listed[1], &summary], &"12".repeat(32));
    assert_eq!(follow.read(&mut transcript).unwrap().changed(), []);
    assert_eq!(transcript.last(KEPT), before);

    drop(db);
    fs::remove_dir_all(dir).unwrap();
}
