//! The `:` line.

use super::compose::{info, input, question};
use super::*;
use crate::config::Hints;
use crate::trouble::{self, Trouble, Why};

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
    assert!(app.message().starts_with("All is saved"));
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
    assert_eq!(app.message(), "Did you mean :wq?");
    assert_eq!(app.picker().query, "wqq");
    assert_eq!(app.hits("<Esc>:xyzzy<CR>"), []);
    assert!(app.message().ends_with(":help lists every command"));
    for (line, said) in [
        ("q now", "Write “quit” alone"),
        ("b 99", ":ls lists the sessions with their numbers"),
        ("b nobody", ":ls lists the sessions with their names"),
        ("bn!", "Write “bnext” without !"),
        ("se colour", "Did you mean colors?"),
        ("!", "! needs a command"),
    ] {
        let line = line.replace(' ', "<Space>");
        assert_eq!(app.hits(&format!("<Esc>:{line}<CR>")), [], "{line}");
        assert_eq!(app.message(), said);
    }
    // Letters that only happen to be in a title run nothing either.
    assert!(app.hits("<Esc>:").is_empty());
    app.types("opnwt");
    assert!(!app.rows().is_empty());
    assert_eq!(app.keys("<CR>"), []);
    assert_ne!(app.message(), "");
    // Unless one goes there.
    app.types("setn");
    let at = app.rows().iter().position(|row| row == "Settings").unwrap();
    app.keys(&"<C-n>".repeat(at));
    assert_eq!(app.keys("<CR>"), [Effect::Settings]);
}

#[test]
fn what_is_not_there_or_is_here_already_is_said() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.runs("diff.show");
    app.runs("read.close");
    for line in ["vs 1", "sp mini", "b 1"] {
        app.runs("line.open");
        app.types(line);
        app.keys("<CR>");
        assert_eq!(app.message(), "1  omp  miniphant is on show here", "{line}");
        assert_eq!(app.views(), ["1*"], "{line}");
    }
    app.runs("sidebar.focus");
    app.runs("line.open");
    app.types("b 1");
    app.keys("<CR>");
    assert!(!app.shown().sidebar.focused, "it went there");
    app.runs("tab.new");
    for keys in ["9gt", "<Space>9"] {
        app.runs("diff.show");
        app.desk.message = None;
        app.keys(keys);
        assert_eq!(app.message(), "The last tab is number 2", "{keys}");
    }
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
fn every_list_has_its_own_title() {
    for (line, title) in [
        ("reg", "Registers"),
        ("marks", "Marks"),
        ("ju", "Jumps"),
        ("his", "Lines of before"),
        ("com", "Your own commands"),
        ("map", "Maps"),
        ("h", "Keys"),
    ] {
        let mut app = App::reading(&["one"]);
        app.keys(":");
        app.types(line);
        app.keys("<CR>");
        assert_eq!(app.shown().status.name, title, "{line}");
        assert_eq!(app.window().head.unwrap().name, title, "{line}");
    }
}

#[test]
fn what_one_can_name_stands_before_what_counts_through() {
    let mut app = App::reading(&["one"]);
    for (japanese, word, first, last) in [
        (true, "タブ", "新しいタブ", "タブ1"),
        (false, "tab", "New tab", "Tab 1"),
    ] {
        app.desk.set_japanese(japanese);
        app.runs("help.commands");
        app.types(word);
        let rows = app.rows();
        let at = |row: &str| rows.iter().position(|one| one == row);
        assert!(at(first) < at(last), "{rows:?}");
        assert!(at(last) > Some(8), "{rows:?}");
        app.keys("<Esc>");
        // The number itself is enough of a name.
        app.runs("help.commands");
        app.types(&format!("{word}3"));
        assert_eq!(app.rows()[0], if japanese { "タブ3" } else { "Tab 3" });
        app.keys("<Esc>");
    }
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
    app.keys("<Space>fc");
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
    app.hits("<Esc>:se<Space>the<Tab>");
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
fn colorscheme_shows_each_theme_while_one_goes_through_them() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.runs("diff.show");
    app.desk.set_themes(&[crate::ThemeFile {
        name: "Mine".into(),
        text: "[dark]\nbackground = \"#123456\"\nforeground = \"#fff\"\n".into(),
    }]);
    let ground = |app: &App| app.desk.look(true).colors.background;
    let before = ground(&app);
    app.hits(":colo<Space>");
    let first: Vec<_> = app
        .picker()
        .rows
        .iter()
        .map(|row| row.text.clone())
        .collect();
    assert!(first.contains(&"Mine".into()) && first.contains(&"Dracula".into()));
    assert_eq!(ground(&app), before, "none is chosen yet");
    app.types("colo mi");
    app.keys("<Down>");
    let at = app.picker().rows[app.picker().chosen as usize].text.clone();
    assert_eq!(at, "Miniphant");
    app.keys("<Down>");
    assert_eq!(ground(&app), 0x123456);
    assert!(app.effects.contains(&Effect::Dress));
    app.keys("<Esc>");
    assert_eq!(ground(&app), before);
    assert_eq!(app.effects, [Effect::Dress]);

    // Written out it is tried as well, and `<CR>` keeps it.
    app.hits(":colorscheme<Space>dracula");
    assert_eq!(ground(&app), 0x282A36);
    app.hits("<CR>");
    assert_eq!(ground(&app), 0x282A36);
    let [Effect::WriteConfig(text), Effect::Dress] = &app.effects[..] else {
        panic!("{:?}", app.effects)
    };
    assert!(text.contains("colors = \"dracula\""), "{text}");
    app.hits(":colo<CR>");
    assert_eq!(app.message(), "appearance.colors = Dracula");
}

#[test]
fn a_theme_of_the_users_counts_as_soon_as_its_file_changes() {
    let mut app = App::new();
    let theme = |text: &str| crate::ThemeFile {
        name: "Mine".into(),
        text: text.into(),
    };
    app.desk.configure("[appearance]\ncolors = \"mine\"\n");
    let good = "[light]\nbackground = \"#ffffff\"\nforeground = \"#999999\"\n";
    let said = app.desk.set_themes(&[theme(good)]);
    assert_eq!(said, [""; 0]);
    let look = app.desk.look(false);
    assert_eq!(look.colors.foreground, 0x999999, "nothing of it is changed");
    let said = app.desk.set_themes(&[theme(&good.replace("999999", "99"))]);
    assert!(said[0].contains("themes/Mine.toml, line 3"), "{said:?}");
    assert_eq!(app.desk.look(false).colors.foreground, 0x999999);
    app.desk
        .set_themes(&[theme(&good.replace("999999", "000000"))]);
    assert_eq!(app.desk.look(false).colors.foreground, 0);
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

#[test]
fn enter_runs_a_line_only_when_it_begins_with_a_command() {
    for word in [
        "del",
        "Q",
        "m",
        "k",
        "ju x",
        "hi",
        "終了",
        "終わる",
        "kill",
        "end",
        "delete",
        "back",
        "session",
        "New session",
        "session.clos",
        "quitt",
    ] {
        let mut app = App::on(mac("1"), Typing::Normal);
        app.runs("diff.show");
        let (before, hints) = (state(&app), app.desk.options().hints);
        app.keys(":");
        app.types(word);
        assert_eq!(app.keys("<CR>"), [], "{word}");
        assert_eq!(app.picker().query, word, "the line stays open");
        assert_ne!(app.message(), "", "{word} is said to be none");
        assert_eq!(app.desk.options().hints, hints, "{word}");
        app.keys("<Esc>");
        let mut after = state(&app);
        after.0.status.message = None;
        assert_eq!(after, before, "{word}");
    }
    let mut app = App::talk();
    app.keys(":");
    app.types("del");
    app.keys("<CR>");
    assert!(app.message().starts_with("Did you mean "));
    assert!(app.message().contains(":bdelete"), "{}", app.message());
    app.types("Q");
    app.keys("<CR>");
    assert!(app.message().contains(":quit"), "{}", app.message());
    // Its own names, abbreviations of Vim and commands of the user's.
    let runs = |line: &str| {
        let mut app = App::talk();
        app.desk.configure("[commands]\nLook = \":se<CR>\"\n");
        app.keys(":");
        app.types(line);
        app.keys("<CR>").to_vec()
    };
    assert_eq!(runs("session.close"), [Effect::Close(mac("1"))]);
    assert_eq!(runs("bdel"), [Effect::Close(mac("1"))]);
    assert_eq!(runs("Look"), [Effect::Settings]);
    // A row, once the user went there with a key or the pointer.
    let mut app = App::talk();
    app.keys(":");
    app.types("settings");
    let at = app.rows().iter().position(|row| row == "Settings").unwrap();
    app.keys(&"<C-n>".repeat(at));
    assert_eq!(app.keys("<CR>"), [Effect::Settings]);
    app.keys(":");
    app.types("settings");
    let index = at as u32;
    assert_eq!(app.clicks(Click::Pick { index }), [Effect::Settings]);
}

#[test]
fn the_list_of_commands_takes_its_first_row_but_never_ends_by_a_likeness() {
    let ends = [
        "End session",
        "End session and remove its working tree",
        "End the other sessions at rest",
        "End terminal",
        "Quit Miniphant",
    ];
    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("<Space>fc");
    assert_eq!(app.picker().prefix, "");
    app.types("settings");
    assert_eq!(app.keys("<CR>"), [Effect::Settings]);
    app.keys("<Space>fc");
    for word in ["終了", "終わる", "end"] {
        app.types(word);
        let rows = app.rows();
        let place = |title: &str| rows.iter().position(|row| row == title).unwrap();
        assert!(
            place("End session") < place("Quit Miniphant"),
            "{word}: {rows:?}"
        );
    }
    app.types("end");
    assert_eq!(app.rows()[0], "End session");
    for word in [
        "e", "en", "q", "qu", "de", "del", "m", "se", "session", "mini", "終",
    ] {
        app.types(word);
        let first = app.rows()[0].clone();
        assert!(!ends.contains(&first.as_str()), "{word}: {first}");
    }
    // Where there is nothing else, it takes more than <CR>.
    app.types("quit mi");
    assert_eq!(app.rows()[0], "Quit Miniphant");
}

#[test]
fn what_a_line_names_has_to_be_there() {
    let on = || {
        let mut app = App::talk();
        app.desk.set_start_options("m1", models());
        app
    };
    for (line, near) in [
        ("New nosuch", ""),
        ("New claud3", "claude"),
        ("Model nosuch", ""),
        ("Model opsu", "Opus"),
        ("b sitte", "site"),
        ("tabn 9", ""),
        ("h nosuch", ""),
        ("se theme=nosuch", ""),
        ("colo nosuch", ""),
    ] {
        let mut app = on();
        let before = state(&app);
        app.keys(":");
        app.types(line);
        assert_eq!(app.keys("<CR>"), [], "{line}");
        assert!(app.message().contains(near), "{line}: {}", app.message());
        assert_ne!(app.message(), "", "{line}");
        assert_eq!(app.picker().query, line);
        app.keys("<Esc>");
        let mut after = state(&app);
        after.0.status.message = None;
        assert_eq!(after, before, "{line}");
    }
    // Whether there is a file only its machine can tell.
    for line in ["vs nosuch", "sp nosuch", "tabnew nosuch", "e nosuch"] {
        let mut app = App::reading(&["one", "two", "three"]);
        app.keys("jj");
        let before = (app.views(), app.at(), app.shown().tabs.len());
        app.keys(":");
        app.types(line);
        let effects = app.keys("<CR>").to_vec();
        let [Effect::Load { window, .. }] = effects[..] else {
            panic!("{line}: {effects:?}");
        };
        app.desk.failed(window, "No such file");
        assert_eq!(
            (app.views(), app.at(), app.shown().tabs.len()),
            before,
            "{line}"
        );
        assert_eq!(app.message(), "“nosuch”: No such file");
    }
}

#[test]
fn a_file_that_is_not_there_leads_to_those_named_like_it() {
    let mut app = App::reading(&["one", "two"]);
    app.desk.set_japanese(true);
    let before = app.views();
    app.keys(":");
    app.types("e src/lib.rx");
    let effects = app.keys("<CR>").to_vec();
    let [Effect::Load { window, .. }] = effects[..] else {
        panic!("{effects:?}");
    };
    let said = "`src/lib.rx` is not there: No such file or directory (os error 2)";
    let missing = Trouble::Refused(Some(Why::Missing));
    let problem = trouble::explain(&missing, said, true);
    let found = app.desk.failed(window, &problem).effects;
    assert!(
        matches!(&found[..], [Effect::Find { query, .. }] if query == "lib"),
        "{found:?}"
    );
    assert_eq!(app.views(), before);
    assert_eq!(app.message(), "「lib.rx」に近い名前のファイルです");
    let picker = app.picker();
    assert_eq!(
        (&*picker.query, &*picker.title),
        ("lib", "miniphantのファイルを探す")
    );
    assert!(picker.busy);
    // What the machine said is behind one line.
    app.keys("<Esc>:");
    app.types("messages");
    app.keys("<CR>");
    let lines = app.desk.lines(app.focus(), 0, 100);
    assert!(lines.iter().any(|line| line.text.contains("os error 2")));
}

#[test]
fn files_of_a_machine_that_is_away_wait_for_it() {
    let mut app = App::on(mac("1"), Typing::Normal);
    let mut away = machines();
    away[0].connected = false;
    app.machines(away);
    app.desk.set_japanese(true);
    app.runs("file.find");
    assert!(app.shown().picker.is_none());
    assert!(app.message().contains("接続し"), "{}", app.message());
}

/// What agents there are, one with models.
fn models() -> StartOptions {
    let mut options = options();
    let model = |id: &str, title: &str| crate::Model {
        id: id.into(),
        title: title.into(),
        ..crate::Model::default()
    };
    options.harnesses[0].models = vec![model("opus-5", "Opus 5"), model("sonnet-5", "Sonnet 5")];
    options
}

#[test]
fn an_error_goes_with_the_next_thing_that_works() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.runs("diff.show");
    app.keys("'z");
    assert_eq!(app.message(), "mz marks a place, and 'z leads back to it");
    app.keys("<C-o>");
    assert_eq!(
        (app.views(), app.message()),
        (vec!["1*".into()], String::new())
    );
    app.runs("diff.show");
    app.keys(":");
    app.types("b nobody");
    app.keys("<CR>");
    assert!(app.message().starts_with(":ls lists the sessions"));
    app.keys("<Esc><Space>fb");
    assert_eq!(app.message(), "");
}

#[test]
fn more_of_what_vim_calls_things() {
    let page = |line: &str| {
        let mut app = App::reading(&["one", "two"]);
        app.keys("ma");
        app.hits(":noh<CR>");
        app.keys(":");
        app.types(line);
        app.keys("<CR>");
        assert_eq!(app.message(), "", "{line}");
        app.desk.set_area(3000.0, 600.0, 10.0, 20.0);
        let lines = app.desk.lines(app.focus(), 0, 1000).into_iter();
        lines.map(|line| line.text).collect::<Vec<_>>().join("\n")
    };
    assert!(page("marks").contains("a  "), "{}", page("marks"));
    assert!(page("ju").contains("miniphant"), "{}", page("ju"));
    assert!(page("his").contains(":noh"), "{}", page("his"));
    assert!(page("reg").contains('"'), "{}", page("reg"));
    let mut app = App::reading(&["one", "two"]);
    let runs = |app: &mut App, line: &str| {
        app.keys(":");
        app.types(line);
        app.keys("<CR>").to_vec()
    };
    runs(&mut app, "vert sp");
    assert!(app.shown().dividers[0].upright);
    let wide = app.window().frame.width;
    runs(&mut app, "vert res +5");
    assert!(app.window().frame.width > wide);
    runs(&mut app, "vert res 20");
    assert!(app.window().frame.width < wide);
    let here = app.focus();
    runs(&mut app, "winc h");
    assert_ne!(app.focus(), here);
    runs(&mut app, "winc o");
    assert_eq!(app.views().len(), 1);
    runs(&mut app, "sv src/a.rs");
    assert_eq!(app.views(), ["diff", "file src/a.rs*"]);
    assert!(!app.shown().dividers[0].upright);
    let high = app.window().frame.height;
    runs(&mut app, "res -3");
    assert!(app.window().frame.height < high);
    // All sessions of the machine, after asking.
    assert_eq!(runs(&mut app, "%bd"), []);
    assert!(matches!(app.shown().sheet, Some(crate::Sheet::End(_))));
    app.keys("<Esc>");
    let ended = runs(&mut app, "%bd!");
    assert_eq!(ended.len(), 3, "{ended:?}");
    // Help on a name of the line.
    let mut app = App::reading(&["one"]);
    runs(&mut app, "h :q");
    let at = app.at().0;
    let line = app.desk.lines(app.focus(), at, 1).remove(0).text;
    assert!(line.contains(":q[uit]"), "{line}");
}

#[test]
fn a_word_with_rows_below_it_leads_to_them() {
    let mut app = App::reading(&["one"]);
    app.desk.set_japanese(true);
    for word in ["終了", "戻る", "消す", "閉じる"] {
        app.keys(":");
        app.types(word);
        app.keys("<CR>");
        assert_eq!(app.message(), "^n で選べます", "{word}");
        assert_eq!(app.rows()[0], "^n で選べます", "{word}");
        assert!(app.rows().len() > 2, "{word}");
        app.keys("<Esc>");
    }
    app.desk.set_japanese(false);
    app.keys(":");
    app.types("back");
    app.keys("<CR>");
    assert_eq!(app.message(), "^n chooses one of these");
    // Only where there is nothing at all it says where everything is.
    app.types("xyzzyx");
    app.keys("<CR>");
    assert!(app.message().contains(":help"), "{}", app.message());
}

#[test]
fn what_is_suggested_is_what_one_means_by_the_word() {
    let mut app = App::reading(&["one"]);
    app.keys(":");
    for (word, said) in [
        ("del", "Did you mean :bdelete (End session)?"),
        ("delete", "Did you mean :bdelete (End session)?"),
        ("kill", "Did you mean :bdelete (End session)?"),
        ("shell", "Did you mean :terminal (New terminal)?"),
        ("Q", "Did you mean :quit?"),
        ("wqq", "Did you mean :wq?"),
        ("splt", "Did you mean :split?"),
        ("tabnxt", "Did you mean :tabnext?"),
    ] {
        app.types(word);
        app.keys("<CR>");
        assert_eq!(app.message(), said, "{word}");
    }
}

#[test]
fn what_a_line_was_told_goes_with_it() {
    for leaves in ["<Esc>", "<C-c>"] {
        let mut app = App::reading(&["one"]);
        app.keys(":");
        app.types("wqq");
        app.keys("<CR>");
        assert_ne!(app.message(), "");
        app.keys(leaves);
        assert_eq!(app.message(), "", "{leaves}");
        // Also once it is another line.
        app.keys(":");
        app.types("wqq");
        app.keys("<CR>");
        app.types("wq");
        assert_eq!(app.message(), "");
    }
    let mut app = App::reading(&["one"]);
    app.keys(":");
    app.types("wqq");
    app.keys("<CR>");
    app.clicks(Click::Away);
    assert_eq!(app.message(), "");
}
