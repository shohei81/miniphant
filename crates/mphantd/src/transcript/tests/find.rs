use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

use jiff::{Timestamp, ZonedDateTime};
use mphant_protocol::diagnostics::ConversationFrom;
use rusqlite::{Connection, params};

use super::*;
use crate::transcript::find::{Candidate, choose, claude_folder, readable, reference};
use crate::typing::{self, screens};

#[test]
fn transcripts_are_found_only_inside_the_harness_directory() {
    let home = std::env::temp_dir().join(format!("mphantd-roots-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    let roots = Roots {
        claude: home.join("claude/projects"),
        codex: home.join("codex/sessions"),
        omp: home.join("omp/sessions"),
        pi: home.join("pi/sessions"),
        opencode: home.join("opencode.db"),
        grok: home.join("grok/agent-host/sessions"),
        agy: home.join("agy"),
        claude_state: home.join("claude.json"),
    };
    let claude_file = roots.claude.join("-work-proj/d8282b37-d2b0.jsonl");
    let codex_file = roots
        .codex
        .join("2026/12/11/rollout-2026-12-11T10-01-37-01a2629e-b23c.jsonl");
    let omp_file = roots.omp.join("-work-proj/2026_01a262a1.jsonl");
    let grok_file = roots.grok.join("0199000a-0000-7000-8000/session.sqlite");
    let elsewhere = home.join("secret.jsonl");
    let grok_elsewhere = home.join("grok/session.sqlite");
    for file in [
        &claude_file,
        &codex_file,
        &omp_file,
        &grok_file,
        &elsewhere,
        &grok_elsewhere,
    ] {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, "").unwrap();
    }
    let reference = |agent: &str, kind: &str, value: &str| AgentSession {
        agent: agent.into(),
        kind: kind.into(),
        value: value.into(),
    };
    let file = |format, path: &Path| Some(Source::File(format, path.canonicalize().unwrap()));

    let claude = reference("claude", "id", "d8282b37-d2b0");
    assert_eq!(
        locate(&roots, &claude, Some("/work/proj")),
        file(Format::Claude, &claude_file)
    );
    // Found even when the session moved away from where it started.
    assert_eq!(
        locate(&roots, &claude, Some("/elsewhere")),
        file(Format::Claude, &claude_file)
    );
    let codex = reference("codex", "id", "01a2629e-b23c");
    assert_eq!(
        locate(&roots, &codex, None),
        file(Format::Codex, &codex_file)
    );
    let omp = reference("omp", "path", omp_file.to_str().unwrap());
    assert_eq!(locate(&roots, &omp, None), file(Format::Omp, &omp_file));
    let grok = reference("grok", "id", "0199000a-0000-7000-8000");
    assert_eq!(
        locate(&roots, &grok, None),
        Some(Source::Grok {
            db: grok_file.canonicalize().unwrap()
        })
    );

    for refused in [
        reference("omp", "path", elsewhere.to_str().unwrap()),
        reference(
            "omp",
            "path",
            &format!("{}/../../secret.jsonl", roots.omp.display()),
        ),
        reference("claude", "id", "../../secret"),
        reference("codex", "id", "nothing-like-it"),
        reference("grok", "id", "../.."),
        reference("grok", "id", "0199000b-0000-7000-8000"),
        reference("grok", "path", grok_file.to_str().unwrap()),
        reference("opencode", "id", "ses_1"),
        reference("gemini", "id", "abc"),
    ] {
        assert_eq!(
            locate(&roots, &refused, Some("/work/proj")),
            None,
            "{refused:?}"
        );
    }
    assert!(!readable(&reference("claude", "id", "a/b")));
    assert!(!readable(&reference("grok", "id", "../grok")));
    // A session directory that leads out of Grok's own is refused.
    #[cfg(unix)]
    {
        let out = roots.grok.join("0199000c-0000-7000-8000");
        std::os::unix::fs::symlink(grok_elsewhere.parent().unwrap(), &out).unwrap();
        assert_eq!(
            locate(
                &roots,
                &reference("grok", "id", "0199000c-0000-7000-8000"),
                None
            ),
            None
        );
    }
    fs::remove_dir_all(home).unwrap();
}

fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_800_000_000 + seconds)
}

fn written(agent: &str, id: &str, born: u64, written: u64) -> Candidate {
    Candidate {
        session: reference(agent, "id", id),
        born: at(born),
        written: at(written),
        title: None,
    }
}

fn writer(agent: &str) -> Writer<'_> {
    Writer {
        agent,
        pid: 1,
        cwd: Path::new("/work/proj"),
        started: at(0),
        tty: None,
        given: None,
        turn: None,
        sent: None,
        watched: true,
        title: "",
        resumed: &[],
        named: None,
        seen: None,
    }
}

#[test]
fn a_conversation_is_told_by_what_is_written_while_its_agent_works() {
    let id = |id: &str| Some(reference("codex", "id", id));
    // Another program works in the same folder, outside the hub.
    let foreign = written("codex", "foreign", 5, 90);
    let idle = writer("codex");
    assert_eq!(choose(&idle, None, vec![foreign.clone()]), None);
    // A hub that came later takes what there is.
    let late = Writer {
        watched: false,
        ..writer("codex")
    };
    assert_eq!(choose(&late, None, vec![foreign.clone()]), id("foreign"));

    let works = Writer {
        turn: Some(at(100)),
        ..writer("codex")
    };
    assert_eq!(choose(&works, None, vec![foreign.clone()]), None);
    let busy = written("codex", "foreign", 5, 103);
    let own = written("codex", "own", 101, 102);
    assert_eq!(
        choose(&works, None, vec![busy.clone(), own.clone()]),
        id("own")
    );
    // It keeps the one it goes on writing, and follows the user into
    // another one: begun anew, or an old one taken up again.
    assert_eq!(
        choose(&works, id("own"), vec![busy.clone(), own.clone()]),
        id("own")
    );
    let later = Writer {
        turn: Some(at(200)),
        ..writer("codex")
    };
    let new = written("codex", "new", 201, 202);
    assert_eq!(choose(&later, id("own"), vec![own.clone(), new]), id("new"));
    let resumed = written("codex", "old", 1, 201);
    assert_eq!(
        choose(&later, id("own"), vec![own.clone(), resumed]),
        id("old")
    );
    assert_eq!(choose(&later, id("own"), vec![own.clone()]), id("own"));

    // A turn too short to be seen: what was sent tells as much, but
    // that was perhaps no prompt.
    let sent = Writer {
        sent: Some(at(200)),
        ..writer("codex")
    };
    let new = written("codex", "new", 201, 202);
    let next = written("codex", "next", 203, 204);
    assert_eq!(
        choose(&sent, id("own"), vec![next.clone(), new.clone()]),
        id("new")
    );
    let left = written("codex", "own", 101, 200);
    let cleared = vec![left.clone(), new.clone()];
    assert_eq!(choose(&sent, id("own"), cleared), id("new"));
    assert_eq!(choose(&sent, id("own"), vec![left, next]), id("own"));
    let busy = written("codex", "foreign", 5, 203);
    assert_eq!(choose(&sent, id("own"), vec![own, busy.clone()]), id("own"));
    assert_eq!(choose(&sent, None, vec![busy]), id("foreign"));

    // opencode's title is the conversation's.
    let title = |mut found: Candidate, title: &str| {
        found.title = Some(title.to_owned());
        found
    };
    let titled = Writer {
        title: "Fix the build",
        turn: Some(at(100)),
        ..writer("opencode")
    };
    let found = vec![
        title(written("opencode", "ses_1", 100, 104), "New idea"),
        title(written("opencode", "ses_2", 3, 101), "Fix the build"),
    ];
    assert_eq!(choose(&titled, None, found).unwrap().value, "ses_2");
}

fn write(path: PathBuf, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

#[test]
fn codex_shows_the_session_whose_lock_it_took_last() {
    let home = scratch("codex-locks");
    let roots = Roots::of(&home);
    let codex = roots.codex.parent().unwrap();
    // The locks are held by this process.
    let own = Writer {
        pid: std::process::id(),
        turn: Some(at(100)),
        ..writer("codex")
    };
    let hold = |id: &str, taken: u64, source: &str| {
        let rollout = roots
            .codex
            .join(format!("2026/12/27/rollout-2026-12-27T10-54-41-{id}.jsonl"));
        let line = format!(r#"{{"type":"session_meta","payload":{{"source":{source}}}}}"#);
        write(rollout.clone(), &line);
        let lock = codex.join(format!("thread-writer-locks/{id}.lock"));
        write(lock.clone(), "");
        let lock = fs::File::options().write(true).open(lock).unwrap();
        lock.set_modified(at(taken)).unwrap();
        (lock, fs::File::open(rollout).unwrap())
    };
    let nobody = HashSet::new();
    let now = |current: &str| {
        let current = reference("codex", "id", current);
        let found = find(&roots, &own, Some(&current), &nobody);
        found.unwrap().session.value
    };
    assert_eq!(now("aaaa-1"), "aaaa-1");
    let first = hold("aaaa-1", 10, r#""cli""#);
    let _second = hold("bbbb-2", 20, r#""cli""#);
    assert_eq!(now("aaaa-1"), "bbbb-2");
    // One that a subagent writes is none the user sees.
    let _sub = hold("cccc-3", 30, r#"{"subagent":"review"}"#);
    assert_eq!(now("aaaa-1"), "bbbb-2");
    // Back in the first.
    first.0.set_modified(at(40)).unwrap();
    assert_eq!(now("bbbb-2"), "aaaa-1");
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn codex_with_a_shared_server_shows_the_session_its_terminal_is_named_after() {
    let home = scratch("codex-title");
    let roots = Roots::of(&home);
    let codex = roots.codex.parent().unwrap();
    fs::create_dir_all(codex).unwrap();
    let db = Connection::open(codex.join("state_5.sqlite")).unwrap();
    db.execute_batch(
        "CREATE TABLE threads (id TEXT PRIMARY KEY, rollout_path TEXT NOT NULL, name TEXT,
           preview TEXT NOT NULL, cwd TEXT NOT NULL, source TEXT NOT NULL,
           recency_at INTEGER NOT NULL, archived INTEGER NOT NULL DEFAULT 0);",
    )
    .unwrap();
    for (id, name) in [
        ("aaaa-1", "Fix the build"),
        (
            "bbbb-2",
            "please have a careful look at every single file of this who…",
        ),
        ("cccc-3", "hi"),
    ] {
        let rollout = codex.join(format!("{id}.jsonl"));
        write(rollout.clone(), "");
        let row = params![id, rollout.to_str(), name];
        let insert = "INSERT INTO threads VALUES (?1, ?2, ?3, 'words', '/work/proj', 'cli', 1, 0)";
        db.execute(insert, row).unwrap();
    }
    let nobody = HashSet::new();
    let current = reference("codex", "id", "aaaa-1");
    for (title, id) in [
        ("machine", "aaaa-1"),
        ("this thing | hi", "aaaa-1"),
        ("Fix the build | work", "aaaa-1"),
        (
            "please have a careful look at every single fi... | work",
            "bbbb-2",
        ),
    ] {
        let own = Writer {
            title,
            ..writer("codex")
        };
        let found = find(&roots, &own, Some(&current), &nobody);
        assert_eq!(found.unwrap().session.value, id, "{title}");
    }
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn grok_build_shows_the_session_its_terminal_is_named_after() {
    let home = scratch("grok-title");
    let roots = Roots::of(&home);
    let opened = Timestamp::try_from(at(1)).unwrap().to_string();
    let mut list = Vec::new();
    for (id, title) in [
        ("aaaa-1", "Fix the build"),
        ("bbbb-2", "Please look at every file of this project"),
        ("dddd-4", "hi"),
        ("cccc-3", "Say hello"),
    ] {
        list.push(serde_json::json!({ "session_id": id, "pid": 1, "opened_at": opened }));
        let about = serde_json::json!({ "title": title }).to_string();
        write(roots.grok.join(id).join("meta.json"), &about);
    }
    let active = home.join(".grok/active_sessions.json");
    write(active, &serde_json::json!(list).to_string());
    let nobody = HashSet::new();
    for (title, id) in [
        // The one it went to last, whose name is not known yet.
        ("", "cccc-3"),
        ("this thing", "cccc-3"),
        ("Fix the build", "aaaa-1"),
        ("Please look at every f…", "bbbb-2"),
    ] {
        let own = Writer {
            title,
            ..writer("grok")
        };
        let found = find(&roots, &own, None, &nobody).unwrap();
        assert_eq!(found.session.value, id);
        assert_eq!(found.from, Some(ConversationFrom::Note));
    }
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn grok_build_shows_the_open_session_that_it_went_back_to() {
    let home = scratch("grok-back");
    let roots = Roots::of(&home);
    let stamp = |seconds| Timestamp::try_from(at(seconds)).unwrap().to_string();
    let mut list = Vec::new();
    for (id, title, opened) in [("aaaa-1", "Fix the build", 1), ("bbbb-2", "Say hello", 5)] {
        list.push(serde_json::json!({ "session_id": id, "pid": 1, "opened_at": stamp(opened) }));
        let about = serde_json::json!({ "title": title }).to_string();
        write(roots.grok.join(id).join("meta.json"), &about);
    }
    let active = home.join(".grok/active_sessions.json");
    write(active, &serde_json::json!(list).to_string());
    // Its title has the last one that something was said in.
    let own = Writer {
        title: "Say hello",
        ..writer("grok")
    };
    let line = |msg: &str, seconds, pid, id: &str| {
        let ctx = serde_json::json!({ "outcome": "focused_existing" });
        let line = serde_json::json!({
            "ts": stamp(seconds), "src": "grok-pager", "pid": pid, "sid": id, "msg": msg, "ctx": ctx,
        });
        format!("{line}\n")
    };
    let (went, said) = ("session.resume.ended", "prompt.acp_send.start");
    let nobody = HashSet::new();
    let mut log = String::new();
    for (more, id) in [
        (line(said, 6, 1, "bbbb-2"), "bbbb-2"),
        (line(went, 7, 1, "aaaa-1"), "aaaa-1"),
        // Another Grok Build's, and one that is being written.
        (line(went, 8, 2, "bbbb-2") + r#"{"ts":"20"#, "aaaa-1"),
        ("\n".to_owned() + &line(went, 9, 1, "bbbb-2"), "bbbb-2"),
        (line(went, 10, 1, "aaaa-1"), "aaaa-1"),
        (line(said, 11, 1, "bbbb-2"), "bbbb-2"),
    ] {
        log += &more;
        write(home.join(".grok/logs/unified.jsonl"), &log);
        let found = find(&roots, &own, None, &nobody).unwrap();
        assert_eq!(found.session.value, id, "{log}");
    }
    // It went there before the latest was opened.
    write(
        home.join(".grok/logs/unified.jsonl"),
        &line(went, 4, 1, "aaaa-1"),
    );
    let found = find(&roots, &own, None, &nobody).unwrap();
    assert_eq!(found.session.value, "bbbb-2");
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn grok_build_shows_the_session_that_its_top_row_names() {
    let home = scratch("grok-named");
    let roots = Roots::of(&home);
    let stamp = |seconds| Timestamp::try_from(at(seconds)).unwrap().to_string();
    let open = |sessions: &[(&str, &str, u64)]| {
        let list = sessions.iter().map(|(id, title, opened)| {
            let about = serde_json::json!({ "title": title }).to_string();
            write(roots.grok.join(id).join("meta.json"), &about);
            serde_json::json!({ "session_id": id, "pid": 1, "opened_at": stamp(*opened) })
        });
        let list = serde_json::Value::from_iter(list).to_string();
        write(home.join(".grok/active_sessions.json"), &list);
    };
    let mut look = screens::one("grok-done");
    let mut found = |top: &str, seen: Option<u64>, current: &str| {
        look.rows[0] = String::new();
        look.rows[1] = top.to_owned();
        let own = Writer {
            // The last one that something was said in.
            title: "a third │ and so",
            named: typing::named("grok", &look),
            seen: seen.map(at),
            ..writer("grok")
        };
        let current = reference("grok", "id", current);
        let found = find(&roots, &own, Some(&current), &HashSet::new()).unwrap();
        (found.session.value, found.from.unwrap())
    };
    let (screen, note) = (ConversationFrom::Screen, ConversationFrom::Note);
    let first = ("aaaa-1", "say hello to the first", 1);
    let third = ("cccc-3", "a third │ and so", 5);
    open(&[first, ("bbbb-2", "say goodbye", 3), third]);
    for (top, id) in [
        (
            "  say hello to the first │ /p/t/proj     15 / 100k │ ‹ 2/3 › │ [Dashboard]",
            "aaaa-1",
        ),
        (
            "  say he… │ /p/t/hublef… 15 / 100k │ ‹ 2/3 › │ [Dashboard]",
            "aaaa-1",
        ),
        (
            "  a third │ and so │ main /p/t/proj     15 / 100k │ ‹ 1/3 › │ [Dashboard]",
            "cccc-3",
        ),
    ] {
        assert_eq!(found(top, None, "bbbb-2"), (id.to_owned(), screen), "{top}");
    }
    // Its dashboard, a narrow screen, and a name that two have in part.
    for top in [
        " ▏+ New Agent              Resume Session /resume │ Enable Worktree",
        " /p/t/hubl… 15 / 100k │ ‹ 2/3 › │ [Dashboard]",
        "  say… │ /p/t/hublef… 15 / 100k │ ‹ 2/3 › │ [Dashboard]",
    ] {
        assert_eq!(
            found(top, Some(6), "aaaa-1"),
            ("aaaa-1".to_owned(), note),
            "{top}"
        );
        assert_eq!(
            found(top, None, "aaaa-1"),
            ("cccc-3".to_owned(), note),
            "{top}"
        );
    }
    // Since it was named, something was said in another, or one was begun.
    let narrow = " /p/t/hubl… 15 / 100k │ ‹ 1/3 › │ [Dashboard]";
    let said = serde_json::json!({
        "ts": stamp(8), "src": "grok-pager", "pid": 1, "sid": "cccc-3", "msg": "prompt.acp_send.start",
    });
    write(home.join(".grok/logs/unified.jsonl"), &format!("{said}\n"));
    assert_eq!(found(narrow, Some(7), "aaaa-1").0, "cccc-3");
    assert_eq!(found(narrow, Some(9), "aaaa-1").0, "aaaa-1");
    open(&[first, third, ("dddd-4", "New session", 10)]);
    look.rows[1] = "  main /p/t/proj         0 / 100k │ ‹ 3/3 › │ [Dashboard]".to_owned();
    let own = Writer {
        named: typing::named("grok", &look),
        seen: Some(at(9)),
        ..writer("grok")
    };
    let current = reference("grok", "id", "aaaa-1");
    let begun = find(&roots, &own, Some(&current), &HashSet::new()).unwrap();
    assert_eq!(begun.session.value, "dddd-4");
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_transcript_counts_though_its_time_lies_a_tick_behind_the_prompt() {
    let id = |id: &str| Some(reference("claude", "id", id));
    let sent = at(100) + Duration::from_millis(4);
    let own = written("claude", "own", 1, 50);
    // Begun and written after the prompt, by a clock that stands since the tick.
    let new = written("claude", "new", 100, 100);
    // The turn was over before it showed, or shows.
    for turn in [None, Some(sent + Duration::from_millis(300))] {
        let writer = Writer {
            turn,
            sent: Some(sent),
            ..writer("claude")
        };
        assert_eq!(choose(&writer, None, vec![new.clone()]), id("new"));
        // `/clear`, with a last word in the one before.
        let left = written("claude", "own", 1, 100);
        for own in [own.clone(), left] {
            let found = vec![own, new.clone()];
            assert_eq!(choose(&writer, id("own"), found), id("new"));
        }
        assert_eq!(choose(&writer, id("own"), vec![own.clone()]), id("own"));
    }
}

/// A transcript of pi's in which the user and the agent said this in turn.
fn pi_says(roots: &Roots, folder: &str, id: &str, said: &[&str]) {
    let mut lines = vec![serde_json::json!({ "type": "session", "id": id, "cwd": "/work" })];
    for (n, text) in said.iter().enumerate() {
        let role = if n % 2 == 0 { "user" } else { "assistant" };
        let content = serde_json::json!([{ "type": "text", "text": text }]);
        lines.push(serde_json::json!({
            "type": "message", "id": n.to_string(),
            "parentId": n.checked_sub(1).map(|before| before.to_string()),
            "message": { "role": role, "content": content },
        }));
    }
    let lines: Vec<String> = lines.iter().map(ToString::to_string).collect();
    let file = format!("{folder}/2026-12-27T10-00-00-000Z_{id}.jsonl");
    write(roots.pi.join(file), &lines.join("\n"));
}

#[test]
fn pi_shows_the_conversation_that_it_was_told_to_go_on_with() {
    const ANSWER: &str = "Hi there. This is **bold**.\n\n1. one\n2. two\n3. three";
    let home = scratch("pi-resumed");
    let roots = Roots::of(&home);
    let went_to = |rows: &[String], taken: &HashSet<String>| {
        let own = Writer {
            resumed: rows,
            ..writer("pi")
        };
        let current = reference("pi", "id", "before");
        find(&roots, &own, Some(&current), taken).unwrap()
    };
    pi_says(&roots, "--work-proj--", "hello", &["hello", ANSWER]);
    let twice = ["fix the build", ANSWER, "hello", ANSWER];
    pi_says(&roots, "--work-proj--", "twice", &twice);
    // It may have been begun elsewhere.
    pi_says(&roots, "--other--", "build", &["fix the build", ANSWER]);
    let nobody = HashSet::new();
    let screen = |name: &str| {
        let look = screens::one(name);
        let field = typing::read("pi", &look, false);
        typing::resumed("pi", &look, &field).unwrap().to_vec()
    };
    let found = went_to(&screen("pi-full-resumed"), &nobody);
    assert_eq!(found.session.value, "build");
    assert_eq!(found.from, Some(ConversationFrom::Screen));
    // A low one has only the end of the answer, which is the same in all.
    let found = went_to(&screen("pi-low-resumed"), &nobody);
    assert_eq!(found.session.value, "before");

    let rows = |text: &str| text.lines().map(str::to_owned).collect::<Vec<_>>();
    // The answer is longer than the screen, and its first row is wrapped.
    let long = "Everything in the parser is as it should be, as far as I can see.\n\nDone.";
    pi_says(&roots, "--work-proj--", "long", &["look at it", long]);
    pi_says(&roots, "--work-proj--", "other", &["hi", "Done."]);
    let shown = rows(" is as it should be, as far\n as I can see.\n\n Done.\n");
    assert_eq!(went_to(&shown, &nobody).session.value, "long");
    // Of two that look the same none is taken, but for one of another terminal.
    pi_says(&roots, "--work-proj--", "again", &["hi", "Done."]);
    let shown = rows(" hi\n\n Done.\n");
    assert_eq!(went_to(&shown, &nobody).session.value, "before");
    let taken = HashSet::from(["again".to_owned()]);
    assert_eq!(went_to(&shown, &taken).session.value, "other");
    assert_eq!(went_to(&rows(" ok\n"), &nobody).session.value, "before");
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn opencode_shows_the_session_its_terminal_is_named_after() {
    let home = scratch("opencode-title");
    let roots = Roots::of(&home);
    fs::create_dir_all(roots.opencode.parent().unwrap()).unwrap();
    let db = Connection::open(&roots.opencode).unwrap();
    db.execute_batch(
        "CREATE TABLE session (id TEXT PRIMARY KEY, parent_id TEXT, directory TEXT NOT NULL,
           title TEXT NOT NULL, time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL);
         INSERT INTO session VALUES
           ('ses_0', NULL, '/work/proj', 'Fix the build', 0, 0),
           ('ses_1', NULL, '/work/proj', 'Fix the build', 1, 1),
           ('ses_2', NULL, '/work/proj', 'Please look at every single file of this project', 2, 2),
           ('ses_3', NULL, '/work/proj', 'Say hello', 3, 3),
           ('ses_4', NULL, '/elsewhere', 'Something else', 4, 4),
           ('ses_5', NULL, '/work/proj', 'this', 5, 5);",
    )
    .unwrap();
    let nobody = HashSet::new();
    let current = reference("opencode", "id", "ses_3");
    let find = |title: &str, taken: &HashSet<String>| {
        // Nothing was said in any of them since it was started.
        let own = Writer {
            title,
            ..writer("opencode")
        };
        let found = find(&roots, &own, Some(&current), taken).unwrap();
        // What does not name it says nothing new of the one it had.
        let named = found.from == Some(ConversationFrom::Title);
        assert_eq!(
            named,
            !["", "Something else", "this thing"].contains(&title)
        );
        found.session.value
    };
    assert_eq!(find("Say hello", &nobody), "ses_3");
    assert_eq!(find("Fix the build", &nobody), "ses_1");
    assert_eq!(
        find("Please look at every single file of t…", &nobody),
        "ses_2"
    );
    for title in ["", "Something else", "this thing"] {
        assert_eq!(find(title, &nobody), "ses_3", "{title}");
    }
    // Another terminal has it.
    let taken = HashSet::from(["ses_1".to_owned()]);
    assert_eq!(find("Fix the build", &taken), "ses_0");
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn two_agents_in_one_folder_never_have_the_same_conversation() {
    let home = scratch("find");
    let cwd = home.join("proj");
    fs::create_dir_all(&cwd).unwrap();
    let cwd = cwd.canonicalize().unwrap();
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
    // Linux gives a file the time of its last tick, which is a little before
    // what the clock says.
    let now = SystemTime::now() - Duration::from_millis(50);
    let writer = |agent| Writer {
        cwd: &cwd,
        started: now,
        sent: Some(now),
        ..writer(agent)
    };
    let folder = roots.claude.join(claude_folder(cwd.to_str().unwrap()));
    let nobody = HashSet::new();

    // Told an id, it is that one before anything was written.
    let given = Writer {
        given: Some("aaaa-1"),
        ..writer("claude")
    };
    let first = find(&roots, &given, None, &nobody).unwrap();
    assert_eq!(first.from, Some(ConversationFrom::Started));
    let first = first.session;
    assert_eq!(first.value, "aaaa-1");
    write(folder.join("aaaa-1.jsonl"), "{}\n");
    let taken = HashSet::from([first.value.clone()]);
    // A second one, started by hand, has none until it wrote one.
    assert_eq!(find(&roots, &writer("claude"), None, &taken), None);
    write(folder.join("bbbb-2.jsonl"), "{}\n");
    let second = find(&roots, &writer("claude"), None, &taken).unwrap();
    assert_eq!(second.from, Some(ConversationFrom::Newest));
    let second = second.session;
    assert_eq!(second.value, "bbbb-2");
    // `/clear` goes on in a new file, which is not the second one's.
    let old = fs::File::options()
        .append(true)
        .open(folder.join("aaaa-1.jsonl"))
        .unwrap();
    old.set_modified(now - Duration::from_secs(60)).unwrap();
    write(folder.join("cccc-3.jsonl"), "{}\n");
    let taken = HashSet::from([second.value.clone()]);
    let cleared = find(&roots, &given, Some(&first), &taken).unwrap();
    assert_eq!(cleared.session.value, "cccc-3");

    // Claude Code notes which one a process has, also before it is written to.
    write(
        home.join("claude/sessions/1.json"),
        r#"{"sessionId":"dddd-0"}"#,
    );
    let noted = find(&roots, &writer("claude"), Some(&second), &nobody).unwrap();
    assert_eq!(noted.session.value, "dddd-0");

    // Codex says in the file where it works.
    let day = ZonedDateTime::try_from(now)
        .unwrap()
        .strftime("%Y/%m/%d")
        .to_string();
    let rollout = |id: &str, cwd: &Path| {
        let line =
            serde_json::json!({ "type": "session_meta", "payload": { "id": id, "cwd": cwd } });
        let name = format!("rollout-2026-12-25T17-20-01-{id}.jsonl");
        write(roots.codex.join(&day).join(name), &format!("{line}\n"));
    };
    rollout("elsewhere", &home);
    assert_eq!(find(&roots, &writer("codex"), None, &nobody), None);
    rollout("here", &cwd);
    assert_eq!(
        find(&roots, &writer("codex"), None, &nobody).map(|found| found.session.value),
        Some("here".to_owned())
    );

    // omp and Grok Build note which one a terminal or a process has.
    let transcript = roots.omp.join("-proj/2026_dddd-4.jsonl");
    write(transcript.clone(), "");
    let own = Writer {
        given: Some("dddd-4"),
        tty: Some("ttys009"),
        ..writer("omp")
    };
    let path = transcript.to_str().unwrap();
    let now_has = |own: &Writer| find(&roots, own, None, &nobody).unwrap().session.value;
    assert_eq!(now_has(&own), path);
    write(
        home.join("omp/agent/terminal-sessions/ttys009"),
        &format!("{}\n/other/2026_eeee-5.jsonl\n", cwd.display()),
    );
    assert_eq!(now_has(&own), "/other/2026_eeee-5.jsonl");
    let later = Writer {
        started: now + Duration::from_secs(60),
        ..own
    };
    assert_eq!(now_has(&later), path);
    let opened = Timestamp::try_from(now).unwrap().to_string();
    write(
        home.join("grok/active_sessions.json"),
        &serde_json::json!([
            { "session_id": "ffff-6", "pid": 1, "opened_at": opened },
            { "session_id": "9999-7", "pid": 2, "opened_at": opened },
            { "session_id": "ffff-8", "pid": 1, "opened_at": opened },
        ])
        .to_string(),
    );
    assert_eq!(now_has(&writer("grok")), "ffff-8");
    fs::remove_dir_all(home).unwrap();
}
