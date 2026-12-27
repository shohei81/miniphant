use std::fs::File;

use mphant_protocol::{Step, StepKind};
use rusqlite::{Connection, params};

use super::*;
use crate::transcript::agy::{noted, uses};
use crate::transcript::find::reference;
use crate::transcript::past::Past;
use crate::transcript::uses::Wrote;

/// The conversation that was recorded.
pub(in crate::transcript) fn recorded() -> Value {
    serde_json::from_str(&fixture("agy.json")).unwrap()
}

fn unhex(text: &Value) -> Vec<u8> {
    let text = text.as_str().unwrap();
    let byte = |at: usize| u8::from_str_radix(&text[at..at + 2], 16).unwrap();
    (0..text.len()).step_by(2).map(byte).collect()
}

/// A field of a protobuf message that holds bytes.
pub(in crate::transcript) fn field(number: u64, bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for mut value in [number << 3 | 2, bytes.len() as u64] {
        while value > 127 {
            out.push((value & 127 | 128) as u8);
            value >>= 7;
        }
        out.push(value as u8);
    }
    [out.as_slice(), bytes].concat()
}

/// One that holds a small number.
fn number(number: u8, value: u8) -> Vec<u8> {
    vec![number << 3, value]
}

/// A database as Antigravity makes it, open as that has it.
pub(in crate::transcript) fn store(path: &Path, session: &Value) -> Connection {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let db = Connection::open(path).unwrap();
    db.execute_batch("PRAGMA journal_mode=WAL;").unwrap();
    for sql in session["schema"].as_array().unwrap() {
        db.execute_batch(sql.as_str().unwrap()).unwrap();
    }
    db
}

pub(in crate::transcript) fn add(db: &Connection, idx: i64, kind: i64, status: i64, step: &[u8]) {
    let metadata = crate::transcript::wire::bytes(step, &[5]);
    db.execute(
        "INSERT OR REPLACE INTO steps (idx, step_type, status, metadata, step_payload)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![idx, kind, status, metadata, step],
    )
    .unwrap();
}

/// Adds the recorded steps `range`.
fn add_recorded(db: &Connection, session: &Value, range: std::ops::Range<usize>) {
    for step in &session["steps"].as_array().unwrap()[range] {
        let number = |name: &str| step[name].as_i64().unwrap();
        let payload = unhex(&step["payload"]);
        add(
            db,
            number("idx"),
            number("type"),
            number("status"),
            &payload,
        );
    }
}

fn add_turns(db: &Connection, session: &Value) {
    for (at, turn) in session["turns"].as_array().unwrap().iter().enumerate() {
        db.execute(
            "INSERT INTO executor_metadata (idx, data) VALUES (?1, ?2)",
            params![at as i64, unhex(turn)],
        )
        .unwrap();
    }
}

/// A step made at second `at` of the turn `turn`, with `rest` in it.
fn step(at: u8, turn: &str, rest: &[u8]) -> Vec<u8> {
    let metadata = [
        field(1, &number(1, at)),
        field(12, turn.as_bytes()),
        field(3, b""),
    ];
    [field(5, &metadata.concat()), rest.to_vec()].concat()
}

pub(super) fn prompt(at: u8, turn: &str, text: &str) -> Vec<u8> {
    step(at, turn, &field(19, &field(2, text.as_bytes())))
}

pub(super) fn answer(at: u8, turn: &str, text: &str) -> Vec<u8> {
    step(at, turn, &field(20, &field(1, text.as_bytes())))
}

fn reads(follow: &mut Follow, transcript: &mut Transcript) -> Vec<ChatMessage> {
    follow.read(transcript).unwrap().changed()
}

const HI: &str = "Hi there. This is **bold**.\n\n1. one\n2. two\n3. th";

#[test]
fn a_recorded_conversation_reads_as_a_chat_and_is_followed() {
    let dir = scratch("agy");
    let path = dir.join("conversations/one.db");
    let session = recorded();
    let db = store(&path, &session);
    let mut follow = Follow::new(Source::Agy { db: path.clone() });
    let mut transcript = Transcript::default();
    assert_eq!(reads(&mut follow, &mut transcript), []);

    add_recorded(&db, &session, 0..15);
    let action = |text: &str| line(Role::Action, text);
    let failed = |text: &str| (Role::Action, text.to_owned(), true, true);
    let hi = || line(Role::Agent, HI);
    let work = "/private/tmp/mph-recorded-agy/work";
    let cut = |text: String| text.chars().take(48).collect::<String>();
    assert_eq!(
        shown(&reads(&mut follow, &mut transcript)),
        [
            line(Role::User, "think"),
            hi(),
            line(Role::User, "read ls"),
            line(Role::Agent, "I look at the **notes** first."),
            action(&cut(format!("read_file: {work}/notes.txt"))),
            action("run_command: ls"),
            hi(),
            line(Role::User, "edit long.txt"),
            action(&cut(format!("edit_file: {work}/long.txt"))),
            hi(),
            line(Role::User, "write new.txt"),
            action(&cut(format!("write_file: {work}/new.txt"))),
            hi(),
        ]
    );
    // Nothing is new.
    assert_eq!(reads(&mut follow, &mut transcript), []);

    add_recorded(&db, &session, 15..42);
    add_turns(&db, &session);
    let rest = reads(&mut follow, &mut transcript);
    assert_eq!(
        shown(&rest),
        [
            line(Role::User, "plan"),
            action("update_steps"),
            hi(),
            line(Role::User, "run false"),
            failed("run_command: false"),
            hi(),
            line(Role::User, "run touch no.txt"),
            // The user said no, which ends the turn.
            failed("run_command: touch no.txt"),
            line(Role::Stopped, "Stopped."),
            line(Role::User, "ask two"),
            action("ask_question"),
            hi(),
            line(Role::User, "fail"),
            line(
                Role::Problem,
                "agent executor error: generating and executing: "
            ),
            line(Role::User, "run sleep 4"),
            action("run_command: sleep 4"),
            hi(),
            // It heard that the command is over.
            hi(),
            line(Role::User, "/compact"),
            action("compact: manual"),
            line(Role::User, "slow"),
            line(Role::Agent, "word word word "),
            line(Role::Stopped, "Stopped."),
        ]
    );
    assert!(!rest[13].text.contains("stack trace"));

    // It reads the same when nobody has it open any more.
    drop((follow, db));
    assert!(!dir.join("conversations/one.db-wal").exists());
    let mut again = Transcript::whole(None);
    let all = reads(&mut Follow::new(Source::Agy { db: path }), &mut again);
    assert_eq!(texts(&all), texts(&transcript.last(KEPT)));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_step_says_what_it_did_and_how_long_that_took() {
    let dir = scratch("agy-steps");
    let session = recorded();
    let db = store(&dir.join("agy/conversations/one.db"), &session);
    add_recorded(&db, &session, 0..42);
    let follower = Follower::default();
    let one = Reference {
        session: Some(reference("agy", "id", "one")),
        cwd: Some("/private/tmp/mph-recorded-agy/work".into()),
    };
    let roots = Roots {
        agy: dir.join("agy"),
        ..Roots::of(&dir)
    };
    follower.poll(Some(&one), &roots, |_, _| {});
    let messages = follower.history(KEPT).1;
    let steps: Vec<(u64, Step)> = messages
        .into_iter()
        .filter_map(|message| Some((message.seq, message.step?)))
        .collect();
    let told: Vec<_> = steps
        .iter()
        .map(|(_, step)| {
            let lines = step.added.zip(step.removed);
            (step.kind, step.target.as_deref().unwrap_or(""), lines)
        })
        .collect();
    assert_eq!(
        told,
        [
            (StepKind::Read, "notes.txt", None),
            (StepKind::Run, "ls", None),
            (StepKind::Edit, "long.txt", Some((1, 0))),
            (StepKind::Edit, "new.txt", Some((2, 0))),
            (StepKind::Plan, "Change it", None),
            (StepKind::Run, "false", None),
            (StepKind::Run, "touch no.txt", None),
            (StepKind::Ask, "Which database?", None),
            (StepKind::Run, "sleep 4", None),
            (StepKind::Compact, "manual", None),
        ]
    );
    let sleeps = steps[8].1.took_ms.unwrap();
    assert!((4000..5000).contains(&sleeps), "{sleeps}");

    let detail = |at: usize| {
        let detail = follower.detail(steps[at].0).unwrap();
        (detail.input, detail.output.unwrap())
    };
    let (input, output) = detail(1);
    assert_eq!(input, "ls");
    assert!(output.starts_with("Command exited with code 0.") && output.contains("notes.txt"));
    let (input, output) = detail(2);
    assert_eq!(
        input,
        "--- a/long.txt\n+++ b/long.txt\n@@ -9,6 +9,7 @@\n i\n j\n one\n+two\n k\n l\n m"
    );
    assert!(output.starts_with("Made 1 replacement"), "{output}");
    assert_eq!(
        detail(3).0,
        "--- /dev/null\n+++ b/new.txt\n@@ -0,0 +1,2 @@\n+first\n+second"
    );
    let (_, output) = detail(6);
    assert!(output.contains("user denied permission"), "{output}");
    let (_, output) = detail(7);
    assert!(output.contains("Postgres"), "{output}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn an_answer_shows_while_it_is_written_and_a_rewind_takes_out_what_came_after() {
    let dir = scratch("agy-live");
    let path = dir.join("one.db");
    let db = store(&path, &recorded());
    let mut follow = Follow::new(Source::Agy { db: path });
    let mut transcript = Transcript::default();
    let mut read = |transcript: &mut Transcript| follow.read(transcript).unwrap();

    add(&db, 0, 14, 3, &prompt(1, "a", "one"));
    add(&db, 1, 15, 3, &answer(2, "a", "First."));
    add(&db, 2, 14, 3, &prompt(3, "b", "two"));
    add(&db, 3, 15, 8, &answer(4, "b", "Sec"));
    let first = read(&mut transcript).changed();
    let pending = |text: &str| (Role::Agent, text.to_owned(), false, false);
    assert_eq!(shown(&first[3..]), [pending("Sec")]);
    add(&db, 3, 15, 8, &answer(4, "b", "Second"));
    let more = read(&mut transcript).changed();
    assert_eq!(shown(&more), [pending("Second")]);
    assert_eq!(more[0].seq, first[3].seq);
    add(&db, 3, 15, 3, &answer(4, "b", "Second."));
    let whole = read(&mut transcript).changed();
    assert_eq!(shown(&whole), [line(Role::Agent, "Second.")]);

    // Back to before the second prompt, and on with another one: the numbers
    // of the steps are the same.
    db.execute("DELETE FROM steps WHERE idx > 1", []).unwrap();
    add(&db, 2, 14, 3, &prompt(9, "c", "three"));
    assert_eq!(read(&mut transcript), Read::Replaced);
    assert_eq!(texts(&transcript.last(9)), ["one", "First.", "three"]);

    // A turn that was stopped, and one that was there before the rewind.
    let stop =
        |last: u8, turn: &str| [number(1, 2), number(3, last), field(9, turn.as_bytes())].concat();
    for turn in [stop(2, "b"), stop(2, "c")] {
        db.execute("INSERT INTO executor_metadata (data) VALUES (?1)", [turn])
            .unwrap();
    }
    let stopped = read(&mut transcript).changed();
    assert_eq!(shown(&stopped), [line(Role::Stopped, "Stopped.")]);

    // Antigravity clears old steps to make room: what was read stays, and
    // somebody who comes later sees what is left.
    let cleared = step(1, "a", &field(19, &field(3, &field(1, b"one"))));
    add(&db, 0, 14, 5, &cleared);
    assert_eq!(read(&mut transcript).changed(), []);
    let mut later = Follow::new(Source::Agy {
        db: dir.join("one.db"),
    });
    let mut fresh = Transcript::default();
    let all = later.read(&mut fresh).unwrap().changed();
    assert_eq!(texts(&all), ["one", "First.", "three", "Stopped."]);

    // Back to the very beginning.
    db.execute("DELETE FROM steps", []).unwrap();
    add(&db, 0, 14, 3, &prompt(20, "d", "anew"));
    assert_eq!(later.read(&mut fresh).unwrap(), Read::Again);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_picture_and_a_broken_step_do_no_harm() {
    let dir = scratch("agy-odd");
    let path = dir.join("one.db");
    let db = store(&path, &recorded());
    let media = [field(1, b"image/png"), field(5, b"file:///tmp/a%20b.png")].concat();
    let sent = [field(2, b"what is this?"), field(9, &media)].concat();
    add(&db, 0, 14, 3, &step(1, "a", &field(19, &sent)));
    let whole = answer(2, "a", "A dog.");
    add(&db, 1, 15, 3, &whole[..whole.len() - 3]);
    add(&db, 2, 132, 3, &[0xff; 40]);
    db.execute("INSERT INTO steps (idx, step_type) VALUES (3, 99)", [])
        .unwrap();
    add(&db, 4, 15, 3, &whole);
    let mut transcript = Transcript::default();
    let all = reads(&mut Follow::new(Source::Agy { db: path }), &mut transcript);
    assert_eq!(texts(&all), ["what is this?", "A dog."]);
    assert_eq!(all[0].files[0].path, "/tmp/a b.png");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn its_list_has_the_users_own_conversations() {
    let dir = scratch("agy-past");
    let root = dir.join("agy");
    fs::create_dir_all(root.join("conversations")).unwrap();
    let list = Connection::open(root.join("conversation_summaries.db")).unwrap();
    list.execute_batch(
        "CREATE TABLE `conversation_summaries` (`conversation_id` text,
         `title` text NOT NULL DEFAULT \"\",`preview` text NOT NULL DEFAULT \"\",
         `step_count` integer NOT NULL DEFAULT 0,`last_modified_time` datetime NOT NULL,
         `workspace_uris` text NOT NULL,`parent_conversation_id` text NOT NULL DEFAULT \"\",
         `raw_summary` blob,`non_top_level` numeric NOT NULL DEFAULT false);",
    )
    .unwrap();
    let archived = field(15, &number(4, 1));
    let work = r#"["file:///work/my%20app"]"#;
    // Its id, title, first words, steps, second, folders, parent, and whether
    // it was `agy -p`.
    type Kept<'a> = (&'a str, &'a str, &'a str, i64, i64, &'a str, &'a str, bool);
    let rows: &[(Kept, &[u8])] = &[
        (
            (
                "a-1",
                "Fix the build",
                "Fix the build",
                4,
                10,
                work,
                "",
                false,
            ),
            b"",
        ),
        (
            ("a-2", "", "say <b>hi</b>\nand more", 2, 30, work, "", false),
            b"",
        ),
        (
            ("put-away", "Old", "Old", 2, 31, work, "", false),
            &archived,
        ),
        (("sub", "", "look", 2, 32, work, "a-1", true), b""),
        (("print", "", "one", 2, 33, work, "", true), b""),
        (("empty", "", "", 0, 34, work, "", false), b""),
        (
            ("elsewhere", "", "said in the app", 2, 35, work, "", false),
            b"",
        ),
        (("nowhere", "", "no folder", 2, 36, "[]", "", false), b""),
    ];
    for ((id, title, words, steps, at, folders, parent, prints), raw) in rows {
        list.execute(
            "INSERT INTO conversation_summaries (conversation_id, title, preview, step_count,
             last_modified_time, workspace_uris, parent_conversation_id, non_top_level,
             raw_summary) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                id,
                title,
                words,
                steps,
                format!("2026-12-26 10:00:{at}.58794+00:00"),
                folders,
                parent,
                prints,
                raw
            ],
        )
        .unwrap();
        if *id != "elsewhere" {
            fs::write(root.join(format!("conversations/{id}.db")), "").unwrap();
        }
    }
    drop(list);
    let past = Past::new(Roots {
        agy: root,
        ..Roots::of(&dir)
    });
    let listed = past.list(9);
    let told: Vec<_> = listed
        .iter()
        .map(|one| (&*one.id, &*one.title, &*one.cwd, one.used_at % 60))
        .collect();
    assert_eq!(
        told,
        [
            ("a-2", "say <b>hi</b> and more", "/work/my app", 30),
            ("a-1", "Fix the build", "/work/my app", 10),
        ]
    );
    assert_eq!(listed[0].agent, "agy");
    assert_eq!(past.list(1).len(), 1);
    // One that is not on the list can be gone on with all the same.
    assert_eq!(past.find("agy", "a-1").as_ref(), Some(&listed[1]));
    assert_eq!(past.find("agy", "put-away").unwrap().title, "Old");
    for none in ["elsewhere", "nowhere", "empty", "../a-1"] {
        assert_eq!(past.find("agy", none), None, "{none}");
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_conversation_of_a_process_is_the_one_it_holds_a_lock_for() {
    let dir = scratch("agy-lock");
    let own = std::process::id();
    assert_eq!(noted(&dir, own), None);
    fs::create_dir_all(dir.join("presence")).unwrap();
    let lock = |id: &str| File::create(dir.join(format!("presence/{id}.lock"))).unwrap();
    drop(lock("0199-old"));
    assert_eq!(noted(&dir, own), None);
    let held = lock("0199-new");
    let found = noted(&dir, own).unwrap();
    assert_eq!((&*found.agent, &*found.value), ("agy", "0199-new"));
    drop(held);
    assert_eq!(noted(&dir, own), None);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn the_last_answer_names_its_model_and_effort() {
    let dir = scratch("agy-uses");
    let path = dir.join("one.db");
    let session = recorded();
    let db = store(&path, &session);
    let mut wrote = Wrote::default();
    uses(&path, &mut wrote).unwrap();
    assert_eq!(wrote, Wrote::default());
    add_recorded(&db, &session, 0..2);
    let made = |name: &[u8]| field(1, &field(21, name));
    let mut said = |answer: Vec<u8>| {
        db.execute("INSERT INTO gen_metadata (data) VALUES (?1)", [answer])
            .unwrap();
        uses(&path, &mut wrote).unwrap();
        let (model, at) = wrote.model.clone().unwrap();
        assert!(at > 1_798_000_000_000, "{at}");
        (model, wrote.effort.clone().unwrap().0)
    };
    let both = |model: &str, effort: &str| (model.to_owned(), effort.to_owned());
    assert_eq!(
        said(unhex(&session["answer"])),
        both("Gemini 4 Neon", "high")
    );
    assert_eq!(
        said(made(b"Other (Thinking)")),
        both("Other (Thinking)", "")
    );
    let _ = fs::remove_dir_all(&dir);
}
