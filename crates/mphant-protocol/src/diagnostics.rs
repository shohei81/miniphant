//! What a hub knows of itself and of how it reads its sessions
//! ([`crate::Command::Diagnostics`]), to find out why something does not work.
//!
//! It is made to be pasted into a public issue. So nothing that was said is in
//! it, no title of a conversation, no command line, no secret, and the user's
//! home folder is `~` in every text. The names of devices, addresses and the
//! folders of sessions are.
//!
//! Times are in seconds since the Unix epoch, by the hub's clock.

use serde::{Deserialize, Serialize};

use crate::{DeviceKind, SessionStatus};

/// The most troubles [`Diagnostics::troubles`] has.
pub const MAX_TROUBLES: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostics {
    /// What the hub's machine is called.
    pub machine: String,
    /// Its system, e.g. `macos aarch64`.
    pub system: String,
    /// The version of Miniphant the hub comes from.
    pub version: String,
    /// Its [`crate::PROTOCOL_VERSION`].
    pub protocol: u32,
    /// When this was written down.
    pub now: u64,
    pub started_at: u64,
    /// The hub's process.
    pub pid: u32,
    /// The memory it has, in bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory: Option<u64>,
    /// The process that holds the terminals.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminals_pid: Option<u32>,
    /// Why there are no terminals now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminals_problem: Option<String>,
    /// Where other machines find the hub, each with the port, the likeliest
    /// first. Empty while its port for them is closed: no device of another
    /// machine is paired and no code is open, or one of [`Self::troubles`] says
    /// why.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub addresses: Vec<String>,
    /// How many devices of other machines are paired.
    pub paired: u32,
    /// The user's devices as the hub knows them ([`crate::circle`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<MemberReport>,
    /// Every connection there is, the oldest first.
    pub connections: Vec<ConnectionReport>,
    /// By number.
    pub sessions: Vec<SessionReport>,
    /// What went wrong lately, the latest first, at most [`MAX_TROUBLES`].
    pub troubles: Vec<Trouble>,
}

/// One of the user's devices.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberReport {
    pub name: String,
    pub kind: DeviceKind,
    /// The one that let it in, if one did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub let_in_by: Option<String>,
    /// It has a login here. Without one it did not come yet.
    pub paired: bool,
}

/// One connection to the hub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionReport {
    /// The device's name.
    pub device: String,
    pub kind: DeviceKind,
    /// Whether it may do more than watch and read.
    pub control: bool,
    pub way: ConnectionWay,
    /// Where it comes from; absent for one from the hub's own machine, as one
    /// over SSH is there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    pub since: u64,
    /// The version of Miniphant the device has. Absent for one before 0.1.12.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

/// How a connection comes to the hub.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionWay {
    /// From the hub's own machine.
    Here,
    /// From a network the hub's machine is on.
    Network,
    Tailscale,
    Ssh,
    /// A way added after this client.
    #[serde(other)]
    Unknown,
}

/// One session, and how the hub makes out what it shows of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionReport {
    /// [`crate::Session::id`]
    pub id: String,
    /// [`crate::Session::agent`]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// The version of the agent that is installed; the one that runs may be
    /// older.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// Its first program, what is in the foreground, and the agent.
    pub processes: Vec<ProcessReport>,
    /// The size of its terminal.
    pub cols: u16,
    pub rows: u16,
    /// How many devices show the terminal.
    pub shown: u32,
    pub status: SessionStatus,
    /// When it became that.
    pub status_since: u64,
    pub status_from: StatusFrom,
    /// While it is [`SessionStatus::Blocked`], how many answers the hub makes
    /// out on its screen; none when it cannot read what is asked, and then the
    /// apps have nothing to choose from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answers: Option<u32>,
    /// Absent for a shell, and for an agent whose conversations the hub does
    /// not read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation: Option<ConversationReport>,
    /// The agent's text field could not be read at least once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unread: Option<UnreadReport>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessReport {
    pub pid: u32,
    /// The name of its program's file, which for some agents is their version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub program: Option<String>,
    /// It is the agent.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub agent: bool,
}

/// What tells the hub that a session does what it does at this moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatusFrom {
    /// Nothing says that it does anything.
    Nothing,
    /// The title the agent gave its terminal.
    Title,
    /// What the agent draws.
    Screen,
    /// The hub does not know the agent's signs, and its screen goes on
    /// changing.
    Changes,
    /// The shell runs a command.
    Command,
    /// The agent itself does nothing, and agents it started work for it.
    Subagents,
    /// A sign added after this client.
    #[serde(other)]
    Unknown,
}

/// What the hub knows of the conversation an agent has open.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationReport {
    /// The harness's id of it. Absent while the hub found none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// How it was found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<ConversationFrom>,
    /// The size of the file it is in, in bytes; absent when that is not there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    /// When something was last written there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub written_at: Option<u64>,
    /// Why it cannot be read, while a device follows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

/// How the hub found an agent's conversation, the surest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConversationFrom {
    /// The agent's hook told it.
    Hook,
    /// The harness noted it for its process or terminal.
    Note,
    /// The title of the terminal names it.
    Title,
    /// The terminal shows how it ends.
    Screen,
    /// The agent was started with it.
    Started,
    /// It is the one written to in the agent's folder while the agent worked,
    /// which can be another agent's when two work there.
    Newest,
    /// A hub before this one found it.
    Earlier,
    /// A way added after this client.
    #[serde(other)]
    Unknown,
}

/// How often the text field of a session's agent could not be read for a
/// moment or longer, and what is known of the last time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnreadReport {
    pub times: u32,
    pub last: u64,
    /// It cannot be read now.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub now: bool,
    pub why: UnreadWhy,
    /// The size the terminal had then.
    pub cols: u16,
    pub rows: u16,
}

/// What stood in the way of reading an agent's text field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnreadWhy {
    /// The agent never showed one that the hub knows: it may be a version
    /// that looks different.
    Never,
    /// It showed one before, and something the hub does not know stands in
    /// its place.
    Covered,
    /// Nothing is on the screen.
    Empty,
    /// The agent said that it draws, and never that it is done.
    Drawing,
    /// A reason added after this client.
    #[serde(other)]
    Unknown,
}

/// Something that went wrong.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trouble {
    pub kind: TroubleKind,
    /// When it last did.
    pub at: u64,
    /// How often, one right after the other or not.
    pub times: u32,
    /// The session it was about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// What it was, in English, with the system's own words.
    pub what: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TroubleKind {
    /// A device was refused, or its connection broke off.
    Connection,
    /// The port for other machines could not be opened.
    Reach,
    /// The hub lost the terminals, or cannot open any.
    Terminals,
    /// A conversation could not be read.
    Transcript,
    /// The computer could not be kept awake.
    Awake,
    /// A kind added after this client.
    #[serde(other)]
    Unknown,
}

/// What a device says of itself in the `User-Agent` of its first request:
/// `Miniphant/0.1.12`, or `Miniphant/0.1.12 (ssh)`, as the hub cannot see by
/// itself what came through SSH.
pub fn user_agent(version: &str, ssh: bool) -> String {
    let way = if ssh { " (ssh)" } else { "" };
    format!("Miniphant/{version}{way}")
}

/// The version in such a header, and whether the device came over SSH. None
/// for anything else.
pub fn read_user_agent(header: &str) -> Option<(&str, bool)> {
    let said = header.strip_prefix("Miniphant/")?;
    let (version, way) = said.split_once(' ').unwrap_or((said, ""));
    let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+');
    let known = (1..=32).contains(&version.len()) && version.bytes().all(plain);
    known.then_some((version, way == "(ssh)"))
}

/// `text` with `~` in place of the home folder `home`, which has the user's
/// name in it, also where a harness made the name of a folder of its path:
/// `~/.claude/projects/~-src-web`.
pub fn without_home(text: &str, home: &str) -> String {
    let home = home.trim_end_matches('/');
    if home.is_empty() {
        return text.to_owned();
    }
    let sign = |c: char| if c.is_ascii_alphanumeric() { c } else { '-' };
    let as_name: String = home.chars().map(sign).collect();
    replaced(&replaced(text, home), &as_name)
}

/// `text` with `~` for each `part` that ends there.
fn replaced(text: &str, part: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(part) {
        let (before, after) = (&rest[..at], &rest[at + part.len()..]);
        out.push_str(before);
        let goes_on = after.starts_with(char::is_alphanumeric);
        out.push_str(if goes_on { part } else { "~" });
        rest = after;
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_home_folder_is_left_out_of_every_kind_of_path() {
        for (text, shown) in [
            ("/Users/ann/src/web", "~/src/web"),
            ("/Users/ann", "~"),
            ("/Users/anna/src", "/Users/anna/src"),
            (
                "cannot open /Users/ann/.claude/projects/-Users-ann-src-web/a.jsonl: gone",
                "cannot open ~/.claude/projects/~-src-web/a.jsonl: gone",
            ),
            ("/srv/web", "/srv/web"),
        ] {
            assert_eq!(without_home(text, "/Users/ann/"), shown);
        }
        assert_eq!(without_home("/srv/web", "/"), "/srv/web");
    }

    #[test]
    fn a_device_says_its_version_and_whether_it_came_over_ssh() {
        for ssh in [true, false] {
            let said = user_agent("0.1.12", ssh);
            assert_eq!(read_user_agent(&said), Some(("0.1.12", ssh)));
        }
        for other in ["curl/8.1", "Miniphant/", "Miniphant/<b>", ""] {
            assert_eq!(read_user_agent(other), None, "{other}");
        }
    }
}
