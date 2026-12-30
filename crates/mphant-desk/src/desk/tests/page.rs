//! Pages in windows: from the words to the page, and from the page to the agent.

use super::*;
use crate::{Block, Changes, Page, PageAct, PageAt, PageSaid, PageShown, Scroll, Step, StepKind};

const SITE: &str = "http://localhost:5173/";

fn address(address: &str) -> PageAt {
    PageAt::Address(address.into())
}

fn file(path: &str) -> PageAt {
    PageAt::File {
        path: path.into(),
        place: String::new(),
    }
}

fn said(address: &str, title: &str) -> PageSaid {
    PageSaid {
        address: address.into(),
        title: title.into(),
        ..PageSaid::default()
    }
}

fn served(port: u16, title: Option<&str>, session: Option<&str>) -> Page {
    Page {
        port,
        https: false,
        title: title.map(Into::into),
        program: "vite".into(),
        session: session.map(Into::into),
        silent: false,
    }
}

impl App {
    /// The conversation of session `1`, in a window with room for two, on machines
    /// that lead to pages.
    fn browsing() -> Self {
        let mut app = Self::talk();
        app.desk.set_area(1201.0, 601.0, 10.0, 20.0);
        let mut machines = app.desk.machines.clone();
        for machine in &mut machines {
            machine.protocol = 24;
        }
        app.machines(machines);
        app
    }

    /// The same with the site beside it, which has come.
    fn on_page() -> Self {
        let mut app = Self::browsing();
        app.follows("http://localhost:5173");
        app.comes(SITE, "Shop");
        app
    }

    fn back_of_head(&self) -> Option<String> {
        self.window().head?.back.map(|back| back.text)
    }

    fn standard(mut self) -> Self {
        self.desk.configure("keyboard = \"standard\"\n");
        self
    }

    /// A click on a link in the window with the keyboard.
    fn follows(&mut self, link: &str) -> &[Effect] {
        let (window, link) = (self.focus(), link.into());
        self.clicks(Click::Link { window, link })
    }

    fn page(&self) -> PageShown {
        self.window().page.expect("a page is here")
    }

    /// The web view of the page here has loaded this.
    fn comes(&mut self, address: &str, title: &str) {
        let page = self.page().number;
        self.desk.page_leads(page, address);
        let response = self.desk.page_said(page, said(address, title));
        self.take(response);
    }

    fn fails(&mut self, why: Option<&str>) -> &[Effect] {
        let response = self.desk.page_failed(self.page().number, why);
        self.take(response);
        &self.effects
    }

    /// What the web views were asked for by the last call.
    fn acts(&self) -> Vec<PageAct> {
        let acts = self.effects.iter().filter_map(|effect| match effect {
            Effect::Page { act, .. } => Some(act.clone()),
            _ => None,
        });
        acts.collect()
    }

    fn says_in_talk(&mut self, text: &str) {
        let block = Block {
            seq: 1,
            text: text.into(),
            ..Block::default()
        };
        self.desk.set_blocks(&mac("1"), 0, vec![block]);
        self.clicks(Click::Window {
            window: 1,
            part: Part::Reading,
        });
    }
}

fn loads(session: SessionRef, at: PageAt) -> PageAct {
    PageAct::Load {
        session,
        at,
        again: false,
    }
}

#[test]
fn a_link_to_the_machine_opens_beside_the_conversation() {
    let mut app = App::browsing();
    app.follows("http://localhost:5173");
    assert_eq!(app.views(), ["1 chat", "page http://localhost:5173/*"]);
    assert_eq!(app.acts(), [loads(mac("1"), address(SITE))]);
    assert!(!app.page().here);
    app.comes(SITE, "Shop");
    let page = app.page();
    assert!(page.here);
    let told = (page.title.as_str(), page.address.as_str());
    assert_eq!(told, ("Shop", "localhost:5173"));
    // It stands beside where it came from, so there is no way back to say.
    assert_eq!(app.back_of_head(), None);

    // Another one of the session comes into the same window and web view.
    app.runs("window.left");
    app.follows("http://127.0.0.1:3000/docs");
    let views = ["1 chat", "page http://127.0.0.1:3000/docs*"];
    assert_eq!(app.views(), views);
    assert_eq!(app.page().number, page.number);
    // All else is the browser's.
    app.runs("window.left");
    let web = "https://a.dev/x";
    assert_eq!(app.follows(web), [Effect::OpenLink(web.into())]);
}

#[test]
fn without_room_the_page_takes_the_place_and_leads_back() {
    let mut app = App::browsing();
    app.desk.set_area(700.0, 601.0, 10.0, 20.0);
    app.follows("http://localhost:5173");
    assert_eq!(app.views(), ["page http://localhost:5173/*"]);
    app.comes(SITE, "");
    assert_eq!(app.back_of_head().unwrap(), "1 miniphant");
    app.keys("q");
    assert_eq!(app.views(), ["1 chat*"]);
    assert_eq!(app.shown().pages, [0; 0]);
}

#[test]
fn every_way_of_a_text_leads_to_its_page() {
    for (keys, said) in [
        ("<CR>", "It is at `localhost:5173`."),
        ("gx", "see http://localhost:5173."),
        ("2gx", "https://a.dev, then http://0.0.0.0:5173"),
        ("<C-v>", "[here](http://localhost:5173)"),
    ] {
        let mut app = App::browsing();
        app.says_in_talk(said);
        app.keys(keys);
        assert_eq!(app.acts(), [loads(mac("1"), address(SITE))], "{keys}");
    }
    // A file of the folder, by its whole path too; a name in a sentence is none.
    let mut app = App::browsing();
    app.says_in_talk("The deck is in `/Users/me/repo/miniphant/out/a.html`");
    app.keys("<CR>");
    assert_eq!(app.views(), ["1 chat", "page out/a.html*"]);
    let mut app = App::browsing();
    app.says_in_talk("I changed index.html");
    app.keys("<CR>");
    assert_eq!(app.views(), ["1 chat*"]);

    // In a text the one under the cursor.
    let mut app = App::browsing();
    app.runs("diff.show");
    app.desk
        .set_text(1, text(&["run it on localhost:5173 or so"]));
    app.keys("gf");
    assert_eq!(app.views(), ["diff*"]);
    app.keys("$3bgf");
    assert_eq!(app.views(), ["page http://localhost:5173/*"]);
    app.keys("q");
    assert_eq!(app.views(), ["diff*"]);
}

#[test]
fn an_html_file_opens_as_a_page_and_its_source_from_there() {
    let mut app = App::browsing();
    let click = |path: &str, line| Click::File {
        window: 1,
        path: path.into(),
        line,
    };
    app.clicks(click("slides/index.html#/3", None));
    assert_eq!(app.views(), ["1 chat", "page slides/index.html#/3*"]);
    let page = app.page().number;
    app.desk.page_leads(
        page,
        "http://localhost:61000/slides/index.html?miniphant-key=ab",
    );
    // He goes on to another slide: that is where he is from then on.
    let now = "http://localhost:61000/slides/index.html#/7";
    app.desk.page_said(page, said(now, "Deck"));
    assert_eq!(app.page().address, "slides/index.html#/7");
    app.keys("<CR>");
    assert_eq!(app.views(), ["1 chat", "file slides/index.html*"]);
    app.keys("q");
    assert_eq!(app.views(), ["1 chat", "page slides/index.html#/7*"]);
    // A line of it is one of the source.
    app.clicks(click("slides/index.html", Some(12)));
    assert_eq!(app.views()[0], "file slides/index.html*");
}

#[test]
fn a_page_goes_by_its_address_at_the_machine() {
    let mut app = App::browsing();
    app.follows("http://localhost:5173/a b");
    let page = app.page().number;
    // The port is taken here.
    app.desk.page_leads(page, "http://localhost:61000/");
    app.desk
        .page_said(page, said("http://localhost:61000/cart?x=1#top", ""));
    assert_eq!(app.page().address, "localhost:5173/cart?x=1#top");
    assert_eq!(app.page().title, "localhost:5173/cart?x=1#top");
    app.keys("yy");
    assert_eq!(app.copied(), "http://localhost:5173/cart?x=1#top");

    // Another port of the machine is led to first, the web is the browser's.
    let response = app
        .desk
        .page_goes(page, "http://localhost:3000/login", false);
    app.take(response);
    let to = address("http://localhost:3000/login");
    assert_eq!(app.acts(), [loads(mac("1"), to)]);
    app.desk.page_leads(page, "http://localhost:62000/login");
    app.desk
        .page_said(page, said("http://localhost:62000/login", ""));
    assert_eq!(app.page().address, "localhost:3000/login");
    // The web view goes back to the one before by itself.
    app.desk
        .page_said(page, said("http://localhost:61000/", "Shop"));
    assert_eq!(app.page().address, "localhost:5173");
    let web = "https://a.dev/";
    let response = app.desk.page_goes(page, web, false);
    assert_eq!(response.effects, []);
    let response = app.desk.page_goes(page, web, true);
    assert_eq!(response.effects, [Effect::OpenLink(web.into())]);
}

#[test]
fn nothing_answers_until_something_does() {
    let mut app = App::browsing();
    app.follows("http://localhost:5173/x");
    app.fails(None);
    let trouble = app.page().trouble.unwrap();
    assert_eq!(trouble.text, "Nothing answers at localhost:5173.");
    assert_eq!((&*trouble.start_key, &*trouble.again_key), ("↩", "r"));
    let load = loads(mac("1"), address("http://localhost:5173/x"));
    // Every two seconds for a minute, then every ten; what it says stays meanwhile.
    for wait in [2_000; 30].into_iter().chain([10_000; 3]) {
        assert_eq!(app.wait_ms, Some(wait));
        app.waits();
        assert_eq!(app.acts(), std::slice::from_ref(&load));
        assert!(app.page().trouble.is_some());
        app.fails(None);
    }
    app.keys("r");
    assert_eq!(app.acts(), std::slice::from_ref(&load));
    app.comes("http://localhost:5173/x", "Shop");
    assert!(app.page().here && app.page().trouble.is_none());
    assert_eq!(app.wait_ms, None);

    // Out of sight nobody asks.
    app.fails(None);
    app.runs("tab.new");
    assert_eq!(app.wait_ms, None);
}

#[test]
fn the_agent_is_asked_to_start_it() {
    let mut app = App::browsing();
    app.follows("http://localhost:5173/x");
    app.fails(None);
    app.keys("<CR>");
    assert_eq!(app.views(), ["1 chat*", "page http://localhost:5173/x"]);
    let written = "Start the server for http://localhost:5173 again.";
    assert_eq!(app.written().0, written);
    assert_eq!(app.mode(), Mode::Insert);
    assert!(!app.effects.iter().any(|e| matches!(e, Effect::Send { .. })));
}

#[test]
fn the_agent_is_told_of_what_is_on_show() {
    let mut app = App::browsing();
    app.keys("i");
    app.writes("The shop.");
    app.follows("http://localhost:5173");
    app.comes("http://localhost:5173/cart", "Cart");
    app.keys("c");
    let draft = app.draft();
    let session = mac("1");
    assert_eq!(app.acts(), [PageAct::Tell { draft, session }]);
    assert_eq!(app.views()[0], "1 chat*");
    assert_eq!(app.mode(), Mode::Insert);
    let text = "The shop.\n\nhttp://localhost:5173/cart\n";
    assert_eq!(app.written().0, text);
    // He writes at once, and what he had selected comes meanwhile.
    app.writes("Make");
    app.desk.page_quoted(draft, "Total\n12 €\n");
    app.desk.attached(draft, "page.png", "/tmp/page.png", 9);
    app.writes(" it red");
    let text = format!("{text}> Total\n> 12 €\n\nMake it red");
    assert_eq!(app.written(), (text, vec!["/tmp/page.png".to_string()]));

    // A page that took the place of the conversation gives it back.
    let mut app = App::browsing();
    app.desk.set_area(700.0, 601.0, 10.0, 20.0);
    app.clicks(Click::File {
        window: 1,
        path: "a.html".into(),
        line: None,
    });
    app.comes("http://localhost:61000/a.html", "");
    app.runs("read.quote");
    assert_eq!(app.views(), ["1 chat*"]);
    assert_eq!(app.written().0, "`a.html`\n");
    app.runs("jump.back");
    assert_eq!(app.views(), ["page a.html*"]);
}

#[test]
fn the_keys_are_the_apps_until_the_page_gets_them() {
    let mut app = App::on_page();
    for (keys, by) in [
        ("3j", Scroll::Lines(3)),
        ("<C-u>", Scroll::HalfPages(-1)),
        ("gg", Scroll::Top),
        ("G", Scroll::Bottom),
    ] {
        app.keys(keys);
        assert_eq!(app.acts(), [PageAct::Scroll(by)], "{keys}");
    }
    app.keys("x");
    assert_eq!(app.got(), "");
    app.keys("i");
    assert_eq!(app.mode(), Mode::Program);
    app.keys("jc<Esc><C-w><Space>");
    assert_eq!(app.got(), "1: jc<Esc><C-w><Space>");
    // Those that work everywhere do so here, too.
    app.keys("<C-\\><C-n>");
    assert_eq!((app.mode(), app.got()), (Mode::Normal, String::new()));
    app.keys("gx");
    assert_eq!(app.acts(), [PageAct::Browse]);
    app.keys("p");
    assert!(app.page().phone);
    app.keys("p");
    assert!(!app.page().phone);
}

#[test]
fn on_the_standard_keyboard_the_page_has_the_keys() {
    let mut app = App::on_page().standard();
    app.desk.set_symbols(true);
    assert_eq!(app.window().part, Part::Terminal);
    app.keys("jc<Esc><CR><Left><D-c><D-v><D-a>");
    assert_eq!(app.got(), "1: jc<Esc><CR><Left><D-c><D-v><D-a>");
    app.keys("<D-r>");
    let again = PageAct::Load {
        session: mac("1"),
        at: address(SITE),
        again: true,
    };
    assert_eq!(app.acts(), [again]);
    app.keys("<D-k>");
    assert_eq!(app.picker().title, "Sessions");
    app.keys("<Esc>");
    app.keys("<D-A-m>");
    assert!(matches!(app.acts()[..], [PageAct::Tell { .. }]));

    // With nothing there the app has them.
    let mut app = App::browsing().standard();
    app.desk.set_symbols(true);
    app.desk.set_area(700.0, 601.0, 10.0, 20.0);
    app.follows("http://localhost:5173");
    let back = |app: &App| app.window().head.unwrap().back.unwrap().key;
    app.fails(None);
    assert_eq!(app.page().trouble.unwrap().again_key, "⌘R");
    assert_eq!(back(&app), "Esc");
    // The page takes `Esc`, and goes back in itself first.
    let page = app.page().number;
    app.desk.page_said(page, said(SITE, "Shop"));
    assert_eq!(back(&app), "⌘[");
    let deeper = PageSaid {
        back: true,
        ..said(SITE, "Shop")
    };
    app.desk.page_said(page, deeper);
    assert_eq!(back(&app), "");
    app.fails(None);
    app.keys("<Esc>");
    assert_eq!(app.views(), ["1 chat*"]);
}

#[test]
fn the_way_back_leads_through_the_page_first() {
    let mut app = App::on_page();
    let page = app.page().number;
    let deeper = PageSaid {
        back: true,
        ..said("http://localhost:5173/cart", "Cart")
    };
    app.desk.page_said(page, deeper);
    app.keys("<C-o>");
    assert_eq!(app.acts(), [PageAct::Back]);
    let first = PageSaid {
        forward: true,
        ..said(SITE, "Shop")
    };
    app.desk.page_said(page, first);
    app.keys("<C-i>");
    assert_eq!(app.acts(), [PageAct::Forward]);
    app.desk.page_said(page, said(SITE, "Shop"));
    app.keys("<C-o>");
    assert_eq!((app.acts(), app.views()[0].as_str()), (vec![], "1 chat*"));
}

#[test]
fn a_search_goes_through_the_page() {
    let mut app = App::on_page();
    let find = |text: &str, back, ahead| PageAct::Find {
        text: text.into(),
        back,
        ahead,
    };
    app.keys("/");
    app.types("tot");
    assert_eq!(app.acts(), [find("tot", false, true)]);
    assert_eq!(app.shown().status.ruler, "");
    let page = app.page().number;
    app.desk.page_found(page, false);
    assert_eq!(app.shown().status.ruler, "no matches");
    app.desk.page_found(page, true);
    app.keys("<CR>N");
    assert_eq!(app.acts(), [find("tot", true, false)]);
    app.desk.page_found(app.page().number, false);
    assert_eq!(app.message(), "No matches for “tot”");
    app.keys("<Esc>");
    assert_eq!(app.acts(), [find("", false, false)]);
}

#[test]
fn a_web_view_stays_as_long_as_its_window_has_the_page() {
    let mut app = App::on_page();
    let page = app.page().number;
    for command in [
        "window.move_left",
        "sidebar.toggle",
        "window.zoom",
        "tab.new",
    ] {
        app.runs(command);
        assert_eq!((app.acts(), app.shown().pages), (vec![], vec![page]));
    }
    app.runs("tab.previous");
    app.runs("window.to_tab");
    assert_eq!((app.acts(), app.page().number), (vec![], page));
    // What comes into its window takes the place of it, and back it is a new one.
    app.runs("diff.show");
    assert_eq!(app.shown().pages, [0; 0]);
    app.runs("jump.back");
    assert_eq!(app.acts(), [loads(mac("1"), address(SITE))]);
    assert_ne!(app.page().number, page);
    app.runs("window.close");
    assert_eq!(app.shown().pages, [0; 0]);
}

#[test]
fn pages_are_back_after_a_restart_and_load_when_they_are_seen() {
    let mut app = App::on_page();
    app.comes("http://localhost:5173/cart", "Cart");
    app.keys("p");
    app.runs("tab.new");
    let mut again = App {
        desk: Desk::new(Some(&app.desk.save())),
        ..App::new()
    };
    let machines = app.desk.machines.clone();
    let away = machines.iter().cloned().map(|machine| Machine {
        connected: false,
        protocol: 0,
        sessions: Vec::new(),
        ..machine
    });
    again.machines(away.collect());
    again.runs("tab.previous");
    let views = ["1", "page http://localhost:5173/cart*"];
    assert_eq!(again.views(), views);
    let waits = "This loads as soon as mac is connected";
    assert_eq!(again.window().problem.unwrap(), waits);
    assert_eq!(again.acts(), []);
    again.machines(machines.clone());
    let load = loads(mac("1"), address("http://localhost:5173/cart"));
    assert_eq!(again.acts(), std::slice::from_ref(&load));
    assert!(again.page().phone);

    // The machine goes while it loads: it does so again. One that is there stays.
    let lost: Vec<_> = machines
        .iter()
        .cloned()
        .map(|machine| Machine {
            connected: false,
            ..machine
        })
        .collect();
    again.machines(lost.clone());
    again.fails(Some("the connection was lost"));
    again.machines(machines.clone());
    assert_eq!(again.acts(), [load]);
    again.comes("http://localhost:5173/cart", "Cart");
    again.machines(lost);
    assert!(again.page().here && again.window().problem.is_none());
    again.machines(machines);
    assert_eq!(again.acts(), []);
}

#[test]
fn a_page_from_files_loads_again_when_the_agent_has_written() {
    let mut app = App::browsing();
    let step = |running| Step {
        seq: 2,
        kind: StepKind::Edit,
        target: Some("a.html".into()),
        running,
        ..Step::default()
    };
    let blocks = |running| {
        vec![Block {
            seq: 2,
            steps: vec![step(running)],
            ..Block::default()
        }]
    };
    app.desk.set_blocks(&mac("1"), 0, blocks(true));
    app.clicks(Click::File {
        window: 1,
        path: "a.html".into(),
        line: None,
    });
    app.comes("http://localhost:61000/a.html", "Deck");
    let again = PageAct::Load {
        session: mac("1"),
        at: file("a.html"),
        again: true,
    };
    // An edit is done, right after it was loaded: not twice within a second.
    let response = app.desk.set_blocks(&mac("1"), 0, blocks(false));
    app.take(response);
    assert_eq!((app.acts(), app.wait_ms), (vec![], Some(1_000)));
    app.waits();
    assert_eq!(app.acts(), std::slice::from_ref(&again));
    // The hub counted other changes.
    app.looks();
    app.looks();
    app.session(&mac("1"), |info| {
        info.changes = Some(Changes {
            files: 1,
            added: 4,
            removed: 0,
        });
        true
    });
    assert_eq!(app.acts(), std::slice::from_ref(&again));
    // A turn with work in it is over, whatever was counted.
    app.status_of(&mac("1"), Status::Working);
    app.looks();
    app.looks();
    app.status_of(&mac("1"), Status::Done);
    assert_eq!(app.acts(), [again]);
    // One of words alone changed nothing.
    let words = Block {
        seq: 3,
        user: true,
        ..Block::default()
    };
    app.desk.set_blocks(&mac("1"), 1, vec![words]);
    app.status_of(&mac("1"), Status::Working);
    app.looks();
    app.looks();
    app.status_of(&mac("1"), Status::Idle);
    assert_eq!(app.acts(), []);
}

#[test]
fn a_conversation_says_what_is_served_for_it() {
    let mut app = App::browsing();
    let asks = |session: Option<&str>| Effect::AskPages {
        machine: "m1".into(),
        session: session.map(Into::into),
    };
    assert_eq!(app.effects, [asks(Some("1"))]);
    assert_eq!(app.window().served, None);
    app.desk
        .set_pages("m1", Some("1"), vec![served(5173, None, Some("1"))]);
    assert_eq!(app.window().served.unwrap(), "localhost:5173");
    // It is asked again when the agent is through, and not in between.
    app.status_of(&mac("1"), Status::Working);
    assert_eq!(app.effects, []);
    app.status_of(&mac("1"), Status::Done);
    assert_eq!(app.effects, [asks(Some("1"))]);
    let pages = vec![
        served(5173, Some("Shop"), Some("1")),
        served(6006, None, Some("1")),
        Page {
            silent: true,
            ..served(5432, None, Some("1"))
        },
    ];
    app.desk.set_pages("m1", Some("1"), pages);
    assert_eq!(app.window().served.unwrap(), "Shop and 1 more");
    app.clicks(Click::Served { window: 1 });
    assert_eq!(app.picker().title, "Open a page");
    app.keys("<Esc>");
    // One opens at once, and is not said beside itself.
    app.desk
        .set_pages("m1", Some("1"), vec![served(5173, Some("Shop"), Some("1"))]);
    app.clicks(Click::Served { window: 1 });
    assert_eq!(app.views(), ["1 chat", "page http://localhost:5173/*"]);
    assert_eq!(app.shown().windows[0].served, None);
}

#[test]
fn the_list_has_what_is_served_then_files_and_what_is_typed() {
    let mut app = App::browsing();
    let touched = Step {
        seq: 2,
        kind: StepKind::Edit,
        target: Some("out/deck.html".into()),
        ..Step::default()
    };
    let block = Block {
        seq: 2,
        steps: vec![touched],
        ..Block::default()
    };
    app.desk.set_blocks(&mac("1"), 0, vec![block]);
    app.keys("<Space>o");
    assert!(app.picker().busy);
    let ask = app.desk.asks;
    let find = Effect::Find {
        ask,
        session: mac("1"),
        text: false,
        query: ".htm".into(),
    };
    assert_eq!(app.effects[1], find);
    app.desk.set_pages("m1", None, vec![]);
    let empty = "Ask the agent to show its page: it appears here";
    assert_eq!(app.rows(), [empty]);
    let pages = vec![
        served(3000, Some("Docs"), Some("3")),
        served(5173, Some("Shop"), Some("1")),
        served(8000, None, None),
    ];
    app.desk.set_pages("m1", None, pages);
    let found = |path: &str| Found {
        path: path.into(),
        line: None,
        text: String::new(),
    };
    let files = ["index.html", "out/deck.html", "htm.rs"].map(found);
    app.desk.set_found(ask, files.to_vec());
    let picker = app.picker();
    let rows = picker.rows.iter();
    let rows: Vec<_> = rows
        .map(|row| (&*row.group, &*row.text, &*row.detail))
        .collect();
    assert_eq!(
        rows,
        [
            ("This session", "Shop", "localhost:5173"),
            ("Other sessions", "Docs", "localhost:3000 · site"),
            ("Other sessions", "vite", "localhost:8000"),
            ("HTML files", "deck.html", "out"),
            ("HTML files", "index.html", ""),
        ]
    );
    assert!(!picker.busy);

    // What is typed counts by itself, unless it is in the list.
    app.types("3000/pricing");
    assert_eq!(app.rows()[0], "localhost:3000/pricing");
    app.types("5173");
    assert_eq!(app.rows()[0], "Shop");
    app.types("docs");
    app.keys("<CR>");
    // It is the other session's.
    let docs = address("http://localhost:3000/");
    assert_eq!(app.acts(), [loads(mac("3"), docs)]);
}

#[test]
fn an_old_hub_is_to_be_updated_and_files_stay_texts() {
    let mut app = App::browsing();
    let mut machines = app.desk.machines.clone();
    machines[0].protocol = 23;
    app.machines(machines);
    app.follows("http://localhost:5173");
    let text = "Update Miniphant on mac to open this page here";
    assert_eq!(
        (app.message().as_str(), app.views()),
        (text, vec!["1 chat*".into()])
    );
    app.runs("page.open");
    assert_eq!(app.message(), text);
    app.clicks(Click::File {
        window: 1,
        path: "a.html".into(),
        line: None,
    });
    assert_eq!(app.views(), ["file a.html*"]);
}

#[test]
fn commands_of_a_page_are_about_the_one_beside() {
    let mut app = App::on_page();
    app.runs("window.left");
    app.runs("page.reload");
    assert!(matches!(
        app.acts()[..],
        [PageAct::Load { again: true, .. }]
    ));
    app.runs("page.phone");
    app.runs("window.right");
    assert!(app.page().phone);
    let mut app = App::browsing();
    app.runs("page.reload");
    assert_eq!(app.message(), "␣o opens a page");
}
