//! How a device comes to a machine's hub: the [`Invitation`] a QR code holds,
//! what is said to enroll with it, and the [`Login`] a device keeps.
//!
//! Between machines [iroh](https://iroh.computer) finds the way, from the
//! device's key to the hub's. It is trusted with that alone. Inside one of
//! its streams runs what runs on the hub's own machine too: TLS 1.3 pinned to
//! the hub's certificate, then the device's secret.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::str::FromStr;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};

use crate::{DeviceKind, hex};

/// The protocol the hub speaks on its iroh endpoint: each stream a device
/// opens is a connection of its own, TLS first.
pub const ALPN: &[u8] = b"mphant/1";

/// Codes the hub closes an iroh connection with.
pub mod close {
    /// The hub knows no device with this key: it was revoked, or never
    /// paired.
    pub const UNKNOWN: u32 = 1;
    /// Too many strangers at once. Trying again later helps.
    pub const BUSY: u32 = 2;
    /// The other end is done with the connection, or stops.
    pub const DONE: u32 = 3;
}

/// Where a device opens the WebSocket to enroll, with
/// `Authorization: Ticket <base64url>`. It sends an [`Enroll`], the hub
/// answers with an [`Enrolling`].
pub const ENROLL_PATH: &str = "/enroll";

/// The most direct addresses an [`Invitation`] or a [`Login`] names.
pub const MAX_ADDRS: usize = 4;

/// The most keys one device has ([`Enroll::keys`] and the one it came with).
pub const MAX_KEYS: usize = 8;

/// What a device says of itself to enroll.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Enroll {
    /// What its user calls it. The hub puts a number behind one that is
    /// taken.
    pub name: String,
    #[serde(default)]
    pub kind: DeviceKind,
    /// Its system, e.g. `iOS 26.2`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
    /// Further keys it connects with, hex: programs that run at the same time
    /// need one each, for a relay delivers to one connection per key.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<String>,
}

/// What the hub says to an [`Enroll`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Enrolling {
    Enrolled {
        /// The secret of the new login, hex.
        secret: String,
        /// What the hub calls the device.
        name: String,
        /// What the hub's machine is called.
        machine: String,
        /// Whether the device may do more than watch and read.
        control: bool,
        /// The hub's [`PROTOCOL_VERSION`](crate::PROTOCOL_VERSION).
        protocol: u32,
    },
    /// Why not, in a sentence to show.
    Refused { message: String },
}

/// A relay: what joins two machines that find no direct way to each other. It
/// carries what it cannot read.
#[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "relay", rename_all = "snake_case")]
pub enum RelayAt {
    /// The public ones of n0, who make iroh. `near` is the one the hub was
    /// connected to when it said so, which saves looking it up.
    Public {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        near: Option<String>,
    },
    /// One of the user's own, at `url` ([`relay_url`]). Nothing of n0's is
    /// asked then.
    Own {
        url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        token: Option<String>,
    },
}

impl RelayAt {
    /// Whether both are the same choice, wherever the hub is connected now.
    pub fn same_choice(&self, other: &Self) -> bool {
        matches!((self, other), (Self::Public { .. }, Self::Public { .. })) || self == other
    }

    /// Whether a person could have chosen it: a relay's address as
    /// [`relay_url`] writes it, and a token a relay takes. What a hub or a
    /// link says is used only then.
    pub fn valid(&self) -> bool {
        let ok = |url: &str| relay_url(url).as_deref() == Some(url);
        match self {
            Self::Public { near } => near.as_deref().is_none_or(ok),
            Self::Own { url, token } => ok(url) && token.as_deref().is_none_or(valid_token),
        }
    }
}

impl fmt::Debug for RelayAt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Public { near } => write!(f, "Public({near:?})"),
            Self::Own { url, token: None } => write!(f, "Own({url})"),
            Self::Own { url, .. } => write!(f, "Own({url}, with a token)"),
        }
    }
}

/// A token as a relay takes it, in an HTTP header.
pub fn valid_token(token: &str) -> bool {
    (1..=255).contains(&token.len()) && token.bytes().all(|b| b.is_ascii_graphic())
}

/// A relay's address as a person may type it, as the URL it is kept as:
/// `relay.example.org` becomes `https://relay.example.org`. Without TLS only
/// on this machine, for trying one. None when it is no such address.
pub fn relay_url(text: &str) -> Option<String> {
    let text = text.trim();
    let (scheme, rest) = text.split_once("://").unwrap_or(("https", text));
    let scheme = scheme.to_ascii_lowercase();
    let host = rest.strip_suffix('/').unwrap_or(rest).to_ascii_lowercase();
    let (name, port) = match host.rsplit_once(':') {
        Some((name, port)) if !port.contains(']') => (name, Some(port)),
        _ => (&*host, None),
    };
    let address = match name.strip_prefix('[').and_then(|ip| ip.strip_suffix(']')) {
        Some(ip) => Some(IpAddr::from(ip.parse::<Ipv6Addr>().ok()?)),
        None => name.parse::<Ipv4Addr>().ok().map(IpAddr::from),
    };
    // A dot at the end says that the name is whole; n0's have it.
    let named = name.len() <= 200
        && name
            .strip_suffix('.')
            .unwrap_or(name)
            .split('.')
            .all(|label| {
                let label = label.as_bytes();
                label.first().is_some_and(u8::is_ascii_alphanumeric)
                    && label.last().is_some_and(u8::is_ascii_alphanumeric)
                    && label
                        .iter()
                        .all(|b| b.is_ascii_alphanumeric() || *b == b'-')
            });
    if address.is_none() && !named {
        return None;
    }
    let here = name == "localhost" || address.is_some_and(|ip| ip.is_loopback());
    let default = match &*scheme {
        "https" => 443,
        "http" if here => 80,
        _ => return None,
    };
    match port {
        None => Some(format!("{scheme}://{name}")),
        Some(port) if port.bytes().all(|b| b.is_ascii_digit()) => match port.parse::<u16>().ok()? {
            0 => None,
            port if port == default => Some(format!("{scheme}://{name}")),
            port => Some(format!("{scheme}://{name}:{port}")),
        },
        Some(_) => None,
    }
}

/// Why a text is not the link it should be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvalidLink {
    /// No link of Miniphant's.
    Unknown,
    /// One from before Miniphant went over iroh, which leads nowhere now: the
    /// device has to be paired again.
    Old,
    /// One of a later version: Miniphant has to be updated here.
    Newer,
    /// An [`Invitation`], where a [`Login`] belongs.
    Invitation,
    /// The login of another device, where an [`Invitation`] belongs.
    Login,
}

impl fmt::Display for InvalidLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unknown => "not a Miniphant link",
            Self::Old => "this link is from an older Miniphant; pair again",
            Self::Newer => "this link is from a newer Miniphant; update this one",
            Self::Invitation => "this link pairs a device; it is not a login",
            Self::Login => "this link is another device's login; make a new one to pair this one",
        })
    }
}

impl std::error::Error for InvalidLink {}

const PAIR: &str = "mphant://pair/";
const LOGIN: &str = "mphant://login/";

/// What a QR code or a link holds: `mphant://pair/<base64url>`. It pairs one
/// device and is out of date after ten minutes.
#[derive(Clone, PartialEq, Eq)]
pub struct Invitation {
    /// The hub's iroh key.
    pub peer: [u8; 32],
    /// The SHA-256 of the hub's certificate.
    pub fingerprint: [u8; 32],
    /// What the hub lets the device in for, once.
    pub ticket: [u8; 16],
    /// None when the hub uses no relay.
    pub relay: Option<RelayAt>,
    /// Where the hub's machine was reachable directly, at most
    /// [`MAX_ADDRS`].
    pub addrs: Vec<SocketAddr>,
    /// What seals the user's other machines for the device that reads this
    /// code ([`Command::Introduce`](crate::Command::Introduce)). The app that
    /// shows the code adds it, and tells no hub. Without it the device gets
    /// this machine alone.
    pub share: Option<[u8; 32]>,
}

impl Invitation {
    /// The value of the `Authorization` header to enroll with.
    pub fn authorization(&self) -> String {
        format!("{TICKET}{}", URL_SAFE_NO_PAD.encode(self.ticket))
    }
}

const TICKET: &str = "Ticket ";

/// The ticket in an `Authorization` header.
pub fn ticket(authorization: &str) -> Option<[u8; 16]> {
    let ticket = authorization.strip_prefix(TICKET)?;
    URL_SAFE_NO_PAD.decode(ticket).ok()?.try_into().ok()
}

impl fmt::Debug for Invitation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Invitation({})", hex::encode(&self.peer[..4]))
    }
}

impl fmt::Display for Invitation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut bytes = vec![VERSION];
        bytes.extend(self.peer);
        bytes.extend(self.fingerprint);
        bytes.extend(self.ticket);
        write_way(&mut bytes, self.relay.as_ref(), &self.addrs);
        if let Some(share) = &self.share {
            bytes.push(SHARE);
            bytes.extend(share);
        }
        write!(f, "{PAIR}{}", URL_SAFE_NO_PAD.encode(bytes))
    }
}

impl FromStr for Invitation {
    type Err = InvalidLink;

    fn from_str(link: &str) -> Result<Self, InvalidLink> {
        let link = link.trim();
        let Some(text) = link.strip_prefix(PAIR) else {
            return Err(match link.parse::<Login>() {
                Ok(_) => InvalidLink::Login,
                Err(e) => e,
            });
        };
        let mut bytes = Bytes::of(text)?;
        Ok(Self {
            peer: bytes.array()?,
            fingerprint: bytes.array()?,
            ticket: bytes.array()?,
            relay: bytes.relay()?,
            addrs: bytes.addrs()?,
            share: match bytes.byte() {
                Ok(SHARE) => Some(bytes.array()?),
                // Something of a later version, or nothing.
                _ => None,
            },
        })
    }
}

/// What a device keeps to come to a hub. As text, for storing it,
/// `mphant://login/<base64url>`; on the hub's own machine
/// `mphant://127.0.0.1:4747/mph1.<fingerprint>.<secret>`. Whoever has it, and
/// for the first the device's key too, is the device.
#[derive(Clone, PartialEq, Eq)]
pub struct Login {
    pub reach: Reach,
    /// The SHA-256 of the hub's TLS certificate: this one is trusted and no
    /// other.
    pub fingerprint: [u8; 32],
    pub secret: [u8; 32],
}

/// Where a device finds its hub.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reach {
    /// On the hub's own machine, or on one reached over SSH, where this is
    /// the far side's address.
    Local(SocketAddr),
    /// From another machine.
    Peer {
        /// The hub's iroh key.
        id: [u8; 32],
        /// None when the hub uses no relay.
        relay: Option<RelayAt>,
        /// Where it was reachable directly when it last said so.
        addrs: Vec<SocketAddr>,
    },
}

impl Login {
    /// The value of the `Authorization` header.
    pub fn authorization(&self) -> String {
        format!("Bearer {}", hex::encode(&self.secret))
    }
}

impl fmt::Debug for Login {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Login({:?})", self.reach)
    }
}

impl fmt::Display for Login {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.reach {
            Reach::Local(addr) => write!(
                f,
                "mphant://{addr}/mph1.{}.{}",
                hex::encode(&self.fingerprint),
                hex::encode(&self.secret)
            ),
            Reach::Peer { id, relay, addrs } => {
                let mut bytes = vec![VERSION];
                bytes.extend(id);
                bytes.extend(self.fingerprint);
                bytes.extend(self.secret);
                write_way(&mut bytes, relay.as_ref(), addrs);
                write!(f, "{LOGIN}{}", URL_SAFE_NO_PAD.encode(bytes))
            }
        }
    }
}

impl FromStr for Login {
    type Err = InvalidLink;

    fn from_str(link: &str) -> Result<Self, InvalidLink> {
        let link = link.trim();
        if link.starts_with(PAIR) {
            return Err(match link.parse::<Invitation>() {
                Ok(_) => InvalidLink::Invitation,
                Err(e) => e,
            });
        }
        if let Some(text) = link.strip_prefix(LOGIN) {
            let mut bytes = Bytes::of(text)?;
            let id = bytes.array()?;
            let (fingerprint, secret) = (bytes.array()?, bytes.array()?);
            let (relay, addrs) = (bytes.relay()?, bytes.addrs()?);
            return Ok(Self {
                reach: Reach::Peer { id, relay, addrs },
                fingerprint,
                secret,
            });
        }
        local(link)
    }
}

/// A login as every one was before there was iroh. It leads on when it is
/// for the hub on this machine.
fn local(link: &str) -> Result<Login, InvalidLink> {
    let (addr, code) = link
        .strip_prefix("mphant://")
        .and_then(|rest| rest.split_once('/'))
        .ok_or(InvalidLink::Unknown)?;
    // What came behind a `?` named a relay.
    let code = code.split_once('?').map_or(code, |(code, _)| code);
    let mut parts = code.split('.');
    let (Some("mph1"), Some(fingerprint), Some(secret), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(InvalidLink::Unknown);
    };
    let key = |text| hex::decode(text).and_then(|bytes| bytes.try_into().ok());
    let (Some(fingerprint), Some(secret)) = (key(fingerprint), key(secret)) else {
        return Err(InvalidLink::Unknown);
    };
    let addr = match addr.strip_prefix("localhost:") {
        Some(port) => port
            .parse()
            .ok()
            .map(|port| SocketAddr::from((Ipv4Addr::LOCALHOST, port))),
        None => addr.parse().ok(),
    };
    Ok(Login {
        reach: Reach::Local(
            addr.filter(|addr| addr.ip().is_loopback())
                .ok_or(InvalidLink::Old)?,
        ),
        fingerprint,
        secret,
    })
}

/// The first byte of what a link holds. One that means something else to an
/// older version gets another.
const VERSION: u8 = 1;

/// Stands before [`Invitation::share`].
const SHARE: u8 = 1;

fn write_way(bytes: &mut Vec<u8>, relay: Option<&RelayAt>, addrs: &[SocketAddr]) {
    let mut text = |tag: Option<u8>, text: &str| {
        bytes.extend(tag);
        // Longer ones are not valid, here or where they are read.
        let text = &text.as_bytes()[..text.len().min(255)];
        bytes.push(text.len() as u8);
        bytes.extend(text);
    };
    match relay {
        None => bytes.push(0),
        Some(RelayAt::Public { near }) => text(Some(1), near.as_deref().unwrap_or_default()),
        Some(RelayAt::Own { url, token }) => {
            text(Some(2), url);
            text(None, token.as_deref().unwrap_or_default());
        }
    }
    let addrs = &addrs[..addrs.len().min(MAX_ADDRS)];
    bytes.push(addrs.len() as u8);
    for addr in addrs {
        match addr.ip() {
            IpAddr::V4(ip) => {
                bytes.push(4);
                bytes.extend(ip.octets());
            }
            IpAddr::V6(ip) => {
                bytes.push(6);
                bytes.extend(ip.octets());
            }
        }
        bytes.extend(addr.port().to_be_bytes());
    }
}

/// Reads what a link holds. What a later version adds stands behind it, and
/// is left alone.
struct Bytes {
    bytes: Vec<u8>,
    at: usize,
}

impl Bytes {
    fn of(text: &str) -> Result<Self, InvalidLink> {
        let bytes = URL_SAFE_NO_PAD
            .decode(text)
            .map_err(|_| InvalidLink::Unknown)?;
        match bytes.first() {
            Some(&VERSION) => Ok(Self { bytes, at: 1 }),
            Some(_) => Err(InvalidLink::Newer),
            None => Err(InvalidLink::Unknown),
        }
    }

    fn take(&mut self, length: usize) -> Result<&[u8], InvalidLink> {
        let taken = self
            .bytes
            .get(self.at..self.at + length)
            .ok_or(InvalidLink::Unknown)?;
        self.at += length;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], InvalidLink> {
        Ok(self.take(N)?.try_into().expect("as long as was asked for"))
    }

    fn byte(&mut self) -> Result<u8, InvalidLink> {
        Ok(self.take(1)?[0])
    }

    /// None when it is empty.
    fn text(&mut self) -> Result<Option<String>, InvalidLink> {
        let length = self.byte()?;
        let text = str::from_utf8(self.take(length.into())?).map_err(|_| InvalidLink::Unknown)?;
        Ok((!text.is_empty()).then(|| text.to_owned()))
    }

    fn relay(&mut self) -> Result<Option<RelayAt>, InvalidLink> {
        let relay = match self.byte()? {
            0 => return Ok(None),
            1 => RelayAt::Public { near: self.text()? },
            2 => RelayAt::Own {
                url: self.text()?.ok_or(InvalidLink::Unknown)?,
                token: self.text()?,
            },
            _ => return Err(InvalidLink::Newer),
        };
        match relay.valid() {
            true => Ok(Some(relay)),
            false => Err(InvalidLink::Unknown),
        }
    }

    fn addrs(&mut self) -> Result<Vec<SocketAddr>, InvalidLink> {
        let count = usize::from(self.byte()?);
        if count > MAX_ADDRS {
            return Err(InvalidLink::Unknown);
        }
        let mut addrs = Vec::with_capacity(count);
        for _ in 0..count {
            let ip = match self.byte()? {
                4 => IpAddr::from(self.array::<4>()?),
                6 => IpAddr::from(self.array::<16>()?),
                _ => return Err(InvalidLink::Unknown),
            };
            addrs.push(SocketAddr::new(ip, u16::from_be_bytes(self.array()?)));
        }
        Ok(addrs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn invitation(relay: Option<RelayAt>) -> Invitation {
        Invitation {
            peer: [1; 32],
            fingerprint: [2; 32],
            ticket: [3; 16],
            relay,
            addrs: vec![
                "192.168.1.20:51234".parse().unwrap(),
                "[2001:db8::7]:51235".parse().unwrap(),
            ],
            share: Some([5; 32]),
        }
    }

    fn relays() -> [Option<RelayAt>; 5] {
        let own = |token: Option<&str>| {
            Some(RelayAt::Own {
                url: "https://relay.example.org".into(),
                token: token.map(Into::into),
            })
        };
        [
            None,
            Some(RelayAt::Public { near: None }),
            Some(RelayAt::Public {
                near: Some("https://euc1-1.relay.n0.iroh.link.".into()),
            }),
            own(None),
            own(Some("s3cret")),
        ]
    }

    #[test]
    fn links_read_as_they_were_written() {
        for relay in relays() {
            let invitation = invitation(relay.clone());
            let link = invitation.to_string();
            assert!(link.starts_with("mphant://pair/"), "{link}");
            assert_eq!(format!(" {link}\n").parse(), Ok(invitation.clone()));
            assert_eq!(link.parse::<Login>(), Err(InvalidLink::Invitation));
            let alone = Invitation {
                share: None,
                ..invitation.clone()
            };
            assert_eq!(alone.to_string().parse(), Ok(alone));

            let login = Login {
                reach: Reach::Peer {
                    id: [1; 32],
                    relay,
                    addrs: invitation.addrs,
                },
                fingerprint: [2; 32],
                secret: [4; 32],
            };
            let link = login.to_string();
            assert_eq!(link.parse(), Ok(login));
            assert_eq!(link.parse::<Invitation>(), Err(InvalidLink::Login));
        }
    }

    /// Of a phone's camera and a terminal's 80 columns.
    #[test]
    fn an_invitation_stays_small_enough_to_scan() {
        let link = invitation(relays()[2].clone()).to_string();
        assert!(link.len() <= 270, "{} characters", link.len());
    }

    #[test]
    fn a_login_on_the_hubs_machine_reads_as_ever_and_another_old_one_says_pair_again() {
        let code = format!("mph1.{}.{}", "0a".repeat(32), "ff".repeat(32));
        let text = format!("mphant://127.0.0.1:4747/{code}");
        let login: Login = text.parse().unwrap();
        assert_eq!(login.reach, Reach::Local("127.0.0.1:4747".parse().unwrap()));
        assert_eq!(login.authorization(), format!("Bearer {}", "ff".repeat(32)));
        assert_eq!(login.to_string(), text);
        for same in [
            format!("{text}?relay=relay.example"),
            format!("mphant://localhost:4747/{code}"),
        ] {
            assert_eq!(same.parse(), Ok(login.clone()), "{same}");
        }
        for old in [
            format!("mphant://100.64.0.7:4747/{code}"),
            format!("mphant://studio.local:4747/{code}"),
            format!("mphant:///{code}?relay=relay.example"),
        ] {
            assert_eq!(old.parse::<Login>(), Err(InvalidLink::Old), "{old}");
            assert_eq!(old.parse::<Invitation>(), Err(InvalidLink::Old), "{old}");
        }
    }

    #[test]
    fn what_is_no_link_says_so() {
        let link = invitation(None).to_string();
        for (text, why) in [
            ("", InvalidLink::Unknown),
            ("https://example.org/pair/AQ", InvalidLink::Unknown),
            ("mphant://pair/", InvalidLink::Unknown),
            ("mphant://pair/?", InvalidLink::Unknown),
            ("mphant://127.0.0.1:4747/mph1.00.00", InvalidLink::Unknown),
            (&link[..link.len() - 4], InvalidLink::Unknown),
            (&link[..60], InvalidLink::Unknown),
            // Another first byte.
            ("mphant://pair/AgAA", InvalidLink::Newer),
        ] {
            assert_eq!(text.parse::<Invitation>(), Err(why), "{text}");
        }
        // A relay nobody can have chosen.
        let odd = invitation(Some(RelayAt::Own {
            url: "https://user@evil.example/path".into(),
            token: None,
        }));
        let read = odd.to_string().parse::<Invitation>();
        assert_eq!(read, Err(InvalidLink::Unknown));
    }

    #[test]
    fn a_ticket_travels_in_the_header() {
        let invitation = invitation(None);
        assert_eq!(ticket(&invitation.authorization()), Some([3; 16]));
        for bad in [
            "",
            "Ticket ",
            "Ticket AAAA",
            "Tickets AwMDAwMDAwMDAwMDAwMDAw",
        ] {
            assert_eq!(ticket(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_relay_is_kept_as_one_url_however_it_was_typed() {
        for (typed, url) in [
            ("relay.example.org", "https://relay.example.org"),
            (" https://Relay.example.org/ ", "https://relay.example.org"),
            ("relay.example.org:443", "https://relay.example.org"),
            ("https://relay.example.org./", "https://relay.example.org."),
            ("relay.example.org:8443", "https://relay.example.org:8443"),
            ("[2001:db8::1]:8443", "https://[2001:db8::1]:8443"),
            ("http://127.0.0.1:3340", "http://127.0.0.1:3340"),
            ("http://localhost:3340/", "http://localhost:3340"),
        ] {
            assert_eq!(relay_url(typed).as_deref(), Some(url), "{typed}");
            assert_eq!(relay_url(url).as_deref(), Some(url));
        }
        for typed in [
            "",
            "https://",
            "http://relay.example.org",
            "http://127.evil.example",
            "wss://relay.example.org",
            "https://relay.example.org/path",
            "https://a@b",
            "relay.example.org:0",
            "relay.example.org:+443",
            "relay.example.org:65536",
            "relay..example",
            "relay.example..",
            ".",
            "-relay.example",
            "[relay]",
            "::1",
        ] {
            assert_eq!(relay_url(typed), None, "{typed}");
        }
    }

    #[test]
    fn a_secret_does_not_show_in_a_log() {
        let relay = Some(RelayAt::Own {
            url: "https://relay.example.org".into(),
            token: Some("s3cret".into()),
        });
        let login = Login {
            reach: Reach::Peer {
                id: [1; 32],
                relay: relay.clone(),
                addrs: Vec::new(),
            },
            fingerprint: [2; 32],
            secret: [0xab; 32],
        };
        let shown = format!("{login:?} {:?}", invitation(relay));
        assert!(!shown.contains("s3cret") && !shown.contains("171") && !shown.contains("abab"));
    }
}
