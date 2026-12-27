//! What this device and a machine's hub know of what may be wrong between them
//! and in its sessions, and the one text all apps show and copy.

use std::convert::Infallible;

use mphant_client::diagnostics::{HubLink, LostConnection};
use mphant_protocol::diagnostics::{
    ConnectionReport, ConnectionWay, ConversationFrom, ConversationReport, Diagnostics,
    MemberReport, ProcessReport, SessionReport, StatusFrom, Trouble, TroubleKind, UnreadReport,
    UnreadWhy,
};
use mphant_protocol::{DeviceKind, SessionStatus};

use crate::background;
use crate::hub::Hub;

pub type Diagnosis = mphant_client::diagnostics::Diagnosis;

/// Both halves of what is known, from [`Hub::diagnose`]. [`diagnosis_text`]
/// makes the text of it that the apps show.
#[uniffi::remote(Record)]
pub struct Diagnosis {
    pub link: HubLink,
    /// What the hub says. None when it did not, and then `refused` says why:
    /// there is no connection, Miniphant is too old there, or this device may
    /// only watch.
    pub hub: Option<Diagnostics>,
    pub refused: Option<String>,
}

/// How this device is connected with the hub, and was. Times are in seconds
/// since the Unix epoch, by this device's clock.
#[uniffi::remote(Record)]
pub struct HubLink {
    /// The version of Miniphant this device has, and of its protocol.
    pub version: String,
    pub protocol: u32,
    /// This device's system, e.g. `android aarch64`.
    pub system: String,
    /// When this was written down.
    pub now: u64,
    /// The same of the hub, as it said when it was last connected.
    pub hub_version: Option<String>,
    pub hub_protocol: Option<u32>,
    /// None while there is no connection.
    pub way: Option<ConnectionWay>,
    /// Where the hub answered; none over SSH.
    pub address: Option<String>,
    pub since: Option<u64>,
    /// How long the hub took to answer the last ping, in microseconds.
    pub ping_us: Option<u64>,
    /// How many connections were made since the [`Hub`] was.
    pub connections: u32,
    /// Why there is no connection now.
    pub problem: Option<String>,
    /// The connections that ended, the last first, at most ten.
    pub lost: Vec<LostConnection>,
}

/// A connection that ended.
#[uniffi::remote(Record)]
pub struct LostConnection {
    pub at: u64,
    /// How long it was there, in seconds.
    pub lasted: u64,
    pub why: String,
}

/// What a hub knows of itself. Times are by its own clock.
#[uniffi::remote(Record)]
pub struct Diagnostics {
    pub machine: String,
    pub system: String,
    pub version: String,
    pub protocol: u32,
    /// When this was written down.
    pub now: u64,
    pub started_at: u64,
    pub pid: u32,
    /// In bytes.
    pub memory: Option<u64>,
    /// The process that holds the terminals, and why there are none now.
    pub terminals_pid: Option<u32>,
    pub terminals_problem: Option<String>,
    /// Where other machines find it; empty while its port for them is closed.
    pub addresses: Vec<String>,
    /// How many devices of other machines are paired.
    pub paired: u32,
    /// The user's devices as the hub knows them.
    pub members: Vec<MemberReport>,
    /// The oldest first.
    pub connections: Vec<ConnectionReport>,
    /// By number.
    pub sessions: Vec<SessionReport>,
    /// What went wrong lately, the latest first, at most 100.
    pub troubles: Vec<Trouble>,
}

/// One of the user's devices.
#[uniffi::remote(Record)]
pub struct MemberReport {
    pub name: String,
    pub kind: DeviceKind,
    /// The one that let it in, if one did.
    pub let_in_by: Option<String>,
    /// It has a login there. Without one it did not come yet.
    pub paired: bool,
}

/// One connection to the hub.
#[uniffi::remote(Record)]
pub struct ConnectionReport {
    pub device: String,
    pub kind: DeviceKind,
    pub control: bool,
    pub way: ConnectionWay,
    /// Where it comes from, on another machine.
    pub address: Option<String>,
    pub since: u64,
    /// The version of Miniphant the device has.
    pub version: Option<String>,
}

/// How a connection comes to a hub.
#[uniffi::remote(Enum)]
pub enum ConnectionWay {
    Here,
    Network,
    Tailscale,
    Ssh,
    Unknown,
}

/// One session, and how the hub makes out what it shows of it.
#[uniffi::remote(Record)]
pub struct SessionReport {
    pub id: String,
    pub agent: Option<String>,
    /// The version that is installed; the one that runs may be older.
    pub agent_version: Option<String>,
    pub cwd: Option<String>,
    pub processes: Vec<ProcessReport>,
    pub cols: u16,
    pub rows: u16,
    /// How many devices show its terminal.
    pub shown: u32,
    pub status: SessionStatus,
    pub status_since: u64,
    pub status_from: StatusFrom,
    /// While it waits for an answer, how many the hub makes out on its screen.
    pub answers: Option<u32>,
    pub conversation: Option<ConversationReport>,
    pub unread: Option<UnreadReport>,
}

#[uniffi::remote(Record)]
pub struct ProcessReport {
    pub pid: u32,
    /// The name of its program's file.
    pub program: Option<String>,
    /// It is the agent.
    pub agent: bool,
}

/// What tells the hub what a session does.
#[uniffi::remote(Enum)]
pub enum StatusFrom {
    Nothing,
    Title,
    Screen,
    Changes,
    Command,
    Subagents,
    Unknown,
}

/// What the hub knows of the conversation an agent has open.
#[uniffi::remote(Record)]
pub struct ConversationReport {
    pub id: Option<String>,
    pub from: Option<ConversationFrom>,
    /// The size of the file it is in; absent when that is not there.
    pub bytes: Option<u64>,
    pub written_at: Option<u64>,
    /// Why it cannot be read, while a device follows it.
    pub problem: Option<String>,
}

/// How the hub found an agent's conversation.
#[uniffi::remote(Enum)]
pub enum ConversationFrom {
    Hook,
    Note,
    Title,
    Screen,
    Started,
    Newest,
    Earlier,
    Unknown,
}

/// How often an agent's text field could not be read, and the last time.
#[uniffi::remote(Record)]
pub struct UnreadReport {
    pub times: u32,
    pub last: u64,
    /// It cannot be read now.
    pub now: bool,
    pub why: UnreadWhy,
    pub cols: u16,
    pub rows: u16,
}

/// What stood in the way of reading it.
#[uniffi::remote(Enum)]
pub enum UnreadWhy {
    Never,
    Covered,
    Empty,
    Drawing,
    Unknown,
}

/// Something that went wrong.
#[uniffi::remote(Record)]
pub struct Trouble {
    pub kind: TroubleKind,
    /// When it last did.
    pub at: u64,
    pub times: u32,
    /// The session it was about.
    pub session: Option<String>,
    /// In English, with the system's own words.
    pub what: String,
}

#[uniffi::remote(Enum)]
pub enum TroubleKind {
    Connection,
    Reach,
    Terminals,
    Transcript,
    Unknown,
}

/// All of it as text, in English or Japanese, to show as it is and to copy.
/// Its first line says what is in it: names of devices, addresses and folders,
/// and nothing that was typed or said.
#[uniffi::export]
pub fn diagnosis_text(diagnosis: Diagnosis, japanese: bool) -> String {
    diagnosis.text(japanese)
}

#[uniffi::export]
impl Hub {
    /// What this device and the hub know of what may be wrong. Never fails: a
    /// hub that does not answer within five seconds is a part of what it says.
    /// It pings the hub each time, so ask again every few seconds while it is on
    /// show, and not otherwise.
    pub async fn diagnose(&self) -> Diagnosis {
        let client = self.client.clone();
        let diagnosed = background(async move { Ok::<_, Infallible>(client.diagnose().await) });
        let Ok(diagnosis) = diagnosed.await;
        diagnosis
    }
}
