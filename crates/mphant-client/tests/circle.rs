//! What a hub played here says of a device that came with the app's code.

mod common;

use std::sync::{Arc, Mutex};

use common::{Deaf, Hub, WAIT, Ws, done, request, send};
use mphant_client::circle::{Circle, CircleSink, Joining, OwnDevice, Signer, What};
use mphant_client::introduce::joining;
use mphant_client::{
    Client, Device, DeviceAdded, DeviceKey, Enrolled, Machine, Notice, Observer, Route, Status,
    WantsIn,
};
use mphant_protocol::circle::{Entry, Fingerprint, Joiner, Joining as Said, LoginKey};
use mphant_protocol::login::{Address, Invitation, Login};
use mphant_protocol::{
    ChatMessage, Command, DeviceInfo, DeviceKind, Introduced, Request, ServerMessage,
};
use tokio::sync::mpsc;
use tokio::time::timeout;

struct Ears(mpsc::UnboundedSender<u64>);

impl Observer for Ears {
    fn device_added(&self, added: DeviceAdded) {
        let _ = self.0.send(added.ticket.unwrap());
    }
    fn status_changed(&self, _: Status) {}
    fn machine_changed(&self, _: Machine) {}
    fn notice(&self, _: Notice) {}
    fn session_chat_message(&self, _: String, _: ChatMessage) {}
    fn session_chat_cleared(&self, _: String) {}
    fn notices_seen(&self, _: Vec<u64>) {}
    fn route_changed(&self, _: Route) {}
    fn login_changed(&self, _: Login) {}
    fn introduced(&self, _: Vec<Introduced>) {}
    fn asked(&self, _: Option<WantsIn>) {}
    fn let_back(&self, _: Introduced) {}
    fn visible(&self, _: Option<String>) {}
}

/// Tells nobody; it saves when the lock is free.
struct Quiet(Arc<Mutex<()>>);

impl CircleSink for Quiet {
    fn save(&self, _: String) {
        drop(self.0.lock().unwrap());
    }
    fn changed(&self) {}
    fn came(&self, _: Enrolled, _: Option<String>) {}
    fn gone(&self, _: Vec<Fingerprint>) {}
    fn removed(&self, _: Option<String>) {}
    fn shut_out(&self, _: Fingerprint, _: Option<String>) {}
    fn asks_to_join(&self, _: Joining) {}
}

/// An app and the hub it shows codes of.
struct Played {
    client: Arc<Client>,
    circle: Arc<Circle>,
    saves: Arc<Mutex<()>>,
    ws: Ws,
    hub: [u8; 32],
    added: mpsc::UnboundedReceiver<u64>,
}

impl Played {
    async fn new() -> Self {
        Self::of(false).await
    }

    /// `own` when the app runs on the hub's machine.
    async fn of(own: bool) -> Self {
        let hub = Hub::start().await;
        let (heard, added) = mpsc::unbounded_channel();
        let client = Client::start(hub.login.clone(), None, Arc::new(Ears(heard)));
        let own = OwnDevice {
            name: "Air".into(),
            kind: DeviceKind::Computer,
            hub: own.then_some(Fingerprint(hub.login.fingerprint)),
        };
        let device = Device::new(DeviceKey::generate());
        let saves = Arc::<Mutex<()>>::default();
        let circle = Circle::new(device, own, None, [], Arc::new(Quiet(saves.clone())));
        Self {
            client: Arc::new(client),
            circle: Arc::new(circle),
            saves,
            ws: hub.accept().await,
            hub: hub.login.fingerprint,
            added,
        }
    }

    /// The key in a code this app shows, with the hub's `ticket`.
    async fn code(&mut self, ticket: u64, control: bool) -> [u8; 32] {
        let link = Invitation {
            fingerprint: self.hub,
            ticket: [2; 16],
            address: Address {
                port: 4748,
                name: None,
                ips: vec!["192.168.1.20".parse().unwrap()],
            },
            share: None,
        };
        let answers = async {
            let asked = loop {
                let asked = request(&mut self.ws).await;
                if asked.command == (Command::Invite { control }) {
                    break asked;
                }
                says(&mut self.ws, &asked).await;
            };
            let invited = ServerMessage::Invited {
                id: asked.id,
                ticket,
                link: link.to_string(),
                until: 0,
            };
            send(&mut self.ws, &invited).await;
        };
        let (invited, ()) = tokio::join!(self.client.invite(control), answers);
        let link: Invitation = invited.unwrap().unwrap().link.parse().unwrap();
        link.share.unwrap()
    }

    /// What the app asks its user when the hub says that.
    async fn asks(&mut self, ticket: u64, joining: &Said) -> Option<String> {
        let added = ServerMessage::DeviceAdded {
            name: "Shohei's iPhone".into(),
            kind: DeviceKind::Phone,
            ticket: Some(ticket),
            joining: Some(joining.clone()),
        };
        send(&mut self.ws, &added).await;
        let heard = timeout(WAIT, self.added.recv()).await.unwrap();
        assert_eq!(heard, Some(ticket));
        let asks = self.circle.asks(&self.client, ticket)?;
        Some(asks.name)
    }
}

fn joiner(name: &str) -> (LoginKey, Joiner) {
    let (login, joiner, _) = signing_joiner(name);
    (login, joiner)
}

fn signing_joiner(name: &str) -> (LoginKey, Joiner, Signer) {
    let device = Device::new(DeviceKey::generate());
    let me = Signer::generate();
    let login = LoginKey(device.id());
    let card = What::Card {
        login,
        login_sig: device.sign_for(&me.id()),
        name: name.into(),
        kind: DeviceKind::Phone,
        hub: None,
    };
    let joiner = Joiner {
        name: name.into(),
        kind: DeviceKind::Phone,
        card: me.say(1, card),
    };
    (login, joiner, me)
}

#[tokio::test]
async fn no_hub_can_have_the_app_take_a_device_for_the_users() {
    let mut app = Played::new().await;
    let share = app.code(1, true).await;
    let other = app.code(2, true).await;
    let watch = app.code(3, false).await;
    let (login, phone) = joiner("phone");
    let (_, stranger) = joiner("stranger");
    let hub = app.hub;
    let right = joining(&share, &hub, &login, &phone);
    let changed = |said: String| Said {
        said,
        ..right.clone()
    };
    let another_card = Joiner {
        card: stranger.card.clone(),
        ..phone.clone()
    };
    let unsigned = Joiner {
        card: Entry {
            sig: String::new(),
            ..phone.card.clone()
        },
        ..phone.clone()
    };
    let elsewhere = LoginKey([3; 32]);
    for (what, ticket, lie) in [
        (
            "a key no code has",
            1,
            joining(&[7; 32], &hub, &login, &phone),
        ),
        (
            "another code's proof",
            1,
            joining(&other, &hub, &login, &phone),
        ),
        ("another ticket", 2, right.clone()),
        (
            "a code for another hub",
            1,
            joining(&share, &[9; 32], &login, &phone),
        ),
        (
            "a login key not on the card",
            1,
            joining(&share, &hub, &elsewhere, &phone),
        ),
        (
            "a changed letter",
            1,
            changed(right.said.replacen("phone", "Phone", 1)),
        ),
        (
            "another's card",
            1,
            changed(serde_json::to_string(&another_card).unwrap()),
        ),
        ("no signature", 1, joining(&share, &hub, &login, &unsigned)),
        (
            "a code to watch only",
            3,
            joining(&watch, &hub, &login, &phone),
        ),
        ("a ticket of no code", 4, right.clone()),
    ] {
        assert_eq!(app.asks(ticket, &lie).await, None, "{what}");
    }
    // The name is the device's own word, and not the hub's.
    assert_eq!(app.asks(1, &right).await.as_deref(), Some("phone"));
    // One code, one device.
    let (login, second) = joiner("second");
    let second = joining(&share, &hub, &login, &second);
    assert_eq!(app.asks(1, &second).await.as_deref(), Some("phone"));
    assert!(app.circle.devices().is_empty());
}

/// What a hub of this version says to an app whose devices it does not know.
async fn says(ws: &mut Ws, asked: &Request) {
    let book = |member| ServerMessage::Book {
        id: Some(asked.id),
        entries: Vec::new(),
        member,
        may_share: true,
        address: None,
        gone: None,
        out: false,
    };
    let said = match &asked.command {
        Command::Book { .. } => book(false),
        Command::Trust { .. } => book(true),
        _ => done(asked.id),
    };
    send(ws, &said).await;
}

#[tokio::test]
async fn an_earlier_hub_is_shared_with_a_code_and_told_whom_to_forget() {
    let mut app = Played::new().await;
    let earlier = Hub::start().await;
    let old = Client::start(earlier.login.clone(), None, Arc::new(Deaf));
    let old = Arc::new(old);
    app.circle.attach(&old);
    let mut ws = earlier.accept_as(21).await;
    let says_its_name = ServerMessage::Sessions {
        machine: "server".into(),
        sessions: Vec::new(),
    };
    send(&mut ws, &says_its_name).await;
    let share = app.code(1, true).await;
    app.circle.attach(&app.client);
    let (login, phone) = joiner("phone");
    let said = joining(&share, &app.hub, &login, &phone);
    assert_eq!(app.asks(1, &said).await.as_deref(), Some("phone"));
    let named = async {
        while app.circle.asks(&app.client, 1).unwrap().machines != ["server"] {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    };
    timeout(WAIT, named).await.unwrap();

    let hands_over = async {
        loop {
            let asked = request(&mut app.ws).await;
            says(&mut app.ws, &asked).await;
            if let Command::Introduce { ticket, sealed } = asked.command {
                return (ticket, sealed);
            }
        }
    };
    let invites = async {
        let asked = request(&mut ws).await;
        assert_eq!(asked.command, Command::Invite { control: true });
        let invited = ServerMessage::Invited {
            id: asked.id,
            ticket: 7,
            link: "a link".into(),
            until: 0,
        };
        send(&mut ws, &invited).await;
    };
    let joins = app.circle.joins(&app.client, 1);
    let (joins, (ticket, sealed), ()) = tokio::join!(joins, hands_over, invites);
    joins.unwrap().unwrap();
    assert_eq!(ticket, 1);
    assert!(!sealed.contains("a link"), "the hub reads it");
    let devices = app.circle.devices();
    assert_eq!(devices.len(), 2);

    // Out again: the earlier hub knows no more than that it was paired.
    let phone = devices.into_iter().find(|device| !device.this).unwrap();
    app.circle.remove_device(phone.id, &[], false).unwrap();
    let asked = request(&mut ws).await;
    assert_eq!(asked.command, Command::Devices);
    let named = |name: &str, id: &str| {
        let device = serde_json::json!({
            "name": name, "control": true, "connected": false, "kind": "phone", "id": id,
        });
        serde_json::from_value::<DeviceInfo>(device).unwrap()
    };
    let listed = ServerMessage::Devices {
        id: asked.id,
        devices: vec![
            named("other", "00"),
            named("called otherwise", &phone.info_id),
        ],
    };
    send(&mut ws, &listed).await;
    let asked = request(&mut ws).await;
    let name = "called otherwise".to_owned();
    assert_eq!(asked.command, Command::RevokeDevice { name });
}

/// The phone that scanned the first code joins the app's devices.
async fn joined(app: &mut Played) {
    app.circle.attach(&app.client);
    joins(app, 1, "phone").await;
}

/// Another one does; returns how it signs.
async fn joins(app: &mut Played, ticket: u64, name: &str) -> Signer {
    let share = app.code(ticket, true).await;
    let (login, new, me) = signing_joiner(name);
    let said = joining(&share, &app.hub, &login, &new);
    assert_eq!(app.asks(ticket, &said).await.as_deref(), Some(name));
    let hands_over = async {
        loop {
            let asked = request(&mut app.ws).await;
            says(&mut app.ws, &asked).await;
            if matches!(asked.command, Command::Introduce { .. }) {
                return;
            }
        }
    };
    let (joins, ()) = tokio::join!(app.circle.joins(&app.client, ticket), hands_over);
    joins.unwrap().unwrap();
    me
}

#[tokio::test]
async fn what_is_said_while_a_hub_answers_is_told_next() {
    let mut app = Played::of(true).await;
    joined(&mut app).await;
    let mut known: Vec<Entry> = Vec::new();
    let own = |name: &str| OwnDevice {
        name: name.into(),
        kind: DeviceKind::Computer,
        hub: Some(Fingerprint(app.hub)),
    };
    let told = async {
        loop {
            let asked = request(&mut app.ws).await;
            let Command::Book { entries, .. } = asked.command else {
                says(&mut app.ws, &asked).await;
                continue;
            };
            let news = entries.unwrap_or_default();
            let has = |what: &str| news.iter().any(|one| one.said.contains(what));
            if has("desk") {
                return;
            }
            // First something that is told alone, and more while it is.
            if has("laptop") {
                app.circle.set_own(own("desk"));
            }
            let has_all = has("machine");
            known.extend(news);
            let book = ServerMessage::Book {
                id: Some(asked.id),
                entries: known.clone(),
                member: true,
                may_share: true,
                address: None,
                gone: None,
                out: false,
            };
            send(&mut app.ws, &book).await;
            if has_all {
                app.circle.set_own(own("laptop"));
            }
        }
    };
    timeout(WAIT, told).await.expect("the hub never heard it");
}

#[tokio::test]
async fn a_hub_that_is_not_the_users_is_told_nothing_of_them() {
    let mut app = Played::new().await;
    joined(&mut app).await;
    let friends = Hub::start().await;
    let client = Client::start(friends.login.clone(), None, Arc::new(Deaf));
    let client = Arc::new(client);
    app.circle.attach(&client);
    let mut ws = friends.accept().await;
    let asks = async {
        loop {
            let asked = request(&mut ws).await;
            let Command::Book { entries: None, .. } = asked.command else {
                panic!("{asked:?}");
            };
            let book = ServerMessage::Book {
                id: Some(asked.id),
                entries: Vec::new(),
                member: false,
                may_share: false,
                address: None,
                gone: None,
                out: false,
            };
            send(&mut ws, &book).await;
        }
    };
    // It has asked by then, and has nothing more to say.
    let quiet = std::time::Duration::from_secs(1);
    assert!(timeout(quiet, asks).await.is_err());
}

/// The next request the app has for its hub that is `wanted`; what comes before
/// is answered.
async fn until(ws: &mut Ws, wanted: impl Fn(&Command) -> bool) -> Request {
    loop {
        let asked = request(ws).await;
        if wanted(&asked.command) {
            return asked;
        }
        says(ws, &asked).await;
    }
}

fn is_trust(command: &Command) -> bool {
    matches!(command, Command::Trust { .. })
}

fn hands_over(command: &Command) -> bool {
    matches!(
        command,
        Command::Book {
            entries: Some(_),
            ..
        }
    )
}

/// The hub, told to forget everybody, hears nothing more of them.
async fn is_left_alone(ws: &mut Ws) {
    let forgets = until(ws, |command| {
        assert!(!is_trust(command), "{command:?}");
        *command == Command::Distrust
    });
    let forgets = forgets.await;
    says(ws, &forgets).await;
    let hears = until(ws, |command| is_trust(command) || hands_over(command));
    let quiet = std::time::Duration::from_secs(1);
    let heard = timeout(quiet, hears).await;
    assert!(heard.is_err(), "{heard:?}");
}

/// The app was to have its hub trust the others, and the answer comes when this
/// device has left them.
#[tokio::test]
async fn a_hub_that_answers_whoever_left_trusts_nobody_again() {
    let mut app = Played::of(true).await;
    joined(&mut app).await;
    // It says again that it knows nobody.
    let held = {
        app.circle.set_own(own(&app, "laptop"));
        until(&mut app.ws, is_trust).await
    };
    let leaves = async {
        // The word that it leaves comes after what is under way.
        let bye = until(&mut app.ws, hands_over).await;
        says(&mut app.ws, &bye).await;
    };
    tokio::join!(app.circle.leave(), leaves);
    assert!(app.circle.devices().is_empty());
    says(&mut app.ws, &held).await;
    is_left_alone(&mut app.ws).await;
}

/// The hub says that it knows nobody while the device leaves.
#[tokio::test]
async fn nobody_is_shared_with_while_a_device_leaves() {
    let mut app = Played::of(true).await;
    joined(&mut app).await;
    app.circle.set_own(own(&app, "laptop"));
    let held = until(&mut app.ws, |command| {
        matches!(command, Command::Book { .. })
    })
    .await;
    let leaves = async {
        let bye = until(&mut app.ws, hands_over).await;
        says(&mut app.ws, &held).await;
        // What follows from that, before the device is alone.
        let quiet = std::time::Duration::from_millis(500);
        let shares = timeout(quiet, until(&mut app.ws, is_trust)).await;
        assert!(shares.is_err(), "{shares:?}");
        says(&mut app.ws, &bye).await;
    };
    tokio::join!(app.circle.leave(), leaves);
    is_left_alone(&mut app.ws).await;
}

#[tokio::test]
async fn starting_over_ends_when_the_device_leaves() {
    let mut app = Played::of(true).await;
    joined(&mut app).await;
    let leaves = async {
        let held = until(&mut app.ws, |command| *command == Command::Distrust).await;
        let bye = async {
            let bye = until(&mut app.ws, hands_over).await;
            says(&mut app.ws, &bye).await;
        };
        tokio::join!(app.circle.leave(), bye);
        says(&mut app.ws, &held).await;
        is_left_alone(&mut app.ws).await;
    };
    let (again, ()) = tokio::join!(app.circle.start_over(&app.client), leaves);
    assert!(again.unwrap().is_err());
}

/// Another hub says so, while the app's own has not answered yet.
#[tokio::test]
async fn a_hub_that_answers_whoever_was_removed_trusts_nobody_again() {
    let mut app = Played::of(true).await;
    app.circle.attach(&app.client);
    let phone = joins(&mut app, 1, "phone").await;
    let me = app.circle.devices()[0].id;
    let other = Hub::start().await;
    let client = Client::start(other.login.clone(), None, Arc::new(Deaf));
    let client = Arc::new(client);
    app.circle.attach(&client);
    let mut ws = other.accept().await;
    app.circle.set_own(own(&app, "laptop"));
    let held = until(&mut app.ws, is_trust).await;
    // It hears the other once that has answered.
    let answers = async {
        loop {
            let asked = request(&mut ws).await;
            says(&mut ws, &asked).await;
        }
    };
    let quiet = std::time::Duration::from_millis(500);
    assert!(timeout(quiet, answers).await.is_err());
    let gone = What::Gone {
        id: me,
        login: None,
    };
    let removed = ServerMessage::Book {
        id: None,
        entries: vec![phone.say(2, gone)],
        member: false,
        may_share: false,
        address: None,
        gone: None,
        out: false,
    };
    send(&mut ws, &removed).await;
    let alone = async {
        while !app.circle.devices().is_empty() {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    };
    timeout(WAIT, alone).await.expect("it was not heard");
    says(&mut app.ws, &held).await;
    is_left_alone(&mut app.ws).await;
}

fn own(app: &Played, name: &str) -> OwnDevice {
    OwnDevice {
        name: name.into(),
        kind: DeviceKind::Computer,
        hub: Some(Fingerprint(app.hub)),
    }
}

/// A second device is removed while an earlier hub is asked who is paired.
#[tokio::test]
async fn an_earlier_hub_hears_of_all_that_were_removed() {
    let mut app = Played::new().await;
    let earlier = Hub::start().await;
    let old = Client::start(earlier.login.clone(), None, Arc::new(Deaf));
    let old = Arc::new(old);
    app.circle.attach(&app.client);
    joins(&mut app, 1, "phone").await;
    joins(&mut app, 2, "pad").await;
    app.circle.attach(&old);
    let mut ws = earlier.accept_as(21).await;
    let others = app.circle.devices().split_off(1);
    app.circle.remove_device(others[0].id, &[], false).unwrap();
    let asked = until(&mut ws, |command| *command == Command::Devices).await;
    app.circle.remove_device(others[1].id, &[], false).unwrap();
    let devices: Vec<DeviceInfo> = others
        .iter()
        .map(|one| {
            let device = serde_json::json!({
                "name": one.name, "control": true, "connected": false,
                "kind": "phone", "id": one.info_id,
            });
            serde_json::from_value(device).unwrap()
        })
        .collect();
    let mut left: Vec<String> = others.into_iter().map(|one| one.name).collect();
    let mut asked = Some(asked);
    while !left.is_empty() {
        let next = match asked.take() {
            Some(asked) => asked,
            None => request(&mut ws).await,
        };
        if let Command::RevokeDevice { name } = &next.command {
            left.retain(|one| one != name);
        }
        let id = next.id;
        let devices = devices.clone();
        send(&mut ws, &ServerMessage::Devices { id, devices }).await;
    }
}

/// The hub could not do it this time, for want of open files say.
#[tokio::test]
async fn a_hub_that_could_not_trust_the_others_is_asked_again() {
    let mut app = Played::of(true).await;
    joined(&mut app).await;
    app.circle.set_own(own(&app, "laptop"));
    let asked = until(&mut app.ws, is_trust).await;
    let failed = ServerMessage::Failed {
        id: asked.id,
        message: "too many open files".into(),
        why: None,
    };
    send(&mut app.ws, &failed).await;
    until(&mut app.ws, is_trust).await;
}

/// The app gives the machine to the circle while that is busy with another
/// change, and the machine is connected already.
#[tokio::test(flavor = "multi_thread")]
async fn a_machine_that_is_connected_when_it_comes_is_asked() {
    let mut app = Played::of(true).await;
    joined(&mut app).await;
    let other = Hub::start().await;
    let client = Client::start(other.login.clone(), None, Arc::new(Deaf));
    let client = Arc::new(client);
    let mut ws = other.accept().await;
    let while_ago = || std::thread::sleep(std::time::Duration::from_millis(300));
    while_ago();
    let own = own(&app, "laptop");
    let (circle, saves) = (app.circle.clone(), app.saves.clone());
    let busy = tokio::task::spawn_blocking(move || {
        let held = saves.lock().unwrap();
        std::thread::scope(|threads| {
            threads.spawn(|| circle.set_own(own));
            while_ago();
            let runtime = tokio::runtime::Handle::current();
            let (circle, client) = (&circle, &client);
            threads.spawn(move || {
                let _runtime = runtime.enter();
                circle.attach(client);
            });
            while_ago();
            drop(held);
        });
        client
    });
    let _client = busy.await.unwrap();
    let asked = request(&mut ws).await;
    assert!(matches!(asked.command, Command::Book { .. }), "{asked:?}");
}

/// The user shut the app out at its own machine.
#[tokio::test]
async fn a_hub_the_app_is_out_at_is_asked_again_only_when_the_user_starts_over() {
    let mut app = Played::of(true).await;
    joined(&mut app).await;
    app.circle.set_own(own(&app, "laptop"));
    let asked = until(&mut app.ws, is_trust).await;
    assert!(matches!(
        asked.command,
        Command::Trust {
            start_over: false,
            ..
        }
    ));
    let out = ServerMessage::Book {
        id: Some(asked.id),
        entries: Vec::new(),
        member: false,
        may_share: true,
        address: None,
        gone: None,
        out: true,
    };
    send(&mut app.ws, &out).await;
    let quiet = std::time::Duration::from_secs(3);
    let heard = timeout(quiet, until(&mut app.ws, is_trust)).await;
    assert!(heard.is_err(), "{heard:?}");

    let hub = async {
        let asked = until(&mut app.ws, is_trust).await;
        says(&mut app.ws, &asked).await;
        asked.command
    };
    let (again, asked) = tokio::join!(app.circle.start_over(&app.client), hub);
    again.unwrap().unwrap();
    assert!(matches!(
        asked,
        Command::Trust {
            start_over: true,
            ..
        }
    ));
}
