//! An agent that runs goes on with another model, or hands over to another
//! agent.

use super::*;
use crate::{HarnessState, Model, StripPart};

fn model(id: &str, title: &str, efforts: &[&str]) -> Model {
    Model {
        id: id.into(),
        title: title.into(),
        efforts: efforts.iter().map(|effort| (*effort).into()).collect(),
        effort: efforts.first().map(|effort| (*effort).into()),
        ..Model::default()
    }
}

/// Claude Code in session `3`, idle, on `opus` with `high`.
fn claude() -> App {
    let mut app = App::on(mac("3"), Typing::Normal);
    let mut options = options();
    let claude = &mut options.harnesses[1];
    claude.switches = true;
    claude.model = Some("sonnet".into());
    claude.models = vec![
        model("opus", "Opus 5.6", &["low", "high", "max"]),
        model("sonnet", "Sonnet 5.6", &["low", "high"]),
        model("haiku", "Haiku 5", &[]),
    ];
    app.desk.set_start_options("m1", options);
    app.session(&mac("3"), |info| {
        info.status = Status::Idle;
        info.conversation = Some("c3".into());
        info.model = Some("opus".into());
        info.effort = Some("high".into());
        true
    });
    app
}

fn current(app: &App) -> Vec<String> {
    let rows = app.picker().rows.into_iter();
    rows.filter(|row| row.current).map(|row| row.text).collect()
}

fn to(model: Option<&str>, effort: Option<&str>) -> Effect {
    Effect::SetModel {
        session: mac("3"),
        model: model.map(Into::into),
        effort: effort.map(Into::into),
    }
}

#[test]
fn a_model_is_chosen_with_its_effort() {
    let mut app = claude();
    app.keys("<Space>am");
    assert_eq!(app.picker().title, "Model of claude  site");
    assert_eq!(app.rows(), ["Opus 5.6", "Sonnet 5.6", "Haiku 5"]);
    assert_eq!(current(&app), ["Opus 5.6"]);
    // Its effort goes along when the model has it.
    app.types("son");
    assert_eq!(app.keys("<CR>"), [], "nothing changes yet");
    assert_eq!(app.picker().title, "Effort of Sonnet 5.6");
    assert_eq!(
        (app.rows(), current(&app)),
        (vec!["Low".to_string(), "High".into()], vec!["High".into()])
    );
    assert_eq!(app.keys("<CR>"), [to(Some("sonnet"), Some("high"))]);
    assert_eq!(app.shown().picker, None);
    assert_eq!(app.message(), "Switching to Sonnet 5.6 · High…");

    // `<Esc>` leads back, then away, and nothing has changed.
    app.keys("<Space>am<C-j><CR><Esc>");
    assert_eq!(app.picker().title, "Model of claude  site");
    assert_eq!(app.keys("<Esc>"), []);
    assert_eq!(app.shown().picker, None);

    // One without efforts asks for none.
    app.keys("<Space>am");
    app.types("haiku");
    assert_eq!(app.keys("<CR>"), [to(Some("haiku"), None)]);

    app.keys("<Space>am<C-e>");
    assert_eq!(app.picker().title, "Effort of claude  site");
    app.types("max");
    assert_eq!(app.keys("<CR>"), [to(None, Some("max"))]);
}

#[test]
fn the_composer_says_what_runs_and_lists_the_others() {
    let mut app = claude();
    app.runs("agent.chat");
    let strip = |app: &App| -> Vec<_> {
        let strip = app.window().composer.unwrap().strip.into_iter();
        strip.map(|item| item.text).collect()
    };
    assert_eq!(strip(&app), ["Claude Code", "Opus 5.6", "High"]);
    app.session(&mac("3"), |info| {
        info.model = None;
        info.effort = None;
        true
    });
    assert_eq!(
        strip(&app),
        ["Claude Code", "Sonnet 5.6", "Low"],
        "its own choice"
    );
    // A model nobody lists is told as the hub does.
    app.session(&mac("3"), |info| {
        info.model = Some("mythos-1".into());
        true
    });
    assert_eq!(strip(&app), ["Claude Code", "mythos-1"]);

    let window = app.focus();
    let part = StripPart::Model;
    app.clicks(Click::Run { window, part });
    assert_eq!(app.rows().len(), 3);
    app.keys("<Esc>");
    let part = StripPart::Agent;
    app.clicks(Click::Run { window, part });
    assert_eq!(current(&app), ["Claude Code"]);
}

#[test]
fn escape_leaves_the_models_and_the_agents() {
    let mut app = claude();
    // It leads back from the efforts alone.
    app.keys("<Space>am<CR><C-o>");
    assert_eq!(app.picker().title, "Model of claude  site");
    app.keys("<Esc>");
    assert_eq!(app.shown().picker, None);
    app.keys("<Space>am<CR><C-a><Esc>");
    assert_eq!(app.shown().picker, None);
}

#[test]
fn what_cannot_be_changed_from_here_is_said() {
    let mut app = App::on(mac("1"), Typing::Normal);
    assert_eq!(app.keys("<Space>am"), []);
    assert_eq!(app.shown().picker, None);
    assert_eq!(
        app.message(),
        "omp changes this only on its own screen: ␣ap"
    );
    // Nor by way of the other agents.
    let (window, part) = (app.focus(), StripPart::Agent);
    app.clicks(Click::Run { window, part });
    app.desk.say("", false);
    app.keys("<C-o>");
    assert_eq!(app.picker().title, "Hand omp  miniphant over to");
    assert_eq!(
        app.message(),
        "omp changes this only on its own screen: ␣ap"
    );
    app.keys("<Esc>");
    app.desk.open(mac("2"));
    app.runs("agent.model");
    assert_eq!(app.message(), "There is no agent here");
    // This device may only watch.
    let mut machines = machines();
    machines[0].control = false;
    app.machines(machines);
    app.desk.open(mac("3"));
    app.runs("agent.model");
    assert_eq!(app.message(), "This device may only watch mac");
}

#[test]
fn another_agent_gets_the_conversation_and_a_message_to_send() {
    let mut app = claude();
    app.keys("<Space>am<C-a>");
    assert_eq!(app.picker().title, "Hand claude  site over to");
    app.types("codex");
    app.keys("<CR>");
    let window = app.focus();
    let [
        Effect::Start {
            cwd,
            harness,
            resume,
            ..
        },
        take,
    ] = &app.effects[..]
    else {
        panic!("{:?}", app.effects);
    };
    assert_eq!(cwd, "/Users/me/repo/site");
    assert_eq!((harness.as_deref(), resume), (Some("codex"), &None));
    let (draft, session) = (app.draft(), mac("3"));
    assert_eq!(*take, Effect::TakeAlong { draft, session });

    // Agents show their terminals here, but this message has to be seen.
    let written = app.window().composer.unwrap().text;
    assert!(written.starts_with("Go on with the work"), "{written}");
    app.desk.took_along(draft, "/up/1f.md");
    app.desk.opened(window, mac("9"));
    assert_eq!(app.views(), ["9 chat*"]);
    let composer = app.window().composer.unwrap();
    assert_eq!(composer.text, written);
    assert_eq!(composer.attachments[0].name, "conversation.md");
    assert_eq!(composer.attachments[0].path, "/up/1f.md");
    // The one that was here goes on.
    app.desk.open(mac("3"));
    assert_eq!(app.views(), ["3*"]);

    // The same agent is no other one.
    app.keys("<Space>am<C-a>");
    assert_eq!(app.keys("<CR>"), []);
}

#[test]
fn a_conversation_goes_along_with_the_agent_it_was_written_for() {
    let mut app = claude();
    let window = app.hands_over();
    let draft = app.draft();
    // The user looks at another session there meanwhile.
    app.desk.chats.insert(mac("1"), true);
    app.desk.open(mac("1"));
    app.desk.took_along(draft, "/up/c.md");
    assert_eq!(app.written().1, [""; 0]);
    app.desk.opened(window, mac("9"));
    app.lists("9");
    app.desk.open(mac("9"));
    let (text, files) = app.written();
    assert!(text.starts_with("Go on with the work"), "{text}");
    assert_eq!(files, ["/up/c.md"]);

    // It is not given back to its own session when the other does not start.
    let mut app = claude();
    app.desk.chats.insert(mac("3"), true);
    let window = app.hands_over();
    let draft = app.draft();
    app.desk.failed(window, "Codex is not there.");
    app.desk.took_along(draft, "/up/c.md");
    assert_eq!(app.views(), ["3 chat*"]);
    assert_eq!(app.written().1, [""; 0]);
}

#[test]
fn a_message_to_hand_over_with_is_seen_beside_terminals_too() {
    let mut app = claude();
    app.desk.configure("[agents]\nview = \"terminal\"\n");
    let window = app.hands_over();
    let draft = app.draft();
    app.desk.opened(window, mac("9"));
    app.desk.took_along(draft, "/up/c.md");
    assert_eq!(app.views(), ["9 chat*"]);
    assert_eq!(app.written().1, ["/up/c.md"]);
}

#[test]
fn before_anything_was_said_there_is_nothing_to_hand_over() {
    let mut app = claude();
    app.session(&mac("3"), |info| {
        info.conversation = None;
        true
    });
    app.hands_over();
    assert!(matches!(&app.effects[..], [Effect::Start { .. }]));
    assert_eq!(app.written().0, "");
}

#[test]
fn a_hand_over_leaves_what_was_written_for_one_that_failed() {
    let mut app = claude();
    app.runs("tab.new");
    app.keys("<Space>an<CR>");
    app.writes("fix the tests");
    app.desk.failed(app.focus(), "no omp");
    app.desk.open(mac("3"));
    app.hands_over();
    assert!(app.written().0.starts_with("Go on with the work"));
    app.keys("<Esc><Space><Tab><Tab><Space>an<CR>");
    assert_eq!(app.written().0, "fix the tests");
}

#[test]
fn the_settings_list_every_harness_there_is() {
    let mut app = claude();
    let mut options = options();
    let [omp, claude, codex] = &mut options.harnesses[..] else {
        panic!("three harnesses");
    };
    omp.version = Some("1.2".into());
    omp.resumes = true;
    omp.switches = true;
    claude.state = HarnessState::NotInstalled;
    claude.set_up = Some(crate::SetUpStep::Install);
    codex.account = Some("API key".into());
    app.desk.set_start_options("m1", options);
    let rows = app.desk.harnesses("m1");
    let told: Vec<_> = rows
        .iter()
        .map(|row| {
            (
                &*row.group,
                &*row.title,
                &*row.detail,
                row.account.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        told,
        [
            (
                "Ready",
                "omp",
                "1.2 · Conversations, resuming, changing the model",
                None
            ),
            ("Ready", "Codex", "As a terminal", Some("API key")),
            (
                "Supported",
                "Claude Code",
                "Not installed · As a terminal",
                None
            ),
        ]
    );
    assert_eq!(rows[2].action.as_deref(), Some("Install"));
    assert_eq!(app.desk.harnesses("m2"), []);
}
