//! How a device comes to a machine's hub: the [`Invitation`] a QR code holds,
//! what is said to enroll with it, and the [`Login`] a device keeps.
//!
//! From another machine it comes over TCP, on a network both are on: the one
//! at home, or one that Tailscale or another VPN makes ([`Address`]). There
//! runs what runs on the hub's own machine too: TLS 1.3 pinned to the hub's
//! certificate, then the device's secret. From elsewhere the device's own key
//! counts with it, which it proves in that TLS session ([`key_in`]).

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::str::FromStr;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};

use crate::circle::{Entry, Joining};
use crate::{DeviceKind, hex};

/// Names the protocol on the port the hub opens for other machines (ALPN).
pub const ALPN: &[u8] = b"mphant/2";

/// The port a hub opens for other machines, unless it is taken there.
pub const PORT: u16 = 4748;

/// What stands before an Ed25519 key where TLS has the key itself in place of
/// a certificate (RFC 7250, RFC 8410).
const ED25519: [u8; 12] = [
    0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
];

/// The key of the device at the other end, from what it showed in TLS.
pub fn key_in(shown: &[u8]) -> Option<[u8; 32]> {
    shown.strip_prefix(&ED25519)?.try_into().ok()
}

/// Where a device opens the WebSocket to enroll, with
/// `Authorization: Ticket <base64url>`. It sends an [`Enroll`], the hub
/// answers with an [`Enrolling`].
pub const ENROLL_PATH: &str = "/enroll";

/// The most addresses an [`Address`] names.
pub const MAX_IPS: usize = 4;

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
    /// For the app whose code it came with: the hub only passes it on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub joining: Option<Joining>,
}

impl Enroll {
    /// What this system says of itself, under `name`.
    pub fn of(name: &str, kind: DeviceKind) -> Self {
        let platform = match std::env::consts::OS {
            "macos" => Some("macOS"),
            "ios" => Some("iOS"),
            "android" => Some("Android"),
            "linux" => Some("Linux"),
            _ => None,
        };
        Self {
            name: name.to_owned(),
            kind,
            platform: platform.map(str::to_owned),
            joining: None,
        }
    }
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
    Refused {
        message: String,
        /// The device is not one of the user's any more, for good: another id
        /// may be let in.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        out: bool,
        /// The entry that says so, if there is one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        gone: Option<Entry>,
    },
}

impl Enrolling {
    pub fn refused(message: impl Into<String>) -> Self {
        Self::Refused {
            message: message.into(),
            out: false,
            gone: None,
        }
    }
}

/// Where a hub is found from other machines.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Address {
    pub port: u16,
    /// What the hub's machine is called on its own network, such as
    /// `studio.local`: that leads there also after the network gave it another
    /// address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The likeliest first, at most [`MAX_IPS`].
    #[serde(default)]
    pub ips: Vec<IpAddr>,
}

impl Address {
    /// Whether it leads anywhere, and to no name but one of the network both
    /// machines are on. What a hub or a link says is used only then.
    pub fn valid(&self) -> bool {
        let is_somewhere = self.port != 0 && !(self.ips.is_empty() && self.name.is_none());
        is_somewhere && self.ips.len() <= MAX_IPS && self.name.as_deref().is_none_or(is_local_name)
    }

    /// Whether one of them is on the user's Tailscale network, on which it is
    /// reached from anywhere.
    pub fn on_tailscale(&self) -> bool {
        self.ips.iter().copied().any(is_tailscales)
    }
}

/// Whether Tailscale gives addresses such as this one.
pub fn is_tailscales(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.octets()[0] == 100 && ip.octets()[1] & 0xc0 == 64,
        IpAddr::V6(ip) => ip.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0],
    }
}

/// `studio.local`, as machines on one network call each other.
pub fn is_local_name(name: &str) -> bool {
    name.strip_suffix(".local").is_some_and(|label| {
        let label = label.as_bytes();
        (1..=63).contains(&label.len())
            && label[0] != b'-'
            && label[label.len() - 1] != b'-'
            && label
                .iter()
                .all(|b| b.is_ascii_alphanumeric() || *b == b'-')
    })
}

/// Why a text is not the link it should be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvalidLink {
    /// No link of Miniphant's.
    Unknown,
    /// One of an earlier version, which leads nowhere now: the device has to
    /// be paired again.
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
            Self::Old => "make a new link there: this one is from an older Miniphant",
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
    /// The SHA-256 of the hub's certificate, by which the device knows it.
    pub fingerprint: [u8; 32],
    /// What the hub lets the device in for, once.
    pub ticket: [u8; 16],
    pub address: Address,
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
        write!(f, "Invitation({:?})", self.address)
    }
}

impl fmt::Display for Invitation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut bytes = vec![VERSION];
        bytes.extend(self.fingerprint);
        bytes.extend(self.ticket);
        write_address(&mut bytes, &self.address);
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
        let (version, mut bytes) = Bytes::of(text)?;
        if version == OVER_IROH {
            return Err(InvalidLink::Old);
        }
        Ok(Self {
            fingerprint: bytes.array()?,
            ticket: bytes.array()?,
            address: bytes.address()?,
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
    Peer(Address),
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
            Reach::Peer(address) => {
                let mut bytes = vec![VERSION];
                bytes.extend(self.fingerprint);
                bytes.extend(self.secret);
                write_address(&mut bytes, address);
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
            let (version, mut bytes) = Bytes::of(text)?;
            if version == OVER_IROH {
                // The hub's key there. Its certificate tells it apart, too.
                bytes.take(32)?;
            }
            let (fingerprint, secret) = (bytes.array()?, bytes.array()?);
            let address = match version {
                OVER_IROH => bytes.address_over_iroh()?,
                _ => bytes.address()?,
            };
            return Ok(Self {
                reach: Reach::Peer(address),
                fingerprint,
                secret,
            });
        }
        local(link)
    }
}

/// A login as every one was before 0.1.7. It leads on when it is for the hub
/// on this machine.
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
const VERSION: u8 = 2;

/// What 0.1.7 and 0.1.8 wrote, which went over iroh. Their logins lead on: the
/// hub kept the port and the secret, and what was the UDP port is the TCP port
/// now.
const OVER_IROH: u8 = 1;

/// Stands before [`Invitation::share`].
const SHARE: u8 = 1;

fn write_address(bytes: &mut Vec<u8>, address: &Address) {
    bytes.extend(address.port.to_be_bytes());
    // A longer one is not valid, here or where it is read.
    let name = address.name.as_deref().unwrap_or_default().as_bytes();
    let name = &name[..name.len().min(255)];
    bytes.push(name.len() as u8);
    bytes.extend(name);
    let ips = &address.ips[..address.ips.len().min(MAX_IPS)];
    bytes.push(ips.len() as u8);
    for ip in ips {
        match ip {
            IpAddr::V4(ip) => {
                bytes.push(4);
                bytes.extend(ip.octets());
            }
            IpAddr::V6(ip) => {
                bytes.push(6);
                bytes.extend(ip.octets());
            }
        }
    }
}

/// Reads what a link holds. What a later version adds stands behind it, and
/// is left alone.
struct Bytes {
    bytes: Vec<u8>,
    at: usize,
}

impl Bytes {
    /// With the version it is of.
    fn of(text: &str) -> Result<(u8, Self), InvalidLink> {
        let bytes = URL_SAFE_NO_PAD
            .decode(text)
            .map_err(|_| InvalidLink::Unknown)?;
        match bytes.first() {
            Some(&version @ (OVER_IROH | VERSION)) => Ok((version, Self { bytes, at: 1 })),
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

    fn ip(&mut self) -> Result<IpAddr, InvalidLink> {
        match self.byte()? {
            4 => Ok(IpAddr::from(self.array::<4>()?)),
            6 => Ok(IpAddr::from(self.array::<16>()?)),
            _ => Err(InvalidLink::Unknown),
        }
    }

    fn port(&mut self) -> Result<u16, InvalidLink> {
        Ok(u16::from_be_bytes(self.array()?))
    }

    fn address(&mut self) -> Result<Address, InvalidLink> {
        let (port, name) = (self.port()?, self.text()?);
        let count = self.byte()?;
        let ips = (0..count).map(|_| self.ip()).collect::<Result<_, _>>()?;
        let address = Address { port, name, ips };
        match address.valid() {
            true => Ok(address),
            false => Err(InvalidLink::Unknown),
        }
    }

    /// Of a login of [`OVER_IROH`]: behind the relay, which none is asked of
    /// now, an address with a port each. The ports of IPv6 were others.
    fn address_over_iroh(&mut self) -> Result<Address, InvalidLink> {
        let texts = match self.byte()? {
            0 => 0,
            1 => 1,
            2 => 2,
            _ => return Err(InvalidLink::Unknown),
        };
        for _ in 0..texts {
            self.text()?;
        }
        let mut address = Address::default();
        for _ in 0..self.byte()? {
            let (ip, port) = (self.ip()?, self.port()?);
            if ip.is_ipv4() && address.ips.len() < MAX_IPS {
                address.port = port;
                address.ips.push(ip);
            }
        }
        match address.valid() {
            true => Ok(address),
            false => Err(InvalidLink::Old),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn address() -> Address {
        Address {
            port: 4748,
            name: Some("annas-macbook-air.local".into()),
            ips: ["192.168.1.20", "100.101.102.103", "fd7a:115c:a1e0::7"]
                .map(|ip| ip.parse().unwrap())
                .to_vec(),
        }
    }

    fn invitation() -> Invitation {
        Invitation {
            fingerprint: [2; 32],
            ticket: [3; 16],
            address: address(),
            share: Some([5; 32]),
        }
    }

    #[test]
    fn links_read_as_they_were_written() {
        let alone = Address {
            name: None,
            ips: vec!["10.0.0.7".parse().unwrap()],
            ..address()
        };
        for address in [address(), alone] {
            let invitation = Invitation {
                address: address.clone(),
                ..invitation()
            };
            let link = invitation.to_string();
            assert!(link.starts_with("mphant://pair/"), "{link}");
            assert_eq!(format!(" {link}\n").parse(), Ok(invitation.clone()));
            assert_eq!(link.parse::<Login>(), Err(InvalidLink::Invitation));
            let alone = Invitation {
                share: None,
                ..invitation
            };
            assert_eq!(alone.to_string().parse(), Ok(alone));

            let login = Login {
                reach: Reach::Peer(address),
                fingerprint: [2; 32],
                secret: [4; 32],
            };
            let link = login.to_string();
            assert_eq!(link.parse(), Ok(login));
            assert_eq!(link.parse::<Invitation>(), Err(InvalidLink::Login));
        }
    }

    /// As 0.1.8 wrote them, with n0's relay.
    fn over_iroh(rest: &[u8], addrs: &[&str]) -> String {
        let mut bytes = vec![1];
        bytes.extend([1; 32]);
        bytes.extend(rest);
        let near = b"https://euc1-1.relay.n0.iroh.link.";
        bytes.extend([1, near.len() as u8]);
        bytes.extend(near);
        bytes.push(addrs.len() as u8);
        for addr in addrs {
            let addr: std::net::SocketAddr = addr.parse().unwrap();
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
        URL_SAFE_NO_PAD.encode(bytes)
    }

    #[test]
    fn a_login_that_went_over_iroh_leads_to_the_same_port_and_a_code_does_not() {
        let secrets = [[2; 32], [4; 32]].concat();
        let old = over_iroh(&secrets, &["192.168.1.20:65466", "[2001:db8::7]:51235"]);
        let login: Login = format!("mphant://login/{old}").parse().unwrap();
        assert_eq!((login.fingerprint, login.secret), ([2; 32], [4; 32]));
        let home = Address {
            port: 65466,
            name: None,
            ips: vec!["192.168.1.20".parse().unwrap()],
        };
        assert_eq!(login.reach, Reach::Peer(home));
        let nowhere = over_iroh(&secrets, &[]);
        let nowhere = format!("mphant://login/{nowhere}").parse::<Login>();
        assert_eq!(nowhere, Err(InvalidLink::Old));

        let code = over_iroh(&[[2; 32].as_slice(), &[3; 16]].concat(), &["10.0.0.7:9"]);
        let code = format!("mphant://pair/{code}").parse::<Invitation>();
        assert_eq!(code, Err(InvalidLink::Old));
    }

    /// Of a phone's camera and a terminal's 80 columns.
    #[test]
    fn an_invitation_stays_small_enough_to_scan() {
        let link = invitation().to_string();
        assert!(link.len() <= 220, "{} characters", link.len());
    }

    #[test]
    fn a_hub_is_found_only_by_names_of_the_network_both_are_on() {
        for name in ["studio.local", "a.local", "Annas-MacBook-Air.local"] {
            assert!(is_local_name(name), "{name}");
        }
        let long = format!("{}.local", "a".repeat(64));
        for name in [
            "studio",
            "studio.example",
            "a.b.local",
            ".local",
            "-a.local",
            "a b.local",
            &long,
        ] {
            assert!(!is_local_name(name), "{name}");
            let odd = Address {
                name: Some(name.to_owned()),
                ..address()
            };
            assert!(!odd.valid(), "{name}");
            let link = Invitation {
                address: odd,
                ..invitation()
            };
            let read = link.to_string().parse::<Invitation>();
            assert_eq!(read, Err(InvalidLink::Unknown));
        }
        assert!(address().on_tailscale());
        assert!(!is_tailscales("100.128.0.1".parse().unwrap()));
    }

    #[test]
    fn a_key_is_read_from_what_tls_shows_and_from_nothing_else() {
        let shown = [&ED25519[..], &[7; 32]].concat();
        assert_eq!(key_in(&shown), Some([7; 32]));
        assert_eq!(key_in(&shown[1..]), None);
        assert_eq!(key_in(&shown[..43]), None);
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
        let link = invitation().to_string();
        for (text, why) in [
            ("", InvalidLink::Unknown),
            ("https://example.org/pair/AQ", InvalidLink::Unknown),
            ("mphant://pair/", InvalidLink::Unknown),
            ("mphant://pair/?", InvalidLink::Unknown),
            ("mphant://127.0.0.1:4747/mph1.00.00", InvalidLink::Unknown),
            (&link[..link.len() - 4], InvalidLink::Unknown),
            (&link[..60], InvalidLink::Unknown),
            // Another first byte.
            ("mphant://pair/AwAA", InvalidLink::Newer),
        ] {
            assert_eq!(text.parse::<Invitation>(), Err(why), "{text}");
        }
    }

    #[test]
    fn a_ticket_travels_in_the_header() {
        let invitation = invitation();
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
    fn a_secret_does_not_show_in_a_log() {
        let login = Login {
            reach: Reach::Peer(address()),
            fingerprint: [2; 32],
            secret: [0xab; 32],
        };
        let shown = format!("{login:?} {:?}", invitation());
        assert!(!shown.contains("171") && !shown.contains("abab") && !shown.contains("3, 3"));
    }
}
