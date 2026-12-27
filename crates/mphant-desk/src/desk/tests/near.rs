//! With more than one machine: what is started is where one is, or waits.

use super::*;

/// The machine of each session that starts, and its folder or command.
fn started(app: &App) -> Vec<String> {
    let starts = app.effects.iter().filter_map(|effect| match effect {
        Effect::Start { machine, cwd, .. } => Some(format!("{machine} {cwd}")),
        _ => None,
    });
    starts.collect()
}

fn turns(app: &mut App, machine: &str, on: bool) {
    let mut machines = app.desk.machines.clone();
    let one = machines.iter_mut().find(|one| one.id == machine);
    one.unwrap().connected = on;
    app.machines(machines);
}

/// In a window of `lab`, which is away; `mac` is this computer.
fn away() -> App {
    let mut app = App::on(mac("1"), Typing::Normal);
    for machine in ["m1", "m2"] {
        app.desk.set_start_options(machine, options());
    }
    app.desk.open(lab("7"));
    app.says(&lab("7"), Typing::Normal);
    turns(&mut app, "m2", false);
    app
}

const PLACE: &str = "m2 /Users/me/repo/train";

#[test]
fn nothing_starts_on_another_machine_than_the_one_of_the_window() {
    for (typed, waits) in [
        ("<Space>tn", "New terminal"),
        (":terminal", ":terminal"),
        (":!make", ":!make"),
        (":New claude", ":New claude"),
        ("<Space>tt", "Show or hide terminal"),
    ] {
        let mut app = away();
        match typed.strip_prefix(':') {
            Some(line) => {
                app.runs("line.open");
                app.types(line);
                app.keys("<CR>");
            }
            None => {
                app.keys(typed);
            }
        }
        assert_eq!(started(&app), Vec::<String>::new(), "{typed}");
        assert_eq!(
            app.effects,
            [Effect::Reconnect {
                machine: "m2".into()
            }],
            "{typed}"
        );
        let said = app.message();
        assert!(
            said.ends_with("waits for lab. esc drops it"),
            "{typed}: {said}"
        );
        assert!(said.contains(waits), "{typed}: {said}");
        turns(&mut app, "m2", true);
        assert_eq!(started(&app), [PLACE], "{typed}");
    }
}

#[test]
fn an_empty_window_is_on_the_machine_one_was_on_last() {
    // Its sessions are not listed any more, either.
    for forgets in [false, true] {
        let mut app = away();
        if forgets {
            let mut machines = app.desk.machines.clone();
            machines[1].sessions.clear();
            app.machines(machines);
        }
        app.runs("tab.new");
        app.keys("<Space>tn");
        assert_eq!(started(&app), Vec::<String>::new());
        // It was asked for there, wherever one was meanwhile.
        app.runs("tab.new");
        app.desk.open(mac("2"));
        app.machines(machines());
        assert_eq!(started(&app), Vec::<String>::new());
        app.runs("tab.2");
        let on: Vec<_> = started(&app)
            .iter()
            .map(|one| one[..2].to_string())
            .collect();
        assert_eq!(on, ["m2"]);
    }
}

#[test]
fn what_starts_in_a_window_says_which_machine_it_is_on() {
    let mut app = App::on(lab("7"), Typing::Normal);
    app.runs("terminal.new");
    assert_eq!(started(&app), [PLACE]);
    // Beside the shell that is on its way, and where a session has ended.
    app.runs("terminal.new");
    assert_eq!(started(&app)[0][..2], *"m2");
    let mut app = App::on(lab("7"), Typing::Normal);
    app.session(&lab("7"), |_| false);
    app.desk.recent = vec![mac("1")];
    app.runs("terminal.new");
    assert_eq!(started(&app)[0][..2], *"m2");
}

#[test]
fn what_ended_last_opens_and_not_what_ended_elsewhere_before() {
    let mut app = App::on(lab("7"), Typing::Normal);
    app.session(&mac("1"), |_| false);
    app.session(&lab("7"), |_| false);
    app.runs("tab.new");
    turns(&mut app, "m2", false);
    app.runs("session.reopen");
    assert_eq!(started(&app), Vec::<String>::new());
    turns(&mut app, "m2", true);
    assert_eq!(started(&app)[0][..2], *"m2");
}

#[test]
fn who_was_nowhere_yet_starts_on_this_computer_or_chooses() {
    let mut app = App::new();
    app.runs("terminal.new");
    assert_eq!(started(&app), ["m1 /Users/me"]);
    let mut app = App::new();
    let mut machines = machines();
    machines[0].here = false;
    app.machines(machines);
    app.runs("terminal.new");
    assert_eq!(started(&app), Vec::<String>::new());
    assert_eq!(app.message(), "Choose a session first: ␣fb");
}

#[test]
fn a_new_session_stays_with_the_machine_of_its_window() {
    let button = |app: &App| {
        let strip = app.picker().strip;
        let machine = strip
            .into_iter()
            .find(|item| item.part == StripPart::Machine);
        machine.map(|item| item.text)
    };
    let rows = |app: &App| -> Vec<String> {
        let rows = app.picker().rows.into_iter();
        rows.map(|row| row.text).collect()
    };
    let offered = [
        "The folders on lab come here once it is connected",
        "Start on mac instead",
    ];
    let mut app = away();
    app.keys("<Space>an");
    assert_eq!(rows(&app), offered);
    assert_eq!(button(&app).as_deref(), Some("lab"));
    assert_eq!(
        app.effects,
        [Effect::Reconnect {
            machine: "m2".into()
        }]
    );
    app.keys("<CR>");
    assert_eq!(started(&app), Vec::<String>::new());
    // Its folders come as soon as it does.
    turns(&mut app, "m2", true);
    assert_eq!(rows(&app)[0], "train");
    app.keys("<CR>");
    assert_eq!(started(&app), [PLACE]);

    // The other one only when it is chosen.
    let mut app = away();
    app.keys("<Space>an<C-n><CR>");
    assert_eq!(started(&app), Vec::<String>::new());
    assert_eq!(button(&app).as_deref(), Some("mac"));
    app.keys("<CR>");
    assert_eq!(started(&app)[0][..2], *"m1");

    // It goes away while one chooses.
    let mut app = App::on(lab("7"), Typing::Normal);
    app.desk.set_start_options("m2", options());
    app.keys("<Space>an");
    turns(&mut app, "m2", false);
    assert_eq!(rows(&app), offered);
    app.keys("<CR>");
    assert_eq!(started(&app), Vec::<String>::new());
}

#[test]
fn the_machine_is_named_first_and_wherever_one_ends_something() {
    let mut app = App::on(mac("2"), Typing::Normal);
    app.runs("window.vsplit");
    app.keys("<Esc>");
    app.clicks(Click::Session {
        session: lab("7"),
        split: true,
    });
    let heads = |app: &App| -> Vec<String> {
        let windows = app.shown().windows.into_iter();
        windows.map(|one| one.head.unwrap().detail).collect()
    };
    assert_eq!(heads(&app), ["mac", "lab"]);
    assert_eq!(app.shown().status.detail, "lab");
    assert_eq!(app.shown().tabs[0].title, "train  lab");
    app.runs("diff.show");
    assert_eq!(heads(&app)[1], "lab  changes");
    app.runs("jump.back");
    // Also of what is on its way there.
    app.runs("terminal.new");
    assert_eq!(heads(&app)[2], "lab  starting…");
    app.runs("window.close");

    let ends = "codex  train on lab is still working. The same again ends it, or :bd!";
    app.runs("session.close");
    assert_eq!(app.message(), ends);
    app.session(&lab("7"), |_| false);
    let said = app.window().problem.unwrap_or_default() + &app.message();
    assert!(said.contains("train"), "{said}");

    // With one there is nothing to tell apart.
    let mut app = App::on(mac("2"), Typing::Normal);
    let mut only = machines();
    only.truncate(1);
    app.machines(only);
    app.runs("window.vsplit");
    app.keys("<Esc>");
    assert_eq!(app.shown().status.detail, "");
}

#[test]
fn earlier_conversations_name_their_machine_also_while_another_is_away() {
    let mut app = away();
    app.desk.set_conversations(
        "m1",
        vec![Conversation {
            agent: "omp".into(),
            id: "c1".into(),
            title: "Fix it".into(),
            cwd: "/Users/me/repo/site".into(),
            ..Conversation::default()
        }],
    );
    app.runs("session.resume");
    assert!(app.picker().rows[0].detail.ends_with("  mac"));
}
