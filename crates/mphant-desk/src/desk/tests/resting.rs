//! Terminals in Normal mode: those one left with a key, and those nobody can
//! type into.

use super::*;

/// The machine of the shell `2` goes away, or comes back.
fn turns(app: &mut App, on: bool) {
    let mut machines = app.desk.machines.clone();
    machines[0].connected = on;
    app.machines(machines);
}

/// A moment later.
fn pauses(app: &mut App) {
    app.desk.cut_off = None;
}

/// Presses keys, and hands in the terminal's text when that is asked for.
fn does(app: &mut App, keys: &str) {
    for key in key::parse(keys).unwrap() {
        app.press(key);
        let asks = |effect: &Effect| matches!(effect, Effect::Freeze { .. });
        if app.effects.iter().any(asks) {
            let screen = Text {
                line: 2,
                ..text(&["$ make", "done", "$ "])
            };
            let response = app.desk.set_text(app.focus(), screen);
            app.take(response);
        }
    }
}

fn line(app: &mut App, line: &str) {
    does(app, ":");
    assert_eq!(app.mode(), Mode::Pick, "the line is open for {line}");
    app.types(line);
    does(app, "<CR>");
}

fn shell() -> App {
    let mut app = App::on(mac("2"), Typing::Shell);
    app.says(&lab("7"), Typing::Program);
    app
}

fn left(keys: &str) -> App {
    let mut app = shell();
    does(&mut app, keys);
    app
}

type State = (&'static str, fn() -> App);

/// Every way a terminal comes to be in Normal mode.
const RESTING: [State; 6] = [
    ("left", || left("<Esc>")),
    ("left for good", || left("<C-\\><C-n>")),
    ("come back to", || {
        let mut app = left("<Esc>");
        line(&mut app, "ls");
        does(&mut app, "q");
        app
    }),
    ("away", || {
        let mut app = shell();
        turns(&mut app, false);
        pauses(&mut app);
        app
    }),
    ("away since the start", || {
        let mut app = shell();
        let mut machines = machines();
        machines[0].connected = false;
        app.desk = Desk::new(Some(&app.desk.save()));
        app.machines(machines);
        app
    }),
    ("watched", || {
        let mut app = shell();
        let mut machines = machines();
        machines[0].control = false;
        app.machines(machines);
        pauses(&mut app);
        app
    }),
];

#[test]
fn where_the_mode_says_normal_its_keys_do_what_they_do() {
    for (name, fresh) in RESTING {
        let mut app = fresh();
        assert_eq!(app.mode(), Mode::Normal, "{name}");
        assert_eq!(
            app.desk.scope_here(),
            crate::keymap::Scope::Reading,
            "{name}"
        );
        line(&mut app, "b 7");
        assert_eq!(app.views(), ["7*"], "{name}");

        let mut app = fresh();
        does(&mut app, "/make");
        assert_eq!(app.mode(), Mode::Prompt, "{name}");
        app.types("make");
        does(&mut app, "<CR>");
        assert_eq!((app.at().0, app.mode()), (0, Mode::Normal), "{name}");

        let mut app = fresh();
        does(&mut app, "k");
        assert_eq!(app.at().0, 1, "{name}");
        does(&mut app, "yy");
        assert_eq!(app.copied(), "done", "{name}");
        does(&mut app, "ggVj");
        assert_eq!(app.mode(), Mode::VisualLine, "{name}");

        for (keys, copied) in [("yy", "$ "), ("yk", "done\n$ ")] {
            let mut app = fresh();
            does(&mut app, keys);
            assert_eq!(
                app.copied().trim_end_matches('\n'),
                copied,
                "{name}: {keys}"
            );
        }

        let mut app = fresh();
        does(&mut app, "<C-\\><C-n>");
        assert_eq!(app.mode(), Mode::Normal, "{name}");

        // None of its keys reaches the terminal or gets lost on the way.
        let app = fresh();
        let here = app.desk.keymap.here(crate::keymap::Scope::Reading);
        let all: Vec<Vec<Key>> = here
            .into_iter()
            .flat_map(|(_, binds)| binds)
            .map(|bind| bind.keys.clone())
            .collect();
        assert!(all.len() > 100);
        for keys in all {
            let mut app = fresh();
            app.got();
            for key in &keys {
                assert!(app.desk.key(*key, 0).consumed, "{name}: {keys:?}");
            }
        }
    }
}

#[test]
fn insert_comes_where_one_can_type_and_else_it_is_said_why_not() {
    for (name, fresh) in RESTING {
        let mut app = fresh();
        app.got();
        does(&mut app, "i");
        let types = matches!(name, "left" | "left for good" | "come back to");
        assert_eq!(app.mode() == Mode::Insert, types, "{name}");
        if types {
            does(&mut app, "ls");
            assert_eq!(app.got(), "2: ls", "{name}");
        } else {
            assert_ne!(app.message(), "", "{name}");
        }
    }
    // Whoever wanted to type can as soon as it is there.
    let mut app = shell();
    turns(&mut app, false);
    pauses(&mut app);
    does(&mut app, "ki");
    turns(&mut app, true);
    assert_eq!(app.mode(), Mode::Insert);
}

#[test]
fn a_terminal_that_is_back_is_as_one_was_told_it_is() {
    // Nothing was done meanwhile: one goes on typing.
    let mut app = shell();
    turns(&mut app, false);
    turns(&mut app, true);
    assert_eq!(app.mode(), Mode::Insert);
    // What is typed on while it goes away is no command, and `:` is one after
    // a pause. The next letters are none for the shell either.
    turns(&mut app, false);
    does(&mut app, "LGx:b");
    assert_eq!((app.mode(), app.views()), (Mode::Normal, vec!["2*".into()]));
    pauses(&mut app);
    does(&mut app, "gg");
    turns(&mut app, true);
    app.got();
    does(&mut app, "k");
    assert_eq!((app.mode(), app.got().as_str()), (Mode::Normal, ""));
}

#[test]
fn a_shell_on_its_way_has_the_keys_of_normal_mode() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.runs("terminal.new");
    does(&mut app, "ls<CR>");
    assert_eq!(app.message(), "", "that was typed ahead");
    pauses(&mut app);
    assert_eq!(app.mode(), Mode::Normal);
    does(&mut app, "i");
    assert_eq!(app.message(), "It is still starting");
    line(&mut app, "b 7");
    assert!(app.views().contains(&"7*".to_string()), "{:?}", app.views());
}

#[test]
fn a_shell_is_in_the_mode_in_which_one_left_it() {
    type Way = (&'static str, fn(&mut App));
    let ways: [Way; 12] = [
        ("q from the list of sessions", |app| {
            line(app, "ls");
            does(app, "q");
        }),
        ("^o from that list", |app| {
            line(app, "ls");
            does(app, "<C-o>");
        }),
        ("q from a list of keys", |app| {
            line(app, "reg");
            does(app, "q");
        }),
        ("q from a file", |app| {
            app.runs("file.tree");
            does(app, "q");
        }),
        ("Esc from a picker", |app| {
            app.runs("session.find");
            does(app, "<Esc>");
        }),
        ("Esc from the line", |app| {
            app.runs("line.open");
            does(app, "<Esc>");
        }),
        ("a file that is not there", |app| {
            app.runs("line.open");
            app.types("e nothing.rs");
            does(app, "<CR>");
            let window = app.focus();
            app.desk.failed(window, "the hub does not say why");
        }),
        ("another session and back", |app| {
            app.runs("session.alternate");
            app.desk
                .go_to_session(lab("7"), crate::desk::run::Where::Here, &mut Vec::new());
            app.runs("session.alternate");
        }),
        ("the jump list", |app| {
            app.desk
                .go_to_session(lab("7"), crate::desk::run::Where::Here, &mut Vec::new());
            app.runs("jump.back");
        }),
        ("another window", |app| {
            app.clicks(Click::Session {
                session: lab("7"),
                split: true,
            });
            app.runs("window.left");
        }),
        ("another tab", |app| {
            app.runs("tab.new");
            app.runs("tab.previous");
        }),
        ("the sidebar", |app| {
            app.runs("sidebar.focus");
            does(app, "<Esc>");
        }),
    ];
    for (name, goes) in ways {
        for normal in [true, false] {
            // From Insert mode `:` is the shell's.
            if !normal && name.contains("list") {
                continue;
            }
            let mut app = shell();
            if normal {
                does(&mut app, "<Esc>");
            }
            goes(&mut app);
            app.got();
            assert_eq!(app.desk.session_here(), Some(mac("2")), "{name}");
            let mode = if normal { Mode::Normal } else { Mode::Insert };
            assert_eq!(app.mode(), mode, "{name}");
            does(&mut app, ":");
            let got = if normal { "" } else { "2: :" };
            assert_eq!(app.got(), got, "{name}");
        }
    }
}

#[test]
fn the_text_of_a_shell_that_ended_leads_on() {
    for keys in ["i", "q"] {
        let mut app = shell();
        does(&mut app, "<Esc>");
        app.session(&mac("2"), |_| false);
        assert!(app.mode() == Mode::Normal);
        does(&mut app, keys);
        assert_eq!(app.mode(), Mode::Normal, "{keys}");
        assert_ne!(app.views(), ["2*"], "{keys}");
        line(&mut app, "b 7");
        assert_eq!(app.views(), ["7*"], "{keys}");
    }
}
