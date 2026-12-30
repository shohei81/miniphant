//! Ending sessions, opening them again, and earlier conversations.

use super::*;
use crate::{Conversation, HarnessState, Model, SetUpStep};

fn kept(agent: &str, id: &str, title: &str, used_at: u64) -> Conversation {
    Conversation {
        agent: agent.into(),
        id: id.into(),
        title: title.into(),
        cwd: "/Users/me/repo/site".into(),
        used_at,
        session: None,
    }
}

/// Session `1` has a conversation and a model.
fn at_work() -> App {
    let mut app = App::on(mac("1"), Typing::Normal);
    let mut options = options();
    options.harnesses[0].models = vec![Model {
        id: "kimi".into(),
        efforts: vec!["high".into()],
        ..Model::default()
    }];
    app.desk.set_start_options("m1", options);
    app.session(&mac("1"), |info| {
        info.conversation = Some("c1".into());
        info.model = Some("kimi".into());
        info.effort = Some("high".into());
        true
    });
    app
}

/// The folder, the harness, its model and the conversation of the session that
/// is started.
fn started(app: &App) -> (WindowId, String, Option<String>, Option<String>) {
    match &app.effects[..] {
        [
            Effect::Start {
                window,
                cwd,
                harness,
                model,
                effort,
                resume,
                ..
            },
        ] => {
            let run = [harness, model, effort].map(|part| part.clone().unwrap_or_default());
            let run = harness.is_some().then(|| run.join(" ").trim().to_string());
            (*window, cwd.clone(), run, resume.clone())
        }
        other => panic!("nothing starts: {other:?}"),
    }
}

#[test]
fn a_session_that_is_ended_leaves_its_window_and_comes_back_there() {
    let mut app = at_work();
    app.runs("window.vsplit");
    app.desk.open(mac("2"));
    app.runs("window.left");
    assert_eq!(app.keys("<Space>ak"), [Effect::Close(mac("1"))]);
    assert_eq!(app.views(), ["1*", "2"], "its hub has not ended it yet");
    app.session(&mac("1"), |_| false);
    assert_eq!(app.views(), ["empty*", "2"]);
    let says = "omp  miniphant has ended. ␣bu opens it again";
    assert_eq!(app.message(), says);
    assert_eq!(app.window().problem.as_deref(), Some(says));

    app.runs("session.reopen");
    assert_eq!(app.views(), ["starting*", "2"]);
    let (window, cwd, run, resume) = started(&app);
    assert_eq!(cwd, "/Users/me/repo/miniphant");
    assert_eq!(run.as_deref(), Some("omp kimi high"));
    assert_eq!(resume.as_deref(), Some("c1"));
    app.desk.opened(window, mac("9"));
    assert_eq!(app.runs("session.reopen"), []);
    assert_eq!(app.message(), "␣fr lists earlier conversations");
}

#[test]
fn without_conversations_the_list_starts_one() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.runs("session.resume");
    assert_eq!(app.picker().rows, [], "no machine has said yet");
    app.desk.set_conversations("m1", Vec::new());
    app.desk.set_conversations("m2", Vec::new());
    let rows = app.picker().rows;
    assert_eq!(rows.len(), 1);
    assert!(rows[0].text.starts_with("Start a session"), "{rows:?}");
    app.keys("<CR>");
    assert_eq!(app.picker().title, "New session");
}

#[test]
fn the_last_window_goes_back_to_the_session_before() {
    let mut app = at_work();
    app.desk.open(mac("3"));
    app.desk.open(mac("1"));
    app.keys("<Space>ak");
    app.session(&mac("1"), |_| false);
    assert_eq!(app.views(), ["3*"]);

    // One that ends by itself says so, and its window stays for it.
    app.session(&mac("3"), |_| false);
    assert_eq!(app.views(), ["empty*"]);
    assert_eq!(
        app.window().problem.as_deref(),
        Some("claude  site has ended. ␣bu opens it again, with a new conversation")
    );
    app.runs("session.reopen");
    assert_eq!(app.shown().tabs.len(), 1);
    assert_eq!(started(&app).2.as_deref(), Some("claude"));
    // Then the one before it.
    app.desk.opened(app.focus(), mac("8"));
    app.runs("session.reopen");
    assert_eq!(started(&app).3.as_deref(), Some("c1"));
}

#[test]
fn what_was_not_sent_comes_back_too() {
    let mut app = at_work();
    app.desk.configure("[agents]\nview = \"conversation\"\n");
    app.runs("agent.chat");
    app.keys("i");
    app.writes("half a thought");
    app.runs("session.close");
    app.session(&mac("1"), |_| false);
    // Also after the app was closed.
    let mut again = App::from(Desk::new(Some(&app.desk.save())));
    again.desk.configure("[agents]\nview = \"conversation\"\n");
    again.runs("session.reopen");
    assert_eq!(started(&again).3.as_deref(), Some("c1"));
    assert_eq!(again.window().composer.unwrap().text, "half a thought");
}

#[test]
fn what_was_not_sent_comes_back_beside_terminals_too() {
    let mut app = at_work();
    app.desk.configure("[agents]\nview = \"terminal\"\n");
    app.runs("agent.chat");
    app.keys("i");
    app.writes("half a thought");
    app.ends(mac("1"));
    app.runs("session.reopen");
    app.desk.opened(app.focus(), mac("9"));
    assert_eq!(app.views(), ["9 chat*"]);
    assert_eq!(app.written().0, "half a thought");
}

#[test]
fn what_was_not_sent_comes_back_once() {
    let again = || {
        let mut app = at_work();
        app.runs("agent.chat");
        app.keys("i");
        app.writes("half a thought");
        // The agent leaves its shell, which goes on.
        app.session(&mac("1"), |info| {
            info.agent = None;
            info.conversation = None;
            info.chat = false;
            true
        });
        app.runs("session.reopen");
        assert_eq!(app.written().0, "half a thought");
        app.desk.opened(app.focus(), mac("9"));
        app
    };
    // Another agent in that shell has nothing written.
    let mut app = again();
    app.session(&mac("1"), |info| {
        info.agent = Some("claude".into());
        info.chat = true;
        true
    });
    app.desk.open(mac("1"));
    assert_eq!(app.written().0, "");

    let mut app = again();
    app.ends(mac("1"));
    app.runs("session.reopen");
    assert_eq!(app.window().composer, None, "a shell takes none");
    app.runs("tab.new");
    app.keys("<Space>an<CR>");
    assert_eq!(app.written().0, "");
}

#[test]
fn a_session_opens_again_with_what_its_harness_has_to_offer() {
    // A model of the user's own, which `omp` does not list.
    let mut app = at_work();
    app.session(&mac("1"), |info| {
        info.model = Some("my-own".into());
        true
    });
    app.ends(mac("1"));
    app.runs("session.reopen");
    let (_, _, run, resume) = started(&app);
    assert_eq!(run.as_deref(), Some("omp"));
    assert_eq!(resume.as_deref(), Some("c1"));

    // Grok Build keeps the effort of the conversation.
    let mut app = at_work();
    let mut options = options();
    options.harnesses[0].name = "grok".into();
    options.harnesses[0].models = vec![Model {
        id: "grok-5".into(),
        efforts: vec!["high".into()],
        ..Model::default()
    }];
    app.desk.set_start_options("m1", options);
    app.session(&mac("1"), |info| {
        info.agent = Some("grok".into());
        info.model = Some("grok-5".into());
        true
    });
    app.ends(mac("1"));
    app.runs("session.reopen");
    assert_eq!(started(&app).2.as_deref(), Some("grok grok-5"));
}

#[test]
fn what_did_not_open_can_be_opened_again() {
    let mut app = at_work();
    app.runs("agent.chat");
    app.keys("i");
    app.writes("half a thought");
    app.ends(mac("1"));
    app.runs("session.reopen");
    app.writes(", and more");
    app.desk.failed(app.focus(), "The hub lost its terminals.");
    app.runs("session.reopen");
    assert_eq!(started(&app).3.as_deref(), Some("c1"));
    assert_eq!(app.written().0, "half a thought, and more");
}

#[test]
fn a_window_opens_again_what_it_says() {
    let mut app = at_work();
    app.clicks(Click::Session {
        session: mac("3"),
        split: true,
    });
    // Their machine started anew.
    let mut machines = machines();
    machines[0].sessions.clear();
    app.machines(machines);
    app.keys("<C-w>h");
    let says = "omp  miniphant has ended. ␣bu opens it again";
    assert_eq!(app.window().problem.as_deref(), Some(says));
    app.keys("<Space>au");
    assert_eq!(started(&app).3.as_deref(), Some("c1"));
}

#[test]
fn what_ended_while_the_app_was_closed_opens_again() {
    let mut app = at_work();
    app.runs("agent.chat");
    app.keys("i");
    app.writes("half a thought");
    let mut machines = machines();
    for machine in &mut machines {
        (machine.connected, machine.sessions) = (false, Vec::new());
    }
    // The app was opened twice before the machine answered.
    let mut desk = Desk::new(Some(&app.desk.save()));
    desk.set_machines(machines.clone());
    let mut desk = Desk::new(Some(&desk.save()));
    desk.set_machines(machines.clone());
    machines[0].connected = true;
    desk.set_machines(machines);
    let shown = desk.shown();
    assert!(shown.windows[0].problem.is_some());
    let effects = desk.run("session.reopen").effects;
    assert!(matches!(
        &effects[..],
        [Effect::Start { resume: Some(id), .. }] if id == "c1"
    ));
    let composer = desk.shown().windows.remove(0).composer.unwrap();
    assert_eq!(composer.text, "half a thought");
}

/// After a restart of the computer it is on the first list, as one whose agent
/// has not started yet.
#[test]
fn what_its_hub_opens_again_was_never_gone() {
    let mut app = at_work();
    app.runs("window.vsplit");
    app.desk.open(mac("2"));
    let mut machines = app.desk.machines.clone();
    let starting = |info: &mut SessionInfo| {
        info.status = Status::Done;
        (info.model, info.effort, info.program) = (None, None, None);
    };
    machines[0].sessions.iter_mut().for_each(starting);
    let mut away = machines.clone();
    (away[0].connected, away[0].sessions) = (false, Vec::new());
    let mut app = App::from(Desk::new(Some(&app.desk.save())));
    app.machines(away);
    app.machines(machines);
    assert_eq!(app.views(), ["1", "2*"]);
    assert_eq!(app.window().problem, None);
    assert_eq!(app.runs("session.reopen"), [], "nothing ended");
}

#[test]
fn what_is_open_is_not_opened_again() {
    // `omp --continue` in the shell it left behind.
    let mut app = at_work();
    app.session(&mac("1"), |info| {
        info.agent = None;
        true
    });
    app.session(&mac("1"), |info| {
        info.agent = Some("omp".into());
        true
    });
    assert_eq!(app.runs("session.reopen"), []);

    // The same in another session, which gets what was not sent.
    let mut app = at_work();
    app.runs("agent.chat");
    app.keys("i");
    app.writes("half a thought");
    app.ends(mac("1"));
    app.session(&mac("3"), |info| {
        info.agent = Some("omp".into());
        info.conversation = Some("c1".into());
        true
    });
    assert_eq!(app.runs("session.reopen"), []);
    app.desk.chats.insert(mac("3"), true);
    app.desk.open(mac("3"));
    assert_eq!(app.written().0, "half a thought");
}

#[test]
fn the_list_of_conversations_opens_what_ended_with_all_it_had() {
    let mut app = at_work();
    let one = kept("omp", "c1", "Fix the popup", 400);
    app.desk.set_conversations("m1", vec![one]);
    app.desk.set_conversations("m2", Vec::new());
    // The list is from before session `1` had it open.
    app.runs("session.resume");
    app.keys("<CR>");
    assert_eq!(
        (app.views(), &app.effects[..]),
        (vec!["1*".into()], &[][..])
    );

    app.runs("agent.chat");
    app.keys("i");
    app.writes("half a thought");
    app.ends(mac("1"));
    app.runs("session.resume");
    app.keys("<CR>");
    let (_, _, run, resume) = started(&app);
    assert_eq!(run.as_deref(), Some("omp kimi high"));
    assert_eq!(resume.as_deref(), Some("c1"));
    assert_eq!(app.written().0, "half a thought");
    app.desk.opened(app.focus(), mac("9"));
    assert_eq!(app.runs("session.reopen"), [], "it is open");
}

#[test]
fn a_shell_comes_back_only_when_the_user_ended_it() {
    let mut app = App::on(mac("2"), Typing::Normal);
    app.session(&mac("2"), |_| false);
    app.runs("session.reopen");
    assert_eq!(
        app.message(),
        "␣fr lists earlier conversations",
        "`exit` was meant"
    );

    let mut app = App::on(mac("2"), Typing::Normal);
    app.runs("session.close");
    app.session(&mac("2"), |_| false);
    app.runs("session.reopen");
    let (_, cwd, run, resume) = started(&app);
    assert_eq!(
        (cwd.as_str(), run, resume),
        ("/Users/me/repo/dotfiles", None, None)
    );
}

#[test]
fn an_agent_that_leaves_its_shell_behind_is_what_comes_back() {
    let mut app = at_work();
    app.session(&mac("1"), |info| {
        info.agent = None;
        info.conversation = None;
        true
    });
    assert_eq!(app.views(), ["1*"], "its shell goes on");
    app.runs("session.close");
    app.session(&mac("1"), |_| false);
    app.runs("session.reopen");
    assert_eq!(started(&app).3.as_deref(), Some("c1"));
    assert_eq!(app.runs("session.reopen"), [], "it ended once");
}

#[test]
fn a_session_comes_back_when_its_machine_does() {
    let mut app = App::new();
    app.session(&lab("7"), |_| false);
    let mut away = app.desk.machines.clone();
    away[1].connected = false;
    app.machines(away.clone());
    let reconnects = Effect::Reconnect {
        machine: "m2".into(),
    };
    assert_eq!(app.runs("session.reopen"), [reconnects]);
    away[1].connected = true;
    app.machines(away);
    assert_eq!(started(&app).2.as_deref(), Some("codex"));
}

#[test]
fn earlier_conversations_stand_below_the_sessions() {
    let mut app = at_work();
    app.runs("session.find");
    let list = |machine: &str| Effect::ListConversations {
        machine: machine.into(),
    };
    assert_eq!(app.effects, [list("m1"), list("m2")]);
    assert!(app.picker().busy);
    let groups = |app: &App| -> Vec<(String, String)> {
        let rows = app.picker().rows.into_iter();
        rows.map(|row| (row.group, row.text)).collect()
    };
    assert!(groups(&app).iter().all(|(group, _)| group.is_empty()));

    let mut open = kept("omp", "c1", "Fix the popup", 400);
    open.session = Some("1".into());
    let all = vec![
        open.clone(),
        kept("claude", "c2", "Write the docs", 300),
        kept("codex", "c3", "Fix a flaky test", 200),
    ];
    app.desk.set_conversations("m1", all);
    app.desk.set_conversations("m2", Vec::new());
    assert!(!app.picker().busy);
    let rows = groups(&app);
    assert_eq!(rows[0], ("Open".into(), "claude  site".into()));
    let earlier: Vec<_> = rows
        .iter()
        .filter(|(group, _)| group == "Earlier")
        .collect();
    let earlier: Vec<_> = earlier.iter().map(|(_, text)| text.as_str()).collect();
    assert_eq!(earlier, ["Write the docs", "Fix a flaky test"]);
    let row = app.picker().rows.pop().unwrap();
    assert_eq!(row.icon.as_deref(), Some("agent-codex"));
    assert!(row.detail.starts_with("~/repo/site · "), "{}", row.detail);

    // Alone, the open one is among them, and leads to its session.
    app.keys("<Esc><Space>fr");
    assert_eq!(
        app.rows(),
        ["Fix the popup", "Write the docs", "Fix a flaky test"]
    );
    app.types("fix");
    assert_eq!(app.rows(), ["Fix the popup", "Fix a flaky test"]);
    app.types("codex site");
    assert_eq!(app.rows(), ["Fix a flaky test"], "by agent and folder too");
    app.types("popup");
    app.keys("<C-v>");
    assert_eq!(app.views(), ["1*"]);

    app.runs("session.resume");
    app.keys("<C-j><CR>");
    let (_, cwd, run, resume) = started(&app);
    assert_eq!(cwd, "/Users/me/repo/site");
    assert_eq!(run.as_deref(), Some("claude"));
    assert_eq!(resume.as_deref(), Some("c2"));
}

#[test]
fn a_conversation_of_an_agent_that_cannot_run_sets_it_up_first() {
    let mut app = App::new();
    let mut options = options();
    options.harnesses[2].state = HarnessState::SignedOut;
    options.harnesses[2].set_up = Some(SetUpStep::SignIn);
    app.desk.set_start_options("m1", options);
    let one = kept("codex", "c3", "Fix a flaky test", 200);
    app.desk.set_conversations("m1", vec![one]);
    app.runs("session.resume");
    assert!(matches!(
        app.keys("<CR>"),
        [Effect::SetUpAgent { harness, .. }] if harness == "codex"
    ));
}

#[test]
fn sessions_are_ended_from_their_lists() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.runs("session.find");
    app.types("dotfiles");
    assert_eq!(app.keys("<C-x>"), [Effect::Close(mac("2"))]);
    app.session(&mac("2"), |_| false);
    app.types("");
    assert_eq!(app.rows().len(), 3, "the list stays");
    // One that works is asked about, as everywhere.
    app.types("train");
    assert_eq!(app.keys("<C-x>"), []);
    assert!(app.message().contains("still working"));
    assert_eq!(app.keys("<C-x>"), [Effect::Close(lab("7"))]);
    app.keys("<Esc>");

    // In the sidebar the cursor stays where the list goes on.
    app.keys("<Space>sggx");
    assert_eq!(app.effects, [Effect::Close(mac("1"))]);
    app.session(&mac("1"), |_| false);
    assert_eq!(app.shown().sidebar.cursor, Some(mac("3")));
    assert!(matches!(app.keys("u"), [Effect::Start { .. }]));

    let end = Click::End { session: mac("3") };
    assert_eq!(app.clicks(end), [Effect::Close(mac("3"))]);
}

#[test]
fn only_the_chosen_session_is_ended_from_the_list() {
    // The list changes between the question and the answer.
    let mut app = App::on(mac("1"), Typing::Normal);
    app.status_of(&mac("3"), Status::Idle);
    app.status_of(&mac("1"), Status::Working);
    app.desk.open(mac("2"));
    app.runs("session.find");
    assert_eq!(app.keys("<C-x>"), []);
    assert!(
        app.message()
            .starts_with("omp  miniphant on mac is still working")
    );
    app.status_of(&mac("3"), Status::Blocked);
    assert_eq!(app.keys("<C-x>"), [Effect::Close(mac("1"))]);

    // After it is gone the next one is chosen, not the first.
    let mut app = App::on(mac("2"), Typing::Normal);
    app.runs("session.find");
    assert_eq!(app.keys("<C-j><C-x>"), [Effect::Close(mac("1"))]);
    app.session(&mac("1"), |_| false);
    assert_ne!(app.keys("<C-x>"), [Effect::Close(mac("3"))]);
}

#[test]
fn a_session_whose_machine_is_away_ends_when_it_is_back() {
    let mut app = App::on(lab("7"), Typing::Normal);
    app.status_of(&lab("7"), Status::Idle);
    let mut machines = app.desk.machines.clone();
    machines[1].connected = false;
    app.machines(machines.clone());
    let reconnects = Effect::Reconnect {
        machine: "m2".into(),
    };
    assert_eq!(app.runs("session.close"), [reconnects]);
    let waits = "“End session” waits for lab. esc drops it";
    assert_eq!(app.message(), waits);
    // It goes on being said, and pressing twice wants it once.
    assert_eq!(app.runs("session.close"), []);
    app.keys("<C-w>w");
    assert_eq!(app.message(), waits);
    machines[1].connected = true;
    assert_eq!(app.machines(machines.clone()), [Effect::Close(lab("7"))]);

    // Dropped, it does not.
    let mut app = App::on(lab("7"), Typing::Normal);
    app.status_of(&lab("7"), Status::Idle);
    machines[1].connected = false;
    app.machines(machines.clone());
    app.runs("session.close");
    app.keys("<Esc>");
    assert_eq!(app.message(), "");
    machines[1].connected = true;
    assert_eq!(app.machines(machines), []);
    // Later it ends by itself, and its window says so.
    app.session(&lab("7"), |_| false);
    assert!(app.window().problem.is_some());
}
