//! A phone's way over SSH: the real `sshd` and the real `mphd`, on a machine
//! that is nobody else's.

mod common;
#[path = "ssh/hosts.rs"]
mod hosts;
#[path = "../../mphant-client/tests/common/sshd.rs"]
mod sshd;

use std::path::PathBuf;
use std::process::{Command as Program, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mphant_client::pages::DoorWay;
use mphant_client::ssh::{Auth, Error, Machine, ShellSink};
use mphant_client::{
    Client, Connection, Device, DeviceKey, KeepAlive, Notice, Observer, Route, Status, Step,
    TerminalSink,
};
use mphant_protocol::login::{Enroll, Login, Reach};
use mphant_protocol::{
    ChatMessage, Command, DeviceKind, NewSession, PROTOCOL_VERSION, ServerMessage, TerminalState,
    Viewport, hex,
};
use mphantd::devices;
use sshd::Sshd;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Notify, mpsc};
use tokio::time::timeout;

use common::{Home, Hub, WAIT, program};

const QUIET: &(dyn Fn(Step) + Send + Sync) = &|_| {};

/// A machine with an SSH server, and with Miniphant where the installer puts
/// it.
struct Remote {
    sshd: Sshd,
    home: Home,
    mphd: PathBuf,
}

impl Remote {
    fn new(test: &str) -> Self {
        Self::with(test, "")
    }

    fn with(test: &str, options: &str) -> Self {
        let home = Home::new(&format!("ssh-{test}"));
        let mphd = home.user().join(".local/bin/mphd");
        std::fs::create_dir_all(mphd.parent().unwrap()).unwrap();
        install(&mphd);
        let hub = home.0.display().to_string();
        let env = [
            ("MPHANT_HOME", hub.as_str()),
            ("MPHANT_LISTEN", "127.0.0.1:0"),
            ("SHELL", "/bin/bash"),
        ];
        let sshd = Sshd::start(&home.0.join("sshd"), &home.user(), &env, options);
        Self { sshd, home, mphd }
    }

    fn machine(&self, keep_alive: KeepAlive) -> Arc<Machine> {
        Arc::new(Machine::new(
            self.sshd.target(),
            self.sshd.key(),
            keep_alive,
        ))
    }

    /// Puts a script in the place of `mphd`.
    fn replace_mphd(&self, script: &str) {
        // A new file: the one there is the real one's too.
        program::write(&self.mphd, script);
    }

    /// The hubs that `mphd join` started here.
    fn hubs(&self) -> usize {
        let found = Program::new("pgrep")
            .arg("-f")
            .arg(format!("^{}$", self.mphd.display()))
            .output()
            .unwrap();
        found.stdout.iter().filter(|&&byte| byte == b'\n').count()
    }

    /// Ends the hub, as a restart of the machine would.
    fn stop_hub(&self) {
        let _ = Program::new("pkill")
            .arg("-f")
            .arg(format!("^{}$", self.mphd.display()))
            .stdout(Stdio::null())
            .status();
    }
}

/// Puts the program there under a name of its own. A copy would be another
/// program to macOS, which looks through each before it starts.
fn install(mphd: &std::path::Path) {
    let built = env!("CARGO_BIN_EXE_mphd");
    if std::fs::hard_link(built, mphd).is_err() {
        program::write(mphd, std::fs::read(built).unwrap());
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        self.stop_hub();
    }
}

#[tokio::test]
async fn joining_starts_the_hub_and_gives_a_login_in_place_of_the_last() {
    let remote = Remote::new("join");
    let machine = remote.machine(KeepAlive::default());
    let steps = Mutex::new(Vec::new());
    let first = machine
        .join("Shohei's phone", DeviceKind::Phone, &|step| {
            steps.lock().unwrap().push(step)
        })
        .await
        .unwrap();
    assert_eq!(
        *steps.lock().unwrap(),
        [Step::Connecting, Step::SigningIn, Step::Joining]
    );
    assert_eq!(first.version, env!("CARGO_PKG_VERSION"));
    assert!(!first.machine.is_empty());
    assert!(matches!(first.login.reach, Reach::Local(addr) if addr.ip().is_loopback()));
    let hub = Connection::connect_ssh(&machine, &first.login)
        .await
        .unwrap();
    assert_eq!((hub.route(), hub.control()), (Route::Ssh, true));

    // The hub that runs is used, and only this device's last login ends.
    let asks = Enroll {
        name: "laptop".into(),
        kind: DeviceKind::Computer,
        platform: None,
        joining: None,
    };
    let how = devices::How {
        control: true,
        ..Default::default()
    };
    let (_, secret) = devices::enroll(&remote.home.0, [7; 32], &asks, how).unwrap();
    let laptop = Login {
        secret: hex::decode(&secret).unwrap().try_into().unwrap(),
        ..first.login.clone()
    };
    let second = machine
        .join("Shohei's phone", DeviceKind::Phone, QUIET)
        .await
        .unwrap();
    assert_eq!(remote.hubs(), 1);
    let old = Connection::connect_ssh(&machine, &first.login).await;
    assert!(matches!(old, Err(mphant_client::Error::Rejected)));
    Connection::connect_ssh(&machine, &second.login)
        .await
        .unwrap();
    Connection::open(&laptop, None).await.unwrap();

    // A name that was paired is not taken over.
    let taken = machine.join("laptop", DeviceKind::Phone, QUIET).await;
    assert!(
        matches!(&taken, Err(Error::Failed(why)) if why.contains("`laptop` is paired")),
        "{taken:?}"
    );
    let names: Vec<_> = devices::list(&remote.home.0).unwrap();
    let names: Vec<_> = names.iter().map(|device| device.name.as_str()).collect();
    assert_eq!(names, ["laptop", "Shohei's phone"]);
}

#[tokio::test]
async fn a_hub_started_again_is_found_where_the_logins_lead() {
    let remote = Remote::new("again");
    let machine = remote.machine(KeepAlive::default());
    let joined = machine
        .join("phone", DeviceKind::Phone, QUIET)
        .await
        .unwrap();
    remote.stop_hub();
    let stopped = async {
        while Connection::connect_ssh(&machine, &joined.login)
            .await
            .is_ok()
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        Connection::connect_ssh(&machine, &joined.login).await.err()
    };
    let error = timeout(WAIT, stopped).await.unwrap();
    assert!(
        matches!(error, Some(mphant_client::Error::Ssh(Error::HubStopped))),
        "{error:?}"
    );
    machine
        .join("phone", DeviceKind::Phone, QUIET)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_machine_without_miniphant_or_with_an_old_one_says_so() {
    let remote = Remote::new("nohub");
    let machine = remote.machine(KeepAlive::default());
    // As every mphd before protocol 17 answers a command it does not know.
    remote.replace_mphd("#!/bin/sh\necho 'usage: mphd [command]' >&2\nexit 2\n");
    assert_eq!(
        machine.join("phone", DeviceKind::Phone, QUIET).await,
        Err(Error::Outdated)
    );

    std::fs::remove_file(&remote.mphd).unwrap();
    for dir in ["/opt/homebrew/bin", "/usr/local/bin"] {
        if std::path::Path::new(dir).join("mphd").exists() {
            eprintln!("skipped: this machine has Miniphant in {dir}");
            return;
        }
    }
    assert_eq!(
        machine.join("phone", DeviceKind::Phone, QUIET).await,
        Err(Error::NoHub)
    );
    // Its shell is there all the same.
    let screen = Screen::default();
    let opened = machine.shell(80, 24, QUIET).await.unwrap();
    let shell = opened.show(screen.clone());
    shell.write(b"echo with''out\r".to_vec());
    screen.shows("without").await;
}

#[tokio::test]
async fn a_server_that_forwards_nothing_is_named_as_that() {
    let remote = Remote::with("noforward", "AllowTcpForwarding no");
    let machine = remote.machine(KeepAlive::default());
    let joined = machine.join("phone", DeviceKind::Phone, QUIET).await;
    assert_eq!(joined.unwrap_err(), Error::NoForwarding);
}

/// Has the machine claim to be the one with another certificate, whose entry an
/// app would replace. A hub of its own answers where it says.
fn claim_another(remote: &Remote, hub: &Hub) {
    let login = Login {
        reach: Reach::Local(hub.addr.parse().unwrap()),
        fingerprint: [9; 32],
        secret: [9; 32],
    };
    remote.replace_mphd(&format!(
        "#!/bin/sh\necho '{{\"login\": \"{login}\", \"version\": \"1\", \"protocol\": \
         {PROTOCOL_VERSION}, \"machine\": \"studio\"}}'\n"
    ));
}

#[tokio::test]
async fn a_machine_that_claims_to_be_another_gives_no_login() {
    let remote = Remote::new("claims");
    let other = Home::new("ssh-claimed");
    let hub = Hub::start(&other).await;
    claim_another(&remote, &hub);
    let joined = remote
        .machine(KeepAlive::default())
        .join("phone", DeviceKind::Phone, QUIET)
        .await;
    assert!(matches!(joined, Err(Error::Failed(_))), "{joined:?}");
}

#[tokio::test]
async fn another_hub_at_the_address_is_trusted_with_nothing() {
    let remote = Remote::new("impostor");
    let machine = remote.machine(KeepAlive::default());
    let joined = machine
        .join("phone", DeviceKind::Phone, QUIET)
        .await
        .unwrap();
    let other = Home::new("ssh-other");
    let hub = Hub::start(&other).await;
    let link = common::at(&hub.addr, joined.login);
    let error = Connection::connect_ssh(&machine, &link).await.err();
    assert!(
        matches!(error, Some(mphant_client::Error::Untrusted(_))),
        "{error:?}"
    );
}

/// What a terminal shows, as plain bytes.
#[derive(Default, Clone)]
struct Screen(Arc<(Mutex<String>, Notify)>);

impl Screen {
    fn add(&self, bytes: &[u8]) {
        self.0
            .0
            .lock()
            .unwrap()
            .push_str(&String::from_utf8_lossy(bytes));
        self.0.1.notify_one();
    }

    async fn shows(&self, wanted: &str) {
        let shown = timeout(WAIT, async {
            while !self.0.0.lock().unwrap().contains(wanted) {
                self.0.1.notified().await;
            }
        });
        if shown.await.is_err() {
            panic!("{wanted:?} is not in {:?}", self.0.0.lock().unwrap());
        }
    }
}

impl TerminalSink for Screen {
    fn output(&self, bytes: Vec<u8>) {
        self.add(&bytes);
    }
    fn state(&self, _: TerminalState) {}
    fn detached(&self, _: Option<mphant_client::Refusal>) {}
}

impl ShellSink for Screen {
    fn output(&self, bytes: &[u8]) -> Vec<u8> {
        self.add(bytes);
        Vec::new()
    }
    fn ended(&self, _: Option<String>) {}
}

struct Statuses(mpsc::UnboundedSender<Status>);

impl Observer for Statuses {
    fn asked(&self, _: Option<mphant_client::WantsIn>) {}
    fn let_back(&self, _: mphant_protocol::Introduced) {}
    fn visible(&self, _: Option<String>) {}
    fn status_changed(&self, status: Status) {
        let _ = self.0.send(status);
    }
    fn machine_changed(&self, _: mphant_client::Machine) {}
    fn notice(&self, _: Notice) {}
    fn session_chat_message(&self, _: String, _: ChatMessage) {}
    fn session_chat_cleared(&self, _: String) {}
    fn notices_seen(&self, _: Vec<u64>) {}
    fn route_changed(&self, _: Route) {}
    fn login_changed(&self, login: Login) {
        panic!("{login:?} is no way over SSH");
    }
    fn device_added(&self, _: mphant_client::DeviceAdded) {}
    fn introduced(&self, _: Vec<mphant_protocol::Introduced>) {}
}

async fn wait_for(
    statuses: &mut mpsc::UnboundedReceiver<Status>,
    wanted: impl Fn(&Status) -> bool,
) {
    timeout(WAIT, async {
        while !wanted(&statuses.recv().await.unwrap()) {}
    })
    .await
    .expect("never seen");
}

#[tokio::test]
async fn a_session_and_a_shell_share_a_connection_and_the_session_outlives_it() {
    let remote = Remote::new("cut");
    let keep_alive = KeepAlive {
        after: Duration::from_millis(700),
        within: Duration::from_secs(4),
    };
    let machine = remote.machine(keep_alive);
    let joined = machine
        .join("phone", DeviceKind::Phone, QUIET)
        .await
        .unwrap();
    let (events, mut statuses) = mpsc::unbounded_channel();
    let client = Client::start_ssh(
        joined.login.clone(),
        machine.clone(),
        None,
        Arc::new(Statuses(events)),
        keep_alive,
    );
    wait_for(&mut statuses, |s| matches!(s, Status::Connected)).await;
    assert_eq!(client.route(), Some(Route::Ssh));
    let before = remote.sshd.connections();

    let viewport = Viewport {
        cols: 80,
        rows: 24,
        dark: true,
    };
    let open = Command::NewSession(NewSession {
        cwd: remote.home.project().to_str().unwrap().into(),
        viewport: Some(viewport),
        ..NewSession::default()
    });
    let ServerMessage::SessionOpened { session, .. } = client.call(open).await.unwrap() else {
        panic!("no session opened");
    };
    let screen = Screen::default();
    let terminal = client.attach(session, Some(viewport), Arc::new(screen.clone()));
    screen.shows("$").await;
    // The hub, started over SSH, passes nothing of that on.
    terminal.write(b"kept=yes; echo ty''ped${SSH_CONNECTION-:here}\r".to_vec());
    screen.shows("typed:here").await;
    let beside = Screen::default();
    let shell = machine
        .shell(80, 24, QUIET)
        .await
        .unwrap()
        .show(beside.clone());
    shell.write(b"echo be''side\r".to_vec());
    beside.shows("beside").await;
    assert_eq!(remote.sshd.connections(), before);

    // First with a word, then without one.
    for (round, broken) in [(1, Sshd::cut as fn(&Sshd)), (2, Sshd::freeze)] {
        broken(&remote.sshd);
        wait_for(&mut statuses, |s| matches!(s, Status::Retrying(_))).await;
        wait_for(&mut statuses, |s| matches!(s, Status::Connected)).await;
        // The shell in it did not notice, and is shown again by itself.
        let said = format!("still-{round}-yes");
        timeout(WAIT, async {
            while !screen.0.0.lock().unwrap().contains(&said) {
                terminal.write(format!("echo still-{round}-$kept\r").into_bytes());
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        })
        .await
        .expect("the terminal did not come back");
        assert_eq!(remote.sshd.connections(), before + round);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_of_the_machine_comes_over_ssh() {
    let remote = Remote::new("page");
    let machine = remote.machine(PATIENT);
    let join = machine.join("phone", DeviceKind::Phone, QUIET);
    let login = join.await.unwrap().login;
    let (events, _statuses) = mpsc::unbounded_channel();
    let observer = Arc::new(Statuses(events));
    let client = Arc::new(Client::start_ssh(login, machine, None, observer, PATIENT));

    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = server.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = server.accept().await.unwrap();
            // One only looks whether somebody is there.
            if stream.read(&mut [0; 1024]).await.is_ok_and(|read| read > 0) {
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\n\r\nhere").await;
            }
        }
    });
    let door = client.page_door(DoorWay::Ports);
    let address = timeout(WAIT, door.address(&port.to_string())).await;
    let address = address.unwrap().unwrap().unwrap();
    // The server itself has the port on this device.
    assert_ne!(address, format!("http://localhost:{port}/"));
    let at = address.trim_start_matches("http://").trim_end_matches('/');
    let mut page = TcpStream::connect(at).await.unwrap();
    page.write_all(b"GET / HTTP/1.1\r\n\r\n").await.unwrap();
    let mut said = String::new();
    let read = timeout(WAIT, page.read_to_string(&mut said)).await;
    read.unwrap().unwrap();
    assert!(said.ends_with("here"), "{said}");
}

/// Notices nothing by itself while a test lasts.
const PATIENT: KeepAlive = KeepAlive {
    after: Duration::from_secs(600),
    within: Duration::from_millis(700),
};

/// What an app tells its device, the client behind `statuses` has to hear.
async fn heeds(device: &Device, remote: &Remote, statuses: &mut mpsc::UnboundedReceiver<Status>) {
    wait_for(statuses, |s| matches!(s, Status::Connected)).await;
    // The connection was made on the network before.
    remote.sshd.freeze();
    device.network_changed();
    wait_for(statuses, |s| matches!(s, Status::Retrying(_))).await;
    wait_for(statuses, |s| matches!(s, Status::Connected)).await;

    device.sleep();
    wait_for(statuses, |s| matches!(s, Status::Retrying(_))).await;
    let before = remote.sshd.connections();
    // Longer than the first attempt after a failure waits.
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(remote.sshd.connections(), before);
    device.wake();
    wait_for(statuses, |s| matches!(s, Status::Connected)).await;
}

#[tokio::test]
async fn a_hub_over_ssh_heeds_the_network_and_the_sleep_of_the_device() {
    let remote = Remote::new("device");
    let machine = remote.machine(PATIENT);
    let joined = machine
        .join("phone", DeviceKind::Phone, QUIET)
        .await
        .unwrap();
    let device = Device::new(DeviceKey::generate());
    let (events, mut statuses) = mpsc::unbounded_channel();
    let _client = Client::start_ssh(
        joined.login,
        machine,
        Some(device.clone()),
        Arc::new(Statuses(events)),
        PATIENT,
    );
    heeds(&device, &remote, &mut statuses).await;
}

#[tokio::test]
async fn a_client_stops_at_a_changed_host_key_and_a_refused_sign_in() {
    let remote = Remote::new("stops");
    let joined = remote
        .machine(KeepAlive::default())
        .join("phone", DeviceKind::Phone, QUIET)
        .await
        .unwrap();
    let mut elsewhere = remote.sshd.target();
    remote.sshd.keygen("other", &["-t", "ed25519"], "");
    let other = remote.home.0.join("sshd/other.pub");
    elsewhere.host_key = Some(std::fs::read_to_string(other).unwrap().parse().unwrap());
    let good = remote.sshd.key();
    for (target, auth, changed) in [
        (elsewhere, good, true),
        (remote.sshd.target(), Auth::password("wrong".into()), false),
    ] {
        let machine = Arc::new(Machine::new(target, auth, KeepAlive::default()));
        let (events, mut statuses) = mpsc::unbounded_channel();
        let _client = Client::start_ssh(
            joined.login.clone(),
            machine,
            None,
            Arc::new(Statuses(events)),
            KeepAlive::default(),
        );
        wait_for(&mut statuses, |status| match status {
            Status::Stopped(mphant_client::Error::Ssh(error)) => {
                assert_eq!(
                    matches!(error, Error::HostKeyChanged { .. }),
                    changed,
                    "{error:?}"
                );
                true
            }
            Status::Retrying(error) => panic!("{error:?} was tried again"),
            _ => false,
        })
        .await;
    }
}

/// Runs `mphd join` as a person would, and reads its line.
fn join(home: &Home, args: &[&str]) -> (bool, serde_json::Value) {
    let tools = format!("{}/bin:/usr/bin:/bin", home.user().display());
    let output = home
        .mphd()
        .env("PATH", tools)
        .env("MPHANT_LISTEN", "127.0.0.1:0")
        .arg("join")
        .args(args)
        .output()
        .unwrap();
    let said = String::from_utf8(output.stdout).unwrap();
    assert_eq!(said.lines().count(), 1, "{said}");
    (
        output.status.success(),
        serde_json::from_str(&said).unwrap(),
    )
}

#[test]
fn a_hub_that_is_installed_as_a_service_is_started_as_that() {
    for (manager, file, wanted) in [
        (
            "launchctl",
            "Library/LaunchAgents/dev.miniphant.hub.plist",
            "bootstrap gui/",
        ),
        (
            "systemctl",
            ".config/systemd/user/mphd.service",
            "--user start mphd.service",
        ),
    ] {
        let home = Home::new(&format!("ssh-{manager}"));
        let file = home.user().join(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "").unwrap();
        // Stands in for the manager: it notes what it is asked, knows of no
        // loaded job, and starts the hub.
        let stand_in = home.user().join("bin").join(manager);
        let script = format!(
            "#!/bin/sh\necho \"$@\" >> \"$HOME/asked\"\n\
             if [ \"$1\" = kickstart ]; then exit 113; fi\n\
             \"{}\" >/dev/null 2>&1 &\necho $! > \"$HOME/pid\"\n",
            env!("CARGO_BIN_EXE_mphd")
        );
        program::write(&stand_in, script);

        let (done, answer) = join(&home, &["--name", "phone"]);
        let asked = std::fs::read_to_string(home.user().join("asked"));
        let started = std::fs::read_to_string(home.user().join("pid"))
            .unwrap_or_else(|_| panic!("{manager} did not start it: {asked:?}"));
        let _ = Program::new("/bin/kill").arg(started.trim()).status();
        assert!(done, "{answer}");
        let asked = asked.unwrap();
        assert!(asked.contains(wanted), "{asked}");
        assert!(!home.0.join("hub.log").exists(), "another hub was started");
    }
}

#[tokio::test]
async fn join_answers_with_one_line_of_json_whatever_happens() {
    let home = Home::new("ssh-line");
    for (args, said) in [
        (&[][..], "--name"),
        (&["--name"], "--name"),
        (&["--name", "-x"], "cannot be empty or start"),
        (&["--name", "phone", "--loud"], "`--loud`"),
        (&["--name", "phone", "--kind", "car"], "--kind is"),
    ] {
        let (done, answer) = join(&home, args);
        assert!(!done);
        assert!(
            answer["problem"].as_str().unwrap().contains(said),
            "{answer}"
        );
    }

    let hub = Hub::start(&home).await;
    let (done, answer) = join(&home, &["--name", "phone", "--read-only"]);
    assert!(done, "{answer}");
    assert_eq!(answer["protocol"], PROTOCOL_VERSION);
    let login: Login = answer["login"].as_str().unwrap().parse().unwrap();
    assert_eq!(login.reach, Reach::Local(hub.addr.parse().unwrap()));
    let phone = Connection::open(&login, None).await.unwrap();
    assert!(!phone.control());
}
