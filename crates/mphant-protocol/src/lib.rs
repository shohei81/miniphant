//! Wire types shared by the Miniphant hub (`mphd`) and its clients.
//!
//! Messages are JSON text frames over a TLS WebSocket.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// Default address the hub listens on and clients connect to.
pub const DEFAULT_ADDR: &str = "127.0.0.1:4747";

/// Upper bound for a single message in either direction.
pub const MAX_MESSAGE_BYTES: usize = 1 << 20;

/// What this version of the protocol knows, announced by the hub in
/// [`ServerMessage::Welcome`]. A hub that says less does not know the
/// commands added since; see [`Command::since`].
///
/// - 1: memory and user notes, bot archives.
/// - 2: a session's conversation as chat messages.
/// - 3: connectors, and which of them a bot may use.
/// - 4: what was seen on a device ([`Command::Seen`],
///   [`Command::SeenNotice`]), so the others clear their notifications.
/// - 5: roles: bots made from a template for what they help with.
/// - 6: why a command was refused, where a client acts on the reason
///   ([`Refusal`]): a taken name on import. Older hubs only say why, in a
///   sentence.
/// - 7: a bot's tools for its harness's MCP client ([`Command::BotTools`],
///   [`Command::BotTool`]).
/// - 8: the hub tells devices which relay it uses
///   ([`Command::FollowRelay`], [`ServerMessage::Relay`]), so it can move
///   to another relay without pairing them again.
/// - 9: a bot's browser: watching it ([`Command::WatchBrowser`]), taking
///   it over ([`Command::TakeOver`]) and forgetting it
///   ([`Command::ForgetBrowser`]).
/// - 10: opening a new session in herdr ([`Command::NewSession`]).
/// - 11: how much of each engine's usage windows is used
///   ([`Command::Usage`]).
/// - 12: opening a shell beside a session in herdr ([`Command::OpenPane`]).
/// - 13: switching a bot's permission mode ([`Bot::modes`],
///   [`Command::SetBotMode`]).
/// - 14: a session's working folder and its changes ([`Command::Files`],
///   [`Command::ReadFile`], [`Command::Diff`]).
/// - 15: a new session's first message ([`Command::NewSession`] with
///   `text`), and what a blocked session asks ([`Command::Question`],
///   [`Command::Answer`]).
/// - 16: skills: listing them ([`Command::Skills`]) and choosing which a
///   bot may use ([`Bot::skills`], [`Command::SetBotSkills`]).
pub const PROTOCOL_VERSION: u32 = SKILLS_SINCE;

pub mod mcp;
pub mod question;

/// The version that brought [`Command::Roles`] and
/// [`Command::CreateBotFromRole`].
const ROLES_SINCE: u32 = 5;

/// The version that brought [`Command::BotTools`] and [`Command::BotTool`].
const BOT_TOOLS_SINCE: u32 = 7;

/// The version that brought [`Command::FollowRelay`].
const RELAY_HOSTS_SINCE: u32 = 8;

/// The version that brought the commands about a bot's browser.
const BROWSER_SINCE: u32 = 9;

/// The version that brought [`Command::NewSession`].
const NEW_SESSION_SINCE: u32 = 10;

/// The version that brought [`Command::Usage`].
const USAGE_SINCE: u32 = 11;

/// The version that brought [`Command::OpenPane`].
const OPEN_PANE_SINCE: u32 = 12;

/// The version that brought [`Command::SetBotMode`].
const BOT_MODE_SINCE: u32 = 13;

/// The version that brought [`Command::Files`], [`Command::ReadFile`] and
/// [`Command::Diff`].
const FILES_SINCE: u32 = 14;

/// The version that brought [`Command::Question`], [`Command::Answer`] and
/// the first message of [`Command::NewSession`].
const QUESTION_SINCE: u32 = 15;

/// The version that brought [`Command::Skills`] and
/// [`Command::SetBotSkills`].
const SKILLS_SINCE: u32 = 16;

/// The most of a file [`Command::ReadFile`] sends; a larger one reads as
/// [`FileBody::TooLarge`].
pub const MAX_FILE_BYTES: u64 = 256 * 1024;

/// The most entries [`ServerMessage::Files`] lists of one folder.
pub const MAX_FOLDER_ENTRIES: usize = 1000;

/// Named in [`ServerMessage::Welcome`] by hubs that can be reached through
/// a relay (`mphd relay`).
pub const FEATURE_RELAY: &str = "relay";

/// Largest piece of an archive carried by one message.
pub const TRANSFER_CHUNK_BYTES: usize = 256 * 1024;

/// Largest bot archive a hub makes or takes.
pub const MAX_ARCHIVE_BYTES: u64 = 256 * 1024 * 1024;

/// Largest `MEMORY.md` or `USER.md` that can be read or replaced over the
/// connection.
pub const MAX_NOTES_BYTES: usize = 256 * 1024;

/// Largest [`ApprovalPicture`] a hub attaches, in JPEG bytes before base64.
pub const MAX_APPROVAL_PICTURE_BYTES: usize = 96 * 1024;

pub mod hex {
    pub fn encode(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Lowercase hex only, so every byte string has exactly one encoding.
    pub fn decode(text: &str) -> Option<Vec<u8>> {
        let digit = |c: u8| match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            _ => None,
        };
        let (pairs, []) = text.as_bytes().as_chunks::<2>() else {
            return None;
        };
        pairs
            .iter()
            .map(|&[high, low]| Some(digit(high)? << 4 | digit(low)?))
            .collect()
    }
}

/// What a hub hands to a new device: `mph1.<fingerprint>.<secret>`.
///
/// The fingerprint is the SHA-256 of the hub's TLS certificate; the client
/// trusts that certificate and no other. The secret is the device's bearer
/// token. Anyone holding the code can act as the device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairingCode {
    pub fingerprint: [u8; 32],
    /// 64 lowercase hex characters.
    pub secret: String,
}

#[derive(Debug, PartialEq, Eq)]
pub struct InvalidPairingCode;

impl fmt::Display for InvalidPairingCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("not a Miniphant pairing code")
    }
}

impl std::error::Error for InvalidPairingCode {}

impl fmt::Display for PairingCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "mph1.{}.{}", hex::encode(&self.fingerprint), self.secret)
    }
}

impl FromStr for PairingCode {
    type Err = InvalidPairingCode;

    fn from_str(code: &str) -> Result<Self, Self::Err> {
        let mut parts = code.split('.');
        let (Some("mph1"), Some(fingerprint), Some(secret), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(InvalidPairingCode);
        };
        let fingerprint = hex::decode(fingerprint)
            .and_then(|bytes| bytes.try_into().ok())
            .ok_or(InvalidPairingCode)?;
        if hex::decode(secret).is_none_or(|bytes| bytes.len() != 32) {
            return Err(InvalidPairingCode);
        }
        Ok(Self {
            fingerprint,
            secret: secret.to_owned(),
        })
    }
}

/// A pairing code together with where to reach its hub:
/// `mphant://<host:port>/<code>`, optionally followed by `?relay=<host>`
/// when the hub is also reachable through a relay, in which case the
/// address may be left out (`mphant:///<code>?relay=<host>`). This is what
/// `mphd pair` prints and encodes as a QR code.
///
/// Clients from before relays reject the forms with a relay as not a
/// pairing code rather than misreading them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairingLink {
    /// `host:port`, or empty when the hub is reached through the relay
    /// only.
    pub addr: String,
    /// The relay's `host` or `host:port`; see [`relay`].
    pub relay: Option<String>,
    pub code: PairingCode,
}

impl fmt::Display for PairingLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "mphant://{}/{}", self.addr, self.code)?;
        if let Some(relay) = &self.relay {
            write!(f, "?relay={relay}")?;
        }
        Ok(())
    }
}

impl FromStr for PairingLink {
    type Err = InvalidPairingCode;

    fn from_str(link: &str) -> Result<Self, Self::Err> {
        let (addr, rest) = link
            .trim()
            .strip_prefix("mphant://")
            .and_then(|rest| rest.split_once('/'))
            .ok_or(InvalidPairingCode)?;
        let (code, query) = rest.split_once('?').unwrap_or((rest, ""));
        // Parameters this version does not know are ignored.
        let relay = query
            .split('&')
            .find_map(|pair| pair.strip_prefix("relay="))
            .map(|host| {
                relay::valid_host(host)
                    .then(|| host.to_owned())
                    .ok_or(InvalidPairingCode)
            })
            .transpose()?;
        if addr.is_empty() && relay.is_none() {
            return Err(InvalidPairingCode);
        }
        Ok(Self {
            addr: addr.to_owned(),
            relay,
            code: code.parse()?,
        })
    }
}

/// What a hub and its devices say to a relay, which joins a device to a hub
/// it cannot reach directly. The relay carries the device's pinned TLS
/// session as opaque bytes; see `docs/relay.md`.
pub mod relay {
    use base64::Engine as _;
    use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
    use serde::{Deserialize, Serialize};
    use sha2::{Digest, Sha256};

    /// The version of the relay protocol, in every path as `/v1/`.
    pub const VERSION: u32 = 1;

    /// Binary message types on a pipe. Between the hub and the relay each
    /// message starts with the connection id, a `u32` big-endian; between
    /// a device and the relay it does not.
    pub const DATA: u8 = 0;
    /// Payload: a `u32` big-endian, the bytes the receiver of this frame
    /// may now send on top of what it was allowed so far.
    pub const CREDIT: u8 = 1;
    /// The most TLS bytes in one [`DATA`] frame.
    pub const MAX_DATA: usize = 64 * 1024;
    /// What each direction of a pipe may send before the first
    /// [`CREDIT`].
    pub const WINDOW: u32 = 256 * 1024;
    /// The receiver grants more credit once it has consumed this much.
    pub const GRANT: u32 = 64 * 1024;

    const ADMIT_CONTEXT: &[u8] = b"mphant-relay-admit-v1\0";
    const REGISTER_CONTEXT: &[u8] = b"mphant-relay-register-v1\0";

    /// What a device presents to the relay: derived one way from the
    /// SHA-256 of its pairing secret, which is all the hub stores. It
    /// opens nothing at the hub.
    pub fn admission(digest: &[u8; 32]) -> [u8; 32] {
        let mut hash = Sha256::new();
        hash.update(ADMIT_CONTEXT);
        hash.update(digest);
        hash.finalize().into()
    }

    /// What the hub gives the relay for each device it admits.
    pub fn verifier(admission: &[u8; 32]) -> [u8; 32] {
        Sha256::digest(admission).into()
    }

    /// The device's `Authorization` header value at the relay.
    pub fn bearer(secret: &str) -> String {
        let digest: [u8; 32] = Sha256::digest(secret.as_bytes()).into();
        format!("Bearer {}", URL_SAFE_NO_PAD.encode(admission(&digest)))
    }

    /// What the hub signs with its certificate's key to register at the
    /// relay `host`: the relay's challenge, bound to the relay's name so it
    /// cannot be passed on to another relay.
    pub fn registration(host: &str, hub: &[u8; 32], nonce: &[u8]) -> Vec<u8> {
        [REGISTER_CONTEXT, host.as_bytes(), b"\0", hub, nonce].concat()
    }

    pub fn encode(bytes: &[u8]) -> String {
        STANDARD.encode(bytes)
    }

    pub fn decode(text: &str) -> Option<Vec<u8>> {
        STANDARD.decode(text).ok()
    }

    /// A relay as it may appear in a pairing link: a host name, an IPv4
    /// address or a bracketed IPv6 one, with an optional port from 1 to
    /// 65535.
    pub fn valid_host(host: &str) -> bool {
        if host.is_empty() || host.len() > 253 {
            return false;
        }
        let (name, port) = split(host);
        let name_ok = match name.strip_prefix('[').and_then(|ip| ip.strip_suffix(']')) {
            Some(ip) => ip.parse::<std::net::Ipv6Addr>().is_ok(),
            None => {
                !name.is_empty()
                    && name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-.".contains(&b))
            }
        };
        name_ok && port.is_none_or(|port| port_number(port).is_some())
    }

    /// A port as written after a host: digits, from 1 to 65535.
    fn port_number(text: &str) -> Option<u16> {
        let port = text.parse::<u16>().ok()?;
        (text.bytes().all(|b| b.is_ascii_digit()) && port != 0).then_some(port)
    }

    /// A relay host as a person may type it: around spaces, with
    /// `wss://` or `https://` in front or `/` behind, which are dropped.
    /// It comes back as a URL names its host, which is how the relay knows
    /// its own name and so what the hub signs: in lower case, and without
    /// the port [`url`] reaches by default. `None` if what is left is not a
    /// [`valid_host`].
    pub fn host(text: &str) -> Option<String> {
        let text = text.trim();
        let text = ["wss://", "https://"]
            .iter()
            .find_map(|scheme| text.strip_prefix(scheme))
            .unwrap_or(text);
        let host = text.trim_end_matches('/').to_ascii_lowercase();
        if !valid_host(&host) {
            return None;
        }
        let (name, port) = split(&host);
        let default = if loopback(name) { 80 } else { 443 };
        match port.and_then(port_number) {
            Some(port) if port == default => Some(name.to_owned()),
            Some(port) => Some(format!("{name}:{port}")),
            None => Some(host),
        }
    }

    /// A host's name and its port, if it has one.
    fn split(host: &str) -> (&str, Option<&str>) {
        match host.rsplit_once(':') {
            Some((name, port)) if !port.contains(']') => (name, Some(port)),
            _ => (host, None),
        }
    }

    /// A relay on this machine, spoken to without TLS.
    fn loopback(name: &str) -> bool {
        name == "localhost"
            || name == "[::1]"
            || name
                .parse::<std::net::Ipv4Addr>()
                .is_ok_and(|ip| ip.is_loopback())
    }

    /// Where the relay `host` serves `path`. A relay on this machine is
    /// spoken to without TLS, for trying one locally; everything else is
    /// `wss`, checked against the web's root certificates. The device's
    /// session runs pinned inside either way.
    pub fn url(host: &str, path: &str) -> String {
        let scheme = if loopback(split(host).0) { "ws" } else { "wss" };
        format!("{scheme}://{host}/v{VERSION}/{path}")
    }

    /// Text messages between the hub and the relay. Unknown ones are
    /// ignored, and so are unknown fields.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(tag = "t", rename_all = "snake_case")]
    pub enum Control {
        /// relay → hub, first: sign this.
        Challenge {
            /// 32 bytes, base64.
            nonce: String,
            #[serde(default)]
            v: u32,
        },
        /// hub → relay: the answer to the challenge and the devices to
        /// admit.
        Register {
            v: u32,
            /// The hub's certificate, DER, base64.
            cert: String,
            /// ECDSA over [`registration`], `r || s`, base64.
            sig: String,
            /// [`verifier`]s, base64.
            admit: Vec<String>,
        },
        /// relay → hub: registration accepted.
        Registered {
            #[serde(default)]
            limits: Limits,
            /// Whether the relay carries remote MCP for this hub: it is
            /// marked as deployed by the hub's owner (`SELF_DEPLOYED`) and
            /// lists the hub in `HUBS`. False from relays older than MCP.
            #[serde(default)]
            mcp: bool,
        },
        /// hub → relay: the devices that may connect now; replaces the
        /// list.
        Admit { set: Vec<String> },
        /// relay → hub: a device was admitted as connection `c`.
        Open { c: u32 },
        /// either way: connection `c` is over.
        Close { c: u32 },
        /// hub → relay, only to a relay that said `mcp` when registered:
        /// whether the relay may pass MCP requests for this hub on. Off
        /// until the hub says on, at every registration. `oauth`: the hub
        /// answers OAuth's routes too, told apart by
        /// [`McpRequest::path`](Control::McpRequest); a relay passes them
        /// on only to a hub that says so.
        Mcp {
            on: bool,
            #[serde(default, skip_serializing_if = "std::ops::Not::not")]
            oauth: bool,
        },
        /// relay → hub: one HTTP request to `/mcp/<hub id>`, or to one of
        /// OAuth's routes beside it, as request `r` (a random u32, unique
        /// among those not yet ended). Header names in lower case; only
        /// those MCP needs are passed on.
        McpRequest {
            r: u32,
            method: String,
            #[serde(default)]
            headers: std::collections::BTreeMap<String, String>,
            #[serde(default)]
            body: String,
            /// Which OAuth route, relative to the hub's public URL:
            /// `/.well-known/oauth-protected-resource`,
            /// `/.well-known/oauth-authorization-server`, `/authorize`,
            /// `/authorize/wait`, `/token` or `/revoke`. None for `/mcp`
            /// itself.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            path: Option<String>,
            /// The raw query string, still encoded, on the two
            /// `/authorize` routes only.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            query: Option<String>,
        },
        /// relay → hub: the client of request `r` went away.
        McpCancel { r: u32 },
        /// hub → relay: the status and headers of the answer to `r`.
        McpHead {
            r: u32,
            status: u16,
            #[serde(default)]
            headers: std::collections::BTreeMap<String, String>,
        },
        /// hub → relay: the next part of the answer's body, at most
        /// [`MCP_CHUNK`] bytes of text.
        McpData { r: u32, data: String },
        /// hub → relay: the answer to `r` is complete.
        McpEnd { r: u32 },
        #[serde(other)]
        Unknown,
    }

    /// The most bytes of body in one [`Control::McpData`], so that the
    /// message stays under the relay's frame limit even with every byte
    /// escaped.
    pub const MCP_CHUNK: usize = 8 * 1024;

    /// Where the relay `host` serves remote MCP for the hub `hub` (its id
    /// in hex): plain HTTP for a relay on this machine, HTTPS otherwise.
    pub fn mcp_url(host: &str, hub: &str) -> String {
        let scheme = if loopback(split(host).0) {
            "http"
        } else {
            "https"
        };
        format!("{scheme}://{host}/mcp/{hub}")
    }

    /// What the relay enforces, as it says at registration.
    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Limits {
        #[serde(default)]
        pub pipes: u32,
        #[serde(default)]
        pub frame: u32,
        /// Bytes a second each pipe may carry each way, averaged over
        /// [`period`](Self::period); none when 0. More ends the pipe.
        #[serde(default)]
        pub rate: u32,
        /// The period the rate is averaged over, in milliseconds;
        /// [`RATE_PERIOD_MS`] when 0.
        #[serde(default)]
        pub period_ms: u32,
    }

    /// The period a relay that does not say averages its rate over.
    pub const RATE_PERIOD_MS: u32 = 10_000;

    impl Limits {
        /// What a pipe may carry each way in any [`period`](Self::period),
        /// if the relay limits it.
        pub fn budget(&self) -> Option<u64> {
            (self.rate > 0).then(|| u64::from(self.rate) * self.period().as_millis() as u64 / 1000)
        }

        pub fn period(&self) -> std::time::Duration {
            let ms = if self.period_ms == 0 {
                RATE_PERIOD_MS
            } else {
                self.period_ms
            };
            std::time::Duration::from_millis(ms.into())
        }
    }

    /// Close codes the relay uses.
    pub mod close {
        /// A frame over the limit.
        pub const TOO_LARGE: u16 = 4400;
        /// The hub's registration failed.
        pub const UNREGISTERED: u16 = 4401;
        /// The device is no longer admitted.
        pub const REVOKED: u16 = 4403;
        /// A newer registration of the same hub took over.
        pub const REPLACED: u16 = 4409;
        /// A pipe went over its rate.
        pub const RATE: u16 = 4429;
    }
}

/// One agent terminal on a machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    /// Stable for the lifetime of the terminal, unlike `pane_id`.
    pub id: String,
    /// herdr pane address, the handle people see in herdr itself.
    pub pane_id: String,
    pub workspace: String,
    /// Harness name as detected by herdr, e.g. `claude` or `codex`.
    pub agent: String,
    /// herdr agent status, e.g. `working`, `blocked`, `idle`.
    pub status: String,
    pub title: Option<String>,
    pub cwd: Option<String>,
    /// Whether the hub reads this agent's conversation, so that
    /// [`Command::SessionChat`] shows it as messages. False from hubs that
    /// do not say.
    #[serde(default)]
    pub chat: bool,
    /// The name of the git repository `cwd` is in, as `git` reads it on the
    /// hub: the main checkout's folder, also for a linked worktree. Absent
    /// outside a repository, and from hubs that do not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    /// The branch checked out there; absent on a detached head.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// When it last did something, in seconds since the Unix epoch, for
    /// the age a list shows. Absent when the hub cannot tell, and from
    /// hubs that do not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_at: Option<u64>,
}

/// A named assistant on a machine. A bot keeps its instructions, memory and
/// conversation whichever engine answers for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bot {
    /// Identifier: 1 to 32 of `a-z`, `0-9` and `-`.
    pub name: String,
    pub title: String,
    /// What answers for the bot: a harness such as `opencode` or `codex`,
    /// or a model provider such as `openai` or `ollama`.
    pub engine: String,
    pub model: Option<String>,
    /// Where the bot works. Its own directory when absent.
    pub cwd: Option<String>,
    /// Whether the bot is working on something right now.
    pub busy: bool,
    pub routines: Vec<Routine>,
    /// The connectors and apps the bot may use, by name. Absent means every
    /// one the hub has, now and later; that is also what a hub older than
    /// the field means.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connectors: Option<Vec<String>>,
    /// The [`BotRole::name`] the bot was made from; absent for a bot made
    /// otherwise, and from hubs older than roles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// Whether the bot's browser is open: a device may watch it
    /// ([`Command::WatchBrowser`]). Absent from hubs before protocol 9.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub browser: bool,
    /// The permission modes the bot can be switched among
    /// ([`Command::SetBotMode`]): only modes in which its harness still
    /// asks before it acts, and only when there are two or more. Absent
    /// from hubs before protocol 13.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modes: Vec<BotMode>,
    /// The [`BotMode::id`] it is in; set when `modes` is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// When it last did something, in seconds since the Unix epoch, for
    /// the age a list shows. Absent when the hub cannot tell, and from
    /// hubs that do not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_at: Option<u64>,
    /// The skills the bot may use, by [`SkillInfo::name`]. Absent means
    /// every one the hub has, now and later; that is also what a hub before
    /// protocol 16 means.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skills: Option<Vec<String>>,
}

/// A skill on the hub: a named procedure, in the `SKILL.md` format, its
/// bots may follow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillInfo {
    pub name: String,
    /// When it applies, as a bot is told it.
    pub description: String,
}

/// A permission mode of a bot's harness, in the harness's own words.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BotMode {
    /// The harness's ACP session mode, e.g. `plan`.
    pub id: String,
    /// What the harness calls it, e.g. `Plan`.
    pub name: String,
}

/// One picture of a bot's browser, sent as [`ServerMessage::BrowserFrame`]
/// and followed by the JPEG itself as one binary message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserFrame {
    pub bot: String,
    /// Counts the frames of the bot's browser; [`Command::FrameSeen`]
    /// names it.
    pub seq: u64,
    /// The picture's size in pixels; [`BrowserInput`] uses these
    /// coordinates.
    pub width: u32,
    pub height: u32,
    /// The page shown.
    pub url: String,
    pub title: String,
}

/// Which mouse button a [`BrowserInput::Pointer`] uses.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointerButton {
    #[default]
    Left,
    Middle,
    Right,
    /// A move with no button held.
    None,
}

/// What a pointer did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointerAction {
    Down,
    Up,
    Move,
}

/// Input from the device that took over a bot's browser
/// ([`Command::BrowserInput`]). Coordinates are pixels of the latest
/// [`BrowserFrame`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BrowserInput {
    /// A press, release or move of the pointer. `clicks` counts the clicks
    /// of a double click on its second press, 1 otherwise.
    Pointer {
        action: PointerAction,
        x: i32,
        y: i32,
        #[serde(default)]
        button: PointerButton,
        #[serde(default = "one")]
        clicks: u32,
    },
    /// Scrolls by `dx`, `dy` pixels at `x`, `y`.
    Wheel { x: i32, y: i32, dx: i32, dy: i32 },
    /// Presses and releases a key named as in the web's `KeyboardEvent.key`:
    /// `Enter`, `Backspace`, `Tab`, `Escape`, `ArrowLeft`, `a`, …
    Key { key: String },
    /// Types text where the focus is.
    Text { text: String },
    /// Opens an address in the tab shown: `https://` or `http://` only.
    Navigate { url: String },
}

fn one() -> u32 {
    1
}

/// A template for a new bot: what it is for, its instructions, the
/// connectors and routines it suggests, and the first thing it does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotRole {
    /// Identifier, same rules as bot names, e.g. `secretary`.
    pub name: String,
    /// What the role is called, e.g. `Secretary`; a new bot's title.
    pub title: String,
    /// One line saying what it helps with.
    #[serde(default)]
    pub summary: String,
    /// The bot's `BOT.md`, in the user's words to the bot.
    #[serde(default)]
    pub instructions: String,
    /// The [`Connector::name`]s a bot of this role may use.
    #[serde(default)]
    pub connectors: Vec<String>,
    /// The routines it suggests, all report-only.
    #[serde(default)]
    pub routines: Vec<Routine>,
    /// What the bot does first when made with `start`, as this hub would
    /// have it now: a task that needs none of the connectors when none of
    /// them is ready here.
    #[serde(default)]
    pub first: String,
}

/// Where a connector stands on a hub. A state this client does not know
/// reads as [`ConnectorState::Unknown`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectorState {
    /// In the catalogue, and not used on this hub.
    NotAdded,
    /// Added, and something it needs is missing: a key
    /// ([`ConnectorSecret::set`]) or the sign-in ([`Connector::signed_in`]).
    NeedsSignIn,
    /// Added, with everything it needs.
    Ready,
    /// Added, and the last attempt to use it failed;
    /// [`Connector::problem`] says why.
    Failing,
    #[serde(other)]
    Unknown,
}

/// Something the user types in once so a connector can work: an API key, or
/// the identity of the OAuth client a sign-in runs under. It is stored in
/// the hub's vault and never sent back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectorSecret {
    /// Names it within the connector: [`Command::SetConnectorSecret`].
    pub key: String,
    /// What to call the field, e.g. `API key`.
    pub label: String,
    /// Where the user gets it, in a sentence or two.
    #[serde(default)]
    pub help: String,
    /// The page where they get it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    /// The connector works without it.
    #[serde(default)]
    pub optional: bool,
    /// Whether the vault holds one.
    pub set: bool,
}

/// A service bots can reach: one of the hub's catalogue, or an app the user
/// wrote into `apps.toml` by hand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Connector {
    /// Identifier: 1 to 32 of `a-z`, `0-9` and `-`.
    pub name: String,
    pub title: String,
    /// One line on what it is for.
    #[serde(default)]
    pub description: String,
    /// What it is, for grouping: `mail`, `calendar`, `notes`, `files`,
    /// `tasks`, `search`, `code`, or anything else.
    #[serde(default)]
    pub kind: String,
    /// Written by hand into `apps.toml`. It is in use, and is changed and
    /// removed there, not with these commands.
    #[serde(default)]
    pub custom: bool,
    pub state: ConnectorState,
    /// With [`ConnectorState::Failing`]: why, in a sentence for the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// What runs for it: a command on the hub's machine, or the address of
    /// the service's own server.
    #[serde(default)]
    pub runs: String,
    /// What has to be installed on the hub's machine for it, if anything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires: Option<String>,
    /// Where the server comes from: its project or documentation page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// What the user has to type in, in the order to ask for it.
    #[serde(default)]
    pub secrets: Vec<ConnectorSecret>,
    /// Signing in happens in a browser: [`Command::SignIn`], once every
    /// secret that is not optional is set.
    #[serde(default)]
    pub oauth: bool,
    /// Whether the hub holds a sign-in for it.
    #[serde(default)]
    pub signed_in: bool,
}

/// Work a bot starts by itself. Exactly one of `at` and `every` is set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Routine {
    /// Identifier within the bot, same rules as bot names.
    pub name: String,
    /// The instruction, in the user's words.
    pub what: String,
    /// Time of day on the hub's machine, `HH:MM`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// Weekdays `at` applies to, `mon` to `sun`. Every day when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub days: Vec<String>,
    /// Interval such as `30m` or `2h`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub every: Option<String>,
    /// The bot changes nothing and only tells the user what it found.
    #[serde(default)]
    pub report: bool,
    /// Last day it runs, `YYYY-MM-DD`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<String>,
}

impl Routine {
    /// The schedule as people read it, e.g. `08:00 mon,fri` or `every 30m`.
    pub fn schedule(&self) -> String {
        match (&self.at, &self.every) {
            (Some(at), _) if self.days.is_empty() => format!("{at} daily"),
            (Some(at), _) => format!("{at} {}", self.days.join(",")),
            (None, Some(every)) => format!("every {every}"),
            (None, None) => "unscheduled".to_owned(),
        }
    }
}

/// Something a bot wants to do that waits for the user's decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Approval {
    pub id: u64,
    /// The bot that asked, when a bot did.
    pub bot: Option<String>,
    /// What would be done, e.g. `mail: send_mail` or the command a harness
    /// wants to run.
    pub title: String,
    /// The exact arguments or input, shortened if very long.
    pub detail: String,
    /// Where it would act, for the user to read: the app's server, the
    /// page the browser is on, or the folder a harness works in. Absent
    /// from hubs that do not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destination: Option<String>,
    /// When it was asked, in seconds since the Unix epoch, for
    /// the age a list shows. Absent when the hub cannot tell, and from
    /// hubs that do not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_at: Option<u64>,
    /// What the request would act on, when the hub can show it: a bot's
    /// browser page with the element marked. Absent when there is nothing
    /// to show, when showing it is never done (a payment page), when it
    /// could not be taken, and from hubs that do not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<ApprovalPicture>,
}

/// A picture on an [`Approval`]: a JPEG of at most
/// [`MAX_APPROVAL_PICTURE_BYTES`], with what it shows already marked in it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApprovalPicture {
    /// The JPEG, base64 (standard alphabet, padded).
    pub jpeg: String,
    /// Its size in pixels.
    pub width: u32,
    pub height: u32,
}

impl std::fmt::Debug for ApprovalPicture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ApprovalPicture")
            .field("jpeg", &format_args!("<{} base64 chars>", self.jpeg.len()))
            .field("width", &self.width)
            .field("height", &self.height)
            .finish()
    }
}

/// Who a [`ChatMessage`] is from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    User,
    /// An instruction from one of the bot's routines.
    Routine,
    Bot,
    /// Something the bot did, e.g. a command it ran or a tool it called.
    Action,
    /// Why the bot could not answer, in words for the user. What kind of
    /// trouble it is and what helps is in [`ChatMessage::problem`].
    Problem,
}

/// What kind of trouble kept a bot from answering. A hub may know kinds
/// this client does not; those read as [`ProblemKind::Unknown`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProblemKind {
    /// The harness is not installed on the hub's machine.
    NotInstalled,
    /// The harness needs the user to sign in to it.
    SignIn,
    /// No API key for the provider is in the vault.
    KeyMissing,
    /// The provider did not accept the API key.
    KeyRefused,
    /// The account is out of credit or over its plan's usage limit.
    Quota,
    /// Too many requests for the moment.
    RateLimited,
    /// The engine could not be reached, or the connection broke.
    Network,
    /// The harness or its provider is not responding, failed, or is overloaded.
    Unavailable,
    /// The provider does not know the model the bot is set to use.
    UnknownModel,
    /// The model declined to answer.
    Refused,
    /// The reply ran into a length or step limit.
    CutShort,
    /// Something the bot tried to do failed and it gave no answer.
    Tool,
    /// The bot was stopped before it finished.
    Stopped,
    #[serde(other)]
    Unknown,
}

/// What the user can do about a problem besides trying again. A fix this
/// client does not know reads as [`Fix::Other`]: offer nothing for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fix {
    /// Install the harness on the hub's machine.
    Install,
    /// Sign in to the harness on the hub's machine.
    SignIn,
    /// Store an API key: [`Command::SetSecret`] under [`Problem::secret`].
    AddKey,
    /// Give the bot another engine or model: [`Command::EditBot`]. For a
    /// problem on a voice call, choose another voice model.
    ChangeEngine,
    #[serde(other)]
    Other,
}

/// What a [`Role::Problem`] message is about. Its text is the sentence to
/// show; the technical detail stays on the hub and is read with
/// [`Command::ProblemDetail`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Problem {
    pub kind: ProblemKind,
    /// Whether the same message can succeed if it is simply sent again.
    /// [`Command::Retry`] works either way, e.g. after the fix was applied.
    pub retry: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix: Option<Fix>,
    /// With [`Fix::AddKey`]: the name of the vault secret the key goes under.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret: Option<String>,
    /// True when the problem ended a voice call rather than a chat turn.
    /// Such a problem ended no message, so [`Command::Retry`] refuses it.
    /// Absent from hubs that do not say, which reads as a chat turn.
    #[serde(default)]
    pub voice: bool,
}

/// What a line the hub itself wrote into a conversation is about. Such a
/// line has the role [`Role::Action`], so a client that does not know marks
/// shows it as one more thing that happened; one that does shows it quietly,
/// apart from what the bot did. A mark this client does not know reads as
/// [`Mark::Other`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mark {
    /// Another engine or model answers from here on; the text says which,
    /// e.g. `Now answered by DeepSeek (deepseek-flash).` The conversation
    /// goes on: the new engine was given what was said so far.
    EngineChanged,
    /// The user denied what the bot asked to do; the text says what, e.g.
    /// `You denied rm -rf build`. It is the user's decision, not a failed
    /// action, and older clients show it as a done action.
    Denied,
    #[serde(other)]
    Other,
}

/// One entry of a bot's conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    /// Position in the conversation, growing with every message.
    pub seq: u64,
    /// Seconds since the Unix epoch.
    pub at: i64,
    pub role: Role,
    pub text: String,
    /// False while the bot is still writing or the action still runs.
    pub done: bool,
    /// The action did not succeed. Only actions fail; a bot that cannot
    /// answer says so in a [`Role::Problem`] message.
    #[serde(default)]
    pub failed: bool,
    /// Set on [`Role::Problem`] messages by hubs that classify them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<Problem>,
    /// Set on lines the hub wrote itself rather than the bot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<Mark>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineKind {
    /// A coding harness with its own tools, sign-in and model settings.
    Harness,
    /// A model called directly; a bot on it needs a model name.
    Provider,
    /// An agent its vendor runs, with its own tools and session there
    /// (OpenAI's Agents API); a bot on it made from a device needs a model
    /// name too. Apps built before it cannot read an engine list that
    /// has one.
    Remote,
}

/// An engine a bot can be given.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineChoice {
    pub name: String,
    pub kind: EngineKind,
    /// Whether it can answer right now: the harness is installed on the
    /// hub's machine, or the provider's key is in the vault.
    pub ready: bool,
    /// What a bot on it can do. Absent from hubs older than the field,
    /// where it reads as nothing.
    #[serde(default)]
    pub capabilities: Capabilities,
}

/// What an engine can do for a bot, declared by the hub so the apps show
/// it as it is rather than guess from the engine's name.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Capabilities {
    /// Runs commands on the hub's machine.
    pub shell: bool,
    /// Reads and writes files in the bot's working directory, and takes
    /// settings, tools and hooks from the files it finds there.
    pub files: bool,
    /// Brings tools of its own beyond the ones the hub gives it.
    pub own_tools: bool,
    /// Keeps its own session across turns, which the hub resumes; without
    /// it the hub sends the conversation again each turn.
    pub resumes: bool,
    /// Takes images in a message.
    pub images: bool,
    /// Uses a computer's screen, pointer and keyboard.
    pub computer_use: bool,
    /// Asks the user, through the hub's approvals, before it runs a
    /// command, changes or deletes a file, or reaches the network. False
    /// for a harness that acts on its own judgement: what it does then does
    /// not wait for anyone.
    pub asks_before_acting: bool,
}

/// Samples per second of call audio, in both directions.
pub const CALL_SAMPLE_RATE: u32 = 24_000;

/// The speech-to-speech model a hub uses for voice calls.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceSettings {
    /// A provider with a realtime voice API: `openai` or `xai`.
    pub engine: String,
    pub model: String,
    /// The provider's name for the voice, e.g. `marin` or `eve`.
    pub voice: String,
}

/// One usage window of an engine's account, e.g. Claude's five hours, as
/// the engine last recorded it on the hub's machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageWindow {
    /// How long the window runs: 300 for five hours, 10080 for a week.
    pub minutes: u32,
    /// The models it alone counts, e.g. `Opus`; absent when it counts all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub models: Option<String>,
    /// How much of it is used, in percent from 0 to 100.
    pub used_percent: u8,
    /// Unix seconds when it starts over, when known. A window that started
    /// over since the engine recorded it reads as unused, without this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<u64>,
}

/// What an engine last recorded of its account's usage windows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineUsage {
    /// The engine as in [`EngineChoice::name`] and [`Session::agent`],
    /// e.g. `claude` or `codex`.
    pub engine: String,
    /// Unix seconds when the engine recorded these numbers.
    pub as_of: u64,
    /// Shortest window first.
    pub windows: Vec<UsageWindow>,
}

/// Sent by a client. The hub answers every request with exactly one
/// [`ServerMessage::Done`], [`ServerMessage::Text`] or
/// [`ServerMessage::Failed`] carrying the same `id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub id: u64,
    #[serde(flatten)]
    pub command: Command,
}

/// `session` is a [`Session::id`], `bot` a [`Bot::name`]. Commands that
/// change something or make a bot act need a device with control access; a
/// read-only device can read terminals, conversations, instructions, memory
/// and settings, and export a bot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    /// Submits a prompt to the agent.
    Prompt {
        session: String,
        text: String,
    },
    /// Presses keys in the agent's terminal, e.g. `enter`, `esc`, `1`.
    Keys {
        session: String,
        keys: Vec<String>,
    },
    /// Opens a session in herdr on the hub's machine: a workspace in `cwd`,
    /// an existing absolute directory, in front of herdr, running
    /// `harness`, a kind of agent herdr knows (`claude`, `codex`,
    /// `opencode`, `omp`, ...), or a plain shell without one. Answered with
    /// [`ServerMessage::SessionOpened`] once the harness is ready or waits
    /// on a question. A plain shell is no agent and so not in the session
    /// list. With `text`, the hub then submits it as the first message,
    /// unless the harness asks something first
    /// ([`ServerMessage::SessionOpened`]'s `unsent`).
    NewSession {
        cwd: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        harness: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
    /// What the session waits for, read from its terminal now. Answered
    /// with [`ServerMessage::Question`]. Read-only devices may ask.
    Question {
        session: String,
    },
    /// Presses `keys` in the session's terminal if it still shows the
    /// question `seen` ([`Question::seen`]), read again first: answered
    /// with [`ServerMessage::Done`] once pressed. When the question changed,
    /// was answered elsewhere or cannot be read, nothing is pressed and the
    /// answer is [`ServerMessage::Question`] with what it shows now.
    Answer {
        session: String,
        seen: String,
        keys: Vec<String>,
    },
    /// Reads the last `lines` lines of the agent's terminal.
    Read {
        session: String,
        lines: u32,
    },
    /// Opens a shell in a new herdr pane to the right of the session's
    /// pane, in its workspace and working directory, and focuses it.
    OpenPane {
        session: String,
    },
    /// Lists one folder of the session's working folder: `path` is relative
    /// to it, empty for the working folder itself, and may not leave it
    /// (`..`, an absolute path, a link pointing out). In a git repository
    /// what git ignores is left out, and `.git` always. Answered with
    /// [`ServerMessage::Files`]. Read-only devices may ask.
    Files {
        session: String,
        #[serde(default)]
        path: String,
    },
    /// Reads a text file in the session's working folder, `path` as in
    /// [`Command::Files`]. Answered with [`ServerMessage::FileText`].
    ReadFile {
        session: String,
        path: String,
    },
    /// The changes in the session's working folder as unified diffs:
    /// without `turn`, the working tree against `HEAD`, untracked files
    /// included; with it, what changed during that [`DiffTurn`]. Only in a
    /// git repository. Answered with [`ServerMessage::Diff`].
    Diff {
        session: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        turn: Option<u32>,
    },
    /// Defines a bot. `engine` names a harness (`opencode`, `codex`, ...) or
    /// a model provider (`openai`, `ollama`, ...); a provider needs `model`.
    /// `cwd` must be an existing absolute directory. Answered with
    /// [`ServerMessage::Text`], one sentence to show, when the engine does
    /// not ask before it acts ([`Capabilities::asks_before_acting`]).
    CreateBot {
        name: String,
        title: String,
        engine: String,
        model: Option<String>,
        cwd: Option<String>,
        instructions: String,
    },
    /// Deletes a bot's definition, memory and conversation.
    RemoveBot {
        bot: String,
    },
    /// Says something to a bot. The reply arrives as [`ServerMessage::Chat`]
    /// messages; a bot that is busy takes it up afterwards.
    Say {
        bot: String,
        text: String,
    },
    /// Asks for the last `limit` messages of a bot's conversation.
    History {
        bot: String,
        limit: u32,
    },
    /// Interrupts what the bot is doing right now.
    Stop {
        bot: String,
    },
    /// Starts the bot's conversation over. Its memory file stays.
    NewChat {
        bot: String,
    },
    /// Has the bot answer again the message that ended in a problem, without
    /// the user saying it again. `problem` is the `seq` of the
    /// [`Role::Problem`] message, or absent for the latest one. While that
    /// problem is still the last message of the conversation, the answer
    /// simply follows it. If more was said since, the original message is
    /// first repeated at the end of the conversation, so that the answer
    /// stands below what it answers. Answered with
    /// [`ServerMessage::Retrying`]. A problem on a voice call ended no
    /// message and cannot be retried.
    Retry {
        bot: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        problem: Option<u64>,
    },
    /// Reads the technical detail the hub kept for a problem, with anything
    /// that looks like a key or token removed. `problem` is the `seq` of the
    /// [`Role::Problem`] message, or absent for the latest one. Read-only
    /// devices may ask. Answered with [`ServerMessage::Text`].
    ProblemDetail {
        bot: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        problem: Option<u64>,
    },
    /// Replaces a bot's title, engine, model, working directory and
    /// instructions. Its memory, routines and conversation stay. Answered
    /// like [`Command::CreateBot`].
    EditBot {
        bot: String,
        title: String,
        engine: String,
        model: Option<String>,
        cwd: Option<String>,
        instructions: String,
    },
    /// Reads a bot's instructions.
    Instructions {
        bot: String,
    },
    /// Lists the engines a bot on this hub can have.
    Engines,
    /// Reads how much of each engine's usage windows is used, from what the
    /// engines recorded on the hub's machine. Answered with
    /// [`ServerMessage::Usage`]; nothing is asked of the engines to learn
    /// it, so the numbers are as old as their last turn.
    Usage,
    /// Stores a secret in the hub's vault, e.g. the API key of the provider
    /// with that name. Secrets cannot be read back. Bots cannot do this.
    SetSecret {
        name: String,
        secret: String,
    },
    /// Which speech-to-speech model this hub uses for calls.
    Voice,
    /// Chooses the voice model, or none. Bots cannot do this.
    SetVoice {
        voice: Option<VoiceSettings>,
    },
    /// Starts a voice call with a bot on this connection, which carries one
    /// call at a time. From then on the client sends what the microphone
    /// hears and receives what the bot says as binary messages of raw audio
    /// ([`CALL_SAMPLE_RATE`], mono, 16-bit little-endian), until
    /// [`Command::EndCall`] or [`ServerMessage::CallEnded`].
    StartCall {
        bot: String,
    },
    EndCall,
    /// Shows a notice on every connected device, this one included.
    /// Answered with [`ServerMessage::Done`] naming the notice, which tells
    /// it from another device's notice with the same words.
    Notify {
        title: String,
        body: String,
    },
    /// Adds a routine to a bot, replacing the one with the same name.
    SetRoutine {
        bot: String,
        routine: Routine,
    },
    RemoveRoutine {
        bot: String,
        routine: String,
    },
    /// Lists the apps configured on the hub, one name per line.
    Apps,
    /// Describes an app's tools as JSON: name, description, input schema.
    AppTools {
        app: String,
    },
    /// Calls a tool of an app. `arguments` is a JSON object. Depending on
    /// the app's rules the call runs at once, waits for the user to decide
    /// (see [`ServerMessage::Approvals`]), or is refused.
    AppCall {
        app: String,
        tool: String,
        arguments: String,
    },
    /// Describes the tools of the bot whose login sends it, as a JSON list
    /// of MCP tool descriptions (`name`, `description`, `inputSchema`): the
    /// hub's own (`remember`, `notify`, routines, coding agents) and
    /// `<app>__<tool>` for each app the bot may use. What `mph mcp` serves
    /// a harness. Only a bot's own login.
    BotTools,
    /// Calls one of [`Command::BotTools`] as the bot whose login sends it,
    /// judged as a provider bot's tool call is: an app's tool like
    /// [`Command::AppCall`]. `arguments` is a JSON object.
    BotTool {
        name: String,
        arguments: String,
    },
    /// Answers a pending approval. Bots cannot decide.
    Decide {
        approval: u64,
        allow: bool,
    },
    /// Reads what a bot remembers, its `MEMORY.md`.
    Memory {
        bot: String,
    },
    /// Replaces what a bot remembers, at most [`MAX_NOTES_BYTES`]. A
    /// harness is told at the start of its next conversation, a provider's
    /// model with the next message.
    SetMemory {
        bot: String,
        text: String,
    },
    /// Reads the facts about the user that every bot on the hub is told,
    /// its `USER.md`.
    UserNotes,
    /// Replaces them, at most [`MAX_NOTES_BYTES`].
    SetUserNotes {
        text: String,
    },
    /// Packs a bot into one archive on the hub and offers it for download:
    /// the answer is a [`ServerMessage::Transfer`], read with
    /// [`Command::Pull`]. A connection holds one transfer at a time; a new
    /// one replaces it.
    ExportBot {
        bot: String,
    },
    /// Asks for the piece of a download that starts at `offset`. The answer
    /// is a [`ServerMessage::Chunk`] and, right after it, one binary message
    /// with that piece: at most [`TRANSFER_CHUNK_BYTES`], less only at the
    /// end of the archive.
    Pull {
        transfer: u64,
        offset: u64,
    },
    /// Announces an archive of `bytes` bytes, at most
    /// [`MAX_ARCHIVE_BYTES`], that this device will send with
    /// [`Command::Push`]. The answer is a [`ServerMessage::Transfer`].
    Upload {
        bytes: u64,
    },
    /// The next piece of an upload. Its bytes follow this request as one
    /// binary message of at most [`TRANSFER_CHUNK_BYTES`], with nothing in
    /// between.
    Push {
        transfer: u64,
    },
    /// Makes a bot from a completely uploaded archive. The answer is a
    /// [`ServerMessage::Imported`], or a [`ServerMessage::Untrusted`] when
    /// the archive asks for more than was vouched for. The upload is used
    /// up either way.
    ImportBot {
        transfer: u64,
        /// The bot's name here; the one in the archive when absent.
        #[serde(default)]
        name: Option<String>,
        /// Take the place of a bot with that name, which is deleted.
        #[serde(default)]
        replace: bool,
        /// The user vouches for the archive: it may name the program or
        /// address that answers for the bot, and bring files into the
        /// directory a harness works in. Bots cannot vouch.
        #[serde(default)]
        trust: bool,
    },
    /// Drops a transfer and what the hub holds for it. Transfers also end
    /// with their connection.
    EndTransfer {
        transfer: u64,
    },
    /// Reads the last `limit` messages of a session's conversation, as its
    /// harness wrote them into its transcript, and follows it on this
    /// connection: changes arrive as [`ServerMessage::SessionChat`] and
    /// [`ServerMessage::SessionCleared`] until [`Command::LeaveSessionChat`]
    /// or the connection ends. Answered with
    /// [`ServerMessage::SessionHistory`], which replaces whatever the client
    /// held for the session: message numbers start over with each reading.
    /// Only for a session whose [`Session::chat`] is true; read-only
    /// devices may ask.
    SessionChat {
        session: String,
        limit: u32,
    },
    /// Stops following a session's conversation on this connection.
    LeaveSessionChat {
        session: String,
    },
    /// Lists the hub's catalogue of connectors with where each stands, and
    /// the apps written by hand. Read-only devices may ask. Answered with
    /// [`ServerMessage::Connectors`].
    Connectors,
    /// Starts using a connector of the catalogue on this hub. Bots cannot
    /// do this, nor any of the commands that follow.
    AddConnector {
        connector: String,
    },
    /// Stops a connector's server and takes it away from every bot. With
    /// `forget`, what the vault holds for it alone goes too: its keys and
    /// its sign-in.
    RemoveConnector {
        connector: String,
        #[serde(default)]
        forget: bool,
    },
    /// Stores what the user typed for [`ConnectorSecret::key`] in the
    /// hub's vault. It cannot be read back.
    SetConnectorSecret {
        connector: String,
        key: String,
        secret: String,
    },
    /// Starts signing in to a connector's service in a browser. The answer
    /// is a [`ServerMessage::SignIn`] with the page to open;
    /// [`Command::AwaitSignIn`] tells how it ended. A new sign-in for the
    /// same connector takes the place of one still under way.
    SignIn {
        connector: String,
    },
    /// Hands the hub the address the service sent the browser to at the
    /// end of a sign-in, for a browser that is not on the hub's machine
    /// and so could not deliver it itself: see [`ServerMessage::SignIn`].
    FinishSignIn {
        connector: String,
        redirect: String,
    },
    /// Waits until the sign-in under way for a connector has ended:
    /// answered with [`ServerMessage::Done`] once the hub holds the
    /// sign-in, or [`ServerMessage::Failed`] with why not. That can take
    /// as long as the user takes, up to [`ServerMessage::SignIn::expires`].
    AwaitSignIn {
        connector: String,
    },
    /// Starts the connector's server and asks it for its tools, to see
    /// that it works: [`ServerMessage::Done`], or [`ServerMessage::Failed`]
    /// with a sentence for the user, which is then also the connector's
    /// [`Connector::problem`]. The first time, a server may have to be
    /// downloaded, which can take minutes.
    CheckConnector {
        connector: String,
    },
    /// Chooses the connectors and apps a bot may use; `None` gives it
    /// every one the hub has, now and later. Bots cannot do this.
    SetBotConnectors {
        bot: String,
        connectors: Option<Vec<String>>,
    },
    /// Lists the roles a new bot can start from. Answered with
    /// [`ServerMessage::Roles`]. Read-only devices may ask.
    Roles,
    /// Makes a bot from the role `role`: its title, instructions, the
    /// connectors it may use and the routines named in `routines` (every
    /// one of the role's when absent). `name` is the role's name when
    /// absent, with `-2`, `-3`, … when that is taken; `title` the role's
    /// title. A `name` that a bot has is refused with
    /// [`Refusal::NameTaken`] (protocol 10; before, the sentence alone said
    /// so). Without `engine` the hub chooses one: the engine (and model)
    /// most bots on the hub have, if it is ready, else an installed harness
    /// that asks before it acts; it fails when none is. `about` is what the
    /// user said they want from it, in their own words, added to the
    /// instructions. With `start`, the hub then says [`BotRole::first`] to
    /// the bot as the user. Answered with [`ServerMessage::BotCreated`].
    CreateBotFromRole {
        role: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        engine: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        about: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        routines: Option<Vec<String>>,
        #[serde(default)]
        start: bool,
    },
    /// The conversation with `bot` was seen on this device down to its
    /// message `seq`: it was on screen, scrolled to its end, while the app
    /// was in front. Reported again whenever that end changes while it is
    /// seen. The hub tells every device with [`ServerMessage::Seen`], so
    /// they clear their notifications of replies and routine results up to
    /// `seq`, and with [`ServerMessage::NoticesSeen`] for the bot's notices
    /// that arrived before, which count as seen too. Read-only devices may
    /// report; bots may not.
    Seen {
        bot: String,
        seq: u64,
    },
    /// The notice with this [`ServerMessage::Notice`] `id` was seen on this
    /// device: its notification was opened, or the notice was shown in the
    /// app while it was in front. The hub tells every device with
    /// [`ServerMessage::NoticesSeen`]. Read-only devices may report; bots
    /// may not.
    SeenNotice {
        notice: u64,
    },
    /// Asks the hub to say which relay it uses, now and whenever that
    /// changes, with [`ServerMessage::Relay`] for as long as this
    /// connection lasts. Any device may ask.
    FollowRelay,
    /// Shows the bot's open browser on this connection: the tab it uses,
    /// as [`ServerMessage::BrowserFrame`]s each followed by its JPEG. The
    /// next frame comes only after [`Command::FrameSeen`] for this one, so
    /// a slow device gets fewer frames, never a queue. Ends with
    /// [`Command::LeaveBrowser`], [`ServerMessage::BrowserClosed`] or the
    /// connection; a connection watches one browser at a time. Read-only
    /// devices may watch; bots may not.
    WatchBrowser {
        bot: String,
    },
    /// Stops the frames of the bot's browser on this connection.
    LeaveBrowser {
        bot: String,
    },
    /// The frame `seq` of the bot's browser was shown; the next may come.
    FrameSeen {
        bot: String,
        seq: u64,
    },
    /// Takes the bot's browser over, opening it if it is closed: the bot's
    /// browser calls wait until [`Command::HandBack`], until this
    /// connection ends, or for at most 15 minutes. How the user signs in
    /// to a site for the bot, types a card number, or solves a captcha.
    /// Bots cannot.
    TakeOver {
        bot: String,
    },
    /// Input into the bot's browser, from the connection that took it
    /// over.
    BrowserInput {
        bot: String,
        input: BrowserInput,
    },
    /// Gives the browser back to the bot.
    HandBack {
        bot: String,
    },
    /// Closes the bot's browser and deletes its profile: every site it was
    /// signed in to forgets it. Bots cannot.
    ForgetBrowser {
        bot: String,
    },
    /// Puts the bot's harness in one of its [`Bot::modes`] from its next
    /// turn on.
    SetBotMode {
        bot: String,
        mode: String,
    },
    /// Lists the skills on the hub, by name; to a bot, those it may use.
    /// Answered with [`ServerMessage::Skills`]. Read-only devices may ask.
    Skills,
    /// Chooses the skills a bot may use, by name; `None` gives it every
    /// one the hub has, now and later, and an empty list none. Names need
    /// not be of skills the hub has yet. Bots cannot do this.
    SetBotSkills {
        bot: String,
        skills: Option<Vec<String>>,
    },
}

impl Command {
    /// The first [`PROTOCOL_VERSION`] that knows this command. A hub that
    /// announced an older one closes the connection on it, so clients check
    /// before sending.
    pub fn since(&self) -> u32 {
        match self {
            Self::Memory { .. }
            | Self::SetMemory { .. }
            | Self::UserNotes
            | Self::SetUserNotes { .. }
            | Self::ExportBot { .. }
            | Self::Pull { .. }
            | Self::Upload { .. }
            | Self::Push { .. }
            | Self::ImportBot { .. }
            | Self::EndTransfer { .. } => 1,
            Self::SessionChat { .. } | Self::LeaveSessionChat { .. } => 2,
            Self::Connectors
            | Self::AddConnector { .. }
            | Self::RemoveConnector { .. }
            | Self::SetConnectorSecret { .. }
            | Self::SignIn { .. }
            | Self::FinishSignIn { .. }
            | Self::AwaitSignIn { .. }
            | Self::CheckConnector { .. }
            | Self::SetBotConnectors { .. } => 3,
            Self::Seen { .. } | Self::SeenNotice { .. } => 4,
            Self::Roles | Self::CreateBotFromRole { .. } => ROLES_SINCE,
            Self::BotTools | Self::BotTool { .. } => BOT_TOOLS_SINCE,
            Self::FollowRelay => RELAY_HOSTS_SINCE,
            Self::WatchBrowser { .. }
            | Self::LeaveBrowser { .. }
            | Self::FrameSeen { .. }
            | Self::TakeOver { .. }
            | Self::BrowserInput { .. }
            | Self::HandBack { .. }
            | Self::ForgetBrowser { .. } => BROWSER_SINCE,
            Self::NewSession { text: Some(_), .. }
            | Self::Question { .. }
            | Self::Answer { .. } => QUESTION_SINCE,
            Self::NewSession { .. } => NEW_SESSION_SINCE,
            Self::Usage => USAGE_SINCE,
            Self::OpenPane { .. } => OPEN_PANE_SINCE,
            Self::SetBotMode { .. } => BOT_MODE_SINCE,
            Self::Files { .. } | Self::ReadFile { .. } | Self::Diff { .. } => FILES_SINCE,
            Self::Skills | Self::SetBotSkills { .. } => SKILLS_SINCE,
            _ => 0,
        }
    }
}

/// Sent by the hub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMessage {
    /// The first message on every connection.
    Welcome {
        /// Whether this device may do more than watch and read.
        control: bool,
        /// The herdr socket the hub follows. A client on the hub's own
        /// machine attaches to agents through it.
        herdr_socket: String,
        /// The hub's [`PROTOCOL_VERSION`]; 0 from hubs older than the field.
        #[serde(default)]
        protocol: u32,
        /// What the hub can do beyond its [`PROTOCOL_VERSION`], by name,
        /// e.g. [`FEATURE_RELAY`]. Empty from hubs older than the field.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        features: Vec<String>,
    },
    /// The full session list of the hub's machine, ordered by workspace.
    /// Sent on connect and again whenever it changes. `online` is false while
    /// the hub cannot reach herdr; `sessions` is then empty.
    Sessions {
        machine: String,
        online: bool,
        sessions: Vec<Session>,
    },
    /// Every bot on the hub's machine. Sent on connect and again whenever
    /// it changes. When a command changes it, the device that sent the
    /// command hears the new list before the command's answer, so the list
    /// that follows an answer already holds the change. Older hubs may send
    /// it after the answer.
    Bots {
        bots: Vec<Bot>,
    },
    /// Something a bot or device wants the user to see now. Not replayed to
    /// devices that connect later.
    Notice {
        /// The bot that sent it, when a bot did.
        bot: Option<String>,
        title: String,
        body: String,
        /// Names the notice in [`Command::SeenNotice`] and
        /// [`ServerMessage::NoticesSeen`]; unique on its hub, also across
        /// restarts. 0 from hubs older than protocol 4, whose notices are
        /// never reported seen.
        #[serde(default)]
        id: u64,
    },
    /// The conversation with `bot` was seen on some device down to its
    /// message `seq` ([`Command::Seen`]): clear the notifications of its
    /// messages up to there. Sent on connect for every bot whose
    /// conversation was seen, and whenever that grows. A conversation that
    /// is started over ([`ServerMessage::Cleared`]) starts unseen.
    Seen {
        bot: String,
        seq: u64,
    },
    /// These notices were seen on some device ([`Command::SeenNotice`], or
    /// their bot's conversation was seen after they arrived): clear their
    /// notifications. Sent as it happens, and on connect for the notices
    /// seen most recently.
    NoticesSeen {
        notices: Vec<u64>,
    },
    /// Everything that waits for the user's decision. Sent on connect and
    /// again whenever it changes. When a command changes it, such as
    /// [`Command::Decide`], the device that sent the command hears the new
    /// list before the command's answer, so the list that follows an answer
    /// already holds the change. Older hubs may send it after the answer.
    Approvals {
        approvals: Vec<Approval>,
    },
    /// The relay the hub uses (`mphd relay`), `host` or `host:port`; none
    /// when it uses none. Sent after [`Command::FollowRelay`] and again
    /// whenever it changes. The device tries it when the hub's address does
    /// not answer. A relay only ever carries the pinned session, so the
    /// host is trusted with nothing but availability.
    Relay {
        #[serde(default)]
        host: Option<String>,
    },
    /// A new message in a bot's conversation, or a newer version of one
    /// already sent: a message with a known `seq` replaces the old one.
    Chat {
        bot: String,
        message: ChatMessage,
    },
    /// The bot finished answering the message `seq`, successfully or not.
    /// Sent after the last [`ServerMessage::Chat`] of that answer.
    Answered {
        bot: String,
        seq: u64,
    },
    /// The bot's conversation was started over; forget its messages.
    Cleared {
        bot: String,
    },
    /// Answers [`Command::History`], oldest first.
    History {
        id: u64,
        messages: Vec<ChatMessage>,
    },
    /// Answers [`Command::SessionChat`], oldest first. A message that is
    /// not `done` is a step still running, or waiting for the user while
    /// the session's status is `blocked`.
    SessionHistory {
        id: u64,
        session: String,
        messages: Vec<ChatMessage>,
    },
    /// A new message in a followed session's conversation, or a newer
    /// version of one already sent: a known `seq` replaces the old one.
    SessionChat {
        session: String,
        message: ChatMessage,
    },
    /// Forget the followed session's messages. Sent when the user started a
    /// new conversation in the terminal, rewound the conversation (Codex
    /// goes on in a new rollout file), or its transcript was replaced.
    /// The messages still in the conversation then arrive again as
    /// [`ServerMessage::SessionChat`] with the `seq` they had, followed by
    /// new ones.
    SessionCleared {
        session: String,
    },
    /// Answers [`Command::Engines`].
    Engines {
        id: u64,
        engines: Vec<EngineChoice>,
    },
    /// Answers [`Command::Usage`]: the engines that recorded any.
    Usage {
        id: u64,
        engines: Vec<EngineUsage>,
    },
    /// Answers [`Command::Files`]: folders first, then files, each by name.
    /// `truncated` when the folder held more than [`MAX_FOLDER_ENTRIES`].
    Files {
        id: u64,
        path: String,
        entries: Vec<FileEntry>,
        #[serde(default)]
        truncated: bool,
    },
    /// Answers [`Command::ReadFile`].
    FileText {
        id: u64,
        path: String,
        /// In bytes.
        size: u64,
        body: FileBody,
    },
    /// Answers [`Command::Diff`]: the changed files, and the turns the hub
    /// can show the changes of, oldest first.
    Diff {
        id: u64,
        files: Vec<FileDiff>,
        turns: Vec<DiffTurn>,
    },
    /// Answers [`Command::Retry`]: the bot is answering the message `seq`
    /// again, and [`ServerMessage::Answered`] with that `seq` follows.
    Retrying {
        id: u64,
        seq: u64,
    },
    /// Answers [`Command::Voice`]. Absent while no voice model is chosen.
    Voice {
        id: u64,
        voice: Option<VoiceSettings>,
    },
    /// The user started speaking over the bot: drop the audio not played
    /// yet.
    CallInterrupted,
    /// The call on this connection is over. `reason` says why when the
    /// client did not end it itself.
    CallEnded {
        reason: Option<String>,
    },
    /// Answers [`Command::ExportBot`] and [`Command::Upload`]: the handle
    /// for the archive and its size.
    Transfer {
        id: u64,
        transfer: u64,
        bytes: u64,
    },
    /// Answers [`Command::Pull`]. The next binary message on the connection
    /// is the piece, `bytes` long.
    Chunk {
        id: u64,
        bytes: u32,
    },
    /// Answers [`Command::ImportBot`]: the bot exists now. `notes` tell the
    /// user what they should know about it, one sentence each.
    Imported {
        id: u64,
        bot: String,
        notes: Vec<String>,
    },
    /// Answers [`Command::ImportBot`]: nothing was imported, because the
    /// archive asks for what `reasons` say and only the user can vouch for
    /// that. Show them, and repeat the command with `trust` if the user
    /// agrees.
    Untrusted {
        id: u64,
        reasons: Vec<String>,
    },
    /// Answers [`Command::Connectors`]: the catalogue in its own order,
    /// then the apps written by hand.
    Connectors {
        id: u64,
        connectors: Vec<Connector>,
    },
    /// Answers [`Command::Roles`], in the hub's order.
    Roles {
        id: u64,
        roles: Vec<BotRole>,
    },
    /// Answers [`Command::CreateBotFromRole`]: the bot's name, and
    /// sentences the user should read, e.g. that its engine does not ask
    /// before it acts.
    BotCreated {
        id: u64,
        bot: String,
        notes: Vec<String>,
    },
    /// Answers [`Command::NewSession`]: the [`Session::id`] of its terminal.
    /// When the first message was not sent, why, in a sentence to show
    /// beside it, e.g. that the harness asks something first; the session
    /// is open all the same.
    SessionOpened {
        id: u64,
        session: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unsent: Option<String>,
    },
    /// Answers [`Command::Question`] and an [`Command::Answer`] that did
    /// not press its keys: what the session asks now. `None` when it waits
    /// for nothing, or its screen cannot be read.
    Question {
        id: u64,
        session: String,
        question: Option<Question>,
    },
    /// One picture of a bot's browser this connection watches
    /// ([`Command::WatchBrowser`]). The next binary message on the
    /// connection is the JPEG, `bytes` long.
    BrowserFrame {
        #[serde(flatten)]
        frame: BrowserFrame,
        bytes: u32,
    },
    /// The bot's browser this connection watched was closed; no more
    /// frames come.
    BrowserClosed {
        bot: String,
    },
    /// Answers [`Command::SignIn`]. Open `url` in a browser.
    ///
    /// With `code`, the page asks for that code and nothing else is needed:
    /// show it, and wait.
    ///
    /// Without, the service ends by sending the browser to `redirect`, an
    /// address on the hub's own machine. A browser there delivers it by
    /// itself. A browser anywhere else cannot reach it: the device then
    /// hands the whole address it was sent to, with everything after the
    /// `?`, to [`Command::FinishSignIn`]. It gets that address by listening
    /// on the same port itself while the browser is open, or from the user,
    /// who copies it out of the page that failed to load.
    SignIn {
        id: u64,
        url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        redirect: Option<String>,
        /// Seconds until the hub gives up on this sign-in.
        expires: u32,
    },
    /// Answers [`Command::Skills`], by name.
    Skills {
        id: u64,
        skills: Vec<SkillInfo>,
    },
    /// The command succeeded.
    Done {
        id: u64,
        /// Answering [`Command::Notify`]: the id of the
        /// [`ServerMessage::Notice`] it showed. Absent for other commands,
        /// and from older hubs, which leave the device to find its notice
        /// by its words.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        notice: Option<u64>,
    },
    Text {
        id: u64,
        text: String,
    },
    Failed {
        id: u64,
        message: String,
        /// The reason, for a client to act on, when it is one of these;
        /// `message` still says it. Absent from hubs before protocol 6.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        refusal: Option<Refusal>,
    },
}

/// What an entry of a folder is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileKind {
    Folder,
    File,
    /// A link that points out of the working folder or nowhere: listed, but
    /// not read.
    Link,
    /// A kind added after this client.
    #[serde(other)]
    Other,
}

/// One entry of [`ServerMessage::Files`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub name: String,
    pub kind: FileKind,
    /// In bytes, for a file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
}

/// A file's content, or why it is not sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FileBody {
    Text {
        text: String,
    },
    /// Larger than [`MAX_FILE_BYTES`].
    TooLarge,
    /// Not text: it holds a NUL byte or is not UTF-8.
    Binary,
    /// A reason added after this client.
    #[serde(other)]
    Unknown,
}

/// One file's changes in [`ServerMessage::Diff`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileDiff {
    /// Relative to the session's working folder.
    pub path: String,
    /// Where a renamed file was before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    pub added: u32,
    pub removed: u32,
    /// Changes git does not show as lines; no hunks.
    #[serde(default)]
    pub binary: bool,
    /// Too many changes to send; the counts stand, but no hunks.
    #[serde(default)]
    pub too_large: bool,
    pub hunks: Vec<Hunk>,
}

/// A hunk of a unified diff.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hunk {
    /// The first line's number in the old file and the new one.
    pub old_start: u32,
    pub new_start: u32,
    /// What follows the second `@@`, e.g. the enclosing function; may be
    /// empty.
    #[serde(default)]
    pub context: String,
    /// Each line led by its mark: ` ` kept, `+` added, `-` removed.
    pub lines: Vec<String>,
}

/// A line of a [`Hunk`] with its numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiffLine<'a> {
    /// `' '`, `'+'` or `'-'`.
    pub mark: char,
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub text: &'a str,
}

impl Hunk {
    /// The hunk's header as `git diff` writes it:
    /// `@@ -212,6 +212,10 @@ impl Call {`.
    pub fn header(&self) -> String {
        let old = self.lines.iter().filter(|l| !l.starts_with('+')).count();
        let new = self.lines.iter().filter(|l| !l.starts_with('-')).count();
        let header = format!("@@ -{},{old} +{},{new} @@", self.old_start, self.new_start);
        if self.context.is_empty() {
            header
        } else {
            format!("{header} {}", self.context)
        }
    }

    /// The hunk's lines with their old and new line numbers.
    pub fn numbered(&self) -> impl Iterator<Item = DiffLine<'_>> {
        let (mut old, mut new) = (self.old_start, self.new_start);
        self.lines.iter().map(move |line| {
            let mark = line.chars().next().unwrap_or(' ');
            let text = line.get(1..).unwrap_or("");
            let (o, n) = match mark {
                '+' => (None, Some(new)),
                '-' => (Some(old), None),
                _ => (Some(old), Some(new)),
            };
            if o.is_some() {
                old += 1;
            }
            if n.is_some() {
                new += 1;
            }
            DiffLine {
                mark: if o.is_some() && n.is_some() {
                    ' '
                } else {
                    mark
                },
                old: o,
                new: n,
                text,
            }
        })
    }
}

/// What a blocked session asks, as its terminal shows it; made out by
/// [`question::read`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    /// The question and what it is about, e.g. the command it would run,
    /// as on screen without the choices. The end of the screen when the
    /// hub cannot tell the question apart.
    pub text: String,
    /// The answers the screen offers, in order; empty when it shows none
    /// the hub makes out.
    pub choices: Vec<Choice>,
    /// Stands for this question as shown, for [`Command::Answer`].
    pub seen: String,
}

/// One answer a question offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    /// The key that picks it, e.g. `1` or `y`.
    pub key: String,
    /// What the screen calls it, e.g. `Yes, and don't ask again`.
    pub label: String,
}

/// A turn of the session the hub saw, from the agent starting to work to
/// it stopping, whose changes [`Command::Diff`] shows. The hub keeps the
/// last few turns since it started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffTurn {
    /// Counts up from 1 for each session.
    pub number: u32,
    /// In seconds since the Unix epoch.
    pub started_at: u64,
    /// How many files it changed; absent while the turn goes on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<u32>,
}

/// Why a command was refused, beside the sentence in
/// [`ServerMessage::Failed`], where a client does something other than
/// show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Refusal {
    /// Answers [`Command::ImportBot`]: a bot named `name` exists, and the
    /// command did not ask to replace it. Nothing was imported; the user
    /// may choose another name or replace that bot. Also answers
    /// [`Command::CreateBotFromRole`] with a `name` a bot has: nothing was
    /// made.
    NameTaken { name: String },
    /// A reason added after this client; the message says it.
    #[serde(other)]
    Unknown,
}

impl ServerMessage {
    /// The request this message answers, if it is a reply.
    pub fn reply_id(&self) -> Option<u64> {
        match self {
            Self::Done { id, .. }
            | Self::Text { id, .. }
            | Self::History { id, .. }
            | Self::SessionHistory { id, .. }
            | Self::Engines { id, .. }
            | Self::Usage { id, .. }
            | Self::Files { id, .. }
            | Self::FileText { id, .. }
            | Self::Diff { id, .. }
            | Self::Retrying { id, .. }
            | Self::Voice { id, .. }
            | Self::Transfer { id, .. }
            | Self::Chunk { id, .. }
            | Self::Imported { id, .. }
            | Self::Untrusted { id, .. }
            | Self::Connectors { id, .. }
            | Self::Roles { id, .. }
            | Self::Skills { id, .. }
            | Self::BotCreated { id, .. }
            | Self::SessionOpened { id, .. }
            | Self::Question { id, .. }
            | Self::SignIn { id, .. }
            | Self::Failed { id, .. } => Some(*id),
            Self::Welcome { .. }
            | Self::Sessions { .. }
            | Self::Bots { .. }
            | Self::Approvals { .. }
            | Self::Chat { .. }
            | Self::Answered { .. }
            | Self::Cleared { .. }
            | Self::SessionChat { .. }
            | Self::SessionCleared { .. }
            | Self::CallInterrupted
            | Self::CallEnded { .. }
            | Self::Notice { .. }
            | Self::BrowserFrame { .. }
            | Self::BrowserClosed { .. }
            | Self::Seen { .. }
            | Self::NoticesSeen { .. }
            | Self::Relay { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FP: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";
    const SECRET: &str = "ffeeddccbbaa99887766554433221100ffeeddccbbaa99887766554433221100";

    #[test]
    fn activity_times_are_optional_both_ways() {
        let old: Approval =
            serde_json::from_str(r#"{"id":1,"bot":null,"title":"t","detail":"d"}"#).unwrap();
        assert_eq!(old.active_at, None);
        let mut new = old.clone();
        new.active_at = Some(1_700_000_000);
        let json = serde_json::to_string(&new).unwrap();
        assert!(json.contains(r#""active_at":1700000000"#));
        // A client that predates the field reads the new payload, unknown
        // fields and all.
        let read: Approval = serde_json::from_str(&json).unwrap();
        assert_eq!(read.active_at, Some(1_700_000_000));
        assert!(!serde_json::to_string(&old).unwrap().contains("active_at"));
        assert_eq!(old.picture, None);
        assert!(!serde_json::to_string(&old).unwrap().contains("picture"));
        let session: Session = serde_json::from_str(
            r#"{"id":"t","pane_id":"w1:p1","workspace":"w","agent":"codex","status":"idle","title":null,"cwd":null,"active_at":5}"#,
        )
        .unwrap();
        assert_eq!(session.active_at, Some(5));
    }

    #[test]
    fn approval_pictures_are_optional_both_ways() {
        let old: Approval = serde_json::from_str(
            r#"{"id":4,"bot":"shop","title":"browser: Submit","detail":"d","destination":"https://shop.example/"}"#,
        )
        .unwrap();
        assert_eq!(old.picture, None);
        let mut new = old.clone();
        new.picture = Some(ApprovalPicture {
            jpeg: "/9j/2Q==".into(),
            width: 800,
            height: 450,
        });
        let json = serde_json::to_string(&ServerMessage::Approvals {
            approvals: vec![new.clone()],
        })
        .unwrap();
        assert!(
            json.contains(r#""picture":{"jpeg":"/9j/2Q==","width":800,"height":450}"#),
            "{json}"
        );
        let ServerMessage::Approvals { approvals } = serde_json::from_str(&json).unwrap() else {
            panic!("not approvals: {json}");
        };
        assert_eq!(approvals, vec![new]);
        // What an older client keeps of it: everything but the picture.
        #[derive(Deserialize)]
        struct Before {
            id: u64,
            title: String,
            destination: Option<String>,
        }
        let before: Before =
            serde_json::from_value(serde_json::to_value(&approvals[0]).unwrap()).unwrap();
        assert_eq!(
            (
                before.id,
                before.title.as_str(),
                before.destination.as_deref()
            ),
            (4, "browser: Submit", Some("https://shop.example/"))
        );
    }

    #[test]
    fn engines_from_hubs_before_capabilities_can_do_nothing() {
        let old: EngineChoice =
            serde_json::from_str(r#"{"name":"codex","kind":"harness","ready":true}"#).unwrap();
        assert_eq!(old.capabilities, Capabilities::default());
        // A field added later is left out by the hub that knows none of it.
        let partial: Capabilities = serde_json::from_str(r#"{"shell":true}"#).unwrap();
        assert_eq!(
            partial,
            Capabilities {
                shell: true,
                ..Capabilities::default()
            }
        );
    }

    #[test]
    fn pairing_code_round_trips() {
        let text = format!("mph1.{FP}.{SECRET}");
        let code: PairingCode = text.parse().unwrap();
        assert_eq!(code.fingerprint[..3], [0x00, 0x11, 0x22]);
        assert_eq!(code.secret, SECRET);
        assert_eq!(code.to_string(), text);
    }

    #[test]
    fn pairing_code_rejects_malformed_input() {
        for bad in [
            String::new(),
            format!("mph2.{FP}.{SECRET}"),
            format!("mph1.{FP}"),
            format!("mph1.{FP}.{SECRET}.extra"),
            format!("mph1.{}.{SECRET}", &FP[2..]),
            format!("mph1.{FP}.{}", &SECRET[2..]),
            format!("mph1.{FP}.{}", SECRET.to_uppercase()),
            format!("mph1.{}.{SECRET}", FP.replace('0', "g")),
        ] {
            assert_eq!(bad.parse::<PairingCode>(), Err(InvalidPairingCode), "{bad}");
        }
    }

    #[test]
    fn pairing_link_round_trips_and_rejects_malformed_input() {
        let text = format!("mphant://100.64.0.7:4747/mph1.{FP}.{SECRET}");
        let link: PairingLink = format!("  {text}\n").parse().unwrap();
        assert_eq!(link.addr, "100.64.0.7:4747");
        assert_eq!(link.code.secret, SECRET);
        assert_eq!(link.to_string(), text);

        for bad in [
            format!("mph1.{FP}.{SECRET}"),
            format!("mphant:///mph1.{FP}.{SECRET}"),
            format!("https://host:1/mph1.{FP}.{SECRET}"),
            "mphant://host:1/nonsense".to_owned(),
        ] {
            assert_eq!(bad.parse::<PairingLink>(), Err(InvalidPairingCode), "{bad}");
        }

        // The pre-relay parser finds text after the secret in these, or
        // no address; this one reads them.
        let both = format!("mphant://192.168.1.20:4747/mph1.{FP}.{SECRET}?relay=relay.example");
        let link: PairingLink = both.parse().unwrap();
        assert_eq!(
            (link.addr.as_str(), link.relay.as_deref()),
            ("192.168.1.20:4747", Some("relay.example"))
        );
        assert_eq!(link.to_string(), both);
        let only = format!("mphant:///mph1.{FP}.{SECRET}?relay=relay.example:8443");
        let link: PairingLink = only.parse().unwrap();
        assert_eq!(
            (link.addr.as_str(), link.relay.as_deref()),
            ("", Some("relay.example:8443"))
        );
        assert_eq!(link.to_string(), only);
        // Parameters from a later version are left alone.
        let later = format!("mphant://h:1/mph1.{FP}.{SECRET}?hint=x&relay=r.example");
        assert_eq!(
            later.parse::<PairingLink>().unwrap().relay.as_deref(),
            Some("r.example")
        );
        let unknown = format!("mphant://h:1/mph1.{FP}.{SECRET}?hint=x");
        assert_eq!(unknown.parse::<PairingLink>().unwrap().relay, None);
        for bad in [
            format!("mphant:///mph1.{FP}.{SECRET}?hint=x"),
            format!("mphant:///mph1.{FP}.{SECRET}?relay="),
            format!("mphant:///mph1.{FP}.{SECRET}?relay=evil.example/path"),
            format!("mphant:///mph1.{FP}.{SECRET}?relay=a@b"),
        ] {
            assert_eq!(bad.parse::<PairingLink>(), Err(InvalidPairingCode), "{bad}");
        }
    }

    #[test]
    fn relay_admission_and_addresses() {
        use base64::Engine as _;
        use sha2::Digest as _;

        let digest = [7u8; 32];
        let admit = relay::admission(&digest);
        assert_ne!(admit, digest);
        assert_eq!(
            relay::verifier(&admit),
            <[u8; 32]>::from(sha2::Sha256::digest(admit))
        );
        // The device's header carries the admission value of its secret's
        // digest, never the secret.
        let bearer = relay::bearer(SECRET);
        let digest: [u8; 32] = sha2::Sha256::digest(SECRET.as_bytes()).into();
        let encoded = bearer.strip_prefix("Bearer ").unwrap();
        assert!(!encoded.contains(SECRET) && !encoded.contains('='));
        assert_eq!(
            base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(encoded)
                .unwrap(),
            relay::admission(&digest)
        );

        assert_eq!(
            relay::url("relay.example", "hub/ab"),
            "wss://relay.example/v1/hub/ab"
        );
        assert_eq!(
            relay::url("127.0.0.1:8787", "x"),
            "ws://127.0.0.1:8787/v1/x"
        );
        assert_eq!(
            relay::url("localhost:8787", "x"),
            "ws://localhost:8787/v1/x"
        );
        assert_eq!(relay::url("[::1]:8787", "x"), "ws://[::1]:8787/v1/x");
        // What a person pastes from a browser or a deploy log.
        assert_eq!(
            relay::host(" https://Miniphant-Relay.me.workers.dev/ ").as_deref(),
            Some("miniphant-relay.me.workers.dev")
        );
        assert_eq!(
            relay::host("wss://r.example:8443").as_deref(),
            Some("r.example:8443")
        );
        assert_eq!(relay::host("https://r.example/v1"), None);
        assert_eq!(relay::host(""), None);
        // As the relay's own URL names it: the default port goes, any
        // other stays.
        for (typed, host) in [
            ("r.example:443", "r.example"),
            ("wss://R.example:443/", "r.example"),
            ("r.example:0443", "r.example"),
            ("r.example:80", "r.example:80"),
            ("r.example:08443", "r.example:8443"),
            ("[2001:db8::1]:443", "[2001:db8::1]"),
            ("[2001:db8::1]", "[2001:db8::1]"),
            ("localhost:80", "localhost"),
            ("127.0.0.1:443", "127.0.0.1:443"),
            ("localhost:8787", "localhost:8787"),
            ("r.example:65535", "r.example:65535"),
        ] {
            assert_eq!(relay::host(typed).as_deref(), Some(host), "{typed}");
        }
        // Not an address: a port that is no number, 0, or too large, or
        // brackets around what is no IPv6 address.
        for typed in [
            "r.example:abc",
            "r.example:",
            "r.example:0",
            "r.example:65536",
            "r.example:+443",
            "r.example:443:443",
            ":443",
            "[r.example]:443",
            "[::1",
            "::1",
            "r.ex]ample",
        ] {
            assert_eq!(relay::host(typed), None, "{typed}");
        }
        assert_eq!(
            relay::url("localhost.evil.example", "x"),
            "wss://localhost.evil.example/v1/x"
        );
        assert_eq!(
            relay::url("127.evil.example", "x"),
            "wss://127.evil.example/v1/x"
        );

        let signed = relay::registration("r.example", &[1; 32], &[2; 32]);
        assert!(signed.starts_with(b"mphant-relay-register-v1\0r.example\0"));
        assert_eq!(signed.len(), 25 + 9 + 1 + 64);
    }

    #[test]
    fn relay_control_messages_tolerate_what_they_do_not_know() {
        let open: relay::Control = serde_json::from_str(r#"{"t":"open","c":7,"extra":1}"#).unwrap();
        assert_eq!(open, relay::Control::Open { c: 7 });
        let later: relay::Control = serde_json::from_str(r#"{"t":"stats","n":1}"#).unwrap();
        assert_eq!(later, relay::Control::Unknown);
        let registered: relay::Control = serde_json::from_str(r#"{"t":"registered"}"#).unwrap();
        assert_eq!(
            registered,
            relay::Control::Registered {
                limits: relay::Limits::default(),
                mcp: false,
            }
        );
        let request: relay::Control =
            serde_json::from_str(r#"{"t":"mcp_request","r":3,"method":"POST"}"#).unwrap();
        assert_eq!(
            request,
            relay::Control::McpRequest {
                r: 3,
                method: "POST".into(),
                headers: Default::default(),
                body: String::new(),
                path: None,
                query: None,
            }
        );
        let authorize: relay::Control = serde_json::from_str(
            r#"{"t":"mcp_request","r":4,"method":"GET","path":"/authorize","query":"a=1"}"#,
        )
        .unwrap();
        assert!(matches!(
            authorize,
            relay::Control::McpRequest { path: Some(p), query: Some(q), .. } if p == "/authorize" && q == "a=1"
        ));
        assert_eq!(
            serde_json::to_string(&relay::Control::Mcp {
                on: true,
                oauth: true
            })
            .unwrap(),
            r#"{"t":"mcp","on":true,"oauth":true}"#
        );
        assert_eq!(
            serde_json::to_string(&relay::Control::Mcp {
                on: false,
                oauth: false
            })
            .unwrap(),
            r#"{"t":"mcp","on":false}"#
        );
        // From a hub older than OAuth through the relay.
        let older: relay::Control = serde_json::from_str(r#"{"t":"mcp","on":true}"#).unwrap();
        assert_eq!(
            older,
            relay::Control::Mcp {
                on: true,
                oauth: false
            }
        );
        assert_eq!(
            relay::mcp_url("127.0.0.1:8787", "ab"),
            "http://127.0.0.1:8787/mcp/ab"
        );
        assert_eq!(
            relay::mcp_url("relay.example", "ab"),
            "https://relay.example/mcp/ab"
        );
        assert_eq!(
            serde_json::to_string(&relay::Control::Admit {
                set: vec!["a".into()]
            })
            .unwrap(),
            r#"{"t":"admit","set":["a"]}"#
        );
    }

    #[test]
    fn problems_are_understood_across_versions() {
        // An older hub sends a problem as words only.
        let old = r#"{"seq":3,"at":0,"role":"problem","text":"cannot run x","done":true}"#;
        let message: ChatMessage = serde_json::from_str(old).unwrap();
        assert_eq!((message.role, message.problem), (Role::Problem, None));

        // A newer hub may know kinds and fixes this client does not.
        let newer = r#"{"seq":3,"at":0,"role":"problem","text":"The moon is full.","done":true,
            "problem":{"kind":"full_moon","retry":true,"fix":"wait_a_month","later_field":1}}"#;
        let message: ChatMessage = serde_json::from_str(newer).unwrap();
        let problem = message.problem.unwrap();
        assert_eq!((problem.kind, problem.retry), (ProblemKind::Unknown, true));
        assert_eq!((problem.fix, problem.secret), (Some(Fix::Other), None));
        // That one says nothing of a call, as a hub before `voice` would not.
        assert!(!problem.voice);
        let call = r#"{"kind":"network","retry":false,"voice":true}"#;
        assert!(serde_json::from_str::<Problem>(call).unwrap().voice);

        // Messages without a problem look as they always did.
        let plain = ChatMessage {
            seq: 1,
            at: 0,
            role: Role::Bot,
            text: "hi".into(),
            done: true,
            failed: false,
            problem: None,
            mark: None,
        };
        assert_eq!(
            serde_json::to_string(&plain).unwrap(),
            r#"{"seq":1,"at":0,"role":"bot","text":"hi","done":true,"failed":false}"#
        );
        // The hub's own lines are actions to a client that knows no marks,
        // and a mark from a newer hub is still a mark.
        let line = r#"{"seq":4,"at":0,"role":"action","text":"Now answered by X.","done":true,"mark":"engine_changed"}"#;
        let message: ChatMessage = serde_json::from_str(line).unwrap();
        assert_eq!(
            (message.role, message.mark),
            (Role::Action, Some(Mark::EngineChanged))
        );
        let newer = line.replace("engine_changed", "moved_house");
        assert_eq!(
            serde_json::from_str::<ChatMessage>(&newer).unwrap().mark,
            Some(Mark::Other)
        );

        let retry = r#"{"id":1,"type":"retry","bot":"pal"}"#;
        let request: Request = serde_json::from_str(retry).unwrap();
        assert_eq!(
            request.command,
            Command::Retry {
                bot: "pal".into(),
                problem: None
            }
        );
    }

    #[test]
    fn request_is_one_flat_object() {
        let request = Request {
            id: 7,
            command: Command::Keys {
                session: "term_1".into(),
                keys: vec!["enter".into()],
            },
        };
        let json = serde_json::to_string(&request).unwrap();
        assert_eq!(
            json,
            r#"{"id":7,"type":"keys","session":"term_1","keys":["enter"]}"#
        );
        assert_eq!(serde_json::from_str::<Request>(&json).unwrap(), request);
    }

    #[test]
    fn older_and_newer_peers_still_understand_each_other() {
        // A hub from before the protocol had versions.
        let old = r#"{"type":"welcome","control":true,"herdr_socket":"/tmp/h.sock"}"#;
        let ServerMessage::Welcome { protocol, .. } = serde_json::from_str(old).unwrap() else {
            panic!("not a welcome");
        };
        assert_eq!(protocol, 0);
        // Its commands are sent to it as before; the new ones are not.
        let read = Command::Read {
            session: "s".into(),
            lines: 1,
        };
        assert_eq!(read.since(), 0);
        assert!(Command::ExportBot { bot: "b".into() }.since() > protocol);

        // A client that leaves out the choices added to a command later
        // makes the careful one.
        let import: Command =
            serde_json::from_str(r#"{"type":"import_bot","transfer":3}"#).unwrap();
        let careful = Command::ImportBot {
            transfer: 3,
            name: None,
            replace: false,
            trust: false,
        };
        assert_eq!(import, careful);

        // A session from a hub that reads no transcripts has no chat, and
        // a hub of version 1 is not asked for one.
        let session = r#"{"id":"t","pane_id":"w1:p1","workspace":"w","agent":"codex","status":"idle","title":null,"cwd":null}"#;
        assert!(!serde_json::from_str::<Session>(session).unwrap().chat);
        let chat = Command::SessionChat {
            session: "t".into(),
            limit: 50,
        };
        assert_eq!(chat.since(), 2);
        assert_eq!(
            Command::LeaveSessionChat {
                session: "t".into()
            }
            .since(),
            2
        );

        // A notice from a hub before protocol 4 has no id, and that hub is
        // not told what was seen.
        let notice = r#"{"type":"notice","bot":null,"title":"Hi","body":""}"#;
        let ServerMessage::Notice { id, .. } = serde_json::from_str(notice).unwrap() else {
            panic!("not a notice");
        };
        assert_eq!(id, 0);
        let seen = Command::Seen {
            bot: "pal".into(),
            seq: 4,
        };
        assert_eq!(seen.since(), 4);
        assert_eq!(Command::SeenNotice { notice: 1 }.since(), 4);

        // A refusal from a hub before protocol 6 is only a sentence, and
        // one from a later hub, for a reason this client does not know,
        // is still a refusal.
        let sentence = r#"{"type":"failed","id":7,"message":"no"}"#;
        let ServerMessage::Failed { refusal, .. } = serde_json::from_str(sentence).unwrap() else {
            panic!("not a refusal");
        };
        assert_eq!(refusal, None);
        let later =
            r#"{"type":"failed","id":7,"message":"no","refusal":{"kind":"tuesday","day":2}}"#;
        let ServerMessage::Failed { refusal, .. } = serde_json::from_str(later).unwrap() else {
            panic!("not a refusal");
        };
        assert_eq!(refusal, Some(Refusal::Unknown));
        // A refusal without a reason looks to an older client as before.
        let plain = ServerMessage::Failed {
            id: 7,
            message: "no".into(),
            refusal: None,
        };
        assert_eq!(serde_json::to_string(&plain).unwrap(), sentence);
        let taken = ServerMessage::Failed {
            id: 7,
            message: "taken".into(),
            refusal: Some(Refusal::NameTaken { name: "pal".into() }),
        };
        let json = serde_json::to_string(&taken).unwrap();
        assert_eq!(
            json,
            r#"{"type":"failed","id":7,"message":"taken","refusal":{"kind":"name_taken","name":"pal"}}"#
        );
        assert_eq!(serde_json::from_str::<ServerMessage>(&json).unwrap(), taken);

        // An answer to a notice from an older hub does not name it, and an
        // answer that names none looks to an older client as before.
        let done = r#"{"type":"done","id":7}"#;
        let ServerMessage::Done { notice, .. } = serde_json::from_str(done).unwrap() else {
            panic!("not done");
        };
        assert_eq!(notice, None);
        let plain = ServerMessage::Done {
            id: 7,
            notice: None,
        };
        assert_eq!(serde_json::to_string(&plain).unwrap(), done);
        let named = ServerMessage::Done {
            id: 7,
            notice: Some(12),
        };
        let json = serde_json::to_string(&named).unwrap();
        assert_eq!(json, r#"{"type":"done","id":7,"notice":12}"#);
        assert_eq!(serde_json::from_str::<ServerMessage>(&json).unwrap(), named);
        assert_eq!(named.reply_id(), Some(7));
    }

    #[test]
    fn connectors_are_understood_across_versions() {
        // A hub from before connectors lists its bots without them, which
        // means what it always meant: a bot may use every app.
        let old = r#"{"name":"pal","title":"Pal","engine":"opencode","model":null,"cwd":null,"busy":false,"routines":[]}"#;
        let bot: Bot = serde_json::from_str(old).unwrap();
        assert_eq!(bot.connectors, None);
        // And a bot that may use everything looks to an older client as
        // bots always did.
        assert_eq!(serde_json::to_string(&bot).unwrap(), old);

        // Its commands are not sent to a hub that announced less.
        assert_eq!(Command::Connectors.since(), 3);
        let choose = Command::SetBotConnectors {
            bot: "pal".into(),
            connectors: Some(vec![]),
        };
        assert_eq!(choose.since(), 3);
        // Keeping what is in the vault is the careful way to remove.
        let remove: Command =
            serde_json::from_str(r#"{"type":"remove_connector","connector":"gmail"}"#).unwrap();
        assert_eq!(
            remove,
            Command::RemoveConnector {
                connector: "gmail".into(),
                forget: false
            }
        );

        // A newer hub may know states and fields this client does not.
        let newer = r#"{"name":"gmail","title":"Gmail","state":"on_holiday","later_field":1}"#;
        let connector: Connector = serde_json::from_str(newer).unwrap();
        assert_eq!(connector.state, ConnectorState::Unknown);
        assert!(connector.secrets.is_empty() && !connector.oauth && !connector.custom);

        // A sign-in that asks for a code has no address to hand back.
        let device = r#"{"type":"sign_in","id":4,"url":"https://example.com/device","code":"WDJB-MJHT","expires":900}"#;
        let ServerMessage::SignIn { code, redirect, .. } = serde_json::from_str(device).unwrap()
        else {
            panic!("not a sign-in");
        };
        assert_eq!((code.as_deref(), redirect), (Some("WDJB-MJHT"), None));
    }

    #[test]
    fn the_browser_is_understood_across_versions() {
        // A bot whose browser is closed looks as it did to older clients.
        let old = r#"{"name":"pal","title":"Pal","engine":"opencode","model":null,"cwd":null,"busy":false,"routines":[]}"#;
        let mut bot: Bot = serde_json::from_str(old).unwrap();
        assert!(!bot.browser);
        assert_eq!(serde_json::to_string(&bot).unwrap(), old);
        bot.browser = true;
        assert!(
            serde_json::to_string(&bot)
                .unwrap()
                .ends_with(r#","browser":true}"#)
        );

        // A frame names the bot and the picture's size beside its length.
        let frame = r#"{"type":"browser_frame","bot":"pal","seq":3,"width":1280,"height":713,"url":"https://shop.example/","title":"Shop","bytes":12188}"#;
        let ServerMessage::BrowserFrame {
            frame: shown,
            bytes,
        } = serde_json::from_str(frame).unwrap()
        else {
            panic!("not a frame");
        };
        assert_eq!((shown.seq, shown.width, bytes), (3, 1280, 12188));

        // A click needs no button or count.
        let click = r#"{"type":"browser_input","bot":"pal","input":{"kind":"pointer","action":"down","x":10,"y":20}}"#;
        let Command::BrowserInput { input, .. } = serde_json::from_str(click).unwrap() else {
            panic!("not input");
        };
        let expected = BrowserInput::Pointer {
            action: PointerAction::Down,
            x: 10,
            y: 20,
            button: PointerButton::Left,
            clicks: 1,
        };
        assert_eq!(input, expected);

        // None of the browser's commands goes to a hub before them.
        let take = Command::TakeOver { bot: "pal".into() };
        assert!(take.since() > Command::FollowRelay.since());
        assert_eq!(take.since(), BROWSER_SINCE);
        let open = |text: Option<&str>| Command::NewSession {
            cwd: "/src".into(),
            harness: Some("claude".into()),
            text: text.map(str::to_owned),
        };
        assert!(open(None).since() > take.since());
        // A hub that would drop the first message never gets one.
        assert_eq!(open(Some("hi")).since(), QUESTION_SINCE);
        assert!(open(Some("hi")).since() <= PROTOCOL_VERSION);
        // A hub before usage would close the connection on it.
        assert!(Command::Usage.since() > NEW_SESSION_SINCE);
        assert!(Command::Usage.since() <= PROTOCOL_VERSION);
        let diff = Command::Diff {
            session: "t".into(),
            turn: None,
        };
        assert!(
            diff.since()
                > Command::SetBotMode {
                    bot: "b".into(),
                    mode: "m".into()
                }
                .since()
        );
        assert_eq!(diff.since(), FILES_SINCE);
    }

    #[test]
    fn hunk_lines_are_numbered_on_both_sides() {
        let hunk = Hunk {
            old_start: 212,
            new_start: 212,
            context: "impl Call {".into(),
            lines: [" a", "-b", "+c", "+d", " e"].map(String::from).to_vec(),
        };
        let numbered: Vec<_> = hunk
            .numbered()
            .map(|l| (l.mark, l.old, l.new, l.text))
            .collect();
        assert_eq!(
            numbered,
            [
                (' ', Some(212), Some(212), "a"),
                ('-', Some(213), None, "b"),
                ('+', None, Some(213), "c"),
                ('+', None, Some(214), "d"),
                (' ', Some(214), Some(215), "e"),
            ]
        );
        assert_eq!(hunk.header(), "@@ -212,3 +212,4 @@ impl Call {");
    }

    #[test]
    fn file_bodies_say_why_they_are_not_text() {
        let large: FileBody = serde_json::from_str(r#"{"kind":"too_large"}"#).unwrap();
        assert_eq!(large, FileBody::TooLarge);
        let later: FileBody = serde_json::from_str(r#"{"kind":"secret"}"#).unwrap();
        assert_eq!(later, FileBody::Unknown);
    }

    #[test]
    fn roles_are_understood_across_versions() {
        // A bot from a hub before roles has none, and one made otherwise
        // looks to an older client as bots always did.
        let old = r#"{"name":"pal","title":"Pal","engine":"opencode","model":null,"cwd":null,"busy":false,"routines":[]}"#;
        let bot: Bot = serde_json::from_str(old).unwrap();
        assert_eq!(bot.role, None);
        assert_eq!(serde_json::to_string(&bot).unwrap(), old);

        // Neither command goes to a hub that announced less.
        assert!(Command::Roles.since() > Command::Connectors.since());
        let made: Command =
            serde_json::from_str(r#"{"type":"create_bot_from_role","role":"travel"}"#).unwrap();
        assert_eq!(made.since(), Command::Roles.since());
        assert!(made.since() <= PROTOCOL_VERSION);
        // Left out, every choice is the hub's, and nothing is said to the
        // bot.
        assert_eq!(
            made,
            Command::CreateBotFromRole {
                role: "travel".into(),
                name: None,
                title: None,
                engine: None,
                model: None,
                about: None,
                routines: None,
                start: false,
            }
        );
    }

    #[test]
    fn skills_are_understood_across_versions() {
        // A hub before skills lists bots without them: every skill, as
        // bots always had; and such a bot looks to an older client as
        // bots always did.
        let old = r#"{"name":"pal","title":"Pal","engine":"opencode","model":null,"cwd":null,"busy":false,"routines":[]}"#;
        let bot: Bot = serde_json::from_str(old).unwrap();
        assert_eq!(bot.skills, None);
        assert_eq!(serde_json::to_string(&bot).unwrap(), old);

        // An empty list is none, not every one.
        let none = Command::SetBotSkills {
            bot: "pal".into(),
            skills: Some(vec![]),
        };
        let json = serde_json::to_string(&none).unwrap();
        assert_eq!(json, r#"{"type":"set_bot_skills","bot":"pal","skills":[]}"#);
        assert_eq!(serde_json::from_str::<Command>(&json).unwrap(), none);

        // Neither command goes to a hub that announced less.
        assert!(Command::Skills.since() > QUESTION_SINCE);
        assert_eq!(none.since(), Command::Skills.since());
        assert!(Command::Skills.since() <= PROTOCOL_VERSION);

        let listed = ServerMessage::Skills {
            id: 3,
            skills: vec![SkillInfo {
                name: "inbox".into(),
                description: "Triage the inbox.".into(),
            }],
        };
        assert_eq!(listed.reply_id(), Some(3));
        let json = serde_json::to_string(&listed).unwrap();
        assert_eq!(
            serde_json::from_str::<ServerMessage>(&json).unwrap(),
            listed
        );
    }
}
