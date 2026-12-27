//! The overview of all sessions.

use std::time::Duration;

use unicode_width::UnicodeWidthStr;

use super::*;
use crate::{Changes, ContextUse, Paint, Question, QuestionKind};

/// Opened over session `1`.
fn overview() -> App {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("<Space>ao");
    app
}

fn lines(app: &App) -> Vec<String> {
    let lines = app.desk.lines(app.focus(), 0, 1000);
    lines.into_iter().map(|line| line.text).collect()
}

/// The names under each heading, `*` at the one with the cursor.
fn groups(app: &App) -> String {
    let at = app.at().0 as usize;
    let mut groups = Vec::new();
    for (number, line) in lines(app).iter().enumerate() {
        if line.is_empty() {
            groups.push("|".into());
        } else if app.desk.lines(app.focus(), number as u32, 1)[0].kind != LineKind::Heading {
            let star = if number == at { "*" } else { "" };
            groups.push(format!("{}{star}", line.split(' ').next().unwrap()));
        } else {
            groups.push(line.split("  ").next().unwrap().to_string() + ":");
        }
    }
    groups.join(" ")
}

/// The app's timer comes, and the overview is written.
fn rests(app: &mut App) {
    assert!(
        app.wait_ms.is_some_and(|wait| wait <= 500),
        "{:?}",
        app.wait_ms
    );
    app.waits();
}

#[test]
fn sessions_stand_in_groups_by_what_they_do() {
    let mut app = overview();
    assert_eq!(app.views(), ["overview*"]);
    assert_eq!(
        groups(&app),
        "g1: site | g2: train | g5: miniphant* dotfiles",
        "the cursor is on the session one comes from"
    );
    assert_eq!(app.effects, [], "the app loads nothing for it");
    app.status_of(&mac("2"), Status::Done);
    rests(&mut app);
    assert_eq!(
        groups(&app),
        "g1: site | g2: train | g4: dotfiles | g5: miniphant*"
    );
    app.keys("]]k");
    assert_eq!(app.shown().sidebar.cursor, None, "a heading is no session");
    app.keys("q");
    assert_eq!(app.views(), ["1*"]);
}

#[test]
fn a_session_with_subagents_at_work_is_told_apart() {
    let mut app = overview();
    app.session(&lab("7"), |info| {
        info.subagents = 3;
        true
    });
    app.session(&mac("3"), |info| {
        info.subagents = 1;
        true
    });
    rests(&mut app);
    assert_eq!(
        groups(&app),
        "g1: site | g3: train | g5: miniphant* dotfiles"
    );
    let text = lines(&app);
    assert!(text[1].contains("  1 subagent"), "it waits all the same");
    assert!(text[4].ends_with("  3 subagents"), "{}", text[4]);
}

#[test]
fn enter_goes_to_the_session_and_the_overview_stays_the_one_that_is_there() {
    let mut app = overview();
    app.keys("ggj<CR>");
    assert_eq!(app.views(), ["3*"], "in its place");
    app.runs("window.vsplit");
    app.runs("session.overview");
    assert_eq!(app.views(), ["3", "overview*"]);
    app.keys("gg");
    app.runs("tab.new");
    app.runs("session.overview");
    assert_eq!(app.views(), ["3", "overview*"], "in the other tab");
    assert_eq!(app.at().0, 0, "as it was left");
    app.keys("jl");
    assert_eq!(
        app.views(),
        ["3*", "overview"],
        "where the session is shown"
    );
    app.runs("session.overview");
    app.keys("ggjjjj<C-t>");
    assert_eq!(app.views(), ["7*"]);
}

#[test]
fn a_group_is_listed_alone() {
    let mut app = overview();
    app.keys("g5");
    assert_eq!(groups(&app), "g5: miniphant* dotfiles");
    assert_eq!(app.shown().status.detail, "At rest");
    app.keys("g1");
    assert_eq!(groups(&app), "g1: site*");
    app.keys("g1");
    assert_eq!(
        groups(&app),
        "g1: site* | g2: train | g5: miniphant dotfiles"
    );
    app.keys("g4");
    assert_eq!(lines(&app), ["g4  Finished  0"]);
    app.keys("<Esc>");
    assert_eq!(app.shown().status.detail, "");
    for only in ["g1: site*", "g2: train*", "g5: miniphant* dotfiles"] {
        app.keys("f");
        assert_eq!(groups(&app), only);
    }
    app.keys("f");
    assert_eq!(
        groups(&app),
        "g1: site | g2: train | g5: miniphant* dotfiles"
    );
    app.keys("g1q");
    app.runs("session.overview");
    assert_eq!(app.shown().status.detail, "", "opened anew it has all");
    // A number that belongs to a key is one still.
    app.keys("ggy3j");
    assert_eq!(app.copied().lines().count(), 4);
}

#[test]
fn the_cursor_stays_on_its_session_while_rows_move() {
    let mut app = overview();
    app.status_of(&mac("1"), Status::Working);
    rests(&mut app);
    assert_eq!(
        groups(&app),
        "g1: site | g2: miniphant* train | g5: dotfiles"
    );
    // One that ends leaves its place to the next at once.
    app.session(&mac("1"), |_| false);
    assert_eq!(groups(&app), "g1: site | g2: train* | g5: dotfiles");
    app.session(&lab("7"), |_| false);
    assert_eq!(groups(&app), "g1: site | g5: dotfiles*");
    app.session(&mac("2"), |_| false);
    assert_eq!(groups(&app), "g1: site*");
    app.session(&mac("3"), |_| false);
    assert_eq!(lines(&app), ["Start a session"]);
    app.keys("<CR>");
    assert_eq!(app.picker().title, "New session");
}

/// Forty sessions at rest on `mac`, and an overview of ten lines.
fn long() -> App {
    let mut app = overview();
    let mut machines = machines();
    let info = machines[0].sessions[0].clone();
    machines[0].sessions = (1..=40)
        .map(|id| SessionInfo {
            id: id.to_string(),
            name: format!("s{id}"),
            ..info.clone()
        })
        .collect();
    machines.truncate(1);
    app.machines(machines);
    app.desk.set_view(app.focus(), 0, 10);
    app
}

#[test]
fn what_is_on_show_does_not_move_under_the_wheel() {
    let mut app = long();
    app.desk.set_view(app.focus(), 20, 10);
    let on = app.shown().sidebar.cursor;
    assert_eq!(on, Some(mac("23")), "the wheel took the cursor along");
    app.status_of(&mac("23"), Status::Blocked);
    rests(&mut app);
    assert_eq!(app.window().top, 20);
    assert!((20..30).contains(&app.at().0));
    // Where the user has put it the text follows.
    app.keys("jjj");
    let on = app.shown().sidebar.cursor.unwrap();
    app.status_of(&on, Status::Blocked);
    rests(&mut app);
    assert_eq!(app.shown().sidebar.cursor, Some(on));
    assert!(app.window().top <= app.at().0);
}

#[test]
fn it_changes_twice_a_second_at_most_and_only_on_show() {
    let mut app = overview();
    let before = lines(&app);
    for name in ["a", "b", "c"] {
        app.session(&lab("7"), |info| {
            info.name = name.into();
            true
        });
        assert_eq!(lines(&app), before);
    }
    rests(&mut app);
    assert!(groups(&app).contains("g2: c "), "{}", groups(&app));
    assert!(app.wait_ms.unwrap() > 20_000, "then it waits for the ages");
    app.runs("tab.new");
    app.status_of(&lab("7"), Status::Done);
    assert_eq!(app.wait_ms, None, "nothing wakes the app for it");
    Instant::pass(Duration::from_millis(510));
    app.runs("tab.previous");
    assert!(groups(&app).contains("g4: c"), "{}", groups(&app));
}

#[test]
fn a_selection_and_a_search_hold_it_still() {
    let mut app = overview();
    app.keys("ggV");
    app.session(&mac("3"), |info| {
        info.status = Status::Done;
        true
    });
    assert_eq!(app.wait_ms, None);
    app.keys("jy");
    assert_eq!(app.copied().lines().count(), 2);
    rests(&mut app);
    assert!(groups(&app).starts_with("g2: train"));
    app.keys("/");
    app.types("dot");
    assert_eq!(app.shown().sidebar.cursor, Some(mac("2")));
    app.status_of(&mac("2"), Status::Blocked);
    app.keys("<CR>");
    rests(&mut app);
    assert_eq!(app.shown().sidebar.cursor, Some(mac("2")));
    assert!(groups(&app).starts_with("g1: dotfiles*"));
}

#[test]
fn commands_are_about_the_session_under_the_cursor() {
    let mut app = overview();
    app.keys("gg");
    app.keys("x");
    assert_eq!(app.message(), "Choose a session first: ␣fb");
    let pin = |session, on| Effect::Pin { session, on };
    assert_eq!(app.keys("jp"), [pin(mac("3"), true)]);
    assert_eq!(app.keys("<Space>aP"), [pin(mac("3"), true)]);
    app.keys("<Space>ar");
    app.types("shop");
    let name = Some("shop".to_string());
    let session = mac("3");
    assert_eq!(app.keys("<CR>"), [Effect::Rename { session, name }]);
    assert_eq!(app.keys("x"), [Effect::Close(mac("3"))]);
    // The cursor has gone on to the next one.
    assert_eq!(app.keys("x"), []);
    assert_eq!(
        app.message(),
        "codex  train on lab is still working. The same again ends it, or :bd!"
    );
    assert_eq!(app.keys("x"), [Effect::Close(lab("7"))]);
    app.keys("i");
    assert_eq!(app.views(), ["overview*"], "nobody reads what is typed");
}

#[test]
fn a_row_says_what_there_is_to_know() {
    let mut app = overview();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let now = now.unwrap().as_secs();
    app.session(&mac("3"), |info| {
        info.branch = Some("main".into());
        info.active_at = Some(now - 5 * 60 - 20);
        info.title = Some("Fix the build".into());
        info.changes = Some(Changes {
            files: 2,
            added: 120,
            removed: 3,
        });
        true
    });
    rests(&mut app);
    let row = |app: &App| app.desk.lines(app.focus(), 1, 1).remove(0);
    let line = row(&app);
    let words: Vec<_> = line.text.split_whitespace().collect();
    let all = "site 3 claude mac main +120 −3 5m Fix the build";
    assert_eq!(words.join(" "), all);
    assert_eq!(line.icon.as_deref(), Some("agent-claude"));
    assert!(line.spans.iter().any(|span| span.paint == Paint::Added));
    let question = Question {
        kind: QuestionKind::Approval,
        title: Some("Bash command".into()),
        code: Some("cargo test".into()),
        seen: "q".into(),
        ..Question::default()
    };
    app.desk.set_question(&mac("3"), Some(question));
    assert!(row(&app).text.ends_with("5m  Bash command: cargo test"));
}

#[test]
fn a_machine_that_is_away_stands_last() {
    let mut app = overview();
    let mut machines = machines();
    machines[1].connected = false;
    app.machines(machines);
    rests(&mut app);
    let text = lines(&app);
    assert_eq!(text[text.len() - 2], "Reconnecting to lab  1");
    assert!(text[text.len() - 1].starts_with("train"));
    app.keys("g2");
    assert_eq!(
        lines(&app),
        ["g2  Working  0"],
        "nobody knows whether it works"
    );
}

#[test]
fn columns_line_up_and_leave_where_it_is_narrow() {
    let mut app = overview();
    app.session(&mac("1"), |info| {
        info.name = "議事録の整理".into();
        info.title = Some("議事録を整理して、決まったことを一覧にする".into());
        info.branch = Some("feature/議事録".into());
        true
    });
    app.session(&mac("2"), |info| {
        info.title = Some("a shell with a title that goes on for longer than the line".into());
        info.branch = Some("main".into());
        true
    });
    rests(&mut app);
    // The cell where a word of each row begins.
    let cell = |line: &str, word: &str| line.find(word).map(|at| line[..at].width());
    let at = |app: &App, name: &str| {
        let mut lines = lines(app).into_iter();
        lines.find(|line| line.starts_with(name)).unwrap()
    };
    let (one, two) = (at(&app, "議事録の整理"), at(&app, "dotfiles"));
    for (first, second) in [
        ("omp", "shell"),
        ("mac", "mac"),
        ("feature", "main"),
        ("議事録を", "a shell"),
    ] {
        assert_eq!(cell(&one, first), cell(&two, second), "{one}\n{two}");
    }
    for (width, has) in [
        (800.0, ["omp", "mac", "feature"].as_slice()),
        (680.0, &["mac", "feature"]),
        (560.0, &["mac"]),
        (420.0, &[]),
        (160.0, &[]),
    ] {
        app.desk.set_area(width, 600.0, 10.0, 20.0);
        for line in lines(&app) {
            assert!(
                line.width() <= (width as usize - 32) / 10,
                "{width}: {line}"
            );
        }
        let line = at(&app, "議事録");
        for word in ["omp", "mac", "feature"] {
            assert_eq!(line.contains(word), has.contains(&word), "{width}: {line}");
        }
        assert!(
            width < 200.0 || line.contains("議事録を"),
            "{width}: {line}"
        );
    }
    app.desk.set_area(1001.0, 601.0, 10.0, 20.0);
    app.desk.set_japanese(true);
    assert!(lines(&app).contains(&"g1  あなたを待っています  1".to_string()));
}

#[test]
fn it_says_how_full_the_contexts_are_where_there_is_room() {
    let mut app = overview();
    for (id, tokens, percent) in [("1", 84_000, Some(42)), ("3", 1_240_000, None)] {
        app.session(&mac(id), |info| {
            info.context = Some(ContextUse {
                tokens,
                percent,
                ..ContextUse::default()
            });
            true
        });
    }
    rests(&mut app);
    let told = |app: &App| {
        let text = lines(app).join("\n");
        (text.contains("  42 %"), text.contains("  1.2M"))
    };
    assert_eq!(told(&app), (true, true));
    app.desk.set_area(420.0, 600.0, 10.0, 20.0);
    assert_eq!(told(&app), (false, false));
}

#[test]
fn a_restored_overview_is_written_by_the_desk() {
    let app = overview();
    let app = App::from(Desk::new(Some(&app.desk.save())));
    assert_eq!(app.views(), ["overview*"]);
    assert_eq!(
        groups(&app),
        "g1: site* | g2: train | g5: miniphant dotfiles"
    );
}
