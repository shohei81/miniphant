//! What a hub says of itself and of how it reads its sessions, over a
//! connection.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Duration;

use mphant_client::diagnostics::{Diagnosis, HubLink};
use mphant_client::{Connection, Error};
use mphant_protocol::diagnostics::{
    ConnectionWay, ConversationFrom, Diagnostics, SessionReport, StatusFrom, TroubleKind, UnreadWhy,
};
use mphant_protocol::{Command, ServerMessage};
use tokio::time::{sleep, timeout};

use crate::common::{Home, Hub, WAIT, at, pair};
use crate::sessions::{Device, prompt};

/// An agent whose screen is like nothing the hub knows. Its title names its
/// conversation.
const OPENCODE: &str = "#!/bin/bash
# The hub asks it for its version and models outside of any terminal.
[ $# = 0 ] || exit 1
echo \"$MPHANT_TERMINAL_SOCKET\" >\"$HOME/socket\"
printf '\\033]2;OC | Fix the build\\007Something new\\n'
while read -r _; do :; done
";

async fn report(device: &mut Device) -> Diagnostics {
    match device.ask(Command::Diagnostics).await {
        ServerMessage::Diagnostics { report, .. } => *report,
        answer => panic!("{answer:?}"),
    }
}

/// The session `id` in the first report in which it is as `wanted`.
pub async fn once(
    device: &mut Device,
    id: &str,
    wanted: impl Fn(&SessionReport) -> bool,
) -> SessionReport {
    let mut last = None;
    let seen = timeout(WAIT, async {
        loop {
            let report = report(device).await;
            let session = report.sessions.into_iter().find(|one| one.id == id);
            let session = session.expect("it is there");
            if wanted(&session) {
                return session;
            }
            last = Some(session);
            sleep(Duration::from_millis(100)).await;
        }
    });
    let seen = seen.await.ok();
    seen.unwrap_or_else(|| panic!("never so: {last:#?}"))
}

fn from(session: &SessionReport) -> Option<ConversationFrom> {
    session.conversation.as_ref()?.from
}

fn keep_opencodes_conversation(user: &Path, cwd: &Path) {
    let db = user.join(".local/share/opencode/opencode.db");
    fs::create_dir_all(db.parent().unwrap()).unwrap();
    let db = rusqlite::Connection::open(db).unwrap();
    db.execute_batch(
        "CREATE TABLE session (id TEXT PRIMARY KEY, parent_id TEXT, directory TEXT NOT NULL,
           title TEXT NOT NULL, time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL);",
    )
    .unwrap();
    let insert = "INSERT INTO session VALUES ('ses_1', NULL, ?1, 'Fix the build', 1, 1)";
    db.execute(insert, [cwd.to_str().unwrap()]).unwrap();
}

#[tokio::test]
async fn a_hub_says_how_it_reads_each_session_and_nothing_that_was_said() {
    let home = Home::new("diagnostics");
    let (user, proj) = (home.user(), home.project());
    let opencode = user.join("bin/opencode");
    fs::write(&opencode, OPENCODE).unwrap();
    fs::set_permissions(&opencode, fs::Permissions::from_mode(0o755)).unwrap();
    keep_opencodes_conversation(&user, &proj);
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;

    let unread = laptop.open(&proj, None).await;
    laptop.done(prompt(&unread, "opencode")).await;
    let started = laptop.open(&proj, Some("claude")).await;
    let noted = laptop.open(&proj, Some("claude")).await;
    let hooked = laptop.open(&proj, Some("claude")).await;
    let newest = laptop.open(&proj, None).await;
    laptop.done(prompt(&newest, "claude")).await;
    let shell = laptop.open(&proj, None).await;
    laptop.done(prompt(&shell, "sleep 100")).await;

    // Its text field is missed, and its title leads to its conversation.
    let session = once(&mut laptop, &unread, |session| {
        session.unread.is_some() && from(session).is_some()
    });
    let session = session.await;
    let missed = session.unread.unwrap();
    assert_eq!((missed.why, missed.times), (UnreadWhy::Never, 1));
    assert!(missed.now, "{missed:?}");
    assert_eq!(from(&session), Some(ConversationFrom::Title));
    let conversation = session.conversation.unwrap();
    assert_eq!(conversation.id.as_deref(), Some("ses_1"));
    assert!(conversation.bytes > Some(0));

    let session = once(&mut laptop, &started, |session| from(session).is_some()).await;
    assert_eq!(from(&session), Some(ConversationFrom::Started));
    assert_eq!(session.unread, None);
    // Nothing was said in it yet.
    assert_eq!(session.conversation.unwrap().bytes, None);
    assert_eq!(session.cwd.as_deref(), Some("~/proj"));

    let session = once(&mut laptop, &noted, |session| from(session).is_some()).await;
    let agent = session.processes.iter().find(|process| process.agent);
    let note = user.join(format!(".claude/sessions/{}.json", agent.unwrap().pid));
    fs::create_dir_all(note.parent().unwrap()).unwrap();
    fs::write(note, r#"{"sessionId":"noted-1"}"#).unwrap();
    laptop.done(prompt(&noted, "hello there")).await;
    let is_noted = |session: &SessionReport| from(session) == Some(ConversationFrom::Note);
    let session = once(&mut laptop, &noted, is_noted).await;
    assert_eq!(session.conversation.unwrap().id.as_deref(), Some("noted-1"));

    once(&mut laptop, &hooked, |session| from(session).is_some()).await;
    let socket = fs::read_to_string(user.join("socket")).unwrap();
    let id = hooked.parse().unwrap();
    mphant_term::report(Path::new(socket.trim()), id, "claude-session", "hooked-1").unwrap();
    let is_hooked = |session: &SessionReport| from(session) == Some(ConversationFrom::Hook);
    once(&mut laptop, &hooked, is_hooked).await;

    once(&mut laptop, &newest, |session| session.agent.is_some()).await;
    laptop.done(prompt(&newest, "hello there")).await;
    let session = once(&mut laptop, &newest, |session| from(session).is_some()).await;
    assert_eq!(from(&session), Some(ConversationFrom::Newest));

    let runs = |session: &SessionReport| session.status_from == StatusFrom::Command;
    let session = once(&mut laptop, &shell, runs).await;
    let programs = session.processes.iter();
    let programs: Vec<_> = programs.map(|one| one.program.as_deref()).collect();
    assert_eq!(programs, [Some("bash"), Some("sleep")]);
    assert_eq!(session.conversation, None);

    let report = report(&mut laptop).await;
    assert_eq!(report.pid, hub.pid());
    assert!(report.memory > Some(1 << 20) && report.terminals_pid.is_some());
    // The apps and `mph doctor` show it all.
    let link = HubLink::failed(&Error::Closed("gone".into()));
    let shown = Diagnosis::new(link, Ok(Ok(report.clone())));
    let texts = [shown.text(false), shown.text(true)];
    let json = serde_json::to_string(&report).unwrap();
    let user = user.canonicalize().unwrap();
    let user = user.to_str().unwrap();
    let as_name = user.replace(|c: char| !c.is_ascii_alphanumeric(), "-");
    for text in texts.iter().chain([&json]) {
        assert!(text.contains("noted-1"), "{text}");
        for secret in [user, &as_name, "hello there", "Fix the build", "sleep 100"] {
            assert!(!text.contains(secret), "{secret}: {text}");
        }
    }

    // What only a hub before this one could tell is said to be from there.
    drop(hub);
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let session = once(&mut laptop, &newest, |session| from(session).is_some()).await;
    assert_eq!(from(&session), Some(ConversationFrom::Earlier));
}

#[tokio::test]
async fn a_hub_says_who_is_connected_and_who_was_refused() {
    let home = Home::new("diagnostics-who");
    let hub = Hub::start(&home).await;
    // It only asks whether the hub is there, which is no trouble.
    let joined = home
        .mphd()
        .args(["join", "--name", "phone"])
        .output()
        .unwrap();
    assert!(joined.status.success(), "{joined:?}");
    let mut stranger = at(&hub.addr, pair(&home.0, "tablet", true));
    stranger.secret = [7; 32];
    for _ in 0..2 {
        let refused = Connection::open(&stranger, None).await;
        assert!(matches!(refused, Err(Error::Rejected)));
    }

    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let mut watcher = Device::connect(&home, &hub, "watcher", false).await;
    let refused = watcher.refused(Command::Diagnostics).await;
    assert_eq!(refused, "this device is paired read-only");

    let report = report(&mut laptop).await;
    let connections = report.connections.iter();
    let connections: Vec<_> = connections
        .map(|one| (one.device.as_str(), one.control, one.way))
        .collect();
    assert_eq!(
        connections,
        [
            ("laptop", true, ConnectionWay::Here),
            ("watcher", false, ConnectionWay::Here)
        ]
    );
    let version = Some(env!("CARGO_PKG_VERSION"));
    assert_eq!(report.connections[0].version.as_deref(), version);
    let [trouble] = &report.troubles[..] else {
        panic!("{:#?}", report.troubles);
    };
    assert_eq!((trouble.kind, trouble.times), (TroubleKind::Connection, 2));
    assert!(trouble.what.contains("its login is not known here"));
}
