//! The standard keyboard: letters are text, and everything else has the keys of
//! the system.

use super::compose::{info, input, question};
use super::*;
use crate::command::{STANDARD, Table};
use crate::keymap::Scope;

fn standard(mut app: App) -> App {
    app.desk.configure("keyboard = \"standard\"\n");
    app
}

fn talk() -> App {
    standard(App::talk())
}

fn moment(app: &App) -> Vec<String> {
    let keys = app.shown().status.moment;
    keys.iter()
        .map(|key| format!("{} {}", key.shown, key.text))
        .collect()
}

fn ask(app: &mut App) {
    app.terminal(&mac("1"), info(input(20, 28, true)));
    app.desk.set_question(&mac("1"), Some(question("a")));
    app.looks();
}

type Place = (&'static str, Scope, fn() -> App);

/// Everywhere one can be, with whose keys count there.
const PLACES: [Place; 12] = [
    ("a field", Scope::Insert, talk),
    ("messages", Scope::Reading, || {
        let mut app = talk();
        app.clicks(Click::Window {
            window: 1,
            part: Part::Reading,
        });
        app
    }),
    ("a card", Scope::Card, || {
        let mut app = talk();
        ask(&mut app);
        app
    }),
    ("a shell", Scope::Terminal, || {
        standard(App::on(mac("2"), Typing::Shell))
    }),
    ("an editor", Scope::Terminal, || {
        standard(App::on(mac("2"), Typing::Program))
    }),
    ("an agent in its Normal mode", Scope::Terminal, || {
        standard(App::on(mac("1"), Typing::Normal))
    }),
    ("an agent's screen", Scope::Terminal, || {
        let mut app = talk();
        ask(&mut app);
        app.runs("card.dialog");
        app
    }),
    ("the sidebar", Scope::List, || {
        let mut app = talk();
        app.runs("sidebar.focus");
        app
    }),
    ("the overview", Scope::List, || {
        let mut app = talk();
        app.runs("session.overview");
        app
    }),
    ("the keys", Scope::Reading, || {
        let mut app = talk();
        app.runs("help.keys");
        app
    }),
    ("a text", Scope::Reading, || {
        let mut app = talk();
        app.runs("diff.show");
        let window = app.focus();
        app.desk.set_text(window, text(&["one two", "three"]));
        app
    }),
    ("nothing", Scope::List, || standard(App::new())),
];

#[test]
fn no_letter_runs_a_command_or_is_lost_where_one_writes() {
    for (name, scope, place) in PLACES {
        for letter in ('!'..='~').filter(|c| !c.is_ascii_digit()) {
            let mut app = place();
            assert_eq!(app.desk.scope_here(), scope, "{name}");
            let before = app.shown().windows;
            app.hits(&if letter == '<' {
                "<lt>".into()
            } else {
                letter.to_string()
            });
            let is = format!("{name}: {letter}: {:?}", app.effects);
            match scope {
                Scope::Terminal => assert_eq!(app.got.len(), 1, "{is}"),
                Scope::List if name == "the sidebar" => {
                    assert_eq!(app.shown().prompt.unwrap().text, letter.to_string(), "{is}");
                }
                _ if app.desk.has_composer(app.desk.pane()) => {
                    assert_eq!(app.field(), letter.to_string(), "{is}");
                }
                _ => assert_eq!(app.shown().windows, before, "{is}"),
            }
        }
    }
}

#[test]
fn every_key_that_is_shown_does_what_it_says() {
    for (name, scope, place) in PLACES {
        let app = place();
        let shown = app.shown();
        assert_eq!(shown.status.mode, "", "{name}");
        assert_eq!(shown.status.pending, "", "{name}");
        let keys = shown.status.moment;
        assert!(!keys.is_empty(), "{name}");
        for key in keys {
            for sign in ["␣", "g?", "^", "↩", ":"] {
                assert!(!key.shown.contains(sign), "{name}: {}", key.shown);
            }
            if key.command.is_empty() {
                continue;
            }
            let does = app.desk.keymap.key_of(scope, &key.command);
            assert!(does.is_some(), "{name}: {}", key.command);
        }
    }
}

#[test]
fn what_works_everywhere_does_so_in_every_place() {
    let (_, everywhere) = STANDARD[0];
    assert_eq!(STANDARD[0].0, Table::Terminal);
    for mac in [true, false] {
        for (name, scope, place) in PLACES {
            let mut app = place();
            app.desk.set_symbols(mac);
            app.desk.configure("keyboard = \"standard\"\n");
            for (command, on_a_mac, elsewhere) in everywhere {
                let keys = if mac { on_a_mac } else { elsewhere };
                for key in keys.split_whitespace() {
                    let keys = key::parse(key).unwrap();
                    let hit = app.desk.keymap.look(scope, &keys);
                    assert_eq!(hit.command(), Some(*command), "{name}: {key}");
                }
            }
        }
    }
}

#[test]
fn escape_goes_back_by_one_step_and_leaves_the_text() {
    let mut app = talk();
    app.writes("half a sentence");
    app.keys("<Esc><Esc>");
    assert_eq!(
        (app.mode(), app.field()),
        (Mode::Insert, "half a sentence".into())
    );
    app.status_of(&mac("1"), Status::Working);
    assert_eq!(moment(&app)[..2], ["Esc stop", "Enter send"]);
    assert_eq!(app.keys("<Esc>"), [Effect::Stop(mac("1"))]);
    assert_eq!(app.message(), "Esc told the agent to stop");
    assert_eq!(
        (app.mode(), app.field()),
        (Mode::Insert, "half a sentence".into())
    );

    // Of a text that one opened, back to the field.
    let mut app = talk();
    app.runs("diff.show");
    let window = app.focus();
    app.desk.set_text(window, text(&["one two", "three"]));
    app.keys("<S-Right><S-Right>");
    app.keys("<Esc>");
    assert_eq!(app.focus(), window);
    app.keys("<Esc>");
    assert_eq!((app.focus(), app.mode()), (1, Mode::Insert));

    // Between a text and the question beside it.
    let mut app = talk();
    app.writes("half a sentence");
    ask(&mut app);
    assert!(moment(&app).contains(&"Esc answer the question".into()));
    app.keys("<Esc>");
    app.looks();
    assert!(
        moment(&app).contains(&"Esc your text".into()),
        "{:?}",
        moment(&app)
    );
    app.hits("s");
    assert_eq!(app.field(), "half a sentences");

    // To a question it would be a no.
    let mut app = talk();
    ask(&mut app);
    assert_eq!(app.keys("<Esc>"), []);
    assert_eq!(app.message(), "Answer with a number, or with ↑ ↓ and Enter");
    assert!(matches!(app.keys("1"), [Effect::Answer { .. }]));

    // A program has it for itself.
    let mut app = standard(App::on(mac("2"), Typing::Shell));
    app.keys("<Esc>");
    assert_eq!(app.got(), "2: <Esc>");
}

#[test]
fn a_letter_after_a_click_on_a_message_is_written() {
    let mut app = talk();
    app.clicks(Click::Window {
        window: 1,
        part: Part::Reading,
    });
    assert_eq!(app.window().part, Part::Reading);
    app.hits("dd");
    assert_eq!(
        (app.window().part, app.field()),
        (Part::Composer, "dd".into())
    );
    app.clicks(Click::Window {
        window: 1,
        part: Part::Reading,
    });
    app.keys("<Esc>");
    assert_eq!(app.window().part, Part::Composer);
}

#[test]
fn an_arrow_with_shift_selects_and_one_without_ends_that() {
    let mut app = standard(App::reading(&["one two", "three"]));
    app.keys("<Home><S-Right><S-Right><C-c>");
    assert_eq!(app.copied(), "one");
    app.keys("<Home><S-Right><Right><Down>");
    assert!(!app.desk.has_selection());
    app.keys("<C-c>");
    assert_eq!(app.copied(), "three");
}

#[test]
fn a_terminal_is_searched_and_live_again() {
    let mut app = standard(App::on(mac("2"), Typing::Shell));
    app.desk.configure("keyboard = \"standard\"\n");
    app.keys("<C-S-f>");
    assert!(
        matches!(app.effects[..], [Effect::Freeze { .. }]),
        "{:?}",
        app.effects
    );
    let response = app
        .desk
        .set_text(app.focus(), text(&["$ make", "done", "$ "]));
    app.take(response);
    app.hits("make<CR>");
    assert_eq!(app.at().0, 0);
    // The mark of the search first.
    app.keys("<Esc><Esc>");
    app.keys("x");
    assert_eq!(app.got(), "2: x");
}

#[test]
fn an_agents_screen_closes_with_the_key_that_opens_it() {
    let mut app = talk();
    ask(&mut app);
    app.runs("card.dialog");
    assert!(app.window().popup.is_some());
    app.keys("<C-M-e>");
    assert_eq!(app.window().popup, None);
}

#[test]
fn keys_of_vims_modes_wait_and_the_others_count() {
    let mut app = App::talk();
    let wrong = app.desk.configure(
        "keyboard = \"standard\"\n[keys.normal]\n\"<leader>x\" = \"tab.new\"\n\
         [keys.terminal]\n\"<C-S-k>\" = \"tab.new\"\n",
    );
    assert_eq!(wrong, Vec::<String>::new());
    let look = |app: &App, keys: &str| {
        let keys = key::parse(keys).unwrap();
        app.desk.keymap.look(Scope::Reading, &keys).command()
    };
    assert_eq!(look(&app, "<Space>x"), None);
    assert_eq!(look(&app, "<C-S-k>"), Some("tab.new"));
    app.runs("app.keyboard");
    assert_eq!(look(&app, "<Space>x"), Some("tab.new"));
    assert!(app.message().starts_with("The keys are Vim's now"));
}

#[test]
fn the_first_start_has_the_standard_keyboard_and_nobody_else() {
    let written = |mut desk: Desk, file: &str| {
        desk.configure(file);
        desk.first_start().effects.len()
    };
    let mut new = Desk::new(None);
    new.configure("");
    let [Effect::WriteConfig(file)] = &new.first_start().effects[..] else {
        panic!("nothing is written");
    };
    assert!(file.contains("\nkeyboard = \"standard\"\n"));
    assert_eq!(new.options().keyboard, crate::config::Keyboard::Standard);
    assert_eq!(written(Desk::new(None), "[agents]\nview = \"chat\"\n"), 0);
    let saved = Desk::new(None).save();
    assert_eq!(written(Desk::new(Some(&saved)), ""), 0);

    // Who had no Vim is told once.
    let mut old = App::from(Desk::new(Some(&saved)));
    old.desk.configure("[agents]\nvim = false\n");
    assert!(
        old.message()
            .starts_with("The keyboard is the standard one now")
    );
    let mut old = App::from(Desk::new(Some(&old.desk.save())));
    old.desk.configure("[agents]\nvim = false\n");
    assert_eq!(old.message(), "");
}

#[test]
fn the_list_of_commands_has_keys_that_work_where_one_is_and_no_names_of_vims() {
    let mut app = talk();
    app.runs("help.commands");
    let rows = app.picker().rows;
    let row = |title: &str| {
        let mut rows = rows.iter();
        rows.find(|row| row.text == title)
            .unwrap_or_else(|| panic!("no {title}"))
    };
    assert!(rows.iter().all(|row| !row.detail.starts_with(':')));
    let marks = rows.iter().filter(|row| row.text.contains("mark"));
    assert_eq!(
        marks.map(|row| &*row.text).collect::<Vec<_>>(),
        [] as [&str; 0]
    );
    assert_eq!(row("Search").keys, "Ctrl+Shift+F");
    // It ends one in the sidebar alone.
    assert_eq!(row("End session").keys, "");
    // A sentence names what has no key by its title.
    assert_eq!(app.desk.way_to("session.pin"), "“Pin or unpin session”");
    assert_eq!(
        app.desk.way_to("session.reopen"),
        crate::key::capped("Ctrl+Alt+Z")
    );
}
