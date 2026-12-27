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
        // It was asked for there, wherever one is by then.
        app.runs("tab.new");
        app.desk.open(mac("2"));
        app.machines(machines());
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
    // Beside its branch and what is on show, for an app to draw all of them.
    let mut branched = app.desk.machines.clone();
    branched[1].sessions[0].branch = Some("fix-clean".into());
    app.machines(branched);
    let heads = |app: &App| -> Vec<String> {
        let windows = app.shown().windows.into_iter();
        windows
            .map(|one| {
                let head = one.head.unwrap();
                let says = [head.machine, head.branch, Some(head.detail)];
                let says: Vec<_> = says.into_iter().flatten().collect();
                says.join(" ").trim_end().into()
            })
            .collect()
    };
    let status = |app: &App| app.shown().status.machine;
    assert_eq!(heads(&app), ["mac", "lab fix-clean"]);
    assert_eq!(status(&app).as_deref(), Some("lab"));
    assert_eq!(app.shown().tabs[0].title, "train  lab");
    app.runs("diff.show");
    assert_eq!(heads(&app)[1], "lab fix-clean changes");
    app.runs("jump.back");
    // Also of what is on its way there.
    app.runs("terminal.new");
    assert_eq!(heads(&app)[2], "lab starting…");
    assert_eq!(status(&app).as_deref(), Some("lab"));
    turns(&mut app, "m2", false);
    assert_eq!(status(&app).as_deref(), Some("lab"));
    turns(&mut app, "m2", true);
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
    assert_eq!(status(&app), None);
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

/// Asks for it in the window of `lab`, which is away.
fn asks(app: &mut App, typed: &str) {
    if let Some(line) = typed.strip_prefix(':') {
        app.runs("line.open");
        app.types(line);
        app.keys("<CR>");
    } else {
        app.keys(typed);
    }
}

/// Which window has the keyboard, and what it shows.
fn works(app: &App) -> (u32, String, Mode) {
    (app.window().id, app.shown().status.name, app.mode())
}

#[test]
fn what_waits_is_done_wherever_one_is_when_the_machine_is_back() {
    for (typed, called) in [
        ("<Space>tn", "New terminal"),
        (":terminal", ":terminal"),
        (":!make", ":!make"),
        (":New claude", ":New claude"),
        ("<Space>tt", "Show or hide terminal"),
    ] {
        // Its window is in another tab, or shows another session by now, or
        // is closed; and one writes, or not.
        for (how, writes) in (0..3).flat_map(|how| [(how, false), (how, true)]) {
            let mut app = away();
            asks(&mut app, typed);
            match how {
                0 => {
                    app.runs("tab.new");
                    app.desk.open(mac("2"));
                }
                1 => {
                    app.desk.open(mac("2"));
                }
                _ => {
                    app.runs("tab.new");
                    app.desk.open(mac("2"));
                    app.runs("tab.only");
                }
            }
            app.says(&mac("2"), Typing::Normal);
            if writes {
                app.keys("i");
            }
            let before = works(&app);
            turns(&mut app, "m2", true);
            let told = format!("{typed} {how} {writes}");
            assert_eq!(started(&app), [PLACE], "{told}");
            assert_eq!(works(&app), before, "{told}");
            let said = app.message();
            let there = format!("“{called}” is done on lab: ");
            assert!(said.starts_with(&there), "{told}: {said}");
            assert!(said.ends_with(" leads there"), "{told}: {said}");
            // It can be read also when it comes while one types.
            app.keys("j");
            assert_eq!(app.message(), said, "{told}");
            Instant::pass(Duration::from_secs(5));
            app.keys("j");
            assert_eq!(app.message(), "", "{told}");
        }
    }
}

#[test]
fn an_undo_that_waits_is_done_wherever_it_was_asked_for() {
    for stays in [true, false] {
        let mut app = App::on(lab("7"), Typing::Normal);
        app.session(&lab("7"), |_| false);
        app.desk.open(mac("1"));
        app.says(&mac("1"), Typing::Normal);
        turns(&mut app, "m2", false);
        app.keys("<Space>bu");
        let waits = "“Open what ended last again” waits for lab. esc drops it";
        assert_eq!(app.message(), waits);
        if !stays {
            app.runs("tab.new");
            app.desk.open(mac("2"));
            // Another one that ends meanwhile is not the one that was meant.
            app.session(&mac("3"), |_| false);
        }
        turns(&mut app, "m2", true);
        assert_eq!(started(&app)[0][..2], *"m2", "{stays}");
        assert_eq!(started(&app).len(), 1);
        assert!(!app.message().contains("waits"), "{}", app.message());
        if !stays {
            assert_eq!(app.desk.layout.current(), 1);
        }
    }
}

#[test]
fn a_list_that_waited_takes_the_keyboard_only_when_it_is_asked_for() {
    let mut app = away();
    let mut only = app.desk.machines.clone();
    only.retain(|one| one.id == "m2");
    app.machines(only.clone());
    app.keys("<Space>an");
    let waits = "“New session” waits for lab. esc drops it";
    assert_eq!(app.message(), waits);
    app.runs("tab.new");
    app.machines(vec![machines().remove(0), only.remove(0)]);
    app.desk.open(mac("2"));
    app.says(&mac("2"), Typing::Normal);
    turns(&mut app, "m2", true);
    assert_eq!(app.mode(), Mode::Normal);
    let goes_on = "lab is connected: ␣an goes on there. esc drops it";
    assert_eq!(app.message(), goes_on);
    app.keys("<Space>an");
    let strip = app.picker().strip.into_iter();
    let mut machine = strip.filter(|item| item.part == StripPart::Machine);
    assert_eq!(machine.next().unwrap().text, "lab");
    app.keys("<Esc><Esc>");
    assert_eq!(app.message(), "");
    // The next one is about the window again.
    app.keys("<Space>an");
    let strip = app.picker().strip.into_iter();
    let mut machine = strip.filter(|item| item.part == StripPart::Machine);
    assert_eq!(machine.next().unwrap().text, "mac");
}

#[test]
fn what_cannot_be_done_any_more_is_said() {
    let mut app = away();
    app.keys("<Space>tn");
    let mut left = machines();
    left.truncate(1);
    app.machines(left);
    assert_eq!(app.message(), "“New terminal” could not be done any more");
    assert_eq!(started(&app), Vec::<String>::new());
}

#[test]
fn a_question_waits_until_one_stops_writing() {
    let mut app = away();
    let mut sessions = app.desk.machines.clone();
    sessions[1].sessions[0].worktree = true;
    app.machines(sessions);
    app.runs("session.close");
    app.runs("tab.new");
    app.desk.open(mac("2"));
    app.says(&mac("2"), Typing::Normal);
    app.keys("i");
    turns(&mut app, "m2", true);
    assert_eq!(app.shown().sheet, None);
    let asks = "“End session” has a question for you once you stop writing";
    assert_eq!(app.message(), asks);
    app.keys("<Esc>");
    assert!(app.shown().sheet.is_some());
}

#[test]
fn an_undo_that_failed_opens_also_when_its_window_is_gone() {
    let mut app = App::on(lab("7"), Typing::Normal);
    app.session(&lab("7"), |_| false);
    app.runs("session.reopen");
    let window = app.focus();
    turns(&mut app, "m2", false);
    let response = app.desk.failed(window, "The connection was lost.");
    app.take(response);
    app.runs("tab.new");
    app.desk.open(mac("2"));
    app.runs("tab.only");
    turns(&mut app, "m2", true);
    assert_eq!(started(&app)[0][..2], *"m2");
    assert_eq!(app.window().id, app.desk.layout.focus());
    assert!(
        app.message().contains("is done on lab"),
        "{}",
        app.message()
    );
}
