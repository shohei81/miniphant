//! Writing to an agent under its conversation.

use super::*;
use crate::{
    AgentCommand, AgentField, Attachment, Block, Choice, Composer, InputArea, Popup, Question,
    QuestionKind, Rows, Scroll,
};

/// The rows of a terminal of 30 in which an agent takes input.
pub(super) fn input(top: u32, bottom: u32, dialog: bool) -> Option<InputArea> {
    Some(InputArea {
        top,
        bottom,
        open: dialog,
        dialog,
    })
}

pub(super) fn info(input: Option<InputArea>) -> TerminalInfo {
    TerminalInfo {
        typing: Typing::Plain,
        cols: 100,
        rows: 30,
        input,
        agent: Some(AgentField::default()),
        starting: false,
    }
}

impl App {
    /// The conversation of session `1`, its field in Normal mode.
    pub(super) fn talk() -> Self {
        let mut app = Self::on(mac("1"), Typing::Plain);
        app.runs("agent.chat");
        app.terminal(&mac("1"), info(input(26, 28, false)));
        app
    }

    fn strip(&self) -> Vec<String> {
        let items = self.composer().strip.into_iter();
        items.map(|item| item.text).collect()
    }

    /// The same, writing.
    pub(super) fn writing() -> Self {
        let mut app = Self::talk();
        app.keys("i");
        app
    }

    pub(super) fn terminal(&mut self, session: &SessionRef, info: TerminalInfo) -> &[Effect] {
        let response = self.desk.set_terminal(session, info);
        self.take(response);
        &self.effects
    }

    pub(super) fn composer(&self) -> Composer {
        self.window().composer.expect("there is a composer")
    }

    pub(super) fn field(&self) -> String {
        self.composer().text
    }

    /// The native field gets text at the cursor.
    pub(super) fn writes(&mut self, text: &str) {
        let composer = self.composer();
        let at = composer.cursor as usize;
        let mut all: Vec<char> = composer.text.chars().collect();
        all.splice(at..at, text.chars());
        let all: String = all.into_iter().collect();
        let cursor = at + text.chars().count();
        let response = self.desk.written(self.focus(), &all, cursor as u32);
        self.take(response);
    }

    fn status(&mut self, status: Status) {
        self.session(&mac("1"), |info| {
            info.status = status;
            true
        });
    }

    fn offers(&self) -> Vec<String> {
        let offers = self.composer().offers;
        offers.map_or_else(Vec::new, |offers| {
            offers.rows.into_iter().map(|row| row.text).collect()
        })
    }
}

fn send(text: &str) -> Effect {
    Effect::Send {
        session: mac("1"),
        text: text.into(),
    }
}

fn press(key: &str) -> Effect {
    Effect::Press {
        session: mac("1"),
        keys: vec![key.into()],
    }
}

pub(super) fn question(seen: &str) -> Question {
    let choice = |label: &str, keys: &[&str]| Choice {
        label: label.into(),
        keys: keys.iter().map(|key| (*key).into()).collect(),
        ..Choice::default()
    };
    Question {
        text: "Run cargo test?".into(),
        choices: vec![choice("Yes", &["1"]), choice("No", &["down", "enter"])],
        seen: seen.into(),
        ..Question::default()
    }
}

/// The agent asks something.
fn asking() -> App {
    let mut app = App::talk();
    let effects = app.terminal(&mac("1"), info(input(20, 28, true)));
    assert_eq!(effects, [Effect::AskQuestion(mac("1"))]);
    app
}

#[test]
fn a_message_is_written_and_sent() {
    let mut app = App::talk();
    assert_eq!(
        (app.mode(), app.window().part),
        (Mode::Normal, Part::Composer)
    );
    app.keys("ih");
    assert_eq!(app.got(), "1: h", "text goes to the native field");
    assert_eq!(app.mode(), Mode::Insert);
    app.writes("直して");
    assert_eq!(app.keys("<S-CR>"), []);
    app.writes("please");
    assert_eq!(app.field(), "直して\nplease");
    assert_eq!(app.keys("<CR>"), [send("直して\nplease")]);
    assert_eq!((app.field().as_str(), app.mode()), ("", Mode::Insert));
    assert_eq!(app.keys("<CR>"), []);

    app.writes("again");
    assert_eq!(app.keys("<Esc><CR>"), [send("again")]);
    assert_eq!(app.mode(), Mode::Normal);
}

#[test]
fn the_leader_works_at_once_after_escape() {
    let mut app = App::writing();
    app.writes("half a thought");
    app.keys("<Esc><Space>fb");
    assert_eq!(app.mode(), Mode::Pick);
    assert_eq!(app.got(), "");
    app.keys("<Esc><C-w>v");
    assert_eq!(app.views(), ["1 chat", "empty*"]);
}

#[test]
fn the_native_field_is_set_only_when_the_desk_changed_something() {
    let mut app = App::writing();
    let before = app.composer().revision;
    app.writes("one two");
    assert_eq!(app.composer().revision, before);
    app.keys("<C-w>");
    let composer = app.composer();
    assert_eq!((composer.text.as_str(), composer.cursor), ("one ", 4));
    assert!(composer.revision > before);
    // A paste while the field does not edit.
    app.keys("<Esc>");
    let before = app.composer().revision;
    let response = app.desk.written(1, "one 貼る ", 6);
    app.take(response);
    let composer = app.composer();
    assert_eq!(
        (composer.text.as_str(), composer.insert),
        ("one 貼る ", false)
    );
    assert!(composer.revision > before);
    app.keys("u");
    assert_eq!(app.field(), "one ");
}

#[test]
fn the_field_has_vims_commands() {
    let mut app = App::writing();
    app.writes("日本語 text here");
    app.keys("<Esc>0dw");
    assert_eq!(app.field(), "text here");
    app.keys("d");
    assert_eq!(app.shown().status.pending, "d");
    app.keys("iw<Esc>");
    assert_eq!(app.field(), " here");
    app.keys("wv");
    assert_eq!(app.mode(), Mode::Visual);
    app.keys("e");
    assert_eq!(app.composer().selected, Some((1, 5)));
    app.keys("y");
    assert_eq!(app.copied(), "here");
    app.keys("V");
    assert_eq!(app.mode(), Mode::VisualLine);
    app.keys("<Esc>f<Space>");
    assert_eq!(app.mode(), Mode::Normal, "the space was looked for");
    app.keys("u.");
    assert_eq!(app.got(), "");
}

#[test]
fn the_messages_scroll_and_are_searched_from_the_field() {
    let mut app = App::talk();
    let block = |seq, text: &str| Block {
        seq,
        user: seq == 1,
        text: text.into(),
        ..Block::default()
    };
    app.desk
        .set_blocks(&mac("1"), 0, vec![block(1, "first"), block(2, "second")]);
    let scroll = |by| Effect::Scroll { window: 1, by };
    assert_eq!(app.keys("<C-u>"), [scroll(Scroll::HalfPages(-1))]);
    app.keys("/");
    app.types("first");
    app.keys("<CR>");
    assert_eq!(app.window().block, Some(1));
    assert_eq!(app.window().part, Part::Composer);
}

#[test]
fn what_was_sent_before_comes_back() {
    let mut app = App::writing();
    let said = Block {
        seq: 1,
        user: true,
        text: "from another device".into(),
        ..Block::default()
    };
    app.desk.set_blocks(&mac("1"), 0, vec![said]);
    for (key, text) in [(1, "one"), (2, "two\nlines")] {
        app.writes(text);
        app.keys("<CR>");
        app.desk.sent(&mac("1"), key);
        app.desk.set_prompts(&mac("1"), &[(key, true)]);
        app.desk.set_prompts(&mac("1"), &[]);
    }
    app.writes("new");
    app.keys("<Up>");
    assert_eq!(app.field(), "two\nlines");
    app.keys("<Up>");
    assert_eq!(app.got(), "1: <Up>", "first within the text");
    let response = app.desk.written(1, "two\nlines", 0);
    app.take(response);
    app.keys("<Up>");
    assert_eq!(app.field(), "one");
    app.keys("<C-p><C-p>");
    assert_eq!(app.field(), "from another device");
    app.keys("<C-n><C-n><C-n>");
    assert_eq!(app.field(), "new", "what was being written");
    app.keys("<Esc>k");
    assert_eq!(app.field(), "two\nlines");
    app.keys("j");
    assert_eq!(app.field(), "new");
    // Also after the app was closed.
    let mut app = App::from(Desk::new(Some(&app.desk.save())));
    assert_eq!(app.field(), "new");
    app.keys("k");
    assert_eq!(app.field(), "two\nlines");
}

#[test]
fn what_was_sent_before_may_grow_shorter_while_it_is_looked_through() {
    let said = |texts: &[&str]| -> Vec<Block> {
        let blocks = texts.iter().zip(1..).map(|(text, seq)| Block {
            seq,
            user: true,
            text: (*text).into(),
            ..Block::default()
        });
        blocks.collect()
    };
    for (left, newer) in [(&["five"][..], &["five", "new"][..]), (&[], &["new"])] {
        let mut app = App::writing();
        let all = said(&["one", "two", "three", "four", "five"]);
        app.desk.set_blocks(&mac("1"), 0, all);
        app.writes("new");
        app.keys("<C-p><C-p><C-p><C-p><C-p>");
        assert_eq!(app.field(), "one");
        app.desk.set_blocks(&mac("1"), 0, said(left));
        app.keys("<C-p>");
        assert_eq!(app.field(), "one", "nothing is before it");
        for text in newer {
            app.keys("<C-n>");
            assert_eq!(app.field(), *text);
        }
    }
}

#[test]
fn control_c_empties_the_field_and_then_stops_the_agent() {
    let mut app = App::writing();
    app.status(Status::Working);
    app.writes("no");
    assert_eq!(app.keys("<C-c>"), []);
    assert_eq!(app.field(), "");
    assert!(app.composer().working);
    assert_eq!(app.keys("<C-c>"), [Effect::Stop(mac("1"))]);
    app.keys("<Esc>");
    assert_eq!(
        app.clicks(Click::Send { window: 1 }),
        [Effect::Stop(mac("1"))]
    );
    app.status(Status::Idle);
    assert_eq!(app.keys("<Esc>"), []);
    assert_eq!(app.keys("<Space>as"), [Effect::Stop(mac("1"))]);
}

#[test]
fn chords_no_field_uses_go_to_the_agent() {
    let mut app = App::writing();
    for (key, name) in [
        ("<S-Tab>", "shift+tab"),
        ("<C-o>", "ctrl+o"),
        ("<C-t>", "ctrl+t"),
        ("<C-r>", "ctrl+r"),
        ("<A-p>", "alt+p"),
        ("<A-S-p>", "alt+shift+p"),
    ] {
        assert_eq!(app.keys(key), [press(name)]);
    }
    assert_eq!(app.keys("<C-a>"), []);
    assert_eq!(app.got(), "1: <C-a>");
    app.keys("<Esc>");
    assert_eq!(app.keys("<S-Tab>"), [press("shift+tab")]);
}

#[test]
fn a_slash_offers_the_agents_own_commands() {
    let mut app = App::writing();
    app.writes("/");
    assert_eq!(app.effects, [Effect::AskCommands(mac("1"))]);
    assert_eq!(app.offers(), Vec::<String>::new());
    let command = |name: &str| AgentCommand {
        name: name.into(),
        detail: format!("about {name}"),
    };
    let commands = ["/clear", "/model", "/mcp", "/memory"]
        .map(command)
        .to_vec();
    app.desk.set_agent_commands(&mac("1"), commands);
    assert_eq!(app.offers().len(), 4);
    app.writes("mo");
    assert_eq!(app.effects, [], "they are known");
    assert_eq!(app.offers()[0], "/model");
    let row = app.composer().offers.unwrap().rows[0].clone();
    assert_eq!(
        (row.detail.as_str(), &row.matched[..]),
        ("about /model", &[1, 2][..])
    );
    assert_eq!(app.keys("<CR>"), [send("/model")]);

    // With words after it.
    app.writes("/m");
    app.keys("<C-n><C-p><Tab>");
    assert!(app.field().ends_with(' ') && app.field().starts_with("/m"));
    assert_eq!(app.offers(), Vec::<String>::new());
    app.keys("<C-u>");
    app.writes("/unknown");
    assert_eq!(app.keys("<CR>"), [send("/unknown")]);
    // Not in the middle of a message.
    app.writes("see /m");
    assert_eq!(app.offers(), Vec::<String>::new());
    app.keys("<Esc><Space>a/");
    assert_eq!(app.message(), "Commands need an empty field");
    app.keys("cc<C-c><Esc><Space>a/");
    assert_eq!((app.field().as_str(), app.mode()), ("/", Mode::Insert));
    assert_eq!(
        app.clicks(Click::Offer {
            window: 1,
            index: 0
        }),
        [send("/clear")]
    );
}

#[test]
fn j_and_k_move_in_the_offers_with_ctrl() {
    let mut app = App::writing();
    app.writes("/");
    let commands = ["/clear", "/model", "/mcp"].map(|name| AgentCommand {
        name: name.into(),
        detail: String::new(),
    });
    app.desk.set_agent_commands(&mac("1"), commands.to_vec());
    let chosen = |app: &App| app.composer().offers.unwrap().chosen;
    app.keys("<C-j><C-j>");
    assert_eq!((chosen(&app), app.field().as_str()), (2, "/"));
    app.keys("<C-k>");
    assert_eq!(chosen(&app), 1);
    // Without a list one begins a line, and the other is the field's.
    app.keys("<C-u>");
    app.writes("One");
    app.keys("<C-j>");
    assert_eq!(app.field(), "One\n");
    assert!(!app.desk.key(Key::ctrl('k'), 0).consumed);
}

#[test]
fn an_at_sign_offers_files() {
    let mut app = App::writing();
    app.writes("look at @ma");
    assert_eq!(app.effects, []);
    let find = Effect::Find {
        ask: 1,
        session: mac("1"),
        text: false,
        query: "ma".into(),
    };
    assert_eq!(app.waits(), [find]);
    let found = |path: &str| Found {
        path: path.into(),
        line: None,
        text: String::new(),
    };
    app.desk
        .set_found(1, vec![found("src/main.rs"), found("Makefile")]);
    assert_eq!(app.offers(), ["src/main.rs", "Makefile"]);
    assert_eq!(app.keys("<Down><CR>"), []);
    assert_eq!(app.field(), "look at @Makefile ");
    app.writes("me@example");
    assert_eq!(app.wait_ms, None, "that is no file");
}

#[test]
fn an_at_sign_offers_the_other_sessions_first() {
    let mut app = App::writing();
    app.session(&mac("3"), |info| {
        info.title = Some("Fix the build".into());
        true
    });
    app.writes("Review @");
    let all = ["2  shell  dotfiles", "3  claude  site  Fix the build"];
    assert_eq!(app.offers(), all, "none of another machine, nor this one");
    let row = app.composer().offers.unwrap().rows[1].clone();
    assert_eq!(row.icon.as_deref(), Some("agent-claude"));
    assert_eq!(
        (row.status, row.detail.as_str()),
        (Some(Status::Blocked), "~/repo/site")
    );
    // The files come after a moment, and leave the chosen one chosen.
    app.keys("<Down>");
    app.waits();
    let file = |path: &str| Found {
        path: path.into(),
        line: None,
        text: String::new(),
    };
    app.desk.set_found(1, vec![file("build.rs")]);
    assert_eq!(app.offers(), [all[0], all[1], "build.rs"]);
    assert_eq!(app.keys("<CR>"), [], "nothing is sent");
    assert_eq!(app.field(), "Review @session:3 ");

    // By number, name, agent or title, or by what is written in the end.
    for (typed, offered) in [
        ("3", &all[1..]),
        ("dotf", &all[..1]),
        ("CLAUDE", &[]),
        ("claude", &all[1..]),
        ("build", &all[1..]),
        ("ses", &all[..]),
        ("session:", &all[..]),
        ("session:2", &all[..1]),
        ("session:9", &[]),
    ] {
        app.keys("<C-u>");
        app.writes(&format!("@{typed}"));
        assert_eq!(app.offers(), offered, "{typed}");
    }
    app.keys("<C-u>");
    app.writes("@session:2");
    app.keys("<Tab>");
    assert_eq!(app.field(), "@session:2 ");
}

#[test]
fn a_hub_that_does_not_know_other_sessions_is_offered_none() {
    let mut app = App::writing();
    let mut machines = machines();
    machines[0].protocol = 20;
    app.machines(machines);
    app.writes("@");
    assert_eq!(app.offers(), Vec::<String>::new());
}

#[test]
fn an_offer_replaces_its_word_and_nothing_before_it() {
    // As a Mac writes names, and an emoji of several.
    for word in ["@か\u{3099}か\u{3099}", "@👨\u{200d}👩\u{200d}👧"] {
        let mut app = App::writing();
        app.writes(&format!("look at {word}"));
        app.waits();
        let found = Found {
            path: "画像.png".into(),
            line: None,
            text: String::new(),
        };
        app.desk.set_found(1, vec![found]);
        app.keys("<Tab>");
        assert_eq!(app.field(), "look at @画像.png ", "{word}");
    }
}

#[test]
fn files_go_along_with_the_message() {
    let mut app = App::writing();
    assert_eq!(app.keys("<Esc><Space>af"), [Effect::Attach { window: 1 }]);
    assert_eq!(
        app.clicks(Click::Attach { window: 1 }),
        [Effect::Attach { window: 1 }]
    );
    app.desk
        .attached(app.draft(), "a.png", "/tmp/up/a.png", 2048);
    app.desk.attached(app.draft(), "b.png", "/tmp/up/b.png", 10);
    let first = Attachment {
        name: "a.png".into(),
        path: "/tmp/up/a.png".into(),
        picture: true,
        size: Some(2048),
    };
    assert_eq!(app.composer().attachments.len(), 2);
    assert_eq!(app.composer().attachments[0], first);
    app.clicks(Click::Detach {
        window: 1,
        index: 0,
    });
    app.keys("i");
    app.writes("what is this?");
    assert_eq!(app.keys("<CR>"), [send("/tmp/up/b.png\nwhat is this?")]);
    assert_eq!(app.composer().attachments, []);
}

#[test]
fn backspace_in_the_empty_field_takes_the_last_file_back() {
    let mut app = App::writing();
    app.desk.attached(app.draft(), "a.png", "/tmp/up/a.png", 1);
    app.desk.attached(app.draft(), "b.pdf", "/tmp/up/b.pdf", 1);
    app.writes("x");
    app.got();
    app.keys("<BS>");
    assert_eq!(app.got(), "1: <BS>", "there is text to delete first");
    app.desk.written(1, "", 0);
    app.keys("<BS>");
    let names = |app: &App| -> Vec<String> {
        let files = app.composer().attachments.into_iter();
        files.map(|file| file.name).collect()
    };
    assert_eq!(names(&app), ["a.png"]);
    app.keys("<BS>");
    assert_eq!(names(&app), Vec::<String>::new());
    app.keys("<BS>");
    assert_eq!(app.got(), "1: <BS>", "it is the field's again");
}

#[test]
fn a_file_belongs_to_the_message_it_was_added_to() {
    let mut app = App::writing();
    app.desk.chats.insert(mac("3"), true);
    app.writes("what is this?");
    let first = app.draft();
    // The user goes on in the same window before it is brought there.
    app.desk.open(mac("3"));
    assert_ne!(app.draft(), first);
    app.desk.attached(first, "a.png", "/up/a.png", 1);
    assert_eq!(app.written().1, [""; 0]);
    app.desk.open(mac("1"));
    assert_eq!(app.written().1, ["/up/a.png"]);

    // One for an agent on its way goes along with it, also when that fails.
    app.keys("<Esc><Space>an<CR>");
    let window = app.focus();
    let next = app.draft();
    app.desk.attached(next, "b.png", "/up/b.png", 1);
    app.desk.failed(window, "no omp");
    app.desk.attached(next, "c.png", "/up/c.png", 1);
    assert_eq!(app.written().1, ["/up/a.png"]);
    app.keys("<Space>an<CR>");
    assert_eq!(app.written().1, ["/up/b.png", "/up/c.png"]);
    app.desk.opened(app.focus(), mac("9"));
    app.desk.attached(next, "d.png", "/up/d.png", 1);
    assert_eq!(app.written().1, ["/up/b.png", "/up/c.png", "/up/d.png"]);

    // A session that ended has its message too.
    app.ends(mac("1"));
    app.desk.attached(first, "e.png", "/up/e.png", 1);
    app.runs("session.reopen");
    assert_eq!(app.written().1, ["/up/a.png", "/up/e.png"]);
}

#[test]
fn a_file_for_an_answer_is_written_into_it_while_there_is_one() {
    let mut app = asking();
    let mut asked = question("q1");
    asked.choices[1].writes = true;
    app.desk.set_question(&mac("1"), Some(asked));
    app.keys("2");
    let answer = app.draft();
    app.desk.attached(answer, "a.png", "/up/a.png", 1);
    assert_eq!(app.field(), "/up/a.png ");
    app.terminal(&mac("1"), info(input(26, 28, false)));
    app.desk.attached(answer, "b.png", "/up/b.png", 1);
    assert_eq!(app.written(), (String::new(), Vec::new()));
}

#[test]
fn a_file_opens_beside_the_conversation() {
    let mut app = App::writing();
    let open = |path: &str| Click::Attachment {
        window: 1,
        path: path.into(),
    };
    app.clicks(open("/tmp/up/a.png"));
    assert_eq!(app.views(), ["1 chat", "file /tmp/up/a.png*"]);
    app.clicks(open("/tmp/up/b.png"));
    assert_eq!(app.views(), ["1 chat", "file /tmp/up/b.png*"]);
}

#[test]
fn drafts_with_files_come_back_those_of_older_versions_too() {
    let mut app = App::writing();
    app.desk.attached(app.draft(), "a.png", "/tmp/up/a.png", 7);
    let saved = app.desk.save();
    let size = |saved: &str| {
        let desk = Desk::new(Some(saved));
        let draft = desk.drafts[&mac("1")].saved();
        serde_json::to_string(&draft).unwrap()
    };
    let now = r#"["a.png","/tmp/up/a.png",7]"#;
    assert!(size(&saved).contains(now));
    let older = saved.replace(now, r#"["a.png","/tmp/up/a.png"]"#);
    assert_ne!(older, saved);
    assert!(size(&older).contains(r#"["a.png","/tmp/up/a.png",null]"#));
}

#[test]
fn a_draft_stays_with_its_session() {
    let mut app = App::writing();
    app.writes("for one");
    app.keys("<Esc>");
    app.desk.chats.insert(mac("3"), true);
    app.desk.open(mac("3"));
    assert_eq!(app.field(), "");
    app.desk.open(mac("1"));
    assert_eq!(app.field(), "for one");
    let app = App::from(Desk::new(Some(&app.desk.save())));
    assert_eq!(app.field(), "for one");
}

#[test]
fn the_text_in_the_agents_own_field_moves_into_an_empty_composer() {
    let mut app = App::on(mac("1"), Typing::Normal);
    let mut said = info(input(26, 28, false));
    said.agent.as_mut().unwrap().text = "begun there".into();
    app.terminal(&mac("1"), said.clone());
    app.runs("agent.chat");
    assert_eq!(app.field(), "begun there");
    app.keys("dd");
    app.terminal(&mac("1"), said.clone());
    assert_eq!(app.field(), "", "once");
    app.keys("i");
    app.writes("mine");
    app.runs("agent.chat");
    app.runs("agent.chat");
    assert_eq!(app.field(), "mine");
}

#[test]
fn an_agent_can_be_written_to_while_it_starts() {
    let mut app = App::new();
    app.keys("<Space>an<CR>");
    assert!(app.window().starting);
    assert_eq!(
        (app.mode(), app.window().part),
        (Mode::Insert, Part::Composer)
    );
    assert_eq!(app.strip(), ["omp"]);
    app.writes("fix the tests");
    assert_eq!(app.keys("<CR>"), []);
    assert_eq!(app.field(), "fix the tests");
    assert_eq!(app.strip(), [""; 0]);
    assert_eq!(app.composer().about, ["Sent as soon as omp is there"]);
    app.desk.opened(1, mac("9"));
    assert_eq!(app.views(), ["9 chat*"], "no terminal flashes up before it");
    app.machines(machines());
    assert_eq!(app.effects, []);
    let sent = Effect::Send {
        session: mac("9"),
        text: "fix the tests".into(),
    };
    let starting = TerminalInfo {
        starting: true,
        ..info(None)
    };
    assert_eq!(app.terminal(&mac("9"), starting.clone()), []);
    let window = app.window();
    assert_eq!(window.activity.as_deref(), Some("Starting…"));
    assert!(
        !window.composer.unwrap().working,
        "there is nothing to stop"
    );
    // It may ask something first, e.g. whether it trusts the folder.
    assert_eq!(app.terminal(&mac("9"), info(input(10, 14, true))), []);
    assert_eq!(app.terminal(&mac("9"), info(input(26, 28, false))), [sent]);
    assert_eq!(app.field(), "");
    assert_eq!(app.window().activity, None);

    // What was written for one that fails is there for the next one.
    let mut app = App::new();
    app.keys("<Space>an<CR>");
    app.writes("fix the tests");
    app.desk.failed(1, "no omp");
    app.keys("<Space>an<CR>");
    assert_eq!(app.field(), "fix the tests");

    // An agent whose field nobody can find gets it all the same.
    app.keys("<CR>");
    app.desk.opened(1, mac("9"));
    assert!(matches!(
        app.terminal(&mac("9"), info(None)),
        [Effect::Send { .. }]
    ));
}

/// `fix the tests` waits for an agent that starts in window 1.
fn waiting() -> App {
    let mut app = App::new();
    app.keys("<Space>an<CR>");
    app.writes("fix the tests");
    assert_eq!(app.keys("<CR>"), []);
    app
}

#[test]
fn a_message_reaches_its_agent_wherever_the_user_has_gone() {
    let sent = |app: &App| match &app.effects[..] {
        [Effect::Send { session, text }] => *session == mac("9") && text == "fix the tests",
        [] => false,
        other => panic!("{other:?}"),
    };
    let mut app = waiting();
    app.clicks(Click::Session {
        session: mac("2"),
        split: false,
    });
    app.desk.opened(1, mac("9"));
    assert_eq!(app.views(), ["2*"]);
    // Its machine does not list it yet.
    app.machines(machines());
    assert!(!sent(&app));
    app.lists("9");
    assert!(sent(&app), "its hub waits until it is there");
    app.lists("10");
    assert!(!sent(&app), "once");

    // Listed first, and in a window that was closed.
    let mut app = waiting();
    app.runs("tab.new");
    app.clicks(Click::CloseWindow { window: 1 });
    app.lists("9");
    app.desk.opened(1, mac("9"));
    app.keys("j");
    assert!(sent(&app));

    // Its terminal is let go before it is there.
    let mut app = waiting();
    app.desk.opened(1, mac("9"));
    app.lists("9");
    let starting = TerminalInfo {
        starting: true,
        ..info(None)
    };
    app.terminal(&mac("9"), starting);
    for _ in 0..7 {
        app.runs("tab.new");
        assert!(!sent(&app));
    }
    app.runs("tab.new");
    assert!(sent(&app));
}

#[test]
fn a_message_waits_while_an_agent_out_of_sight_asks_something() {
    let mut app = waiting();
    app.desk.open(mac("2"));
    app.desk.opened(1, mac("9"));
    let mut machines = machines();
    let mut info = machines[0].sessions[0].clone();
    info.id = "9".into();
    info.status = Status::Blocked;
    machines[0].sessions.push(info);
    app.machines(machines);
    assert_eq!(app.effects, [Effect::AskQuestion(mac("9"))]);
    app.status_of(&mac("9"), Status::Idle);
    assert!(matches!(&app.effects[..], [Effect::Send { .. }]));
}

#[test]
fn what_is_written_and_not_sent_stays_with_its_agent() {
    let mut app = App::new();
    app.keys("<Space>an<CR>");
    app.writes("half a thought");
    app.desk.open(mac("2"));
    app.desk.opened(1, mac("9"));
    app.lists("9");
    assert_eq!(app.effects, []);
    app.desk.open(mac("9"));
    assert_eq!(app.field(), "half a thought");
}

#[test]
fn a_message_goes_to_another_agent_only_when_the_user_sends_it() {
    let mut app = waiting();
    app.desk.failed(1, "no omp");
    app.keys("<Space>an<CR>");
    app.desk.opened(1, mac("9"));
    assert_eq!(app.terminal(&mac("9"), info(input(26, 28, false))), []);
    assert_eq!(app.field(), "fix the tests");

    // One that was sent goes to its own agent, not to the next one here.
    let mut app = waiting();
    app.keys("<Esc><Space>an<CR>");
    assert_eq!(app.field(), "");
    app.desk.opened(1, mac("9"));
    app.lists("9");
    assert!(matches!(
        &app.effects[..],
        [Effect::Send { session, .. }] if *session == mac("9")
    ));
}

#[test]
fn what_was_written_for_several_that_failed_is_all_there() {
    let mut app = App::new();
    app.keys("<Space>an<CR>");
    app.writes("first");
    let first = app.focus();
    app.keys("<Esc><Space><Tab><Tab><Space>an<CR>");
    app.writes("second");
    let second = app.focus();
    app.desk.failed(first, "no omp");
    app.desk.failed(second, "no omp");
    app.keys("<Space>an<CR>");
    assert_eq!(app.field(), "second");
    app.keys("<Esc><Space><Tab><Tab><Space>an<CR>");
    assert_eq!(app.field(), "first");
}

#[test]
fn an_agent_that_starts_shows_no_screen_of_its_own() {
    let mut app = App::talk();
    let starting = TerminalInfo {
        starting: true,
        ..info(None)
    };
    app.terminal(&mac("1"), starting.clone());
    assert_eq!(app.window().popup, None);
    assert_eq!(app.wait_ms, None, "nothing is waited for");
    // One that is there and still shows no field has something to say.
    app.terminal(&mac("1"), info(None));
    app.waits();
    assert!(app.window().notice.is_some());
    app.terminal(&mac("1"), starting);
    assert_eq!(app.window().notice, None);
}

#[test]
fn a_working_agent_shows_what_it_does() {
    let mut app = App::talk();
    let mut works = info(input(26, 28, false));
    let agent = works.agent.as_mut().unwrap();
    agent.activity = Some("Catapulting… 2s".into());
    agent.about = vec!["Opus 5.6".into(), "5%".into()];
    app.terminal(&mac("1"), works);
    let window = app.window();
    assert_eq!(window.activity.as_deref(), Some("Catapulting… 2s"));
    assert!(app.composer().working);
    assert_eq!(app.strip(), ["omp"]);
    assert_eq!(app.composer().about, ["Opus 5.6", "5%"]);
}

#[test]
fn a_question_is_answered_from_its_card() {
    let answer = |keys: &[&str]| Effect::Answer {
        session: mac("1"),
        seen: "q1".into(),
        keys: keys.iter().map(|key| (*key).into()).collect(),
        text: None,
    };
    for (keys, picked) in [
        ("1", vec!["1"]),
        ("<CR>", vec!["1"]),
        ("j<CR>", vec!["down", "enter"]),
        ("<Up><CR>", vec!["down", "enter"]),
        ("jk2", vec!["down", "enter"]),
    ] {
        let mut app = asking();
        assert_eq!(app.window().popup, None, "until it is known what it is");
        app.desk.set_question(&mac("1"), Some(question("q1")));
        let window = app.window();
        assert_eq!(window.composer, None);
        let card = window.question.unwrap();
        let labels: Vec<_> = card.choices.iter().map(|choice| &*choice.label).collect();
        assert_eq!(labels, ["Yes", "No"]);
        assert_eq!(app.keys("<Esc>9x"), []);
        app.desk.mistyped = None;
        assert_eq!(app.keys(keys), [answer(&picked)], "{keys}");
        assert!(
            app.window().question.is_some(),
            "until it is known what follows"
        );
        assert_eq!(app.window().popup, None);
        assert_eq!(app.keys("1"), [], "it was answered");
        // Another question may follow without a change on the screen.
        assert_eq!(app.waits(), [Effect::AskQuestion(mac("1"))]);
    }
    let mut app = asking();
    app.desk.set_question(&mac("1"), Some(question("q1")));
    app.keys("<Space>fb<Esc>");
    let picked = app
        .clicks(Click::Choice {
            window: 1,
            index: 1,
        })
        .to_vec();
    assert_eq!(picked, [answer(&["down", "enter"])]);
    app.terminal(&mac("1"), info(input(26, 28, false)));
    assert!(app.window().composer.is_some());
}

#[test]
fn the_first_key_shows_all_of_a_question_that_is_not_all_there() {
    let cut = || {
        let mut app = asking();
        let question = Question {
            cut: true,
            ..question("q1")
        };
        app.desk.set_question(&mac("1"), Some(question));
        app
    };
    let chosen = |app: &App| {
        let card = app.window().question.expect("the card is there");
        (!card.whole).then_some(card.chosen)
    };
    let mut app = cut();
    assert_eq!(chosen(&app), None);
    assert_eq!(app.keys("<CR>"), [], "nothing is approved");
    assert_eq!(app.window().question, None);
    assert!(app.window().popup.is_some(), "the agent's own screen");

    // It stands before the first answer and behind the last.
    let mut app = cut();
    for (key, at) in [("j", Some(0)), ("j", Some(1)), ("j", None), ("k", Some(1))] {
        app.keys(key);
        assert_eq!(chosen(&app), at, "{key}");
    }
    assert!(matches!(app.keys("<CR>"), [Effect::Answer { .. }]));
    assert!(matches!(cut().keys("1"), [Effect::Answer { .. }]));
}

#[test]
fn a_long_question_is_read_to_its_end_before_it_is_answered() {
    let scroll = |by| Effect::ScrollCard {
        window: Some(1),
        by: Scroll::HalfPages(by),
    };
    let mut app = asking();
    app.desk.set_question(&mac("1"), Some(question("q1")));
    let keys = app.window().question.unwrap().scroll_keys;
    assert_eq!((keys.down.as_str(), keys.up.as_str()), ("^d", "^u"));
    for (key, by) in [
        ("<C-d>", 1),
        ("<PageDown>", 1),
        ("<C-u>", -1),
        ("<PageUp>", -1),
    ] {
        assert_eq!(app.keys(key), [scroll(by)], "{key}");
    }
    // They leave the card armed.
    assert!(matches!(app.keys("1"), [Effect::Answer { .. }]));
}

#[test]
fn a_click_in_a_window_that_is_gone_does_nothing_in_another() {
    // A message with a file, and an offer over it.
    let offering = || {
        let mut app = App::writing();
        let said = Block {
            seq: 1,
            folds: true,
            ..Block::default()
        };
        app.desk.set_blocks(&mac("1"), 0, vec![said]);
        let clear = AgentCommand {
            name: "/clear".into(),
            detail: String::new(),
        };
        app.desk.set_agent_commands(&mac("1"), vec![clear]);
        app.desk.attached(app.draft(), "a.txt", "/tmp/a.txt", 1);
        app.writes("/");
        app
    };
    let clicks = |window| {
        let (index, seq, path) = (0, 1, String::from("a.txt"));
        let (part, line) = (Part::Reading, None);
        [
            Click::Choice { window, index },
            Click::Window { window, part },
            Click::Block {
                window,
                seq,
                fold: true,
            },
            Click::File {
                window,
                path: path.clone(),
                line,
            },
            Click::Attachment { window, path },
            Click::Split { window },
            Click::Run {
                window,
                part: StripPart::Agent,
            },
            Click::Compose {
                window,
                at: 0,
                extend: false,
            },
            Click::Offer { window, index },
            Click::Send { window },
            Click::Attach { window },
            Click::Detach { window, index },
        ]
    };
    for at in 0..clicks(0).len() {
        let mut app = if at == 0 { asking() } else { offering() };
        app.desk.set_question(&mac("1"), Some(question("q1")));
        let here = app.focus();
        app.runs("window.split");
        let gone = app.focus();
        app.runs("window.close");
        let before = app.shown();
        let click = clicks(gone)[at].clone();
        assert_eq!(app.clicks(click.clone()), [], "{click:?}");
        assert_eq!(app.shown(), before, "{click:?}");
        let click = clicks(here)[at].clone();
        app.clicks(click.clone());
        let does = !app.effects.is_empty() || app.shown() != before;
        assert!(does, "{click:?}");
    }
}

#[test]
fn a_question_does_not_take_the_rest_of_a_sentence_for_an_answer() {
    let mut app = App::writing();
    app.keys("a");
    app.terminal(&mac("1"), info(input(20, 28, true)));
    app.desk.set_question(&mac("1"), Some(question("q1")));
    assert_eq!(app.keys("1<CR>"), []);
    assert!(app.window().question.is_some());
    app.desk.typed_at = Instant::now().checked_sub(Duration::from_secs(1));
    assert!(matches!(app.keys("1"), [Effect::Answer { .. }]));
}

#[test]
fn a_dialog_that_is_no_question_opens_with_tab() {
    let mut app = asking();
    assert_eq!(app.window().notice, None, "until it is known what it is");
    app.desk.set_question(&mac("1"), None);
    app.waits();
    assert_eq!(app.window().popup, None);
    let notice = app.window().notice.unwrap();
    assert_eq!(
        notice.text,
        "omp waits for an answer on its own screen: ⇥ opens it"
    );
    assert_eq!(notice.keys.len(), 1);
    assert!(!app.window().follows);
    app.keys("<Tab>");
    assert_eq!(app.window().notice, None);
    assert!(app.window().follows, "it is on show");
    let popup = Popup {
        title: "omp".into(),
        rows: Rows {
            top: 20,
            bottom: 28,
        },
        whole: false,
    };
    assert_eq!(app.window().popup, Some(popup));
    assert_eq!(
        (app.mode(), app.window().part),
        (Mode::Program, Part::Terminal)
    );
    app.keys("j<Space><Esc>");
    app.waits();
    assert_eq!(app.got(), "1: j<Space><Esc>");
    app.keys("<C-w>n<C-w>L");
    assert_eq!(app.views(), ["1 chat", "empty*"]);
    app.keys("<C-w>h");
    assert_eq!(app.views(), ["1 chat*", "empty"]);
    // Hidden, until there is another one.
    app.clicks(Click::Away);
    assert_eq!(app.window().popup, None);
    assert_eq!(app.window().part, Part::Composer);
    app.terminal(&mac("1"), info(input(26, 28, false)));
    app.terminal(&mac("1"), info(input(10, 28, true)));
    app.desk.set_question(&mac("1"), None);
    app.waits();
    assert!(app.window().notice.is_some() && app.window().popup.is_none());
    app.clicks(Click::Screen { window: 1 });
    assert!(app.window().popup.is_some());
    app.terminal(&mac("1"), info(input(26, 28, false)));
    assert_eq!(app.window().popup, None);
}

/// The hub finds no field in a narrow terminal, or takes a menu for a dialog.
#[test]
fn keys_go_to_the_agent_only_when_the_user_opened_its_screen() {
    for (seen, status) in [
        (None, Status::Idle),
        (None, Status::Blocked),
        (input(10, 28, true), Status::Idle),
        (input(10, 28, true), Status::Blocked),
    ] {
        let mut app = App::talk();
        app.status(status);
        app.terminal(&mac("1"), info(seen));
        app.desk.set_question(&mac("1"), None);
        if app.wait_ms.is_some() {
            app.waits();
        }
        assert_eq!(app.window().popup, None, "{seen:?} {status:?}");
        assert!(app.window().notice.is_some());
        assert_eq!(app.shown().status.moment[0].text, "its screen");
        assert_eq!(app.window().part, Part::Composer);
        app.keys(":");
        app.types("tabnew 2");
        app.keys("<CR>");
        assert_eq!(app.shown().tabs.len(), 2);
        app.runs("tab.previous");
        app.keys("<C-w>k<Tab>");
        assert!(app.window().popup.is_some());
        assert_eq!(app.got(), "");
        app.keys("x");
        assert_eq!(app.got(), "1: x");
    }
}

#[test]
fn the_dialog_of_a_command_the_user_sent_comes_up_by_itself() {
    let mut app = App::writing();
    app.writes("/model");
    app.keys("<Esc><CR>");
    app.terminal(&mac("1"), info(input(10, 28, true)));
    app.desk.set_question(&mac("1"), None);
    assert!(app.window().popup.is_some());
    app.terminal(&mac("1"), info(input(26, 28, false)));
    assert_eq!(app.window().popup, None);
    // Much later it is something else.
    let terminal = app.desk.terminals.get_mut(&mac("1")).unwrap();
    terminal.commanded = Instant::now().checked_sub(Duration::from_secs(6));
    app.terminal(&mac("1"), info(input(10, 28, true)));
    app.desk.set_question(&mac("1"), None);
    app.waits();
    assert!(app.window().popup.is_none() && app.window().notice.is_some());
}

/// `/config` takes the whole terminal and has no field.
#[test]
fn the_screen_of_a_command_the_user_sent_comes_up_by_itself() {
    for sent in ["/config", "what is in the config?"] {
        let mut app = App::writing();
        app.writes(sent);
        app.keys("<Esc><CR>");
        app.terminal(&mac("1"), info(None));
        assert_eq!(app.window().popup, None, "it may only be drawn");
        app.waits();
        let window = app.window();
        assert_eq!(window.popup.is_some(), sent.starts_with('/'), "{sent}");
        assert_eq!(window.notice.is_none(), window.popup.is_some());
        app.terminal(&mac("1"), info(input(26, 28, false)));
        assert_eq!((app.window().popup, app.window().notice), (None, None));
    }
}

#[test]
fn a_question_is_asked_for_again_when_the_hub_says_that_it_waits() {
    let mut app = asking();
    // It reads none before that.
    app.desk.set_question(&mac("1"), None);
    app.keys("<Tab>");
    assert!(app.window().popup.is_some());
    app.status(Status::Blocked);
    assert_eq!(app.effects, [Effect::AskQuestion(mac("1"))]);
    assert!(app.window().popup.is_some(), "it stands until the answer");
    app.desk.set_question(&mac("1"), Some(question("q1")));
    assert!(app.window().popup.is_none() && app.window().question.is_some());
    app.status(Status::Blocked);
    assert_eq!(app.effects, []);
}

#[test]
fn a_question_that_was_lost_with_the_connection_is_asked_for_again() {
    let connects = |app: &mut App, connected: bool| {
        let mut machines = app.desk.machines.clone();
        machines[0].connected = connected;
        app.machines(machines).to_vec()
    };
    // Another one waits on that machine, out of sight.
    let ask = [mac("1"), mac("3")].map(Effect::AskQuestion);
    for is_told in [true, false] {
        let mut app = asking();
        app.status(Status::Blocked);
        assert_eq!(connects(&mut app, false), []);
        if is_told {
            app.desk.set_question(&mac("1"), None);
        }
        assert_eq!(connects(&mut app, true), ask);
        assert_eq!(connects(&mut app, true), [], "once is enough");
        app.desk.set_question(&mac("1"), None);
        assert_eq!(connects(&mut app, true), [], "the hub could not say");
        assert_eq!(connects(&mut app, false), []);
        assert_eq!(connects(&mut app, true), ask);

        // One on show stays as it is.
        app.desk.set_question(&mac("1"), Some(question("q1")));
        app.desk.set_question(&mac("3"), Some(question("q3")));
        app.keys("j");
        let card = app.window().question;
        assert!(card.as_ref().is_some_and(|card| card.chosen == 1));
        assert_eq!(connects(&mut app, false), []);
        assert_eq!(app.window().question, card);
        assert_eq!(connects(&mut app, true), []);
        assert_eq!(app.window().question, card);
    }
}

#[test]
fn tab_shows_the_agents_own_dialog_instead_of_the_card() {
    let mut app = asking();
    app.desk.set_question(&mac("1"), Some(question("q1")));
    app.keys("<Tab>");
    assert!(app.window().popup.is_some() && app.window().question.is_none());
    app.clicks(Click::Away);
    assert!(app.window().popup.is_none() && app.window().question.is_some());
}

#[test]
fn a_screen_without_a_place_to_write_is_told_after_a_second() {
    let mut app = App::talk();
    app.terminal(&mac("1"), info(None));
    assert_eq!(app.window().popup, None);
    assert!(app.wait_ms.is_some_and(|ms| (900..=1000).contains(&ms)));
    app.waits();
    assert_eq!(app.window().popup, None);
    assert_eq!(
        app.window().notice.unwrap().text,
        "omp shows a screen of its own: ⇥ opens it"
    );
    app.keys("<Tab>");
    let popup = app.window().popup.unwrap();
    assert!(popup.whole);
    assert_eq!(popup.rows, Rows { top: 0, bottom: 29 });
    app.terminal(&mac("1"), info(input(26, 28, false)));
    assert_eq!(app.window().popup, None);
    // A working agent only draws.
    app.status(Status::Working);
    app.terminal(&mac("1"), info(None));
    assert_eq!(app.wait_ms, None);
}

#[test]
fn the_agents_own_screen_opens_over_the_conversation() {
    let mut app = App::talk();
    app.keys("<Space>ap");
    assert!(app.window().popup.unwrap().whole);
    app.keys("x<Esc>y<Esc>");
    assert!(app.window().popup.is_some());
    app.keys("<Esc>");
    assert_eq!(app.window().popup, None);
    assert_eq!(app.got(), "1: x<Esc>y<Esc>");
    app.keys("<Space>ap");
    app.clicks(Click::Away);
    assert_eq!(app.window().popup, None);
}

#[test]
fn a_plain_field_has_no_modes() {
    let mut app = App::talk();
    app.desk.configure("[agents]\nvim = false\n");
    assert_eq!(app.mode(), Mode::Insert);
    app.writes("text");
    app.status(Status::Working);
    assert_eq!(app.keys("<Esc>"), [Effect::Stop(mac("1"))]);
    assert_eq!(app.mode(), Mode::Insert);
    // The app's keys work beside the messages.
    app.status(Status::Idle);
    app.keys("<Esc>");
    assert_eq!(app.window().part, Part::Reading);
    app.keys("i");
    assert_eq!((app.mode(), app.composer().cursor), (Mode::Insert, 4));
}

#[test]
fn the_mouse_puts_the_cursor_into_the_field() {
    let mut app = App::writing();
    app.writes("one two");
    app.keys("<Esc>");
    app.clicks(Click::Compose {
        window: 1,
        at: 3,
        extend: false,
    });
    assert_eq!((app.mode(), app.composer().cursor), (Mode::Insert, 3));
    app.keys("<Esc>");
    app.clicks(Click::Compose {
        window: 1,
        at: 5,
        extend: true,
    });
    assert_eq!(app.mode(), Mode::Visual);
    assert_eq!(app.composer().selected, Some((2, 6)));
}

#[test]
fn a_device_that_may_only_watch_has_no_field() {
    let mut watched = machines();
    watched[0].control = false;
    let mut app = App::talk();
    app.machines(watched);
    assert_eq!(app.window().composer, None);
    assert_eq!(app.window().part, Part::Reading);
    app.keys("1<Space>fb");
    assert_eq!(app.mode(), Mode::Pick);
}

#[test]
fn no_empty_line_is_left_in_the_field() {
    let mut app = App::writing();
    let written = |app: &mut App, text: &str, cursor| {
        let response = app.desk.written(1, text, cursor);
        app.take(response);
    };
    // Return reached the native field while a popup closed.
    let before = app.composer().revision;
    written(&mut app, "\n", 1);
    assert_eq!(app.field(), "");
    assert!(
        app.composer().revision > before,
        "the native field is mended"
    );
    app.writes("日本");
    written(&mut app, "日\n本", 2);
    assert_eq!(app.field(), "日本");
    app.keys("<C-c>");
    // Lines that were begun and not used.
    app.keys("<S-CR><C-j>");
    assert_eq!(app.field(), "\n\n");
    assert_eq!(app.keys("<CR>"), []);
    assert_eq!(app.field(), "");
    app.keys("<S-CR>");
    app.writes("again");
    app.keys("<CR><S-CR>");
    app.desk.returned(&mac("1"), &[], None);
    assert_eq!(app.field(), "again");
    // More than one line is a paste.
    app.keys("<C-c>");
    app.writes("\na\n");
    assert_eq!(app.field(), "\na\n");
    assert_eq!(app.keys("<C-CR>"), [send("a")]);
    app.writes("b");
    assert_eq!(app.keys("<D-CR>"), [send("b")]);

    let mut app = App::on(mac("1"), Typing::Normal);
    let mut said = info(input(26, 28, false));
    said.agent.as_mut().unwrap().text = "\n begun there\n".into();
    app.terminal(&mac("1"), said);
    app.runs("agent.chat");
    assert_eq!(app.field(), "begun there");
}

/// A popup of the agent, the composer below it in Insert mode, and a key that
/// may close the popup.
fn leaving(key: &str) -> App {
    let mut app = App::writing();
    app.terminal(&mac("1"), info(input(20, 28, true)));
    app.desk.set_question(&mac("1"), None);
    app.keys("<Tab>");
    app.keys(key);
    assert_eq!(app.got(), format!("1: {key}"));
    app
}

#[test]
fn keys_after_one_that_closes_a_popup_are_the_composers() {
    for key in ["<Esc>", "<CR>"] {
        let mut app = leaving(key);
        app.keys("hello");
        assert_eq!(app.got(), "", "nobody has them yet");
        app.terminal(&mac("1"), info(input(26, 28, false)));
        assert_eq!(app.field(), "hello", "{key}");
        assert_eq!(app.got(), "");

        // With what the desk does itself, in turn.
        let mut app = leaving(key);
        app.keys("hello<CR>");
        app.terminal(&mac("1"), info(input(26, 28, false)));
        assert_eq!(app.effects, [send("hello")]);
        assert_eq!(app.field(), "");
    }
}

#[test]
fn keys_after_a_closed_popup_reach_the_messages_when_the_user_was_there() {
    let mut app = App::talk();
    app.keys("<C-w>k");
    app.terminal(&mac("1"), info(input(20, 28, true)));
    app.desk.set_question(&mac("1"), None);
    app.keys("<Tab>");
    app.keys("<Esc><Space>fb");
    app.terminal(&mac("1"), info(input(26, 28, false)));
    assert_eq!(app.mode(), Mode::Pick);
    assert_eq!(app.got(), "1: <Esc>");
}

#[test]
fn keys_after_a_popup_are_those_of_the_next_one() {
    let mut app = leaving("<CR>");
    app.keys("jj");
    // While it is drawn there is nothing to tell.
    app.terminal(&mac("1"), info(None));
    assert_eq!(app.got(), "");
    app.terminal(&mac("1"), info(input(15, 28, true)));
    assert_eq!(app.effects, [Effect::AskQuestion(mac("1"))]);
    app.waits();
    assert_eq!(app.got(), "", "it may be a question for the card");
    app.desk.set_question(&mac("1"), None);
    app.waits();
    assert_eq!(app.got(), "1: jj");
    assert_eq!(app.field(), "");
}

#[test]
fn another_dialog_in_place_of_the_first_gets_the_held_keys() {
    let mut app = leaving("<CR>");
    app.keys("jj<CR>x");
    app.terminal(&mac("1"), info(input(15, 28, true)));
    assert_eq!(app.got(), "1: jj<CR>", "and that may close it again");
    app.terminal(&mac("1"), info(input(26, 28, false)));
    assert_eq!(app.field(), "x");
}

#[test]
fn a_popup_that_stays_gets_the_held_keys_in_the_end() {
    let mut app = leaving("<Esc>");
    app.keys("jx");
    assert!(app.wait_ms.is_some_and(|ms| (300..=400).contains(&ms)));
    // The same dialog drawn again says nothing.
    app.terminal(&mac("1"), info(input(20, 28, true)));
    assert_eq!(app.got(), "");
    app.waits();
    assert_eq!(app.got(), "1: jx");
    assert_eq!(app.field(), "");
    app.keys("y");
    assert_eq!(app.got(), "1: y", "nothing is held any more");
}

#[test]
fn a_session_that_still_counts_as_waiting_keeps_the_keys_held() {
    let mut app = leaving("<CR>");
    app.status(Status::Blocked);
    app.desk.set_question(&mac("1"), None);
    app.keys("hi");
    app.terminal(&mac("1"), info(input(26, 28, false)));
    assert_eq!((app.got().as_str(), app.field().as_str()), ("", ""));
    app.status(Status::Working);
    assert_eq!(app.field(), "hi");
}

#[test]
fn keys_meant_for_a_popup_answer_no_question_that_follows() {
    let mut app = leaving("<Esc>");
    app.keys("1");
    app.terminal(&mac("1"), info(None));
    app.status(Status::Blocked);
    app.desk.set_question(&mac("1"), Some(question("q1")));
    app.waits();
    assert!(app.window().question.is_some());
    assert_eq!(app.got(), "");
}

#[test]
fn keys_are_not_held_for_good_when_nobody_says_what_the_agent_asks() {
    for is_away in [false, true] {
        let mut app = leaving("<CR>");
        app.desk
            .configure("[keys.terminal]\n\"cmd+d\" = \"window.vsplit\"\n");
        app.keys("1<CR>");
        app.terminal(&mac("1"), info(None));
        app.terminal(&mac("1"), info(input(15, 28, true)));
        assert_eq!(app.effects, [Effect::AskQuestion(mac("1"))]);
        if is_away {
            let mut away = machines();
            away[0].connected = false;
            app.machines(away);
        }
        app.keys("cmd+d");
        for _ in 0..4 {
            assert_eq!(app.waits(), [], "the answer may still come");
        }
        assert_eq!(app.views(), ["1 chat*"]);
        app.waits();
        assert_eq!(app.views(), ["1 chat", "empty*"], "it works everywhere");
        app.keys("<Esc>");
        assert_eq!(app.field(), "", "it was not meant for the composer");
        assert_eq!(app.got(), "", "nor is it known that it was for the agent");
        app.keys("x");
        assert_eq!(app.got(), "1: x", "nothing is held any more");
    }
}

#[test]
fn held_keys_do_not_follow_a_click_into_another_composer() {
    let mut app = leaving("<Esc>");
    app.desk.chats.insert(mac("3"), true);
    app.clicks(Click::Session {
        session: mac("3"),
        split: true,
    });
    let other = app.focus();
    app.keys("<C-w>h<Esc>hello");
    app.terminal(&mac("1"), info(None));
    app.clicks(Click::Window {
        window: other,
        part: Part::Composer,
    });
    assert_eq!(app.views(), ["1 chat", "3 chat*"]);
    assert_eq!(app.field(), "");
}

#[test]
fn an_answer_in_the_users_own_words_is_written_in_the_field() {
    let mut app = asking();
    let mut asked = question("q1");
    asked.kind = QuestionKind::Approval;
    asked.code = Some("rm -rf target".into());
    asked.choices.push(Choice {
        label: "Something else".into(),
        detail: Some("Tell it what".into()),
        keys: vec!["3".into()],
        writes: true,
        ..Choice::default()
    });
    app.desk.set_question(&mac("1"), Some(asked));
    let card = app.window().question.unwrap();
    assert_eq!((&*card.icon, card.writing), ("shield", false));
    assert_eq!((&*card.agent, &*card.agent_icon), ("omp", "agent-omp"));
    assert_eq!(card.choices[2].detail.as_deref(), Some("Tell it what"));
    assert_eq!(app.keys("3"), []);
    let window = app.window();
    assert!(window.question.unwrap().writing);
    let field = window.composer.unwrap();
    assert_eq!(
        (field.insert, &*field.placeholder),
        (true, "In your own words")
    );
    assert_eq!(
        (app.mode(), app.window().part),
        (Mode::Insert, Part::Composer)
    );
    assert_eq!(app.keys("<CR>"), [], "without words there is no answer");
    app.keys("1<Space>");
    assert_eq!(app.got(), "1: 1<Space>", "they are text here");
    app.writes("trash に入れて");
    app.keys("<S-CR><S-Tab>@");
    app.got();
    assert_eq!(app.field(), "trash に入れて", "it is one line");
    // Back to the other answers, and to the words again.
    app.keys("<Esc>");
    assert!(app.window().composer.is_none());
    assert_eq!(app.mode(), Mode::Normal);
    app.keys("k");
    assert_eq!(app.window().question.unwrap().chosen, 1);
    app.clicks(Click::Choice {
        window: 1,
        index: 2,
    });
    assert_eq!(app.field(), "trash に入れて");
    let answer = Effect::Answer {
        session: mac("1"),
        seen: "q1".into(),
        keys: vec!["3".into()],
        text: Some("trash に入れて".into()),
    };
    assert_eq!(app.keys("<CR>"), [answer]);
    app.terminal(&mac("1"), info(input(26, 28, false)));
    assert_eq!(app.field(), "", "the message is another text");
}

#[test]
fn own_words_do_not_outlive_their_question() {
    let mut app = asking();
    let with_words = |seen: &str| {
        let mut asked = question(seen);
        asked.choices[1].writes = true;
        asked
    };
    app.desk.set_question(&mac("1"), Some(with_words("q1")));
    app.keys("2");
    app.writes("for the first");
    app.desk.set_question(&mac("1"), Some(with_words("q1")));
    assert_eq!(app.field(), "for the first");
    app.desk.set_question(&mac("1"), Some(with_words("q2")));
    assert!(!app.window().question.unwrap().writing);
    app.clicks(Click::Choice {
        window: 1,
        index: 1,
    });
    assert_eq!(app.field(), "");
}

#[test]
fn the_steps_of_a_dialog_follow_one_another_in_the_card() {
    let mut app = asking();
    app.desk.set_question(&mac("1"), Some(question("q1")));
    app.keys("1");
    let title = |app: &App| app.window().question.map(|card| card.text);
    // The hub still sees the old one, then nothing, then the next one.
    let ask = [Effect::AskQuestion(mac("1"))];
    assert_eq!(app.waits(), ask);
    assert!(app.wait_ms.is_some_and(|ms| ms <= 150));
    app.desk.set_question(&mac("1"), Some(question("q1")));
    assert_eq!(app.keys("1"), []);
    assert_eq!(app.waits(), ask);
    app.desk.set_question(&mac("1"), None);
    assert_eq!(app.window().popup, None, "nothing flashes up");
    assert_eq!(app.waits(), ask);
    let mut next = question("q2");
    next.text = "Which one?".into();
    app.desk.set_question(&mac("1"), Some(next));
    assert_eq!(title(&app).as_deref(), Some("Which one?"));
    assert!(matches!(app.keys("2"), [Effect::Answer { .. }]));
    app.terminal(&mac("1"), info(input(26, 28, false)));
    assert_eq!(title(&app), None);
    assert!(app.window().composer.is_some());
    assert_eq!(app.wait_ms, None);
}

#[test]
fn an_answer_that_did_not_arrive_can_be_given_again() {
    let mut app = asking();
    app.desk.set_question(&mac("1"), Some(question("q1")));
    app.keys("1");
    let mut asked = 0;
    while app.wait_ms.is_some() {
        asked += usize::from(!app.waits().is_empty());
        app.desk.set_question(&mac("1"), Some(question("q1")));
    }
    assert_eq!(asked, 12);
    assert!(matches!(app.keys("1"), [Effect::Answer { .. }]));
}

#[test]
fn ticking_an_answer_leaves_the_cursor_on_it() {
    let mut app = asking();
    let list = |seen: &str, labels: [&str; 3]| Question {
        choices: labels
            .map(|label| Choice {
                label: label.into(),
                ..Choice::default()
            })
            .into(),
        ..question(seen)
    };
    app.desk
        .set_question(&mac("1"), Some(list("q1", ["☐ a", "☐ b", "Submit"])));
    app.keys("j<CR>");
    app.desk
        .set_question(&mac("1"), Some(list("q2", ["☐ a", "☑ b", "Submit"])));
    assert_eq!(app.window().question.unwrap().chosen, 1);
    app.keys("j<CR>");
    app.desk
        .set_question(&mac("1"), Some(list("q3", ["☐ c", "☐ d", "Submit"])));
    assert_eq!(app.window().question.unwrap().chosen, 0, "another list");
}

#[test]
fn nothing_is_said_of_a_screen_while_the_question_on_it_is_read() {
    let notice = |app: &App| app.window().notice.map(|notice| notice.text);
    let wants = |app: &mut App| {
        app.status(Status::Blocked);
        assert_eq!(app.effects, [Effect::AskQuestion(mac("1"))]);
    };
    // The dialog is on the screen before the hub says that the session waits,
    // and until then it reads no question.
    for late in [false, true] {
        let mut app = asking();
        if !late {
            app.desk.set_question(&mac("1"), None);
        }
        assert_eq!(notice(&app), None);
        wants(&mut app);
        if late {
            app.desk.set_question(&mac("1"), None);
        }
        Instant::pass(Duration::from_millis(2500));
        assert_eq!(notice(&app), None);
        app.desk.set_question(&mac("1"), Some(question("q1")));
        assert!(app.window().question.is_some());
        app.keys("<Esc>");
        assert_eq!(notice(&app), None);
    }
    // There is none to read.
    let mut app = asking();
    app.desk.set_question(&mac("1"), None);
    wants(&mut app);
    app.desk.set_question(&mac("1"), None);
    assert!(notice(&app).is_some());
    // The hub never says that it waits, or takes too long.
    for blocked in [false, true] {
        let mut app = asking();
        app.desk.set_question(&mac("1"), None);
        if blocked {
            Instant::pass(Duration::from_secs(2));
            wants(&mut app);
        }
        let wait = app.wait_ms.unwrap();
        assert!((2900..=3000).contains(&wait), "{wait}");
        Instant::pass(Duration::from_millis(u64::from(wait) - 100));
        assert_eq!(notice(&app), None);
        Instant::pass(Duration::from_millis(100));
        let response = app.desk.timeout();
        app.take(response);
        assert!(notice(&app).unwrap().contains("waits for an answer"));
    }
}

#[test]
fn nothing_is_said_of_a_screen_right_after_an_answer() {
    let mut app = asking();
    app.status(Status::Blocked);
    app.desk.set_question(&mac("1"), None);
    app.desk.set_question(&mac("1"), Some(question("q1")));
    assert!(matches!(app.keys("1"), [Effect::Answer { .. }]));
    // The dialog leaves and stands there once more, as an agent draws, before
    // the hub tells that the session works.
    app.status(Status::Working);
    app.terminal(&mac("1"), info(input(26, 28, false)));
    app.status(Status::Blocked);
    for _ in 0..3 {
        app.desk.set_question(&mac("1"), None);
    }
    assert_eq!(app.window().notice, None);
    app.status(Status::Working);
    assert_eq!(app.window().notice, None);

    // The hub may read what is left of the dialog as another one.
    let mut app = asking();
    app.status(Status::Blocked);
    app.desk.set_question(&mac("1"), None);
    app.desk.set_question(&mac("1"), Some(question("q1")));
    app.keys("1");
    let left = Question {
        choices: Vec::new(),
        ..question("q2")
    };
    app.desk.set_question(&mac("1"), Some(left));
    assert_eq!(app.window().question, None);
    assert_eq!(app.window().notice, None);
    app.keys("1");
    app.desk.set_question(&mac("1"), Some(question("q3")));
    app.desk.set_question(&mac("1"), None);
    assert_eq!(app.window().notice, None);

    // What stays, and is no question, is told in the end.
    let mut app = asking();
    app.status(Status::Blocked);
    app.desk.set_question(&mac("1"), None);
    app.desk.set_question(&mac("1"), Some(question("q1")));
    app.keys("1");
    while app.window().notice.is_none() {
        app.waits();
        app.desk.set_question(&mac("1"), None);
    }
}
