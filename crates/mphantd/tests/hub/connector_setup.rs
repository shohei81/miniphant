//! Adding, signing in to and choosing connectors.

use super::*;

/// A connector the hub's own catalogue file adds: the fake app, started
/// with the key the user types in.
fn catalogue_fake_app(home: &Path) {
    let catalogue = format!(
        "[[connector]]\nname = \"notes\"\ntitle = \"Notes\"\ndescription = \"Notes and mail.\"\nkind = \"notes\"\n\
         command = {}\nenv = {{ MAIL_TOKEN = \"secret:token\" }}\nask = [\"read_*\"]\n\
         [[connector.secret]]\nkey = \"token\"\nlabel = \"Token\"\nhelp = \"Any.\"\n",
        fake_app(home),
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

#[tokio::test]
async fn connector_is_signed_in_to_in_a_browser_and_kept_signed_in() {
    let home = Home::new("oauth");
    // A service with its own MCP server and sign-in; see `fakes`.
    let (_service, port) = serve_fake("tasks", &[&home.0.join("service.log")]).await;
    let catalogue = format!(
        "[[connector]]\nname = \"tasks\"\ntitle = \"Tasks\"\nkind = \"tasks\"\nurl = \"http://127.0.0.1:{port}/mcp\"\n[connector.oauth]\n",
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
