//! An app hands a new device its other machines.

#[path = "../../mphant-client/tests/common/mod.rs"]
mod common;
mod foreign;

use std::sync::{Arc, mpsc};

use common::{WAIT, Ws, done, request, send};
use foreign::from_the_app;
use mphant_client::WantsIn;
use mphant_ffi::{
    Device, DeviceAdded, Hub, HubObserver, Machine, Notice, Route, Status, generate_device_key,
};
use mphant_protocol::login::{Address, Invitation};
use mphant_protocol::{Command, DeviceKind, Introduced, ServerMessage};

/// Hears when the machine's name is known.
struct Named(mpsc::Sender<()>);

impl HubObserver for Named {
    fn status_changed(&self, _: Status) {}
    fn route_changed(&self, _: Route) {}
    fn machine_changed(&self, _: Machine) {
        let _ = self.0.send(());
    }
    fn notice(&self, _: Notice) {}
    fn notices_seen(&self, _: Vec<u64>) {}
    fn login_changed(&self, _: String) {}
    fn device_added(&self, _: DeviceAdded) {}
    fn introduced(&self, _: Vec<Introduced>) {}
    fn let_back(&self, _: Introduced) {}
    fn asked(&self, _: Option<WantsIn>) {}
    fn visible(&self, _: Option<String>) {}
}

async fn machine(name: &str) -> (Arc<Hub>, Ws, Invitation) {
    let played = common::Hub::start().await;
    let device = Device::new(generate_device_key()).unwrap();
    let (named, heard) = mpsc::channel();
    let hub = Hub::connect(played.login.to_string(), device, Arc::new(Named(named))).unwrap();
    let mut ws = played.accept().await;
    let sessions = ServerMessage::Sessions {
        machine: name.into(),
        sessions: Vec::new(),
    };
    send(&mut ws, &sessions).await;
    heard.recv_timeout(WAIT).unwrap();
    let link = Invitation {
        fingerprint: played.login.fingerprint,
        ticket: [2; 16],
        address: Address {
            port: 4748,
            name: None,
            ips: vec!["192.168.1.20".parse().unwrap()],
        },
        share: None,
    };
    (hub, ws, link)
}

/// Answers the app that wants to let a device in.
async fn invite(ws: &mut Ws, ticket: u64, link: &Invitation) {
    let asked = request(ws).await;
    assert_eq!(asked.command, Command::Invite { control: true });
    let invited = ServerMessage::Invited {
        id: asked.id,
        ticket,
        link: link.to_string(),
        until: 0,
    };
    send(ws, &invited).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_app_hears_which_machines_the_new_device_has() {
    let (laptop, mut at_laptop, to_laptop) = machine("laptop").await;
    let (studio, mut at_studio, to_studio) = machine("studio").await;
    let app = async {
        let others = vec![studio.clone()];
        from_the_app(async move {
            let code = laptop.invite(true).await?;
            laptop.introduce(code.ticket, true, others).await
        })
        .await
    };
    let hubs = async {
        invite(&mut at_laptop, 3, &to_laptop).await;
        invite(&mut at_studio, 7, &to_studio).await;
        let told = request(&mut at_laptop).await;
        assert!(matches!(told.command, Command::Introduce { ticket: 3, .. }));
        send(&mut at_laptop, &done(told.id)).await;
        let added = ServerMessage::DeviceAdded {
            name: "phone".into(),
            kind: DeviceKind::Phone,
            ticket: Some(7),
            joining: None,
        };
        send(&mut at_studio, &added).await;
    };
    let (has, ()) = tokio::join!(app, hubs);
    assert_eq!(has.unwrap(), [true]);
}
