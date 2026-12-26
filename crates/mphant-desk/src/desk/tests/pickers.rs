//! New sessions, and finding things.

use super::*;

fn start(app: &App) -> (String, String, Option<String>, WindowId) {
    match &app.effects[..] {
        [
            Effect::Start {
                window,
                machine,
                cwd,
                harness,
                ..
            },
        ] => (machine.clone(), cwd.clone(), harness.clone(), *window),
        other => panic!("nothing was started: {other:?}"),
    }
}

/// The folders listed, name and place put together again.
fn folders(app: &App) -> Vec<String> {
    let whole = |row: PickerRow| match row.detail.split(" · ").next() {
        Some(place) if place.starts_with(['~', '/']) => format!("{place}/{}", row.text),
        _ => row.text,
    };
    app.picker().rows.into_iter().map(whole).collect()
}

/// The picker for a new agent, opened from session `1`.
fn new_agent() -> App {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("<Space>an");
    app
}

fn lists(app: &mut App, path: &str, folders: &[&str]) {
    let folders = folders.iter().map(|folder| (*folder).into()).collect();
    app.desk.set_folders("m1", path, folders);
}

#[test]
fn an_empty_query_offers_this_folder_and_then_the_known_ones() {
    let mut app = new_agent();
    let picker = app.picker();
    assert_eq!((picker.lead.as_str(), picker.query.as_str()), ("omp", ""));
    assert_eq!(
        folders(&app),
        ["~/repo/miniphant", "~/repo/site", "~/書類/議事録"]
    );
    assert_eq!(picker.rows[0].detail, "~/repo · here");
    app.keys("<CR>");
    let expected = ("m1", "/Users/me/repo/miniphant", Some("omp"));
    let (machine, cwd, harness, window) = start(&app);
    assert_eq!(
        (machine.as_str(), cwd.as_str(), harness.as_deref()),
        expected
    );
    assert_eq!(window, 1);
    assert!(matches!(app.effects[0], Effect::Start { vim: true, .. }));
}

#[test]
fn a_word_finds_a_known_folder() {
    let mut app = new_agent();
    app.types("site");
    assert_eq!(folders(&app), ["~/repo/site"]);
    assert_eq!(app.picker().rows[0].matched, [0, 1, 2, 3]);
    app.types("議事");
    assert_eq!(folders(&app), ["~/書類/議事録"]);
    app.types("nothing like it");
    assert_eq!(folders(&app), Vec::<String>::new());
    assert_eq!(app.keys("<CR>"), []);
    assert_eq!(app.mode(), Mode::Pick);
}

#[test]
fn a_first_word_changes_the_agent_and_is_remembered() {
    let mut app = new_agent();
    app.types("cl");
    assert_eq!(app.picker().lead, "omp");
    app.types("cl ");
    let picker = app.picker();
    assert_eq!(
        (picker.lead.as_str(), picker.query.as_str()),
        ("Claude Code", "")
    );
    // Both `claude` and `codex` begin so.
    app.types("c ");
    assert_eq!(app.picker().query, "c ");
    app.types("cod site");
    let picker = app.picker();
    assert_eq!(
        (picker.lead.as_str(), picker.query.as_str()),
        ("Codex", "site")
    );
    app.keys("<CR>");
    assert_eq!(start(&app).2.as_deref(), Some("codex"));
    app.desk.opened(1, mac("9"));

    let mut app = App::from(Desk::new(Some(&app.desk.save())));
    app.runs("agent.new");
    assert_eq!(app.picker().lead, "Codex");
}

#[test]
fn backspace_in_the_empty_field_brings_the_usual_agent_back() {
    let mut app = new_agent();
    app.types("cl ");
    app.keys("<BS>");
    assert_eq!(app.picker().lead, "omp");
    app.keys("<BS>");
    assert_eq!(app.got(), "field: <BS>");
}

#[test]
fn a_name_and_a_colon_change_the_machine() {
    let mut app = new_agent();
    app.types("lab:");
    let picker = app.picker();
    assert_eq!(
        (picker.title.as_str(), picker.query.as_str()),
        ("New session on lab", "")
    );
    assert!(picker.busy, "it has not told its folders yet");
    app.desk.set_start_options(
        "m2",
        StartOptions {
            home: "/home/me".into(),
            harnesses: vec![Harness {
                name: "codex".into(),
                title: "Codex".into(),
            }],
            folders: vec![Folder {
                path: "/home/me/train".into(),
                used_at: None,
            }],
        },
    );
    assert_eq!(app.picker().lead, "Codex");
    assert_eq!(folders(&app), ["~/train"]);
    app.keys("<CR>");
    let (machine, cwd, harness, _) = start(&app);
    assert_eq!((machine.as_str(), cwd.as_str()), ("m2", "/home/me/train"));
    assert_eq!(harness.as_deref(), Some("codex"));
}

#[test]
fn a_machine_that_is_away_is_not_offered() {
    let mut app = new_agent();
    let mut away = machines();
    away[1].connected = false;
    app.machines(away.clone());
    app.types("lab:");
    assert_eq!(app.picker().query, "lab:");
    app.keys("<Esc>");
    away[0].connected = false;
    app.machines(away);
    app.keys("<Space>an");
    assert_eq!(app.mode(), Mode::Normal);
    assert!(app.message().starts_with("No machine is connected"));
}

#[test]
fn nothing_starts_where_no_agent_is_installed() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.desk.set_start_options(
        "m1",
        StartOptions {
            harnesses: Vec::new(),
            ..options()
        },
    );
    assert_eq!(app.keys("<Space>an<CR>"), []);
    assert_eq!(app.message(), "There is no agent on mac");
}

#[test]
fn a_path_is_completed_one_folder_at_a_time() {
    let mut app = new_agent();
    let ask = |path: &str| Effect::ListFolders {
        machine: "m1".into(),
        path: path.into(),
    };
    assert_eq!(app.types("~/"), [ask("/Users/me")]);
    assert!(app.picker().busy);
    lists(
        &mut app,
        "/Users/me",
        &["Documents", "Downloads", "repo", "書類"],
    );
    // First the folder itself; then what leads to folders one works in.
    assert_eq!(
        folders(&app),
        ["~", "~/repo", "~/書類", "~/Documents", "~/Downloads"]
    );
    assert_eq!(app.picker().ghost, "repo/");

    app.types("~/do");
    assert_eq!(app.effects, [], "it is known already");
    assert_eq!(folders(&app)[..2], ["~/Documents", "~/Downloads"]);
    assert_eq!(app.picker().ghost, "cuments/");
    app.keys("<C-n>");
    assert_eq!(app.picker().ghost, "wnloads/");
    assert_eq!(app.keys("<C-p><Tab>"), [ask("/Users/me/Documents")]);
    assert_eq!(app.picker().query, "~/Documents/");
    // The native field tells what it was given.
    assert_eq!(app.types("~/Documents/"), []);

    lists(&mut app, "/Users/me/Documents", &["papers"]);
    app.keys("<Tab>");
    assert_eq!(app.picker().query, "~/Documents/papers/");
    app.keys("<C-w>");
    assert_eq!(app.picker().query, "~/Documents/");
    app.keys("<C-w>");
    assert_eq!(app.picker().query, "~/");
    app.types("~/Documents/");
    app.keys("<CR>");
    assert_eq!(start(&app).1, "/Users/me/Documents");
}

#[test]
fn a_folder_that_is_not_listed_can_still_be_opened() {
    let mut app = new_agent();
    app.types("~/.config");
    lists(&mut app, "/Users/me", &["repo"]);
    assert_eq!(folders(&app), ["~/.config"]);
    app.keys("<CR>");
    assert_eq!(start(&app).1, "/Users/me/.config");

    // `..` is meant from the folder of the session.
    let mut app = new_agent();
    app.types("../other");
    app.keys("<CR>");
    assert_eq!(start(&app).1, "/Users/me/repo/other");
}

#[test]
fn a_known_folder_can_be_looked_into() {
    let mut app = new_agent();
    app.types("site");
    app.keys("<Tab>");
    assert_eq!(app.picker().query, "~/repo/site/");
}

#[test]
fn a_path_typed_before_the_machine_told_its_home_still_counts() {
    let mut app = App::new();
    app.desk.start_options.clear();
    app.runs("agent.new");
    assert_eq!(
        app.types("~/re"),
        [Effect::ListFolders {
            machine: "m1".into(),
            path: "~".into()
        }]
    );
    app.desk.set_start_options("m1", options());
    lists(&mut app, "~", &["repo"]);
    assert_eq!(folders(&app), ["~/repo"]);
    assert_eq!(app.picker().lead, "omp");
}

#[test]
fn where_it_opens_is_chosen_with_the_key() {
    for (key, views) in [
        ("<CR>", vec!["starting*"]),
        ("<C-v>", vec!["1", "starting*"]),
        ("<C-x>", vec!["1", "starting*"]),
        ("<C-t>", vec!["starting*"]),
    ] {
        let mut app = new_agent();
        app.keys(key);
        assert_eq!(app.views(), views, "{key}");
        let shown = app.shown();
        assert_eq!(shown.tabs.len(), if key == "<C-t>" { 2 } else { 1 });
        if views.len() == 2 {
            let upright = shown.dividers[0].upright;
            assert_eq!(upright, key == "<C-v>");
        }
    }
}

#[test]
fn the_picker_is_left_with_nothing_done() {
    let mut app = new_agent();
    app.keys("a");
    assert_eq!(app.got(), "field: a");
    assert_eq!(app.keys("<Down><Down><Up><Esc>"), []);
    assert_eq!(app.views(), ["1*"]);
    assert_eq!(app.mode(), Mode::Normal);
}

#[test]
fn no_room_for_another_window_is_said() {
    let mut app = new_agent();
    app.desk.set_area(200.0, 600.0, 10.0, 20.0);
    assert_eq!(app.keys("<C-v>"), []);
    assert_eq!(app.message(), "There is no room for another window");
    assert_eq!(app.views(), ["1*"]);
}

#[test]
fn sessions_that_wait_come_first() {
    let mut app = App::on(lab("7"), Typing::Normal);
    app.desk.open(mac("1"));
    app.says(&mac("1"), Typing::Normal);
    app.keys("<Space>fb");
    assert_eq!(
        app.rows(),
        [
            "claude  site",
            "codex  train",
            "shell  dotfiles",
            "omp  miniphant"
        ]
    );
    assert_eq!(app.picker().rows[0].status, Some(Status::Blocked));
    assert_eq!(app.picker().rows[0].detail, "~/repo/site  mac");
    app.types("dot");
    app.keys("<CR>");
    assert_eq!(app.views(), ["2*"]);
}

#[test]
fn a_session_that_begins_to_wait_moves_up_under_the_cursor() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("<Space>fb<C-n>");
    let chosen = |app: &App| {
        let picker = app.picker();
        picker.rows[picker.chosen as usize].text.clone()
    };
    let before = chosen(&app);
    app.session(&lab("7"), |info| {
        info.status = Status::Blocked;
        true
    });
    assert_eq!(app.rows()[..2], ["claude  site", "codex  train"]);
    assert_eq!(chosen(&app), before);
}

#[test]
fn files_are_looked_for_after_a_pause() {
    let mut app = App::on(mac("1"), Typing::Normal);
    let find = |ask, query: &str, text| Effect::Find {
        ask,
        session: mac("1"),
        text,
        query: query.into(),
    };
    assert_eq!(app.keys("<Space>ff"), [find(1, "", false)]);
    assert_eq!(app.types("m"), []);
    assert_eq!(app.types("ma"), []);
    assert_eq!(app.waits(), [find(2, "ma", false)]);
    let found = |path: &str| Found {
        path: path.into(),
        line: None,
        text: String::new(),
    };
    app.desk.set_found(1, vec![found("README.md")]);
    assert_eq!(
        app.rows(),
        Vec::<String>::new(),
        "that was the query before"
    );
    assert!(app.picker().busy);
    app.desk
        .set_found(2, vec![found("src/main.rs"), found("Makefile")]);
    assert_eq!(app.rows(), ["main.rs", "Makefile"]);
    assert_eq!(app.picker().title, "Find a file in miniphant");
    assert_eq!(app.picker().rows[0].detail, "src");
    assert_eq!(app.picker().rows[0].matched, [0, 1]);
    assert!(!app.picker().busy);
    app.keys("<C-n><CR>");
    assert_eq!(app.views(), ["file Makefile*"]);
    let load = Effect::Load {
        window: 1,
        view: View::File {
            session: mac("1"),
            path: "Makefile".into(),
        },
    };
    assert_eq!(app.effects, [load]);
}

#[test]
fn text_in_files_opens_at_its_line() {
    let mut app = App::on(mac("1"), Typing::Normal);
    assert_eq!(app.keys("<Space>fg"), []);
    assert_eq!(app.wait_ms, None, "nothing contains nothing");
    app.types("会話");
    app.waits();
    app.desk.set_found(
        2,
        vec![Found {
            path: "docs/a.md".into(),
            line: Some(3),
            text: "  新しい会話を始める".into(),
        }],
    );
    let row = PickerRow {
        group: String::new(),
        text: "新しい会話を始める".into(),
        detail: "docs/a.md:3".into(),
        matched: vec![3, 4],
        status: None,
        icon: Some("file-text".into()),
    };
    assert_eq!(app.picker().rows, [row]);
    app.keys("<C-v>");
    app.desk.set_text(
        app.focus(),
        text(&["# A", "", "  新しい会話を始める", "end"]),
    );
    assert_eq!(app.views(), ["1", "file docs/a.md*"]);
    assert_eq!(app.at(), (2, 0));
}

#[test]
fn an_answer_to_a_picker_that_is_closed_changes_nothing() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("<Space>ff<Esc><Space>fb");
    app.desk.set_found(
        1,
        vec![Found {
            path: "x".into(),
            line: None,
            text: "".into(),
        }],
    );
    assert_eq!(app.rows().len(), 4);
}

#[test]
fn the_palette_runs_commands_and_teaches_their_keys() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("<Space>fc");
    app.types("split right");
    let row = &app.picker().rows[0];
    assert_eq!(
        (row.text.as_str(), row.detail.as_str()),
        ("Split right", "^w v")
    );
    app.keys("<CR>");
    assert_eq!(app.views(), ["1", "empty*"]);
    // By its name too, whatever the language.
    app.desk.set_japanese(true);
    app.runs("help.commands");
    app.types("window.close");
    assert_eq!(app.rows()[0], "ウィンドウを閉じる");
    app.types("閉じる");
    assert!(app.rows().contains(&"タブを閉じる".to_string()));
}

#[test]
fn a_row_can_be_clicked() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("<Space>fb");
    app.clicks(Click::Pick { index: 99 });
    assert_eq!(app.mode(), Mode::Pick);
    app.clicks(Click::Pick { index: 0 });
    assert_eq!(app.views(), ["3*"]);
}

#[test]
fn files_need_a_session() {
    let mut app = App::new();
    assert_eq!(app.keys("<Space>ff"), []);
    assert_eq!(app.message(), "There is no session here");
}
