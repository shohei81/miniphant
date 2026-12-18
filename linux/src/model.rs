//! The app's state, apart from any widget: the paired machines as far as
//! their hubs have told this device, and what the user chose to look at.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use mphant_client::Client;
use mphant_protocol::{Approval, Bot, ChatMessage, Fix, PairingLink, Problem, Role, Session};
use serde::{Deserialize, Serialize};

use crate::audio::Player;

pub type MachineId = String;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SessionRef {
    pub machine: MachineId,
    pub session: String,
}

/// A first message a new session did not take when it opened, waiting in
/// its composer until sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unsent {
    pub text: String,
    /// Why it was not sent, one line under the composer.
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BotRef {
    pub machine: MachineId,
    pub bot: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tab {
    #[default]
    Sessions,
    Bots,
    Inbox,
}

impl Tab {
    pub const ALL: [Tab; 3] = [Tab::Sessions, Tab::Bots, Tab::Inbox];

    pub fn title(self) -> &'static str {
        match self {
            Tab::Sessions => "Sessions",
            Tab::Bots => "Bots",
            Tab::Inbox => "Inbox",
        }
    }
}

/// Which theme the app wears: the system's, or one chosen in Settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

/// Something that waits for the user, as the inbox lists it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum InboxItem {
    Approval(MachineId, u64),
    Session(SessionRef),
}

/// Where a machine's connection stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnState {
    Connecting,
    Connected,
    /// Failed, and tried again after a pause.
    Retrying(String),
    /// The hub no longer knows this device.
    Rejected,
    /// The hub's certificate is not the one from the pairing link.
    Untrusted(String),
    /// No pairing link was found for the machine: why, when known.
    LinkMissing(Option<String>),
}

/// The marks a row can carry; one at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    None,
    Working,
    Attention,
    Unseen,
}

pub fn session_mark(status: &str) -> Mark {
    match status {
        "working" => Mark::Working,
        "blocked" => Mark::Attention,
        "done" => Mark::Unseen,
        _ => Mark::None,
    }
}

/// The terminal title, or the best stand-in when the agent has not set one.
pub fn session_title(session: &Session) -> String {
    if let Some(title) = session.title.as_deref().filter(|t| !t.is_empty()) {
        return title.to_owned();
    }
    if let Some(cwd) = session.cwd.as_deref().filter(|c| !c.is_empty()) {
        return cwd
            .rsplit('/')
            .find(|p| !p.is_empty())
            .unwrap_or(cwd)
            .to_owned();
    }
    session.pane_id.clone()
}

/// What a row calls the session: its workspace.
pub fn session_name(session: &Session) -> String {
    if session.workspace.is_empty() {
        session_title(session)
    } else {
        session.workspace.clone()
    }
}

/// A session header's details: the agent, where it works (the repository
/// and branch as the hub reads them, else the folder with the home
/// directory shortened as a shell would) and the machine.
pub fn session_detail(session: &Session, machine: &str) -> String {
    let place = match (
        &session.repo,
        session.cwd.as_deref().filter(|c| !c.is_empty()),
    ) {
        (Some(repo), _) => Some(match &session.branch {
            Some(branch) => format!("{repo} on {branch}"),
            None => repo.clone(),
        }),
        (None, Some(cwd)) => Some(shorten_home(cwd)),
        (None, None) => None,
    };
    let mut parts = vec![session.agent.clone()];
    parts.extend(place);
    parts.push(machine.to_owned());
    parts.join(" · ")
}

/// A bot header's details: the engine, the model when one is set, and the
/// machine.
pub fn bot_detail(bot: &Bot, machine: &str) -> String {
    let mut parts = vec![bot.engine.clone()];
    parts.extend(bot.model.clone());
    parts.push(machine.to_owned());
    parts.join(" · ")
}

/// How long ago something happened, for a row's trailing slot: `now`,
/// `4m`, `3h`, `2d`, `3w`.
pub fn age(seconds: i64) -> String {
    let minutes = seconds.max(0) / 60;
    match minutes {
        0 => "now".to_owned(),
        1..60 => format!("{minutes}m"),
        _ if minutes < 24 * 60 => format!("{}h", minutes / 60),
        _ if minutes < 7 * 24 * 60 => format!("{}d", minutes / (24 * 60)),
        _ => format!("{}w", minutes / (7 * 24 * 60)),
    }
}

/// The age of a Unix time, now.
pub fn age_of(at: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    age(now as i64 - at as i64)
}

fn shorten_home(path: &str) -> String {
    if path == "/root" || path.starts_with("/root/") {
        return format!("~{}", &path[5..]);
    }
    for root in ["/home/", "/Users/"] {
        if let Some(rest) = path.strip_prefix(root) {
            return match rest.find('/') {
                Some(slash) => format!("~{}", &rest[slash..]),
                None => "~".to_owned(),
            };
        }
    }
    path.to_owned()
}

pub fn is_engine_change(message: &ChatMessage) -> bool {
    message.mark == Some(mphant_protocol::Mark::EngineChanged)
}

/// One bot's conversation as far as this device has seen it: the end of the
/// hub's history with live messages applied on top, in `seq` order.
#[derive(Default)]
pub struct ChatLog {
    pub messages: Vec<ChatMessage>,
    /// False until a history arrived, so an empty chat is not shown too early.
    pub loaded: bool,
    pub failure: Option<String>,
    /// True once the chat was opened: its history is fetched again on every
    /// reconnect.
    pub followed: bool,
    arrived_while_loading: Option<Vec<ChatMessage>>,
    /// Problems whose fix was applied on this device since they were shown.
    pub fixed: HashSet<u64>,
    /// What the hub warned when this device last made or changed the bot,
    /// e.g. an engine that acts without asking; shown above its
    /// conversation until dismissed.
    pub warning: Option<String>,
}

impl ChatLog {
    pub fn last_reply(&self) -> Option<&ChatMessage> {
        self.messages.iter().rev().find(|m| m.role == Role::Bot)
    }

    pub fn apply(&mut self, message: ChatMessage) {
        if let Some(arrived) = &mut self.arrived_while_loading {
            arrived.push(message.clone());
        }
        self.put(message);
    }

    pub fn clear(&mut self) {
        self.messages.clear();
        self.fixed.clear();
        if self.arrived_while_loading.is_some() {
            self.arrived_while_loading = Some(Vec::new());
        }
    }

    pub fn key_stored(&mut self, secret: &str) {
        self.mark_fixed(|p| p.fix == Some(Fix::AddKey) && p.secret.as_deref() == Some(secret));
    }

    pub fn engine_changed(&mut self) {
        self.mark_fixed(|p| p.fix == Some(Fix::ChangeEngine));
    }

    fn mark_fixed(&mut self, applies: impl Fn(&Problem) -> bool) {
        for message in &self.messages {
            if message.problem.as_ref().is_some_and(&applies) {
                self.fixed.insert(message.seq);
            }
        }
    }

    pub fn begin_loading(&mut self) {
        self.arrived_while_loading = Some(Vec::new());
    }

    pub fn finish_loading(&mut self, history: Vec<ChatMessage>) {
        self.messages = history;
        // A live message may be older than the history that crossed it on
        // the way; it must not take back text the history already has.
        for message in self.arrived_while_loading.take().unwrap_or_default() {
            let stale = self
                .messages
                .iter()
                .find(|m| m.seq == message.seq)
                .is_some_and(|known| {
                    (known.done && !message.done) || known.text.len() > message.text.len()
                });
            if !stale {
                self.put(message);
            }
        }
        self.loaded = true;
        self.failure = None;
    }

    pub fn fail_loading(&mut self, reason: String) {
        self.arrived_while_loading = None;
        self.failure = Some(reason);
    }

    fn put(&mut self, message: ChatMessage) {
        if let Some(known) = self
            .messages
            .iter_mut()
            .rev()
            .find(|m| m.seq == message.seq)
        {
            *known = message;
        } else if let Some(next) = self.messages.iter().position(|m| m.seq > message.seq) {
            self.messages.insert(next, message);
        } else {
            self.messages.push(message);
        }
    }
}

/// Sessions that started or stopped waiting for the user with one update.
#[derive(Default)]
pub struct BlockedChange {
    pub began: Vec<Session>,
    pub ended: Vec<String>,
}

/// One paired machine: its hub connection and what the hub reported.
pub struct Machine {
    pub id: MachineId,
    /// The name the user gave it here; the hub's own otherwise.
    pub custom_name: Option<String>,
    pub client: Option<Arc<Client>>,
    /// Identifies the current connection, so late events of a replaced one
    /// are dropped.
    pub generation: u64,
    pub state: ConnState,
    pub address: Option<String>,
    /// The relay the user chose for this machine, over the hub's.
    pub relay: Option<String>,
    /// The relay the machine's link names, which its hub keeps current.
    pub hub_relay: Option<String>,
    /// The link the client was last started with, with the relay its hub
    /// last named; a credential, so never shown.
    pub link: Option<PairingLink>,
    pub hub_name: Option<String>,
    /// The protocol version the hub announced; 0 until it did.
    pub protocol: u32,
    pub herdr_online: bool,
    pub control: bool,
    pub herdr_socket: String,
    pub sessions: Vec<Session>,
    pub bots: Vec<Bot>,
    pub approvals: Vec<Approval>,
    pub chats: HashMap<String, ChatLog>,
    /// The conversations of the sessions shown as a chat, by session id.
    pub session_chats: HashMap<String, ChatLog>,
    /// The folders sessions were opened in from this app, most recent first.
    pub folders: Vec<String>,
    /// Statuses in the last update with herdr online; `None` until the first.
    known_statuses: Option<HashMap<String, String>>,
    /// The message each bot's reply notification is about, by bot, so that
    /// a reply seen on another device takes it away (#33).
    pub notified_replies: HashMap<String, u64>,
    /// Where a call's audio from this hub is played, while there is a call.
    pub player: Arc<Mutex<Option<Player>>>,
}

impl Machine {
    pub fn new(id: MachineId, custom_name: Option<String>) -> Self {
        Self {
            id,
            custom_name,
            client: None,
            generation: 0,
            state: ConnState::LinkMissing(None),
            address: None,
            relay: None,
            hub_relay: None,
            link: None,
            hub_name: None,
            protocol: 0,
            herdr_online: true,
            control: true,
            herdr_socket: String::new(),
            sessions: Vec::new(),
            bots: Vec::new(),
            approvals: Vec::new(),
            chats: HashMap::new(),
            session_chats: HashMap::new(),
            folders: Vec::new(),
            known_statuses: None,
            notified_replies: HashMap::new(),
            player: Arc::new(Mutex::new(None)),
        }
    }

    pub fn name(&self) -> String {
        self.custom_name
            .clone()
            .or_else(|| self.hub_name.clone())
            .or_else(|| self.address.clone())
            .unwrap_or_else(|| "Machine".to_owned())
    }

    /// True when the hub runs on this computer, so its sessions can be
    /// attached to directly through the local herdr.
    pub fn is_local(&self) -> bool {
        self.address.as_deref().is_some_and(is_loopback)
    }

    /// True in the states that end the connection for good.
    pub fn is_stopped(&self) -> bool {
        matches!(
            self.state,
            ConnState::Rejected | ConnState::Untrusted(_) | ConnState::LinkMissing(_)
        )
    }

    pub fn connected(&self) -> bool {
        self.state == ConnState::Connected
    }

    /// Whether the hub lists skills and lets a bot's be chosen (protocol 16).
    pub fn has_skills(&self) -> bool {
        self.protocol >= 16
    }

    pub fn can_change_voice(&self) -> bool {
        self.connected() && self.control
    }

    pub fn session(&self, id: &str) -> Option<&Session> {
        self.sessions.iter().find(|s| s.id == id)
    }

    pub fn bot(&self, name: &str) -> Option<&Bot> {
        self.bots.iter().find(|b| b.name == name)
    }

    pub fn chat(&mut self, bot: &str) -> &mut ChatLog {
        self.chats.entry(bot.to_owned()).or_default()
    }

    /// Where the machine's hub is and, if it cannot be reached, why.
    pub fn connection_detail(&self) -> String {
        let address = self
            .address
            .clone()
            .unwrap_or_else(|| "No pairing link".to_owned());
        match &self.state {
            ConnState::Retrying(reason) | ConnState::Untrusted(reason) => {
                format!("{address}\n{reason}")
            }
            _ => address,
        }
    }

    /// Takes a new connection: what the old one reported is forgotten.
    pub fn reset_for(&mut self, link: &PairingLink, client: Arc<Client>, generation: u64) {
        self.generation = generation;
        self.client = Some(client);
        self.address = Some(link.addr.clone());
        self.hub_relay = link.relay.clone();
        self.link = Some(link.clone());
        self.state = ConnState::Connecting;
        self.sessions.clear();
        self.bots.clear();
        self.approvals.clear();
        self.chats.clear();
        self.session_chats.clear();
        self.herdr_online = true;
        self.known_statuses = None;
    }

    /// The client core gave up for good, so what it reported is gone.
    pub fn stop(&mut self, state: ConnState) -> BlockedChange {
        self.state = state;
        self.client = None;
        let ended = self
            .sessions
            .iter()
            .filter(|s| s.status == "blocked")
            .map(|s| s.id.clone())
            .collect();
        self.sessions.clear();
        self.bots.clear();
        self.chats.clear();
        self.session_chats.clear();
        self.approvals.clear();
        BlockedChange {
            began: Vec::new(),
            ended,
        }
    }

    pub fn apply_machine(&mut self, machine: mphant_client::Machine) -> BlockedChange {
        self.hub_name = Some(machine.name);
        self.protocol = machine.protocol;
        self.herdr_online = machine.online;
        self.control = machine.control;
        self.herdr_socket = machine.herdr_socket;
        self.sessions = machine.sessions;
        // While herdr is down the hub reports no sessions. Keeping the last
        // statuses avoids announcing every blocked session again when it
        // comes back.
        if !machine.online {
            return BlockedChange::default();
        }
        let statuses: HashMap<String, String> = self
            .sessions
            .iter()
            .map(|s| (s.id.clone(), s.status.clone()))
            .collect();
        let change = match &self.known_statuses {
            // The first update is the baseline: what is already blocked
            // shows in the inbox without a notification.
            None => BlockedChange::default(),
            Some(known) => BlockedChange {
                began: self
                    .sessions
                    .iter()
                    .filter(|s| {
                        s.status == "blocked"
                            && known.get(&s.id).map(String::as_str) != Some("blocked")
                    })
                    .cloned()
                    .collect(),
                ended: known
                    .iter()
                    .filter(|(id, status)| {
                        *status == "blocked"
                            && statuses.get(*id).map(String::as_str) != Some("blocked")
                    })
                    .map(|(id, _)| id.clone())
                    .collect(),
            },
        };
        self.known_statuses = Some(statuses);
        change
    }

    pub fn apply_bots(&mut self, bots: Vec<Bot>) {
        // A removed bot's conversation is gone with it.
        self.chats
            .retain(|name, _| bots.iter().any(|b| &b.name == name));
        self.bots = bots;
    }

    /// The hub confirmed this bot is gone: its warning goes now, not with
    /// the next bot list.
    pub fn bot_removed(&mut self, name: &str) {
        if let Some(chat) = self.chats.get_mut(name) {
            chat.warning = None;
        }
    }

    /// Takes the approvals now waiting, and says which are new and which went.
    pub fn apply_approvals(&mut self, approvals: Vec<Approval>) -> (Vec<Approval>, Vec<u64>) {
        let added = approvals
            .iter()
            .filter(|a| !self.approvals.iter().any(|o| o.id == a.id))
            .cloned()
            .collect();
        let removed = self
            .approvals
            .iter()
            .filter(|o| !approvals.iter().any(|a| a.id == o.id))
            .map(|o| o.id)
            .collect();
        self.approvals = approvals;
        (added, removed)
    }
}

/// Whether a `host:port` hub address names this machine itself.
pub fn is_loopback(address: &str) -> bool {
    let host = match address.rfind(':') {
        Some(colon) => &address[..colon],
        None => address,
    };
    let host = host.trim_matches(['[', ']']);
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    host.parse::<std::net::IpAddr>()
        .is_ok_and(|ip| ip.is_loopback())
}

/// How many folders New session offers and keeps per machine.
pub const SESSION_FOLDERS: usize = 8;

/// The harnesses New session starts, in herdr's names; `None` is a plain
/// shell.
pub const SESSION_HARNESSES: [Option<&str>; 6] = [
    Some("claude"),
    Some("codex"),
    Some("opencode"),
    Some("omp"),
    Some("grok"),
    None,
];

/// The folders New session offers on a machine: those sessions were last
/// opened in from this app, most recent first, then the folders its live
/// sessions work in, each once and at most [`SESSION_FOLDERS`] in all.
pub fn session_folders<'a>(
    recent: &'a [String],
    working: impl IntoIterator<Item = &'a str>,
) -> Vec<String> {
    let mut folders: Vec<String> = Vec::new();
    for folder in recent.iter().map(String::as_str).chain(working) {
        let folder = trimmed_folder(folder);
        if !folder.is_empty() && !folders.iter().any(|f| *f == folder) {
            folders.push(folder.to_owned());
        }
        if folders.len() == SESSION_FOLDERS {
            break;
        }
    }
    folders
}

/// `recent` with `folder` put first, as kept after a session opens in it.
pub fn remembering_folder(folder: &str, recent: &[String]) -> Vec<String> {
    let folder = trimmed_folder(folder);
    std::iter::once(folder)
        .chain(recent.iter().map(String::as_str).filter(|f| *f != folder))
        .take(SESSION_FOLDERS)
        .map(str::to_owned)
        .collect()
}

/// The same folder however it was written: no trailing slash but on `/`.
fn trimmed_folder(folder: &str) -> &str {
    let folder = folder.trim();
    match folder.trim_end_matches('/') {
        "" if folder.starts_with('/') => "/",
        trimmed => trimmed,
    }
}

/// Accented Latin letters and the plain letters they fold to, for
/// [`bot_name`]: Latin-1 and Latin Extended-A, as Unicode decomposes them.
const ACCENTED: &str = "ÀÁÂÃÄÅÇÈÉÊËÌÍÎÏÑÒÓÔÕÖÙÚÛÜÝàáâãäåçèéêëìíîïñòóôõöùúûüýÿĀāĂăĄąĆćĈĉĊċČčĎďĒēĔĕĖėĘęĚěĜĝĞğĠġĢģĤĥĨĩĪīĬĭĮįİĴĵĶķĹĺĻļĽľŃńŅņŇňŌōŎŏŐőŔŕŖŗŘřŚśŜŝŞşŠšŢţŤťŨũŪūŬŭŮůŰűŲųŴŵŶŷŸŹźŻżŽž";
const PLAIN: &str = "aaaaaaceeeeiiiinooooouuuuyaaaaaaceeeeiiiinooooouuuuyyaaaaaaccccccccddeeeeeeeeeegggggggghhiiiiiiiiijjkkllllllnnnnnnoooooorrrrrrssssssssttttuuuuuuuuuuuuwwyyyzzzzzz";

/// The name a bot titled `title` gets on the hub, as the hub allows bot
/// names: 1 to 32 of `a-z`, `0-9` and `-`, not starting with `-`. Letters
/// lose their accents and case; every run of anything else becomes one `-`.
/// `None` when nothing of `title` is allowed, e.g. a title in Japanese: the
/// hub then names the bot after its role. The Android app's rule.
pub fn bot_name(title: &str) -> Option<String> {
    let mut name = String::new();
    for c in title.chars() {
        let c = ACCENTED
            .chars()
            .position(|a| a == c)
            .and_then(|i| PLAIN.chars().nth(i))
            .unwrap_or(c)
            .to_ascii_lowercase();
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            name.push(c);
        } else if !name.is_empty() && !name.ends_with('-') {
            name.push('-');
        }
    }
    name.truncate(32);
    let name = name.trim_end_matches('-');
    (!name.is_empty()).then(|| name.to_owned())
}

/// What stops a new bot titled `title` on a machine whose bots are named
/// `taken`: no name, or the name of a bot there, which it says.
pub fn name_problem<'a>(
    title: &str,
    mut taken: impl Iterator<Item = &'a str>,
) -> Option<NameProblem> {
    if title.trim().is_empty() {
        return Some(NameProblem::Empty);
    }
    let name = bot_name(title.trim())?;
    taken.any(|t| t == name).then_some(NameProblem::Taken(name))
}

/// Why a new bot cannot be titled so, before the hub is asked.
#[derive(Debug, PartialEq)]
pub enum NameProblem {
    Empty,
    Taken(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bot_that_leaves_the_list_takes_its_warning_with_it() {
        let bot = |name: &str| -> Bot {
            serde_json::from_value(serde_json::json!({
                "name": name, "title": name, "engine": "codex", "busy": false, "routines": []
            }))
            .unwrap()
        };
        let mut m = Machine::new("hub".into(), None);
        m.apply_bots(vec![bot("pal"), bot("scribe")]);
        m.chat("pal").warning = Some("Acts without asking".into());
        m.chat("scribe").warning = Some("Reads everything".into());
        m.apply_bots(vec![bot("scribe")]);
        assert_eq!(m.chats.get("pal").and_then(|c| c.warning.as_ref()), None);
        // A bot made again under the same name starts without the old warning.
        m.apply_bots(vec![bot("pal"), bot("scribe")]);
        assert_eq!(m.chat("pal").warning, None);
        assert_eq!(
            m.chat("scribe").warning.as_deref(),
            Some("Reads everything")
        );
    }

    #[test]
    fn a_removed_bot_loses_its_warning_at_once_and_others_keep_theirs() {
        let mut m = Machine::new("hub".into(), None);
        m.chat("pal").warning = Some("Acts without asking".into());
        m.chat("scribe").warning = Some("Reads everything".into());
        m.bot_removed("pal");
        assert_eq!(m.chat("pal").warning, None);
        assert_eq!(
            m.chat("scribe").warning.as_deref(),
            Some("Reads everything")
        );
        m.bot_removed("ghost");
        assert!(!m.chats.contains_key("ghost"));
    }

    #[test]
    fn ages_count_in_the_largest_whole_unit() {
        assert_eq!(age(30), "now");
        assert_eq!(age(4 * 60 + 59), "4m");
        assert_eq!(age(3 * 3600), "3h");
        assert_eq!(age(2 * 86400 + 10), "2d");
        assert_eq!(age(22 * 86400), "3w");
        assert_eq!(age(-5), "now");
    }

    #[test]
    fn a_bot_is_named_from_its_title_as_the_hub_allows() {
        assert_eq!(bot_name("Pal").as_deref(), Some("pal"));
        assert_eq!(
            bot_name("  Café Crème! 2 ").as_deref(),
            Some("cafe-creme-2")
        );
        assert_eq!(bot_name("--Ünïcode__bot--").as_deref(), Some("unicode-bot"));
        assert_eq!(bot_name("秘書"), None);
        assert_eq!(bot_name(&"a".repeat(40)).map(|n| n.len()), Some(32));
        assert_eq!(
            bot_name(&format!("{} b", "a".repeat(31))).as_deref(),
            Some(&*"a".repeat(31))
        );
    }

    #[test]
    fn a_title_whose_name_a_bot_has_is_refused() {
        let taken = ["pal", "scribe"];
        assert_eq!(
            name_problem(" ", taken.into_iter()),
            Some(NameProblem::Empty)
        );
        assert_eq!(
            name_problem("PAL", taken.into_iter()),
            Some(NameProblem::Taken("pal".into()))
        );
        assert_eq!(name_problem("Pal 2", taken.into_iter()), None);
        assert_eq!(name_problem("秘書", taken.into_iter()), None);
    }

    #[test]
    fn new_session_offers_recent_folders_first_each_once() {
        let recent = vec!["/src/app/".to_owned(), "/src/hub".to_owned()];
        let offered = session_folders(&recent, ["/src/hub", "/tmp", "", "/src/app"]);
        assert_eq!(offered, ["/src/app", "/src/hub", "/tmp"]);
        let many: Vec<String> = (0..20).map(|n| format!("/d{n}")).collect();
        assert_eq!(session_folders(&many, ["/x"]).len(), SESSION_FOLDERS);
    }

    #[test]
    fn an_opened_folder_moves_to_the_front_of_the_recent_ones() {
        let recent = vec!["/a".to_owned(), "/b".to_owned(), "/c".to_owned()];
        assert_eq!(remembering_folder("/c/", &recent), ["/c", "/a", "/b"]);
        assert_eq!(remembering_folder("/", &[]), ["/"]);
    }

    #[test]
    fn loopback_addresses_are_this_machine() {
        assert!(is_loopback("127.0.0.1:4747"));
        assert!(is_loopback("127.3.0.1:4747"));
        assert!(is_loopback("[::1]:4747"));
        assert!(is_loopback("localhost:4747"));
        assert!(!is_loopback("100.64.0.7:4747"));
        assert!(!is_loopback("studio.local:4800"));
    }

    #[test]
    fn home_directories_are_shortened_as_a_shell_would() {
        assert_eq!(shorten_home("/home/ann/src/x"), "~/src/x");
        assert_eq!(shorten_home("/Users/ann"), "~");
        assert_eq!(shorten_home("/root/x"), "~/x");
        assert_eq!(shorten_home("/srv/x"), "/srv/x");
    }
}
