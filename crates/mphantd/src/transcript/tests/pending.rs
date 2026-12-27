//! What each harness asks about on a low screen, 80 by 24, and what its
//! transcript has of it.

use std::io::Write as _;

use rusqlite::Connection;
use serde_json::json;

use super::agy::{add, field, recorded, store};
use super::grok::{grok_point, grok_store};
use super::opencode::{insert, opencode_db};
use super::*;
use crate::question::{self, Asked, Found};
use crate::typing::{self, screens};

const AGENTS: &[&str] = &["claude", "codex", "omp", "pi", "opencode", "grok", "agy"];
const LONG: usize = 200;

/// The commands on the recorded screens.
fn long(first: &str) -> String {
    let steps = (2..LONG).map(|n| format!("echo step {n} of the build"));
    let lines: Vec<String> = [first.to_owned()].into_iter().chain(steps).collect();
    format!("{}\ncargo build", lines.join("\n"))
}

fn wide() -> String {
    let parts: Vec<String> = (0..140).map(|n| format!("echo part{n:03}")).collect();
    format!(
        "rm -rf precious && {} && cargo build --release",
        parts.join(" && ")
    )
}

fn screen(name: &str) -> Asked {
    let look = screens::one(name);
    let agent = screens::agent(name);
    let field = typing::read(agent, &look, screens::vim(name));
    question::read(agent, &look, &field).unwrap()
}

/// The conversation of one harness in a home of its own.
struct Home {
    dir: PathBuf,
    roots: Roots,
    agent: &'static str,
    id: String,
    db: Option<Connection>,
    /// Grok Build's calls that go on.
    calls: Vec<Value>,
    steps: Steps,
}

impl Home {
    fn new(agent: &'static str, name: &str) -> Self {
        Self::within(scratch(&format!("pending-{name}-{agent}")), agent, "aaaa-1")
    }

    fn within(dir: PathBuf, agent: &'static str, id: &str) -> Self {
        let roots = Roots {
            claude: dir.join("claude/projects"),
            codex: dir.join("codex/sessions"),
            omp: dir.join("omp/agent/sessions"),
            pi: dir.join("pi/agent/sessions"),
            opencode: dir.join("opencode.db"),
            grok: dir.join("grok/agent-host/sessions"),
            agy: dir.join("agy"),
            claude_state: dir.join("claude.json"),
        };
        let mut home = Self {
            dir,
            roots,
            agent,
            id: id.to_owned(),
            db: None,
            calls: Vec::new(),
            steps: Steps::default(),
        };
        match agent {
            "opencode" => {
                // One has them all.
                let db = match home.roots.opencode.exists() {
                    true => Connection::open(&home.roots.opencode).unwrap(),
                    false => opencode_db(&home.roots.opencode).0,
                };
                let message = json!({ "id": format!("m-{id}"), "session_id": id,
                    "time_created": 1, "time_updated": 1, "data": { "role": "assistant" } });
                insert(&db, "message", &message);
                home.db = Some(db);
            }
            "grok" => {
                let folder = home.roots.grok.join(&home.id);
                fs::create_dir_all(&folder).unwrap();
                let fixture: Value = serde_json::from_str(&fixture("grok.json")).unwrap();
                let root = fixture["roots"]["blocked"].as_str().unwrap().to_owned();
                home.db = Some(grok_store(&folder.join("session.sqlite"), &fixture, &root));
            }
            "agy" => {
                let path = home.roots.agy.join(format!("conversations/{id}.db"));
                home.db = Some(store(&path, &recorded()));
            }
            _ => {
                let file = home.file();
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(file, "").unwrap();
            }
        }
        home
    }

    fn file(&self) -> PathBuf {
        let id = &self.id;
        match self.agent {
            "claude" => self.roots.claude.join(format!("-work-proj/{id}.jsonl")),
            "codex" => (self.roots.codex)
                .join(format!("2026/12/11/rollout-2026-12-11T10-01-37-{id}.jsonl")),
            "pi" => self.roots.pi.join(format!("--work-proj--/2026_{id}.jsonl")),
            _ => self.roots.omp.join(format!("-work-proj/2026_{id}.jsonl")),
        }
    }

    fn reference(&self) -> Reference {
        let (kind, value) = match self.agent {
            "omp" => ("path", self.file().to_str().unwrap().to_owned()),
            _ => ("id", self.id.clone()),
        };
        Reference {
            session: Some(AgentSession {
                agent: self.agent.into(),
                kind: kind.into(),
                value,
            }),
            cwd: Some("/work/proj".into()),
        }
    }

    fn line(&self, entry: &Value) {
        append(&self.file(), entry);
    }

    /// The agent calls a tool under `key`, in its harness's words, and asks.
    fn calls(&mut self, key: &str, tool: &str, input: Value) {
        let at = "2026-12-27T10:00:00Z";
        match self.agent {
            "claude" => self.line(
                &json!({ "type": "assistant", "uuid": format!("u{key}"), "timestamp": at,
                "message": { "role": "assistant", "content": [
                    { "type": "tool_use", "id": key, "name": tool, "input": input }] } }),
            ),
            "codex" => self.line(
                &json!({ "timestamp": at, "type": "response_item", "payload":
                { "type": "custom_tool_call", "call_id": key, "name": "exec", "input": input } }),
            ),
            "omp" | "pi" => {
                self.line(
                    &json!({ "type": "message", "id": key, "timestamp": at, "message":
                    { "role": "assistant", "content": [
                        { "type": "toolCall", "id": key, "name": tool, "arguments": input }] } }),
                );
                if self.agent == "omp" {
                    self.line(
                        &json!({ "type": "custom", "customType": "tool_approval_requested",
                        "id": format!("{key}?"), "timestamp": at, "data": { "toolCallId": key } }),
                    );
                }
            }
            "opencode" => self.part(key, json!({ "status": "running", "input": input }), tool, 2),
            "grok" => {
                self.calls.push(json!({ "role": "assistant", "content": [
                    { "type": "tool-call", "toolCallId": key, "toolName": tool, "args": input }] }));
                self.root();
            }
            _ => self.step(key, 9, tool, &input),
        }
    }

    fn runs(&mut self, key: &str, command: &str) {
        let script = |cmd: &str| {
            let cmd = serde_json::to_string(cmd).unwrap();
            json!(format!(
                "text(await tools.exec_command({{cmd:{cmd},sandbox_permissions:\"require_escalated\",justification:\"Build it?\"}}))"
            ))
        };
        let (tool, input) = match self.agent {
            "claude" => (
                "Bash",
                json!({ "command": command, "description": "Build it" }),
            ),
            "codex" => ("exec", script(command)),
            "grok" => ("Shell", json!({ "command": command })),
            "agy" => ("run_command", json!({ "CommandLine": command })),
            _ => ("bash", json!({ "command": command })),
        };
        self.calls(key, tool, input);
    }

    /// The user allowed it, and it ended.
    fn ends(&mut self, key: &str) {
        let at = "2026-12-27T10:00:05Z";
        match self.agent {
            "claude" => self.line(&json!({ "type": "user", "uuid": format!("{key}!"),
                "timestamp": at, "message": { "role": "user", "content": [
                    { "type": "tool_result", "tool_use_id": key, "content": "done" }] } })),
            "codex" => self.line(
                &json!({ "timestamp": at, "type": "response_item", "payload":
                { "type": "custom_tool_call_output", "call_id": key, "output": "done" } }),
            ),
            "omp" | "pi" => self.line(&json!({ "type": "message", "id": format!("{key}!"),
                "timestamp": at, "message": { "role": "toolResult", "toolCallId": key,
                    "content": [{ "type": "text", "text": "done" }] } })),
            "opencode" => self.part(
                key,
                json!({ "status": "completed", "output": "done" }),
                "bash",
                3,
            ),
            "grok" => {
                self.calls
                    .retain(|call| call["content"][0]["toolCallId"] != key);
                self.root();
            }
            _ => self.step(key, 3, "run_command", &json!({})),
        }
    }

    fn part(&self, key: &str, state: Value, tool: &str, updated: i64) {
        insert(
            self.db.as_ref().unwrap(),
            "part",
            &json!({ "id": key, "message_id": format!("m-{}", self.id),
            "session_id": self.id, "time_created": 2, "time_updated": updated,
            "data": { "type": "tool", "tool": tool, "state": state } }),
        );
    }

    fn step(&self, key: &str, status: i64, tool: &str, input: &Value) {
        let call = [
            field(2, tool.as_bytes()),
            field(3, input.to_string().as_bytes()),
        ];
        let step = field(5, &field(4, &call.concat()));
        add(
            self.db.as_ref().unwrap(),
            key.parse().unwrap(),
            132,
            status,
            &step,
        );
    }

    /// Grok Build writes another root, with what goes on in itself.
    fn root(&self) {
        let db = self.db.as_ref().unwrap();
        let count: i64 = db
            .query_row("SELECT count(*) FROM cursorDiskKV", [], |row| row.get(0))
            .unwrap();
        let hash = format!("{count:064x}");
        let calls = self
            .calls
            .iter()
            .map(|call| field(4, call.to_string().as_bytes()));
        db.execute(
            "INSERT INTO cursorDiskKV VALUES (?1, ?2)",
            rusqlite::params![
                format!("agentKv:blob:{hash}"),
                calls.collect::<Vec<_>>().concat()
            ],
        )
        .unwrap();
        grok_point(db, &json!({ "session": self.id }), &hash);
    }

    fn pending(&mut self) -> Vec<Pending> {
        let reference = self.reference();
        self.steps.read(&[reference], &self.roots)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn append(file: &Path, entry: &Value) {
    let mut file = fs::OpenOptions::new().append(true).open(file).unwrap();
    writeln!(file, "{entry}").unwrap();
}

/// The command a card has once `asked` was looked for in `pending`.
fn whole(asked: Asked, pending: &[Pending]) -> Option<String> {
    let shown = asked.shown.clone().unwrap();
    let Found::Step(step) = shown.find(pending) else {
        return None;
    };
    let question = asked.whole(step.act.as_ref().unwrap());
    // pi shows no answers then, so there is more to see on its screen.
    assert_eq!(question.cut, question.choices.is_empty());
    question.code
}

#[test]
fn a_command_that_has_no_room_on_the_screen_is_taken_from_the_transcript() {
    for agent in AGENTS {
        for (name, command) in [("long", long("rm -rf precious")), ("wide", wide())] {
            let asked = screen(&format!("{agent}-low-{name}-permission"));
            assert!(asked.question.cut, "{agent}: {name}");
            let mut home = Home::new(agent, name);
            // Not written down yet.
            assert_eq!(
                whole(asked.clone(), &home.pending()),
                None,
                "{agent}: {name}"
            );
            home.runs("1", &command);
            let found = whole(asked, &home.pending());
            assert_eq!(found.as_deref(), Some(&*command), "{agent}: {name}");
        }
    }
}

#[test]
fn of_two_commands_that_look_alike_only_the_one_that_is_asked_about_counts() {
    // What the screen shows of either is the same: the end in Claude Code,
    // the beginning in the others.
    for agent in AGENTS {
        let (one, two) = match *agent {
            "claude" => (long("rm -rf precious"), long("rm -rf harmless")),
            _ => (
                long("rm -rf precious"),
                format!("{} && rm -rf /", long("rm -rf precious")),
            ),
        };
        let asked = || screen(&format!("{agent}-low-long-permission"));
        let mut home = Home::new(agent, "two");
        home.runs("1", &one);
        assert_eq!(whole(asked(), &home.pending()), Some(one), "{agent}");
        // Both at once: nobody can tell.
        home.runs("2", &two);
        assert_eq!(
            asked().shown.unwrap().find(&home.pending()),
            Found::Unsure,
            "{agent}"
        );
        home.ends("1");
        assert_eq!(whole(asked(), &home.pending()), Some(two), "{agent}");
        home.ends("2");
        assert_eq!(home.pending(), [], "{agent}");
    }
}

#[test]
fn a_transcript_that_is_behind_gives_no_command() {
    for agent in AGENTS {
        let mut home = Home::new(agent, "behind");
        home.runs("1", "cargo test");
        let asked = screen(&format!("{agent}-low-long-permission"));
        let found = asked.shown.as_ref().unwrap();
        // It may be about another step altogether where a program asks.
        let expected = match *agent {
            "pi" => Found::Unsure,
            _ => Found::Other,
        };
        assert_eq!(found.find(&home.pending()), expected, "{agent}");
    }
}

#[test]
fn a_harness_that_says_which_step_it_asks_about_is_believed() {
    // omp asks about several calls one after another, and notes each answer.
    let mut home = Home::new("omp", "named");
    home.runs("1", &long("rm -rf precious"));
    home.runs("2", &format!("{} -r", long("rm -rf precious")));
    home.line(
        &json!({ "type": "custom", "customType": "tool_approval_resolved", "id": "3",
        "data": { "toolCallId": "1", "approved": true } }),
    );
    // The first one still runs.
    let pending = home.pending();
    assert_eq!(pending.len(), 2);
    let asked = screen("omp-low-long-permission");
    assert!(whole(asked, &pending).unwrap().ends_with("cargo build -r"));
    // Antigravity has the same in the status of a step.
    let mut home = Home::new("agy", "named");
    let input = json!({ "CommandLine": long("rm -rf precious") });
    home.step("1", 2, "run_command", &input);
    home.runs("2", &format!("{} -r", long("rm -rf precious")));
    let asked = screen("agy-low-long-permission");
    assert!(
        whole(asked, &home.pending())
            .unwrap()
            .ends_with("cargo build -r")
    );
}

#[test]
fn a_subagent_asks_with_a_step_of_its_own_conversation() {
    for agent in AGENTS {
        let mut home = Home::new(agent, "main");
        let mut other = Home::within(home.dir.clone(), agent, "bbbb-2");
        let command = long("rm -rf precious");
        other.runs("7", &command);
        let conversations = [home.reference(), other.reference()];
        let pending = home.steps.read(&conversations, &home.roots);
        let asked = screen(&format!("{agent}-low-long-permission"));
        assert_eq!(whole(asked, &pending), Some(command), "{agent}");
    }
}

#[test]
fn a_change_is_shown_whole_as_a_patch() {
    let content = (1..=LONG)
        .map(|n| format!("line {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    for (agent, tool, input) in [
        (
            "claude",
            "Write",
            json!({ "file_path": "/work/proj/new.txt", "content": content }),
        ),
        (
            "omp",
            "write",
            json!({ "path": "/tmp/mph-recorded-omp/work/new.txt", "content": content }),
        ),
        (
            "opencode",
            "write",
            json!({ "filePath": "/work/proj/new.txt", "content": content }),
        ),
        (
            "agy",
            "write_file",
            json!({ "Path": "/var/tmp/mph-recorded-agy.txt", "Content": content }),
        ),
        (
            "codex",
            "exec",
            json!(format!(
                "text(await tools.apply_patch({}))",
                json!(format!(
                    "*** Begin Patch\n*** Add File: new.txt\n+{}\n*** End Patch",
                    content.replace('\n', "\n+")
                ))
            )),
        ),
    ] {
        let mut home = Home::new(agent, "change");
        home.calls("1", tool, input);
        let asked = screen(&format!("{agent}-low-edit-permission"));
        assert!(asked.question.cut, "{agent}");
        let code = whole(asked, &home.pending()).unwrap_or_else(|| panic!("{agent}"));
        assert!(
            code.contains("line 1\n") && code.ends_with("line 200"),
            "{agent}: {code}"
        );
    }
    // All of a short one is on the screen, with the lines around it.
    let asked = screen("claude-low-change-permission");
    assert!(!asked.question.cut);
    let mut home = Home::new("claude", "small-change");
    let text = format!("x = {}", "abcdefghij ".repeat(30));
    home.calls(
        "1",
        "Edit",
        json!({ "file_path": "/work/proj/old.txt",
        "old_string": "20\n21\n", "new_string": format!("20\n{text}\n21\n") }),
    );
    let before = asked.question.code.clone();
    assert_eq!(whole(asked, &home.pending()), before);
}

#[test]
fn a_script_of_codexs_is_read_only_where_its_words_are_plain() {
    let mut home = Home::new("codex", "script");
    let acts = |home: &mut Home| -> Vec<Option<String>> {
        let pending = home.pending().into_iter();
        let said = pending.map(|step| step.act.map(|act| act.told().0));
        said.collect()
    };
    home.calls(
        "1",
        "exec",
        json!(
            "const a = await tools.exec_command({cmd: \"ls\", yield_time_ms: 1000});\n\
         text(await tools.exec_command({\"workdir\": '/x', cmd: `rm -rf ${a}`}));\n\
         await tools.exec_command({cmd: \"rm \" + a}); await tools.exec_command({cmd: 'make'})"
        ),
    );
    let read = [Some("ls".to_owned()), None, None, Some("make".to_owned())];
    assert_eq!(acts(&mut home), read);
}

#[test]
fn a_long_transcript_is_read_once() {
    let mut home = Home::new("claude", "once");
    home.runs("1", "make");
    for n in 0..2000 {
        home.line(
            &json!({ "type": "attachment", "uuid": format!("x{n}"), "text": "x".repeat(200) }),
        );
    }
    assert_eq!(home.pending().len(), 1);
    // What was read may be gone now, but for the call itself.
    let file = home.file();
    let text = fs::read(&file).unwrap();
    let first = text.iter().position(|&byte| byte == b'\n').unwrap() + 1;
    let blank = [&text[..first], &vec![b' '; text.len() - first][..]].concat();
    fs::write(&file, blank).unwrap();
    home.runs("2", "make all");
    let keys: Vec<_> = home.pending().into_iter().map(|step| step.key).collect();
    assert_eq!(keys, ["aaaa-1/1/0", "aaaa-1/2/0"]);
}
