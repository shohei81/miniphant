//! Two machines on one network: two real hubs that see each other over
//! loopback, on an mDNS port of the test's own, and the apps on them.

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::{Home, Hub, WAIT, pair};
use mphant_client::nearby::{AskError, Asking, Found, Nearby, NearbyListener, Reach, ask};
use mphant_client::{
    Client, Connection, Device, DeviceAdded, DeviceKey, Machine, Notice, Observer, Route, Status,
    WantsIn,
};
use mphant_protocol::login::Login;
use mphant_protocol::{
    AskAnswer, ChatMessage, Command, DeviceKind, Introduced, ServerMessage, hex,
};
use tokio::sync::watch;
use tokio::time::timeout;

/// What an app heard last.
#[derive(Default)]
struct Heard {
    connected: watch::Sender<bool>,
    asked: watch::Sender<Option<WantsIn>>,
    visible: watch::Sender<Option<String>>,
    let_back: watch::Sender<Option<Introduced>>,
}

struct Ears(Arc<Heard>);

impl Observer for Ears {
    fn status_changed(&self, status: Status) {
        self.0
            .connected
            .send_replace(matches!(status, Status::Connected));
    }
    fn machine_changed(&self, _: Machine) {}
    fn notice(&self, _: Notice) {}
    fn session_chat_message(&self, _: String, _: ChatMessage) {}
    fn session_chat_cleared(&self, _: String) {}
    fn notices_seen(&self, _: Vec<u64>) {}
    fn route_changed(&self, _: Route) {}
    fn login_changed(&self, _: Login) {}
    fn device_added(&self, _: DeviceAdded) {}
    fn introduced(&self, _: Vec<Introduced>) {}
    fn let_back(&self, back: Introduced) {
        self.0.let_back.send_replace(Some(back));
    }
    fn asked(&self, ask: Option<WantsIn>) {
        self.0.asked.send_replace(ask);
    }
    fn visible(&self, peer: Option<String>) {
        self.0.visible.send_replace(peer);
    }
}

async fn until<T: Clone>(what: &watch::Sender<T>, wanted: impl FnMut(&T) -> bool) -> T {
    timeout(WAIT, what.subscribe().wait_for(wanted))
        .await
        .expect("never came")
        .unwrap()
        .clone()
}

/// The desktop app on a machine, connected to its own hub.
struct App {
    client: Client,
    heard: Arc<Heard>,
}

impl App {
    async fn open(home: &Home, name: &str) -> Self {
        let heard = Arc::new(Heard::default());
        let login = pair(&home.0, name, true);
        let client = Client::start(login, None, Arc::new(Ears(heard.clone())));
        until(&heard.connected, |&connected| connected).await;
        Self { client, heard }
    }

    /// The card with the machine that asks.
    async fn card(&self) -> WantsIn {
        until(&self.heard.asked, Option::is_some).await.unwrap()
    }

    async fn no_card(&self) {
        until(&self.heard.asked, Option::is_none).await;
    }

    async fn answer(&self, card: &WantsIn, answer: AskAnswer) {
        self.client
            .answer_ask(card.ask, answer)
            .await
            .unwrap()
            .unwrap();
    }
}

struct Listing(watch::Sender<Vec<Found>>);

impl NearbyListener for Listing {
    fn changed(&self, machines: Vec<Found>) {
        self.0.send_replace(machines);
    }
}

fn free_port() -> u16 {
    let socket = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    socket.local_addr().unwrap().port()
}

/// The studio, visible, and a laptop that looks for it.
struct Network {
    studio: App,
    _studio_hub: Hub,
    studio_home: Home,
    laptop: Arc<Device>,
    found: watch::Sender<Vec<Found>>,
    port: u16,
    _looking: Nearby,
}

impl Network {
    async fn new(test: &str) -> Self {
        let port = free_port();
        let studio_home = Home::new(&format!("nearby-{test}"));
        let studio_hub = Hub::nearby(&studio_home, port).await;
        let studio = App::open(&studio_home, "studio").await;
        let found = watch::Sender::new(Vec::new());
        let listing = Arc::new(Listing(found.clone()));
        let looking = Nearby::look_on(Reach::Machine { port }, listing).unwrap();
        Self {
            studio,
            _studio_hub: studio_hub,
            studio_home,
            laptop: Device::new(DeviceKey::generate()),
            found,
            port,
            _looking: looking,
        }
    }

    /// The studio as the laptop finds it once it is visible.
    async fn studio(&self) -> Found {
        self.studio.client.set_visible(true);
        let peer = until(&self.studio.heard.visible, Option::is_some).await;
        let found = until(&self.found, |found| !found.is_empty()).await;
        assert_eq!(hex::encode(&found[0].id), peer.unwrap());
        found[0].clone()
    }

    async fn ask(&self, machine: &Found, both: bool) -> Result<Asking, AskError> {
        // It has two seconds for the digits. Where this machine stood still for
        // so long, it asks once more, as a user would.
        let mut tries = 0;
        loop {
            let name = "laptop".to_owned();
            let asked = ask(&self.laptop, machine, name, DeviceKind::Computer, both).await;
            tries += 1;
            if tries == 2 || !matches!(asked, Err(AskError::Unreachable(_))) {
                return asked;
            }
        }
    }
}

/// Whether a login opens a connection that may type.
async fn controls(login: &Login, device: &Arc<Device>) -> bool {
    let hub = Connection::open(login, Some(device)).await.unwrap();
    hub.control()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_machine_is_seen_while_an_app_wants_it_and_let_in_one_way() {
    let network = Network::new("one-way").await;
    // Its app is connected and has not asked for it.
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(network.found.borrow().is_empty());
    let studio = network.studio().await;

    let mut asking = network.ask(&studio, false).await.unwrap();
    let card = network.studio.card().await;
    assert_eq!((&*card.name, card.kind), ("laptop", DeviceKind::Computer));
    assert_eq!(card.number, asking.digits());
    assert!(!card.both);
    // A second machine has to wait.
    let other = Device::new(DeviceKey::generate());
    let second = ask(&other, &studio, "other".into(), DeviceKind::Computer, false).await;
    assert_eq!(second.err(), Some(AskError::Busy));

    network.studio.answer(&card, AskAnswer::Allow).await;
    network.studio.no_card().await;
    assert!(!asking.answered().await.unwrap());
    let let_in = asking.accept(None, false).await.unwrap();
    assert!(let_in.back.is_none());
    assert!(controls(&let_in.enrolled.login, &network.laptop).await);

    // It may type there, and still not have the studio seen by others: what
    // is let in both ways goes to who does.
    let login = &let_in.enrolled.login;
    let mut hub = Connection::open(login, Some(&network.laptop))
        .await
        .unwrap();
    let seen = hub.call(Command::Visible { on: true }).await.unwrap();
    assert!(matches!(seen, ServerMessage::Failed { .. }), "{seen:?}");
    drop(hub);

    // Asking again gives a new login in place of the old one.
    let again = network.ask(&studio, false).await.unwrap();
    let card = network.studio.card().await;
    network.studio.answer(&card, AskAnswer::Allow).await;
    let anew = again.accept(None, false).await.unwrap().enrolled;
    assert!(controls(&anew.login, &network.laptop).await);
    let devices = network.studio.client.devices().await.unwrap().unwrap();
    assert_eq!(devices.len(), 2, "{devices:?}");

    network.studio.client.set_visible(false);
    until(&network.found, Vec::is_empty).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn both_ways_gives_the_studio_the_laptop_too() {
    let network = Network::new("both-ways").await;
    let studio = network.studio().await;
    let home = Home::new("nearby-both-ways-laptop");
    let _hub = Hub::nearby(&home, network.port).await;
    let own = App::open(&home, "laptop").await;
    // Answered on a phone: the studio's own app is given the laptop.
    let phone = App::open(&network.studio_home, "phone").await;

    // Names change hands: another device has the app's old one now.
    let devices = network
        .studio
        .client
        .rename_device("studio".into(), "desk".into());
    devices.await.unwrap().unwrap();
    let namesake = App::open(&network.studio_home, "studio").await;

    let mut asking = network.ask(&studio, true).await.unwrap();
    let card = phone.card().await;
    assert!(card.both);
    phone.answer(&card, AskAnswer::AllowBoth).await;
    network.studio.no_card().await;
    assert!(asking.answered().await.unwrap());
    let let_in = asking.accept(Some(&own.client), true).await.unwrap();
    assert_eq!(let_in.back, Some(Ok(())));
    assert!(controls(&let_in.enrolled.login, &network.laptop).await);

    let given = until(&network.studio.heard.let_back, Option::is_some).await;
    let given = given.unwrap();
    assert_eq!(given.machine, "laptop");
    assert!(phone.heard.let_back.borrow().is_none());
    assert!(namesake.heard.let_back.borrow().is_none());
    let studio_app = Device::new(DeviceKey::generate());
    let invitation = given.link.parse().unwrap();
    let back = studio_app
        .enroll(
            &invitation,
            mphant_client::LinkFrom::User,
            "studio",
            DeviceKind::Computer,
        )
        .await
        .unwrap();
    assert!(controls(&back.login, &studio_app).await);
}

/// The other machine says "both ways" on its own; nobody there need have.
#[tokio::test(flavor = "multi_thread")]
async fn nobody_is_let_in_here_whom_the_user_here_did_not_choose() {
    let network = Network::new("not-chosen").await;
    let studio = network.studio().await;
    let home = Home::new("nearby-not-chosen-laptop");
    let _hub = Hub::nearby(&home, network.port).await;
    let own = App::open(&home, "laptop").await;

    // They heard of it and chose one way; and they said yes before they could
    // hear of it, whatever the app then asks for.
    for (heard, both) in [(true, false), (false, true)] {
        let mut asking = network.ask(&studio, true).await.unwrap();
        let card = network.studio.card().await;
        network.studio.answer(&card, AskAnswer::AllowBoth).await;
        if heard {
            assert!(asking.answered().await.unwrap());
        }
        let let_in = asking.accept(Some(&own.client), both).await.unwrap();
        assert!(let_in.back.is_none());
        assert!(controls(&let_in.enrolled.login, &network.laptop).await);
        network.studio.no_card().await;
    }
    assert!(network.studio.heard.let_back.borrow().is_none());
    let opened = own.client.invite(true).await.unwrap().unwrap();
    assert_eq!(opened.ticket, 1, "an invitation was opened before");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_machine_and_one_that_was_not_confirmed_get_nothing() {
    let network = Network::new("refused").await;
    let studio = network.studio().await;
    let paired = network
        .studio
        .client
        .devices()
        .await
        .unwrap()
        .unwrap()
        .len();

    // Allowed there, but the digits were not the same here.
    let mut asking = network.ask(&studio, true).await.unwrap();
    let card = network.studio.card().await;
    network.studio.answer(&card, AskAnswer::AllowBoth).await;
    assert!(asking.answered().await.unwrap());
    drop(asking);

    let mut asking = network.ask(&studio, false).await.unwrap();
    let card = network.studio.card().await;
    network.studio.answer(&card, AskAnswer::Refuse).await;
    assert_eq!(asking.answered().await.err(), Some(AskError::Refused));
    // Its key is not heard again, and no card comes.
    network.studio.no_card().await;
    let again = network.ask(&studio, false).await;
    assert_eq!(again.err(), Some(AskError::Refused));
    assert!(network.studio.heard.asked.borrow().is_none());

    assert!(network.studio.heard.let_back.borrow().is_none());
    let devices = network.studio.client.devices().await.unwrap().unwrap();
    assert_eq!(devices.len(), paired, "{devices:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn without_its_app_the_studio_is_gone_and_hears_nobody() {
    let network = Network::new("no-app").await;
    let studio = network.studio().await;
    let Network {
        studio: app,
        laptop,
        found,
        ..
    } = &network;
    // Kept across a lost connection, like everything the app wants.
    app.client.reconnect();
    let asking = network.ask(&studio, false).await.unwrap();
    app.card().await;
    drop(asking);
    app.no_card().await;

    let (laptop, found) = (laptop.clone(), found.clone());
    let Network {
        studio: app,
        _studio_hub: _hub,
        studio_home: _home,
        _looking,
        ..
    } = network;
    drop(app);
    until(&found, Vec::is_empty).await;
    let asked = timeout(
        WAIT,
        ask(
            &laptop,
            &studio,
            "laptop".into(),
            DeviceKind::Computer,
            false,
        ),
    );
    assert!(matches!(
        asked.await.unwrap().err(),
        Some(AskError::Unreachable(_))
    ));
}
