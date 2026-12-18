//! `mph` against a fake hub that answers a command with a reply of a kind
//! that command never gets. The fake speaks the real handshake: TLS 1.3
//! pinned to its certificate through the pairing code, the WebSocket upgrade
//! with the device's secret, and the hub's welcome. `mph` must fail with
//! exit code 1, naming what came, rather than take it for an answer.

use std::path::PathBuf;
use std::process::{Command as Process, Output, Stdio};

use futures_util::{SinkExt, StreamExt};
use mphant_protocol::{
    Command, PROTOCOL_VERSION, PairingCode, PairingLink, Request, ServerMessage,
};
use mphantd::identity::Identity;
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{
    ErrorResponse, Request as Upgrade, Response,
};
use tokio_tungstenite::tungstenite::http::StatusCode;
use tokio_tungstenite::tungstenite::http::header::AUTHORIZATION;

const SECRET: &str = "5ec7e75ec7e75ec7e75ec7e75ec7e75ec7e75ec7e75ec7e75ec7e75ec7e75ec7";

/// A private directory removed when the test ends, with the fake hub's
/// identity and a device's home.
struct Home(PathBuf);

impl Home {
    fn new(test: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("mph-stray-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("hub")).unwrap();
        std::fs::create_dir_all(dir.join("client")).unwrap();
        Self(dir)
    }

    fn mph(&self, args: &[&str]) -> Output {
        Process::new(env!("CARGO_BIN_EXE_mph"))
            .args(args)
            .env("MPHANT_HOME", self.0.join("client"))
            .env("HOME", &self.0)
            .env("CARGO_HOME", real_home_dir("CARGO_HOME", ".cargo"))
            .env("RUSTUP_HOME", real_home_dir("RUSTUP_HOME", ".rustup"))
            .env("HERDR_SOCKET_PATH", self.0.join("herdr.sock"))
            .stdin(Stdio::null())
            .output()
            .unwrap()
    }

    /// What `args` print on standard error, after checking they failed
    /// with exit code 1 and printed nothing else.
    fn failed(&self, args: &[&str]) -> String {
        let out = self.mph(args);
        assert_eq!(out.status.code(), Some(1), "{args:?}: {out:?}");
        assert!(out.stdout.is_empty(), "{args:?}: {out:?}");
        String::from_utf8(out.stderr).unwrap()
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

/// What the fake hub answers to each command: right for `bot stop fine`,
/// and of a kind the command never gets for the others.
fn answer(id: u64, command: &Command) -> ServerMessage {
    match command {
        Command::Stop { bot } if bot == "fine" => ServerMessage::Done { id, notice: None },
        Command::Stop { .. } => ServerMessage::Voice { id, voice: None },
        Command::RemoveBot { .. } => ServerMessage::History {
            id,
            messages: vec![],
        },
        // A reading answered as if it had been a change.
        Command::Apps => ServerMessage::Done { id, notice: None },
        other => panic!("the fake hub was not meant to get {other:?}"),
    }
}

/// Starts the fake hub and logs the device in to it.
async fn start_fake_hub(home: &Home) {
    let identity = Identity::load_or_create(&home.0.join("hub")).unwrap();
    let acceptor = TlsAcceptor::from(identity.server_config().unwrap());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let link = PairingLink {
        addr: listener.local_addr().unwrap().to_string(),
        relay: None,
        code: PairingCode {
            fingerprint: identity.fingerprint(),
            secret: SECRET.into(),
        },
    };
    std::fs::write(home.0.join("client/login"), link.to_string()).unwrap();
    tokio::spawn(async move {
        loop {
            let (tcp, _) = listener.accept().await.unwrap();
            let acceptor = acceptor.clone();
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
                let mut ws = tokio_tungstenite::accept_hdr_async(tls, check)
                    .await
                    .unwrap();
                let welcome = ServerMessage::Welcome {
                    control: true,
                    herdr_socket: String::new(),
                    protocol: PROTOCOL_VERSION,
                    features: vec![],
                };
                let json = serde_json::to_string(&welcome).unwrap();
                ws.send(Message::text(json)).await.unwrap();
                while let Some(Ok(message)) = ws.next().await {
                    let Message::Text(text) = message else {
                        continue;
                    };
                    let Request { id, command } = serde_json::from_str(&text).unwrap();
                    let reply = serde_json::to_string(&answer(id, &command)).unwrap();
                    if ws.send(Message::text(reply)).await.is_err() {
                        return;
                    }
                }
            });
        }
    });
}

#[tokio::test(flavor = "multi_thread")]
async fn an_answer_of_another_kind_fails_with_exit_code_1_naming_it() {
    let home = Home::new("kind");
    start_fake_hub(&home).await;

    // The fake hub is one `mph` reaches and believes.
    let out = home.mph(&["bot", "stop", "fine"]);
    assert!(out.status.success(), "{out:?}");
    assert!(out.stdout.is_empty() && out.stderr.is_empty(), "{out:?}");

    let e = home.failed(&["bot", "stop", "ghost"]);
    assert!(e.starts_with("mph: unexpected data from the hub: "), "{e}");
    assert!(e.contains("a command answered with Voice"), "{e}");

    let e = home.failed(&["bot", "remove", "ghost"]);
    assert!(e.contains("a command answered with History"), "{e}");

    // A reading takes nothing but its text: `Done` is not an empty list.
    let e = home.failed(&["apps"]);
    assert!(e.contains("a reading answered with Done"), "{e}");
}
