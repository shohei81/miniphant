//! The user's devices and machines, added once and there everywhere: real hubs
//! on this machine, and apps as they are, but for what their user sees.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use common::{Home, Hub, WAIT, pair};
use mphant_client::circle::{Circle, CircleSink, Joining, Newcomer, OwnDevice, Signer, What};
use mphant_client::introduce::{Handed, seal_book};
use mphant_client::{
    Client, Connection, Device, DeviceAdded, DeviceKey, Enrolled, LinkFrom, Machine, Notice,
    Observer, Route, Status, WantsIn, replies,
};
use mphant_protocol::circle::{Entry, Fingerprint, Id, LoginKey};
use mphant_protocol::login::{Invitation, Login};
use mphant_protocol::{
    ChatMessage, Command, DeviceInfo, DeviceKind, Introduced, ServerMessage, hex,
};
use tokio::time::{sleep, timeout};

/// What an app was told, besides its machines.
#[derive(Debug, Clone, PartialEq)]
enum Told {
    Came(String, Option<String>),
    Removed(Option<String>),
    ShutOut(Fingerprint, Option<String>),
    Asks(Newcomer),
    AsksToJoin(Joining),
}

/// An app, whose user says yes to everything unless told otherwise.
struct App {
    name: String,
    key: DeviceKey,
    device: Arc<Device>,
    own: Option<Fingerprint>,
    circle: Mutex<Option<Arc<Circle>>>,
    hubs: Mutex<BTreeMap<Fingerprint, (Arc<Client>, Login)>>,
    up: Mutex<BTreeSet<Fingerprint>>,
    saved: Mutex<String>,
    told: Mutex<Vec<Told>>,
    says_no: AtomicBool,
}

struct Sink(Weak<App>);

impl Sink {
    fn tell(&self, told: Told) {
        if let Some(app) = self.0.upgrade() {
            app.told.lock().unwrap().push(told);
        }
    }
}

impl CircleSink for Sink {
    fn save(&self, state: String) {
        if let Some(app) = self.0.upgrade() {
            *app.saved.lock().unwrap() = state;
        }
    }
    fn changed(&self) {}
    fn came(&self, machine: Enrolled, by: Option<String>) {
        self.tell(Told::Came(machine.machine, by));
        if let Some(app) = self.0.upgrade() {
            app.connect(machine.login);
        }
    }
    fn gone(&self, hubs: Vec<Fingerprint>) {
        if let Some(app) = self.0.upgrade() {
            for hub in hubs {
                app.hubs.lock().unwrap().remove(&hub);
                app.up.lock().unwrap().remove(&hub);
            }
        }
    }
    fn removed(&self, by: Option<String>) {
        self.tell(Told::Removed(by));
    }
    fn shut_out(&self, hub: Fingerprint, by: Option<String>) {
        self.tell(Told::ShutOut(hub, by));
    }
    fn asks_to_join(&self, join: Joining) {
        let number = join.number;
        self.tell(Told::AsksToJoin(join));
        if let Some(app) = self.0.upgrade() {
            let no = app.says_no.load(Ordering::SeqCst);
            tokio::spawn(async move {
                match no {
                    true => app.circle().decline(number),
                    false => app.circle().join(number),
                }
            });
        }
    }
}

struct Ears(Weak<App>, Fingerprint);

impl Observer for Ears {
    fn status_changed(&self, status: Status) {
        if let Some(app) = self.0.upgrade() {
            let mut up = app.up.lock().unwrap();
            match status {
                Status::Connected => up.insert(self.1),
                _ => up.remove(&self.1),
            };
        }
    }
    fn device_added(&self, added: DeviceAdded) {
        let (app, hub) = (self.0.clone(), self.1);
        tokio::spawn(async move {
            let app = app.upgrade()?;
            let client = app.client(hub)?;
            let asks = app.circle().asks(&client, added.ticket?)?;
            app.told.lock().unwrap().push(Told::Asks(asks));
            if !app.says_no.load(Ordering::SeqCst) {
                let joins = app.circle().joins(&client, added.ticket?).await;
                joins.unwrap().unwrap();
            }
            Some(())
        });
    }
    fn login_changed(&self, login: Login) {
        if let Some(app) = self.0.upgrade()
            && let Some((_, kept)) = app.hubs.lock().unwrap().get_mut(&self.1)
        {
            *kept = login;
        }
    }
    fn machine_changed(&self, _: Machine) {}
    fn notice(&self, _: Notice) {}
    fn session_chat_message(&self, _: String, _: ChatMessage) {}
    fn session_chat_cleared(&self, _: String) {}
    fn notices_seen(&self, _: Vec<u64>) {}
    fn route_changed(&self, _: Route) {}
    fn introduced(&self, _: Vec<Introduced>) {}
    fn asked(&self, _: Option<WantsIn>) {}
    fn let_back(&self, _: Introduced) {}
    fn visible(&self, _: Option<String>) {}
}

/// As long as it takes until `is` says so, which has a limit.
async fn until(what: &str, mut is: impl FnMut() -> bool) {
    let waits = async {
        while !is() {
            sleep(Duration::from_millis(20)).await;
        }
    };
    let there = timeout(WAIT, waits).await;
    assert!(there.is_ok(), "never: {what}");
}

impl App {
    fn new(name: &str, own: Option<Fingerprint>) -> Arc<Self> {
        Self::with(name, own, DeviceKey::generate(), String::new(), Vec::new())
    }

    fn with(
        name: &str,
        own: Option<Fingerprint>,
        key: DeviceKey,
        saved: String,
        logins: Vec<Login>,
    ) -> Arc<Self> {
        let app = Arc::new(Self {
            name: name.to_owned(),
            device: Device::new(key.clone()),
            key,
            own,
            circle: Mutex::default(),
            hubs: Mutex::default(),
            up: Mutex::default(),
            saved: Mutex::new(saved.clone()),
            told: Mutex::default(),
            says_no: AtomicBool::new(false),
        });
        let own = OwnDevice {
            name: name.to_owned(),
            kind: match own {
                Some(_) => DeviceKind::Computer,
                None => DeviceKind::Phone,
            },
            hub: app.own,
        };
        let circle = Circle::new(
            app.device.clone(),
            own,
            Some(&saved),
            logins.iter().map(|login| Fingerprint(login.fingerprint)),
            Arc::new(Sink(Arc::downgrade(&app))),
        );
        *app.circle.lock().unwrap() = Some(Arc::new(circle));
        for login in logins {
            app.connect(login);
        }
        app
    }

    /// The same, ended and started again.
    fn again(self: Arc<Self>) -> Arc<Self> {
        let (saved, logins) = self.ended();
        Self::with(&self.name, self.own, self.key.clone(), saved, logins)
    }

    fn ended(&self) -> (String, Vec<Login>) {
        *self.circle.lock().unwrap() = None;
        let hubs = std::mem::take(&mut *self.hubs.lock().unwrap());
        let logins = hubs.into_values().map(|(_, login)| login).collect();
        (self.saved.lock().unwrap().clone(), logins)
    }

    fn circle(&self) -> Arc<Circle> {
        self.circle.lock().unwrap().clone().expect("it runs")
    }

    fn connect(self: &Arc<Self>, login: Login) {
        let hub = Fingerprint(login.fingerprint);
        let ears = Arc::new(Ears(Arc::downgrade(self), hub));
        let client = Client::start(login.clone(), Some(self.device.clone()), ears);
        let client = Arc::new(client);
        self.circle().attach(&client);
        self.hubs.lock().unwrap().insert(hub, (client, login));
    }

    fn client(&self, hub: Fingerprint) -> Option<Arc<Client>> {
        let hubs = self.hubs.lock().unwrap();
        hubs.get(&hub).map(|(client, _)| client.clone())
    }

    async fn at(&self, hub: &Studio) -> Arc<Client> {
        let what = format!("{} at {}", self.name, hub.name);
        until(&what, || self.up.lock().unwrap().contains(&hub.id)).await;
        self.client(hub.id).unwrap()
    }

    async fn away_from(&self, hub: &Studio) {
        let what = format!("{} away from {}", self.name, hub.name);
        until(&what, || !self.up.lock().unwrap().contains(&hub.id)).await;
    }

    async fn scans(self: &Arc<Self>, link: &str) -> Enrolled {
        let link: Invitation = link.parse().unwrap();
        let kind = DeviceKind::Phone;
        let enrolled = self.device.enroll(&link, LinkFrom::User, &self.name, kind);
        let enrolled = enrolled.await.unwrap();
        self.connect(enrolled.login.clone());
        enrolled
    }

    /// Shows a code at `hub` that `other` scans, with everything both users are
    /// asked said yes to.
    async fn lets_in(&self, hub: &Studio, other: &Arc<Self>) {
        let code = self.at(hub).await.invite(true).await.unwrap().unwrap();
        other.scans(&code.link).await;
    }

    fn devices(&self) -> Vec<String> {
        let devices = self.circle().devices().into_iter();
        let mut names: Vec<String> = devices.map(|device| device.name).collect();
        names.sort();
        names
    }

    async fn knows(&self, wanted: &[&str]) {
        let what = format!("{} knows {wanted:?}", self.name);
        until(&what, || self.devices() == wanted).await;
    }

    fn told(&self) -> Vec<Told> {
        self.told.lock().unwrap().clone()
    }

    fn id_of(&self, name: &str) -> Id {
        let devices = self.circle().devices();
        let device = devices.iter().rfind(|device| device.name == name);
        device.unwrap().id
    }
}

fn free_port() -> u16 {
    let socket = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    socket.local_addr().unwrap().port()
}

/// A machine and its hub, which can be off.
struct Studio {
    name: String,
    id: Fingerprint,
    hub: Option<Hub>,
    home: Home,
}

impl Studio {
    async fn new(test: &str, name: &str) -> Self {
        let home = Home::new(&format!("circle-{test}-{name}"));
        let hub = Hub::nearby(&home, free_port()).await;
        Self {
            name: name.to_owned(),
            id: Fingerprint(mphantd::fingerprint(&home.0).unwrap()),
            hub: Some(hub),
            home,
        }
    }

    /// The app of whoever sits at it.
    fn app(&self, name: &str) -> Arc<App> {
        let app = App::new(name, Some(self.id));
        app.connect(pair(&self.home.0, name, true));
        app
    }

    fn off(&mut self) {
        self.hub.take().unwrap().stop();
    }

    async fn on(&mut self) {
        // Where the logins of its own app look for it.
        self.hub = Some(Hub::nearby(&self.home, free_port()).await);
    }

    /// A code of `mphd pair`, without what an app adds.
    async fn plain_code(&self) -> String {
        let login = std::fs::read_to_string(self.home.0.join("hub-login")).unwrap();
        let login: Login = login.parse().unwrap();
        let mut hub = Connection::open(&login, None).await.unwrap();
        let invited = hub.call(Command::Invite { control: true }).await.unwrap();
        replies::invited(invited).unwrap().unwrap().link
    }

    fn paired(&self) -> Vec<String> {
        let devices = mphantd::devices::list(&self.home.0).unwrap().into_iter();
        let mut names: Vec<String> = devices.map(|device| device.name).collect();
        names.sort();
        names
    }

    fn trusts(&self) -> Vec<String> {
        let book = mphantd::circle::read(&self.home.0).unwrap();
        let mut names: Vec<String> = book.members().map(|card| card.name).collect();
        names.sort();
        names
    }

    async fn trusting(&self, wanted: &[&str]) {
        let what = format!("{} trusts {wanted:?}", self.name);
        until(&what, || self.trusts() == wanted).await;
    }

    fn mphd(&self, args: &[&str]) -> String {
        let output = self.home.mphd().args(args).output().unwrap();
        let said = String::from_utf8(output.stdout).unwrap();
        let wrong = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{args:?}: {wrong}");
        said
    }

    /// The book once nobody has anything to say any more.
    async fn settled(&self) -> String {
        loop {
            let before = self.book();
            sleep(Duration::from_secs(1)).await;
            if self.book() == before {
                return before;
            }
        }
    }

    fn book(&self) -> String {
        std::fs::read_to_string(self.home.0.join("circle.json")).unwrap_or_default()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_added_once_is_everywhere_and_what_is_removed_once_is_nowhere() {
    let mut studio = Studio::new("all", "studio").await;
    let mut mini = Studio::new("all", "mini").await;
    let mut server = Studio::new("all", "server").await;
    let air = studio.app("Air");
    // A phone that has nothing joins without a word.
    let phone = App::new("phone", None);
    air.lets_in(&studio, &phone).await;
    phone.knows(&["Air", "phone"]).await;
    air.knows(&["Air", "phone"]).await;
    assert!(
        phone
            .told()
            .iter()
            .all(|told| !matches!(told, Told::AsksToJoin(_)))
    );

    // Another Mac has a machine of its own, and is asked. The phone is away.
    let away = phone.ended();
    let mac = mini.app("Mac");
    mac.at(&mini).await;
    air.lets_in(&studio, &mac).await;
    for app in [&air, &mac] {
        app.knows(&["Air", "Mac", "phone"]).await;
        app.at(&studio).await;
        app.at(&mini).await;
    }
    let asked = mac.told().into_iter().find_map(|told| match told {
        Told::AsksToJoin(join) => Some(join),
        _ => None,
    });
    let asked = asked.expect("it was asked");
    assert_eq!((&*asked.from, asked.devices), ("Air", vec!["phone".into()]));
    assert_eq!((asked.our_devices.len(), asked.our_machines.len()), (0, 1));
    // It has whom to show it to in the list of its hub.
    assert_eq!(mini.trusts(), ["Air", "Mac", "phone"]);

    // Back, the phone has the machine that came meanwhile.
    let phone = App::with("phone", None, phone.key.clone(), away.0, away.1);
    phone.knows(&["Air", "Mac", "phone"]).await;
    phone.at(&mini).await;
    assert!(
        phone
            .told()
            .iter()
            .any(|told| matches!(told, Told::Came(_, Some(_))))
    );

    // A machine without an app, added on the phone while mini is off.
    mini.off();
    phone.scans(&server.plain_code().await).await;
    phone.at(&server).await;
    until("it can be given", || {
        phone
            .circle()
            .sharing(server.id)
            .is_some_and(|sharing| sharing.first && sharing.others.len() == 2)
    })
    .await;
    phone.circle().share(server.id).await.unwrap().unwrap();
    for app in [&air, &mac] {
        app.at(&server).await;
    }
    mini.on().await;
    server.off();
    server.on().await;
    for app in [&air, &phone] {
        for hub in [&studio, &mini, &server] {
            app.at(hub).await;
        }
    }
    let devices = server.mphd(&["devices"]);
    assert_eq!(devices.lines().count(), 3, "{devices}");
    assert!(devices.contains("yours, let in by Air"), "{devices}");

    // The phone is lost while the server is off.
    server.off();
    air.circle().remove_device(air.id_of("phone"), &[], false);
    phone.away_from(&studio).await;
    phone.away_from(&mini).await;
    until("it is told", || {
        phone.told().contains(&Told::Removed(Some("Air".into())))
    })
    .await;
    assert!(phone.hubs.lock().unwrap().is_empty());
    assert_eq!(studio.paired(), ["Air", "Mac"]);
    let key = phone.key.clone();
    server.on().await;
    server.trusting(&["Air", "Mac"]).await;
    until("its pairing ended", || {
        !server.paired().contains(&"phone".into())
    })
    .await;
    mac.knows(&["Air", "Mac"]).await;
    // Nor does what it had kept lead anywhere.
    drop(phone);
    let thief = App::with("phone", None, key, String::new(), Vec::new());
    assert!(thief.circle().devices().is_empty());
    studio.off();
}

/// Waits for what an app says when nothing is to happen.
const QUIET: Duration = Duration::from_secs(2);

#[tokio::test(flavor = "multi_thread")]
async fn a_thief_with_every_key_is_out_wherever_it_was_heard() {
    let studio = Studio::new("thief", "studio").await;
    let air = studio.app("Air");
    // As long as somebody comes from elsewhere, the machine can be asked.
    let (pad, phone) = (App::new("pad", None), App::new("phone", None));
    air.lets_in(&studio, &pad).await;
    air.lets_in(&studio, &phone).await;
    phone.knows(&["Air", "pad", "phone"]).await;
    let (saved, logins) = phone.ended();
    air.circle().remove_device(air.id_of("phone"), &[], false);
    until("the pairing ended", || studio.paired() == ["Air", "pad"]).await;

    let left = || vec!["Air".to_owned(), "pad".to_owned()];
    // As it was before the removal, it comes with all it had.
    let thief = App::with("phone", None, phone.key.clone(), saved, logins);
    until("it hears by whom", || {
        thief.told().contains(&Told::Removed(Some("Air".into())))
    })
    .await;
    assert!(thief.up.lock().unwrap().is_empty());
    sleep(QUIET).await;
    assert_eq!((studio.trusts(), studio.paired()), (left(), left()));

    // A new code is a new device to all: it asks again.
    air.lets_in(&studio, &thief).await;
    thief.knows(&["Air", "pad", "phone"]).await;
    air.knows(&["Air", "pad", "phone"]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_device_that_did_not_hear_of_it_joins_with_a_new_code_at_once() {
    let studio = Studio::new("unheard", "studio").await;
    let mini = Studio::new("unheard", "mini").await;
    let (air, mac) = (studio.app("Air"), mini.app("Mac"));
    let phone = App::new("phone", None);
    air.lets_in(&studio, &phone).await;
    phone.knows(&["Air", "phone"]).await;
    let old = phone.id_of("phone");
    mac.at(&mini).await;
    air.lets_in(&studio, &mac).await;
    mac.knows(&["Air", "Mac", "phone"]).await;
    let (saved, _) = phone.ended();
    mac.circle().remove_device(mac.id_of("phone"), &[], false);
    air.knows(&["Air", "Mac"]).await;

    // It was away since before the Mac came, and has no login any more.
    let phone = App::with("phone", None, phone.key.clone(), saved, Vec::new());
    let code = air.at(&studio).await.invite(true).await.unwrap().unwrap();
    phone.scans(&code.link).await;
    air.knows(&["Air", "Mac", "phone"]).await;
    phone.knows(&["Air", "Mac", "phone"]).await;
    assert_ne!(phone.id_of("phone"), old);
}

#[tokio::test(flavor = "multi_thread")]
async fn who_is_shut_out_at_the_machine_stays_out_there_until_a_new_code() {
    let studio = Studio::new("revoke", "studio").await;
    let mini = Studio::new("revoke", "mini").await;
    let (air, mac) = (studio.app("Air"), mini.app("Mac"));
    let phone = App::new("phone", None);
    air.lets_in(&studio, &phone).await;
    phone.knows(&["Air", "phone"]).await;
    mac.at(&mini).await;
    air.lets_in(&studio, &mac).await;
    phone.at(&mini).await;

    let said = studio.mphd(&["revoke", "phone"]);
    assert_eq!(said, "", "nobody came by it");
    phone.away_from(&studio).await;
    sleep(QUIET).await;
    assert!(!studio.trusts().contains(&"phone".into()));
    assert!(!studio.paired().contains(&"phone".into()));
    // The other machine lets it in as before.
    phone.at(&mini).await;
    assert!(mini.trusts().contains(&"phone".into()));

    // The machine's app has it trust its devices anew: not this one.
    let air = air.again();
    air.at(&studio).await;
    air.circle()
        .start_over(&air.client(studio.id).unwrap())
        .await
        .unwrap()
        .unwrap();
    studio.trusting(&["Air", "Mac"]).await;
    // A code at the machine does.
    let code = air.at(&studio).await.invite(true).await.unwrap().unwrap();
    phone.scans(&code.link).await;
    phone.at(&studio).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_machine_that_trusts_nobody_any_more_lets_nobody_in() {
    let studio = Studio::new("distrust", "studio").await;
    let air = studio.app("Air");
    let phone = App::new("phone", None);
    air.lets_in(&studio, &phone).await;
    phone.knows(&["Air", "phone"]).await;
    let (_, _logins) = air.ended();
    let said = studio.mphd(&["distrust"]);
    assert!(said.contains("Air") && said.contains("phone"), "{said}");
    phone.away_from(&studio).await;
    assert_eq!(studio.trusts(), [""; 0]);
    // It came with a code, and as one of the user's: out it is.
    assert_eq!(studio.paired(), ["Air"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn whoever_leaves_takes_nobody_along() {
    let studio = Studio::new("leave", "studio").await;
    let mini = Studio::new("leave", "mini").await;
    let (air, mac) = (studio.app("Air"), mini.app("Mac"));
    mac.at(&mini).await;
    air.lets_in(&studio, &mac).await;
    let phone = App::new("phone", None);
    mac.lets_in(&mini, &phone).await;
    for app in [&air, &phone] {
        app.knows(&["Air", "Mac", "phone"]).await;
        app.at(&mini).await;
        app.at(&studio).await;
    }
    mac.circle().leave().await;
    assert!(mac.circle().devices().is_empty());
    // Its own machine is its own again, and nobody else's.
    mini.trusting(&[]).await;
    mac.at(&mini).await;
    assert!(mac.client(studio.id).is_none());
    air.knows(&["Air", "phone"]).await;
    phone.knows(&["Air", "phone"]).await;
    studio.trusting(&["Air", "phone"]).await;
    phone.at(&studio).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_was_told_to_forget_them_trusts_them_again_with_a_code() {
    let studio = Studio::new("again", "studio").await;
    let server = Studio::new("again", "server").await;
    let air = studio.app("Air");
    let phone = App::new("phone", None);
    air.lets_in(&studio, &phone).await;
    phone.knows(&["Air", "phone"]).await;
    phone.scans(&server.plain_code().await).await;
    phone.at(&server).await;
    until("it can be given", || {
        phone.circle().sharing(server.id).is_some()
    })
    .await;
    phone.circle().share(server.id).await.unwrap().unwrap();
    air.at(&server).await;

    server.mphd(&["distrust"]);
    phone.away_from(&server).await;
    air.away_from(&server).await;
    assert_eq!(server.trusts(), [""; 0]);
    phone.scans(&server.plain_code().await).await;
    server.trusting(&["Air", "phone"]).await;
    air.at(&server).await;
}

/// A connection as this device has it, and what the hub says to a command.
async fn asks(login: &Login, device: &Arc<Device>, command: Command) -> ServerMessage {
    let mut hub = Connection::open(login, Some(device)).await.unwrap();
    hub.call(command).await.unwrap()
}

/// What a device says that would bring its own circle along.
fn own_circle(name: &str, device: &Device) -> (Signer, Vec<Entry>) {
    let me = Signer::generate();
    let card = What::Card {
        login: LoginKey(device.id()),
        login_sig: device.sign_for(&me.id()),
        name: name.into(),
        kind: DeviceKind::Phone,
        hub: None,
    };
    let entries = vec![me.say(1, card)];
    (me, entries)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_guest_neither_hears_of_the_users_devices_nor_brings_its_own() {
    let studio = Studio::new("guest", "studio").await;
    let air = studio.app("Air");
    let phone = App::new("phone", None);
    air.lets_in(&studio, &phone).await;
    phone.knows(&["Air", "phone"]).await;
    let before = studio.settled().await;
    let client = air.at(&studio).await;

    // With control, by a code of the app; that may only watch; and a second one
    // of `mphd pair`.
    let guest = client.invite(true).await.unwrap().unwrap().link;
    let watcher = client.invite(false).await.unwrap().unwrap().link;
    let second = studio.plain_code().await;
    for (name, code) in [("guest", guest), ("watcher", watcher), ("second", second)] {
        let mut link: Invitation = code.parse().unwrap();
        link.share = None;
        let device = Device::new(DeviceKey::generate());
        let enrolled = device.enroll(&link, LinkFrom::User, name, DeviceKind::Phone);
        let login = enrolled.await.unwrap().login;
        let (me, entries) = own_circle(name, &device);
        let trust = Command::Trust {
            device: me.id(),
            entries: entries.clone(),
        };
        let answer = asks(&login, &device, trust).await;
        assert!(
            matches!(answer, ServerMessage::Failed { .. }),
            "{name}: {answer:?}"
        );
        let book = Command::Book {
            device: Some(me.id()),
            digest: String::new(),
            entries: Some(entries),
        };
        match asks(&login, &device, book).await {
            ServerMessage::Book {
                entries,
                member: false,
                may_share: false,
                ..
            } => assert!(entries.is_empty(), "{name}"),
            ServerMessage::Failed { .. } => assert_eq!(name, "watcher"),
            answer => panic!("{name}: {answer:?}"),
        }
        let answer = asks(&login, &device, Command::Distrust).await;
        assert!(
            matches!(answer, ServerMessage::Failed { .. }),
            "{name}: {answer:?}"
        );
        assert_eq!(studio.book(), before, "{name}");
    }
    assert_eq!(studio.trusts(), ["Air", "phone"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_book_is_taken_over_once_and_only_from_the_app_of_the_code() {
    let studio = Studio::new("sealed", "studio").await;
    let air = studio.app("Air");
    air.says_no.store(true, Ordering::SeqCst);
    let client = air.at(&studio).await;
    let code = client.invite(true).await.unwrap().unwrap();
    let share = code.link.parse::<Invitation>().unwrap().share.unwrap();
    let phone = App::new("phone", None);
    phone.scans(&code.link).await;
    phone.at(&studio).await;

    let (me, entries) = own_circle("friend", &Device::new(DeviceKey::generate()));
    let handed = Handed {
        id: me.id(),
        entries,
        machines: Vec::new(),
    };
    let ticket = code.ticket;
    let hand = async |sealed: String| {
        let told = client.call(Command::Introduce { ticket, sealed }).await;
        assert!(matches!(told, Ok(ServerMessage::Done { .. })), "{told:?}");
    };
    // The hub's own, with a key it made up.
    hand(seal_book(&[7; 32], &studio.id.0, &handed)).await;
    sleep(QUIET).await;
    assert!(phone.devices().len() < 2);
    let sealed = seal_book(&share, &studio.id.0, &handed);
    hand(sealed.clone()).await;
    phone.knows(&["friend", "phone"]).await;
    phone.circle().remove_device(me.id(), &[], false);
    phone.knows(&["phone"]).await;
    // Handed out again, now and on the next connection.
    hand(sealed).await;
    let phone = phone.again();
    phone.at(&studio).await;
    sleep(QUIET).await;
    assert_eq!(phone.devices(), ["phone"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hub_ended_between_its_two_files_lets_nobody_in_who_was_out() {
    let mut studio = Studio::new("crash", "studio").await;
    let air = studio.app("Air");
    let phone = App::new("phone", None);
    air.lets_in(&studio, &phone).await;
    phone.knows(&["Air", "phone"]).await;
    studio.trusting(&["Air", "phone"]).await;
    // A guest that the phone let in, and one that came by the Mac.
    let mut logins = Vec::new();
    for (by, name) in [(&phone, "its guest"), (&air, "guest")] {
        let code = by.at(&studio).await.invite(true).await.unwrap().unwrap();
        let device = Device::new(DeviceKey::generate());
        let link: Invitation = code.link.parse().unwrap();
        let enrolled = device.enroll(&link, LinkFrom::User, name, DeviceKind::Phone);
        logins.push((enrolled.await.unwrap().login, device));
    }
    let devices = studio.home.0.join("devices.json");
    let before = std::fs::read(&devices).unwrap();
    air.circle().remove_device(air.id_of("phone"), &[], false);
    until("both are out", || studio.paired() == ["Air", "guest"]).await;
    studio.off();
    // As if it had been ended before the second file.
    std::fs::write(&devices, before).unwrap();
    studio.on().await;
    assert_eq!(studio.paired(), ["Air", "guest"]);
    let opened = async |at: usize| {
        let (login, device) = &logins[at];
        Connection::open(login, Some(device)).await.is_ok()
    };
    assert!(!opened(0).await);
    assert!(opened(1).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unknown_device_hears_no_more_than_that_it_is_unknown() {
    use mphant_protocol::circle::Letter;
    use mphant_protocol::login::{Enroll, Enrolling, Reach};
    let studio = Studio::new("unknown", "studio").await;
    let air = studio.app("Air");
    let phone = App::new("phone", None);
    air.lets_in(&studio, &phone).await;
    phone.knows(&["Air", "phone"]).await;
    let (_, logins) = phone.ended();
    let Reach::Peer(address) = &logins[0].reach else {
        panic!("it is here");
    };
    let nobody = Device::new(DeviceKey::generate());
    let (me, mut entries) = own_circle("nobody", &nobody);
    let mut letter = Letter {
        enroll: Enroll::of("nobody", DeviceKind::Phone),
        id: me.id(),
        entries: entries.clone(),
    };
    let answer = nobody.enter(studio.id, address, &letter).await.unwrap();
    let Enrolling::Refused { gone: None, .. } = &answer else {
        panic!("{answer:?}");
    };
    let said = serde_json::to_string(&answer).unwrap();
    assert!(!said.contains("Air") && !said.contains("phone"), "{said}");
    // One that sends more than anybody needs is not heard to the end.
    entries[0].said = "x".repeat(300 * 1024);
    letter.entries = entries;
    assert!(nobody.enter(studio.id, address, &letter).await.is_err());
    assert_eq!(studio.trusts(), ["Air", "phone"]);
}

/// The devices as a hub lists them, for what is as it was.
async fn listed(client: &Client) -> Vec<DeviceInfo> {
    client.devices().await.unwrap().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_of_an_earlier_version_is_let_in_as_it_was() {
    let studio = Studio::new("earlier", "studio").await;
    let air = studio.app("Air");
    let client = air.at(&studio).await;
    let code = client.invite(true).await.unwrap().unwrap();
    // It has no circle, and says nothing of one.
    let old = Device::new(DeviceKey::generate());
    let link: Invitation = code.link.parse().unwrap();
    let enrolled = old.enroll(&link, LinkFrom::User, "old", DeviceKind::Phone);
    let login = enrolled.await.unwrap().login;
    let mut hub = Connection::open(&login, Some(&old)).await.unwrap();
    assert!(air.circle().asks(&client, code.ticket).is_none());
    assert_eq!(listed(&client).await.len(), 2);
    // And hears of nothing it would not understand.
    let phone = App::new("phone", None);
    air.lets_in(&studio, &phone).await;
    phone.knows(&["Air", "phone"]).await;
    let notice = client.notify("t".into(), "b".into(), None);
    notice.await.unwrap().unwrap();
    loop {
        match timeout(WAIT, hub.recv()).await.unwrap().unwrap() {
            ServerMessage::Notice { .. } => break,
            message => {
                let said = serde_json::to_string(&message).unwrap();
                assert!(!matches!(message, ServerMessage::Book { .. }), "{said}");
            }
        }
    }
    assert_eq!(hex::encode(&login.fingerprint), studio.id.to_string());
}
