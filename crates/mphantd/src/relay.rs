//! The hub's link to a relay (`mphd relay <host>`), for devices that cannot
//! reach the hub's address. The hub keeps one WebSocket open to the relay,
//! proves there that it holds the certificate devices pin, and tells the
//! relay which devices to let through. Each device the relay admits becomes
//! a pipe on that socket, and the hub serves it exactly as it serves a TCP
//! connection: the same TLS, the same secret check, the same rights.
//!
//! The relay is trusted with availability only; see `docs/relay.md`.

use std::collections::HashMap;
use std::convert::Infallible;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow, bail};
use futures_util::stream::SplitStream;
use futures_util::{SinkExt, StreamExt};
use mphant_client::pipe::{self, End, Out};
use mphant_client::relay::{DEAD, DialError, Outer, PING, dial};
use mphant_protocol::hex;
use mphant_protocol::relay::{self as wire, Control};
use serde::{Deserialize, Serialize};
use tokio::sync::{Semaphore, mpsc};
use tokio::task::JoinHandle;
use tokio::time::{Instant, interval, sleep, timeout};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;

use crate::{HANDSHAKE_TIMEOUT, Hub, MAX_CONNECTIONS, devices, store};

/// At most half the hub's connections come through the relay, so a relay
/// that fills its pipes cannot lock out devices on the direct path.
const MAX_RELAYED: usize = MAX_CONNECTIONS / 2;
/// The most devices a relay is told to admit.
const MAX_ADMITTED: usize = 32;
const FIRST_RETRY: Duration = Duration::from_secs(1);
const SLOWEST_RETRY: Duration = Duration::from_secs(30);
/// How often `relay.toml` is looked at for a change.
const WATCH: Duration = Duration::from_secs(1);
/// How long the link to a relay the hub moved away from stays up, so that
/// devices connected through it hear the new relay before it goes.
const MOVE_GRACE: Duration = Duration::from_secs(3);

#[derive(Serialize, Deserialize)]
struct Settings {
    host: String,
}

fn config_path(home: &Path) -> PathBuf {
    home.join("relay.toml")
}

fn state_path(home: &Path) -> PathBuf {
    home.join("relay-state")
}

/// The relay this hub uses, if any.
pub fn configured(home: &Path) -> Result<Option<String>> {
    let path = config_path(home);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
    };
    let settings: Settings =
        toml::from_str(&text).with_context(|| format!("{} is not valid", path.display()))?;
    // As stored by an older hub, a host may still name the default port.
    match wire::host(&settings.host) {
        Some(host) => Ok(Some(host)),
        None => bail!(
            "{}: `{}` is not a relay host",
            path.display(),
            settings.host
        ),
    }
}

/// Makes the hub use the relay at `host`, or none, and returns the host as
/// stored. A running hub follows within a second.
pub fn configure(home: &Path, host: Option<&str>) -> Result<Option<String>> {
    let path = config_path(home);
    match host {
        Some(typed) => {
            let host = wire::host(typed).with_context(|| {
                format!("`{typed}` is not a relay host; give a host name with an optional port")
            })?;
            let text = toml::to_string(&Settings { host: host.clone() })?;
            store::write_private(&path, text.as_bytes())?;
            Ok(Some(host))
        }
        None => match fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(e).with_context(|| format!("cannot remove {}", path.display()))
            }
            _ => Ok(None),
        },
    }
}

/// What the running hub last said about its link to the relay: whether it
/// is registered, since when, and why not.
pub fn state(home: &Path) -> Option<State> {
    let text = fs::read_to_string(state_path(home)).ok()?;
    let mut parts = text.splitn(4, '\t');
    let host = parts.next()?.to_owned();
    let registered = parts.next()? == "registered";
    let since = parts.next()?.parse().ok()?;
    let reason = parts.next().map(str::to_owned);
    Some(State {
        host,
        registered,
        since: UNIX_EPOCH + Duration::from_secs(since),
        reason,
    })
}

pub struct State {
    pub host: String,
    pub registered: bool,
    pub since: SystemTime,
    pub reason: Option<String>,
}

fn report(home: &Path, host: &str, outcome: Result<(), &str>) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let text = match outcome {
        Ok(()) => format!("{host}\tregistered\t{now}"),
        Err(reason) => format!("{host}\twaiting\t{now}\t{}", reason.replace('\n', " ")),
    };
    if let Err(e) = store::write_private(&state_path(home), text.as_bytes()) {
        eprintln!("mphd: {e:#}");
    }
}

/// `wait` give or take a fifth, so that hubs cut off together do not all
/// come back in the same second.
fn jittered(wait: Duration) -> Duration {
    let mut random = [0u8; 2];
    let _ = getrandom::fill(&mut random);
    let spread = f64::from(u16::from_be_bytes(random)) / f64::from(u16::MAX);
    wait.mul_f64(0.8 + 0.4 * spread)
}

/// The next control message from the relay.
async fn control(source: &mut SplitStream<Outer>) -> Result<Control> {
    loop {
        match source.next().await {
            Some(Ok(Message::Text(text))) => match serde_json::from_str(&text) {
                Ok(Control::Unknown) | Err(_) => {}
                Ok(control) => return Ok(control),
            },
            Some(Ok(Message::Close(frame))) => {
                return Err(match frame {
                    Some(f) if f.code == CloseCode::from(wire::close::UNREGISTERED) => {
                        anyhow!("the relay refused the registration")
                    }
                    Some(f) => anyhow!("the relay closed the connection ({})", u16::from(f.code)),
                    None => anyhow!("the relay closed the connection"),
                });
            }
            Some(Ok(_)) => {}
            Some(Err(e)) => return Err(e.into()),
            None => bail!("the relay closed the connection"),
        }
    }
}

impl Hub {
    /// Keeps the link to the relay in `relay.toml` up, and follows changes
    /// to that file.
    pub(crate) async fn follow_relay(self: Arc<Self>, connections: Arc<Semaphore>) {
        let home = self.config.home.clone();
        let modified = || {
            fs::metadata(config_path(&home))
                .and_then(|m| m.modified())
                .ok()
        };
        let mut seen = modified();
        let mut link: Option<JoinHandle<()>> = None;
        let mut first = true;
        loop {
            let now = modified();
            if first || now != seen {
                first = false;
                seen = now;
                let host = match configured(&home) {
                    Ok(host) => host,
                    Err(e) => {
                        eprintln!("mphd: {e:#}");
                        None
                    }
                };
                // Devices hear a new relay first, through the old one too,
                // which stays up a little longer for that. Two links to the
                // same relay would take the registration from each other.
                let moved = self.relay.send_if_modified(|relay| {
                    let changed = *relay != host;
                    relay.clone_from(&host);
                    changed
                });
                if let Some(running) = link.take() {
                    if moved {
                        tokio::spawn(async move {
                            sleep(MOVE_GRACE).await;
                            running.abort();
                        });
                    } else {
                        running.abort();
                    }
                }
                match host {
                    Some(host) => {
                        let hub = self.clone();
                        let connections = connections.clone();
                        link = Some(tokio::spawn(async move {
                            hub.relay_link(host, connections).await;
                        }));
                    }
                    None => {
                        let _ = fs::remove_file(state_path(&home));
                    }
                }
            }
            sleep(WATCH).await;
        }
    }

    /// Stays registered at the relay `host`, reconnecting after 1 s,
    /// doubling to 30 s.
    async fn relay_link(self: Arc<Self>, host: String, connections: Arc<Semaphore>) {
        let relayed = Arc::new(Semaphore::new(MAX_RELAYED));
        let mut retry = FIRST_RETRY;
        loop {
            let mut registered = false;
            let Err(e) = self
                .relay_session(&host, &connections, &relayed, &mut registered)
                .await;
            let reason = format!("{e:#}");
            eprintln!("mphd: relay {host}: {reason}");
            report(&self.config.home, &host, Err(&reason));
            if registered {
                retry = FIRST_RETRY;
            }
            sleep(jittered(retry)).await;
            retry = (retry * 2).min(SLOWEST_RETRY);
        }
    }

    /// The verifiers of the devices the relay may let through. Bots connect
    /// over loopback and are left out.
    fn admitted(&self) -> Result<Vec<String>> {
        let devices = devices::list(&self.config.home)?;
        let admitted: Vec<String> = devices
            .iter()
            .filter(|d| !d.name.starts_with("bot:"))
            .filter_map(|d| <[u8; 32]>::try_from(hex::decode(&d.token_sha256)?).ok())
            .map(|digest| wire::encode(&wire::verifier(&wire::admission(&digest))))
            .collect();
        if admitted.len() > MAX_ADMITTED {
            eprintln!(
                "mphd: only the first {MAX_ADMITTED} of {} devices can use the relay",
                admitted.len()
            );
        }
        Ok(admitted.into_iter().take(MAX_ADMITTED).collect())
    }

    /// One connection to the relay: registration, then pipes until it
    /// ends.
    async fn relay_session(
        self: &Arc<Self>,
        host: &str,
        connections: &Arc<Semaphore>,
        relayed: &Arc<Semaphore>,
        registered: &mut bool,
    ) -> Result<Infallible> {
        let url = wire::url(host, &format!("hub/{}", hex::encode(&self.fingerprint)));
        let socket = timeout(HANDSHAKE_TIMEOUT, dial(&url, None))
            .await
            .context("the relay did not answer")?
            .map_err(|e| match e {
                DialError::Refused(403) => anyhow!(
                    "the relay does not serve this hub; a relay you deployed yourself must list `mphd relay id` in HUBS"
                ),
                e => anyhow!("{e}"),
            })?;
        let (mut sink, mut source) = socket.split();

        let Control::Challenge { nonce, .. } = timeout(HANDSHAKE_TIMEOUT, control(&mut source))
            .await
            .context("the relay sent no challenge")??
        else {
            bail!("the relay did not start with a challenge");
        };
        let nonce = wire::decode(&nonce)
            .filter(|nonce| nonce.len() == 32)
            .context("the relay's challenge is malformed")?;
        let signature = self
            .identity
            .sign(&wire::registration(host, &self.fingerprint, &nonce))?;
        let mut paired = self.paired.subscribe();
        paired.borrow_and_update();
        let register = Control::Register {
            v: wire::VERSION,
            cert: wire::encode(self.identity.certificate()),
            sig: wire::encode(&signature),
            admit: self.admitted()?,
        };
        sink.send(Message::text(serde_json::to_string(&register)?))
            .await?;
        let Control::Registered { limits } = timeout(HANDSHAKE_TIMEOUT, control(&mut source))
            .await
            .context("the relay did not confirm the registration")??
        else {
            bail!("the relay did not confirm the registration");
        };
        *registered = true;
        report(&self.config.home, host, Ok(()));
        eprintln!("mphd: registered at relay {host}");

        let (out, mut frames) = mpsc::unbounded_channel();
        let mut ends: HashMap<u32, End> = HashMap::new();
        let mut ping = interval(PING);
        ping.tick().await;
        let mut heard = Instant::now();
        let close = |c: u32| Message::text(format!(r#"{{"t":"close","c":{c}}}"#));
        loop {
            tokio::select! {
                message = source.next() => {
                    let message = match message {
                        Some(Ok(message)) => message,
                        Some(Err(e)) => return Err(e.into()),
                        None => bail!("the relay closed the connection"),
                    };
                    heard = Instant::now();
                    match message {
                        Message::Text(text) => match serde_json::from_str(&text) {
                            Ok(Control::Open { c }) => {
                                if !self.open_relayed(c, host, &limits, &out, &mut ends, connections, relayed) {
                                    sink.send(close(c)).await?;
                                }
                            }
                            Ok(Control::Close { c }) => {
                                ends.remove(&c);
                            }
                            _ => {}
                        },
                        Message::Binary(frame) if frame.len() > 4 => {
                            let c = u32::from_be_bytes(frame[..4].try_into().expect("four bytes"));
                            if let Some(end) = ends.get_mut(&c)
                                && end.frame(frame.slice(4..)).is_err()
                            {
                                // More than it was given room for.
                                ends.remove(&c);
                                sink.send(close(c)).await?;
                            }
                        }
                        Message::Close(frame) => {
                            let code = frame.map(|f| u16::from(f.code));
                            if code == Some(wire::close::REPLACED) {
                                bail!("another registration of this hub took over at the relay");
                            }
                            bail!("the relay closed the connection");
                        }
                        _ => {}
                    }
                }
                Some((c, item)) = frames.recv() => match item {
                    Out::Frame(frame) if ends.contains_key(&c) => {
                        let bytes = frame.len();
                        sink.send(Message::binary(frame)).await?;
                        if let Some(end) = ends.get_mut(&c) {
                            end.sent(bytes);
                        }
                    }
                    Out::Credit(grant, frame) => {
                        if let Some(end) = ends.get_mut(&c) {
                            end.granted(grant);
                            sink.send(Message::binary(frame)).await?;
                        }
                    }
                    Out::Close => {
                        if ends.remove(&c).is_some() {
                            sink.send(close(c)).await?;
                        }
                    }
                    Out::Frame(_) => {}
                },
                Ok(()) = paired.changed() => {
                    // Revoked devices' pipes are closed by the hub itself;
                    // the relay is told so it turns them away early.
                    let admit = Control::Admit { set: self.admitted()? };
                    sink.send(Message::text(serde_json::to_string(&admit)?)).await?;
                }
                _ = ping.tick() => {
                    if heard.elapsed() > DEAD {
                        bail!("the relay stopped answering");
                    }
                    sink.send(Message::Ping(Default::default())).await?;
                }
            }
        }
    }

    /// Serves the device the relay admitted as connection `c`, if there is
    /// room for it.
    #[allow(clippy::too_many_arguments)]
    fn open_relayed(
        self: &Arc<Self>,
        c: u32,
        host: &str,
        limits: &wire::Limits,
        out: &pipe::Outbox,
        ends: &mut HashMap<u32, End>,
        connections: &Arc<Semaphore>,
        relayed: &Arc<Semaphore>,
    ) -> bool {
        let (Ok(relayed), Ok(connection)) = (
            relayed.clone().try_acquire_owned(),
            connections.clone().try_acquire_owned(),
        ) else {
            eprintln!("mphd: too many connections; refusing one through relay {host}");
            return false;
        };
        let (mut pipe, end) = pipe::pipe(c, true, out.clone());
        // Under the relay's limit, so a large transfer goes at the relay's
        // rate instead of ending the pipe. A tenth is left for the frames
        // the network bunches together on the way.
        if let Some(budget) = limits.budget() {
            pipe.pace(budget - budget / 10, limits.period());
        }
        ends.insert(c, end);
        let hub = self.clone();
        let peer = format!("relay {host}");
        tokio::spawn(async move {
            let _permits = (relayed, connection);
            if let Err(e) = hub.serve(pipe, &peer).await {
                eprintln!("mphd: {peer}: {e:#}");
            }
        });
        true
    }
}
