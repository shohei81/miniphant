//! Moving through texts, conversations and a shell's text.

use super::run::Where;
use super::*;
use crate::{Attachment, Paint};
use crate::{Block, Position, Scroll, Step, StepDetail, StepKind, Target};

const JAPANESE: &[&str] = &[
    "新しい会話を始める、foo_bar と README です。",
    "",
    "abcdef",
    "日本語",
];

#[test]
fn words_end_where_the_script_changes() {
    let mut app = App::reading(JAPANESE);
    let mut stops = Vec::new();
    for _ in 0..10 {
        stops.push(app.at());
        app.keys("w");
    }
    // 新 しい 会話 を 始 める 、 foo_bar と README
    let columns = [0, 1, 3, 5, 6, 7, 9, 10, 18, 20];
    assert_eq!(stops, columns.map(|column| (0, column)));
    app.keys("0e");
    assert_eq!(app.at(), (0, 2));
    app.keys("$b");
    assert_eq!(app.at(), (0, 27));
    app.keys("3w");
    assert_eq!(app.at(), (2, 0), "past `。` and the empty line");
    app.keys("bb");
    assert_eq!(app.at(), (0, 29));
}

#[test]
fn moving_by_line_keeps_the_cell_across_wide_characters() {
    let mut app = App::reading(JAPANESE);
    app.keys("3Gl");
    assert_eq!(app.at(), (2, 1));
    // The second cell is in the first character.
    app.keys("j");
    assert_eq!(app.at(), (3, 0));
    app.keys("k");
    assert_eq!(app.at(), (2, 1));
    app.keys("4lj");
    assert_eq!(app.at(), (3, 2));
    app.keys("k");
    assert_eq!(app.at(), (2, 5));
    app.keys("$kk");
    assert_eq!(app.at(), (0, 29));
    app.keys("j");
    assert_eq!(app.at(), (1, 0));
    app.keys("j");
    assert_eq!(app.at(), (2, 5), "`$` stays at the end of each line");
}

#[test]
fn a_character_is_what_people_see_as_one() {
    let mut app = App::reading(&["か\u{3099}き👨‍👩‍👧x"]);
    app.keys("ll");
    assert_eq!(app.at(), (0, 2));
    app.keys("l");
    assert_eq!(app.at(), (0, 3));
    app.keys("lll");
    assert_eq!(app.at(), (0, 3));
    app.keys("0yl");
    assert_eq!(app.copied(), "か\u{3099}");
}

#[test]
fn a_tab_reaches_to_the_next_fourth_cell() {
    let mut app = App::reading(&["\tx", "abcdef"]);
    app.keys("lj");
    assert_eq!(app.at(), (1, 4));
}

#[test]
fn the_ruler_and_numbers() {
    let lines: Vec<String> = (1..=200).map(|n| format!("line {n}")).collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let mut app = App::reading(&lines);
    app.keys("12G3l");
    assert_eq!(app.shown().status.ruler, "12,4  6%");
    app.keys("5");
    assert_eq!(app.shown().status.pending, "5");
    app.keys("j");
    assert_eq!(app.at().0, 16);
    app.keys("10k");
    assert_eq!(app.at().0, 6);
    app.keys("G");
    assert_eq!(app.at().0, 199);
    app.keys("gg");
    assert_eq!(app.at().0, 0);
}

#[test]
fn the_view_follows_the_cursor_and_the_wheel_takes_it_along() {
    let lines: Vec<String> = (0..200).map(|n| n.to_string()).collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let mut app = App::reading(&lines);
    // 573 points below the head and 20 a line, until the app says otherwise.
    app.keys("30j");
    assert_eq!(app.window().top, 6);
    let window = app.focus();
    app.desk.set_view(window, 6, 20);
    assert_eq!(app.window().top, 14, "the cursor stays where it is");
    app.keys("<C-d>");
    assert_eq!((app.window().top, app.at().0), (24, 40));
    app.keys("<C-u>");
    assert_eq!((app.window().top, app.at().0), (14, 30));
    app.keys("<C-f>");
    assert_eq!((app.window().top, app.at().0), (32, 48));
    app.desk.set_view(window, 60, 20);
    assert_eq!((app.window().top, app.at().0), (60, 63));
    app.desk.set_view(window, 0, 20);
    assert_eq!((app.window().top, app.at().0), (0, 16));
    // Long lines are wrapped there, so that fewer fit.
    app.desk.set_view(window, 60, 12);
    assert_eq!((app.window().top, app.at().0), (60, 63));
    app.desk.set_view(window, 60, 5);
    assert_eq!((app.window().top, app.at().0), (61, 63));
    app.desk.set_view(window, 0, 20);
    app.keys("G");
    assert_eq!(app.window().top, 180);
    app.keys("100G");
    assert_eq!(app.window().top, 89, "far off it is in the middle");
}

#[test]
fn paragraphs_hunks_and_files_of_a_change() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.runs("diff.show");
    let mut diff = text(&["a.rs", "@@", "+x", "", "b.rs", "@@", "-y", "@@", " z"]);
    for (line, kind) in [
        (0, LineKind::Heading),
        (1, LineKind::Hunk),
        (4, LineKind::Heading),
        (5, LineKind::Hunk),
        (7, LineKind::Hunk),
    ] {
        diff.lines[line].kind = kind;
    }
    app.desk.set_text(1, diff);
    let mut stops = |keys: &str| {
        app.keys(keys);
        app.at().0
    };
    assert_eq!(stops("]c"), 1);
    assert_eq!(stops("2]c"), 7);
    assert_eq!(stops("]c"), 7);
    assert_eq!(stops("[["), 4);
    assert_eq!(stops("[c"), 1);
    assert_eq!(stops("]]"), 4);
    assert_eq!(stops("{"), 3);
    assert_eq!(stops("}"), 8);
}

#[test]
fn a_line_that_offers_something_does_it() {
    let offer = |target| TextLine {
        text: "Do it".into(),
        target: Some(target),
        ..TextLine::default()
    };
    let save = Target::Save {
        path: "a.zip".into(),
    };
    let less = Target::Run {
        line: "!less -- 'a log'".into(),
    };
    let mut app = App::on(mac("1"), Typing::Normal);
    app.runs("file.tree");
    let lines = vec![offer(save), offer(less)];
    app.desk.set_text(app.focus(), Text { lines, line: 0 });
    let saves = Effect::Save {
        session: mac("1"),
        path: "a.zip".into(),
    };
    assert_eq!(app.keys("<CR>"), [saves]);
    let started = app.keys("j<CR>").to_vec();
    assert!(
        matches!(&started[..], [Effect::Start { harness: None, cwd, .. }] if cwd.ends_with("miniphant")),
        "{started:?}"
    );
}

#[test]
fn searching_goes_along_with_the_typing() {
    let mut app = App::reading(&["one", "二つの会話", "three one", "会話 One"]);
    app.keys("/");
    assert_eq!(app.shown().prompt.unwrap().label, "/");
    app.types("会");
    assert_eq!(app.at(), (1, 3));
    app.types("会話 ");
    assert_eq!(app.at(), (3, 0));
    app.keys("<Esc>");
    assert_eq!(app.at(), (0, 0));

    app.keys("/");
    app.types("one");
    app.keys("<CR>");
    assert_eq!(app.at(), (2, 6));
    assert_eq!(app.desk.lines(1, 2, 2)[0].found, [(6, 9)]);
    assert_eq!(app.desk.lines(1, 2, 2)[1].found, [(3, 6)]);
    app.keys("n");
    assert_eq!(app.at(), (3, 3));
    app.keys("n");
    assert_eq!(app.at(), (0, 0));
    assert_eq!(app.message(), "Went on from the start");
    app.keys("N");
    assert_eq!(app.at(), (3, 3));
    app.keys("<Esc>");
    assert_eq!(app.desk.lines(1, 0, 1)[0].found, []);

    // A capital letter counts.
    app.keys("gg/");
    app.types("One");
    app.keys("<CR>");
    assert_eq!(app.at(), (3, 3));
    app.keys("?");
    app.types("one");
    app.keys("<CR>");
    assert_eq!(app.at(), (2, 6));
    app.keys("n");
    assert_eq!(app.at(), (0, 0), "on in the same direction");
    app.keys("/");
    app.types("nowhere");
    assert_eq!(app.message(), "");
    app.keys("<CR>");
    assert_eq!(app.message(), "No matches for “nowhere”");
}

#[test]
fn the_word_under_the_cursor_is_searched_whole() {
    let mut app = App::reading(&["  run it", "rerun runs run", "会話を続ける", "この会話"]);
    app.keys("*");
    assert_eq!(app.at(), (1, 11));
    app.keys("3G*");
    assert_eq!(app.at(), (3, 2));
}

#[test]
fn y_copies_what_a_motion_passes() {
    let mut app = App::reading(&["let 名前 = foo(bar);", "", "last line"]);
    for (keys, copied) in [
        ("yw", "let "),
        ("y2w", "let 名前 "),
        ("2yw", "let 名前 "),
        ("ye", "let"),
        ("y$", "let 名前 = foo(bar);"),
        ("yy", "let 名前 = foo(bar);"),
        ("Y", "let 名前 = foo(bar);"),
        ("yj", "let 名前 = foo(bar);\n"),
        ("yG", "let 名前 = foo(bar);\n\nlast line"),
        ("3yy", "let 名前 = foo(bar);\n\nlast line"),
        ("y}", "let 名前 = foo(bar);"),
    ] {
        app.keys("gg0");
        app.keys(keys);
        assert_eq!(app.copied(), copied, "{keys}");
        assert_eq!(app.at(), (0, 0), "{keys}");
    }
    app.keys("$yb");
    assert_eq!(app.copied(), ")");
    app.keys("$yw");
    assert_eq!(app.copied(), ";", "the last word ends with the line");
    app.keys("Gyw");
    app.keys("wyw");
    assert_eq!(app.copied(), "line", "and with the text");
    assert_eq!(app.keys("ygx"), []);
    assert_eq!(app.shown().status.pending, "");
}

#[test]
fn a_selection_is_shown_and_copied() {
    let mut app = App::reading(&["ab会話cd", "", "efgh"]);
    app.keys("llv");
    assert_eq!(app.mode(), Mode::Visual);
    app.keys("l");
    assert_eq!(app.desk.lines(1, 0, 1)[0].selected, Some((2, 4)));
    app.keys("y");
    assert_eq!(app.copied(), "会話");
    assert_eq!(app.message(), "Copied");
    assert_eq!((app.mode(), app.at()), (Mode::Normal, (0, 2)));

    app.keys("vG");
    let selected: Vec<_> = app
        .desk
        .lines(1, 0, 9)
        .into_iter()
        .map(|l| l.selected)
        .collect();
    assert_eq!(selected, [Some((2, 6)), Some((0, 0)), Some((0, 1))]);
    app.keys("V");
    assert_eq!(app.mode(), Mode::VisualLine);
    app.keys("y");
    assert_eq!(app.copied(), "ab会話cd\n\nefgh");
    assert_eq!(app.message(), "3 lines copied");

    app.keys("v");
    app.keys("i");
    assert_eq!(
        app.mode(),
        Mode::Visual,
        "`viw` is not meant for the terminal"
    );
    app.keys("<Esc>");
    assert_eq!(app.mode(), Mode::Normal);
    app.keys("Vk<C-w>v");
    app.keys("<C-w>h");
    assert_eq!(app.mode(), Mode::Normal, "elsewhere it is over");
}

#[test]
fn the_mouse_selects_text() {
    let mut app = App::reading(&["one two", "three"]);
    let click = |line, column, extend| Click::Text {
        window: 1,
        line,
        column,
        extend,
    };
    app.clicks(click(0, 4, false));
    assert_eq!((app.at(), app.mode()), ((0, 4), Mode::Normal));
    app.clicks(click(1, 0, true));
    app.clicks(click(1, 2, true));
    assert_eq!(app.mode(), Mode::Visual);
    app.keys("y");
    assert_eq!(app.copied(), "two\nthr");
    app.clicks(click(9, 9, false));
    assert_eq!(app.at(), (1, 4));
}

#[test]
fn files_open_from_a_folder_and_lead_back() {
    let mut app = App::on(mac("1"), Typing::Normal);
    let files = |path: &str| View::Files {
        session: mac("1"),
        path: path.into(),
    };
    let file = |path: &str| View::File {
        session: mac("1"),
        path: path.into(),
    };
    let load = |window, view| Effect::Load { window, view };
    assert_eq!(app.keys("<Space>e"), [load(1, files(""))]);
    assert_eq!(app.shown().status.detail, "files");
    let folder = |targets: Vec<Target>| Text {
        lines: targets
            .into_iter()
            .map(|target| TextLine {
                target: Some(target),
                ..TextLine::default()
            })
            .collect(),
        line: 0,
    };
    let to_folder = |path: &str| Target::Folder { path: path.into() };
    let to_file = |path: &str, line| Target::File {
        path: path.into(),
        line,
    };
    let root = || {
        folder(vec![
            to_folder("docs"),
            to_folder("src"),
            to_file("a.md", None),
        ])
    };
    app.desk.set_text(1, root());
    assert_eq!(app.keys("j<CR>"), [load(1, files("src"))]);
    app.desk.set_text(
        1,
        folder(vec![
            to_file("src/lib.rs", None),
            to_file("src/main.rs", Some(7)),
        ]),
    );
    assert_eq!(app.keys("jgf"), [load(1, file("src/main.rs"))]);
    let lines = ["x"; 20];
    app.desk.set_text(1, text(&lines));
    assert_eq!(app.at(), (6, 0));

    assert_eq!(app.keys("-"), [load(1, files("src"))]);
    app.desk.set_text(
        1,
        folder(vec![
            to_file("src/lib.rs", None),
            to_file("src/main.rs", None),
        ]),
    );
    assert_eq!(app.at(), (1, 0), "on the file it came from");
    assert_eq!(app.keys("-"), [load(1, files(""))]);
    app.desk.set_text(1, root());
    assert_eq!(app.at(), (1, 0));
    assert_eq!(app.keys("-"), []);

    let effects = app.keys("j<C-v>").to_vec();
    assert_eq!(effects, [load(app.focus(), file("a.md"))]);
    assert_eq!(app.views(), ["files ", "file a.md*"]);
    app.keys("q");
    assert_eq!(app.views(), ["files *"]);
    app.keys("q");
    assert_eq!(app.views(), ["1*"], "back to the session it stood over");
}

#[test]
fn loading_again_keeps_the_place() {
    let mut app = App::reading(&["a", "b", "c", "d"]);
    let load = Effect::Load {
        window: 1,
        view: View::Diff {
            session: mac("1"),
            turn: None,
        },
    };
    app.keys("jj");
    assert_eq!(app.keys("r"), [load]);
    app.desk.set_text(1, text(&["a", "b", "c2", "d"]));
    assert_eq!(app.at(), (2, 0));
    app.desk.set_text(1, text(&["a"]));
    assert_eq!(app.at(), (0, 0));
    app.desk.set_text(1, text(&[]));
    assert_eq!(app.window().cursor, None);
    app.keys("jkGgg$wbe}{]]nNvy*yyyw<C-d>%/");
    app.types("x");
    app.keys("<CR>");
    app.desk.failed(1, "the hub is gone");
    assert_eq!(app.message(), "the hub is gone");
}

#[test]
fn a_text_that_cannot_be_loaded_says_why() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.runs("diff.show");
    app.desk.failed(1, "not a repository");
    assert_eq!(app.window().problem.as_deref(), Some("not a repository"));
    app.desk.set_text(1, text(&["x"]));
    assert_eq!(app.window().problem, None);
}

#[test]
fn a_text_that_comes_late_leaves_what_was_opened_since() {
    let mut app = App::on(mac("1"), Typing::Normal);
    let loads = |app: &App| match &app.effects[..] {
        [Effect::Load { window, .. }] => *window,
        other => panic!("nothing is loaded: {other:?}"),
    };
    app.runs("diff.show");
    let diff = loads(&app);
    app.runs("file.tree");
    let tree = loads(&app);
    app.desk.set_text(diff, text(&["diff"]));
    assert_eq!(app.window().lines, 0);
    app.desk.set_text(tree, text(&["a", "b"]));
    assert_eq!(app.window().lines, 2);
    // One that was asked for again as well, and one that cannot be loaded.
    app.keys("r");
    let again = loads(&app);
    app.runs("diff.show");
    let diff = loads(&app);
    app.desk.set_text(diff, text(&["diff"]));
    app.desk.set_text(again, text(&["a", "b"]));
    assert_eq!(app.window().lines, 1);
    app.runs("file.tree");
    let tree = loads(&app);
    app.runs("diff.show");
    app.desk.failed(tree, "the hub is gone");
    assert_eq!(app.window().problem, None);
    assert_eq!(app.message(), "the hub is gone");
}

#[test]
fn a_shells_text_starts_as_the_terminal_shows_it() {
    let mut app = App::on(mac("2"), Typing::Shell);
    app.desk.set_view(1, 0, 10);
    app.keys("<Esc>");
    let lines = ["x"; 50];
    let screen = Text {
        line: 41,
        ..text(&lines)
    };
    app.desk.set_text(1, screen.clone());
    assert_eq!((app.window().top, app.at().0), (40, 41));
    assert_eq!(app.keys("r"), [Effect::Freeze { window: 1 }]);
    app.desk.set_text(1, screen);
    app.keys("gg");
    assert_eq!(app.window().top, 0);
    app.keys("q");
    assert!(!app.window().frozen);
}

#[test]
fn the_same_text_stands_in_both_halves_of_a_split() {
    let mut app = App::reading(&["a", "b", "c"]);
    app.keys("jj<C-w>s");
    assert_eq!(app.views(), ["diff", "diff*"]);
    assert_eq!(app.at(), (2, 0));
    app.keys("ggq");
    assert_eq!(app.views(), ["diff*"]);
    assert_eq!(app.at(), (2, 0));
}

#[test]
fn the_keys_are_listed_in_a_window_of_their_own() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("<Space>?");
    assert_eq!(app.views(), ["1", "help*"]);
    let find = |app: &App, text: &str| {
        let lines = app.desk.lines(app.focus(), 0, 1000);
        lines.into_iter().any(|line| line.text.contains(text))
    };
    assert!(find(&app, "<C-w>l"));
    app.desk.set_area(3000.0, 600.0, 10.0, 20.0);
    let lines = app.desk.lines(app.focus(), 0, 1000);
    let line = lines
        .iter()
        .find(|line| line.text.contains("Split right"))
        .unwrap();
    let pieces: Vec<_> = line
        .spans
        .iter()
        .map(|span| {
            (
                span.paint,
                &line.text[span.start as usize..span.end as usize],
            )
        })
        .collect();
    assert_eq!(
        pieces,
        [
            (Paint::Key, "<C-w>v  <Space>wv  <Space>|"),
            (Paint::Command, "window.vsplit")
        ]
    );
    app.desk.set_japanese(true);
    assert!(find(&app, "右に分割"));
    app.desk
        .configure("[keys.normal]\n\"<leader>zz\" = \"window.zoom\"\n");
    assert!(find(&app, "<Space>zz"));
    app.runs("window.left");
    app.keys("<Space>?");
    assert_eq!(app.views(), ["1", "help*"], "it is open already");
    app.keys("/");
    app.types("タブを閉じる");
    app.keys("<CR>q");
    assert_eq!(app.views(), ["1*"]);
}

#[test]
fn the_list_of_keys_fits_its_window() {
    use unicode_width::UnicodeWidthStr;

    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("<Space>?");
    let lines = |app: &App| app.desk.lines(app.focus(), 0, 1000);
    let has_names = |app: &App| lines(app).iter().any(|l| l.text.ends_with("window.vsplit"));
    for japanese in [false, true] {
        app.desk.set_japanese(japanese);
        // 58 cells beside the conversation, then plenty.
        app.desk.set_area(1200.0, 600.0, 10.0, 20.0);
        assert!(!has_names(&app));
        for line in lines(&app) {
            assert!(line.text.width() <= 58, "{}", line.text);
        }
        // Several keys for one command take nothing from what it does.
        let title = if japanese {
            "右に分割"
        } else {
            "Split right"
        };
        let split = lines(&app)
            .into_iter()
            .find(|l| l.text.contains(title))
            .unwrap();
        assert!(split.text.find(title).unwrap() <= 26, "{}", split.text);
        app.desk.set_area(3000.0, 600.0, 10.0, 20.0);
        assert!(has_names(&app));
        // One window for a while: wider without a new area.
        app.desk.set_area(1500.0, 600.0, 10.0, 20.0);
        app.runs("window.zoom");
        assert!(has_names(&app));
        app.runs("window.zoom");
        assert!(!has_names(&app));
    }
}

// ── Conversations ──────────────────────────────────────────────────────

fn block(seq: u64, user: bool, text: &str) -> Block {
    Block {
        seq,
        user,
        text: text.into(),
        ..Block::default()
    }
}

fn step(seq: u64, kind: StepKind, target: &str) -> Step {
    Step {
        seq,
        kind,
        title: format!("{kind:?}"),
        target: Some(target.into()),
        ..Step::default()
    }
}

/// Session `1` as a conversation, the keyboard in its messages.
fn talking() -> App {
    let mut app = App::on(mac("1"), Typing::Normal);
    let mut steps = block(3, false, "");
    steps.folds = true;
    steps.took_ms = Some(18_000);
    steps.steps = vec![
        step(3, StepKind::Run, "cargo test"),
        step(32, StepKind::Edit, "src/a.rs"),
        step(33, StepKind::Run, "ls"),
    ];
    let mut answer = block(35, false, "Here:\n```\none\n```\nand\n```\ntwo\n```");
    answer.code = vec!["one".into(), "two".into()];
    let blocks = vec![
        block(1, true, "直して"),
        steps,
        block(34, true, "もう一度"),
        answer,
        block(38, false, "終わりました"),
    ];
    app.desk.set_blocks(&mac("1"), 0, blocks);
    app.keys("<Space>ac<C-w>k");
    app
}

#[test]
fn the_message_under_the_cursor_is_marked_while_they_have_the_keyboard() {
    let mut app = talking();
    assert!(app.window().marked);
    app.keys("k");
    assert!(app.window().marked);
    app.keys("i");
    assert!(!app.window().marked, "the composer has it");
    app.keys("<Esc><C-w>k");
    assert!(app.window().marked);
    app.runs("sidebar.focus");
    assert!(!app.window().marked);
}

#[test]
fn what_the_pointer_selected_in_a_conversation_is_a_selection_like_any_other() {
    let mut app = talking();
    app.keys("i<Esc>");
    let select = |text: &str| Click::Select {
        window: 1,
        seq: 35,
        text: text.into(),
    };
    app.clicks(select("終わり"));
    let window = app.window();
    assert!(window.selects && !window.marked);
    assert_eq!(window.block, Some(35), "the cursor goes along");
    assert_eq!(app.shown().mode, Mode::Visual);
    app.keys("y");
    assert_eq!(app.copied(), "終わり");
    assert!(!app.window().selects);

    app.clicks(select("終わり"));
    app.keys("<Esc>");
    assert!(!app.window().selects);
    assert_eq!(app.shown().mode, Mode::Normal);

    app.clicks(select("two\nlines"));
    app.keys("c");
    app.types("why?");
    app.keys("<CR>");
    assert!(!app.window().selects);
    let text = app.window().composer.unwrap().text;
    assert!(text.starts_with("> two\n> lines\n"), "{text}");

    // One clicks elsewhere, or writes.
    app.clicks(select("終わり"));
    app.clicks(Click::Block {
        window: 1,
        seq: 38,
        fold: false,
    });
    assert!(!app.window().selects);
    app.clicks(select("終わり"));
    app.keys("i");
    assert!(!app.window().selects);
}

#[test]
fn escape_drops_what_the_pointer_selected_before_it_stops_the_agent() {
    let mut app = talking();
    app.desk.configure("keyboard = \"standard\"\n");
    app.clicks(Click::Select {
        window: 1,
        seq: 35,
        text: "one".into(),
    });
    app.keys("<C-c>");
    assert_eq!(app.copied(), "one");
    assert!(app.window().selects, "it stays, as in any app");
    assert_eq!(app.keys("<Esc>"), []);
    assert!(!app.window().selects);
}

#[test]
fn enter_on_a_message_with_files_opens_them_beside_it() {
    let mut app = talking();
    let mut sent = block(40, true, "これは？");
    let file = |name: &str, path: &str| Attachment {
        name: name.into(),
        path: path.into(),
        ..Attachment::default()
    };
    sent.files = vec![file("猫.png", "/up/a.png"), file("b.png", "/up/b.png")];
    app.desk.set_blocks(&mac("1"), 0, vec![sent]);
    app.keys("<CR>");
    assert_eq!(app.views(), ["1 chat", "file /up/a.png*"]);
    // It goes by its own name, also the next time the app starts.
    let titles = |shown: Shown| {
        let head = shown.windows[1].head.clone().unwrap();
        [
            shown.tabs[0].title.clone(),
            head.detail,
            shown.status.detail,
        ]
    };
    assert_eq!(titles(app.shown()), ["猫.png"; 3]);
    let again = App::from(Desk::new(Some(&app.desk.save())));
    assert_eq!(titles(again.shown()), ["猫.png"; 3]);
    app.keys("<C-w>h2<CR>");
    assert_eq!(app.views(), ["1 chat", "file /up/b.png*"]);
}

#[test]
fn a_conversation_is_walked_by_message_and_scrolled_by_line() {
    let mut app = talking();
    let scroll = |by| Effect::Scroll { window: 1, by };
    let reveal = |seq| Effect::Reveal { window: 1, seq };
    assert_eq!(app.window().block, Some(38));
    assert_eq!(app.keys("k"), [scroll(Scroll::Lines(-1))]);
    assert_eq!(app.keys("5j"), [scroll(Scroll::Lines(5))]);
    assert_eq!(app.keys("<C-u>"), [scroll(Scroll::HalfPages(-1))]);
    assert_eq!(app.keys("<C-f>"), [scroll(Scroll::HalfPages(2))]);
    app.desk.scrolled(1, 34);
    assert_eq!(app.window().block, Some(34));
    assert_eq!(app.keys("]]"), [reveal(35)]);
    assert_eq!(app.keys("{"), [reveal(34)]);
    assert_eq!(app.keys("{"), [reveal(1)]);
    assert_eq!(app.keys("}"), [reveal(34)]);
    assert_eq!(app.keys("}"), [scroll(Scroll::Bottom)]);
    assert_eq!(app.window().block, Some(38));
    assert_eq!(app.keys("gg"), [scroll(Scroll::Top)]);
    assert_eq!(app.window().block, Some(1));
    app.keys("G");
    // At the end the cursor goes along with what is written.
    let mut blocks = app.desk.blocks[&mac("1")].clone();
    blocks.push(block(39, false, "more"));
    app.desk.set_blocks(&mac("1"), 0, blocks);
    assert_eq!(app.window().block, Some(39));
}

#[test]
fn messages_and_their_code_are_copied() {
    let mut app = talking();
    app.keys("yy");
    assert_eq!(app.copied(), "終わりました");
    app.keys("yc");
    assert_eq!(app.effects, []);
    assert_eq!(app.message(), "No code block here");
    app.keys("[[yy");
    assert!(app.copied().starts_with("Here:"));
    app.keys("yc");
    assert_eq!(app.copied(), "one");
    assert_eq!(app.message(), "Code block 1 of 2 copied");
    app.keys("2yc");
    assert_eq!(app.copied(), "two");
    app.keys("Y");
    assert!(app.copied().starts_with("Here:"));
}

#[test]
fn steps_fold_and_unfold() {
    let mut app = talking();
    app.keys("za");
    assert_eq!(
        app.window().unfolded,
        Vec::<u64>::new(),
        "a message does not fold"
    );
    app.desk.scrolled(1, 3);
    app.keys("za");
    assert_eq!(app.window().unfolded, [3]);
    assert_eq!((app.window().block, app.window().step), (Some(3), None));
    app.keys("zo");
    assert_eq!(app.window().unfolded, [3]);
    app.keys("zc");
    assert_eq!(app.window().unfolded, Vec::<u64>::new());
    app.keys("<CR>zM");
    assert_eq!(app.window().unfolded, Vec::<u64>::new());
    app.keys("zR");
    assert_eq!(app.window().unfolded, [3]);
    app.clicks(Click::Block {
        window: 1,
        seq: 3,
        fold: true,
    });
    assert_eq!(app.window().unfolded, Vec::<u64>::new());
    assert_eq!(app.window().block, Some(3));
}

#[test]
fn the_cursor_goes_through_unfolded_steps() {
    let mut app = talking();
    let reveal = |seq| Effect::Reveal { window: 1, seq };
    let lines = |by| Effect::Scroll {
        window: 1,
        by: Scroll::Lines(by),
    };
    app.desk.scrolled(1, 3);
    assert_eq!(app.keys("j"), [lines(1)], "folded they are one line");
    app.keys("<CR>");
    assert_eq!(app.keys("j"), [reveal(3)]);
    assert_eq!(app.window().step, Some(3));
    assert_eq!(app.keys("9j"), [reveal(33)]);
    // Past the end it scrolls, and what is in the middle does not matter
    // before that is something else.
    assert_eq!(app.keys("j"), [lines(1)]);
    app.desk.scrolled(1, 32);
    assert_eq!(app.window().step, Some(33));
    app.desk.scrolled(1, 34);
    assert_eq!((app.window().block, app.window().step), (Some(34), None));
    // The wheel takes the cursor along.
    app.desk.scrolled(1, 32);
    assert_eq!(app.window().step, Some(32));
    assert_eq!(app.keys("2k"), [reveal(3)]);
    assert_eq!(app.window().step, None, "on the line over them");
    app.keys("jj");
    app.keys("zc");
    assert_eq!(app.window().unfolded, Vec::<u64>::new());
    assert_eq!((app.window().block, app.window().step), (Some(3), None));
}

#[test]
fn a_step_shows_what_went_in_and_what_came_out() {
    let mut app = talking();
    let load = |seq| Effect::LoadStep {
        session: mac("1"),
        seq,
    };
    app.desk.scrolled(1, 3);
    app.keys("yy");
    assert_eq!(app.copied(), "Run cargo test\nEdit src/a.rs\nRun ls");
    app.keys("<CR>j");
    app.keys("yy");
    assert_eq!(app.copied(), "cargo test");
    assert_eq!(app.keys("<CR>"), [load(3)]);
    assert_eq!(app.window().opened, [3]);
    let detail = StepDetail {
        input: "cargo test --all".into(),
        output: Some("42 passed".into()),
        cut: false,
    };
    app.desk.set_step_detail(&mac("1"), 3, Some(detail.clone()));
    assert_eq!(app.desk.step_detail(&mac("1"), 3), Some(&detail));
    app.keys("yy");
    assert_eq!(app.copied(), "cargo test --all\n42 passed");
    app.keys("yc");
    assert_eq!(app.copied(), "cargo test --all");
    assert_eq!(app.keys("<CR>"), []);
    assert_eq!(app.window().opened, Vec::<u64>::new());
    assert_eq!(app.keys("<CR>"), [], "it was read already");

    app.clicks(Click::Step {
        window: 1,
        seq: 33,
        open: true,
    });
    assert_eq!(app.effects, [load(33)]);
    assert_eq!(app.window().opened, [3, 33]);
    app.desk.set_step_detail(&mac("1"), 33, None);
    assert_eq!(app.window().opened, [3]);
    assert_eq!(app.message(), "Open the step again to read it once more");

    app.keys("k");
    app.keys("<C-v>");
    assert_eq!(app.views(), ["1 chat", "file src/a.rs*"]);
}

#[test]
fn a_long_step_shows_its_end_first_and_then_all() {
    let mut app = talking();
    app.desk.scrolled(1, 3);
    app.keys("<CR>j<CR>");
    let lines = |count: usize| StepDetail {
        input: "make".into(),
        output: Some("line\n".repeat(count)),
        cut: false,
    };
    let shown = |app: &App| (app.window().opened, app.window().whole);
    app.desk.set_step_detail(&mac("1"), 3, Some(lines(13)));
    assert_eq!(shown(&app), (vec![3], vec![]));
    app.keys("<CR>");
    assert_eq!(shown(&app), (vec![3], vec![3]));
    app.keys("zo");
    assert_eq!(shown(&app), (vec![3], vec![3]));
    app.keys("<CR>");
    assert_eq!(shown(&app), (vec![], vec![]));
    app.keys("zozo");
    assert_eq!(shown(&app), (vec![3], vec![3]));
    app.keys("zc");
    assert_eq!(shown(&app), (vec![], vec![]));
    // All of it is there already.
    app.desk.set_step_detail(&mac("1"), 3, Some(lines(12)));
    app.keys("<CR><CR>");
    assert_eq!(shown(&app), (vec![], vec![]));
}

#[test]
fn a_search_tells_how_many_there_are_while_it_is_typed() {
    let mut app = App::reading(&["one", "two one", "会話 one"]);
    app.keys("/");
    assert_eq!(
        (&*app.shown().status.mode, &*app.shown().status.ruler),
        ("SEARCH", "1,1  33%")
    );
    app.types("one");
    assert_eq!(app.shown().status.ruler, "2 of 3");
    app.types("nowhere");
    assert_eq!(app.shown().status.ruler, "no matches");
    app.desk.set_japanese(true);
    app.types("one");
    assert_eq!(app.shown().status.ruler, "3件中2件目");
    app.keys("<CR>");
    assert_eq!(app.shown().status.ruler, "2,5  66%");
    app.keys("<Space>ar");
    assert_eq!(app.shown().status.mode, "PROMPT");

    let mut app = talking();
    app.keys("?");
    app.types("Run");
    assert_eq!(app.shown().status.ruler, "2 of 2");
}

#[test]
fn a_running_step_is_read_again_when_it_ends() {
    let mut app = talking();
    let running = |running: bool, command: &str| {
        let mut turn = block(40, false, "");
        turn.steps = vec![
            step(40, StepKind::Run, "ls"),
            step(41, StepKind::Run, command),
        ];
        turn.steps[1].running = running;
        vec![turn]
    };
    let set = |app: &mut App, blocks| {
        let response = app.desk.set_blocks(&mac("1"), 0, blocks);
        app.take(response);
    };
    set(&mut app, running(true, "make"));
    assert_eq!(app.window().step, Some(41), "at the end, always on show");
    assert_eq!(app.shown().sidebar.listed[0].note, None);
    app.status_of(&mac("1"), Status::Working);
    assert_eq!(
        app.shown().sidebar.listed[0].note.as_deref(),
        Some("Run make")
    );
    app.keys("<CR>");
    let detail = StepDetail {
        input: "make".into(),
        ..StepDetail::default()
    };
    app.desk.set_step_detail(&mac("1"), 41, Some(detail));
    set(&mut app, running(true, "make"));
    assert_eq!(app.effects, []);
    set(&mut app, running(false, "make"));
    assert_eq!(
        app.effects,
        [Effect::LoadStep {
            session: mac("1"),
            seq: 41
        }]
    );
    // Another conversation with the same numbers.
    set(&mut app, running(false, "ls"));
    assert_eq!(app.window().opened, Vec::<u64>::new());
    assert_eq!(app.desk.step_detail(&mac("1"), 41), None);
}

#[test]
fn a_search_finds_folded_steps_and_unfolds_them() {
    let mut app = talking();
    app.keys("?");
    assert_eq!(app.types("a.rs"), [Effect::Reveal { window: 1, seq: 32 }]);
    assert_eq!(app.window().unfolded, [3]);
    app.keys("<Esc>");
    assert_eq!(app.window().unfolded, Vec::<u64>::new(), "as it was before");
    app.keys("?");
    app.types("a.rs");
    app.keys("<CR>");
    assert_eq!((app.window().block, app.window().step), (Some(3), Some(32)));
}

#[test]
fn everything_the_agent_did_is_a_view_of_its_own() {
    let mut app = talking();
    let mut blocks = app.desk.blocks[&mac("1")].clone();
    let mut later = block(50, false, "");
    later.steps = vec![
        step(50, StepKind::Search, "TODO"),
        step(51, StepKind::Run, "make"),
    ];
    blocks.push(later);
    app.desk.set_blocks(&mac("1"), 0, blocks);
    let reveal = |seq| Effect::Reveal { window: 1, seq };
    assert_eq!(
        app.keys("<Space>ax"),
        [],
        "the app has the conversation already"
    );
    assert_eq!(app.views(), ["steps*"]);
    assert_eq!(app.window().step, Some(51), "at the newest");
    assert_eq!(app.shown().status.detail, "steps");
    assert_eq!(app.keys("2k"), [reveal(33)], "over messages");
    assert_eq!(app.keys("[["), [reveal(3)]);
    assert_eq!(app.keys("}"), [reveal(50)]);
    app.keys("/");
    app.types("もう");
    app.keys("<CR>");
    assert_eq!(app.message(), "No matches for “もう”", "messages are not");
    app.keys("/");
    app.types("cargo");
    app.keys("<CR>");
    assert_eq!(app.window().step, Some(3));
    assert_eq!(
        app.keys("<CR>"),
        [Effect::LoadStep {
            session: mac("1"),
            seq: 3
        }]
    );
    app.keys("zc");
    assert_eq!(app.window().opened, Vec::<u64>::new());
    app.keys("zc");
    assert_eq!(app.window().step, Some(3), "there is nothing else to fold");
    app.keys("<C-w>v");
    assert_eq!(app.effects, []);
    assert_eq!(app.views(), ["steps", "steps*"]);
    // Also in the next run of the app.
    let mut desk = Desk::new(Some(&app.desk.save()));
    assert_eq!(
        desk.set_machines(machines()).effects,
        [Effect::AskQuestion(mac("3"))]
    );
    app.keys("qq");
    assert_eq!(app.views(), ["1 chat*"]);

    let mut app = App::on(mac("2"), Typing::Shell);
    app.runs("agent.steps");
    assert_eq!(app.message(), "Its terminal shows all of this session");
}

#[test]
fn both_halves_of_split_steps_are_held() {
    let mut app = talking();
    app.keys("<Space>ax<C-w>v");
    assert_eq!(app.views(), ["steps", "steps*"]);
    let held = |app: &App| -> Vec<WindowId> {
        let held = app.shown().tabs.remove(0).held.into_iter();
        held.map(|held| held.window).collect()
    };
    let windows = app.shown().windows.into_iter().map(|window| window.id);
    assert_eq!(held(&app), windows.collect::<Vec<_>>());
    app.keys("q");
    assert_eq!(app.views(), ["steps*"], "the half goes, no session comes");
}

#[test]
fn files_have_icons_and_a_heading_its_counts() {
    let mut app = App::on(mac("1"), Typing::Normal);
    let target = |path: &str| {
        Some(Target::File {
            path: path.into(),
            line: None,
        })
    };
    let line = |kind, target| TextLine {
        kind,
        target,
        added: Some(5),
        detail: "412 B".into(),
        ..TextLine::default()
    };
    let lines = vec![
        line(LineKind::Heading, target("a.rs")),
        line(LineKind::Plain, target("a.rs")),
        line(LineKind::Plain, Some(Target::Folder { path: "src".into() })),
    ];
    let icons = |app: &App| -> Vec<_> {
        let lines = app.desk.lines(1, 0, 9);
        lines.into_iter().map(|line| line.icon).collect()
    };
    app.runs("diff.show");
    app.desk.set_text(
        1,
        Text {
            lines: lines.clone(),
            line: 0,
        },
    );
    assert_eq!(icons(&app), [Some("file-code".into()), None, None]);
    assert_eq!(app.desk.lines(1, 0, 1)[0].added, Some(5));
    assert_eq!(app.desk.lines(1, 0, 1)[0].detail, "412 B");
    app.runs("file.tree");
    app.desk.set_text(1, Text { lines, line: 0 });
    let code = || Some("file-code".to_string());
    assert_eq!(icons(&app), [code(), code(), Some("folder".into())]);
}

#[test]
fn a_conversation_is_searched() {
    let mut app = talking();
    app.keys("?");
    assert_eq!(app.types("テスト"), []);
    assert_eq!(app.types("TEST"), []);
    assert_eq!(app.types("test"), [Effect::Reveal { window: 1, seq: 3 }]);
    app.keys("<Esc>");
    assert_eq!(app.window().block, Some(38));
    app.keys("/");
    app.types("もう");
    app.keys("<CR>");
    assert_eq!(app.window().block, Some(34));
    assert_eq!(app.message(), "");
    app.keys("n");
    assert_eq!(app.window().block, Some(34));
}

#[test]
fn the_keyboard_returns_to_the_agent() {
    let mut app = talking();
    app.keys("i");
    assert_eq!(app.window().part, Part::Composer);
    app.keys("x");
    assert_eq!(app.got(), "1: x");
    app.clicks(Click::Window {
        window: 1,
        part: Part::Reading,
    });
    assert_eq!(app.window().part, Part::Reading);
    app.clicks(Click::File {
        window: 1,
        path: "src/a.rs".into(),
        line: Some(3),
    });
    assert_eq!(app.views(), ["file src/a.rs*"]);
    app.desk.set_text(1, text(&["1", "2", "3"]));
    assert_eq!(app.at(), (2, 0));
    app.keys("q");
    assert_eq!(app.views(), ["1 chat*"]);
}

#[test]
fn a_conversation_scrolls_from_the_agents_field_with_a_key_for_everywhere() {
    let mut app = talking();
    app.keys("i");
    app.desk
        .configure("[keys.always]\n\"<S-Up>\" = \"read.half_up\"\n");
    let up = Effect::Scroll {
        window: 1,
        by: Scroll::HalfPages(-1),
    };
    assert_eq!(app.keys("<S-Up>"), [up]);
    assert_eq!(app.window().part, Part::Composer);
    assert_eq!(app.got(), "");
}

#[test]
fn the_cursor_of_a_text_is_where_it_was_asked_for() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.runs("diff.show");
    app.desk.set_text(
        1,
        Text {
            line: 99,
            ..text(&["a", "b"])
        },
    );
    assert_eq!(app.window().cursor, Some(Position { line: 1, column: 0 }));
}

#[test]
fn h_and_l_fold_and_unfold_a_conversation() {
    let mut app = talking();
    app.desk.scrolled(1, 3);
    app.keys("l");
    assert_eq!(app.window().unfolded, [3]);
    app.keys("jl");
    assert_eq!(app.window().opened, [3]);
    app.keys("h");
    assert_eq!(app.window().opened, Vec::<u64>::new());
    assert_eq!(app.window().unfolded, [3], "one level at a time");
    app.keys("hh");
    assert_eq!(app.window().unfolded, Vec::<u64>::new());
}

#[test]
fn h_and_l_walk_the_folders() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.runs("file.tree");
    let mut list = text(&["src/", "README.md"]);
    let (folder, file) = ("src".to_string(), "README.md".to_string());
    list.lines[0].target = Some(Target::Folder { path: folder });
    list.lines[1].target = Some(Target::File {
        path: file,
        line: None,
    });
    app.desk.set_text(app.focus(), list);
    app.keys("l");
    assert_eq!(app.views(), ["files src*"]);
    app.desk.set_text(app.focus(), text(&["main.rs"]));
    app.keys("h");
    assert_eq!(app.views(), ["files *"]);
}

/// What goes to the agent of session `1` when its message is sent.
fn message(app: &mut App) -> String {
    app.desk.drafts[&mac("1")].editor.whole()
}

#[test]
fn a_change_is_commented_on_line_by_line_before_anything_is_sent() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.runs("diff.show");
    let line = |text: &str, kind, line| TextLine {
        text: text.into(),
        kind,
        target: Some(Target::File {
            path: "src/a.rs".into(),
            line,
        }),
        ..TextLine::default()
    };
    let lines = vec![
        line("src/a.rs", LineKind::Heading, None),
        line("fn a() {", LineKind::Plain, Some(7)),
        line("    b();", LineKind::Removed, Some(8)),
        line("    c();", LineKind::Added, Some(8)),
        line("}", LineKind::Plain, Some(9)),
    ];
    app.desk.set_text(app.focus(), Text { lines, line: 0 });
    app.keys("jVjjc");
    assert_eq!(app.shown().prompt.unwrap().label, "Comment");
    app.types("why c?");
    assert_eq!(app.keys("<CR>"), [], "nothing is sent");
    assert_eq!(app.message(), "Added to your message to omp  miniphant");
    assert_eq!(app.views(), ["diff*"], "one reads on");
    assert_eq!(app.mode(), Mode::Normal);
    let first = "`src/a.rs:7-8`\n```diff\n fn a() {\n-    b();\n+    c();\n```\nwhy c?";
    assert_eq!(message(&mut app), first);
    // The next one stands below it, also without a word to it.
    app.keys("Gc<CR>");
    let second = "`src/a.rs:9`\n```diff\n }\n```";
    assert_eq!(message(&mut app), format!("{first}\n\n{second}"));
    // `<Esc>` adds nothing.
    app.keys("c");
    app.types("never mind");
    app.keys("<Esc>");
    assert_eq!(message(&mut app), format!("{first}\n\n{second}"));
}

#[test]
fn a_comment_is_there_when_one_goes_back_to_the_agent() {
    let comments = |app: &mut App| {
        app.runs("diff.show");
        let mut diff = text(&["fn a() {"]);
        diff.lines[0].target = Some(Target::File {
            path: "a.rs".into(),
            line: Some(1),
        });
        app.desk.set_text(app.focus(), diff);
        app.keys("c");
        app.types("what for?");
    };
    let mut app = App::on(mac("1"), Typing::Normal);
    comments(&mut app);
    app.keys("<CR>q");
    assert_eq!(app.views(), ["1 chat*"], "it showed its terminal before");
    assert!(app.written().0.ends_with("what for?"));

    // One without a conversation has no place for it.
    let mut app = App::on(mac("1"), Typing::Normal);
    app.session(&mac("1"), |info| {
        info.chat = false;
        true
    });
    comments(&mut app);
    assert_eq!(app.shown().prompt, None);
    assert_eq!(app.message(), "Its terminal shows all of this session");

    // One that ended meanwhile gets none, and the words are not lost.
    let mut app = App::on(mac("1"), Typing::Normal);
    comments(&mut app);
    app.session(&mac("1"), |_| false);
    let effects = app.keys("<CR>").to_vec();
    let [Effect::Copy(copied)] = &effects[..] else {
        panic!("{effects:?}")
    };
    assert!(copied.ends_with("what for?"), "{copied}");
    assert_eq!(app.shown().prompt, None);
    assert!(app.message().starts_with("Copied"));
}

#[test]
fn a_file_a_folder_a_message_and_a_shell_are_quoted() {
    let quote = |app: &mut App| {
        app.keys("c<CR>");
        let quoted = message(app);
        app.desk.drafts.clear();
        quoted
    };
    let mut app = App::on(mac("1"), Typing::Normal);
    let view = View::File {
        session: mac("1"),
        path: "docs/a.md".into(),
    };
    app.desk.open_view(view, None, Where::Here, &mut Vec::new());
    app.desk
        .set_text(app.focus(), text(&["Run:", "```", "make", "```"]));
    app.keys("jVG");
    assert_eq!(
        quote(&mut app),
        "`docs/a.md:2-4`\n````md\n```\nmake\n```\n````"
    );
    // Many lines are read by the agent itself.
    app.desk.set_text(app.focus(), text(&["line"; 80]));
    app.keys("ggVG");
    assert_eq!(quote(&mut app), "`docs/a.md:1-80`\n");
    let view = View::File {
        session: mac("1"),
        path: "Makefile".into(),
    };
    app.desk.open_view(view, None, Where::Here, &mut Vec::new());
    app.desk.set_text(app.focus(), text(&["line"; 80]));
    app.keys("ggVG");
    assert_eq!(quote(&mut app), "`Makefile:1-80`\n");
    app.runs("diff.show");
    let mut diff = text(&["line"; 80]);
    for (line, number) in diff.lines.iter_mut().zip(1..) {
        line.target = Some(Target::File {
            path: "a.rs".into(),
            line: Some(number),
        });
    }
    app.desk.set_text(app.focus(), diff);
    app.keys("ggVG");
    assert_eq!(quote(&mut app), "`a.rs:1-80`\n");

    app.runs("file.tree");
    let mut list = text(&["docs/"]);
    let path = "docs".to_string();
    list.lines[0].target = Some(Target::Folder { path });
    app.desk.set_text(app.focus(), list);
    assert_eq!(quote(&mut app), "`docs/`");

    let mut app = talking();
    app.keys("gg");
    assert_eq!(quote(&mut app), "> 直して");

    // Of a shell: to the agent whose shell it is.
    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("<Space>tt");
    app.desk.opened(app.focus(), mac("2"));
    app.says(&mac("2"), Typing::Shell);
    app.keys("<Esc>");
    app.desk.set_text(app.focus(), text(&["$ make", "error"]));
    app.keys("Vj");
    assert_eq!(quote(&mut app), "```\n$ make\nerror\n```");

    // Else to one that works in the same folder.
    let mut app = App::on(mac("2"), Typing::Shell);
    app.keys("<Esc>");
    app.desk.set_text(app.focus(), text(&["error"]));
    app.keys("c");
    assert_eq!(app.shown().prompt, None);
    assert_eq!(
        app.message(),
        "␣an starts an agent in this folder, to send it to"
    );
    app.desk.open(mac("1"));
    app.session(&mac("1"), |info| {
        info.cwd = Some("/Users/me/repo/dotfiles".into());
        true
    });
    app.desk.open(mac("2"));
    app.keys("<Esc>");
    app.desk.set_text(app.focus(), text(&["error"]));
    assert_eq!(quote(&mut app), "```\nerror\n```");
}

#[test]
fn of_a_long_conversation_only_the_end_is_handed_in() {
    let mut app = talking();
    let said = |seq| block(seq, false, "more");
    app.desk.scrolled(1, 3);
    app.keys("ljl");
    assert_eq!(app.window().opened, [3]);
    app.desk
        .set_step_detail(&mac("1"), 3, Some(StepDetail::default()));
    let response = app.desk.set_blocks(&mac("1"), 4, vec![said(38), said(39)]);
    assert_eq!(response.effects, []);
    let seqs = |app: &App| -> Vec<u64> {
        let blocks = app.desk.blocks[&mac("1")].iter();
        blocks.map(|block| block.seq).collect()
    };
    assert_eq!(seqs(&app), [1, 3, 34, 35, 38, 39]);
    assert_eq!(app.window().opened, [3], "what stays is as it was");
    app.desk.set_blocks(&mac("1"), 1, vec![said(3)]);
    assert_eq!(seqs(&app), [1, 3]);
    assert_eq!(app.window().opened, Vec::<u64>::new());
}
