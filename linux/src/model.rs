//! The app's state, apart from any widget: the paired machines as far as
//! their hubs have told this device.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use mphant_client::entry::free_name;
use mphant_client::usage::MachineUsage;
use mphant_client::{Client, Route};
use mphant_desk::{Changes as Edits, SessionInfo, SessionRef, Status};
use mphant_protocol::login::{Login, Reach};
use mphant_protocol::{Awake, DeviceInfo, DeviceKind, Harness, Session, SessionStatus};
use serde::{Deserialize, Serialize};

use crate::conversation::ChatLog;
use crate::l10n::tr;

pub type MachineId = String;

/// What the user is told with notifications on this computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tells {
    /// Any of it.
    pub on: bool,
    pub waiting: bool,
    pub finished: bool,
    pub notices: bool,
}

impl Default for Tells {
    fn default() -> Self {
        Self {
            on: true,
            waiting: true,
            finished: true,
            notices: true,
        }
    }
}

/// Where a machine's connection stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnState {
    Connecting,
    Connected,
    /// Failed, and tried again after a pause. Why, the check tells.
    Retrying,
    /// `ssh` has something to ask, such as a password.
    SignIn,
    /// The hub is of a version this app does not speak to; tried again now
    /// and then, for when it was updated.
    Outdated(String),
    /// The hub no longer knows this device.
    Rejected,
    /// The hub's certificate is not the one it had when it was added.
    Untrusted(String),
    /// There is no login for the machine that leads to it: why, when known.
    NoLogin(Option<String>),
}

pub fn status(status: SessionStatus) -> Status {
    match status {
        SessionStatus::Working => Status::Working,
        SessionStatus::Blocked => Status::Blocked,
        SessionStatus::Done => Status::Done,
        SessionStatus::Idle => Status::Idle,
        SessionStatus::Unknown => Status::Unknown,
    }
}

/// What the strip over the windows says of the session with the keyboard:
/// the title its program set, where it works and the machine.
pub fn session_detail(session: &Session, machine: Option<&str>) -> String {
    let place = match (&session.repo, &session.cwd) {
        (Some(repo), _) => Some(match &session.branch {
            Some(branch) => format!("{repo} ({branch})"),
            None => repo.clone(),
        }),
        (None, cwd) => cwd.as_deref().map(shorten_home),
    };
    [session.title.clone(), place, machine.map(str::to_owned)]
        .into_iter()
        .flatten()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// What a machine is listed as that says it is called `says`, beside those
/// listed as `others`: no hub gets the name of another machine by saying it.
/// `now`, what it is listed as already, stays its own.
pub fn listed_as(says: &str, now: Option<&str>, others: &[String]) -> String {
    if now == Some(says) {
        return says.to_owned();
    }
    free_name(says, others.iter().map(String::as_str))
}

/// How long ago something happened, for a row's trailing slot: `now`,
/// `4m`, `3h`, `2d`, `3w`.
pub fn age(seconds: i64) -> String {
    let minutes = seconds.max(0) / 60;
    match minutes {
        0 => tr("now", "今").to_owned(),
        1..60 => format!("{minutes}m"),
        _ if minutes < 24 * 60 => format!("{}h", minutes / 60),
        _ if minutes < 7 * 24 * 60 => format!("{}d", minutes / (24 * 60)),
        _ => format!("{}w", minutes / (7 * 24 * 60)),
    }
}

/// The age of a Unix time, now.
pub fn age_of(at: u64) -> String {
    age(now() as i64 - at as i64)
}

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// That a machine is silent, and since when: the time today, the weekday within six
/// days, else the date.
fn since(at: u64) -> Option<String> {
    let then = gtk::glib::DateTime::from_unix_local(at as i64).ok()?;
    let days = days_since(at);
    if days == 0 {
        let time = then.format("%H:%M").ok()?;
        return Some(tr(
            format!("Reconnecting · away since {time}"),
            format!("再接続中 · {time}から切断"),
        ));
    }
    if days <= 6 {
        let (english, japanese) = [
            ("Monday", "月"),
            ("Tuesday", "火"),
            ("Wednesday", "水"),
            ("Thursday", "木"),
            ("Friday", "金"),
            ("Saturday", "土"),
            ("Sunday", "日"),
        ][(then.day_of_week() - 1) as usize];
        return Some(tr(
            format!("Reconnecting · away since {english}"),
            format!("再接続中 · {japanese}曜日から切断"),
        ));
    }
    let (_, month, day) = then.ymd();
    let short = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ][(month - 1) as usize];
    Some(tr(
        format!("Reconnecting · away since {short} {day}"),
        format!("再接続中 · {month}月{day}日から切断"),
    ))
}

/// The day of a Unix time, counted from now: `Today`, `Yesterday`, `3 weeks
/// ago`.
pub fn day_of(at: u64) -> String {
    days_ago(days_since(at))
}

/// How many midnights ago it was here.
fn days_since(at: u64) -> u32 {
    let day = |unix: i64| {
        let time = gtk::glib::DateTime::from_unix_local(unix).ok()?;
        let (year, month, day) = time.ymd();
        gtk::glib::Date::from_dmy(
            day as u8,
            gtk::glib::DateMonth::__Unknown(month),
            year as u16,
        )
        .ok()
        .map(|date| date.julian())
    };
    match (day(now() as i64), day(at as i64)) {
        (Some(now), Some(then)) => now.saturating_sub(then),
        _ => 0,
    }
}

fn days_ago(days: u32) -> String {
    match days {
        0 => tr("Today", "今日").to_owned(),
        1 => tr("Yesterday", "昨日").to_owned(),
        2..14 => tr(format!("{days} days ago"), format!("{days}日前")),
        _ => tr(
            format!("{} weeks ago", days / 7),
            format!("{}週間前", days / 7),
        ),
    }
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

/// What changed for the notifications with one update of the sessions.
#[derive(Debug, Default, PartialEq)]
pub struct Changes {
    /// They wait for the user since this update.
    pub waiting: Vec<Session>,
    /// They finished their work with it.
    pub finished: Vec<Session>,
    /// They neither wait nor are unseen any more, or are gone.
    pub settled: Vec<String>,
}

/// One paired machine: its hub connection and what the hub reported.
pub struct Machine {
    pub id: MachineId,
    /// Its sessions show in this app; else it is only paired.
    pub shown: bool,
    /// It was this computer when its login was last read.
    pub here: bool,
    /// The name the user gave it here; the hub's own otherwise.
    pub custom_name: Option<String>,
    pub client: Option<Arc<Client>>,
    /// Identifies the current connection, so late events of a replaced one
    /// are dropped.
    pub generation: u64,
    pub state: ConnState,
    /// The host of the SSH configuration it is reached through, if it is.
    pub ssh: Option<String>,
    /// How it is reached now.
    pub route: Option<Route>,
    /// A credential, so never shown.
    pub login: Option<Login>,
    /// Of its hub's certificate, also where the login leads nowhere any more:
    /// what tells one machine from another. Names are what anybody says.
    pub fingerprint: Option<[u8; 32]>,
    /// What its hub says it is called, with a number behind it when another one is listed under that name.
    pub hub_name: Option<String>,
    /// When it last answered, in seconds since the Unix epoch.
    pub answered: Option<u64>,
    /// What may reach it, once it has said so.
    pub devices: Option<Vec<DeviceInfo>>,
    /// When its hub keeps it awake and what it does about it, once it has said
    /// so. Asked of this computer's alone.
    pub awake: Option<Awake>,
    pub control: bool,
    /// The protocol its hub speaks, as it said last; 0 until then.
    protocol: u32,
    pub sessions: Vec<Session>,
    /// The agents its hub knows, once it has said so.
    pub agents: Option<Vec<Harness>>,
    /// How much is left of its agents' limits, as it told last, also while it
    /// is away.
    pub usage: Option<MachineUsage>,
    /// The conversations windows show, by session id.
    pub chats: HashMap<String, ChatLog>,
    /// The sessions whose conversation the hub was asked for on this
    /// connection, ended ones too: it counts them until it is told to leave
    /// them, and refuses more than 32.
    followed: HashSet<String>,
    /// Statuses in the last update; `None` until the first.
    known: Option<HashMap<String, (SessionStatus, Option<String>)>>,
    /// The finished sessions its hub was told were seen.
    seen: HashSet<String>,
}

impl Machine {
    pub fn new(id: MachineId, custom_name: Option<String>) -> Self {
        Self {
            id,
            shown: true,
            here: false,
            custom_name,
            client: None,
            generation: 0,
            state: ConnState::Connecting,
            ssh: None,
            route: None,
            login: None,
            fingerprint: None,
            hub_name: None,
            answered: None,
            devices: None,
            awake: None,
            control: true,
            protocol: 0,
            sessions: Vec::new(),
            agents: None,
            usage: None,
            chats: HashMap::new(),
            followed: HashSet::new(),
            known: None,
            seen: HashSet::new(),
        }
    }

    pub fn name(&self) -> String {
        self.custom_name
            .clone()
            .or_else(|| self.hub_name.clone())
            .or_else(|| self.ssh.clone())
            .unwrap_or_else(|| tr("Machine", "マシン").to_owned())
    }

    /// True when the hub runs on this computer.
    pub fn is_local(&self) -> bool {
        self.ssh.is_none()
            && match &self.login {
                Some(login) => matches!(login.reach, Reach::Local(_)),
                None => self.here,
            }
    }

    /// Whether it is this computer, called `name`, without the login of its
    /// hub. One kept by an earlier version is told by its name: the app asks
    /// nobody but this computer's hub for that login.
    pub fn is_lost_local(&self, name: &str) -> bool {
        let is_called = || self.fingerprint.is_none() && self.hub_name.as_deref() == Some(name);
        self.login.is_none() && self.ssh.is_none() && (self.here || is_called())
    }

    pub fn connected(&self) -> bool {
        self.state == ConnState::Connected
    }

    pub fn session(&self, id: &str) -> Option<&Session> {
        self.sessions.iter().find(|s| s.id == id)
    }

    /// A session is on screen. Whether its hub is to be told: once each time
    /// it finished.
    pub fn see(&mut self, id: &str) -> bool {
        let is_done = |s: &Session| s.status == SessionStatus::Done;
        self.session(id).is_some_and(is_done) && self.seen.insert(id.to_owned())
    }

    /// How it is reached, as far as that is known.
    pub fn way(&self) -> &'static str {
        if self.is_local() {
            return tr("This computer", "このパソコン");
        }
        if self.ssh.is_some() {
            return "SSH";
        }
        match self.route.filter(|_| self.connected()) {
            Some(Route::Peer { tailscale: false }) => tr("On the same network", "同じネットワーク"),
            Some(Route::Peer { tailscale: true }) => tr("Over Tailscale", "Tailscale経由"),
            _ => "",
        }
    }

    /// How the machine is reached or, if it cannot be, why.
    pub fn connection_detail(&self) -> String {
        match &self.state {
            ConnState::Retrying => self.reconnecting(),
            ConnState::Untrusted(reason)
            | ConnState::Outdated(reason)
            | ConnState::NoLogin(Some(reason)) => reason.clone(),
            _ => self.way().to_owned(),
        }
    }

    /// `Reconnecting · away since Tuesday`.
    pub fn reconnecting(&self) -> String {
        let since = self.answered.and_then(since);
        since.unwrap_or_else(|| tr("Reconnecting…", "再接続中…").to_owned())
    }

    /// What the user has to do before it can be connected; none while the app
    /// goes on trying.
    pub fn needs(&self) -> Option<String> {
        let name = self.name();
        Some(match &self.state {
            ConnState::Connecting | ConnState::Connected | ConnState::Retrying => return None,
            ConnState::SignIn => tr(
                format!("Sign in to {name}: Settings › Devices"),
                format!("{name}にサインインしてください: 設定 › デバイス"),
            ),
            ConnState::Rejected | ConnState::NoLogin(_) => tr(
                format!("Connect to {name} again: Settings › Devices"),
                format!("{name}にもう一度接続してください: 設定 › デバイス"),
            ),
            ConnState::Outdated(_) => tr(
                format!("Update Miniphant on {name}"),
                format!("{name}のMiniphantを更新してください"),
            ),
            ConnState::Untrusted(_) => tr(
                format!("Check {name}: another hub answers in its place"),
                format!("{name}を確認してください。別のハブが応答しています"),
            ),
        })
    }

    /// What the user's other devices know it by.
    pub fn machine_id(&self) -> Option<String> {
        self.fingerprint
            .map(|hub| mphant_protocol::hex::encode(&hub))
    }

    /// Whether a phone or a tablet may reach it.
    fn has_phone(&self) -> Option<bool> {
        let devices = self.devices.as_ref()?;
        let is_phone = |d: &DeviceInfo| matches!(d.kind, DeviceKind::Phone | DeviceKind::Tablet);
        Some(devices.iter().any(is_phone))
    }

    /// Takes a new connection: what the old one reported is forgotten.
    pub fn reset_for(&mut self, login: Login, client: Arc<Client>, generation: u64) {
        self.generation = generation;
        self.client = Some(client);
        self.fingerprint = Some(login.fingerprint);
        self.login = Some(login);
        self.route = None;
        self.state = ConnState::Connecting;
        self.sessions.clear();
        self.followed.clear();
        self.seen.clear();
        self.known = None;
    }

    /// The client core gave up for good, so what it reported is gone.
    /// Answers with the sessions it had.
    pub fn stop(&mut self, state: ConnState) -> Vec<Session> {
        self.state = state;
        self.client = None;
        self.chats.clear();
        self.followed.clear();
        self.seen.clear();
        self.known = None;
        std::mem::take(&mut self.sessions)
    }

    pub fn apply(&mut self, machine: mphant_client::Machine) -> Changes {
        self.control = machine.control;
        self.protocol = machine.protocol;
        self.sessions = machine.sessions;
        let mut changes = Changes::default();
        // The first update is the baseline: what waited before shows in the
        // sidebar without a notification.
        if let Some(known) = &self.known {
            for session in &self.sessions {
                let before = known.get(&session.id);
                if before.is_some_and(|(status, _)| *status == session.status) {
                    continue;
                }
                // One that was cut off, as by a restart of its machine, did not
                // finish: another run of its agent is there now.
                let goes_on = before.is_none_or(|(_, run)| *run == session.run);
                match session.status {
                    SessionStatus::Blocked => changes.waiting.push(session.clone()),
                    // A shell whose command ended is no news.
                    SessionStatus::Done if session.agent.is_some() && goes_on => {
                        changes.finished.push(session.clone());
                    }
                    _ => {}
                }
            }
            for (id, (before, _)) in known {
                let now = self.session(id).map(|s| s.status);
                if now != Some(*before)
                    && matches!(before, SessionStatus::Blocked | SessionStatus::Done)
                    && !matches!(now, Some(SessionStatus::Blocked | SessionStatus::Done))
                {
                    changes.settled.push(id.clone());
                }
            }
        }
        self.known = Some(
            self.sessions
                .iter()
                .map(|s| (s.id.clone(), (s.status, s.run.clone())))
                .collect(),
        );
        self.chats
            .retain(|id, _| self.sessions.iter().any(|s| s.id == main(id)));
        let is_done = |s: &Session| s.status == SessionStatus::Done;
        self.seen
            .retain(|id| self.sessions.iter().any(|s| s.id == *id && is_done(s)));
        changes
    }

    /// The hub answers, for the first time or again. What was refused on the
    /// connection before may be asked for once more.
    pub fn reached(&mut self) {
        self.state = ConnState::Connected;
        self.chats.retain(|_, log| log.failure.is_none());
    }

    /// Whether the hub is to be asked for a session's conversation now, which
    /// is loading from here on: once on each connection, whatever it answers.
    /// The client follows it from then on.
    pub fn follow(&mut self, session: &str) -> bool {
        let is_known = |log: &ChatLog| log.generation == self.generation;
        if !self.connected() || self.chats.get(session).is_some_and(is_known) {
            return false;
        }
        let log = ChatLog::loading(self.generation);
        self.chats.insert(session.to_owned(), log);
        self.followed.insert(session.to_owned());
        true
    }

    /// Forgets the conversations that are not `kept`, and answers with those
    /// the hub is to leave.
    pub fn leave_others(&mut self, kept: &[&SessionRef]) -> Vec<String> {
        let id = &self.id;
        let is_kept = |session: &String| {
            let mut kept = kept.iter();
            kept.any(|at| at.session == *session && at.machine == *id)
        };
        self.chats.retain(|session, _| is_kept(session));
        let left = self.followed.extract_if(|session| !is_kept(session));
        left.collect()
    }

    /// The machine as the desk knows it.
    pub fn for_desk(&self) -> mphant_desk::Machine {
        mphant_desk::Machine {
            id: self.id.clone(),
            name: self.name(),
            // Only once it has told its sessions: before, those of the windows
            // would count as ended.
            connected: self.connected() && self.known.is_some(),
            protocol: self.protocol,
            control: self.control,
            here: self.is_local(),
            has_phone: self.has_phone(),
            machine_id: self.machine_id(),
            needs: self.needs(),
            sessions: self
                .sessions
                .iter()
                .map(|s| SessionInfo {
                    id: s.id.clone(),
                    agent: s.agent.clone(),
                    name: s.name.clone(),
                    title: s.title.clone(),
                    cwd: s.cwd.clone(),
                    branch: s.branch.clone(),
                    status: status(s.status),
                    chat: s.chat,
                    changes: s.changes.map(|changes| Edits {
                        files: changes.files,
                        added: changes.added,
                        removed: changes.removed,
                    }),
                    active_at: s.active_at,
                    subagents: s.subagents,
                    conversation: s.conversation.clone(),
                    model: s.model.clone(),
                    effort: s.effort.clone(),
                    pinned: s.pinned,
                    worktree: s.worktree,
                    program: s.program.clone(),
                    context: s.context.as_ref().map(|context| mphant_desk::ContextUse {
                        tokens: context.tokens,
                        window: context.window,
                        percent: context.percent().map(u32::from),
                        compact: context.compact.clone(),
                    }),
                })
                .collect(),
        }
    }

    pub fn session_ref(&self, session: &str) -> SessionRef {
        SessionRef {
            machine: self.id.clone(),
            session: session.to_owned(),
        }
    }
}

/// Whether the desk still has what it was told of a session's conversation
/// once it was given these machines: it forgets that with the session, whose
/// end only a machine that is there can tell.
pub fn remembers(machines: &[mphant_desk::Machine], session: &SessionRef) -> bool {
    let machine = machines.iter().find(|m| m.id == session.machine);
    machine.is_some_and(|machine| {
        let mut sessions = machine.sessions.iter();
        !machine.connected || sessions.any(|known| known.id == main(&session.session))
    })
}

/// The number of the session a conversation belongs to, which may be that of a
/// subagent ([`SessionRef::subagent`]).
fn main(conversation: &str) -> &str {
    conversation
        .split_once('/')
        .map_or(conversation, |(main, _)| main)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(id: &str, agent: Option<&str>, status: SessionStatus) -> Session {
        Session {
            id: id.into(),
            agent: agent.map(str::to_owned),
            name: "src".into(),
            status,
            title: None,
            cwd: Some("/home/ann/src".into()),
            chat: false,
            repo: None,
            branch: None,
            changes: None,
            active_at: None,
            conversation: None,
            model: None,
            effort: None,
            worktree: false,
            program: None,
            run: None,
            subagents: 0,
            context: None,
            pinned: false,
        }
    }

    fn update(sessions: Vec<Session>) -> mphant_client::Machine {
        mphant_client::Machine {
            name: "studio".into(),
            protocol: mphant_protocol::PROTOCOL_VERSION,
            version: None,
            control: true,
            sessions,
        }
    }

    #[test]
    fn only_what_changes_while_connected_is_news() {
        let ids = |sessions: &[Session]| sessions.iter().map(|s| s.id.clone()).collect::<Vec<_>>();
        let mut m = Machine::new("m".into(), None);
        use SessionStatus::*;
        // What waited before the app came is not news.
        m.state = ConnState::Connected;
        assert!(!m.for_desk().connected, "its sessions are not known yet");
        let first = m.apply(update(vec![
            session("1", Some("omp"), Blocked),
            session("2", Some("omp"), Working),
            session("3", None, Working),
        ]));
        assert_eq!(first, Changes::default());
        assert!(m.for_desk().connected);
        let next = m.apply(update(vec![
            session("1", Some("omp"), Working),
            session("2", Some("omp"), Done),
            // A shell's command ended.
            session("3", None, Done),
        ]));
        assert_eq!(next.settled, ["1"]);
        assert_eq!(ids(&next.finished), ["2"]);
        // It asks something without having been looked at, then is closed.
        let next = m.apply(update(vec![
            session("2", Some("omp"), Blocked),
            session("3", None, Done),
        ]));
        assert_eq!(ids(&next.waiting), ["2"]);
        assert!(next.settled.is_empty());
        let next = m.apply(update(vec![session("3", None, Done)]));
        assert_eq!(next.settled, ["2"]);
    }

    #[test]
    fn an_agent_that_was_cut_off_did_not_finish() {
        let mut m = Machine::new("m".into(), None);
        let run = |run: Option<&str>, status| Session {
            run: run.map(str::to_owned),
            ..session("1", Some("omp"), status)
        };
        use SessionStatus::*;
        m.apply(update(vec![run(Some("4-1"), Working)]));
        for now in [None, Some("9-2")] {
            let next = m.apply(update(vec![run(now, Done)]));
            assert!(next.finished.is_empty());
        }
        m.apply(update(vec![run(Some("9-2"), Working)]));
        let next = m.apply(update(vec![run(Some("9-2"), Done)]));
        assert_eq!(next.finished.len(), 1);
    }

    #[test]
    fn a_hub_is_told_each_time_a_finished_session_is_seen() {
        let mut m = Machine::new("m".into(), None);
        let mut is = |status| {
            m.apply(update(vec![session("1", Some("omp"), status)]));
            [m.see("1"), m.see("1")]
        };
        assert_eq!(is(SessionStatus::Working), [false, false]);
        assert_eq!(is(SessionStatus::Done), [true, false]);
        // Nobody looks at it while it goes on.
        m.apply(update(vec![session("1", Some("omp"), SessionStatus::Idle)]));
        m.apply(update(vec![session("1", Some("omp"), SessionStatus::Done)]));
        assert!(m.see("1"));
        assert!(!m.see("2"), "there is no such session");
    }

    #[test]
    fn a_conversation_is_asked_for_once_on_each_connection() {
        let mut m = Machine::new("m".into(), None);
        assert!(!m.follow("1"), "there is no connection");
        m.reached();
        assert!(m.follow("1"));
        assert!(!m.follow("1"), "it is on its way");
        let log = m.chats.get_mut("1").unwrap();
        log.fail_loading("No.".into());
        assert!(!m.follow("1"), "it was refused, and why is on show");
        assert_eq!(m.chats["1"].failure.as_deref(), Some("No."));
        m.state = ConnState::Retrying;
        m.reached();
        assert!(m.follow("1"));
    }

    #[test]
    fn the_hub_leaves_the_conversations_nobody_goes_back_to() {
        let mut m = Machine::new("m".into(), None);
        m.reached();
        for id in ["1", "2", "3"] {
            assert!(m.follow(id));
        }
        // It ended, and counts all the same.
        m.apply(update(vec![
            session("1", Some("omp"), SessionStatus::Idle),
            session("3", Some("omp"), SessionStatus::Idle),
        ]));
        let kept = m.session_ref("3");
        let elsewhere = SessionRef {
            machine: "other".into(),
            session: "1".into(),
        };
        let mut left = m.leave_others(&[&kept, &elsewhere]);
        left.sort();
        assert_eq!(left, ["1", "2"]);
        assert!(m.leave_others(&[&kept]).is_empty(), "it is told once");
        assert!(!m.follow("3"));
        assert!(
            m.follow("1"),
            "it is read anew when a window shows it again"
        );
    }

    #[test]
    fn the_desk_remembers_a_conversation_while_its_machine_is_away() {
        let mut m = Machine::new("m".into(), None);
        let of = m.session_ref("1");
        let idle = |id| session(id, Some("omp"), SessionStatus::Idle);
        m.reached();
        m.apply(update(vec![idle("1")]));
        assert!(remembers(&[m.for_desk()], &of));
        m.state = ConnState::Retrying;
        assert!(remembers(&[m.for_desk()], &of));
        m.reached();
        m.apply(update(vec![idle("2")]));
        assert!(!remembers(&[m.for_desk()], &of), "it ended meanwhile");
        assert!(!remembers(&[], &of), "its machine was removed");
    }

    #[test]
    fn a_header_says_what_runs_and_where() {
        let mut s = session("1", Some("omp"), SessionStatus::Idle);
        assert_eq!(session_detail(&s, None), "~/src");
        s.title = Some("Fix the build".into());
        s.repo = Some("miniphant".into());
        s.branch = Some("main".into());
        assert_eq!(
            session_detail(&s, Some("studio")),
            "Fix the build · miniphant (main) · studio"
        );
    }

    #[test]
    fn ages_count_in_the_largest_whole_unit() {
        assert_eq!(age(4 * 60 + 59), "4m");
        assert_eq!(age(3 * 3600), "3h");
        assert_eq!(age(2 * 86400 + 10), "2d");
        assert_eq!(age(22 * 86400), "3w");
        assert_eq!(
            [1, 13, 22].map(days_ago),
            ["Yesterday", "13 days ago", "3 weeks ago"]
        );
    }

    #[test]
    fn a_hub_does_not_get_another_machines_name_by_saying_it() {
        let others = ["studio".to_owned(), "nas".to_owned()];
        assert_eq!(listed_as("build", None, &others), "build");
        assert_eq!(listed_as("studio", Some("build"), &others), "studio 2");
        // It says so with every update.
        assert_eq!(listed_as("studio", Some("studio 2"), &others), "studio 2");
        // The one that had it first keeps it.
        let others = ["studio 2".to_owned()];
        assert_eq!(listed_as("studio", Some("studio"), &others), "studio");
    }

    #[test]
    fn home_directories_are_shortened_as_a_shell_would() {
        assert_eq!(shorten_home("/home/ann/src/x"), "~/src/x");
        assert_eq!(shorten_home("/Users/ann"), "~");
        assert_eq!(shorten_home("/root/x"), "~/x");
        assert_eq!(shorten_home("/srv/x"), "/srv/x");
    }
}
