//! The hub's link to a relay (`mphd relay <host>`), for devices that cannot
//! reach the hub's address. The hub keeps one WebSocket open to the relay,
//! proves there that it holds the certificate devices pin, and tells the
//! relay which devices to let through. Each device the relay admits becomes
//! a pipe on that socket, and the hub serves it exactly as it serves a TCP
//! connection: the same TLS, the same secret check, the same rights.
//!
//! The relay is trusted with availability only; see `docs/relay.md`.
//!
//! One exception, off by default and only for a relay the owner deployed
//! themselves: `mphd relay mcp on` lets that relay serve the hub's remote
//! MCP endpoint (`docs/remote-mcp.md`). The relay terminates the client's
//! TLS and passes each request on as a control message on the same socket;
//! the hub answers it as the loopback server does (`mcp::exchange`), OAuth
//! included, for the relay's public URL. Device pipes are not involved and
//! stay pinned TLS.

use std::collections::HashMap;
use std::convert::Infallible;
use std::fs;
use std::future::pending;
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
use tokio::sync::{Semaphore, mpsc, watch};
use tokio::task::{AbortHandle, JoinHandle};
use tokio::time::{Instant, interval, sleep, timeout};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;

use crate::oauth_server::Site;
use crate::{HANDSHAKE_TIMEOUT, Hub, MAX_CONNECTIONS, devices, mcp, store};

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
    /// Remote MCP through this relay (`mphd relay mcp on`). It belongs to
    /// the host it was turned on for: pointing the hub at another relay
    /// turns it off.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    mcp: bool,
}

fn config_path(home: &Path) -> PathBuf {
    home.join("relay.toml")
}

fn state_path(home: &Path) -> PathBuf {
    home.join("relay-state")
}

fn settings(home: &Path) -> Result<Option<Settings>> {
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
        Some(host) => Ok(Some(Settings { host, ..settings })),
        None => bail!(
            "{}: `{}` is not a relay host",
            path.display(),
            settings.host
        ),
    }
}

fn save(home: &Path, settings: &Settings) -> Result<()> {
    let text = toml::to_string(settings)?;
    store::write_private(&config_path(home), text.as_bytes())
}

/// The relay this hub uses, if any.
pub fn configured(home: &Path) -> Result<Option<String>> {
    Ok(settings(home)?.map(|settings| settings.host))
}

/// Whether remote MCP through the relay is on (`mphd relay mcp on`).
pub fn mcp_on(home: &Path) -> Result<bool> {
    Ok(settings(home)?.is_some_and(|settings| settings.mcp))
}

/// Turns remote MCP through the relay on or off. On only for a relay the
/// owner deployed: the running hub must be registered there, and the relay
/// must have said at registration that it carries MCP for this hub, which
/// a relay does only when deployed as its owner's own (`SELF_DEPLOYED`)
/// with the hub in its `HUBS`. A running hub follows within a second.
pub fn set_mcp(home: &Path, on: bool) -> Result<()> {
    let Some(mut settings) = settings(home)? else {
        if !on {
            return Ok(());
        }
        bail!(
            "the hub uses no relay. Remote MCP goes only through a relay you deployed yourself: \
             deploy one (relay/README.md), then `mphd relay <host>`"
        );
    };
    if on {
        let host = &settings.host;
        match state(home) {
            Some(state) if state.host == *host && state.registered && state.mcp => {}
            Some(state) if state.host == *host && state.registered => bail!(
                "{host} does not say it is a relay you deployed yourself, so MCP stays off: the \
                 relay that carries MCP reads its requests and answers, and only your own may. \
                 Deploy your own with relay/deploy.sh, which marks it SELF_DEPLOYED with this hub \
                 in HUBS, and point the hub at it with `mphd relay <host>`; a relay of your own \
                 from before remote MCP needs deploying again"
            ),
            _ => bail!(
                "the hub is not registered at {host}; is it running? (`mphd relay status`) MCP \
                 can be turned on once the relay has said, at registration, that it is your own"
            ),
        }
    }
    settings.mcp = on;
    save(home, &settings)
}

/// Makes the hub use the relay at `host`, or none, and returns the host as
/// stored. A running hub follows within a second. Remote MCP stays on only
/// if the host is the one it was on for.
pub fn configure(home: &Path, host: Option<&str>) -> Result<Option<String>> {
    let path = config_path(home);
    match host {
        Some(typed) => {
            let host = wire::host(typed).with_context(|| {
                format!("`{typed}` is not a relay host; give a host name with an optional port")
            })?;
            let mcp = settings(home)
                .ok()
                .flatten()
                .is_some_and(|old| old.host == host && old.mcp);
            save(
                home,
                &Settings {
                    host: host.clone(),
                    mcp,
                },
            )?;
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
/// is registered, since when, why not, and whether the relay carries MCP.
pub fn state(home: &Path) -> Option<State> {
    let text = fs::read_to_string(state_path(home)).ok()?;
    let mut parts = text.splitn(4, '\t');
    let host = parts.next()?.to_owned();
    let registered = parts.next()? == "registered";
    let since = parts.next()?.parse().ok()?;
    let last = parts.next().map(str::to_owned);
    let (reason, mcp) = match registered {
        true => (None, last.as_deref() == Some("mcp")),
        false => (last, false),
    };
    Some(State {
        host,
        registered,
        since: UNIX_EPOCH + Duration::from_secs(since),
        reason,
        mcp,
    })
}

pub struct State {
    pub host: String,
    pub registered: bool,
    pub since: SystemTime,
    pub reason: Option<String>,
    /// The relay said at registration that it carries remote MCP for this
    /// hub, being its owner's own.
    pub mcp: bool,
}

/// Registered, and whether the relay offered MCP; or why not.
fn report(home: &Path, host: &str, outcome: Result<bool, &str>) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let text = match outcome {
        Ok(true) => format!("{host}\tregistered\t{now}\tmcp"),
        Ok(false) => format!("{host}\tregistered\t{now}"),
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
        // Whether `relay.toml` turns remote MCP on; the link tells the
        // relay without starting over.
        let mcp = watch::Sender::new(false);
        loop {
            let now = modified();
            if first || now != seen {
                seen = now;
                let settings = match settings(&home) {
                    Ok(settings) => settings,
                    Err(e) => {
                        eprintln!("mphd: {e:#}");
                        None
                    }
                };
                let host = settings.as_ref().map(|s| s.host.clone());
                let on = settings.as_ref().is_some_and(|s| s.mcp);
                let switched = mcp.send_if_modified(|current| {
                    let changed = *current != on;
                    *current = on;
                    changed
                });
                if !first && switched && link.is_some() && *self.relay.borrow() == host {
                    sleep(WATCH).await;
                    continue;
                }
                first = false;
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
                        let mcp = mcp.subscribe();
                        link = Some(tokio::spawn(async move {
                            hub.relay_link(host, connections, mcp).await;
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
    /// doubling to 30 s. `mcp` says whether remote MCP is on.
    async fn relay_link(
        self: Arc<Self>,
        host: String,
        connections: Arc<Semaphore>,
        mut mcp: watch::Receiver<bool>,
    ) {
        let relayed = Arc::new(Semaphore::new(MAX_RELAYED));
        // OAuth for the public URL, a resource of its own: tokens issued
        // through another relay, or on loopback, are refused here. Kept
        // across reconnections, with the sign-ins under way.
        let site = match Site::new(&wire::mcp_url(&host, &hex::encode(&self.fingerprint))) {
            Ok(site) => Some(Arc::new(site)),
            Err(e) => {
                eprintln!("mphd: MCP OAuth through relay {host}: {e:#}");
                None
            }
        };
        let mut retry = FIRST_RETRY;
        loop {
            let mut registered = false;
            let Err(e) = self
                .relay_session(
                    &host,
                    &connections,
                    &relayed,
                    site.as_ref(),
                    &mut mcp,
                    &mut registered,
                )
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
        site: Option<&Arc<Site>>,
        mcp: &mut watch::Receiver<bool>,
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
        let Control::Registered {
            limits,
            mcp: offered,
        } = timeout(HANDSHAKE_TIMEOUT, control(&mut source))
            .await
            .context("the relay did not confirm the registration")??
        else {
            bail!("the relay did not confirm the registration");
        };
        *registered = true;
        report(&self.config.home, host, Ok(offered));
        eprintln!("mphd: registered at relay {host}");

        let (out, mut frames) = mpsc::unbounded_channel();
        let mut ends: HashMap<u32, End> = HashMap::new();
        let mut ping = interval(PING);
        ping.tick().await;
        let mut heard = Instant::now();
        let close = |c: u32| Message::text(format!(r#"{{"t":"close","c":{c}}}"#));
        let say = |control: &Control| serde_json::to_string(control).map(Message::text);

        // Remote MCP: what the relay was told, and the requests it passed
        // on that are still being answered.
        let mcp_url = wire::mcp_url(host, &hex::encode(&self.fingerprint));
        let mut mcp_told = false;
        let mut requests = Requests::default();
        let (mcp_out, mut mcp_replies) = mpsc::unbounded_channel();
        // The relay passes OAuth's routes on only to a hub that says it
        // tells them apart.
        let oauth = site.is_some();
        let wanted = *mcp.borrow_and_update();
        if wanted && offered {
            sink.send(say(&Control::Mcp { on: true, oauth })?).await?;
            mcp_told = true;
            eprintln!("mphd: MCP for remote agents at {mcp_url}");
        } else if wanted {
            eprintln!(
                "mphd: relay {host} does not carry MCP for this hub (not marked as yours, or too old); MCP stays off"
            );
        }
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
                            Ok(Control::McpRequest { r, method, headers, body, path, query }) => {
                                // Only while on, whatever the relay thinks.
                                let refusal = if !mcp_told {
                                    Some(("403 Forbidden", "MCP is off for this hub"))
                                } else if requests.0.len() >= mcp::MAX_CONNECTIONS {
                                    Some(("503 Service Unavailable", "too many MCP requests at once"))
                                } else {
                                    None
                                };
                                if let Some((status, why)) = refusal {
                                    eprintln!("mphd: MCP request through relay {host} refused: {why}");
                                    let reply = mcp::Reply::Whole { status, headers: Vec::new(), body: None };
                                    for message in mcp::relayed(r, reply) {
                                        sink.send(say(&message)?).await?;
                                    }
                                    sink.send(say(&Control::McpEnd { r })?).await?;
                                    continue;
                                }
                                let request = mcp::Request::relayed(method, path, query, headers, body);
                                let task = tokio::spawn(self.clone().relayed_mcp(r, request, site.cloned(), mcp_out.clone()));
                                requests.0.insert(r, task.abort_handle());
                            }
                            Ok(Control::McpCancel { r }) => {
                                if let Some(task) = requests.0.remove(&r) {
                                    task.abort();
                                    eprintln!("mphd: MCP client went away; its call is dropped");
                                }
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
                Some(message) = mcp_replies.recv() => {
                    if let Control::McpEnd { r } = &message {
                        requests.0.remove(r);
                    }
                    sink.send(say(&message)?).await?;
                }
                Ok(()) = mcp.changed() => {
                    let on = *mcp.borrow_and_update() && offered;
                    if on != mcp_told {
                        sink.send(say(&Control::Mcp { on, oauth: on && oauth })?).await?;
                        mcp_told = on;
                        if on {
                            eprintln!("mphd: MCP for remote agents at {mcp_url}");
                        } else {
                            eprintln!("mphd: MCP through relay {host} is off");
                            // Only while on: what is still running stops.
                            for (r, task) in requests.0.drain() {
                                task.abort();
                                sink.send(say(&Control::McpEnd { r })?).await?;
                            }
                        }
                    }
                }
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

    /// Answers MCP request `r`, which the relay passed on, as the loopback
    /// server answers its own, with OAuth served for `site`, through `out`
    /// to the relay.
    async fn relayed_mcp(
        self: Arc<Self>,
        r: u32,
        request: mcp::Request,
        site: Option<Arc<Site>>,
        out: mpsc::UnboundedSender<Control>,
    ) {
        let (replies, mut answers) = mpsc::unbounded_channel();
        let forward = async {
            while let Some(reply) = answers.recv().await {
                for message in mcp::relayed(r, reply) {
                    let _ = out.send(message);
                }
            }
        };
        // The relay says when the client goes away, and the request is
        // then dropped from outside.
        let answer = mcp::exchange(
            &self,
            request,
            mcp::Via::Relay,
            site.as_ref(),
            replies,
            pending(),
        );
        tokio::join!(answer, forward);
        let _ = out.send(Control::McpEnd { r });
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

/// The MCP requests a relay passed on that are still being answered. They
/// end with the link: nobody is left to answer.
#[derive(Default)]
struct Requests(HashMap<u32, AbortHandle>);

impl Drop for Requests {
    fn drop(&mut self) {
        for task in self.0.values() {
            task.abort();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Home(PathBuf);

    impl Home {
        fn new(test: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("mphd-relay-{test}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn mcp_is_off_by_default_kept_once_on_and_belongs_to_its_relay() {
        let home = Home::new("mcp");
        assert!(!mcp_on(&home.0).unwrap());
        configure(&home.0, Some("relay.example")).unwrap();
        assert!(!mcp_on(&home.0).unwrap());

        report(&home.0, "relay.example", Ok(true));
        set_mcp(&home.0, true).unwrap();
        assert!(mcp_on(&home.0).unwrap());
        assert_eq!(
            configured(&home.0).unwrap().as_deref(),
            Some("relay.example")
        );
        // The same relay again keeps it; another turns it off.
        configure(&home.0, Some("Relay.Example:443")).unwrap();
        assert!(mcp_on(&home.0).unwrap());
        configure(&home.0, Some("other.example")).unwrap();
        assert!(!mcp_on(&home.0).unwrap());

        configure(&home.0, Some("relay.example")).unwrap();
        set_mcp(&home.0, true).unwrap();
        set_mcp(&home.0, false).unwrap();
        assert!(!mcp_on(&home.0).unwrap());
        configure(&home.0, None).unwrap();
        assert!(!mcp_on(&home.0).unwrap());
        set_mcp(&home.0, false).unwrap();
    }

    #[test]
    fn mcp_is_refused_unless_the_relay_said_it_is_the_owners() {
        let home = Home::new("mcpnot");
        let refused = |home: &Path| format!("{:#}", set_mcp(home, true).unwrap_err());
        assert!(refused(&home.0).contains("uses no relay"));

        configure(&home.0, Some("relay.example")).unwrap();
        assert!(refused(&home.0).contains("not registered"));
        report(&home.0, "relay.example", Err("the relay did not answer"));
        assert!(refused(&home.0).contains("not registered"));
        // Registered at another relay than the one now set.
        report(&home.0, "old.example", Ok(true));
        assert!(refused(&home.0).contains("not registered"));
        report(&home.0, "relay.example", Ok(false));
        assert!(refused(&home.0).contains("does not say it is a relay you deployed yourself"));
        assert!(!mcp_on(&home.0).unwrap());

        let state = state(&home.0).unwrap();
        assert!(state.registered && !state.mcp && state.reason.is_none());
        report(&home.0, "relay.example", Err("gone"));
        let state = super::state(&home.0).unwrap();
        assert_eq!(
            (state.registered, state.mcp, state.reason.as_deref()),
            (false, false, Some("gone"))
        );
    }
}
