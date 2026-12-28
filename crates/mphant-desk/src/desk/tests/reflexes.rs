//! Keys typed out of habit do no harm.

use super::compose::{info, input, question};
use super::*;

const LONG: Duration = Duration::from_secs(1);

/// The agent wants to know whether it may run something.
fn asked() -> App {
    let mut app = App::talk();
    app.terminal(&mac("1"), info(input(20, 28, true)));
    app.desk.set_question(&mac("1"), Some(question("a")));
    assert!(app.window().question.is_some());
    app
}

/// Nothing was typed for a while.
fn pauses(app: &mut App) {
    app.desk.typed_at = Instant::now().checked_sub(LONG);
    app.desk.last_key = Instant::now().checked_sub(LONG);
    app.desk.mistyped = None;
}

fn working(mut app: App) -> App {
    app.status_of(&mac("1"), Status::Working);
    app
}

#[test]
fn escape_never_stops_an_agent_and_says_what_does() {
    let mut app = working(App::writing());
    app.writes("draft");
    assert_eq!(app.keys("<Esc><Esc>"), []);
    assert_eq!(app.message(), "^c or ␣as stops the agent");
    assert_eq!(app.keys("<Esc><Esc><Esc>"), []);
    assert_eq!(app.keys("d<Esc>"), []);
    assert_eq!(app.message(), "", "that gave up the operator");
    assert_eq!(app.field(), "draft");
    app.keys("<C-w>k<Esc>");
    assert_eq!(app.keys("<Esc>"), []);
    assert_eq!(app.message(), "^c or ␣as stops the agent");
    app.status_of(&mac("1"), Status::Idle);
    app.keys("j<Esc><Esc>");
    assert_eq!(app.message(), "", "there is nothing to stop");
}

#[test]
fn control_c_in_normal_stops_the_agent_and_leaves_the_draft() {
    let mut app = working(App::writing());
    app.writes("draft");
    app.keys("<Esc>");
    assert_eq!(app.keys("d<C-c>"), [], "that gave up the operator");
    assert_eq!(app.keys("<C-c>"), [Effect::Stop(mac("1"))]);
    assert_eq!(app.field(), "draft");
    app.keys("<C-w>k");
    assert_eq!(app.keys("<C-c>"), [Effect::Stop(mac("1"))]);
    app.status_of(&mac("1"), Status::Idle);
    assert_eq!(app.keys("<C-c>"), []);
}

#[test]
fn after_an_answer_one_is_in_the_mode_one_came_in() {
    let answers = |app: &mut App, session: &str| {
        pauses(app);
        let effects = app.keys("1").to_vec();
        assert!(
            matches!(effects[..], [Effect::Answer { .. }]),
            "{effects:?}"
        );
        app.desk.set_question(&mac(session), None);
        app.terminal(&mac(session), info(input(26, 28, false)));
        app.status_of(&mac(session), Status::Working);
    };
    // From Normal, to one that waits: the next command is no text.
    let mut app = App::talk();
    app.desk.chats.insert(mac("3"), true);
    app.keys("<Space>aa");
    app.terminal(&mac("3"), info(input(20, 28, true)));
    app.desk.set_question(&mac("3"), Some(question("a")));
    assert_eq!(app.views(), ["3 chat*"]);
    answers(&mut app, "3");
    assert_eq!(app.mode(), Mode::Normal);
    app.hits("<Space>bb");
    assert_eq!(app.views(), ["1 chat*"]);
    // One that was there before one came.
    let mut app = App::talk();
    app.desk.chats.insert(mac("3"), true);
    app.terminal(&mac("3"), info(input(20, 28, true)));
    app.desk.set_question(&mac("3"), Some(question("a")));
    app.keys("<Space>aa");
    answers(&mut app, "3");
    assert_eq!(app.mode(), Mode::Normal);
    // One wrote there before one went elsewhere.
    let mut app = App::talk();
    app.desk.chats.insert(mac("3"), true);
    app.desk.open(mac("3"));
    app.terminal(&mac("3"), info(input(26, 28, false)));
    app.keys("i");
    assert_eq!(app.mode(), Mode::Insert);
    app.runs("session.alternate");
    assert_eq!(
        (app.views(), app.mode()),
        (vec!["1 chat*".into()], Mode::Normal)
    );
    app.terminal(&mac("3"), info(input(20, 28, true)));
    app.desk.set_question(&mac("3"), Some(question("a")));
    app.keys("<Space>aa");
    answers(&mut app, "3");
    assert_eq!(app.mode(), Mode::Normal);
    // While one writes, one goes on writing.
    let mut app = App::writing();
    app.writes("half a");
    app.terminal(&mac("1"), info(input(20, 28, true)));
    app.desk.set_question(&mac("1"), Some(question("a")));
    app.looks();
    app.clicks(Click::Choice {
        window: 1,
        index: 0,
    });
    assert!(matches!(app.effects[..], [Effect::Answer { .. }]));
    app.desk.set_question(&mac("1"), None);
    app.terminal(&mac("1"), info(input(26, 28, false)));
    assert_eq!((app.mode(), app.field().as_str()), (Mode::Insert, "half a"));
    // And from Normal in the same session.
    let mut app = asked();
    answers(&mut app, "1");
    assert_eq!(app.mode(), Mode::Normal);
}

#[test]
fn what_control_c_took_from_the_field_comes_back() {
    let mut app = App::writing();
    app.writes("a long message");
    let draft = app.draft();
    app.desk.attached(draft, "a.png", "/tmp/a.png", 3);
    app.keys("<C-c>");
    assert_eq!(app.written(), (String::new(), vec![]));
    app.keys("<Esc>u");
    let file = vec!["/tmp/a.png".into()];
    assert_eq!(app.written(), ("a long message".into(), file));

    // Also when something else was written since.
    app.keys("A<C-c>");
    app.writes("other");
    app.keys("<Esc>uu");
    assert_eq!(app.field(), "a long message");
    app.keys("<C-r><C-r>");
    assert_eq!(app.field(), "other");
}

#[test]
fn control_keys_without_a_meaning_never_reach_the_agent() {
    let mut app = App::writing();
    app.writes("draft");
    app.keys("<Esc>");
    for key in ('a'..='z')
        .map(Key::ctrl)
        // `<C-o>` goes back.
        .filter(|key| ![Key::ctrl('w'), Key::ctrl('o')].contains(key))
    {
        app.press(key);
        assert_eq!(
            app.effects
                .iter()
                .find(|effect| matches!(effect, Effect::Press { .. })),
            None,
            "{key}"
        );
        app.keys("<Esc>");
        assert_eq!(app.views(), ["1 chat*"], "{key}");
    }
    for keys in ["<A-p>", "<A-x>", "<C-g>", "<C-Space>"] {
        assert_eq!(app.keys(keys), [], "{keys}");
    }
    assert_eq!((app.got().as_str(), app.field().as_str()), ("", "draft"));
}

#[test]
fn a_word_typed_on_a_card_answers_nothing() {
    for word in [
        "ls<CR>",
        "no<CR>",
        "quit<CR>",
        "exit<CR>",
        "yes<CR>",
        "a1<CR>",
        "make<Space>1<CR>",
        "join<CR>",
        "kill<CR>",
        "Later<CR>",
        "gg<CR>",
        "<Esc><CR>",
        "zz2",
        "?1",
    ] {
        let mut app = asked();
        pauses(&mut app);
        let effects = app.hits(word).to_vec();
        assert_eq!(effects, [], "{word}");
        assert!(app.window().question.is_some(), "{word}");
        assert_eq!(app.views(), ["1 chat*"], "{word}");
        // After a pause it is armed again.
        pauses(&mut app);
        assert!(matches!(app.keys("1"), [Effect::Answer { .. }]), "{word}");
    }
}

#[test]
fn no_word_answers_a_card() {
    // Letters that look random, the same in every run.
    let mut seed = 11_u32;
    let mut roll = |most: u32| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (seed >> 16) % most
    };
    let mut app = asked();
    for _ in 0..300 {
        let length = 2 + roll(8);
        let word: String = (0..length)
            .map(|_| char::from(b'a' + roll(26) as u8))
            .collect();
        // Those two choose an answer, for Enter to give.
        if word.chars().all(|c| "jk".contains(c)) {
            continue;
        }
        pauses(&mut app);
        let effects = app.hits(&format!("{word}<CR>")).to_vec();
        assert_eq!(effects, [], "{word}");
        assert!(app.window().question.is_some(), "{word}");
    }
}

#[test]
fn a_moments_thought_runs_nothing() {
    let mut app = App::reading(&["one", "two"]);
    app.keys("y");
    app.waits();
    assert_eq!((app.effects.len(), app.wait_ms), (0, None), "however long");
    assert!(!app.shown().hints.is_empty());
    app.keys("j");
    assert_eq!(app.copied(), "one\ntwo");

    let mut app = App::talk();
    let said = Block {
        seq: 1,
        text: "Here:\n```\nls\n```".into(),
        code: vec!["ls".into()],
        ..Block::default()
    };
    app.desk.set_blocks(&mac("1"), 0, vec![said]);
    app.keys("<C-w>ky");
    app.waits();
    assert_eq!(app.effects, [], "the message is not copied");
    app.keys("c");
    assert_eq!(app.copied(), "ls");
    app.keys("y");
    app.waits();
    assert_eq!(app.keys("x"), []);
    assert_eq!(app.shown().status.pending, "", "it gave up");
}

#[test]
fn the_answer_that_changes_nothing_is_the_chosen_one() {
    let mut app = App::on(mac("1"), Typing::Normal);
    for session in ["1", "2"] {
        app.status_of(&mac(session), Status::Working);
    }
    app.keys("<Space>s");
    app.keys("ggVGd");
    let Some(crate::Sheet::End(card)) = app.shown().sheet else {
        panic!("it asks");
    };
    let last = card.choices.len() as u32 - 1;
    assert_eq!(card.chosen, Some(last));
    assert_eq!(card.choices[last as usize].label, "Let them go on");
    assert_eq!(app.keys("<CR>"), []);
    assert!(app.shown().sheet.is_none());
    // The one that ends is a key away.
    app.keys("<Esc>");
    app.runs("sidebar.focus");
    app.keys("ggVGd");
    let ended = app.keys("k<CR>").to_vec();
    assert!(!ended.is_empty() && ended.iter().all(|e| matches!(e, Effect::Close(_))));
}

#[test]
fn escape_from_the_text_to_a_card_says_normal_for_what_comes_after_it() {
    let mut app = App::writing();
    app.writes("half a");
    app.terminal(&mac("1"), info(input(20, 28, true)));
    app.desk.set_question(&mac("1"), Some(question("a")));
    // Also right after a letter.
    assert_eq!(app.keys("<Esc>"), []);
    pauses(&mut app);
    assert!(matches!(app.keys("1"), [Effect::Answer { .. }]));
    app.desk.set_question(&mac("1"), None);
    app.terminal(&mac("1"), info(input(26, 28, false)));
    assert_eq!(app.field(), "half a");
    assert_eq!(app.mode(), Mode::Normal);
}

#[test]
fn control_d_in_a_picker_scrolls() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.runs("help.commands");
    assert_eq!(app.keys("<C-d>"), []);
    let down = app.picker().chosen;
    assert!(down > 1);
    app.keys("<C-u>");
    assert_eq!(app.picker().chosen, 0);
    app.keys("<C-u>");
    assert_eq!(app.picker().chosen, 0, "it stops at the ends");
    app.keys("<Esc>");

    app.runs("session.find");
    app.types("dotfiles");
    assert_eq!(app.keys("<C-d>"), []);
    assert_eq!(app.keys("<C-x>"), [Effect::Close(mac("2"))]);
    app.types("train");
    assert_eq!(app.keys("<C-x>"), []);
    let said = app.picker().footnote;
    assert!(said.contains("still working"), "{said}");
}

#[test]
fn enter_after_leaving_a_shells_text_runs_nothing() {
    let mut app = App::on(mac("2"), Typing::Shell);
    app.keys("rm<Space>x<Esc>");
    app.desk.set_text(1, text(&["$ rm x"]));
    app.got();
    app.keys("<CR>");
    assert_eq!(app.got(), "");
    app.keys("q<CR>");
    assert_eq!(app.got(), "");
    assert!(!app.window().frozen);
    app.keys("<Esc>i<CR>");
    assert_eq!(app.got(), "2: <CR>", "that was meant");
}

#[test]
fn what_is_selected_in_a_list_ends_with_one_key() {
    for key in ["d", "x"] {
        for list in ["sidebar.focus", "session.overview"] {
            let mut app = App::on(mac("1"), Typing::Normal);
            app.runs(list);
            app.keys("gg");
            while app.desk.session_here() != Some(mac("1")) {
                app.keys("j");
            }
            assert_eq!(
                app.keys(&format!("V{key}")),
                [Effect::Close(mac("1"))],
                "{key} {list}"
            );
        }
    }
}

#[test]
fn the_list_of_a_new_split_lets_the_window_keys_through() {
    for (split, keys) in [
        ("<C-w>v", "<C-w>h"),
        ("<C-w>v", "<C-h>"),
        ("<C-w>v", "<C-w><C-h>"),
        ("<C-w>v", "<C-w>l"),
        ("<C-w>v", "<C-l>"),
        ("<C-w>s", "<C-w>k"),
        ("<C-w>s", "<C-k>"),
        ("<C-w>s", "<C-j>"),
        ("<C-w>v", "<C-w>c"),
        ("<C-w>v", "<C-w>q"),
        ("<C-w>v", "<C-w>p"),
    ] {
        let mut app = App::on(mac("1"), Typing::Normal);
        let frame = app.window().frame;
        app.keys(split);
        assert!(app.shown().picker.is_some());
        app.keys(keys);
        assert_eq!(app.shown().picker, None, "{split}{keys}");
        assert_eq!(app.views(), ["1*"], "{split}{keys}");
        assert_eq!(app.window().frame, frame);
    }
    // To a third one, over the one it was split from.
    let mut app = App::on(mac("1"), Typing::Normal);
    app.runs("diff.show");
    let first = app.focus();
    app.keys("<C-w>v:");
    app.types("b 2");
    app.keys("<CR>");
    app.runs("window.vsplit");
    app.keys("<C-w>2h");
    assert_eq!((app.focus(), app.shown().picker), (first, None));
    assert_eq!(app.views(), ["diff*", "2"]);
    // Taken back halfway the list is still there.
    let mut app = App::on(mac("1"), Typing::Normal);
    app.keys("<C-w>v<C-w><Esc>");
    assert!(app.shown().picker.is_some());
    app.keys("<CR>");
    assert_eq!(app.shown().windows.len(), 2);
}

#[test]
fn enter_reads_on_before_it_allows_what_was_not_on_show() {
    let mut app = asked();
    app.cut_off = true;
    app.lays_out();
    pauses(&mut app);
    let label = |app: &App| {
        let keys = app.shown().status.moment;
        let enter = keys.into_iter().find(|key| key.command == "card.answer");
        enter.expect("Enter is named").text
    };
    let page = [Effect::ScrollCard {
        window: Some(app.focus()),
        by: crate::Scroll::HalfPages(2),
    }];
    assert_eq!(label(&app), "read on");
    assert_eq!(app.window().question.unwrap().scroll_keys.on, "↩");
    assert_eq!(app.keys("<CR>"), page);
    // Another answer that is marked is not given either.
    assert_eq!(app.keys("j<CR>"), page);
    assert_eq!(app.window().question.unwrap().chosen, 1);
    app.keys("k");
    // The end of it comes into view, and may go out of it again.
    app.cut_off = false;
    app.lays_out();
    app.cut_off = true;
    app.lays_out();
    assert_eq!(label(&app), "give it");
    assert_eq!(app.window().question.unwrap().scroll_keys.on, "");
    assert!(matches!(app.keys("<CR>"), [Effect::Answer { .. }]));
    // The next one is read anew; before it was laid out nothing is allowed.
    let mut app = asked();
    pauses(&mut app);
    app.cut_off = true;
    let key = key::parse("<CR>").unwrap()[0];
    assert_eq!(app.desk.key(key, 0).effects, page);
    // What was laid out before says nothing of this one.
    let window = app.focus();
    assert!(!app.desk.set_card_view(window, "another", true));
    assert_eq!(app.keys("<CR>"), page);
    // A number is meant for its answer.
    assert!(matches!(app.keys("1"), [Effect::Answer { .. }]));
}

// ── A question that comes up while somebody writes ────────────────────

fn asks(app: &mut App, seen: &str) {
    app.desk.set_question(&mac("1"), Some(question(seen)));
}

/// In Vim's modes and without them, in the text field.
fn fields() -> [App; 2] {
    let mut plain = App::talk();
    plain.desk.configure("keyboard = \"standard\"\n");
    [App::writing(), plain]
}

fn answers(effects: &[Effect]) -> bool {
    matches!(effects, [Effect::Answer { .. }])
}

fn dialog(app: &mut App) {
    app.terminal(&mac("1"), info(input(20, 28, true)));
}

/// The agent goes on.
fn goes_on(app: &mut App) -> Vec<Effect> {
    app.desk.set_question(&mac("1"), None);
    app.terminal(&mac("1"), info(input(26, 28, false))).to_vec()
}

#[test]
fn a_question_takes_no_key_from_who_writes() {
    for mut app in fields() {
        // Before it, at it and after it, however long that takes.
        app.hits("make 1".replace(' ', "<Space>").as_str());
        dialog(&mut app);
        app.hits("a");
        asks(&mut app, "q1");
        app.hits("2y");
        app.looks();
        assert_eq!(app.hits("j<Space>1"), []);
        assert_eq!(app.field(), "make 1a2yj 1");
        let card = app.window().question.expect("it stands over the field");
        assert_eq!(
            (card.writing, card.chosen),
            (true, 2),
            "no answer is marked"
        );
        let moment = app.shown().status.moment;
        let enter = moment.iter().find(|key| key.command == "insert.send");
        assert_eq!(enter.unwrap().text, "send after the answer");
        assert_eq!(app.mode(), Mode::Insert);
        let line = app.window().notice.expect("it says how one gets there");
        assert_eq!(
            line.text.to_lowercase(),
            "esc goes to the question: your text stays, nothing stops"
        );

        // Enter answers nothing, and sends once the agent takes it.
        app.looks();
        assert_eq!(app.hits("<CR><CR>"), []);
        let says = ["Sent as soon as the question is answered"];
        assert_eq!(app.composer().about, says);
        assert_eq!(app.field(), "make 1a2yj 1");
        app.keys("<Esc>");
        assert_eq!(app.mode(), Mode::Normal);
        assert!(app.window().composer.is_none());
        let line = app.window().notice.expect("it says how one gets back");
        assert!(line.text.starts_with("Go back to your text with "));
        assert_eq!(app.window().question.unwrap().chosen, 0);
        assert_eq!(app.keys("1"), [], "the pause comes first");
        assert_eq!(app.message(), "Press it again to answer");
        app.looks();
        assert!(answers(app.keys("1")));
        let sent = Effect::Send {
            session: mac("1"),
            text: "make 1a2yj 1".into(),
        };
        assert!(goes_on(&mut app).contains(&sent));
        assert_eq!(app.field(), "");
    }
}

#[test]
fn who_writes_on_after_enter_has_not_sent_yet() {
    for mut app in fields() {
        app.hits("one");
        dialog(&mut app);
        asks(&mut app, "q1");
        app.hits("<CR>");
        app.hits("two");
        assert_eq!(goes_on(&mut app), []);
        assert_eq!(app.field(), "onetwo");
    }
}

#[test]
fn a_field_that_was_emptied_gives_way_after_a_moment() {
    for mut app in fields() {
        app.hits("a");
        dialog(&mut app);
        asks(&mut app, "q1");
        app.keys("<C-u>");
        assert_eq!((app.field().as_str(), app.mode()), ("", Mode::Insert));
        assert_eq!(app.keys("<CR>"), []);
        app.waits();
        assert!(app.window().composer.is_none());
        // The question stood there all the while, and nobody typed.
        assert!(answers(app.keys("<CR>")));
    }
}

#[test]
fn enter_in_an_empty_field_delays_a_card_by_half_a_second() {
    for mut app in fields() {
        dialog(&mut app);
        app.keys("<CR>");
        asks(&mut app, "q1");
        for _ in 0..3 {
            Instant::pass(Duration::from_millis(200));
            assert_eq!(app.keys("<CR>"), []);
            assert_eq!(app.message(), "Press it again to answer");
        }
        // Also when the app's timer has not fired yet.
        app.looks();
        assert!(answers(app.keys("<CR>")));
    }
}

#[test]
fn a_click_leads_from_the_text_to_the_card_and_back() {
    for mut app in fields() {
        app.hits("half");
        dialog(&mut app);
        asks(&mut app, "q1");
        for has_field in [false, true] {
            app.clicks(Click::Screen { window: 1 });
            assert_eq!(app.window().composer.is_some(), has_field);
            assert!(app.window().popup.is_none());
        }
        assert_eq!(app.field(), "half");
    }
}

#[test]
fn an_input_method_keeps_its_field() {
    for mut app in fields() {
        // It has the letter, and the field does not tell of it yet.
        app.keys("k");
        dialog(&mut app);
        app.looks();
        asks(&mut app, "q1");
        app.looks();
        assert!(app.window().composer.is_some());
        app.writes("書いた");
        app.looks();
        assert_eq!(app.keys("<CR>"), []);
        assert_eq!(app.field(), "書いた");
    }
}

#[test]
fn in_normal_mode_the_text_keeps_the_keys_until_escape() {
    let mut app = App::writing();
    app.writes("one two");
    app.keys("<Esc>");
    dialog(&mut app);
    asks(&mut app, "q1");
    app.looks();
    assert_eq!(app.keys("0dw"), []);
    assert_eq!((app.field().as_str(), app.mode()), ("two", Mode::Normal));
    assert_eq!(app.keys("<CR>"), []);
    assert_eq!(app.composer().about.len(), 1);
    // Out of what is begun first, then to the card, and back again.
    app.keys("v<Esc>");
    assert!(app.window().composer.is_some());
    app.keys("<Esc>");
    assert!(app.window().composer.is_none());
    app.keys("<Esc>");
    assert_eq!(app.field(), "two");
    app.keys("<Esc>");
    app.looks();
    assert!(answers(app.keys("2")));
}

#[test]
fn no_key_from_before_a_question_answers_it() {
    for (at, mut app) in fields().into_iter().enumerate() {
        dialog(&mut app);
        asks(&mut app, "q1");
        // Held down, or typed on in a rhythm.
        for _ in 0..30 {
            assert_eq!(app.keys("<CR>"), [], "{at}");
            Instant::pass(Duration::from_millis(100));
        }
        for key in ["1", "2", "<CR>", "<Tab>"] {
            assert_eq!(app.keys(key), [], "{key}");
        }
        assert!(app.window().popup.is_none());
        app.looks();
        assert!(answers(app.keys("1")));
    }
}

#[test]
fn the_first_letters_after_a_question_stay_in_the_field() {
    for mut app in fields() {
        dialog(&mut app);
        asks(&mut app, "q1");
        app.keys("j");
        app.hits("ust<Space>do<CR>");
        assert_eq!(app.field(), "just do");
    }
    // Vim's Normal mode writes nothing.
    let mut app = asked();
    app.keys("jw");
    assert!(app.window().composer.is_none());
}

#[test]
fn another_question_counts_as_new() {
    for mut app in fields() {
        dialog(&mut app);
        asks(&mut app, "q1");
        app.looks();
        asks(&mut app, "q2");
        for key in ["<CR>", "1"] {
            assert_eq!(app.keys(key), [], "{key}");
        }
        let click = Click::Choice {
            window: 1,
            index: 0,
        };
        assert_eq!(app.clicks(click.clone()), []);
        app.looks();
        assert!(answers(app.clicks(click)));

        // Who went to the one before writes on beside this one.
        goes_on(&mut app);
        app.hits("half");
        dialog(&mut app);
        asks(&mut app, "q3");
        app.keys("<Esc>");
        app.looks();
        asks(&mut app, "q4");
        assert!(app.window().question.unwrap().writing);
        app.looks();
        assert_eq!(app.keys("<CR>"), []);
    }
}

#[test]
fn a_dialog_in_the_agents_terminal_gets_nothing_of_what_was_typed() {
    let terminal = |app: &mut App, is_dialog| {
        app.terminal(&mac("1"), info(input(20, 28, is_dialog)));
        app.got()
    };
    // The terminal itself, and the overlay of it.
    let mut overlay = App::writing();
    overlay.runs("agent.dialog");
    assert!(overlay.window().popup.is_some());
    for mut app in [App::on(mac("1"), Typing::Plain), overlay] {
        terminal(&mut app, false);
        app.keys("fix");
        assert_eq!(terminal(&mut app, true), "1: fix");
        app.keys("<Space>1<CR>");
        assert_eq!(app.got(), "");
        app.looks();
        app.keys("1");
        assert_eq!(app.got(), "1: 1");
        // Of a dialog that a key other than text opened, all is the user's.
        terminal(&mut app, false);
        app.looks();
        app.keys("<CR>");
        terminal(&mut app, true);
        app.keys("2");
        assert_eq!(app.got(), "1: 2");
    }
}
