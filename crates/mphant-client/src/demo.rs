//! A machine that lives in the app, for whoever has nothing on a computer yet:
//! the same client on the same connection as for any other, over a stream in
//! memory, answered by a small script in place of a hub. An app has it by its
//! [`login`] and needs nothing else of its own for it.
//!
//! Each connection begins the story anew, and nothing of it is kept. The user's
//! devices do not share it ([`crate::circle`]).

mod screen;
mod session;
mod story;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use futures_util::{SinkExt, StreamExt};
use mphant_protocol::diagnostics::Diagnostics;
use mphant_protocol::login::{Login, Reach};
use mphant_protocol::stream::{Frame, MAX_DATA, WINDOW};
use mphant_protocol::{
    AgentAccount, AgentCommand, AgentModel, Command, Conversation, DeviceInfo, DeviceKind,
    EngineUsage, FileBody, FileEntry, FileKind, FolderEntry, FoundConversation, Harness,
    KnownFolder, MAX_TRANSFER_BYTES, MessageFile, NewSession, PROTOCOL_VERSION, Part, Request,
    Role, ServerMessage, SessionStatus, TextMatch, UsageWindow, Why,
};
use tokio::io::{DuplexStream, duplex};
use tokio::time::sleep_until;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::Role as Side;

use screen::Drawn;
use session::{Place, Said, Session};
use story::{CODE, Folder, HOME, Story, diff};

/// No certificate has this fingerprint.
const FINGERPRINT: [u8; 32] = *b"the demo of Miniphant in the app";
const UPLOADS: &str = "/home/ada/.mphant/uploads";
/// How long ago each of the story's sessions did what it did, in seconds.
const AGO: [u64; 6] = [12 * 60, 47 * 60, 10, 0, 2 * 60, 6 * 60 * 60];

/// What an app keeps to have the demo among its machines, in the language it
/// has now.
pub fn login(japanese: bool) -> Login {
    Login {
        reach: Reach::Local(SocketAddr::from((Ipv4Addr::LOCALHOST, 1))),
        fingerprint: FINGERPRINT,
        secret: [u8::from(japanese); 32],
    }
}

pub fn is_demo(login: &Login) -> bool {
    is_its(&login.fingerprint)
}

pub(crate) fn is_its(fingerprint: &[u8; 32]) -> bool {
    *fingerprint == FINGERPRINT
}

/// What the demo is called.
pub fn name(japanese: bool) -> String {
    Story::read(japanese).word("machine").to_owned()
}

/// The app's end of a connection to a demo that begins now.
pub(crate) fn connect(login: &Login) -> DuplexStream {
    let (app, demo) = duplex(64 * 1024);
    let japanese = login.secret[0] == 1;
    tokio::spawn(serve(demo, japanese));
    app
}

fn unix_now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |now| now.as_secs())
}

/// Answers the app until it is gone.
async fn serve(stream: DuplexStream, japanese: bool) {
    let limits = Some(crate::limits());
    let mut app = WebSocketStream::from_raw_socket(stream, Side::Server, limits).await;
    let mut demo = Demo::new(japanese);
    loop {
        for message in std::mem::take(&mut demo.out) {
            if app.feed(message).await.is_err() {
                return;
            }
        }
        if app.flush().await.is_err() {
            return;
        }
        let due = demo.sessions.values().filter_map(|one| one.due).min();
        tokio::select! {
            () = async {
                match due {
                    Some(due) => sleep_until(due).await,
                    None => std::future::pending().await,
                }
            } => demo.act(),
            message = app.next() => match message {
                Some(Ok(Message::Text(text))) => {
                    // The app is of this version, so it says nothing else.
                    let Ok(request) = serde_json::from_str(&text) else { return };
                    demo.request(request);
                }
                Some(Ok(Message::Binary(bytes))) => match Frame::read(&bytes) {
                    Some(Frame::Data { channel, bytes }) => demo.data(channel, bytes),
                    Some(Frame::Credit { channel, bytes }) => demo.credit(channel, bytes),
                    Some(Frame::End { .. }) | None => {}
                },
                Some(Ok(Message::Close(_)) | Err(_)) | None => return,
                Some(Ok(_)) => {}
            },
        }
    }
}

/// Why something was not done.
struct Refused(String, Option<Why>);

/// A file on its way to the machine.
struct Upload {
    id: u64,
    name: String,
    size: usize,
    bytes: Vec<u8>,
}

/// A terminal on show.
struct Shown {
    session: u64,
    drawn: Drawn,
}

struct Demo {
    words: BTreeMap<String, String>,
    folders: Vec<Folder>,
    sessions: BTreeMap<u64, Session>,
    /// Those that ended, whose conversations can be gone on with.
    ended: Vec<Session>,
    last_id: u64,
    shown: BTreeMap<u32, Shown>,
    uploads: HashMap<u32, Upload>,
    /// Files on their way to the app: what is left, and how much of it has room.
    downloads: HashMap<u32, (Vec<u8>, usize)>,
    /// What was uploaded, by path.
    kept: HashMap<String, Vec<u8>>,
    notices: u64,
    /// The list of sessions as the app heard it last.
    listed: String,
    out: Vec<Message>,
}

impl Demo {
    fn new(japanese: bool) -> Self {
        let Story {
            words,
            folders,
            sessions,
            runs,
        } = Story::read(japanese);
        let mut demo = Self {
            words,
            folders,
            sessions: BTreeMap::new(),
            ended: Vec::new(),
            last_id: 0,
            shown: BTreeMap::new(),
            uploads: HashMap::new(),
            downloads: HashMap::new(),
            kept: HashMap::new(),
            notices: 0,
            listed: String::new(),
            out: Vec::new(),
        };
        for (scene, ago) in sessions.into_iter().zip(AGO) {
            demo.last_id += 1;
            let folder = demo.folders.iter_mut().find(|one| one.name == scene.folder);
            let mut place = Place {
                folder: folder.expect("each session has its folder"),
                words: &demo.words,
            };
            let mut session = Session::of(demo.last_id, scene, ago, &mut place);
            if session.agent.is_none() {
                session.runs(&runs, &mut place);
            }
            demo.sessions.insert(demo.last_id, session);
        }
        demo.say(&ServerMessage::Welcome {
            control: true,
            protocol: PROTOCOL_VERSION,
            version: Some(env!("CARGO_PKG_VERSION").into()),
        });
        demo.tell();
        demo
    }

    fn say(&mut self, message: &ServerMessage) {
        let json = serde_json::to_string(message).expect("a message is JSON");
        self.out.push(Message::text(json));
    }

    fn refuse(&self, word: &str, why: Option<Why>) -> Refused {
        Refused(self.words[word].clone(), why)
    }

    /// Does something with a session where it works.
    fn with<T>(
        &mut self,
        id: &str,
        does: impl FnOnce(&mut Session, &mut Place) -> T,
    ) -> Result<T, Refused> {
        let at = id.parse().unwrap_or(0);
        let Some(session) = self.sessions.get_mut(&at) else {
            return Err(self.refuse("gone", Some(Why::NoSession)));
        };
        let mut folders = self.folders.iter_mut();
        let folder = folders.find(|folder| folder.path == session.folder);
        let mut place = Place {
            folder: folder.expect("a session's folder stays"),
            words: &self.words,
        };
        Ok(does(session, &mut place))
    }

    /// Does what is due.
    fn act(&mut self) {
        let now = tokio::time::Instant::now();
        let is_due = |one: &&Session| one.due.is_some_and(|due| due <= now);
        let due: Vec<String> = self
            .sessions
            .values()
            .filter(is_due)
            .map(|one| one.id.to_string())
            .collect();
        for id in due {
            let _ = self.with(&id, Session::act);
        }
        self.tell();
    }

    /// Says what is new: in the list, the conversations and the terminals.
    fn tell(&mut self) {
        self.list();
        let news: Vec<_> = self
            .sessions
            .values_mut()
            .flat_map(|one| std::mem::take(&mut one.news))
            .collect();
        for message in news {
            self.say(&message);
        }
        let mut out = Vec::new();
        for (&channel, shown) in &mut self.shown {
            let Some(session) = self.sessions.get(&shown.session) else {
                continue;
            };
            let folder = self.folders.iter().find(|one| one.path == session.folder);
            let picture = session.picture(folder.expect("a session's folder stays"));
            let state = session.state(&picture);
            let bytes = shown.drawn.draw(&picture, session.viewport.cols);
            let terminal = ServerMessage::Terminal { channel, state };
            out.push(Message::text(
                serde_json::to_string(&terminal).expect("a message is JSON"),
            ));
            for bytes in bytes.as_bytes().chunks(MAX_DATA) {
                out.push(Message::binary(Frame::Data { channel, bytes }.write()));
            }
        }
        self.out.extend(out);
    }

    fn list(&mut self) {
        let sessions = self.sessions.values().map(|one| {
            let mut folders = self.folders.iter();
            let folder = folders.find(|folder| folder.path == one.folder);
            let folder = folder.expect("a session's folder stays");
            let is_agent = one.agent.is_some();
            mphant_protocol::Session {
                id: one.id.to_string(),
                agent: one.agent.clone(),
                run: is_agent.then(|| format!("demo-{}", one.id)),
                name: one.name.clone().unwrap_or_else(|| folder.name.clone()),
                pinned: one.pinned,
                status: one.status,
                title: one.title.clone(),
                cwd: Some(folder.path.clone()),
                chat: is_agent,
                repo: folder.is_repo.then(|| folder.name.clone()),
                branch: folder.is_repo.then(|| folder.branch.clone()),
                worktree: folder.is_tree,
                program: None,
                changes: folder.is_repo.then(|| folder.changes()),
                active_at: Some(one.active_at),
                conversation: (!one.said.is_empty()).then(|| one.conversation.clone()),
                model: one.model.clone(),
                effort: one.effort.clone(),
                subagents: 0,
                context: one.context(),
            }
        });
        let list = ServerMessage::Sessions {
            machine: self.words["machine"].clone(),
            sessions: sessions.collect(),
        };
        let json = serde_json::to_string(&list).expect("a message is JSON");
        if json != self.listed {
            self.out.push(Message::text(json.clone()));
            self.listed = json;
        }
    }

    fn request(&mut self, request: Request) {
        let id = request.id;
        // It is answered once the file is there.
        let leaves = matches!(request.command, Command::Upload { .. });
        let answer = self.command(id, request.command);
        // The app hears the new list before the answer.
        self.list();
        match answer {
            Ok(None) if leaves => {}
            Ok(answer) => {
                let done = ServerMessage::Done { id, notice: None };
                self.say(&answer.unwrap_or(done));
            }
            Err(Refused(message, why)) => self.say(&ServerMessage::Failed { id, message, why }),
        }
        self.send_files();
        self.tell();
    }

    /// The answer to a command; none where it is only done.
    fn command(&mut self, id: u64, command: Command) -> Result<Option<ServerMessage>, Refused> {
        Ok(Some(match command {
            Command::StartOptions => self.start_options(id),
            Command::Folders { path } => self.folders_in(id, &path)?,
            // It names all it has in [`ServerMessage::StartOptions`].
            Command::FindFolders { .. } => ServerMessage::FoundFolders {
                id,
                folders: Vec::new(),
                more: false,
                closed: Vec::new(),
            },
            Command::NewSession(new) => self.open(id, new)?,
            Command::Conversations { limit } => ServerMessage::Conversations {
                id,
                conversations: self.conversations(limit),
            },
            Command::FindConversations { query, limit } => ServerMessage::FoundConversations {
                id,
                found: self.found(&query, limit),
                truncated: false,
            },
            Command::CloseSession { session, .. } => {
                self.with(&session, |_, _| ())?;
                self.close(session.parse().unwrap_or(0));
                return Ok(None);
            }
            Command::RenameSession { session, name } => {
                self.with(&session, |one, _| one.name = name)?;
                return Ok(None);
            }
            Command::PinSession { session, on } => {
                self.with(&session, |one, _| one.pinned = on)?;
                return Ok(None);
            }
            Command::Seen { session } => {
                self.with(&session, |one, _| {
                    if one.status == SessionStatus::Done {
                        one.status = SessionStatus::Idle;
                    }
                })?;
                return Ok(None);
            }
            Command::Prompt { session, text, .. } => {
                if self.with(&session, |one, _| one.question().is_some())? {
                    return Err(self.refuse("asks", Some(Why::Asks)));
                }
                let (text, files) = self.without_files(&text);
                let stays = self.with(&session, |one, place| match one.agent {
                    Some(_) => {
                        one.told(&text, files, place);
                        true
                    }
                    None => one.runs(&text, place),
                })?;
                if !stays {
                    self.close(session.parse().unwrap_or(0));
                }
                return Ok(None);
            }
            Command::SetModel {
                session,
                model,
                effort,
            } => {
                self.with(&session, |one, _| {
                    one.model = model.or(one.model.take());
                    one.effort = effort.or(one.effort.take());
                })?;
                return Ok(None);
            }
            Command::Stop { session } => {
                self.with(&session, |one, _| one.stop())?;
                return Ok(None);
            }
            Command::AgentCommands { session } => {
                let is_agent = self.with(&session, |one, _| one.agent.is_some())?;
                let command = |name: &str| AgentCommand {
                    name: format!("/{name}"),
                    detail: self.words[name].clone(),
                };
                let names = ["clear", "compact", "review"];
                ServerMessage::AgentCommands {
                    id,
                    commands: names
                        .iter()
                        .filter(|_| is_agent)
                        .map(|name| command(name))
                        .collect(),
                    session,
                }
            }
            Command::Keys { session, keys } => {
                let typed: Vec<u8> = keys.iter().flat_map(|key| screen::named(key)).collect();
                self.typed(&session, &typed)?;
                return Ok(None);
            }
            Command::Question { session } => self.question(id, session)?,
            Command::Answer {
                session,
                seen,
                keys,
                text,
            } => {
                let pressed = self.with(&session, |one, place| {
                    let asked = one.question().filter(|asked| asked.seen == seen)?;
                    let choice = asked
                        .choices
                        .iter()
                        .position(|choice| choice.keys == keys)?;
                    one.answer(choice, place);
                    if let Some(text) = text {
                        one.told(&text, Vec::new(), place);
                    }
                    Some(())
                })?;
                match pressed {
                    Some(()) => return Ok(None),
                    None => self.question(id, session)?,
                }
            }
            Command::Read { session, lines } => ServerMessage::Text {
                id,
                text: self.with(&session, |one, place| {
                    one.picture(place.folder).text(lines as usize)
                })?,
            },
            Command::Attach {
                session,
                channel,
                viewport,
            } => {
                let session = self.with(&session, |one, _| {
                    one.viewport = viewport
                        .filter(|size| size.cols > 0 && size.rows > 0)
                        .unwrap_or(one.viewport);
                    one.id
                })?;
                let drawn = Drawn::default();
                self.shown.insert(channel, Shown { session, drawn });
                return Ok(None);
            }
            Command::Resize { channel, viewport } => {
                let shown = self.shown.get(&channel);
                let session = shown.and_then(|shown| self.sessions.get_mut(&shown.session));
                if let Some(session) = session
                    && viewport.cols > 0
                    && viewport.rows > 0
                {
                    session.viewport = viewport;
                }
                return Ok(None);
            }
            Command::Detach { channel } => {
                self.shown.remove(&channel);
                self.uploads.remove(&channel);
                self.downloads.remove(&channel);
                return Ok(None);
            }
            Command::SessionChat { session, limit } => {
                let messages = self.with(&session, |one, _| {
                    one.followed = one.agent.is_some();
                    one.news.clear();
                    let from = one.said.len().saturating_sub(limit as usize);
                    one.said[from..]
                        .iter()
                        .map(|said| said.message.clone())
                        .collect()
                })?;
                ServerMessage::SessionHistory {
                    id,
                    session,
                    messages,
                }
            }
            Command::LeaveSessionChat { session } => {
                let _ = self.with(&session, |one, _| one.followed = false);
                return Ok(None);
            }
            Command::StepDetail { session, seq } => {
                let said = self.with(&session, |one, _| {
                    let is_it =
                        |said: &&Said| said.message.seq == seq && said.message.step.is_some();
                    one.said.iter().find(is_it).cloned()
                })?;
                let Said { input, output, .. } =
                    said.ok_or_else(|| self.refuse("missing", Some(Why::Missing)))?;
                ServerMessage::StepDetail {
                    id,
                    session,
                    seq,
                    input,
                    output,
                    cut: false,
                }
            }
            Command::Subagents { session } => ServerMessage::Subagents {
                id,
                session,
                subagents: Vec::new(),
            },
            Command::Files { session, path } => {
                let entries = self.with(&session, |_, place| entries(place.folder, &path))?;
                ServerMessage::Files {
                    id,
                    path,
                    entries,
                    truncated: false,
                }
            }
            Command::ReadFile { session, path } => {
                let text = self.with(&session, |_, place| place.folder.now.get(&path).cloned())?;
                let text = text.ok_or_else(|| self.refuse("missing", Some(Why::Missing)))?;
                ServerMessage::FileText {
                    id,
                    path,
                    size: text.len() as u64,
                    body: FileBody::Text { text },
                }
            }
            Command::FindFiles {
                session,
                query,
                limit,
            } => {
                let files = self.with(&session, |_, place| {
                    let paths = place.folder.now.keys().filter(|path| fits(path, &query));
                    paths.take(limit as usize).cloned().collect()
                })?;
                ServerMessage::FoundFiles {
                    id,
                    files,
                    truncated: false,
                }
            }
            Command::FindText {
                session,
                query,
                limit,
            } => {
                let matches = self.with(&session, |_, place| {
                    let lines = place.folder.now.iter().flat_map(|(path, text)| {
                        let lines = text.lines().zip(1..);
                        lines.map(move |(text, line)| TextMatch {
                            path: path.clone(),
                            line,
                            text: text.to_owned(),
                        })
                    });
                    let found = lines.filter(|one| has(&one.text, &query));
                    found.take(limit as usize).collect()
                })?;
                ServerMessage::FoundText {
                    id,
                    matches,
                    truncated: false,
                }
            }
            Command::Diff { session, turn } => {
                let (files, turns) = self.with(&session, |one, place| {
                    let files = match turn {
                        None => Some(diff(&place.folder.then, &place.folder.now)),
                        Some(turn) => one.turn(turn),
                    };
                    (files.unwrap_or_default(), one.turns())
                })?;
                ServerMessage::Diff { id, files, turns }
            }
            Command::Download {
                session,
                path,
                channel,
                part,
                ..
            } => {
                let text = self.with(&session, |_, place| {
                    let own = path.strip_prefix(&format!("{}/", place.folder.path));
                    let text = place.folder.now.get(own.unwrap_or(&path));
                    text.map(|text| text.clone().into_bytes())
                })?;
                let bytes = text.or_else(|| self.kept.get(&path).cloned());
                let mut bytes = bytes.ok_or_else(|| self.refuse("missing", Some(Why::Missing)))?;
                let whole = part.map(|_| bytes.len() as u64);
                if let Some(Part { from, most }) = part {
                    bytes.drain(..bytes.len().min(from as usize));
                    bytes.truncate(most as usize);
                }
                let size = bytes.len() as u64;
                self.downloads.insert(channel, (bytes, WINDOW as usize));
                ServerMessage::Download { id, size, whole }
            }
            Command::Upload {
                name,
                size,
                channel,
            } => {
                if size > MAX_TRANSFER_BYTES {
                    return Err(self.refuse("own", Some(Why::TooLarge)));
                }
                let upload = Upload {
                    id,
                    name,
                    size: size as usize,
                    bytes: Vec::new(),
                };
                self.uploads.insert(channel, upload);
                self.data(channel, &[]);
                return Ok(None);
            }
            Command::WriteConversation { session } => {
                let said = self.with(&session, |one, _| one.said.clone())?;
                let lines = said.iter().map(|said| format!("{}\n\n", said.message.text));
                let bytes = lines.collect::<String>().into_bytes();
                let path = self.keep("conversation.md", bytes);
                ServerMessage::Uploaded { id, path }
            }
            Command::Usage { .. } => usage(id),
            Command::Notify {
                title,
                body,
                session,
            } => {
                self.notices += 1;
                let notice = ServerMessage::Notice {
                    id: self.notices,
                    session,
                    title,
                    body,
                    returned: None,
                };
                self.say(&notice);
                ServerMessage::Done {
                    id,
                    notice: Some(self.notices),
                }
            }
            Command::SeenNotice { notice } => {
                let notices = vec![notice];
                self.say(&ServerMessage::NoticesSeen { notices });
                return Ok(None);
            }
            Command::Diagnostics => ServerMessage::Diagnostics {
                id,
                report: Box::new(self.diagnostics()),
            },
            Command::Devices => ServerMessage::Devices {
                id,
                devices: vec![DeviceInfo {
                    name: self.words["machine"].clone(),
                    kind: DeviceKind::Phone,
                    platform: None,
                    control: true,
                    last_seen: Some(unix_now()),
                    from_anywhere: None,
                    connected: true,
                    this: true,
                    id: None,
                    machine: None,
                }],
            },
            Command::OwnHub { .. } | Command::CloseInvite { .. } => return Ok(None),
            Command::Visible { .. } => ServerMessage::Visible { id, peer: None },
            Command::Pages { .. } => ServerMessage::Pages { id, pages: vec![] },
            // What needs a real computer.
            Command::SetUpAgent { .. }
            | Command::Connect { .. }
            | Command::Awake { .. }
            | Command::Invite { .. }
            | Command::RenameDevice { .. }
            | Command::RevokeDevice { .. }
            | Command::Introduce { .. }
            | Command::Trust { .. }
            | Command::Book { .. }
            | Command::Distrust
            | Command::AnswerAsk { .. } => return Err(self.refuse("own", None)),
        }))
    }

    fn question(&mut self, id: u64, session: String) -> Result<ServerMessage, Refused> {
        let question = self.with(&session, |one, _| one.question().cloned())?;
        Ok(ServerMessage::Question {
            id,
            session,
            question,
        })
    }

    // ── Sessions ───────────────────────────────────────────────────────

    fn start_options(&self, id: u64) -> ServerMessage {
        let model = |id: &str, title: &str, detail: &str| AgentModel {
            id: id.into(),
            title: title.into(),
            detail: Some(self.words[detail].clone()),
            efforts: ["low", "medium", "high"].map(Into::into).into(),
            default_effort: Some("high".into()),
        };
        let harness =
            |name: &str, title: &str, version: &str, with: &str, models: Vec<AgentModel>| Harness {
                name: name.into(),
                title: title.into(),
                installed: true,
                version: Some(version.into()),
                account: AgentAccount::SignedIn { with: with.into() },
                default_model: Some(models[0].id.clone()),
                models,
                default_effort: None,
                detail: None,
                why: None,
                steps: Vec::new(),
                resumes: true,
                switches: true,
            };
        ServerMessage::StartOptions {
            id,
            home: HOME.into(),
            harnesses: vec![
                harness(
                    "claude",
                    "Claude Code",
                    "2.1.358",
                    "Claude Max",
                    vec![
                        model("opus", "Opus 5.6", "hard"),
                        model("sonnet", "Sonnet 5.6", "everyday"),
                    ],
                ),
                harness(
                    "codex",
                    "Codex",
                    "0.178.0",
                    "ChatGPT",
                    vec![model("gpt-6-sol", "GPT-6 Sol", "hard")],
                ),
            ],
            folders: self
                .folders
                .iter()
                .filter(|folder| folder.is_repo && !folder.is_tree)
                .map(|folder| KnownFolder {
                    path: folder.path.clone(),
                    used_at: self
                        .sessions
                        .values()
                        .filter(|one| one.folder == folder.path)
                        .map(|one| one.active_at)
                        .max(),
                    repo: true,
                })
                .collect(),
            more: false,
        }
    }

    fn folders_in(&self, id: u64, path: &str) -> Result<ServerMessage, Refused> {
        let path = path.replacen('~', HOME, 1);
        let path = path.trim_end_matches('/').to_owned();
        let folders = match path.as_str() {
            "" | "/home" => return Err(self.refuse("missing", Some(Why::Missing))),
            HOME => vec![FolderEntry {
                name: "code".into(),
                repo: false,
            }],
            CODE => {
                let all = self
                    .folders
                    .iter()
                    .filter(|folder| folder.is_repo && !folder.is_tree);
                let mut names: Vec<&String> = all.map(|folder| &folder.name).collect();
                names.sort();
                let entry = |name: &String| FolderEntry {
                    name: name.clone(),
                    repo: true,
                };
                names.into_iter().map(entry).collect()
            }
            _ => {
                let folder = self.folder_at(&path).map(|at| &self.folders[at]);
                let folder = folder.filter(|folder| folder.is_repo);
                let folder = folder.ok_or_else(|| self.refuse("missing", Some(Why::Missing)))?;
                let inner = path[folder.path.len()..].trim_start_matches('/');
                let entries = entries(folder, inner).into_iter();
                let folders = entries.filter(|entry| entry.kind == FileKind::Folder);
                let entry = |entry: FileEntry| FolderEntry {
                    name: entry.name,
                    repo: false,
                };
                folders.map(entry).collect()
            }
        };
        Ok(ServerMessage::Folders {
            id,
            path,
            folders,
            truncated: false,
        })
    }

    /// The innermost folder of the story that `path` is in.
    fn folder_at(&self, path: &str) -> Option<usize> {
        let has_it = |one: &Folder| {
            let rest = path.strip_prefix(&one.path);
            rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        };
        let all = self.folders.iter().enumerate();
        let inner = all.filter(|(_, one)| has_it(one));
        inner
            .max_by_key(|(_, one)| one.path.len())
            .map(|(at, _)| at)
    }

    fn open(&mut self, id: u64, new: NewSession) -> Result<ServerMessage, Refused> {
        let ended = match &new.resume {
            None => None,
            Some(conversation) => {
                let is_it = |one: &&Session| one.conversation == *conversation;
                if self.sessions.values().any(|one| is_it(&one)) {
                    return Err(self.refuse("gone", Some(Why::Open)));
                }
                let ended = self.ended.iter().rposition(|one| is_it(&one));
                Some(ended.ok_or_else(|| self.refuse("missing", Some(Why::Missing)))?)
            }
        };
        let was: Option<u64> = new.was.as_deref().and_then(|was| was.parse().ok());
        // A shell that is opened again has what it showed.
        let ended = ended.or_else(|| {
            let is_it = |one: &Session| Some(one.id) == was && one.agent.is_none();
            self.ended.iter().rposition(is_it)
        });
        let cwd = match ended {
            Some(at) => self.ended[at].folder.clone(),
            None => new.cwd.replacen('~', HOME, 1),
        };
        let mut at = self
            .folder_at(&cwd)
            .ok_or_else(|| self.refuse("missing", Some(Why::Missing)))?;
        let is_free =
            |was: &u64| (1..=self.last_id).contains(was) && !self.sessions.contains_key(was);
        let number = was.filter(is_free).unwrap_or_else(|| {
            self.last_id += 1;
            self.last_id
        });
        if let Some(tree) = new.worktree {
            if !self.folders[at].is_repo {
                return Err(self.refuse("missing", Some(Why::NoRepository)));
            }
            let branch = tree.branch.unwrap_or_else(|| format!("claude-{number}"));
            let base = &self.folders[at];
            let mut folder = base.clone();
            folder.path = format!("{}.worktrees/{branch}", base.path);
            folder.now.clone_from(&base.then);
            (folder.branch, folder.is_tree) = (branch, true);
            if self.folders.iter().any(|one| one.path == folder.path) {
                return Err(self.refuse("missing", Some(Why::Branch)));
            }
            at = self.folders.len();
            self.folders.push(folder);
        }
        let mut session = Session::new(number, new.harness, &self.folders[at]);
        session.model = new.model.or(session.model);
        session.effort = new.effort.or(session.effort);
        session.viewport = new
            .viewport
            .filter(|size| size.cols > 0 && size.rows > 0)
            .unwrap_or(session.viewport);
        if let Some(ended) = ended {
            session.recalls(&self.ended.remove(ended));
        }
        self.sessions.insert(number, session);
        if let Some(text) = new.text.filter(|text| !text.trim().is_empty()) {
            let (text, files) = self.without_files(&text);
            self.with(&number.to_string(), |one, place| match one.agent {
                Some(_) => one.told(&text, files, place),
                None => drop(one.runs(&text, place)),
            })?;
        }
        Ok(ServerMessage::SessionOpened {
            id,
            session: number.to_string(),
            unsent: None,
            unsent_why: None,
        })
    }

    fn close(&mut self, id: u64) {
        let Some(mut session) = self.sessions.remove(&id) else {
            return;
        };
        session.stop();
        session.news.clear();
        self.ended.push(session);
        let shown = std::mem::take(&mut self.shown);
        for (channel, shown) in shown {
            if shown.session == id {
                let reason = None;
                self.say(&ServerMessage::Detached { channel, reason });
            } else {
                self.shown.insert(channel, shown);
            }
        }
    }

    /// What was typed into a session's terminal.
    fn typed(&mut self, session: &str, bytes: &[u8]) -> Result<(), Refused> {
        let keys = screen::keys(bytes);
        if !self.with(session, |one, place| one.typed(keys, place))? {
            self.close(session.parse().unwrap_or(0));
        }
        Ok(())
    }

    /// The conversations there are, the one used last first.
    fn conversations(&self, limit: u32) -> Vec<Conversation> {
        let mut all: Vec<Conversation> = self
            .kept_ones()
            .map(|(one, is_open)| about(one, is_open))
            .collect();
        all.sort_by_key(|one| std::cmp::Reverse(one.used_at));
        all.truncate(limit as usize);
        all
    }

    fn kept_ones(&self) -> impl Iterator<Item = (&Session, bool)> {
        let open = self.sessions.values().map(|one| (one, true));
        let all = open.chain(self.ended.iter().map(|one| (one, false)));
        all.filter(|(one, _)| one.agent.is_some() && !one.said.is_empty())
    }

    fn found(&self, query: &str, limit: u32) -> Vec<FoundConversation> {
        let mut found: Vec<FoundConversation> = Vec::new();
        for (one, is_open) in self.kept_ones() {
            let words = one.said.iter().map(|said| &said.message);
            let words = words.filter(|message| matches!(message.role, Role::User | Role::Agent));
            let all: Vec<_> = words.filter(|message| has(&message.text, query)).collect();
            if let Some(last) = all.last() {
                let line = last.text.lines().find(|line| has(line, query));
                found.push(FoundConversation {
                    conversation: about(one, is_open),
                    text: line.unwrap_or(query).to_owned(),
                    role: last.role,
                    messages: all.len() as u32,
                });
            }
        }
        found.sort_by_key(|one| std::cmp::Reverse(one.conversation.used_at));
        found.truncate(limit as usize);
        found
    }

    fn diagnostics(&self) -> Diagnostics {
        Diagnostics {
            machine: self.words["machine"].clone(),
            system: "demo".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            protocol: PROTOCOL_VERSION,
            now: unix_now(),
            started_at: unix_now(),
            pid: 1,
            memory: None,
            terminals_pid: None,
            terminals_problem: None,
            addresses: Vec::new(),
            paired: 0,
            members: Vec::new(),
            connections: Vec::new(),
            sessions: Vec::new(),
            troubles: Vec::new(),
        }
    }

    // ── Bytes ──────────────────────────────────────────────────────────

    /// What the app sent on a channel: of a file, or typed.
    fn data(&mut self, channel: u32, bytes: &[u8]) {
        if let Some(upload) = self.uploads.get_mut(&channel) {
            upload.bytes.extend_from_slice(bytes);
            if upload.bytes.len() >= upload.size {
                let upload = self.uploads.remove(&channel).expect("found above");
                let path = self.keep(&upload.name, upload.bytes);
                self.say(&ServerMessage::Uploaded {
                    id: upload.id,
                    path,
                });
            }
        } else if let Some(shown) = self.shown.get(&channel) {
            let _ = self.typed(&shown.session.to_string(), bytes);
            self.tell();
        }
    }

    fn credit(&mut self, channel: u32, bytes: u32) {
        if let Some((_, room)) = self.downloads.get_mut(&channel) {
            *room += bytes as usize;
            self.send_files();
        }
    }

    /// Sends of the files on their way what the app has room for.
    fn send_files(&mut self) {
        for (&channel, (left, room)) in &mut self.downloads {
            let now = left.len().min(*room);
            *room -= now;
            let rest = left.split_off(now);
            for bytes in left.chunks(MAX_DATA) {
                self.out
                    .push(Message::binary(Frame::Data { channel, bytes }.write()));
            }
            *left = rest;
        }
        self.downloads.retain(|_, (left, _)| !left.is_empty());
    }

    /// Keeps a file as an upload, and returns where it is.
    fn keep(&mut self, name: &str, bytes: Vec<u8>) -> String {
        let end = Path::new(name).extension().and_then(|end| end.to_str());
        let path = format!("{UPLOADS}/{}.{}", self.kept.len() + 1, end.unwrap_or("bin"));
        self.kept.insert(path.clone(), bytes);
        path
    }

    /// A prompt without the uploads in front of it, and those.
    fn without_files(&self, text: &str) -> (String, Vec<MessageFile>) {
        let mut files = Vec::new();
        let mut rest = text.trim();
        loop {
            let line = rest.lines().next().unwrap_or_default().trim();
            let Some(bytes) = self.kept.get(line) else {
                return (rest.to_owned(), files);
            };
            let pictures = [".png", ".jpg", ".jpeg", ".gif", ".webp"];
            files.push(MessageFile {
                name: line.rsplit('/').next().unwrap_or(line).to_owned(),
                path: line.to_owned(),
                picture: pictures.iter().any(|end| line.ends_with(end)),
                size: Some(bytes.len() as u64),
            });
            rest = rest[line.len()..].trim_start();
        }
    }
}

fn about(one: &Session, is_open: bool) -> Conversation {
    Conversation {
        agent: one.agent.clone().unwrap_or_default(),
        id: one.conversation.clone(),
        title: one.title.clone().unwrap_or_default(),
        cwd: one.folder.clone(),
        used_at: one.active_at,
        session: is_open.then(|| one.id.to_string()),
    }
}

/// What is in one folder of a folder: folders first, each by name.
fn entries(folder: &Folder, path: &str) -> Vec<FileEntry> {
    let within = match path.trim_matches('/') {
        "" => String::new(),
        path => format!("{path}/"),
    };
    let mut folders = BTreeSet::new();
    let mut files = Vec::new();
    for (path, text) in &folder.now {
        let Some(rest) = path.strip_prefix(&within) else {
            continue;
        };
        match rest.split_once('/') {
            Some((name, _)) => drop(folders.insert(name)),
            None => files.push(FileEntry {
                name: rest.to_owned(),
                kind: FileKind::File,
                size: Some(text.len() as u64),
            }),
        }
    }
    let folder = |name: &str| FileEntry {
        name: name.to_owned(),
        kind: FileKind::Folder,
        size: None,
    };
    folders.into_iter().map(folder).chain(files).collect()
}

/// Whether the letters of `query` are in `path`, in order.
fn fits(path: &str, query: &str) -> bool {
    let path = path.to_lowercase();
    let mut letters = path.chars();
    query
        .to_lowercase()
        .chars()
        .all(|wanted| letters.any(|letter| letter == wanted))
}

/// Whether `query` is in `text`, in any case unless it has a capital letter.
fn has(text: &str, query: &str) -> bool {
    match query.chars().any(char::is_uppercase) {
        true => text.contains(query),
        false => text.to_lowercase().contains(query),
    }
}

fn usage(id: u64) -> ServerMessage {
    let engine = |engine: &str, five_hours, week| {
        let window = |minutes: u32, used_percent, hours: u64| UsageWindow {
            minutes,
            models: None,
            used_percent,
            resets_at: Some(unix_now() + hours * 3600),
        };
        EngineUsage {
            engine: engine.into(),
            as_of: unix_now(),
            windows: vec![window(300, five_hours, 2), window(10_080, week, 80)],
        }
    };
    ServerMessage::Usage {
        id,
        engines: vec![engine("claude", 58, 34), engine("codex", 37, 21)],
        readings: Vec::new(),
        spent: Vec::new(),
    }
}
