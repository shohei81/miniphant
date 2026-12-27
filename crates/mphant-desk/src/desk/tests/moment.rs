//! The keys of the moment, the lists of keys, and what stands under the cursor.

use super::compose::{info, input, question};
use super::*;
use crate::ContextUse;

/// `^k messages`, in the order they are drawn.
fn moment(app: &App) -> Vec<String> {
    let keys = app.shown().status.moment.into_iter();
    keys.map(|key| format!("{} {}", key.shown, key.text))
        .collect()
}

#[test]
fn the_keys_of_the_moment_are_those_that_count_where_the_keyboard_is() {
    let mut app = App::talk();
    let normal = ["i write", "↩ send", "^k messages", ": command", "␣ menu"];
    assert_eq!(moment(&app), normal);
    app.status_of(&mac("1"), Status::Working);
    assert_eq!(moment(&app)[0], "^c stop");
    app.keys("i");
    assert_eq!(
        moment(&app),
        ["^c stop", "↩ send", "esc normal", "/ commands", "@ files"]
    );
    app.writes("text");
    assert_eq!(
        moment(&app),
        ["↩ send", "esc normal", "@ files"],
        "^c empties the field now"
    );
    app.keys("<Esc>v");
    assert_eq!(
        moment(&app),
        ["y copy", "d delete", "c change", "esc cancel"]
    );
    app.status_of(&mac("1"), Status::Idle);
    app.keys("<Esc><C-w>k");
    assert_eq!(
        moment(&app),
        ["i write", "yy copy", "↩ open", "c comment", ": command"]
    );

    // A text, and a list.
    let mut app = App::reading(&["one"]);
    assert_eq!(moment(&app), ["q back", "c comment", "/ search", "g? keys"]);
    app.runs("sidebar.focus");
    let list = ["q back", "↩ open", "dd end", "u undo", "a new", "g? keys"];
    assert_eq!(moment(&app), list);
    app.runs("session.overview");
    assert_eq!(moment(&app), list);
    app.keys("V");
    assert_eq!(moment(&app), ["d end", "esc cancel"]);

    // A card, which says nothing while it takes nothing.
    let mut app = App::talk();
    app.terminal(&mac("1"), info(input(20, 28, true)));
    app.desk.set_question(&mac("1"), Some(question("a")));
    assert_eq!(
        moment(&app),
        [
            "1…2 answer",
            "j next",
            "↩ give it",
            "⇥ its dialog",
            "^k messages"
        ]
    );
    app.keys("x");
    assert_eq!(moment(&app), Vec::<String>::new());

    // Out of a program.
    let mut app = App::on(mac("2"), Typing::Program);
    assert_eq!(moment(&app), ["^\\ ^n leave"]);
    assert!(app.shown().status.moment[0].back);
    app.says(&mac("2"), Typing::Shell);
    assert_eq!(moment(&app), ["esc normal"]);
    let app = App::new();
    assert_eq!(moment(&app)[0], "a new session");
}

#[test]
fn moved_keys_are_shown_where_they_are_and_lost_ones_not_at_all() {
    let mut app = App::reading(&["one"]);
    app.desk.configure(
        "[keys.text]\n\"q\" = \"\"\n\"X\" = \"read.close\"\n\"/\" = \"\"\n[keys.normal]\n\"/\" = \"\"\n",
    );
    assert_eq!(moment(&app), ["X back", "c comment", "g? keys"]);
}

#[test]
fn one_may_have_them_away_from_home_alone_or_never() {
    let mut app = App::talk();
    app.desk.configure("hints = \"away\"\n");
    assert_eq!(moment(&app), Vec::<String>::new());
    app.runs("diff.show");
    assert_eq!(moment(&app)[0], "q back");
    app.desk.configure("hints = \"off\"\n");
    assert_eq!(moment(&app), Vec::<String>::new());
    app.keys("<Space>uh");
    assert_eq!(moment(&app)[0], "q back");
}

#[test]
fn who_waits_is_named_with_the_key_that_leads_there() {
    let app = App::new();
    let status = app.shown().status;
    assert_eq!((status.waiting, status.waiting_key.as_str()), (1, "␣aa"));
}

#[test]
fn the_keys_of_one_place_are_listed_alone() {
    let listed = |app: &mut App| {
        app.keys("g?");
        app.desk.set_area(3000.0, 600.0, 10.0, 20.0);
        let lines = app.desk.lines(app.focus(), 0, 1000);
        lines
            .into_iter()
            .map(|line| line.text)
            .collect::<Vec<_>>()
            .join("\n")
    };
    let mut app = App::talk();
    let composer = listed(&mut app);
    assert!(composer.contains("Undo, redo, again") && composer.contains("In the text field"));
    assert!(!composer.contains("read.next_change") && !composer.contains("pick."));
    // The same window, for another place.
    app.runs("window.left");
    app.runs("sidebar.focus");
    let list = listed(&mut app);
    assert!(list.contains("In the sidebar and the overview"), "{list}");
    assert!(!list.contains("edit."));
    assert_eq!(
        app.views()
            .iter()
            .filter(|view| view.starts_with("help"))
            .count(),
        1
    );
    // All of them, those of every mode too.
    app.keys("<Space>?");
    let lines = app.desk.lines(app.focus(), 0, 2000);
    for name in [
        "insert.send",
        "edit.join",
        "pick.end",
        "card.dialog",
        "group.next",
        "terminal.leave",
    ] {
        assert!(lines.iter().any(|line| line.text.contains(name)), "{name}");
    }
}

#[test]
fn a_link_is_opened_and_what_stands_there_is_told() {
    let mut app = App::reading(&["see https://a.dev/x. and", "nothing"]);
    assert_eq!(app.keys("gx"), [Effect::OpenLink("https://a.dev/x".into())]);
    assert_eq!(app.keys("jgx"), []);
    assert_eq!(app.message(), "There is no link here");
    let mut app = App::talk();
    let said = Block {
        seq: 1,
        text: "[a](https://a.dev) and https://b.dev".into(),
        ..Block::default()
    };
    app.desk.set_blocks(&mac("1"), 0, vec![said]);
    app.keys("<C-w>k");
    assert_eq!(app.keys("gx"), [Effect::OpenLink("https://a.dev".into())]);
    assert_eq!(app.keys("2gx"), [Effect::OpenLink("https://b.dev".into())]);

    app.session(&mac("3"), |info| {
        info.effort = Some("high".into());
        info.context = Some(ContextUse {
            percent: Some(42),
            ..ContextUse::default()
        });
        true
    });
    app.runs("sidebar.focus");
    app.keys("GkK");
    let facts = "3  claude  site · High · ~/repo/site · 42 % · mac";
    assert_eq!(app.message(), facts);
    // From a file to what changed in it.
    app.keys("<Esc>");
    app.runs("file.tree");
    let mut files = text(&["src/", "a.rs"]);
    files.lines[1].target = Some(Target::File {
        path: "a.rs".into(),
        line: None,
    });
    app.desk.set_text(app.focus(), files);
    app.keys("jK");
    assert_eq!(app.views(), ["diff*"]);
}

#[test]
fn line_numbers_go_and_long_lines_wrap() {
    let mut app = App::reading(&["one"]);
    let mut numbered = text(&["one", "two"]);
    numbered.lines[0].gutter = " 1  1 ".into();
    numbered.lines[1].gutter = "    2 +".into();
    app.desk.set_text(1, numbered);
    app.keys("<Space>ul<Space>uw");
    let gutters: Vec<_> = app
        .desk
        .lines(1, 0, 2)
        .into_iter()
        .map(|line| line.gutter)
        .collect();
    assert_eq!(gutters, ["", "+"]);
    assert!(app.window().wrap);
}

#[test]
fn a_click_on_a_key_of_the_moment_does_what_the_key_does() {
    let press = |app: &mut App, text: &str| {
        let keys = app.shown().status.moment;
        let key = keys.into_iter().find(|key| key.text == text);
        let command = key.unwrap_or_else(|| panic!("no {text}")).command;
        app.runs(&command).to_vec()
    };
    let mut app = App::talk();
    press(&mut app, "write");
    assert_eq!(app.mode(), Mode::Insert);
    app.writes("hello");
    assert!(matches!(press(&mut app, "send")[..], [Effect::Send { .. }]));
    press(&mut app, "normal");
    assert_eq!(app.mode(), Mode::Normal);
    // In a list with a field, and on a card.
    press(&mut app, "command");
    app.types("w");
    press(&mut app, "next");
    assert_eq!(app.picker().chosen, 1);
    press(&mut app, "close");
    assert_eq!(app.shown().picker, None);
    app.terminal(&mac("1"), info(input(20, 28, true)));
    app.desk.set_question(&mac("1"), Some(question("a")));
    press(&mut app, "next");
    assert_eq!(app.window().question.unwrap().chosen, 1);
    assert!(matches!(
        press(&mut app, "give it")[..],
        [Effect::Answer { .. }]
    ));
    // The mouse's back button, from Insert and over a list.
    let mut app = App::talk();
    app.runs("diff.show");
    app.runs("read.close");
    app.keys("i");
    app.runs("jump.forward");
    assert_eq!(app.views(), ["diff*"]);
    app.runs("session.find");
    app.runs("jump.back");
    assert_eq!(
        (app.views(), app.shown().picker),
        (vec!["1 chat*".into()], None)
    );
}

#[test]
fn keys_in_a_message_stand_apart() {
    let mut app = App::talk();
    app.status_of(&mac("1"), Status::Working);
    app.keys("<Esc><Esc>");
    let message = app.shown().status.message.unwrap();
    let pieces: Vec<String> = message
        .keys
        .iter()
        .map(|(from, to)| {
            let piece = message.text.chars().skip(*from as usize);
            piece.take((to - from) as usize).collect()
        })
        .collect();
    assert_eq!(message.text, "^c or ␣as stops the agent");
    assert_eq!(pieces, ["^c", "␣as"]);
    app.hits(":split<Space>right");
    let mut rows = app.picker().rows.into_iter();
    let row = rows.find(|row| row.text == "Split right").unwrap();
    assert_eq!((row.keys.as_str(), row.detail.as_str()), ("^w v", ""));
}

#[test]
fn a_letter_marks_a_place_and_leads_there() {
    let mut app = App::talk();
    app.runs("diff.show");
    app.keys("ma<C-o>");
    assert_eq!(app.views(), ["1 chat*"]);
    app.keys("'a");
    assert_eq!(
        (app.views(), app.message()),
        (vec!["diff*".into()], String::new())
    );
    app.keys("''");
    assert_eq!(app.views(), ["1 chat*"]);
}

/// Who wants no Vim, writing.
fn plain() -> App {
    let mut app = App::talk();
    app.desk.configure("[agents]\nvim = false\n");
    app.runs("read.type");
    app
}

#[test]
fn without_vim_nothing_speaks_of_modes_and_every_word_is_true() {
    let mut app = plain();
    assert_eq!(app.shown().status.mode, "");
    assert_eq!(moment(&app)[..2], ["↩ send", "esc messages"]);
    app.status_of(&mac("1"), Status::Working);
    assert_eq!(
        moment(&app),
        ["esc stop", "↩ send", "/ commands", "@ files"]
    );
    app.writes("text");
    assert_eq!(moment(&app), ["esc stop", "↩ send", "^c clear", "@ files"]);
    assert_eq!(app.keys("<Esc>"), [Effect::Stop(mac("1"))]);
    app.keys("<C-c>");
    assert_eq!(app.field(), "");
    // What Esc leads to at rest, and out of again.
    app.status_of(&mac("1"), Status::Idle);
    app.keys("<Esc>");
    assert_eq!(app.window().part, Part::Reading);
    assert_eq!(app.shown().status.mode, "");
    assert_eq!(moment(&app), ["esc write", "↩ open", "c comment", "␣ menu"]);
    app.keys("<Esc>");
    assert_eq!(app.window().part, Part::Composer);
    // Who goes there with Vim's keys knows the others.
    app.keys("<Esc><C-w>j");
    app.runs("window.up");
    assert!(moment(&app).contains(&"yy copy".to_string()));

    // Everywhere else no mode is named.
    let says = |app: &App, place: &str| {
        let shown = app.shown();
        let mode = shown.status.mode;
        assert!(
            !["NORMAL", "INSERT", "VISUAL", "V-LINE"].contains(&&*mode),
            "{place}: {mode}"
        );
        let keys = moment(app).join(" ");
        assert!(
            !keys.contains("normal") && !keys.contains("yy"),
            "{place}: {keys}"
        );
        assert!(!keys.contains(": command"), "{place}: {keys}");
    };
    let on = |typing: Typing| {
        let mut app = App::on(mac("2"), typing);
        app.desk.configure("[agents]\nvim = false\n");
        app
    };
    let mut shell = on(Typing::Shell);
    says(&shell, "a shell");
    shell.keys("<Esc>");
    shell.desk.set_text(shell.focus(), text(&["$ ls"]));
    says(&shell, "its text");
    says(&on(Typing::Plain), "an agent's terminal");
    let mut app = plain();
    for command in [
        "diff.show",
        "sidebar.focus",
        "session.overview",
        "agent.steps",
        "tab.new",
    ] {
        app.runs(command);
        says(&app, command);
    }
    let mut app = plain();
    app.terminal(&mac("1"), info(input(20, 28, true)));
    app.desk.set_question(&mac("1"), Some(question("a")));
    says(&app, "a card");
    assert!(
        moment(&app).contains(&"↓ next".to_string()),
        "{:?}",
        moment(&app)
    );
}

#[test]
fn a_card_shows_its_keys_again_without_another_key() {
    let mut app = App::talk();
    app.terminal(&mac("1"), info(input(20, 28, true)));
    app.desk.set_question(&mac("1"), Some(question("a")));
    app.desk.typed_at = None;
    for stray in ["x", "q", "<Esc>"] {
        app.keys(stray);
        assert_eq!(moment(&app), Vec::<String>::new(), "{stray}");
        let wait = app.wait_ms.expect("the app is told when to look again");
        assert!((1..=500).contains(&wait), "{wait}");
        std::thread::sleep(Duration::from_millis(u64::from(wait)));
        app.waits();
        assert_eq!(moment(&app)[0], "1…2 answer", "{stray}");
        assert_eq!(app.wait_ms, None, "and no more");
    }
}

#[test]
fn a_page_of_one_place_begins_with_its_own_keys_and_is_short() {
    let listed = |app: &mut App| -> Vec<String> {
        app.keys("g?");
        app.desk.set_area(3000.0, 600.0, 10.0, 20.0);
        let lines = app.desk.lines(app.focus(), 0, 1000);
        lines.into_iter().map(|line| line.text).collect()
    };
    let mut app = App::talk();
    let composer = listed(&mut app);
    assert!(composer.len() < 60, "{} lines", composer.len());
    assert!(composer[0].contains("text field"), "{}", composer[0]);
    assert!(
        composer[1..8].iter().any(|line| line.contains("Send")),
        "{composer:?}"
    );
    let headings = composer
        .iter()
        .filter(|line| line.contains("Everywhere"))
        .count();
    assert_eq!(headings, 1);
    let is_group = |line: &&String| line.starts_with("<Space>b") && line.contains("session");
    assert_eq!(composer.iter().filter(is_group).count(), 1, "{composer:?}");
    let mut app = App::reading(&["one"]);
    assert!(listed(&mut app).len() < 60);
    let mut app = App::reading(&["one"]);
    app.runs("sidebar.focus");
    let list = listed(&mut app);
    assert!(list.len() < 70 && list[1..12].iter().any(|line| line.contains("End session")));
}
