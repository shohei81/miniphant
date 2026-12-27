//! What may be wrong with a machine.

use std::time::Duration;

use super::*;

fn load(window: WindowId, machine: &str) -> Effect {
    let machine = machine.into();
    let view = View::Diagnosis { machine };
    Effect::Load { window, view }
}

const FIRST: [&str; 8] = [
    "All of it.",
    "",
    "Hub",
    "  runs: for 1 min",
    "  terminals: process 7",
    "",
    "Sessions",
    "  1 web: idle",
];

/// Opened beside session `1`, with an answer.
fn diagnosis() -> App {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("<Space>mi");
    app.desk.set_text(app.focus(), text(&FIRST));
    app
}

fn line(app: &App) -> String {
    let lines = app.desk.lines(app.focus(), app.at().0, 1);
    lines[0].text.clone()
}

#[test]
fn it_is_asked_for_every_five_seconds_while_it_is_on_show() {
    let mut app = App::on(mac("1"), Typing::Normal);
    let asked = app.keys("<Space>mi").to_vec();
    let window = app.focus();
    assert_eq!(asked, [load(window, "m1")], "once");
    assert_eq!(app.views(), ["1", "diagnosis m1*"]);
    assert_eq!(app.shown().status.detail, "mac");
    assert!(
        app.wait_ms
            .is_some_and(|wait| wait > 4_000 && wait <= 5_000)
    );
    app.desk.set_text(window, text(&FIRST));
    assert_eq!(app.keys("j"), [], "not with every key");
    assert_eq!(app.waits(), [load(window, "m1")]);
    // Also when there was no answer yet.
    assert_eq!(app.waits(), [load(window, "m1")]);

    app.runs("tab.new");
    assert_eq!(app.wait_ms, None, "nobody looks");
    app.desk.panes.get_mut(&window).unwrap().asked =
        Instant::now().checked_sub(Duration::from_secs(5));
    app.status_of(&mac("2"), Status::Working);
    assert_eq!(app.effects, []);
    assert_eq!(app.runs("tab.previous"), [load(window, "m1")]);
    app.keys("q");
    assert_eq!(app.views(), ["1*"]);
    assert_eq!(app.wait_ms, None);
}

#[test]
fn each_machine_has_its_own_also_one_that_is_away() {
    let mut app = diagnosis();
    let mut machines = machines();
    machines[1].connected = false;
    app.machines(machines.clone());
    let response = app.desk.diagnose("m2");
    app.take(response);
    let window = app.focus();
    assert_eq!(app.effects, [load(window, "m2")]);
    assert_eq!(app.views(), ["1", "diagnosis m1", "diagnosis m2*"]);
    app.runs("machine.doctor");
    assert_eq!(
        app.views(),
        ["1", "diagnosis m1", "diagnosis m2*"],
        "this one"
    );
    let response = app.desk.diagnose("m1");
    app.take(response);
    assert_eq!(
        app.views(),
        ["1", "diagnosis m1*", "diagnosis m2"],
        "there already"
    );
    // One that was taken out of the app is not asked any more.
    machines.pop();
    app.machines(machines);
    app.waits();
    assert!(!app.effects.contains(&load(window, "m2")));
}

#[test]
fn the_cursor_stays_on_its_line_and_nothing_moves_under_a_selection() {
    let mut app = diagnosis();
    app.keys("]]]]j");
    assert_eq!(line(&app), "  1 web: idle");
    let mut next = FIRST.to_vec();
    next[3] = "  runs: for 2 min";
    next.insert(4, "  lost: 5 s ago");
    next[8] = "  1 web: working";
    app.desk.set_text(app.focus(), text(&next));
    assert_eq!(line(&app), "  1 web: working");

    app.keys("V");
    assert_eq!(app.wait_ms, None, "it is not asked for");
    app.desk.set_text(app.focus(), text(&FIRST));
    app.keys("y");
    assert_eq!(app.copied(), "  1 web: working");
    app.keys("/");
    app.types("runs");
    app.desk.set_text(app.focus(), text(&FIRST));
    app.keys("<CR>");
    assert_eq!(line(&app), "  runs: for 2 min");
}

#[test]
fn all_of_it_is_copied_with_one_key() {
    let mut app = diagnosis();
    app.keys("GC");
    assert_eq!(app.copied(), FIRST.join("\n"));
    app.keys("ggyj");
    assert_eq!(app.copied(), "All of it.\n");
}
