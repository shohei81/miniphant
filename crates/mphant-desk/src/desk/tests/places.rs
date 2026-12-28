//! The places a window showed, and the way back there.

use super::*;

/// Numbers that look random, the same ones each time.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) as usize % sides
    }
}

/// Where the keyboard is, and what is there.
type Here = (WindowId, View, Option<Position>, Option<u64>);

impl App {
    /// Hands in what was asked for: lines that each open a file.
    fn loads(&mut self) {
        for effect in std::mem::take(&mut self.effects) {
            if let Effect::Load { window, .. } = effect {
                let line = |at: u32| TextLine {
                    text: format!("line {at}"),
                    target: Some(Target::File {
                        path: format!("f{}.rs", at / 10),
                        line: Some(at),
                    }),
                    ..TextLine::default()
                };
                let lines = (0..60).map(line).collect();
                self.desk.set_text(window, Text { lines, line: 0 });
            }
        }
    }

    /// The hub ends what it was told to.
    fn loads_all(&mut self) {
        obeys(self, "", "");
        self.loads();
    }

    /// Presses keys, and what they ask for comes.
    fn goes(&mut self, keys: &str) {
        self.keys(keys);
        self.loads();
    }

    fn does(&mut self, command: &str) {
        self.runs(command);
        self.loads();
    }

    fn here(&self) -> Here {
        let window = self.window();
        (window.id, window.view, window.cursor, window.block)
    }

    fn goes_to(&mut self, session: SessionRef) {
        let split = false;
        self.clicks(Click::Session { session, split });
        self.loads();
    }

    /// The place `q` leads to, as the head says.
    fn back(&self) -> Option<String> {
        self.window().head?.back.map(|back| back.text)
    }
}

#[test]
fn a_file_leads_back_to_the_line_of_the_changes_it_was_opened_from() {
    for back in ["q", "<C-o>"] {
        let mut app = App::on(mac("1"), Typing::Normal);
        app.does("diff.show");
        app.goes("14Gll");
        let place = app.here();
        app.goes("<CR>");
        assert_eq!(app.views(), ["file f1.rs*"]);
        app.goes(back);
        assert_eq!(app.here(), place);
        app.goes(back);
        assert_eq!(app.views(), ["1*"]);
        // And forward again.
        app.does("jump.forward");
        app.does("jump.forward");
        assert_eq!(app.views(), ["file f1.rs*"]);
        app.goes("2<C-o>");
        assert_eq!(app.views(), ["1*"]);
    }
}

#[test]
fn the_line_is_found_again_when_the_text_has_changed_meanwhile() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.does("diff.show");
    app.goes("14G<CR>");
    app.keys("q");
    let Some(Effect::Load { window, .. }) = app.effects.first().cloned() else {
        panic!("the changes are read anew");
    };
    let line = |at| TextLine {
        target: Some(Target::File {
            path: "f1.rs".into(),
            line: Some(at),
        }),
        ..TextLine::default()
    };
    let lines = [1, 12, 13, 14].map(line).to_vec();
    app.desk.set_text(window, Text { lines, line: 0 });
    assert_eq!(app.at().0, 2);
}

#[test]
fn from_who_waits_one_returns_to_the_changes() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.does("diff.show");
    app.goes("4G");
    let place = app.here();
    app.goes("<Space>aa");
    assert_eq!(app.views(), ["3*"]);
    app.runs("jump.back");
    app.loads();
    assert_eq!(app.here(), place);

    // The same by going between the last two sessions.
    app.does("session.alternate");
    assert_eq!(app.views(), ["3*"]);
    app.does("session.alternate");
    assert_eq!(app.here(), place);
}

#[test]
fn a_new_way_drops_what_was_ahead() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.goes_to(mac("2"));
    app.runs("jump.back");
    assert_eq!(app.views(), ["1*"]);
    app.goes_to(mac("3"));
    app.runs("jump.forward");
    assert_eq!(app.views(), ["3*"]);
    assert_eq!(app.message(), "This is the last place");
    app.runs("jump.back");
    assert_eq!(app.views(), ["1*"]);
}

#[test]
fn a_jump_to_another_window_leads_back_there() {
    let mut app = App::on(mac("1"), Typing::Normal);
    let split = true;
    app.clicks(Click::Session {
        session: mac("3"),
        split,
    });
    app.runs("window.left");
    app.goes("<Space>aa");
    assert_eq!(app.views(), ["1", "3*"]);
    app.runs("jump.back");
    assert_eq!(app.views(), ["1*", "3"]);
    app.runs("jump.forward");
    assert_eq!(app.views(), ["1", "3*"]);

    // From another tab, too; and going there by hand is no jump.
    app.runs("window.left");
    app.runs("tab.new");
    app.goes_to(lab("7"));
    app.goes_to(mac("1"));
    assert_eq!(app.views(), ["1*", "3"]);
    app.runs("window.right");
    app.runs("window.left");
    app.runs("jump.back");
    assert_eq!(app.views(), ["7*"]);
    // A window that has closed is passed over.
    app.goes_to(mac("1"));
    app.runs("tab.2");
    app.runs("window.close");
    assert_eq!(app.views(), ["1*", "3"]);
    app.runs("jump.back");
    assert_eq!(app.views(), ["empty*", "3"], "where it began");
}

#[test]
fn what_one_went_to_says_where_the_way_back_leads() {
    let mut app = App::on(mac("1"), Typing::Normal);
    assert_eq!(app.window().head, None, "a session alone has no head");
    app.does("diff.show");
    assert_eq!(app.back().as_deref(), Some("1 miniphant"));
    app.goes("<CR>");
    assert_eq!(app.back().as_deref(), Some("changes"));
    let head = app.window().head.unwrap();
    assert_eq!(head.back.unwrap().key, "q");
    let window = app.focus();
    app.clicks(Click::Back { window });
    app.loads();
    assert_eq!(app.views(), ["diff*"]);

    // Beside its session it leads there, and closes.
    app.goes("<C-v>");
    assert_eq!(app.views(), ["diff", "file f0.rs*"]);
    assert_eq!(app.back().as_deref(), Some("changes"));
    app.goes("q");
    assert_eq!(app.views(), ["diff*"]);
}

#[test]
fn the_overview_leads_back_after_a_session_was_opened_from_it() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.does("session.overview");
    app.goes("G<CR>");
    assert_eq!(app.views(), ["2*"]);
    let mut app = App::on(mac("1"), Typing::Normal);
    app.does("session.overview");
    app.goes("G");
    let place = app.here();
    app.goes("<CR>");
    app.runs("jump.back");
    assert_eq!(app.here(), place);
}

#[test]
fn places_are_kept_between_two_starts() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.does("diff.show");
    app.goes("14G<CR>");
    app.goes("5G");
    let mut again = App::from(Desk::new(Some(&app.desk.save())));
    again.loads();
    assert_eq!(again.here().1, app.here().1);
    assert_eq!(again.at(), (4, 0), "also the one in what is on show");
    again.goes("q");
    assert_eq!((again.views(), again.at()), (vec!["diff*".into()], (13, 0)));
    again.goes("q");
    assert_eq!(again.views(), ["1*"]);
}

#[test]
fn a_text_kept_by_an_older_version_leads_back_to_its_session() {
    let saved = r#"{"version":1,"layout":{"tabs":[{"root":{"Window":1},"recent":[1],
        "zoomed":false}],"current":0,"last_id":1},"panes":{"1":{"content":{"Text":{"Diff":
        {"session":{"machine":"m1","session":"1"},"turn":null}}},"name":null,
        "under":{"machine":"m1","session":"1"},"agent":"omp  miniphant"}},"chats":[],
        "shells":[],"recent":[{"machine":"m1","session":"1"}],"harness":null,
        "sidebar":true}"#;
    let mut app = App::from(Desk::new(Some(saved)));
    app.loads();
    assert_eq!(app.views(), ["diff*"]);
    assert_eq!(app.back().as_deref(), Some("1 miniphant"));
    app.goes("q");
    assert_eq!(app.views(), ["1*"]);
}

/// Goes somewhere, one way or another. Some of them lead nowhere.
fn go_somewhere(app: &mut App, dice: &mut Dice) {
    let sessions = [mac("1"), mac("2"), mac("3"), lab("7")];
    let is_empty = app.window().view == View::Empty;
    match dice.roll(10) {
        0..=2 => {
            let session = sessions[dice.roll(4)].clone();
            // An empty window would take it from another one.
            if !is_empty || app.desk.shows(&session).is_none() {
                app.goes_to(session);
            }
        }
        6 | 7 if is_empty => {}
        3 => app.does("diff.show"),
        4 => app.does("file.tree"),
        5 => app.does("session.overview"),
        6 => app.does("session.alternate"),
        7 => app.does("waiting.next"),
        8 => app.does("tab.new"),
        _ => {
            let command = ["read.open", "read.open_right", "read.open_tab"][dice.roll(3)];
            app.does(command);
        }
    }
}

#[test]
fn as_many_steps_back_as_one_went_lead_to_where_one_began() {
    for seed in 0..200 {
        let mut dice = Dice(seed);
        let mut app = App::on(mac("1"), Typing::Normal);
        let mut way = Vec::new();
        for _ in 0..30 {
            // Somewhere in it, to find that again.
            let down = 1 + dice.roll(9);
            for _ in 0..down {
                app.runs("read.down");
            }
            let from = app.here();
            go_somewhere(&mut app, &mut dice);
            let to = app.here();
            if (from.0, &from.1) != (to.0, &to.1) {
                way.push(from);
            }
        }
        let (end, windows) = (app.here(), app.desk.panes.len());
        for (left, place) in way.iter().enumerate().rev() {
            let from = app.focus();
            app.does("jump.back");
            let mut here = app.here();
            // In another window the cursor is where it was left last.
            if here.0 != from {
                (here.2, here.3) = (place.2, place.3);
            }
            assert_eq!(here, *place, "seed {seed}, {left} steps left");
        }
        // And all of it forward, unless a window gave its session up and closed.
        for _ in &way {
            app.does("jump.forward");
        }
        if app.desk.panes.len() == windows {
            let here = app.here();
            assert_eq!((here.0, here.1), (end.0, end.1), "seed {seed}");
        }
    }
}

/// `1` beside `2`, which came after `3` in its window; the keyboard in it.
fn beside() -> App {
    let mut app = App::on(mac("1"), Typing::Normal);
    let split = true;
    app.clicks(Click::Session {
        session: mac("3"),
        split,
    });
    app.goes_to(mac("2"));
    app.runs("window.wider");
    assert_eq!(app.views(), ["1", "2*"]);
    app
}

/// The hub ends what it was told to, and tells of each session that starts,
/// which is as the one of this number was.
fn obeys(app: &mut App, like: &str, new: &str) {
    let effects = std::mem::take(&mut app.effects);
    let mut machines = app.desk.machines.clone();
    let before = super::machines();
    for effect in effects {
        match effect {
            Effect::Close(session) | Effect::CloseAndRemove(session) => {
                machines[0]
                    .sessions
                    .retain(|info| info.id != session.session);
            }
            Effect::Start { window, .. } => {
                app.desk.opened(window, mac(new));
                let mut sessions = before[0].sessions.iter();
                let info = sessions.find(|info| info.id == like).unwrap().clone();
                machines[0].sessions.push(SessionInfo {
                    id: new.into(),
                    ..info
                });
            }
            _ => {}
        }
    }
    let response = app.desk.set_machines(machines);
    app.take(response);
}

#[test]
fn ending_keeps_the_windows_and_undoing_it_gives_them_back() {
    let mut app = beside();
    let frames = |app: &App| -> Vec<_> {
        let windows = app.shown().windows.into_iter();
        windows.map(|window| window.frame).collect()
    };
    let before = frames(&app);
    app.runs("session.close");
    obeys(&mut app, "", "");
    assert_eq!(app.views(), ["1", "3*"], "what was there before");
    app.runs("session.reopen");
    assert_eq!(app.views(), ["1", "starting*"]);
    obeys(&mut app, "2", "9");
    assert_eq!(
        (app.views(), frames(&app)),
        (vec!["1".into(), "9*".into()], before.clone())
    );
    app.runs("jump.back");
    assert_eq!(app.views(), ["1", "3*"]);

    // The same when the window has closed since, and the app with it.
    let mut app = beside();
    app.runs("session.close");
    obeys(&mut app, "", "");
    app.runs("window.close");
    assert_eq!(app.views(), ["1*"]);
    let mut desk = Desk::new(Some(&app.desk.save()));
    desk.chats.insert(mac("9"), false);
    let mut machines = app.desk.machines.clone();
    machines[0].sessions.retain(|info| info.id != "2");
    let mut app = App::from(desk);
    app.machines(machines);
    app.runs("session.reopen");
    obeys(&mut app, "2", "9");
    assert_eq!(
        (app.views(), frames(&app)),
        (vec!["1".into(), "9*".into()], before)
    );
}

#[test]
fn undoing_waits_for_what_is_still_ending() {
    let mut app = beside();
    app.runs("session.close");
    let close = std::mem::take(&mut app.effects);
    assert_eq!(app.runs("session.close"), [], "it is on its way");
    assert_eq!(app.runs("session.reopen"), []);
    app.effects = close;
    obeys(&mut app, "", "");
    assert!(matches!(app.effects[..], [Effect::Start { .. }]));
    assert_eq!(app.views(), ["1", "starting*"]);
}

#[test]
fn a_second_press_never_ends_what_came_there_by_itself() {
    let mut app = beside();
    app.status_of(&mac("3"), Status::Idle);
    app.runs("session.close");
    obeys(&mut app, "", "");
    assert_eq!(app.views(), ["1", "3*"]);
    assert_eq!(app.runs("session.close"), []);
    assert_eq!(
        app.message(),
        "claude  site on mac is what is here now. The same again ends it"
    );
    assert_eq!(app.runs("session.close"), [Effect::Close(mac("3"))]);

    // One that works ends by itself between the two.
    let mut app = beside();
    app.status_of(&mac("3"), Status::Idle);
    app.status_of(&mac("2"), Status::Working);
    app.runs("session.close");
    app.session(&mac("2"), |_| false);
    assert_eq!(app.runs("session.close"), []);
    // In a list, too, where the cursor has gone on.
    let mut app = App::on(mac("1"), Typing::Normal);
    app.status_of(&mac("2"), Status::Working);
    app.status_of(&mac("3"), Status::Idle);
    app.runs("sidebar.focus");
    app.keys("ggj");
    assert_eq!(app.runs("session.close"), []);
    app.session(&mac("2"), |_| false);
    assert_eq!(app.shown().sidebar.cursor, Some(mac("3")));
    assert_eq!(app.runs("session.close"), []);
    app.keys("k");
    assert_eq!(app.runs("session.close"), [Effect::Close(mac("1"))]);
}

#[test]
fn sessions_are_ended_in_the_sidebar_as_lines_are_and_come_back_together() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.status_of(&mac("3"), Status::Idle);
    app.runs("sidebar.focus");
    app.keys("gg");
    let close =
        |ids: &[&str]| -> Vec<Effect> { ids.iter().map(|id| Effect::Close(mac(id))).collect() };
    assert_eq!(app.keys("2dd"), close(&["1", "2"]));
    assert_eq!(app.shown().sidebar.cursor, Some(mac("3")));
    obeys(&mut app, "", "");
    assert_eq!(app.message(), "2 sessions have ended. ␣bu opens them again");
    assert_eq!(app.views(), ["empty*"]);
    app.keys("u");
    let starts = |app: &App| {
        let effects = app.effects.iter();
        effects
            .filter(|effect| matches!(effect, Effect::Start { .. }))
            .count()
    };
    assert_eq!(starts(&app), 2);
    assert!(app.shown().sidebar.focused);
    assert_eq!(app.views(), ["starting*"], "one was in no window");

    // What is selected.
    let mut app = App::on(mac("1"), Typing::Normal);
    app.status_of(&mac("3"), Status::Idle);
    app.runs("sidebar.focus");
    app.keys("ggjVj");
    assert_eq!(app.mode(), Mode::VisualLine);
    let listed = app.shown().sidebar.listed.into_iter();
    let selected: Vec<bool> = listed.map(|row| row.selected).collect();
    assert_eq!(selected, [false, true, true, false]);
    assert_eq!(app.keys("x"), close(&["2", "3"]));
    assert_eq!(app.mode(), Mode::Normal);
    app.keys("V<Esc>");
    assert!(
        app.shown().sidebar.focused,
        "that ended the selection alone"
    );

    // Several of which one works are asked about, with their names.
    let mut app = App::on(mac("1"), Typing::Normal);
    app.does("session.overview");
    app.keys("ggj");
    assert_eq!(app.keys("9dd"), []);
    let Some(crate::Sheet::End(card)) = app.shown().sheet else {
        panic!("there is a question");
    };
    assert_eq!(card.title, "End 4 sessions?");
    let text = card.text.unwrap();
    assert!(
        text.ends_with("shell  dotfiles on mac\nOne of them is working."),
        "{text}"
    );
    assert_eq!(card.choices.len(), 2);
    app.keys("1");
    assert_eq!(app.effects.len(), 4);
}

#[test]
fn the_other_sessions_at_rest_end_after_a_question() {
    let mut app = App::on(mac("1"), Typing::Normal);
    assert_eq!(app.runs("session.close_others"), []);
    let Some(crate::Sheet::End(card)) = app.shown().sheet else {
        panic!("there is a question");
    };
    // `3` waits, and `7` is on another machine.
    assert_eq!(card.title, "End shell  dotfiles on mac?");
    assert_eq!(app.keys("<Esc>"), []);
    app.runs("session.close_others");
    assert_eq!(app.keys("1"), [Effect::Close(mac("2"))]);
}

/// Goes, splits, ends and closes at random.
fn walk(seed: u64) -> App {
    let mut dice = Dice(seed);
    let mut app = App::on(mac("1"), Typing::Normal);
    for _ in 0..40 {
        match dice.roll(10) {
            8 => {
                app.does("window.vsplit");
                if app.shown().picker.is_some() {
                    app.keys(["<CR>", "<C-n><CR>", "<Esc>"][dice.roll(3)]);
                }
            }
            9 => {
                app.does("session.close");
                app.keys("<CR>");
                app.loads_all();
            }
            0..=3 => go_somewhere(&mut app, &mut dice),
            4 => app.does("window.close"),
            5 => app.does("read.close"),
            6 => {
                let command = ["window.next", "tab.next", "jump.back", "jump.forward"];
                app.does(command[dice.roll(4)]);
            }
            _ => app.does("tab.close"),
        }
    }
    app
}

#[test]
fn no_walk_ends_where_there_is_no_way_on() {
    for seed in 0..300 {
        let leads_on = ["jump.back", "read.close", "window.close"]
            .iter()
            .any(|way| {
                let mut app = walk(seed);
                let shown = (app.here(), app.views(), app.shown().tabs.len());
                app.does(way);
                shown != (app.here(), app.views(), app.shown().tabs.len())
            });
        let app = walk(seed);
        // One window with nothing before it is where it all begins.
        let is_first = app.desk.panes.len() == 1;
        assert!(leads_on || is_first, "seed {seed}: {:?}", app.views());
    }
}

#[test]
fn a_split_and_enter_put_the_last_two_side_by_side() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.goes_to(mac("2"));
    app.says(&mac("2"), Typing::Normal);
    app.runs("window.vsplit");
    assert_eq!(app.views(), ["2", "empty*"]);
    let picker = app.picker();
    assert_eq!(picker.window, Some(app.focus()), "the list is in it");
    let rows = app.rows();
    assert_eq!(rows[0], "omp  miniphant", "though `3` waits");
    assert_eq!(
        rows[4..],
        ["New session here", "Shell here", "Earlier conversations"]
    );
    app.keys("<CR>");
    assert_eq!(app.views(), ["2", "1*"]);
    app.runs("jump.back");
    assert_eq!(app.views(), ["2*", "1"]);
}

#[test]
fn a_split_goes_again_when_nothing_is_chosen() {
    let mut app = beside();
    let frames = |app: &App| -> Vec<_> {
        let windows = app.shown().windows.into_iter();
        windows.map(|window| (window.id, window.frame)).collect()
    };
    let before = frames(&app);
    app.runs("window.split");
    assert_eq!(app.views(), ["1", "2", "empty*"]);
    app.keys("<Esc>");
    assert_eq!(
        (app.views(), frames(&app)),
        (vec!["1".into(), "2*".into()], before.clone())
    );
    // By the mouse, too, wherever it clicks.
    app.runs("window.vsplit");
    app.clicks(Click::Window {
        window: 1,
        part: Part::Terminal,
    });
    assert_eq!(app.views(), ["1*", "2"]);
    app.runs("window.vsplit");
    app.clicks(Click::Away);
    assert_eq!(app.views(), ["1*", "2"]);
    // One for a tab of its own leaves none here.
    app.runs("window.vsplit");
    app.types("train");
    app.keys("<C-t>");
    assert_eq!(app.views(), ["7*"]);
    app.runs("tab.previous");
    assert_eq!(app.views(), ["1*", "2"]);
}

#[test]
fn what_is_chosen_for_a_window_comes_there_from_wherever_it_was() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.runs("tab.new");
    app.goes_to(mac("2"));
    app.goes_to(mac("3"));
    app.runs("tab.1");
    app.runs("window.vsplit");
    app.types("site");
    app.keys("<CR>");
    assert_eq!(app.views(), ["1", "3*"]);
    app.runs("tab.2");
    assert_eq!(app.views(), ["2*"], "there is what was before");
    app.runs("tab.1");
    app.runs("window.vsplit");
    app.types("dotfiles");
    app.keys("<CR>");
    assert_eq!(app.views(), ["1", "3", "2*"]);
    // That window began empty, so nothing is left of it.
    assert_eq!(app.shown().tabs.len(), 1);

    // A window with something in it goes where the session is.
    app.runs("window.top");
    app.goes_to(mac("3"));
    assert_eq!(app.views(), ["1", "3*", "2"]);
}

#[test]
fn a_split_takes_a_new_session_or_a_shell() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.runs("window.vsplit");
    app.types("shell here");
    app.keys("<CR>");
    assert!(matches!(
        app.effects[..],
        [Effect::Start { harness: None, .. }]
    ));
    assert_eq!(app.views(), ["1", "starting*"]);
    app.runs("window.close");

    app.runs("window.vsplit");
    app.types("new session");
    app.keys("<CR>");
    assert_eq!(app.picker().title, "New session");
    assert_eq!(app.views(), ["1", "empty*"]);
    app.keys("<Esc>");
    assert_eq!(app.views(), ["1*"], "that was all it was for");
}

#[test]
fn windows_take_turns_and_grow_as_in_vim() {
    let mut app = beside();
    app.runs("window.vsplit");
    app.types("train");
    app.keys("<CR>");
    assert_eq!(app.views(), ["1", "2", "7*"]);
    app.runs("window.exchange");
    assert_eq!(app.views(), ["1", "7", "2*"]);
    app.runs("window.rotate_down");
    assert_eq!(app.views(), ["2*", "1", "7"]);
    app.runs("window.rotate_up");
    app.runs("window.top");
    assert_eq!(app.views(), ["1*", "7", "2"]);
    app.runs("window.bottom");
    app.runs("window.widest");
    let widths: Vec<_> = app.shown().windows.iter().map(|w| w.frame.width).collect();
    assert_eq!(widths[..2], [120.0, 120.0]);
    app.runs("window.new");
    assert_eq!(app.views(), ["1", "7", "2", "empty*"]);
    app.runs("window.rotate_down");
    app.runs("window.top");
    app.runs("window.rotate_down");
    assert!(app.message().starts_with("Windows side by side"));
}

#[test]
fn a_split_with_the_session_before() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.goes_to(mac("2"));
    app.runs("window.split_alternate");
    assert_eq!(app.views(), ["2", "1*"]);
}

#[test]
fn tabs_have_names_and_a_place() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.runs("tab.new");
    app.runs("tab.rename");
    app.types("review");
    app.keys("<CR>");
    app.runs("tab.new");
    let titles = |app: &App| -> Vec<String> {
        let tabs = app.shown().tabs.into_iter();
        tabs.map(|tab| tab.title).collect()
    };
    assert_eq!(titles(&app), ["miniphant", "review", "Empty"]);
    app.runs("tab.2");
    app.desk.move_tab(0);
    let again = App::from(Desk::new(Some(&app.desk.save())));
    assert_eq!(titles(&again), ["review", "miniphant", "Empty"]);
    app.desk.name_tab("");
    assert_eq!(titles(&app), ["Empty", "miniphant", "Empty"]);
    app.runs("tab.only");
    assert_eq!(app.views(), ["empty*"]);
    assert_eq!(app.shown().tabs.len(), 1);
}

/// Everything here is typed as from the composer's Normal mode.
#[test]
fn the_flows_of_every_day_go_by_keys_from_the_composer() {
    // From a file back to the line of the changes, and then on writing.
    let mut app = App::talk();
    app.goes("<Space>gd");
    app.goes("14G");
    let place = app.here();
    app.goes("<CR>");
    assert_eq!(app.views(), ["file f1.rs*"]);
    app.goes("<C-o>");
    assert_eq!(app.here(), place);

    // To the one that waits, an answer, and back to the changes.
    app.desk.chats.insert(mac("3"), true);
    app.desk
        .set_question(&mac("3"), Some(super::compose::question("a")));
    app.goes("<Space>aa");
    assert_eq!(app.views(), ["3 chat*"]);
    app.looks();
    assert!(matches!(app.keys("1"), [Effect::Answer { .. }]));
    app.status_of(&mac("3"), Status::Working);
    app.goes("<C-o>");
    assert_eq!(app.here(), place);
    app.goes("q");
    assert_eq!(app.views(), ["1 chat*"]);

    // The last two side by side.
    app.keys("<C-^>");
    assert_eq!(app.views(), ["3 chat*"]);
    app.keys("<C-w>v");
    app.keys("<CR>");
    assert_eq!(app.views(), ["3 chat", "1 chat*"]);

    // One of them ends, and comes back where it was.
    app.keys("<Space>bd");
    obeys(&mut app, "", "");
    assert_eq!(app.views(), ["3 chat", "empty*"]);
    app.keys("u");
    assert_eq!(app.views(), ["3 chat", "starting*"]);
}

#[test]
fn an_empty_window_is_left_with_q_too() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.runs("window.new");
    app.keys("q");
    assert_eq!(app.views(), ["1*"]);
    app.runs("tab.new");
    app.keys("q");
    assert_eq!(app.views(), ["1*"]);
}

#[test]
fn a_mark_leads_to_its_place_from_anywhere() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.goes("<Space>gd");
    app.goes("20Gma");
    let place = app.here();
    app.goes("gg<CR>");
    app.goes("'a");
    assert_eq!(app.here(), place);
    app.goes("<C-o>");
    assert_eq!(app.views(), ["file f0.rs*"]);

    // From another tab it leads there, or opens it here.
    app.runs("tab.new");
    app.goes("'a");
    assert_eq!(app.here().1, place.1);
    assert_eq!(app.at(), (19, 0));
    // Also after the next start, and none there is says so.
    let mut again = App::from(Desk::new(Some(&app.desk.save())));
    again.goes("<Space>1");
    again.goes("'a");
    assert_eq!(again.at(), (19, 0));
    again.goes("'x");
    assert_eq!(again.message(), "mx marks a place, and 'x leads back to it");

    // A session that ended takes its marks along when it comes back.
    let mut app = App::on(mac("1"), Typing::Normal);
    app.goes("<Space>gd");
    app.goes("20Gma");
    app.goes_to(mac("3"));
    app.runs("sidebar.focus");
    app.keys("gg");
    app.runs("session.close");
    obeys(&mut app, "", "");
    app.keys("u");
    obeys(&mut app, "1", "9");
    app.runs("sidebar.toggle");
    app.desk.go_to_mark('a', &mut Vec::new());
    assert_eq!(app.views(), ["diff*"]);
    assert_eq!(app.shown().status.number.as_deref(), Some("1"));
}

#[test]
fn a_screen_in_a_window_of_its_own_is_left_and_found_again_or_closed() {
    for (open, screen) in [("help.keys", "help"), ("machine.doctor", "diagnosis m1")] {
        let mut app = beside();
        app.does(open);
        let there = ["1".to_string(), "2".into(), format!("{screen}*")];
        assert_eq!(app.views(), there);
        app.does("jump.back");
        assert_eq!(app.views(), ["1", "2*", screen]);
        app.does("jump.forward");
        assert_eq!(app.views(), there);
        app.keys("q");
        assert_eq!(app.views(), ["1", "2*"]);
    }
}

#[test]
fn a_session_has_its_number_again_when_its_end_is_undone() {
    let mut app = beside();
    app.does("diff.show");
    app.goes("5G<CR>ma");
    let there = app.here();
    app.runs("session.close");
    obeys(&mut app, "", "");
    app.runs("session.reopen");
    let [Effect::Start { was, .. }] = &app.effects[..] else {
        panic!("it starts: {:?}", app.effects);
    };
    assert_eq!(was.as_deref(), Some("2"));
    // While it starts, lists come that do not have it.
    let response = app.desk.set_machines(app.desk.machines.clone());
    app.effects.extend(response.effects);
    obeys(&mut app, "2", "2");
    assert_eq!(app.views(), ["1", "2*"]);
    app.desk.go_to_mark('a', &mut Vec::new());
    assert_eq!(app.here().1, there.1);
    app.keys(":");
    app.types("b 1");
    app.keys("<CR>");
    assert_eq!(app.views()[0], "1*");
    app.keys(":");
    app.types("b 2");
    app.keys("<CR>");
    assert_eq!(app.message(), "");
    // It can end once more, and come back once more.
    app.runs("session.close");
    obeys(&mut app, "", "");
    app.runs("session.reopen");
    assert!(matches!(app.effects[..], [Effect::Start { .. }]));
}

/// `q` goes up, `<C-o>` goes back.
#[test]
fn q_leads_to_the_conversation_a_text_belongs_to_and_not_to_another() {
    for open in ["diff.show", "file.tree", "agent.steps", "agent.subagents"] {
        let mut app = App::on(mac("1"), Typing::Normal);
        app.desk.chats.insert(mac("1"), true);
        app.goes_to(mac("2"));
        app.goes_to(mac("1"));
        app.does(open);
        let text = app.views();
        assert_ne!(text, ["1 chat*"], "{open}");
        app.does("session.alternate");
        app.does("session.alternate");
        assert_eq!(app.views(), text, "{open}");
        assert_eq!(app.back().as_deref(), Some("1 miniphant"), "{open}");
        app.goes("q");
        assert_eq!(app.views(), ["1 chat*"], "{open}");
        app.does("jump.back");
        assert_eq!(app.views(), text, "{open}");
        app.does("jump.back");
        assert_eq!(app.views(), ["2*"], "{open}");
    }
}

#[test]
fn q_leads_from_a_file_to_what_it_was_opened_from() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.does("diff.show");
    app.goes("14G");
    let place = app.here();
    app.goes("<CR>");
    app.goes_to(mac("2"));
    app.does("session.alternate");
    assert_eq!(app.views(), ["file f1.rs*"]);
    assert_eq!(app.back().as_deref(), Some("changes"));
    app.goes("q");
    assert_eq!(app.here(), place);
    app.goes("q");
    assert_eq!(app.views(), ["1*"]);
}

#[test]
fn closing_the_window_of_a_text_says_how_its_session_comes_back() {
    for text in [false, true] {
        let mut app = beside();
        if text {
            app.does("diff.show");
        }
        app.does("window.close");
        assert_eq!(app.views(), ["1*"]);
        assert_eq!(app.message(), "shell  dotfiles goes on. ␣bb shows it again");
        app.does("session.alternate");
        assert_eq!(app.views(), ["2*"]);
    }
}

fn connected(app: &mut App, connected: bool) -> Vec<Effect> {
    let mut machines = app.desk.machines.clone();
    machines[0].connected = connected;
    let effects = app.machines(machines).iter();
    let effects = effects.filter(|effect| !matches!(effect, Effect::AskQuestion(_)));
    effects.cloned().collect()
}

#[test]
fn a_list_is_about_the_session_one_came_from() {
    for list in ["help.keys", "help.here", "machine.doctor"] {
        let mut app = beside();
        app.does(list);
        assert!(app.back().unwrap().starts_with("2 "));
        app.runs("agent.model");
        assert_ne!(app.message(), "Choose a session first: ␣fb");
        app.does("diff.show");
        assert_eq!(app.views()[2], "diff*", "{list}: {}", app.message());
    }
}

#[test]
fn an_undo_goes_on_when_the_connection_is_back() {
    // The start fails before the machine is known to be away, or after.
    for told_first in [false, true] {
        let mut app = App::on(mac("1"), Typing::Normal);
        app.runs("session.close");
        obeys(&mut app, "", "");
        app.runs("session.reopen");
        let [Effect::Start { window, .. }] = app.effects[..] else {
            panic!("it starts: {:?}", app.effects);
        };
        if told_first {
            connected(&mut app, false);
        }
        app.desk.failed(window, "The connection was lost.");
        if !told_first {
            connected(&mut app, false);
        }
        assert_eq!(
            app.window().problem.as_deref(),
            Some("Your session opens again as soon as mac is connected. esc drops that")
        );
        let effects = connected(&mut app, true);
        assert!(
            matches!(&effects[..], [Effect::Start { was: Some(was), .. }] if was == "1"),
            "{effects:?}"
        );
        assert!(app.window().starting);
    }
}

#[test]
fn changes_load_when_the_machine_is_back() {
    let mut app = App::on(mac("1"), Typing::Normal);
    connected(&mut app, false);
    app.runs("diff.show");
    let reconnects = Effect::Reconnect {
        machine: "m1".into(),
    };
    assert_eq!(app.effects, [reconnects]);
    let waits = Some("This loads as soon as mac is connected");
    assert_eq!(app.window().problem.as_deref(), waits);
    let effects = connected(&mut app, true);
    assert!(matches!(effects[..], [Effect::Load { .. }]), "{effects:?}");
    assert_eq!(app.window().problem, None);

    // One that was on its way when the connection went.
    let mut app = App::on(mac("1"), Typing::Normal);
    app.runs("diff.show");
    app.desk.failed(1, "The hub closed the connection.");
    connected(&mut app, false);
    assert_eq!(app.window().problem.as_deref(), waits);
    let effects = connected(&mut app, true);
    assert!(matches!(effects[..], [Effect::Load { .. }]), "{effects:?}");
}

#[test]
fn a_command_waits_for_the_machine_and_for_the_user() {
    let mut app = App::on(mac("1"), Typing::Normal);
    app.machines({
        let mut machines = super::machines();
        machines.truncate(1);
        machines
    });
    connected(&mut app, false);
    app.keys("<Space>tn");
    assert_eq!(app.message(), "“New terminal” waits for mac. esc drops it");
    // It is done where it was asked for, and the user stays where he is.
    app.runs("tab.new");
    let effects = connected(&mut app, true);
    let starts = |effect: &Effect| matches!(effect, Effect::Start { harness: None, .. });
    assert!(effects.iter().any(starts), "{effects:?}");
    assert_eq!(app.desk.layout.current(), 1);
}
