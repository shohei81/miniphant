//! Sessions in working trees of their own.

use super::*;
use crate::{NewWorktree, Scroll, Sheet, SheetAction, StripItem};

/// `~/repo/site` is known to be a repository. The session here, `1`, works in
/// a folder of which nothing is said.
fn panel() -> App {
    let mut app = App::on(mac("1"), Typing::Normal);
    let mut options = options();
    options.folders[0].repo = true;
    app.desk.set_start_options("m1", options);
    app.keys("<Space>an");
    app
}

/// Whether it gets a tree, and what is said of its branch.
fn tree(app: &App) -> Option<(bool, Option<String>)> {
    let mut items = app.picker().tree.into_iter();
    let on = items.next()?.on.expect("it is a switch");
    Some((on, items.next().map(|branch: StripItem| branch.text)))
}

fn on(branch: Option<&str>) -> Option<(bool, Option<String>)> {
    let none = "Branch (named by itself)";
    Some((true, Some(branch.unwrap_or(none).into())))
}

/// The folder and the tree of the session that starts.
fn started(app: &App) -> (String, Option<NewWorktree>) {
    match &app.effects[..] {
        [Effect::Start { cwd, worktree, .. }] => (cwd.clone(), worktree.clone()),
        other => panic!("nothing was started: {other:?}"),
    }
}

fn of(branch: Option<&str>) -> Option<NewWorktree> {
    let branch = branch.map(Into::into);
    Some(NewWorktree {
        branch,
        ..NewWorktree::default()
    })
}

#[test]
fn one_key_more_starts_a_session_in_a_tree_of_its_own() {
    let mut app = panel();
    app.types("site");
    assert_eq!(tree(&app), Some((false, None)));
    assert_eq!(app.picker().footnote, "");
    app.keys("<C-g>");
    assert_eq!(tree(&app), on(None));
    assert!(
        app.picker()
            .footnote
            .ends_with("What is not committed stays behind.")
    );
    assert_eq!(app.picker().query, "site", "one goes on with the folder");
    app.keys("<CR>");
    let site = "/Users/me/repo/site".to_string();
    assert_eq!(started(&app), (site.clone(), of(None)));
    app.desk.opened(app.focus(), mac("8"));

    // It is off for the next one, and off again with the same key.
    app.runs("agent.new");
    app.types("site");
    assert_eq!(tree(&app), Some((false, None)));
    app.keys("<C-g><C-g>");
    assert_eq!(tree(&app), Some((false, None)));
    app.keys("<CR>");
    assert_eq!(started(&app), (site, None));
}

#[test]
fn its_branch_can_have_a_name() {
    let mut app = panel();
    app.types("site");
    app.keys("<C-g><C-b>");
    let picker = app.picker();
    assert_eq!(
        (picker.title.as_str(), picker.query.as_str()),
        ("Branch", "")
    );
    assert!(picker.tree[1].open && !picker.busy);
    assert_eq!(app.rows(), ["Made up"]);
    app.types("fix/login ");
    assert_eq!(app.rows(), ["fix/login"]);
    app.keys("<CR>");
    assert_eq!(app.picker().query, "site");
    assert_eq!(tree(&app), on(Some("fix/login")));

    // `<Esc>` takes nothing, and the hub can make one up after all.
    app.keys("<C-b>");
    app.types("other");
    app.keys("<Esc>");
    assert_eq!(tree(&app), on(Some("fix/login")));
    app.keys("<C-b>");
    assert_eq!(app.rows(), ["Made up", "fix/login"]);
    assert_eq!(app.picker().chosen, 1);
    app.keys("<C-b><CR>");
    assert_eq!(tree(&app), on(None));

    // Another agent has it as well. Without a tree there is no branch.
    app.keys("<C-b>");
    app.types("fix/login");
    app.keys("<CR><C-a><C-a><CR>");
    assert_eq!(tree(&app), on(Some("fix/login")));
    app.keys("<CR>");
    assert_eq!(started(&app).1, of(Some("fix/login")));
    app.desk.opened(app.focus(), mac("8"));
    app.runs("agent.new");
    app.types("site");
    app.keys("<C-g><C-b><C-g>");
    assert_eq!(app.picker().title, "New session");
    assert_eq!(tree(&app), Some((false, None)));
}

#[test]
fn a_tree_is_offered_only_where_there_can_be_one() {
    let mut app = panel();
    // The folder of session `1`, and one of the known ones.
    assert_eq!(tree(&app), None);
    app.keys("<C-g>");
    assert!(
        app.message()
            .starts_with("Choose a folder in a git repository")
    );
    app.types("議事");
    assert_eq!(tree(&app), None);

    // What was chosen for one folder does not count in another one.
    app.types("site");
    app.keys("<C-g>");
    app.types("miniphant");
    assert_eq!(tree(&app), None);
    app.types("site");
    assert_eq!(tree(&app), on(None));
    app.types("miniphant");
    app.keys("<CR>");
    assert_eq!(started(&app).1, None);

    // A hub that cannot make any never says that there could be one.
    let mut old = machines();
    old[0].protocol = 20;
    old[0].sessions[0].branch = Some("main".into());
    app.machines(old);
    app.runs("agent.new");
    app.types("site");
    assert_eq!(tree(&app), None);
    app.desk.say("", false);
    app.keys("<C-g>");
    assert_eq!(app.message(), "");
}

#[test]
fn a_folder_that_is_typed_is_in_a_repository_when_something_says_so() {
    let mut app = panel();
    // Below one that is.
    app.types("~/repo/site/web/");
    assert_eq!(tree(&app), Some((false, None)));
    app.types("~/repo/site-old/");
    assert_eq!(tree(&app), None);
    // Its machine said so of the folder in the one above it.
    app.types("~/src/");
    let folder = |name: &str, repo| ListedFolder {
        name: name.into(),
        repo,
    };
    let folders = vec![folder("tools", true), folder("notes", false)];
    app.desk.set_folders("m1", "/Users/me/src", folders);
    app.types("~/src/tools");
    assert_eq!(tree(&app), Some((false, None)));
    app.types("~/src/notes");
    assert_eq!(tree(&app), None);
    // A session that works there has a branch.
    app.session(&mac("1"), |info| {
        info.branch = Some("main".into());
        true
    });
    app.types("miniphant");
    assert_eq!(tree(&app), Some((false, None)));
}

#[test]
fn a_start_that_is_refused_keeps_the_tree_for_the_next_one() {
    let mut app = panel();
    app.types("site");
    app.keys("<C-g><C-b>");
    app.types("a..b");
    app.keys("<CR><CR>");
    let problem = "`a..b` cannot be the name of a branch.";
    app.desk.failed(app.focus(), problem);
    assert_eq!(app.message(), problem);
    app.runs("agent.new");
    app.types("site");
    assert_eq!(tree(&app), on(Some("a..b")));
    // Once.
    app.keys("<Esc>");
    app.runs("agent.new");
    app.types("site");
    assert_eq!(tree(&app), Some((false, None)));
}

/// Session `1` works in a tree its hub made.
fn in_tree() -> App {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.session(&mac("1"), |info| {
        info.worktree = true;
        true
    });
    app
}

fn question(app: &App) -> crate::AskCard {
    match app.shown().sheet {
        Some(Sheet::End(sheet)) => sheet,
        other => panic!("nothing is asked: {other:?}"),
    }
}

#[test]
fn every_way_to_end_a_session_asks_about_its_tree() {
    let end = Click::End { session: mac("1") };
    let ways: [&dyn Fn(&mut App); 5] = [
        &|app| _ = app.keys("<Space>ak"),
        &|app| _ = app.keys("<Space>sx"),
        &|app| {
            app.runs("session.overview");
            app.keys("/");
            app.types("miniphant");
            app.keys("<CR>x");
        },
        &|app| {
            app.runs("session.find");
            app.types("miniphant");
            app.keys("<C-x>");
        },
        &|app| _ = app.clicks(end.clone()),
    ];
    for (at, way) in ways.into_iter().enumerate() {
        let mut app = in_tree();
        way(&mut app);
        assert_eq!(app.effects, [], "{at}");
        let asked = question(&app);
        assert_eq!(asked.title, "End omp  miniphant on mac?", "{at}");
        assert_eq!((asked.text, asked.chosen), (None, Some(2)));
        assert_eq!(app.keys("<Esc>"), [], "{at}");
        assert_eq!(app.shown().sheet, None);
        assert_eq!(
            app.desk.info(&mac("1")).map(|info| info.worktree),
            Some(true)
        );
    }
}

#[test]
fn the_tree_is_kept_or_removed() {
    let keep = [Effect::Close(mac("1"))];
    let remove = [Effect::CloseAndRemove(mac("1"))];
    for (keys, effect) in [
        ("1", &keep[..]),
        ("j<CR>", &keep[..]),
        ("jj<CR>", &remove[..]),
        ("k<CR>", &remove[..]),
        ("<C-p><CR>", &remove[..]),
        ("<CR>", &[][..]),
        ("3", &[][..]),
        ("2", &remove[..]),
    ] {
        let mut app = in_tree();
        app.runs("session.close");
        assert_eq!(app.keys(keys), effect, "{keys}");
        assert_eq!(app.shown().sheet, None);
    }
    let mut app = in_tree();
    app.runs("session.close");
    let action = SheetAction::Answer { index: 1 };
    assert_eq!(app.clicks(Click::Sheet { action }), remove);
    app.runs("session.close");
    assert_eq!(app.clicks(Click::Away), []);
    assert_eq!(app.shown().sheet, None);
}

#[test]
fn a_long_list_of_what_ends_is_read_before_it_is_answered() {
    let mut app = in_tree();
    app.runs("session.close");
    let scroll = |by| Effect::ScrollCard {
        window: None,
        by: Scroll::HalfPages(by),
    };
    assert_eq!(app.keys("<C-d>"), [scroll(1)]);
    assert_eq!(app.keys("<C-u>"), [scroll(-1)]);
    assert_eq!(app.keys("1"), [Effect::Close(mac("1"))]);
}

#[test]
fn a_session_at_work_is_asked_about_once() {
    let mut app = in_tree();
    app.status_of(&mac("1"), Status::Working);
    app.runs("session.close");
    assert_eq!(question(&app).text.as_deref(), Some("It is working."));
    assert_eq!(app.keys("2"), [Effect::CloseAndRemove(mac("1"))]);
}

#[test]
fn what_the_hub_refuses_is_said_and_the_session_goes_on() {
    let mut app = in_tree();
    app.runs("session.close");
    app.keys("2");
    let problem = "Not everything is committed in this working tree: a.rs.";
    app.desk.not_ended(&mac("1"), problem);
    assert_eq!(app.message(), problem);
    assert_eq!(app.views(), ["1*"]);
    // Nobody ended it when it ends later.
    app.session(&mac("1"), |_| false);
    assert!(app.window().problem.is_some());
    assert!(matches!(app.runs("session.reopen"), [Effect::Start { .. }]));
}

#[test]
fn only_a_session_whose_folder_is_there_opens_again() {
    let mut app = in_tree();
    app.runs("session.close");
    app.keys("1");
    app.session(&mac("1"), |_| false);
    assert!(app.message().contains("opens it again"));
    assert!(matches!(app.runs("session.reopen"), [Effect::Start { .. }]));

    let mut app = in_tree();
    app.runs("session.close");
    app.keys("2");
    app.session(&mac("1"), |_| false);
    assert_eq!(
        app.message(),
        "omp  miniphant has ended, and its working tree is removed"
    );
    assert_eq!(app.runs("session.reopen"), []);
}

#[test]
fn a_tree_that_went_with_its_session_comes_back_with_it() {
    let mut app = in_tree();
    let mut machines = app.desk.machines.clone();
    machines[0].protocol = 22;
    app.machines(machines);
    app.runs("session.close");
    app.keys("2");
    app.session(&mac("1"), |_| false);
    assert_eq!(
        app.message(),
        "omp  miniphant has ended. ␣bu opens it again with its working tree, with a new conversation"
    );
    // Also after the app was closed.
    let mut again = Desk::new(Some(&app.desk.save()));
    again.set_machines(app.desk.machines.clone());
    let effects = again.run("session.reopen").effects;
    let [
        Effect::Start {
            cwd,
            worktree,
            window,
            ..
        },
    ] = &effects[..]
    else {
        panic!("it starts: {effects:?}");
    };
    assert_eq!(cwd, "/Users/me/repo/miniphant");
    let tree = NewWorktree {
        again: true,
        ..NewWorktree::default()
    };
    assert_eq!(*worktree, Some(tree));
    // When it cannot, that is said, and it can be tried again.
    again.failed(*window, "The branch is in use.");
    let effects = again.run("session.reopen").effects;
    assert!(matches!(effects[..], [Effect::Start { .. }]));
}

#[test]
fn several_sessions_are_ended_one_after_another() {
    let mut app = in_tree();
    app.session(&mac("3"), |info| {
        info.worktree = true;
        true
    });
    app.runs("session.find");
    app.types("repo");
    app.types("");
    // The one that waits stands first.
    app.keys("<C-x>");
    assert_eq!(question(&app).title, "End claude  site on mac?");
    assert_eq!(app.keys("2"), [Effect::CloseAndRemove(mac("3"))]);
    assert_eq!(app.rows().len(), 4, "the list is back");
    app.session(&mac("3"), |_| false);

    // One without a tree ends as ever, and what is typed stays.
    app.types("dotfiles");
    assert_eq!(app.keys("<C-x>"), [Effect::Close(mac("2"))]);
    app.types("miniphant");
    app.keys("<C-x>");
    assert_eq!(question(&app).title, "End omp  miniphant on mac?");
    app.keys("<Esc>");
    assert_eq!(app.picker().query, "miniphant");
    app.keys("<C-x>");
    // It ends by itself while the question stands.
    app.session(&mac("1"), |_| false);
    assert_eq!(app.shown().sheet, None);
    assert_eq!(app.rows(), [""; 0]);
}

#[test]
fn the_tree_of_a_sessions_shell_stays_with_the_session() {
    let mut app = in_tree();
    app.keys("<Space>tt");
    let window = app.focus();
    app.lists("9");
    app.desk.opened(window, mac("9"));
    app.session(&mac("9"), |info| {
        (info.agent, info.worktree) = (None, true);
        true
    });
    app.runs("terminal.kill");
    assert_eq!(app.effects, [Effect::Close(mac("9"))]);
}
