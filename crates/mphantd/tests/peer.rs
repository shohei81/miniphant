//! Devices on other machines: the real hub and the real connections to it. All
//! of it stays on this machine.

mod common;
#[path = "../../mphant/tests/common/pty.rs"]
#[allow(dead_code)]
mod pty;

use std::io::{BufRead, BufReader, Read};
use std::net::Ipv6Addr;
use std::process::{Command as Program, Stdio};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use mphant_client::check::{Checked, Hint};
use mphant_client::replies::Invited;
use mphant_client::{
    Client, Connection, Device, DeviceAdded, DeviceKey, Enrolled, Error, Machine, Notice, Observer,
    Route, Status, WantsIn,
};
use mphant_protocol::login::{Address, Invitation, Login, Reach};
use mphant_protocol::{ChatMessage, Command, DeviceKind, Introduced, ServerMessage};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::time::timeout;

use common::{Home, Hub, WAIT, pair};

/// Longer than a connection takes to notice that the other end is gone
/// without a word.
const SILENCE: Duration = Duration::from_secs(60);

/// What an app heard last.
struct Heard {
    status: watch::Sender<Status>,
    route: watch::Sender<Option<Route>>,
    login: watch::Sender<Option<Login>>,
    added: watch::Sender<Option<DeviceAdded>>,
}

struct Ears(Arc<Heard>);

impl Observer for Ears {
    fn status_changed(&self, status: Status) {
        self.0.status.send_replace(status);
    }
    fn route_changed(&self, route: Route) {
        self.0.route.send_replace(Some(route));
    }
    fn login_changed(&self, login: Login) {
        self.0.login.send_replace(Some(login));
    }
    fn device_added(&self, added: DeviceAdded) {
        self.0.added.send_replace(Some(added));
    }
    fn machine_changed(&self, _: Machine) {}
    fn notice(&self, _: Notice) {}
    fn session_chat_message(&self, _: String, _: ChatMessage) {}
    fn session_chat_cleared(&self, _: String) {}
    fn notices_seen(&self, _: Vec<u64>) {}
    fn introduced(&self, _: Vec<Introduced>) {}
    fn asked(&self, _: Option<WantsIn>) {}
    fn let_back(&self, _: mphant_protocol::Introduced) {}
    fn visible(&self, _: Option<String>) {}
}

struct App {
    client: Client,
    heard: Arc<Heard>,
}

impl App {
    fn start(login: Login, device: Option<Arc<Device>>) -> Self {
        let heard = Arc::new(Heard {
            status: watch::Sender::new(Status::Connecting),
            route: watch::Sender::new(None),
            login: watch::Sender::new(None),
            added: watch::Sender::new(None),
        });
        let client = Client::start(login, device, Arc::new(Ears(heard.clone())));
        Self { client, heard }
    }

    async fn open(login: Login, device: Option<Arc<Device>>) -> Self {
        let app = Self::start(login, device);
        app.connected().await;
        app
    }

    async fn connected(&self) {
        until(&self.heard.status, |status| {
            matches!(status, Status::Connected)
        })
        .await;
    }

    async fn cut(&self) {
        until(&self.heard.status, |status| {
            !matches!(status, Status::Connected)
        })
        .await;
    }

    async fn invite(&self, control: bool) -> Invited {
        self.client.invite(control).await.unwrap().unwrap()
    }

    async fn devices(&self) -> Vec<String> {
        let devices = self.client.devices().await.unwrap().unwrap();
        devices.into_iter().map(|device| device.name).collect()
    }

    /// Until the hub answers it again, whichever attempt that takes.
    async fn works(&self) {
        let works = async {
            while !matches!(
                timeout(Duration::from_secs(5), self.client.devices()).await,
                Ok(Ok(Ok(_)))
            ) {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        };
        timeout(SILENCE, works).await.expect("it never came back");
    }
}

async fn until<T>(what: &watch::Sender<T>, wanted: impl FnMut(&T) -> bool) {
    timeout(SILENCE, what.subscribe().wait_for(wanted))
        .await
        .expect("never came")
        .unwrap();
}

fn free_port() -> u16 {
    let socket = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    socket.local_addr().unwrap().port()
}

/// A machine with a hub, and the app of whoever sits at it.
struct Studio {
    app: App,
    hub: Hub,
    home: Home,
    /// Nobody else looks for machines nearby here.
    port: u16,
}

impl Studio {
    async fn new(test: &str) -> Self {
        let home = Home::new(&format!("peer-{test}"));
        let port = free_port();
        let hub = Hub::nearby(&home, port).await;
        let app = App::open(pair(&home.0, "desktop", true), None).await;
        Self {
            app,
            hub,
            home,
            port,
        }
    }

    async fn pair(&self, device: &Arc<Device>, name: &str) -> Enrolled {
        let invited = self.app.invite(true).await;
        enroll(device, &invited, name).await.unwrap()
    }
}

async fn enroll(device: &Arc<Device>, invited: &Invited, name: &str) -> Result<Enrolled, Error> {
    let invitation: Invitation = invited.link.parse().unwrap();
    device
        .enroll(
            &invitation,
            mphant_client::LinkFrom::User,
            name,
            DeviceKind::Phone,
        )
        .await
}

fn phone() -> Arc<Device> {
    Device::new(DeviceKey::generate())
}

/// Where a login leads.
fn address(login: &Login) -> &Address {
    match &login.reach {
        Reach::Peer(address) => address,
        Reach::Local(_) => panic!("it is on this machine"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_code_pairs_a_phone_that_then_reaches_the_hub() {
    let studio = Studio::new("direct").await;
    let invited = studio.app.invite(false).await;
    let phone = phone();
    let enrolled = enroll(&phone, &invited, "Pixel").await.unwrap();
    assert_eq!((enrolled.name.as_str(), enrolled.control), ("Pixel", false));
    assert!(!enrolled.machine.is_empty());
    // Whoever shows the code hears that it was used.
    until(&studio.app.heard.added, |added| {
        added
            .as_ref()
            .is_some_and(|added| added.name == "Pixel" && added.ticket == Some(invited.ticket))
    })
    .await;

    let app = App::open(enrolled.login, Some(phone)).await;
    assert_eq!(app.client.route(), Some(Route::Peer { tailscale: false }));
    assert_eq!(studio.app.devices().await, ["desktop", "Pixel"]);
    let refused = app.client.revoke_device("desktop".into()).await.unwrap();
    assert!(refused.is_err(), "it may only watch");
}

#[tokio::test]
async fn a_computer_says_which_hub_is_on_it_now_and_when_that_changes() {
    let studio = Studio::new("own-hub").await;
    let laptop = phone();
    let own = "ab".repeat(32);
    // Before there is a connection.
    laptop.set_machine(Some(own.clone()));
    let enrolled = studio.pair(&laptop, "laptop").await;
    let _app = App::open(enrolled.login, Some(laptop.clone())).await;
    let says = async |wanted: Option<String>| {
        let heard = async {
            loop {
                let devices = studio.app.client.devices().await.unwrap().unwrap();
                let laptop = devices.iter().find(|d| d.name == "laptop").unwrap();
                assert!(laptop.id.is_some());
                if laptop.machine == wanted {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        timeout(WAIT, heard).await.expect("the hub heard of it");
    };
    says(Some(own)).await;
    laptop.set_machine(None);
    says(None).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hub_is_found_past_an_address_that_leads_elsewhere() {
    let studio = Studio::new("elsewhere").await;
    let phone = phone();
    let mut login = studio.pair(&phone, "Pixel").await.login;
    let now = address(&login).clone();
    // Another machine has what was its address, and says nothing there.
    let _silent = TcpListener::bind((Ipv6Addr::LOCALHOST, now.port))
        .await
        .unwrap();
    login.reach = Reach::Peer(Address {
        ips: vec![Ipv6Addr::LOCALHOST.into(), now.ips[0]],
        ..now.clone()
    });
    let app = App::start(login, Some(phone.clone()));
    // Sooner than an address that says nothing is given up.
    timeout(Duration::from_secs(8), app.connected())
        .await
        .expect("it waited for the one that says nothing");
    // The hub says where it is found now, for the app to store.
    until(&app.heard.login, |login| {
        login.as_ref().is_some_and(|login| *address(login) == now)
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hub_that_moved_is_not_looked_for_where_it_answered_before() {
    let studio = Studio::new("moved").await;
    let phone = phone();
    let mut login = studio.pair(&phone, "Pixel").await.login;
    let before = address(&login).clone();
    let now = TcpListener::bind("127.0.0.1:0").await.unwrap();
    login.reach = Reach::Peer(Address {
        port: now.local_addr().unwrap().port(),
        name: None,
        ips: before.ips.clone(),
    });
    let comes = timeout(WAIT, now.accept());
    let (hub, ()) = tokio::join!(Connection::open(&login, Some(&phone)), async {
        let (mut near, _) = comes.await.expect("it went elsewhere").unwrap();
        let mut far = TcpStream::connect((before.ips[0], before.port))
            .await
            .unwrap();
        tokio::spawn(async move { tokio::io::copy_bidirectional(&mut near, &mut far).await });
    });
    hub.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn another_hub_at_the_address_is_not_taken_for_it_and_ends_nothing() {
    let studio = Studio::new("mine").await;
    let attic = Studio::new("other").await;
    let key = DeviceKey::generate();
    let mut login = studio.pair(&Device::new(key.clone()), "Pixel").await.login;
    let other = attic.pair(&phone(), "tablet").await.login;
    login.reach = other.reach;
    // Started anew, it does not know where the hub answered last.
    let app = App::start(login, Some(Device::new(key)));
    // It may be back: a network gives addresses away and back again.
    until(&app.heard.status, |status| match status {
        Status::Retrying(Error::Unreachable(why)) => why.contains("another machine is at"),
        _ => false,
    })
    .await;
}

/// What an app stored that was paired over iroh, by 0.1.7 or 0.1.8.
#[tokio::test(flavor = "multi_thread")]
async fn a_device_that_was_paired_over_iroh_stays_paired() {
    let studio = Studio::new("over-iroh").await;
    let phone = phone();
    let login = studio.pair(&phone, "Pixel").await.login;
    let mut bytes = vec![1];
    bytes.extend([7; 32]);
    bytes.extend(login.fingerprint);
    bytes.extend(login.secret);
    // Without a relay, at one address.
    bytes.extend([0, 1, 4, 127, 0, 0, 1]);
    bytes.extend(address(&login).port.to_be_bytes());
    let old = format!("mphant://login/{}", URL_SAFE_NO_PAD.encode(bytes));
    let app = App::open(old.parse().unwrap(), Some(phone)).await;
    assert_eq!(app.devices().await, ["desktop", "Pixel"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_that_sleeps_lets_go_and_comes_back_as_it_wakes() {
    let studio = Studio::new("sleep").await;
    let phone = phone();
    let enrolled = studio.pair(&phone, "Pixel").await;
    let app = App::open(enrolled.login, Some(phone.clone())).await;
    let connected = async |wanted: bool| {
        let seen = async {
            loop {
                let devices = studio.app.client.devices().await.unwrap().unwrap();
                let pixel = devices.iter().find(|device| device.name == "Pixel");
                if pixel.unwrap().connected == wanted {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        };
        timeout(WAIT, seen).await.unwrap();
    };
    connected(true).await;
    phone.sleep();
    connected(false).await;
    app.cut().await;
    // Nothing is tried meanwhile, though the hub is there.
    tokio::time::sleep(Duration::from_secs(3)).await;
    connected(false).await;
    phone.wake();
    app.connected().await;
    connected(true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_code_lets_one_device_in() {
    let studio = Studio::new("ticket").await;
    let invited = studio.app.invite(true).await;
    let (one, two) = (phone(), phone());
    let (first, second) =
        tokio::join!(enroll(&one, &invited, "one"), enroll(&two, &invited, "two"));
    let (winner, name) = match (first, second) {
        (Ok(first), Err(Error::Used)) => (one, first.name),
        (Err(Error::Used), Ok(second)) => (two, second.name),
        both => panic!("{both:?}"),
    };
    assert_eq!(
        studio.app.devices().await,
        ["desktop".to_owned(), name.clone()]
    );

    // Its answer may have been lost, so it gets another, for the same place.
    let again = enroll(&winner, &invited, &name).await.unwrap();
    assert_eq!(again.name, name);
    let app = App::open(again.login, Some(winner.clone())).await;
    assert_eq!(app.devices().await, ["desktop".to_owned(), name]);
    // Nobody does any more once it arrived.
    for device in [&winner, &phone()] {
        let used = enroll(device, &invited, "late").await;
        assert!(matches!(used, Err(Error::Used)), "{used:?}");
    }

    let closed = studio.app.invite(true).await;
    studio
        .app
        .client
        .close_invite(closed.ticket)
        .await
        .unwrap()
        .unwrap();
    let late = enroll(&phone(), &closed, "late").await;
    assert!(matches!(late, Err(Error::Used)), "{late:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_device_does_not_come_back_with_its_old_code() {
    let studio = Studio::new("code-dies").await;
    // For which the hub stays where others reach it.
    studio.pair(&phone(), "tablet").await;
    let invited = studio.app.invite(true).await;
    let thief = phone();
    let added = &studio.app.heard.added;
    let told = |name: &'static str| {
        move |added: &Option<DeviceAdded>| added.as_ref().is_some_and(|added| added.name == name)
    };
    enroll(&thief, &invited, "Pixel").await.unwrap();
    until(added, told("Pixel")).await;
    // Whoever gets a second login by a code is told of like the first.
    added.send_replace(None);
    enroll(&thief, &invited, "Pixel").await.unwrap();
    until(added, told("Pixel")).await;

    let left = studio.app.client.revoke_device("Pixel".into()).await;
    assert_eq!(left.unwrap().unwrap().len(), 2);
    let again = enroll(&thief, &invited, "Pixel").await;
    assert!(matches!(again, Err(Error::Used)), "{again:?}");
    assert_eq!(studio.app.devices().await, ["desktop", "tablet"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_sealed_goes_to_the_device_of_the_code_whatever_it_is_called() {
    let studio = Studio::new("sealed").await;
    let invited = studio.app.invite(true).await;
    let (right, wrong) = (phone(), phone());
    let its = enroll(&right, &invited, "Pixel").await.unwrap().login;
    let other = studio.pair(&wrong, "tablet").await.login;
    // The names change hands.
    let client = &studio.app.client;
    for (from, to) in [("Pixel", "old"), ("tablet", "Pixel")] {
        let renamed = client.rename_device(from.into(), to.into()).await;
        renamed.unwrap().unwrap();
    }
    let introduce = Command::Introduce {
        ticket: invited.ticket,
        sealed: "sealed".into(),
    };
    let done = client.call(introduce).await.unwrap();
    assert!(matches!(done, ServerMessage::Done { .. }), "{done:?}");

    let hears = async |login: &Login, device: &Arc<Device>, limit: Duration| {
        let mut hub = Connection::open(login, Some(device)).await.unwrap();
        let heard = async {
            loop {
                if let ServerMessage::Introduced { sealed } = hub.recv().await.unwrap() {
                    return sealed;
                }
            }
        };
        timeout(limit, heard).await.ok()
    };
    let its = hears(&its, &right, WAIT).await;
    assert_eq!(its.as_deref(), Some("sealed"));
    let moment = Duration::from_secs(2);
    assert_eq!(hears(&other, &wrong, moment).await, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_code_ends_with_the_device_that_showed_it() {
    let studio = Studio::new("maker").await;
    let stolen = phone();
    let login = studio.pair(&stolen, "Pixel").await.login;
    // For which the hub stays where others reach it.
    studio.pair(&phone(), "tablet").await;
    let app = App::open(login, Some(stolen)).await;
    let kept = app.invite(true).await;
    let left = studio.app.client.revoke_device("Pixel".into()).await;
    left.unwrap().unwrap();
    let back = enroll(&phone(), &kept, "Pixel").await;
    assert!(matches!(back, Err(Error::Used)), "{back:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn those_that_say_nothing_do_not_keep_the_others_out() {
    let studio = Studio::new("silent").await;
    let greedy = phone();
    let login = studio.pair(&greedy, "greedy").await.login;
    let hub = (address(&login).ips[0], address(&login).port);
    let mut silent = Vec::new();
    for _ in 0..7 {
        silent.push(TcpStream::connect(hub).await.unwrap());
    }
    // One that said who it is does not count among them.
    let mut open = Vec::new();
    for _ in 0..12 {
        open.push(Connection::open(&login, Some(&greedy)).await.unwrap());
    }
    let other = phone();
    // Sooner than the hub gives up those that say nothing.
    let soon = Duration::from_secs(8);
    let enrolled = timeout(soon, studio.pair(&other, "Pixel")).await;
    let login = enrolled.expect("the hub has no room").login;
    let open = Connection::open(&login, Some(&other));
    let open = timeout(soon, open).await.unwrap();
    assert!(open.is_ok(), "{:?}", open.err());
}

#[tokio::test(flavor = "multi_thread")]
async fn over_ssh_a_code_is_shown_only_after_a_word_on_who_may_see_it() {
    let studio = Studio::new("over-ssh").await;
    let start = |args: &[&str]| {
        let mut mphd = studio.home.mphd();
        mphd.arg("pair")
            .args(args)
            .env("SSH_CONNECTION", "a 1 b 22");
        mphd
    };
    let mut pty = pty::Pty::start(start(&[]));
    pty.shows("Ctrl-C ends this").await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!pty.text().contains("mphant://pair/"), "{}", pty.text());
    pty.press(b"\r");
    pty.shows("mphant://pair/").await;

    let pty = pty::Pty::start(start(&["--read-only"]));
    pty.shows("mphant://pair/").await;
    assert!(!pty.text().contains("Ctrl-C ends this"));

    // For a script, whose input is no terminal.
    let mut piped = start(&[])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut link = String::new();
    BufReader::new(piped.stdout.take().unwrap())
        .read_line(&mut link)
        .unwrap();
    assert!(link.starts_with("mphant://pair/"), "{link}");
    piped.kill().unwrap();
    piped.wait().unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_code_is_not_drawn_where_a_device_that_may_only_watch_reads_it() {
    let studio = Studio::new("watched").await;
    pair(&studio.home.0, "tablet", false);
    let mut shown = studio.home.mphd();
    let shown = shown
        .arg("pair")
        .env("MPHANT_SESSION", "3")
        .output()
        .unwrap();
    assert!(!shown.status.success());
    assert!(shown.stdout.is_empty(), "{shown:?}");
    let said = String::from_utf8(shown.stderr).unwrap();
    assert!(said.contains("may only watch"), "{said}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_login_is_worth_nothing_with_another_key() {
    let studio = Studio::new("stolen").await;
    let enrolled = studio.pair(&phone(), "Pixel").await;
    let thief = Connection::open(&enrolled.login, Some(&phone())).await;
    assert!(matches!(thief, Err(Error::Rejected)), "{:?}", thief.err());
    // Nor while a code would let a stranger as far as to show one.
    let _invited = studio.app.invite(true).await;
    let thief = Connection::open(&enrolled.login, Some(&phone())).await;
    assert!(matches!(thief, Err(Error::Rejected)), "{:?}", thief.err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_device_is_cut_off_and_told_so() {
    let studio = Studio::new("removed").await;
    // For which the hub stays where others reach it.
    studio.pair(&self::phone(), "tablet").await;
    let phone = phone();
    let enrolled = studio.pair(&phone, "Pixel").await;
    let app = App::open(enrolled.login.clone(), Some(phone.clone())).await;
    let left = studio.app.client.revoke_device("Pixel".into()).await;
    assert_eq!(left.unwrap().unwrap().len(), 2);
    let removed = until(&app.heard.status, |status| {
        matches!(status, Status::Stopped(Error::Rejected))
    });
    timeout(WAIT, removed).await.unwrap();
    let Checked::Unreached(unreached) = Connection::check(&enrolled.login, Some(&phone)).await
    else {
        panic!("it is let in still");
    };
    assert_eq!(unreached.hints, [Hint::Revoked]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_comes_back_when_the_hub_does() {
    let studio = Studio::new("restart").await;
    let phone = phone();
    let enrolled = studio.pair(&phone, "Pixel").await;
    let app = App::open(enrolled.login, Some(phone)).await;

    let Studio {
        home, hub, port, ..
    } = studio;
    hub.stop();
    // Nobody waits for its silence to tell.
    timeout(Duration::from_secs(10), app.cut()).await.unwrap();
    let hub = Hub::nearby(&home, port).await;
    app.connected().await;
    app.works().await;

    // As in a crash.
    drop(hub);
    let _hub = Hub::nearby(&home, port).await;
    app.works().await;
}

/// The network sockets of a process, as `lsof` lists them.
fn sockets(pid: u32) -> Vec<String> {
    let listed = Program::new("lsof")
        .args(["-nP", "-a", "-i", "-Fn", "-p", &pid.to_string()])
        .output()
        .unwrap();
    let text = String::from_utf8(listed.stdout).unwrap();
    let names = text.lines().filter_map(|line| line.strip_prefix('n'));
    names.map(str::to_owned).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hub_that_nobody_comes_to_from_elsewhere_opens_nothing_but_loopback() {
    let home = Home::new("peer-quiet");
    // As its user runs it: on every network, once there is a reason.
    let hub = Hub::start(&home).await;
    // The app on this machine is no reason, nor is a phone that comes over
    // SSH.
    let app = App::open(pair(&home.0, "desktop", true), None).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let open = sockets(hub.pid());
    assert!(
        !open.is_empty() && open.iter().all(|socket| socket.starts_with("127.0.0.1:")),
        "{open:?}"
    );
    assert_eq!(app.devices().await, ["desktop"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_hub_leaves_the_network_when_a_code_is_closed_unused() {
    let studio = Studio::new("leave").await;
    let ports = || {
        let open = sockets(studio.hub.pid());
        let listening = |socket: &&String| !socket.contains("->") && **socket != studio.hub.addr;
        open.iter().filter(listening).count()
    };
    assert_eq!(ports(), 0);
    let invited = studio.app.invite(true).await;
    assert_eq!(ports(), 1);
    let closed = studio.app.client.close_invite(invited.ticket).await;
    closed.unwrap().unwrap();
    let gone = async {
        while ports() > 0 {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    timeout(WAIT, gone).await.expect("it stays open");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_terminal_shows_a_code_until_a_device_used_it() {
    let studio = Studio::new("terminal").await;
    let show = || {
        let mut showing = studio
            .home
            .mphd()
            .args(["pair", "--read-only"])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut link = String::new();
        BufReader::new(showing.stdout.take().unwrap())
            .read_line(&mut link)
            .unwrap();
        (showing, link.trim().parse::<Invitation>().unwrap())
    };
    let (mut showing, invitation) = show();
    let enrolled = phone()
        .enroll(
            &invitation,
            mphant_client::LinkFrom::User,
            "Pixel",
            DeviceKind::Phone,
        )
        .await
        .unwrap();
    assert!(!enrolled.control);
    assert!(showing.wait().unwrap().success());
    let mut said = String::new();
    showing
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut said)
        .unwrap();
    assert!(said.ends_with("Pixel is connected.\n"), "{said}");

    let (mut showing, invitation) = show();
    // SAFETY: the child is this test's and not yet waited for.
    unsafe { libc::kill(showing.id() as libc::pid_t, libc::SIGINT) };
    assert!(!showing.wait().unwrap().success());
    let late = phone()
        .enroll(
            &invitation,
            mphant_client::LinkFrom::User,
            "late",
            DeviceKind::Phone,
        )
        .await;
    assert!(matches!(late, Err(Error::Used)), "{late:?}");
}
