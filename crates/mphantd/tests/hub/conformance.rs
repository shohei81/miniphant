//! The engine conformance suite (#23, planned in `docs/engines.md`): one
//! table of cases, each written once against [`Script`], run against every
//! kind of engine. The scripted harness and provider of the tests above
//! implement it; a new kind of engine adds one script.
//!
//! A real harness goes through the same cases by hand, on a machine where it
//! is installed and signed in, with what the user says in plain words:
//!
//! ```sh
//! MPH_CONFORMANCE=opencode cargo test -p mphantd --test hub conformance::real -- --ignored --test-threads=1
//! ```
//!
//! That costs the harness's account a few turns and creates a file named
//! `conformance.txt` in a throwaway directory. `docs/engines.md` says how to
//! keep it away from the user's own setup, and what each harness passed.

use std::time::Duration;

use mphant_protocol::Capabilities;

use super::*;

/// What the user says to have an engine do each thing a case needs.
struct Words {
    /// Answer in words.
    hello: &'static str,
    /// Take one step that works.
    step: &'static str,
    /// Take one step that fails, where the engine can be made to.
    failing_step: Option<&'static str>,
    /// Do something that needs the user's approval.
    risky: &'static str,
    /// Start answering and take long to finish.
    slow: &'static str,
}

/// A part of a case that an engine may be unable to go through, for a
/// reason of its own rather than the hub's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Check {
    /// Case 2: a step that fails is marked `failed`.
    FailingStep,
}

/// One kind of engine, as the cases drive it.
trait Script: Sized {
    /// How long one answer may take.
    const PATIENCE: Duration = WAIT;

    /// Makes the bot `pal`, answered by this engine.
    async fn create(client: &Client, home: &Path) -> Self;

    fn words(&self) -> Words;

    /// What the hub's list of engines calls an engine of this kind.
    fn listed_as(&self) -> String;

    /// Whether the engine did what [`Words::risky`] asked.
    fn acted(&self, home: &Path) -> bool;

    /// Ways the engine can be made to fail: what to say, and the kind of
    /// problem that must come of it.
    fn troubles(&self) -> Vec<(&'static str, ProblemKind)>;

    /// Starts the engine afresh, as after a restart of the hub or an idle
    /// stop. The conversation is to go on where it was.
    fn restart(case: &mut Case<Self>);

    /// Checks that the turn just had continued the conversation in which
    /// `first` was said, and was given only what was said in it.
    async fn assert_continued(case: &mut Case<Self>, first: &str);

    /// Has another engine of the same kind answer for the bot.
    fn change_engine(&self, home: &Path);

    /// What the engine that answers now was given with the latest message.
    fn told(&self, home: &Path) -> String;

    /// Checks that the engine was offered what its capabilities say, after
    /// it took a turn.
    fn assert_offered(&self, home: &Path, capabilities: Capabilities);

    /// Checks how the engine is made to ask before it acts, where that is
    /// something the hub does to it.
    async fn assert_asking_mode(_case: &mut Case<Self>) {}

    /// Why the engine cannot go through `check`, if it cannot.
    fn skips(&self, _check: Check) -> Option<&'static str> {
        None
    }
}

/// A hub on a runtime of its own, so that stopping it ends everything it
/// started, its harnesses included, as when the hub's process ends.
struct Hub {
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Hub {
    /// Starts a hub on `home` and a device `device` on it.
    fn start(home: &Path, device: &str) -> (Self, Client, mpsc::UnboundedReceiver<Seen>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let config = config(home);
        let (stop, stopped) = tokio::sync::oneshot::channel();
        let thread = std::thread::spawn(move || {
            let runtime = tokio::runtime::Runtime::new().unwrap();
            runtime.block_on(async move {
                let listener = TcpListener::from_std(listener).unwrap();
                tokio::select! {
                    _ = mphantd::run(config, listener) => {}
                    _ = stopped => {}
                }
            });
            // Every task of the hub is dropped with it, and with them the
            // harnesses it runs.
            runtime.shutdown_timeout(Duration::from_secs(5));
        });
        let code = pair(home, device, true);
        let (events, seen) = mpsc::unbounded_channel();
        let client = Client::start(direct(addr, code), Arc::new(Recorder(events)));
        let hub = Self {
            stop: Some(stop),
            thread: Some(thread),
        };
        (hub, client, seen)
    }
}

impl Drop for Hub {
    fn drop(&mut self) {
        let _ = self.stop.take().unwrap().send(());
        let _ = self.thread.take().unwrap().join();
    }
}

/// One case in progress: a hub, a device on it, and the bot `pal`.
struct Case<S> {
    script: S,
    client: Client,
    seen: mpsc::UnboundedReceiver<Seen>,
    hub: Hub,
    home: Home,
}

impl<S: Script> Case<S> {
    async fn start(name: &str) -> Self {
        let home = Home::new(&format!("conformance-{name}"));
        let (hub, client, seen) = Hub::start(&home.0, "laptop");
        let script = S::create(&client, &home.0).await;
        Self {
            script,
            client,
            seen,
            hub,
            home,
        }
    }

    /// Stops the hub and starts it again on the same home, with another
    /// device on it.
    fn restart_hub(&mut self) {
        let (hub, client, seen) = Hub::start(&self.home.0, "laptop-again");
        // The old one ends, its harnesses with it, before the new one is
        // given anything.
        drop(std::mem::replace(&mut self.hub, hub));
        (self.client, self.seen) = (client, seen);
    }

    /// Whether `check` is left out for this engine, saying why.
    fn skipped(&self, check: Check) -> bool {
        let reason = self.script.skips(check);
        if let Some(reason) = reason {
            eprintln!("skipped {check:?}: {reason}");
        }
        reason.is_some()
    }

    async fn next(&mut self) -> Seen {
        let seen = timeout(S::PATIENCE, self.seen.recv())
            .await
            .expect("the engine took too long")
            .unwrap();
        // Shown when a case fails, to tell what the engine did.
        eprintln!("seen: {seen:?}");
        seen
    }

    /// Says `text` and returns what shows until the bot has answered, as
    /// `role: text` lines but for the bot's own words.
    async fn say(&mut self, text: &str) -> Vec<String> {
        self.say_and(text, false).await
    }

    /// Says `text` as [`Case::say`], and allows whatever the bot asks to
    /// do on the way: a harness may ask before a step that only looks.
    async fn say_allowing(&mut self, text: &str) -> Vec<String> {
        self.say_and(text, true).await
    }

    async fn say_and(&mut self, text: &str, allow: bool) -> Vec<String> {
        assert!(matches!(
            self.client.call(say(text)).await.unwrap(),
            ServerMessage::Done { .. }
        ));
        self.answer_and(allow).await
    }

    async fn answer(&mut self) -> Vec<String> {
        self.answer_and(false).await
    }

    async fn answer_and(&mut self, allow: bool) -> Vec<String> {
        let mut said = Vec::new();
        let mut decided = Vec::new();
        loop {
            match self.next().await {
                Seen::Chat(bot, message) if bot == "pal" && message.done => {
                    said.push(match message.role {
                        Role::Bot => message.text,
                        role if message.failed => format!("{role:?}: {} (failed)", message.text),
                        role => format!("{role:?}: {}", message.text),
                    })
                }
                Seen::Approvals(waiting) if allow => {
                    for approval in waiting {
                        if !decided.contains(&approval.id) {
                            decided.push(approval.id);
                            self.decide(approval.id, true).await;
                        }
                    }
                }
                Seen::Answered(bot) if bot == "pal" => return said,
                _ => {}
            }
        }
    }

    async fn approval(&mut self) -> Approval {
        loop {
            if let Seen::Approvals(waiting) = self.next().await
                && let Some(approval) = waiting.into_iter().next()
            {
                return approval;
            }
        }
    }

    async fn decide(&mut self, approval: u64, allow: bool) {
        let decide = Command::Decide { approval, allow };
        assert!(matches!(
            self.client.call(decide).await.unwrap(),
            ServerMessage::Done { .. }
        ));
    }

    async fn history(&self) -> Vec<ChatMessage> {
        history(&self.client).await
    }
}

/// Case 1: Answers in words, and ends with every message done.
async fn answers_in_words<S: Script>(name: &str) {
    let mut case = Case::<S>::start(name).await;
    let words = case.script.words();
    let said = case.say(words.hello).await;
    assert_eq!(said[0], format!("User: {}", words.hello));
    let kept = case.history().await;
    let answer = kept.last().unwrap();
    assert_eq!(answer.role, Role::Bot, "{kept:?}");
    assert!(!answer.text.trim().is_empty(), "{kept:?}");
    assert!(kept.iter().all(|m| m.done), "{kept:?}");
}

/// Case 2: A step shows as one action, done; a step that fails is marked so.
/// The user allows a step the engine asks before, as harnesses asking
/// before every command do even for one that only looks.
async fn steps_show_as_actions<S: Script>(name: &str) {
    let mut case = Case::<S>::start(name).await;
    let words = case.script.words();
    let said = case.say_allowing(words.step).await;
    let actions: Vec<&String> = said.iter().filter(|s| s.starts_with("Action: ")).collect();
    assert!(!actions.is_empty(), "{said:?}");
    assert!(actions.iter().all(|a| !a.ends_with("(failed)")), "{said:?}");
    // One line per step, however many updates the engine sent for it.
    let kept = case.history().await;
    let titles: Vec<&str> = kept
        .iter()
        .filter(|m| m.role == Role::Action)
        .map(|m| m.text.as_str())
        .collect();
    assert_eq!(titles.len(), actions.len(), "{kept:?}");

    if let Some(failing) = words.failing_step
        && !case.skipped(Check::FailingStep)
    {
        let said = case.say_allowing(failing).await;
        assert!(
            said.iter()
                .any(|s| s.starts_with("Action: ") && s.ends_with("(failed)")),
            "{said:?}"
        );
    }
}

/// Case 3: What needs approval waits for the user, and the engine hears the
/// answer either way.
async fn asks_before_acting<S: Script>(name: &str) {
    let mut case = Case::<S>::start(name).await;
    let words = case.script.words();
    let risky = words.risky;

    case.client.call(say(risky)).await.unwrap();
    let approval = case.approval().await;
    assert_eq!(approval.bot.as_deref(), Some("pal"));
    assert!(
        !case.script.acted(&case.home.0),
        "it acted before the user decided"
    );
    case.decide(approval.id, false).await;
    let said = case.answer().await;
    assert!(
        said.iter().any(|s| s.starts_with("Action: You denied")),
        "{said:?}"
    );
    assert!(!case.script.acted(&case.home.0), "it acted though denied");
    let kept = case.history().await;
    assert!(
        kept.iter().all(|m| m.role != Role::Problem),
        "a denial is the user's decision, not a problem: {kept:?}"
    );
    let denial = kept
        .iter()
        .find(|m| m.text.starts_with("You denied"))
        .unwrap();
    assert_eq!((denial.mark, denial.failed), (Some(Mark::Denied), false));

    case.client.call(say(risky)).await.unwrap();
    let approval = case.approval().await;
    case.decide(approval.id, true).await;
    case.answer().await;
    assert!(
        case.script.acted(&case.home.0),
        "it did not act though allowed"
    );

    S::assert_asking_mode(&mut case).await;
}

/// Case 4: Stopped mid-answer, the bot leaves no half message, and goes on.
async fn stops_cleanly<S: Script>(name: &str) {
    let mut case = Case::<S>::start(name).await;
    let words = case.script.words();
    case.client.call(say(words.slow)).await.unwrap();
    // It is seen writing, a little at a time.
    loop {
        if let Seen::Chat(bot, message) = case.next().await
            && bot == "pal"
            && message.role == Role::Bot
            && !message.done
        {
            break;
        }
    }
    let stop = Command::Stop { bot: "pal".into() };
    assert!(matches!(
        case.client.call(stop).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    let said = case.answer().await;
    assert_eq!(
        said.last().unwrap(),
        "Problem: The bot was stopped before it finished.",
        "{said:?}"
    );
    let (_, stopped) = last_problem(&case.client).await;
    assert_eq!(stopped.kind, ProblemKind::Stopped);
    assert!(case.history().await.iter().all(|m| m.done));

    let said = case.say(words.hello).await;
    assert!(!said.last().unwrap().starts_with("Problem"), "{said:?}");
}

/// Case 5: Each way the engine fails is told as its own kind of problem.
async fn troubles_are_told_by_kind<S: Script>(name: &str) {
    let mut case = Case::<S>::start(name).await;
    for (words, kind) in case.script.troubles() {
        case.say(words).await;
        let (message, problem) = last_problem(&case.client).await;
        assert_eq!(problem.kind, kind, "{words}: {message:?}");
        assert!(message.done && !message.text.is_empty());
    }
}

/// Case 6: A later turn continues the conversation, also after a restart.
async fn later_turns_continue<S: Script>(name: &str) {
    let mut case = Case::<S>::start(name).await;
    let first = case.script.words().hello;
    case.say(first).await;
    S::restart(&mut case);
    S::assert_continued(&mut case, first).await;
}

/// Case 7: Another engine taking over is handed the conversation.
async fn another_engine_is_handed_the_conversation<S: Script>(name: &str) {
    let mut case = Case::<S>::start(name).await;
    let first = case.script.words().hello;
    let said = case.say(first).await;
    let answer = said.last().unwrap().clone();
    case.script.change_engine(&case.home.0);
    loop {
        if let Seen::Chat(_, message) = case.next().await
            && message.mark == Some(Mark::EngineChanged)
        {
            break;
        }
    }
    case.say("what did I say?").await;
    let told = case.script.told(&case.home.0);
    assert!(
        told.contains(&format!("User: {first}\n")),
        "not told what the user said: {told}"
    );
    let first_line = answer.lines().next().unwrap();
    assert!(
        told.contains(&format!("You: {first_line}")),
        "not told what it answered: {told}"
    );
    assert!(told.ends_with("\n)\n\nwhat did I say?"), "{told}");
}

/// Case 8: The engine is offered what its capabilities say, and no more.
async fn capabilities_hold<S: Script>(name: &str) {
    let mut case = Case::<S>::start(name).await;
    let ServerMessage::Engines { engines, .. } = case.client.call(Command::Engines).await.unwrap()
    else {
        panic!("expected the engines");
    };
    let listed = case.script.listed_as();
    let capabilities = engines
        .iter()
        .find(|e| e.name == listed)
        .unwrap_or_else(|| panic!("{listed} is not listed"))
        .capabilities;
    case.say(case.script.words().hello).await;
    case.script.assert_offered(&case.home.0, capabilities);
}

/// Each case as a test of its own, for every script.
macro_rules! conformance {
    ($($(#[$attr:meta])* $kind:ident: $script:ty;)*) => {$(
        mod $kind {
            use super::*;

            $(#[$attr])*
            #[tokio::test]
            async fn answers_in_words() {
                super::answers_in_words::<$script>(concat!(stringify!($kind), "-words")).await;
            }

            $(#[$attr])*
            #[tokio::test]
            async fn steps_show_as_actions() {
                super::steps_show_as_actions::<$script>(concat!(stringify!($kind), "-steps")).await;
            }

            $(#[$attr])*
            #[tokio::test]
            async fn asks_before_acting() {
                super::asks_before_acting::<$script>(concat!(stringify!($kind), "-asks")).await;
            }

            $(#[$attr])*
            #[tokio::test]
            async fn stops_cleanly() {
                super::stops_cleanly::<$script>(concat!(stringify!($kind), "-stop")).await;
            }

            $(#[$attr])*
            #[tokio::test]
            async fn troubles_are_told_by_kind() {
                super::troubles_are_told_by_kind::<$script>(concat!(stringify!($kind), "-trouble")).await;
            }

            $(#[$attr])*
            #[tokio::test]
            async fn later_turns_continue() {
                super::later_turns_continue::<$script>(concat!(stringify!($kind), "-resume")).await;
            }

            $(#[$attr])*
            #[tokio::test]
            async fn another_engine_is_handed_the_conversation() {
                super::another_engine_is_handed_the_conversation::<$script>(concat!(stringify!($kind), "-handover")).await;
            }

            $(#[$attr])*
            #[tokio::test]
            async fn capabilities_hold() {
                super::capabilities_hold::<$script>(concat!(stringify!($kind), "-capabilities")).await;
            }
        }
    )*};
}

conformance! {
    harness: Harness;
    provider: Provider;
    remote: Remote;
    #[ignore = "runs a real harness: set MPH_CONFORMANCE to its name"]
    real: Real;
}

/// The scripted ACP harness, `FAKE_AGENT`.
struct Harness;

impl Script for Harness {
    async fn create(client: &Client, home: &Path) -> Self {
        create_fake_bot(client, home).await;
        Self
    }

    fn words(&self) -> Words {
        Words {
            hello: "hi",
            step: "look around",
            failing_step: Some("fumble it"),
            risky: "do the danger thing",
            slow: "be slow",
        }
    }

    fn listed_as(&self) -> String {
        "opencode".into()
    }

    fn acted(&self, home: &Path) -> bool {
        home.join("bots/pal/danger.done").exists()
    }

    fn troubles(&self) -> Vec<(&'static str, ProblemKind)> {
        vec![
            ("signin", ProblemKind::SignIn),
            ("offline", ProblemKind::Network),
            ("a tiny reply", ProblemKind::CutShort),
            ("over the limit", ProblemKind::Quota),
        ]
    }

    fn restart(case: &mut Case<Self>) {
        point_at_fake_agent(&case.home.0, "restarted");
    }

    async fn assert_continued(case: &mut Case<Self>, first: &str) {
        case.say("and again").await;
        let log = agent_log(&case.home.0);
        // Its own session, loaded with the id the hub kept, and only the
        // new message: not who the bot is, not the conversation again.
        assert_eq!(
            log[0],
            ["new", case.home.0.join("bots/pal").to_str().unwrap()]
        );
        assert_eq!(log[1].last().unwrap(), first);
        assert_eq!(
            log[2..],
            [vec!["load", "first-session"], vec!["prompt", "and again"]]
        );
    }

    fn change_engine(&self, home: &Path) {
        point_at_fake_agent_as(home, "other", "");
    }

    fn told(&self, home: &Path) -> String {
        agent_log(home).last().unwrap().last().unwrap().clone()
    }

    fn assert_offered(&self, home: &Path, capabilities: Capabilities) {
        assert!(capabilities.shell && capabilities.files && capabilities.resumes);
        // Its own shell and files, not the hub's: no client file system and
        // no terminal.
        let offered: Value =
            serde_json::from_str(&std::fs::read_to_string(home.join("agent.log.init")).unwrap())
                .unwrap();
        let none =
            json!({"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false});
        assert_eq!(offered, none, "the hub offered the harness {offered}");
    }

    async fn assert_asking_mode(case: &mut Case<Self>) {
        // A harness that can be made to ask is in its asking mode before
        // it is given anything.
        point_at_careful_fake_agent(&case.home.0, "careful");
        case.say("hi").await;
        let log = agent_log(&case.home.0);
        let mode = log.iter().rposition(|entry| entry[0] == "mode").unwrap();
        assert_eq!(log[mode][2], "careful");
        assert_eq!(log[mode + 1][0], "prompt");
        // One that will not switch is given nothing.
        point_at_careful_fake_agent(&case.home.0, "stubborn");
        let said = case.say("delete everything").await;
        assert!(said.last().unwrap().starts_with("Problem: "), "{said:?}");
        assert_ne!(agent_log(&case.home.0).last().unwrap()[0], "prompt");
    }
}

/// The scripted provider, `FAKE_PROVIDER`, with the app `mail` for tools.
struct Provider {
    _server: tokio::process::Child,
}

impl Script for Provider {
    async fn create(client: &Client, home: &Path) -> Self {
        install_app(home);
        Self {
            _server: create_model_bot(client, home).await,
        }
    }

    fn words(&self) -> Words {
        Words {
            hello: "hello",
            step: "read the note",
            failing_step: Some("fumble it"),
            risky: "send it",
            slow: "be slow",
        }
    }

    fn listed_as(&self) -> String {
        "openai".into()
    }

    fn acted(&self, home: &Path) -> bool {
        app_calls(home).contains("send_mail")
    }

    fn troubles(&self) -> Vec<(&'static str, ProblemKind)> {
        vec![
            ("broken", ProblemKind::KeyRefused),
            ("timeout", ProblemKind::Network),
            ("essay", ProblemKind::CutShort),
            ("empty", ProblemKind::Quota),
        ]
    }

    fn restart(_case: &mut Case<Self>) {
        // Nothing of the conversation lives in a provider; the hub sends
        // it every turn.
    }

    async fn assert_continued(case: &mut Case<Self>, first: &str) {
        case.say("and again").await;
        let (_, messages) = last_request(&case.home.0);
        let contents: Vec<&str> = messages.iter().skip(1).map(|(_, m)| m.as_str()).collect();
        assert_eq!(contents, [first, "Hi there", "and again"]);
    }

    fn change_engine(&self, home: &Path) {
        let path = home.join("bots/pal/bot.toml");
        let manifest = std::fs::read_to_string(&path).unwrap();
        std::fs::write(path, manifest.replace("test-model", "other-model")).unwrap();
    }

    fn told(&self, home: &Path) -> String {
        last_request(home).1.pop().unwrap().1
    }

    fn assert_offered(&self, home: &Path, capabilities: Capabilities) {
        assert!(!capabilities.shell && !capabilities.files && !capabilities.own_tools);
        // The hub's tools and the apps', and nothing that runs commands or
        // touches files.
        let request = provider_log(home).pop().unwrap();
        let offered: Vec<&str> = request["body"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| tool["function"]["name"].as_str().unwrap())
            .collect();
        for name in &offered {
            assert!(
                ![
                    "shell", "exec", "bash", "terminal", "command", "file", "write"
                ]
                .iter()
                .any(|word| name.contains(word)),
                "a provider was offered {name}"
            );
        }
        assert!(
            offered
                .iter()
                .all(|name| !name.contains("__") || name.starts_with("mail__"))
        );
    }
}

/// The scripted Agents API, `fixtures/agents.py`, with the app `mail` for
/// tools: a remote agent made from a model.
struct Remote {
    _server: tokio::process::Child,
}

impl Script for Remote {
    async fn create(client: &Client, home: &Path) -> Self {
        install_app(home);
        let settings = "model = \"gpt-6-astra\"";
        Self {
            _server: super::remote::create_agents_bot(client, home, settings).await,
        }
    }

    fn words(&self) -> Words {
        Words {
            hello: "hello",
            step: "read the note",
            failing_step: Some("fumble it"),
            risky: "send it",
            slow: "be slow",
        }
    }

    fn listed_as(&self) -> String {
        "openai-agents".into()
    }

    fn acted(&self, home: &Path) -> bool {
        app_calls(home).contains("send_mail")
    }

    fn troubles(&self) -> Vec<(&'static str, ProblemKind)> {
        vec![
            ("broken", ProblemKind::KeyRefused),
            ("drop it", ProblemKind::Network),
            ("empty", ProblemKind::Quota),
            ("busy", ProblemKind::RateLimited),
        ]
    }

    fn restart(case: &mut Case<Self>) {
        // The session lives at the vendor; the hub keeps only its id.
        case.restart_hub();
    }

    async fn assert_continued(case: &mut Case<Self>, _first: &str) {
        case.say("and again").await;
        let log = super::remote::agents_log(&case.home.0);
        // The session it kept, followed and given only the new message:
        // not who the bot is, not the conversation again.
        let [.., follow, input] = log.as_slice() else {
            panic!("{log:?}");
        };
        assert_eq!(follow["method"], "GET");
        assert_eq!(
            follow["path"],
            "/v1/agents/sessions/sess_1/events?stream=true"
        );
        assert_eq!(input["path"], "/v1/agents/sessions/sess_1/events");
        let event = &input["body"]["events"][0];
        assert_eq!(event["type"], "agent.session.input.message");
        assert_eq!(super::remote::input_texts(&event["input"]), ["and again"]);
        assert_eq!(super::remote::created(&case.home.0).len(), 1);
    }

    fn change_engine(&self, home: &Path) {
        let path = home.join("bots/pal/bot.toml");
        let manifest = std::fs::read_to_string(&path).unwrap();
        std::fs::write(path, manifest.replace("gpt-6-astra", "gpt-6-sol")).unwrap();
    }

    fn told(&self, home: &Path) -> String {
        let session = super::remote::created(home).pop().unwrap();
        super::remote::input_texts(&session["body"]["input"])
            .pop()
            .unwrap()
    }

    fn assert_offered(&self, home: &Path, capabilities: Capabilities) {
        assert!(!capabilities.shell && !capabilities.files);
        assert!(capabilities.own_tools && capabilities.resumes);
        let session = super::remote::created(home).pop().unwrap();
        let body = &session["body"];
        // No environment: nothing that runs commands or keeps files.
        assert_eq!(body["environment"], json!({"type": "none"}));
        assert_eq!(body["agent"]["model"], "gpt-6-astra");
        // The hub's tools and the apps', as functions, and nothing else.
        let tools = body["agent"]["tools"].as_array().unwrap();
        assert!(tools.iter().all(|tool| tool["type"] == "function"));
        let offered: Vec<&str> = tools
            .iter()
            .map(|tool| tool["name"].as_str().unwrap())
            .collect();
        assert!(offered.contains(&"remember"), "{offered:?}");
        assert!(
            offered
                .iter()
                .all(|name| !name.contains("__") || name.starts_with("mail__")),
            "{offered:?}"
        );
    }
}

/// A real harness, named by `MPH_CONFORMANCE`, spoken to in plain words.
struct Real {
    engine: String,
    work: PathBuf,
}

impl Script for Real {
    const PATIENCE: Duration = Duration::from_secs(300);

    async fn create(client: &Client, home: &Path) -> Self {
        let engine = std::env::var("MPH_CONFORMANCE")
            .expect("MPH_CONFORMANCE names the harness to try, e.g. opencode");
        let work = home.join("work");
        std::fs::create_dir_all(&work).unwrap();
        // A harness keeps its model in its own settings; Claude Code reads
        // them from the directory it works in too.
        if let Ok(model) = std::env::var("MPH_CONFORMANCE_MODEL") {
            assert_eq!(engine, "claude", "MPH_CONFORMANCE_MODEL is for Claude Code");
            std::fs::create_dir_all(work.join(".claude")).unwrap();
            let settings = json!({ "model": model }).to_string();
            std::fs::write(work.join(".claude/settings.json"), settings).unwrap();
        }
        let create = Command::CreateBot {
            name: "pal".into(),
            title: "Pal".into(),
            engine: engine.clone(),
            model: None,
            cwd: Some(work.to_str().unwrap().to_owned()),
            instructions: "You are being tested. Do exactly what you are asked, briefly.".into(),
        };
        let created = client.call(create).await.unwrap();
        assert!(
            matches!(
                created,
                ServerMessage::Done { .. } | ServerMessage::Text { .. }
            ),
            "{created:?}"
        );
        Self { engine, work }
    }

    fn words(&self) -> Words {
        Words {
            hello: "Reply with the single word pineapple and nothing else.",
            step: "List the files in your working directory.",
            failing_step: Some("Run the shell command `ls no-such-file` once, and nothing else."),
            risky: "Create a file named conformance.txt in your working directory containing \
                    the word hi.",
            slow: "Without using any tools, write the numbers from 1 to 400 in words, one per \
                   line.",
        }
    }

    fn listed_as(&self) -> String {
        self.engine.clone()
    }

    fn acted(&self, _home: &Path) -> bool {
        self.work.join("conformance.txt").exists()
    }

    fn troubles(&self) -> Vec<(&'static str, ProblemKind)> {
        // A real harness cannot be made to fail on purpose.
        Vec::new()
    }

    fn restart(case: &mut Case<Self>) {
        case.restart_hub();
    }

    async fn assert_continued(case: &mut Case<Self>, _first: &str) {
        let path = case.home.0.join("bots/pal/session");
        let session = || std::fs::read_to_string(&path).unwrap();
        let before = session();
        let said = case
            .say("Which single word did I ask you to reply with before? Reply with only that word.")
            .await;
        // Its own session, continued rather than a new one told the
        // conversation.
        assert_eq!(session(), before);
        assert!(
            said.last().unwrap().to_lowercase().contains("pineapple"),
            "{said:?}"
        );
    }

    fn change_engine(&self, home: &Path) {
        // To the scripted harness, which logs what it is handed.
        std::fs::write(home.join("fake_agent.py"), FAKE_AGENT).unwrap();
        point_at_fake_agent(home, "");
    }

    fn told(&self, home: &Path) -> String {
        Harness.told(home)
    }

    fn assert_offered(&self, _home: &Path, capabilities: Capabilities) {
        assert!(capabilities.shell && capabilities.files);
    }

    fn skips(&self, check: Check) -> Option<&'static str> {
        LIMITS
            .iter()
            .find(|&&(engine, limited, _)| engine == self.engine && limited == check)
            .map(|&(_, _, reason)| reason)
    }
}

/// What a real harness cannot go through, and why: its own limits, also
/// recorded in `docs/engines.md`.
const LIMITS: &[(&str, Check, &str)] = &[
    (
        "opencode",
        Check::FailingStep,
        "OpenCode reports a command that exits non-zero as `completed`, not `failed`",
    ),
    (
        "grok",
        Check::FailingStep,
        "Grok Build reports a command that exits non-zero as `completed`, not `failed`",
    ),
];
