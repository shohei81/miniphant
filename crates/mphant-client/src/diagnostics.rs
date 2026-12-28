//! What this device and a hub know of what may be wrong between them and in
//! the hub's sessions ([`crate::Client::diagnose`]), and the one text all apps
//! and `mph doctor` show and copy of it.

use std::fmt::Write;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use mphant_protocol::diagnostics::{
    ConnectionReport, ConnectionWay, ConversationFrom, ConversationReport, Diagnostics,
    MemberReport, SessionReport, StatusFrom, Trouble, TroubleKind, UnreadReport, UnreadWhy,
    without_home,
};
use mphant_protocol::{Command, PROTOCOL_VERSION, SessionStatus};
use tokio::time::timeout;

use crate::replies::{self, Reply};
use crate::{Client, Connection, Error, Route};

/// How many of the connections that were lost are kept.
const LOST: usize = 10;
/// How long the hub has to answer.
const ANSWER: Duration = Duration::from_secs(5);

/// Both halves: this device's and the hub's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnosis {
    pub link: HubLink,
    /// What the hub says. None when it did not, and then `refused` says why.
    pub hub: Option<Diagnostics>,
    pub refused: Option<Problem>,
}

/// How this device is connected with a hub, and was. Times are in seconds
/// since the Unix epoch, by this device's clock.
#[derive(Debug, Clone, PartialEq, Eq)]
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
    /// How many connections were made since this client was started.
    pub connections: u32,
    /// Why there is no connection now.
    pub problem: Option<Problem>,
    /// The connections that ended, the last first, at most ten.
    pub lost: Vec<LostConnection>,
}

/// A connection that ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LostConnection {
    pub at: u64,
    /// How long it was there, in seconds.
    pub lasted: u64,
    pub why: Problem,
}

/// Something that went wrong, by what helps and as it was said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub trouble: mphant_protocol::Trouble,
    /// In English, without the user's home folder.
    pub said: String,
}

fn unix_now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |now| now.as_secs())
}

impl From<Route> for ConnectionWay {
    fn from(route: Route) -> Self {
        match route {
            Route::Local => Self::Here,
            Route::Peer { tailscale: true } => Self::Tailscale,
            Route::Peer { tailscale: false } => Self::Network,
            #[cfg(any(feature = "ssh", feature = "openssh"))]
            Route::Ssh => Self::Ssh,
        }
    }
}

impl Default for HubLink {
    fn default() -> Self {
        Self {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            protocol: PROTOCOL_VERSION,
            system: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
            now: unix_now(),
            hub_version: None,
            hub_protocol: None,
            way: None,
            address: None,
            since: None,
            ping_us: None,
            connections: 0,
            problem: None,
            lost: Vec::new(),
        }
    }
}

impl HubLink {
    /// Of a connection that is there.
    pub fn of(hub: &Connection) -> Self {
        let mut link = Self::default();
        link.connected(hub);
        link
    }

    /// Of a hub that was not reached.
    pub fn failed(why: &Error) -> Self {
        let mut link = Self::default();
        link.ended(why);
        link
    }

    pub(crate) fn connected(&mut self, hub: &Connection) {
        self.hub_version.clone_from(&hub.version);
        self.hub_protocol = Some(hub.protocol);
        self.way = Some(hub.route.into());
        self.address = hub.address.map(|address| address.to_string());
        self.since = Some(unix_now());
        self.ping_us = None;
        self.connections += 1;
        self.problem = None;
    }

    /// The connection ended, or none came about.
    pub(crate) fn ended(&mut self, why: &Error) {
        let why = reason(why);
        if let Some(since) = self.since.take() {
            let at = unix_now();
            self.lost.truncate(LOST - 1);
            let lost = LostConnection {
                at,
                lasted: at.saturating_sub(since),
                why: why.clone(),
            };
            self.lost.insert(0, lost);
        }
        (self.way, self.address, self.ping_us) = (None, None, None);
        self.problem = Some(why);
    }

    pub fn pinged(&mut self, took: Duration) {
        self.ping_us = Some(took.as_micros() as u64);
    }
}

/// `error` as it may be shown to others: `ssh` can name files of the user's.
fn reason(error: &Error) -> Problem {
    let home = std::env::var("HOME").unwrap_or_default();
    Problem {
        trouble: error.trouble(),
        said: without_home(&error.to_string(), &home),
    }
}

impl Client {
    /// What this device and the hub know of what may be wrong. The hub is
    /// pinged for it, also while it is busy with other things. It has five
    /// seconds to answer; that it did not is said like everything else. Must be
    /// called inside a Tokio runtime.
    pub async fn diagnose(&self) -> Diagnosis {
        let asked = async {
            let (_, answer) = tokio::join!(self.ping(), self.call(Command::Diagnostics));
            replies::diagnostics(answer?)
        };
        let late = || {
            Err(Error::Closed(
                "it did not answer within five seconds".into(),
            ))
        };
        let answer = timeout(ANSWER, asked).await.unwrap_or_else(|_| late());
        let link = HubLink {
            now: unix_now(),
            ..self.link()
        };
        Diagnosis::new(link, answer)
    }
}

impl Diagnosis {
    /// `link` with what the hub answered.
    pub fn new(link: HubLink, answer: Reply<Diagnostics>) -> Self {
        let (hub, refused) = match answer {
            Ok(Ok(report)) => (Some(report), None),
            Ok(Err(refusal)) => {
                let problem = Problem {
                    trouble: mphant_protocol::Trouble::Refused(refusal.why),
                    said: refusal.message,
                };
                (None, Some(problem))
            }
            Err(error) => (None, Some(reason(&error))),
        };
        Self { link, hub, refused }
    }

    /// All of it as text, in English or Japanese. What went wrong is followed by
    /// the words of the system and the hub, which are English. Its first line says
    /// what is in it, for whoever pastes it somewhere.
    pub fn text(&self, japanese: bool) -> String {
        let mut text = Text {
            out: String::new(),
            japanese,
        };
        text.whole(self);
        text.out
    }
}

struct Text {
    out: String,
    japanese: bool,
}

impl Text {
    fn tr<'a>(&self, english: &'a str, japanese: &'a str) -> &'a str {
        if self.japanese { japanese } else { english }
    }

    fn heading(&mut self, english: &str, japanese: &str) {
        let _ = writeln!(self.out, "\n{}", self.tr(english, japanese));
    }

    fn line(&mut self, depth: usize, name: &str, what: &str) {
        let _ = writeln!(self.out, "{:1$}{name}: {what}", "", depth * 2);
    }

    /// `a, b`
    fn list(&self, parts: impl IntoIterator<Item = String>) -> String {
        let parts: Vec<String> = parts.into_iter().filter(|part| !part.is_empty()).collect();
        parts.join(self.tr(", ", "、"))
    }

    /// `12 s`, `4 min`, `3 h 5 min`, `2 d 3 h`
    fn span(&self, seconds: u64) -> String {
        let [day, hour, minute, second] = match self.japanese {
            true => ["日", "時間", "分", "秒"],
            false => [" d", " h", " min", " s"],
        };
        let two = |a: u64, unit: &str, b: u64, smaller: &str| match b {
            0 => format!("{a}{unit}"),
            _ if self.japanese => format!("{a}{unit}{b}{smaller}"),
            _ => format!("{a}{unit} {b}{smaller}"),
        };
        match seconds {
            ..60 => format!("{seconds}{second}"),
            60..3600 => format!("{}{minute}", seconds / 60),
            3600..86400 => two(seconds / 3600, hour, seconds % 3600 / 60, minute),
            _ => two(seconds / 86400, day, seconds % 86400 / 3600, hour),
        }
    }

    fn since(&self, now: u64, at: u64) -> String {
        let span = self.span(now.saturating_sub(at));
        match self.japanese {
            true => format!("{span}前から"),
            false => format!("for {span}"),
        }
    }

    fn ago(&self, now: u64, at: u64) -> String {
        let span = self.span(now.saturating_sub(at));
        match self.japanese {
            true => format!("{span}前"),
            false => format!("{span} ago"),
        }
    }

    fn times(&self, count: u32) -> String {
        match (self.japanese, count) {
            (true, _) => format!("{count}回"),
            (false, 1) => "once".to_owned(),
            (false, _) => format!("{count} times"),
        }
    }

    fn whole(&mut self, all: &Diagnosis) {
        self.out.push_str(self.tr(
            "Miniphant diagnostics. Names of devices, addresses and folders are in it; nothing that was typed or said is.\n",
            "Miniphantの診断。デバイスの名前、アドレス、フォルダを含みます。入力や会話の内容は含みません。\n",
        ));
        self.link(&all.link);
        match &all.hub {
            Some(hub) => self.hub(hub),
            None => {
                self.heading("Hub", "ハブ");
                let why = all.refused.as_ref().map(|why| self.problem(why));
                self.line(1, self.tr("answer", "応答"), &why.unwrap_or_default());
            }
        }
        self.out.push('\n');
        self.out.push_str(self.tr(
            "Run `mphd doctor` and `mphd reach` on the hub's machine to check that machine itself.\n",
            "ハブのマシン自体は、そのマシンで `mphd doctor` と `mphd reach` を実行して確認してください。\n",
        ));
    }

    fn version(&self, version: Option<&str>, protocol: u32) -> String {
        let version = version.unwrap_or(self.tr("before 0.1.11", "0.1.11より前"));
        match self.japanese {
            true => format!("{version}(プロトコル{protocol})"),
            false => format!("{version} (protocol {protocol})"),
        }
    }

    fn link(&mut self, link: &HubLink) {
        self.heading("This device", "このデバイス");
        let version = self.version(Some(&link.version), link.protocol);
        let about = self.list([version, link.system.clone()]);
        self.line(1, "Miniphant", &about);
        if let Some(protocol) = link.hub_protocol
            && (link.hub_version.as_ref(), protocol) != (Some(&link.version), link.protocol)
        {
            let version = self.version(link.hub_version.as_deref(), protocol);
            self.line(1, self.tr("the hub has", "ハブ側"), &version);
        }
        let connection = self.tr("connection", "接続");
        match link.way {
            Some(way) => {
                let address = link.address.clone().unwrap_or_default();
                let since = link.since.map(|since| self.since(link.now, since));
                let way = self.way(way).to_owned();
                let how = [way, address, since.unwrap_or_default()];
                self.line(1, connection, &self.list(how));
            }
            None => {
                let why = link.problem.as_ref().map(|why| self.problem(why));
                let why = why.unwrap_or_else(|| self.tr("on its way", "接続中").to_owned());
                self.line(1, connection, &why);
            }
        }
        if let Some(ping) = link.ping_us {
            let took = format!("{:.1} ms", ping as f64 / 1000.0);
            self.line(1, self.tr("a ping takes", "応答時間"), &took);
        }
        if link.connections > 1 || !link.lost.is_empty() {
            let made = self.times(link.connections);
            self.line(1, self.tr("connected", "接続した回数"), &made);
        }
        for lost in &link.lost {
            let ago = self.ago(link.now, lost.at);
            let lasted = self.span(lost.lasted);
            let what = match self.japanese {
                true => format!("{ago}、{lasted}続いた後: {}", lost.why.said),
                false => format!("{ago}, after {lasted}: {}", lost.why.said),
            };
            self.line(1, self.tr("lost", "切断"), &what);
        }
    }

    /// What helps, then what was said of it.
    fn problem(&self, problem: &Problem) -> String {
        match problem.trouble.sentence(self.japanese) {
            Some(sentence) if self.japanese => format!("{sentence}（{}）", problem.said),
            Some(sentence) => format!("{sentence} ({})", problem.said),
            None => problem.said.clone(),
        }
    }

    fn way(&self, way: ConnectionWay) -> &'static str {
        let (english, japanese) = match way {
            ConnectionWay::Here => ("on the hub's own machine", "ハブと同じマシン"),
            ConnectionWay::Network => ("on the same network", "同じネットワーク"),
            ConnectionWay::Tailscale => ("over Tailscale", "Tailscale経由"),
            ConnectionWay::Ssh => ("over SSH", "SSH経由"),
            ConnectionWay::Unknown => ("in another way", "その他の経路"),
        };
        if self.japanese { japanese } else { english }
    }

    fn hub(&mut self, hub: &Diagnostics) {
        self.heading("Hub", "ハブ");
        self.line(1, self.tr("machine", "マシン"), &hub.machine);
        let version = self.version(Some(&hub.version), hub.protocol);
        let about = self.list([version, hub.system.clone()]);
        self.line(1, "Miniphant", &about);
        let process = |pid: u32| match self.japanese {
            true => format!("プロセス{pid}"),
            false => format!("process {pid}"),
        };
        let runs = [
            self.since(hub.now, hub.started_at),
            process(hub.pid),
            hub.memory.map(size).unwrap_or_default(),
        ];
        let runs = self.list(runs);
        let holder = hub.terminals_pid.map(process);
        self.line(1, self.tr("runs", "実行中"), &runs);
        let terminals = match &hub.terminals_problem {
            Some(problem) => problem.clone(),
            None => holder.unwrap_or(
                self.tr(
                    "run `mphd doctor` there: they are silent",
                    "ハブのマシンで `mphd doctor` を実行してください（応答なし）",
                )
                .to_owned(),
            ),
        };
        self.line(1, self.tr("terminals", "ターミナル"), &terminals);
        let closed = match hub.paired {
            0 => (
                "add a phone or computer to open the port",
                "スマートフォンやパソコンを追加するとポートが開きます",
            ),
            _ => (
                "run `mphd reach` there: the port is closed, and devices are paired",
                "ハブのマシンで `mphd reach` を実行してください。登録済みのデバイスがありますが、ポートが閉じています",
            ),
        };
        let reached = match hub.addresses.is_empty() {
            true => self.tr(closed.0, closed.1).to_owned(),
            false => self.list(hub.addresses.iter().cloned()),
        };
        self.line(1, self.tr("for other machines", "他のマシンから"), &reached);

        self.heading("Connections", "接続");
        for connection in &hub.connections {
            let what = self.connection(hub.now, connection);
            self.line(1, &connection.device, &what);
        }
        if !hub.members.is_empty() {
            self.heading("Your devices", "自分の端末");
        }
        for member in &hub.members {
            let what = self.member(member);
            self.line(1, &member.name, &what);
        }
        self.heading("Sessions", "セッション");
        if hub.sessions.is_empty() {
            let _ = writeln!(self.out, "  {}", self.tr("none", "なし"));
        }
        for session in &hub.sessions {
            self.session(hub.now, session);
        }
        self.heading("Troubles", "トラブル");
        if hub.troubles.is_empty() {
            let _ = writeln!(self.out, "  {}", self.tr("none", "なし"));
        }
        for trouble in &hub.troubles {
            self.trouble(hub.now, trouble);
        }
    }

    fn member(&self, member: &MemberReport) -> String {
        let by = member.let_in_by.as_ref().map(|by| match self.japanese {
            true => format!("{by}が追加"),
            false => format!("let in by {by}"),
        });
        let by = by.unwrap_or_else(|| self.tr("the first here", "ここで最初の端末").to_owned());
        let away = match member.paired {
            true => "",
            false => self.tr(
                "open Miniphant on it to connect it",
                "その端末でMiniphantを開くと接続されます",
            ),
        };
        self.list([by, away.to_owned()])
    }

    fn connection(&self, now: u64, connection: &ConnectionReport) -> String {
        let watches = self.tr("only watches", "閲覧のみ");
        let version = connection.version.as_ref();
        self.list([
            self.way(connection.way).to_owned(),
            connection.address.clone().unwrap_or_default(),
            self.since(now, connection.since),
            version.map_or_else(String::new, |version| format!("Miniphant {version}")),
            watches[..if connection.control { 0 } else { watches.len() }].to_owned(),
        ])
    }

    fn session(&mut self, now: u64, session: &SessionReport) {
        let agent = match (&session.agent, &session.agent_version) {
            (Some(agent), Some(version)) => format!("{agent} {version}"),
            (Some(agent), None) => agent.clone(),
            (None, _) => self.tr("shell", "シェル").to_owned(),
        };
        let what = self.list([agent, session.cwd.clone().unwrap_or_default()]);
        self.line(1, &session.id, &what);

        let status = self.status(now, session);
        self.line(2, self.tr("status", "状態"), &status);
        if session.agent.is_some() {
            let conversation = match &session.conversation {
                Some(conversation) => self.conversation(now, conversation),
                None => {
                    let why = (
                        "on show in its terminal only",
                        "ターミナルでのみ表示できます",
                    );
                    self.tr(why.0, why.1).to_owned()
                }
            };
            self.line(2, self.tr("conversation", "会話"), &conversation);
        }
        if let Some(unread) = &session.unread {
            let unread = self.unread(now, unread);
            self.line(2, self.tr("text field", "入力欄"), &unread);
        }
        let shown = match (self.japanese, session.shown) {
            (true, count) => format!("{count}台で表示中"),
            (false, 1) => "on show on 1 device".to_owned(),
            (false, count) => format!("on show on {count} devices"),
        };
        let terminal = self.list([format!("{}×{}", session.cols, session.rows), shown]);
        self.line(2, self.tr("terminal", "ターミナル"), &terminal);
        let processes = session.processes.iter().map(|process| {
            let program = process.program.as_deref().unwrap_or("?");
            match process.agent {
                true => format!(
                    "{} {program} ({})",
                    process.pid,
                    self.tr("the agent", "エージェント")
                ),
                false => format!("{} {program}", process.pid),
            }
        });
        let processes = self.list(processes);
        self.line(2, self.tr("processes", "プロセス"), &processes);
    }

    fn status(&self, now: u64, session: &SessionReport) -> String {
        let (english, japanese) = match session.status {
            SessionStatus::Working => ("working", "作業中"),
            SessionStatus::Blocked => ("waits for an answer", "回答待ち"),
            SessionStatus::Done => ("done", "完了"),
            SessionStatus::Idle => ("at rest", "待機中"),
            SessionStatus::Unknown => ("unknown", "不明"),
        };
        let busy = matches!(
            session.status,
            SessionStatus::Working | SessionStatus::Blocked
        );
        let from = match session.status_from {
            StatusFrom::Nothing if busy => (
                "look at its terminal: nothing there says so now",
                "ターミナルを確認してください。現在の表示からは読み取れません",
            ),
            StatusFrom::Nothing | StatusFrom::Unknown => ("", ""),
            StatusFrom::Title => ("by its terminal's title", "ターミナルのタイトルから"),
            StatusFrom::Screen => ("by its screen", "画面から"),
            StatusFrom::Changes => (
                "only because its screen goes on changing",
                "画面が変わり続けているため",
            ),
            StatusFrom::Command => ("the shell runs a command", "シェルがコマンドを実行中"),
            StatusFrom::Subagents => (
                "the agent itself rests, and subagents work for it",
                "エージェント自体は待機中で、サブエージェントが作業中",
            ),
        };
        let answers = match session.answers {
            None => String::new(),
            Some(0) => self
                .tr(
                    "answer it in its terminal: the hub cannot read the question",
                    "ターミナルで回答してください。質問を読み取れません",
                )
                .to_owned(),
            Some(count) if self.japanese => format!("読み取れた選択肢{count}件"),
            Some(1) => "1 answer to choose".to_owned(),
            Some(count) => format!("{count} answers to choose from"),
        };
        self.list([
            self.tr(english, japanese).to_owned(),
            self.since(now, session.status_since),
            self.tr(from.0, from.1).to_owned(),
            answers,
        ])
    }

    fn conversation(&self, now: u64, conversation: &ConversationReport) -> String {
        let (Some(id), Some(from)) = (&conversation.id, conversation.from) else {
            let none = (
                "say something in it: it is found then",
                "最初のメッセージを送ると見つかります",
            );
            return self.tr(none.0, none.1).to_owned();
        };
        let from = match from {
            ConversationFrom::Hook => ("told by the agent's hook", "エージェントのフックから"),
            ConversationFrom::Note => ("noted by the agent", "エージェントの記録から"),
            ConversationFrom::Title => {
                ("named by the terminal's title", "ターミナルのタイトルから")
            }
            ConversationFrom::Screen => ("told by what its terminal shows", "ターミナルの表示から"),
            ConversationFrom::Started => ("the one it was started with", "起動時に指定"),
            ConversationFrom::Newest => (
                "guessed, as the one last written to in this folder",
                "このフォルダで最後に書かれたものと推定",
            ),
            ConversationFrom::Earlier => (
                "found by the hub before this one",
                "以前に動いていたハブが発見",
            ),
            ConversationFrom::Unknown => ("found in another way", "その他の方法で発見"),
        };
        let (bytes, written) = (conversation.bytes, conversation.written_at);
        let file = match (bytes, written) {
            (None, _) => self.tr("no file", "ファイルなし").to_owned(),
            (Some(bytes), None) => size(bytes),
            (Some(bytes), Some(at)) => {
                let ago = self.ago(now, at);
                let written = match self.japanese {
                    true => format!("{ago}に更新"),
                    false => format!("written {ago}"),
                };
                self.list([size(bytes), written])
            }
        };
        let problem = conversation.problem.as_ref().map(|problem| {
            let unreadable = self.tr("read it in its terminal", "ターミナルで確認してください");
            format!("{unreadable}: {problem}")
        });
        self.list([
            self.tr(from.0, from.1).to_owned(),
            file,
            id.clone(),
            problem.unwrap_or_default(),
        ])
    }

    fn unread(&self, now: u64, unread: &UnreadReport) -> String {
        let why = match unread.why {
            UnreadWhy::Never => (
                "update Miniphant there: the agent draws it as no version the hub knows",
                "ハブのマシンのMiniphantを更新してください。エージェントの表示が、ハブの対応する形と異なります",
            ),
            UnreadWhy::Covered => (
                "look at its terminal: something else stands in its place",
                "ターミナルを確認してください。別のものが表示されています",
            ),
            UnreadWhy::Empty => ("the screen is empty", "画面が空です"),
            UnreadWhy::Drawing => ("the agent is still drawing", "エージェントが描画中です"),
            UnreadWhy::Unknown => ("", ""),
        };
        let why = self.tr(why.0, why.1);
        let (cols, rows) = (unread.cols, unread.rows);
        let times = self.times(unread.times);
        let when = match unread.now {
            true => self.tr("unread now", "現在は読み取り不可").to_owned(),
            false => self.ago(now, unread.last),
        };
        match (self.japanese, unread.now) {
            (true, true) => format!("{when}({times}目、{cols}×{rows}): {why}"),
            (true, false) => format!("読み取り不可{times}、最後は{when}({cols}×{rows}): {why}"),
            (false, true) => format!("{when} ({times} so far, {cols}×{rows}): {why}"),
            (false, false) => {
                format!("unread {times}, last {when} ({cols}×{rows}): {why}")
            }
        }
    }

    fn trouble(&mut self, now: u64, trouble: &Trouble) {
        let kind = match trouble.kind {
            TroubleKind::Connection => ("connection", "接続"),
            TroubleKind::Reach => ("port for other machines", "他のマシン用のポート"),
            TroubleKind::Terminals => ("terminals", "ターミナル"),
            TroubleKind::Transcript => ("conversation", "会話"),
            TroubleKind::Awake => ("staying awake", "スリープ防止"),
            TroubleKind::Unknown => ("other", "その他"),
        };
        let mut about = self.tr(kind.0, kind.1).to_owned();
        if let Some(session) = &trouble.session {
            let _ = match self.japanese {
                true => write!(about, "、セッション{session}"),
                false => write!(about, " of session {session}"),
            };
        }
        let mut when = self.ago(now, trouble.at);
        if trouble.times > 1 {
            when = self.list([when, self.times(trouble.times)]);
        }
        let helps = match trouble.kind {
            TroubleKind::Connection => (
                "if it goes on, add the device again",
                "続く場合は、デバイスを追加し直してください",
            ),
            TroubleKind::Reach => (
                "run `mphd reach` there",
                "ハブのマシンで `mphd reach` を実行してください",
            ),
            TroubleKind::Terminals => (
                "run `mphd doctor` there",
                "ハブのマシンで `mphd doctor` を実行してください",
            ),
            TroubleKind::Transcript => ("read it in its terminal", "ターミナルで確認してください"),
            TroubleKind::Awake => (
                "turn off automatic suspend in the system's settings",
                "システムの設定で自動スリープをオフにしてください",
            ),
            TroubleKind::Unknown => ("", ""),
        };
        let helps = self.tr(helps.0, helps.1);
        let what = match (helps, self.japanese) {
            ("", _) => trouble.what.clone(),
            (_, true) => format!("{helps}（{}）", trouble.what),
            (_, false) => format!("{helps} ({})", trouble.what),
        };
        self.line(1, &when, &format!("{about}: {what}"));
    }
}

/// `812 B`, `41 KB`, `1.2 MB`
fn size(bytes: u64) -> String {
    match bytes {
        ..1000 => format!("{bytes} B"),
        1000..1_000_000 => format!("{} KB", bytes / 1000),
        _ => format!("{:.1} MB", bytes as f64 / 1e6),
    }
}
