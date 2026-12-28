//! The machine that lives in the app, worked as an app works any other.
#![cfg(feature = "demo")]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mphant_client::replies::{Answered, Reply};
use mphant_client::{
    Client, DeviceAdded, Machine, Notice, Observer, PromptSink, Refusal, Route, Status,
    TerminalSink, Unsent, WaitingPrompt, WantsIn, demo,
};
use mphant_protocol::login::Login;
use mphant_protocol::{
    ChatMessage, FileBody, Introduced, NewSession, NewWorktree, Role, Session, SessionStatus,
    StepKind, TerminalState, Viewport,
};
use mphant_term::{Screen, Size};
use tokio::time::sleep;

#[derive(Default)]
struct Heard {
    machine: Option<Machine>,
    /// How often it was lost.
    lost: usize,
    chats: BTreeMap<String, BTreeMap<u64, ChatMessage>>,
}

struct App {
    client: Client,
    heard: Arc<Mutex<Heard>>,
}

struct Ears(Arc<Mutex<Heard>>);

impl Observer for Ears {
    fn status_changed(&self, status: Status) {
        let is_lost = matches!(status, Status::Retrying(_) | Status::Stopped(_));
        self.0.lock().unwrap().lost += usize::from(is_lost);
    }
    fn machine_changed(&self, machine: Machine) {
        self.0.lock().unwrap().machine = Some(machine);
    }
    fn session_chat_message(&self, session: String, message: ChatMessage) {
        let mut heard = self.0.lock().unwrap();
        let chat = heard.chats.entry(session).or_default();
        chat.insert(message.seq, message);
    }
    fn session_chat_cleared(&self, session: String) {
        self.0.lock().unwrap().chats.remove(&session);
    }
    fn notice(&self, _: Notice) {}
    fn notices_seen(&self, _: Vec<u64>) {}
    fn route_changed(&self, _: Route) {}
    fn login_changed(&self, _: Login) {}
    fn device_added(&self, _: DeviceAdded) {}
    fn introduced(&self, _: Vec<Introduced>) {}
    fn asked(&self, _: Option<WantsIn>) {}
    fn let_back(&self, _: Introduced) {}
    fn visible(&self, _: Option<String>) {}
}

struct Sent;

impl PromptSink for Sent {
    fn waiting(&self, _: Vec<WaitingPrompt>) {}
    fn returned(&self, prompts: Vec<WaitingPrompt>, why: Unsent) {
        panic!("{prompts:?} came back: {why:?}");
    }
}

struct View(Mutex<Screen>);

impl TerminalSink for View {
    fn output(&self, bytes: Vec<u8>) {
        self.0.lock().unwrap().feed(&bytes);
    }
    fn state(&self, state: TerminalState) {
        let (cols, rows) = (state.cols, state.rows);
        self.0.lock().unwrap().resize(Size { cols, rows });
    }
    fn detached(&self, _: Option<Refusal>) {}
}

/// The clock of the tests runs ahead whenever everything waits; a terminal's
/// thread needs a moment of the real one.
async fn until(what: &str, mut is: impl FnMut() -> bool) {
    for _ in 0..3000 {
        if is() {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
        sleep(Duration::from_millis(50)).await;
    }
    panic!("never: {what}");
}

impl App {
    async fn open(japanese: bool) -> Self {
        let heard = Arc::<Mutex<Heard>>::default();
        // Kept as text, as an app keeps it.
        let login: Login = demo::login(japanese).to_string().parse().unwrap();
        assert!(demo::is_demo(&login));
        let client = Client::start(login, None, Arc::new(Ears(heard.clone())));
        let app = Self { client, heard };
        until("the machine", || {
            app.heard.lock().unwrap().machine.is_some()
        })
        .await;
        app
    }

    fn sessions(&self) -> Vec<Session> {
        self.heard.lock().unwrap().machine.clone().unwrap().sessions
    }

    fn session(&self, id: &str) -> Session {
        let mut sessions = self.sessions().into_iter();
        sessions.find(|one| one.id == id).expect("it goes on")
    }

    async fn is(&self, id: &str, status: SessionStatus) {
        until(&format!("{id} {status:?}"), || {
            self.session(id).status == status
        })
        .await;
    }

    async fn follows(&self, id: &str) -> Vec<ChatMessage> {
        let messages = gets(self.client.follow_session(id.into(), 100)).await;
        let chat = messages.iter().map(|one| (one.seq, one.clone())).collect();
        self.heard.lock().unwrap().chats.insert(id.into(), chat);
        messages
    }

    fn last(&self, id: &str) -> ChatMessage {
        let heard = self.heard.lock().unwrap();
        heard.chats[id].values().last().unwrap().clone()
    }

    fn writes(&self, id: &str, text: &str) {
        self.client
            .send_prompt(id.into(), text.into(), Arc::new(Sent));
    }

    async fn answers(&self, id: &str, choice: usize) {
        self.is(id, SessionStatus::Blocked).await;
        let question = gets(self.client.question(id.into())).await.unwrap();
        let keys = question.choices[choice].keys.clone();
        let answer = self.client.answer(id.into(), question.seen, keys, None);
        assert_eq!(gets(answer).await, Answered::Pressed);
    }
}

async fn gets<T>(asked: impl Future<Output = Reply<T>>) -> T {
    let answer = asked.await.expect("the connection stands");
    answer.unwrap_or_else(|refusal| panic!("{refusal}"))
}

async fn everything(japanese: bool) {
    let in_words =
        |english: &'static str, words: &'static str| if japanese { words } else { english };
    let app = App::open(japanese).await;
    let client = &app.client;
    let machine = app.heard.lock().unwrap().machine.clone().unwrap();
    assert_eq!(machine.name, in_words("Demo", "見本"));
    assert_eq!(machine.name, demo::name(japanese));
    assert!(machine.control);
    let begins: Vec<_> = machine
        .sessions
        .iter()
        .map(|one| (one.name.as_str(), one.status))
        .collect();
    use SessionStatus::*;
    assert_eq!(
        begins,
        [
            ("bookings", Done),
            ("bookings", Done),
            ("website", Working),
            ("bookings", Idle),
            ("photo-index", Blocked),
            ("backup", Idle),
        ]
    );
    let title = in_words("Seat sold twice", "座席の二重販売");
    assert_eq!(machine.sessions[0].title.as_deref(), Some(title));

    // A conversation with its steps, and what one of them did.
    let said = app.follows("1").await;
    let roles: Vec<Role> = said.iter().map(|one| one.role).collect();
    assert_eq!(roles[0], Role::User);
    assert_eq!(roles[1..7], [Role::Action; 6]);
    assert_eq!(roles[7..], [Role::Agent]);
    assert!(said[4].failed && said.windows(2).all(|two| two[0].at <= two[1].at));
    let edit = said[5].step.as_ref().unwrap();
    assert_eq!(
        (edit.kind, edit.added, edit.removed),
        (StepKind::Edit, Some(3), Some(6))
    );
    let edit = gets(client.step_detail("1".into(), said[5].seq)).await;
    assert!(
        edit.input
            .starts_with("--- a/src/seats.ts\n+++ b/src/seats.ts\n@@ "),
        "{}",
        edit.input
    );
    gets(client.seen("1".into())).await;
    app.is("1", Idle).await;

    // Files and changes.
    let folder = gets(client.files("1".into(), "src".into())).await;
    let names: Vec<_> = folder.entries.iter().map(|one| one.name.as_str()).collect();
    assert_eq!(names, ["db.ts", "pool.ts", "seats.ts"]);
    let file = gets(client.read_file("1".into(), "src/seats.ts".into())).await;
    let FileBody::Text { text } = file.body else {
        panic!("it is text")
    };
    assert!(text.contains("guest IS NULL`);\n  if (!held.count)"));
    let changes = gets(client.diff("1".into(), None)).await;
    let paths: Vec<_> = changes.files.iter().map(|one| one.path.as_str()).collect();
    assert_eq!(paths, ["src/seats.ts", "test/seats.test.ts"]);
    for hunk in changes.files.iter().flat_map(|one| &one.hunks) {
        let of = |without: char| {
            hunk.lines
                .iter()
                .filter(move |line| !line.starts_with(without))
                .map(|line| &line[1..])
        };
        let text = &changes
            .files
            .iter()
            .find(|one| one.hunks.contains(hunk))
            .unwrap()
            .path;
        let now = gets(client.read_file("1".into(), text.clone())).await.body;
        let FileBody::Text { text } = now else {
            panic!("it is text")
        };
        let there = text
            .lines()
            .skip(hunk.new_start as usize - 1)
            .take(of('-').count());
        assert!(there.eq(of('-')), "{hunk:?}");
    }
    let turn = gets(client.diff("1".into(), Some(changes.turns[0].number))).await;
    assert_eq!(turn.files, changes.files);
    assert_eq!(
        gets(client.find_files("1".into(), "seats".into(), 10))
            .await
            .files
            .len(),
        2
    );
    assert_eq!(
        gets(client.find_text("1".into(), "Taken".into(), 10))
            .await
            .matches[0]
            .path,
        "src/db.ts"
    );
    let usage = gets(client.usage(None)).await;
    assert_eq!(usage.engines.len(), 2);
    assert!(client.diagnose().await.hub.is_some());
    assert_eq!(gets(client.devices()).await.len(), 1);
    let refused = client.invite(true).await.unwrap().unwrap_err();
    assert!(
        refused
            .message
            .contains(in_words("Add your own computer", "自分のパソコン"))
    );

    // Its question, and how it goes on.
    app.follows("5").await;
    let refused = client.prompt("5".into(), "and?".into()).await.unwrap();
    assert!(refused.is_err());
    let question = gets(client.question("5".into())).await.unwrap();
    assert_eq!(
        question.code.as_deref(),
        Some("cargo run --release -- previews --all --replace")
    );
    assert_eq!(question.choices[0].label, in_words("Yes", "はい"));
    app.answers("5", 0).await;
    app.is("5", Done).await;
    let last = app.last("5");
    assert!(last.done && last.text.contains("18,204"), "{last:?}");

    // What one writes is answered, after a question that can be turned down.
    let asks = in_words("Add a waiting list", "キャンセル待ちを追加してください");
    app.writes("1", asks);
    app.answers("1", 2).await;
    app.is("1", Done).await;
    assert!(!app.last("1").text.contains(asks));
    app.writes("1", asks);
    app.answers("1", 1).await;
    app.is("1", Done).await;
    let last = app.last("1");
    assert!(
        last.text.contains(asks) && last.text.contains("Claude Code"),
        "{last:?}"
    );
    // It need not ask any more, and can be stopped.
    app.writes("1", asks);
    app.is("1", Working).await;
    gets(client.stop("1".into())).await;
    assert_eq!(
        (app.session("1").status, app.last("1").role),
        (Idle, Role::Stopped)
    );
    app.writes("1", asks);
    app.is("1", Done).await;

    // The one at work comes to an end by itself.
    app.is("3", Done).await;
    assert_eq!(app.session("3").changes.unwrap().files, 1);

    // The live terminal of an agent and of a shell.
    let show = |id: &str| {
        let size = Size { cols: 60, rows: 30 };
        let view = Arc::new(View(Mutex::new(Screen::new(size, 1000, true))));
        let viewport = Viewport {
            cols: 60,
            rows: 30,
            dark: true,
        };
        (client.attach(id.into(), Some(viewport), view.clone()), view)
    };
    let shows = async |view: &View, text: &str| {
        let rows = || view.0.lock().unwrap().rows();
        let has = |rows: Vec<String>| rows.iter().filter(|row| row.contains(text)).count();
        until(text, || has(rows()) > 0).await;
        assert_eq!(has(rows()), 1, "{text} in {:#?}", rows());
    };
    let (terminal, view) = show("2");
    terminal.write("わかった、next".into());
    shows(&view, "❯ わかった、next").await;
    terminal.write(b"\x7f\x7f\x7f\x7f\r".to_vec());
    app.is("2", Done).await;
    shows(&view, "❯ わかった、").await;
    gets(client.keys("2".into(), vec!["x".into()])).await;
    shows(&view, "❯ x").await;
    app.answers_typed(&terminal).await;
    let (shell, view) = show("4");
    shows(&view, "13 passed").await;
    shell.write(b"git status\r".to_vec());
    shows(&view, "M src/seats.ts").await;
    shell.write(b"nonsense\r".to_vec());
    shows(&view, "command not found: nonsense").await;
    shell.write(b"exit\r".to_vec());
    until("the shell's end", || {
        app.sessions().iter().all(|one| one.id != "4")
    })
    .await;

    // A session of one's own: named, ended and there again.
    let options = gets(client.start_options()).await;
    let new = NewSession {
        cwd: options.folders[0].path.clone(),
        harness: Some(options.harnesses[1].name.clone()),
        text: Some("hello".into()),
        ..NewSession::default()
    };
    let id = gets(client.new_session(new.clone())).await.session;
    app.follows(&id).await;
    app.is(&id, Done).await;
    gets(client.rename_session(id.clone(), Some("mine".into()))).await;
    gets(client.pin_session(id.clone(), true)).await;
    let before = app.session(&id);
    assert_eq!((before.name.as_str(), before.pinned), ("mine", true));
    assert_eq!(before.agent.as_deref(), Some("codex"));
    gets(client.close_session(id.clone(), false)).await;
    assert!(app.sessions().iter().all(|one| one.id != id));
    let found = gets(client.find_conversations("hello".into(), 10))
        .await
        .found;
    assert_eq!(
        Some(&found[0].conversation.id),
        before.conversation.as_ref()
    );
    let again = NewSession {
        resume: before.conversation.clone(),
        was: Some(id.clone()),
        text: None,
        ..new.clone()
    };
    assert_eq!(gets(client.new_session(again)).await.session, id);
    assert_eq!(app.session(&id).name, "mine");
    assert_eq!(app.follows(&id).await[0].text, "hello");
    let apart = NewSession {
        worktree: Some(NewWorktree {
            branch: Some("list".into()),
            again: false,
        }),
        text: None,
        ..new
    };
    let apart = app.session(&gets(client.new_session(apart)).await.session);
    assert_eq!(
        (apart.branch.as_deref(), apart.worktree),
        (Some("list"), true)
    );

    // A shell on the machine itself, outside every repository.
    let home = NewSession {
        cwd: "~".into(),
        ..NewSession::default()
    };
    let home = app.session(&gets(client.new_session(home)).await.session);
    assert_eq!(
        (home.cwd.as_deref(), &home.repo),
        (Some("/home/ada"), &None)
    );

    // A picture goes there and back, and with a message.
    let picture = vec![7; 600_000];
    let path = gets(client.upload("a.PNG".into(), picture.clone())).await;
    assert!(gets(client.download(id.clone(), path.clone())).await == picture);
    app.writes(&id, &format!("{path}\nlook"));
    app.is(&id, Working).await;
    let sent = app
        .follows(&id)
        .await
        .into_iter()
        .rfind(|one| one.role == Role::User)
        .unwrap();
    assert_eq!((sent.text.as_str(), &sent.files[0].path), ("look", &path));

    assert_eq!(app.heard.lock().unwrap().lost, 0);
    // The next one begins anew.
    let next = App::open(japanese).await;
    assert_eq!(next.sessions()[4].status, Blocked);
}

impl App {
    /// Session 2 is told what stands in its field, and answered in its terminal.
    async fn answers_typed(&self, terminal: &mphant_client::Terminal) {
        self.follows("2").await;
        terminal.write(b"\r".to_vec());
        self.is("2", SessionStatus::Done).await;
        assert_eq!(self.last("2").role, Role::Agent);
    }
}

#[tokio::test(start_paused = true)]
async fn the_demo_does_what_a_machine_does() {
    everything(false).await;
}

#[tokio::test(start_paused = true)]
async fn the_demo_does_so_in_japanese() {
    everything(true).await;
}
