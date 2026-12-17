//! MCP servers on stdio: the mail apps and Playwright MCP.

use std::io::{BufRead, Write};

use serde_json::{Value, json};

use super::json::{append, dumps};

/// Answers every request on stdin with `answer`'s result, and lets
/// notifications pass, until stdin ends.
fn serve(mut answer: impl FnMut(&str, &Value) -> Value) {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let message: Value = serde_json::from_str(&line.unwrap()).unwrap();
        if message.get("id").is_none() {
            continue;
        }
        let method = message["method"].as_str().unwrap_or_default();
        let result = answer(method, &message);
        let reply = json!({"jsonrpc": "2.0", "id": message["id"], "result": result});
        stdout
            .write_all(format!("{}\n", dumps(&reply)).as_bytes())
            .unwrap();
        stdout.flush().unwrap();
    }
}

fn hello() -> Value {
    json!({"protocolVersion": "2025-06-18", "capabilities": {"tools": {}},
           "serverInfo": {"name": "fake", "version": "1"}})
}

fn tool(name: &str, description: &str) -> Value {
    json!({"name": name, "description": description, "inputSchema": {"type": "object"}})
}

fn text(text: String) -> Value {
    json!({"content": [{"type": "text", "text": text}]})
}

/// An MCP server with six tools that logs every call it receives into the
/// file named first and answers with the secret it was started with
/// (`MAIL_TOKEN`), and as many `é` after it as `pad` asks.
pub fn app(args: &[String]) {
    let log = args[0].clone();
    let mut wipe = tool("wipe", "Erase the mailbox");
    wipe["annotations"] = json!({"destructiveHint": true});
    let tools = json!([
        tool("read_note", "Read a note"),
        tool("send_mail", "Send a mail"),
        tool("pay_invoice", "Pay"),
        wipe,
        tool("list_folders", "List folders"),
        tool("create_folder", "Create a folder"),
    ]);
    serve(|method, message| match method {
        "initialize" => hello(),
        "tools/list" => json!({"tools": tools}),
        "tools/call" => {
            let params = &message["params"];
            let name = params["name"].as_str().unwrap();
            append(&log, &format!("{name} {}", dumps(&params["arguments"])));
            let token = std::env::var("MAIL_TOKEN").unwrap_or_default();
            let pad = params["arguments"]["pad"].as_u64().unwrap_or(0) as usize;
            text(format!("{name} ok token={token}{}", "\u{e9}".repeat(pad)))
        }
        _ => json!({}),
    });
}

/// An app with a tool that reads and one that sends; it logs the name of
/// every tool called into the file named first.
pub fn app_pair(args: &[String]) {
    let log = args[0].clone();
    let tools = json!([
        tool("read_note", "Read a note"),
        tool("send_mail", "Send a mail")
    ]);
    serve(|method, message| match method {
        "initialize" => hello(),
        "tools/list" => json!({"tools": tools}),
        "tools/call" => {
            let name = message["params"]["name"].as_str().unwrap();
            append(&log, name);
            text(format!("{name} ok"))
        }
        _ => json!({}),
    });
}

/// An app whose one tool sends, so calling it waits for the user.
pub fn app_sender() {
    serve(|method, _| match method {
        "initialize" => hello(),
        "tools/list" => json!({"tools": [tool("send_mail", "Send a mail")]}),
        "tools/call" => text("sent".into()),
        _ => json!({}),
    });
}

const SHOP: &str = "- heading \"Little Shop\" [level=1] [ref=e2]\n- link \"Blue teapot\" [ref=e3]\n\
                    - textbox \"Name\" [ref=e4]\n- textbox \"Reference\" [ref=e5]\n\
                    - button \"Request a quote\" [ref=e6] [box=40,200,160,32]\n- button \"Pay now\" [ref=e7]\n";
const AFTER: &str = "- heading \"Thanks\" [ref=e10]\n- button \"Delete account\" [ref=e11]\n";

/// Playwright MCP as far as the hub sees it: the tools, answers with the
/// page as the real one writes them (the snapshot inline, or in a file it
/// links to after a click), and every call and the server's own arguments
/// logged into the directory named first.
pub fn playwright(args: &[String]) {
    let here = std::path::PathBuf::from(&args[0]);
    let started = json!({
        "argv": args[1..],
        "cwd": std::env::current_dir().unwrap(),
    });
    std::fs::write(here.join("playwright-args.json"), dumps(&started)).unwrap();
    let tools: Vec<Value> = [
        "browser_navigate",
        "browser_snapshot",
        "browser_click",
        "browser_type",
        "browser_press_key",
        "browser_evaluate",
        "browser_run_code_unsafe",
        "browser_file_upload",
    ]
    .iter()
    .map(|name| {
        json!({"name": name, "description": name, "inputSchema": {"type": "object"},
               "annotations": {"destructiveHint": true}})
    })
    .collect();
    serve(|method, message| match method {
        "initialize" => json!({"protocolVersion": "2025-06-18", "capabilities": {"tools": {}},
                               "serverInfo": {"name": "fake-playwright", "version": "1"}}),
        "tools/list" => json!({"tools": tools}),
        "tools/call" => {
            let name = message["params"]["name"].as_str().unwrap();
            let arguments = &message["params"]["arguments"];
            append(
                here.join("playwright-calls.log"),
                &format!("{name} {}", dumps(arguments)),
            );
            let url = match arguments.get("url").and_then(Value::as_str) {
                Some(url) if name == "browser_navigate" => url,
                _ => "https://shop.example/",
            };
            let page = format!("### Page\n- Page URL: {url}\n- Page Title: Little Shop\n");
            let said = if name == "browser_click" && arguments["target"] == "e6" {
                std::fs::create_dir_all(".playwright-mcp").unwrap();
                std::fs::write(".playwright-mcp/page-2.yml", AFTER).unwrap();
                "### Page\n- Page URL: https://shop.example/sent\n- Page Title: Sent\n\
                 ### Snapshot r2\n- [Snapshot](.playwright-mcp/page-2.yml)\n"
                    .to_owned()
            } else if name == "browser_navigate" || name == "browser_snapshot" {
                format!("{page}### Snapshot r1\n```yaml\n{SHOP}```\n")
            } else {
                format!("done {name}")
            };
            text(said)
        }
        _ => json!({}),
    });
}
