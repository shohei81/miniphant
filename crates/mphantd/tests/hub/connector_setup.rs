//! Adding, signing in to and choosing connectors.

use super::*;

/// A connector the hub's own catalogue file adds: the fake app, started
/// with the key the user types in.
fn catalogue_fake_app(home: &Path) {
    std::fs::write(home.join("fake_app.py"), FAKE_APP).unwrap();
    let catalogue = format!(
        "[[connector]]\nname = \"notes\"\ntitle = \"Notes\"\ndescription = \"Notes and mail.\"\nkind = \"notes\"\n\
         command = [\"python3\", {:?}, {:?}]\nenv = {{ MAIL_TOKEN = \"secret:token\" }}\nask = [\"read_*\"]\n\
         [[connector.secret]]\nkey = \"token\"\nlabel = \"Token\"\nhelp = \"Any.\"\n",
        home.join("fake_app.py"),
        home.join("calls.log"),
    );
    std::fs::write(home.join("connectors.toml"), catalogue).unwrap();
}

#[tokio::test]
async fn connector_is_added_given_its_key_used_and_removed() {
    const PLANTED: &str = "planted-KEY-5c1d";
    let home = Home::new("connector");
    catalogue_fake_app(&home.0);
    let (user, mut seen) = observed(&home.0, "laptop", true).await;
    wait_for(&mut seen, |s| matches!(s, Seen::Machine(_))).await;
    let addr = std::fs::read_to_string(home.0.join("listen")).unwrap();
    let mut replies = Vec::new();

    // The built-in catalogue is there, with the hub's own entry after it.
    let listed = connectors(&user).await;
    for name in [
        "gmail",
        "google-calendar",
        "notion",
        "todoist",
        "brave-search",
        "github",
        "notes",
    ] {
        let found = listed
            .iter()
            .find(|c| c.name == name)
            .unwrap_or_else(|| panic!("{name}"));
        assert_eq!(found.state, ConnectorState::NotAdded, "{name}");
    }

    // A read-only device may look, and change nothing.
    let viewer = Client::start(
        direct(addr.clone(), pair(&home.0, "tablet", false)),
        Arc::new(Recorder(mpsc::unbounded_channel().0)),
    );
    while viewer.call(Command::Connectors).await.is_err() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    for change in [
        Command::AddConnector {
            connector: "notes".into(),
        },
        Command::SetConnectorSecret {
            connector: "notes".into(),
            key: "token".into(),
            secret: PLANTED.into(),
        },
        Command::SignIn {
            connector: "notes".into(),
        },
        Command::CheckConnector {
            connector: "notes".into(),
        },
        Command::RemoveConnector {
            connector: "notes".into(),
            forget: true,
        },
        Command::SetBotConnectors {
            bot: "pal".into(),
            connectors: None,
        },
    ] {
        assert_eq!(
            refusal(&viewer, change).await,
            "this device is paired read-only"
        );
    }

    let added = user
        .call(Command::AddConnector {
            connector: "notes".into(),
        })
        .await
        .unwrap();
    assert!(matches!(added, ServerMessage::Done { .. }), "{added:?}");
    let notes = connector(&user, "notes").await;
    assert_eq!(notes.state, ConnectorState::NeedsSignIn);
    assert_eq!(
        (notes.secrets[0].key.as_str(), notes.secrets[0].set),
        ("token", false)
    );
    // Without its key it does not start.
    let early = refusal(
        &user,
        Command::AppCall {
            app: "notes".into(),
            tool: "read_note".into(),
            arguments: "{}".into(),
        },
    )
    .await;
    assert!(early.contains("signed in"), "{early}");

    let set = Command::SetConnectorSecret {
        connector: "notes".into(),
        key: "token".into(),
        secret: PLANTED.into(),
    };
    assert!(matches!(
        user.call(set).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    let notes = connector(&user, "notes").await;
    assert_eq!(notes.state, ConnectorState::Ready);
    assert!(notes.secrets[0].set);
    let checked = user
        .call(Command::CheckConnector {
            connector: "notes".into(),
        })
        .await
        .unwrap();
    assert!(matches!(checked, ServerMessage::Done { .. }), "{checked:?}");

    // A bot's call is subject to the connector's rules: `read_*` asks.
    let created = user
        .call(create_bot("notes", "opencode", None))
        .await
        .unwrap();
    assert!(matches!(created, ServerMessage::Done { .. }), "{created:?}");
    let bot_code = pair(&home.0, "bot:notes", true);
    let mut bot = Connection::connect(&addr, &bot_code).await.unwrap();
    for change in [
        Command::AddConnector {
            connector: "github".into(),
        },
        Command::SetConnectorSecret {
            connector: "notes".into(),
            key: "token".into(),
            secret: "evil".into(),
        },
        Command::RemoveConnector {
            connector: "notes".into(),
            forget: true,
        },
    ] {
        let ServerMessage::Failed { message, .. } = bot.call(change).await.unwrap() else {
            panic!("a bot changed a connector");
        };
        assert!(message.starts_with("bots cannot"), "{message}");
    }
    let read = Command::AppCall {
        app: "notes".into(),
        tool: "read_note".into(),
        arguments: r#"{"id": 1}"#.into(),
    };
    let reading = tokio::spawn(async move { bot.call(read).await });
    let approval = waiting_approval(&mut seen).await;
    assert_eq!(approval.title, "notes: read_note");
    assert_eq!(app_calls(&home.0), "");
    user.call(Command::Decide {
        approval: approval.id,
        allow: true,
    })
    .await
    .unwrap();
    let read = timeout(WAIT, reading).await.unwrap().unwrap().unwrap();
    // The server repeated its key; the key does not get out that way.
    let ServerMessage::Text { text, .. } = &read else {
        panic!("the allowed call did not run: {read:?}");
    };
    assert_eq!(text, "read_note ok token=[hidden]");
    replies.push(format!("{read:?}"));
    replies.push(format!("{:?}", connectors(&user).await));

    // Removed, it is gone from bots; kept secrets stay until forgotten.
    user.call(Command::RemoveConnector {
        connector: "notes".into(),
        forget: false,
    })
    .await
    .unwrap();
    assert_eq!(
        connector(&user, "notes").await.state,
        ConnectorState::NotAdded
    );
    let gone = refusal(
        &user,
        Command::AppTools {
            app: "notes".into(),
        },
    )
    .await;
    assert!(gone.contains("no app named `notes`"), "{gone}");
    replies.push(gone);
    user.call(Command::AddConnector {
        connector: "notes".into(),
    })
    .await
    .unwrap();
    assert_eq!(connector(&user, "notes").await.state, ConnectorState::Ready);
    user.call(Command::RemoveConnector {
        connector: "notes".into(),
        forget: true,
    })
    .await
    .unwrap();
    user.call(Command::AddConnector {
        connector: "notes".into(),
    })
    .await
    .unwrap();
    assert_eq!(
        connector(&user, "notes").await.state,
        ConnectorState::NeedsSignIn
    );

    for reply in &replies {
        assert!(!reply.contains(PLANTED), "{reply}");
    }
    assert_eq!(files_holding(&home.0, PLANTED), Vec::<PathBuf>::new());
}

/// Stands in for a service with its own MCP server and sign-in: OAuth
/// metadata as MCP finds it, registration, authorization with PKCE, tokens
/// that run out at once and are renewed, and an MCP server over HTTP that
/// takes only a valid token. Every token request and MCP call is logged.
const FAKE_SERVICE: &str = r#"
import base64, hashlib, json, sys, urllib.parse
from http.server import BaseHTTPRequestHandler, HTTPServer

LOG = sys.argv[1]
codes, issued = {}, {"n": 0}
valid = set()

def log(entry):
    with open(LOG, "a") as f:
        f.write(json.dumps(entry) + "\n")

class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def base(self):
        return "http://127.0.0.1:%d" % self.server.server_address[1]

    def answer(self, status, body, headers=()):
        data = json.dumps(body).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        for k, v in headers:
            self.send_header(k, v)
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        url = urllib.parse.urlparse(self.path)
        base = self.base()
        if url.path == "/.well-known/oauth-protected-resource/mcp":
            return self.answer(200, {"resource": base + "/mcp", "authorization_servers": [base],
                                     "scopes_supported": ["tasks"]})
        if url.path == "/.well-known/oauth-authorization-server":
            return self.answer(200, {
                "issuer": base, "authorization_endpoint": base + "/authorize",
                "token_endpoint": base + "/token", "registration_endpoint": base + "/register",
                "code_challenge_methods_supported": ["S256"],
                "authorization_response_iss_parameter_supported": True})
        if url.path == "/authorize":
            q = dict(urllib.parse.parse_qsl(url.query))
            assert q["code_challenge_method"] == "S256" and q["client_id"] == "dyn-client"
            code = "code-%d" % (len(codes) + 1)
            codes[code] = (q["code_challenge"], q["redirect_uri"])
            target = q["redirect_uri"] + "?" + urllib.parse.urlencode(
                {"code": code, "state": q["state"], "iss": base})
            self.send_response(302)
            self.send_header("Location", target)
            self.end_headers()
            return
        self.answer(404, {})

    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("Content-Length", 0))).decode()
        url = urllib.parse.urlparse(self.path)
        if url.path == "/register":
            return self.answer(201, {"client_id": "dyn-client"})
        if url.path == "/token":
            form = dict(urllib.parse.parse_qsl(body))
            log({"token": form["grant_type"]})
            if form["grant_type"] == "authorization_code":
                challenge, redirect = codes.pop(form["code"], (None, None))
                digest = base64.urlsafe_b64encode(
                    hashlib.sha256(form["code_verifier"].encode()).digest()).rstrip(b"=").decode()
                if challenge != digest or redirect != form["redirect_uri"]:
                    return self.answer(400, {"error": "invalid_grant"})
            elif form["grant_type"] == "refresh_token":
                if form["refresh_token"] != "planted-refresh":
                    return self.answer(400, {"error": "invalid_grant"})
            issued["n"] += 1
            token = "planted-access-%d" % issued["n"]
            valid.add(token)
            # It runs out so soon that each use renews it.
            return self.answer(200, {"access_token": token, "refresh_token": "planted-refresh",
                                     "expires_in": 30, "token_type": "Bearer"})
        if url.path == "/mcp":
            auth = self.headers.get("Authorization", "")
            if auth[len("Bearer "):] not in valid:
                meta = self.base() + "/.well-known/oauth-protected-resource/mcp"
                return self.answer(401, {}, [("WWW-Authenticate",
                                              'Bearer resource_metadata="%s"' % meta)])
            message = json.loads(body)
            method = message["method"]
            log({"mcp": method, "auth": auth})
            if method == "tools/list":
                result = {"tools": [{"name": "list_tasks", "inputSchema": {"type": "object"}}]}
            elif method == "tools/call":
                result = {"content": [{"type": "text", "text": "3 tasks; you sent " + auth}]}
            else:
                result = {}
            return self.answer(200, {"jsonrpc": "2.0", "id": message["id"], "result": result})
        self.answer(404, {})

server = HTTPServer(("127.0.0.1", 0), Handler)
print(server.server_address[1], flush=True)
server.serve_forever()
"#;

#[tokio::test]
async fn connector_is_signed_in_to_in_a_browser_and_kept_signed_in() {
    let home = Home::new("oauth");
    std::fs::write(home.0.join("fake_service.py"), FAKE_SERVICE).unwrap();
    let mut service = tokio::process::Command::new("python3")
        .arg(home.0.join("fake_service.py"))
        .arg(home.0.join("service.log"))
        .stdout(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut port = String::new();
    let mut stdout = BufReader::new(service.stdout.take().unwrap());
    timeout(WAIT, stdout.read_line(&mut port))
        .await
        .unwrap()
        .unwrap();
    let catalogue = format!(
        "[[connector]]\nname = \"tasks\"\ntitle = \"Tasks\"\nkind = \"tasks\"\nurl = \"http://127.0.0.1:{}/mcp\"\n[connector.oauth]\n",
        port.trim()
    );
    std::fs::write(home.0.join("connectors.toml"), catalogue).unwrap();
    let (user, mut seen) = observed(&home.0, "laptop", true).await;
    wait_for(&mut seen, |s| matches!(s, Seen::Machine(_))).await;
    let mut replies = Vec::new();

    user.call(Command::AddConnector {
        connector: "tasks".into(),
    })
    .await
    .unwrap();
    let tasks = connector(&user, "tasks").await;
    assert_eq!(
        (tasks.state, tasks.oauth, tasks.signed_in),
        (ConnectorState::NeedsSignIn, true, false)
    );

    let started = user
        .call(Command::SignIn {
            connector: "tasks".into(),
        })
        .await
        .unwrap();
    let ServerMessage::SignIn {
        url,
        code: None,
        redirect: Some(redirect),
        ..
    } = started
    else {
        panic!("no sign-in in a browser: {started:?}");
    };
    assert!(
        redirect.starts_with("http://127.0.0.1:") && redirect.ends_with("/callback"),
        "{redirect}"
    );
    let waiting = {
        let addr = std::fs::read_to_string(home.0.join("listen")).unwrap();
        let mut waiter = Connection::connect(&addr, &pair(&home.0, "waiter", true))
            .await
            .unwrap();
        tokio::spawn(async move {
            waiter
                .call(Command::AwaitSignIn {
                    connector: "tasks".into(),
                })
                .await
        })
    };

    // An answer that is not for this sign-in changes nothing.
    let forged = Command::FinishSignIn {
        connector: "tasks".into(),
        redirect: format!("{redirect}?code=code-1&state=forged"),
    };
    let message = refusal(&user, forged).await;
    assert!(
        message.contains("not the answer to the sign-in that was started"),
        "{message}"
    );

    // The browser, on the hub's machine, is sent to the service and back.
    let browser = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let sent = browser.get(&url).send().await.unwrap();
    assert_eq!(sent.status().as_u16(), 302);
    let back = sent.headers()["location"].to_str().unwrap().to_owned();
    let landed = browser.get(&back).send().await.unwrap();
    assert_eq!(landed.status().as_u16(), 200);
    let done = timeout(WAIT, waiting).await.unwrap().unwrap().unwrap();
    assert!(matches!(done, ServerMessage::Done { .. }), "{done:?}");
    let tasks = connector(&user, "tasks").await;
    assert_eq!(
        (tasks.state, tasks.signed_in),
        (ConnectorState::Ready, true)
    );
    replies.push(format!("{tasks:?}"));

    // The same answer again, from anywhere, is not taken twice.
    let replayed = Command::FinishSignIn {
        connector: "tasks".into(),
        redirect: back.clone(),
    };
    let message = refusal(&user, replayed).await;
    assert!(message.contains("over"), "{message}");
    replies.push(message);

    // The sign-in ran out at once; it is renewed before the call, and the
    // service sees the new token.
    let call = Command::AppCall {
        app: "tasks".into(),
        tool: "list_tasks".into(),
        arguments: "{}".into(),
    };
    let listed = user.call(call).await.unwrap();
    let ServerMessage::Text { text, .. } = &listed else {
        panic!("the call did not run: {listed:?}");
    };
    assert_eq!(text, "3 tasks; you sent Bearer [hidden]");
    replies.push(format!("{listed:?}"));
    let log = service_log(&home.0);
    let grants: Vec<&str> = log.iter().filter_map(|e| e["token"].as_str()).collect();
    assert_eq!(grants[0], "authorization_code");
    assert!(
        grants[1..].iter().all(|g| *g == "refresh_token") && grants.len() > 1,
        "{grants:?}"
    );
    let last = log.iter().rev().find(|e| e["mcp"] == "tools/call").unwrap();
    assert_eq!(
        last["auth"],
        format!("Bearer planted-access-{}", grants.len())
    );

    // Removing with `forget` drops the sign-in.
    user.call(Command::RemoveConnector {
        connector: "tasks".into(),
        forget: true,
    })
    .await
    .unwrap();
    user.call(Command::AddConnector {
        connector: "tasks".into(),
    })
    .await
    .unwrap();
    assert_eq!(
        connector(&user, "tasks").await.state,
        ConnectorState::NeedsSignIn
    );

    for reply in &replies {
        assert!(!reply.contains("planted-"), "{reply}");
    }
    assert_eq!(
        files_holding(&home.0, "planted-access"),
        Vec::<PathBuf>::new()
    );
    assert_eq!(
        files_holding(&home.0, "planted-refresh"),
        Vec::<PathBuf>::new()
    );
}

#[tokio::test]
async fn a_bot_uses_only_the_connectors_chosen_for_it() {
    let home = Home::new("botconnectors");
    install_app(&home.0);
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    wait_for(&mut seen, |s| matches!(s, Seen::Machine(_))).await;
    let _provider = create_model_bot(&client, &home.0).await;
    let addr = std::fs::read_to_string(home.0.join("listen")).unwrap();

    let unknown = Command::SetBotConnectors {
        bot: "pal".into(),
        connectors: Some(vec!["fax".into()]),
    };
    assert!(
        refusal(&client, unknown)
            .await
            .contains("no connector or app `fax`")
    );
    let none = Command::SetBotConnectors {
        bot: "pal".into(),
        connectors: Some(vec![]),
    };
    assert!(matches!(
        client.call(none).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::Bots(bots) if bots.iter().any(|b| b.connectors == Some(vec![]))),
    )
    .await;
    let manifest = std::fs::read_to_string(home.0.join("bots/pal/bot.toml")).unwrap();
    assert!(manifest.contains("connectors = []"), "{manifest}");

    // A model is not offered the app's tools, and calling one anyway fails.
    client.call(say("read the note")).await.unwrap();
    let said = bot_says(&mut seen).await;
    assert!(
        said.last()
            .unwrap()
            .contains("not one of the apps this bot may use"),
        "{said:?}"
    );
    let offered = provider_log(&home.0)[0]["body"]["tools"].to_string();
    assert!(!offered.contains("mail__"), "{offered}");

    // What the bot runs as itself cannot reach it either.
    let mut bot = Connection::connect(&addr, &pair(&home.0, "bot:pal", true))
        .await
        .unwrap();
    let ServerMessage::Text { text, .. } = bot.call(Command::Apps).await.unwrap() else {
        panic!("apps were not listed");
    };
    assert_eq!(text, "");
    for command in [
        app_call("read_note", "{}"),
        Command::AppTools { app: "mail".into() },
    ] {
        let ServerMessage::Failed { message, .. } = bot.call(command).await.unwrap() else {
            panic!("the bot reached an app it may not use");
        };
        assert_eq!(message, "`mail` is not one of the apps this bot may use");
    }
    let ServerMessage::Failed { message, .. } = bot
        .call(Command::SetBotConnectors {
            bot: "pal".into(),
            connectors: None,
        })
        .await
        .unwrap()
    else {
        panic!("a bot chose its own connectors");
    };
    assert_eq!(message, "bots cannot choose connectors");
    assert_eq!(app_calls(&home.0), "");

    // Given back every one, it can.
    client
        .call(Command::SetBotConnectors {
            bot: "pal".into(),
            connectors: None,
        })
        .await
        .unwrap();
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::Bots(bots) if bots.iter().all(|b| b.connectors.is_none())),
    )
    .await;
    let read = bot
        .call(app_call("read_note", r#"{"id": 7}"#))
        .await
        .unwrap();
    assert!(
        matches!(&read, ServerMessage::Text { text, .. } if text.starts_with("read_note ok")),
        "{read:?}"
    );
}
