//! A phone that was paired with one machine is handed the user's others, by
//! hubs played here, not all of them honest.

mod common;

use std::sync::Arc;

use common::{Deaf, Hub, WAIT, Ws, done, request, send};
use mphant_client::introduce::introduce;
use mphant_client::{
    Client, Device, DeviceAdded, DeviceKey, Machine, Notice, Observer, Route, Status, WantsIn,
};
use mphant_protocol::login::{Address, Invitation, Login};
use mphant_protocol::{ChatMessage, Command, DeviceKind, Introduced, ServerMessage};
use tokio::sync::mpsc;
use tokio::time::timeout;

/// A connected machine, and the hub's end of its connection.
struct Played {
    client: Client,
    ws: Ws,
    fingerprint: [u8; 32],
}

impl Played {
    async fn new() -> Self {
        let hub = Hub::start().await;
        let client = Client::start(hub.login.clone(), None, Arc::new(Deaf));
        let ws = hub.accept().await;
        let fingerprint = hub.login.fingerprint;
        Self {
            client,
            ws,
            fingerprint,
        }
    }
}

/// An invitation to the hub with this certificate, with a key of the hub's
/// own choosing in it, which it would like to be used.
fn link(fingerprint: [u8; 32]) -> Invitation {
    Invitation {
        fingerprint,
        ticket: [2; 16],
        address: Address {
            port: 4748,
            name: None,
            ips: vec!["192.168.1.20".parse().unwrap()],
        },
        share: Some([66; 32]),
    }
}

/// Lets a device in with the invitation `ticket`.
async fn invite(ws: &mut Ws, ticket: u64, link: &Invitation) {
    let asked = request(ws).await;
    assert_eq!(asked.command, Command::Invite { control: false });
    let invited = ServerMessage::Invited {
        id: asked.id,
        ticket,
        link: link.to_string(),
        until: 0,
    };
    send(ws, &invited).await;
}

async fn added(ws: &mut Ws, ticket: u64) {
    let added = ServerMessage::DeviceAdded {
        name: "phone".into(),
        kind: DeviceKind::Phone,
        ticket: Some(ticket),
        joining: None,
    };
    send(ws, &added).await;
}

async fn refuse(ws: &mut Ws, id: u64) {
    let message = "no".into();
    send(
        ws,
        &ServerMessage::Failed {
            id,
            message,
            why: None,
        },
    )
    .await;
}

fn named<'a>(clients: &[(&str, &'a Client)]) -> Vec<(String, &'a Client)> {
    clients
        .iter()
        .map(|&(name, client)| (name.to_owned(), client))
        .collect()
}

/// Shows a code of the laptop's, with the ticket 3.
async fn code(laptop: &Client, at_laptop: &mut Ws, fingerprint: [u8; 32]) -> Invitation {
    let link = link(fingerprint);
    let (invited, ()) = tokio::join!(laptop.invite(false), invite(at_laptop, 3, &link));
    let invited = invited.unwrap().unwrap();
    assert_eq!(invited.ticket, 3);
    invited.link.parse().unwrap()
}

#[tokio::test]
async fn the_phone_gets_the_machines_that_invite_it_and_the_app_hears_which_it_took() {
    let mut laptop = Played::new().await;
    let mut studio = Played::new().await;
    let mut watched = Played::new().await;
    let shown = code(&laptop.client, &mut laptop.ws, laptop.fingerprint).await;
    // The key in the code is the app's, not what the hub would have.
    assert!(shown.share.is_some() && shown.share != Some([66; 32]));
    let others = named(&[("watched", &watched.client), ("studio", &studio.client)]);
    let hubs = async {
        // This app may only watch there: it cannot invite anybody.
        let asked = request(&mut watched.ws).await;
        refuse(&mut watched.ws, asked.id).await;
        invite(&mut studio.ws, 7, &link(studio.fingerprint)).await;
        let told = request(&mut laptop.ws).await;
        assert!(
            matches!(told.command, Command::Introduce { ticket: 3, .. }),
            "{told:?}"
        );
        send(&mut laptop.ws, &done(told.id)).await;
        // Another code that is on show there is another device's.
        added(&mut studio.ws, 6).await;
        added(&mut studio.ws, 7).await;
    };
    let (came, ()) = tokio::join!(introduce(&laptop.client, 3, false, &others), hubs);
    assert_eq!(came.unwrap(), Ok(vec![false, true]));
}

#[tokio::test]
async fn invitations_nobody_can_be_told_of_are_taken_back() {
    let mut laptop = Played::new().await;
    let mut studio = Played::new().await;
    code(&laptop.client, &mut laptop.ws, laptop.fingerprint).await;
    let others = named(&[("studio", &studio.client)]);
    let hubs = async {
        invite(&mut studio.ws, 7, &link(studio.fingerprint)).await;
        let told = request(&mut laptop.ws).await;
        refuse(&mut laptop.ws, told.id).await;
        let closed = request(&mut studio.ws).await;
        assert_eq!(closed.command, Command::CloseInvite { ticket: 7 });
        send(&mut studio.ws, &done(closed.id)).await;
    };
    let (came, ()) = tokio::join!(introduce(&laptop.client, 3, false, &others), hubs);
    assert_eq!(came.unwrap(), Err("no".into()));
}

#[tokio::test]
async fn a_ticket_this_app_showed_no_code_for_gets_nothing() {
    let laptop = Played::new().await;
    let studio = Played::new().await;
    let others = named(&[("studio", &studio.client)]);
    // No hub is even asked: nobody would answer here.
    let came = timeout(WAIT, introduce(&laptop.client, 3, true, &others));
    assert!(came.await.expect("a hub was asked").unwrap().is_err());
}

#[tokio::test]
async fn a_code_that_leads_to_another_hub_is_not_shown() {
    let mut laptop = Played::new().await;
    let invited = laptop.client.invite(false);
    let elsewhere = link([9; 32]);
    let (invited, ()) = tokio::join!(invited, invite(&mut laptop.ws, 3, &elsewhere));
    assert!(invited.is_err());
}

enum Heard {
    Introduced,
    Notice,
}

struct Ears(mpsc::UnboundedSender<Heard>);

impl Observer for Ears {
    fn introduced(&self, _: Vec<Introduced>) {
        let _ = self.0.send(Heard::Introduced);
    }
    fn notice(&self, _: Notice) {
        let _ = self.0.send(Heard::Notice);
    }
    fn status_changed(&self, _: Status) {}
    fn machine_changed(&self, _: Machine) {}
    fn session_chat_message(&self, _: String, _: ChatMessage) {}
    fn session_chat_cleared(&self, _: String) {}
    fn notices_seen(&self, _: Vec<u64>) {}
    fn route_changed(&self, _: Route) {}
    fn login_changed(&self, _: Login) {}
    fn device_added(&self, _: DeviceAdded) {}
    fn let_back(&self, _: Introduced) {}
    fn asked(&self, _: Option<WantsIn>) {}
    fn visible(&self, _: Option<String>) {}
}

#[tokio::test]
async fn the_app_hears_nothing_of_introductions_a_hub_made_up() {
    let hub = Hub::start().await;
    let (heard, mut events) = mpsc::unbounded_channel();
    let device = Device::new(DeviceKey::generate());
    let _client = Client::start(hub.login.clone(), Some(device), Arc::new(Ears(heard)));
    let mut ws = hub.accept().await;
    let sealed = "bWFkZSB1cCBieSB0aGUgaHViLCB3aXRoIG5vIGtleSBhdCBhbGw=".into();
    send(&mut ws, &ServerMessage::Introduced { sealed }).await;
    let notice = ServerMessage::Notice {
        id: 1,
        session: None,
        title: "t".into(),
        body: "b".into(),
        returned: None,
    };
    send(&mut ws, &notice).await;
    let first = timeout(WAIT, events.recv()).await.unwrap().unwrap();
    assert!(matches!(first, Heard::Notice));
}
