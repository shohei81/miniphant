//! A fake hub for `mph`'s tests. It speaks the real handshake: TLS 1.3
//! pinned to its certificate through the login, the WebSocket upgrade
//! with the device's secret, and then whatever the test has it send, a
//! well-formed welcome or not, and whatever the test has it answer.

// Each test crate that includes this module uses a part of it.
#![allow(dead_code)]

pub mod pty;

use std::io::Read;
use std::path::PathBuf;
use std::process::{Command as Process, Output, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use mphant_protocol::login::{Login, Reach};
use mphant_protocol::{PROTOCOL_VERSION, Request, ServerMessage, hex};
use mphantd::identity::Identity;
use serde_json::Value;
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::server::TlsStream;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{
    ErrorResponse, Request as Upgrade, Response,
};
use tokio_tungstenite::tungstenite::http::StatusCode;
use tokio_tungstenite::tungstenite::http::header::AUTHORIZATION;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;

const SECRET: &str = "5ec7e75ec7e75ec7e75ec7e75ec7e75ec7e75ec7e75ec7e75ec7e75ec7e75ec7";

/// How long one `mph` may run before the test kills it and fails: well
/// past the client's own ten-second connect timeout.
const PATIENCE: Duration = Duration::from_secs(60);

/// A private directory removed when the test ends, with the fake hub's
/// identity and a device's home.
pub struct Home(pub PathBuf);

impl Home {
    /// `suite` and `test` name the directory, so that tests running at
    /// once never share one.
    pub fn new(suite: &str, test: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("mph-{suite}-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("hub")).unwrap();
        std::fs::create_dir_all(dir.join("client")).unwrap();
        Self(dir)
    }

    /// `mph` with this home, outside of any session.
    pub fn command(&self, args: &[&str]) -> Process {
        let mut mph = Process::new(env!("CARGO_BIN_EXE_mph"));
        mph.args(args)
            .env("MPHANT_HOME", self.0.join("client"))
            .env("HOME", &self.0)
            .env("CARGO_HOME", real_home_dir("CARGO_HOME", ".cargo"))
            .env("RUSTUP_HOME", real_home_dir("RUSTUP_HOME", ".rustup"))
            .env_remove("MPHANT_SESSION")
            .env_remove("MPHANT_TERMINAL_SOCKET")
            .stdin(Stdio::null());
        mph
    }

    /// Runs `mph` with this home, failing the test if it is still running
    /// after [`PATIENCE`].
    pub fn mph(&self, args: &[&str]) -> Output {
        self.finish(self.command(args))
    }

    /// Runs a [`command`](Self::command) to its end, within [`PATIENCE`].
    pub fn finish(&self, mut command: Process) -> Output {
        let mut child = command
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let drain = |mut pipe: Box<dyn Read + Send>| {
            std::thread::spawn(move || {
                let mut bytes = Vec::new();
                pipe.read_to_end(&mut bytes).unwrap();
                bytes
            })
        };
        let stdout = drain(Box::new(child.stdout.take().unwrap()));
        let stderr = drain(Box::new(child.stderr.take().unwrap()));
        let deadline = Instant::now() + PATIENCE;
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("{command:?} still ran after {PATIENCE:?}");
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        Output {
            status,
            stdout: stdout.join().unwrap(),
            stderr: stderr.join().unwrap(),
        }
    }

    /// What `args` print on standard error, after checking they failed
    /// with exit code 1 and printed nothing else.
    pub fn failed(&self, args: &[&str]) -> String {
        let out = self.mph(args);
        assert_eq!(out.status.code(), Some(1), "{args:?}: {out:?}");
        assert!(out.stdout.is_empty(), "{args:?}: {out:?}");
        String::from_utf8(out.stderr).unwrap()
    }
}

impl Home {
    /// The one JSON value `args` print, after checking they succeeded.
    pub fn json(&self, args: &[&str]) -> Value {
        let out = self.mph(args);
        assert!(out.status.success(), "{args:?}: {out:?}");
        let text = String::from_utf8(out.stdout).unwrap();
        assert_eq!(text.lines().count(), 1, "{args:?}: {text}");
        serde_json::from_str(&text).unwrap()
    }

    /// What `args` print, after checking they succeeded without an error.
    pub fn ok(&self, args: &[&str]) -> String {
        let out = self.mph(args);
        assert!(out.status.success(), "{args:?}: {out:?}");
        assert!(out.stderr.is_empty(), "{args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A toolchain home as resolved before a test's `HOME` replaces it.
fn real_home_dir(var: &str, default: &str) -> PathBuf {
    std::env::var_os(var)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap()).join(default))
}

/// One thing the fake hub does on the connection.
pub enum Step {
    /// Sends a text frame as it is, valid JSON or not.
    Send(String),
    /// Sends a close frame with this reason and stops.
    Close(&'static str),
    /// Drops the connection without a close frame.
    HangUp,
}

impl Step {
    /// Sends `message` as JSON.
    pub fn send(message: &ServerMessage) -> Self {
        Self::Send(serde_json::to_string(message).unwrap())
    }
}

/// A well-formed welcome, granting control.
pub fn welcome() -> Step {
    Step::send(&ServerMessage::Welcome {
        control: true,
        protocol: PROTOCOL_VERSION,
        version: None,
    })
}

pub type Socket = WebSocketStream<TlsStream<TcpStream>>;

/// Starts a fake hub and logs the device in to it. Each connection, once it
/// is upgraded, is `serve`'s.
pub async fn start_hub<F>(home: &Home, serve: impl Fn(Socket) -> F + Send + Sync + 'static)
where
    F: Future<Output = ()> + Send + 'static,
{
    let identity = Identity::load_or_create(&home.0.join("hub")).unwrap();
    let acceptor = TlsAcceptor::from(identity.server_config().unwrap());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let login = Login {
        reach: Reach::Local(listener.local_addr().unwrap()),
        fingerprint: identity.fingerprint(),
        secret: hex::decode(SECRET).unwrap().try_into().unwrap(),
    };
    std::fs::write(home.0.join("client/login"), login.to_string()).unwrap();
    let serve = Arc::new(serve);
    tokio::spawn(async move {
        loop {
            let (tcp, _) = listener.accept().await.unwrap();
            let (acceptor, serve) = (acceptor.clone(), serve.clone());
            tokio::spawn(async move {
                let tls = acceptor.accept(tcp).await.unwrap();
                let check = |upgrade: &Upgrade, response: Response| {
                    let bearer = upgrade.headers().get(AUTHORIZATION);
                    if bearer.and_then(|v| v.to_str().ok()) == Some(&format!("Bearer {SECRET}")) {
                        return Ok(response);
                    }
                    let mut refusal = ErrorResponse::new(Some("unknown or missing token".into()));
                    *refusal.status_mut() = StatusCode::UNAUTHORIZED;
                    Err(refusal)
                };
                let ws = tokio_tungstenite::accept_hdr_async(tls, check)
                    .await
                    .unwrap();
                serve(ws).await;
            });
        }
    });
}

/// Starts a fake hub whose connections each get `greeting`, then what
/// `answer` gives for each request, until a step ends it.
pub async fn start_fake_hub(
    home: &Home,
    greeting: fn() -> Vec<Step>,
    answer: impl Fn(Request) -> Vec<Step> + Clone + Send + Sync + 'static,
) {
    start_hub(home, move |mut ws| {
        let answer = answer.clone();
        async move {
            let mut steps = greeting();
            loop {
                for step in steps {
                    let sent = match step {
                        Step::Send(text) => ws.send(Message::text(text)).await,
                        Step::Close(reason) => {
                            let frame = CloseFrame {
                                code: CloseCode::Normal,
                                reason: reason.into(),
                            };
                            let _ = ws.close(Some(frame)).await;
                            return;
                        }
                        Step::HangUp => return,
                    };
                    if sent.is_err() {
                        return;
                    }
                }
                let request = loop {
                    match ws.next().await {
                        Some(Ok(Message::Text(text))) => break text,
                        Some(Ok(_)) => {}
                        Some(Err(_)) | None => return,
                    }
                };
                steps = answer(serde_json::from_str(&request).unwrap());
            }
        }
    })
    .await;
}
