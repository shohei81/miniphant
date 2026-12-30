//! What `mph` sends for each command about a session and prints of the
//! answer, against a hub with a shell, a waiting agent and a working one.

mod common;

use std::sync::{Arc, Mutex};

use common::{Home, Step, start_fake_hub, welcome};
use std::sync::atomic::{AtomicUsize, Ordering};

use mphant_protocol::{
    AgentCommand, Command, EngineUsage, FileBody, FileDiff, FileEntry, FileKind, Hunk, NewSession,
    NewWorktree, Page, Request, ServerMessage, Session, UsageAccount, UsageReading, UsageSpent,
    UsageSum, UsageWindow,
};
use serde_json::{Value, json};

fn sessions() -> Vec<Session> {
    serde_json::from_value(json!([
        { "id": "1", "name": "api", "pinned": true, "status": "idle", "cwd": "/src/api" },
        { "id": "3", "agent": "claude", "name": "web", "status": "blocked",
          "title": "fix tests", "cwd": "/src/web", "repo": "web", "branch": "main",
          "worktree": true, "subagents": 2, "model": "opus", "effort": "high",
          "context": { "tokens": 84_000, "window": 200_000, "compact": "/compact" } },
        { "id": "4", "agent": "codex", "name": "docs", "status": "blocked" },
    ]))
    .unwrap()
}

fn greeting() -> Vec<Step> {
    let sessions = ServerMessage::Sessions {
        machine: "testbox".into(),
        sessions: sessions(),
    };
    vec![welcome(), Step::send(&sessions)]
}

/// What the waiting agent's terminal shows.
const SCREEN: &str = "Edit src/lib.rs?\n  1. Yes\n  2. No\n\n";

fn answer(Request { id, command, .. }: Request) -> Vec<Step> {
    let failed = |message: &str| ServerMessage::Failed {
        id,
        message: message.into(),
        why: None,
    };
    let answer = match command {
        Command::Read { session, .. } if session == "3" => ServerMessage::Text {
            id,
            text: SCREEN.into(),
        },
        Command::Read { .. } => failed("the session ended"),
        Command::NewSession(NewSession { text, .. }) => ServerMessage::SessionOpened {
            id,
            session: "5".into(),
            unsent: text.map(|_| "it asks something first".into()),
            unsent_why: None,
        },
        Command::Conversations { .. } => ServerMessage::Conversations {
            id,
            conversations: serde_json::from_value(json!([
                { "agent": "codex", "id": "b-2", "title": "Fix the parser",
                  "cwd": "/src/parser", "used_at": 1_700_000_000, "session": "4" },
                { "agent": "omp", "id": "a-1", "title": "Fix the login",
                  "cwd": "/src/web", "used_at": 1_600_000_000 },
            ]))
            .unwrap(),
        },
        Command::FindConversations { query, .. } => {
            let one = |id: &str, role: &str, messages: u32| {
                json!({
                    "conversation": { "agent": "omp", "id": id, "title": "Fix the login",
                                      "cwd": "/src/web", "used_at": 1_600_000_000 },
                    "text": format!("  Here is {query}."), "role": role, "messages": messages,
                })
            };
            let found = json!([one("a-1", "user", 3), one("a-2", "agent", 1)]);
            let nothing = query == "nothing";
            ServerMessage::FoundConversations {
                id,
                found: match nothing {
                    true => vec![],
                    false => serde_json::from_value(found).unwrap(),
                },
                truncated: !nothing,
            }
        }
        Command::Pages { session, .. } => {
            let page = |port, title: Option<&str>, session: Option<&str>| Page {
                port,
                https: port == 8443,
                title: title.map(str::to_owned),
                program: "vite".into(),
                session: session.map(str::to_owned),
                silent: false,
            };
            let mut pages = vec![
                page(5173, Some("My shop"), Some("3")),
                page(8443, None, None),
                page(
                    9000,
                    Some("Good\u{1b}]52;c;ZXZpbA==\u{7} \u{202e}page"),
                    Some("4"),
                ),
            ];
            pages.retain(|page| session.is_none() || page.session == session);
            ServerMessage::Pages { id, pages }
        }
        Command::Subagents { session } if session == "4" => ServerMessage::Subagents {
            id,
            session,
            subagents: vec![],
        },
        Command::Subagents { session } => ServerMessage::Subagents {
            id,
            session,
            subagents: serde_json::from_value(json!([
                { "id": "b", "title": "Count", "status": "failed", "started_at": 1_600_000_000,
                  "ended_at": 1_600_000_100, "parent": "a1", "chat": true },
                { "id": "a1", "title": "Look at the parser", "role": "Explore",
                  "status": "working", "chat": true,
                  "step": { "kind": "run", "title": "Bash", "target": "wc -l" } },
            ]))
            .unwrap(),
        },
        Command::StartOptions => {
            // Every other answer is a first one, before the agents were heard.
            static ASKED: AtomicUsize = AtomicUsize::new(0);
            let more = ASKED.fetch_add(1, Ordering::Relaxed).is_multiple_of(2);
            let mut harnesses = json!([
                { "name": "claude", "title": "Claude Code", "installed": true },
                { "name": "grok", "title": "Grok Build", "installed": false },
            ]);
            if !more {
                harnesses[0] = json!({
                    "name": "claude", "title": "Claude Code", "installed": true,
                    "version": "2.1.358",
                    "account": { "state": "signed_in", "with": "Claude Max" },
                    "models": [
                        { "id": "opus", "title": "Opus 5.6", "efforts": ["low", "high"] },
                        { "id": "haiku", "title": "Haiku 5.5" },
                    ],
                    "default_model": "opus",
                    "default_effort": "high",
                });
            }
            ServerMessage::StartOptions {
                id,
                home: "/home/me".into(),
                harnesses: serde_json::from_value(harnesses).unwrap(),
                folders: vec![],
                more,
            }
        }
        Command::AgentCommands { session } => {
            let command = |name: &str, detail: &str| AgentCommand {
                name: name.into(),
                detail: detail.into(),
            };
            let commands = match session.as_str() {
                "3" => vec![
                    command("/clear", "Start over"),
                    command("/a-command-whose-name-is-very-long", "Lines up with none"),
                    command("/model", "Set the model"),
                    command("/x", ""),
                ],
                _ => vec![],
            };
            ServerMessage::AgentCommands {
                id,
                session,
                commands,
            }
        }
        Command::Files { path, .. } if path.is_empty() => ServerMessage::Files {
            id,
            path,
            entries: vec![
                FileEntry {
                    name: "src".into(),
                    kind: FileKind::Folder,
                    size: None,
                },
                FileEntry {
                    name: "a.txt".into(),
                    kind: FileKind::File,
                    size: Some(3),
                },
            ],
            truncated: false,
        },
        Command::Files { .. } => failed("not a folder"),
        Command::ReadFile { path, .. } if path == "a.txt" => ServerMessage::FileText {
            id,
            path,
            size: 3,
            body: FileBody::Text {
                text: "hi\n".into(),
            },
        },
        Command::ReadFile { path, .. } if path == "logo.png" => ServerMessage::FileText {
            id,
            path,
            size: 9,
            body: FileBody::Binary,
        },
        Command::ReadFile { .. } => failed("no such file"),
        Command::Diff { .. } => ServerMessage::Diff {
            id,
            files: vec![FileDiff {
                path: "a.txt".into(),
                old_path: None,
                added: 1,
                removed: 0,
                binary: false,
                too_large: false,
                hunks: vec![Hunk {
                    old_start: 0,
                    new_start: 1,
                    context: String::new(),
                    lines: vec!["+hi".into()],
                }],
            }],
            turns: vec![],
        },
        Command::Usage { .. } => ServerMessage::Usage {
            id,
            engines: vec![EngineUsage {
                engine: "claude".into(),
                as_of: 1_700_000_000,
                windows: vec![UsageWindow {
                    minutes: 300,
                    models: None,
                    used_percent: 42,
                    resets_at: Some(1_700_003_600),
                }],
            }],
            readings: vec![
                UsageReading {
                    harness: "claude".into(),
                    provider: "anthropic".into(),
                    account: ann(),
                    as_of: 1_700_000_000,
                    windows: vec![],
                    extra: vec![],
                },
                UsageReading {
                    harness: "omp".into(),
                    provider: "anthropic".into(),
                    account: ann(),
                    as_of: 1_700_000_060,
                    windows: vec![UsageWindow {
                        minutes: 300,
                        models: None,
                        used_percent: 45,
                        resets_at: Some(4_000_000_000),
                    }],
                    extra: vec![],
                },
            ],
            spent: vec![UsageSpent {
                harness: "omp".into(),
                provider: "deepseek".into(),
                today: UsageSum::default(),
                month: UsageSum {
                    cost: Some(1_500_000),
                    tokens: 900,
                    unpriced: 0,
                },
            }],
        },
        Command::Notify {
            title,
            body,
            session,
        } => {
            let notice = |id, session| {
                Step::send(&ServerMessage::Notice {
                    id,
                    session,
                    title: title.trim().into(),
                    body: body.clone(),
                    returned: None,
                })
            };
            // Another device's notice with the same words comes first, and
            // this one's only after the answer.
            return vec![
                notice(7, None),
                Step::send(&ServerMessage::Done {
                    id,
                    notice: Some(8),
                }),
                notice(8, session),
            ];
        }
        _ => ServerMessage::Done { id, notice: None },
    };
    vec![Step::send(&answer)]
}

/// Starts the hub; the commands it gets are kept.
async fn start(test: &str) -> (Home, Arc<Mutex<Vec<Command>>>) {
    let home = Home::new("sessions", test);
    let got = Arc::new(Mutex::new(Vec::new()));
    let heard = got.clone();
    start_fake_hub(&home, greeting, move |request| {
        heard.lock().unwrap().push(request.command.clone());
        answer(request)
    })
    .await;
    (home, got)
}

fn last(got: &Mutex<Vec<Command>>) -> Command {
    got.lock().unwrap().pop().expect("the hub got no command")
}

#[tokio::test(flavor = "multi_thread")]
async fn listings_print_every_session_and_the_waiting_ones() {
    let (home, _) = start("lists").await;
    assert_eq!(
        home.ok(&["sessions"]),
        "testbox\n  \
         1 [idle] shell (api, pinned)\n  \
         3 [blocked] claude (web) main  fix tests\n  \
         4 [blocked] codex (docs)\n"
    );
    assert_eq!(
        home.ok(&["status"]),
        "testbox: 3 sessions, 2 wait for an answer: `mph inbox`\n  \
         3 claude (web)\n  4 codex (docs)\n"
    );

    let listed = home.json(&["sessions", "--json"]);
    let shell = json!({
        "session": "1", "agent": null, "name": "api", "pinned": true, "title": null,
        "status": "idle", "cwd": "/src/api", "repo": null, "branch": null, "worktree": false,
        "subagents": 0, "context": null,
    });
    let web = json!({
        "session": "3", "agent": "claude", "name": "web", "pinned": false,
        "title": "fix tests", "status": "blocked", "cwd": "/src/web", "repo": "web",
        "branch": "main", "worktree": true, "subagents": 2,
        "context": {
            "tokens": 84_000, "window": 200_000, "percent": 42, "compact": "/compact",
        },
    });
    assert_eq!(listed["machine"], "testbox");
    assert_eq!(listed["sessions"][0], shell);
    assert_eq!(listed["sessions"][1], web);
    assert_eq!(home.json(&["status", "--json"])["waiting"][0], web);

    // A screen is the session with the end of its terminal, or why not.
    let mut screen = web;
    screen["screen"] = json!(SCREEN.trim_end());
    screen["error"] = Value::Null;
    assert_eq!(home.json(&["read", "3", "--json"]), screen);
    let inbox = home.json(&["inbox", "--json"]);
    assert_eq!(inbox["waiting"][0], screen);
    assert_eq!(inbox["waiting"][1]["screen"], Value::Null);
    assert_eq!(inbox["waiting"][1]["error"], "the session ended");
    let text = home.ok(&["inbox"]);
    assert!(
        text.contains("── 3 · claude (web) ──\nEdit src/lib.rs?"),
        "{text}"
    );
    assert!(text.contains("(cannot read: the session ended)"), "{text}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_earlier_conversation_is_listed_and_gone_on_with() {
    let (home, got) = start("history").await;
    let shown = home.ok(&["history"]);
    let lines: Vec<&str> = shown.lines().collect();
    assert!(
        lines[0].ends_with("codex  b-2  Fix the parser (/src/parser), open in session 4"),
        "{shown}"
    );
    assert!(lines[1].ends_with("omp    a-1  Fix the login (/src/web)"));
    let kept = home.json(&["history", "--json"]);
    assert_eq!(kept["conversations"][0]["session"], "4");
    assert_eq!(kept["conversations"][1]["session"], Value::Null);
    assert_eq!(kept["conversations"][1]["used_at"], 1_600_000_000);

    let resumed = |vim| {
        Command::NewSession(NewSession {
            cwd: "/src/web".into(),
            harness: Some("omp".into()),
            vim,
            resume: Some("a-1".into()),
            ..NewSession::default()
        })
    };
    assert_eq!(home.ok(&["new", "--resume", "a-1"]), "5\n");
    assert_eq!(last(&got), resumed(true));
    home.ok(&["new", "omp", "/src/web", "--resume", "a-1", "--no-vim"]);
    assert_eq!(last(&got), resumed(false));
    for (args, why) in [
        (
            &["new", "--resume", "c-3"][..],
            "mph: no conversation `c-3`; see `mph history`\n",
        ),
        (
            &["new", "claude", "--resume", "a-1"],
            "mph: claude has no conversation `a-1`; see `mph history`\n",
        ),
        (
            &["new", "omp", "/src", "--resume", "a-1"],
            "mph: this conversation goes on in /src/web\n",
        ),
    ] {
        let out = home.mph(args);
        assert_eq!(out.status.code(), Some(1));
        assert_eq!(String::from_utf8_lossy(&out.stderr), why);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_agents_an_agent_started_are_listed() {
    let (home, _) = start("subagents").await;
    let shown = home.ok(&["subagents", "3"]);
    let lines: Vec<&str> = shown.lines().collect();
    assert!(
        lines[0].ends_with("d  failed   b   Count, for a1"),
        "{shown}"
    );
    let working = "      working  a1  Look at the parser (Explore) · Bash: wc -l";
    assert_eq!(lines[1], working);
    let listed = home.json(&["subagents", "--json", "3"]);
    let one = &listed["subagents"][1];
    assert_eq!(
        (&one["status"], &one["role"]),
        (&json!("working"), &json!("Explore"))
    );
    assert_eq!(
        (&one["step"]["target"], &one["ended_at"]),
        (&json!("wc -l"), &Value::Null)
    );
    assert_eq!(listed["subagents"][0]["parent"], "a1");
    assert_eq!(
        home.ok(&["subagents", "4"]),
        "The agent started no others in this conversation.\n"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_pages_of_a_machine_are_listed() {
    let (home, got) = start("pages").await;
    let shop = "http://localhost:5173/  My shop (vite, session 3)\n";
    let other = "https://localhost:8443/  no title (vite)\n";
    // What a page calls itself says nothing to the terminal.
    let evil = "http://localhost:9000/  Good]52;c;ZXZpbA== page (vite, session 4)\n";
    assert_eq!(home.ok(&["pages"]), format!("{shop}{other}{evil}"));
    assert_eq!(home.ok(&["pages", "3"]), shop);
    let session = Some("3".to_owned());
    let known = false;
    assert_eq!(last(&got), Command::Pages { session, known });
    assert_eq!(home.ok(&["pages", "1"]), "Nothing serves a page there.\n");
    let listed = home.json(&["pages", "--json", "3"]);
    let page = json!({ "address": "http://localhost:5173/", "port": 5173,
                       "title": "My shop", "program": "vite", "session": "3" });
    assert_eq!(listed, json!({ "pages": [page] }));
    assert!(home.failed(&["pages", "9"]).contains("no session `9`"));
}

#[tokio::test(flavor = "multi_thread")]
async fn earlier_conversations_are_found_by_what_was_said() {
    let (home, got) = start("found").await;
    let shown = home.ok(&["history", "the", "login page"]);
    let find = |query: &str, limit| Command::FindConversations {
        query: query.into(),
        limit,
    };
    assert_eq!(last(&got), find("the login page", 50));
    let lines: Vec<&str> = shown.lines().collect();
    assert!(
        lines[0].ends_with("omp  a-1  Fix the login (/src/web)"),
        "{shown}"
    );
    assert_eq!(lines[1], "      you: Here is the login page. (3 messages)");
    assert_eq!(lines[3], "      omp: Here is the login page.");
    assert_eq!(lines[4], "There may be more.");
    assert_eq!(
        home.ok(&["history", "nothing"]),
        "Nobody said that in a conversation an agent kept.\n"
    );

    let found = home.json(&["history", "--json", "login"]);
    assert_eq!(last(&got), find("login", 500));
    assert_eq!(found["truncated"], true);
    let one = &found["conversations"][0];
    assert_eq!((&one["id"], &one["role"]), (&json!("a-1"), &json!("user")));
    assert_eq!(
        (&one["text"], &one["messages"]),
        (&json!("  Here is login."), &json!(3))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_session_starts_here_and_prints_its_number() {
    let (home, got) = start("new").await;
    let here = std::fs::canonicalize(".").unwrap();
    let here = here.to_str().unwrap();
    let new = |cwd: &str, harness: Option<&str>, vim| {
        Command::NewSession(NewSession {
            cwd: cwd.into(),
            harness: harness.map(str::to_owned),
            vim,
            ..NewSession::default()
        })
    };

    // A shell has no text field to give a Vim mode.
    assert_eq!(home.ok(&["new"]), "5\n");
    assert_eq!(last(&got), new(here, None, false));
    home.ok(&["new", "claude"]);
    assert_eq!(last(&got), new(here, Some("claude"), true));
    home.ok(&["new", "codex", "src", "--no-vim"]);
    assert_eq!(
        last(&got),
        new(&format!("{here}/src"), Some("codex"), false)
    );
    home.ok(&["new", "claude", "--model", "opus", "--effort", "high"]);
    let sent = last(&got);
    assert!(
        matches!(&sent, Command::NewSession(NewSession { model: Some(model), effort: Some(effort), .. })
            if model == "opus" && effort == "high"),
        "{sent:?}"
    );
    home.ok(&["new", "~/web"]);
    assert_eq!(last(&got), new("~/web", None, false));
    for (option, branch) in [("--worktree", None), ("--worktree=fix/it", Some("fix/it"))] {
        home.ok(&["new", option, "~/web"]);
        let branch = branch.map(str::to_owned);
        let apart = NewSession {
            cwd: "~/web".into(),
            worktree: Some(NewWorktree {
                branch,
                ..NewWorktree::default()
            }),
            ..NewSession::default()
        };
        assert_eq!(last(&got), Command::NewSession(apart));
    }
    assert_eq!(home.mph(&["new", "--worktree="]).status.code(), Some(2));

    // It is open, so its number is printed even when the text was not sent.
    let out = home.mph(&["new", "claude", "--text", "fix it"]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"5\n");
    let said = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        said,
        "mph: the text was not sent: it asks something first\n"
    );
    let sent = last(&got);
    assert!(
        matches!(&sent, Command::NewSession(NewSession { text: Some(text), .. }) if text == "fix it"),
        "{sent:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn commands_name_the_session_they_are_for() {
    let (home, got) = start("commands").await;
    let session = || "3".to_owned();
    for (args, command) in [
        (
            &["close", "3"][..],
            Command::CloseSession {
                session: session(),
                remove_worktree: false,
            },
        ),
        (
            &["close", "3", "--remove-worktree"],
            Command::CloseSession {
                session: session(),
                remove_worktree: true,
            },
        ),
        (&["stop", "3"], Command::Stop { session: session() }),
        (
            &["rename", "3", "big", "fix"],
            Command::RenameSession {
                session: session(),
                name: Some("big fix".into()),
            },
        ),
        (
            &["rename", "3"],
            Command::RenameSession {
                session: session(),
                name: None,
            },
        ),
        (
            &["pin", "3"],
            Command::PinSession {
                session: session(),
                on: true,
            },
        ),
        (
            &["unpin", "3"],
            Command::PinSession {
                session: session(),
                on: false,
            },
        ),
        (
            &["prompt", "3", "run", "the tests"],
            Command::Prompt {
                session: session(),
                text: "run the tests".into(),
                key: None,
            },
        ),
        (
            &["keys", "3", "esc", "1"],
            Command::Keys {
                session: session(),
                keys: vec!["esc".into(), "1".into()],
            },
        ),
    ] {
        assert_eq!(home.ok(args), "", "{args:?}");
        assert_eq!(last(&got), command, "{args:?}");
    }
    let said = home.failed(&["close", "9"]);
    assert_eq!(said, "mph: no session `9`; see `mph sessions`\n");
    assert!(got.lock().unwrap().is_empty(), "nothing was closed");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agents_commands_are_listed_in_its_own_order() {
    let (home, _) = start("agent-commands").await;
    assert_eq!(
        home.ok(&["commands", "3"]),
        "/clear  Start over\n\
         /a-command-whose-name-is-very-long  Lines up with none\n\
         /model  Set the model\n\
         /x\n"
    );
    let listed = home.json(&["commands", "3", "--json"]);
    assert_eq!(
        listed["commands"][0],
        json!({ "name": "/clear", "detail": "Start over" })
    );
    assert_eq!(listed["commands"][3], json!({ "name": "/x", "detail": "" }));
    // A shell has none, which is no failure.
    assert_eq!(home.ok(&["commands", "1"]), "0 commands\n");
    assert_eq!(
        home.json(&["commands", "1", "--json"]),
        json!({ "commands": [] })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn model_prints_what_an_agent_uses_or_changes_it() {
    let (home, got) = start("model").await;
    assert_eq!(home.ok(&["model", "3"]), "opus with effort high\n");
    assert_eq!(home.ok(&["model", "4"]), "Its model is not known.\n");
    assert_eq!(home.ok(&["model", "1"]), "A shell has no model.\n");
    assert_eq!(
        home.json(&["model", "3", "--json"]),
        json!({ "session": "3", "model": "opus", "effort": "high" })
    );
    assert!(got.lock().unwrap().is_empty(), "nothing was changed");
    for (args, model, effort) in [
        (&["model", "3", "haiku"][..], Some("haiku"), None),
        (&["model", "3", "--effort", "low"], None, Some("low")),
        (
            &["model", "3", "opus", "--effort", "low"],
            Some("opus"),
            Some("low"),
        ),
    ] {
        assert_eq!(home.ok(args), "", "{args:?}");
        let sent = Command::SetModel {
            session: "3".into(),
            model: model.map(str::to_owned),
            effort: effort.map(str::to_owned),
        };
        assert_eq!(last(&got), sent, "{args:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn files_lists_a_folder_or_prints_a_file_and_diff_a_patch() {
    let (home, got) = start("files").await;
    assert_eq!(home.ok(&["files", "3"]), "src/\na.txt\n");
    assert_eq!(home.ok(&["files", "3", "a.txt"]), "hi\n");
    assert_eq!(
        home.json(&["files", "3", "--json"]),
        json!({ "path": "", "truncated": false, "entries": [
            { "name": "src", "kind": "folder", "size": null },
            { "name": "a.txt", "kind": "file", "size": 3 },
        ]})
    );
    assert_eq!(
        home.json(&["files", "3", "a.txt", "--json"]),
        json!({ "path": "a.txt", "size": 3, "text": "hi\n" })
    );
    assert_eq!(home.failed(&["files", "3", "gone"]), "mph: no such file\n");
    assert_eq!(
        home.failed(&["files", "3", "logo.png"]),
        "mph: logo.png is not a text file\n"
    );

    assert_eq!(
        home.ok(&["diff", "3", "2"]),
        "diff --git a/a.txt b/a.txt\n--- /dev/null\n+++ b/a.txt\n@@ -0,0 +1,1 @@\n+hi\n"
    );
    assert_eq!(
        last(&got),
        Command::Diff {
            session: "3".into(),
            turn: Some(2),
        }
    );
    let diff = home.json(&["diff", "3", "--json"]);
    assert_eq!(diff["files"][0]["path"], "a.txt");
    assert_eq!(diff["files"][0]["hunks"][0]["lines"], json!(["+hi"]));
}

#[tokio::test(flavor = "multi_thread")]
async fn agents_are_listed_once_all_were_heard() {
    let (home, _) = start("agents").await;
    assert_eq!(
        home.ok(&["agents"]),
        "claude  Claude Code 2.1.358, signed in: Claude Max\n  \
         uses opus with effort high unless told otherwise\n  \
         opus   Opus 5.6   low high\n  \
         haiku  Haiku 5.5\n\
         grok  Grok Build, not installed\n"
    );
    let agents = home.json(&["agents", "claude", "--json"]);
    assert_eq!(agents["agents"][0]["signed_in"], true);
    assert_eq!(
        agents["agents"][0]["models"][0]["efforts"],
        json!(["low", "high"])
    );
    assert_eq!(agents["agents"][1], Value::Null);
    let out = home.mph(&["agents", "clod"]);
    assert_eq!(out.status.code(), Some(1));
}

fn ann() -> Option<UsageAccount> {
    Some(UsageAccount {
        user: Some("ann".into()),
        org: Some("home".into()),
        name: Some("ann@example.com".into()),
        plan: Some("Max 5x".into()),
        ..UsageAccount::default()
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn usage_prints_what_is_left_of_each_account() {
    let (home, _) = start("usage").await;
    let text = home.ok(&["usage"]);
    assert!(text.starts_with("Claude, Max 5x (as of Nov "), "{text}");
    assert!(
        text.contains(", by omp, claude)\n   55% left  5 hours, starts over "),
        "{text}"
    );
    assert!(
        text.ends_with(
            "DeepSeek API: 0 tokens today, $1.50 this month (from list prices, by omp)\n"
        ),
        "{text}"
    );
    assert_eq!(
        home.json(&["usage", "--json"]),
        json!({
            "usage": [{ "agent": "claude", "as_of": 1_700_000_000, "windows": [
                { "minutes": 300, "models": null, "used_percent": 42, "resets_at": 1_700_003_600 },
            ]}],
            "quotas": [{
                "provider": "anthropic", "name": "Claude", "account": null, "plan": "Max 5x",
                "as_of": 1_700_000_060,
                "windows": [{ "minutes": 300, "models": null, "left_percent": 55,
                    "resets_at": 4_000_000_000_u64, "as_of": 1_700_000_060 }],
                "extra": [],
                "seen": [{ "agent": "omp", "as_of": 1_700_000_060 },
                    { "agent": "claude", "as_of": 1_700_000_000 }],
            }],
            "spent": [{
                "provider": "deepseek", "name": "DeepSeek API",
                "today": { "cost": null, "tokens": 0, "unpriced": 0 },
                "month": { "cost": 1.5, "tokens": 900, "unpriced": 0 },
                "agents": ["omp"],
            }],
        })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_notice_is_about_the_session_it_is_sent_from() {
    let (home, got) = start("notify").await;
    let notify = |args: &[&str], session: Option<&str>| {
        let mut mph = home.command(args);
        if let Some(session) = session {
            mph.env("MPHANT_SESSION", session);
        }
        let out = home.finish(mph);
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let sent = |session: Option<&str>| Command::Notify {
        title: "Build".into(),
        body: "done in 4m".into(),
        session: session.map(str::to_owned),
    };
    assert_eq!(
        notify(&["notify", "Build", "done", "in", "4m"], Some("3")),
        ""
    );
    assert_eq!(last(&got), sent(Some("3")));
    notify(&["notify", "Build", "done in 4m"], None);
    assert_eq!(last(&got), sent(None));

    // Its own notice, not the other device's with the same words.
    let printed = notify(&["notify", "--json", "Build", "done in 4m"], Some("3"));
    assert_eq!(
        serde_json::from_str::<Value>(&printed).unwrap(),
        json!({ "notice": { "id": 8, "session": "3", "title": "Build", "body": "done in 4m" } })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn notices_prints_each_as_it_comes_until_the_hub_goes() {
    let home = Home::new("sessions", "notices");
    fn notices() -> Vec<Step> {
        let notice = |id, session: Option<&str>| {
            Step::send(&ServerMessage::Notice {
                id,
                session: session.map(str::to_owned),
                title: "Build".into(),
                body: "done".into(),
                returned: None,
            })
        };
        vec![
            welcome(),
            notice(1, Some("3")),
            notice(2, None),
            Step::Close("bye"),
        ]
    }
    start_fake_hub(&home, notices, |request| panic!("{request:?}")).await;
    let out = home.mph(&["notices"]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert_eq!(out.stdout, b"[3] Build: done\n[device] Build: done\n");
    let out = home.mph(&["notices", "--json"]);
    let lines: Vec<Value> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(
        lines,
        [
            json!({ "notice": { "id": 1, "session": "3", "title": "Build", "body": "done" } }),
            json!({ "notice": { "id": 2, "session": null, "title": "Build", "body": "done" } }),
        ]
    );
}
