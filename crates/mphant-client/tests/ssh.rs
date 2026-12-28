//! Signing in to a real `sshd`, and shells there.
#![cfg(feature = "ssh")]

#[path = "common/program.rs"]
mod program;
#[path = "common/sshd.rs"]
mod sshd;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mphant_client::ssh::{
    Auth, Error, HostKey, KeyError, Machine, Shell, ShellSink, Target, public_key,
};
use mphant_client::{KeepAlive, Step};
use russh::server::{self, Response};
use russh::{Channel, ChannelId, MethodKind, MethodSet};
use sshd::Sshd;
use tokio::sync::{Notify, mpsc};
use tokio::time::{Instant, timeout};

const WAIT: Duration = Duration::from_secs(30);
const QUIET: &(dyn Fn(Step) + Send + Sync) = &|_| {};

struct Test {
    sshd: Sshd,
    /// Gone with `sshd`.
    dir: PathBuf,
}

impl Test {
    fn new(name: &str) -> Self {
        Self::with(name, "")
    }

    fn with(name: &str, options: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("mphant-ssh-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let home = dir.join("home");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join(".bash_profile"), "PS1='$ '\necho hello\n").unwrap();
        let sshd = Sshd::start(&dir, &home, &[], options);
        Self { sshd, dir }
    }
}

fn machine(target: Target, auth: Auth) -> Machine {
    Machine::new(target, auth, KeepAlive::default())
}

/// Whether the machine lets `auth` in and opens a terminal for it.
async fn sign_in(target: Target, auth: Auth) -> Result<(), Error> {
    machine(target, auth).shell(80, 24, QUIET).await.map(drop)
}

#[tokio::test]
async fn an_unknown_host_key_is_shown_and_accepted_only_by_the_apps_word() {
    let test = Test::new("unknown");
    let auth = test.sshd.key();
    let mut target = test.sshd.target();
    target.host_key = None;
    let Err(Error::HostKeyUnknown(shown)) = sign_in(target.clone(), auth.clone()).await else {
        panic!("a key nobody vouched for was not asked about");
    };
    assert_eq!(shown, test.sshd.host_key);
    // As `ssh-keygen -l` shows it, for the user to compare.
    let listed = std::process::Command::new("ssh-keygen")
        .arg("-lf")
        .arg(test.dir.join("host.pub"))
        .output()
        .unwrap();
    let listed = String::from_utf8(listed.stdout).unwrap();
    assert!(listed.contains(&shown.fingerprint()), "{listed}");

    // Kept by the app as text.
    target.host_key = Some(shown.to_string().parse().unwrap());
    sign_in(target, auth).await.unwrap();
}

#[tokio::test]
async fn a_changed_host_key_is_refused_before_anything_is_sent() {
    let test = Test::new("changed");
    test.sshd.keygen("other", &["-t", "ed25519"], "");
    let other = std::fs::read_to_string(test.dir.join("other.pub")).unwrap();
    let other: HostKey = other.parse().unwrap();
    let mut target = test.sshd.target();
    target.host_key = Some(other.clone());

    let refused = sign_in(target, Auth::password("a secret".into())).await;
    let (trusted, shown) = (other, test.sshd.host_key.clone());
    assert_eq!(refused, Err(Error::HostKeyChanged { trusted, shown }));
    let log = test.sshd.log();
    assert!(!log.contains("Failed password"), "{log}");
}

#[tokio::test]
async fn a_machine_with_several_keys_is_known_by_the_one_it_had() {
    // The other key would be the first choice of a client that knows none.
    let test = Test::new("several");
    test.sshd.keygen("rsa", &["-t", "rsa", "-b", "2048"], "");
    let config = test.dir.join("config");
    let known = std::fs::read_to_string(&config).unwrap();
    let both = format!("HostKey {}/rsa\n{known}", test.dir.display());
    std::fs::write(config, both).unwrap();
    let rsa = std::fs::read_to_string(test.dir.join("rsa.pub")).unwrap();
    let mut target = test.sshd.target();
    target.host_key = Some(rsa.parse().unwrap());
    sign_in(target, test.sshd.key()).await.unwrap();
}

#[tokio::test]
async fn keys_as_people_have_them_let_the_device_in() {
    let test = Test::new("keys");
    for (name, options, passphrase) in [
        ("ed25519", &["-t", "ed25519"][..], ""),
        ("locked", &["-t", "ed25519"], "open sesame"),
        ("rsa", &["-t", "rsa", "-b", "2048"], "open sesame"),
        // As cloud providers hand them out.
        ("pem", &["-t", "rsa", "-b", "2048", "-m", "PEM"], ""),
        ("pkcs8", &["-t", "rsa", "-b", "2048", "-m", "PKCS8"], ""),
    ] {
        let text = test.sshd.keygen(name, options, passphrase);
        let written = std::fs::read_to_string(test.dir.join(format!("{name}.pub"))).unwrap();
        let line = public_key(text.clone()).unwrap();
        let blob = |line: &str| line.split(' ').nth(1).unwrap().to_owned();
        assert_eq!(blob(&line), blob(&written), "{name}");
        test.sshd.allow(&line);

        let passphrase = Some(passphrase.to_owned()).filter(|p| !p.is_empty());
        if passphrase.is_some() {
            let locked = Auth::key(text.clone(), None).unwrap_err();
            assert_eq!(locked, KeyError::Locked, "{name}");
            let wrong = Auth::key(text.clone(), Some("open".into())).unwrap_err();
            assert_eq!(wrong, KeyError::WrongPassphrase, "{name}");
        }
        let auth = Auth::key(text, passphrase).unwrap();
        let signed_in = sign_in(test.sshd.target(), auth).await;
        assert_eq!(signed_in, Ok(()), "{name}");
    }
    for passphrase in ["", "open sesame"] {
        let ecdsa = test.sshd.keygen("ecdsa", &["-t", "ecdsa"], passphrase);
        let auth = Auth::key(ecdsa, Some(passphrase.into()));
        assert_eq!(auth.unwrap_err(), KeyError::Unsupported);
    }
}

#[tokio::test]
async fn a_wrong_password_and_an_unknown_key_are_refused_with_what_would_do() {
    let test = Test::new("refused");
    let stranger = Auth::key(mphant_client::ssh::generate_key("x").to_string(), None).unwrap();
    for auth in [Auth::password("wrong".into()), stranger] {
        let Err(Error::Refused { methods }) = sign_in(test.sshd.target(), auth.clone()).await
        else {
            panic!("{auth:?} was let in");
        };
        assert_eq!(methods, ["publickey", "password"], "{auth:?}");
    }

    // A server that hangs up at the first mistake refuses too: it is no
    // network to try again.
    let strict = Test::with("strict", "MaxAuthTries 1");
    let refused = sign_in(strict.sshd.target(), Auth::password("wrong".into())).await;
    assert!(matches!(refused, Err(Error::Refused { .. })), "{refused:?}");
}

#[tokio::test]
async fn a_machine_that_does_not_answer_is_unreachable() {
    let test = Test::new("nobody");
    let mut target = test.sshd.target();
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    target.port = free.local_addr().unwrap().port();
    drop(free);
    let failed = sign_in(target, test.sshd.key()).await;
    assert!(matches!(failed, Err(Error::Unreachable(_))), "{failed:?}");
}

#[tokio::test]
async fn a_password_puts_the_devices_key_there() {
    // The part of it the tests cannot do is the password; the key that is let
    // in already stands for it.
    let test = Test::new("install");
    let first = test.sshd.key();
    let key = mphant_client::ssh::generate_key("Shohei's phone").to_string();
    let line = public_key(key.clone()).unwrap();
    let auth = Auth::key(key, None).unwrap();
    let refused = sign_in(test.sshd.target(), auth.clone()).await;
    assert!(matches!(refused, Err(Error::Refused { .. })), "{refused:?}");
    machine(test.sshd.target(), first)
        .authorize(&line, QUIET)
        .await
        .unwrap();
    sign_in(test.sshd.target(), auth).await.unwrap();
}

/// What a shell shows, as plain bytes.
#[derive(Default, Clone)]
struct Screen(Arc<Shown>);

#[derive(Default)]
struct Shown {
    text: Mutex<String>,
    ended: Mutex<Option<Option<String>>>,
    changed: Notify,
}

impl ShellSink for Screen {
    fn output(&self, bytes: &[u8]) -> Vec<u8> {
        let mut text = self.0.text.lock().unwrap();
        text.push_str(&String::from_utf8_lossy(bytes));
        self.0.changed.notify_one();
        // As a terminal answers where its cursor is.
        if bytes.ends_with(b"\x1b[6n") {
            b"\x1b[1;1R".to_vec()
        } else {
            Vec::new()
        }
    }

    fn ended(&self, reason: Option<String>) {
        *self.0.ended.lock().unwrap() = Some(reason);
        self.0.changed.notify_one();
    }
}

impl Screen {
    async fn shows(&self, wanted: &str) {
        let shown = timeout(WAIT, async {
            while !self.0.text.lock().unwrap().contains(wanted) {
                self.0.changed.notified().await;
            }
        });
        if shown.await.is_err() {
            panic!("{wanted:?} is not in {:?}", self.0.text.lock().unwrap());
        }
    }

    async fn ends(&self) -> Option<String> {
        timeout(WAIT, async {
            loop {
                if let Some(reason) = self.0.ended.lock().unwrap().clone() {
                    return reason;
                }
                self.0.changed.notified().await;
            }
        })
        .await
        .expect("the shell never ended")
    }
}

async fn shell(machine: &Machine) -> (Shell, Screen) {
    let screen = Screen::default();
    let opened = machine.shell(80, 24, QUIET).await.unwrap();
    (opened.show(screen.clone()), screen)
}

#[tokio::test]
async fn a_shell_is_the_users_own_in_a_terminal_of_the_right_size() {
    let test = Test::new("shell");
    let machine = machine(test.sshd.target(), test.sshd.key());
    let (shell, screen) = shell(&machine).await;
    // Its start-up files were read.
    screen.shows("hello").await;
    shell.write(b"stty size; echo $TERM $COLORTERM $HOME\r".to_vec());
    screen.shows("24 80").await;
    let environment = format!("xterm-256color truecolor {}", test.sshd.home.display());
    screen.shows(&environment).await;
    shell.resize(100, 30);
    shell.write(b"stty size\r".to_vec());
    screen.shows("30 100").await;
    // What a program asks of the terminal is answered.
    shell.write(b"printf '\\033[6n'; read -rsd R place; echo \"got ${place#?}\"\r".to_vec());
    screen.shows("got [1;1").await;
    shell.write("echo 日本語 | wc -m | tr -d ' ' | sed s/^/n/\r".into());
    screen.shows("n4").await;
    shell.write(b"exit\r".to_vec());
    assert_eq!(screen.ends().await, None);
}

#[tokio::test]
async fn a_flood_does_not_keep_a_key_from_the_shell() {
    let test = Test::new("flood");
    let machine = machine(test.sshd.target(), test.sshd.key());
    let (shell, screen) = shell(&machine).await;
    shell.write(b"yes flooding\r".to_vec());
    screen.shows("flooding\r\nflooding").await;
    shell.write(vec![3]);
    shell.write(b"echo st''opped\r".to_vec());
    screen.shows("stopped").await;
}

/// A screen that takes longer to draw than the machine to print.
struct Slow(Screen);

impl ShellSink for Slow {
    fn output(&self, bytes: &[u8]) -> Vec<u8> {
        std::thread::sleep(Duration::from_millis(100));
        // The end is enough to see what a flood came to.
        self.0.output(&bytes[bytes.len().saturating_sub(4096)..])
    }

    fn ended(&self, reason: Option<String>) {
        self.0.ended(reason);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_flood_the_screen_cannot_keep_up_with_is_stopped_by_a_key() {
    let test = Test::new("slow");
    let machine = machine(test.sshd.target(), test.sshd.key());
    let screen = Screen::default();
    let opened = machine.shell(80, 24, QUIET).await.unwrap();
    let shell = opened.show(Slow(screen.clone()));
    shell.write(b"yes flooding\r".to_vec());
    screen.shows("flooding\r\nflooding").await;
    shell.write(vec![3]);
    shell.write(b"echo st''opped\r".to_vec());
    screen.shows("stopped").await;
}

/// A screen that takes nothing until it is let.
struct Held {
    reached: Arc<Notify>,
    until: Mutex<std::sync::mpsc::Receiver<()>>,
    gave_up: Arc<AtomicBool>,
}

impl ShellSink for Held {
    fn output(&self, _: &[u8]) -> Vec<u8> {
        self.reached.notify_one();
        let waited = self.until.lock().unwrap().recv_timeout(WAIT / 3);
        if waited == Err(RecvTimeoutError::Timeout) {
            self.gave_up.store(true, SeqCst);
        }
        Vec::new()
    }

    fn ended(&self, _: Option<String>) {}
}

#[tokio::test]
async fn a_screen_that_is_busy_keeps_nobody_else_waiting() {
    let test = Test::new("busy");
    let machine = machine(test.sshd.target(), test.sshd.key());
    let (reached, gave_up) = (Arc::new(Notify::new()), Arc::new(AtomicBool::new(false)));
    let (let_go, until) = std::sync::mpsc::channel();
    let opened = machine.shell(80, 24, QUIET).await.unwrap();
    let _busy = opened.show(Held {
        reached: reached.clone(),
        until: Mutex::new(until),
        gave_up: gave_up.clone(),
    });
    reached.notified().await;
    let (_other, screen) = shell(&machine).await;
    screen.shows("hello").await;
    assert!(!gave_up.load(SeqCst), "the other waited for it");
    drop(let_go);
}

#[tokio::test]
async fn a_shell_that_reads_nothing_ends_when_it_is_let_go_of() {
    let test = Test::new("stuck");
    let machine = machine(test.sshd.target(), test.sshd.key());
    let (shell, screen) = shell(&machine).await;
    shell.write(b"stty raw -echo; echo dea''f; exec sleep 600\r".to_vec());
    screen.shows("deaf").await;
    // More than the machine takes before a program reads it.
    shell.write(vec![b'x'; 8 << 20]);
    drop(shell);
    until(|| test.sshd.open() == 0).await;
    assert!(screen.0.ended.lock().unwrap().is_none());
}

#[tokio::test]
async fn a_shell_that_is_let_go_of_ends_and_the_connection_with_the_last() {
    let test = Test::new("letgo");
    let machine = machine(test.sshd.target(), test.sshd.key());
    let (first, screen) = shell(&machine).await;
    screen.shows("hello").await;
    let (second, screen) = shell(&machine).await;
    assert_eq!(test.sshd.connections(), 1);
    drop(first);
    // Said once the shell's process has ended.
    until(|| test.sshd.log().contains("Close session")).await;
    // The other goes on.
    second.write(b"echo he''re\r".to_vec());
    screen.shows("here").await;
    assert_eq!(test.sshd.open(), 1);
    drop(second);
    // Not by the log: how it words the end depends on what was on its way.
    until(|| test.sshd.open() == 0).await;
    // And another connection is made when it is needed again.
    let (_third, screen) = shell(&machine).await;
    screen.shows("hello").await;
    assert_eq!(test.sshd.connections(), 2);
}

async fn until(done: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !done() {
        assert!(Instant::now() < deadline, "it never happened");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn a_shell_hears_that_its_connection_is_gone() {
    let test = Test::new("lost");
    let keep_alive = KeepAlive {
        after: Duration::from_millis(500),
        within: Duration::from_secs(4),
    };
    let machine = Machine::new(test.sshd.target(), test.sshd.key(), keep_alive);
    let (_shell, screen) = shell(&machine).await;
    screen.shows("hello").await;
    // Quiet is not gone.
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(screen.0.ended.lock().unwrap().is_none());
    test.sshd.cut();
    assert!(screen.ends().await.is_some());

    // Without a word, as when a network forgets it.
    let (_shell, screen) = shell(&machine).await;
    screen.shows("hello").await;
    test.sshd.freeze();
    let frozen = Instant::now();
    assert!(screen.ends().await.is_some());
    assert!(
        frozen.elapsed() < keep_alive.within * 4,
        "{:?}",
        frozen.elapsed()
    );
}

/// The password at which the server hangs up, as it does at every key.
const HANGS_UP: &str = "not for this user";

/// A server that takes a password only by asking for it, as macOS and many
/// Linux systems do. An `sshd` without root cannot check a real one.
#[derive(Clone)]
struct Asking {
    /// How many more shells it starts; it says nothing about those after.
    shells: Arc<AtomicUsize>,
    /// The channels closed on it.
    closed: mpsc::UnboundedSender<ChannelId>,
}

impl server::Handler for Asking {
    type Error = russh::Error;

    async fn auth_password(&mut self, _: &str, _: &str) -> Result<server::Auth, Self::Error> {
        Ok(server::Auth::Reject {
            proceed_with_methods: Some(MethodSet::from(&[MethodKind::KeyboardInteractive][..])),
            partial_success: false,
        })
    }

    async fn auth_publickey(
        &mut self,
        _: &str,
        _: server::VerifiedPublicKey<'_>,
    ) -> Result<server::Auth, Self::Error> {
        Err(russh::Error::Disconnect)
    }

    async fn auth_publickey_offered(
        &mut self,
        _: &str,
        _: server::PublicKeyOffer<'_>,
    ) -> Result<server::Auth, Self::Error> {
        Err(russh::Error::Disconnect)
    }

    async fn auth_keyboard_interactive<'a>(
        &'a mut self,
        user: &str,
        _: &str,
        response: Option<Response<'a>>,
    ) -> Result<server::Auth, Self::Error> {
        let Some(mut response) = response else {
            return Ok(server::Auth::Partial {
                name: "".into(),
                instructions: "".into(),
                prompts: vec![("Password: ".into(), false)].into(),
            });
        };
        let answer = response.next().unwrap_or_default();
        if answer == HANGS_UP.as_bytes() {
            return Err(russh::Error::Disconnect);
        }
        let right = answer == b"right"[..];
        Ok(if right && user == "shohei" {
            server::Auth::Accept
        } else {
            server::Auth::reject()
        })
    }

    async fn channel_open_session(
        &mut self,
        _: Channel<server::Msg>,
        reply: server::ChannelOpenHandle,
        _: &mut server::Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }

    async fn shell_request(
        &mut self,
        channel: ChannelId,
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        let left = |shells: usize| shells.checked_sub(1);
        match self.shells.try_update(SeqCst, SeqCst, left) {
            Ok(_) => session.channel_success(channel),
            Err(_) => Ok(()),
        }
    }

    async fn channel_close(
        &mut self,
        channel: ChannelId,
        _: &mut server::Session,
    ) -> Result<(), Self::Error> {
        let _ = self.closed.send(channel);
        Ok(())
    }

    async fn pty_request(
        &mut self,
        channel: ChannelId,
        _: &str,
        _: u32,
        _: u32,
        _: u32,
        _: u32,
        _: &[(russh::Pty, u32)],
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        session.channel_success(channel)
    }
}

/// Where to sign in to a server that asks, starts this many shells, and says
/// which channels are closed.
async fn asking(shells: usize) -> (Target, mpsc::UnboundedReceiver<ChannelId>) {
    let (closed, closes) = mpsc::unbounded_channel();
    let handler = Asking {
        shells: Arc::new(AtomicUsize::new(shells)),
        closed,
    };
    let key = mphant_client::ssh::generate_key("host");
    let key = russh::keys::PrivateKey::from_openssh(key.as_str()).unwrap();
    let host_key = HostKey::from(key.public_key().clone());
    let mut config = server::Config::default();
    config.auth_rejection_time = Duration::ZERO;
    config.keys = vec![key];
    let config = Arc::new(config);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let (config, handler) = (config.clone(), handler.clone());
            tokio::spawn(async move {
                if let Ok(session) = server::run_stream(config, stream, handler).await {
                    let _ = session.await;
                }
            });
        }
    });
    let target = Target {
        host: "127.0.0.1".into(),
        port,
        user: "shohei".into(),
        host_key: Some(host_key),
    };
    (target, closes)
}

#[tokio::test]
async fn a_password_is_given_to_a_server_that_asks_for_it() {
    let (target, _closes) = asking(1).await;
    sign_in(target.clone(), Auth::password("right".into()))
        .await
        .unwrap();
    let refused = sign_in(target, Auth::password("wrong".into())).await;
    assert!(matches!(refused, Err(Error::Refused { .. })), "{refused:?}");
}

/// As a Mac does whose *Remote Login* is for other users: it is no network to
/// look at.
#[tokio::test]
async fn a_machine_that_hangs_up_at_the_sign_in_is_told_from_one_out_of_reach() {
    let (target, _closes) = asking(1).await;
    let key = mphant_client::ssh::generate_key("phone").to_string();
    let auth = Auth::key(key.clone(), None).unwrap();
    for auth in [Auth::password(HANGS_UP.into()), auth] {
        let ended = sign_in(target.clone(), auth).await;
        assert_eq!(ended, Err(Error::HungUp));
    }

    // A computer hears it from its own `ssh`.
    #[cfg(all(unix, feature = "openssh"))]
    {
        use mphant_client::hosts::{Host, HostError};
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("mphant-ssh-hangs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let id = dir.join("id");
        std::fs::write(&id, key).unwrap();
        std::fs::set_permissions(&id, std::fs::Permissions::from_mode(0o600)).unwrap();
        let config = format!(
            "Host box\n  HostName 127.0.0.1\n  Port {}\n  User shohei\n  IdentityFile {}\n  \
             IdentitiesOnly yes\n  IdentityAgent none\n  StrictHostKeyChecking no\n  \
             GlobalKnownHostsFile /dev/null\n  UserKnownHostsFile /dev/null\n",
            target.port,
            id.display(),
        );
        std::fs::write(dir.join("config"), config).unwrap();
        let host = Host::with("box", Some(&dir.join("config")), &dir.join("sockets")).unwrap();
        let ended = host.join("laptop", QUIET).await;
        assert!(matches!(ended, Err(HostError::HungUp)), "{ended:?}");
        std::fs::remove_dir_all(dir).unwrap();
    }
}

#[tokio::test]
async fn a_shell_nobody_answers_for_is_given_up_and_the_connection_goes_on() {
    let (target, mut closes) = asking(1).await;
    let machine = machine(target, Auth::password("right".into()));
    let (_first, screen) = shell(&machine).await;
    // The connection itself is well: only the shell hears nothing.
    let second = timeout(WAIT, machine.shell(80, 24, QUIET))
        .await
        .expect("it waits for ever");
    let Err(Error::Unreachable(_)) = second.map(drop) else {
        panic!("a shell that never started was opened");
    };
    // One that starts late is not left running there.
    timeout(WAIT, closes.recv())
        .await
        .expect("it was left open")
        .unwrap();
    assert!(screen.0.ended.lock().unwrap().is_none());
}
