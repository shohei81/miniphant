//! Bot definitions, routines, engines and roles.

use super::*;

#[tokio::test]
async fn bot_definitions_are_validated() {
    let home = Home::new("botcheck");
    let (client, _seen) = observed(&home.0, "laptop", true).await;

    let escaped = refusal(&client, create_bot("../evil", "codex", None)).await;
    assert!(escaped.contains("bot names"), "{escaped}");
    assert!(!home.0.join("evil").exists());

    let relative = refusal(&client, create_bot("mail", "codex", Some("src/project"))).await;
    assert!(relative.contains("absolute directory"), "{relative}");

    let unknown = refusal(&client, create_bot("mail", "emacs", None)).await;
    assert!(unknown.contains("unknown engine `emacs`"), "{unknown}");
    // A provider cannot answer without knowing which model to call.
    let modelless = refusal(&client, create_bot("mail", "openai", None)).await;
    assert_eq!(modelless, "the engine `openai` needs a model");
    assert!(!home.0.join("bots/mail").exists());

    let first = client
        .call(create_bot("mail", "codex", None))
        .await
        .unwrap();
    assert!(matches!(first, ServerMessage::Done { .. }), "{first:?}");
    let duplicate = refusal(&client, create_bot("mail", "codex", None)).await;
    assert!(duplicate.contains("already exists"), "{duplicate}");

    let say = Command::Say {
        bot: "ghost".into(),
        text: "hi".into(),
    };
    assert_eq!(refusal(&client, say).await, "no bot named `ghost`");
    let empty = Command::Say {
        bot: "mail".into(),
        text: "  ".into(),
    };
    assert!(
        refusal(&client, empty)
            .await
            .starts_with("a message has 1 to")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn bots_created_at_the_same_moment_are_all_made() {
    let home = Home::new("botsmany");
    let addr = start_hub(&home.0).await;
    // One device each: a device's commands are answered one at a time.
    let mut clients = Vec::new();
    for n in 0..8 {
        let (events, _) = mpsc::unbounded_channel();
        let code = pair(&home.0, &format!("device{n}"), true);
        let client = Client::start(direct(addr.clone(), code), Arc::new(Recorder(events)));
        // Connected before the bots are asked for, so they are asked at once.
        let engines = client.call(Command::Engines).await.unwrap();
        assert!(
            matches!(engines, ServerMessage::Engines { .. }),
            "{engines:?}"
        );
        clients.push(client);
    }
    let created = futures_util::future::join_all(
        clients
            .iter()
            .enumerate()
            .map(|(n, client)| client.call(create_bot(&format!("bot{n}"), "codex", None))),
    )
    .await;
    for (n, reply) in created.into_iter().enumerate() {
        assert!(
            matches!(reply.unwrap(), ServerMessage::Done { .. }),
            "bot{n}"
        );
        assert!(
            home.0.join(format!("bots/bot{n}/bot.toml")).is_file(),
            "bot{n}"
        );
    }
    let left: Vec<_> = std::fs::read_dir(&home.0)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .filter(|name| name.to_string_lossy().contains(".tmp."))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

/// Sends `command` and returns its answer, with the last bot list the
/// connection heard between sending it and the answer.
async fn answer_and_bots_before(
    hub: &mut Connection,
    command: Command,
) -> (ServerMessage, Option<Vec<Bot>>) {
    let sent = hub.send(command).await.unwrap();
    let mut heard = None;
    let answer = timeout(WAIT, async {
        loop {
            match hub.recv().await.unwrap() {
                ServerMessage::Bots { bots } => heard = Some(bots),
                answer if answer.reply_id() == Some(sent) => return answer,
                _ => {}
            }
        }
    })
    .await
    .expect("the command was not answered");
    (answer, heard)
}

#[tokio::test]
async fn a_bot_change_reaches_its_device_before_the_answer() {
    let home = Home::new("botsfirst");
    let addr = start_hub(&home.0).await;
    let mut laptop = Connection::connect(&addr, &pair(&home.0, "laptop", true))
        .await
        .unwrap();
    // What every connection hears first, the list without bots included.
    timeout(WAIT, async {
        while !matches!(
            laptop.recv().await.unwrap(),
            ServerMessage::Approvals { .. }
        ) {}
    })
    .await
    .unwrap();
    let mail = |bots: Option<Vec<Bot>>| {
        bots.expect("no bot list came before the answer")
            .into_iter()
            .find(|bot| bot.name == "mail")
    };

    let (answer, bots) =
        answer_and_bots_before(&mut laptop, create_bot("mail", "codex", None)).await;
    assert!(
        !matches!(answer, ServerMessage::Failed { .. }),
        "{answer:?}"
    );
    assert_eq!(mail(bots).expect("the new bot").title, "Mail bot");

    let edit = Command::EditBot {
        bot: "mail".into(),
        title: "Post bot".into(),
        engine: "codex".into(),
        model: None,
        cwd: None,
        instructions: "Sort my post.".into(),
    };
    let (answer, bots) = answer_and_bots_before(&mut laptop, edit).await;
    assert!(
        !matches!(answer, ServerMessage::Failed { .. }),
        "{answer:?}"
    );
    assert_eq!(mail(bots).unwrap().title, "Post bot");

    let skills = Command::SetBotSkills {
        bot: "mail".into(),
        skills: Some(vec!["triage".into()]),
    };
    let (answer, bots) = answer_and_bots_before(&mut laptop, skills).await;
    assert!(matches!(answer, ServerMessage::Done { .. }), "{answer:?}");
    assert_eq!(mail(bots).unwrap().skills, Some(vec!["triage".into()]));

    let routine = Command::SetRoutine {
        bot: "mail".into(),
        routine: every_minute("brief"),
    };
    let (answer, bots) = answer_and_bots_before(&mut laptop, routine).await;
    assert!(matches!(answer, ServerMessage::Done { .. }), "{answer:?}");
    assert_eq!(schedules(&[mail(bots).unwrap()]), ["every 1m"]);

    let remove = Command::RemoveBot { bot: "mail".into() };
    let (answer, bots) = answer_and_bots_before(&mut laptop, remove).await;
    assert!(matches!(answer, ServerMessage::Done { .. }), "{answer:?}");
    assert!(mail(bots).is_none());
}

/// Schedules of every routine of every bot, as people read them.
fn schedules(bots: &[Bot]) -> Vec<String> {
    bots.iter()
        .flat_map(|bot| &bot.routines)
        .map(Routine::schedule)
        .collect()
}

fn every_minute(name: &str) -> Routine {
    Routine {
        name: name.into(),
        what: "Summarize my inbox.".into(),
        at: None,
        days: vec![],
        every: Some("1m".into()),
        report: false,
        until: None,
    }
}

#[tokio::test]
async fn due_routine_is_said_in_the_bots_conversation_once() {
    let home = Home::new("routine");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    create_fake_bot(&client, &home.0).await;

    let set = Command::SetRoutine {
        bot: "pal".into(),
        routine: every_minute("brief"),
    };
    assert!(matches!(
        client.call(set).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::Bots(bots) if schedules(bots) == ["every 1m"]),
    )
    .await;
    // Nothing is due yet, so the bot stays quiet.
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(agent_log(&home.0), Vec::<Vec<String>>::new());

    // As if the routine had last run long ago.
    std::fs::write(
        home.0.join("bots/pal/routines.state.json"),
        r#"{"brief":"2020-01-01T00:00:00"}"#,
    )
    .unwrap();

    // The chat shows the user's words; the bot is told a routine asks.
    let said = next_chat(&mut seen).await;
    assert_eq!(
        (said.role, said.text.as_str()),
        (Role::Routine, "Summarize my inbox.")
    );
    let answer = bot_says(&mut seen).await;
    assert_eq!(
        answer.last().unwrap(),
        "You said: Routine `brief`: Summarize my inbox."
    );

    // It ran; it is not said again on the following ticks.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let prompts = agent_log(&home.0)
        .into_iter()
        .filter(|entry| entry[0] == "prompt")
        .count();
    assert_eq!(prompts, 1);
}

#[tokio::test]
async fn routines_are_validated_and_removable() {
    let home = Home::new("routinecheck");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    client
        .call(create_bot("mail", "codex", None))
        .await
        .unwrap();

    let mut both = every_minute("brief");
    both.at = Some("08:00".into());
    let set = |routine| Command::SetRoutine {
        bot: "mail".into(),
        routine,
    };
    let refused = refusal(&client, set(both)).await;
    assert_eq!(refused, "a routine has either a time of day or an interval");
    let orphan = Command::SetRoutine {
        bot: "ghost".into(),
        routine: every_minute("brief"),
    };
    assert_eq!(refusal(&client, orphan).await, "no bot named `ghost`");

    client.call(set(every_minute("brief"))).await.unwrap();
    let mut daily = every_minute("brief");
    daily.every = None;
    daily.at = Some("08:00".into());
    daily.days = vec!["mon".into(), "fri".into()];
    client.call(set(daily)).await.unwrap();
    // Setting a routine with an existing name replaces it.
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::Bots(bots) if schedules(bots) == ["08:00 mon,fri"]),
    )
    .await;

    let remove = || Command::RemoveRoutine {
        bot: "mail".into(),
        routine: "brief".into(),
    };
    assert!(matches!(
        client.call(remove()).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    wait_for(
        &mut seen,
        |s| matches!(s, Seen::Bots(bots) if bots.len() == 1 && schedules(bots).is_empty()),
    )
    .await;
    assert_eq!(refusal(&client, remove()).await, "no routine named `brief`");
}

#[tokio::test]
async fn a_bot_toml_written_in_place_keeps_the_bot_meanwhile() {
    let home = Home::new("appedit");
    install_app(&home.0);
    let (user, mut seen) = observed(&home.0, "laptop", true).await;
    wait_for(&mut seen, |s| matches!(s, Seen::Machine(_))).await;
    let addr = std::fs::read_to_string(home.0.join("listen")).unwrap();
    user.call(create_bot("mail", "opencode", None))
        .await
        .unwrap();
    wait_for(&mut seen, |s| matches!(s, Seen::Bots(b) if b.len() == 1)).await;
    let mut bot = Connection::connect(&addr, &pair(&home.0, "bot:mail", true))
        .await
        .unwrap();
    let read = bot.call(app_call("read_note", "{}")).await.unwrap();
    assert!(matches!(read, ServerMessage::Text { .. }), "{read:?}");

    // Written in place, in pieces slower than the hub rereads it, so the
    // hub reads it empty and half there while the bot calls its app.
    let path = home.0.join("bots/mail/bot.toml");
    let manifest = std::fs::read_to_string(&path)
        .unwrap()
        .replace("Mail bot", "Post bot");
    assert!(manifest.contains("Post bot"), "{manifest}");
    let writing = tokio::task::spawn_blocking(move || {
        use std::io::Write;
        let mut file = std::fs::File::create(&path).unwrap();
        for piece in manifest.as_bytes().chunks(manifest.len().div_ceil(3)) {
            std::thread::sleep(Duration::from_millis(400));
            file.write_all(piece).unwrap();
        }
    });
    while !writing.is_finished() {
        let read = bot.call(app_call("read_note", "{}")).await.unwrap();
        assert!(matches!(read, ServerMessage::Text { .. }), "{read:?}");
    }
    writing.await.unwrap();

    // No list sent to devices left the bot out, and the finished file counts.
    loop {
        let next = timeout(WAIT, seen.recv()).await.unwrap().unwrap();
        if let Seen::Bots(bots) = next {
            let titles: Vec<&str> = bots.iter().map(|b| b.title.as_str()).collect();
            assert_eq!(titles.len(), 1, "{titles:?}");
            if titles == ["Post bot"] {
                break;
            }
        }
    }
}

/// Waits for the line that says another engine answers now.
async fn now_answered_by(seen: &mut mpsc::UnboundedReceiver<Seen>) -> String {
    loop {
        if let Seen::Chat(_, message) = timeout(WAIT, seen.recv()).await.unwrap().unwrap()
            && message.mark == Some(Mark::EngineChanged)
        {
            assert_eq!((message.role, message.done), (Role::Action, true));
            return message.text;
        }
    }
}

/// The next finished message of the conversation with `pal`.
async fn next_chat(seen: &mut mpsc::UnboundedReceiver<Seen>) -> ChatMessage {
    loop {
        if let Seen::Chat(bot, message) = timeout(WAIT, seen.recv()).await.unwrap().unwrap()
            && bot == "pal"
            && message.done
        {
            return message;
        }
    }
}

#[tokio::test]
async fn failed_routine_says_why_and_can_be_run_again() {
    let home = Home::new("routinefail");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    create_fake_bot(&client, &home.0).await;
    let manifest = "title = \"Pal\"\nengine = \"opencode\"\ncommand = [\"/nonexistent/harness\"]\n";
    std::fs::write(home.0.join("bots/pal/bot.toml"), manifest).unwrap();
    let set = Command::SetRoutine {
        bot: "pal".into(),
        routine: every_minute("brief"),
    };
    client.call(set).await.unwrap();
    std::fs::write(
        home.0.join("bots/pal/routines.state.json"),
        r#"{"brief":"2020-01-01T00:00:00"}"#,
    )
    .unwrap();

    let said = bot_says(&mut seen).await;
    assert_eq!(said[0], "Routine: Summarize my inbox.");
    assert!(
        said[1].starts_with("Problem: OpenCode is not installed"),
        "{}",
        said[1]
    );
    let (_, problem) = last_problem(&client).await;
    assert_eq!(problem.kind, ProblemKind::NotInstalled);

    // Trying again gives the engine what the routine gave it.
    point_at_fake_agent_as(&home.0, "opencode", "");
    retry(&client, None).await;
    assert_eq!(
        bot_says(&mut seen).await.last().unwrap(),
        "You said: Routine `brief`: Summarize my inbox."
    );
}

#[tokio::test]
async fn a_bot_stays_the_same_bot_when_its_engine_or_model_changes() {
    let home = Home::new("handover");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    let _provider = create_model_bot(&client, &home.0).await;
    let manifest = home.0.join("bots/pal/bot.toml");
    let on_provider = std::fs::read_to_string(&manifest).unwrap();

    client.call(say("remember my tea")).await.unwrap();
    bot_says(&mut seen).await;
    client.call(say("hello")).await.unwrap();
    assert_eq!(bot_says(&mut seen).await, ["User: hello", "Hi there"]);
    let so_far = "User: remember my tea\nYou did: Remember a fact\nYou: Result: Remembered.\n\
                  User: hello\nYou: Hi there";

    // Model to model. The chat says so in one line, and the new model is
    // handed the conversation: not the old model's context, but what was
    // said, in front of the message it is to answer.
    std::fs::write(&manifest, on_provider.replace("test-model", "other-model")).unwrap();
    assert_eq!(
        now_answered_by(&mut seen).await,
        "Now answered by mine (other-model)."
    );
    client.call(say("and you are?")).await.unwrap();
    assert_eq!(
        bot_says(&mut seen).await,
        ["User: and you are?", "Hi there"]
    );
    let (model, messages) = last_request(&home.0);
    assert_eq!((model.as_str(), messages.len()), ("other-model", 2));
    // Instructions and memory were never the engine's to keep.
    assert!(
        messages[0].1.contains("# Pal") && messages[0].1.contains("- likes hojicha"),
        "{}",
        messages[0].1
    );
    let told = &messages[1].1;
    assert!(
        told.starts_with("(You are the same bot as before"),
        "{told}"
    );
    assert!(
        told.ends_with(&format!("{so_far}\n)\n\nand you are?")),
        "{told}"
    );
    // The second message to the same model is just the message.
    client.call(say("hello")).await.unwrap();
    bot_says(&mut seen).await;
    let (_, messages) = last_request(&home.0);
    assert_eq!((messages.len(), messages[3].1.as_str()), (4, "hello"));
    let so_far = format!("{so_far}\nUser: and you are?\nYou: Hi there\nUser: hello\nYou: Hi there");

    // Provider to harness. A new session, told who the bot is, what it
    // remembers, and the conversation so far.
    std::fs::write(home.0.join("fake_agent.py"), FAKE_AGENT).unwrap();
    point_at_fake_agent(&home.0, "");
    assert_eq!(now_answered_by(&mut seen).await, "Now answered by fake.");
    client.call(say("still you?")).await.unwrap();
    assert_eq!(
        bot_says(&mut seen).await.last().unwrap(),
        "You said: still you?"
    );
    let log = agent_log(&home.0);
    assert_eq!((log.len(), log[0][0].as_str(), log[1].len()), (2, "new", 3));
    assert!(
        log[1][1].contains("# Pal") && log[1][1].contains("- likes hojicha"),
        "{}",
        log[1][1]
    );
    assert!(
        log[1][2].ends_with(&format!("{so_far}\n)\n\nstill you?")),
        "{}",
        log[1][2]
    );
    let so_far = format!(
        "{so_far}\nUser: still you?\nYou: Hello there\nYou did: look around\nYou: You said: still you?"
    );

    // Harness to harness. The other harness could not load the first one's
    // session, so it is not asked to: it gets a new one and the transcript.
    point_at_fake_agent_as(&home.0, "other", "");
    assert_eq!(now_answered_by(&mut seen).await, "Now answered by other.");
    client.call(say("and now?")).await.unwrap();
    assert_eq!(
        bot_says(&mut seen).await.last().unwrap(),
        "You said: and now?"
    );
    let log = agent_log(&home.0);
    assert_eq!((log.len(), log[2][0].as_str(), log[3].len()), (4, "new", 3));
    assert!(
        log[3][2].ends_with(&format!("{so_far}\n)\n\nand now?")),
        "{}",
        log[3][2]
    );

    // Harness to provider, the one from the beginning. What it knew then is
    // out of date and is not what it is shown: it gets the transcript too.
    std::fs::write(&manifest, &on_provider).unwrap();
    assert_eq!(
        now_answered_by(&mut seen).await,
        "Now answered by mine (test-model)."
    );
    client.call(say("back again")).await.unwrap();
    assert_eq!(bot_says(&mut seen).await, ["User: back again", "Hi there"]);
    let (model, messages) = last_request(&home.0);
    assert_eq!((model.as_str(), messages.len()), ("test-model", 2));
    let told = &messages[1].1;
    assert!(
        told.contains("User: still you?\nYou: Hello there"),
        "{told}"
    );
    assert!(told.ends_with("User: and now?\nYou: Hello there\nYou did: look around\nYou: You said: and now?\n)\n\nback again"), "{told}");

    // An edit from an app says so at once, before anything is said.
    let edit = Command::EditBot {
        bot: "pal".into(),
        title: "Pal".into(),
        engine: "ollama".into(),
        model: Some("llama3".into()),
        cwd: None,
        instructions: "Sort my inbox.".into(),
    };
    assert!(matches!(
        client.call(edit).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    assert_eq!(
        now_answered_by(&mut seen).await,
        "Now answered by Ollama (llama3)."
    );

    // It was one conversation all along, with a quiet line at each change.
    let kept = history(&client).await;
    let changes = kept
        .iter()
        .filter(|m| m.mark == Some(Mark::EngineChanged))
        .count();
    assert_eq!(changes, 5);
    assert_eq!(kept[0].text, "remember my tea");
    assert!(kept.windows(2).all(|pair| pair[0].seq < pair[1].seq));
    assert!(
        !home.0.join("bots/pal/chats").exists(),
        "the conversation was never started over"
    );
}

#[tokio::test]
async fn bot_engine_can_be_changed_once_its_key_is_stored() {
    let home = Home::new("edit");
    let (client, mut seen) = observed(&home.0, "laptop", true).await;
    client
        .call(create_bot("mail", "codex", None))
        .await
        .unwrap();

    let engines = || async {
        match client.call(Command::Engines).await.unwrap() {
            ServerMessage::Engines { engines, .. } => engines,
            other => panic!("expected the engines, got {other:?}"),
        }
    };
    let ready = |engines: &[mphant_protocol::EngineChoice], name: &str| {
        engines.iter().find(|e| e.name == name).map(|e| e.ready)
    };
    let before = engines().await;
    assert_eq!(ready(&before, "openai"), Some(false));
    // A local provider needs no key.
    assert_eq!(ready(&before, "ollama"), Some(true));
    // The Chinese model families are listed like the others: providers by
    // both of their platforms, and Kimi's command line as a harness.
    for provider in ["deepseek", "zhipu", "zhipu-cn", "moonshot", "moonshot-cn"] {
        let listed = before.iter().find(|e| e.name == provider).unwrap();
        assert_eq!(
            (listed.kind, listed.ready),
            (mphant_protocol::EngineKind::Provider, false)
        );
    }
    let kimi = before.iter().find(|e| e.name == "kimi").unwrap();
    assert_eq!(kimi.kind, mphant_protocol::EngineKind::Harness);
    // What each can do is said, not left to the apps to guess by name.
    assert!(kimi.capabilities.shell && kimi.capabilities.resumes);
    let openai = before.iter().find(|e| e.name == "openai").unwrap();
    assert!(
        !openai.capabilities.shell && !openai.capabilities.files && !openai.capabilities.resumes
    );

    let secret = Command::SetSecret {
        name: "openai".into(),
        secret: "sk-live".into(),
    };
    assert!(matches!(
        client.call(secret).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    assert_eq!(ready(&engines().await, "openai"), Some(true));

    let edit = |engine: &str, model: Option<&str>| Command::EditBot {
        bot: "mail".into(),
        title: "Post".into(),
        engine: engine.into(),
        model: model.map(str::to_owned),
        cwd: None,
        instructions: "Answer letters.".into(),
    };
    assert_eq!(
        refusal(&client, edit("openai", None)).await,
        "the engine `openai` needs a model"
    );
    let edited = client.call(edit("openai", Some("gpt-5"))).await.unwrap();
    assert!(matches!(edited, ServerMessage::Done { .. }), "{edited:?}");
    wait_for(&mut seen, |s| {
        matches!(s, Seen::Bots(bots) if bots.first().is_some_and(|bot| {
            bot.title == "Post" && bot.engine == "openai" && bot.model.as_deref() == Some("gpt-5")
        }))
    })
    .await;
    let read = Command::Instructions { bot: "mail".into() };
    let ServerMessage::Text { text, .. } = client.call(read).await.unwrap() else {
        panic!("the instructions were not returned");
    };
    assert_eq!(text, "Answer letters.\n");

    // A bot cannot replace a key, and nothing reads one back.
    let addr = std::fs::read_to_string(home.0.join("listen")).unwrap();
    let mut bot = Connection::connect(&addr, &pair(&home.0, "bot:mail", true))
        .await
        .unwrap();
    let steal = Command::SetSecret {
        name: "openai".into(),
        secret: "sk-other".into(),
    };
    let ServerMessage::Failed { message, .. } = bot.call(steal).await.unwrap() else {
        panic!("a bot changed a secret");
    };
    assert_eq!(message, "bots cannot change secrets");
    let vault = Vault {
        home: home.0.clone(),
        backend: Backend::File,
    };
    assert_eq!(vault.get("openai").unwrap(), "sk-live");
}

fn from_role(role: &str) -> Command {
    role_bot(role, None, None, false)
}

/// Makes a bot from `role` with these choices and the hub's for the rest.
fn role_bot(role: &str, engine: Option<&str>, routines: Option<&[&str]>, start: bool) -> Command {
    Command::CreateBotFromRole {
        role: role.into(),
        name: None,
        title: None,
        engine: engine.map(str::to_owned),
        model: None,
        about: None,
        routines: routines.map(|names| names.iter().map(|n| (*n).to_owned()).collect()),
        start,
    }
}

/// Waits for the bot list to have the bot `name`, and returns it.
async fn listed_bot(seen: &mut mpsc::UnboundedReceiver<Seen>, name: &str) -> Bot {
    loop {
        if let Seen::Bots(bots) = timeout(WAIT, seen.recv()).await.unwrap().unwrap()
            && let Some(bot) = bots.into_iter().find(|bot| bot.name == name)
        {
            return bot;
        }
    }
}

#[tokio::test]
async fn a_bot_made_from_a_role_brings_its_instructions_connectors_and_routines() {
    let home = Home::new("roles");
    let addr = start_hub(&home.0).await;
    let (events, mut seen) = mpsc::unbounded_channel();
    let client = Client::start(
        direct(addr.clone(), pair(&home.0, "laptop", true)),
        Arc::new(Recorder(events)),
    );

    // The roles the user picks from, each saying what it is for. With no
    // connector working yet, the first thing a bot would do needs none.
    let listed = roles(&client).await;
    let names: Vec<&str> = listed.iter().map(|role| role.name.as_str()).collect();
    for wanted in ["secretary", "home", "travel", "health", "money", "study"] {
        assert!(names.contains(&wanted), "{names:?}");
    }
    let travel = listed.iter().find(|role| role.name == "travel").unwrap();
    assert_eq!(travel.title, "Travel");
    assert!(!travel.summary.is_empty());
    assert!(
        travel.first.starts_with("Ask me where I am going next"),
        "{}",
        travel.first
    );

    // Some of its routines, an engine of the user's choosing, and the
    // user's own words.
    let made = client
        .call(Command::CreateBotFromRole {
            role: "secretary".into(),
            name: None,
            title: None,
            engine: Some("opencode".into()),
            model: None,
            about: Some("my parents' paperwork".into()),
            routines: Some(vec!["morning".into()]),
            start: false,
        })
        .await
        .unwrap();
    let ServerMessage::BotCreated { bot, notes, .. } = made else {
        panic!("expected a new bot, got {made:?}");
    };
    // Named after the role, and OpenCode asks before it acts.
    assert_eq!((bot.as_str(), notes.len()), ("secretary", 0), "{notes:?}");
    let secretary = listed_bot(&mut seen, "secretary").await;
    assert_eq!(secretary.title, "Secretary");
    assert_eq!(secretary.role.as_deref(), Some("secretary"));
    assert_eq!(
        secretary.connectors.as_deref(),
        Some(&["gmail", "google-calendar", "todoist", "notion"].map(String::from)[..])
    );
    assert_eq!(schedules(&[secretary]), ["08:00 mon,tue,wed,thu,fri"]);
    let ServerMessage::Text { text, .. } = client
        .call(Command::Instructions {
            bot: "secretary".into(),
        })
        .await
        .unwrap()
    else {
        panic!("expected the instructions");
    };
    assert!(text.starts_with("You are my secretary."), "{text}");
    assert!(
        text.trim_end()
            .ends_with("What I want from you, in my words: my parents' paperwork"),
        "{text}"
    );

    // The next one of the role gets the next name, and every routine.
    let again = role_bot("secretary", Some("opencode"), None, false);
    let made = client.call(again).await.unwrap();
    assert!(
        matches!(&made, ServerMessage::BotCreated { bot, .. } if bot == "secretary-2"),
        "{made:?}"
    );
    let second = listed_bot(&mut seen, "secretary-2").await;
    assert_eq!(second.routines.len(), 2);

    // What the role does not have is refused, and nothing is made.
    assert_eq!(
        refusal(&client, from_role("pilot")).await,
        "there is no role `pilot`; see `mph roles`"
    );
    let lunch = role_bot("secretary", Some("opencode"), Some(&["lunch"]), false);
    let refused = refusal(&client, lunch).await;
    assert!(refused.contains("has no routine `lunch`"), "{refused}");
    assert!(!home.0.join("bots/secretary-3").exists());

    // A name the user chose is theirs: a taken one is refused as taken, for
    // the device to ask for another, not changed into a free one.
    let mut named = role_bot("assistant", Some("opencode"), None, false);
    if let Command::CreateBotFromRole { name, .. } = &mut named {
        *name = Some("secretary".into());
    }
    let ServerMessage::Failed { refusal: why, .. } = client.call(named).await.unwrap() else {
        panic!("a taken name was given to a new bot");
    };
    assert_eq!(
        why,
        Some(Refusal::NameTaken {
            name: "secretary".into()
        })
    );
    assert!(!home.0.join("bots/assistant").exists());

    // The hub's own file adds roles; one that names a connector the hub
    // does not know cannot make a bot.
    write_file(
        &home.0.join("roles.toml"),
        r#"
[[role]]
name = "radio"
title = "Radio"
instructions = "Find me shows."
connectors = ["radio"]
first = "a"
first_alone = "b"
"#,
    );
    assert_eq!(roles(&client).await.last().unwrap().name, "radio");
    let unknown = role_bot("radio", Some("opencode"), None, false);
    let refused = refusal(&client, unknown).await;
    assert!(
        refused.contains("uses the connector `radio`, which this hub does not know"),
        "{refused}"
    );

    // Once one of a role's connectors works, its first thing uses it.
    write_file(
        &home.0.join("connectors.toml"),
        "[[connector]]\nname = \"brave-search\"\ntitle = \"Brave Search\"\ncommand = [\"true\"]\n",
    );
    let added = client
        .call(Command::AddConnector {
            connector: "brave-search".into(),
        })
        .await
        .unwrap();
    assert!(matches!(added, ServerMessage::Done { .. }), "{added:?}");
    let travel = roles(&client)
        .await
        .into_iter()
        .find(|role| role.name == "travel")
        .unwrap();
    assert!(
        travel.first.starts_with("Find my upcoming trips"),
        "{}",
        travel.first
    );

    // A read-only device may look at the roles and make no bot.
    let viewer = Client::start(
        direct(addr, pair(&home.0, "tablet", false)),
        Arc::new(Recorder(mpsc::unbounded_channel().0)),
    );
    while viewer.call(Command::Roles).await.is_err() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(
        refusal(&viewer, from_role("home")).await,
        "this device is paired read-only"
    );
}

#[tokio::test]
async fn a_bot_from_a_role_gets_the_engine_the_others_have_and_starts_at_once() {
    let home = Home::new("rolestart");
    let (client, _seen) = observed(&home.0, "laptop", true).await;
    let _provider = create_model_bot(&client, &home.0).await;

    let made = client
        .call(role_bot("travel", None, None, true))
        .await
        .unwrap();
    let ServerMessage::BotCreated { bot, notes, .. } = made else {
        panic!("expected a new bot, got {made:?}");
    };
    assert_eq!((bot.as_str(), notes.len()), ("travel", 0), "{notes:?}");
    // The engine pal has, as pal's bot.toml says it, model and address
    // included.
    let manifest = std::fs::read_to_string(home.0.join("bots/travel/bot.toml")).unwrap();
    let pal = std::fs::read_to_string(home.0.join("bots/pal/bot.toml")).unwrap();
    for line in pal.lines().filter(|line| !line.starts_with("title")) {
        assert!(manifest.contains(line), "{line} in {manifest}");
    }
    assert!(manifest.contains("role = \"travel\""), "{manifest}");

    // It is at work on its first thing at once, told who it is and how to
    // work with the user.
    let request = timeout(WAIT, async {
        loop {
            if let Some(request) = provider_log(&home.0).into_iter().next() {
                return request;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    let messages = request["body"]["messages"].as_array().unwrap();
    let system = messages[0]["content"].as_str().unwrap();
    for part in [
        "# Travel",
        "You help me plan and make trips",
        "## How to work",
        "Be brief",
        "Never pay, transfer or buy",
    ] {
        assert!(system.contains(part), "{part} in {system}");
    }
    assert_eq!(
        messages.last().unwrap()["content"],
        "Ask me where I am going next and when, then give me a short checklist for that \
         trip: documents, bookings to make, what to pack."
    );
}
