//! Machines on the same network: finding those that are visible, and asking
//! one to let this device in ([`mphant_protocol::ask`]).

use std::collections::BTreeMap;
use std::fmt;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use mdns_sd::{IfKind, Receiver, ResolvedService, ScopedIp, ServiceDaemon, ServiceEvent};
use mphant_protocol::ask::{
    self, Asked, Ends, MAX_MESSAGE, SERVICE, SESSION_LABEL, TXT_KEY, TXT_NAME, TXT_PORT6,
    TXT_VERSION, shown_name,
};
use mphant_protocol::login::Invitation;
use mphant_protocol::{DeviceKind, Introduced, hex};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::time::timeout;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;

use crate::introduce::from_a_machine;
use crate::peer::Stream;
use crate::{Client, Device, Enrolled, Error, LinkFrom, Pinned};

/// How long the other machine may take for everything that needs no person.
const HANDSHAKE: Duration = Duration::from_secs(10);
/// The most machines listed: a network has no more, only somebody who
/// pretends so.
const MAX_FOUND: usize = 200;
/// Added to the time its user has, so that it is the one to say that the
/// time is over.
const GRACE: Duration = Duration::from_secs(5);

/// A visible machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// Its peer key: what tells it from others, also from one of the same
    /// name.
    pub id: [u8; 32],
    /// What it calls itself, on one line. Nothing proves it.
    pub name: String,
    /// Miniphant's version there.
    pub version: String,
    /// Where it can be reached on this network.
    pub addrs: Vec<SocketAddr>,
}

/// Called from a background task; implementations must not block.
pub trait NearbyListener: Send + Sync + 'static {
    /// The machines that are visible now, by name: this one too, when its
    /// hub is visible ([`crate::Observer::visible`] says its key).
    fn changed(&self, machines: Vec<Found>);
}

/// The network interfaces machines are looked for, or announced, on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Reach {
    /// Every one that reaches other machines.
    #[default]
    Network,
    /// This machine only, on a port of one's own instead of mDNS's: for
    /// tests, which no other program hears.
    Machine { port: u16 },
}

impl Reach {
    /// Something that speaks mDNS there. It has a thread of its own, until
    /// it is shut down.
    pub fn daemon(self) -> mdns_sd::Result<ServiceDaemon> {
        match self {
            Self::Network => {
                let daemon = ServiceDaemon::new()?;
                daemon.disable_interface(vec![IfKind::LoopbackV4, IfKind::LoopbackV6])?;
                Ok(daemon)
            }
            Self::Machine { port } => {
                let daemon = ServiceDaemon::new_with_port(port)?;
                daemon.disable_interface(IfKind::All)?;
                daemon.enable_interface(IfKind::LoopbackV4)?;
                Ok(daemon)
            }
        }
    }
}

/// Looks for visible machines until dropped.
pub struct Nearby {
    daemon: ServiceDaemon,
}

impl Nearby {
    /// Starts looking. Must be called inside a Tokio runtime. On macOS the
    /// first look makes the system ask whether the app may use the local
    /// network; without that nothing is ever found, and no error says so.
    pub fn look(listener: Arc<dyn NearbyListener>) -> Result<Self, String> {
        Self::look_on(Reach::Network, listener)
    }

    pub fn look_on(reach: Reach, listener: Arc<dyn NearbyListener>) -> Result<Self, String> {
        let start = || {
            let daemon = reach.daemon()?;
            let events = daemon.browse(SERVICE)?;
            Ok((daemon, events))
        };
        let (daemon, events) =
            start().map_err(|e: mdns_sd::Error| format!("cannot look for machines nearby: {e}"))?;
        tokio::spawn(listen(events, listener));
        Ok(Self { daemon })
    }
}

impl Drop for Nearby {
    fn drop(&mut self) {
        let _ = self.daemon.shutdown();
    }
}

/// Ends when the daemon does.
async fn listen(events: Receiver<ServiceEvent>, listener: Arc<dyn NearbyListener>) {
    let mut found: BTreeMap<String, Found> = BTreeMap::new();
    while let Ok(event) = events.recv_async().await {
        let changed = match event {
            ServiceEvent::ServiceResolved(service) => match read(&service) {
                Some(_) if found.len() >= MAX_FOUND && !found.contains_key(&service.fullname) => {
                    false
                }
                Some(machine) => {
                    found.insert(service.fullname.clone(), machine.clone()) != Some(machine)
                }
                None => found.remove(&service.fullname).is_some(),
            },
            ServiceEvent::ServiceRemoved(_, name) => found.remove(&name).is_some(),
            _ => false,
        };
        if changed {
            let mut machines: Vec<Found> = found.values().cloned().collect();
            machines.sort_by(|a, b| (&a.name, a.id).cmp(&(&b.name, b.id)));
            listener.changed(machines);
        }
    }
}

/// What a machine announced, unless it is not one of ours.
fn read(service: &ResolvedService) -> Option<Found> {
    let text = |key| service.get_property_val_str(key);
    let port6 = text(TXT_PORT6).and_then(|port| port.parse().ok());
    let mut addrs: Vec<SocketAddr> = service
        .addresses
        .iter()
        .filter_map(|ip| match ip {
            ScopedIp::V4(ip) => Some(SocketAddr::new(IpAddr::V4(*ip.addr()), service.port)),
            ScopedIp::V6(ip) => {
                let scope = ip.scope_id().index;
                let mut addr = std::net::SocketAddrV6::new(*ip.addr(), port6?, 0, 0);
                if ip.addr().is_unicast_link_local() {
                    addr.set_scope_id(scope);
                }
                Some(addr.into())
            }
            _ => None,
        })
        .collect();
    addrs.sort();
    Some(Found {
        id: hex::decode(text(TXT_KEY)?)?.try_into().ok()?,
        name: shown_name(text(TXT_NAME)?)?,
        version: text(TXT_VERSION).and_then(shown_name).unwrap_or_default(),
        addrs,
    })
}

/// Why a machine did not let this one in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AskError {
    /// It does not answer, or is not visible any more.
    Unreachable(String),
    /// Another machine is asking it.
    Busy,
    /// Its user said no, now or a short while ago.
    Refused,
    /// Nobody answered there.
    TimedOut,
    /// What it sent does not fit together: somebody is in between, or it is
    /// no Miniphant.
    Untrusted,
}

impl fmt::Display for AskError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable(e) => write!(f, "cannot reach that machine: {e}"),
            Self::Busy => f.write_str("another machine is asking there, or several did lately; try again in a few minutes"),
            Self::Refused => f.write_str("that machine refused"),
            Self::TimedOut => f.write_str("nobody answered on that machine"),
            Self::Untrusted => {
                f.write_str("that machine did not answer as Miniphant does; do not trust it")
            }
        }
    }
}

impl std::error::Error for AskError {}

impl From<io::Error> for AskError {
    fn from(error: io::Error) -> Self {
        let tls = error
            .get_ref()
            .is_some_and(|inner| inner.is::<rustls::Error>());
        if tls || error.kind() == io::ErrorKind::InvalidData {
            Self::Untrusted
        } else {
            Self::Unreachable(error.to_string())
        }
    }
}

/// Asks a visible machine to let this device in, as `name`. `both` says that
/// this computer has a hub, which can let that machine in too. Comes back
/// once both show the digits.
pub async fn ask(
    device: &Arc<Device>,
    machine: &Found,
    name: String,
    kind: DeviceKind,
    both: bool,
) -> Result<Asking, AskError> {
    let connect = device.connect(machine.id, &machine.addrs, ask::ALPN);
    let stream = timeout(HANDSHAKE, connect)
        .await
        .map_err(|_| silent())?
        .map_err(unreached)?;
    let talk = Talk::start(stream, device.id(), machine.id, name.clone(), kind, both).await?;
    Ok(Asking {
        talk,
        allowed: None,
        device: device.clone(),
        machine: machine.id,
        name,
        kind,
    })
}

fn silent() -> AskError {
    AskError::Unreachable("it did not answer in time".into())
}

fn unreached(error: Error) -> AskError {
    AskError::Unreachable(match error {
        Error::Unreachable(e) => e,
        other => other.to_string(),
    })
}

/// A request to be let in, under way. Dropped, it is withdrawn.
pub struct Asking {
    talk: Talk<Stream>,
    allowed: Option<Allowed>,
    device: Arc<Device>,
    machine: [u8; 32],
    name: String,
    kind: DeviceKind,
}

/// What came of asking.
pub struct LetIn {
    /// This device's way to the other machine.
    pub enrolled: Enrolled,
    /// When both users chose both ways: whether the other machine was given
    /// its way to this one, or why not.
    pub back: Option<Result<(), String>>,
}

impl Asking {
    /// The six digits both machines show, to be shown in two groups of three.
    pub fn digits(&self) -> &str {
        &self.talk.digits
    }

    /// Waits for what the other machine's user says; whether they want to be
    /// let in here too, for the app to say so and ask. Nothing is kept or
    /// given yet.
    pub async fn answered(&mut self) -> Result<bool, AskError> {
        let allowed = self.talk.answered().await?;
        let both = allowed.both;
        self.allowed = Some(allowed);
        Ok(both)
    }

    /// The user of this machine says that the other one shows the same
    /// digits. Waits for the other's answer if it did not come yet, and then
    /// takes what it allowed. With `both` they also chose to let the other
    /// machine in here, through `own`, the connection to this computer's own
    /// hub. That counts only once [`answered`](Self::answered) said that the
    /// other wants it: no machine gets in here on its own word.
    pub async fn accept(mut self, own: Option<&Client>, both: bool) -> Result<LetIn, AskError> {
        let (allowed, both) = match self.allowed.take() {
            Some(allowed) => {
                let both = both && allowed.both;
                (allowed, both)
            }
            None => (self.talk.answered().await?, false),
        };
        let invitation = allowed.invitation(self.machine)?;
        let enrolled = self
            .device
            .enroll(&invitation, LinkFrom::Machine, &self.name, self.kind)
            .await
            .map_err(unreached)?;
        let back = match both {
            true => Some(self.give_back(own).await),
            false => None,
        };
        Ok(LetIn { enrolled, back })
    }

    async fn give_back(&mut self, own: Option<&Client>) -> Result<(), String> {
        let own = own.ok_or("this computer has no hub")?;
        let invited = own.invite_plain(true).await.map_err(|e| e.to_string())??;
        let back = Introduced {
            machine: self.name.clone(),
            link: invited.link,
        };
        self.talk.give_back(back).await.map_err(|e| e.to_string())
    }
}

/// The conversation of [`mphant_protocol::ask`], over any stream.
#[derive(Debug)]
pub struct Talk<S> {
    stream: TlsStream<S>,
    digits: String,
}

/// What the other machine's user allowed.
#[derive(Clone, PartialEq, Eq)]
pub struct Allowed {
    /// The invitation to enrol with. To be used only after the user of this
    /// machine said that the other one shows the same digits: until then
    /// anybody may have sent it.
    pub link: String,
    /// It wants to be let in here too: [`Talk::give_back`].
    pub both: bool,
}

impl Allowed {
    /// The invitation, which has to be one of the machine that was asked.
    fn invitation(&self, asked: [u8; 32]) -> Result<Invitation, AskError> {
        from_a_machine(&self.link)
            .filter(|invitation| invitation.peer == asked)
            .ok_or(AskError::Untrusted)
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> Talk<S> {
    /// Asks over `stream`, a stream with [`ask::ALPN`] to the machine with
    /// the key `asked` from the endpoint with the key `asking`. `both` says
    /// that this machine has a hub, which can let the other one in. Comes
    /// back once the other machine shows the digits.
    pub async fn start(
        stream: S,
        asking: [u8; 32],
        asked: [u8; 32],
        name: String,
        kind: DeviceKind,
        both: bool,
    ) -> Result<Self, AskError> {
        let handshake = async {
            let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
            let tls = ClientConfig::builder_with_provider(provider.clone())
                .with_protocol_versions(&[&rustls::version::TLS13])
                .map_err(io::Error::other)?
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(Unproven(Pinned {
                    fingerprint: [0; 32],
                    provider,
                })))
                .with_no_client_auth();
            let host = ServerName::try_from("mphantd").expect("static name is valid");
            let mut stream = TlsConnector::from(Arc::new(tls))
                .connect(host, stream)
                .await?;
            let session = stream
                .get_ref()
                .1
                .export_keying_material([0; 32], SESSION_LABEL, None)
                .map_err(io::Error::other)?;
            let ends = Ends {
                asking,
                asked,
                session,
            };
            send(&mut stream, &ask::Asking::Hello { name, kind, both }).await?;
            let Asked::Commitment { commitment } = answer(&mut stream).await? else {
                return Err(AskError::Untrusted);
            };
            let mut mine = [0; 32];
            getrandom::fill(&mut mine).map_err(io::Error::other)?;
            send(&mut stream, &ask::Asking::Nonce { nonce: mine }).await?;
            let Asked::Nonce { nonce: theirs } = answer(&mut stream).await? else {
                return Err(AskError::Untrusted);
            };
            if ends.commitment(&theirs) != commitment {
                return Err(AskError::Untrusted);
            }
            let digits = ends.digits(&mine, &theirs);
            Ok(Self { stream, digits })
        };
        timeout(HANDSHAKE, handshake).await.map_err(|_| silent())?
    }

    /// The six digits both machines show.
    pub fn digits(&self) -> &str {
        &self.digits
    }

    /// Waits for what the other machine's user says.
    pub async fn answered(&mut self) -> Result<Allowed, AskError> {
        match timeout(ask::PATIENCE + GRACE, answer(&mut self.stream)).await {
            Ok(Ok(Asked::Allowed { link, both })) => Ok(Allowed { link, both }),
            Ok(Ok(_)) => Err(AskError::Untrusted),
            Ok(Err(e)) => Err(e),
            Err(_) => Err(AskError::TimedOut),
        }
    }

    /// Gives the other machine an invitation to this one,
    /// when it allowed both ways and the user here chose that too.
    pub async fn give_back(&mut self, back: Introduced) -> Result<(), AskError> {
        let give = async {
            send(&mut self.stream, &ask::Asking::Back(back)).await?;
            match answer(&mut self.stream).await? {
                Asked::Taken => Ok(()),
                _ => Err(AskError::Untrusted),
            }
        };
        timeout(HANDSHAKE, give).await.map_err(|_| silent())?
    }
}

/// The asked machine's next message, its refusals as errors.
async fn answer(stream: &mut (impl AsyncRead + Unpin)) -> Result<Asked, AskError> {
    match receive(stream).await? {
        Asked::Refused => Err(AskError::Refused),
        Asked::TimedOut => Err(AskError::TimedOut),
        Asked::Busy => Err(AskError::Busy),
        said => Ok(said),
    }
}

/// Writes one message of [`mphant_protocol::ask`].
pub async fn send(
    stream: &mut (impl AsyncWrite + Unpin),
    message: &impl Serialize,
) -> io::Result<()> {
    let json = serde_json::to_vec(message)?;
    let length = u16::try_from(json.len())
        .ok()
        .filter(|&length| usize::from(length) <= MAX_MESSAGE)
        .ok_or_else(|| io::Error::other("the message is too long"))?;
    stream
        .write_all(&[&length.to_be_bytes()[..], &json].concat())
        .await?;
    stream.flush().await
}

/// Reads one message of [`mphant_protocol::ask`]; anything else is
/// [`io::ErrorKind::InvalidData`].
pub async fn receive<T: DeserializeOwned>(stream: &mut (impl AsyncRead + Unpin)) -> io::Result<T> {
    let length = usize::from(stream.read_u16().await?);
    if length > MAX_MESSAGE {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut json = vec![0; length];
    stream.read_exact(&mut json).await?;
    serde_json::from_slice(&json).map_err(|_| io::ErrorKind::InvalidData.into())
}

/// Takes any certificate, as nothing is known yet to compare it with: the
/// digits stand for the session it is used in. The signature is checked, so
/// the other end holds the certificate's key.
#[derive(Debug)]
struct Unproven(Pinned);

impl ServerCertVerifier for Unproven {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.0.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.0.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.supported_verify_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_machine_that_allows_this_one_leads_to_itself_and_brings_no_others() {
        let written = Invitation {
            peer: [1; 32],
            fingerprint: [2; 32],
            ticket: [3; 16],
            relay: None,
            addrs: Vec::new(),
            share: Some([4; 32]),
        };
        let allowed = Allowed {
            link: written.to_string(),
            both: false,
        };
        let taken = allowed.invitation([1; 32]).unwrap();
        assert_eq!((taken.ticket, taken.share), ([3; 16], None));
        assert_eq!(allowed.invitation([9; 32]).err(), Some(AskError::Untrusted));
    }
}
