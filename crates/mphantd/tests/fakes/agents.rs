//! A scripted stand-in for OpenAI's Agents API (beta), as documented at
//! <https://developers.openai.com/api/docs/guides/agents-api>: sessions
//! created by `POST /v1/agents/sessions` with `stream=true`, followed by
//! `GET /v1/agents/sessions/{id}/events?stream=true`, given input by
//! `POST /v1/agents/sessions/{id}/events`. Every request is logged into the
//! file named first as one JSON line; the key it takes is `ok-key`.
//!
//! What the user said picks what the session does: "note", "send" and
//! "fumble it" call the bot's tools as functions; "deploy" asks for an MCP
//! approval (and appends to `deployed` beside the log once approved); "be
//! slow" starts and never ends; "broken" is refused for its key, "empty"
//! ends the turn out of quota, "busy" sends an error event, "drop it"
//! closes the stream half way. Anything else is answered "Hi there", in two
//! deltas.

use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use super::http::{self, Gone, Request};
use super::json::{append, dumps, said};

const KEY: &str = "Bearer ok-key";

/// The input a session was given and has not taken yet.
#[derive(Default)]
struct Queue {
    events: Mutex<VecDeque<Value>>,
    added: Condvar,
}

impl Queue {
    fn put(&self, event: Value) {
        self.events.lock().unwrap().push_back(event);
        self.added.notify_all();
    }

    /// The next event, waiting up to 30 seconds for one.
    fn get(&self) -> Result<Value, Gone> {
        let events = self.events.lock().unwrap();
        let (mut events, _) = self
            .added
            .wait_timeout_while(events, Duration::from_secs(30), |events| events.is_empty())
            .unwrap();
        events.pop_front().ok_or(Gone)
    }

    fn get_nowait(&self) -> Option<Value> {
        self.events.lock().unwrap().pop_front()
    }
}

struct Api {
    log: PathBuf,
    sessions: Mutex<HashMap<String, Arc<Queue>>>,
    ids: AtomicU64,
}

impl Api {
    fn next(&self) -> u64 {
        self.ids.fetch_add(1, Ordering::SeqCst)
    }

    fn session(&self, sid: &str) -> Option<Arc<Queue>> {
        self.sessions.lock().unwrap().get(sid).cloned()
    }
}

pub fn agents(args: &[String]) {
    let api = Arc::new(Api {
        log: PathBuf::from(&args[0]),
        sessions: Mutex::new(HashMap::new()),
        ids: AtomicU64::new(1),
    });
    http::serve(move |_, request, stream| {
        let mut handler = Handler {
            api: &api,
            request,
            stream,
        };
        match request.method.as_str() {
            "POST" => handler.post(),
            "GET" => handler.get(),
            _ => Err(Gone),
        }
    });
}

struct Handler<'a> {
    api: &'a Api,
    request: &'a Request,
    stream: &'a mut TcpStream,
}

fn last_text(input: &Value) -> &str {
    let messages = input.as_array().unwrap();
    let content = messages.last().unwrap()["content"].as_array().unwrap();
    content.last().unwrap()["text"].as_str().unwrap()
}

impl Handler<'_> {
    fn refuse(&mut self, status: u16, error: Value) -> Result<(), Gone> {
        let body = dumps(&json!({"error": error}));
        http::json(self.stream, status, body.as_bytes(), &[])
    }

    fn logged(&self, body: Option<&Value>) -> bool {
        let entry = json!({"method": self.request.method, "path": self.request.path,
                           "auth": self.request.header("Authorization"),
                           "beta": self.request.header("OpenAI-Beta"), "body": body});
        append(&self.api.log, &dumps(&entry));
        self.request.header("Authorization") == Some(KEY)
    }

    fn unauthorized(&mut self) -> Result<(), Gone> {
        // OpenAI quotes the start of the key it refused.
        let auth = self.request.header("Authorization").unwrap_or_default();
        let quoted: String = auth.chars().skip(7).collect();
        self.refuse(
            401,
            json!({"message": format!("Incorrect API key provided: {quoted}"),
                   "type": "invalid_request_error", "code": "invalid_api_key"}),
        )
    }

    fn send(&mut self, kind: &str, fields: Value) -> Result<(), Gone> {
        let mut fields = fields;
        fields["type"] = kind.into();
        self.stream
            .write_all(format!("event: {kind}\ndata: {}\n\n", dumps(&fields)).as_bytes())?;
        self.stream.flush()?;
        Ok(())
    }

    fn no_session(&mut self, sid: &str) -> Result<(), Gone> {
        self.refuse(
            404,
            json!({"message": format!("No session found with id '{sid}'."),
                   "type": "invalid_request_error", "code": null}),
        )
    }

    fn post(&mut self) -> Result<(), Gone> {
        let body: Value = serde_json::from_slice(&self.request.body).map_err(|_| Gone)?;
        if !self.logged(Some(&body)) {
            return self.unauthorized();
        }
        if self.request.path == "/v1/agents/sessions" {
            let said = said(last_text(&body["input"])).to_owned();
            if said.contains("broken") {
                return self.unauthorized();
            }
            let sid = format!("sess_{}", self.api.next());
            let queue = Arc::new(Queue::default());
            self.api
                .sessions
                .lock()
                .unwrap()
                .insert(sid.clone(), queue.clone());
            http::events(self.stream)?;
            self.send(
                "agent.session.created",
                json!({"session": {"id": sid, "status": "in_progress", "required_actions": []}}),
            )?;
            return self.script(&sid, &queue, &said);
        }
        let sid = self.request.path.split('/').nth(4).ok_or(Gone)?.to_owned();
        let Some(queue) = self.api.session(&sid) else {
            return self.no_session(&sid);
        };
        for event in body["events"].as_array().ok_or(Gone)? {
            queue.put(event.clone());
        }
        let reply = b"{}";
        let length = reply.len().to_string();
        http::head(self.stream, 202, &[("Content-Length", &length)])?;
        self.stream.write_all(reply)?;
        Ok(())
    }

    fn get(&mut self) -> Result<(), Gone> {
        if !self.logged(None) {
            return self.unauthorized();
        }
        let sid = self.request.path.split('/').nth(4).ok_or(Gone)?.to_owned();
        let Some(queue) = self.api.session(&sid) else {
            return self.no_session(&sid);
        };
        http::events(self.stream)?;
        self.send(
            "agent.session.idle",
            json!({"session": {"id": sid, "status": "idle"}}),
        )?;
        let event = wait(&queue, "agent.session.input.message")?;
        self.script(&sid, &queue, last_text(&event["input"]))
    }

    fn script(&mut self, sid: &str, queue: &Queue, said: &str) -> Result<(), Gone> {
        let turn = format!("turn_{}", self.api.next());
        let root = json!({"id": turn, "subagent_id": null, "status": "in_progress", "error": null});
        self.send(
            "agent.session.turn.created",
            json!({"session_id": sid, "turn_id": turn, "turn": root}),
        )?;
        let end = |handler: &mut Self, kind: &str, error: Value| {
            let mut ended = root.clone();
            ended["status"] = kind.into();
            ended["error"] = error;
            handler.send(
                &format!("agent.session.turn.{kind}"),
                json!({"session_id": sid, "turn_id": turn, "turn": ended}),
            )
        };
        let say = |handler: &mut Self, parts: &[&str]| -> Result<(), Gone> {
            let item = format!("msg_{}", handler.api.next());
            let message =
                json!({"id": item, "type": "message", "role": "assistant", "turn_id": turn});
            handler.send(
                "agent.session.turn.item.added",
                json!({"item": message, "turn_id": turn}),
            )?;
            for part in parts {
                handler.send(
                    "agent.session.turn.output_text.delta",
                    json!({"item_id": item, "turn_id": turn, "delta": part}),
                )?;
            }
            handler.send(
                "agent.session.turn.output_text.done",
                json!({"item_id": item, "turn_id": turn, "text": parts.concat()}),
            )?;
            handler.send(
                "agent.session.turn.item.done",
                json!({"item": message, "turn_id": turn}),
            )
        };
        let requires = |handler: &mut Self, mut action: Value| {
            action["turn_id"] = turn.clone().into();
            handler.send(
                "agent.session.requires_action",
                json!({"session": {"id": sid, "status": "requires_action",
                                   "required_actions": [action]}}),
            )
        };
        let call = |handler: &mut Self, name: &str, arguments: Value| -> Result<Value, Gone> {
            let id = format!("call_{}", handler.api.next());
            requires(
                handler,
                json!({"type": "function_call", "call_id": id, "name": name, "arguments": arguments}),
            )?;
            wait(queue, "agent.session.input.tool_result")
        };

        if said.contains("empty") {
            return end(
                self,
                "failed",
                json!({"code": "insufficient_quota", "message": "You exceeded your current quota."}),
            );
        }
        if said.contains("busy") {
            return self.send(
                "error",
                json!({"session_id": sid,
                       "error": {"type": "rate_limit_error", "code": "rate_limit_exceeded",
                                 "message": "Rate limit reached.", "param": null}}),
            );
        }
        if said.contains("drop it") {
            return self.send(
                "agent.session.turn.output_text.delta",
                json!({"item_id": "msg_x", "turn_id": turn, "delta": "Half"}),
            );
        }
        if said.contains("slow") {
            self.send(
                "agent.session.turn.output_text.delta",
                json!({"item_id": "msg_s", "turn_id": turn, "delta": "starting"}),
            )?;
            for _ in 0..300 {
                std::thread::sleep(Duration::from_millis(100));
                if let Some(event) = queue.get_nowait() {
                    if event["type"] == "agent.session.input.cancel" {
                        return end(self, "cancelled", Value::Null);
                    }
                    // Not this turn's: the next one's.
                    queue.put(event);
                }
                if self
                    .stream
                    .write_all(b": still working\n\n")
                    .and_then(|()| self.stream.flush())
                    .is_err()
                {
                    return Ok(());
                }
            }
            return Ok(());
        }
        if said.contains("fumble") {
            let result = call(self, "routine_remove", json!({"name": "no-such-routine"}))?;
            let error = result["error"].as_str().unwrap_or_default();
            say(self, &["Could not: ", error])?;
        } else if said.contains("note") {
            let result = call(self, "mail__read_note", json!({"id": 7}))?;
            let output = result["output"].as_str().unwrap_or_default();
            say(self, &["Result: ", output])?;
        } else if said.contains("send") {
            let result = call(self, "mail__send_mail", json!({"to": "boss@example.com"}))?;
            let sent = result["success"].as_bool().ok_or(Gone)?;
            say(self, &[if sent { "Sent." } else { "Not sent." }])?;
        } else if said.contains("deploy") {
            let item = json!({"id": "mcp_1", "type": "mcp_call", "server_label": "deployer",
                              "name": "deploy", "status": "in_progress", "turn_id": turn,
                              "arguments": {"env": "prod"}, "error": null, "output": null});
            self.send(
                "agent.session.turn.item.added",
                json!({"item": item, "turn_id": turn}),
            )?;
            let request = format!("apr_{}", self.api.next());
            requires(
                self,
                json!({"type": "mcp_approval_request", "request_id": request,
                       "request": {"type": "mcp_tool_call", "server_label": "deployer",
                                   "name": "deploy", "message": "Deploy to production?",
                                   "arguments": {"env": "prod"}}}),
            )?;
            let result = wait(queue, "agent.session.input.mcp_approval_request_result")?;
            let approved = result["response"]["decision"] == "approve";
            let mut done = item.clone();
            if approved {
                append(self.api.log.with_file_name("deployed"), "prod");
                done["status"] = "completed".into();
                done["output"] = "ok".into();
            } else {
                done["status"] = "failed".into();
                done["error"] = "denied by the user".into();
            }
            self.send(
                "agent.session.turn.item.done",
                json!({"item": done, "turn_id": turn}),
            )?;
            say(
                self,
                &[if approved {
                    "Deployed."
                } else {
                    "Not deployed."
                }],
            )?;
        } else {
            say(self, &["Hi ", "there"])?;
        }
        end(self, "completed", Value::Null)
    }
}

/// The next event of `kind` the session is given, passing over others.
fn wait(queue: &Queue, kind: &str) -> Result<Value, Gone> {
    loop {
        let event = queue.get()?;
        if event["type"] == kind {
            return Ok(event);
        }
    }
}
