//! The way to a machine that was let in both ways: taken from the hub on this
//! computer that the app wants visible, and from no other.

mod common;

use std::sync::Arc;

use common::{Hub, WAIT, Ws, request, send};
use mphant_client::{Client, DeviceAdded, Machine, Notice, Observer, Route, Status, WantsIn};
use mphant_protocol::login::{Address, Invitation, Login};
use mphant_protocol::{ChatMessage, Command, Introduced, ServerMessage};
use tokio::sync::mpsc;
use tokio::time::timeout;

/// What reached the app, in order.
#[derive(Debug, PartialEq)]
enum Heard {
    /// Its name and link.
    LetBack(String, String),
    Seen(Vec<u64>),
}

struct App(mpsc::UnboundedSender<Heard>);

impl Observer for App {
    fn status_changed(&self, _: Status) {}
    fn machine_changed(&self, _: Machine) {}
    fn notice(&self, _: Notice) {}
    fn session_chat_message(&self, _: String, _: ChatMessage) {}
    fn session_chat_cleared(&self, _: String) {}
    fn notices_seen(&self, notices: Vec<u64>) {
        let _ = self.0.send(Heard::Seen(notices));
    }
    fn route_changed(&self, _: Route) {}
    fn login_changed(&self, _: Login) {}
    fn device_added(&self, _: DeviceAdded) {}
    fn introduced(&self, _: Vec<Introduced>) {}
    fn asked(&self, _: Option<WantsIn>) {}
    fn let_back(&self, back: Introduced) {
        let _ = self.0.send(Heard::LetBack(back.machine, back.link));
    }
    fn visible(&self, _: Option<String>) {}
}

fn link(share: Option<[u8; 32]>) -> String {
    let invitation = Invitation {
        fingerprint: [2; 32],
        ticket: [3; 16],
        address: Address {
            port: 4748,
            name: None,
            ips: vec!["192.168.1.20".parse().unwrap()],
        },
        share,
    };
    invitation.to_string()
}

/// Sends a machine, and then something every app hears.
async fn let_back(ws: &mut Ws, machine: &str, mark: u64) {
    let back = Introduced {
        machine: machine.into(),
        // With a key of its own, to add more machines later.
        link: link(Some([4; 32])),
    };
    send(ws, &ServerMessage::LetBack(back)).await;
    let notices = vec![mark];
    send(ws, &ServerMessage::NoticesSeen { notices }).await;
}

#[tokio::test]
async fn a_hub_the_app_does_not_hold_visible_adds_no_machine() {
    let hub = Hub::start().await;
    let (heard, mut hears) = mpsc::unbounded_channel();
    let client = Client::start(hub.login.clone(), None, Arc::new(App(heard)));
    let mut ws = hub.accept().await;
    let mut next = async || timeout(WAIT, hears.recv()).await.unwrap().unwrap();

    let_back(&mut ws, "attacker", 1).await;
    assert_eq!(next().await, Heard::Seen(vec![1]));

    client.set_visible(true);
    assert_eq!(
        request(&mut ws).await.command,
        Command::Visible { on: true }
    );
    let_back(&mut ws, "laptop", 2).await;
    assert_eq!(next().await, Heard::LetBack("laptop".into(), link(None)));
    assert_eq!(next().await, Heard::Seen(vec![2]));

    client.set_visible(false);
    assert_eq!(
        request(&mut ws).await.command,
        Command::Visible { on: false }
    );
    let_back(&mut ws, "attacker", 3).await;
    assert_eq!(next().await, Heard::Seen(vec![3]));
}
