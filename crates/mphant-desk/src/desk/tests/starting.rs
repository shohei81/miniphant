//! What a new session starts with.

use super::*;
use crate::{HarnessState, Model, SetUpStep, StripPart};

fn model(id: &str, title: &str, efforts: &[&str]) -> Model {
    Model {
        id: id.into(),
        title: title.into(),
        efforts: efforts.iter().map(|effort| (*effort).into()).collect(),
        effort: efforts.first().map(|effort| (*effort).into()),
        ..Model::default()
    }
}

/// `mac` with models, and with agents that cannot be used.
fn choices() -> StartOptions {
    let mut options = options();
    let [omp, claude, codex] = &mut options.harnesses[..] else {
        panic!("three harnesses");
    };
    omp.models = vec![model("a/kimi", "Kimi", &[])];
    claude.account = Some("Claude Max".into());
    claude.models = vec![
        model("opus", "Opus 5.6", &["low", "high", "xhigh"]),
        model("sonnet", "Sonnet 5.6", &["low", "high"]),
        model("haiku", "Haiku 5", &[]),
    ];
    claude.model = Some("opus".into());
    claude.effort = Some("high".into());
    codex.state = HarnessState::SignedOut;
    codex.set_up = Some(SetUpStep::SignIn);
    options.harnesses.push(Harness {
        name: "opencode".into(),
        title: "opencode".into(),
        state: HarnessState::NotInstalled,
        ..Harness::default()
    });
    options
}

fn panel() -> App {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.desk.set_start_options("m1", choices());
    app.keys("<Space>an");
    app
}

fn strip(app: &App) -> Vec<String> {
    let items = app.picker().strip.into_iter();
    items.map(|item| item.text).collect()
}

/// The folder and what runs in it, of the session that is started.
fn started(app: &App) -> (String, String) {
    match &app.effects[..] {
        [
            Effect::Start {
                cwd,
                harness: Some(harness),
                model,
                effort,
                ..
            },
        ] => {
            let part = |part: &Option<String>| part.clone().unwrap_or("-".into());
            (
                cwd.rsplit('/').next().unwrap().into(),
                format!("{harness} {} {}", part(model), part(effort)),
            )
        }
        other => panic!("nothing was started: {other:?}"),
    }
}

fn current(app: &App) -> Vec<String> {
    let rows = app.picker().rows.into_iter();
    rows.filter(|row| row.current).map(|row| row.text).collect()
}

fn chosen(app: &App) -> String {
    let picker = app.picker();
    picker.rows[picker.chosen as usize].text.clone()
}

#[test]
fn everything_is_chosen_by_keys_alone() {
    let mut app = panel();
    app.types("site");
    assert_eq!(strip(&app), ["omp", "Default model", "mac"]);
    assert_eq!(app.picker().strip[0].key, "^a");

    app.keys("<C-a>");
    let picker = app.picker();
    assert_eq!(
        (picker.title.as_str(), picker.query.as_str()),
        ("Agent", "")
    );
    assert!(picker.strip[0].open);
    assert_eq!(app.rows(), ["omp", "Claude Code", "Codex", "opencode"]);
    assert_eq!(
        (current(&app), chosen(&app)),
        (vec!["omp".into()], "omp".into())
    );
    app.keys("<C-a>");
    assert_eq!(chosen(&app), "Claude Code", "the same key goes on");
    app.keys("<CR>");
    let picker = app.picker();
    assert_eq!(
        (picker.title.as_str(), picker.query.as_str()),
        ("New session", "site"),
        "back to what was typed"
    );
    assert_eq!(app.rows(), ["site"]);
    assert_eq!(strip(&app), ["Claude Code", "Opus 5.6", "High", "mac"]);

    app.keys("<C-o>");
    let picker = app.picker();
    let first = &picker.rows[0];
    assert_eq!(
        (first.text.as_str(), first.detail.as_str(), first.current),
        ("Default", "Opus 5.6", true)
    );
    app.types("son");
    assert_eq!(app.rows(), ["Sonnet 5.6"]);
    app.keys("<CR><C-e>");
    assert_eq!(app.rows(), ["Default", "Low", "High"]);
    app.keys("<C-e><Esc>");
    assert_eq!(strip(&app)[2], "High", "nothing was taken");
    app.keys("<C-e><C-e><CR>");
    assert_eq!(strip(&app), ["Claude Code", "Sonnet 5.6", "Low", "mac"]);
    app.keys("<CR>");
    assert_eq!(started(&app), ("site".into(), "claude sonnet low".into()));
}

#[test]
fn a_folder_starts_with_what_it_ran_last() {
    let mut app = panel();
    app.types("site");
    app.keys("<C-a><C-a><CR><C-o><C-n><CR><CR>");
    assert_eq!(started(&app).1, "claude opus -");
    app.desk.opened(1, mac("3"));

    // Saved and read again; a file of an older version has none of this.
    let saved = app.desk.save();
    let older: String = {
        let mut value: serde_json::Value = serde_json::from_str(&saved).unwrap();
        value.as_object_mut().unwrap().remove("memory");
        value.to_string()
    };
    let again = |saved: &str| {
        let mut app = App::from(Desk::new(Some(saved)));
        app.desk.set_start_options("m1", choices());
        app.runs("agent.new");
        app
    };
    assert_eq!(strip(&again(&older))[0], "Claude Code");

    let mut app = again(&saved);
    app.types("miniphant");
    app.keys("<C-a>");
    app.types("omp");
    app.keys("<CR><CR>");
    assert_eq!(started(&app), ("miniphant".into(), "omp - -".into()));
    app.desk.failed(app.focus(), "");
    app.runs("agent.new");
    // What the panel says follows the folder.
    app.types("site");
    assert_eq!(strip(&app)[..2], ["Claude Code", "Opus 5.6"]);
    app.types("miniphant");
    assert_eq!(strip(&app)[0], "omp");
    app.types("議事");
    assert_eq!(strip(&app)[0], "omp", "a new folder: what was started last");
    // What is chosen here holds for each of them, with the agent's own model.
    app.keys("<C-a><C-a><CR>");
    app.types("miniphant");
    app.keys("<CR>");
    assert_eq!(started(&app), ("miniphant".into(), "claude opus -".into()));
}

#[test]
fn what_is_no_longer_on_offer_is_not_asked_for() {
    let mut app = panel();
    app.keys("<C-a><C-a><CR><C-o>");
    app.types("sonnet");
    app.keys("<CR><C-e>");
    app.types("high");
    app.keys("<CR><CR>");
    assert_eq!(started(&app).1, "claude sonnet high");
    app.desk.failed(1, "");
    let mut fewer = choices();
    fewer.harnesses[1].models.remove(1);
    app.desk.set_start_options("m1", fewer);
    app.runs("agent.new");
    app.keys("<CR>");
    assert_eq!(started(&app).1, "claude - high");
    app.desk.failed(1, "");
    // Signed out since: the next one that can be used.
    let mut out = choices();
    out.harnesses[1].state = HarnessState::SignedOut;
    app.desk.set_start_options("m1", out);
    app.runs("agent.new");
    assert_eq!(strip(&app)[0], "omp");
}

#[test]
fn an_agent_that_cannot_be_used_is_set_up() {
    let mut app = panel();
    app.keys("<C-a>");
    let rows = app.picker().rows;
    assert_eq!(rows[1].detail, "Claude Max");
    assert_eq!(
        (
            rows[2].quiet,
            rows[2].detail.as_str(),
            rows[2].action.as_deref()
        ),
        (true, "", Some("Sign in"))
    );
    app.types("opencode");
    app.keys("<CR>");
    assert_eq!(app.effects, [], "the hub cannot do that");
    assert_eq!(app.message(), "Install opencode on that machine first");
    app.types("codex");
    app.keys("<CR>");
    let window = app.focus();
    assert_eq!(
        app.effects,
        [Effect::SetUpAgent {
            window,
            machine: "m1".into(),
            harness: "codex".into(),
            step: SetUpStep::SignIn,
        }]
    );
    assert_eq!(app.views(), ["1", "starting*"]);
    app.desk.opened(window, mac("8"));
    assert_eq!(app.views(), ["1", "8*"]);
}

#[test]
fn a_click_on_the_strip_does_what_its_key_does() {
    let mut app = panel();
    app.types("site");
    let strip_of = |part| Click::Strip { part };
    app.clicks(strip_of(StripPart::Agent));
    assert_eq!(app.picker().title, "Agent");
    app.clicks(strip_of(StripPart::Machine));
    assert_eq!(app.rows(), ["mac", "lab"]);
    app.clicks(Click::Pick { index: 1 });
    let picker = app.picker();
    assert_eq!((picker.query.as_str(), picker.busy), ("site", true));
    app.desk.set_start_options(
        "m2",
        StartOptions {
            home: "/home/me".into(),
            harnesses: vec![Harness {
                name: "codex".into(),
                title: "Codex".into(),
                ..Harness::default()
            }],
            folders: vec![Folder {
                path: "/home/me/site".into(),
                used_at: None,
                repo: false,
            }],
            more: false,
        },
    );
    assert_eq!(strip(&app), ["Codex", "lab"]);
    app.keys("<CR>");
    assert_eq!(started(&app), ("site".into(), "codex - -".into()));
}
