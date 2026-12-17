//! App calls and the rules that decide whether they run.

use super::*;

#[tokio::test]
async fn harmless_app_call_runs_at_once_with_the_vault_secret() {
    let home = Home::new("app");
    install_app(&home.0);
    let (client, _seen) = observed(&home.0, "laptop", true).await;

    let ServerMessage::Text { text, .. } = client.call(Command::Apps).await.unwrap() else {
        panic!("apps were not listed");
    };
    assert_eq!(text, "mail");

    let read = client
        .call(app_call("read_note", r#"{"id": 7}"#))
        .await
        .unwrap();
    let ServerMessage::Text { text, .. } = read else {
        panic!("the call did not run: {read:?}");
    };
    assert_eq!(text, "read_note ok token=[hidden]");
    assert_eq!(app_calls(&home.0), "read_note {\"id\": 7}\n");

    let tools = Command::AppTools { app: "mail".into() };
    let ServerMessage::Text { text, .. } = client.call(tools).await.unwrap() else {
        panic!("tools were not described");
    };
    assert!(
        text.contains("\"send_mail\"") && text.contains("inputSchema"),
        "{text}"
    );

    let unknown = refusal(&client, app_call("fax", "{}")).await;
    assert!(unknown.contains("has no tool `fax`"), "{unknown}");
    let malformed = refusal(&client, app_call("read_note", "[1]")).await;
    assert_eq!(malformed, "the arguments must be a JSON object");
    let missing = Command::AppTools {
        app: "calendar".into(),
    };
    assert!(
        refusal(&client, missing)
            .await
            .contains("no app named `calendar`")
    );
}

#[tokio::test]
async fn outward_app_call_waits_until_the_user_allows_it() {
    let home = Home::new("appask");
    install_app(&home.0);
    let (user, mut seen) = observed(&home.0, "laptop", true).await;
    wait_for(&mut seen, |s| matches!(s, Seen::Machine(_))).await;
    let addr = std::fs::read_to_string(home.0.join("listen")).unwrap();
    // Apps are reached as a bot that exists.
    user.call(create_bot("mail", "opencode", None))
        .await
        .unwrap();
    let bot_code = pair(&home.0, "bot:mail", true);

    let mut bot = Connection::connect(&addr, &bot_code).await.unwrap();
    let send = app_call("send_mail", r#"{"to": "boss@example.com"}"#);
    let sending = tokio::spawn(async move { bot.call(send).await });

    let approval = waiting_approval(&mut seen).await;
    assert_eq!(approval.bot.as_deref(), Some("mail"));
    assert_eq!(approval.title, "mail: send_mail");
    assert!(
        approval.detail.contains("boss@example.com"),
        "{}",
        approval.detail
    );
    // Nothing has been sent while the user has not answered.
    assert_eq!(app_calls(&home.0), "");

    // The bot cannot approve its own request.
    let mut same_bot = Connection::connect(&addr, &bot_code).await.unwrap();
    let own = Command::Decide {
        approval: approval.id,
        allow: true,
    };
    let ServerMessage::Failed { message, .. } = same_bot.call(own).await.unwrap() else {
        panic!("a bot answered an approval");
    };
    assert_eq!(message, "bots cannot answer approvals");
    assert_eq!(app_calls(&home.0), "");

    let allow = Command::Decide {
        approval: approval.id,
        allow: true,
    };
    assert!(matches!(
        user.call(allow).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    let sent = timeout(WAIT, sending).await.unwrap().unwrap().unwrap();
    let ServerMessage::Text { text, .. } = sent else {
        panic!("the allowed call did not run: {sent:?}");
    };
    assert_eq!(text, "send_mail ok token=[hidden]");
    assert_eq!(
        app_calls(&home.0),
        "send_mail {\"to\": \"boss@example.com\"}\n"
    );
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::Approvals(a) if a.is_empty()),
    )
    .await;

    // Answering twice is refused.
    let again = Command::Decide {
        approval: approval.id,
        allow: true,
    };
    assert!(refusal(&user, again).await.contains("no such approval"));
}

#[tokio::test]
async fn a_decision_reaches_its_device_before_the_answer() {
    let home = Home::new("decidefirst");
    install_app(&home.0);
    let addr = start_hub(&home.0).await;
    let mut laptop = Connection::connect(&addr, &pair(&home.0, "laptop", true))
        .await
        .unwrap();
    laptop
        .call(create_bot("mail", "opencode", None))
        .await
        .unwrap();
    let mut bot = Connection::connect(&addr, &pair(&home.0, "bot:mail", true))
        .await
        .unwrap();
    let send = app_call("send_mail", r#"{"to": "boss@example.com"}"#);
    let sending = tokio::spawn(async move { bot.call(send).await });
    let approval = timeout(WAIT, async {
        loop {
            if let ServerMessage::Approvals { mut approvals } = laptop.recv().await.unwrap()
                && let Some(approval) = approvals.pop()
            {
                return approval;
            }
        }
    })
    .await
    .expect("the call never waited for approval");

    let decide = Command::Decide {
        approval: approval.id,
        allow: true,
    };
    let sent = laptop.send(decide).await.unwrap();
    let mut heard = None;
    let answer = timeout(WAIT, async {
        loop {
            match laptop.recv().await.unwrap() {
                ServerMessage::Approvals { approvals } => heard = Some(approvals),
                answer if answer.reply_id() == Some(sent) => return answer,
                _ => {}
            }
        }
    })
    .await
    .expect("the decision was not answered");
    assert!(matches!(answer, ServerMessage::Done { .. }), "{answer:?}");
    let left = heard.expect("no approvals came before the answer");
    assert!(left.iter().all(|a| a.id != approval.id), "{left:?}");
    timeout(WAIT, sending).await.unwrap().unwrap().unwrap();
}

#[tokio::test]
async fn hand_added_app_asks_before_creating_but_lists_at_once() {
    let home = Home::new("appcreate");
    install_app(&home.0);
    let (user, mut seen) = observed(&home.0, "laptop", true).await;
    wait_for(&mut seen, |s| matches!(s, Seen::Machine(_))).await;
    let addr = std::fs::read_to_string(home.0.join("listen")).unwrap();
    user.call(create_bot("mail", "opencode", None))
        .await
        .unwrap();
    let bot_code = pair(&home.0, "bot:mail", true);
    let mut bot = Connection::connect(&addr, &bot_code).await.unwrap();

    let listed = bot.call(app_call("list_folders", "{}")).await.unwrap();
    let ServerMessage::Text { text, .. } = listed else {
        panic!("listing did not run at once: {listed:?}");
    };
    assert_eq!(text, "list_folders ok token=[hidden]");

    let creating = tokio::spawn(async move {
        bot.call(app_call("create_folder", r#"{"name": "x"}"#))
            .await
    });
    let approval = waiting_approval(&mut seen).await;
    assert_eq!(approval.title, "mail: create_folder");
    assert_eq!(app_calls(&home.0), "list_folders {}\n");

    let allow = Command::Decide {
        approval: approval.id,
        allow: true,
    };
    user.call(allow).await.unwrap();
    let created = timeout(WAIT, creating).await.unwrap().unwrap().unwrap();
    assert!(
        matches!(&created, ServerMessage::Text { text, .. } if text == "create_folder ok token=[hidden]"),
        "{created:?}"
    );
    assert_eq!(
        app_calls(&home.0),
        "list_folders {}\ncreate_folder {\"name\": \"x\"}\n"
    );
}

#[tokio::test]
async fn denied_and_abandoned_app_calls_never_run() {
    let home = Home::new("appdeny");
    install_app(&home.0);
    let (user, mut seen) = observed(&home.0, "laptop", true).await;
    wait_for(&mut seen, |s| matches!(s, Seen::Machine(_))).await;
    let addr = std::fs::read_to_string(home.0.join("listen")).unwrap();
    user.call(create_bot("mail", "opencode", None))
        .await
        .unwrap();
    let bot_code = pair(&home.0, "bot:mail", true);

    // Denied: the tool declares itself destructive, so it asks too.
    let mut bot = Connection::connect(&addr, &bot_code).await.unwrap();
    let wiping = tokio::spawn(async move { bot.call(app_call("wipe", "{}")).await });
    let approval = waiting_approval(&mut seen).await;
    assert_eq!(approval.title, "mail: wipe");
    let deny = Command::Decide {
        approval: approval.id,
        allow: false,
    };
    user.call(deny).await.unwrap();
    let denied = timeout(WAIT, wiping).await.unwrap().unwrap().unwrap();
    let ServerMessage::Failed { message, .. } = denied else {
        panic!("a denied call ran: {denied:?}");
    };
    assert_eq!(message, "the user denied this call");

    // Abandoned: the bot goes away while its request is pending.
    let mut bot = Connection::connect(&addr, &bot_code).await.unwrap();
    bot.send(app_call("send_mail", "{}")).await.unwrap();
    waiting_approval(&mut seen).await;
    drop(bot);
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::Approvals(a) if a.is_empty()),
    )
    .await;

    assert_eq!(app_calls(&home.0), "");
}

#[tokio::test]
async fn paying_is_refused_without_asking() {
    let home = Home::new("apppay");
    install_app(&home.0);
    let (client, mut seen) = observed(&home.0, "laptop", true).await;

    let message = refusal(&client, app_call("pay_invoice", r#"{"amount": 100}"#)).await;
    assert_eq!(
        message,
        "`pay_invoice` is never done for a bot; ask the user to do it themselves"
    );
    assert_eq!(app_calls(&home.0), "");
    // The user was not bothered either.
    while let Ok(event) = seen.try_recv() {
        assert!(
            !matches!(&event, Seen::Approvals(a) if !a.is_empty()),
            "{event:?}"
        );
    }
}
