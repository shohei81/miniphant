mod devices;
mod herdr;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use futures_util::{SinkExt, StreamExt};
use mphant_protocol::{DEFAULT_ADDR, ServerMessage, Session};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::time::{Instant, sleep, timeout_at};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::{StatusCode, header::AUTHORIZATION};

/// herdr emits bursts of events (a spinner in a terminal title fires several
/// per second); one snapshot per window covers them all.
const DEBOUNCE: Duration = Duration::from_millis(150);
const RETRY: Duration = Duration::from_secs(1);

/// Latest serialized [`ServerMessage::Sessions`]; empty until the first snapshot.
type State = watch::Sender<Arc<str>>;

async fn publish(socket: &Path, machine: &str, state: &State) -> Result<()> {
    let snapshot = herdr::snapshot(socket).await?;
    let mut sessions = Vec::with_capacity(snapshot.agents.len());
    for ws in &snapshot.workspaces {
        for a in snapshot
            .agents
            .iter()
            .filter(|a| a.workspace_id == ws.workspace_id)
        {
            sessions.push(Session {
                id: a.terminal_id.clone(),
                pane_id: a.pane_id.clone(),
                workspace: ws.label.clone(),
                agent: a.agent.clone(),
                status: a.agent_status.clone(),
                title: a.terminal_title_stripped.clone(),
                cwd: a.cwd.clone(),
            });
        }
    }
    let json = serde_json::to_string(&ServerMessage::Sessions {
        machine: machine.to_owned(),
        sessions,
    })?;
    state.send_if_modified(|current| {
        let changed = **current != *json;
        if changed {
            *current = json.into();
        }
        changed
    });
    Ok(())
}

/// Runs until the herdr connection fails.
async fn follow(socket: &Path, machine: &str, state: &State) -> Result<()> {
    // Subscribe before the first snapshot so no change falls in between.
    let mut events = herdr::subscribe(socket).await?;
    loop {
        publish(socket, machine, state).await?;
        let closed = || "herdr closed the event stream";
        events.next_line().await?.with_context(closed)?;
        let deadline = Instant::now() + DEBOUNCE;
        while let Ok(line) = timeout_at(deadline, events.next_line()).await {
            line?.with_context(closed)?;
        }
    }
}

/// Completes the WebSocket handshake only for a paired device's bearer token.
async fn accept(stream: TcpStream) -> Result<(WebSocketStream<TcpStream>, String)> {
    let mut device = None;
    let ws = tokio_tungstenite::accept_hdr_async(stream, |request: &Request, response: Response| {
        let token = request
            .headers()
            .get(AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "));
        let (status, reason) = match token.map(devices::authenticate) {
            Some(Ok(Some(name))) => {
                device = Some(name);
                return Ok(response);
            }
            Some(Err(e)) => {
                eprintln!("mphantd: {e:#}");
                (StatusCode::INTERNAL_SERVER_ERROR, "device registry unreadable")
            }
            _ => (StatusCode::UNAUTHORIZED, "unknown or missing token"),
        };
        let mut refusal = ErrorResponse::new(Some(reason.to_owned()));
        *refusal.status_mut() = status;
        Err(refusal)
    })
    .await?;
    Ok((ws, device.context("handshake accepted without a device")?))
}

async fn serve(stream: TcpStream, mut state: watch::Receiver<Arc<str>>) -> Result<()> {
    let peer = stream.peer_addr()?;
    let (ws, device) = accept(stream).await?;
    eprintln!("mphantd: {device} connected from {peer}");
    let (mut sink, mut source) = ws.split();
    loop {
        let message = state.borrow_and_update().clone();
        if !message.is_empty() {
            sink.send(Message::text(&*message)).await?;
        }
        loop {
            tokio::select! {
                changed = state.changed() => {
                    changed?;
                    break;
                }
                incoming = source.next() => match incoming {
                    None | Some(Ok(Message::Close(_))) => return Ok(()),
                    Some(other) => {
                        other?;
                    }
                },
            }
        }
    }
}

const USAGE: &str = "usage: mphantd [pair <device> | revoke <device> | devices]";

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        [] => {}
        ["pair", name] => {
            let token = devices::pair(name)?;
            println!("{token}");
            eprintln!("Paired `{name}`. Run on that device: mphant login {token}");
            eprintln!("The token is not stored and cannot be shown again.");
            return Ok(());
        }
        ["revoke", name] => return devices::revoke(name),
        ["devices"] => {
            for name in devices::names()? {
                println!("{name}");
            }
            return Ok(());
        }
        _ => {
            eprintln!("{USAGE}");
            std::process::exit(2);
        }
    }

    let listen = std::env::var("MPHANT_LISTEN").unwrap_or_else(|_| DEFAULT_ADDR.to_owned());
    let socket = herdr::socket_path()?;
    let machine = tokio::process::Command::new("hostname")
        .arg("-s")
        .output()
        .await
        .context("failed to run `hostname`")?;
    let machine = String::from_utf8(machine.stdout)?.trim().to_owned();

    let (state, _) = watch::channel(Arc::<str>::from(""));
    let listener = TcpListener::bind(&listen)
        .await
        .with_context(|| format!("cannot listen on {listen}"))?;
    eprintln!("mphantd: {machine} listening on {listen}");

    let follower = state.clone();
    tokio::spawn(async move {
        loop {
            if let Err(e) = follow(&socket, &machine, &follower).await {
                eprintln!("mphantd: {e:#}; retrying");
            }
            sleep(RETRY).await;
        }
    });

    loop {
        let (stream, peer) = listener.accept().await?;
        let state = state.subscribe();
        tokio::spawn(async move {
            if let Err(e) = serve(stream, state).await {
                eprintln!("mphantd: client {peer}: {e:#}");
            }
        });
    }
}
