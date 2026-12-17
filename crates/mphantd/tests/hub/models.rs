//! Bots that call a model API directly.

use super::*;

#[tokio::test]
async fn meta_bot_calls_the_model_api_with_its_own_key() {
    let home = Home::new("meta");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    let meta = || async {
        match client.call(Command::Engines).await.unwrap() {
            ServerMessage::Engines { engines, .. } => {
                engines.into_iter().find(|e| e.name == "meta").unwrap()
            }
            other => panic!("expected the engines, got {other:?}"),
        }
    };
    let listed = meta().await;
    assert_eq!(
        (listed.kind, listed.ready),
        (mphant_protocol::EngineKind::Provider, false)
    );
    let secret = Command::SetSecret {
        name: "meta".into(),
        secret: "mk-test".into(),
    };
    assert!(matches!(
        client.call(secret).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    assert!(meta().await.ready);

    // Meta's address replaced by the fake's, keeping the name's key.
    let (_provider, port) = fake_provider(&home.0).await;
    let created = client
        .call(create_bot("pal", "opencode", None))
        .await
        .unwrap();
    assert!(matches!(created, ServerMessage::Done { .. }), "{created:?}");
    let manifest = format!(
        "title = \"Pal\"\nengine = \"meta\"\nmodel = \"muse-spark-1.3\"\nkey = \"meta\"\nbase_url = \"http://127.0.0.1:{port}/v1\"\n"
    );
    std::fs::write(home.0.join("bots/pal/bot.toml"), manifest).unwrap();

    client.call(say("hello")).await.unwrap();
    assert_eq!(bot_says(&mut seen).await, ["User: hello", "Hi there"]);
    let request = &provider_log(&home.0)[0];
    assert_eq!(request["path"], "/v1/chat/completions");
    assert_eq!(request["auth"], "Bearer mk-test");
    let body = &request["body"];
    assert_eq!(body["model"], "muse-spark-1.3");
    assert_eq!(body["stream"], true);
    let messages = body["messages"].as_array().unwrap();
    assert_eq!(messages[0]["role"], "system");
    let last = messages.last().unwrap();
    assert_eq!(last["role"], "user");
    assert!(
        last["content"].as_str().unwrap().ends_with("hello"),
        "{last}"
    );
    assert!(
        body["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tool| tool["function"]["name"] == "remember"),
        "{body}"
    );
}

#[tokio::test]
async fn model_bot_answers_with_the_tools_the_hub_gives_it() {
    let home = Home::new("model");
    install_app(&home.0);
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    let _provider = create_model_bot(&client, &home.0).await;

    client.call(say("hello")).await.unwrap();
    assert_eq!(bot_says(&mut seen).await, ["User: hello", "Hi there"]);
    let request = &provider_log(&home.0)[0];
    assert_eq!(request["path"], "/v1/chat/completions");
    assert_eq!(request["auth"], "Bearer sk-test");
    assert_eq!(request["body"]["model"], "test-model");
    let system = request["body"]["messages"][0]["content"].as_str().unwrap();
    assert!(
        system.contains("# Pal") && system.contains("Sort my inbox."),
        "{system}"
    );
    // It is offered its own tools and the app's, and nothing like a shell.
    let offered: Vec<&str> = request["body"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["function"]["name"].as_str().unwrap())
        .collect();
    let expected = [
        "remember",
        "notify",
        "routine_set",
        "routine_remove",
        "routine_list",
        "session_list",
        "session_read",
        "session_prompt",
        "mail__read_note",
        "mail__send_mail",
        "mail__pay_invoice",
        "mail__wipe",
        "mail__list_folders",
        "mail__create_folder",
    ];
    assert_eq!(offered, expected);

    // A harmless app tool runs at once and its result goes back to the model.
    client.call(say("read the note")).await.unwrap();
    assert_eq!(
        bot_says(&mut seen).await,
        [
            "User: read the note",
            "Action: mail: read_note",
            "Result: read_note ok token=[hidden]"
        ]
    );
    assert_eq!(app_calls(&home.0), "read_note {\"id\": 7}\n");
    // The model saw the earlier exchange again.
    let log = provider_log(&home.0);
    let replayed: Vec<&str> = log[1]["body"]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .skip(1)
        .map(|m| m["content"].as_str().unwrap())
        .collect();
    assert_eq!(replayed, ["hello", "Hi there", "read the note"]);

    // What it remembers is in its instructions from then on.
    client.call(say("remember my tea")).await.unwrap();
    assert_eq!(
        bot_says(&mut seen).await[1..],
        ["Action: Remember a fact", "Result: Remembered."]
    );
    let memory = std::fs::read_to_string(home.0.join("bots/pal/MEMORY.md")).unwrap();
    assert_eq!(memory, "- likes hojicha\n");
    client.call(say("hello")).await.unwrap();
    bot_says(&mut seen).await;
    let log = provider_log(&home.0);
    let system = log.last().unwrap()["body"]["messages"][0]["content"]
        .as_str()
        .unwrap();
    assert!(system.contains("- likes hojicha"), "{system}");
}

#[tokio::test]
async fn reasoning_sent_apart_stays_out_of_the_chat_and_goes_back_to_the_model() {
    let home = Home::new("modelthinks");
    install_app(&home.0);
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    let _provider = create_model_bot(&client, &home.0).await;
    let manifest = home.0.join("bots/pal/bot.toml");
    let thinking = std::fs::read_to_string(&manifest)
        .unwrap()
        .replace("test-model", "thinker");
    std::fs::write(&manifest, thinking).unwrap();

    // The model reasons before the tool call and again before its answer.
    // Neither is shown, and the provider, which refuses a tool result whose
    // call comes back without its reasoning, takes the second request.
    client.call(say("read the note")).await.unwrap();
    assert_eq!(
        bot_says(&mut seen).await,
        [
            "User: read the note",
            "Action: mail: read_note",
            "Result: read_note ok token=[hidden]"
        ]
    );
    client.call(say("hello")).await.unwrap();
    assert_eq!(bot_says(&mut seen).await, ["User: hello", "Hi there"]);
    assert!(
        history(&client)
            .await
            .iter()
            .all(|m| !m.text.contains("THOUGHT"))
    );

    // Every message of the model went back with the reasoning that led to it.
    let log = provider_log(&home.0);
    let returned: Vec<(&str, &str)> = log[2]["body"]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["role"] == "assistant")
        .map(|m| {
            (
                m["content"].as_str().unwrap_or("(a tool call)"),
                m["reasoning_content"].as_str().unwrap(),
            )
        })
        .collect();
    let thought = "SECRET THOUGHT: what do they want?";
    assert_eq!(
        returned,
        [
            ("(a tool call)", thought),
            ("Result: read_note ok token=[hidden]", thought)
        ]
    );
}

#[tokio::test]
async fn model_bot_cannot_send_without_the_user() {
    let home = Home::new("modelask");
    install_app(&home.0);
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    let _provider = create_model_bot(&client, &home.0).await;

    client.call(say("send it")).await.unwrap();
    let approval = waiting_approval(&mut seen).await;
    assert_eq!(
        (approval.bot.as_deref(), approval.title.as_str()),
        (Some("pal"), "mail: send_mail")
    );
    assert!(
        approval.detail.contains("boss@example.com"),
        "{}",
        approval.detail
    );
    let deny = Command::Decide {
        approval: approval.id,
        allow: false,
    };
    client.call(deny).await.unwrap();
    // The model is told, and nothing was sent. The line is the user's
    // decision, as with a harness bot, not a failed action or a problem.
    assert_eq!(
        bot_says(&mut seen).await,
        [
            "Action: You denied mail: send_mail",
            "Result: error: the user denied this call"
        ]
    );
    assert_eq!(app_calls(&home.0), "");
    let kept = history(&client).await;
    assert!(
        kept.iter().all(|m| !m.failed && m.role != Role::Problem),
        "{kept:?}"
    );
}

#[tokio::test]
async fn provider_failure_is_told_plainly_and_forgotten() {
    let home = Home::new("modelfail");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    let _provider = create_model_bot(&client, &home.0).await;

    client.call(say("broken")).await.unwrap();
    let said = bot_says(&mut seen).await;
    let sentence = "mine did not accept the key. Check it or add a new one, then try again.";
    assert_eq!(
        said,
        ["User: broken".to_owned(), format!("Problem: {sentence}")]
    );
    let (_, problem) = last_problem(&client).await;
    let add_key = Problem {
        kind: ProblemKind::KeyRefused,
        retry: false,
        fix: Some(Fix::AddKey),
        secret: Some("llm".into()),
        voice: false,
    };
    assert_eq!(problem, add_key);
    // The details have the provider's answer, but not the key it quoted.
    let detail = details(&client, None).await;
    assert_eq!(
        detail,
        "the API key was refused: the provider answered 401 Unauthorized: \
         {\"error\": {\"message\": \"bad key: Bearer [hidden]\"}}"
    );
    let on_disk = std::fs::read_to_string(home.0.join("bots/pal/problems.jsonl")).unwrap();
    assert!(
        !on_disk.contains("sk-test") && !said.concat().contains("sk-test"),
        "{on_disk}"
    );

    // The failed turn is not part of what the model is shown next.
    client.call(say("hello")).await.unwrap();
    assert_eq!(bot_says(&mut seen).await, ["User: hello", "Hi there"]);
    let log = provider_log(&home.0);
    assert_eq!(log[1]["body"]["messages"].as_array().unwrap().len(), 2);

    // Each way a provider fails has its own words and its own way out.
    for (said, kind, retry, fix, starts) in [
        (
            "empty",
            ProblemKind::Quota,
            false,
            Some(Fix::ChangeEngine),
            "Your mine account has run out of credit",
        ),
        (
            "busy",
            ProblemKind::RateLimited,
            true,
            None,
            "mine is getting too many requests right now.",
        ),
        (
            "nomodel",
            ProblemKind::UnknownModel,
            false,
            Some(Fix::ChangeEngine),
            "mine does not know the model",
        ),
        (
            "taboo",
            ProblemKind::Refused,
            false,
            None,
            "mine declined to answer this.",
        ),
    ] {
        client.call(say(said)).await.unwrap();
        bot_says(&mut seen).await;
        let (message, problem) = last_problem(&client).await;
        assert_eq!(
            (problem.kind, problem.retry, problem.fix),
            (kind, retry, fix),
            "{said}"
        );
        assert!(message.text.starts_with(starts), "{}", message.text);
    }
    // A reply that ran into the length limit is still what the model said.
    client.call(say("essay")).await.unwrap();
    let cut = bot_says(&mut seen).await;
    assert_eq!(cut[1], "It was a dark and");
    assert!(
        cut[2].starts_with("Problem: The reply was cut short"),
        "{}",
        cut[2]
    );
    client.call(say("hello")).await.unwrap();
    bot_says(&mut seen).await;
    let log = provider_log(&home.0);
    let shown: Vec<&str> = log.last().unwrap()["body"]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["content"].as_str())
        .collect();
    assert!(
        shown.contains(&"It was a dark and") && !shown.contains(&"taboo"),
        "{shown:?}"
    );

    // A provider nobody answers at is a matter of the network.
    let manifest = home.0.join("bots/pal/bot.toml");
    let reachable = std::fs::read_to_string(&manifest).unwrap();
    let port = reachable
        .split("127.0.0.1:")
        .nth(1)
        .unwrap()
        .split('/')
        .next()
        .unwrap();
    std::fs::write(&manifest, reachable.replace(port, "1")).unwrap();
    client.call(say("hello")).await.unwrap();
    bot_says(&mut seen).await;
    let (message, problem) = last_problem(&client).await;
    assert_eq!((problem.kind, problem.retry), (ProblemKind::Network, true));
    assert!(
        message.text.starts_with("mine could not be reached."),
        "{}",
        message.text
    );
    std::fs::write(&manifest, reachable).unwrap();

    // Without its key the bot says which key to add.
    std::fs::remove_file(home.0.join("vault-secrets.json")).unwrap();
    client.call(say("hello")).await.unwrap();
    let said = bot_says(&mut seen).await;
    assert_eq!(
        said[1],
        "Problem: There is no key for mine yet. Add your mine key, then try again."
    );
    let (_, problem) = last_problem(&client).await;
    assert_eq!(
        problem,
        Problem {
            kind: ProblemKind::KeyMissing,
            ..add_key
        }
    );
}

#[tokio::test]
async fn trying_again_answers_the_failed_message_where_it_belongs() {
    let home = Home::new("retry");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    let _provider = create_model_bot(&client, &home.0).await;

    // The provider fails once. While the problem is the last thing in the
    // conversation, trying again answers the message in place.
    client.call(say("flaky")).await.unwrap();
    bot_says(&mut seen).await;
    let (_, problem) = last_problem(&client).await;
    assert_eq!(
        (problem.kind, problem.retry),
        (ProblemKind::Unavailable, true)
    );
    let asked = history(&client).await[0].seq;
    assert_eq!(retry(&client, None).await, asked);
    assert_eq!(bot_says(&mut seen).await, ["Better now"]);

    // After more was said, the failed message is repeated at the end, so
    // its answer does not stand under another question.
    client.call(say("wobbly")).await.unwrap();
    bot_says(&mut seen).await;
    let (failed, _) = last_problem(&client).await;
    client.call(say("hello")).await.unwrap();
    assert_eq!(bot_says(&mut seen).await, ["User: hello", "Hi there"]);
    let repeated = retry(&client, Some(failed.seq)).await;
    assert_eq!(bot_says(&mut seen).await, ["User: wobbly", "Better now"]);
    let kept = history(&client).await;
    let texts: Vec<&str> = kept.iter().map(|m| m.text.as_str()).collect();
    assert_eq!(
        texts[texts.len() - 4..],
        ["hello", "Hi there", "wobbly", "Better now"]
    );
    assert_eq!(kept[kept.len() - 2].seq, repeated);
    // The model was asked the same thing both times, and nothing else.
    let asked: Vec<&str> = provider_log(&home.0)
        .iter()
        .map(|request| {
            request["body"]["messages"]
                .as_array()
                .unwrap()
                .last()
                .unwrap()["content"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .map(|said| if said == "wobbly" { "wobbly" } else { "other" })
        .collect();
    assert_eq!(asked.iter().filter(|said| **said == "wobbly").count(), 2);

    // Reading the details is reading; trying again is taking part.
    let addr = std::fs::read_to_string(home.0.join("listen")).unwrap();
    let mut tablet = Connection::connect(&addr, &pair(&home.0, "tablet", false))
        .await
        .unwrap();
    let detail = Command::ProblemDetail {
        bot: "pal".into(),
        problem: Some(failed.seq),
    };
    let ServerMessage::Text { text, .. } = tablet.call(detail).await.unwrap() else {
        panic!("a read-only device could not read the details");
    };
    assert!(text.contains("the provider answered 500"), "{text}");
    let again = Command::Retry {
        bot: "pal".into(),
        problem: None,
    };
    let ServerMessage::Failed { message, .. } = tablet.call(again).await.unwrap() else {
        panic!("a read-only device had the bot try again");
    };
    assert_eq!(message, "this device is paired read-only");

    // A new conversation has no problems to look back at.
    let over = Command::NewChat { bot: "pal".into() };
    client.call(over).await.unwrap();
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::Cleared(bot) if bot == "pal"),
    )
    .await;
    let none = Command::Retry {
        bot: "pal".into(),
        problem: None,
    };
    assert_eq!(
        refusal(&client, none).await,
        "this bot has had no problem in this conversation"
    );
}

#[tokio::test]
async fn model_is_handed_a_tool_result_cut_to_size() {
    let home = Home::new("model-cut");
    install_app(&home.0);
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    let _provider = create_model_bot(&client, &home.0).await;
    let handed = |home: &Path| {
        let request = provider_log(home).pop().unwrap();
        let last = request["body"]["messages"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()
            .clone();
        assert_eq!(last["role"], "tool");
        last["content"].as_str().unwrap().to_owned()
    };

    // A small result goes as it is.
    client.call(say("read the note")).await.unwrap();
    bot_says(&mut seen).await;
    assert_eq!(handed(&home.0), "read_note ok token=[hidden]");

    // 80 000 bytes of two-byte characters after the prefix are cut at 64 KiB.
    client.call(say("bulky")).await.unwrap();
    bot_says(&mut seen).await;
    let content = handed(&home.0);
    let prefix = "read_note ok token=[hidden]";
    let total = prefix.len() + 80_000;
    let (kept, note) = content.split_once("\n\n").unwrap();
    assert!(kept.starts_with(prefix), "{}", &kept[..40]);
    assert!(kept.len() <= 64 * 1024 && kept.len() > 64 * 1024 - 2);
    assert_eq!(
        note,
        format!(
            "[The result was cut here: {} more bytes were left out.]",
            total - kept.len()
        )
    );
}
