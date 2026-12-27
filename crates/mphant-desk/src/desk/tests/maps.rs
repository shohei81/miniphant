//! Keys by mode, and changing what they do.

use super::compose::{info, input, question};
use super::*;

fn configured(mut app: App, file: &str) -> App {
    assert_eq!(app.desk.configure(file), Vec::<String>::new());
    app
}

#[test]
fn every_mode_has_a_section_of_its_own() {
    // Normal: the composer's own commands can be moved and taken away.
    let file = "[keys.normal]\n\"q\" = \"edit.delete\"\n\"x\" = \"\"\n\"n\" = \"edit.down\"\n";
    let mut app = configured(App::writing(), file);
    app.writes("one two three");
    app.keys("<Esc>0x");
    assert_eq!(app.field(), "one two three");
    app.keys("qw");
    assert_eq!(app.field(), "two three");
    app.keys("2qw");
    assert_eq!(app.field(), "");
    app.keys("uqq");
    assert_eq!(app.field(), "", "doubled it takes the line");

    // Insert, with letters that can still be typed slowly.
    let file = "[keys.insert]\n\"jk\" = \"insert.leave\"\n\"<C-s>\" = \"insert.send\"\n";
    let mut app = configured(App::writing(), file);
    app.hits("jaj");
    assert_eq!(app.field(), "jaj");
    app.hits("k");
    assert_eq!((app.field().as_str(), app.mode()), ("ja", Mode::Normal));
    app.keys("i");
    assert!(matches!(app.keys("<C-s>"), [Effect::Send { .. }]));

    // Visual, in a text.
    let mut app = configured(
        App::reading(&["one", "two"]),
        "[keys.visual]\n\"x\" = \"read.copy\"\n",
    );
    app.keys("Vjx");
    assert_eq!(app.copied(), "one\ntwo");

    // A list, a picker, a card.
    let mut app = configured(
        App::on(mac("2"), Typing::Program),
        "[keys.list]\n\"X\" = \"session.close\"\n\"x\" = \"\"\n",
    );
    app.runs("sidebar.focus");
    assert_eq!(app.keys("x"), []);
    assert_eq!(app.keys("X"), [Effect::Close(mac("2"))]);
    let file = "[keys.picker]\n\"<C-y>\" = \"pick.open\"\n\"<C-e>\" = \"pick.next\"\n";
    let mut app = configured(App::on(mac("1"), Typing::Normal), file);
    app.runs("session.find");
    app.keys("<C-e><C-e><C-y>");
    assert_eq!(app.shown().picker, None);
    let mut app = configured(
        App::talk(),
        "[keys.card]\n\"y\" = \"card.1\"\n\"1\" = \"\"\n",
    );
    app.terminal(&mac("1"), info(input(20, 28, true)));
    app.desk.set_question(&mac("1"), Some(question("a")));
    assert_eq!(app.keys("1"), []);
    app.desk.mistyped = None;
    assert!(matches!(app.keys("y"), [Effect::Answer { .. }]));
}

#[test]
fn a_map_stands_for_a_line_or_for_other_keys() {
    let file = r#"
        [keys.normal]
        "<leader>2" = ":vs 2<CR>"
        "<leader>x" = "<C-w>v<Esc>"
        "gg" = "G"
        "G" = "gg"
        [commands]
        Beside = ":vs <args><CR>"
        Loop = ":Loop<CR>"
    "#;
    let mut app = configured(App::reading(&["1", "2", "3"]), file);
    // Other keys mean what they mean without maps.
    app.keys("gg");
    assert_eq!(app.at(), (2, 0));
    app.keys("G");
    assert_eq!(app.at(), (0, 0));
    app.keys("<Space>2");
    assert_eq!(app.views(), ["diff", "2*"]);
    app.runs("window.left");
    app.hits(":Beside<Space>3<CR>");
    assert!(app.views().contains(&"3*".into()), "{:?}", app.views());
    app.runs("window.left");
    app.hits(":Loop<CR>");
    assert!(app.message().starts_with("Too many"), "{}", app.message());
}

#[test]
fn maps_and_commands_are_made_while_it_runs() {
    let mut app = App::reading(&["1", "2", "3"]);
    app.hits(":nmap<Space>Q<Space>:vs<Space>2<lt>CR><CR>");
    app.hits("Q");
    assert_eq!(app.views(), ["diff", "2*"]);
    app.runs("window.left");
    app.hits(":map<Space>Q<CR>");
    assert_eq!(app.message(), "Q  :vs 2<CR>  (this run)");
    app.hits(":map<Space>gg<CR>");
    assert!(app.message().contains("(default)") || app.message().contains("nothing"));
    app.hits(":unmap<Space>Q<CR>");
    app.hits("Q");
    assert_eq!(app.views(), ["diff*", "2"]);
    app.hits(":com<Space>Two<Space>b<Space>2<CR>");
    app.hits(":Two<CR>");
    assert!(app.views().contains(&"2*".into()));
    app.runs("window.left");
    for (line, said) in [
        (
            ":com<Space>two<Space>b<CR>",
            "“two” must begin with a capital",
        ),
        (
            ":nmap<Space>Q<Space>no.such<CR>",
            "There is no command “no.such”",
        ),
        (
            ":imap<Space>x<Space>insert.send<CR>",
            "x must start with Ctrl",
        ),
        (":nunmap<Space><lt>Esc><CR>", "<Esc> stays"),
        (
            ":tmap<Space><lt>C-\\><lt>C-n><Space>tab.new<CR>",
            "<C-\\><C-n> stays",
        ),
    ] {
        app.hits(&format!("<Esc>{line}"));
        assert!(app.message().starts_with(said), "{line}: {}", app.message());
    }
    app.keys("<Esc>");
    // Alone it lists them, and where each comes from.
    app.hits(":nmap<CR>");
    assert!(app.views().contains(&"help*".into()));
    app.desk.set_area(3000.0, 600.0, 10.0, 20.0);
    let lines = app.desk.lines(app.focus(), 0, 1000);
    let find = |text: &str| lines.iter().any(|line| line.text.contains(text));
    assert!(find("default") && !find("Insert"));
}

#[test]
fn what_must_stay_possible_keeps_its_key() {
    let mut app = App::on(mac("2"), Typing::Program);
    let problems = app.desk.configure(
        "[keys.insert]\n\"<Esc>\" = \"\"\n[keys.terminal]\n'<C-\\><C-n>' = \"tab.new\"\n[keys.picker]\n\"<Esc>\" = \"\"\n\"<C-q>\" = \"pick.close\"\n",
    );
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert!(
        problems
            .iter()
            .any(|one| one.starts_with("[keys.insert] “<Esc>” stays"))
    );
    assert!(
        problems
            .iter()
            .any(|one| one.starts_with("[keys.terminal] “<C-\\><C-n>” stays"))
    );
    assert_eq!(app.keys("<C-\\><C-n>"), [Effect::Freeze { window: 1 }]);
    // Another key does it now, so this one is free.
    app.runs("session.find");
    app.keys("<Esc>");
    assert!(app.shown().picker.is_some());
    app.keys("<C-q>");
    assert!(app.shown().picker.is_none());
}

#[test]
fn one_way_leads_out_of_every_terminal() {
    for typing in [
        Typing::Program,
        Typing::Plain,
        Typing::Insert,
        Typing::Shell,
        Typing::Normal,
    ] {
        for session in [mac("1"), mac("2")] {
            let mut app = App::on(session.clone(), typing);
            app.keys("<C-\\>");
            assert_eq!(app.got(), "", "it waits for the second key");
            assert_eq!(app.shown().status.pending, "^\\");
            assert_eq!(app.keys("<C-n>"), [Effect::Freeze { window: 1 }]);
            assert_eq!((app.mode(), app.got().as_str()), (Mode::Normal, ""));
            app.desk.set_text(1, text(&["$ "]));
            app.keys("i");
            assert!(!app.window().frozen);
            // Another key sends both on.
            app.keys("<C-\\>x");
            assert_eq!(app.got(), format!("{}: <C-\\>x", session.session));
        }
    }
    // Over a conversation, and from the composer.
    let mut app = App::talk();
    app.runs("agent.dialog");
    assert_eq!(app.mode(), Mode::Program);
    app.keys("<C-\\><C-n>");
    assert_eq!((app.mode(), app.window().popup), (Mode::Normal, None));
    app.keys("i<C-\\><C-n>");
    assert_eq!(app.mode(), Mode::Normal);
}

#[test]
fn window_keys_work_in_terminals_where_one_wants_them() {
    let mut app = App::on(mac("1"), Typing::Program);
    app.clicks(Click::Session {
        session: mac("2"),
        split: true,
    });
    app.says(&mac("2"), Typing::Program);
    app.keys("<C-h>");
    assert_eq!(app.got(), "2: <C-h>");
    let mut app = configured(app, "[terminal]\nwindow_keys = true\n");
    app.keys("<C-h>");
    assert_eq!(
        (app.views(), app.got()),
        (vec!["1*".into(), "2".into()], String::new())
    );
}

#[test]
fn a_window_goes_on_growing_while_the_keys_come_at_once() {
    let mut app = App::reading(&["1"]);
    app.clicks(Click::Session {
        session: mac("2"),
        split: true,
    });
    app.runs("window.left");
    let width = app.window().frame.width;
    app.keys("<C-w>>>>");
    assert_eq!(app.window().frame.width, width + 30.0);
    app.keys("<lt>");
    assert_eq!(app.window().frame.width, width + 20.0);
    app.keys("j>");
    assert_eq!(app.window().frame.width, width + 20.0, "it was over");
}

#[test]
fn numbers_count_in_the_composer_too() {
    let mut app = App::talk();
    app.runs("tab.new");
    app.runs("tab.new");
    app.runs("tab.first");
    app.runs("tab.1");
    app.keys("3gt");
    let current = |app: &App| app.shown().tabs.iter().position(|tab| tab.current);
    assert_eq!(current(&app), Some(2));
    app.keys("1gt");
    assert_eq!(current(&app), Some(0));
    app.keys("i");
    app.writes("one two three four");
    app.keys("<Esc>03dw");
    assert_eq!(app.field(), "four");
    app.keys("uw2x");
    assert_eq!(app.field(), "one o three four");
}

#[test]
fn an_old_key_names_the_new_one_once_a_day() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.runs("sidebar.focus");
    app.keys("<Space>al");
    app.runs("sidebar.focus");
    app.keys("<Space>]");
    let said = "The key for this is ␣b] now; ␣] goes on";
    assert_eq!(app.message(), said);
    app.keys("<Space>]");
    assert_eq!(app.message(), "");
    // Also after the app was closed.
    let mut app = App::from(Desk::new(Some(&app.desk.save())));
    app.runs("sidebar.focus");
    app.keys("<Space>]");
    assert_eq!(app.message(), "");
}

#[test]
fn the_panel_goes_one_key_back() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("<Space>b");
    app.waits();
    let has = |app: &App, text: &str| app.shown().hints.iter().any(|hint| hint.text == text);
    assert!(has(&app, "End session"));
    app.keys("<BS>");
    assert!(has(&app, "window") && !has(&app, "End session"));
    app.keys("<BS>");
    assert_eq!(app.shown().status.pending, "");
}
