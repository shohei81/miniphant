//! `mph` with a real hub, a real shell in a real terminal, and the hook a
//! coding agent runs in one.

mod common;
#[path = "../../mphant-client/tests/common/program.rs"]
mod program;

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command as Process, Stdio};
use std::time::{Duration, Instant};

use common::Home;
use common::pty::Pty;
use mphant_client::nearby::Reach;
use mphant_client::{Connection, replies};
use mphant_protocol::login::{self, Login};
use mphant_protocol::{Command, DeviceKind, hex};
use mphant_term::{Host, HostEvent, Open, Size};
use mphantd::transcript::Roots;
use mphantd::{Config, devices};
use serde_json::json;
use tokio::net::TcpListener;

const WAIT: Duration = Duration::from_secs(30);

/// Where the hub and the process holding its terminals live, for this test
/// binary when it runs again as one of them.
const HUB_HOME: &str = "MPH_TEST_HUB_HOME";

fn hub_home() -> PathBuf {
    std::env::var_os(HUB_HOME)
        .expect("run by another test")
        .into()
}

/// The command that runs `test` of this binary, which is not one.
fn again(test: &str) -> Vec<String> {
    let exe = std::env::current_exe().unwrap();
    [exe.to_str().unwrap(), test, "--exact", "--ignored"]
        .map(str::to_owned)
        .into()
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "the process that holds the terminals, for the other tests"]
async fn as_the_host() {
    mphant_term::host::serve(&hub_home()).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "the hub, for the other tests"]
async fn as_the_hub() {
    let home = hub_home();
    let user = PathBuf::from(std::env::var_os("HOME").unwrap());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let config = Config {
        home: home.clone(),
        machine: "testbox".into(),
        cli: env!("CARGO_BIN_EXE_mph").into(),
        host: again("as_the_host").into_iter().map(Into::into).collect(),
        // Reached by the test's own processes only, on whatever network this
        // machine is.
        nearby: Reach::Machine {
            port: std::env::var("MPHANT_NEARBY_PORT")
                .unwrap()
                .parse()
                .unwrap(),
        },
        transcripts: Roots {
            claude: user.join(".claude/projects"),
            codex: user.join(".codex/sessions"),
            omp: user.join(".omp/agent/sessions"),
            pi: user.join(".pi/agent/sessions"),
            opencode: user.join(".local/share/opencode/opencode.db"),
            grok: user.join(".grok/agent-host/sessions"),
            agy: user.join(".gemini/antigravity-cli"),
            claude_state: user.join(".claude.json"),
        },
    };
    std::fs::write(home.join("addr"), addr).unwrap();
    mphantd::run(config, listener).await.unwrap();
}

fn free_port() -> u16 {
    let socket = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    socket.local_addr().unwrap().port()
}

/// The hub's process, killed when the test ends, and its terminals with it.
struct Hub {
    child: Child,
    home: PathBuf,
}

impl Hub {
    async fn start(home: &Home) -> Self {
        let hub = home.0.join("hub");
        let command = again("as_the_hub");
        std::fs::write(home.0.join(".bash_profile"), "PS1='$ '\n").unwrap();
        let log = std::fs::File::create(home.0.join("hub.log")).unwrap();
        let child = Process::new(&command[0])
            .args(&command[1..])
            .arg("--nocapture")
            .env_clear()
            .env(HUB_HOME, &hub)
            .env("HOME", &home.0)
            .env("SHELL", "/bin/bash")
            .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
            .env("LANG", "en_US.UTF-8")
            .env("TMPDIR", std::env::temp_dir())
            .env("MPHANT_NEARBY_PORT", free_port().to_string())
            .stdin(Stdio::null())
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .spawn()
            .unwrap();
        let started = Self { child, home: hub };
        let deadline = Instant::now() + WAIT;
        let addr = loop {
            if let Ok(addr) = std::fs::read_to_string(started.home.join("addr"))
                && !addr.is_empty()
            {
                break addr;
            }
            assert!(Instant::now() < deadline, "the hub never came");
            tokio::time::sleep(Duration::from_millis(20)).await;
        };
        let secret = devices::join(&started.home, "laptop", DeviceKind::Computer, true).unwrap();
        let login = Login {
            reach: login::Reach::Local(addr.parse().unwrap()),
            fingerprint: mphantd::fingerprint(&started.home).unwrap(),
            secret: hex::decode(&secret).unwrap().try_into().unwrap(),
        };
        std::fs::write(home.0.join("client/login"), login.to_string()).unwrap();
        started
    }
}

impl Drop for Hub {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        // The terminals outlive a hub. On a thread, as this one may be a
        // runtime's already.
        let home = self.home.clone();
        let stopping = std::thread::spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(mphant_term::stop(&home))
        });
        if !matches!(stopping.join(), Ok(Ok(()))) {
            eprintln!("the terminals of {} go on", self.home.display());
        }
    }
}

/// Reads session `id` until its terminal shows `text`.
async fn reads(home: &Home, id: &str, text: &str) {
    let deadline = Instant::now() + WAIT;
    loop {
        let shown = home.ok(&["read", id]);
        if shown.contains(text) {
            return;
        }
        assert!(Instant::now() < deadline, "no `{text}` in {shown}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shell_is_opened_used_shown_and_closed() {
    let home = Home::new("hub", "shell");
    let _hub = Hub::start(&home).await;
    let folder = home.0.join("web");
    std::fs::create_dir(&folder).unwrap();
    let folder = folder.canonicalize().unwrap();
    std::fs::write(folder.join("a.txt"), "hi\n").unwrap();
    let id = home.ok(&["new", folder.to_str().unwrap()]);
    let id = id.trim();

    let listed = home.json(&["sessions", "--json"]);
    assert_eq!(listed["machine"], "testbox");
    let session = &listed["sessions"][0];
    assert_eq!(session["session"], id);
    assert_eq!(session["agent"], json!(null));
    assert_eq!(session["name"], "web");
    assert_eq!(session["cwd"], folder.to_str().unwrap());
    assert_eq!(home.ok(&["files", id]), "a.txt\n");
    assert_eq!(home.ok(&["files", id, "a.txt"]), "hi\n");

    home.ok(&["prompt", id, "echo $((40 + 2))-is-it"]);
    reads(&home, id, "42-is-it").await;
    home.ok(&["rename", id, "api"]);
    let listed = home.json(&["sessions", "--json"]);
    assert_eq!(listed["sessions"][0]["name"], "api");

    // A notice sent from inside the session is about it.
    let mut notices = home
        .command(&["notices", "--json"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(notices.stdout.take().unwrap()).lines();
    let (line, heard) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || line.send(lines.next()));
    let notify = format!(
        "while sleep 0.2; do MPHANT_HOME='{}' '{}' notify Build done; done",
        home.0.join("client").display(),
        env!("CARGO_BIN_EXE_mph")
    );
    home.ok(&["prompt", id, &notify]);
    let heard = tokio::time::timeout(WAIT, heard).await;
    notices.kill().unwrap();
    notices.wait().unwrap();
    let shown = home.ok(&["read", id]);
    let line = heard.unwrap_or_else(|_| panic!("no notice came: {shown}"));
    let line = line.unwrap().unwrap().unwrap();
    let notice: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(notice["notice"]["session"], id, "{line}");
    home.ok(&["keys", id, "ctrl+c"]);

    // Shown here, with what it showed before, until its shell exits.
    let mut pty = Pty::start(home.command(&["attach", id]));
    pty.shows("42-is-it").await;
    pty.press(b"echo $((20 + 3))-too\r");
    pty.shows("23-too").await;
    pty.press(b"exit\r");
    let status = pty.ended(&format!("[session {id} ended]")).await;
    assert!(status.success(), "{status}");

    let other = home.ok(&["new", folder.to_str().unwrap()]);
    let other = other.trim();
    assert_ne!(other, id, "numbers are never given again");
    home.ok(&["close", other]);
    let deadline = Instant::now() + WAIT;
    while home.json(&["sessions", "--json"])["sessions"] != json!([]) {
        assert!(Instant::now() < deadline, "the session never went");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn doctor_says_what_both_ends_know() {
    let home = Home::new("hub", "doctor");
    let hub = Hub::start(&home).await;
    let folder = home.0.join("web");
    std::fs::create_dir(&folder).unwrap();
    let id = home.ok(&["new", folder.to_str().unwrap()]);
    let id = id.trim();

    let said = home.ok(&["doctor"]);
    let (first, rest) = said.split_once('\n').unwrap();
    // Whoever pastes it somewhere is to know.
    assert!(first.contains("Names of devices, addresses and folders are in it"));
    for line in [
        "  connection: on the hub's own machine, 127.0.0.1:",
        "  machine: testbox\n",
        "  for other machines: add a phone or computer to open the port\n",
        "  laptop: on the hub's own machine, for ",
        &format!("  {id}: shell, ~/web\n    status: at rest, for "),
        "    processes: ",
        "Troubles\n  none\n",
    ] {
        assert!(rest.contains(line), "{line:?} is not in {said}");
    }
    let real = home.0.canonicalize().unwrap();
    for own in [&home.0, &real] {
        assert!(!said.contains(own.to_str().unwrap()), "{said}");
    }

    let found = home.json(&["doctor", "--json"]);
    assert_eq!(found["error"], json!(null));
    assert_eq!(found["device"]["way"], "here");
    assert!(found["device"]["ping_us"].as_u64() > Some(0), "{found}");
    assert_eq!(found["hub"]["sessions"][0]["id"], id);
    assert_eq!(found["hub"]["connections"][0]["way"], "here");

    // Without a hub it says what is known here, and fails.
    drop(hub);
    let alone = home.mph(&["doctor"]);
    assert_eq!(alone.status.code(), Some(1));
    let said = String::from_utf8(alone.stdout).unwrap();
    let none =
        "  connection: Try again once the machine answers: it is silent. (cannot reach the hub: ";
    assert!(said.contains(none), "{said}");
}

/// `mph` as a program of another machine's.
fn elsewhere(home: &Home, args: &[&str]) -> Process {
    let mut mph = home.command(args);
    mph.env("MPHANT_HOME", home.0.join("elsewhere"))
        .env("MPHANT_NEARBY_PORT", free_port().to_string());
    mph
}

#[tokio::test(flavor = "multi_thread")]
async fn a_link_logs_in_from_another_machine_once_and_for_several_commands_at_a_time() {
    let home = Home::new("hub", "login");
    let _hub = Hub::start(&home).await;
    let login = std::fs::read_to_string(home.0.join("client/login")).unwrap();
    let mut owner = Connection::open(&login.parse().unwrap(), None)
        .await
        .unwrap();
    let invite = Command::Invite { control: true };
    let invited = replies::invited(owner.call(invite).await.unwrap())
        .unwrap()
        .unwrap();

    let said = home.finish(elsewhere(&home, &["login", &invited.link]));
    assert!(said.status.success(), "{said:?}");
    let said = String::from_utf8(said.stdout).unwrap();
    assert!(said.starts_with("Logged in to testbox as "), "{said}");

    // Two at a time, each with a key of its own.
    let mut watching = Running(
        elsewhere(&home, &["sessions", "--watch"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut first = String::new();
    BufReader::new(watching.0.stdout.take().unwrap())
        .read_line(&mut first)
        .unwrap();
    assert_eq!(first, "testbox\n");
    let listed = home.finish(elsewhere(&home, &["sessions", "--json"]));
    assert!(listed.status.success(), "{listed:?}");

    for private in ["login", "device-key"] {
        let kept = std::fs::metadata(home.0.join("elsewhere").join(private)).unwrap();
        assert_eq!(kept.permissions().mode() & 0o777, 0o600, "{private}");
    }
    let used = home.finish(elsewhere(&home, &["login", &invited.link]));
    assert_eq!(used.status.code(), Some(1));
    let said = String::from_utf8(used.stderr).unwrap();
    assert!(said.contains("used"), "{said}");
    // What it had still counts.
    let listed = home.finish(elsewhere(&home, &["sessions", "--json"]));
    assert!(listed.status.success(), "{listed:?}");
}

/// A process that ends with the test.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_link_the_hub_beside_it_gives_the_login() {
    let home = Home::new("hub", "here");
    let _hub = Hub::start(&home).await;
    let kept = home.0.join("client/login");
    let login = std::fs::read_to_string(&kept).unwrap();
    std::fs::remove_file(&kept).unwrap();
    let bin = home.0.join("bin");
    std::fs::create_dir(&bin).unwrap();
    let mph = std::fs::read(env!("CARGO_BIN_EXE_mph")).unwrap();
    program::write(&bin.join("mph"), mph);
    let mphd = |answer: &str| {
        let script = format!(
            "#!/bin/sh\n[ \"$*\" = 'join --name mph --kind computer' ] && echo '{answer}'\n"
        );
        program::write(&bin.join("mphd"), script);
    };
    let log_in = || {
        let mut mph = Process::new(bin.join("mph"));
        mph.arg("login")
            .env("MPHANT_HOME", home.0.join("client"))
            .stdin(Stdio::null());
        home.finish(mph)
    };

    mphd(&json!({"problem": "the hub does not start"}).to_string());
    let failed = log_in();
    assert_eq!(failed.status.code(), Some(1));
    assert_eq!(failed.stderr, b"mph: the hub does not start\n");

    mphd(&json!({"login": login, "machine": "testbox"}).to_string());
    let done = log_in();
    assert!(done.status.success(), "{done:?}");
    assert_eq!(home.json(&["sessions", "--json"])["machine"], "testbox");

    // One the hub knows no more is replaced on the way, whichever command it was.
    let unknown = login.replace(login.rsplit('.').next().unwrap(), &"00".repeat(32));
    assert_ne!(unknown, login);
    for command in [&["sessions", "--json"][..], &["doctor"]] {
        std::fs::write(&kept, &unknown).unwrap();
        let mut mph = Process::new(bin.join("mph"));
        mph.args(command)
            .env("MPHANT_HOME", home.0.join("client"))
            .stdin(Stdio::null());
        let done = home.finish(mph);
        assert!(done.status.success(), "{command:?}: {done:?}");
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), login);
    }

    // It says why when that hub gives none.
    std::fs::write(&kept, &unknown).unwrap();
    mphd(&json!({"problem": "the hub does not start"}).to_string());
    let mut mph = Process::new(bin.join("mph"));
    mph.arg("sessions")
        .env("MPHANT_HOME", home.0.join("client"))
        .stdin(Stdio::null());
    let failed = home.finish(mph);
    assert_eq!(failed.status.code(), Some(1));
    assert_eq!(
        String::from_utf8(failed.stderr).unwrap(),
        "mph: the hub on this machine does not know this device any more: the hub does not start\n"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agents_hook_names_its_conversation_to_its_terminal() {
    let home = Home::new("hub", "hook");
    // The process holding the terminals, in this one.
    let place = home.0.join("hub");
    let serving = tokio::spawn({
        let place = place.clone();
        async move { mphant_term::host::serve(&place).await }
    });
    let deadline = Instant::now() + WAIT;
    while mphant_term::running(&place).await.unwrap().is_none() {
        assert!(Instant::now() < deadline, "the host never came");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let (host, mut events) = Host::connect(&place, &[]).await.unwrap();
    let hook = format!(
        "echo '{{\"session_id\":\"0f3c\",\"source\":\"startup\"}}' | '{}' hook claude; sleep 60",
        env!("CARGO_BIN_EXE_mph")
    );
    let id = host
        .open(Open {
            argv: vec!["/bin/sh".into(), "-c".into(), hook],
            env: vec![],
            cwd: Path::new("/").into(),
            size: Size { cols: 80, rows: 24 },
            labels: BTreeMap::new(),
            again: None,
        })
        .await
        .unwrap();
    let labelled = tokio::time::timeout(WAIT, async {
        loop {
            match events.recv().await.expect("the host went away") {
                HostEvent::Labelled { id, key, value } => return (id, key, value),
                HostEvent::Output { bytes, .. } => {
                    panic!("the hook printed {:?}", String::from_utf8_lossy(&bytes))
                }
                _ => {}
            }
        }
    })
    .await
    .expect("the hook reported nothing");
    assert_eq!(labelled, (id, "claude-session".into(), "0f3c".into()));
    mphant_term::stop(&place).await.unwrap();
    let _ = serving.await;
}
