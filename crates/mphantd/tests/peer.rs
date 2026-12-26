//! Devices on other machines: the real hub and the real connections to it, and
//! a relay in the test where there is one. All of it stays on this machine.

mod common;
#[path = "../../mphant/tests/common/pty.rs"]
#[allow(dead_code)]
mod pty;

use std::io::{BufRead, BufReader, Read};
use std::net::SocketAddr;
use std::process::{Command as Program, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use iroh_relay::server::{Access, AccessControl, ClientRequest, RelayConfig, Server, ServerConfig};
use mphant_client::check::{Checked, Hint, Miss, Unreached};
use mphant_client::replies::Invited;
use mphant_client::{
    Client, Connection, Device, DeviceAdded, DeviceKey, Enrolled, Error, Machine, Notice, Observer,
    Route, Status, WantsIn,
};
use mphant_protocol::login::{ALPN, Invitation, Login, Reach, RelayAt};
use mphant_protocol::{ChatMessage, Command, DeviceKind, Introduced, ServerMessage};
use mphantd::peer;
use tokio::sync::watch;
use tokio::time::timeout;

use common::{Home, Hub, WAIT, pair};

/// Longer than a connection takes to notice that the other end is gone
/// without a word.
const SILENCE: Duration = Duration::from_secs(60);

/// A relay on this machine, for whoever has its token.
struct Relay {
    server: Server,
    addr: SocketAddr,
    token: Option<&'static str>,
    admitted: Arc<AtomicUsize>,
}

#[derive(Debug)]
struct Door {
    token: Option<&'static str>,
    admitted: Arc<AtomicUsize>,
}

impl AccessControl for Door {
    async fn on_connect(&self, request: &ClientRequest) -> Access {
        if self.token.is_some() && request.auth_token().as_deref() != self.token {
            return Access::Deny {
                reason: Some("another token".into()),
            };
        }
        self.admitted.fetch_add(1, Ordering::Relaxed);
        Access::Allow
    }
}

impl Relay {
    async fn start(token: Option<&'static str>) -> Self {
        Self::at("127.0.0.1:0".parse().unwrap(), token).await
    }

    async fn at(addr: SocketAddr, token: Option<&'static str>) -> Self {
        let admitted = Arc::new(AtomicUsize::new(0));
        let mut relay = RelayConfig::new(addr);
        relay.access = Arc::new(Door {
            token,
            admitted: admitted.clone(),
        });
        let mut config = ServerConfig::default();
        config.relay = Some(relay);
        let server = Server::spawn(config).await.unwrap();
        Self {
            addr: server.http_addr().unwrap(),
            server,
            token,
            admitted,
        }
    }

    fn told(&self) -> RelayAt {
        peer::own(
            &format!("http://{}", self.addr),
            self.token.map(str::to_owned),
        )
        .unwrap()
    }

    /// How many connections it let in.
    fn admitted(&self) -> usize {
        self.admitted.load(Ordering::Relaxed)
    }

    async fn restart(self) -> Self {
        let (addr, token) = (self.addr, self.token);
        self.server.shutdown().await.unwrap();
        Self::at(addr, token).await
    }
}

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
    async fn new(test: &str, relay: Option<&Relay>) -> Self {
        let home = Home::new(&format!("peer-{test}"));
        peer::set_relay(&home.0, relay.map(Relay::told).as_ref()).unwrap();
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
    Device::on_this_machine(DeviceKey::generate())
}

/// One whose network lets nothing directly through.
fn walled() -> Arc<Device> {
    Device::behind_a_wall(DeviceKey::generate())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_code_pairs_a_phone_that_then_reaches_the_hub_directly() {
    let studio = Studio::new("direct", None).await;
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
    assert_eq!(app.client.route(), Some(Route::Peer { relayed: false }));
    assert_eq!(studio.app.devices().await, ["desktop", "Pixel"]);
    let refused = app.client.revoke_device("desktop".into()).await.unwrap();
    assert!(refused.is_err(), "it may only watch");
}

#[tokio::test]
async fn a_computer_says_which_hub_is_on_it_now_and_when_that_changes() {
    let studio = Studio::new("own-hub", None).await;
    let laptop = Device::on_this_machine(DeviceKey::generate());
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
async fn a_relay_carries_what_finds_no_direct_way() {
    let relay = Relay::start(Some("s3cret")).await;
    let studio = Studio::new("relayed", Some(&relay)).await;
    let phone = walled();
    let enrolled = studio.pair(&phone, "Pixel").await;
    let app = App::open(enrolled.login.clone(), Some(phone.clone())).await;
    assert_eq!(app.client.route(), Some(Route::Peer { relayed: true }));
    assert_eq!(studio.app.devices().await, ["desktop", "Pixel"]);
    assert_eq!(
        Connection::check(&enrolled.login, Some(&phone)).await,
        Checked::Reached {
            route: Route::Peer { relayed: true },
            control: true
        }
    );
    assert_eq!(relay.admitted(), 2, "the hub, and the phone once");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_that_sleeps_lets_go_and_comes_back_as_it_wakes() {
    let studio = Studio::new("sleep", None).await;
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
        timeout(Duration::from_secs(5), seen).await.unwrap();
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
    let studio = Studio::new("ticket", None).await;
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
    let studio = Studio::new("code-dies", None).await;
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
    let studio = Studio::new("sealed", None).await;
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

    let hears = async |login: &Login, device: &Arc<Device>| {
        let mut hub = Connection::open(login, Some(device)).await.unwrap();
        let heard = async {
            loop {
                if let ServerMessage::Introduced { sealed } = hub.recv().await.unwrap() {
                    return sealed;
                }
            }
        };
        timeout(Duration::from_secs(2), heard).await.ok()
    };
    assert_eq!(hears(&its, &right).await.as_deref(), Some("sealed"));
    assert_eq!(hears(&other, &wrong).await, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_code_ends_with_the_device_that_showed_it() {
    let studio = Studio::new("maker", None).await;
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

/// Streams that say nothing, on several connections with different keys.
#[tokio::test(flavor = "multi_thread")]
async fn one_device_cannot_keep_the_others_out_with_silent_streams() {
    let studio = Studio::new("silent", None).await;
    let bind = async || {
        iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
            .relay_mode(iroh::RelayMode::Disabled)
            .clear_ip_transports()
            .bind_addr("127.0.0.1:0")
            .unwrap()
            .bind()
            .await
            .unwrap()
    };
    let (first, second) = (bind().await, bind().await);
    // As `mph` names its further keys.
    let invited = studio.app.invite(true).await;
    let invitation: Invitation = invited.link.parse().unwrap();
    let key = DeviceKey::from_bytes(first.secret_key().to_bytes());
    let greedy = Device::on_this_machine(key);
    greedy
        .enroll(
            &invitation,
            mphant_client::LinkFrom::User,
            "greedy",
            DeviceKind::Computer,
        )
        .await
        .unwrap();
    greedy.close().await;
    let list = studio.home.0.join("devices.json");
    let mut devices: Vec<mphantd::devices::Device> =
        serde_json::from_slice(&std::fs::read(&list).unwrap()).unwrap();
    let entry = devices.iter_mut().find(|one| one.name == "greedy").unwrap();
    entry.keys.push(second.id().to_string());
    std::fs::write(&list, serde_json::to_vec(&devices).unwrap()).unwrap();
    // The hub looks at it every second.
    tokio::time::sleep(Duration::from_secs(2)).await;

    let hub = iroh::EndpointAddr::from_parts(
        iroh::EndpointId::from_bytes(&invitation.peer).unwrap(),
        invitation
            .addrs
            .iter()
            .copied()
            .map(iroh::TransportAddr::Ip),
    );
    let mut silent = Vec::new();
    for endpoint in [&first, &second, &first] {
        let connection = endpoint.connect(hub.clone(), ALPN).await.unwrap();
        for _ in 0..24 {
            let opened = timeout(Duration::from_millis(300), connection.open_bi()).await;
            let Ok(Ok((mut send, receive))) = opened else {
                break;
            };
            // The hub hears of a stream with its first byte.
            let _ = send.write_all(&[22]).await;
            silent.push((send, receive));
        }
        silent.push(connection.open_bi().await.unwrap());
        std::mem::forget(connection);
    }
    let other = phone();
    let enrolled = timeout(Duration::from_secs(5), studio.pair(&other, "Pixel")).await;
    let login = enrolled.expect("the hub has no room").login;
    let open = Connection::open(&login, Some(&other));
    let open = timeout(Duration::from_secs(5), open).await.unwrap();
    assert!(open.is_ok(), "{:?}", open.err());
}

#[tokio::test(flavor = "multi_thread")]
async fn over_ssh_a_code_is_shown_only_after_a_word_on_who_may_see_it() {
    let studio = Studio::new("over-ssh", None).await;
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
    let studio = Studio::new("watched", None).await;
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
    let studio = Studio::new("stolen", None).await;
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
    let studio = Studio::new("removed", None).await;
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
    timeout(Duration::from_secs(5), removed).await.unwrap();
    let Checked::Unreached(unreached) = Connection::check(&enrolled.login, Some(&phone)).await
    else {
        panic!("it is let in still");
    };
    assert_eq!(unreached.hints(), [Hint::Revoked]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_comes_back_when_the_hub_does() {
    let studio = Studio::new("restart", None).await;
    let phone = phone();
    let enrolled = studio.pair(&phone, "Pixel").await;
    let app = App::open(enrolled.login, Some(phone)).await;

    let Studio {
        home, hub, port, ..
    } = studio;
    hub.stop();
    // The hub said goodbye, so nobody waits for its silence to tell.
    timeout(Duration::from_secs(5), app.cut()).await.unwrap();
    let hub = Hub::nearby(&home, port).await;
    app.connected().await;
    app.works().await;

    // As in a crash.
    drop(hub);
    let _hub = Hub::nearby(&home, port).await;
    app.works().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_comes_back_when_the_relay_does() {
    let relay = Relay::start(None).await;
    let studio = Studio::new("relay-restart", Some(&relay)).await;
    let phone = walled();
    let enrolled = studio.pair(&phone, "Pixel").await;
    let app = App::open(enrolled.login, Some(phone)).await;
    let relay = relay.restart().await;
    app.works().await;
    assert!(relay.admitted() >= 2, "both ends are on it again");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_connected_device_follows_the_hub_to_another_relay() {
    let (old, new) = (Relay::start(None).await, Relay::start(Some("t0ken")).await);
    let studio = Studio::new("move", Some(&old)).await;
    let phone = walled();
    let enrolled = studio.pair(&phone, "Pixel").await;
    let app = App::open(enrolled.login, Some(phone.clone())).await;

    peer::set_relay(&studio.home.0, Some(&new.told())).unwrap();
    let there = |login: &Option<Login>| match login.as_ref().map(|login| &login.reach) {
        Some(Reach::Peer { relay, .. }) => *relay == Some(new.told()),
        _ => false,
    };
    until(&app.heard.login, there).await;
    old.server.shutdown().await.unwrap();
    app.works().await;
    // And what it was told to store leads there from nothing.
    let stored = app.heard.login.borrow().clone().unwrap();
    drop(app);
    let app = App::open(stored, Some(phone)).await;
    assert_eq!(app.client.route(), Some(Route::Peer { relayed: true }));
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_relay_only_a_direct_way_leads_to_the_hub() {
    let studio = Studio::new("off", None).await;
    let key = DeviceKey::generate();
    let home = Device::on_this_machine(key.clone());
    let enrolled = studio.pair(&home, "Pixel").await;
    home.close().await;
    let away = Device::behind_a_wall(key);
    let checked = Connection::check(&enrolled.login, Some(&away)).await;
    let Checked::Unreached(unreached) = checked else {
        panic!("{checked:?}");
    };
    assert_eq!((unreached.miss, &unreached.relay), (Miss::NoHub, &None));
    assert_eq!(unreached.hints(), [Hint::HubAwake, Hint::NoRelay]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_relay_that_wants_another_token_is_named_at_both_ends() {
    let relay = Relay::start(Some("s3cret")).await;
    let studio = Studio::new("token", Some(&relay)).await;
    let phone = walled();
    let enrolled = studio.pair(&phone, "Pixel").await;
    phone.close().await;

    let RelayAt::Own { url, .. } = relay.told() else {
        panic!("it is one of ours");
    };
    let wrong = RelayAt::Own {
        url,
        token: Some("old".into()),
    };
    let mut login = enrolled.login;
    if let Reach::Peer { relay, .. } = &mut login.reach {
        *relay = Some(wrong.clone());
    }
    let checked = Connection::check(&login, Some(&walled())).await;
    assert!(
        matches!(
            checked,
            Checked::Unreached(Unreached {
                miss: Miss::RelayRefused,
                ..
            })
        ),
        "{checked:?}"
    );

    peer::set_relay(&studio.home.0, Some(&wrong)).unwrap();
    let said = async {
        loop {
            let problem = peer::relay_state(&studio.home.0).and_then(|state| state.problem);
            if let Some(problem) = problem.filter(|problem| problem.contains("let this machine in"))
            {
                return problem;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    let problem = timeout(WAIT, said).await.expect("the hub says nothing");
    assert!(problem.contains("another token"), "{problem}");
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
    peer::set_relay(&home.0, None).unwrap();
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
    assert!(peer::relay_state(&home.0).is_none());
    assert_eq!(app.devices().await, ["desktop"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_hub_leaves_the_network_when_a_code_is_closed_unused() {
    let studio = Studio::new("leave", None).await;
    let udp = || {
        let open = sockets(studio.hub.pid());
        let listening = |socket: &&String| !socket.contains("->") && **socket != studio.hub.addr;
        open.iter().filter(listening).count()
    };
    assert_eq!(udp(), 0);
    let invited = studio.app.invite(true).await;
    assert_eq!(udp(), 1);
    let closed = studio.app.client.close_invite(invited.ticket).await;
    closed.unwrap().unwrap();
    let gone = async {
        while udp() > 0 {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    timeout(WAIT, gone).await.expect("it stays open");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_terminal_shows_a_code_until_a_device_used_it() {
    let studio = Studio::new("terminal", None).await;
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
