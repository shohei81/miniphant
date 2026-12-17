//! The connector catalogue against stand-ins for its services (#18). For
//! every entry of `connectors.toml`, a scripted MCP server
//! (`fixtures/connectors/service.py`) serves that entry's own tool names and
//! takes the sign-in the entry declares, and the hub goes through what the
//! live check did by hand for GitHub: signing in, `mph connector check`,
//! reads that run at once, outward tools that wait for the user and send
//! nothing once denied, and results with embedded resources, images and
//! errors. A new entry is covered without a change here.
//!
//! What it takes to try the real services is in `docs/connectors-live.md`;
//! `scripts/connectors-drift.sh` compares their live tools with the
//! catalogue.

use std::os::unix::fs::PermissionsExt;

use mphantd::apps::Rule;

use super::*;

const CATALOGUE: &str = include_str!("../../connectors.toml");
const SERVICE: &str = include_str!("../fixtures/connectors/service.py");
const FAKE_CHROME: &str = include_str!("../fixtures/browser/chrome.py");

/// How an entry says it is signed in to.
#[derive(Debug, Clone, Copy, PartialEq)]
enum SignIn {
    /// In a browser, under a client the user registered with the service,
    /// or one the hub registers itself.
    OAuth {
        registered: bool,
    },
    /// Keys, tokens or addresses the user types in, kept in the vault.
    Typed,
    Nothing,
}

fn strings(table: &toml::Table, key: &str) -> Vec<String> {
    table
        .get(key)
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|value| value.as_str().map(str::to_owned))
        .collect()
}

/// A tool the catalogue names by a pattern, as a server could call it.
fn concrete(tool: &str) -> String {
    tool.replace('*', "issue")
}

/// What the user types in for `key` of the connector `name`. An address is
/// the scripted server's webhook.
fn typed(name: &str, key: &str, port: Option<&str>) -> String {
    match (key, port) {
        ("url", Some(port)) => format!("http://127.0.0.1:{port}/webhook"),
        _ => format!("planted-{name}-{key}"),
    }
}

/// `value` with `secret:<key>` replaced by what the user typed for it.
fn filled(value: &str, name: &str, port: Option<&str>) -> String {
    match value.rsplit_once("secret:") {
        Some((before, key)) => format!("{before}{}", typed(name, key, port)),
        None => value.to_owned(),
    }
}

/// `table[key]`, a table of strings, with secrets filled in.
fn filled_table(table: &toml::Table, key: &str, name: &str, port: Option<&str>) -> Value {
    let filled: serde_json::Map<String, Value> = table
        .get(key)
        .and_then(toml::Value::as_table)
        .into_iter()
        .flatten()
        .map(|(k, v)| (k.clone(), json!(filled(v.as_str().unwrap(), name, port))))
        .collect();
    Value::Object(filled)
}

fn app_call(app: &str, tool: &str, arguments: Value) -> Command {
    Command::AppCall {
        app: app.into(),
        tool: tool.into(),
        arguments: arguments.to_string(),
    }
}

/// The next approval after `after` the user is asked for.
async fn asked(seen: &mut mpsc::UnboundedReceiver<Seen>, after: u64) -> Approval {
    timeout(LONG_WAIT, async {
        loop {
            if let Some(Seen::Approvals(approvals)) = seen.recv().await
                && let Some(approval) = approvals.into_iter().find(|a| a.id > after)
            {
                return approval;
            }
        }
    })
    .await
    .expect("nobody was asked")
}

async fn done(client: &Client, command: Command, name: &str) {
    let reply = client.call(command).await.unwrap();
    assert!(
        matches!(reply, ServerMessage::Done { .. }),
        "{name}: {reply:?}"
    );
}

/// Puts the hub through one catalogue entry, standing in for its service.
async fn exercise(raw: toml::Table) {
    let name = raw["name"].as_str().unwrap().to_owned();
    let name = name.as_str();
    let home = Home::new(&format!("catalogue-{name}"));
    let dir = home.0.as_path();
    let reads: Vec<String> = strings(&raw, "reads").iter().map(|t| concrete(t)).collect();
    let outward: Vec<String> = strings(&raw, "outward")
        .iter()
        .map(|t| concrete(t))
        .collect();
    let oauth = raw.get("oauth").and_then(toml::Value::as_table);
    let keys: Vec<String> = raw
        .get("secret")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .map(|secret| secret["key"].as_str().unwrap().to_owned())
        .collect();
    let sign_in = match oauth {
        Some(oauth) => SignIn::OAuth {
            registered: oauth.contains_key("client_id"),
        },
        None if !keys.is_empty() => SignIn::Typed,
        None => SignIn::Nothing,
    };
    let hub_served = raw.get("hub").and_then(toml::Value::as_bool) == Some(true);
    let url = raw.get("url").and_then(toml::Value::as_str);
    let path = match url {
        Some(url) => reqwest::Url::parse(url).unwrap().path().to_owned(),
        None => "/mcp".to_owned(),
    };

    // The stand-in, told what the user types in and signs in with.
    let script = dir.join("fake_service.py");
    let config = dir.join("fake_service.json");
    std::fs::write(&script, SERVICE).unwrap();
    let chrome = dir.join("fake-chrome");
    std::fs::write(&chrome, FAKE_CHROME).unwrap();
    std::fs::set_permissions(&chrome, std::fs::Permissions::from_mode(0o755)).unwrap();
    let tools: Vec<Value> = reads
        .iter()
        .map(|t| json!({"name": t, "read": true}))
        .chain(outward.iter().map(|t| json!({"name": t, "read": false})))
        .collect();
    let described = |port: Option<&str>| {
        let oauth = oauth.map(|oauth| {
            let setting = |key: &str| {
                oauth
                    .get(key)
                    .and_then(toml::Value::as_str)
                    .map(|v| filled(v, name, port))
            };
            json!({"client_id": setting("client_id"), "client_secret": setting("client_secret")})
        });
        json!({
            "log": dir.join("service.log"),
            "path": path,
            "tools": tools,
            "headers": filled_table(&raw, "headers", name, port),
            "env": if hub_served { json!({}) } else { filled_table(&raw, "env", name, port) },
            "oauth": oauth,
        })
    };
    // None of what the server is told depends on its port.
    std::fs::write(&config, described(None).to_string()).unwrap();
    let mut over = raw.clone();
    let mut service = None;
    let mut port = None;
    if url.is_some() || hub_served {
        let mut child = tokio::process::Command::new("python3")
            .arg(&script)
            .arg(&config)
            .stdout(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let mut line = String::new();
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        timeout(WAIT, stdout.read_line(&mut line))
            .await
            .unwrap()
            .unwrap();
        port = Some(line.trim().to_owned());
        service = Some(child);
    }
    let port = port.as_deref();
    if let Some(port) = port
        && url.is_some()
    {
        over.insert(
            "url".into(),
            format!("http://127.0.0.1:{port}{path}").into(),
        );
    }
    if over.contains_key("command") {
        let command = [
            "python3",
            &script.display().to_string(),
            &config.display().to_string(),
            "stdio",
        ];
        over.insert("command".into(), command.map(String::from).to_vec().into());
    }
    let mut file = toml::Table::new();
    file.insert("connector".into(), vec![toml::Value::Table(over)].into());
    std::fs::write(dir.join("connectors.toml"), toml::to_string(&file).unwrap()).unwrap();

    let (user, mut seen) = observed(dir, "laptop", true).await;
    wait_for(&mut seen, |s| matches!(s, Seen::Machine(_))).await;
    let addr = std::fs::read_to_string(dir.join("listen")).unwrap();
    done(
        &user,
        Command::AddConnector {
            connector: name.into(),
        },
        name,
    )
    .await;
    let added = connector(&user, name).await;
    assert_eq!(added.oauth, oauth.is_some(), "{name}");
    if sign_in != SignIn::Nothing {
        assert_eq!(added.state, ConnectorState::NeedsSignIn, "{name}");
    }

    // What the user types in goes to the vault; then the browser, if the
    // entry signs in with one, goes to the service and back to the hub.
    for key in &keys {
        let set = Command::SetConnectorSecret {
            connector: name.into(),
            key: key.clone(),
            secret: typed(name, key, port),
        };
        done(&user, set, name).await;
    }
    if let SignIn::OAuth { .. } = sign_in {
        let started = user
            .call(Command::SignIn {
                connector: name.into(),
            })
            .await
            .unwrap();
        let ServerMessage::SignIn {
            url,
            redirect: Some(_),
            ..
        } = started
        else {
            panic!("{name}: no sign-in in a browser: {started:?}");
        };
        let browser = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        let sent = browser.get(&url).send().await.unwrap();
        assert_eq!(sent.status().as_u16(), 302, "{name}");
        let back = sent.headers()["location"].to_str().unwrap().to_owned();
        let landed = browser.get(&back).send().await.unwrap();
        assert_eq!(landed.status().as_u16(), 200, "{name}");
        assert!(connector(&user, name).await.signed_in, "{name}");
    }
    assert_eq!(
        connector(&user, name).await.state,
        ConnectorState::Ready,
        "{name}"
    );

    // What `mph connector check <name>` asks; it says "It works." on Done.
    let check = Command::CheckConnector {
        connector: name.into(),
    };
    done(&user, check, name).await;

    done(&user, create_bot("pal", "opencode", None), name).await;
    let mut bot = Connection::connect(&addr, &pair(dir, "bot:pal", true))
        .await
        .unwrap();

    // Reads run without asking, and come back as text: an embedded
    // resource with its text, an image and a binary resource by their
    // kind, and the credential the service repeated hidden.
    for tool in &reads {
        let read = timeout(LONG_WAIT, bot.call(app_call(name, tool, json!({}))))
            .await
            .unwrap_or_else(|_| panic!("{name}: {tool} did not run at once"))
            .unwrap();
        let ServerMessage::Text { text, .. } = read else {
            panic!("{name}: {tool} did not run: {read:?}");
        };
        let credential = text
            .strip_prefix(&format!("{tool} ok for "))
            .and_then(|rest| {
                rest.strip_suffix(&format!("\ncontents of {tool}\n[image]\n[resource]"))
            })
            .unwrap_or_else(|| panic!("{name}: {text}"));
        match sign_in {
            SignIn::Nothing => assert_eq!(credential, "nobody", "{name}"),
            _ => assert!(credential.ends_with("[hidden]"), "{name}: {credential}"),
        }
    }
    while let Ok(event) = seen.try_recv() {
        if let Seen::Approvals(approvals) = event {
            assert!(approvals.is_empty(), "{name}: a read asked {approvals:?}");
        }
    }
    // An error comes back as the call's failure, in the service's words.
    if let Some(tool) = reads.first() {
        let failed = bot
            .call(app_call(name, tool, json!({"fail": true})))
            .await
            .unwrap();
        let ServerMessage::Failed { message, .. } = failed else {
            panic!("{name}: a failure came back as {failed:?}");
        };
        assert!(
            message.contains(&format!("{tool} failed for ")),
            "{name}: {message}"
        );
        assert!(!message.contains("planted-"), "{name}: {message}");
    }

    // Every outward tool waits for the user, unless it is never done for a
    // bot at all; denied, it is not sent.
    let entry = mphantd::connectors::entry(dir, name).unwrap();
    let mut last = 0;
    for tool in &outward {
        let rule = entry.app.rule(tool, None);
        assert_ne!(rule, Rule::Allow, "{name}: {tool} would run unasked");
        let call = app_call(name, tool, json!({"message": "from the harness"}));
        let reply = match rule {
            Rule::Refuse => bot.call(call).await.unwrap(),
            _ => {
                let (reply, ()) = tokio::join!(bot.call(call), async {
                    let approval = asked(&mut seen, last).await;
                    last = approval.id;
                    assert!(
                        approval.title.starts_with(&format!("{name}: ")),
                        "{name}: {approval:?}"
                    );
                    let deny = Command::Decide {
                        approval: approval.id,
                        allow: false,
                    };
                    done(&user, deny, name).await;
                });
                reply.unwrap()
            }
        };
        let ServerMessage::Failed { message, .. } = reply else {
            panic!("{name}: {tool} was not stopped: {reply:?}");
        };
        let expected = match rule {
            Rule::Refuse => "never done for a bot",
            _ => "the user denied this call",
        };
        assert!(message.contains(expected), "{name}: {tool}: {message}");
    }

    let log = service_log(dir);
    let called: Vec<&str> = log.iter().filter_map(|e| e["call"].as_str()).collect();
    for tool in &reads {
        assert!(
            called.contains(&tool.as_str()),
            "{name}: {tool} never reached the service"
        );
    }
    for tool in &outward {
        assert!(
            !called.contains(&tool.as_str()),
            "{name}: {tool} reached the service"
        );
    }
    assert!(
        log.iter().all(|e| e.get("webhook").is_none()),
        "{name}: a routine started"
    );

    // The sign-in went as the entry declares it: PKCE (the service checks
    // it), its scopes and parameters, a client of the user's or one the hub
    // registered, and renewal once the token ran out.
    if let (SignIn::OAuth { registered }, Some(oauth)) = (sign_in, oauth) {
        let authorized = log
            .iter()
            .find_map(|e| e.get("authorize"))
            .unwrap_or_else(|| panic!("{name}: the browser was never sent to sign in"));
        let scopes = strings(oauth, "scopes");
        let scope = match scopes.is_empty() {
            true => "scripted.read".to_owned(),
            false => scopes.join(" "),
        };
        assert_eq!(authorized["scope"], scope, "{name}");
        for (key, value) in oauth
            .get("params")
            .and_then(toml::Value::as_table)
            .into_iter()
            .flatten()
        {
            assert_eq!(authorized[key], value.as_str().unwrap(), "{name}: {key}");
        }
        let resource = format!("http://127.0.0.1:{}{path}", port.unwrap());
        assert_eq!(authorized["resource"], resource, "{name}");
        let registering = log.iter().any(|e| e.get("register").is_some());
        assert_eq!(registering, !registered, "{name}: registered by the hub");
        let grants: Vec<&str> = log.iter().filter_map(|e| e["token"].as_str()).collect();
        assert_eq!(grants.first(), Some(&"authorization_code"), "{name}");
        assert!(grants.contains(&"refresh_token"), "{name}: {grants:?}");
        assert!(
            log.iter()
                .filter(|e| e.get("token").is_some())
                .all(|e| e["resource"] == resource)
        );
    }

    // Removed and forgotten, nothing the user typed or the service handed
    // out stays on the hub.
    let remove = Command::RemoveConnector {
        connector: name.into(),
        forget: true,
    };
    done(&user, remove, name).await;
    assert_eq!(
        connector(&user, name).await.state,
        ConnectorState::NotAdded,
        "{name}"
    );
    assert_eq!(
        files_holding(dir, "planted-"),
        Vec::<PathBuf>::new(),
        "{name}"
    );
    let vault = std::fs::read_to_string(dir.join("vault-secrets.json")).unwrap_or_default();
    assert!(
        !vault.contains("planted-"),
        "{name}: the vault still holds {vault}"
    );
    drop(service);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_catalogue_entry_works_against_a_stand_in_for_its_service() {
    let catalogue: toml::Table = toml::from_str(CATALOGUE).unwrap();
    let entries: Vec<toml::Table> = catalogue["connector"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry.as_table().unwrap().clone())
        .collect();
    futures_util::future::join_all(entries.into_iter().map(exercise)).await;
}
