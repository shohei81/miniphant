//! Pictures of every piece with real content, in our own two themes and in
//! Tokyo Night, to look at
//! after a change of their look. Not run by itself:
//!
//! ```sh
//! GDK_SCALE=2 GALLERY=/tmp/gallery xvfb-run -s '-screen 0 2560x2400x24' \
//!     cargo test gallery -- --ignored
//! ```

use std::path::PathBuf;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, glib, pango};
use mphant_desk::palette::{TerminalColors, own, palette};
use mphant_desk::{
    AskCard, Attachment, CardChoice, ChoiceKind, CommandInfo, Composer, ContextShown, Head, Hint,
    Line, LineKind, Message, Mode, MomentKey, MoreTabs, Offers, Part, PickerRow, Popup, Position,
    Prompt, QuestionCard, QuestionKind, ScrollKeys, SessionRef, Status, StatusLine, Step,
    StepDetail, StepKind, StripItem, StripPart, Tab, View, WayBack, Window,
};

use super::steps::StepRow;
use super::{asking, empty, head, hints, picker, status, tabs, talk, text, theme};
use crate::markdown::{LoadImage, Markdown};

struct Gallery {
    folder: PathBuf,
}

impl Gallery {
    fn open() -> Self {
        adw::init().expect("a display");
        gtk::Settings::default()
            .expect("a display")
            .set_gtk_font_name(Some("Cantarell 11"));
        let display = gdk::Display::default().expect("a display");
        let data = concat!(env!("CARGO_MANIFEST_DIR"), "/data");
        let light = gtk::CssProvider::new();
        light.load_from_path(format!("{data}/style.css"));
        let priority = gtk::STYLE_PROVIDER_PRIORITY_APPLICATION;
        gtk::style_context_add_provider_for_display(&display, &light, priority);
        let folder = PathBuf::from(std::env::var("GALLERY").expect("GALLERY names a folder"));
        std::fs::create_dir_all(&folder).expect("a folder for the pictures");
        Self { folder }
    }

    /// Photographs what `make` builds, `width` by `height`, at twice its
    /// size.
    fn shoot(&self, name: &str, width: i32, height: i32, make: impl Fn() -> gtk::Widget) {
        for (theme, colours) in [
            ("light", own(false)),
            ("dark", own(true)),
            ("tokyo", tokyo_night()),
        ] {
            let font = gtk::pango::FontDescription::new();
            theme::set(&palette(&colours), 1.0, &font);
            let window = gtk::Window::new();
            window.set_decorated(false);
            window.set_default_size(width, height);
            window.set_child(Some(&make()));
            window.present();
            settle(400);
            let snapshot = gtk::Snapshot::new();
            snapshot.scale(2.0, 2.0);
            let shown = gtk::WidgetPaintable::new(Some(&window));
            shown.snapshot(&snapshot, f64::from(width), f64::from(height));
            let node = snapshot.to_node().expect("something to see");
            let renderer = window.renderer().expect("a window on show");
            let bounds =
                gtk::graphene::Rect::new(0.0, 0.0, 2.0 * width as f32, 2.0 * height as f32);
            let texture = renderer.render_texture(&node, Some(&bounds));
            texture
                .save_to_png(self.folder.join(format!("{name}-{theme}.png")))
                .expect("a picture");
            window.destroy();
        }
    }
}

/// Lets GTK lay out and draw for a while.
fn settle(ms: u64) {
    let main = glib::MainContext::default();
    let done = Rc::new(std::cell::Cell::new(false));
    let end = done.clone();
    glib::timeout_add_local_once(std::time::Duration::from_millis(ms), move || end.set(true));
    while !done.get() {
        main.iteration(true);
    }
}

fn tokyo_night() -> TerminalColors {
    TerminalColors {
        cursor_text: None,
        selection_text: None,
        background: 0x1a1b26,
        foreground: 0xc0caf5,
        ansi: vec![
            0x15161e, 0xf7768e, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfff, 0xa9b1d6,
            0x414868, 0xf7768e, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfff, 0xc0caf5,
        ],
        cursor: None,
        selection: None,
    }
}

fn session() -> SessionRef {
    SessionRef {
        machine: "m".into(),
        session: "3".into(),
    }
}

fn window(view: View, lines: u32, top: u32, cursor: Option<Position>) -> Window {
    Window {
        id: 1,
        frame: mphant_desk::Rect::default(),
        head: None,
        view,
        focused: true,
        part: Part::Reading,
        starting: false,
        problem: None,
        problem_keys: Vec::new(),
        block: None,
        step: None,
        marked: false,
        opened: Vec::new(),
        whole: Vec::new(),
        selects: false,
        unfolded: Vec::new(),
        frozen: false,
        wrap: false,
        lines,
        top,
        cursor,
        outgoing: Vec::new(),
        composer: None,
        question: None,
        activity: None,
        subagents: None,
        works: false,
        popup: None,
        follows: true,
        notice: None,
        page: None,
        served: None,
    }
}

fn line(gutter: &str, kind: LineKind, text: &str) -> Line {
    Line {
        text: text.into(),
        gutter: gutter.into(),
        kind,
        selected: None,
        found: Vec::new(),
        icon: None,
        added: None,
        removed: None,
        detail: String::new(),
        spans: Vec::new(),
    }
}

/// The heading of a file's changes.
fn heading(path: &str, added: u32, removed: u32) -> Line {
    Line {
        icon: Some(mphant_desk::icon::file(path).into()),
        added: Some(added),
        removed: Some(removed),
        ..line("", LineKind::Heading, path)
    }
}

/// A text view on some lines, of which `total` are said to exist.
fn view(lines: Vec<Line>, window: Window) -> gtk::Widget {
    let keyed = window.focused;
    let first = window.top;
    let view = text::TextView::new(move |_, from, count| {
        let skip = from.saturating_sub(first) as usize;
        lines
            .iter()
            .skip(skip)
            .take(count as usize)
            .cloned()
            .collect()
    });
    let font = pango::FontDescription::from_string("DejaVu Sans Mono 9");
    view.set_metrics(&font, 7.0, 20.0);
    view.show(&window, keyed);
    view.upcast()
}

fn diff() -> gtk::Widget {
    use LineKind::*;
    let mut lines = vec![
        heading("crates/mphantd/src/terminals.rs", 5, 3),
        line("", Hunk, "@@ -118,9 +118,11 @@ impl Terminals"),
        line(
            "118 118  ",
            Plain,
            "    /// 端末の大きさを変える。最後に触った端末が決める。",
        ),
        line(
            "119 119  ",
            Plain,
            "    pub fn resize(&self, id: u64, size: Size) {",
        ),
        line("120     -", Removed, "        self.host.resize(id, size);"),
        line(
            "121     -",
            Removed,
            "        self.screens.lock().unwrap()[&id].resize(size);",
        ),
        line(
            "    120 +",
            Added,
            "        let Some(screen) = self.screens.get(&id) else {",
        ),
        line(
            "    121 +",
            Added,
            "            return; // もう終わったセッション",
        ),
        line("    122 +", Added, "        };"),
        line("    123 +", Added, "        if screen.size() != size {"),
        line("122 124  ", Plain, "\t\tself.changed.notify_waiters();"),
        line("123 125  ", Plain, ""),
        line("124 126  ", Plain, "    }"),
        line("", Quiet, "… 40 unchanged lines"),
        heading("docs/操作.md", 1, 1),
        line("", Hunk, "@@ -3,3 +3,3 @@"),
        line(
            "  3   3  ",
            Plain,
            "先頭キーの初期値は Space です。① ⏵ ★ 😀 👨‍👩‍👧 が２桁ずつ",
        ),
        line(
            "  4     -",
            Removed,
            "ウィンドウ操作は `Ctrl-a` から始まる。",
        ),
        line("      4 +", Added, "ウィンドウ操作は `Ctrl-w` から始まる。"),
    ];
    lines[6].found = vec![(27, 34)];
    lines[4].found = vec![(13, 17)];
    lines[2].selected = Some((8, 27));
    lines[3].selected = Some((0, 47));
    lines[11].selected = Some((0, 0));
    let shown = window(
        View::Diff {
            session: session(),
            turn: None,
        },
        900,
        0,
        Some(Position {
            line: 2,
            column: 10,
        }),
    );
    view(lines, shown)
}

/// Lines that go on below.
fn wrapped() -> gtk::Widget {
    let mut lines = vec![
        line("7", LineKind::Plain, "    pub fn short(&self) {}"),
        line(
            "8",
            LineKind::Plain,
            "    /// 長い行は端で折り返して下に続き、全角の文字が途中で切れることはありません。行番号は最初の行だけに付きます。",
        ),
        line(
            "9",
            LineKind::Plain,
            "    let sentence = \"a line that goes on for much longer than the window is wide, twice\";",
        ),
        line("10", LineKind::Plain, "}"),
    ];
    lines[2].found = vec![(28, 60)];
    let mut shown = window(
        View::File {
            session: session(),
            path: "a.rs".into(),
        },
        40,
        6,
        Some(Position {
            line: 7,
            column: 40,
        }),
    );
    shown.wrap = true;
    view(lines, shown)
}

fn folder() -> gtk::Widget {
    let lines: Vec<Line> = [
        ("..", "folder", ""),
        ("src", "folder", ""),
        ("tests", "folder", ""),
        ("build.rs", "", "412 B"),
        ("Cargo.toml", "", "1.2 kB"),
        ("Cargo.lock", "", "48 kB"),
        ("schema.json", "", "9.6 kB"),
        ("wire-trace.png", "", "212 kB"),
        ("screens.tar.zst", "", "3.4 MB"),
        ("LICENSE", "", "1.1 kB"),
        ("設計メモ.md", "", "6.0 kB"),
    ]
    .into_iter()
    .map(|(name, icon, detail)| {
        let icon = match icon {
            "" => mphant_desk::icon::file(name),
            icon => icon,
        };
        Line {
            icon: Some(icon.into()),
            detail: detail.into(),
            ..line("", LineKind::Plain, name)
        }
    })
    .collect();
    let shown = window(
        View::Files {
            session: session(),
            path: "crates".into(),
        },
        lines.len() as u32,
        0,
        Some(Position { line: 2, column: 0 }),
    );
    view(lines, shown)
}

fn file() -> gtk::Widget {
    let source = include_str!("text.rs");
    let lines: Vec<Line> = source
        .lines()
        .zip(1..)
        .skip(60)
        .map(|(text, number)| line(&number.to_string(), LineKind::Plain, text))
        .collect();
    let total = source.lines().count() as u32;
    let mut shown = window(
        View::File {
            session: session(),
            path: "linux/src/desk/text.rs".into(),
        },
        total,
        60,
        Some(Position {
            line: 66,
            column: 4,
        }),
    );
    shown.focused = false;
    view(lines, shown)
}

fn picker(
    query: &str,
    ghost: &str,
    chosen: u32,
    rows: Vec<PickerRow>,
    strip: Vec<StripItem>,
) -> gtk::Widget {
    picks(mphant_desk::Picker {
        title: "New session".into(),
        window: None,
        prefix: String::new(),
        query: query.into(),
        ghost: ghost.into(),
        placeholder: "Folder".into(),
        rows,
        chosen,
        busy: false,
        looking: None,
        connect: None,
        strip,
        tree: Vec::new(),
        footnote: String::new(),
    })
}

fn picks(shown: mphant_desk::Picker) -> gtk::Widget {
    let picker = picker::Picker::new();
    let over = gtk::Overlay::new();
    over.set_child(Some(&file()));
    over.add_overlay(&picker.root);
    let within = shown.window.map(|_| mphant_desk::Rect {
        x: 480.0,
        y: 28.0,
        width: 480.0,
        height: 480.0,
    });
    picker.show(Some(&shown), within);
    picker.field().connect_map(|field| {
        field.grab_focus_without_selecting();
    });
    keep(&over, picker);
    over.upcast()
}

/// Keeps a piece's callbacks alive as long as its widget.
fn keep<T: 'static>(widget: &impl IsA<gtk::Widget>, piece: T) {
    let piece = std::cell::RefCell::new(Some(piece));
    widget.connect_destroy(move |_| drop(piece.take()));
}

fn row(text: &str, detail: &str, matched: &[u32], status: Option<Status>) -> PickerRow {
    PickerRow {
        group: String::new(),
        text: text.into(),
        detail: detail.into(),
        matched: matched.to_vec(),
        icon: (!text.starts_with('/')).then(|| match status {
            Some(_) => "agent-claude".into(),
            None => "folder-git-2".into(),
        }),
        status,
        ..PickerRow::default()
    }
}

/// What a new session starts with, while `open` is chosen.
fn strip(open: Option<StripPart>) -> Vec<StripItem> {
    [
        (StripPart::Agent, Some("agent-claude"), "Claude Code", "^a"),
        (StripPart::Model, None, "Opus 5.6", "^o"),
        (StripPart::Effort, None, "High", "^e"),
        (StripPart::Machine, Some("laptop"), "研究室のパソコン", "^r"),
    ]
    .map(|(part, icon, text, key)| StripItem {
        part,
        icon: icon.map(str::to_owned),
        text: text.into(),
        key: key.into(),
        open: open == Some(part),
        on: None,
    })
    .into()
}

fn agents() -> gtk::Widget {
    let agent = |name: &str, title: &str, detail: &str, action: Option<&str>| PickerRow {
        icon: Some(format!("agent-{name}")),
        text: title.into(),
        detail: detail.into(),
        current: name == "claude",
        quiet: action.is_some(),
        action: action.map(str::to_owned),
        ..PickerRow::default()
    };
    let rows = vec![
        agent("claude", "Claude Code", "Claude Max", None),
        agent("codex", "Codex", "ChatGPT", None),
        agent("grok", "Grok", "", Some("Sign in")),
        agent("opencode", "opencode", "", Some("インストール")),
    ];
    picker("", "", 2, rows, strip(Some(StripPart::Agent)))
}

fn folders() -> gtk::Widget {
    let mut rows = vec![
        row("~/Documents/repo/miniphant", "2m", &[17, 18, 19, 20], None),
        row("~/Documents/repo/ミニマップ設定", "3d", &[], None),
        row(
            "~/src/github.com/example/minimal-terminal-emulator-with-a-long-name-that-is-cut/crates/mini",
            "zoxide",
            &[25, 26, 27, 28],
            None,
        ),
    ];
    for index in 0..12 {
        rows.push(row(
            &format!("~/src/mini-{index}"),
            "ghq",
            &[6, 7, 8, 9],
            None,
        ));
    }
    picker("mini", "phant", 1, rows, strip(None))
}

/// A new session with a working tree of its own.
fn trees(on: bool) -> gtk::Widget {
    let item = |part, icon: Option<&str>, text: &str, key: &str, on| StripItem {
        part,
        icon: icon.map(str::to_owned),
        text: text.into(),
        key: key.into(),
        open: false,
        on,
    };
    let title = "Working tree of its own";
    let mut tree = vec![item(StripPart::Worktree, None, title, "^g", Some(on))];
    let mut footnote = String::new();
    if on {
        let branch = "Branch (one is made up without a name)";
        let icon = Some("git-branch");
        tree.push(item(StripPart::Branch, icon, branch, "^b", None));
        footnote =
            "On a branch of its own, from the last commit. What is not committed stays behind."
                .into();
    }
    picks(mphant_desk::Picker {
        title: "New session".into(),
        window: None,
        prefix: String::new(),
        query: String::new(),
        ghost: String::new(),
        placeholder: "Search, or type a path".into(),
        rows: vec![row("miniphant", "~/Documents/repo · here", &[], None)],
        chosen: 0,
        busy: false,
        looking: None,
        connect: None,
        strip: strip(None),
        tree,
        footnote,
    })
}

fn ending_card() -> gtk::Widget {
    asked(ending())
}

fn ending() -> AskCard {
    AskCard {
        title: "End claude  miniphant?".into(),
        icon: "agent-claude".into(),
        text: Some("It is still working.".into()),
        choices: vec![
            choice(
                "End and keep its working tree",
                "~/Documents/repo/miniphant.worktrees/fix-login",
                ChoiceKind::Pick,
            ),
            choice(
                "End and remove it",
                "Its branch stays when it has commits of its own",
                ChoiceKind::Deny,
            ),
            choice("Let it go on", "", ChoiceKind::Pick),
        ],
        chosen: Some(2),
        scroll_keys: scroll_keys(),
    }
}

fn own_words(window: &mut Window) {
    written(window).insert = true;
    window.question = Some(QuestionCard {
        title: Some("Database".into()),
        text: "Where should the invoices be kept?".into(),
        choices: vec![
            choice(
                "Postgres (Recommended)",
                "Runs on the server already; backups are set up there",
                ChoiceKind::Pick,
            ),
            choice("SQLite", "サービスの隣のファイル一つ", ChoiceKind::Pick),
            CardChoice {
                writes: true,
                ..choice("Other…", "", ChoiceKind::Pick)
            },
        ],
        chosen: 2,
        writing: true,
        ..question("omp", "agent-omp", QuestionKind::Question)
    });
}

/// 2000 characters.
fn long_command() -> String {
    let step = "cargo build --release --target aarch64-apple-darwin && ";
    let mut command = step.repeat(40);
    command.truncate(1980);
    command + " # the very last one"
}

fn question(agent: &str, icon: &str, kind: QuestionKind) -> QuestionCard {
    QuestionCard {
        agent: agent.into(),
        agent_icon: icon.into(),
        kind,
        icon: match kind {
            QuestionKind::Approval => "shield",
            QuestionKind::Question => "message-circle-question",
        }
        .into(),
        title: None,
        text: String::new(),
        code: None,
        cut: false,
        whole: false,
        choices: Vec::new(),
        chosen: 0,
        writing: false,
        ask: String::new(),
        scroll_keys: scroll_keys(),
    }
}

/// The first card in it that scrolls, at its end.
fn scrolled(root: gtk::Widget) -> gtk::Widget {
    fn find(widget: &gtk::Widget) -> Option<super::asked::Asked> {
        if let Some(card) = widget.downcast_ref() {
            return Some(Clone::clone(card));
        }
        std::iter::successors(widget.first_child(), gtk::Widget::next_sibling)
            .find_map(|child| find(&child))
    }
    let card = find(&root).expect("a card is in it");
    gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(50), move || {
        card.scroll(mphant_desk::Scroll::Bottom);
    });
    root
}

fn wants_in(name: &str) -> gtk::Widget {
    let card = super::connect::RequestCard::new();
    card.show(Some(&mphant_desk::RequestCard {
        hub: String::new(),
        id: 1,
        name: name.trim().into(),
        kind: mphant_desk::DeviceKind::Computer,
        icon: "monitor".into(),
        number: "048 192".into(),
        both: false,
        joins: true,
        machine: "air".into(),
        more: 2,
        scroll_keys: scroll_keys(),
    }));
    let over = gtk::Overlay::new();
    over.set_child(Some(&file()));
    over.add_overlay(&card.root);
    keep(&over, card);
    over.upcast()
}

fn scroll_keys() -> ScrollKeys {
    ScrollKeys {
        down: "^d".into(),
        up: "^u".into(),
        on: String::new(),
    }
}

/// What stands over everything without a way beside its answers.
fn joining_card() -> gtk::Widget {
    asked(AskCard {
        title: "MacBook Airのデバイスと一緒に使いますか？".into(),
        icon: "link".into(),
        text: Some("iPhoneとMacBook Airからhomeのセッションを開けるようになり、このデバイスからはstudioとminiを開けるようになります。".into()),
        choices: vec![
            choice("一緒に使う", "", ChoiceKind::Pick),
            choice("studioだけ", "", ChoiceKind::Pick),
        ],
        chosen: None,
        scroll_keys: scroll_keys(),
    })
}

fn asked(question: AskCard) -> gtk::Widget {
    let card = asking::AskCard::new(question.chosen.is_some());
    let over = gtk::Overlay::new();
    over.set_child(Some(&file()));
    over.add_overlay(&card.root);
    card.show(Some(&question));
    keep(&over, card);
    over.upcast()
}

fn sessions() -> gtk::Widget {
    picker("", "", 0, some_sessions(), Vec::new())
}

fn some_sessions() -> Vec<PickerRow> {
    let session = |number: &str, name: &str, title: &str, status| PickerRow {
        number: Some(number.into()),
        ..row(name, title, &[], Some(status))
    };
    vec![
        session("3", "miniphant", "Pivot the Linux app", Status::Working),
        session("5", "dotfiles", "リリースノートを書く", Status::Blocked),
        session("6", "site", "Fix the build", Status::Done),
        session("12", "npm run dev  ~/site", "", Status::Idle),
    ]
}

/// What a window is asked that was just split off.
fn split() -> gtk::Widget {
    let action = |text: &str, icon: &str, keys: &str| PickerRow {
        icon: Some(icon.into()),
        keys: keys.into(),
        ..row(text, "", &[], None)
    };
    let mut rows = some_sessions();
    rows.push(action("New session here", "plus", "␣an"));
    rows.push(action("Shell here", "square-terminal", "␣tn"));
    rows.push(action("以前の会話", "history", "␣fr"));
    picks(mphant_desk::Picker {
        window: Some(2),
        title: "Show here".into(),
        placeholder: "Session".into(),
        ..plain(rows)
    })
}

/// The line after `:`.
fn line_open() -> gtk::Widget {
    let command = |text: &str, detail: &str, keys: &str, matched: &[u32]| PickerRow {
        icon: Some("x".into()),
        keys: keys.into(),
        ..row(text, detail, matched, None)
    };
    picks(mphant_desk::Picker {
        prefix: ":".into(),
        title: "Command".into(),
        query: "bd".into(),
        ghost: "elete".into(),
        ..plain(vec![
            command("End session", "", "␣bd", &[]),
            command("End session and its working tree", ":bwipeout", "", &[]),
            command("セッションを切り替える", "", "␣bb", &[]),
        ])
    })
}

fn plain(rows: Vec<PickerRow>) -> mphant_desk::Picker {
    mphant_desk::Picker {
        window: None,
        title: String::new(),
        prefix: String::new(),
        query: String::new(),
        ghost: String::new(),
        placeholder: String::new(),
        rows,
        chosen: 0,
        busy: false,
        looking: None,
        connect: None,
        strip: Vec::new(),
        tree: Vec::new(),
        footnote: String::new(),
    }
}

fn bars() -> gtk::Widget {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 24);
    let bar = tabs::TabBar::new();
    let tab = |title: &str, current, waiting| Tab {
        title: title.into(),
        number: title.starts_with("mini").then(|| "3".into()),
        icon: Some("agent-codex".into()),
        current,
        shown: true,
        waiting,
        held: Vec::new(),
    };
    let more = |count, waiting| MoreTabs { count, waiting };
    let mut all = vec![
        tab("miniphant", true, false),
        tab("リリース作業", false, true),
        tab(
            "a very long title that does not fit into its tab",
            false,
            false,
        ),
    ];
    let hidden = Tab {
        shown: false,
        ..tab("hidden", false, true)
    };
    all.resize(60, hidden.clone());
    all.splice(0..0, vec![hidden; 12]);
    bar.show(&all, more(12, false), more(57, true));
    root.append(&bar.root);
    keep(&root, bar);

    let say = |text: &str, error| Message {
        text: text.into(),
        keys: Vec::new(),
        error,
        command: String::new(),
    };
    let moment = |shown: &str, text: &str, back| MomentKey {
        shown: shown.into(),
        text: text.into(),
        command: "read.close".into(),
        back,
    };
    let ended = Message {
        text: "miniphant has ended. ␣bu opens it again with its working tree".into(),
        keys: vec![(21, 24)],
        error: false,
        command: "session.reopen".into(),
    };
    let line = |mode: &str, message| StatusLine {
        mode: mode.into(),
        icon: Some("agent-omp".into()),
        name: "miniphant".into(),
        machine: Some("studio".into()),
        branch: Some("main".into()),
        added: Some(18),
        removed: Some(4),
        number: Some("3".into()),
        pending: "␣a".into(),
        ruler: "12,4  38%".into(),
        waiting: 2,
        waiting_key: "␣aa".into(),
        moment: vec![
            moment("q", "back", true),
            moment("⏎", "open", false),
            moment("c", "comment", false),
            moment("/", "search", false),
            moment("g?", "keys", false),
        ],
        message,
        ..StatusLine::default()
    };
    let quiet = StatusLine {
        mode: "INSERT".into(),
        icon: Some("agent-goose".into()),
        number: Some("12".into()),
        name: "ドキュメントの整理".into(),
        moment: vec![
            moment("⏎", "送信", false),
            moment("esc", "ノーマル", false),
            moment("/", "コマンド", false),
            moment("@", "ファイル", false),
        ],
        ..StatusLine::default()
    };
    let program = StatusLine {
        mode: "PROGRAM".into(),
        icon: Some("agent-shell".into()),
        name: "vim dotfiles".into(),
        number: Some("7".into()),
        moment: vec![MomentKey {
            command: "terminal.leave".into(),
            ..moment("^\\ ^n", "leave", true)
        }],
        ..StatusLine::default()
    };
    let here = View::Session {
        session: session(),
        chat: true,
    };
    let search = Prompt {
        label: "/".into(),
        text: "resize".into(),
    };
    for (shown, mode, prompt) in [
        (line("NORMAL", None), Mode::Normal, None),
        (quiet, Mode::Insert, None),
        (program, Mode::Program, None),
        (
            line("VISUAL LINE", Some(say("3行をコピーしました", false))),
            Mode::VisualLine,
            None,
        ),
        (
            line("NORMAL", Some(say("The hub on mini does not answer", true))),
            Mode::Normal,
            None,
        ),
        (line("NORMAL", Some(ended)), Mode::Normal, None),
        (line("NORMAL", None), Mode::Prompt, Some(&search)),
    ] {
        let bar = status::StatusBar::new();
        bar.show(&shown, &here, mode, prompt);
        root.append(&bar.root);
        keep(&root, bar);
    }
    let way = |text: &str, key: &str| {
        Some(WayBack {
            text: text.into(),
            key: key.into(),
        })
    };
    for (focused, view, back, detail, machine, width) in [
        (true, here.clone(), None, "Close idle links", None, 720),
        (true, here.clone(), None, "", Some("studio"), 720),
        (false, here.clone(), None, "", Some("studio"), 190),
        (
            false,
            here,
            None,
            "",
            Some("build-server-in-the-basement"),
            280,
        ),
        (
            true,
            View::File {
                session: session(),
                path: "crates/mphantd/src/terminals.rs".into(),
            },
            way("changes", "q"),
            "crates/mphantd/src/terminals.rs",
            Some("studio"),
            420,
        ),
        (
            false,
            View::Diff {
                session: session(),
                turn: None,
            },
            way("3 a session with a name longer than its head", "q"),
            "changes",
            Some("studio"),
            720,
        ),
    ] {
        let mut shown = window(view, 0, 0, None);
        shown.focused = focused;
        let line = head::WindowHead::new();
        line.show(
            &shown,
            &Head {
                icon: Some("agent-claude".into()),
                number: Some("3".into()),
                name: "miniphant".into(),
                detail: detail.into(),
                machine: machine.map(Into::into),
                branch: Some("main".into()),
                back,
                frame: mphant_desk::Rect {
                    width: width.into(),
                    ..mphant_desk::Rect::default()
                },
                ..Head::default()
            },
            focused,
        );
        line.root.set_halign(gtk::Align::Start);
        line.root.set_size_request(width, -1);
        root.append(&line.root);
        keep(&root, line);
    }

    let hint = |keys: &str, text: &str, group: bool| Hint {
        keys: keys.into(),
        shown: keys.into(),
        text: text.into(),
        icon: group.then(|| "bot".into()),
        group,
    };
    let panel = hints::Hints::new();
    panel.show(&[
        hint("a", "Agents", true),
        hint("b", "Show or hide the sidebar", false),
        hint("e", "Files", false),
        hint("f", "Find", true),
        hint("g", "Changes", true),
        hint("s", "サイドバーへ", false),
        hint("t", "ターミナル", true),
        hint("w", "Windows", true),
        hint("?", "Keys", false),
        hint("]", "Next session", false),
        hint("⇥", "Tabs", true),
    ]);
    root.append(&panel);
    root.upcast()
}

fn empties() -> gtk::Widget {
    let root = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    root.set_homogeneous(true);
    let command = |name: &str, title: &str, key: &str| CommandInfo {
        name: name.into(),
        title: title.into(),
        keys: vec![key.into()],
        shown: vec![key.into()],
        icon: None,
    };
    let commands = [
        command("agent.new", "New session", "␣an"),
        command("terminal.new", "新しいシェル", "␣tn"),
        command("session.find", "Find a session", "␣fb"),
        command("help.commands", "All commands", "␣fc"),
        command("help.keys", "Keys", "␣?"),
    ];
    for (starting, problem) in [
        (false, None),
        (true, None),
        (
            false,
            Some("claude is not installed on mini, or not in the PATH of your login shell."),
        ),
    ] {
        let mut shown = window(View::Empty, 0, 0, None);
        shown.starting = starting;
        shown.problem = problem.map(str::to_owned);
        let empty = empty::EmptyWindow::new();
        empty.show(&shown, &commands, false);
        root.append(&empty.root);
        keep(&root, empty);
    }
    root.upcast()
}

/// There is one, and no other.
fn pictures() -> LoadImage {
    Rc::new(|address, answer| {
        let icon = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/data/dev.miniphant.Miniphant.png"
        );
        answer(match address {
            "icon.png" => gdk::Texture::from_filename(icon).ok(),
            _ => None,
        });
    })
}

fn markdown(source: &str) -> gtk::Widget {
    let view = Markdown::new(pictures());
    view.set_source(source);
    let page = gtk::Box::new(gtk::Orientation::Vertical, 0);
    for margin in ["margin-top", "margin-bottom", "margin-start", "margin-end"] {
        page.set_property(margin, 24);
    }
    page.append(&view);
    page.upcast()
}

/// Rows of a terminal, as the app hands them in.
fn terminal(rows: &[&str]) -> gtk::Widget {
    let label = gtk::Label::new(Some(&rows.join("\n")));
    label.set_xalign(0.0);
    let attributes = pango::AttrList::new();
    let font = pango::FontDescription::from_string("DejaVu Sans Mono 9");
    attributes.insert(pango::AttrFontDesc::new(&font));
    label.set_attributes(Some(&attributes));
    label.upcast()
}

fn conversation(change: impl Fn(&mut Window) + 'static, rows: &'static [&str]) -> gtk::Widget {
    let messages = gtk::ScrolledWindow::new();
    let page = markdown(
        "The build fails because `target/` is stale. **What I changed:**\n\n1. `scripts/clean.sh` removes only what this build made.\n2. パスに空白が入る場合のテスト。\n\n```sh\ncargo clean -p mphantd && cargo test\n```",
    );
    page.set_size_request(talk::column(960), -1);
    page.set_halign(gtk::Align::Center);
    messages.set_child(Some(&page));
    let talk = talk::Talk::new(&messages, &terminal(rows));
    let mut shown = window(
        View::Session {
            session: session(),
            chat: true,
        },
        0,
        0,
        None,
    );
    shown.part = Part::Composer;
    shown.composer = Some(Composer {
        placeholder: "Message to Claude Code".into(),
        strip: vec![
            run(StripPart::Agent, "Claude Code"),
            run(StripPart::Model, "Opus 5.6"),
            run(StripPart::Effort, "High"),
        ],
        about: vec!["auto mode on".into()],
        context: Some(ContextShown {
            figure: "42 %".into(),
            ..ContextShown::default()
        }),
        ..Composer::default()
    });
    change(&mut shown);
    talk.set_images(pictures());
    talk.show_leave("^\\ ^n");
    talk.show(&shown, Some("agent-claude"), true);
    let root = talk.root.clone();
    keep(&root, talk);
    root
}

fn run(part: StripPart, text: &str) -> StripItem {
    StripItem {
        part,
        icon: (part == StripPart::Agent).then(|| "agent-claude".into()),
        text: text.into(),
        key: String::new(),
        open: false,
        on: None,
    }
}

fn nearly_full(window: &mut Window) {
    written(window).context = Some(ContextShown {
        figure: "85 %".into(),
        warning: Some("Context 85 % full · /compact".into()),
        ..ContextShown::default()
    });
}

fn written(window: &mut Window) -> &mut Composer {
    window.composer.get_or_insert_default()
}

fn choice(label: &str, detail: &str, kind: ChoiceKind) -> CardChoice {
    CardChoice {
        label: label.into(),
        detail: (!detail.is_empty()).then(|| detail.into()),
        kind,
        writes: false,
    }
}

fn timeline() -> gtk::Widget {
    let step = |seq, kind, title: &str, target: &str| Step {
        seq,
        kind,
        title: title.into(),
        target: (!target.is_empty()).then(|| target.into()),
        took_ms: Some(seq * 900),
        ..Step::default()
    };
    let steps = [
        step(1, StepKind::Read, "Read", "README.md"),
        Step {
            added: Some(7),
            removed: Some(4),
            ..step(2, StepKind::Edit, "Update", "docs/設計メモ.md")
        },
        Step {
            failed: true,
            ..step(3, StepKind::Run, "Bash", "cargo test --workspace")
        },
        step(4, StepKind::Run, "Bash", "cargo test -p mphantd"),
        step(5, StepKind::Search, "Grep", "hang_up"),
        step(6, StepKind::Web, "WebFetch", "docs.rs/tungstenite"),
        Step {
            subagents: vec!["a1".into()],
            ..step(7, StepKind::Agent, "Task", "Find why it fails")
        },
        step(8, StepKind::Tool, "github", "list_issues label:flaky"),
        step(9, StepKind::Plan, "TodoWrite", ""),
        Step {
            running: true,
            took_ms: None,
            ..step(10, StepKind::Run, "Bash", "cargo clippy --all-targets")
        },
    ];
    let patch = StepDetail {
        input: "--- a/docs/設計メモ.md\n+++ b/docs/設計メモ.md\n@@ -1,3 +1,4 @@\n # メモ\n-古い行\n+新しい行\n+もう一行".into(),
        output: Some(String::new()),
        cut: false,
    };
    let test = StepDetail {
        input: "cargo test -p mphantd".into(),
        output: Some(
            (1..40)
                .map(|n| format!("test number_{n} ... ok\n"))
                .collect(),
        ),
        cut: false,
    };
    let page = gtk::Box::new(gtk::Orientation::Vertical, 0);
    for margin in ["margin-top", "margin-bottom", "margin-start", "margin-end"] {
        page.set_property(margin, 24);
    }
    for step in &steps {
        let mut row = StepRow::new(|_| (), |_| (), |_| (), step);
        let detail = match step.seq {
            2 => Some(&patch),
            4 => Some(&test),
            _ => None,
        };
        row.mark(step.seq == 4, detail.map(|detail| (Some(detail), false)));
        page.append(&row.root);
        keep(&row.root.clone(), row);
    }
    page.upcast()
}

const MODELS: &[&str] = &[
    "Select model",
    "Switch between Claude models. Applies to this session and later ones.",
    "",
    "❯ 1. Default (recommended)  Opus 5.6",
    "  2. Sonnet                 for everyday tasks",
    "  3. Haiku                  fastest",
    "",
    "Enter to confirm · Esc to exit",
];

const TEXTS: &str = r#"## Pivot の計画

The hub keeps its **own terminals** now, *not* herdr's. Run `cargo test -p mphantd` and read [the brief](docs/brief.md) or https://example.com/a_b_c. 日本語の文章も折り返して表示します。長い文が続くときは、行の終わりで自然に折り返され、`inline code` の背景も行をまたいで正しく描かれるはずです。

1. Start the host
2. Attach, then send a `redraw`:
   - 画面の内容
   - modes, ~~titles~~, the cursor

   It continues here.
3. Close it

- [x] プロトコルを 17 に上げる
- [ ] Update the README

> 引用された文章。The second line of it goes on for a while so that it wraps at the end of the column, as quotes do.
>
> - with a list

```rust
fn main() {
    println!("こんにちは、世界"); // a line that is longer than the column is wide, so it scrolls sideways instead of wrapping around
}
```

| Harness | Insert | 状態 | Files |
|:--|:--|:-:|--:|
| omp | bar cursor | 動作中 | 12 |
| Claude Code | `-- INSERT --` in the last rows, and a longer explanation that has to wrap | 待ち | 3 |
| Codex | $E = mc^2$ | 完了 | 140 |

---

Done."#;

const DRAWINGS: &str = r#"The loss is $\mathcal{L}(\theta) = -\sum_i y_i \log p_i$ and, 二次方程式 $ax^2+bx+c=0$ の解は $x = \frac{-b \pm \sqrt{b^2-4ac}}{2a}$ です。文の中でも行の高さが自然に広がり、基線がそろいます。It costs $5 or $6.

$$\int_{-\infty}^{\infty} e^{-x^2}\,dx = \sqrt{\pi}$$

$$\begin{pmatrix} a & b \\ c & d \end{pmatrix}^{-1} = \frac{1}{ad-bc}\begin{pmatrix} d & -b \\ -c & a \end{pmatrix}$$

> In a quote, $\alpha + \beta$ is quieter.

```svg
<svg viewBox="0 0 420 130" xmlns="http://www.w3.org/2000/svg">
  <rect x="1" y="30" width="110" height="50" rx="12" fill="var(--surface)" stroke="var(--border)"/>
  <text x="56" y="60" text-anchor="middle" font-size="13" fill="currentColor">アプリ</text>
  <rect x="155" y="30" width="110" height="50" rx="12" fill="var(--surface)" stroke="var(--border)"/>
  <text x="210" y="60" text-anchor="middle" font-size="13" fill="currentColor">mphd</text>
  <rect x="309" y="30" width="110" height="50" rx="12" fill="none" stroke="var(--fg)"/>
  <text x="364" y="60" text-anchor="middle" font-size="13" fill="currentColor">terminals</text>
  <path d="M111 55h44M265 55h44" stroke="var(--muted)" fill="none"/>
  <rect x="1" y="100" width="60" height="8" fill="var(--c1)"/><rect x="65" y="100" width="60" height="8" fill="var(--c2)"/>
  <rect x="129" y="100" width="60" height="8" fill="var(--c3)"/><rect x="193" y="100" width="60" height="8" fill="var(--c4)"/>
</svg>
```

![The icon](icon.png)

![届かない画像](missing.png)"#;

#[gtk::test]
#[ignore = "makes pictures to look at"]
fn gallery() {
    let gallery = Gallery::open();
    gallery.shoot("diff", 760, 420, diff);
    gallery.shoot("file", 760, 420, file);
    gallery.shoot("folder", 560, 260, folder);
    gallery.shoot("steps", 760, 760, timeline);
    gallery.shoot("folders", 860, 560, folders);
    gallery.shoot("agents", 860, 560, agents);
    gallery.shoot("tree", 860, 560, || trees(true));
    gallery.shoot("tree-off", 560, 400, || trees(false));
    gallery.shoot("ending", 860, 440, ending_card);
    gallery.shoot("joining", 860, 440, joining_card);
    gallery.shoot("sessions", 860, 560, sessions);
    gallery.shoot("split", 960, 560, split);
    gallery.shoot("line", 860, 400, line_open);
    gallery.shoot("bars", 860, 540, bars);
    gallery.shoot("bars-narrow", 480, 540, bars);
    gallery.shoot("wrapped", 420, 300, wrapped);
    gallery.shoot("usage", 280, 420, || crate::usage::sample().upcast());
    gallery.shoot("empty", 1200, 360, empties);
    type Change = fn(&mut Window);
    let talks: [(&str, Change); 6] = [
        ("empty-field", |_| ()),
        ("normal", |window| {
            let composer = written(window);
            composer.text = "ビルドが遅い理由を調べて、\nthen write a test for the path with a space.\n三行目もあります".into();
            composer.cursor = 3;
            let file = |name: &str, size| Attachment {
                name: name.into(),
                path: name.into(),
                picture: name.ends_with("png"),
                size: Some(size),
            };
            composer.attachments = vec![
                file("icon.png", 48_000),
                file("missing.png", 212_000),
                file("設計メモ.pdf", 1_240_000),
                file(
                    "a-very-long-name-of-a-file-that-is-cut-in-the-middle.tar.zst",
                    900,
                ),
            ];
        }),
        ("visual", |window| {
            let composer = written(window);
            composer.text = "Explain why the second test is slow, 日本語で".into();
            composer.selected = Some((12, 27));
            composer.cursor = 26;
        }),
        ("offers", |window| {
            let composer = written(window);
            composer.insert = true;
            composer.text = "/mo".into();
            composer.cursor = 3;
            composer.offers = Some(Offers {
                rows: vec![
                    row("/model", "Set the AI model for Claude Code", &[1, 2], None),
                    row("/memory", "Edit CLAUDE.md memory files", &[1, 3], None),
                    row(
                        "/release-notes",
                        "リリースノートを書く。差分を読み、利用者に見える変更だけを短く並べる。長い説明は一行で切れる",
                        &[],
                        None,
                    ),
                ],
                chosen: 0,
            });
        }),
        ("question", |window| {
            window.question = Some(QuestionCard {
                title: Some("Run a command".into()),
                text:
                    "It removes the build folder first, so the next build takes about four minutes."
                        .into(),
                code: Some("rm -rf target/ && cargo build --release".into()),
                choices: vec![
                    choice("Yes, proceed", "", ChoiceKind::Allow),
                    choice(
                        "Yes, and don’t ask again for rm commands in ~/src/miniphant",
                        "",
                        ChoiceKind::AllowMore,
                    ),
                    choice("いいえ、別のやり方を伝える", "", ChoiceKind::Deny),
                ],
                ..question("Codex", "agent-codex", QuestionKind::Approval)
            });
        }),
        ("own-words", own_words),
    ];
    for (name, change) in talks {
        gallery.shoot(&format!("talk-{name}"), 960, 520, || {
            conversation(change, &[])
        });
    }
    for (name, text, code) in [
        ("long", "Build the release from nothing", long_command()),
        (
            "lines",
            "Write the release notes",
            (1..60)
                .map(|n| format!("echo \"line {n}\" >> notes.md"))
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        (
            "japanese",
            "リリースノートを書き、古いビルドを削除してから、すべてのテストをもう一度実行します",
            format!(
                "rm -rf ./{} && echo 終わりました",
                "古い作業フォルダ".repeat(30)
            ),
        ),
        ("word", "Remove one file", format!("rm {}", "x".repeat(300))),
    ] {
        let asks = move |window: &mut Window| {
            window.question = Some(QuestionCard {
                title: Some("Bash command".into()),
                text: text.into(),
                code: Some(code.clone()),
                choices: vec![
                    choice("Yes", "", ChoiceKind::Allow),
                    choice(
                        "Yes, and don’t ask again for rm commands in ~/src/miniphant",
                        "",
                        ChoiceKind::AllowMore,
                    ),
                    choice(
                        "No, and tell Claude what to do differently",
                        "",
                        ChoiceKind::Deny,
                    ),
                ],
                ..question("Claude Code", "agent-claude", QuestionKind::Approval)
            });
        };
        for width in [330, 230] {
            let asks = asks.clone();
            gallery.shoot(&format!("asks-{name}-{width}"), width, 640, move || {
                conversation(asks.clone(), &[])
            });
        }
        if name == "long" {
            let ends = asks.clone();
            gallery.shoot("asks-long-end", 330, 640, move || {
                scrolled(conversation(ends.clone(), &[]))
            });
            gallery.shoot("asks-long-low", 230, 330, move || {
                conversation(asks.clone(), &[])
            });
        }
    }
    for width in [560, 230] {
        gallery.shoot(&format!("asks-cut-{width}"), width, 480, || {
            conversation(
                |window| {
                    window.question = Some(QuestionCard {
                        title: Some("Bash command".into()),
                        code: Some("… && cargo build --release".into()),
                        cut: true,
                        whole: true,
                        choices: vec![
                            choice("Yes", "", ChoiceKind::Allow),
                            choice("No", "", ChoiceKind::Deny),
                        ],
                        ..question("Claude Code", "agent-claude", QuestionKind::Approval)
                    });
                },
                &[],
            )
        });
    }
    gallery.shoot("asks-words-230", 230, 640, || conversation(own_words, &[]));
    gallery.shoot("ending-230", 300, 440, ending_card);
    gallery.shoot("ending-many", 420, 440, || {
        asked(AskCard {
            title: "End 40 sessions?".into(),
            text: Some(
                (1..=40)
                    .map(|n| format!("claude  repo-{n}"))
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
            ..ending()
        })
    });
    gallery.shoot("wants-in", 860, 560, || wants_in("studio"));
    gallery.shoot("wants-in-long", 330, 560, || {
        wants_in(&"a computer with quite a name ".repeat(20))
    });
    for width in [480, 400, 330, 280, 230] {
        gallery.shoot(&format!("talk-row-{width}"), width, 180, || {
            conversation(|_| (), &[])
        });
        gallery.shoot(&format!("talk-row-full-{width}"), width, 180, || {
            conversation(nearly_full, &[])
        });
    }
    for (name, width) in [("talk-context", 960), ("talk-context-narrow", 480)] {
        gallery.shoot(name, width, 520, || conversation(nearly_full, &[]));
    }
    gallery.shoot("talk-working", 960, 620, || {
        conversation(
            |window| {
                window.activity = Some("Catapulting… 12s · ↓ 240 tokens".into());
                written(window).working = true;
            },
            &[],
        )
    });
    for (name, width) in [("talk-notice", 960), ("talk-notice-narrow", 330)] {
        gallery.shoot(name, width, 320, || {
            conversation(
                |window| {
                    window.notice = Some(Message {
                        text: "Claude Code shows a screen of its own: ⇥ opens it".into(),
                        keys: vec![(39, 40)],
                        error: false,
                        command: "agent.dialog".into(),
                    });
                },
                &[],
            )
        });
    }
    for whole in [false, true] {
        let name = if whole {
            "talk-popup-whole"
        } else {
            "talk-popup"
        };
        gallery.shoot(name, 960, 520, || {
            conversation(
                move |window| {
                    window.popup = Some(Popup {
                        title: "Claude Code".into(),
                        whole,
                        ..Popup::default()
                    });
                },
                MODELS,
            )
        });
    }
    gallery.shoot("markdown", 728, 1040, || markdown(TEXTS));
    gallery.shoot("drawings", 728, 1000, || markdown(DRAWINGS));
}
