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
    assert_eq!(app.message(), "There is nothing ahead");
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
    app.runs("tab.new");
    app.goes_to(mac("1"));
    assert_eq!(app.views(), ["1*", "3"]);
    app.runs("window.right");
    app.runs("window.left");
    app.runs("jump.back");
    assert_eq!(app.views(), ["empty*"]);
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
    assert_eq!(app.back().as_deref(), Some("changes  mac"));
    let head = app.window().head.unwrap();
    assert_eq!(head.back.unwrap().key, "q");
    let window = app.focus();
    app.clicks(Click::Back { window });
    app.loads();
    assert_eq!(app.views(), ["diff*"]);

    // Beside its session it leads there, and closes.
    app.goes("<C-v>");
    assert_eq!(app.views(), ["diff", "file f0.rs*"]);
    assert_eq!(app.back().as_deref(), Some("changes  mac"));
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
    match dice.roll(10) {
        0..=2 => app.goes_to(sessions[dice.roll(4)].clone()),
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
