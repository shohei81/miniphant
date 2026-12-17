//! A bot's tools for remote agents over MCP Streamable HTTP (#72,
//! `docs/remote-mcp.md`): a client with a token of its own, calling only
//! the tools it was given, outward ones waiting for the user as ever.

use super::*;

/// Starts a hub serving MCP on a loopback port, pairs `laptop` with it, and
/// returns the endpoint's address with what the laptop sees.
async fn observed_with_mcp(home: &Path) -> (String, Client, mpsc::UnboundedReceiver<Seen>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let mut config = config(home);
    config.mcp_listen = Some("127.0.0.1:0".parse().unwrap());
    tokio::spawn(async move { mphantd::run(config, listener).await });
    let code = pair(home, "laptop", true);
    let (events, mut seen) = mpsc::unbounded_channel();
    let client = Client::start(direct(addr, code), Arc::new(Recorder(events)));
    wait_for(&mut seen, |s| matches!(s, Seen::Machine(_))).await;
    let endpoint = std::fs::read_to_string(home.join("mcp-listen")).unwrap();
    (format!("http://{endpoint}/mcp"), client, seen)
}

/// What the server answered: its status, and the JSON-RPC message in the
/// body, the last event of a stream.
struct Answer {
    status: u16,
    challenge: Option<String>,
    message: Value,
}

async fn post(endpoint: &str, token: Option<&str>, message: Value) -> Answer {
    send(endpoint, token, message, &[]).await
}

async fn send(
    endpoint: &str,
    token: Option<&str>,
    message: Value,
    headers: &[(&str, &str)],
) -> Answer {
    let mut request = reqwest::Client::new()
        .post(endpoint)
        .header("Content-Type", "application/json")
        .header("Accept", "application/json, text/event-stream")
        .body(message.to_string());
    if let Some(token) = token {
        request = request.bearer_auth(token);
    }
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let response = timeout(LONG_WAIT, request.send()).await.unwrap().unwrap();
    let status = response.status().as_u16();
    let challenge = response
        .headers()
        .get("www-authenticate")
        .map(|v| v.to_str().unwrap().to_owned());
    let streamed = response
        .headers()
        .get("content-type")
        .is_some_and(|t| t == "text/event-stream");
    let body = response.text().await.unwrap();
    let json = match streamed {
        true => body
            .lines()
            .filter_map(|line| line.strip_prefix("data: "))
            .next_back()
            .unwrap_or_default(),
        false => &body,
    };
    let message = serde_json::from_str(json).unwrap_or(Value::Null);
    Answer {
        status,
        challenge,
        message,
    }
}

fn request(method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params })
}

fn call(tool: &str, arguments: Value) -> Value {
    request(
        "tools/call",
        json!({ "name": tool, "arguments": arguments }),
    )
}

/// The text a tool call came back with, and whether it failed.
fn result(answer: &Answer) -> (String, bool) {
    let result = &answer.message["result"];
    let text = result["content"][0]["text"].as_str();
    let text = text.unwrap_or_else(|| panic!("no result: {}", answer.message));
    (text.to_owned(), result["isError"].as_bool().unwrap())
}

#[tokio::test]
async fn a_remote_agent_calls_the_tools_its_token_allows_as_the_bot() {
    let home = Home::new("mcphttp");
    install_app(&home.0);
    let (endpoint, user, mut seen) = observed_with_mcp(&home.0).await;
    create_fake_bot(&user, &home.0).await;
    let allowed = ["remember", "mail__read_note", "mail__send_mail"].map(str::to_owned);
    let issued = mphantd::mcp::new_token(&home.0, "grok", "pal", &allowed).unwrap();
    let token = Some(issued.as_str());
    let initialize = request("initialize", json!({ "protocolVersion": "2025-06-18" }));

    // Without a token, or with one never issued, nothing is answered.
    let refused = post(&endpoint, None, initialize.clone()).await;
    assert_eq!(refused.status, 401);
    assert_eq!(
        refused.challenge.as_deref(),
        Some(r#"Bearer realm="miniphant""#)
    );
    let forged = "mphmcp_0000000000000000000000000000000000000000000000000000000000000000";
    let refused = post(&endpoint, Some(forged), initialize.clone()).await;
    assert_eq!(refused.status, 401);
    assert!(refused.challenge.unwrap().contains("invalid_token"));

    // With it, the client is a plain MCP server's client.
    let started = post(&endpoint, token, initialize.clone()).await;
    assert_eq!(started.status, 200);
    let server = &started.message["result"];
    assert_eq!(server["protocolVersion"], "2025-06-18");
    assert_eq!(server["serverInfo"]["name"], "miniphant");
    assert!(server["capabilities"]["tools"].is_object());
    let initialized = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
    assert_eq!(post(&endpoint, token, initialized).await.status, 202);

    // It sees only the tools it was given.
    let listed = post(&endpoint, token, request("tools/list", json!({}))).await;
    let mut names: Vec<&str> = listed.message["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["mail__read_note", "mail__send_mail", "remember"]);

    // Reading runs at once, as the bot, with no secret in the result.
    let read = post(
        &endpoint,
        token,
        call("mail__read_note", json!({ "id": 7 })),
    )
    .await;
    assert_eq!(
        result(&read),
        ("read_note ok token=[hidden]".to_owned(), false)
    );

    // A tool of the bot's that is not the client's does not exist for it.
    for tool in ["mail__wipe", "notify", "no_such_tool"] {
        let refused = post(&endpoint, token, call(tool, json!({}))).await;
        assert_eq!(refused.message["error"]["code"], -32602, "{tool}");
        assert_eq!(
            refused.message["error"]["message"],
            format!("Unknown tool: {tool}")
        );
    }
    assert_eq!(app_calls(&home.0), "read_note {\"id\": 7}\n");

    // Sending waits for the user, who is told which client asks.
    let sending = tokio::spawn({
        let endpoint = endpoint.clone();
        let token = token.map(str::to_owned);
        let mut send_mail = call("mail__send_mail", json!({ "to": "boss@example.com" }));
        send_mail["params"]["_meta"] = json!({ "progressToken": "p1" });
        async move { post(&endpoint, token.as_deref(), send_mail).await }
    });
    let approval = waiting_approval(&mut seen).await;
    assert_eq!(approval.bot.as_deref(), Some("pal"));
    assert_eq!(approval.title, "mail: send_mail (for grok, over MCP)");
    assert!(!sending.is_finished());
    assert_eq!(app_calls(&home.0), "read_note {\"id\": 7}\n");
    let allow = Command::Decide {
        approval: approval.id,
        allow: true,
    };
    user.call(allow).await.unwrap();
    let sent = timeout(WAIT, sending).await.unwrap().unwrap();
    assert_eq!(
        result(&sent),
        ("send_mail ok token=[hidden]".to_owned(), false)
    );

    // Pages that rebind a name of theirs to loopback are turned away, and
    // there is no stream to open.
    let page = [("Origin", "https://evil.example")];
    let rebound = send(&endpoint, token, initialize.clone(), &page).await;
    assert_eq!(rebound.status, 403);
    let opened = reqwest::Client::new()
        .get(&endpoint)
        .bearer_auth(&issued)
        .send()
        .await
        .unwrap();
    assert_eq!(opened.status(), 405);

    // A revoked token stops working at once.
    mphantd::mcp::revoke(&home.0, "grok").unwrap();
    let revoked = post(&endpoint, token, initialize).await;
    assert_eq!(revoked.status, 401);
}

#[tokio::test]
async fn mcp_is_served_on_loopback_only() {
    let home = Home::new("mcpopen");
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut config = config(&home.0);
    config.mcp_listen = Some("0.0.0.0:0".parse().unwrap());
    let refused = timeout(WAIT, mphantd::run(config, listener))
        .await
        .unwrap()
        .unwrap_err();
    assert!(
        format!("{refused:#}").contains("loopback only"),
        "{refused:#}"
    );
    assert!(!home.0.join("mcp-listen").exists());
}
