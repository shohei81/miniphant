//! Models behind OpenAI's streaming chat completions.

use std::collections::HashMap;
use std::io::Write;
use std::net::TcpStream;
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{Value, json};

use super::http::{self, Gone, Request};
use super::json::{append, dumps, said, snapshot_ref, truthy};

/// A tool call split over two deltas, as providers stream it.
fn call(name: &str, arguments: &str) -> Vec<Value> {
    let half = arguments.chars().count() / 2;
    let (first, rest): (String, String) = (
        arguments.chars().take(half).collect(),
        arguments.chars().skip(half).collect(),
    );
    let start = json!({"index": 0, "id": format!("call_{name}"), "type": "function",
                       "function": {"name": name, "arguments": first}});
    let rest = json!({"index": 0, "function": {"arguments": rest}});
    vec![
        json!({"tool_calls": [start]}),
        json!({"tool_calls": [rest]}),
    ]
}

fn event(stream: &mut TcpStream, event: &Value) -> Result<(), Gone> {
    stream.write_all(format!("data: {}\n\n", dumps(event)).as_bytes())?;
    stream.flush()?;
    Ok(())
}

fn refuse(stream: &mut TcpStream, status: u16, error: Value) -> Result<(), Gone> {
    http::head(stream, status, &[])?;
    stream.write_all(dumps(&json!({"error": error})).as_bytes())?;
    Ok(())
}

/// A model provider with OpenAI's streaming chat completions. It logs each
/// request into the file named first and answers by keyword, calling a tool
/// where the words ask for it. The model `thinker` reasons apart from its
/// answers the way DeepSeek does, and like it refuses a conversation that
/// comes back without the reasoning. Other words make it fail the ways
/// providers do; "flaky" and "wobbly" fail only the first time they are
/// said. It prints the port it listens on.
pub fn provider(args: &[String]) {
    let log = args[0].clone();
    let seen: Mutex<HashMap<String, u32>> = Mutex::new(HashMap::new());
    http::serve(move |_, request, stream| answer(&log, &seen, request, stream));
}

fn answer(
    log: &str,
    seen: &Mutex<HashMap<String, u32>>,
    request: &Request,
    stream: &mut TcpStream,
) -> Result<(), Gone> {
    let body: Value = serde_json::from_slice(&request.body).map_err(|_| Gone)?;
    let auth = request.header("Authorization");
    append(
        log,
        &dumps(&json!({"path": request.path, "auth": auth, "body": body})),
    );
    let messages = body["messages"].as_array().ok_or(Gone)?;
    let last = messages.last().ok_or(Gone)?;
    // What it is told before the message is not the message.
    let said = said(last["content"].as_str().unwrap_or_default());
    let mut finish = "stop";
    let thinks = body["model"] == "thinker";
    let forgot = messages
        .iter()
        .any(|m| m["role"] == "assistant" && !truthy(&m["reasoning_content"]));
    if thinks && forgot {
        let error =
            json!({"message": "Missing `reasoning_content` field in the assistant message"});
        return refuse(stream, 400, error);
    }
    let mut deltas = if last["role"] == "tool" {
        vec![json!({"content": "Result: "}), json!({"content": said})]
    } else if said.contains("broken") {
        // Some providers quote what they were sent.
        let auth = auth.ok_or(Gone)?;
        return refuse(stream, 401, json!({"message": format!("bad key: {auth}")}));
    } else if said.contains("empty") {
        return refuse(
            stream,
            429,
            json!({"code": "insufficient_quota", "message": "You exceeded your current quota."}),
        );
    } else if said.contains("busy") {
        return refuse(
            stream,
            429,
            json!({"code": "rate_limit_exceeded",
                   "message": "Rate limit reached. See your billing page."}),
        );
    } else if said.contains("timeout") {
        return refuse(stream, 408, json!({"message": "Request timed out"}));
    } else if said.contains("slow") {
        // Starts, then takes its time until the hub hangs up.
        http::events(stream)?;
        event(
            stream,
            &json!({"choices": [{"index": 0, "delta": {"content": "starting"}}]}),
        )?;
        for _ in 0..300 {
            std::thread::sleep(Duration::from_millis(100));
            if stream
                .write_all(b": still thinking\n\n")
                .and_then(|()| stream.flush())
                .is_err()
            {
                return Ok(());
            }
        }
        return Ok(());
    } else if said.contains("fumble") {
        call("routine_remove", r#"{"name": "no-such-routine"}"#)
    } else if said.contains("nomodel") {
        return refuse(
            stream,
            404,
            json!({"message": "The model `test-model` does not exist"}),
        );
    } else if said.contains("flaky") || said.contains("wobbly") {
        let times = {
            let mut seen = seen.lock().unwrap();
            let times = seen.entry(said.to_owned()).or_default();
            *times += 1;
            *times
        };
        if times == 1 {
            return refuse(stream, 500, json!({"message": "internal error"}));
        }
        vec![json!({"content": "Better now"})]
    } else if said.contains("essay") {
        finish = "length";
        vec![json!({"content": "It was a dark and"})]
    } else if said.contains("taboo") {
        finish = "content_filter";
        vec![json!({"content": "I"})]
    } else if said.contains("bulky") {
        call("mail__read_note", r#"{"id": 7, "pad": 40000}"#)
    } else if said.contains("note") {
        call("mail__read_note", r#"{"id": 7}"#)
    } else if said.contains("send") {
        call("mail__send_mail", r#"{"to": "boss@example.com"}"#)
    } else if said.contains("remember") {
        call("remember", r#"{"fact": "likes hojicha"}"#)
    } else {
        vec![json!({"content": "Hi "}), json!({"content": "there"})]
    };
    if thinks {
        let mut thought = vec![
            json!({"content": null, "reasoning_content": "SECRET THOUGHT: "}),
            json!({"content": "", "reasoning_content": "what do they want?"}),
        ];
        thought.append(&mut deltas);
        deltas = thought;
    }
    http::events(stream)?;
    for delta in deltas {
        event(stream, &json!({"choices": [{"index": 0, "delta": delta}]}))?;
    }
    let last = json!({"choices": [{"index": 0, "delta": {}, "finish_reason": finish}]});
    stream.write_all(format!("data: {}\n\n", dumps(&last)).as_bytes())?;
    stream.write_all(b"data: [DONE]\n\n")?;
    Ok(())
}

/// A text-only model that asks a shop for a quote: it reads the page,
/// types a name into the field the snapshot calls "Name", clicks the button
/// called "Request a quote", and says what came back. It sees nothing but
/// text. Every request is logged into the file named first; the port it
/// listens on is printed.
pub fn shopper(args: &[String]) {
    let log = args[0].clone();
    http::serve(move |_, request, stream| {
        let body: Value = serde_json::from_slice(&request.body).map_err(|_| Gone)?;
        append(&log, &dumps(&body));
        let results: Vec<&str> = body["messages"]
            .as_array()
            .ok_or(Gone)?
            .iter()
            .filter(|m| m["role"] == "tool")
            .map(|m| m["content"].as_str().unwrap_or_default())
            .collect();
        let tool = |name: &str, arguments: String| {
            vec![
                json!({"tool_calls": [{"index": 0, "id": format!("call_{name}"), "type": "function",
                                        "function": {"name": name, "arguments": arguments}}]}),
            ]
        };
        let deltas = match results.len() {
            0 => tool("browser__browser_snapshot", "{}".into()),
            1 => tool(
                "browser__browser_type",
                format!(
                    r#"{{"element": "Name", "text": "Ann", "target": {}}}"#,
                    Value::from(snapshot_ref(results[0], "textbox", "Name"))
                ),
            ),
            2 => tool(
                "browser__browser_click",
                format!(
                    r#"{{"element": "Request a quote", "target": {}}}"#,
                    Value::from(snapshot_ref(results[0], "button", "Request a quote"))
                ),
            ),
            _ => {
                let back = results.last().unwrap().lines().last().unwrap_or_default();
                vec![json!({"content": format!("Asked for a quote: {back}")})]
            }
        };
        http::events(stream)?;
        for delta in deltas.into_iter().chain([json!({})]) {
            let done = delta.as_object().is_some_and(|d| d.is_empty());
            let finish = if done { json!("stop") } else { Value::Null };
            let event = json!({"choices": [{"index": 0, "delta": delta, "finish_reason": finish}]});
            stream.write_all(format!("data: {}\n\n", dumps(&event)).as_bytes())?;
        }
        stream.write_all(b"data: [DONE]\n\n")?;
        Ok(())
    });
}
