//! Windows, tabs and the sessions in them.

use super::*;
use crate::{Changes, Question, QuestionKind, Rect};

/// `1` with `2` to its right, the keyboard in `2`.
fn two() -> App {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.clicks(Click::Session {
        session: mac("2"),
        split: true,
    });
    app.says(&mac("2"), Typing::Program);
    app
}

#[test]
fn the_keyboard_moves_as_in_vim() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("<C-w>n<C-w>L");
    assert_eq!(app.views(), ["1", "empty*"]);
    app.keys("<C-w>n");
    assert_eq!(app.views(), ["1", "empty", "empty*"]);
    app.keys("<C-w>k");
    assert_eq!(app.views(), ["1", "empty*", "empty"]);
    app.keys("<C-w>h");
    assert_eq!(app.views(), ["1*", "empty", "empty"]);
    app.keys("<C-w>w");
    app.keys("<C-w>w");
    assert_eq!(app.views(), ["1", "empty", "empty*"]);
    app.keys("<C-w>W");
    app.keys("<C-w>p");
    assert_eq!(app.views(), ["1", "empty", "empty*"]);
    app.keys("1<C-w>w");
    assert_eq!(app.views(), ["1*", "empty", "empty"]);
}

#[test]
fn windows_move_zoom_and_go_to_a_tab_with_their_names() {
    let mut app = two();
    let shell = app.focus();
    app.runs("window.move_left");
    assert_eq!(app.views(), ["2*", "1"]);
    app.runs("window.zoom");
    assert_eq!(app.views(), ["2*"]);
    assert_eq!(app.shown().tabs[0].held.len(), 2, "the other goes on");
    app.runs("window.to_tab");
    assert_eq!(app.views(), ["2*"]);
    assert_eq!(app.focus(), shell);
    let tabs = app.shown().tabs;
    assert_eq!(tabs.len(), 2);
    assert_eq!(
        (tabs[0].title.as_str(), tabs[0].current),
        ("miniphant", false)
    );
    assert_eq!(
        (tabs[1].title.as_str(), tabs[1].current),
        ("shell  dotfiles", true)
    );
    assert_eq!(
        tabs[0].held,
        [Held {
            window: 1,
            session: mac("1")
        }]
    );
}

#[test]
fn tabs_are_opened_chosen_and_closed_by_keys() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("<Space><Tab><Tab><Space><Tab><Tab>");
    assert_eq!(app.shown().tabs.len(), 3);
    app.keys("<Space>1");
    assert_eq!(app.views(), ["1*"]);
    app.keys("<C-w>gt");
    assert!(app.shown().tabs[1].current);
    app.keys("<C-w>gT<Space><Tab>[");
    assert!(app.shown().tabs[2].current);
    app.keys("<Space><Tab>d");
    assert_eq!(app.shown().tabs.len(), 2);
    app.keys("1<C-w>gt");
    assert_eq!(app.views(), ["1*"]);
}

#[test]
fn closing_a_window_ends_nothing_and_the_last_one_stays() {
    let mut app = two();
    let effects = app.runs("window.close").to_vec();
    assert_eq!(effects, []);
    assert_eq!(app.views(), ["1*"]);
    assert_eq!(app.message(), "shell  dotfiles goes on. ␣bb shows it again");
    app.runs("window.close");
    assert_eq!(app.views(), ["1*"]);
    let last = "This is the last window. :qa quits, and sessions go on";
    assert_eq!(app.message(), last);
    assert_eq!(app.effects, []);
    app.runs("session.alternate");
    assert_eq!(app.views(), ["2*"]);
    assert_eq!(app.shown().sidebar.listed.len(), 4);
}

#[test]
fn a_window_of_a_shell_that_ended_closes_unless_it_is_the_last() {
    let mut app = two();
    app.session(&mac("2"), |_| false);
    assert_eq!(app.views(), ["1*"]);

    let mut app = App::on(mac("2"), Typing::Shell);
    app.session(&mac("2"), |_| false);
    assert_eq!(app.views(), ["empty*"]);
    assert_eq!(app.window().problem, None);
}

#[test]
fn a_window_of_an_agent_that_ended_says_so() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.runs("window.vsplit");
    app.session(&mac("1"), |_| false);
    assert_eq!(app.views(), ["empty", "empty*"]);
    let windows = app.shown().windows;
    assert_eq!(
        windows[0].problem.as_deref(),
        Some("omp  miniphant has ended. ␣bu opens it again, without its conversation")
    );
}

#[test]
fn a_machine_that_is_away_keeps_its_windows() {
    let mut app = App::on(lab("7"), Typing::Normal);
    let mut away = machines();
    away[1].connected = false;
    away[1].sessions.clear();
    app.machines(away.clone());
    assert_eq!(app.views(), ["7*"]);
    app.machines(machines());
    assert_eq!(app.views(), ["7*"]);
    // Unpaired it will not come back.
    away.pop();
    app.machines(away);
    assert_eq!(
        app.window().problem.as_deref(),
        Some("codex  train has ended")
    );
}

#[test]
fn a_session_opens_where_it_is_shown_already() {
    let mut app = two();
    app.runs("window.to_tab");
    app.desk.open(mac("1"));
    assert_eq!(app.views(), ["1*"]);
    assert!(app.shown().tabs[0].current);
    // One that is nowhere takes the focused window, and nothing starts.
    let response = app.desk.open(mac("3"));
    assert_eq!(response.effects, []);
    assert_eq!(app.views(), ["3*"]);
    // One that a text stands over opens where one is, and leaves the text.
    app.runs("diff.show");
    assert_eq!(app.views(), ["diff*"]);
    app.runs("tab.next");
    app.desk.open(mac("3"));
    assert_eq!(app.views(), ["3*"]);
    app.runs("tab.next");
    assert_eq!(app.views(), ["diff*"]);
}

#[test]
fn a_session_is_shown_once_in_a_tab() {
    let mut app = two();
    app.clicks(Click::Session {
        session: mac("1"),
        split: true,
    });
    assert_eq!(app.views(), ["1*", "2"]);
    app.runs("tab.new");
    app.clicks(Click::Session {
        session: mac("1"),
        split: true,
    });
    assert_eq!(app.views(), ["empty", "1*"]);
}

#[test]
fn the_sessions_are_walked_in_the_order_of_the_sidebar() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.runs("session.next");
    assert_eq!(app.views(), ["2*"]);
    app.runs("session.previous");
    app.runs("session.previous");
    assert_eq!(app.views(), ["7*"]);
    app.runs("session.last");
    assert_eq!(app.views(), ["1*"]);
    app.runs("session.last");
    assert_eq!(app.views(), ["7*"]);
    app.runs("agent.waiting");
    assert_eq!(app.views(), ["3*"]);
    assert_eq!(app.shown().status.waiting, 1);
    app.session(&mac("3"), |info| {
        info.status = Status::Idle;
        true
    });
    app.runs("agent.waiting");
    assert_eq!(app.views(), ["3*"]);
    assert_eq!(app.message(), "No session waits for you");
}

#[test]
fn a_session_is_renamed_in_the_prompt() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("<Space>ar");
    let prompt = app.shown().prompt.unwrap();
    assert_eq!(
        (prompt.label.as_str(), prompt.text.as_str()),
        ("Name", "miniphant")
    );
    assert_eq!(app.mode(), Mode::Prompt);
    app.keys("x");
    assert_eq!(app.got(), "field: x");
    app.types(" 本番 ");
    assert_eq!(
        app.keys("<CR>"),
        [Effect::Rename {
            session: mac("1"),
            name: Some("本番".into())
        }]
    );
    app.keys("<Space>ar");
    app.types("");
    assert_eq!(
        app.keys("<CR>"),
        [Effect::Rename {
            session: mac("1"),
            name: None
        }]
    );
    app.keys("<Space>ar");
    assert_eq!(app.keys("<Esc>"), []);
    assert_eq!(app.mode(), Mode::Normal);
}

/// `3` of `mac` and a second one of `lab`, `8`, are pinned.
fn pinned() -> App {
    let mut app = App::on(mac("1"), Typing::Normal);
    let mut machines = machines();
    let info = machines[1].sessions[0].clone();
    machines[1].sessions.push(SessionInfo {
        id: "8".into(),
        pinned: true,
        ..info
    });
    machines[0].sessions[2].pinned = true;
    app.machines(machines);
    app
}

#[test]
fn pinned_sessions_come_first_on_their_machine() {
    let mut app = pinned();
    let listed = app.shown().sidebar.listed;
    let listed: Vec<_> = listed
        .into_iter()
        .map(|row| (row.session, row.pinned))
        .collect();
    assert_eq!(
        listed,
        [
            (mac("3"), true),
            (mac("1"), false),
            (mac("2"), false),
            (lab("8"), true),
            (lab("7"), false),
        ]
    );
    app.runs("session.previous");
    assert_eq!(app.views(), ["3*"]);
    app.runs("session.previous");
    assert_eq!(app.views(), ["7*"]);
    app.runs("session.previous");
    assert_eq!(app.views(), ["8 chat*"]);
}

#[test]
fn a_session_is_pinned_and_let_go() {
    let pin = |session, on| [Effect::Pin { session, on }];
    let mut app = pinned();
    // The one of the window. It is pinned once its hub says so.
    assert_eq!(app.keys("<Space>aP"), pin(mac("1"), true));
    assert!(!app.shown().sidebar.listed[1].pinned);
    app.session(&mac("1"), |info| {
        info.pinned = true;
        true
    });
    assert_eq!(app.keys("<Space>aP"), pin(mac("1"), false));

    // The one under the sidebar's cursor.
    app.keys("<Space>sgg");
    app.keys("j");
    assert_eq!(app.keys("p"), pin(mac("3"), false));
    app.keys("j");
    assert_eq!(app.keys("p"), pin(mac("2"), true));

    // The one whose menu it is in, wherever the keyboard is.
    let session = lab("8");
    assert_eq!(app.clicks(Click::Pin { session }), pin(lab("8"), false));
    assert_eq!(app.views(), ["1*"]);
}

#[test]
fn ending_a_session_that_works_is_asked_about_once() {
    let mut app = App::on(mac("1"), Typing::Normal);
    assert_eq!(app.keys("<Space>ak"), [Effect::Close(mac("1"))]);

    let mut app = App::on(lab("7"), Typing::Normal);
    assert_eq!(app.keys("<Space>ak"), []);
    assert!(app.message().contains("codex  train is still working"));
    assert_eq!(app.keys("<Space>ak"), [Effect::Close(lab("7"))]);

    // Too late.
    let mut app = App::on(lab("7"), Typing::Normal);
    app.keys("<Space>ak");
    app.waits();
    assert_eq!(app.message(), "");
    assert_eq!(app.keys("<Space>ak"), []);
    // Something else came between.
    app.keys("j");
    assert_eq!(app.keys("<Space>ak"), []);
    app.runs("window.vsplit");
    app.runs("window.left");
    assert_eq!(app.keys("<Space>ak"), []);
    assert_eq!(app.keys("<Space>ak"), [Effect::Close(lab("7"))]);
}

#[test]
fn a_shell_starts_in_the_folder_of_the_session() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("<Space>tn");
    let window = app.focus();
    let start = Effect::Start {
        window,
        machine: "m1".into(),
        cwd: "/Users/me/repo/miniphant".into(),
        harness: None,
        vim: false,
        model: None,
        effort: None,
        resume: None,
        worktree: None,
    };
    assert_eq!(app.effects, [start]);
    assert_eq!(app.views(), ["1", "starting*"]);
    app.desk.opened(window, mac("9"));
    assert_eq!(app.views(), ["1", "9*"]);
    // Its machine has not listed it yet, which does not mean it has ended.
    app.machines(machines());
    assert_eq!(app.views(), ["1", "9*"]);
    let listed = |machines: &mut Vec<Machine>| {
        let mut info = machines[0].sessions[1].clone();
        info.id = "9".into();
        machines[0].sessions.push(info);
    };
    let mut with = machines();
    listed(&mut with);
    app.machines(with);
    app.machines(machines());
    assert_eq!(app.views(), ["1*"]);
}

#[test]
fn an_empty_window_starts_things_where_the_user_was_last() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("<C-w>n<Space>tn");
    assert!(matches!(
        &app.effects[..],
        [Effect::Start { cwd, .. }] if cwd == "/Users/me/repo/miniphant"
    ));
    app.runs("tab.new");
    app.keys("<Space>an");
    let first = app.picker().rows.remove(0);
    assert_eq!(
        (&*first.text, &*first.detail),
        ("miniphant", "~/repo · here")
    );
}

#[test]
fn a_shell_starts_at_home_where_there_is_no_session() {
    let mut app = App::new();
    app.keys("<Space>tn");
    assert!(
        matches!(&app.effects[..], [Effect::Start { window: 1, cwd, .. }] if cwd == "/Users/me")
    );
}

#[test]
fn a_start_that_fails_gives_the_window_back() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("<Space>an<CR>");
    assert_eq!(app.views(), ["starting*"]);
    app.desk.failed(1, "omp is not installed");
    assert_eq!(app.views(), ["1*"]);
    assert_eq!(app.message(), "omp is not installed");

    let mut app = App::new();
    app.keys("<Space>an<CR>");
    app.desk.failed(1, "omp is not installed");
    assert_eq!(app.views(), ["empty*"]);
    assert_eq!(
        app.window().problem.as_deref(),
        Some("omp is not installed")
    );
}

#[test]
fn the_session_started_last_gets_the_window() {
    let twice = || {
        let mut app = App::new();
        app.keys("<Space>an<CR>");
        app.runs("agent.new");
        app.keys("<CR>");
        app.writes("for the second");
        let second = app.focus();
        (app, second)
    };
    let (mut app, second) = twice();
    app.desk.opened(1, mac("8"));
    assert_eq!(app.views(), ["starting*"]);
    app.desk.opened(second, mac("9"));
    assert_eq!(app.views(), ["9 chat*"]);
    assert_eq!(app.written().0, "for the second");
    // Whichever is there first.
    let (mut app, second) = twice();
    app.desk.opened(second, mac("9"));
    app.desk.opened(1, mac("8"));
    assert_eq!(app.views(), ["9 chat*"]);
    assert_eq!(app.written().0, "for the second");
    // When the first one fails, the second is on its way all the same.
    let (mut app, second) = twice();
    app.desk.failed(1, "no omp");
    assert_eq!(app.views(), ["starting*"]);
    app.desk.opened(second, mac("9"));
    assert_eq!(app.views(), ["9 chat*"]);
}

#[test]
fn the_terminal_of_a_session_is_shown_and_hidden() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("<Space>tt");
    let shell = app.focus();
    assert!(
        app.window().frame.height < 300.0,
        "the agent keeps the most"
    );
    app.desk.opened(shell, mac("2"));
    app.says(&mac("2"), Typing::Shell);
    assert_eq!(app.views(), ["1", "2*"]);
    // From the shell and from the agent.
    app.runs("terminal.toggle");
    assert_eq!(app.views(), ["1*"]);
    assert_eq!(app.keys("<Space>tt"), [], "the same one, not another");
    assert_eq!(app.views(), ["1", "2*"]);
    app.runs("window.up");
    app.keys("<Space>tt");
    assert_eq!(app.views(), ["1*"]);
    // It goes on in the next run of the app.
    let mut app = App::from(Desk::new(Some(&app.desk.save())));
    app.says(&mac("1"), Typing::Normal);
    app.keys("<Space>tt");
    assert_eq!(app.views(), ["1", "2*"]);
    app.keys("<Space>tk");
    assert_eq!(app.got(), "2: <Space>tk");
    app.runs("window.up");
    assert_eq!(app.keys("<Space>tk"), [Effect::Close(mac("2"))]);
    app.session(&mac("2"), |_| false);
    assert_eq!(app.views(), ["1*"]);
    app.keys("<Space>tt");
    assert!(matches!(app.effects[..], [Effect::Start { .. }]));
}

#[test]
fn a_terminal_can_be_hidden_while_it_starts() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("<Space>tt<Space>tt");
    assert_eq!(app.views(), ["1*"]);
    app.desk.opened(2, mac("2"));
    assert_eq!(app.views(), ["1*"]);
    assert_eq!(app.keys("<Space>tt"), []);
    assert_eq!(app.views(), ["1", "2*"]);
}

#[test]
fn a_conversation_is_chosen_for_each_session() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("<Space>ac");
    assert_eq!(app.views(), ["1 chat*"]);
    assert_eq!(app.window().part, Part::Composer);
    app.desk.open(mac("3"));
    assert_eq!(app.views(), ["3*"]);
    app.desk.open(mac("1"));
    assert_eq!(app.views(), ["1 chat*"]);
    let saved = app.desk.save();
    let app = App::from(Desk::new(Some(&saved)));
    assert_eq!(app.views(), ["1 chat*"]);

    // The user wants all agents so, and one not.
    let mut app = App::on(mac("1"), Typing::Normal);
    app.desk.chats.clear();
    assert_eq!(app.views(), ["1 chat*"]);
    app.keys("<Space>ac");
    assert_eq!(app.views(), ["1*"]);
    app.desk.open(mac("2"));
    assert_eq!(app.views(), ["2*"], "a shell has no conversation");
    app.runs("agent.chat");
    assert_eq!(app.message(), "This session has no conversation to show");
}

#[test]
fn the_keyboard_moves_between_a_conversation_and_its_field_first() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("<C-w>n<C-w>k<Space>ac");
    assert_eq!(app.window().part, Part::Composer);
    app.keys("<C-w>k");
    assert_eq!(app.window().part, Part::Reading);
    assert_eq!(app.views(), ["1 chat*", "empty"]);
    app.keys("<C-w>j");
    assert_eq!(app.window().part, Part::Composer);
    app.keys("<C-w>j");
    assert_eq!(app.views(), ["1 chat", "empty*"]);
    app.keys("<C-w>k<C-w>ki");
    assert_eq!(app.window().part, Part::Composer);
    assert_eq!(app.mode(), Mode::Insert);
}

#[test]
fn the_sidebar_is_left_of_all_windows() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("<C-w>h");
    let sidebar = app.shown().sidebar;
    assert!(sidebar.focused);
    assert_eq!(sidebar.cursor, Some(mac("1")));
    app.keys("j<CR>");
    assert_eq!(app.views(), ["2*"]);
    assert!(!app.shown().sidebar.focused);
    app.runs("sidebar.focus");
    app.keys("G<C-v>");
    assert_eq!(app.views(), ["2", "7*"]);
    app.runs("sidebar.focus");
    app.keys("gg<C-w>l");
    assert!(!app.shown().sidebar.focused);
    app.runs("sidebar.focus");
    app.keys("q");
    assert!(!app.shown().sidebar.visible);
    app.runs("window.left");
    app.runs("window.left");
    assert!(!app.shown().sidebar.focused, "it is not there");
}

#[test]
fn a_sidebar_at_the_right_is_right_of_all_windows() {
    let mut app = App::on(mac("1"), Typing::Normal);
    let written = match app.runs("sidebar.side") {
        [Effect::WriteConfig(text)] => text.clone(),
        other => panic!("{other:?}"),
    };
    assert!(written.contains("\nsidebar = \"right\"\n"), "{written}");
    assert!(app.shown().sidebar.right);
    app.keys("<C-w>n<C-w>L<C-w>h<C-w>h");
    assert!(!app.shown().sidebar.focused);
    app.keys("<C-w>l<C-w>l");
    assert!(app.shown().sidebar.focused);
    app.keys("<C-w>l");
    assert!(app.shown().sidebar.focused, "there is nothing beyond it");
    app.keys("<C-w>h");
    assert!(!app.shown().sidebar.focused);
    app.runs("sidebar.side");
    assert!(!app.shown().sidebar.right);
}

#[test]
fn the_sidebar_lists_what_matches() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("<Space>s/");
    app.types("SITE");
    assert_eq!(app.shown().sidebar.listed, []);
    app.types("lab");
    let listed = app.shown().sidebar.listed;
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].session, lab("7"));
    assert_eq!(app.shown().sidebar.cursor, Some(lab("7")));
    app.keys("<CR>");
    assert_eq!(app.shown().sidebar.filter, "lab");
    // Commands are about the session the cursor is on.
    app.keys("<Space>ar");
    assert_eq!(app.shown().prompt.unwrap().text, "train");
    app.keys("<Esc><Esc>");
    assert_eq!(app.shown().sidebar.listed.len(), 4);
    assert!(app.shown().sidebar.focused);
    app.keys("<Esc>");
    assert!(!app.shown().sidebar.focused);
}

#[test]
fn a_saved_layout_opens_as_it_was() {
    let mut app = two();
    app.runs("window.wider");
    app.runs("tab.new");
    app.desk.open(lab("7"));
    app.runs("diff.show");
    app.runs("sidebar.toggle");
    let before = app.shown();
    let desk = Desk::new(Some(&app.desk.save()));
    let mut app = App::from(desk);
    let after = app.shown();
    assert_eq!(after.windows, before.windows);
    let bar = |shown: &Shown| -> Vec<_> {
        let tabs = shown.tabs.iter();
        tabs.map(|tab| (tab.title.clone(), tab.icon.clone(), tab.current))
            .collect()
    };
    assert_eq!(bar(&after), bar(&before));
    assert!(!after.sidebar.visible);
    app.runs("tab.previous");
    assert_eq!(app.views(), ["1", "2*"]);
    // New windows do not take an old one's name.
    app.runs("window.split");
    let mut ids: Vec<_> = app.shown().windows.iter().map(|window| window.id).collect();
    ids.push(after.windows[0].id);
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 4);
}

#[test]
fn a_restored_text_is_loaded_when_its_machine_is_there() {
    let mut app = App::on(lab("7"), Typing::Normal);
    app.runs("file.tree");
    // Nobody asks anything here.
    let machines = || {
        let mut machines = machines();
        machines[0].sessions[2].status = Status::Idle;
        machines
    };
    let mut desk = Desk::new(Some(&app.desk.save()));
    let mut away = machines();
    away[1].connected = false;
    assert_eq!(desk.set_machines(away).effects, []);
    let window = desk.shown().windows[0].id;
    let load = Effect::Load {
        window,
        view: View::Files {
            session: lab("7"),
            path: "".into(),
        },
    };
    assert_eq!(desk.set_machines(machines()).effects, [load]);
    desk.set_text(window, text(&["src/"]));
    assert_eq!(desk.set_machines(machines()).effects, []);
}

#[test]
fn sessions_that_are_gone_when_the_app_opens_leave_no_dead_windows() {
    let mut app = two();
    app.desk.open(mac("3"));
    app.runs("window.split");
    app.desk.open(lab("7"));
    app.runs("tab.new");
    app.desk.open(mac("2"));
    app.runs("file.tree");
    assert_eq!(app.shown().tabs.len(), 2);
    let mut desk = Desk::new(Some(&app.desk.save()));
    // Before a machine answers nothing is known to be gone.
    let mut away = machines();
    away.iter_mut().for_each(|machine| {
        machine.connected = false;
        machine.sessions.clear();
    });
    desk.set_machines(away);
    assert_eq!(desk.shown().tabs.len(), 2);

    let mut left = machines();
    left[0].sessions.retain(|info| info.id == "1");
    let effects = desk.set_machines(left).effects;
    assert_eq!(
        effects,
        [],
        "the files of a session that is gone are not read"
    );
    let shown = desk.shown();
    assert_eq!(shown.tabs.len(), 1);
    let problems: Vec<_> = shown
        .windows
        .iter()
        .map(|window| (window.view.clone(), window.problem.clone()))
        .collect();
    let session = |session| View::Session {
        session,
        chat: false,
    };
    assert_eq!(
        problems,
        [
            (session(mac("1")), None),
            (
                View::Empty,
                Some("claude  site has ended. ␣bu opens it again, without its conversation".into())
            ),
            (session(lab("7")), None),
        ]
    );
}

#[test]
fn what_cannot_be_read_opens_as_an_empty_window() {
    for saved in ["", "{}", "null", "{\"version\":1}"] {
        let desk = Desk::new(Some(saved));
        assert_eq!(desk.shown().windows.len(), 1);
        assert_eq!(desk.shown().windows[0].view, View::Empty);
    }
    let saved = App::on(mac("1"), Typing::Normal).desk.save();
    let desk = Desk::new(Some(&saved.replace("\"version\":1", "\"version\":2")));
    assert_eq!(desk.shown().windows[0].view, View::Empty);
}

#[test]
fn the_mouse_does_what_the_keys_do() {
    let mut app = two();
    app.clicks(Click::Window {
        window: 1,
        part: Part::Terminal,
    });
    assert_eq!(app.views(), ["1*", "2"]);
    let line = app.shown().dividers[0];
    app.clicks(Click::Divider {
        id: line.id,
        ratio: 0.3,
    });
    assert_eq!(app.window().frame.width, 300.0);
    app.clicks(Click::Equalize);
    assert_eq!(app.window().frame.width, 500.0);
    app.runs("tab.new");
    app.clicks(Click::Tab { index: 0 });
    assert_eq!(app.views(), ["1*", "2"]);
    app.clicks(Click::CloseTab { index: 1 });
    app.clicks(Click::CloseTab { index: 5 });
    assert_eq!(app.shown().tabs.len(), 1);
    app.clicks(Click::Sidebar);
    assert!(app.shown().sidebar.focused);
    let shell = app.shown().windows[1].id;
    app.clicks(Click::CloseWindow { window: shell });
    assert_eq!(app.views(), ["1*"]);
}

#[test]
fn a_click_ends_what_was_being_typed() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("<Space>fb");
    app.clicks(Click::Away);
    assert_eq!(app.mode(), Mode::Normal);
    app.keys("<Space>w");
    app.clicks(Click::Window {
        window: 1,
        part: Part::Terminal,
    });
    assert_eq!(app.shown().status.pending, "");
    app.keys("j");
    assert_eq!(app.got(), "1: j");
}

#[test]
fn every_command_is_known_to_the_desk() {
    let names: Vec<String> = App::new()
        .desk
        .commands()
        .into_iter()
        .map(|command| command.name)
        .collect();
    for name in &names {
        let mut app = App::on(mac("1"), Typing::Normal);
        app.runs(name);
        assert!(!app.message().contains("no command"), "{name}");
    }
    let mut app = App::new();
    app.runs("window.explode");
    assert_eq!(app.message(), "There is no command “window.explode”");
}

#[test]
fn commands_come_with_their_keys_and_in_the_users_language() {
    let mut app = App::new();
    app.desk
        .configure("[keys.normal]\n\"<C-l>\" = \"window.right\"\n[keys.always]\n\"cmd+l\" = \"window.right\"\n");
    let find = |app: &App| {
        let commands = app.desk.commands();
        commands
            .into_iter()
            .find(|command| command.name == "window.right")
            .unwrap()
    };
    assert_eq!(find(&app).keys, ["<C-l>", "<D-l>", "<C-w>l", "<Space>wl"]);
    assert_eq!(find(&app).title, "Go right");
    app.desk.set_japanese(true);
    assert_eq!(find(&app).title, "右へ");
}

#[test]
fn what_the_apps_do_themselves_is_asked_of_them() {
    let mut app = App::new();
    assert_eq!(app.runs("app.settings"), [Effect::Settings]);
    assert_eq!(app.runs("app.config"), [Effect::OpenConfig]);
    assert_eq!(app.runs("app.quit"), [Effect::Quit]);
}

#[test]
fn the_status_line_names_what_the_window_shows() {
    let mut app = App::on(mac("1"), Typing::Normal);
    let status = app.shown().status;
    assert_eq!(status.icon.as_deref(), Some("agent-omp"));
    assert_eq!((&*status.name, &*status.detail), ("miniphant", "mac"));
    assert_eq!((status.branch, status.added), (None, None));
    let mut one = machines();
    one.pop();
    let info = &mut one[0].sessions[0];
    info.branch = Some("main".into());
    info.title = Some("Fix the race".into());
    info.changes = Some(Changes {
        files: 2,
        added: 18,
        removed: 0,
    });
    app.machines(one);
    let status = app.shown().status;
    assert_eq!((&*status.mode, &*status.detail), ("NORMAL", "Fix the race"));
    assert_eq!(status.branch.as_deref(), Some("main"));
    assert_eq!((status.added, status.removed), (Some(18), None));
    app.desk.set_japanese(true);
    app.runs("diff.show");
    let shown = app.shown();
    assert_eq!(
        (&*shown.status.name, &*shown.status.detail),
        ("miniphant", "変更")
    );
    assert_eq!(shown.tabs[0].title, "変更  miniphant");
    assert_eq!(shown.tabs[0].icon.as_deref(), Some("agent-omp"));
    app.runs("sidebar.focus");
    assert_eq!(
        (&*app.shown().status.name, app.shown().status.icon),
        ("セッション", None)
    );
}

#[test]
fn a_prompt_stays_open_while_sessions_change() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("<Space>ar");
    app.types("half a na");
    app.machines(machines());
    app.desk.set_start_options("m1", options());
    assert_eq!(app.shown().prompt.unwrap().text, "half a na");
}

#[test]
fn windows_have_heads_when_there_are_several() {
    let mut app = App::on(mac("1"), Typing::Normal);
    let whole = app.window().frame;
    assert_eq!(app.window().head, None);
    app.clicks(Click::Split { window: 1 });
    let shown = app.shown();
    let head = shown.windows[0].head.clone().unwrap();
    assert_eq!(
        (&*head.name, head.icon.as_deref()),
        ("miniphant", Some("agent-omp"))
    );
    assert_eq!(
        head.frame,
        Rect {
            width: 500.0,
            height: 28.0,
            ..whole
        }
    );
    let content = shown.windows[0].frame;
    assert_eq!((content.y, content.height), (28.0, whole.height - 28.0));
    assert_eq!(shown.windows[1].head.clone().unwrap().name, "Empty");
    app.desk.open(mac("2"));
    let head = app.window().head.unwrap();
    assert_eq!(
        (head.agent, head.icon.as_deref()),
        (None, Some("agent-shell"))
    );
    app.runs("window.zoom");
    assert!(app.window().head.is_some(), "zooming moves no line");
    app.runs("window.close");
    assert_eq!(app.window().head, None);
    assert_eq!(app.window().frame, whole);
}

#[test]
fn the_sidebar_tells_what_matters_now() {
    let mut app = App::on(mac("1"), Typing::Normal);
    let note = |app: &App, at: usize| app.shown().sidebar.listed[at].note.clone();
    assert_eq!(note(&app, 2), None, "until it was asked for");
    // `3` waits and is not open anywhere.
    let mut desk = Desk::new(None);
    assert_eq!(
        desk.set_machines(machines()).effects,
        [Effect::AskQuestion(mac("3"))]
    );
    assert_eq!(desk.set_machines(machines()).effects, [], "once");
    let question = Question {
        kind: QuestionKind::Approval,
        title: Some("Bash command".into()),
        text: "Do you want to proceed?".into(),
        code: Some("cargo test\n--all".into()),
        choices: Vec::new(),
        seen: "q".into(),
    };
    app.desk.set_question(&mac("3"), Some(question.clone()));
    assert_eq!(note(&app, 2).as_deref(), Some("Bash command: cargo test"));
    let question = Question {
        kind: QuestionKind::Question,
        text: "\nWhich database?\nIt is needed.".into(),
        code: None,
        ..question
    };
    app.desk.set_question(&mac("3"), Some(question));
    assert_eq!(note(&app, 2).as_deref(), Some("Which database?"));
    app.session(&mac("3"), |info| {
        info.status = Status::Working;
        true
    });
    assert_eq!(note(&app, 2), None);
    let info = TerminalInfo {
        agent: Some(crate::AgentField {
            activity: Some("Catapulting… 2s".into()),
            ..Default::default()
        }),
        ..TerminalInfo::default()
    };
    app.desk.open(mac("3"));
    app.desk.set_terminal(&mac("3"), info);
    assert_eq!(note(&app, 2).as_deref(), Some("Catapulting… 2s"));
    // Nobody tells what it does once its terminal was let go.
    for _ in 0..8 {
        app.runs("tab.new");
    }
    assert_eq!(note(&app, 2), None);
    assert_eq!(app.shown().sidebar.listed[1].icon, "agent-shell");
}

#[test]
fn keys_are_drawn_in_the_systems_symbols() {
    let mut app = App::on(mac("1"), Typing::Normal);
    let split = |app: &App| {
        let commands = app.desk.commands();
        let split = commands.into_iter().find(|c| c.name == "window.vsplit");
        split.unwrap()
    };
    app.desk.set_symbols(true);
    assert_eq!(split(&app).shown, ["⌃w v", "␣wv", "␣|", "⌘d"]);
    app.desk.set_symbols(false);
    assert_eq!(split(&app).shown, ["^w v", "␣wv", "␣|"]);
    assert_eq!(split(&app).keys, ["<C-w>v", "<Space>wv", "<Space>|"]);
    assert_eq!(split(&app).icon.as_deref(), Some("columns-2"));
    app.keys("<Space>");
    app.waits();
    let hints = app.shown().hints;
    let files = hints.iter().find(|hint| hint.keys == "e").unwrap();
    assert_eq!(files.icon.as_deref(), Some("folder"));
    let tab = hints.iter().find(|hint| hint.keys == "<Tab>").unwrap();
    assert_eq!(
        (&*tab.shown, tab.icon.as_deref()),
        ("⇥", Some("panels-top-left"))
    );
}

#[test]
fn rows_that_read_alike_are_told_apart_by_their_numbers() {
    let mut app = App::on(mac("1"), Typing::Normal);
    let mut alike = machines();
    let mut shell = alike[0].sessions[1].clone();
    shell.id = "8".into();
    alike[0].sessions.push(shell);
    // An agent of that name, and one like it elsewhere, differ already.
    alike[0].sessions[0].name = "dotfiles".into();
    alike[1].sessions[0].name = "site".into();
    alike[1].sessions[0].agent = Some("claude".into());
    app.machines(alike);
    let marks: Vec<_> = app
        .shown()
        .sidebar
        .listed
        .into_iter()
        .map(|row| (row.session.session, row.mark))
        .collect();
    let row = |id: &str, mark: Option<&str>| (id.to_string(), mark.map(Into::into));
    assert_eq!(
        marks,
        [
            row("1", None),
            row("2", Some("2")),
            row("3", None),
            row("8", Some("8")),
            row("7", None),
        ]
    );
    app.runs("session.find");
    app.types("shell");
    let details: Vec<_> = app
        .picker()
        .rows
        .into_iter()
        .map(|row| (row.number.unwrap(), row.detail))
        .collect();
    let detail = || "~/repo/dotfiles  mac".to_string();
    assert_eq!(details, [("2".into(), detail()), ("8".into(), detail())]);
}

/// So many tabs, each with a session of its own, in the last of them.
fn many(count: usize) -> App {
    let mut app = App::new();
    app.desk.configure("[agents]\nview = \"terminal\"\n");
    let mut machines = machines();
    let one = machines[0].sessions[0].clone();
    machines[0].sessions = (1..=count)
        .map(|id| SessionInfo {
            id: id.to_string(),
            name: format!("s{id}"),
            ..one.clone()
        })
        .collect();
    app.machines(machines);
    for id in 1..=count {
        if id > 1 {
            app.runs("tab.new");
        }
        app.desk.open(mac(&id.to_string()));
    }
    app
}

/// The tabs in the bar, `*` at the current one, and how many stand at its ends.
fn bar(app: &App) -> (u32, Vec<String>, u32) {
    let shown = app.shown();
    let tabs = shown.tabs.iter().filter(|tab| tab.shown);
    let tabs = tabs.map(|tab| format!("{}{}", tab.title, if tab.current { "*" } else { "" }));
    (
        shown.tabs_before.count,
        tabs.collect(),
        shown.tabs_after.count,
    )
}

#[test]
fn many_tabs_stand_in_the_bar_as_far_as_there_is_room() {
    let mut app = many(9);
    assert_eq!(bar(&app).1.len(), 9, "nobody said how many");
    app.desk.set_tabs_room(3);
    let names = |names: &[&str]| {
        names
            .iter()
            .map(|name| (*name).into())
            .collect::<Vec<String>>()
    };
    assert_eq!(bar(&app), (6, names(&["s7", "s8", "s9*"]), 0));
    // They stay where they are while the current one is among them.
    app.runs("tab.previous");
    assert_eq!(bar(&app), (6, names(&["s7", "s8*", "s9"]), 0));
    app.keys("2<Space>");
    app.runs("tab.1");
    assert_eq!(bar(&app), (0, names(&["s1*", "s2", "s3"]), 6));
    app.runs("tab.previous");
    assert_eq!(bar(&app), (6, names(&["s7", "s8", "s9*"]), 0));

    // One that waits is told, on whichever side it is.
    app.status_of(&mac("2"), Status::Blocked);
    let shown = app.shown();
    assert_eq!(
        (shown.tabs_before.waiting, shown.tabs_after.waiting),
        (true, false)
    );

    // Room for all of them again, also when some are closed.
    app.desk.set_tabs_room(4);
    app.runs("tab.close");
    app.runs("tab.close");
    assert_eq!(bar(&app), (3, names(&["s4", "s5", "s6", "s7*"]), 0));
    app.desk.set_tabs_room(20);
    assert_eq!(bar(&app).1.len(), 7);
    app.desk.set_tabs_room(0);
    assert_eq!(bar(&app), (6, names(&["s7*"]), 0));
}

#[test]
fn only_the_tabs_used_lately_keep_their_terminals() {
    let mut app = many(30);
    let held = |app: &App| -> Vec<usize> {
        let tabs = app.shown().tabs.into_iter().enumerate();
        tabs.filter(|(_, tab)| !tab.held.is_empty())
            .map(|(at, _)| at + 1)
            .collect()
    };
    assert_eq!(held(&app), [23, 24, 25, 26, 27, 28, 29, 30]);
    app.runs("tab.1");
    assert_eq!(held(&app), [1, 24, 25, 26, 27, 28, 29, 30]);
    app.runs("session.last");
    assert_eq!(held(&app), [1, 24, 25, 26, 27, 28, 29, 30]);
}

#[test]
fn shift_h_and_l_go_through_the_tabs_where_nobody_types() {
    let mut app = many(3);
    app.runs("diff.show");
    app.desk.set_text(app.focus(), text(&["one"]));
    app.keys("H");
    assert_eq!(app.views(), ["2*"]);
    app.runs("tab.next");
    app.keys("L");
    assert_eq!(app.views(), ["1*"], "and round again");
    // In the sidebar and the composer's Normal mode too, not beside an agent.
    app.keys("<Space>s");
    app.runs("sidebar.focus");
    app.keys("L");
    assert_eq!(app.views(), ["2*"]);
    app.says(&mac("2"), Typing::Normal);
    app.keys("L");
    assert_eq!(app.views(), ["2*"]);
    app.runs("agent.chat");
    assert_eq!(app.window().part, Part::Composer);
    app.keys("<Esc>L");
    assert!(app.shown().tabs[2].current);
}

#[test]
fn the_sidebar_has_keys_for_what_one_does_with_a_session() {
    let mut app = App::on(mac("2"), Typing::Normal);
    app.runs("sidebar.focus");
    app.keys("ggr");
    assert_eq!(app.shown().prompt.unwrap().text, "miniphant");
    app.keys("<Esc>l");
    assert_eq!(app.views(), ["1*"]);
    app.runs("sidebar.focus");
    app.keys("a");
    assert_eq!(app.picker().title, "New session");
}

#[test]
fn sessions_are_told_apart_wherever_they_stand() {
    let mut app = two();
    let numbers = |app: &App| -> Vec<_> {
        let windows = app.shown().windows.into_iter();
        let heads = windows.map(|window| window.head.unwrap());
        heads
            .map(|head| (head.number.unwrap(), head.name))
            .collect()
    };
    let named = |number: &str, name: &str| (number.to_string(), name.to_string());
    assert_eq!(
        numbers(&app),
        [named("1", "miniphant"), named("2", "shell  dotfiles")]
    );
    // A shell by what runs in it.
    app.session(&mac("2"), |info| {
        info.program = Some("vim".into());
        true
    });
    assert_eq!(numbers(&app)[1], named("2", "vim  dotfiles"));
    let shown = app.shown();
    assert_eq!(shown.status.number.as_deref(), Some("2"));
    let listed = shown.sidebar.listed.iter();
    let listed: Vec<_> = listed.map(|row| (&*row.name, row.on_show)).collect();
    assert_eq!(
        listed,
        [
            ("miniphant", true),
            ("vim  dotfiles", true),
            ("site", false),
            ("train", false)
        ]
    );
    assert_eq!(
        shown.tabs[0].number, None,
        "it is the only one of that title"
    );

    // Two tabs of the same title.
    app.lists("9");
    app.runs("tab.new");
    app.desk.chats.insert(mac("9"), false);
    app.desk.open(mac("9"));
    app.runs("tab.1");
    app.runs("window.top");
    let tabs = app.shown().tabs.into_iter();
    let tabs: Vec<_> = tabs.map(|tab| (tab.number, tab.title)).collect();
    let one = |number: &str| (Some(number.to_string()), "miniphant".to_string());
    assert_eq!(tabs, [one("1"), one("9")]);
}
