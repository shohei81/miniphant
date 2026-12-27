//! Whose key it is.

use super::*;

#[test]
fn the_leader_is_the_apps_in_normal_and_text_in_insert() {
    let mut app = App::on(mac("1"), Typing::Normal);
    assert_eq!(app.mode(), Mode::Normal);
    app.keys("jx<Space>fb");
    assert_eq!(app.got(), "1: jx");
    assert_eq!(app.mode(), Mode::Pick);

    let mut app = App::on(mac("1"), Typing::Insert);
    assert_eq!(app.mode(), Mode::Insert);
    app.keys("a<Space>fb<C-w>h");
    assert_eq!(app.got(), "1: a<Space>fb<C-w>h");
    assert_eq!(app.shown().status.pending, "");
}

#[test]
fn keys_right_after_escape_wait_until_the_hub_says_normal() {
    let mut app = App::on(mac("1"), Typing::Insert);
    app.keys("x<Esc>");
    assert_eq!(app.got(), "1: x<Esc>");
    app.keys("<Space>fb");
    assert_eq!(app.got(), "", "nobody has them yet");
    assert!(app.wait_ms.is_some_and(|ms| ms <= 400));

    app.says(&mac("1"), Typing::Normal);
    let dropped = app.effects.iter().filter_map(|effect| match effect {
        Effect::Drop { events } => Some(events.clone()),
        _ => None,
    });
    assert_eq!(dropped.flatten().collect::<Vec<_>>(), [2, 3, 4]);
    assert_eq!(app.mode(), Mode::Pick);
    assert_eq!(app.got(), "");
}

#[test]
fn keys_right_after_escape_are_text_when_the_agent_stays_in_insert() {
    // `<Esc>` only closed a menu.
    let mut app = App::on(mac("1"), Typing::Insert);
    app.keys("<Esc><Space>a");
    app.waits();
    assert_eq!(
        app.effects,
        [Effect::Pass {
            window: 1,
            events: vec![1, 2]
        }]
    );
    assert_eq!(app.got(), "1: <Esc><Space>a");
    app.keys("<Space>");
    assert_eq!(app.got(), "1: <Space>");
}

#[test]
fn held_keys_keep_their_order_and_reach_the_right_reader() {
    let mut app = App::on(mac("1"), Typing::Insert);
    app.keys("<Esc>jx<Space>");
    app.says(&mac("1"), Typing::Normal);
    assert_eq!(
        app.effects,
        [
            Effect::Pass {
                window: 1,
                events: vec![1, 2]
            },
            Effect::Drop { events: vec![3] },
        ]
    );
    assert_eq!(app.shown().status.pending, "␣");

    // The agent has gone, and a shell reads.
    let mut app = App::on(mac("1"), Typing::Insert);
    app.keys("<Esc><Space>");
    app.says(&mac("1"), Typing::Plain);
    assert_eq!(app.got(), "1: <Esc><Space>");
}

#[test]
fn a_space_right_after_i_is_text_before_the_hub_says_insert() {
    for keys in ["i", "a", "o", "A", "cw", "cc", "ciw", "S", "gi", "ct,"] {
        let mut app = App::on(mac("1"), Typing::Normal);
        app.keys(keys);
        assert_eq!(app.mode(), Mode::Insert, "{keys}");
        app.keys("<Space>fb<C-w>");
        assert_eq!(app.got(), format!("1: {keys}<Space>fb<C-w>"));
        app.says(&mac("1"), Typing::Insert);
        app.keys("<Space>");
        assert_eq!(app.got(), "1: <Space>");
    }
}

#[test]
fn the_leader_works_right_after_control_c_ends_a_command() {
    for keys in ["c<C-c>", "cf<C-c>", "cg<C-c>", "\"<C-c>"] {
        let mut app = App::on(mac("1"), Typing::Normal);
        app.keys(keys);
        assert_eq!(app.mode(), Mode::Normal, "{keys}");
        app.keys("<Space>fb");
        assert_eq!(app.mode(), Mode::Pick, "{keys}");
        assert_eq!(app.got(), format!("1: {keys}"));
    }
}

#[test]
fn an_i_that_did_not_lead_into_insert_is_noticed() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("i");
    // The hub still says Normal.
    app.says(&mac("1"), Typing::Normal);
    assert_eq!(app.mode(), Mode::Insert);
    app.waits();
    assert_eq!(app.mode(), Mode::Normal);
    app.keys("<Space>");
    assert_eq!(app.got(), "1: i");
}

#[test]
fn a_late_insert_does_not_settle_what_comes_after_escape() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("ihi<Esc><Space>fb");
    assert_eq!(app.got(), "1: ihi<Esc>");
    // The answer to the `i`.
    app.says(&mac("1"), Typing::Insert);
    assert_eq!(app.got(), "");
    app.says(&mac("1"), Typing::Normal);
    assert_eq!(app.mode(), Mode::Pick);
    assert_eq!(app.got(), "");
}

#[test]
fn an_insert_too_short_for_the_hub_to_see_ends_all_the_same() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("ihi<Esc><Space>fb");
    // It never said Insert, so it does not say Normal again.
    app.waits();
    assert_eq!(app.mode(), Mode::Pick);
    assert_eq!(app.got(), "1: ihi<Esc>");
}

#[test]
fn an_i_and_another_escape_among_the_held_keys_start_over() {
    let mut app = App::on(mac("1"), Typing::Insert);
    app.keys("<Esc>ix<Space><Esc><Space>fb");
    assert_eq!(app.got(), "1: <Esc>");
    app.says(&mac("1"), Typing::Normal);
    assert_eq!(app.got(), "1: ix<Space><Esc>");
    app.says(&mac("1"), Typing::Insert);
    app.says(&mac("1"), Typing::Normal);
    assert_eq!(app.mode(), Mode::Pick);
    assert_eq!(app.got(), "");
}

#[test]
fn held_keys_go_on_into_the_field_they_open() {
    let mut app = App::on(mac("1"), Typing::Insert);
    app.keys("<Esc><Space>fbsite");
    app.says(&mac("1"), Typing::Normal);
    assert_eq!(app.picker().query, "site");
    assert_eq!(app.rows(), ["claude  site"]);
    assert_eq!(app.got(), "1: <Esc>");
}

#[test]
fn a_click_hands_over_what_is_held_first() {
    let mut app = App::on(mac("1"), Typing::Insert);
    app.keys("<Esc>xy");
    app.clicks(Click::Session {
        session: mac("2"),
        split: true,
    });
    assert_eq!(app.got(), "1: <Esc>xy");
    assert_eq!(app.views(), ["1", "2*"]);
}

#[test]
fn what_an_agent_waits_for_is_its_own() {
    let mut app = App::on(mac("1"), Typing::Normal);
    for keys in [
        "f<Space>",
        "r<Space>",
        "d<Space>",
        "3<Space>",
        "\"<Space>p",
        "g<C-w>",
        "t<Space>",
    ] {
        app.keys(keys);
        assert_eq!(app.got(), format!("1: {keys}"));
        // The command is complete now.
        app.keys("<Space>");
        assert_eq!(app.got(), "", "after {keys}");
        app.keys("<Esc>");
    }
}

#[test]
fn a_search_in_the_agent_is_text_until_it_ends() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("/a<Space>fb");
    assert_eq!(app.mode(), Mode::Insert);
    assert_eq!(app.got(), "1: /a<Space>fb");
    app.keys("<CR>");
    assert_eq!(app.mode(), Mode::Normal);
    app.keys("<Space>fb");
    assert_eq!(app.mode(), Mode::Pick);
    assert_eq!(app.got(), "1: <CR>");
}

#[test]
fn what_the_hub_says_ends_a_command_the_desk_thought_open() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("d");
    app.says(&mac("1"), Typing::Insert);
    app.says(&mac("1"), Typing::Normal);
    app.keys("<Space>fb");
    assert_eq!(app.mode(), Mode::Pick);
}

#[test]
fn programs_and_plain_agents_get_every_key() {
    for typing in [Typing::Program, Typing::Plain] {
        let mut app = App::on(mac("1"), typing);
        app.keys("<Esc><Space>fb<C-w>l:q<CR>");
        assert_eq!(app.got(), "1: <Esc><Space>fb<C-w>l:q<CR>");
        assert_eq!(app.wait_ms, None);
    }
    assert_eq!(App::on(mac("1"), Typing::Program).mode(), Mode::Program);
    assert_eq!(App::on(mac("1"), Typing::Plain).mode(), Mode::Insert);
}

#[test]
fn an_agent_whose_mode_is_not_known_yet_gets_every_key() {
    let mut app = App::new();
    app.desk.open(mac("1"));
    app.keys("<Esc><Space>");
    assert_eq!(app.got(), "1: <Esc><Space>");
}

#[test]
fn the_keys_for_everywhere_work_everywhere() {
    for typing in [
        Typing::Program,
        Typing::Plain,
        Typing::Insert,
        Typing::Shell,
        Typing::Normal,
    ] {
        let mut app = App::on(mac("1"), typing);
        app.desk.set_always(&[
            (key::parse("cmd+d").unwrap()[0], "window.vsplit".into()),
            (key::parse("cmd+x").unwrap()[0], "no.such".into()),
        ]);
        app.keys("cmd+x");
        assert_eq!(app.got(), "1: <D-x>");
        app.keys("cmd+d");
        assert_eq!(app.views(), ["1", "empty*"]);
        assert_eq!(app.got(), "");
    }
}

#[test]
fn a_key_for_everywhere_waits_its_turn_after_escape() {
    let mut app = App::on(mac("1"), Typing::Insert);
    app.clicks(Click::Session {
        session: mac("2"),
        split: true,
    });
    app.desk
        .set_always(&[(key::parse("cmd+h").unwrap()[0], "window.left".into())]);
    app.keys("cmd+h");
    app.keys("<Esc>x");
    app.keys("cmd+h");
    app.runs("window.right");
    // `x` was typed for the agent, whatever got the keyboard since.
    assert_eq!(app.got(), "1: <Esc>x");
}

#[test]
fn the_configuration_wins_over_the_terminals_keys() {
    let mut app = App::on(mac("1"), Typing::Insert);
    app.desk.set_always(&[
        (key::parse("cmd+d").unwrap()[0], "window.vsplit".into()),
        (key::parse("cmd+e").unwrap()[0], "window.vsplit".into()),
    ]);
    let problems = app
        .desk
        .configure("[keys.always]\n\"cmd+d\" = \"tab.new\"\n\"cmd+e\" = \"\"\n");
    assert_eq!(problems, Vec::<String>::new());
    app.keys("cmd+e");
    assert_eq!(app.got(), "1: <D-e>");
    app.keys("cmd+d");
    assert_eq!(app.shown().tabs.len(), 2);
}

#[test]
fn a_key_of_the_apps_menu_is_left_to_it() {
    let mut app = App::on(mac("1"), Typing::Insert);
    app.keys("<Esc>");
    app.keys("cmd+c");
    assert_eq!(app.got(), "1: <Esc><D-c>");
    let mut app = App::reading(&["text"]);
    app.keys("cmd+c");
    assert_eq!(app.got(), "1: <D-c>");
}

#[test]
fn the_users_own_keys_and_leader_count() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.desk.configure(
        r#"
        leader = ","
        [keys.normal]
        "<leader>x" = "tab.new"
        "#,
    );
    app.keys("<Space>");
    assert_eq!(app.got(), "1: <Space>");
    app.keys(",x");
    assert_eq!(app.shown().tabs.len(), 2);
    app.keys(",fb");
    assert_eq!(app.mode(), Mode::Pick);
}

#[test]
fn a_default_can_be_taken_away_and_a_key_be_added() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.desk
        .configure("[keys.normal]\n\"<leader>an\" = \"\"\n\"<C-t>\" = \"session.find\"\n");
    app.keys("<Space>an");
    assert_eq!(app.mode(), Mode::Normal);
    assert_eq!(app.shown().status.pending, "");
    app.keys("<C-t>");
    assert_eq!(app.mode(), Mode::Pick);
    assert_eq!(app.got(), "");
}

#[test]
fn a_sequence_that_leads_nowhere_is_dropped_whole() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("<Space>f!");
    assert_eq!(app.got(), "");
    assert_eq!(app.shown().status.pending, "");
    app.keys("<Space>w<Esc>");
    assert_eq!(app.got(), "");
    app.keys("j");
    assert_eq!(app.got(), "1: j");
}

#[test]
fn control_may_still_be_held_after_ctrl_w() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("<C-w><C-n>");
    assert_eq!(app.views(), ["1", "empty*"]);
    app.keys("<C-w><C-k>");
    assert_eq!(app.views(), ["1*", "empty"]);
    app.keys("<C-w><C-c>");
    assert_eq!(app.views(), ["1*", "empty"], "as in Vim it closes nothing");
}

#[test]
fn numbers_count_within_a_sequence() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("<C-w>n<C-w>L<C-w>h");
    let before = app.window().frame.width;
    app.keys("<C-w>10>");
    assert_eq!(app.window().frame.width, before + 100.0);
    app.keys("<Space>w5<lt>");
    assert_eq!(app.window().frame.width, before + 50.0);
    app.keys("<C-w>1");
    assert_eq!(app.shown().status.pending, "^w 1");
    app.keys("<Esc>");
    // The empty window has nobody to read a number typed before.
    app.keys("<C-w>l5<C-w>>");
    assert_eq!(app.window().frame.width, before);
}

#[test]
fn hints_show_after_a_moment_and_stay_with_the_sequence() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("<Space>");
    assert!(app.wait_ms.is_some_and(|ms| (100..=200).contains(&ms)));
    assert_eq!(app.shown().hints, []);
    app.waits();
    let hints = app.shown().hints;
    let find = |keys: &str| hints.iter().find(|hint| hint.keys == keys).cloned();
    let named = |keys: &str| find(keys).map(|hint| (hint.text, hint.group));
    assert_eq!(named("w"), Some(("window".into(), true)));
    assert_eq!(named("f"), Some(("find".into(), true)));
    assert_eq!(named("t"), Some(("terminal".into(), true)));
    assert_eq!(named("a"), Some(("agent".into(), true)));
    assert_eq!(named("g"), Some(("changes".into(), true)));
    assert_eq!(named("<Tab>"), Some(("tab".into(), true)));
    assert_eq!(named("e"), Some(("Files".into(), false)));
    assert_eq!(named("1…9"), Some(("Tab 1…9".into(), false)));
    assert_eq!(named("2"), None);

    app.desk.set_japanese(true);
    app.keys("f");
    let hints = app.shown().hints;
    assert!(
        hints
            .iter()
            .any(|hint| hint.keys == "f" && hint.text == "ファイルを探す")
    );
    app.keys("f");
    assert_eq!(app.shown().hints, []);
    assert_eq!(app.mode(), Mode::Pick);
}

#[test]
fn keys_that_begin_longer_ones_run_after_a_moment() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.desk
        .configure("hint_ms = 50\n[keys.normal]\n\"<leader>w\" = \"tab.new\"\n");
    app.keys("<Space>w");
    assert_eq!(app.shown().tabs.len(), 1);
    app.waits();
    assert_eq!(app.shown().tabs.len(), 2);
    assert_eq!(app.shown().status.pending, "");
}

#[test]
fn a_terminal_nobody_may_type_into_leaves_the_keys_to_the_app() {
    let mut machines = machines();
    machines[0].control = false;
    let mut app = App::on(mac("1"), Typing::Insert);
    app.machines(machines.clone());
    app.keys("hello<Space>fb");
    assert_eq!(app.got(), "");
    assert_eq!(app.mode(), Mode::Pick);

    machines[0].control = true;
    machines[0].connected = false;
    let mut app = App::on(mac("1"), Typing::Insert);
    app.machines(machines);
    app.keys("x<Space>fb");
    assert_eq!(app.got(), "");
    assert_eq!(app.mode(), Mode::Pick);
}

#[test]
fn escape_gives_a_shells_text_to_a_cursor_until_i() {
    let mut app = App::on(mac("2"), Typing::Shell);
    app.keys("ls<Space><C-w>");
    assert_eq!(app.got(), "2: ls<Space><C-w>");
    assert_eq!(app.keys("<Esc>"), [Effect::Freeze { window: 1 }]);
    assert_eq!(app.got(), "");
    assert!(app.window().frozen);
    assert_eq!(app.mode(), Mode::Normal);
    app.desk.set_text(
        1,
        Text {
            line: 1,
            ..text(&["$ ls", "$ "])
        },
    );
    assert_eq!(app.at(), (1, 0));
    app.keys("k<Space>fb<Esc>");
    assert_eq!(app.at(), (0, 0));
    app.keys("i");
    assert!(!app.window().frozen);
    assert_eq!(app.mode(), Mode::Insert);
    app.keys("i");
    assert_eq!(app.got(), "2: i");
}

#[test]
fn a_shells_text_that_comes_too_late_is_not_shown() {
    let mut app = App::on(mac("2"), Typing::Shell);
    app.keys("<Esc>a");
    app.desk.set_text(1, text(&["old"]));
    assert_eq!(app.window().lines, 0);
    app.keys("x");
    assert_eq!(app.got(), "2: x");
}

#[test]
fn a_shell_can_keep_its_escape() {
    let mut app = App::on(mac("2"), Typing::Shell);
    app.desk.configure("[shell]\nesc = \"program\"\n");
    app.keys("<Esc>k");
    assert_eq!(app.got(), "2: <Esc>k");
}

#[test]
fn a_shell_is_live_again_when_another_window_gets_the_keyboard() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.clicks(Click::Session {
        session: mac("2"),
        split: true,
    });
    app.keys("<Esc>");
    app.desk.set_text(app.focus(), text(&["$ make"]));
    app.keys("<C-w>h");
    let windows = app.shown().windows;
    assert_eq!(app.views(), ["1*", "2"]);
    assert!(!windows[1].frozen);
}

#[test]
fn text_for_a_terminal_that_takes_none_now_goes_nowhere_else() {
    let mut app = App::on(lab("7"), Typing::Insert);
    app.runs("tab.new");
    app.desk.open(mac("2"));
    app.says(&mac("2"), Typing::Shell);
    app.runs("tab.previous");
    let mut away = machines();
    away[1].connected = false;
    app.machines(away);
    app.keys("LANG=C");
    assert_eq!(app.got(), "");
    assert_eq!(app.views(), ["7*"]);
    app.keys("<C-w>gt");
    assert_eq!(app.views(), ["2*"], "the app's own keys work");

    // A shell on its way.
    app.runs("tab.new");
    app.runs("terminal.new");
    app.keys("LANG=C");
    assert_eq!(app.got(), "");
    assert_eq!(app.views(), ["starting*"]);
}

#[test]
fn a_key_the_user_gave_a_meaning_keeps_it() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.desk
        .configure("[keys.normal]\n\"H\" = \"window.vsplit\"\n\"x\" = \"window.split\"\n");
    app.runs("file.tree");
    app.desk.set_text(app.focus(), text(&["docs/"]));
    app.keys("H");
    assert_eq!(app.views().len(), 2);
    app.runs("sidebar.focus");
    assert_eq!(app.keys("x"), [], "it ends nothing");
    assert_eq!(app.views().len(), 3);
}

#[test]
fn control_and_the_bracket_are_escape_everywhere() {
    let mut app = App::on(mac("1"), Typing::Insert);
    app.press(Key::ctrl('['));
    app.keys("<Space>fb");
    app.says(&mac("1"), Typing::Normal);
    assert_eq!(app.mode(), Mode::Pick);
    app.press(Key::ctrl('['));
    assert_eq!(app.mode(), Mode::Normal);
}

#[test]
fn an_error_outlives_fast_typing_and_other_messages_do_not() {
    let mut app = App::on(mac("1"), Typing::Insert);
    app.desk.say("done", false);
    app.keys("x");
    assert_eq!(app.message(), "");
    app.desk.say("the hub is gone", true);
    app.keys("xyz");
    assert_eq!(app.message(), "the hub is gone");
    let long_ago = Instant::now().checked_sub(ERROR_STAYS).unwrap();
    app.desk.message.as_mut().unwrap().1 = long_ago;
    app.keys("x");
    assert_eq!(app.message(), "");
}

#[test]
fn a_dialog_of_the_agent_settles_the_held_keys_at_once() {
    let mut app = App::on(mac("1"), Typing::Insert);
    app.keys("<Esc>j");
    let dialog = crate::InputArea {
        top: 10,
        bottom: 20,
        open: true,
        dialog: true,
    };
    let info = TerminalInfo {
        typing: Typing::Insert,
        input: Some(dialog),
        ..TerminalInfo::default()
    };
    let response = app.desk.set_terminal(&mac("1"), info);
    app.take(response);
    assert_eq!(app.got(), "1: <Esc>j");
}

#[test]
fn keys_and_names_of_before_go_on_where_nothing_took_them() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("<Space>ar");
    assert_eq!(app.shown().prompt.unwrap().text, "miniphant");
    app.keys("<Esc>");
    let named = |app: &App, name: &str| {
        let commands = app.desk.commands();
        let command = commands.into_iter().find(|command| command.name == name);
        command.unwrap().keys
    };
    assert_eq!(
        named(&app, "session.rename"),
        ["<Space>br", "r"],
        "in no list"
    );
    let problems = app.desk.configure(
        "[keys.normal]\n\"<leader>ar\" = \"tab.new\"\n\"<leader>x\" = \"session.last\"\n",
    );
    assert_eq!(problems, Vec::<String>::new());
    app.keys("<Space>ar");
    assert_eq!(app.shown().tabs.len(), 2);
    assert!(named(&app, "session.alternate").contains(&"<Space>x".into()));
}
