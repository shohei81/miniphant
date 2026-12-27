//! Computers over the system's own `ssh`, with a configuration of the test's
//! own: nothing of the user's `~/.ssh` is read.

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command as Program, Stdio};
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;

use mphant_client::hosts::{Host, HostError};
use mphant_client::{Client, Connection, Device, DeviceKey, Error, KeepAlive, Route, Status, Step};
use tokio::sync::mpsc;

use crate::common::{Home, Hub};
use crate::sshd::Sshd;
use crate::{PATIENT, QUIET, Remote, Statuses, claim_another, heeds, install, wait_for};

const PASSPHRASE: &str = "open sesame";

/// A computer that knows the machine as `box`.
struct Computer {
    dir: PathBuf,
    /// Short, as a socket's path has to be.
    sockets: PathBuf,
}

impl Computer {
    /// With a key the machine lets in, locked with `passphrase`.
    fn new(remote: &Remote, passphrase: &str) -> Self {
        let dir = remote.home.0.join("computer");
        std::fs::create_dir_all(&dir).unwrap();
        let id = remote.sshd.addr.port();
        let sockets = PathBuf::from(format!("/tmp/mph-test-{}-{id}", std::process::id()));
        let key = remote.sshd.keygen("id", &["-t", "ed25519"], passphrase);
        remote
            .sshd
            .allow(&mphant_client::ssh::public_key(key).unwrap());
        let computer = Self { dir, sockets };
        computer.know(remote, &remote.sshd.host_key.to_string());
        computer.configure(remote, "");
        computer
    }

    fn configure(&self, remote: &Remote, options: &str) {
        let target = remote.sshd.target();
        let config = format!(
            "Host box\n  HostName 127.0.0.1\n  Port {}\n  User {}\n  IdentityFile {}\n\
             {options}\nHost *\n  IdentitiesOnly yes\n  IdentityAgent none\n\
             GlobalKnownHostsFile /dev/null\n  UserKnownHostsFile {}\n",
            target.port,
            target.user,
            remote.home.0.join("sshd/id").display(),
            self.dir.join("known").display(),
        );
        std::fs::write(self.dir.join("config"), config).unwrap();
    }

    /// `ssh` knows the machine by `key`.
    fn know(&self, remote: &Remote, key: &str) {
        let line = format!("[127.0.0.1]:{} {key}\n", remote.sshd.addr.port());
        std::fs::write(self.dir.join("known"), line).unwrap();
    }

    fn host(&self) -> Host {
        Host::with("box", Some(&self.dir.join("config")), &self.sockets).unwrap()
    }

    /// Runs a command as in a terminal window where a person answers.
    fn in_terminal(&self, command: &[String], answer: &str) {
        let person = self.dir.join("person");
        std::fs::write(&person, format!("#!/bin/sh\necho '{answer}'\n")).unwrap();
        std::fs::set_permissions(&person, std::fs::Permissions::from_mode(0o755)).unwrap();
        let ran = Program::new(&command[0])
            .args(&command[1..])
            .env("SSH_ASKPASS", person)
            .env("SSH_ASKPASS_REQUIRE", "force")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert!(ran.success(), "{command:?}");
    }
}

impl Drop for Computer {
    fn drop(&mut self) {
        // The connections left behind.
        let _ = Program::new("pkill")
            .arg("-f")
            .arg(self.sockets.as_os_str())
            .status();
        let _ = std::fs::remove_dir_all(&self.sockets);
    }
}

fn needs_person(error: HostError) -> Vec<String> {
    match error {
        HostError::NeedsPerson { command } => command,
        other => panic!("{other:?}"),
    }
}

const KEEP_ALIVE: KeepAlive = KeepAlive {
    after: Duration::from_millis(700),
    within: Duration::from_millis(700),
};

#[tokio::test]
async fn a_host_that_asks_nothing_is_added_at_once_and_comes_back() {
    let remote = Remote::new("host");
    let computer = Computer::new(&remote, "");
    // Neither what the user has for their own work is in the way.
    computer.configure(
        &remote,
        "  RemoteCommand sleep 60\n  RequestTTY yes\n  LocalForward 1 localhost:1\n  \
         ControlMaster auto\n  ControlPath /tmp/mph-test-none-%C\n  ControlPersist yes",
    );
    let host = Arc::new(computer.host());
    let steps = Mutex::new(Vec::new());
    let joined = host
        .join("laptop", &|step| steps.lock().unwrap().push(step))
        .await
        .unwrap();
    assert_eq!(*steps.lock().unwrap(), [Step::Connecting, Step::Joining]);

    let (events, mut statuses) = mpsc::unbounded_channel();
    let observer = Arc::new(Statuses(events));
    let client = Client::start_host(joined.login, host, None, observer, KEEP_ALIVE);
    wait_for(&mut statuses, |s| matches!(s, Status::Connected)).await;
    assert_eq!(client.route(), Some(Route::Ssh));
    for broken in [Sshd::cut as fn(&Sshd), Sshd::freeze] {
        broken(&remote.sshd);
        wait_for(&mut statuses, |s| matches!(s, Status::Retrying(_))).await;
        wait_for(&mut statuses, |s| matches!(s, Status::Connected)).await;
    }
}

#[tokio::test]
async fn a_host_heeds_the_network_and_the_sleep_of_the_device() {
    let remote = Remote::new("host-device");
    let computer = Computer::new(&remote, "");
    let host = Arc::new(computer.host());
    let joined = host.join("laptop", QUIET).await.unwrap();
    let device = Device::new(DeviceKey::generate());
    let (events, mut statuses) = mpsc::unbounded_channel();
    let observer = Arc::new(Statuses(events));
    let _client = Client::start_host(joined.login, host, Some(device.clone()), observer, PATIENT);
    heeds(&device, &remote, &mut statuses).await;
}

#[tokio::test]
async fn a_person_signs_in_once_in_a_terminal_for_all_that_follows() {
    let remote = Remote::new("person");
    let computer = Computer::new(&remote, PASSPHRASE);
    let host = Arc::new(computer.host());
    let command = needs_person(host.join("laptop", QUIET).await.unwrap_err());
    computer.in_terminal(&command, PASSPHRASE);
    let before = remote.sshd.connections();
    let joined = host.join("laptop", QUIET).await.unwrap();

    let (events, mut statuses) = mpsc::unbounded_channel();
    let observer = Arc::new(Statuses(events));
    let device = Device::new(DeviceKey::generate());
    let laptop = Some(device.clone());
    let client = Client::start_host(joined.login, host, laptop, observer, KEEP_ALIVE);
    wait_for(&mut statuses, |s| matches!(s, Status::Connected)).await;
    assert_eq!(remote.sshd.connections(), before);

    // Without that connection it takes a person again, and nothing is tried
    // behind their back.
    remote.sshd.cut();
    wait_for(&mut statuses, |s| {
        matches!(
            s,
            Status::Retrying(Error::Host(HostError::NeedsPerson { .. }))
        )
    })
    .await;
    let tried = remote.sshd.connections();
    device.network_changed();
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(remote.sshd.connections(), tried);
    computer.in_terminal(&command, PASSPHRASE);
    client.reconnect();
    wait_for(&mut statuses, |s| matches!(s, Status::Connected)).await;
}

#[tokio::test]
async fn an_unknown_host_key_is_for_a_person_and_a_changed_one_for_nobody() {
    let remote = Remote::new("hostkey");
    let computer = Computer::new(&remote, "");
    std::fs::write(computer.dir.join("known"), "").unwrap();
    let host = computer.host();
    let command = needs_person(host.join("laptop", QUIET).await.unwrap_err());
    assert!(!remote.sshd.log().contains("Accepted"));
    computer.in_terminal(&command, "yes");
    host.join("laptop", QUIET).await.unwrap();

    remote.sshd.cut();
    let other = mphant_client::ssh::generate_key("").to_string();
    computer.know(&remote, &mphant_client::ssh::public_key(other).unwrap());
    // Our socket may be there for a moment longer.
    std::fs::remove_dir_all(&computer.sockets).unwrap();
    let changed = host.join("laptop", QUIET).await;
    assert_eq!(changed.unwrap_err(), HostError::HostKeyChanged);
}

#[tokio::test]
async fn what_is_wrong_on_the_machine_has_its_name_on_either_connection() {
    let remote = Remote::with("wrong", "");
    let computer = Computer::new(&remote, "");
    let host = computer.host();
    let joined = host.join("laptop", QUIET).await.unwrap();
    remote.stop_hub();
    std::fs::remove_file(&remote.mphd).unwrap();
    for shared in [false, true] {
        let stopped = Connection::connect_host(&host, &joined.login).await;
        assert!(
            matches!(stopped, Err(Error::Host(HostError::HubStopped))),
            "shared: {shared}, {:?}",
            stopped.err()
        );
        let missing = host.join("laptop", QUIET).await;
        let Err(HostError::NoHub { install }) = missing else {
            panic!("{missing:?}");
        };
        assert!(install.last().unwrap().contains("install.sh"));
        if !shared {
            // The same command as for a person, but for what it runs there.
            let mut command = install;
            *command.last_mut().unwrap() = "true".into();
            computer.in_terminal(&command, "");
        }
    }
    std::fs::write(&remote.mphd, "").unwrap();
    remote.replace_mphd("#!/bin/sh\necho 'usage: mphd [command]' >&2\nexit 2\n");
    let old = host.join("laptop", QUIET).await;
    assert_eq!(old.unwrap_err(), HostError::HubTooOld);
    std::fs::remove_file(&remote.mphd).unwrap();
    install(&remote.mphd);
    host.join("laptop", QUIET).await.unwrap();
}

#[tokio::test]
async fn a_server_that_forwards_nothing_is_named_on_either_connection() {
    let remote = Remote::with("hostforward", "AllowTcpForwarding no");
    let computer = Computer::new(&remote, "");
    std::fs::write(computer.dir.join("known"), "").unwrap();
    let host = computer.host();
    let command = needs_person(host.join("laptop", QUIET).await.unwrap_err());
    computer.know(&remote, &remote.sshd.host_key.to_string());
    for shared in [false, true] {
        if shared {
            computer.in_terminal(&command, "");
        }
        let joined = host.join("laptop", QUIET).await;
        assert_eq!(
            joined.unwrap_err(),
            HostError::ForwardingOff,
            "shared: {shared}"
        );
    }
}

#[tokio::test]
async fn a_machine_that_claims_to_be_another_gives_a_computer_no_login() {
    let remote = Remote::new("hostclaims");
    let computer = Computer::new(&remote, "");
    let other = Home::new("ssh-hostclaimed");
    let hub = Hub::start(&other).await;
    claim_another(&remote, &hub);
    let joined = computer.host().join("laptop", QUIET).await;
    assert!(matches!(joined, Err(HostError::Failed(_))), "{joined:?}");
}

#[tokio::test]
async fn a_connection_in_a_folder_others_can_reach_is_left_alone() {
    let remote = Remote::new("folder");
    let computer = Computer::new(&remote, PASSPHRASE);
    let host = computer.host();
    let command = needs_person(host.join("laptop", QUIET).await.unwrap_err());
    computer.in_terminal(&command, PASSPHRASE);
    host.join("laptop", QUIET).await.unwrap();

    // The connection works, but may be anybody's now.
    let open = |mode| {
        std::fs::set_permissions(&computer.sockets, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    for mode in [0o755, 0o770, 0o701] {
        open(mode);
        needs_person(host.join("laptop", QUIET).await.unwrap_err());
    }
    open(0o700);
    let link = computer.dir.join("link");
    std::os::unix::fs::symlink(&computer.sockets, &link).unwrap();
    let through = Host::with("box", Some(&computer.dir.join("config")), &link).unwrap();
    needs_person(through.join("laptop", QUIET).await.unwrap_err());
    host.join("laptop", QUIET).await.unwrap();
}

#[tokio::test]
async fn a_machine_nobody_answers_at_is_unreachable_in_sshs_own_words() {
    let remote = Remote::new("hostgone");
    let computer = Computer::new(&remote, "");
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = free.local_addr().unwrap().port();
    drop(free);
    let config = computer.dir.join("config");
    let text = std::fs::read_to_string(&config).unwrap();
    std::fs::write(&config, format!("Port {port}\n{text}")).unwrap();
    let Err(HostError::Unreachable(why)) = computer.host().join("laptop", QUIET).await else {
        panic!("reached");
    };
    assert!(why.contains("Connection refused"), "{why}");
}
