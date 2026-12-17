//! Grok Bot's routine webhook (#72): the connector `grok-bot`, which the hub
//! serves itself. A scripted webhook stands in for Grok Bot's.

use tokio::io::AsyncReadExt;

use super::*;

const KEY: &str = "gk-planted-7d41";

/// One request the scripted webhook received.
#[derive(Debug, Clone)]
struct Hit {
    request_line: String,
    auth: String,
    content_type: String,
    body: String,
}

/// A webhook that answers each request with the next of `statuses` and
/// keeps what it was sent. Answers its port.
async fn start_webhook(statuses: Vec<u16>) -> (u16, Arc<std::sync::Mutex<Vec<Hit>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let hits = Arc::new(std::sync::Mutex::new(Vec::new()));
    let kept = hits.clone();
    let mut statuses = statuses.into_iter();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut read = Vec::new();
            let head_end = loop {
                let mut chunk = [0u8; 4096];
                let n = stream.read(&mut chunk).await.unwrap();
                read.extend_from_slice(&chunk[..n]);
                if let Some(at) = read.windows(4).position(|w| w == b"\r\n\r\n") {
                    break at + 4;
                }
            };
            let head = String::from_utf8_lossy(&read[..head_end]).to_string();
            let header = |name: &str| {
                head.lines()
                    .find_map(|line| {
                        let (key, value) = line.split_once(':')?;
                        key.eq_ignore_ascii_case(name)
                            .then(|| value.trim().to_owned())
                    })
                    .unwrap_or_default()
            };
            let length: usize = header("content-length").parse().unwrap_or(0);
            while read.len() < head_end + length {
                let mut chunk = [0u8; 4096];
                let n = stream.read(&mut chunk).await.unwrap();
                read.extend_from_slice(&chunk[..n]);
            }
            kept.lock().unwrap().push(Hit {
                request_line: head.lines().next().unwrap_or_default().to_owned(),
                auth: header("authorization"),
                content_type: header("content-type"),
                body: String::from_utf8_lossy(&read[head_end..]).to_string(),
            });
            let status = statuses.next().unwrap_or(500);
            // Grok Bot's refusals may quote the key they were shown.
            let body = format!("{{\"error\":\"refused Bearer {KEY}\"}}");
            let response = format!(
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(response.as_bytes()).await.unwrap();
        }
    });
    (port, hits)
}

fn start_routine(arguments: &str) -> Command {
    Command::AppCall {
        app: "grok-bot".into(),
        tool: "start_routine".into(),
        arguments: arguments.into(),
    }
}

/// Decides the next approval and answers what the bot's call came back with.
async fn decided(
    user: &Client,
    seen: &mut mpsc::UnboundedReceiver<Seen>,
    bot: Connection,
    call: Command,
    allow: bool,
) -> (Connection, Approval, ServerMessage) {
    let calling = tokio::spawn(async move {
        let mut bot = bot;
        let answer = bot.call(call).await.unwrap();
        (bot, answer)
    });
    let approval = waiting_approval(seen).await;
    let decide = Command::Decide {
        approval: approval.id,
        allow,
    };
    assert!(matches!(
        user.call(decide).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    let (bot, answer) = timeout(WAIT, calling).await.unwrap().unwrap();
    (bot, approval, answer)
}

fn failed(answer: ServerMessage) -> String {
    match answer {
        ServerMessage::Failed { message, .. } => message,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[tokio::test]
async fn a_grok_bot_routine_starts_only_once_the_user_allows_it() {
    let home = Home::new("grokbot");
    let (port, hits) = start_webhook(vec![200, 200, 401, 404, 429, 503]).await;
    let (user, mut seen) = observed(&home.0, "laptop", true).await;
    wait_for(&mut seen, |s| matches!(s, Seen::Machine(_))).await;
    let addr = std::fs::read_to_string(home.0.join("listen")).unwrap();

    let added = Command::AddConnector {
        connector: "grok-bot".into(),
    };
    assert!(matches!(
        user.call(added).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    assert_eq!(
        connector(&user, "grok-bot").await.state,
        ConnectorState::NeedsSignIn
    );
    for (key, secret) in [
        (
            "url",
            format!("http://127.0.0.1:{port}/routines/r1/webhook"),
        ),
        ("key", format!("Bearer {KEY}")),
    ] {
        let set = Command::SetConnectorSecret {
            connector: "grok-bot".into(),
            key: key.into(),
            secret,
        };
        assert!(matches!(
            user.call(set).await.unwrap(),
            ServerMessage::Done { .. }
        ));
    }
    let grok = connector(&user, "grok-bot").await;
    assert_eq!(grok.state, ConnectorState::Ready);
    assert_eq!(grok.runs, "the hub itself");
    // Checking it sends nothing: a request would start a run.
    let check = Command::CheckConnector {
        connector: "grok-bot".into(),
    };
    assert!(matches!(
        user.call(check).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    assert!(hits.lock().unwrap().is_empty());

    user.call(create_bot("pal", "opencode", None))
        .await
        .unwrap();
    let mut bot = Connection::connect(&addr, &pair(&home.0, "bot:pal", true))
        .await
        .unwrap();
    let ServerMessage::Text { text, .. } = bot
        .call(Command::AppTools {
            app: "grok-bot".into(),
        })
        .await
        .unwrap()
    else {
        panic!("the tools were not described");
    };
    assert!(text.contains("\"start_routine\""), "{text}");

    // Denied: nothing is sent.
    let call = start_routine(r#"{"message": "Summarise today's PRs"}"#);
    let (bot, approval, answer) = decided(&user, &mut seen, bot, call.clone(), false).await;
    assert_eq!(approval.title, "grok-bot: start_routine");
    assert_eq!(approval.bot.as_deref(), Some("pal"));
    assert_eq!(approval.destination.as_deref(), Some("127.0.0.1"));
    assert!(
        approval.detail.contains("Summarise today's PRs"),
        "{}",
        approval.detail
    );
    assert!(!approval.detail.contains(KEY), "{}", approval.detail);
    assert_eq!(failed(answer), "the user denied this call");
    assert!(hits.lock().unwrap().is_empty());

    // Allowed: one POST with the key and the message; only the delivery
    // comes back.
    let (bot, _, answer) = decided(&user, &mut seen, bot, call, true).await;
    let ServerMessage::Text { text, .. } = answer else {
        panic!("the allowed call failed: {answer:?}");
    };
    assert!(text.starts_with("Grok Bot accepted the request"), "{text}");
    assert!(text.contains("stays in Grok Bot"), "{text}");
    {
        let hits = hits.lock().unwrap();
        assert_eq!(hits.len(), 1);
        let hit = &hits[0];
        assert_eq!(hit.request_line, "POST /routines/r1/webhook HTTP/1.1");
        assert_eq!(hit.auth, format!("Bearer {KEY}"));
        assert_eq!(hit.content_type, "application/json");
        let body: Value = serde_json::from_str(&hit.body).unwrap();
        assert_eq!(body, json!({"message": "Summarise today's PRs"}));
    }

    // Without a message there is no body.
    let (mut bot, _, answer) = decided(&user, &mut seen, bot, start_routine("{}"), true).await;
    assert!(matches!(answer, ServerMessage::Text { .. }), "{answer:?}");
    assert_eq!(hits.lock().unwrap()[1].body, "");

    // Every other answer means no run started, said by what it means, and
    // never with the key.
    for wanted in [
        "did not accept the key",
        "no routine at that URL",
        "over its hourly limits",
        "may be paused",
    ] {
        let (next, _, answer) = decided(&user, &mut seen, bot, start_routine("{}"), true).await;
        bot = next;
        let message = failed(answer);
        assert!(message.contains(wanted), "{wanted}: {message}");
        assert!(!message.contains(KEY), "{message}");
    }
    assert_eq!(hits.lock().unwrap().len(), 6);

    // A webhook that is not there: nothing reached.
    let gone = Command::SetConnectorSecret {
        connector: "grok-bot".into(),
        key: "url".into(),
        secret: "http://127.0.0.1:9/routines/r1/webhook".into(),
    };
    user.call(gone).await.unwrap();
    let (mut bot, _, answer) = decided(&user, &mut seen, bot, start_routine("{}"), true).await;
    assert!(
        failed(answer).contains("could not be reached"),
        "unreachable"
    );

    // An address without TLS elsewhere is not sent the key, nor offered.
    let plain = Command::SetConnectorSecret {
        connector: "grok-bot".into(),
        key: "url".into(),
        secret: "http://grok.example/routines/r1/webhook".into(),
    };
    user.call(plain).await.unwrap();
    let message = failed(bot.call(start_routine("{}")).await.unwrap());
    assert!(message.contains("https://"), "{message}");
}
