use std::time::{SystemTime, UNIX_EPOCH};

use mphant_protocol::Conversation;
use rusqlite::params;
use serde_json::json;

use super::*;
use crate::transcript::find::claude_folder;

/// A minute of the day all of this is said on.
pub(super) fn minute(minute: u64) -> String {
    format!("2026-12-20T10:{minute:02}:00.000Z")
}

pub(super) const TEN: u64 = 1_797_760_800;

/// The harnesses' folders in a home of the test's own.
pub(super) struct Harnesses {
    pub(super) home: PathBuf,
    pub(super) roots: Roots,
}

impl Drop for Harnesses {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.home);
    }
}

impl Harnesses {
    pub(super) fn new(name: &str) -> Self {
        let home = scratch(name);
        let roots = Roots {
            claude: home.join("claude/projects"),
            codex: home.join("codex/sessions"),
            omp: home.join("omp/agent/sessions"),
            pi: home.join("pi/agent/sessions"),
            opencode: home.join("opencode/opencode.db"),
            grok: home.join("grok/agent-host/sessions"),
            agy: home.join("agy"),
            claude_state: home.join("claude.json"),
        };
        Self { home, roots }
    }

    pub(super) fn past(&self) -> Past {
        Past::new(self.roots.clone())
    }

    fn list(&self, limit: usize) -> Vec<Conversation> {
        self.past().list(limit)
    }

    /// Claude Code's transcript `id` of a conversation begun in `cwd`, which
    /// each of its lines names.
    pub(super) fn claude(&self, id: &str, cwd: &str, lines: &[Value]) -> PathBuf {
        let path = self.roots.claude.join(claude_folder(cwd));
        let path = path.join(format!("{id}.jsonl"));
        let lines = lines.iter().map(|line| {
            let mut line = line.clone();
            for (key, value) in [("cwd", cwd), ("entrypoint", "cli")] {
                if line["message"].is_object() && line[key].is_null() {
                    line[key] = value.into();
                }
            }
            line
        });
        write(&path, lines)
    }

    pub(super) fn omp(&self, id: &str, lines: &[Value]) -> PathBuf {
        let name = format!("2026-12-20T10-00-00-000Z_{id}.jsonl");
        write(
            &self.roots.omp.join("--work--").join(name),
            lines.iter().cloned(),
        )
    }

    pub(super) fn grok(&self, id: &str, meta: Value) {
        write(&self.roots.grok.join(id).join("meta.json"), [meta]);
    }
}

pub(super) fn write(path: &Path, lines: impl IntoIterator<Item = Value>) -> PathBuf {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let lines: Vec<String> = lines.into_iter().map(|line| line.to_string()).collect();
    fs::write(path, lines.join("\n") + "\n").unwrap();
    path.to_owned()
}

pub(super) fn said(role: &str, at: u64, content: impl Into<Value>) -> Value {
    json!({
        "type": role, "uuid": format!("u{at}"), "timestamp": minute(at),
        "message": { "role": role, "content": content.into() },
    })
}

/// What Claude Code writes of a command it runs itself.
fn command(name: &str, at: u64) -> [Value; 2] {
    let named = format!("<command-name>{name}</command-name>\n<command-args></command-args>");
    let printed = "<local-command-stdout>Done</local-command-stdout>";
    [said("user", at, named), said("user", at, printed)]
}

pub(super) fn omp_said(role: &str, at: u64, text: &str) -> Value {
    json!({
        "type": "message", "id": format!("m{at}"), "parentId": null, "timestamp": minute(at),
        "message": { "role": role, "content": [{ "type": "text", "text": text }] },
    })
}

fn titles(kept: &[Conversation]) -> Vec<(&str, &str)> {
    kept.iter()
        .map(|one| (one.id.as_str(), one.title.as_str()))
        .collect()
}

#[test]
fn a_conversation_that_begins_with_a_large_picture_is_found() {
    let has = Harnesses::new("past-picture");
    // As Claude Code sends it: in base64, in front of the words.
    let picture = json!({
        "type": "image",
        "source": { "type": "base64", "media_type": "image/png", "data": "A".repeat(3 << 20) },
    });
    let words = json!({ "type": "text", "text": "what is this?" });
    let began = [said("user", 1, json!([picture, words]))];
    has.claude("picture", "/work/web", &began);
    assert_eq!(titles(&has.list(9)), [("picture", "what is this?")]);
    assert!(has.past().find("claude", "picture").is_some());
}

#[test]
fn claude_conversations_are_listed_by_what_they_are_about() {
    let has = Harnesses::new("past-claude");
    let hello = |at| {
        said(
            "assistant",
            at,
            json!([{ "type": "text", "text": "Hello." }]),
        )
    };
    has.claude(
        "named",
        "/work/web",
        &[
            json!({ "type": "ai-title", "aiTitle": "Fix the login" }),
            said("user", 1, "the login is broken"),
            hello(2),
            json!({ "type": "custom-title", "customTitle": "Login" }),
            json!({ "type": "ai-title", "aiTitle": "Fix the login page" }),
            // Written when it was opened once more, and nothing said.
            json!({ "type": "system", "subtype": "bridge", "timestamp": minute(50) }),
        ],
    );
    // An agent that went elsewhere is found from where it began.
    let mut moved = hello(4);
    moved["cwd"] = "/work/web/deep".into();
    has.claude(
        "words",
        "/work/my_web",
        &[
            json!({ "type": "attachment", "timestamp": minute(3), "cwd": "/work/my_web" }),
            said("user", 3, "<system-reminder>Be nice.</system-reminder>"),
            said(
                "user",
                3,
                json!([
                    { "type": "text", "text": "<ide_opened_file>a.rs</ide_opened_file>" },
                    { "type": "text", "text": format!("why is\n\n<div> {}", "so ".repeat(90)) },
                ]),
            ),
            moved,
        ],
    );
    let [model, printed] = command("/model", 5);
    has.claude("review", "/work", &{
        let [review, _] = command("/review", 6);
        [model.clone(), printed.clone(), review, hello(6)]
    });

    // Nothing of the user's is in these, or no user was there.
    has.claude("only-model", "/work", &[model.clone(), printed.clone()]);
    has.claude("cleared", "/work", &command("/clear", 7));
    let mut alone = said("user", 8, "print it");
    alone["entrypoint"] = "sdk-cli".into();
    has.claude("alone", "/work", &[alone.clone()]);
    let mut side = said("user", 8, "look into it");
    side["isSidechain"] = true.into();
    has.claude("agent-1", "/work", &[side]);
    // Gone on with by the user, it is one of the user's.
    has.claude("taken-over", "/work", &[alone, said("user", 9, "go on")]);

    let kept = has.list(10);
    let long = format!("why is <div> {}", "so ".repeat(90));
    let long: String = long.chars().take(159).collect();
    assert_eq!(
        titles(&kept),
        [
            ("taken-over", "print it"),
            ("review", "/review"),
            ("words", format!("{long}…").as_str()),
            ("named", "Login"),
        ]
    );
    assert!(kept.iter().all(|one| one.title.chars().count() <= 160));
    assert_eq!(kept[2].cwd, "/work/my_web");
    assert_eq!(
        (kept[3].cwd.as_str(), kept[3].used_at),
        ("/work/web", TEN + 120)
    );
    // What is not listed can still be gone on with, if there is anything.
    let past = has.past();
    assert_eq!(past.find("claude", "alone").unwrap().title, "print it");
    for none in ["cleared", "only-model", "nobody", "../claude"] {
        assert_eq!(past.find("claude", none), None, "{none}");
    }
}

#[test]
fn omp_and_grok_conversations_are_listed_without_those_of_their_subagents() {
    let has = Harnesses::new("past-omp");
    let head = |title: &str, id: &str| {
        [
            json!({ "type": "title", "v": 1, "title": title, "pad": "   " }),
            json!({ "type": "session", "version": 3, "id": id, "timestamp": minute(0), "cwd": "/work" }),
        ]
    };
    let with = |title: &str, id: &str, rest: &[Value]| [&head(title, id), rest].concat();
    has.omp(
        "a-1",
        &with(
            "\u{f04e9} Fix the build",
            "a-1",
            &[omp_said("user", 1, "it fails")],
        ),
    );
    let own = [
        omp_said("user", 2, "hello\nthere"),
        omp_said("assistant", 3, "Hi."),
    ];
    let own = has.omp("b-2", &with("", "b-2", &own));
    has.omp("c-3", &with("", "c-3", &[]));
    let below = own.with_extension("").join("Worker.jsonl");
    write(
        &below,
        with("", "d-4", &[omp_said("user", 9, "look into it")]),
    );

    let meta = |title: Option<&str>, at: u64| {
        json!({
            "schemaVersion": 1, "title": title, "isArchived": false,
            "updatedAtMs": (TEN + at * 60) * 1000, "workspacePaths": ["/work/grok"],
        })
    };
    has.grok("e-5", meta(Some("Read the notes"), 4));
    has.grok("sub", meta(None, 5));
    has.grok("alone", meta(Some("print it"), 6));
    fs::write(has.roots.grok.join("alone/grok-headless"), "").unwrap();

    let kept = has.list(10);
    assert_eq!(
        titles(&kept),
        [
            ("e-5", "Read the notes"),
            ("b-2", "hello there"),
            ("a-1", "Fix the build"),
        ]
    );
    let agents: Vec<_> = kept
        .iter()
        .map(|one| (one.agent.as_str(), one.cwd.as_str()))
        .collect();
    assert_eq!(
        agents,
        [("grok", "/work/grok"), ("omp", "/work"), ("omp", "/work")]
    );
    assert_eq!(has.past().find("omp", "a-1").unwrap(), kept[2]);
    assert_eq!(has.past().find("grok", "sub"), None);
}

#[test]
fn a_conversation_of_pis_has_the_name_the_user_gave_it() {
    let has = Harnesses::new("past-pi");
    let write_at = |place: &str, id: &str, lines: &[Value]| {
        let head = json!({ "type": "session", "version": 3, "id": id, "timestamp": minute(0), "cwd": "/work" });
        let path = has.roots.pi.join(place).join(format!("2026_{id}.jsonl"));
        write(&path, [&[head], lines].concat())
    };
    let summary = json!({ "type": "compaction", "id": "c", "parentId": "m1", "timestamp": minute(1), "summary": "They said hello." });
    let named = |name: &str| json!({ "type": "session_info", "id": "n", "parentId": "m1", "timestamp": minute(1), "name": name });
    write_at(
        "--work--",
        "a-1",
        &[omp_said("user", 1, "hello"), summary, named("")],
    );
    // Far from either end.
    let long = omp_said("assistant", 3, &"word ".repeat(20_000));
    let path = write_at(
        "--work--",
        "b-2",
        &[
            omp_said("user", 2, "it fails"),
            long.clone(),
            named("x"),
            long,
        ],
    );
    // As pi writes it: the kind first.
    let text = fs::read_to_string(&path).unwrap();
    let given = r#"{"type":"session_info","id":"n","parentId":"m2","timestamp":"2026-12-20T10:02:00.000Z","name":"Fix the build"}"#;
    let text = text.replace(&named("x").to_string(), given);
    fs::write(&path, text).unwrap();
    write_at("", "c-3", &[omp_said("user", 4, "in a place of its own")]);
    write_at("--work--", "d-4", &[]);

    let kept = has.list(10);
    assert_eq!(
        titles(&kept),
        [
            ("c-3", "in a place of its own"),
            ("b-2", "Fix the build"),
            ("a-1", "hello"),
        ]
    );
    assert!(
        kept.iter()
            .all(|one| one.agent == "pi" && one.cwd == "/work")
    );
    assert_eq!(has.past().find("pi", "b-2").unwrap(), kept[1]);
    assert_eq!(has.past().find("pi", "d-4"), None);
}

/// Codex's list of threads: id, name, first message, source, when, archived.
pub(super) type Thread<'a> = (&'a str, Option<&'a str>, &'a str, &'a str, u64, bool);

pub(super) fn codex_threads(has: &Harnesses, threads: &[Thread]) {
    fs::create_dir_all(&has.roots.codex).unwrap();
    let beside = has.roots.codex.parent().unwrap();
    // One an older Codex left.
    fs::write(beside.join("state_4.sqlite"), "").unwrap();
    let db = Connection::open(beside.join("state_5.sqlite")).unwrap();
    db.execute_batch(
        "PRAGMA journal_mode=WAL;
         CREATE TABLE threads (id TEXT PRIMARY KEY, rollout_path TEXT NOT NULL,
           updated_at INTEGER NOT NULL, source TEXT NOT NULL, cwd TEXT NOT NULL,
           archived INTEGER NOT NULL DEFAULT 0, preview TEXT NOT NULL DEFAULT '',
           recency_at INTEGER NOT NULL DEFAULT 0, name TEXT);",
    )
    .unwrap();
    for (id, name, first, source, at, archived) in threads {
        let rollout = has.roots.codex.join(format!("rollout-{id}.jsonl"));
        // Codex packs what was not used for a while.
        if *id != "gone" {
            fs::write(rollout.with_extension("jsonl.zst"), "").unwrap();
        }
        db.execute(
            "INSERT INTO threads VALUES (?1, ?2, ?3, ?4, '/work', ?5, ?6, ?7, ?8)",
            params![
                id,
                rollout.to_str().unwrap(),
                (TEN + 3600) as i64,
                source,
                archived,
                first,
                (TEN + at * 60) as i64,
                name
            ],
        )
        .unwrap();
    }
}

#[test]
fn codex_conversations_are_those_the_user_had() {
    let has = Harnesses::new("past-codex");
    let files = "# Files mentioned by the user:\n\n## a.pdf: /tmp/a.pdf\n\n## My request for Codex:\nsum it up\n";
    let review = r#"{"subagent":"review"}"#;
    codex_threads(
        &has,
        &[
            ("named", Some("Parser"), "fix the parser", "cli", 1, false),
            ("files", None, files, "vscode", 3, false),
            ("nothing", None, "", "cli", 4, false),
            ("exec", None, "print it", "exec", 5, false),
            ("sub", None, "look into it", review, 6, false),
            ("away", None, "old", "cli", 7, true),
            ("gone", None, "deleted", "cli", 8, false),
        ],
    );
    // As Codex leaves it: nobody has it open, and nothing is written beside it.
    let beside = has.roots.codex.parent().unwrap();
    assert!(!beside.join("state_5.sqlite-wal").exists());
    let kept = has.list(10);
    assert_eq!(titles(&kept), [("files", "sum it up"), ("named", "Parser")]);
    assert_eq!(kept[1].used_at, TEN + 60);
    assert!(!beside.join("state_5.sqlite-wal").exists());

    let past = has.past();
    assert_eq!(past.find("codex", "exec").unwrap().title, "print it");
    assert_eq!(past.find("codex", "nothing"), None);
    assert_eq!(past.find("codex", "gone"), None);
}

#[test]
fn opencode_conversations_are_those_the_user_had() {
    let has = Harnesses::new("past-opencode");
    fs::create_dir_all(has.roots.opencode.parent().unwrap()).unwrap();
    let db = Connection::open(&has.roots.opencode).unwrap();
    db.execute_batch(
        "PRAGMA journal_mode=WAL;
         CREATE TABLE session (id TEXT PRIMARY KEY, parent_id TEXT, directory TEXT NOT NULL,
           title TEXT NOT NULL, permission TEXT, time_updated INTEGER NOT NULL, time_archived INTEGER);
         CREATE TABLE message (id TEXT PRIMARY KEY, session_id TEXT NOT NULL,
           time_created INTEGER NOT NULL, data TEXT NOT NULL);
         CREATE TABLE part (id TEXT PRIMARY KEY, message_id TEXT NOT NULL, data TEXT NOT NULL);",
    )
    .unwrap();
    let alone = r#"[{"permission":"question","pattern":"*","action":"deny"}]"#;
    let unnamed = "New session - 2026-12-20T10:00:00.000Z";
    let sessions = [
        ("named", None, "Fix it", None, 1, "it fails"),
        ("unnamed", None, unnamed, None, 2, "hello\nthere"),
        ("alone", None, "Print it", Some(alone), 3, "print it"),
        ("sub", Some("named"), "Look", None, 4, "look into it"),
        ("empty", None, unnamed, None, 5, ""),
    ];
    for (id, parent, title, rules, at, words) in sessions {
        let at = (TEN + at * 60) as i64 * 1000;
        db.execute(
            "INSERT INTO session VALUES (?1, ?2, '/work', ?3, ?4, ?5, NULL)",
            params![id, parent, title, rules, at],
        )
        .unwrap();
        if words.is_empty() {
            continue;
        }
        db.execute(
            "INSERT INTO message VALUES ('m' || ?1, ?1, ?2, '{\"role\":\"user\"}')",
            params![id, at],
        )
        .unwrap();
        for (part, text, synthetic) in [("1", "from opencode", true), ("2", words, false)] {
            let data = json!({ "type": "text", "text": text, "synthetic": synthetic });
            db.execute(
                "INSERT INTO part VALUES (?1 || ?2, 'm' || ?1, ?3)",
                params![id, part, data.to_string()],
            )
            .unwrap();
        }
    }
    // While opencode runs, and after it.
    let expected = [("unnamed", "hello there"), ("named", "Fix it")];
    assert_eq!(titles(&has.list(10)), expected);
    drop(db);
    assert_eq!(titles(&has.list(10)), expected);
    assert_eq!(titles(&has.list(1)), expected[..1]);
    let past = has.past();
    assert_eq!(past.find("opencode", "alone").unwrap().used_at, TEN + 180);
    assert_eq!(past.find("opencode", "empty"), None);
}

#[test]
fn the_latest_of_all_are_listed_and_a_broken_file_does_no_harm() {
    let has = Harnesses::new("past-all");
    let written = |path: &Path, at: u64| {
        let file = fs::File::options().append(true).open(path).unwrap();
        let at: SystemTime = UNIX_EPOCH + Duration::from_secs(TEN + at * 60);
        file.set_modified(at).unwrap();
    };
    for at in 1..=6 {
        let path = has.claude(&format!("c-{at}"), "/work", &[said("user", at, "hello")]);
        written(&path, at);
    }
    // Opened again later and nothing said: its place is by what was said.
    let old = has.claude("old", "/work", &[said("user", 0, "long ago")]);
    written(&old, 30);
    codex_threads(&has, &[("x-1", None, "from codex", "cli", 5, false)]);
    // Databases and files that are none.
    fs::create_dir_all(has.roots.opencode.parent().unwrap()).unwrap();
    fs::write(&has.roots.opencode, "no database").unwrap();
    let broken = has.roots.claude.join("-work/broken.jsonl");
    fs::write(&broken, b"{\"type\":\"user\"\n\xff\xfe\n{}\n").unwrap();
    has.grok("broken", json!("no object"));

    let ids = |kept: Vec<Conversation>| kept.into_iter().map(|one| one.id).collect::<Vec<_>>();
    assert_eq!(ids(has.list(3)), ["c-6", "c-5", "x-1"]);
    assert_eq!(ids(has.list(0)), [""; 0]);
    assert_eq!(ids(has.list(100)).len(), 8);

    // Asked again, only what changed is read again.
    let past = has.past();
    assert_eq!(ids(past.list(2)), ["c-6", "c-5"]);
    let path = has.claude("c-6", "/work", &[said("user", 9, "HELLO")]);
    written(&path, 6);
    assert_eq!(past.list(1)[0].title, "hello", "it looks the same");
    written(&path, 9);
    assert_eq!(past.list(1)[0].title, "HELLO");
    fs::remove_file(path).unwrap();
    assert_eq!(ids(past.list(1)), ["c-5"]);
}
