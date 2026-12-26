use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

use jiff::{Timestamp, ZonedDateTime};

use super::*;
use crate::transcript::find::{Candidate, choose, claude_folder, readable, reference};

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
        title: "OC | Fix the build",
        turn: Some(at(100)),
        ..writer("opencode")
    };
    let found = vec![
        title(written("opencode", "ses_1", 100, 104), "New idea"),
        title(written("opencode", "ses_2", 3, 101), "Fix the build"),
    ];
    assert_eq!(choose(&titled, None, found).unwrap().value, "ses_2");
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
    let write = |path: PathBuf, text: &str| {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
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
    assert_eq!(first.value, "aaaa-1");
    write(folder.join("aaaa-1.jsonl"), "{}\n");
    let taken = HashSet::from([first.value.clone()]);
    // A second one, started by hand, has none until it wrote one.
    assert_eq!(find(&roots, &writer("claude"), None, &taken), None);
    write(folder.join("bbbb-2.jsonl"), "{}\n");
    let second = find(&roots, &writer("claude"), None, &taken).unwrap();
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
    assert_eq!(cleared.value, "cccc-3");

    // Claude Code notes which one a process has, also before it is written to.
    write(
        home.join("claude/sessions/1.json"),
        r#"{"sessionId":"dddd-0"}"#,
    );
    let noted = find(&roots, &writer("claude"), Some(&second), &nobody).unwrap();
    assert_eq!(noted.value, "dddd-0");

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
        find(&roots, &writer("codex"), None, &nobody).unwrap().value,
        "here"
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
    assert_eq!(find(&roots, &own, None, &nobody).unwrap().value, path);
    write(
        home.join("omp/agent/terminal-sessions/ttys009"),
        &format!("{}\n/other/2026_eeee-5.jsonl\n", cwd.display()),
    );
    assert_eq!(
        find(&roots, &own, None, &nobody).unwrap().value,
        "/other/2026_eeee-5.jsonl"
    );
    let later = Writer {
        started: now + Duration::from_secs(60),
        ..own
    };
    assert_eq!(find(&roots, &later, None, &nobody).unwrap().value, path);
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
    assert_eq!(
        find(&roots, &writer("grok"), None, &nobody).unwrap().value,
        "ffff-8"
    );
    fs::remove_dir_all(home).unwrap();
}
