//! `mph attach` in a real terminal, onto a session of a fake hub: what is
//! typed reaches the session, the terminal's size does too, and however it
//! ends, the terminal is as it was before.

mod common;

use std::io::Write;
use std::os::unix::net::UnixListener;
use std::sync::Arc;
use std::time::Duration;

use common::pty::Pty;
use common::{Home, Socket, Step, start_hub, welcome};
use futures_util::{SinkExt, StreamExt};
use mphant_client::surface::{Surface, SurfaceSink};
use mphant_client::{Client, DeviceAdded, Machine, Notice, Observer, Route, Status};
use mphant_protocol::login::{Login, Reach};
use mphant_protocol::stream::Frame;
use mphant_protocol::{
    ChatMessage, Command, Introduced, Request, ServerMessage, Session, SessionStatus,
    TerminalState, Viewport,
};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

const WAIT: Duration = Duration::from_secs(60);

/// Leaves the session.
const LEAVE: &[u8] = b"\x1c\x0e";

/// Everything a full-screen program turns on: the alternate screen, the
/// mouse, focus reports, bracketed paste, application keys, the kitty
/// keyboard, a bar for a cursor and then none, and a colour left on.
const PROGRAM: &[u8] = b"\x1bc\x1b[?1049h\x1b[?1000h\x1b[?1002h\x1b[?1006h\x1b[?1004h\
    \x1b[?2004h\x1b[?1h\x1b=\x1b[>1u\x1b[6 q\x1b[?25l\x1b[31mwelcome to 3";

/// What the hub heard.
#[derive(Debug, PartialEq, Eq)]
enum Heard {
    Command(Command),
    Typed(Vec<u8>),
}

/// What the test has the hub do.
enum Do {
    Show(&'static [u8]),
    /// Says the terminal is not shown any more.
    End(Option<&'static str>),
    /// Drops the connection.
    HangUp,
}

struct Hub {
    heard: mpsc::UnboundedReceiver<Heard>,
    act: mpsc::UnboundedSender<Do>,
}

impl Hub {
    /// Starts a hub with one session, `3`, which any connection may attach
    /// to and which shows [`PROGRAM`].
    async fn start(home: &Home) -> Self {
        let (hear, heard) = mpsc::unbounded_channel();
        let (act, acts) = mpsc::unbounded_channel();
        // One connection at a time is told what to do.
        let acts = Arc::new(tokio::sync::Mutex::new(acts));
        start_hub(home, move |ws| {
            let (hear, acts) = (hear.clone(), acts.clone());
            async move {
                let mut acts = acts.lock().await;
                serve(ws, &hear, &mut acts).await;
            }
        })
        .await;
        Self { heard, act }
    }

    async fn hear(&mut self) -> Heard {
        tokio::time::timeout(WAIT, self.heard.recv())
            .await
            .expect("the hub heard nothing")
            .unwrap()
    }

    /// Waits for the session to be attached, and returns at what size.
    async fn attached(&mut self) -> Option<(u16, u16)> {
        loop {
            if let Heard::Command(Command::Attach {
                session, viewport, ..
            }) = self.hear().await
            {
                assert_eq!(session, "3");
                return viewport.map(|v| (v.cols, v.rows));
            }
        }
    }

    /// Waits until `text` was typed, in however many pieces it came.
    async fn typed(&mut self, text: &[u8]) {
        let mut all = Vec::new();
        while all.len() < text.len() {
            if let Heard::Typed(bytes) = self.hear().await {
                all.extend(bytes);
            }
        }
        assert_eq!(String::from_utf8_lossy(&all), String::from_utf8_lossy(text));
    }

    async fn resized(&mut self) -> (u16, u16) {
        loop {
            if let Heard::Command(Command::Resize { viewport, .. }) = self.hear().await {
                return (viewport.cols, viewport.rows);
            }
        }
    }
}

async fn serve(
    mut ws: Socket,
    hear: &mpsc::UnboundedSender<Heard>,
    acts: &mut mpsc::UnboundedReceiver<Do>,
) {
    let send = |message: &ServerMessage| Message::text(serde_json::to_string(message).unwrap());
    let sessions = ServerMessage::Sessions {
        machine: "testbox".into(),
        sessions: vec![Session {
            id: "3".into(),
            agent: None,
            name: "web".into(),
            pinned: false,
            status: SessionStatus::Idle,
            title: None,
            cwd: None,
            chat: false,
            repo: None,
            branch: None,
            changes: None,
            active_at: None,
            conversation: None,
            model: None,
            effort: None,
            worktree: false,
            program: None,
            run: None,
            subagents: 0,
            context: None,
        }],
    };
    let Step::Send(greeting) = welcome() else {
        unreachable!("a welcome is a message");
    };
    let mut answers = vec![Message::text(greeting), send(&sessions)];
    let mut channel = 0;
    loop {
        for answer in answers.drain(..) {
            if ws.send(answer).await.is_err() {
                return;
            }
        }
        let message = tokio::select! {
            act = acts.recv() => {
                match act {
                    Some(Do::Show(bytes)) => {
                        answers.push(Message::binary(Frame::Data { channel, bytes }.write()));
                    }
                    Some(Do::End(reason)) => answers.push(send(&ServerMessage::Detached {
                        channel,
                        reason: reason.map(str::to_owned),
                    })),
                    Some(Do::HangUp) | None => return,
                }
                continue;
            }
            message = ws.next() => message,
        };
        match message {
            Some(Ok(Message::Text(text))) => {
                let Request { id, command, .. } = serde_json::from_str(&text).unwrap();
                match &command {
                    Command::NewSession(_) => {
                        answers.push(send(&ServerMessage::SessionOpened {
                            id,
                            session: "3".into(),
                            unsent: None,
                            unsent_why: None,
                        }));
                    }
                    Command::Attach {
                        channel: chosen,
                        viewport,
                        ..
                    } => {
                        channel = *chosen;
                        let size = viewport.unwrap_or(Viewport {
                            cols: 80,
                            rows: 24,
                            dark: true,
                        });
                        let state = TerminalState {
                            cols: size.cols,
                            rows: size.rows,
                            ..TerminalState::default()
                        };
                        let content = Frame::Data {
                            channel,
                            bytes: PROGRAM,
                        };
                        answers.extend([
                            send(&ServerMessage::Done { id, notice: None }),
                            send(&ServerMessage::Terminal { channel, state }),
                            Message::binary(content.write()),
                        ]);
                    }
                    _ => answers.push(send(&ServerMessage::Done { id, notice: None })),
                }
                let _ = hear.send(Heard::Command(command));
            }
            Some(Ok(Message::Binary(bytes))) => {
                if let Some(Frame::Data { bytes, .. }) = Frame::read(&bytes) {
                    let _ = hear.send(Heard::Typed(bytes.to_vec()));
                }
            }
            Some(Ok(_)) => {}
            Some(Err(_)) | None => return,
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn typing_and_the_size_reach_the_session_until_it_is_left() {
    let home = Home::new("attach", "typing");
    let mut hub = Hub::start(&home).await;
    let mut pty = Pty::start(home.command(&["attach", "3"]));
    assert_eq!(hub.attached().await, Some((80, 24)));
    pty.shows("welcome to 3").await;

    assert!(pty.raw());
    // Every key is the session's, those a terminal acts on included.
    pty.press(b"ls\r\x03\x1a\x11");
    hub.typed(b"ls\r\x03\x1a\x11").await;
    hub.act.send(Do::Show(b"Cargo.toml")).ok().unwrap();
    pty.shows("Cargo.toml").await;
    pty.resize(100, 30);
    assert_eq!(hub.resized().await, (100, 30));

    // Half of the keys that leave is a key like any other.
    pty.press(b"\x1cx");
    hub.typed(b"\x1cx").await;
    pty.press(LEAVE);
    let status = pty.ended("[left session 3, which goes on]").await;
    assert!(status.success(), "{status}");
    // Nothing of the keys that left was typed.
    while let Ok(Some(heard)) =
        tokio::time::timeout(Duration::from_millis(200), hub.heard.recv()).await
    {
        assert!(!matches!(heard, Heard::Typed(_)), "{heard:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_keys_that_leave_work_as_the_kitty_keyboard_sends_them() {
    let home = Home::new("attach", "kitty");
    let mut hub = Hub::start(&home).await;
    let mut pty = Pty::start(home.command(&["attach", "3"]));
    hub.attached().await;
    pty.shows("welcome to 3").await;
    pty.press(b"\x1b[92;5u\x1b[110;5u");
    let status = pty.ended("[left session 3").await;
    assert!(status.success(), "{status}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_that_ends_ends_the_command() {
    let home = Home::new("attach", "ends");
    let mut hub = Hub::start(&home).await;
    for (reason, said, code) in [
        (None, "[session 3 ended]", 0),
        (
            Some("the disk is full"),
            "mph: session 3: the disk is full",
            1,
        ),
    ] {
        let pty = Pty::start(home.command(&["attach", "3"]));
        hub.attached().await;
        pty.shows("welcome to 3").await;
        hub.act.send(Do::End(reason)).ok().unwrap();
        assert_eq!(pty.ended(said).await.code(), Some(code));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_broken_connection_is_made_again_and_can_be_left_meanwhile() {
    let home = Home::new("attach", "breaks");
    let mut hub = Hub::start(&home).await;
    let mut pty = Pty::start(home.command(&["attach", "3"]));
    hub.attached().await;
    pty.shows("welcome to 3").await;
    pty.resize(90, 20);
    assert_eq!(hub.resized().await, (90, 20));
    hub.act.send(Do::HangUp).ok().unwrap();
    // The same session at the size the terminal has now.
    assert_eq!(hub.attached().await, Some((90, 20)));
    pty.press(b"pwd\r");
    hub.typed(b"pwd\r").await;

    // While no connection lasts, it can still be left.
    for _ in 0..50 {
        hub.act.send(Do::HangUp).ok().unwrap();
    }
    pty.press(LEAVE);
    let status = pty.ended("[left session 3").await;
    assert!(status.success(), "{status}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_signal_leaves_the_terminal_as_it_was() {
    let home = Home::new("attach", "signal");
    let mut hub = Hub::start(&home).await;
    for signal in [libc::SIGTERM, libc::SIGHUP, libc::SIGINT, libc::SIGQUIT] {
        let pty = Pty::start(home.command(&["attach", "3"]));
        hub.attached().await;
        pty.shows("welcome to 3").await;
        // SAFETY: the child is this test's and not yet waited for.
        unsafe { libc::kill(pty.pid() as libc::pid_t, signal) };
        pty.ended("").await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn no_hub_is_an_error_in_a_terminal_that_still_works() {
    let home = Home::new("attach", "nohub");
    // Where nothing listens any more.
    let gone = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = gone.local_addr().unwrap();
    drop(gone);
    let login = Login {
        reach: Reach::Local(addr),
        fingerprint: [0xab; 32],
        secret: [0xcd; 32],
    };
    std::fs::write(home.0.join("client/login"), login.to_string()).unwrap();
    let pty = Pty::start(home.command(&["attach", "3"]));
    let status = pty.ended("cannot reach the hub").await;
    assert_eq!(status.code(), Some(1));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_session_can_be_shown_at_once() {
    let home = Home::new("attach", "new");
    let mut hub = Hub::start(&home).await;
    let mut pty = Pty::start(home.command(&["new", "claude", "--attach"]));
    let started = hub.hear().await;
    assert!(
        matches!(started, Heard::Command(Command::NewSession(_))),
        "{started:?}"
    );
    assert_eq!(hub.attached().await, Some((80, 24)));
    pty.shows("welcome to 3").await;
    pty.press(LEAVE);
    assert!(pty.ended("[left session 3").await.success());
}

/// An app that only hears how its terminals end.
struct App(mpsc::UnboundedSender<Option<String>>);

impl SurfaceSink for App {
    fn state(&self, _: TerminalState) {}
    fn detached(&self, reason: Option<mphant_client::Refusal>) {
        let _ = self.0.send(reason.map(|refusal| refusal.message));
    }
}

impl Observer for App {
    fn status_changed(&self, _: Status) {}
    fn machine_changed(&self, _: Machine) {}
    fn notice(&self, _: Notice) {}
    fn session_chat_message(&self, _: String, _: ChatMessage) {}
    fn session_chat_cleared(&self, _: String) {}
    fn notices_seen(&self, _: Vec<u64>) {}
    fn route_changed(&self, _: Route) {}
    fn login_changed(&self, _: Login) {}
    fn device_added(&self, _: DeviceAdded) {}
    fn introduced(&self, _: Vec<Introduced>) {}
    fn asked(&self, _: Option<mphant_client::WantsIn>) {}
    fn let_back(&self, _: mphant_protocol::Introduced) {}
    fn visible(&self, _: Option<String>) {}
}

#[tokio::test(flavor = "multi_thread")]
async fn an_apps_terminal_view_shows_a_session_over_the_apps_connection() {
    let home = Home::new("attach", "pipe");
    let mut hub = Hub::start(&home).await;
    let login = home.0.join("client/login");
    let link: Login = std::fs::read_to_string(&login).unwrap().parse().unwrap();
    // The command has no pairing of its own.
    std::fs::remove_file(&login).unwrap();
    let (ends, mut ended) = mpsc::unbounded_channel();
    let app = Arc::new(App(ends));
    let client = Arc::new(Client::start(link, None, app.clone()));
    let surface = Surface::open(&client, "3".into(), true, true, app).unwrap();
    let path = surface.path().to_str().unwrap();

    let mut pty = Pty::start(home.command(&["attach", "--pipe", path]));
    assert_eq!(hub.attached().await, Some((80, 24)));
    pty.shows("welcome to 3").await;
    // The keys that leave `mph attach` are the app's to give meaning to.
    pty.press(b"ls\r\x1c\x0e");
    hub.typed(b"ls\r\x1c\x0e").await;
    pty.resize(100, 30);
    assert_eq!(hub.resized().await, (100, 30));

    hub.act.send(Do::End(None)).ok().unwrap();
    assert!(pty.ended("").await.success());
    let reason = tokio::time::timeout(WAIT, ended.recv()).await.unwrap();
    assert_eq!(reason, Some(None));

    let pty = Pty::start(home.command(&["attach", "--pipe", "/no/such/socket"]));
    assert_eq!(pty.ended("mph: ").await.code(), Some(1));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_signal_is_heard_while_the_app_reads_nothing() {
    let home = Home::new("attach", "stalled");
    let path = home.0.join("t");
    let app = UnixListener::bind(&path).unwrap();
    let mut pty = Pty::start(home.command(&["attach", "--pipe", path.to_str().unwrap()]));
    let (mut stalled, _) = app.accept().unwrap();
    stalled.write_all(b"welcome").unwrap();
    pty.shows("welcome").await;
    // More than the socket holds.
    for _ in 0..1024 {
        pty.press(&[b'x'; 1024]);
    }
    // SAFETY: the child is this test's and not yet waited for.
    unsafe { libc::kill(pty.pid() as libc::pid_t, libc::SIGTERM) };
    assert!(pty.ended("").await.success());
}
