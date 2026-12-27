//! The `:` line.

use super::compose::{info, input, question};
use super::*;
use crate::config::Hints;

/// Every place where the app has the keys, and what it is.
fn places() -> Vec<(&'static str, App)> {
    let talk = || {
        let mut app = App::talk();
        app.keys("i");
        app.writes("draft");
        app.keys("<Esc>");
        app
    };
    let with = |mut app: App, keys: &str| {
        app.keys(keys);
        app
    };
    let mut asked = App::talk();
    asked.terminal(&mac("1"), info(input(20, 28, true)));
    asked.desk.set_question(&mac("1"), Some(question("a")));
    let mut overview = App::on(mac("1"), Typing::Normal);
    overview.runs("session.overview");
    let mut shell = App::on(mac("2"), Typing::Shell);
    shell.keys("<Esc>");
    shell.desk.set_text(1, text(&["$ rm x"]));
    vec![
        ("the composer", talk()),
        ("a selection in it", with(talk(), "v")),
        ("the messages", with(talk(), "<C-w>k")),
        ("a card", asked),
        ("a text", App::reading(&["one", "two"])),
        (
            "lines selected in it",
            with(App::reading(&["one", "two"]), "V"),
        ),
        ("the overview", overview),
        (
            "the sidebar",
            with(App::on(mac("1"), Typing::Normal), "<Space>s"),
        ),
        ("a shell's text", shell),
        ("an empty window", App::new()),
    ]
}

/// Everything there is but the line itself.
fn state(app: &App) -> (Shown, String) {
    let mut shown = app.shown();
    shown.picker = None;
    shown.mode = Mode::Normal;
    shown.status.mode.clear();
    shown.hints.clear();
    shown.status.moment.clear();
    (shown, app.desk.save())
}

#[test]
fn nothing_typed_after_a_colon_does_anything_before_enter() {
    // Numbers that look random, the same in every run.
    let mut seed = 7_u32;
    let mut next = move |most: u32| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (seed >> 16) % most
    };
    for round in 0..40 {
        for (place, mut app) in places() {
            let before = state(&app);
            app.got();
            let typed: String = (0..1 + next(12))
                .map(|_| char::from(b' ' + next(95) as u8))
                .collect();
            app.hits(":");
            for c in typed.chars() {
                app.press(c.into());
                assert!(
                    app.effects.iter().all(|e| matches!(e, Effect::Find { .. })),
                    "{typed:?} on {place}: {:?}",
                    app.effects
                );
                let query = format!("{}{c}", app.picker().query);
                app.types(&query);
            }
            assert_eq!(app.shown().status.mode, "COMMAND");
            assert_eq!(app.picker().prefix, ":");
            assert_eq!(state(&app), before, "{typed:?} on {place}, round {round}");
            app.keys("<Esc>");
            assert_eq!(app.shown().picker, None);
            assert_eq!(state(&app), before);
        }
    }
}

#[test]
fn what_was_typed_out_of_habit_runs_what_it_says() {
    // On a card that asks, it answered; in the composer, it sent.
    for keys in [":q<CR>", ":wq<CR>", ":x<CR>"] {
        let mut app = App::talk();
        app.runs("window.new");
        app.runs("window.up");
        app.terminal(&mac("1"), info(input(20, 28, true)));
        app.desk.set_question(&mac("1"), Some(question("a")));
        assert_eq!(app.hits(keys), [], "{keys}");
        assert!(!app.views().contains(&"1 chat*".into()), "{keys} closes it");
        assert!(app.desk.info(&mac("1")).is_some());
    }
    let mut app = App::writing();
    app.writes("draft");
    assert_eq!(app.hits("<Esc>:w<CR>"), []);
    assert!(app.message().starts_with("There is nothing to save"));
    assert_eq!(app.field(), "draft");
    let mut app = App::on(mac("1"), Typing::Normal);
    app.runs("session.overview");
    assert_eq!(app.hits(":x<CR>"), [], "no session ends");
}

#[test]
fn what_is_no_command_is_said_and_nothing_runs() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.runs("diff.show");
    assert_eq!(app.hits(":wqq<CR>"), []);
    assert_eq!(
        app.message(),
        "There is no command “wqq”. The nearest is :wq"
    );
    assert!(app.shown().picker.is_none());
    assert_eq!(app.hits(":xyzzy<CR>"), []);
    assert!(app.message().starts_with("There is no command “xyzzy”"));
    for (line, said) in [
        ("q now", "“quit” takes nothing more"),
        ("b 99", "There is no session 99"),
        ("b nobody", "No session is called “nobody”"),
        ("bn!", "“bnext” takes no !"),
        ("se colour", "There is no setting “colour”"),
        ("!", "! needs a command"),
    ] {
        let line = line.replace(' ', "<Space>");
        assert_eq!(app.hits(&format!(":{line}<CR>")), [], "{line}");
        assert_eq!(app.message(), said);
    }
    // Letters that only happen to be in a title run nothing either.
    assert!(app.hits(":").is_empty());
    app.types("opnwt");
    assert!(!app.rows().is_empty());
    assert_eq!(app.keys("<CR>"), []);
    assert!(app.message().starts_with("There is no command"));
    // Unless one goes there.
    app.hits(":");
    app.types("setn");
    app.keys("<C-n><C-p>");
    assert_eq!(app.keys("<CR>"), [Effect::Settings]);
}

#[test]
fn sessions_go_by_number_and_name() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.hits("<Space>uh");
    app.runs("diff.show");
    app.hits(":b2<CR>");
    assert_eq!(app.views(), ["2*"]);
    app.hits("<Esc>:b<Space>mini<CR>");
    assert_eq!(app.views(), ["1*"]);
    app.runs("diff.show");
    app.hits(":3b<CR>");
    assert_eq!(app.views(), ["3*"]);
    // One of another machine, whose number no other has.
    app.runs("diff.show");
    app.hits(":b<Space>7<CR>");
    assert_eq!(app.views(), ["7*"]);
}

#[test]
fn a_split_shows_what_the_line_names() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.runs("diff.show");
    app.hits(":vs<Space>2<CR>");
    assert_eq!(app.views(), ["diff", "2*"]);
    assert!(app.shown().dividers[0].upright);
    let mut app = App::on(mac("1"), Typing::Normal);
    app.runs("diff.show");
    app.hits(":sp<Space>src/a.rs:12<CR>");
    assert_eq!(app.views(), ["diff", "file src/a.rs*"]);
    assert!(!app.shown().dividers[0].upright);
    let lines: Vec<String> = (1..30).map(|n| n.to_string()).collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    app.desk.set_text(app.focus(), text(&lines));
    assert_eq!(app.at(), (11, 0));
    app.hits(":3<CR>");
    assert_eq!(app.at(), (2, 0));
    app.hits(":$<CR>");
    assert_eq!(app.at(), (28, 0));
}

#[test]
fn files_complete_a_line_that_takes_one() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.runs("diff.show");
    app.hits(":e<Space>ma");
    app.waits();
    let ask = match &app.effects[..] {
        [
            Effect::Find {
                ask,
                query,
                text: false,
                ..
            },
        ] if query == "ma" => *ask,
        other => panic!("{other:?}"),
    };
    let found = |path: &str| Found {
        path: path.into(),
        line: None,
        text: String::new(),
    };
    app.desk
        .set_found(ask, vec![found("src/main.rs"), found("Makefile")]);
    assert_eq!(app.rows()[1..3], ["src/main.rs", "Makefile"]);
    app.keys("<C-n><Tab>");
    assert_eq!(app.picker().query, "e src/main.rs");
    app.keys("<CR>");
    assert_eq!(app.views(), ["file src/main.rs*"]);
}

#[test]
fn words_people_search_for_find_the_command() {
    let mut app = App::new();
    app.hits(":");
    let first = |app: &mut App, word: &str| {
        app.types(word);
        app.rows()
    };
    let place = |rows: &[String], title: &str| {
        let at = rows.iter().position(|row| row == title);
        at.unwrap_or_else(|| panic!("{title} is not in {rows:?}"))
    };
    for (word, ends_first) in [
        ("kill", true),
        ("delete", true),
        ("close", false),
        ("quit", false),
        ("exit", false),
        ("remove", false),
        ("消す", false),
        ("閉じる", false),
        ("終了", false),
    ] {
        let rows = first(&mut app, word);
        let (end, close) = (place(&rows, "End session"), place(&rows, "Close window"));
        assert_eq!(end < close, ends_first, "{word}: {rows:?}");
        assert!(end < 6 && close < 4, "{word}: {rows:?}");
    }
    assert_eq!(first(&mut app, "back")[0], "Back to where you were");
    assert_eq!(first(&mut app, "戻る")[0], "Back to where you were");
    assert_eq!(first(&mut app, "buffer")[0], "Find session");
    // By their own names and their titles in both languages.
    assert_eq!(first(&mut app, "session.rename")[0], "Rename session");
    assert_eq!(
        first(&mut app, "セッションの名前を変える")[0],
        "Rename session"
    );
    assert_eq!(first(&mut app, "split right")[0], "Split right");
    assert_eq!(first(&mut app, "new session")[0], "New session");
    let row = app.picker().rows[0].clone();
    assert_eq!(row.keys, "␣an", "with its key");
}

#[test]
fn lines_of_before_come_back() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.runs("diff.show");
    app.hits(":noh<CR>:w<CR>:<Up>");
    assert_eq!(app.picker().query, "w");
    app.keys("<C-p>");
    assert_eq!(app.picker().query, "noh");
    app.keys("<Up><Down><Down>");
    assert_eq!(app.picker().query, "");
    app.keys("<Down>");
    assert_eq!((app.picker().query.as_str(), app.picker().chosen), ("", 1));
    // An empty line runs nothing, and `<BS>` in it closes it.
    app.keys("<Esc>");
    assert_eq!(app.hits(":<CR>"), []);
    app.hits(":<BS>");
    assert_eq!(app.shown().picker, None);
}

#[test]
fn settings_are_set_asked_for_and_turned_as_in_vim() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.runs("diff.show");
    let wrote = |app: &App| matches!(app.effects[..], [Effect::WriteConfig(_)]);
    app.hits(":se<Space>wrap<CR>");
    assert!(wrote(&app) && app.desk.options().text_wrap);
    assert_eq!(app.message(), "text.wrap = On");
    app.hits(":set<Space>nowrap<CR>");
    assert!(!app.desk.options().text_wrap);
    app.hits(":se<Space>wrap!<CR>");
    assert!(app.desk.options().text_wrap);
    app.hits(":se<Space>nonu<CR>");
    assert!(!app.desk.options().text_numbers);
    app.hits(":se<Space>hint_ms=300<CR>");
    assert_eq!(app.desk.options().hint_ms, 300);
    assert_eq!(app.hits(":se<Space>hint_ms?<CR>"), []);
    assert_eq!(app.message(), "hint_ms = 300 ms");
    app.hits(":se<Space>nohints<CR>");
    assert_eq!(app.desk.options().hints, Hints::Off);
    app.hits(":se<Space>bg=dark<CR>");
    assert_eq!(app.desk.options().theme, crate::config::Theme::Dark);
    assert_eq!(app.hits(":se<Space>hint_ms=soon<CR>"), []);
    assert!(app.message().contains("must be"));
    // `<Tab>` writes them out, their values too.
    app.hits(":se<Space>the<Tab>");
    assert_eq!(app.picker().query, "se appearance.theme=");
    app.keys("<Tab>");
    assert_eq!(app.picker().query, "se appearance.theme=system");
    app.keys("<Esc>");
    // The switches write the same.
    app.keys("<Space>uw");
    assert!(wrote(&app) && !app.desk.options().text_wrap);
    app.keys("<Space>uh");
    assert_eq!(app.desk.options().hints, Hints::Always);
}

#[test]
fn a_shell_runs_the_line_it_was_opened_for() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.runs("diff.show");
    app.hits(":!cargo<Space>test<CR>");
    let window = match &app.effects[..] {
        [
            Effect::Start {
                window,
                harness: None,
                ..
            },
        ] => *window,
        other => panic!("{other:?}"),
    };
    app.desk.opened(window, mac("9"));
    let mut machines = machines();
    let shell = SessionInfo {
        id: "9".into(),
        ..machines[0].sessions[1].clone()
    };
    machines[0].sessions.push(shell);
    let run = Effect::Send {
        session: mac("9"),
        text: "cargo test".into(),
    };
    assert_eq!(app.machines(machines.clone()), [run]);
    assert_eq!(app.machines(machines), [], "once");
}

#[test]
fn help_leads_to_a_word_among_the_keys() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.runs("diff.show");
    app.hits(":h<Space>rename<CR>");
    assert!(app.views().contains(&"help*".into()));
    let (line, _) = app.at();
    let at = app.desk.lines(app.focus(), line, 1);
    assert!(at[0].text.to_lowercase().contains("rename"), "{at:?}");
}

#[test]
fn what_the_page_of_keys_says_of_the_line_is_so() {
    // Several sessions are ended together.
    let mut app = App::on(mac("2"), Typing::Shell);
    app.keys("<Esc>");
    app.hits(":bd<Space>1<Space>3<CR>");
    assert_eq!(
        app.effects,
        [Effect::Close(mac("1")), Effect::Close(mac("3"))]
    );

    let mut app = App::talk();
    app.hits(":New<Space>claude<CR>");
    let started = &app.effects[..];
    let is_claude =
        matches!(started, [Effect::Start { harness: Some(agent), .. }] if agent == "claude");
    assert!(is_claude, "{started:?}");

    // A command's own name, with a number.
    let mut app = App::talk();
    app.runs("tab.new");
    app.runs("tab.new");
    app.hits(":1<Space>tab.next<CR>");
    assert_eq!(app.message(), "");
    assert!(app.shown().tabs[0].current);
    // Tabs move and have names.
    app.hits(":tabrename<Space>first<CR>");
    app.hits(":tabm<CR>");
    assert_eq!(app.shown().tabs[2].title, "first");
    app.hits(":tabm<Space>0<CR>");
    assert_eq!(app.shown().tabs[0].title, "first");
}
