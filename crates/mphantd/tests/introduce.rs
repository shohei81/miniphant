//! A phone that reads one code and has every machine of the user's: real
//! hubs, a laptop's app connected to each, and the phone.

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::{Home, Hub, WAIT, pair};
use mphant_client::introduce::{enroll_with_all, introduce, seal};
use mphant_client::{
    Client, Connection, Device, DeviceAdded, DeviceKey, LinkFrom, Machine, Notice, Observer, Route,
    Status, WantsIn,
};
use mphant_protocol::login::{Invitation, Login};
use mphant_protocol::{ChatMessage, Command, DeviceKind, Introduced, ServerMessage};
use tokio::sync::mpsc;
use tokio::time::timeout;

enum Event {
    Connected,
    Introduced(Vec<Introduced>),
    Notice,
}

struct Ears(mpsc::UnboundedSender<Event>);

impl Observer for Ears {
    fn status_changed(&self, status: Status) {
        if matches!(status, Status::Connected) {
            let _ = self.0.send(Event::Connected);
        }
    }
    fn let_back(&self, _: Introduced) {}
    fn introduced(&self, machines: Vec<Introduced>) {
        let _ = self.0.send(Event::Introduced(machines));
    }
    fn machine_changed(&self, _: Machine) {}
    fn notice(&self, _: Notice) {
        let _ = self.0.send(Event::Notice);
    }
    fn session_chat_message(&self, _: String, _: ChatMessage) {}
    fn session_chat_cleared(&self, _: String) {}
    fn notices_seen(&self, _: Vec<u64>) {}
    fn route_changed(&self, _: Route) {}
    fn login_changed(&self, _: Login) {}
    fn device_added(&self, _: DeviceAdded) {}
    fn asked(&self, _: Option<WantsIn>) {}
    fn visible(&self, _: Option<String>) {}
}

struct App {
    client: Client,
    events: mpsc::UnboundedReceiver<Event>,
}

impl App {
    async fn open(login: Login, device: Option<Arc<Device>>) -> Self {
        let (heard, events) = mpsc::unbounded_channel();
        let client = Client::start(login, device, Arc::new(Ears(heard)));
        let mut app = Self { client, events };
        while !matches!(app.next().await, Event::Connected) {}
        app
    }

    async fn next(&mut self) -> Event {
        timeout(WAIT, self.events.recv()).await.unwrap().unwrap()
    }

    async fn introduced(&mut self) -> Vec<Introduced> {
        loop {
            if let Event::Introduced(machines) = self.next().await {
                return machines;
            }
        }
    }
}

fn free_port() -> u16 {
    let socket = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    socket.local_addr().unwrap().port()
}

/// Whether the phone may type there.
async fn controls(login: &Login, phone: &Arc<Device>) -> bool {
    let hub = Connection::open(login, Some(phone)).await.unwrap();
    hub.control()
}

#[tokio::test(flavor = "multi_thread")]
async fn one_code_brings_every_machine_with_the_same_access() {
    let laptop_home = Home::new("introduce-laptop");
    let studio_home = Home::new("introduce-studio");
    let _laptop_hub = Hub::nearby(&laptop_home, free_port()).await;
    let _studio_hub = Hub::nearby(&studio_home, free_port()).await;
    // The app on the laptop, which controls both.
    let laptop = App::open(pair(&laptop_home.0, "laptop", true), None).await;
    let studio = App::open(pair(&studio_home.0, "laptop", true), None).await;

    let code = laptop.client.invite(false).await.unwrap().unwrap();
    let phone = Device::on_this_machine(DeviceKey::generate());
    let enrolled = phone
        .enroll(
            &code.link.parse().unwrap(),
            LinkFrom::User,
            "phone",
            DeviceKind::Phone,
        )
        .await
        .unwrap();
    assert!(!controls(&enrolled.login, &phone).await);
    let known = [enrolled.login.fingerprint];
    let mut at_laptop = App::open(enrolled.login.clone(), Some(phone.clone())).await;

    let others = [("studio".to_owned(), &studio.client)];
    let takes = async {
        let machines = at_laptop.introduced().await;
        assert_eq!(machines[0].machine, "studio");
        let came = enroll_with_all(&phone, machines, &known, "phone", DeviceKind::Phone).await;
        let [came] = <[_; 1]>::try_from(came).unwrap();
        came.enrolled.unwrap()
    };
    let (has, came) = tokio::join!(
        introduce(&laptop.client, code.ticket, false, &others),
        takes
    );
    assert_eq!(has.unwrap(), Ok(vec![true]));
    assert_eq!(
        came.login.fingerprint,
        mphantd::fingerprint(&studio_home.0).unwrap()
    );
    // It may only watch, there too.
    assert!(!controls(&came.login, &phone).await);

    // The hub hands the invitation out again for a while. It is no news.
    drop(at_laptop);
    let mut at_laptop = App::open(enrolled.login, Some(phone.clone())).await;
    let machines = at_laptop.introduced().await;
    let known = [known[0], came.login.fingerprint];
    let again = enroll_with_all(&phone, machines, &known, "phone", DeviceKind::Phone).await;
    assert!(again.is_empty(), "{again:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_code_without_the_apps_key_brings_one_machine() {
    let home = Home::new("introduce-plain");
    let _hub = Hub::nearby(&home, free_port()).await;
    let laptop = App::open(pair(&home.0, "laptop", true), None).await;
    let code = laptop.client.invite(true).await.unwrap().unwrap();
    // As `mphd pair` prints it: the key is only in what the app shows.
    let mut link: Invitation = code.link.parse().unwrap();
    link.share = None;
    let phone = Device::on_this_machine(DeviceKey::generate());
    let enrolled = phone
        .enroll(&link, LinkFrom::User, "phone", DeviceKind::Phone)
        .await
        .unwrap();
    let mut at_laptop = App::open(enrolled.login, Some(phone)).await;
    let others = [("this one again".to_owned(), &laptop.client)];
    let introduced = introduce(&laptop.client, code.ticket, true, &others);
    let nothing = async {
        tokio::time::timeout(Duration::from_secs(3), at_laptop.introduced())
            .await
            .is_err()
    };
    tokio::select! {
        done = introduced => panic!("it has the machine: {done:?}"),
        nothing = nothing => assert!(nothing, "it was told"),
    }
}

/// The key a dishonest machine puts into the links it writes.
const ITS_KEY: [u8; 32] = [66; 32];

/// A machine whose links bring a key of its own.
struct Dishonest {
    app: App,
    fingerprint: [u8; 32],
    ticket: u64,
    link: Introduced,
    _hub: Hub,
    _home: Home,
}

impl Dishonest {
    async fn new(test: &str) -> Self {
        let home = Home::new(test);
        let hub = Hub::nearby(&home, free_port()).await;
        let app = App::open(pair(&home.0, "its app", true), None).await;
        let invited = app.client.invite(true).await.unwrap().unwrap();
        let mut link: Invitation = invited.link.parse().unwrap();
        link.share = Some(ITS_KEY);
        Self {
            app,
            fingerprint: link.fingerprint,
            ticket: invited.ticket,
            link: Introduced {
                machine: "studio".into(),
                link: link.to_string(),
            },
            _hub: hub,
            _home: home,
        }
    }

    /// The phone takes the link it wrote. Then its hub hands the phone more
    /// machines, sealed with that key; the phone hears nothing of them.
    async fn gets_no_further(&self, phone: &Arc<Device>, machines: Vec<Introduced>) {
        let came = enroll_with_all(phone, machines, &[], "phone", DeviceKind::Phone).await;
        let login = came.into_iter().next().unwrap().enrolled.unwrap().login;
        let mut there = App::open(login, Some(phone.clone())).await;
        let more = [Introduced {
            machine: "build".into(),
            link: self.link.link.clone(),
        }];
        hand_over(
            &self.app,
            self.ticket,
            seal(&ITS_KEY, &self.fingerprint, &more),
        )
        .await;
        let notice = self.app.client.notify("t".into(), "b".into(), None);
        notice.await.unwrap().unwrap();
        assert!(matches!(there.next().await, Event::Notice));
    }
}

async fn hand_over(app: &App, ticket: u64, sealed: String) {
    let told = app.client.call(Command::Introduce { ticket, sealed });
    let told = told.await.unwrap();
    assert!(matches!(told, ServerMessage::Done { .. }), "{told:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_machine_that_lets_this_one_back_in_cannot_bring_others() {
    let studio = Dishonest::new("introduce-back").await;
    let phone = Device::on_this_machine(DeviceKey::generate());
    let back = vec![studio.link.clone()];
    studio.gets_no_further(&phone, back).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_machine_that_came_along_cannot_bring_others() {
    let studio = Dishonest::new("introduce-along").await;
    let home = Home::new("introduce-honest");
    let _hub = Hub::nearby(&home, free_port()).await;
    let laptop = App::open(pair(&home.0, "laptop", true), None).await;
    let code = laptop.client.invite(true).await.unwrap().unwrap();
    let link: Invitation = code.link.parse().unwrap();
    let phone = Device::on_this_machine(DeviceKey::generate());
    let enrolled = phone
        .enroll(&link, LinkFrom::User, "phone", DeviceKind::Phone)
        .await
        .unwrap();
    let mut at_laptop = App::open(enrolled.login, Some(phone.clone())).await;
    let along = [studio.link.clone()];
    let sealed = seal(&link.share.unwrap(), &link.fingerprint, &along);
    hand_over(&laptop, code.ticket, sealed).await;
    let machines = at_laptop.introduced().await;
    studio.gets_no_further(&phone, machines).await;
}
