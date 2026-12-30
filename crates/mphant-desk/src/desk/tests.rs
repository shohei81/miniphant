//! The desk as a user has it: keys go in, and what is shown, what the apps
//! are asked to do and what reached a terminal comes out.

mod changing;
mod circle;
mod compose;
mod connect;
mod context;
mod diagnosis;
mod docs;
mod import;
mod keys;
mod line;
mod maps;
mod moment;
mod near;
mod numbers;
mod outbox;
mod overview;
mod page;
mod past;
mod pickers;
mod places;
mod reading;
mod reflexes;
mod resting;
mod said;
mod settings;
mod standard;
mod starting;
mod subagents;
mod trees;
mod windows;

use super::*;
use crate::{
    Click, Folder, Harness, Held, LineKind, Mode, PageAt, Part, Picker, PickerRow, Shown, Status,
    StripPart, TextLine, Window, key,
};

/// The desk with an app around it that does as it is told.
struct App {
    desk: Desk,
    /// Every key pressed, by its number.
    pressed: Vec<Key>,
    /// What reached a terminal or a native field: its session, or `field`,
    /// and the keys.
    got: Vec<(String, String)>,
    /// What the last call asked for.
    effects: Vec<Effect>,
    wait_ms: Option<u32>,
    /// What a question is about is longer than its card.
    cut_off: bool,
}

/// `mac` has an agent `1`, a shell `2` and an agent that waits, `3`; `lab` an
/// agent `7`.
fn machines() -> Vec<Machine> {
    let session = |id: &str, agent: Option<&str>, name: &str, status| SessionInfo {
        id: id.into(),
        agent: agent.map(Into::into),
        name: name.into(),
        title: None,
        cwd: Some(format!("/Users/me/repo/{name}")),
        branch: None,
        status,
        chat: agent.is_some(),
        changes: None,
        active_at: None,
        subagents: 0,
        conversation: None,
        model: None,
        effort: None,
        pinned: false,
        worktree: false,
        program: None,
        context: None,
    };
    let machine = |id: &str, name: &str, sessions| Machine {
        id: id.into(),
        name: name.into(),
        connected: true,
        protocol: 21,
        control: true,
        here: id == "m1",
        has_phone: None,
        sessions,
        machine_id: Some(id.replace('m', "f")),
        needs: None,
    };
    vec![
        machine(
            "m1",
            "mac",
            vec![
                session("1", Some("omp"), "miniphant", Status::Idle),
                session("2", None, "dotfiles", Status::Idle),
                session("3", Some("claude"), "site", Status::Blocked),
            ],
        ),
        machine(
            "m2",
            "lab",
            vec![session("7", Some("codex"), "train", Status::Working)],
        ),
    ]
}

fn mac(session: &str) -> SessionRef {
    SessionRef {
        machine: "m1".into(),
        session: session.into(),
    }
}

fn lab(session: &str) -> SessionRef {
    SessionRef {
        machine: "m2".into(),
        session: session.into(),
    }
}

fn options() -> StartOptions {
    let harness = |name: &str, title: &str| Harness {
        name: name.into(),
        title: title.into(),
        ..Harness::default()
    };
    let folder = |path: &str| Folder {
        path: path.into(),
        used_at: None,
        repo: false,
    };
    StartOptions {
        home: "/Users/me".into(),
        harnesses: vec![
            harness("omp", "omp"),
            harness("claude", "Claude Code"),
            harness("codex", "Codex"),
        ],
        folders: vec![
            folder("/Users/me/repo/site"),
            folder("/Users/me/repo/miniphant"),
            folder("/Users/me/書類/議事録"),
        ],
        more: false,
    }
}

fn text(lines: &[&str]) -> Text {
    let lines = lines.iter().map(|line| TextLine {
        text: (*line).into(),
        ..TextLine::default()
    });
    Text {
        lines: lines.collect(),
        line: 0,
    }
}

impl App {
    /// Two machines and one empty window.
    fn new() -> Self {
        Self::from(Desk::new(None))
    }

    fn from(mut desk: Desk) -> Self {
        desk.set_area(1001.0, 601.0, 10.0, 20.0);
        desk.set_symbols(false);
        // Agents show their terminals here unless a test says otherwise.
        for session in [mac("1"), mac("3"), lab("7")] {
            desk.chats.entry(session).or_insert(false);
        }
        let mut app = Self {
            desk,
            pressed: Vec::new(),
            got: Vec::new(),
            effects: Vec::new(),
            wait_ms: None,
            cut_off: false,
        };
        app.machines(machines());
        app.desk.set_start_options("m1", options());
        app
    }

    /// With this session in the window, its agent or shell reading so.
    fn on(session: SessionRef, typing: Typing) -> Self {
        let mut app = Self::new();
        app.desk.open(session.clone());
        app.says(&session, typing);
        app
    }

    fn take(&mut self, response: Response) {
        for effect in &response.effects {
            if let Effect::Pass { window, events } = effect {
                for event in events {
                    let key = self.pressed[*event as usize];
                    self.reach(*window, key);
                }
            }
        }
        self.wait_ms = response.wait_ms;
        self.effects = response.effects;
        for effect in self.effects.clone() {
            if let Effect::Retype { events } = effect {
                for event in events {
                    self.press_again(self.pressed[event as usize]);
                }
            }
        }
    }

    /// As [`press`](Self::press), and the composer's native field takes what
    /// is left for it.
    fn press_again(&mut self, key: Key) {
        let before = std::mem::take(&mut self.got);
        self.press(key);
        let is_left = !std::mem::replace(&mut self.got, before).is_empty();
        let Some(c) = key.text().filter(|_| is_left) else {
            return;
        };
        if let Some(Over::Prompt(prompt)) = &self.desk.over {
            let text = format!("{}{c}", prompt.text);
            self.types(&text);
        } else if self.window().part == Part::Composer {
            self.writes(&c.to_string());
        } else {
            self.reach(self.focus(), key);
        }
    }

    /// Types as a person does: what a field is left with stands in it.
    fn hits(&mut self, keys: &str) -> &[Effect] {
        for key in key::parse(keys).unwrap_or_else(|| panic!("{keys} are no keys")) {
            let before = std::mem::take(&mut self.got);
            self.press(key);
            let left = std::mem::replace(&mut self.got, before);
            let Some(c) = key.text().filter(|_| !left.is_empty()) else {
                self.got.extend(left);
                continue;
            };
            let text = match &self.desk.over {
                Some(Over::Prompt(prompt)) => Some(&prompt.text),
                Some(Over::Picker(picker)) => Some(&picker.query),
                _ => None,
            };
            if let Some(text) = text {
                let text = format!("{text}{c}");
                self.types(&text);
            } else if self.window().part == Part::Composer {
                self.writes(&c.to_string());
            } else {
                self.got.extend(left);
            }
        }
        &self.effects
    }

    fn reach(&mut self, window: WindowId, key: Key) {
        let to = match self.desk.panes[&window].content.session() {
            _ if self.desk.over.is_some() => "field".to_string(),
            Some(session) => session.session.clone(),
            None => "nobody".to_string(),
        };
        match self.got.last_mut() {
            Some((same, keys)) if *same == to => keys.push_str(&key.to_string()),
            _ => self.got.push((to, key.to_string())),
        }
    }

    /// Presses keys as fast as they come; gives what the last one asked for.
    fn keys(&mut self, keys: &str) -> &[Effect] {
        for key in key::parse(keys).unwrap_or_else(|| panic!("{keys} are no keys")) {
            self.press(key);
        }
        &self.effects
    }

    fn press(&mut self, key: Key) {
        self.lays_out();
        let event = self.pressed.len() as u64;
        self.pressed.push(key);
        let window = self.focus();
        let response = self.desk.key(key, event);
        if !response.consumed {
            self.reach(window, key);
        }
        self.take(response);
    }

    /// The card of a question is drawn.
    fn lays_out(&mut self) {
        let window = self.window();
        if let Some(question) = window.question {
            self.desk
                .set_card_view(window.id, &question.ask, !self.cut_off);
        }
    }

    /// The user looks at what is there, and presses nothing.
    fn looks(&mut self) {
        Instant::pass(Duration::from_millis(500));
    }

    /// Nothing happens for as long as the desk wanted to wait.
    fn waits(&mut self) -> &[Effect] {
        let wait = self.wait_ms.expect("there is something to wait for");
        Instant::pass(Duration::from_millis(wait.into()));
        let response = self.desk.timeout();
        self.take(response);
        &self.effects
    }

    fn says(&mut self, session: &SessionRef, typing: Typing) {
        let response = self.desk.set_terminal(
            session,
            TerminalInfo {
                typing,
                ..TerminalInfo::default()
            },
        );
        self.take(response);
    }

    /// The native field has this text now.
    fn types(&mut self, text: &str) -> &[Effect] {
        let response = self.desk.typed(text);
        self.take(response);
        &self.effects
    }

    fn runs(&mut self, command: &str) -> &[Effect] {
        self.lays_out();
        let response = self.desk.run(command);
        self.take(response);
        &self.effects
    }

    fn clicks(&mut self, click: Click) -> &[Effect] {
        let response = self.desk.click(click);
        self.take(response);
        &self.effects
    }

    fn machines(&mut self, machines: Vec<Machine>) -> &[Effect] {
        let response = self.desk.set_machines(machines);
        self.take(response);
        &self.effects
    }

    /// One session changes, or goes when `change` says so.
    fn session(&mut self, session: &SessionRef, change: impl Fn(&mut SessionInfo) -> bool) {
        let mut machines = self.desk.machines.clone();
        for machine in &mut machines {
            if machine.id == session.machine {
                machine
                    .sessions
                    .retain_mut(|info| info.id != session.session || change(info));
            }
        }
        self.machines(machines);
    }

    fn status_of(&mut self, session: &SessionRef, status: Status) {
        self.session(session, |info| {
            info.status = status;
            true
        });
    }

    /// The user ends a session, and its hub does.
    fn ends(&mut self, session: SessionRef) {
        self.desk.open(session.clone());
        self.runs("session.close");
        self.session(&session, |_| false);
    }

    /// The agent here hands over to Codex. Where that starts.
    fn hands_over(&mut self) -> WindowId {
        let (window, part) = (self.focus(), StripPart::Agent);
        self.clicks(Click::Run { window, part });
        self.types("codex");
        self.keys("<CR>");
        self.focus()
    }

    /// `mac` lists another session, which is as `1`.
    fn lists(&mut self, id: &str) {
        let mut machines = self.desk.machines.clone();
        let id = id.into();
        let info = machines[0].sessions[0].clone();
        machines[0].sessions.push(SessionInfo { id, ..info });
        self.machines(machines);
    }

    /// What is in the composer, and the files that go along.
    fn written(&self) -> (String, Vec<String>) {
        let composer = self.window().composer.expect("there is a composer");
        let files = composer.attachments.into_iter().map(|file| file.path);
        (composer.text, files.collect())
    }

    /// The number of the message in the composer.
    fn draft(&self) -> u64 {
        self.window().composer.expect("there is a composer").draft
    }

    /// All that reached terminals and fields, once.
    fn got(&mut self) -> String {
        std::mem::take(&mut self.got)
            .into_iter()
            .map(|(to, keys)| format!("{to}: {keys}"))
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn shown(&self) -> Shown {
        self.desk.shown()
    }

    fn mode(&self) -> Mode {
        self.shown().mode
    }

    fn message(&self) -> String {
        self.shown()
            .status
            .message
            .map_or_else(String::new, |message| message.text)
    }

    fn picker(&self) -> Picker {
        self.shown().picker.expect("the picker is open")
    }

    fn rows(&self) -> Vec<String> {
        self.picker().rows.into_iter().map(|row| row.text).collect()
    }

    fn focus(&self) -> WindowId {
        self.window().id
    }

    fn window(&self) -> Window {
        let windows = self.shown().windows;
        windows
            .into_iter()
            .find(|window| window.focused)
            .expect("a window has the keyboard")
    }

    /// The sessions, folders and files on show, `*` at the one with the
    /// keyboard.
    fn views(&self) -> Vec<String> {
        self.shown()
            .windows
            .iter()
            .map(|window| {
                let view = match &window.view {
                    View::Empty if window.starting => "starting".into(),
                    View::Empty => "empty".into(),
                    View::Session { session, chat } => {
                        format!("{}{}", session.session, if *chat { " chat" } else { "" })
                    }
                    View::Files { path, .. } => format!("files {path}"),
                    View::File { path, .. } => format!("file {path}"),
                    View::Diff { .. } => "diff".into(),
                    View::Execution { .. } => "steps".into(),
                    View::Help => "help".into(),
                    View::Overview => "overview".into(),
                    View::Diagnosis { machine } => format!("diagnosis {machine}"),
                    View::Subagents { .. } => "subagents".into(),
                    View::Subagent { id, .. } => format!("subagent {id}"),
                    View::Page {
                        at: PageAt::Address(address),
                        ..
                    } => format!("page {address}"),
                    View::Page {
                        at: PageAt::File { path, place },
                        ..
                    } => format!("page {path}{place}"),
                };
                let star = if window.focused { "*" } else { "" };
                format!("{view}{star}")
            })
            .collect()
    }

    /// The cursor's line and column in the focused text.
    fn at(&self) -> (u32, u32) {
        let cursor = self.window().cursor.expect("there is a cursor");
        (cursor.line, cursor.column)
    }

    /// A window with this file in it, opened over session `1`.
    fn reading(lines: &[&str]) -> Self {
        let mut app = Self::on(mac("1"), Typing::Normal);
        app.runs("diff.show");
        app.desk.set_text(app.focus(), text(lines));
        app
    }

    /// What the last call put on the clipboard.
    fn copied(&self) -> &str {
        match &self.effects[..] {
            [Effect::Copy(text)] => text,
            other => panic!("nothing was copied: {other:?}"),
        }
    }
}
