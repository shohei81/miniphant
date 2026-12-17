//! Remote MCP through the hub's own relay (#72, phase 2): off until the
//! owner turns it on, refused for a relay that does not say it is the
//! owner's, and then the loopback server's rules exactly: a token of the
//! client's own, its tools only, outward calls waiting for the user.

use std::collections::BTreeMap;

use futures_util::{SinkExt, StreamExt};
use mphant_protocol::relay::{self as wire, Control};
use tokio_tungstenite::tungstenite::Message;

use super::*;

/// A relay that accepts the hub's registration without checking it, says
/// whether it carries MCP (`offer`), and hands the test what the hub sends.
pub(crate) struct Relay {
    pub(crate) host: String,
    pub(crate) to_hub: mpsc::UnboundedSender<Control>,
    from_hub: mpsc::UnboundedReceiver<Control>,
}

impl Relay {
    async fn start(offer: bool) -> (String, tokio::task::JoinHandle<Self>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let host = listener.local_addr().unwrap().to_string();
        let accepted = tokio::spawn({
            let host = host.clone();
            async move {
                let (tcp, _) = listener.accept().await.unwrap();
                let ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
                let (mut sink, mut source) = ws.split();
                let say =
                    |control: &Control| Message::text(serde_json::to_string(control).unwrap());
                let challenge = Control::Challenge {
                    nonce: wire::encode(&[7; 32]),
                    v: 1,
                };
                sink.send(say(&challenge)).await.unwrap();
                let Some(Ok(Message::Text(text))) = source.next().await else {
                    panic!("the hub did not register");
                };
                let register: Control = serde_json::from_str(&text).unwrap();
                assert!(matches!(register, Control::Register { .. }), "{register:?}");
                let registered = Control::Registered {
                    limits: wire::Limits::default(),
                    mcp: offer,
                };
                sink.send(say(&registered)).await.unwrap();
                let (to_hub, mut outbox) = mpsc::unbounded_channel::<Control>();
                let (heard, from_hub) = mpsc::unbounded_channel();
                tokio::spawn(async move {
                    loop {
                        tokio::select! {
                            message = source.next() => match message {
                                Some(Ok(Message::Text(text))) => {
                                    if let Ok(control) = serde_json::from_str(&text) {
                                        let _ = heard.send(control);
                                    }
                                }
                                // Device pipes would come as binary; none here.
                                Some(Ok(Message::Binary(_))) => panic!("MCP went over a pipe"),
                                Some(Ok(_)) => {}
                                _ => break,
                            },
                            Some(control) = outbox.recv() => {
                                if sink.send(say(&control)).await.is_err() {
                                    break;
                                }
                            }
                        }
                    }
                });
                Self {
                    host,
                    to_hub,
                    from_hub,
                }
            }
        });
        (host, accepted)
    }

    /// The next message from the hub that is about MCP.
    pub(crate) async fn next_mcp(&mut self) -> Control {
        loop {
            let control = timeout(WAIT, self.from_hub.recv())
                .await
                .expect("the hub said nothing about MCP")
                .expect("the hub left");
            if !matches!(control, Control::Admit { .. } | Control::Close { .. }) {
                return control;
            }
        }
    }

    fn request(&self, r: u32, token: Option<&str>, message: Value, extra: &[(&str, &str)]) {
        let mut headers = BTreeMap::from([
            ("content-type".to_owned(), "application/json".to_owned()),
            (
                "accept".to_owned(),
                "application/json, text/event-stream".to_owned(),
            ),
        ]);
        if let Some(token) = token {
            headers.insert("authorization".to_owned(), format!("Bearer {token}"));
        }
        for (name, value) in extra {
            headers.insert((*name).to_owned(), (*value).to_owned());
        }
        let request = Control::McpRequest {
            r,
            method: "POST".into(),
            headers,
            body: message.to_string(),
            path: None,
            query: None,
        };
        self.to_hub.send(request).unwrap();
    }

    /// The answer to request `r`: its status, headers and body, read until
    /// the hub ends it.
    pub(crate) async fn answer(&mut self, r: u32) -> (u16, BTreeMap<String, String>, String) {
        let (mut status, mut headers, mut body) = (0, BTreeMap::new(), String::new());
        loop {
            match self.next_mcp().await {
                Control::McpHead {
                    r: of,
                    status: s,
                    headers: h,
                } if of == r => {
                    (status, headers) = (s, h);
                }
                Control::McpData { r: of, data } if of == r => body.push_str(&data),
                Control::McpEnd { r: of } if of == r => return (status, headers, body),
                // What a dropped request had sent before it went.
                Control::McpHead { .. } | Control::McpData { .. } | Control::McpEnd { .. } => {}
                other => panic!("unexpected from the hub: {other:?}"),
            }
        }
    }

    async fn ask(&mut self, r: u32, token: Option<&str>, message: Value) -> (u16, Value) {
        self.request(r, token, message, &[]);
        let (status, headers, body) = self.answer(r).await;
        (status, json_of(&headers, &body))
    }
}

/// The JSON-RPC message of a body, the last event of a stream.
pub(crate) fn json_of(headers: &BTreeMap<String, String>, body: &str) -> Value {
    let json = match headers.get("content-type").map(String::as_str) {
        Some("text/event-stream") => body
            .lines()
            .filter_map(|line| line.strip_prefix("data: "))
            .next_back()
            .unwrap_or_default(),
        _ => body,
    };
    serde_json::from_str(json).unwrap_or(Value::Null)
}

fn rpc(method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params })
}

fn call(tool: &str, arguments: Value) -> Value {
    rpc(
        "tools/call",
        json!({ "name": tool, "arguments": arguments }),
    )
}

/// Starts a hub that uses a relay that does or does not `offer` MCP, pairs
/// `laptop`, and waits until the hub reported its registration.
pub(crate) async fn hub_at_relay(
    home: &Path,
    offer: bool,
) -> (Relay, Client, mpsc::UnboundedReceiver<Seen>) {
    let (host, accepted) = Relay::start(offer).await;
    mphantd::relay::configure(home, Some(&host)).unwrap();
    let addr = start_hub(home).await;
    let relay = timeout(WAIT, accepted).await.unwrap().unwrap();
    let code = pair(home, "laptop", true);
    let (events, mut seen) = mpsc::unbounded_channel();
    let client = Client::start(direct(addr, code), Arc::new(Recorder(events)));
    wait_for(&mut seen, |s| matches!(s, Seen::Machine(_))).await;
    timeout(WAIT, async {
        while !mphantd::relay::state(home).is_some_and(|s| s.registered) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the hub never reported its registration");
    (relay, client, seen)
}

#[tokio::test]
async fn a_remote_agent_reaches_the_bot_through_the_owners_relay_only_once_turned_on() {
    let home = Home::new("relaymcp");
    install_app(&home.0);
    let (mut relay, user, mut seen) = hub_at_relay(&home.0, true).await;
    create_fake_bot(&user, &home.0).await;
    let allowed = ["remember", "mail__read_note", "mail__send_mail"].map(str::to_owned);
    let issued = mphantd::mcp::new_token(&home.0, "grok", "pal", &allowed).unwrap();
    let token = Some(issued.as_str());
    let initialize = rpc("initialize", json!({ "protocolVersion": "2025-06-18" }));

    // Off by default: the hub tells the relay nothing, and refuses what the
    // relay passes on anyway.
    assert!(!mphantd::relay::mcp_on(&home.0).unwrap());
    let (status, _) = relay.ask(1, token, initialize.clone()).await;
    assert_eq!(status, 403);

    // On: the relay hears so, and the client is a plain MCP client.
    mphantd::relay::set_mcp(&home.0, true).unwrap();
    // The hub answers OAuth's routes too, and says so.
    assert_eq!(
        relay.next_mcp().await,
        Control::Mcp {
            on: true,
            oauth: true
        }
    );
    assert!(mphantd::relay::mcp_on(&home.0).unwrap());
    let (status, started) = relay.ask(2, token, initialize.clone()).await;
    assert_eq!(status, 200);
    assert_eq!(started["result"]["serverInfo"]["name"], "miniphant");

    // Without a token, or with one never issued, nothing is answered.
    let (status, _) = relay.ask(3, None, initialize.clone()).await;
    assert_eq!(status, 401);
    let forged = "mphmcp_0000000000000000000000000000000000000000000000000000000000000000";
    let (status, _) = relay.ask(4, Some(forged), initialize.clone()).await;
    assert_eq!(status, 401);

    // Only the tools the token names.
    let (_, listed) = relay.ask(5, token, rpc("tools/list", json!({}))).await;
    let mut names: Vec<&str> = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["mail__read_note", "mail__send_mail", "remember"]);
    let (_, read) = relay
        .ask(6, token, call("mail__read_note", json!({ "id": 7 })))
        .await;
    assert_eq!(
        read["result"]["content"][0]["text"],
        "read_note ok token=[hidden]"
    );
    let (_, refused) = relay.ask(7, token, call("mail__wipe", json!({}))).await;
    assert_eq!(refused["error"]["message"], "Unknown tool: mail__wipe");

    // Sending waits for the user on their device; denied, nothing is sent.
    relay.request(
        8,
        token,
        call("mail__send_mail", json!({ "to": "boss@example.com" })),
        &[],
    );
    let approval = waiting_approval(&mut seen).await;
    assert_eq!(approval.title, "mail: send_mail (for grok, over MCP)");
    let deny = Command::Decide {
        approval: approval.id,
        allow: false,
    };
    user.call(deny).await.unwrap();
    let (status, headers, body) = relay.answer(8).await;
    assert_eq!(status, 200);
    let denied = json_of(&headers, &body);
    assert_eq!(denied["result"]["isError"], true, "{denied}");
    assert_eq!(app_calls(&home.0), "read_note {\"id\": 7}\n");

    // A web page has no business here.
    relay.request(
        9,
        token,
        initialize.clone(),
        &[("origin", "https://evil.example")],
    );
    assert_eq!(relay.answer(9).await.0, 403);

    // A client going away drops its call and what it asked the user.
    relay.request(
        10,
        token,
        call("mail__send_mail", json!({ "to": "x@example.com" })),
        &[],
    );
    waiting_approval(&mut seen).await;
    relay.to_hub.send(Control::McpCancel { r: 10 }).unwrap();
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::Approvals(a) if a.is_empty()),
    )
    .await;

    // A revoked token stops working at once.
    mphantd::mcp::revoke(&home.0, "grok").unwrap();
    assert_eq!(relay.ask(11, token, initialize.clone()).await.0, 401);

    // Off again: the relay hears so, and the hub refuses.
    mphantd::relay::set_mcp(&home.0, false).unwrap();
    assert_eq!(
        relay.next_mcp().await,
        Control::Mcp {
            on: false,
            oauth: false
        }
    );
    let other = mphantd::mcp::new_token(&home.0, "other", "pal", &allowed).unwrap();
    assert_eq!(relay.ask(12, Some(&other), initialize).await.0, 403);
}

#[tokio::test]
async fn mcp_is_refused_for_a_relay_that_does_not_say_it_is_the_owners() {
    let home = Home::new("relaymcpshared");
    let (mut relay, user, _seen) = hub_at_relay(&home.0, false).await;
    create_fake_bot(&user, &home.0).await;
    let token = mphantd::mcp::new_token(&home.0, "grok", "pal", &["remember".to_owned()]).unwrap();

    let refused = mphantd::relay::set_mcp(&home.0, true).unwrap_err();
    assert!(
        format!("{refused:#}").contains("does not say it is a relay you deployed yourself"),
        "{refused:#}"
    );
    assert!(!mphantd::relay::mcp_on(&home.0).unwrap());

    // Even with the setting written by hand, the hub offers such a relay
    // nothing and answers nothing it passes on.
    let manual = format!("host = {:?}\nmcp = true\n", relay.host);
    std::fs::write(home.0.join("relay.toml"), manual).unwrap();
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let initialize = rpc("initialize", json!({ "protocolVersion": "2025-06-18" }));
    assert_eq!(relay.ask(1, Some(&token), initialize).await.0, 403);
}
