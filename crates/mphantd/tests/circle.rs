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
use mphant_client::nearby::{Found, Nearby, NearbyListener, Reach, ask};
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
    Nearby(WantsIn),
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
    fn asked(&self, ask: Option<WantsIn>) {
        if let Some((app, ask)) = self.0.upgrade().zip(ask) {
            app.told.lock().unwrap().push(Told::Nearby(ask));
        }
    }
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
        until(&what, || {
            self.up.lock().unwrap().contains(&hub.id) && self.client(hub.id).is_some()
        })
        .await;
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
    /// Where it is seen by others.
    port: u16,
}

impl Studio {
    async fn new(test: &str, name: &str) -> Self {
        let home = Home::new(&format!("circle-{test}-{name}"));
        let port = free_port();
        let hub = Hub::nearby(&home, port).await;
        Self {
            port,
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
        self.hub = Some(Hub::nearby(&self.home, self.port).await);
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

    let diagnosis = air.at(&studio).await.diagnose().await;
    let members = diagnosis.hub.as_ref().unwrap().members.iter();
    let members: Vec<_> = members
        .map(|one| (&*one.name, one.let_in_by.as_deref(), one.paired))
        .collect();
    let by_air = Some("Air");
    assert_eq!(members[0], ("Air", None, true));
    assert_eq!(
        members[1..],
        [("Mac", by_air, true), ("phone", by_air, true)]
    );
    let text = diagnosis.text(false);
    assert!(text.contains("phone: let in by Air"), "{text}");

    // The phone is lost while the server is off.
    server.off();
    air.circle()
        .remove_device(air.id_of("phone"), &[], false)
        .unwrap();
    phone.away_from(&studio).await;
    phone.away_from(&mini).await;
    until("it is told", || {
        phone.told().contains(&Told::Removed(Some("Air".into())))
    })
    .await;
    assert!(phone.hubs.lock().unwrap().is_empty());
    // It may have heard it at the other machine first.
    until("its pairing ended there", || {
        studio.paired() == ["Air", "Mac"]
    })
    .await;
    // The app on the machine is there once, although its login has no key.
    let devices = studio.mphd(&["devices"]);
    let yours = devices.lines().filter(|line| line.contains("\tyours"));
    assert_eq!(
        (devices.lines().count(), yours.count()),
        (2, 2),
        "{devices}"
    );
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
    air.circle()
        .remove_device(air.id_of("phone"), &[], false)
        .unwrap();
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
    mac.circle()
        .remove_device(mac.id_of("phone"), &[], false)
        .unwrap();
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
    studio.trusting(&["Air", "phone"]).await;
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

#[tokio::test(flavor = "multi_thread")]
async fn a_machine_can_be_taken_off_one_device_and_from_all() {
    let studio = Studio::new("taken", "studio").await;
    let mini = Studio::new("taken", "mini").await;
    let (air, mac) = (studio.app("Air"), mini.app("Mac"));
    mac.at(&mini).await;
    air.lets_in(&studio, &mac).await;
    let phone = App::new("phone", None);
    air.lets_in(&studio, &phone).await;
    phone.at(&mini).await;

    // The user takes it off the phone alone.
    phone.circle().forget(mini.id);
    phone.hubs.lock().unwrap().remove(&mini.id);
    let phone = phone.again();
    phone.at(&studio).await;
    sleep(QUIET).await;
    assert!(phone.client(mini.id).is_none());
    let machines = phone.circle().machines();
    let has = |hub: &Studio| machines.iter().find(|one| one.hub == hub.id).unwrap();
    assert!(has(&studio).has_login && !has(&mini).has_login);
    air.at(&mini).await;

    // And then from all; whoever sits at it has it still.
    air.circle().remove_machine(mini.id);
    air.away_from(&mini).await;
    until("the Mac heard it", || mac.circle().machines().len() == 1).await;
    sleep(QUIET).await;
    mac.at(&mini).await;
    for app in [&air, &mac, &phone] {
        assert_eq!(app.circle().machines().len(), 1, "{}", app.name);
    }
    // Nor is it promised to who joins next.
    air.lets_in(&studio, &App::new("pad", None)).await;
    air.knows(&["Air", "Mac", "pad", "phone"]).await;
    let promised = air.told().into_iter().rev().find_map(|told| match told {
        Told::Asks(newcomer) => Some(newcomer.machines.len()),
        _ => None,
    });
    assert_eq!(promised, Some(1));
    // Given again, it is there again.
    assert!(mac.circle().sharing(mini.id).is_some());
    mac.circle().share(mini.id).await.unwrap().unwrap();
    air.at(&mini).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_friends_machine_hears_nothing_of_the_users() {
    let studio = Studio::new("friend", "studio").await;
    let theirs = Studio::new("friend", "theirs").await;
    let (air, bob) = (studio.app("Air"), theirs.app("Bob"));
    let phone = App::new("phone", None);
    air.lets_in(&studio, &phone).await;
    phone.knows(&["Air", "phone"]).await;
    bob.says_no.store(true, Ordering::SeqCst);
    bob.lets_in(&theirs, &phone).await;
    phone.at(&theirs).await;
    until("Bob is asked", || {
        let told = bob.told();
        told.iter()
            .any(|told| matches!(told, Told::Asks(asks) if asks.name == "phone"))
    })
    .await;
    sleep(QUIET).await;
    assert_eq!(theirs.trusts(), [""; 0]);
    assert!(!theirs.book().contains("Air"), "{}", theirs.book());
    // Nor can the phone give Bob's machine to the user's others.
    assert!(phone.circle().sharing(theirs.id).is_none());
    assert!(phone.circle().share(theirs.id).await.unwrap().is_err());
    assert_eq!(phone.circle().machines().len(), 1);
    assert_eq!(theirs.trusts(), [""; 0]);
    phone.knows(&["Air", "phone"]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_machine_nearby_is_let_in_as_the_users_own() {
    let studio = Studio::new("nearby", "studio").await;
    let mini = Studio::new("nearby", "mini").await;
    let (air, mac) = (studio.app("Air"), mini.app("Mac"));
    let pad = App::new("pad", None);
    air.lets_in(&studio, &pad).await;
    pad.at(&studio).await;
    mac.at(&mini).await;
    let (sees, mut seen) = tokio::sync::mpsc::unbounded_channel();
    let on = Reach::Machine { port: studio.port };
    let _looking = Nearby::look_on(on, Arc::new(Sees(sees))).unwrap();
    air.at(&studio).await.set_visible(true);
    let found = loop {
        let found: Vec<Found> = timeout(WAIT, seen.recv()).await.unwrap().unwrap();
        if let Some(found) = found.into_iter().next() {
            break found;
        }
    };
    let ask = async || {
        let kind = DeviceKind::Computer;
        ask(&mac.device, &found, "Mac".into(), kind, false)
            .await
            .unwrap()
    };
    let card = async |app: &App, joins: bool| {
        let mut ask = None;
        until("it is asked", || {
            ask = app.told().into_iter().rev().find_map(|told| match told {
                Told::Nearby(ask) => Some(ask),
                _ => None,
            });
            ask.is_some()
        })
        .await;
        let ask = ask.unwrap();
        assert_eq!(ask.joins, joins, "{}", app.name);
        ask
    };

    let mut asking = ask().await;
    // Only the app on the machine can say so.
    let wanted = card(&pad, false).await;
    let refused = pad
        .circle()
        .lets_in(&pad.at(&studio).await, wanted.ask)
        .await;
    assert!(matches!(refused, Ok(Err(_))), "{refused:?}");
    let wanted = card(&air, true).await;
    assert_eq!(wanted.number, asking.digits());
    let hub = air.at(&studio).await;
    air.circle()
        .lets_in(&hub, wanted.ask)
        .await
        .unwrap()
        .unwrap();
    assert!(!asking.answered().await.unwrap());
    assert!(asking.is_own());
    let enrolled = asking.accept_own().await.unwrap();
    assert!(
        !mac.told()
            .iter()
            .any(|told| matches!(told, Told::AsksToJoin(_)))
    );
    mac.connect(enrolled.login);
    for app in [&air, &mac, &pad] {
        app.knows(&["Air", "Mac", "pad"]).await;
        app.at(&studio).await;
        app.at(&mini).await;
    }
    // The user there said so already.
    assert!(
        !air.told()
            .iter()
            .any(|told| matches!(told, Told::Asks(asks) if asks.name == "Mac"))
    );
}

struct Sees(tokio::sync::mpsc::UnboundedSender<Vec<Found>>);

impl NearbyListener for Sees {
    fn changed(&self, machines: Vec<Found>) {
        let _ = self.0.send(machines);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pairing_goes_with_the_key_that_goes() {
    let studio = Studio::new("keys", "studio").await;
    let air = studio.app("Air");
    let (pad, phone) = (App::new("pad", None), App::new("phone", None));
    air.lets_in(&studio, &pad).await;
    air.lets_in(&studio, &phone).await;
    studio.trusting(&["Air", "pad", "phone"]).await;
    let (saved, logins) = phone.ended();
    let (login, device) = (&logins[0], &phone.device);
    let mut open = Connection::open(login, Some(device)).await.unwrap();

    // It puts another key on its card: the one it had is no member's any more.
    let saved: serde_json::Value = serde_json::from_str(&saved).unwrap();
    let seed = hex::decode(saved["secret"].as_str().unwrap()).unwrap();
    let me = Signer::from_seed(seed.try_into().unwrap());
    let other = Device::new(DeviceKey::generate());
    let card = What::Card {
        login: LoginKey(other.id()),
        login_sig: other.sign_for(&me.id()),
        name: "phone".into(),
        kind: DeviceKind::Phone,
        hub: None,
    };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let changed = me.say(now.unwrap().as_millis() as u64 + 1, card);
    let book = Command::Book {
        device: Some(me.id()),
        digest: String::new(),
        entries: Some(vec![changed]),
    };
    let _ = open.call(book).await;
    until("the pairing ended", || studio.paired() == ["Air", "pad"]).await;
    // The open connection with it.
    let ends = async { while open.recv().await.is_ok() {} };
    timeout(WAIT, ends).await.expect("it is open still");
    assert!(Connection::open(login, Some(device)).await.is_err());
}

/// A device that scans a code of `by` at `studio`, and joins nobody.
async fn guest(studio: &Studio, by: &App, name: &str, device: &Arc<Device>) -> Login {
    let code = by.at(studio).await.invite(true).await.unwrap().unwrap();
    enrolls(device, &code.link, name).await
}

async fn enrolls(device: &Arc<Device>, link: &str, name: &str) -> Login {
    let link: Invitation = link.parse().unwrap();
    let enrolled = device.enroll(&link, LinkFrom::User, name, DeviceKind::Phone);
    enrolled.await.unwrap().login
}

async fn invites(login: &Login, device: &Arc<Device>) -> String {
    let mut hub = Connection::open(login, Some(device)).await.unwrap();
    let invited = hub.call(Command::Invite { control: true }).await.unwrap();
    replies::invited(invited).unwrap().unwrap().link
}

#[tokio::test(flavor = "multi_thread")]
async fn a_guest_goes_with_the_last_one_that_let_it_in() {
    let studio = Studio::new("guests", "studio").await;
    let air = studio.app("Air");
    air.says_no.store(true, Ordering::SeqCst);
    let phone = App::new("phone", None);
    air.lets_in(&studio, &phone).await;
    let pad = App::new("pad", None);
    air.lets_in(&studio, &pad).await;
    for (app, ticket) in [(&phone, 1), (&pad, 2)] {
        app.at(&studio).await;
        let hub = air.at(&studio).await;
        until("it asked", || air.circle().asks(&hub, ticket).is_some()).await;
        air.circle().joins(&hub, ticket).await.unwrap().unwrap();
    }
    phone.knows(&["Air", "pad", "phone"]).await;
    pad.knows(&["Air", "pad", "phone"]).await;
    let new = || Device::new(DeviceKey::generate());

    // The phone's guest makes a code for itself, and for another that makes one
    // for the first.
    let (one, two) = (new(), new());
    let login = guest(&studio, &phone, "one", &one).await;
    let login = enrolls(&one, &invites(&login, &one).await, "one").await;
    let other = enrolls(&two, &invites(&login, &one).await, "two").await;
    enrolls(&one, &invites(&other, &two).await, "one").await;
    // These came by somebody else, too; and by the machine alone.
    let (both, own) = (new(), new());
    guest(&studio, &pad, "both", &both).await;
    guest(&studio, &phone, "both", &both).await;
    guest(&studio, &air, "own", &own).await;
    let all = ["Air", "both", "one", "own", "pad", "phone", "two"];
    assert_eq!(studio.paired(), all);

    air.circle()
        .remove_device(air.id_of("phone"), &[], false)
        .unwrap();
    let left = ["Air", "both", "own", "pad"];
    until("they went with it", || studio.paired() == left).await;

    // A guest cannot revoke one of the user's.
    let login = guest(&studio, &air, "own", &own).await;
    let revoke = Command::RevokeDevice { name: "pad".into() };
    let answer = asks(&login, &own, revoke).await;
    assert!(matches!(answer, ServerMessage::Failed { .. }), "{answer:?}");
    assert_eq!(studio.trusts(), ["Air", "pad"]);
    // At the machine's own word its guests go, too.
    let own_guest = new();
    guest(&studio, &pad, "its guest", &own_guest).await;
    let said = studio.mphd(&["revoke", "pad"]);
    assert!(
        said.contains("both") && said.contains("its guest"),
        "{said}"
    );
    assert_eq!(studio.paired(), ["Air", "own"]);
}

/// Another process has the registry while the guest is to be stored, and the
/// device that made its code is gone when it lets go.
#[tokio::test(flavor = "multi_thread")]
async fn a_guest_of_a_device_that_is_removed_right_then_is_not_let_in() {
    let studio = Studio::new("then", "studio").await;
    let air = studio.app("Air");
    air.says_no.store(true, Ordering::SeqCst);
    let phone = App::new("phone", None);
    air.lets_in(&studio, &phone).await;
    let code = phone.at(&studio).await.invite(true).await.unwrap().unwrap();
    let held = mphantd::store::lock(&studio.home.0.join("devices.lock")).unwrap();
    let guest = tokio::spawn(async move {
        let link: Invitation = code.link.parse().unwrap();
        let device = Device::new(DeviceKey::generate());
        let enrolled = device.enroll(&link, LinkFrom::User, "guest", DeviceKind::Phone);
        enrolled.await.is_ok()
    });
    // It stands before the registry by then.
    sleep(QUIET).await;
    let file = studio.home.0.join("devices.json");
    let mut devices = mphantd::devices::list(&studio.home.0).unwrap();
    devices.retain(|device| device.name != "phone");
    std::fs::write(&file, serde_json::to_vec(&devices).unwrap()).unwrap();
    drop(held);
    assert!(!timeout(WAIT, guest).await.unwrap().unwrap());
    assert_eq!(studio.paired(), ["Air"]);
}

/// `mphd distrust` or `mphd revoke` has the registry while a device whose
/// connection is still open asks the hub to trust its own.
#[tokio::test(flavor = "multi_thread")]
async fn a_device_whose_pairing_is_over_has_nobody_trusted() {
    let server = Studio::new("over", "server").await;
    let device = Device::new(DeviceKey::generate());
    let login = enrolls(&device, &server.plain_code().await, "phone").await;
    let mut hub = Connection::open(&login, Some(&device)).await.unwrap();
    let (me, entries) = own_circle("phone", &device);
    let trust = Command::Trust {
        device: me.id(),
        entries,
        start_over: false,
    };
    let held = mphantd::store::lock(&server.home.0.join("devices.lock")).unwrap();
    let asks = tokio::spawn(async move { hub.call(trust).await });
    // It stands before the registry by then.
    sleep(QUIET).await;
    std::fs::write(server.home.0.join("devices.json"), "[]").unwrap();
    drop(held);
    let answer = timeout(WAIT, asks).await.unwrap().unwrap();
    assert!(
        !matches!(answer, Ok(ServerMessage::Book { .. })),
        "{answer:?}"
    );
    assert_eq!(server.trusts(), [""; 0]);
}

/// As one of an earlier version may have kept it, or a thief found a way: the
/// hub says no more than that its answer is too long.
#[tokio::test(flavor = "multi_thread")]
async fn a_hub_that_knows_too_much_to_say_it_still_hears_of_a_removal() {
    let studio = Studio::new("full", "studio").await;
    let air = studio.app("Air");
    let (pad, phone) = (App::new("pad", None), App::new("phone", None));
    air.lets_in(&studio, &pad).await;
    air.lets_in(&studio, &phone).await;
    pad.knows(&["Air", "pad", "phone"]).await;
    studio.trusting(&["Air", "pad", "phone"]).await;
    let book = studio.settled().await;
    let away = pad.ended();
    let (saved, logins) = air.ended();

    let mut book: serde_json::Value = serde_json::from_str(&book).unwrap();
    let founder = book["founders"][0].clone();
    let more = (0..1500).map(|n| {
        let said = format!(r#"{{"at":{n},"type":"later","x":"{}"}}"#, "x".repeat(700));
        serde_json::json!({ "by": founder, "said": said, "sig": "" })
    });
    book["entries"].as_array_mut().unwrap().extend(more);
    std::fs::write(studio.home.0.join("circle.json"), book.to_string()).unwrap();
    // It looks every second whether that changed.
    sleep(QUIET * 3).await;
    let pad = App::with("pad", None, pad.key.clone(), away.0, away.1);
    let air = App::with("Air", Some(studio.id), air.key.clone(), saved, logins);
    pad.at(&studio).await;
    air.at(&studio).await;
    sleep(QUIET).await;
    pad.circle()
        .remove_device(pad.id_of("phone"), &[], false)
        .unwrap();
    until("it heard it", || !studio.trusts().contains(&"phone".into())).await;
    until("the pairing ended", || studio.paired() == ["Air", "pad"]).await;
    // The connections go on: nothing came that is too long.
    sleep(QUIET).await;
    for app in [&pad, &air] {
        let diagnosis = app.at(&studio).await.diagnose().await;
        assert_eq!(diagnosis.link.connections, 1, "{}", app.name);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_machine_that_shut_its_own_app_out_can_start_over() {
    let studio = Studio::new("own", "studio").await;
    let air = studio.app("Air");
    let phone = App::new("phone", None);
    air.lets_in(&studio, &phone).await;
    phone.knows(&["Air", "phone"]).await;
    studio.settled().await;
    // Another of the user's ends the pairing of the phone, not its place.
    let hub = air.at(&studio).await;
    let pad = App::new("pad", None);
    air.lets_in(&studio, &pad).await;
    pad.knows(&["Air", "pad", "phone"]).await;
    let revoked = pad.at(&studio).await.revoke_device("phone".into()).await;
    revoked.unwrap().unwrap();
    until("it came back", || {
        let told = phone.told();
        told.iter().any(|told| matches!(told, Told::Came(..)))
    })
    .await;
    phone.at(&studio).await;

    // By the name on its card, as its login here goes by another.
    hub.rename_device("Air".into(), "desk".into())
        .await
        .unwrap()
        .unwrap();
    studio.mphd(&["revoke", "Air"]);
    let out = Told::ShutOut(studio.id, None);
    until("it hears that it is out", || air.told().contains(&out)).await;
    // Nor when it comes again, or by another id.
    let air = air.again();
    let hub = air.at(&studio).await;
    sleep(QUIET).await;
    let login = air.hubs.lock().unwrap()[&studio.id].1.clone();
    let (me, entries) = own_circle("Air", &air.device);
    let trust = Command::Trust {
        device: me.id(),
        entries,
        start_over: false,
    };
    let mut own = Connection::open(&login, Some(&air.device)).await.unwrap();
    let answer = own.call(trust).await.unwrap();
    assert!(
        matches!(
            answer,
            ServerMessage::Book {
                member: false,
                out: true,
                ..
            }
        ),
        "{answer:?}"
    );
    assert!(!studio.trusts().contains(&"Air".into()));
    assert!(!air.told().contains(&out), "it was told already");

    air.circle().start_over(&hub).await.unwrap().unwrap();
    studio.trusting(&["Air", "pad", "phone"]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_thief_that_shared_the_machine_first_leaves_nobody_there() {
    let server = Studio::new("first", "server").await;
    let studio = Studio::new("first", "studio").await;
    let air = studio.app("Air");
    let phone = App::new("phone", None);
    phone.scans(&server.plain_code().await).await;
    phone.at(&server).await;
    air.lets_in(&studio, &phone).await;
    phone.knows(&["Air", "phone"]).await;
    air.at(&server).await;
    studio.settled().await;

    // The thief has the phone, and gives a second device to the server alone.
    let (saved, logins) = phone.ended();
    let saved: serde_json::Value = serde_json::from_str(&saved).unwrap();
    let seed = hex::decode(saved["secret"].as_str().unwrap()).unwrap();
    let thief = Signer::from_seed(seed.try_into().unwrap());
    let device = Device::new(DeviceKey::generate());
    let (second, mut entries) = own_circle("second", &device);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let now = now.unwrap().as_millis() as u64;
    let member = |id, login| What::Member { id, login };
    entries.push(thief.say(now, member(second.id(), LoginKey(device.id()))));
    let gone = What::Gone {
        id: thief.id(),
        login: None,
    };
    entries.push(second.say(now, gone));
    let air_id = air.id_of("Air");
    let away = air.ended();
    let air_login = air.device.id();
    entries.push(second.say(now, member(air_id, LoginKey(air_login))));
    let login = logins.iter().find(|login| login.fingerprint == server.id.0);
    let book = Command::Book {
        device: Some(thief.id()),
        digest: String::new(),
        entries: Some(entries),
    };
    // By that word its own connection ends.
    let hub = Connection::open(login.unwrap(), Some(&phone.device)).await;
    let _ = hub.unwrap().call(book).await;
    until("it is there", || server.trusts().contains(&"second".into())).await;

    // Removed on a Mac that has not heard of the second one yet.
    let air = App::with("Air", Some(studio.id), air.key.clone(), away.0, away.1);
    air.circle()
        .remove_device(air.id_of("phone"), &[], false)
        .unwrap();
    server.trusting(&["Air"]).await;
    studio.trusting(&["Air"]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn nobody_gets_a_machine_before_the_user_knows_who_the_others_are() {
    let studio = Studio::new("unasked", "studio").await;
    let home = Studio::new("unasked", "home").await;
    let air = studio.app("Air");
    // It joined without a question, and nobody told its user whom.
    let phone = App::new("phone", None);
    air.lets_in(&studio, &phone).await;
    phone.knows(&["Air", "phone"]).await;
    phone.scans(&home.plain_code().await).await;
    let sharing = || phone.circle().sharing(home.id);
    until("it can be given", || sharing().is_some()).await;
    let pad = App::new("pad", None);
    phone.lets_in(&home, &pad).await;
    air.knows(&["Air", "pad", "phone"]).await;
    let asked = phone.told().into_iter().find_map(|told| match told {
        Told::Asks(asks) => Some(asks),
        _ => None,
    });
    assert_eq!(asked.unwrap().machines.len(), 1);
    sleep(QUIET).await;
    assert!(air.client(home.id).is_none());
    assert_eq!(home.trusts(), [""; 0]);
    let asks = sharing().unwrap();
    assert!(asks.first);
    assert_eq!(asks.others.len(), 2);
    phone.circle().share(home.id).await.unwrap().unwrap();
    air.at(&home).await;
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
            start_over: true,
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
    assert_eq!(phone.devices(), [""; 0]);
    let sealed = seal_book(&share, &studio.id.0, &handed);
    hand(sealed.clone()).await;
    phone.knows(&["friend", "phone"]).await;
    phone.circle().remove_device(me.id(), &[], false).unwrap();
    phone.knows(&[]).await;
    // Handed out again, now and on the next connection.
    hand(sealed).await;
    let phone = phone.again();
    phone.at(&studio).await;
    sleep(QUIET).await;
    assert_eq!(phone.devices(), [""; 0]);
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
    air.circle()
        .remove_device(air.id_of("phone"), &[], false)
        .unwrap();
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
    // Once the port for others is open again.
    let opens = async {
        while !opened(1).await {
            sleep(Duration::from_millis(50)).await;
        }
    };
    timeout(WAIT, opens).await.expect("the other guest is out");
    assert!(!opened(0).await);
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
