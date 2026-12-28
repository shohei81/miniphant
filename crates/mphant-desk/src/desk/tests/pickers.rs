//! New sessions, and finding things.

use super::*;
use crate::StripPart;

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
    let folder = |name: &&str| ListedFolder {
        name: (*name).into(),
        repo: false,
    };
    let folders = folders.iter().map(folder).collect();
    app.desk.set_folders("m1", path, folders);
}

#[test]
fn an_empty_query_offers_this_folder_and_then_the_known_ones() {
    let mut app = new_agent();
    let picker = app.picker();
    assert_eq!(picker.query, "");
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
fn a_machine_that_is_away_is_listed_as_that() {
    let mut app = new_agent();
    let mut away = machines();
    away[1].connected = false;
    app.machines(away.clone());
    app.clicks(Click::Strip {
        part: StripPart::Machine,
    });
    let rows = app.picker().rows.into_iter();
    let rows: Vec<_> = rows.map(|row| (row.text, row.detail, row.quiet)).collect();
    let row = |name: &str, detail: &str, quiet| (name.to_string(), detail.to_string(), quiet);
    assert_eq!(
        rows,
        [row("mac", "", false), row("lab", "not connected", true)]
    );
    // It can be chosen, and is reached for.
    app.keys("<C-n><CR>");
    let reconnects = Effect::Reconnect {
        machine: "m2".into(),
    };
    assert_eq!(app.effects, [reconnects]);
    assert_eq!(app.picker().rows[1].text, "Start on mac instead");
    app.keys("<Esc><Esc>");
    away[0].connected = false;
    app.machines(away);
    let reconnects = Effect::Reconnect {
        machine: "m1".into(),
    };
    assert_eq!(app.keys("<Space>an"), [reconnects]);
    assert_eq!(app.mode(), Mode::Normal);
    assert_eq!(app.message(), "“New session” waits for mac. esc drops it");
    app.machines(machines());
    assert_eq!(app.mode(), Mode::Pick, "what was wanted is done");
    app.keys("<Esc>");

    // One that waits for the user says what for, and is left alone.
    let mut needs = machines();
    for machine in &mut needs {
        machine.connected = false;
        machine.needs = Some("Sign in to mac?".into());
    }
    app.machines(needs);
    assert_eq!(app.keys("<Space>an"), []);
    assert_eq!(app.message(), "Sign in to mac?");

    // Without any, the first is added.
    let mut app = App::new();
    app.machines(Vec::new());
    assert_eq!(app.keys("<Space>an"), [Effect::FindMachines]);
    assert_eq!(app.picker().title, "Add a machine");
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
    assert_eq!(
        app.message(),
        "Install an agent on mac first: the settings list them"
    );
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

/// The picker for a new agent on a machine that finds folders itself.
fn new_agent_there() -> App {
    let mut app = App::on(mac("1"), Typing::Normal);
    let mut machines = machines();
    machines[0].protocol = 23;
    app.machines(machines);
    app.keys("<Space>an");
    app
}

fn finds(app: &mut App, query: &str) -> u32 {
    let effects = app.types(query).to_vec();
    let [
        Effect::FindFolders {
            ask,
            machine,
            query: asked,
        },
    ] = &effects[..]
    else {
        panic!("{effects:?}");
    };
    assert_eq!((machine.as_str(), asked.as_str()), ("m1", query.trim()));
    *ask
}

fn found(paths: &[&str], more: bool, closed: &[&str]) -> Option<FoundFolders> {
    let folder = |path: &&str| Folder {
        path: (*path).into(),
        used_at: None,
        repo: true,
    };
    Some(FoundFolders {
        folders: paths.iter().map(folder).collect(),
        more,
        closed: closed.iter().map(|path| (*path).into()).collect(),
    })
}

#[test]
fn a_machine_finds_folders_that_nothing_knew() {
    let mut app = new_agent_there();
    let old = finds(&mut app, "sho");
    let ask = finds(&mut app, "shop");
    assert!(app.picker().busy && app.picker().footnote.is_empty());
    app.desk
        .set_found_folders(old, found(&["/Users/me/shoe"], false, &[]));
    assert_eq!(folders(&app), [""; 0], "its query is gone");

    let response = app
        .desk
        .set_found_folders(ask, found(&["/Users/me/shop"], true, &[]));
    app.take(response);
    assert_eq!(folders(&app), ["~/shop"]);
    assert!(app.picker().busy);
    // It looks on, and is asked again.
    app.waits();
    let [Effect::FindFolders { ask, .. }] = app.effects[..] else {
        panic!("{:?}", app.effects);
    };
    let all = ["/Users/me/shop", "/Users/me/old/shop-2"];
    app.desk.set_found_folders(ask, found(&all, false, &[]));
    assert_eq!(folders(&app), ["~/shop", "~/old/shop-2"]);
    assert!(!app.picker().busy);
    app.keys("<CR>");
    assert_eq!(start(&app).1, "/Users/me/shop");
}

#[test]
fn a_capital_finds_small_letters_too() {
    let mut app = new_agent_there();
    let ask = finds(&mut app, "Shop");
    app.desk
        .set_found_folders(ask, found(&["/Users/me/shop"], false, &[]));
    assert_eq!(folders(&app), ["~/shop"]);
    finds(&mut app, "Site");
    assert_eq!(folders(&app)[0], "~/repo/site");
}

#[test]
fn a_name_goes_before_letters_somewhere() {
    let mut app = new_agent_there();
    let ask = finds(&mut app, "ite");
    app.desk.set_found_folders(
        ask,
        found(&["/Users/me/item", "/Users/me/repo/site"], false, &[]),
    );
    assert_eq!(folders(&app), ["~/repo/site", "~/item"], "each once");
    let ask = finds(&mut app, "mp");
    app.desk
        .set_found_folders(ask, found(&["/Users/me/mpeg"], false, &[]));
    assert_eq!(folders(&app), ["~/mpeg", "~/repo/miniphant"]);
}

#[test]
fn where_nothing_is_called_so_it_says_what_to_do() {
    let mut app = new_agent_there();
    let ask = finds(&mut app, "zebra");
    app.desk.set_found_folders(ask, found(&[], false, &[]));
    assert_eq!(
        app.picker().footnote,
        "Type a path such as ~/code/ to look into a folder, or make the folder first."
    );
    let ask = finds(&mut app, "zebras");
    let closed = ["/Users/me/Desktop", "/Users/me/Documents"];
    app.desk.set_found_folders(ask, found(&[], false, &closed));
    assert_eq!(
        app.picker().footnote,
        "Not searched, as macOS asks you first: ~/Desktop, ~/Documents. Type ~/Desktop/ to look there, or make the folder first."
    );
    app.types("site");
    let last = app.desk.asks;
    app.desk.set_found_folders(last, None);
    assert_eq!(app.picker().footnote, "");

    // One that is too old for that is not asked.
    let mut app = new_agent();
    assert_eq!(app.types("zebra"), []);
    assert!(!app.picker().busy && app.picker().footnote.contains("make the folder"));
}

#[test]
fn a_known_folder_can_be_looked_into() {
    let mut app = new_agent();
    app.types("site");
    app.keys("<Tab>");
    assert_eq!(app.picker().query, "~/repo/site/");
}

fn ask_home() -> Effect {
    Effect::ListFolders {
        machine: "m1".into(),
        path: "~".into(),
    }
}

#[test]
fn the_first_start_lists_the_home_folder() {
    let first = || StartOptions {
        folders: Vec::new(),
        ..options()
    };
    // Whether the machine has told by then or tells afterwards.
    for is_told in [true, false] {
        let mut app = App::new();
        app.desk.start_options.clear();
        if is_told {
            app.desk.set_start_options("m1", first());
        }
        assert_eq!(app.runs("agent.new").len(), 1);
        app.desk.set_start_options("m1", first());
        lists(&mut app, "~", &["repo", "Documents"]);
        assert_eq!(app.picker().query, "");
        let mut shown = folders(&app);
        shown[1..].sort();
        assert_eq!(shown, ["~", "~/Documents", "~/repo"]);
        app.keys("<C-n><CR>");
        assert!(matches!(app.effects[..], [Effect::Start { .. }]));
    }
}

#[test]
fn a_path_typed_before_the_machine_told_its_home_still_counts() {
    let mut app = App::new();
    app.desk.start_options.clear();
    assert_eq!(app.runs("agent.new"), [ask_home()]);
    assert_eq!(app.types("~/re"), []);
    app.desk.set_start_options("m1", options());
    lists(&mut app, "~", &["repo"]);
    assert_eq!(folders(&app), ["~/repo"]);
    assert_eq!(app.picker().strip[0].text, "omp");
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
    assert_eq!(app.message(), "Two of them need more room: ␣⇥⇥ opens a tab");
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
        text: "新しい会話を始める".into(),
        detail: "docs/a.md:3".into(),
        matched: vec![3, 4],
        icon: Some("file-text".into()),
        ..PickerRow::default()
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
        (row.text.as_str(), row.keys.as_str()),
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
    assert_eq!(app.message(), "Choose a session first: ␣fb");
    // A click on that does it.
    let said = app.shown().status.message.unwrap();
    app.runs(&said.command);
    assert_eq!(app.picker().title, "Sessions");
    assert_eq!(app.message(), "");
}
