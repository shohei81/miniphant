//! Files an app sends and takes back, on a connection to a hub played here.

#[path = "../../mphant-client/tests/common/mod.rs"]
mod common;
mod foreign;

use std::sync::Arc;

use common::{Sent, WAIT, Ws, request, sent};
use foreign::from_the_app;
use mphant_client::WantsIn;
use mphant_ffi::{
    Cancellation, Device, DeviceAdded, Hub, HubError, HubObserver, Machine, Notice, Route, Status,
    generate_device_key,
};
use mphant_protocol::{Command, Introduced};
use tokio::time::{Duration, timeout};

struct Deaf;

impl HubObserver for Deaf {
    fn status_changed(&self, _: Status) {}
    fn machine_changed(&self, _: Machine) {}
    fn notice(&self, _: Notice) {}
    fn notices_seen(&self, _: Vec<u64>) {}
    fn route_changed(&self, _: Route) {}
    fn login_changed(&self, _: String) {}
    fn device_added(&self, _: DeviceAdded) {}
    fn introduced(&self, _: Vec<Introduced>) {}
    fn let_back(&self, _: Introduced) {}
    fn asked(&self, _: Option<WantsIn>) {}
    fn visible(&self, _: Option<String>) {}
}

/// More than the sockets between the two hold.
const SIZE: usize = 32 << 20;

/// The channel the device announced a file on.
async fn announced(ws: &mut Ws) -> u32 {
    let asked = request(ws).await;
    let Command::Upload { channel, .. } = asked.command else {
        panic!("{:?} instead of an upload", asked.command);
    };
    channel
}

/// The device gives the file up before all of it was sent.
async fn taken_back(ws: &mut Ws, channel: u32) {
    let mut rest = 0;
    loop {
        match timeout(WAIT, sent(ws)).await.unwrap() {
            Sent::Data(_, bytes) => rest += bytes.len(),
            Sent::Request(asked) => {
                assert_eq!(asked.command, Command::Detach { channel });
                return;
            }
            Sent::Credit(..) => panic!("credit for an upload"),
        }
        assert!(rest < SIZE, "all of it was sent");
    }
}

#[tokio::test]
async fn an_app_takes_a_file_back() {
    let machine = common::Hub::start().await;
    let device = Device::new(generate_device_key()).unwrap();
    let hub = Hub::connect(machine.login.to_string(), device, Arc::new(Deaf)).unwrap();
    let mut ws = machine.accept().await;

    // As Swift does it.
    let cancellation = Arc::new(Cancellation::new());
    let upload = tokio::spawn({
        let (hub, cancellation) = (hub.clone(), cancellation.clone());
        from_the_app(async move {
            hub.upload("a.mov".into(), vec![7; SIZE], Some(cancellation))
                .await
        })
    });
    let channel = announced(&mut ws).await;
    cancellation.cancel();
    let uploaded = timeout(WAIT, upload).await.unwrap().unwrap();
    assert!(
        matches!(uploaded, Err(HubError::Refused { .. })),
        "{uploaded:?}"
    );
    taken_back(&mut ws, channel).await;

    // As Kotlin does it, which lets go of the call.
    let call = hub.upload("b.mov".into(), vec![7; SIZE], None);
    assert!(timeout(Duration::from_millis(50), call).await.is_err());
    let channel = announced(&mut ws).await;
    taken_back(&mut ws, channel).await;
}
