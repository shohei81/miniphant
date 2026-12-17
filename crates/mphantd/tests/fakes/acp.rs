//! Harnesses speaking ACP on stdio.

use std::io::{BufRead, BufReader, Stdin, Write};
use std::process::{Child, ChildStdin, ChildStdout, Stdio};

use serde_json::{Value, json};

use super::json::{append, dumps, said, snapshot_ref};

fn send(message: &Value) {
    let mut stdout = std::io::stdout();
    stdout
        .write_all(format!("{}\n", dumps(message)).as_bytes())
        .unwrap();
    stdout.flush().unwrap();
}

/// The scripted harness of the hub's tests. It logs what it is asked into
/// the file named first and answers by keyword: "slow" waits to be
/// cancelled, "danger" asks for permission first, "jot" asks for approval
/// in a form, as omp does before it writes a file, "drift" leaves its mode,
/// and "refuse", "tiny", "fumble" and "explode" end the turn badly. Started
/// with the extra argument `locked` it wants the user to sign in first,
/// with `offline` it cannot reach its provider to open any session,
/// with `forgetful` it cannot load a session it had before, with `stubborn`
/// it refuses to change its mode, with `fickle` it changes it only once,
/// with `stalled` it never answers a request to load a session, and with
/// `stalled-new` it never answers a request to open a new one.
pub fn agent(args: &[String]) {
    let extra = &args[1..];
    Agent {
        log: args[0].clone(),
        stdin: BufReader::new(std::io::stdin()),
        mode_changes: match extra.first().map(String::as_str) {
            Some("stubborn") => 0,
            Some("fickle") => 1,
            _ => 99,
        },
        forgetful: extra == ["forgetful"],
        locked: extra == ["locked"],
        offline: extra == ["offline"],
        stalled: extra == ["stalled"],
        stalled_new: extra == ["stalled-new"],
    }
    .run();
}

struct Agent {
    log: String,
    stdin: BufReader<Stdin>,
    mode_changes: u32,
    forgetful: bool,
    locked: bool,
    offline: bool,
    stalled: bool,
    stalled_new: bool,
}

impl Agent {
    fn note(&self, parts: &[&str]) {
        append(&self.log, &dumps(&json!(parts)));
    }

    /// What a session is opened with, beside the log the tests count.
    fn opened(&self, method: &str, params: &Value) {
        let entry = json!({"method": method, "mcpServers": params.get("mcpServers"),
                           "_meta": params.get("_meta")});
        append(format!("{}.open", self.log), &dumps(&entry));
    }

    fn read(&mut self) -> Value {
        let mut line = String::new();
        if self.stdin.read_line(&mut line).unwrap() == 0 {
            std::process::exit(0);
        }
        serde_json::from_str(&line).unwrap()
    }

    fn set_mode(&mut self, message: &Value) {
        let params = &message["params"];
        let session = params["sessionId"].as_str().unwrap();
        self.note(&["mode", session, params["modeId"].as_str().unwrap()]);
        if self.mode_changes == 0 {
            send(&json!({"jsonrpc": "2.0", "id": message["id"],
                         "error": {"code": -32602, "message": "Invalid params", "data": "no such mode"}}));
            return;
        }
        self.mode_changes -= 1;
        update(
            session,
            json!({"sessionUpdate": "current_mode_update", "currentModeId": params["modeId"]}),
        );
        send(&json!({"jsonrpc": "2.0", "id": message["id"], "result": {}}));
    }

    fn run(mut self) {
        loop {
            let message = self.read();
            let method = message["method"].as_str().unwrap_or_default().to_owned();
            let params = message.get("params").cloned().unwrap_or(json!({}));
            let id = message["id"].clone();
            let reply =
                |result: Value| send(&json!({"jsonrpc": "2.0", "id": id, "result": result}));
            let error = |code: i64, text: &str| {
                send(&json!({"jsonrpc": "2.0", "id": id,
                             "error": {"code": code, "message": text}}))
            };
            match method.as_str() {
                "initialize" => {
                    // What it was offered, apart from the requests, for the
                    // conformance suite.
                    let offered = params
                        .get("clientCapabilities")
                        .cloned()
                        .unwrap_or(Value::Null);
                    std::fs::write(format!("{}.init", self.log), dumps(&offered)).unwrap();
                    reply(json!({"protocolVersion": 1,
                                 "agentCapabilities": {"loadSession": !self.forgetful}}));
                }
                "session/new" | "session/load" if self.locked => {
                    error(-32000, "Authentication required");
                }
                "session/new" | "session/load" if self.offline => {
                    error(-32603, "network connection lost");
                }
                "session/new" if self.stalled_new => {
                    self.note(&["stalled-new", params["cwd"].as_str().unwrap()]);
                }
                "session/new" => {
                    self.opened(&method, &params);
                    self.note(&["new", params["cwd"].as_str().unwrap()]);
                    reply(json!({"sessionId": "first-session", "modes": {
                        "currentModeId": "loose",
                        "availableModes": [{"id": "careful", "name": "Careful"},
                                           {"id": "loose", "name": "Loose"}]}}));
                }
                "session/set_mode" => self.set_mode(&message),
                "session/load" if self.stalled => {
                    self.note(&["stalled", params["sessionId"].as_str().unwrap()]);
                }
                "session/load" => {
                    self.opened(&method, &params);
                    let session = params["sessionId"].as_str().unwrap();
                    self.note(&["load", session]);
                    chunk(session, "an old message, replayed");
                    reply(json!({}));
                }
                "session/prompt" => self.prompt(&message, &params),
                _ => {}
            }
        }
    }

    fn prompt(&mut self, message: &Value, params: &Value) {
        let id = message["id"].clone();
        let reply = |result: Value| send(&json!({"jsonrpc": "2.0", "id": id, "result": result}));
        let error = |code: i64, text: &str| {
            send(&json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": text}}))
        };
        let session = params["sessionId"].as_str().unwrap();
        let texts: Vec<&str> = params["prompt"]
            .as_array()
            .unwrap()
            .iter()
            .map(|block| block["text"].as_str().unwrap())
            .collect();
        let mut noted = vec!["prompt"];
        noted.extend(&texts);
        self.note(&noted);
        // What it is told before the message is not the message.
        let said = said(texts.last().unwrap());
        if said.contains("slow") {
            chunk(session, "starting");
            while self.read()["method"] != "session/cancel" {}
            self.note(&["cancelled"]);
            reply(json!({"stopReason": "cancelled"}));
        } else if said.contains("refuse") {
            reply(json!({"stopReason": "refusal"}));
        } else if said.contains("signin") {
            error(-32000, "Authentication required");
        } else if said.contains("offline") {
            error(-32603, "Internal error: network unreachable");
        } else if said.contains("tiny") {
            chunk(session, "Once upon");
            reply(json!({"stopReason": "max_tokens"}));
        } else if said.contains("fumble") {
            update(
                session,
                json!({"sessionUpdate": "tool_call", "toolCallId": "t2",
                       "title": "open the door", "kind": "execute", "status": "pending"}),
            );
            update(
                session,
                json!({"sessionUpdate": "tool_call_update", "toolCallId": "t2", "status": "failed"}),
            );
            reply(json!({"stopReason": "end_turn"}));
        } else if said.contains("limit") {
            // claude-agent-acp says a usage limit as a message, then fails.
            let words = "You've hit your limit \u{b7} resets 5pm";
            chunk(session, words);
            error(-32603, &format!("Internal error: {words}"));
        } else if said.contains("explode") {
            send(&json!({"jsonrpc": "2.0", "id": id,
                         "error": {"code": -32603, "message": "internal error",
                                   "data": "token=abc123def456"}}));
        } else if said.contains("drift") {
            update(
                session,
                json!({"sessionUpdate": "current_mode_update", "currentModeId": "loose"}),
            );
            let asked = self.read();
            if asked["method"] == "session/set_mode" {
                self.set_mode(&asked);
            }
            chunk(session, "still here");
            reply(json!({"stopReason": "end_turn"}));
        } else if said.contains("jot") {
            update(
                session,
                json!({"sessionUpdate": "tool_call", "toolCallId": "t3",
                       "title": "write: notes.txt", "kind": "edit", "status": "pending",
                       "rawInput": {"path": "notes.txt", "content": "hi"}}),
            );
            // A form that asks the user something else comes first.
            send(
                &json!({"jsonrpc": "2.0", "id": 901, "method": "elicitation/create",
                         "params": {"mode": "form", "sessionId": session, "message": "Which file?",
                                    "requestedSchema": {"type": "object", "properties": {
                                        "value": {"type": "string",
                                                  "enum": ["notes.txt", "todo.txt"]}}}}}),
            );
            let answered = self.read();
            self.note(&["question", answered["result"]["action"].as_str().unwrap()]);
            send(
                &json!({"jsonrpc": "2.0", "id": 902, "method": "elicitation/create",
                         "params": {"mode": "form", "sessionId": session,
                                    "message": "Allow tool: write\nPath: notes.txt\nContent:\nhi",
                                    "requestedSchema": {"type": "object", "properties": {"value": {
                                        "type": "string",
                                        "enum": ["Approve", "Approve write for this session", "Deny"]}},
                                        "required": ["value"]}}}),
            );
            let answer = self.read();
            let allowed = answer["result"]["content"]["value"] == "Approve";
            if allowed {
                std::fs::write("notes.txt", "hi").unwrap();
            }
            update(
                session,
                json!({"sessionUpdate": "tool_call_update", "toolCallId": "t3",
                       "status": if allowed { "completed" } else { "failed" }}),
            );
            chunk(session, if allowed { "written" } else { "not written" });
            reply(json!({"stopReason": "end_turn"}));
        } else if said.contains("danger") {
            update(
                session,
                json!({"sessionUpdate": "tool_call", "toolCallId": "t1",
                       "title": "rm -rf build", "kind": "execute", "status": "pending",
                       "rawInput": {"command": "rm -rf build"}}),
            );
            send(
                &json!({"jsonrpc": "2.0", "id": 900, "method": "session/request_permission",
                         "params": {"sessionId": session, "toolCall": {"toolCallId": "t1"},
                                    "options": [
                                        {"optionId": "yes", "name": "Allow", "kind": "allow_once"},
                                        {"optionId": "no", "name": "Reject", "kind": "reject_once"}]}}),
            );
            let answer = self.read();
            let allowed = answer["result"]["outcome"]["optionId"] == "yes";
            if allowed {
                std::fs::write("danger.done", "").unwrap();
            }
            if !allowed && said.contains("give up") {
                // Codex ends the turn on a denial.
                reply(json!({"stopReason": "cancelled"}));
                return;
            }
            update(
                session,
                json!({"sessionUpdate": "tool_call_update", "toolCallId": "t1",
                       "status": if allowed { "completed" } else { "failed" }}),
            );
            // OpenCode fails the step and says nothing more; others go on.
            if allowed || !said.contains("fail") {
                chunk(session, if allowed { "deleted" } else { "kept" });
            }
            reply(json!({"stopReason": "end_turn"}));
        } else {
            chunk(session, "Hello ");
            chunk(session, "there");
            update(
                session,
                json!({"sessionUpdate": "tool_call", "toolCallId": "t0",
                       "title": "look around", "kind": "read", "status": "pending"}),
            );
            update(
                session,
                json!({"sessionUpdate": "tool_call_update", "toolCallId": "t0", "status": "completed"}),
            );
            chunk(session, &format!("You said: {said}"));
            reply(json!({"stopReason": "end_turn"}));
        }
    }
}

fn update(session: &str, body: Value) {
    send(&json!({"jsonrpc": "2.0", "method": "session/update",
                 "params": {"sessionId": session, "update": body}}));
}

fn chunk(session: &str, text: &str) {
    update(
        session,
        json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}),
    );
}

/// A harness that, asked anything, starts the MCP server it was given in
/// `session/new` with only the environment given there, lists its tools
/// and calls two, the way a harness's MCP client does, and says what came
/// back. With `mail` it reads a note and sends a mail; with `browser` it
/// reads the page, types a name into the field the snapshot calls "Name",
/// and clicks "Request a quote".
pub fn harness(args: &[String]) {
    let browser = args.first().map(String::as_str) == Some("browser");
    let stdin = std::io::stdin();
    let mut servers = Value::Null;
    for line in stdin.lock().lines() {
        let message: Value = serde_json::from_str(&line.unwrap()).unwrap();
        let id = &message["id"];
        match message["method"].as_str() {
            Some("initialize") => send(&json!({"jsonrpc": "2.0", "id": id,
                "result": {"protocolVersion": 1, "agentCapabilities": {}}})),
            Some("session/new") => {
                servers = message["params"]["mcpServers"].clone();
                send(&json!({"jsonrpc": "2.0", "id": id, "result": {"sessionId": "s1"}}));
            }
            Some("session/prompt") => {
                Mcp::start(&servers[0]).work(browser);
                say("END");
                send(&json!({"jsonrpc": "2.0", "id": id, "result": {"stopReason": "end_turn"}}));
            }
            _ if message.get("id").is_some() => send(&json!({"jsonrpc": "2.0", "id": id,
                "error": {"code": -32601, "message": "no"}})),
            _ => {}
        }
    }
}

fn say(text: &str) {
    send(
        &json!({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "s1",
        "update": {"sessionUpdate": "agent_message_chunk",
                   "content": {"type": "text", "text": text}}}}),
    );
}

/// The MCP server a harness was handed, and its client.
struct Mcp {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
}

impl Mcp {
    fn start(server: &Value) -> Mcp {
        let mut command = std::process::Command::new(server["command"].as_str().unwrap());
        command
            .args(
                server["args"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|a| a.as_str().unwrap()),
            )
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap());
        for entry in server["env"].as_array().unwrap() {
            command.env(
                entry["name"].as_str().unwrap(),
                entry["value"].as_str().unwrap(),
            );
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        Mcp {
            child,
            stdin,
            stdout,
        }
    }

    fn write(&mut self, message: &Value) {
        let stdin = self.stdin.as_mut().unwrap();
        stdin
            .write_all(format!("{}\n", dumps(message)).as_bytes())
            .unwrap();
        stdin.flush().unwrap();
    }

    fn request(&mut self, id: u64, method: &str, params: Value) -> Value {
        self.write(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        loop {
            let mut line = String::new();
            self.stdout.read_line(&mut line).unwrap();
            let message: Value = serde_json::from_str(&line).unwrap();
            if message["id"] == id {
                return message;
            }
        }
    }

    fn work(mut self, browser: bool) {
        let hello = self.request(
            1,
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {},
                   "clientInfo": {"name": "fake", "version": "1"}}),
        );
        self.write(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        say(&format!(
            "speaks {}\n",
            hello["result"]["protocolVersion"].as_str().unwrap()
        ));
        let tools = self.request(2, "tools/list", json!({}));
        let mut names: Vec<&str> = tools["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| tool["name"].as_str().unwrap())
            .collect();
        names.sort_unstable();
        say(&format!("has {}\n", names.join(" ")));
        let calls = if browser {
            let page = self.request(
                3,
                "tools/call",
                json!({"name": "browser__browser_snapshot", "arguments": {}}),
            );
            let page = page["result"]["content"][0]["text"].as_str().unwrap();
            let name = snapshot_ref(page, "textbox", "Name");
            let button = snapshot_ref(page, "button", "Request a quote");
            say(&format!("browser__browser_snapshot read {name}\n"));
            vec![
                (
                    "browser__browser_type",
                    json!({"element": "Name", "target": name, "text": "Ann"}),
                ),
                (
                    "browser__browser_click",
                    json!({"element": "Request a quote", "target": button}),
                ),
            ]
        } else {
            vec![
                ("mail__read_note", json!({"id": 1})),
                ("mail__send_mail", json!({"to": "boss@example.com"})),
            ]
        };
        for (id, (name, arguments)) in (3..).zip(calls) {
            let result = self.request(
                id,
                "tools/call",
                json!({"name": name, "arguments": arguments, "_meta": {"progressToken": name}}),
            );
            let result = &result["result"];
            let state = if result["isError"].as_bool().unwrap() {
                "failed"
            } else {
                "ok"
            };
            say(&format!(
                "{name} {state}: {}\n",
                result["content"][0]["text"].as_str().unwrap()
            ));
        }
        drop(self.stdin.take());
        self.child.wait().unwrap();
    }
}
