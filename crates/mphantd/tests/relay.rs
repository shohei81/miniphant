//! The hub and the client through a relay: a real hub, the real client, and
//! a scripted relay on loopback that is honest, or flips a bit, hands a
//! device to another hub, replays a registration, or stalls. Whatever the
//! relay does, the outcome is one of the table in `docs/relay.md`: the
//! session works, or it fails visibly; the relay never learns a secret and
//! never makes the device trust another hub.

mod common;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED, ECDSA_P384_SHA384_FIXED, UnparsedPublicKey};
use futures_util::{SinkExt, StreamExt};
use mphant_client::check::{Checked, Hint};
use mphant_client::{
    Client, Connection, Error, KeepAlive, Machine, Notice, Observer, Route, Status,
};
use mphant_protocol::relay::{self as wire, Control};
use mphant_protocol::{
    Approval, Bot, ChatMessage, Command, FEATURE_RELAY, PairingCode, PairingLink, ServerMessage,
};
use mphantd::transcript::Roots;
use mphantd::vault::Backend;
use mphantd::{Config, devices};
use sha2::{Digest, Sha256};
use tokio::io::copy_bidirectional;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::time::{sleep, timeout};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::StatusCode;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;

const WAIT: Duration = Duration::from_secs(10);

struct Home(PathBuf);

impl Home {
    fn new(test: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("mphantd-relay-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn config(home: &Path) -> Config {
    Config {
        home: home.to_owned(),
        // Nothing answers there: the hub reports its machine offline,
        // which is all these tests need.
        herdr_socket: common::herdr_socket(home),
        machine: "testbox".into(),
        cli: "/opt/mphant/bin/mph".into(),
        routine_tick: Duration::from_secs(60),
        vault: Backend::File,
        transcripts: Roots {
            claude: home.join("u/.claude"),
            codex: home.join("u/.codex"),
            omp: home.join("u/.omp"),
            opencode: home.join("u/opencode.db"),
            grok: home.join("u/.grok"),
            claude_state: home.join("u/.claude.json"),
        },
        browser: None,
        mcp_listen: None,
    }
}

/// Starts a hub that uses `relay` and returns its address.
async fn start_hub(home: &Path, relay: &Relay) -> String {
    mphantd::relay::configure(home, Some(&relay.host)).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let config = config(home);
    tokio::spawn(async move { mphantd::run(config, listener).await });
    let id = mphantd::fingerprint(home).unwrap();
    relay.until(|r| r.hubs.contains_key(&id)).await;
    addr
}

fn pair(home: &Path, name: &str, control: bool) -> PairingCode {
    PairingCode {
        fingerprint: mphantd::fingerprint(home).unwrap(),
        secret: devices::pair(home, name, control).unwrap(),
    }
}

/// Pairs a device and waits until the hub has told the relay about it.
async fn pair_relayed(home: &Path, relay: &Relay, name: &str) -> PairingCode {
    let code = pair(home, name, true);
    let wanted = verifier(&code.secret);
    relay
        .until(|s| s.admits.last().is_some_and(|set| set.contains(&wanted)))
        .await;
    code
}

fn link(addr: &str, relay: &Relay, code: &PairingCode) -> PairingLink {
    PairingLink {
        addr: addr.to_owned(),
        relay: Some(relay.host.clone()),
        code: code.clone(),
    }
}

fn verifier(secret: &str) -> String {
    let digest: [u8; 32] = Sha256::digest(secret.as_bytes()).into();
    wire::encode(&wire::verifier(&wire::admission(&digest)))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Honest,
    /// Flips one bit of what the hub sends, once the device has sent its
    /// secret.
    FlipBit,
    /// Joins every device to some other registered hub than the one it
    /// asked for, admitted or not.
    CrossWire,
    /// Stops passing anything on, and counts what the hub sends meanwhile.
    Stall,
    /// Limits each pipe as the Worker does, to [`RATE`] bytes a second
    /// each way over [`PERIOD_MS`], and ends a pipe that goes over.
    RateLimited,
}

const RATE: u32 = 1_000_000;
const PERIOD_MS: u32 = 500;

struct Registration {
    host: String,
    hub: [u8; 32],
    nonce: Vec<u8>,
    cert: Vec<u8>,
    sig: Vec<u8>,
}

struct HubSlot {
    to_hub: mpsc::UnboundedSender<Message>,
    admit: HashSet<String>,
    /// Each pipe's sender towards its device and the verifier it came in
    /// with.
    pipes: HashMap<u32, (mpsc::UnboundedSender<Message>, String)>,
}

struct State {
    mode: Mode,
    hubs: HashMap<[u8; 32], HubSlot>,
    registrations: Vec<Registration>,
    /// Every admission list a hub sent, the one at registration first.
    admits: Vec<Vec<String>>,
    /// The TLS bytes that passed, by direction.
    to_hub: Vec<u8>,
    to_device: Vec<u8>,
    /// DATA frames from devices, which tells when the secret was sent.
    device_frames: usize,
    flipped: bool,
    device_connects: usize,
    /// When the last device came through.
    device_connected: Option<tokio::time::Instant>,
    refused: Vec<u16>,
    /// Connections the hub said were over.
    hub_closed: Vec<u32>,
    stalled_from_hub: usize,
    /// Bytes by pipe and direction in the current period, as the Worker
    /// counts them, and the pipes ended for going over.
    rates: HashMap<(u32, bool), (tokio::time::Instant, u64)>,
    over_rate: usize,
}

impl State {
    /// Counts `bytes` on pipe `c` towards the hub or not; false if that
    /// goes over a [`Mode::RateLimited`] relay's rate.
    fn within_rate(&mut self, c: u32, to_hub: bool, bytes: usize) -> bool {
        if self.mode != Mode::RateLimited {
            return true;
        }
        let now = tokio::time::Instant::now();
        let period = Duration::from_millis(PERIOD_MS.into());
        let seen = self.rates.entry((c, to_hub)).or_insert((now, 0));
        if now - seen.0 >= period {
            *seen = (now, 0);
        }
        seen.1 += bytes as u64;
        let within = seen.1 <= u64::from(RATE) * u64::from(PERIOD_MS) / 1000;
        if !within {
            self.over_rate += 1;
        }
        within
    }
}

#[derive(Clone)]
struct Relay {
    host: String,
    state: Arc<Mutex<State>>,
}

impl Relay {
    async fn start(mode: Mode) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let relay = Self {
            host: listener.local_addr().unwrap().to_string(),
            state: Arc::new(Mutex::new(State {
                mode,
                hubs: HashMap::new(),
                registrations: Vec::new(),
                admits: Vec::new(),
                to_hub: Vec::new(),
                to_device: Vec::new(),
                device_frames: 0,
                flipped: false,
                device_connects: 0,
                device_connected: None,
                refused: Vec::new(),
                hub_closed: Vec::new(),
                stalled_from_hub: 0,
                rates: HashMap::new(),
                over_rate: 0,
            })),
        };
        tokio::spawn({
            let relay = relay.clone();
            async move {
                loop {
                    let (tcp, _) = listener.accept().await.unwrap();
                    tokio::spawn(relay.clone().accept(tcp));
                }
            }
        });
        relay
    }

    fn with<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        f(&mut self.state.lock().unwrap())
    }

    async fn until(&self, ready: impl Fn(&State) -> bool) {
        timeout(WAIT, async {
            while !self.with(|s| ready(s)) {
                sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the relay never saw that");
    }

    async fn accept(self, tcp: TcpStream) {
        enum Role {
            Hub([u8; 32]),
            Device([u8; 32], String),
        }
        let mut role = None;
        let check = |request: &Request, response: Response| {
            let path = request.uri().path().to_owned();
            let parts: Vec<&str> = path.split('/').collect();
            let id = parts
                .get(3)
                .and_then(|id| mphant_protocol::hex::decode(id))
                .and_then(|id| <[u8; 32]>::try_from(id).ok());
            let refuse = |status: StatusCode| {
                let mut refusal = ErrorResponse::new(None);
                *refusal.status_mut() = status;
                Err(refusal)
            };
            match (parts.as_slice(), id) {
                (["", "v1", "hub", _], Some(id)) => {
                    role = Some(Role::Hub(id));
                    Ok(response)
                }
                (["", "v1", "hub", _, "connect"], Some(id)) => {
                    let admit = request
                        .headers()
                        .get("authorization")
                        .and_then(|v| v.to_str().ok())
                        .and_then(|v| v.strip_prefix("Bearer "))
                        .map(str::to_owned)
                        .unwrap_or_default();
                    use base64::Engine as _;
                    let admit = base64::engine::general_purpose::URL_SAFE_NO_PAD
                        .decode(admit)
                        .unwrap_or_default();
                    let verifier = wire::encode(&Sha256::digest(&admit));
                    let mut state = self.state.lock().unwrap();
                    let target = if state.mode == Mode::CrossWire {
                        state.hubs.keys().find(|other| **other != id).copied()
                    } else {
                        Some(id)
                    };
                    let status = match target.and_then(|t| state.hubs.get(&t)) {
                        None => Some(StatusCode::SERVICE_UNAVAILABLE),
                        Some(_) if state.mode == Mode::CrossWire => None,
                        Some(slot) if !slot.admit.contains(&verifier) => {
                            Some(StatusCode::FORBIDDEN)
                        }
                        Some(_) => None,
                    };
                    if let Some(status) = status {
                        state.refused.push(status.as_u16());
                        return refuse(status);
                    }
                    state.device_connects += 1;
                    state.device_connected = Some(tokio::time::Instant::now());
                    role = Some(Role::Device(target.unwrap(), verifier));
                    Ok(response)
                }
                _ => refuse(StatusCode::NOT_FOUND),
            }
        };
        let Ok(ws) = tokio_tungstenite::accept_hdr_async(tcp, check).await else {
            return;
        };
        match role {
            Some(Role::Hub(id)) => self.hub(ws, id).await,
            Some(Role::Device(id, verifier)) => self.device(ws, id, verifier).await,
            None => {}
        }
    }

    async fn hub(self, ws: tokio_tungstenite::WebSocketStream<TcpStream>, id: [u8; 32]) {
        let (mut sink, mut source) = ws.split();
        let mut nonce = [0u8; 32];
        getrandom::fill(&mut nonce).unwrap();
        let challenge = Control::Challenge {
            nonce: wire::encode(&nonce),
            v: 1,
        };
        sink.send(Message::text(serde_json::to_string(&challenge).unwrap()))
            .await
            .unwrap();
        let Some(Ok(Message::Text(text))) = source.next().await else {
            return;
        };
        let Ok(Control::Register {
            cert, sig, admit, ..
        }) = serde_json::from_str(&text)
        else {
            return;
        };
        let (cert, sig) = (wire::decode(&cert).unwrap(), wire::decode(&sig).unwrap());
        let signed = wire::registration(&self.host, &id, &nonce);
        let valid = <[u8; 32]>::from(Sha256::digest(&cert)) == id && verify(&cert, &signed, &sig);
        self.with(|s| {
            s.registrations.push(Registration {
                host: self.host.clone(),
                hub: id,
                nonce: nonce.to_vec(),
                cert,
                sig,
            });
            s.admits.push(admit.clone());
        });
        if !valid {
            let frame = CloseFrame {
                code: CloseCode::from(wire::close::UNREGISTERED),
                reason: "".into(),
            };
            let _ = sink.send(Message::Close(Some(frame))).await;
            return;
        }
        let limits = if self.with(|s| s.mode) == Mode::RateLimited {
            wire::Limits {
                pipes: 8,
                frame: 70_000,
                rate: RATE,
                period_ms: PERIOD_MS,
            }
        } else {
            wire::Limits::default()
        };
        let registered = Control::Registered { limits, mcp: false };
        sink.send(Message::text(serde_json::to_string(&registered).unwrap()))
            .await
            .unwrap();
        let (to_hub, mut outbox) = mpsc::unbounded_channel();
        self.with(|s| {
            s.hubs.insert(
                id,
                HubSlot {
                    to_hub,
                    admit: admit.into_iter().collect(),
                    pipes: HashMap::new(),
                },
            )
        });
        loop {
            tokio::select! {
                message = source.next() => match message {
                    Some(Ok(Message::Text(text))) => match serde_json::from_str(&text) {
                        Ok(Control::Admit { set }) => self.with(|s| {
                            s.admits.push(set.clone());
                            let slot = s.hubs.get_mut(&id).unwrap();
                            slot.admit = set.into_iter().collect();
                            let admit = slot.admit.clone();
                            slot.pipes.retain(|_, (device, verifier)| {
                                let keep = admit.contains(verifier);
                                if !keep {
                                    let _ = device.send(close(wire::close::REVOKED));
                                }
                                keep
                            });
                        }),
                        Ok(Control::Close { c }) => self.with(|s| {
                            s.hub_closed.push(c);
                            if let Some((device, _)) = s.hubs.get_mut(&id).unwrap().pipes.remove(&c) {
                                let _ = device.send(close(1000));
                            }
                        }),
                        _ => {}
                    },
                    Some(Ok(Message::Binary(frame))) if frame.len() > 4 => {
                        let c = u32::from_be_bytes(frame[..4].try_into().unwrap());
                        let mut rest = frame[4..].to_vec();
                        self.with(|s| {
                            if s.mode == Mode::Stall {
                                s.stalled_from_hub += rest.len();
                                return;
                            }
                            if rest[0] == wire::DATA {
                                if s.mode == Mode::FlipBit && s.device_frames >= 2 && !s.flipped {
                                    s.flipped = true;
                                    *rest.last_mut().unwrap() ^= 1;
                                }
                                s.to_device.extend_from_slice(&rest[1..]);
                            }
                            if !s.within_rate(c, false, rest.len()) {
                                if let Some((device, _)) = s.hubs.get_mut(&id).unwrap().pipes.remove(&c) {
                                    let _ = device.send(close(wire::close::RATE));
                                }
                                return;
                            }
                            if let Some((device, _)) = s.hubs.get(&id).and_then(|h| h.pipes.get(&c)) {
                                let _ = device.send(Message::binary(rest));
                            }
                        });
                    }
                    Some(Ok(_)) => {}
                    _ => break,
                },
                Some(message) = outbox.recv() => {
                    if sink.send(message).await.is_err() {
                        break;
                    }
                }
            }
        }
        self.with(|s| {
            if let Some(slot) = s.hubs.remove(&id) {
                for (device, _) in slot.pipes.values() {
                    let _ = device.send(close(1001));
                }
            }
        });
    }

    async fn device(
        self,
        ws: tokio_tungstenite::WebSocketStream<TcpStream>,
        id: [u8; 32],
        verifier: String,
    ) {
        let (mut sink, mut source) = ws.split();
        let (to_device, mut outbox) = mpsc::unbounded_channel();
        let mut c = [0u8; 4];
        getrandom::fill(&mut c).unwrap();
        let c = u32::from_be_bytes(c) | 1;
        let Some(to_hub) = self.with(|s| {
            let slot = s.hubs.get_mut(&id)?;
            slot.pipes.insert(c, (to_device, verifier));
            Some(slot.to_hub.clone())
        }) else {
            return;
        };
        let open = Message::text(serde_json::to_string(&Control::Open { c }).unwrap());
        let _ = to_hub.send(open);
        loop {
            tokio::select! {
                message = source.next() => match message {
                    Some(Ok(Message::Binary(frame))) if !frame.is_empty() => {
                        let (stalled, within) = self.with(|s| {
                            if frame[0] == wire::DATA {
                                s.device_frames += 1;
                                s.to_hub.extend_from_slice(&frame[1..]);
                            }
                            (s.mode == Mode::Stall, s.within_rate(c, true, frame.len()))
                        });
                        if !within {
                            let _ = sink.send(close(wire::close::RATE)).await;
                            let _ = to_hub.send(Message::text(format!(r#"{{"t":"close","c":{c}}}"#)));
                            self.with(|s| s.hubs.get_mut(&id).map(|slot| slot.pipes.remove(&c)));
                            break;
                        }
                        if !stalled {
                            let mut tagged = c.to_be_bytes().to_vec();
                            tagged.extend_from_slice(&frame);
                            let _ = to_hub.send(Message::binary(tagged));
                        }
                    }
                    Some(Ok(_)) => {}
                    _ => {
                        let _ = to_hub.send(Message::text(format!(r#"{{"t":"close","c":{c}}}"#)));
                        self.with(|s| s.hubs.get_mut(&id).map(|slot| slot.pipes.remove(&c)));
                        break;
                    }
                },
                Some(message) = outbox.recv() => {
                    let last = matches!(message, Message::Close(_));
                    if sink.send(message).await.is_err() || last {
                        break;
                    }
                }
            }
        }
    }
}

fn close(code: u16) -> Message {
    Message::Close(Some(CloseFrame {
        code: CloseCode::from(code),
        reason: "".into(),
    }))
}

/// Reads one DER element: its tag, its content and what follows it.
fn der(bytes: &[u8]) -> (u8, &[u8], &[u8]) {
    let tag = bytes[0];
    let (len, start) = match bytes[1] {
        n if n < 0x80 => (n as usize, 2),
        n => {
            let count = (n & 0x7f) as usize;
            let len = bytes[2..2 + count]
                .iter()
                .fold(0, |len, b| len << 8 | *b as usize);
            (len, 2 + count)
        }
    };
    (tag, &bytes[start..start + len], &bytes[start + len..])
}

/// Checks a registration signature the way a relay does: with the public
/// key in the certificate, ECDSA `r || s` over the signed message.
fn verify(cert: &[u8], message: &[u8], signature: &[u8]) -> bool {
    let (_, certificate, _) = der(cert);
    let (_, tbs, _) = der(certificate);
    let mut rest = tbs;
    // version, serial, signature algorithm, issuer, validity, subject
    for _ in 0..6 {
        rest = der(rest).2;
    }
    let (_, spki, _) = der(rest);
    let (_, algorithm, key) = der(spki);
    let (_, point, _) = der(key);
    let point = &point[1..]; // unused bits
    let p384 = algorithm
        .windows(7)
        .any(|w| w == [0x06, 0x05, 0x2b, 0x81, 0x04, 0x00, 0x22]);
    let algorithm = if p384 {
        &ECDSA_P384_SHA384_FIXED
    } else {
        &ECDSA_P256_SHA256_FIXED
    };
    UnparsedPublicKey::new(algorithm, point)
        .verify(message, signature)
        .is_ok()
}

#[derive(Debug)]
enum Seen {
    Status(Status),
    /// The hub named another relay; the link to store.
    Relay(PairingLink),
    SessionChat(String, ChatMessage),
    SessionCleared(String),
}

struct Recorder(mpsc::UnboundedSender<Seen>);

impl Observer for Recorder {
    fn status_changed(&self, status: Status) {
        let _ = self.0.send(Seen::Status(status));
    }
    fn machine_changed(&self, _: Machine) {}
    fn bots_changed(&self, _: Vec<Bot>) {}
    fn approvals_changed(&self, _: Vec<Approval>) {}
    fn notice(&self, _: Notice) {}
    fn chat_message(&self, _: String, _: ChatMessage) {}
    fn chat_answered(&self, _: String, _: u64) {}
    fn chat_cleared(&self, _: String) {}
    fn session_chat_message(&self, session: String, message: ChatMessage) {
        let _ = self.0.send(Seen::SessionChat(session, message));
    }
    fn session_chat_cleared(&self, session: String) {
        let _ = self.0.send(Seen::SessionCleared(session));
    }
    fn call_audio(&self, _: Vec<u8>) {}
    fn call_interrupted(&self) {}
    fn call_ended(&self, _: Option<String>) {}
    fn relay_changed(&self, link: PairingLink) {
        let _ = self.0.send(Seen::Relay(link));
    }
}

/// Waits for the client to be connected, and returns what it heard of a
/// relay on the way.
async fn connected(seen: &mut mpsc::UnboundedReceiver<Seen>) -> Option<PairingLink> {
    let mut relay = None;
    timeout(WAIT, async {
        loop {
            match seen.recv().await.unwrap() {
                Seen::Status(Status::Connected) => return,
                Seen::Relay(link) => relay = Some(link),
                _ => {}
            }
        }
    })
    .await
    .expect("never connected");
    relay
}

async fn notified(client: &Client, body: &str) -> bool {
    let said = client.call(Command::Notify {
        title: "t".into(),
        body: body.into(),
    });
    matches!(said.await, Ok(ServerMessage::Done { .. }))
}

async fn notify(hub: &mut Connection, body: &str) -> ServerMessage {
    hub.call(Command::Notify {
        title: "t".into(),
        body: body.into(),
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn an_honest_relay_carries_the_pinned_session_and_never_sees_a_secret() {
    let home = Home::new("honest");
    let relay = Relay::start(Mode::Honest).await;
    let addr = start_hub(&home.0, &relay).await;
    let phone = pair_relayed(&home.0, &relay, "phone").await;

    // The hub listed the phone, not the secret, and proved it holds the
    // pinned certificate's key for this relay and challenge.
    relay.with(|s| {
        let r = &s.registrations[0];
        assert!(verify(
            &r.cert,
            &wire::registration(&r.host, &r.hub, &r.nonce),
            &r.sig
        ));
        assert_eq!(r.hub, phone.fingerprint);
    });

    let mut hub = Connection::open(&link("", &relay, &phone)).await.unwrap();
    assert_eq!(hub.route(), Route::Relay);
    assert!(hub.control() && hub.has_feature(FEATURE_RELAY));
    assert!(matches!(
        notify(&mut hub, "through the relay").await,
        ServerMessage::Done { .. }
    ));
    drop(hub);

    relay.with(|s| {
        let seen = [&s.to_hub[..], &s.to_device[..]];
        let contains = |needle: &[u8]| {
            seen.iter()
                .any(|bytes| bytes.windows(needle.len()).any(|w| w == needle))
        };
        assert!(
            contains(b"mphantd"),
            "the server name is the only plain text"
        );
        assert!(!contains(phone.secret.as_bytes()));
        assert!(!contains(b"Bearer"));
        assert!(!contains(b"through the relay"));
    });
    // The hub hears the end of the pipe.
    relay
        .until(|s| s.hubs.values().all(|h| h.pipes.is_empty()))
        .await;

    // A stranger with a made-up secret is turned away by the relay, and the
    // hub never hears of it.
    let stranger = PairingCode {
        fingerprint: phone.fingerprint,
        secret: "ab".repeat(32),
    };
    let before = relay.with(|s| s.device_connects);
    let refused = Connection::open(&link("", &relay, &stranger))
        .await
        .err()
        .unwrap();
    assert!(
        matches!(&refused, Error::Unreachable(e) if e.contains("does not admit")),
        "{refused}"
    );
    assert_eq!(
        relay.with(|s| (s.device_connects, s.refused.clone())),
        (before, vec![403])
    );
    drop(addr);
}

#[tokio::test]
async fn a_relayed_connection_carries_many_windows_both_ways_intact() {
    let home = Home::new("bulk");
    let relay = Relay::start(Mode::Honest).await;
    start_hub(&home.0, &relay).await;
    let phone = pair_relayed(&home.0, &relay, "phone").await;
    let mut hub = Connection::open(&link("", &relay, &phone)).await.unwrap();
    // Each notice goes up as a command and comes back to every device: far
    // more than one window in each direction, so it only arrives if both
    // ends grant credit as they read.
    let bodies: Vec<String> = (0..300)
        .map(|n| format!("{n:04}{}", "abcdefghij".repeat(399)))
        .collect();
    let mut received = Vec::new();
    for batch in bodies.chunks(20) {
        let wanted = received.len() + batch.len();
        for body in batch {
            hub.send(Command::Notify {
                title: "bulk".into(),
                body: body.clone(),
            })
            .await
            .unwrap();
        }
        while received.len() < wanted {
            let message = timeout(WAIT, hub.recv()).await.unwrap().unwrap();
            if let ServerMessage::Notice { body, .. } = message {
                received.push(body);
            }
        }
    }
    assert_eq!(received, bodies);
    let carried = relay.with(|s| (s.to_hub.len(), s.to_device.len()));
    assert!(
        carried.0 > 4 * wire::WINDOW as usize && carried.1 > 4 * wire::WINDOW as usize,
        "{carried:?}"
    );
}

#[tokio::test]
async fn a_relay_that_flips_a_bit_ends_the_session_instead_of_changing_it() {
    let home = Home::new("flip");
    let relay = Relay::start(Mode::FlipBit).await;
    start_hub(&home.0, &relay).await;
    let phone = pair_relayed(&home.0, &relay, "phone").await;
    let outcome = async {
        let mut hub = Connection::open(&link("", &relay, &phone)).await?;
        hub.call(Command::Notify {
            title: "t".into(),
            body: "b".into(),
        })
        .await
    };
    let error = timeout(WAIT, outcome).await.unwrap().unwrap_err();
    assert!(relay.with(|s| s.flipped));
    assert!(error.to_string().contains("decrypt"), "{error}");
}

#[tokio::test]
async fn a_relay_that_hands_the_device_to_another_hub_learns_nothing_and_changes_nothing() {
    let (home, other) = (Home::new("wired-a"), Home::new("wired-b"));
    let relay = Relay::start(Mode::CrossWire).await;
    start_hub(&home.0, &relay).await;
    start_hub(&other.0, &relay).await;
    let phone = pair(&home.0, "phone", true);

    let error = Connection::open(&link("", &relay, &phone))
        .await
        .err()
        .unwrap();
    // Not "pair again": a relay must not be able to make the app say that.
    assert!(
        matches!(&error, Error::Unreachable(e) if e.contains("through the relay")),
        "{error}"
    );
    assert!(
        error.to_string().contains("not valid for any names")
            || error.to_string().contains("certificate"),
        "{error}"
    );
    relay.with(|s| {
        let secret = phone.secret.as_bytes();
        assert!(!s.to_hub.windows(secret.len()).any(|w| w == secret));
    });

    // The client keeps trying rather than giving up on the pairing.
    let (events, mut seen) = mpsc::unbounded_channel();
    let _client = Client::start(link("", &relay, &phone), Arc::new(Recorder(events)));
    let mut retries = 0;
    while retries < 2 {
        match timeout(WAIT, seen.recv()).await.unwrap().unwrap() {
            Seen::Status(Status::Retrying(Error::Unreachable(_))) => retries += 1,
            Seen::Status(Status::Stopped(e)) => panic!("stopped: {e}"),
            _ => {}
        }
    }
}

#[tokio::test]
async fn a_registration_works_only_for_its_challenge_and_its_relay() {
    let home = Home::new("replay");
    let relay = Relay::start(Mode::Honest).await;
    start_hub(&home.0, &relay).await;
    let r = relay.with(|s| {
        let r = &s.registrations[0];
        Registration {
            host: r.host.clone(),
            hub: r.hub,
            nonce: r.nonce.clone(),
            cert: r.cert.clone(),
            sig: r.sig.clone(),
        }
    });
    assert!(verify(
        &r.cert,
        &wire::registration(&r.host, &r.hub, &r.nonce),
        &r.sig
    ));
    // Replayed to a fresh challenge, or passed on to another relay, the
    // same answer proves nothing.
    let mut fresh = r.nonce.clone();
    fresh[0] ^= 1;
    assert!(!verify(
        &r.cert,
        &wire::registration(&r.host, &r.hub, &fresh),
        &r.sig
    ));
    assert!(!verify(
        &r.cert,
        &wire::registration("relay.example", &r.hub, &r.nonce),
        &r.sig
    ));
    // Another key's certificate does not hash to the hub id.
    let other = Home::new("replay-other");
    let stranger = mphantd::fingerprint(&other.0).unwrap();
    assert_ne!(stranger, r.hub);
}

#[tokio::test]
async fn revoking_a_device_takes_it_off_the_relay() {
    let home = Home::new("revoke");
    let relay = Relay::start(Mode::Honest).await;
    start_hub(&home.0, &relay).await;
    let phone = pair(&home.0, "phone", true);
    let tablet = pair_relayed(&home.0, &relay, "tablet").await;
    relay
        .until(|s| s.admits.last().is_some_and(|set| set.len() == 2))
        .await;
    let mut hub = Connection::open(&link("", &relay, &phone)).await.unwrap();

    devices::revoke(&home.0, "phone").unwrap();
    relay
        .until(|s| {
            s.admits
                .last()
                .is_some_and(|set| *set == vec![verifier(&tablet.secret)])
        })
        .await;
    // The connection ends, whatever the relay does about it.
    let ended = timeout(WAIT, async {
        loop {
            if let Err(e) = hub.recv().await {
                return e;
            }
        }
    })
    .await
    .unwrap();
    assert!(matches!(ended, Error::Closed(_)), "{ended}");
    let again = Connection::open(&link("", &relay, &phone))
        .await
        .err()
        .unwrap();
    assert!(matches!(again, Error::Unreachable(_)), "{again}");
}

#[tokio::test]
async fn a_stalling_relay_holds_the_hub_to_one_window_and_blocks_nobody_else() {
    let home = Home::new("stall");
    let relay = Relay::start(Mode::Honest).await;
    let addr = start_hub(&home.0, &relay).await;
    let laptop = pair(&home.0, "laptop", true);
    let phone = pair_relayed(&home.0, &relay, "phone").await;
    let _relayed = Connection::open(&link("", &relay, &phone)).await.unwrap();
    relay.with(|s| s.mode = Mode::Stall);

    // Far more than one window of notices for the relayed device, which
    // never reads them and so never grants credit.
    let mut direct = Connection::connect(&addr, &laptop).await.unwrap();
    let body = "x".repeat(4000);
    for _ in 0..200 {
        assert!(matches!(
            notify(&mut direct, &body).await,
            ServerMessage::Done { .. }
        ));
    }
    sleep(Duration::from_millis(300)).await;
    let held = relay.with(|s| s.stalled_from_hub);
    assert!(held > 0);
    assert!(
        held <= wire::WINDOW as usize + 1024,
        "the hub sent {held} bytes into a stalled pipe"
    );
    // The hub still serves everyone else.
    let mut again = Connection::connect(&addr, &laptop).await.unwrap();
    assert!(matches!(
        notify(&mut again, "still here").await,
        ServerMessage::Done { .. }
    ));
}

#[tokio::test]
async fn relayed_connections_take_at_most_half_the_hubs_slots() {
    let home = Home::new("slots");
    let relay = Relay::start(Mode::Honest).await;
    let addr = start_hub(&home.0, &relay).await;
    let laptop = pair(&home.0, "laptop", true);
    let id = laptop.fingerprint;
    // A relay that opens pipes nobody uses.
    let to_hub = relay.with(|s| s.hubs[&id].to_hub.clone());
    for c in 1..=40u32 {
        to_hub
            .send(Message::text(
                serde_json::to_string(&Control::Open { c }).unwrap(),
            ))
            .unwrap();
    }
    relay.until(|s| s.hub_closed.len() >= 8).await;
    relay.with(|s| assert!(s.hub_closed.iter().all(|c| *c > 32)));
    let mut direct = Connection::connect(&addr, &laptop).await.unwrap();
    assert!(matches!(
        notify(&mut direct, "room").await,
        ServerMessage::Done { .. }
    ));
}

/// An address nothing answers at until `open` forwards it to `target`.
/// The port stays held throughout, so no other test can take it meanwhile,
/// as one merely left free could (#60, #76). Until then each connection is
/// reset at once: a port bound without listening would refuse on Linux but
/// leave the connect hanging on macOS.
struct Away {
    addr: String,
    open: Arc<std::sync::atomic::AtomicBool>,
}

impl Away {
    async fn hold(target: String) -> Away {
        use std::sync::atomic::Ordering;
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let open = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let is_open = open.clone();
        tokio::spawn(async move {
            loop {
                let (mut inbound, _) = listener.accept().await.unwrap();
                if !is_open.load(Ordering::SeqCst) {
                    let _ = inbound.set_zero_linger();
                    continue;
                }
                let target = target.clone();
                tokio::spawn(async move {
                    let mut outbound = TcpStream::connect(target).await.unwrap();
                    let _ = copy_bidirectional(&mut inbound, &mut outbound).await;
                });
            }
        });
        Away { addr, open }
    }

    fn open(&self) {
        self.open.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

#[tokio::test]
async fn direct_comes_first_and_the_relay_takes_over_when_it_fails() {
    let home = Home::new("route");
    let relay = Relay::start(Mode::Honest).await;
    let addr = start_hub(&home.0, &relay).await;
    let phone = pair_relayed(&home.0, &relay, "phone").await;

    // Reachable: direct wins. The relay is tried only once the direct
    // address has not answered for `RELAY_DELAY`, which a loaded machine
    // may take, so it never hears of the device when direct was sooner.
    let started = tokio::time::Instant::now();
    let hub = Connection::open(&link(&addr, &relay, &phone))
        .await
        .unwrap();
    assert_eq!(hub.route(), Route::Direct);
    if started.elapsed() < mphant_client::RELAY_DELAY {
        assert_eq!(relay.with(|s| s.device_connects), 0);
    }
    drop(hub);

    // An address nothing answers at: the relay at once, without waiting
    // out `RELAY_DELAY`, by when the relay heard of the device.
    let held = Away::hold(addr.clone()).await;
    let away = held.addr.clone();
    let started = tokio::time::Instant::now();
    let hub = Connection::open(&link(&away, &relay, &phone))
        .await
        .unwrap();
    assert_eq!(hub.route(), Route::Relay);
    let heard = relay.with(|s| s.device_connected).unwrap();
    assert!(heard - started < mphant_client::RELAY_DELAY);
    drop(hub);

    // The device comes home: on `reconnect` it moves to the direct path,
    // however soon after connecting it is asked to.
    let (events, mut seen) = mpsc::unbounded_channel();
    let client = Client::start(link(&away, &relay, &phone), Arc::new(Recorder(events)));
    timeout(WAIT, async {
        while !matches!(seen.recv().await, Some(Seen::Status(Status::Connected))) {}
    })
    .await
    .unwrap();
    assert_eq!(client.route(), Some(Route::Relay));
    held.open();
    client.reconnect();
    timeout(WAIT, async {
        while !matches!(seen.recv().await, Some(Seen::Status(Status::Connected))) {}
    })
    .await
    .unwrap();
    assert_eq!(client.route(), Some(Route::Direct));
    assert!(matches!(
        client
            .call(Command::Notify {
                title: "t".into(),
                body: "home".into()
            })
            .await
            .unwrap(),
        ServerMessage::Done { .. }
    ));
}

#[tokio::test]
async fn a_check_reports_the_route_and_access_or_what_to_check() {
    let home = Home::new("check");
    let relay = Relay::start(Mode::Honest).await;
    let addr = start_hub(&home.0, &relay).await;
    let phone = pair_relayed(&home.0, &relay, "phone").await;
    let watcher = pair(&home.0, "watcher", false);
    let wanted = verifier(&watcher.secret);
    relay
        .until(|s| s.admits.last().is_some_and(|set| set.contains(&wanted)))
        .await;
    let away = Away::hold(addr.clone()).await;

    // At home: direct, with the access the hub granted.
    assert_eq!(
        Connection::check(&link(&addr, &relay, &phone)).await,
        Checked::Reached {
            route: Route::Direct,
            control: true
        }
    );
    // Away from home, the address answers no more: the relay.
    assert_eq!(
        Connection::check(&link(&away.addr, &relay, &phone)).await,
        Checked::Reached {
            route: Route::Relay,
            control: true
        }
    );
    assert_eq!(
        Connection::check(&link(&away.addr, &relay, &watcher)).await,
        Checked::Reached {
            route: Route::Relay,
            control: false
        }
    );

    // The relay is down too: the hub and the relay are what to check.
    let down = Away::hold(addr.clone()).await;
    let gone = PairingLink {
        addr: away.addr.clone(),
        relay: Some(down.addr.clone()),
        code: phone.clone(),
    };
    let Checked::Unreached(unreached) = Connection::check(&gone).await else {
        panic!("reached the hub through a relay that is down");
    };
    assert_eq!(unreached.hints(), [Hint::HubAwake, Hint::RelayReachable]);

    // A relay the hub is not connected to.
    let other = Relay::start(Mode::Honest).await;
    let Checked::Unreached(unreached) = Connection::check(&link(&away.addr, &other, &phone)).await
    else {
        panic!("reached the hub through a relay it never joined");
    };
    assert_eq!(unreached.hints(), [Hint::HubAwake, Hint::HubOnRelay]);

    // No relay at all.
    let alone = PairingLink {
        addr: away.addr.clone(),
        relay: None,
        code: phone.clone(),
    };
    let Checked::Unreached(unreached) = Connection::check(&alone).await else {
        panic!("reached the hub at an address that does not answer");
    };
    assert_eq!(unreached.hints(), [Hint::HubAwake, Hint::NoRelay]);

    // A revoked device hears only that, on either route.
    devices::revoke(&home.0, "phone").unwrap();
    let Checked::Unreached(unreached) = Connection::check(&link(&addr, &relay, &phone)).await
    else {
        panic!("a revoked device reached the hub");
    };
    assert_eq!(unreached.hints(), [Hint::Revoked]);
}

#[tokio::test]
async fn a_large_archive_goes_both_ways_at_the_relays_rate_instead_of_ending_the_pipe() {
    let home = Home::new("rate");
    // A bot with more to export than the relay lets through in a period,
    // in a file that does not compress.
    let bot = home.0.join("bots/pal");
    std::fs::create_dir_all(&bot).unwrap();
    std::fs::write(
        bot.join("bot.toml"),
        "title = \"Pal\"\nengine = \"openai\"\nmodel = \"gpt-5\"\n",
    )
    .unwrap();
    let mut noise = 0x2545_f491_u32;
    let found: Vec<u8> = (0..3 * RATE / 2)
        .map(|_| {
            noise ^= noise << 13;
            noise ^= noise >> 17;
            noise ^= noise << 5;
            noise as u8
        })
        .collect();
    std::fs::write(bot.join("found.bin"), &found).unwrap();
    let relay = Relay::start(Mode::RateLimited).await;
    start_hub(&home.0, &relay).await;
    let phone = pair_relayed(&home.0, &relay, "phone").await;

    // Only the relay reaches the hub.
    let held = Away::hold(String::new()).await;
    let away = held.addr.clone();
    let (events, mut seen) = mpsc::unbounded_channel();
    let client = Client::start(link(&away, &relay, &phone), Arc::new(Recorder(events)));
    connected(&mut seen).await;
    assert_eq!(client.route(), Some(Route::Relay));

    let file = home.0.join("pal.zip");
    let mut hub = &client;
    let bytes = timeout(
        WAIT,
        mphant_client::export_bot(&mut hub, "pal", &file, &mut |_, _| {}),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(bytes > u64::from(RATE), "{bytes}");
    assert_eq!(std::fs::metadata(&file).unwrap().len(), bytes);
    // And back the other way, under another name.
    let choices = mphant_client::ImportChoices {
        name: Some("pal2".into()),
        ..Default::default()
    };
    let imported = timeout(
        WAIT,
        mphant_client::import_bot(&mut hub, &file, choices, &mut |_, _| {}),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(matches!(imported, mphant_client::Imported::Bot { name, .. } if name == "pal2"));
    assert_eq!(
        std::fs::read(home.0.join("bots/pal2/found.bin")).unwrap(),
        found
    );
    assert_eq!(relay.with(|s| s.over_rate), 0);
    // The same connection goes on.
    assert!(notified(&client, "after").await);
}

/// Answers like herdr with one omp session, `omp1`, whose transcript is
/// `transcript`.
fn start_herdr(home: &Path, transcript: &Path) {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let listener = tokio::net::UnixListener::bind(common::herdr_socket(home)).unwrap();
    let agent = serde_json::json!({
        "agent": "omp", "agent_status": "idle", "workspace_id": "w1",
        "pane_id": "w1:omp1", "terminal_id": "omp1", "cwd": "/work/proj",
        "agent_session": { "agent": "omp", "kind": "path", "value": transcript },
    });
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let agent = agent.clone();
            tokio::spawn(async move {
                let mut stream = BufReader::new(stream);
                let mut line = String::new();
                stream.read_line(&mut line).await.unwrap();
                let request: serde_json::Value = serde_json::from_str(&line).unwrap();
                let result = match request["method"].as_str().unwrap() {
                    "session.snapshot" => serde_json::json!({ "snapshot": {
                        "workspaces": [{ "workspace_id": "w1", "label": "work" }],
                        "agents": [agent],
                    }}),
                    _ => serde_json::json!({ "type": "ok" }),
                };
                let reply = serde_json::json!({ "id": request["id"], "result": result });
                let stream = stream.get_mut();
                let _ = stream.write_all(format!("{reply}\n").as_bytes()).await;
                // An event subscription stays open, quiet.
                if request["method"] == "events.subscribe" {
                    std::future::pending::<()>().await;
                }
            });
        }
    });
}

#[tokio::test]
async fn a_followed_session_keeps_following_when_the_client_moves_to_direct() {
    let home = Home::new("follow-move");
    let transcript = home.0.join("u/.omp/agent/sessions/-work-proj/s1.jsonl");
    std::fs::create_dir_all(transcript.parent().unwrap()).unwrap();
    let omp = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sessions/omp.jsonl"),
    )
    .unwrap();
    let marker = omp.find(r#""name":"ask""#).unwrap();
    let (asked, answered) = omp.split_at(omp[marker..].find('\n').unwrap() + marker + 1);
    std::fs::write(&transcript, asked).unwrap();
    start_herdr(&home.0, &transcript);
    let relay = Relay::start(Mode::Honest).await;
    let addr = start_hub(&home.0, &relay).await;
    let phone = pair_relayed(&home.0, &relay, "phone").await;

    // Following the session through the relay.
    let held = Away::hold(addr).await;
    let away = held.addr.clone();
    let (events, mut seen) = mpsc::unbounded_channel();
    let client = Client::start(link(&away, &relay, &phone), Arc::new(Recorder(events)));
    connected(&mut seen).await;
    assert_eq!(client.route(), Some(Route::Relay));
    let question = timeout(WAIT, async {
        loop {
            let follow = Command::SessionChat {
                session: "omp1".into(),
                limit: 10,
            };
            // The hub may not have read herdr yet.
            match client.call(follow).await.unwrap() {
                ServerMessage::SessionHistory { messages, .. } => {
                    break messages.last().unwrap().seq;
                }
                _ => sleep(Duration::from_millis(50)).await,
            }
        }
    })
    .await
    .unwrap();

    // The direct address answers again; the client moves, the app none
    // the wiser.
    held.open();
    client.reconnect();
    connected(&mut seen).await;
    assert_eq!(client.route(), Some(Route::Direct));

    // What the session writes next still arrives, after the conversation
    // read anew, which replaces what the app held.
    std::fs::write(&transcript, format!("{asked}{answered}")).unwrap();
    let mut read_anew = false;
    timeout(WAIT, async {
        loop {
            match seen.recv().await.unwrap() {
                Seen::SessionCleared(session) if session == "omp1" => read_anew = true,
                Seen::SessionChat(session, message)
                    if session == "omp1" && message.seq == question && message.done =>
                {
                    assert!(read_anew, "an update before the conversation was read anew");
                    break;
                }
                _ => {}
            }
        }
    })
    .await
    .expect("the session's conversation stopped on the move");
}

#[tokio::test]
async fn the_keep_alive_notices_a_relay_that_went_silent() {
    let home = Home::new("keepalive");
    let relay = Relay::start(Mode::Honest).await;
    start_hub(&home.0, &relay).await;
    let phone = pair_relayed(&home.0, &relay, "phone").await;
    let keep_alive = KeepAlive {
        after: Duration::from_millis(300),
        within: Duration::from_millis(300),
    };
    let (events, mut seen) = mpsc::unbounded_channel();
    let client = Client::start_with(
        link("", &relay, &phone),
        Arc::new(Recorder(events)),
        keep_alive,
    );
    let status = async |seen: &mut mpsc::UnboundedReceiver<Seen>| loop {
        if let Seen::Status(status) = timeout(WAIT, seen.recv()).await.unwrap().unwrap() {
            break status;
        }
    };
    while !matches!(status(&mut seen).await, Status::Connected) {}
    assert_eq!(client.route(), Some(Route::Relay));

    // A quiet relayed connection stays up: the pings go through the pipe
    // to the hub, and its answers come back.
    sleep(Duration::from_millis(1500)).await;
    assert!(
        seen.try_recv().is_err(),
        "the connection changed while quiet"
    );

    // The relay keeps its sockets open and passes nothing on.
    relay.with(|s| s.mode = Mode::Stall);
    let lost = tokio::time::Instant::now();
    loop {
        if let Status::Retrying(Error::Unreachable(why)) = status(&mut seen).await
            && why == "the hub stopped answering"
        {
            break;
        }
    }
    assert!(
        lost.elapsed() < Duration::from_millis(1200),
        "{:?}",
        lost.elapsed()
    );

    // The relay recovers; so does the connection.
    relay.with(|s| s.mode = Mode::Honest);
    while !matches!(status(&mut seen).await, Status::Connected) {}
    assert!(matches!(
        client
            .call(Command::Notify {
                title: "t".into(),
                body: "back".into()
            })
            .await
            .unwrap(),
        ServerMessage::Done { .. }
    ));
}

#[tokio::test]
async fn a_hub_that_moves_to_another_relay_keeps_its_devices_without_new_links() {
    let home = Home::new("move");
    let old = Relay::start(Mode::Honest).await;
    let new = Relay::start(Mode::Honest).await;
    let addr = start_hub(&home.0, &old).await;
    let id = mphantd::fingerprint(&home.0).unwrap();
    let phone = pair_relayed(&home.0, &old, "phone").await;
    let laptop = pair_relayed(&home.0, &old, "laptop").await;
    let tablet = pair_relayed(&home.0, &old, "tablet").await;

    // The phone reaches the hub through the old relay only, the laptop at
    // its address. Neither hears of a relay while nothing changes.
    let (events, mut phone_seen) = mpsc::unbounded_channel();
    let on_relay = Client::start(link("", &old, &phone), Arc::new(Recorder(events)));
    assert!(connected(&mut phone_seen).await.is_none());
    assert_eq!(on_relay.route(), Some(Route::Relay));
    let (events, mut laptop_seen) = mpsc::unbounded_channel();
    let direct = Client::start(link(&addr, &old, &laptop), Arc::new(Recorder(events)));
    assert!(connected(&mut laptop_seen).await.is_none());
    assert_eq!(direct.route(), Some(Route::Direct));

    // The hub moves. Both hear the new relay, the phone through the old one
    // before it goes.
    mphantd::relay::configure(&home.0, Some(&new.host)).unwrap();
    new.until(|r| r.hubs.contains_key(&id)).await;
    let told = async |seen: &mut mpsc::UnboundedReceiver<Seen>| loop {
        if let Seen::Relay(link) = timeout(WAIT, seen.recv()).await.unwrap().unwrap() {
            break link;
        }
    };
    let phone_link = told(&mut phone_seen).await;
    assert_eq!(phone_link, link("", &new, &phone));
    let laptop_link = told(&mut laptop_seen).await;
    assert_eq!(laptop_link, link(&addr, &new, &laptop));

    // The old relay drops the hub; the phone comes back through the new one
    // with the link it was given, and so does a fresh start from it.
    old.until(|r| !r.hubs.contains_key(&id)).await;
    connected(&mut phone_seen).await;
    assert_eq!(on_relay.route(), Some(Route::Relay));
    assert!(new.with(|r| r.device_connects) >= 1);
    assert!(notified(&on_relay, "moved").await);
    let reopened = Connection::open(&phone_link).await.unwrap();
    assert_eq!(reopened.route(), Route::Relay);

    // The laptop leaves home: its stored link reaches the hub through the
    // new relay.
    let held = Away::hold(String::new()).await;
    let away = PairingLink {
        addr: held.addr.clone(),
        ..laptop_link
    };
    assert_eq!(Connection::open(&away).await.unwrap().route(), Route::Relay);

    // A device that was away during the move still has the old relay; the
    // user gives it the new one by hand, and the session is pinned as ever.
    let (events, mut tablet_seen) = mpsc::unbounded_channel();
    let away = Client::start(link("", &old, &tablet), Arc::new(Recorder(events)));
    timeout(WAIT, async {
        while !matches!(
            tablet_seen.recv().await,
            Some(Seen::Status(Status::Retrying(_)))
        ) {}
    })
    .await
    .unwrap();
    away.set_relay(Some(new.host.clone()));
    assert!(connected(&mut tablet_seen).await.is_none());
    assert!(notified(&away, "by hand").await);
}
