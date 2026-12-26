//! Another device, for test/scene.sh, on the same machine and without a
//! relay:
//!
//!   device enroll <link> <name>          a phone that reads the code, and
//!                                        gets the machines that come along
//!   device ask <machine> <name> <login>  asks a machine nearby, and trusts it;
//!                                        the hub of the login can let it in too
//!   device share <login> <name> <login>  prints a link to the first hub, and
//!                                        gives who comes the second one too
//!   device allow <login>                 lets in whoever asks the hub of the
//!                                        login, which it keeps visible, and
//!                                        wants to be let in there as well

use std::sync::Arc;
use std::time::Duration;

use mphant_client::introduce::{enroll_with_all, introduce};
use mphant_client::nearby::{self, Found, Nearby, NearbyListener, Reach};
use mphant_client::{
    Client, Device, DeviceAdded, DeviceKey, LinkFrom, Machine, Notice, Observer, Route, Status,
    WantsIn,
};
use mphant_protocol::login::{Invitation, Login};
use mphant_protocol::{AskAnswer, ChatMessage, DeviceKind, Introduced};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio::time::timeout;

/// Tells of what the example waits for, and of nothing else.
struct Tell<T>(UnboundedSender<T>);

impl NearbyListener for Tell<Vec<Found>> {
    fn changed(&self, machines: Vec<Found>) {
        let _ = self.0.send(machines);
    }
}

enum News {
    Asked(WantsIn),
    Introduced(Vec<Introduced>),
    Added(DeviceAdded),
}

impl Observer for Tell<News> {
    fn asked(&self, ask: Option<WantsIn>) {
        if let Some(ask) = ask {
            let _ = self.0.send(News::Asked(ask));
        }
    }
    fn introduced(&self, machines: Vec<Introduced>) {
        let _ = self.0.send(News::Introduced(machines));
    }
    fn let_back(&self, _: Introduced) {}
    fn status_changed(&self, _: Status) {}
    fn machine_changed(&self, _: Machine) {}
    fn notice(&self, _: Notice) {}
    fn session_chat_message(&self, _: String, _: ChatMessage) {}
    fn session_chat_cleared(&self, _: String) {}
    fn notices_seen(&self, _: Vec<u64>) {}
    fn route_changed(&self, _: Route) {}
    fn login_changed(&self, _: Login) {}
    fn device_added(&self, device: DeviceAdded) {
        let _ = self.0.send(News::Added(device));
    }
    fn visible(&self, _: Option<String>) {}
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let device = Device::on_this_machine(DeviceKey::generate());
    match args[..] {
        ["enroll", link, name] => {
            let link: Invitation = link.parse().expect("an invitation");
            let enrolled = device
                .enroll(&link, LinkFrom::User, name, DeviceKind::Phone)
                .await;
            let enrolled = enrolled.expect("let in");
            println!("paired with {}", enrolled.machine);
            // The machine's others, if it is to have them.
            let (tell, mut told) = unbounded_channel();
            let _client = Client::start(
                enrolled.login,
                Some(device.clone()),
                Arc::new(Tell::<News>(tell)),
            );
            let news = timeout(Duration::from_secs(10), told.recv()).await;
            if let Ok(Some(News::Introduced(machines))) = news {
                for came in enroll_with_all(&device, machines, &[], name, DeviceKind::Phone).await {
                    println!("{} too: {}", came.machine, came.enrolled.is_ok());
                }
            }
        }
        ["ask", machine, name, login] => {
            let port = std::env::var("MPHANT_NEARBY_PORT").expect("a port");
            let reach = Reach::Machine {
                port: port.parse().expect("a port"),
            };
            let (tell, mut told) = unbounded_channel();
            let _looking = Nearby::look_on(reach, Arc::new(Tell(tell))).expect("mDNS");
            let found = loop {
                let machines = told.recv().await.expect("still looking");
                if let Some(found) = machines.into_iter().find(|m| m.name == machine) {
                    break found;
                }
            };
            let kind = DeviceKind::Computer;
            let asking = nearby::ask(&device, &found, name.into(), kind, true).await;
            let mut asking = asking.expect("answered");
            println!("{}", asking.digits());
            let both = asking.answered().await.expect("allowed");
            let (tell, _told) = unbounded_channel();
            let login: Login = login.parse().expect("a login");
            let own = Client::start(login, None, Arc::new(Tell::<News>(tell)));
            let let_in = asking.accept(Some(&own), both).await.expect("let in");
            println!(
                "paired with {}, both ways: {:?}",
                let_in.enrolled.machine, let_in.back
            );
        }
        ["share", login, name, other] => {
            let (tell, mut told) = unbounded_channel();
            let start = |login: &str| {
                let login: Login = login.parse().expect("a login");
                Client::start(login, None, Arc::new(Tell::<News>(tell.clone())))
            };
            let (first, second) = (start(login), start(other));
            let code = first.invite(true).await.expect("reached").expect("a code");
            println!("{}", code.link);
            while let Some(news) = told.recv().await {
                if matches!(news, News::Added(ref device) if device.ticket == Some(code.ticket)) {
                    let others = [(name.to_owned(), &second)];
                    let given = introduce(&first, code.ticket, true, &others).await;
                    println!("given: {given:?}");
                    break;
                }
            }
        }
        ["allow", login] => {
            let (tell, mut told) = unbounded_channel();
            let login: Login = login.parse().expect("a login");
            let client = Client::start(login, None, Arc::new(Tell::<News>(tell)));
            client.set_visible(true);
            while let Some(news) = told.recv().await {
                let News::Asked(asked) = news else { continue };
                // Long enough for a photograph of the digits.
                tokio::time::sleep(Duration::from_secs(5)).await;
                let answer = client.answer_ask(asked.ask, AskAnswer::AllowBoth).await;
                println!("{} {} {answer:?}", asked.name, asked.number);
            }
        }
        _ => panic!("see the top of the file"),
    }
    device.close().await;
}
