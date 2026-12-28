//! One session of the demo: an agent that goes through what it is to do a step
//! after the other, or a shell that knows a few commands.

use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

use mphant_protocol::{
    AgentField, ChatMessage, Choice, ChoiceKind, ContextUse, DiffTurn, FileDiff, InputArea,
    MessageFile, Question, QuestionKind, Role, ServerMessage, SessionStatus, Step, StepKind,
    TerminalState, Typing, Viewport,
};
use tokio::time::Instant;

use super::screen::{Key, Picture};
use super::story::{Did, Files, Folder, Scene, diff, patched};
use super::unix_now;

/// How long an agent thinks between two steps.
const THINKS: Duration = Duration::from_millis(900);
/// How often it says more of an answer, and in how many parts.
const SAYS: Duration = Duration::from_millis(120);
const PARTS: usize = 8;

/// Where a session is and in which words it speaks.
pub(super) struct Place<'a> {
    pub folder: &'a mut Folder,
    pub words: &'a BTreeMap<String, String>,
}

/// What an agent does next.
enum Act {
    Begin(Did),
    End,
    Say { text: String, part: usize },
    Ask(Box<Asked>),
}

/// Something the agent may not do unasked, and what comes after either answer.
struct Asked {
    does: Did,
    yes: String,
    no: String,
}

/// What it asks now.
struct Open {
    question: Question,
    yes: String,
    no: String,
    /// The answer its terminal has marked.
    marked: usize,
}

/// A message, and what went into it and came out if it is a step.
#[derive(Clone)]
pub(super) struct Said {
    pub message: ChatMessage,
    pub input: String,
    pub output: Option<String>,
}

pub(super) struct Session {
    pub id: u64,
    /// None is a shell.
    pub agent: Option<String>,
    pub folder: String,
    pub name: Option<String>,
    pub pinned: bool,
    pub title: Option<String>,
    pub status: SessionStatus,
    pub active_at: u64,
    pub conversation: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub tokens: u64,
    pub said: Vec<Said>,
    /// Some device follows its conversation, and what that has yet to hear.
    pub followed: bool,
    pub news: Vec<ServerMessage>,
    pub viewport: Viewport,
    turns: Vec<(DiffTurn, Vec<FileDiff>)>,
    /// The files as the turn that goes on found them, and when that began.
    before: Option<(Files, u64)>,
    plan: VecDeque<Act>,
    /// When the first of the plan is due.
    pub due: Option<Instant>,
    doing: Option<Did>,
    asks: Option<Open>,
    asked: u32,
    /// What it is told next.
    waiting: VecDeque<(String, Vec<MessageFile>)>,
    /// What stands in its text field or at its prompt.
    typed: String,
    /// What the shell showed so far.
    shown: Vec<String>,
}

impl Session {
    pub fn new(id: u64, agent: Option<String>, folder: &Folder) -> Self {
        let (model, effort) = match agent.as_deref() {
            Some("codex") => (Some("gpt-6-sol"), Some("high")),
            Some(_) => (Some("opus"), Some("high")),
            None => (None, None),
        };
        Self {
            id,
            agent,
            folder: folder.path.clone(),
            name: None,
            pinned: false,
            title: None,
            status: SessionStatus::Idle,
            active_at: unix_now(),
            conversation: format!("demo-{id}"),
            model: model.map(str::to_owned),
            effort: effort.map(str::to_owned),
            tokens: 0,
            said: Vec::new(),
            followed: false,
            news: Vec::new(),
            viewport: Viewport {
                cols: 80,
                rows: 24,
                dark: true,
            },
            turns: Vec::new(),
            before: None,
            plan: VecDeque::new(),
            due: None,
            doing: None,
            asks: None,
            asked: 0,
            waiting: VecDeque::new(),
            typed: String::new(),
            shown: Vec::new(),
        }
    }

    /// As the demo begins with it, `ago` seconds after it did what it did.
    pub fn of(id: u64, scene: Scene, ago: u64, place: &mut Place) -> Self {
        let mut session = Self::new(id, scene.agent, place.folder);
        let Some(told) = scene.told else {
            return session;
        };
        session.title = Some(scene.title);
        session.tokens = scene.context;
        session.before = Some((place.folder.now.clone(), unix_now() - ago));
        if scene.works {
            session.say(Role::User, told, true);
            session.plan = steps(scene.steps);
            session.plan.push_back(Act::Say {
                text: scene.answer,
                part: 0,
            });
            session.goes_on(SessionStatus::Working, THINKS);
            return session;
        }
        let took: f64 = scene.steps.iter().map(|did| did.seconds + 1.6).sum();
        let began = unix_now() - ago - took as u64;
        session.say(Role::User, told, true);
        session.said[0].message.at = began as i64;
        let mut at = began as f64;
        let edits = |did: &Did| matches!(did.tool.as_str(), "Edit" | "Write");
        let edited = scene.steps.iter().any(edits);
        for did in scene.steps {
            at += 1.6;
            session.begin(did);
            let last = session.said.len() - 1;
            session.said[last].message.at = at as i64;
            let did = session.doing.take().expect("just begun");
            at += did.seconds;
            session.end(did.said, did.failed, did.seconds);
        }
        session.say(Role::Agent, scene.answer, true);
        let last = session.said.len() - 1;
        session.said[last].message.at = at as i64;
        if edited {
            session.before = Some((place.folder.then.clone(), began));
        }
        session.over(place);
        session.active_at = at as u64;
        match scene.asks {
            Some(asks) => session.ask(
                Asked {
                    does: Did::runs(&asks.command, &asks.why, &asks.prints),
                    yes: asks.yes,
                    no: asks.no,
                },
                place,
            ),
            // One looked at long ago is no news.
            None if ago > 60 * 60 => session.status = SessionStatus::Idle,
            None => {}
        }
        session
    }

    /// Goes on with what was said in one that ended.
    pub fn recalls(&mut self, ended: &Self) {
        self.said.clone_from(&ended.said);
        self.conversation.clone_from(&ended.conversation);
        self.title.clone_from(&ended.title);
        self.name.clone_from(&ended.name);
        self.shown.clone_from(&ended.shown);
        self.tokens = ended.tokens;
    }

    pub fn agent_title(&self) -> &'static str {
        match self.agent.as_deref() {
            Some("codex") => "Codex",
            _ => "Claude Code",
        }
    }

    pub fn context(&self) -> Option<ContextUse> {
        (self.tokens > 0).then(|| ContextUse {
            tokens: self.tokens,
            window: Some(200_000),
            compact: Some("/compact".into()),
        })
    }

    pub fn question(&self) -> Option<&Question> {
        Some(&self.asks.as_ref()?.question)
    }

    // ── What is said ───────────────────────────────────────────────────

    fn tell(&mut self, at: usize) {
        if self.followed {
            self.news.push(ServerMessage::SessionChat {
                session: self.id.to_string(),
                message: self.said[at].message.clone(),
            });
        }
    }

    fn say(&mut self, role: Role, text: String, done: bool) {
        let seq = self.said.last().map_or(1, |last| last.message.seq + 1);
        self.said.push(Said {
            message: ChatMessage {
                seq,
                at: unix_now() as i64,
                role,
                text,
                done,
                failed: false,
                step: None,
                files: Vec::new(),
            },
            input: String::new(),
            output: None,
        });
        self.tell(self.said.len() - 1);
    }

    fn begin(&mut self, did: Did) {
        self.say(
            Role::Action,
            format!("{}: {}", did.tool, did.target()),
            false,
        );
        let last = self.said.last_mut().expect("just said");
        last.message.step = Some(did.step());
        last.input = did.input();
        // Once more, now that it is whole.
        self.news.pop();
        self.tell(self.said.len() - 1);
        self.doing = Some(did);
    }

    fn end(&mut self, output: String, failed: bool, seconds: f64) {
        let is_open = |said: &Said| said.message.role == Role::Action && !said.message.done;
        let Some(at) = self.said.iter().rposition(is_open) else {
            return;
        };
        let said = &mut self.said[at];
        said.output = Some(output);
        said.message.done = true;
        said.message.failed = failed;
        if let Some(step) = &mut said.message.step {
            step.took_ms = Some((seconds * 1000.0) as u64);
        }
        self.tell(at);
    }

    // ── What the agent does ────────────────────────────────────────────

    fn goes_on(&mut self, status: SessionStatus, after: Duration) {
        self.status = status;
        self.active_at = unix_now();
        self.due = Some(Instant::now() + after);
    }

    /// The first of the plan, which is due.
    pub fn act(&mut self, place: &mut Place) {
        self.due = None;
        match self.plan.pop_front() {
            Some(Act::Begin(did)) => {
                let takes = Duration::from_secs_f64(did.seconds.max(0.4));
                self.begin(did);
                self.goes_on(SessionStatus::Working, takes);
            }
            Some(Act::End) => {
                if let Some(did) = self.doing.take() {
                    did.apply(&mut place.folder.now);
                    self.end(did.said, did.failed, did.seconds);
                }
                self.goes_on(SessionStatus::Working, THINKS);
            }
            Some(Act::Say { text, part }) => self.say_more(text, part, place),
            Some(Act::Ask(asked)) => self.ask(*asked, place),
            None => self.over(place),
        }
    }

    fn say_more(&mut self, text: String, part: usize, place: &mut Place) {
        let part = part + 1;
        let count = text.chars().count() * part / PARTS;
        let so_far: String = text.chars().take(count).collect();
        if part == 1 {
            self.say(Role::Agent, so_far, false);
        } else if let Some(last) = self.said.last_mut() {
            last.message.text = so_far;
            last.message.done = part == PARTS;
            self.tell(self.said.len() - 1);
        }
        if part < PARTS {
            self.plan.push_front(Act::Say { text, part });
            self.goes_on(SessionStatus::Working, SAYS);
        } else {
            self.tokens += 4_000;
            self.over(place);
        }
    }

    /// The turn is over.
    fn over(&mut self, place: &mut Place) {
        if let Some((before, started_at)) = self.before.take() {
            let files = diff(&before, &place.folder.now);
            if !files.is_empty() {
                let turn = DiffTurn {
                    number: self.turns.len() as u32 + 1,
                    started_at,
                    files: Some(files.len() as u32),
                };
                self.turns.push((turn, files));
            }
        }
        self.status = SessionStatus::Done;
        self.active_at = unix_now();
        self.due = None;
        if let Some((next, files)) = self.waiting.pop_front() {
            self.told(&next, files, place);
        }
    }

    fn ask(&mut self, asked: Asked, place: &Place) {
        let word = |name: &str| place.words[name].clone();
        self.asked += 1;
        let command = asked.does.target().to_owned();
        let choice = |key: &str, label: String, kind| Choice {
            label,
            detail: None,
            kind,
            keys: vec![key.into()],
            writes: false,
        };
        let begins = command.split(' ').take(2).collect::<Vec<_>>().join(" ");
        self.asks = Some(Open {
            question: Question {
                kind: QuestionKind::Approval,
                title: asked.does.step().title.into(),
                text: word("wants"),
                code: Some(command),
                cut: false,
                choices: vec![
                    choice("1", word("yes"), ChoiceKind::Allow),
                    choice(
                        "2",
                        word("always").replace("{command}", &begins),
                        ChoiceKind::AllowMore,
                    ),
                    choice(
                        "3",
                        word("no").replace("{agent}", self.agent_title()),
                        ChoiceKind::Deny,
                    ),
                ],
                seen: format!("{}-{}", self.id, self.asked),
            },
            yes: asked.yes,
            no: asked.no,
            marked: 0,
        });
        self.begin(asked.does);
        self.status = SessionStatus::Blocked;
        self.active_at = unix_now();
        self.due = None;
    }

    /// The user chose this one of the answers.
    pub fn answer(&mut self, choice: usize, place: &mut Place) {
        let Some(asked) = self.asks.take() else {
            return;
        };
        self.before = Some((place.folder.now.clone(), unix_now()));
        let text = if choice < 2 {
            place.folder.is_allowed |= choice == 1;
            self.plan.push_back(Act::End);
            asked.yes
        } else {
            self.doing = None;
            self.end(place.words["refused"].clone(), true, 0.0);
            asked.no
        };
        self.plan.push_back(Act::Say { text, part: 0 });
        let takes = self.doing.as_ref().map_or(0.0, |did| did.seconds);
        self.goes_on(
            SessionStatus::Working,
            THINKS + Duration::from_secs_f64(takes),
        );
    }

    /// The user tells the agent something, with these files.
    pub fn told(&mut self, text: &str, files: Vec<MessageFile>, place: &mut Place) {
        if self.status == SessionStatus::Working {
            self.waiting.push_back((text.to_owned(), files));
            return;
        }
        if text == "/clear" {
            self.said.clear();
            self.title = None;
            self.tokens = 0;
            self.asked += 1;
            self.conversation = format!("demo-{}-{}", self.id, self.asked);
            if self.followed {
                let session = self.id.to_string();
                self.news.push(ServerMessage::SessionCleared { session });
            }
            return;
        }
        self.say(Role::User, text.to_owned(), true);
        if !files.is_empty() {
            self.said.last_mut().expect("just said").message.files = files;
            self.news.pop();
            self.tell(self.said.len() - 1);
        }
        if text == "/compact" {
            self.say(Role::Action, "compact".into(), true);
            self.said.last_mut().expect("just said").message.step = Some(Step {
                kind: StepKind::Compact,
                title: "compact".into(),
                ..Step::default()
            });
            self.news.pop();
            self.tell(self.said.len() - 1);
            self.tokens /= 10;
            return;
        }
        if self.title.is_none() {
            let line = text.lines().next().unwrap_or_default();
            self.title = Some(line.chars().take(60).collect());
        }
        let folder = &place.folder;
        self.before = Some((folder.now.clone(), unix_now()));
        let first = folder.now.keys().find(|path| path.ends_with("README.md"));
        if let Some(path) = first.or(folder.now.keys().next()) {
            self.plan = steps(vec![Did::reads(path, &folder.now[path])]);
        }
        let quoted = text.replace('\n', "\n> ");
        let yes = place.words["reply"]
            .replace("{agent}", self.agent_title())
            .replace("{text}", &quoted);
        let does = Did::runs(&folder.command, &place.words["try"], &folder.prints);
        if folder.is_allowed {
            self.plan.extend(steps(vec![does]));
            self.plan.push_back(Act::Say { text: yes, part: 0 });
        } else {
            let no = place.words["not_tried"].clone();
            self.plan
                .push_back(Act::Ask(Box::new(Asked { does, yes, no })));
        }
        self.goes_on(SessionStatus::Working, THINKS);
    }

    pub fn stop(&mut self) {
        if !matches!(self.status, SessionStatus::Working | SessionStatus::Blocked) {
            return;
        }
        self.plan.clear();
        self.waiting.clear();
        (self.asks, self.doing, self.due, self.before) = (None, None, None, None);
        for at in 0..self.said.len() {
            let message = &mut self.said[at].message;
            if !message.done {
                message.done = true;
                message.failed = message.role == Role::Action;
                self.tell(at);
            }
        }
        self.say(Role::Stopped, "Stopped.".into(), true);
        self.status = SessionStatus::Idle;
        self.active_at = unix_now();
    }

    /// The turns whose changes can be shown, and those of one.
    pub fn turns(&self) -> Vec<DiffTurn> {
        self.turns.iter().map(|(turn, _)| turn.clone()).collect()
    }

    pub fn turn(&self, number: u32) -> Option<Vec<FileDiff>> {
        let mut turns = self.turns.iter();
        Some(turns.find(|(turn, _)| turn.number == number)?.1.clone())
    }

    // ── Its terminal ───────────────────────────────────────────────────

    /// Takes what was typed. False when the shell was left with it.
    pub fn typed(&mut self, keys: Vec<Key>, place: &mut Place) -> bool {
        for key in keys {
            if self.asks.is_some() {
                self.chooses(key, place);
                continue;
            }
            match key {
                Key::Char(c) => self.typed.push(c),
                Key::Back => drop(self.typed.pop()),
                Key::Ctrl('u') => self.typed.clear(),
                Key::Ctrl('d') if self.agent.is_none() && self.typed.is_empty() => return false,
                Key::Esc | Key::Ctrl('c') if self.agent.is_some() => {
                    match self.status == SessionStatus::Working {
                        true => self.stop(),
                        false => self.typed.clear(),
                    }
                }
                Key::Ctrl('c') => {
                    let prompt = self.prompt(place.folder);
                    self.shown.extend(prompt);
                    self.typed.clear();
                }
                Key::Enter => {
                    let line = std::mem::take(&mut self.typed);
                    if self.agent.is_none() {
                        if !self.runs(&line, place) {
                            return false;
                        }
                    } else if !line.trim().is_empty() {
                        self.told(line.trim(), Vec::new(), place);
                    }
                }
                _ => {}
            }
        }
        true
    }

    fn chooses(&mut self, key: Key, place: &mut Place) {
        let asks = self.asks.as_mut().expect("it asks");
        let last = asks.question.choices.len() - 1;
        match key {
            Key::Char(c @ '1'..='9') if c as usize - '1' as usize <= last => {
                self.answer(c as usize - '1' as usize, place);
            }
            Key::Up => asks.marked = asks.marked.saturating_sub(1),
            Key::Down => asks.marked = (asks.marked + 1).min(last),
            Key::Enter => {
                let marked = asks.marked;
                self.answer(marked, place);
            }
            Key::Esc | Key::Ctrl('c') => self.stop(),
            _ => {}
        }
    }

    fn prompt(&self, folder: &Folder) -> [String; 2] {
        let place = folder.path.replacen(super::story::HOME, "~", 1);
        [
            format!("\x1b[34m{place}\x1b[0m \x1b[90m{}\x1b[0m", folder.branch),
            format!("\x1b[35m❯\x1b[0m {}", self.typed),
        ]
    }

    /// Runs a line in the shell; false for `exit`.
    pub fn runs(&mut self, line: &str, place: &mut Place) -> bool {
        self.typed = line.to_owned();
        let prompt = self.prompt(place.folder);
        self.shown.extend(prompt);
        self.typed.clear();
        self.active_at = unix_now();
        let folder = &place.folder;
        let words: Vec<&str> = line.split_whitespace().collect();
        let said = match words[..] {
            [] => String::new(),
            ["exit"] => return false,
            ["clear"] => {
                self.shown.clear();
                String::new()
            }
            _ if line.trim() == folder.command => folder.prints.clone(),
            ["pwd"] => folder.path.clone(),
            ["ls", ..] if !folder.is_repo => "code".into(),
            ["git", ..] if !folder.is_repo => "fatal: not a git repository".into(),
            ["ls", ..] => {
                let tops = folder
                    .now
                    .keys()
                    .map(|path| path.split('/').next().unwrap_or(path));
                let mut tops: Vec<&str> = tops.collect();
                tops.dedup();
                tops.join("  ")
            }
            ["cat", path] => match folder.now.get(path) {
                Some(text) => text.clone(),
                None => format!("cat: {path}: No such file or directory"),
            },
            ["echo", ref words @ ..] => words.join(" "),
            ["git", "status", ..] => {
                let files = diff(&folder.then, &folder.now);
                let files = files.iter().map(|file| format!("\n M {}", file.path));
                format!("## {}{}", folder.branch, files.collect::<String>())
            }
            ["git", "diff", ..] => {
                let files = diff(&folder.then, &folder.now);
                let colored = |line: &str| match line.chars().next() {
                    Some('+') => format!("\x1b[32m{line}\x1b[0m"),
                    Some('-') => format!("\x1b[31m{line}\x1b[0m"),
                    Some('@') => format!("\x1b[36m{line}\x1b[0m"),
                    _ => line.to_owned(),
                };
                let mut lines = Vec::new();
                for file in &files {
                    lines.push(format!("\x1b[1mdiff {}\x1b[0m", file.path));
                    lines.extend(patched(file).lines().map(colored));
                }
                lines.join("\n")
            }
            ["help"] => place.words["shell"].clone(),
            [program, ..] => format!(
                "zsh: command not found: {program}\n{}",
                place.words["shell"]
            ),
        };
        self.shown.extend(said.lines().map(str::to_owned));
        true
    }

    pub fn picture(&self, folder: &Folder) -> Picture {
        if self.agent.is_none() {
            return Picture {
                body: self.shown.clone(),
                end: self.prompt(folder).into(),
                cursor: 1,
            };
        }
        let mut picture = Picture {
            body: vec![
                format!("\x1b[1m{}\x1b[0m", self.agent_title()),
                String::new(),
            ],
            ..Picture::default()
        };
        for Said {
            message, output, ..
        } in &self.said
        {
            // What still changes is drawn with the text field.
            let to = match message.done {
                true => &mut picture.body,
                false => &mut picture.end,
            };
            match message.role {
                Role::User => to.extend(message.text.lines().map(|line| format!("❯ {line}"))),
                Role::Action => {
                    let color = if message.failed { 31 } else { 32 };
                    to.push(format!("\x1b[{color}m⏺\x1b[0m {}", message.text));
                    let first = output.as_ref().and_then(|said| said.trim().lines().next());
                    to.extend(first.map(|line| format!("  ⎿  {line}")));
                }
                Role::Agent => {
                    let lines: Vec<&str> = message.text.lines().collect();
                    let from = if message.done {
                        0
                    } else {
                        lines.len().saturating_sub(4)
                    };
                    to.extend(lines[from..].iter().map(|line| (*line).to_owned()));
                }
                Role::Problem | Role::Stopped => to.push("  ⎿  Interrupted by user".into()),
            }
            to.push(String::new());
        }
        let rule = "─".repeat(self.viewport.cols.into());
        let end = &mut picture.end;
        if let Some(Open {
            question, marked, ..
        }) = &self.asks
        {
            end.push(rule);
            end.extend(question.title.as_ref().map(|title| format!(" {title}")));
            end.push(String::new());
            end.extend(question.code.as_ref().map(|code| format!("   {code}")));
            end.push(String::new());
            end.push(format!(" {}", question.text));
            for (at, choice) in question.choices.iter().enumerate() {
                if at == *marked {
                    picture.cursor = end.len();
                }
                let mark = if at == *marked { '❯' } else { ' ' };
                end.push(format!(" {mark} {}. {}", at + 1, choice.label));
            }
            return picture;
        }
        if self.status == SessionStatus::Working {
            end.push("\x1b[35m✻ Working… (esc to interrupt)\x1b[0m".into());
        }
        end.push(rule.clone());
        picture.cursor = end.len();
        end.push(format!("❯ {}", self.typed));
        end.push(rule);
        end.push(format!(
            "  {} · {}",
            self.model.as_deref().unwrap_or_default(),
            folder.name
        ));
        picture
    }

    pub fn state(&self, picture: &Picture) -> TerminalState {
        let Viewport { cols, rows, .. } = self.viewport;
        let (top, bottom) = picture.area(cols, rows);
        TerminalState {
            cols,
            rows,
            typing: match self.agent {
                Some(_) => Typing::Plain,
                None => Typing::Shell,
            },
            input: self.agent.is_some().then_some(InputArea {
                top,
                bottom,
                open: self.asks.is_some(),
                dialog: self.asks.is_some(),
            }),
            agent: (self.agent.is_some() && self.asks.is_none()).then(|| AgentField {
                text: self.typed.clone(),
                about: self.model.iter().chain(&self.effort).cloned().collect(),
                activity: (self.status == SessionStatus::Working).then(|| "Working…".into()),
            }),
            starting: false,
        }
    }
}

fn steps(all: Vec<Did>) -> VecDeque<Act> {
    let both = |did| [Act::Begin(did), Act::End];
    all.into_iter().flat_map(both).collect()
}
