//! Bots run by a harness: conversations, permission requests and turns
//! that end badly.

use super::*;

#[tokio::test]
async fn harness_bot_answers_in_a_conversation_the_hub_keeps() {
    let home = Home::new("chat");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    create_fake_bot(&client, &home.0).await;

    assert!(matches!(
        client.call(say("hi")).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    let said = bot_says(&mut seen).await;
    assert_eq!(
        said,
        [
            "User: hi",
            "Hello there",
            "Action: look around",
            "You said: hi"
        ]
    );

    // The first prompt of a session tells the harness who the bot is and how
    // to reach the hub; the session is remembered for later.
    let log = agent_log(&home.0);
    let bot_dir = home.0.join("bots/pal");
    assert_eq!(log[0], ["new", bot_dir.to_str().unwrap()]);
    assert_eq!(log[1].len(), 3, "{:?}", log[1]);
    assert!(
        log[1][1].contains("# Pal") && log[1][1].contains("Sort my inbox."),
        "{}",
        log[1][1]
    );
    assert!(
        log[1][1].contains("/opt/mphant/bin/mph notify"),
        "{}",
        log[1][1]
    );
    assert_eq!(log[1][2], "hi");
    assert_eq!(
        std::fs::read_to_string(bot_dir.join("session")).unwrap(),
        "first-session"
    );

    // Later prompts carry only what was said.
    client.call(say("and again")).await.unwrap();
    assert_eq!(
        bot_says(&mut seen).await.last().unwrap(),
        "You said: and again"
    );
    assert_eq!(agent_log(&home.0)[2], ["prompt", "and again"]);

    // Any device can read the whole conversation, in order.
    let kept = history(&client).await;
    let texts: Vec<&str> = kept.iter().map(|m| m.text.as_str()).collect();
    let expected = [
        "hi",
        "Hello there",
        "look around",
        "You said: hi",
        "and again",
        "Hello there",
        "look around",
        "You said: and again",
    ];
    assert_eq!(texts, expected);
    assert!(kept.windows(2).all(|pair| pair[0].seq < pair[1].seq));
    assert!(kept.iter().all(|m| m.done));

    // A harness that was restarted continues its session: it is not told who
    // it is again, and what it replays is not shown twice.
    point_at_fake_agent(&home.0, "restarted");
    client.call(say("still there?")).await.unwrap();
    assert_eq!(
        bot_says(&mut seen).await,
        [
            "User: still there?",
            "Hello there",
            "Action: look around",
            "You said: still there?"
        ]
    );
    let log = agent_log(&home.0);
    assert_eq!(
        log[3..],
        [
            vec!["load", "first-session"],
            vec!["prompt", "still there?"]
        ]
    );

    // The harness reaches the hub as the bot, with a link of its own, and
    // loses it when the bot is removed.
    let link: mphant_protocol::PairingLink = std::fs::read_to_string(bot_dir.join(".mphant/login"))
        .unwrap()
        .parse()
        .unwrap();
    let mut bot = Connection::connect(&link.addr, &link.code).await.unwrap();
    let notify = Command::Notify {
        title: "Done".into(),
        body: "Inbox sorted".into(),
    };
    assert!(matches!(
        bot.call(notify).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::Notice(n) if n.bot.as_deref() == Some("pal") && n.title == "Done"),
    )
    .await;
    let remove = Command::RemoveBot { bot: "pal".into() };
    assert!(matches!(
        client.call(remove).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::Bots(bots) if bots.is_empty()),
    )
    .await;
    assert!(!bot_dir.exists());
    let again = Connection::connect(&link.addr, &link.code).await;
    assert!(matches!(again, Err(Error::Rejected)), "{:?}", again.err());
}

#[tokio::test]
async fn harness_permission_request_is_decided_by_the_user() {
    let home = Home::new("chatask");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    create_fake_bot(&client, &home.0).await;

    for (allow, outcome) in [
        (false, ["Action: You denied rm -rf build", "kept"]),
        (true, ["Action: rm -rf build", "deleted"]),
    ] {
        client.call(say("do the danger thing")).await.unwrap();
        let approval = waiting_approval(&mut seen).await;
        assert_eq!(approval.bot.as_deref(), Some("pal"));
        assert_eq!(approval.title, "rm -rf build");
        assert!(
            approval.detail.contains("rm -rf build"),
            "{}",
            approval.detail
        );
        let decide = Command::Decide {
            approval: approval.id,
            allow,
        };
        assert!(matches!(
            client.call(decide).await.unwrap(),
            ServerMessage::Done { .. }
        ));
        let said = bot_says(&mut seen).await;
        assert_eq!(said[said.len() - 2..], outcome);
    }

    // A harness that ends the turn on a denial, or fails the step and says
    // nothing more, shows the user's decision and no problem.
    for asked in ["danger, then give up", "danger, then fail"] {
        client.call(say(asked)).await.unwrap();
        let approval = waiting_approval(&mut seen).await;
        let decide = Command::Decide {
            approval: approval.id,
            allow: false,
        };
        client.call(decide).await.unwrap();
        assert_eq!(
            bot_says(&mut seen).await,
            ["Action: You denied rm -rf build"],
            "{asked}"
        );
    }
    // Marked, so an engine taking over reads it as the user's decision.
    let denials = history(&client)
        .await
        .into_iter()
        .filter(|m| m.text.starts_with("You denied"));
    assert!(denials.clone().count() == 3 && denials.clone().all(|m| m.mark == Some(Mark::Denied)));
    let problems: Vec<_> = history(&client)
        .await
        .into_iter()
        .filter(|m| m.role == Role::Problem)
        .collect();
    assert!(problems.is_empty(), "{problems:?}");
    // The conversation goes on with the same harness.
    client.call(say("hi")).await.unwrap();
    assert_eq!(bot_says(&mut seen).await.last().unwrap(), "You said: hi");
    assert_eq!(
        agent_log(&home.0)
            .iter()
            .filter(|entry| entry[0] == "new")
            .count(),
        1
    );
}

#[tokio::test]
async fn harness_approval_form_is_decided_by_the_user() {
    let home = Home::new("chatform");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    create_fake_bot(&client, &home.0).await;

    for (allow, outcome) in [
        (
            false,
            ["Action: You denied write: notes.txt", "not written"],
        ),
        (true, ["Action: write: notes.txt", "written"]),
    ] {
        client.call(say("jot it down")).await.unwrap();
        let approval = waiting_approval(&mut seen).await;
        assert_eq!(approval.bot.as_deref(), Some("pal"));
        assert_eq!(approval.title, "write: notes.txt");
        // What the call is given, rather than the form's words.
        assert!(
            approval.detail.contains("\"content\": \"hi\""),
            "{}",
            approval.detail
        );
        let decide = Command::Decide {
            approval: approval.id,
            allow,
        };
        client.call(decide).await.unwrap();
        let said = bot_says(&mut seen).await;
        assert_eq!(said[said.len() - 2..], outcome);
        let written = home.0.join("bots/pal/notes.txt").exists();
        assert_eq!(written, allow);
    }
    // A form asking anything else is declined, the user never asked.
    let questions: Vec<_> = agent_log(&home.0)
        .into_iter()
        .filter(|entry| entry[0] == "question")
        .collect();
    assert_eq!(
        questions,
        [["question", "decline"], ["question", "decline"]]
    );
}

#[tokio::test]
async fn harness_is_put_in_the_mode_in_which_it_asks_on_every_session() {
    let home = Home::new("chatmode");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    create_fake_bot(&client, &home.0).await;
    point_at_careful_fake_agent(&home.0, "");

    // Before it is given anything to do.
    client.call(say("hi")).await.unwrap();
    assert_eq!(bot_says(&mut seen).await.last().unwrap(), "You said: hi");
    let log = agent_log(&home.0);
    assert_eq!(log[1], ["mode", "first-session", "careful"]);
    assert_eq!(log[2][0], "prompt");

    // A continued session may have been left in another mode.
    point_at_careful_fake_agent(&home.0, "restarted");
    client.call(say("still there?")).await.unwrap();
    bot_says(&mut seen).await;
    let log = agent_log(&home.0);
    assert_eq!(
        log[3..5],
        [
            vec!["load", "first-session"],
            vec!["mode", "first-session", "careful"]
        ]
    );

    // One that leaves it in the middle of a turn is put back at once.
    client.call(say("drift away")).await.unwrap();
    assert_eq!(bot_says(&mut seen).await.last().unwrap(), "still here");
    assert_eq!(
        agent_log(&home.0).last().unwrap(),
        &["mode", "first-session", "careful"]
    );
}

#[tokio::test]
async fn harness_that_will_not_ask_is_given_nothing_to_do() {
    let home = Home::new("chatstubborn");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    create_fake_bot(&client, &home.0).await;
    point_at_careful_fake_agent(&home.0, "stubborn");

    client.call(say("delete everything")).await.unwrap();
    let said = bot_says(&mut seen).await;
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(
        said[1].starts_with("Problem: Something went wrong"),
        "{said:?}"
    );
    let log = agent_log(&home.0);
    assert!(log.iter().all(|entry| entry[0] != "prompt"), "{log:?}");
    assert_eq!(log.last().unwrap(), &["mode", "first-session", "careful"]);
    let why = details(&client, None).await;
    assert!(
        why.contains("would not switch to its mode `careful`"),
        "{why}"
    );
    // The session is not kept, so the next one is told who the bot is.
    assert!(!home.0.join("bots/pal/session").exists());

    // One that gives in once and then leaves the mode for good is shut
    // down in the middle of its turn.
    point_at_careful_fake_agent(&home.0, "fickle");
    client.call(say("drift away")).await.unwrap();
    let said = bot_says(&mut seen).await;
    assert!(said.last().unwrap().starts_with("Problem: "), "{said:?}");
    assert!(!said.iter().any(|s| s == "still here"), "{said:?}");
    let why = details(&client, None).await;
    assert!(why.contains("would not go back to `careful`"), "{why}");
}

#[tokio::test]
async fn an_engine_that_cannot_be_made_to_ask_says_so() {
    let home = Home::new("unasked");
    let (client, _seen) = observed(&home.0, "laptop", true).await;
    let ServerMessage::Engines { engines, .. } = client.call(Command::Engines).await.unwrap()
    else {
        panic!("expected the engines");
    };
    let asks = |name: &str| {
        engines
            .iter()
            .find(|e| e.name == name)
            .unwrap()
            .capabilities
            .asks_before_acting
    };
    for name in ["opencode", "codex", "claude", "omp", "openai"] {
        assert!(asks(name), "{name}");
    }
    assert!(!asks("gemini"));

    let warning = "Gemini CLI does not ask before it acts: what this bot runs, changes, sends or \
                   deletes will not wait for your approval.";
    let created = client
        .call(create_bot("mail", "gemini", None))
        .await
        .unwrap();
    assert!(
        matches!(&created, ServerMessage::Text { text, .. } if text == warning),
        "{created:?}"
    );
    let edit = |engine: &str| Command::EditBot {
        bot: "mail".into(),
        title: "Mail bot".into(),
        engine: engine.into(),
        model: None,
        cwd: None,
        instructions: "Sort my inbox.".into(),
    };
    let asking = client.call(edit("codex")).await.unwrap();
    assert!(matches!(asking, ServerMessage::Done { .. }), "{asking:?}");
    let unasked = client.call(edit("hermes")).await.unwrap();
    assert!(
        matches!(&unasked, ServerMessage::Text { text, .. } if text.starts_with("Hermes does not ask")),
        "{unasked:?}"
    );
}

#[tokio::test]
async fn bot_can_be_stopped_and_its_conversation_started_over() {
    let home = Home::new("chatstop");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    create_fake_bot(&client, &home.0).await;

    client.call(say("be slow")).await.unwrap();
    // The bot is seen writing before it is done, and is busy meanwhile.
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::Chat(bot, m) if bot == "pal" && m.text == "starting" && !m.done),
    )
    .await;
    let unfinished = history(&client).await;
    assert_eq!(
        unfinished.last().map(|m| (m.text.as_str(), m.done)),
        Some(("starting", false))
    );

    let stop = Command::Stop { bot: "pal".into() };
    assert!(matches!(
        client.call(stop).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    // The chat says how the turn ended, and the same turn can be had again.
    assert_eq!(
        bot_says(&mut seen).await,
        [
            "starting",
            "Problem: The bot was stopped before it finished."
        ]
    );
    assert!(agent_log(&home.0).contains(&vec!["cancelled".to_owned()]));
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::Bots(bots) if !bots[0].busy),
    )
    .await;
    let (_, stopped) = last_problem(&client).await;
    assert_eq!(
        (stopped.kind, stopped.retry, stopped.fix),
        (ProblemKind::Stopped, true, None)
    );

    // Starting over empties the conversation and the harness's session; the
    // bot is told who it is again.
    let over = Command::NewChat { bot: "pal".into() };
    assert!(matches!(
        client.call(over).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::Cleared(bot) if bot == "pal"),
    )
    .await;
    assert_eq!(history(&client).await, []);
    client.call(say("hello again")).await.unwrap();
    assert_eq!(
        bot_says(&mut seen).await.last().unwrap(),
        "You said: hello again"
    );
    let log = agent_log(&home.0);
    let fresh = &log[log.len() - 2..];
    assert_eq!(fresh[0][0], "new");
    assert_eq!((fresh[1].len(), fresh[1][2].as_str()), (3, "hello again"));
    assert_eq!(history(&client).await.len(), 4);
}

#[tokio::test]
async fn missing_harness_is_told_plainly_and_the_turn_can_be_had_again() {
    let home = Home::new("chatmissing");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    create_fake_bot(&client, &home.0).await;
    let manifest = "title = \"Pal\"\nengine = \"codex\"\ncommand = [\"/nonexistent/harness\"]\n";
    std::fs::write(home.0.join("bots/pal/bot.toml"), manifest).unwrap();

    // The chat names the engine the way people do and says what to do. No
    // path and no error text.
    client.call(say("hi")).await.unwrap();
    let said = bot_says(&mut seen).await;
    let sentence = "Codex is not installed on the computer this bot runs on. \
                    Install it there, or choose another engine for this bot.";
    assert_eq!(
        said,
        ["User: hi".to_owned(), format!("Problem: {sentence}")]
    );
    let (message, problem) = last_problem(&client).await;
    assert_eq!(
        problem,
        Problem {
            kind: ProblemKind::NotInstalled,
            retry: false,
            fix: Some(Fix::Install),
            secret: None,
            voice: false,
        }
    );

    // What the hub saw is kept behind the message, for whoever asks.
    for which in [None, Some(message.seq)] {
        let detail = details(&client, which).await;
        assert!(
            detail.contains("cannot run `/nonexistent/harness`"),
            "{detail}"
        );
        assert!(detail.contains("No such file"), "{detail}");
    }
    let other = Command::ProblemDetail {
        bot: "pal".into(),
        problem: Some(1),
    };
    assert_eq!(
        refusal(&client, other).await,
        "no details were kept for that message"
    );

    // Once the harness is there, the same message is answered without being
    // said again: no second line from the user.
    point_at_fake_agent_as(&home.0, "codex", "");
    let asked = history(&client).await[0].seq;
    assert_eq!(retry(&client, None).await, asked);
    assert_eq!(
        bot_says(&mut seen).await,
        ["Hello there", "Action: look around", "You said: hi"]
    );
    assert_eq!(agent_log(&home.0)[1].last().unwrap(), "hi");
    let roles: Vec<Role> = history(&client).await.iter().map(|m| m.role).collect();
    assert_eq!(
        roles,
        [
            Role::User,
            Role::Problem,
            Role::Bot,
            Role::Action,
            Role::Bot
        ]
    );
}

#[tokio::test]
async fn harness_turns_that_end_badly_say_which_way() {
    let home = Home::new("chatbad");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    create_fake_bot(&client, &home.0).await;

    for (said, kind, retry, starts) in [
        (
            "refuse this",
            ProblemKind::Refused,
            false,
            "fake declined to answer this.",
        ),
        (
            "a tiny reply",
            ProblemKind::CutShort,
            false,
            "The reply was cut short",
        ),
        (
            "fumble it",
            ProblemKind::Tool,
            true,
            "Something the bot tried to do failed",
        ),
        (
            "explode",
            ProblemKind::Unknown,
            true,
            "Something went wrong and the bot could not answer.",
        ),
    ] {
        client.call(say(said)).await.unwrap();
        bot_says(&mut seen).await;
        let (message, problem) = last_problem(&client).await;
        assert_eq!(
            (problem.kind, problem.retry, problem.fix),
            (kind, retry, None),
            "{said}"
        );
        assert!(message.text.starts_with(starts), "{}", message.text);
    }
    // What an engine reports may carry a token; the details do not.
    let detail = details(&client, None).await;
    assert_eq!(detail, "internal error: token=[hidden]");

    // An engine that says its error as a message too: the problem takes
    // that message's place rather than following it.
    client.call(say("over the limit")).await.unwrap();
    let mut seqs = Vec::new();
    loop {
        match timeout(WAIT, seen.recv()).await.unwrap().unwrap() {
            Seen::Chat(_, message) => {
                assert!(message.role != Role::Bot || !message.done, "{message:?}");
                seqs.push((message.seq, message.role));
            }
            Seen::Answered(_) => break,
            _ => {}
        }
    }
    let (message, problem) = last_problem(&client).await;
    assert_eq!(
        (problem.kind, problem.fix),
        (ProblemKind::Quota, Some(Fix::ChangeEngine))
    );
    assert!(
        message
            .text
            .starts_with("Your fake account has run out of credit or reached its usage limit.")
    );
    // One message after the user's, whether or not its words were seen.
    let (asked, _) = seqs[0];
    assert!(seqs.iter().all(|(seq, _)| *seq <= asked + 1), "{seqs:?}");
    assert_eq!(message.seq, asked + 1);
    let earlier = history(&client).await;
    assert!(
        earlier.iter().all(|m| !m.text.contains("You've hit")),
        "{earlier:?}"
    );

    // A harness that wants the user to sign in says so with ACP's own code.
    point_at_fake_agent(&home.0, "locked");
    client.call(say("hi")).await.unwrap();
    bot_says(&mut seen).await;
    let (message, problem) = last_problem(&client).await;
    assert_eq!(
        (problem.kind, problem.retry, problem.fix),
        (ProblemKind::SignIn, false, Some(Fix::SignIn))
    );
    assert!(
        message.text.starts_with("fake needs you to sign in."),
        "{}",
        message.text
    );
    assert!(
        details(&client, None)
            .await
            .contains("Authentication required")
    );
}

#[tokio::test]
async fn a_session_that_cannot_be_continued_for_sign_in_or_network_is_kept() {
    let home = Home::new("resumekept");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    create_fake_bot(&client, &home.0).await;
    client.call(say("hi")).await.unwrap();
    bot_says(&mut seen).await;
    let saved = home.0.join("bots/pal/session");
    assert_eq!(std::fs::read_to_string(&saved).unwrap(), "first-session");

    // Each new extra restarts the harness, which then fails to continue.
    for (extra, kind) in [
        ("locked", ProblemKind::SignIn),
        ("offline", ProblemKind::Network),
    ] {
        point_at_fake_agent(&home.0, extra);
        client.call(say("still there?")).await.unwrap();
        bot_says(&mut seen).await;
        let (_, problem) = last_problem(&client).await;
        assert_eq!(problem.kind, kind, "{extra}");
        assert_eq!(
            std::fs::read_to_string(&saved).unwrap(),
            "first-session",
            "{extra}"
        );
    }

    // Once that is put right, the same session is continued.
    point_at_fake_agent(&home.0, "");
    client.call(say("back")).await.unwrap();
    assert_eq!(bot_says(&mut seen).await.last().unwrap(), "You said: back");
    let log = agent_log(&home.0);
    assert!(
        log.iter()
            .all(|entry| entry[0] != "new" || entry == &log[0]),
        "{log:?}"
    );
    assert!(
        log.contains(&vec!["load".to_owned(), "first-session".to_owned()]),
        "{log:?}"
    );
}

#[tokio::test]
#[ignore = "waits out the hub's 60 s session-open timeout (acp::Timeouts::default), which tests cannot shorten"]
async fn a_session_whose_resume_times_out_is_kept_and_reported_unavailable() {
    let home = Home::new("resumestalled");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    create_fake_bot(&client, &home.0).await;
    client.call(say("hi")).await.unwrap();
    bot_says(&mut seen).await;
    let saved = home.0.join("bots/pal/session");
    assert_eq!(std::fs::read_to_string(&saved).unwrap(), "first-session");

    // The restarted harness never answers the request to load the session.
    point_at_fake_agent(&home.0, "stalled");
    client.call(say("still there?")).await.unwrap();
    let wait = Duration::from_secs(120);
    loop {
        match timeout(wait, seen.recv()).await.unwrap().unwrap() {
            Seen::Answered(bot) if bot == "pal" => break,
            _ => {}
        }
    }
    let (_, problem) = last_problem(&client).await;
    assert_eq!(problem.kind, ProblemKind::Unavailable);
    assert_eq!(std::fs::read_to_string(&saved).unwrap(), "first-session");
    let log = agent_log(&home.0);
    assert!(
        log.contains(&vec!["stalled".to_owned(), "first-session".to_owned()]),
        "{log:?}"
    );
    assert!(
        log.iter()
            .all(|entry| entry[0] != "new" || entry == &log[0]),
        "{log:?}"
    );
}

#[tokio::test]
async fn a_harness_that_lost_its_session_is_told_the_conversation_again() {
    let home = Home::new("handoverlost");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    create_fake_bot(&client, &home.0).await;
    point_at_fake_agent(&home.0, "forgetful");

    client.call(say("my cat is Miso")).await.unwrap();
    bot_says(&mut seen).await;
    // The harness dies, and what it starts as next cannot load the session.
    client.call(say("explode")).await.unwrap();
    bot_says(&mut seen).await;
    client.call(say("who is my cat?")).await.unwrap();
    assert_eq!(
        bot_says(&mut seen).await.last().unwrap(),
        "You said: who is my cat?"
    );

    // Same engine, so the chat has no line about a change; but the new
    // session starts from what was said. The turn that failed is not in it.
    let log = agent_log(&home.0);
    let (opened, prompt) = (&log[log.len() - 2], &log[log.len() - 1]);
    assert_eq!((opened[0].as_str(), prompt.len()), ("new", 3));
    let told = "\nThe latest messages, word for word:\n\
                User: my cat is Miso\nYou: Hello there\nYou did: look around\n\
                You: You said: my cat is Miso\n)\n\nwho is my cat?";
    assert!(prompt[2].ends_with(told), "{}", prompt[2]);
    assert!(history(&client).await.iter().all(|m| m.mark.is_none()));
}

/// How each session the fake harness opened was opened.
fn sessions_opened(home: &Path) -> Vec<Value> {
    std::fs::read_to_string(home.join("agent.log.open"))
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn bot_tool(name: &str, arguments: &str) -> Command {
    Command::BotTool {
        name: name.into(),
        arguments: arguments.into(),
    }
}

#[tokio::test]
async fn a_harness_bot_gets_its_tools_over_mcp_judged_as_a_model_bots_are() {
    let home = Home::new("mcptools");
    install_app(&home.0);
    let (user, mut seen) = observed(&home.0, "laptop", true).await;
    wait_for(&mut seen, |s| matches!(s, Seen::Machine(_))).await;
    let addr = std::fs::read_to_string(home.0.join("listen")).unwrap();
    create_fake_bot(&user, &home.0).await;

    // Every session the harness opens, new or continued, is given `mph mcp`
    // to start as the bot.
    user.call(say("hi")).await.unwrap();
    bot_says(&mut seen).await;
    point_at_fake_agent(&home.0, "again");
    user.call(say("hi again")).await.unwrap();
    bot_says(&mut seen).await;
    let opened = sessions_opened(&home.0);
    let methods: Vec<&str> = opened
        .iter()
        .map(|o| o["method"].as_str().unwrap())
        .collect();
    assert_eq!(methods, ["session/new", "session/load"]);
    let bot_home = home.0.join("bots/pal/.mphant");
    let server = json!([{
        "name": "miniphant",
        "command": "/opt/mphant/bin/mph",
        "args": ["mcp"],
        "env": [{"name": "MPHANT_HOME", "value": bot_home.to_str().unwrap()}],
    }]);
    for open in &opened {
        assert_eq!(open["mcpServers"], server);
        // A harness given by `command` is told nothing more.
        assert_eq!(open["_meta"], Value::Null);
    }
    // Not known to take it, a harness given by `command` is told the
    // command line instead.
    let instructions = &agent_log(&home.0)[1][1];
    assert!(
        !instructions.contains("MCP") && instructions.contains("/opt/mphant/bin/mph app call"),
        "{instructions}"
    );

    // `mph mcp`, with the bot's own login, lists what a model bot is
    // offered, as MCP tools. What the hub never puts to the user reads as
    // read-only, so a harness that asks by annotations asks only where the
    // hub does too; the app's own annotations are kept.
    let login = std::fs::read_to_string(bot_home.join("login")).unwrap();
    let login: PairingLink = login.parse().unwrap();
    assert_eq!(login.addr, addr);
    let mut bot = Connection::connect(&addr, &login.code).await.unwrap();
    let ServerMessage::Text { text, .. } = bot.call(Command::BotTools).await.unwrap() else {
        panic!("the bot's tools were not listed");
    };
    let tools: Vec<Value> = serde_json::from_str(&text).unwrap();
    let tool = |name: &str| tools.iter().find(|t| t["name"] == name).cloned();
    for name in [
        "remember",
        "notify",
        "routine_set",
        "session_read",
        "mail__send_mail",
    ] {
        assert!(
            tool(name).is_some_and(|t| t["inputSchema"].is_object()),
            "{name}: {text}"
        );
    }
    let hints = |name: &str| tool(name).unwrap()["annotations"].clone();
    for unasked in [
        "session_list",
        "notify",
        "remember",
        "mail__read_note",
        "mail__pay_invoice",
    ] {
        assert_eq!(hints(unasked)["readOnlyHint"], true, "{unasked}");
    }
    for asked in ["session_prompt", "mail__send_mail", "mail__wipe"] {
        let hints = hints(asked);
        assert_eq!(hints["readOnlyHint"], false, "{asked}");
        assert_eq!(hints["destructiveHint"], true, "{asked}");
        assert_eq!(hints["openWorldHint"], true, "{asked}");
    }

    // Reading and remembering run at once.
    let read = bot
        .call(bot_tool("mail__read_note", r#"{"id": 7}"#))
        .await
        .unwrap();
    assert!(
        matches!(&read, ServerMessage::Text { text, .. } if text == "read_note ok token=[hidden]"),
        "{read:?}"
    );
    let remembered = bot
        .call(bot_tool("remember", r#"{"fact": "The user drinks tea."}"#))
        .await
        .unwrap();
    assert!(matches!(&remembered, ServerMessage::Text { text, .. } if text == "Remembered."));
    let memory = std::fs::read_to_string(home.0.join("bots/pal/MEMORY.md")).unwrap();
    assert_eq!(memory, "- The user drinks tea.\n");

    // Sending waits for the user, and a denial is final.
    let sending = tokio::spawn(async move {
        let reply = bot.call(bot_tool("mail__send_mail", r#"{"to": "boss@example.com"}"#));
        (reply.await, bot)
    });
    let approval = waiting_approval(&mut seen).await;
    assert_eq!(approval.bot.as_deref(), Some("pal"));
    assert_eq!(approval.title, "mail: send_mail");
    let deny = Command::Decide {
        approval: approval.id,
        allow: false,
    };
    user.call(deny).await.unwrap();
    let (denied, mut bot) = timeout(WAIT, sending).await.unwrap().unwrap();
    let ServerMessage::Failed { message, .. } = denied.unwrap() else {
        panic!("a denied call ran");
    };
    assert_eq!(message, "the user denied this call");

    // Paying is refused without asking.
    let ServerMessage::Failed { message, .. } =
        bot.call(bot_tool("mail__pay_invoice", "{}")).await.unwrap()
    else {
        panic!("a bot paid");
    };
    assert!(message.contains("is never done for a bot"), "{message}");
    assert_eq!(app_calls(&home.0), "read_note {\"id\": 7}\n");

    // Only the connectors chosen for the bot are there.
    let none = Command::SetBotConnectors {
        bot: "pal".into(),
        connectors: Some(vec![]),
    };
    user.call(none).await.unwrap();
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::Bots(bots) if bots.iter().any(|b| b.connectors == Some(vec![]))),
    )
    .await;
    let ServerMessage::Text { text, .. } = bot.call(Command::BotTools).await.unwrap() else {
        panic!("the bot's tools were not listed");
    };
    assert!(
        !text.contains("mail__") && text.contains("remember"),
        "{text}"
    );
    let ServerMessage::Failed { message, .. } =
        bot.call(bot_tool("mail__read_note", "{}")).await.unwrap()
    else {
        panic!("the bot reached an app it may not use");
    };
    assert_eq!(message, "`mail` is not one of the apps this bot may use");

    // A person's device is no bot.
    let refused = refusal(&user, Command::BotTools).await;
    assert_eq!(refused, "only a bot's own login has a bot's tools");
    let refused = refusal(&user, bot_tool("notify", r#"{"title": "hi"}"#)).await;
    assert_eq!(refused, "only a bot's own login has a bot's tools");
}
