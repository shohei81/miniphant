//! Ending sessions, opening them again, and earlier conversations.

use super::*;
use crate::{Conversation, HarnessState, SetUpStep};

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
fn a_session_that_is_ended_takes_its_window_along_and_comes_back() {
    let mut app = at_work();
    app.runs("window.vsplit");
    app.desk.open(mac("2"));
    app.runs("window.left");
    assert_eq!(app.keys("<Space>ak"), [Effect::Close(mac("1"))]);
    assert_eq!(app.views(), ["1*", "2"], "its hub has not ended it yet");
    app.session(&mac("1"), |_| false);
    assert_eq!(app.views(), ["2*"]);
    assert_eq!(
        app.message(),
        "omp  miniphant has ended. ␣au opens it again"
    );

    app.runs("session.reopen");
    assert_eq!(app.views(), ["starting*"], "nothing gives way to it");
    assert_eq!(app.shown().tabs.len(), 2);
    let (window, cwd, run, resume) = started(&app);
    assert_eq!(cwd, "/Users/me/repo/miniphant");
    assert_eq!(run.as_deref(), Some("omp kimi high"));
    assert_eq!(resume.as_deref(), Some("c1"));
    app.desk.opened(window, mac("9"));
    assert_eq!(app.runs("session.reopen"), []);
    assert_eq!(app.message(), "Nothing has ended here");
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
        Some("claude  site has ended. ␣au opens it again")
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
fn a_shell_comes_back_only_when_the_user_ended_it() {
    let mut app = App::on(mac("2"), Typing::Normal);
    app.session(&mac("2"), |_| false);
    app.runs("session.reopen");
    assert_eq!(app.message(), "Nothing has ended here", "`exit` was meant");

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
    assert_eq!(app.runs("session.reopen"), []);
    away[1].connected = true;
    app.machines(away);
    app.runs("session.reopen");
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
    assert_eq!(app.keys("<C-d>"), [Effect::Close(mac("2"))]);
    app.session(&mac("2"), |_| false);
    app.types("");
    assert_eq!(app.rows().len(), 3, "the list stays");
    // One that works is asked about, as everywhere.
    app.types("train");
    assert_eq!(app.keys("<C-d>"), []);
    assert!(app.message().contains("still working"));
    assert_eq!(app.keys("<C-d>"), [Effect::Close(lab("7"))]);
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
