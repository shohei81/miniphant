//! What a hub played here says of a device that came with the app's code.

mod common;

use std::sync::Arc;

use common::{Hub, WAIT, Ws, request, send};
use mphant_client::circle::{Circle, CircleSink, Joining, OwnDevice, Signer, What};
use mphant_client::introduce::joining;
use mphant_client::{
    Client, Device, DeviceAdded, DeviceKey, Enrolled, Machine, Notice, Observer, Route, Status,
    WantsIn,
};
use mphant_protocol::circle::{Entry, Fingerprint, Joiner, Joining as Said, LoginKey};
use mphant_protocol::login::{Address, Invitation, Login};
use mphant_protocol::{ChatMessage, Command, DeviceKind, Introduced, ServerMessage};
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

struct Quiet;

impl CircleSink for Quiet {
    fn save(&self, _: String) {}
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
    circle: Circle,
    ws: Ws,
    hub: [u8; 32],
    added: mpsc::UnboundedReceiver<u64>,
}

impl Played {
    async fn new() -> Self {
        let hub = Hub::start().await;
        let (heard, added) = mpsc::unbounded_channel();
        let client = Client::start(hub.login.clone(), None, Arc::new(Ears(heard)));
        let own = OwnDevice {
            name: "Air".into(),
            kind: DeviceKind::Computer,
            hub: None,
        };
        let device = Device::new(DeviceKey::generate());
        let circle = Circle::new(device, own, None, [], Arc::new(Quiet));
        Self {
            client: Arc::new(client),
            circle,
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
            let asked = request(&mut self.ws).await;
            assert_eq!(asked.command, Command::Invite { control });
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
    (login, joiner)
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
