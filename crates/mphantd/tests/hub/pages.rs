//! Pages of the hub's machine as a web view on another one sees them: real
//! servers, the real hub, and the way there through the client core.

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::join_all;
use futures_util::{SinkExt, StreamExt};
use mphant_client::pages::{DoorWay, PageDoor};
use mphant_client::{
    Client, Connection, Device, DeviceAdded, DeviceKey, LinkFrom, Machine, Notice, Observer, Route,
    Status, WantsIn,
};
use mphant_protocol::login::{Invitation, Login};
use mphant_protocol::stream::{Frame, WINDOW};
use mphant_protocol::{
    ChatMessage, Command, DeviceKind, Introduced, NewSession, Page, ServerMessage, Viewport, Why,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep, timeout};
use tokio_tungstenite::tungstenite::Message;

use crate::common::{Home, Hub, WAIT, at, pair};

struct Deaf;

impl Observer for Deaf {
    fn status_changed(&self, _: Status) {}
    fn machine_changed(&self, _: Machine) {}
    fn notice(&self, _: Notice) {}
    fn session_chat_message(&self, _: String, _: ChatMessage) {}
    fn session_chat_cleared(&self, _: String) {}
    fn notices_seen(&self, _: Vec<u64>) {}
    fn route_changed(&self, _: Route) {}
    fn login_changed(&self, _: Login) {}
    fn device_added(&self, _: DeviceAdded) {}
    fn introduced(&self, _: Vec<Introduced>) {}
    fn asked(&self, _: Option<WantsIn>) {}
    fn let_back(&self, _: Introduced) {}
    fn visible(&self, _: Option<String>) {}
}

/// A phone on the network of the hub's machine, which is this one, too. What it
/// would listen at is taken here by the server itself.
async fn phone(home: &Home, control: bool) -> Arc<Client> {
    let desktop = Client::start(pair(&home.0, "desktop", true), None, Arc::new(Deaf));
    let invited = timeout(WAIT, async {
        loop {
            if let Ok(invited) = desktop.invite(control).await {
                return invited.unwrap();
            }
            sleep(Duration::from_millis(20)).await;
        }
    });
    let invitation: Invitation = invited.await.unwrap().link.parse().unwrap();
    let device = Device::new(DeviceKey::generate());
    let kind = DeviceKind::Phone;
    let enrolled = device.enroll(&invitation, LinkFrom::User, "Pixel", kind);
    let login = enrolled.await.unwrap().login;
    Arc::new(Client::start(login, Some(device), Arc::new(Deaf)))
}

/// A server for a page, until it is dropped.
struct Server {
    port: u16,
    task: JoinHandle<()>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Server {
    async fn start() -> Self {
        Self::at("127.0.0.1:0").await
    }

    async fn at(addr: &str) -> Self {
        let listener = TcpListener::bind(addr).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let task = tokio::spawn(async move {
            let mut open = tokio::task::JoinSet::new();
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                open.spawn(answer(stream));
            }
        });
        Self { port, task }
    }
}

/// What it answers to each address.
async fn answer(mut stream: TcpStream) {
    let mut seen = [0; 4096];
    let size = stream.peek(&mut seen).await.unwrap_or(0);
    let start = String::from_utf8_lossy(&seen[..size]).into_owned();
    if start.starts_with("GET /ws") {
        let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await else {
            return;
        };
        while let Some(Ok(message)) = ws.next().await {
            if message.is_text() && ws.send(message).await.is_err() {
                return;
            }
        }
        return;
    }
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        match stream.read_u8().await {
            Ok(byte) => head.push(byte),
            Err(_) => return,
        }
    }
    let path = start.split(' ').nth(1).unwrap_or_default().to_owned();
    let body = match path.as_str() {
        "/silent" => return std::future::pending().await,
        "/early" => {
            let _ = stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nhalf")
                .await;
            let _ = stream.set_zero_linger();
            return;
        }
        // Says all it hears, while it hears it.
        "/echo" => {
            let (mut read, mut write) = stream.split();
            let _ = write.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await;
            let _ = tokio::io::copy(&mut read, &mut write).await;
            return;
        }
        "/big" => vec![b'x'; 3 << 20],
        path => format!(
            "<title>Page</title>{path}\n{}",
            String::from_utf8_lossy(&head)
        )
        .into(),
    };
    let length = body.len();
    let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n");
    let _ = stream.write_all(head.as_bytes()).await;
    let _ = stream.write_all(&body).await;
}

/// `localhost:5173` of an address.
fn authority(address: &str) -> &str {
    let (_, rest) = address.split_once("://").unwrap();
    rest.split('/').next().unwrap()
}

/// All that comes back when a browser asks for `path` there.
async fn get(address: &str, path: &str) -> String {
    let mut stream = TcpStream::connect(authority(address)).await.unwrap();
    let ask = format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    stream.write_all(ask.as_bytes()).await.unwrap();
    read_all(stream).await
}

async fn read_all(mut stream: TcpStream) -> String {
    let mut all = Vec::new();
    let read = timeout(WAIT, stream.read_to_end(&mut all)).await;
    let read = read.expect("the answer never ended");
    if let Err(e) = read {
        return format!("{}[{e}]", String::from_utf8_lossy(&all));
    }
    String::from_utf8(all).unwrap()
}

async fn address(door: &PageDoor, link: &str) -> String {
    timeout(WAIT, door.address(link))
        .await
        .unwrap()
        .unwrap()
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_works_from_another_machine() {
    let home = Home::new("page");
    let _hub = Hub::start(&home).await;
    let phone = phone(&home, true).await;
    let server = Server::start().await;
    let door = phone.page_door(DoorWay::Ports);
    let link = format!("http://localhost:{}/shop?a=1#top", server.port);
    let there = address(&door, &link).await;
    // The server has the port here, too.
    assert_ne!(authority(&there), format!("localhost:{}", server.port));
    assert!(there.ends_with("/shop?a=1#top"), "{there}");
    let page = get(&there, "/shop?a=1").await;
    assert!(page.contains("<title>Page</title>/shop?a=1"), "{page}");
}
