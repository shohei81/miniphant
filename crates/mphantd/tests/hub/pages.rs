//! Pages of the hub's machine as a web view on another one sees them: real
//! servers, the real hub, and the way there through the client core.

use std::fs;
use std::os::unix::process::CommandExt as _;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use futures_util::future::join_all;
use futures_util::{SinkExt, StreamExt};
use mphant_client::pages::{DoorWay, PageDoor};
use mphant_client::{
    Client, Connection, Device, DeviceAdded, DeviceKey, LinkFrom, Machine, Notice, Observer,
    Refusal, Route, Status, TerminalSink, WantsIn,
};
use mphant_protocol::login::{Invitation, Login};
use mphant_protocol::stream::Frame;
use mphant_protocol::{
    ChatMessage, Command, DeviceKind, Introduced, NewSession, Page, ServerMessage, TerminalState,
    Viewport, Why,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};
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
        "/flood" => {
            while stream.write_all(&[b'x'; 8192]).await.is_ok() {}
            return;
        }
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
    assert_eq!(address(&door, &link).await, there, "it stays where it is");

    // A page has many parts, and some of them are large.
    let parts = (0..100).map(async |n| match n % 10 {
        0 => get(&there, "/big").await.len() > 3 << 20,
        _ => get(&there, &format!("/{n}"))
            .await
            .contains(&format!("</title>/{n}\n")),
    });
    let whole = join_all(parts).await;
    assert_eq!(whole.iter().filter(|whole| !**whole).count(), 0);

    // Live reload.
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{}/ws", authority(&there)))
        .await
        .unwrap();
    for word in ["connected", "update"] {
        ws.send(Message::text(word)).await.unwrap();
        let said = timeout(WAIT, ws.next()).await.unwrap().unwrap().unwrap();
        assert_eq!(said.into_text().unwrap(), word);
    }

    // What the program does not say or breaks off is no more here than there.
    assert!(
        get(&there, "/early").await.contains("half["),
        "it was taken for whole"
    );
    let mut silent = TcpStream::connect(authority(&there)).await.unwrap();
    silent
        .write_all(b"GET /silent HTTP/1.1\r\n\r\n")
        .await
        .unwrap();
    let said = timeout(Duration::from_millis(300), silent.read_u8()).await;
    assert!(said.is_err(), "{said:?}");
    assert!(get(&there, "/after").await.contains("/after"));

    drop(door);
    timeout(WAIT, async {
        while TcpStream::connect(authority(&there)).await.is_ok() {
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("it still listens");
}

/// Sends a lot while it takes a lot.
async fn echoes(there: &str, size: usize) {
    let stream = TcpStream::connect(authority(there)).await.unwrap();
    let (mut read, mut write) = stream.into_split();
    let sends = tokio::spawn(async move {
        write
            .write_all(b"POST /echo HTTP/1.1\r\n\r\n")
            .await
            .unwrap();
        for at in (0..size).step_by(8192) {
            let piece = [(at / 8192) as u8; 8192];
            write.write_all(&piece).await.unwrap();
        }
        write.shutdown().await.unwrap();
    });
    let mut all = Vec::new();
    timeout(4 * WAIT, read.read_to_end(&mut all))
        .await
        .expect("it never ended")
        .unwrap();
    sends.await.unwrap();
    let head = all.windows(4).position(|end| end == b"\r\n\r\n").unwrap();
    let body = &all[head + 4..];
    assert_eq!(body.len(), size);
    let whole = body
        .chunks(8192)
        .enumerate()
        .all(|(n, piece)| piece.iter().all(|b| *b == n as u8));
    assert!(whole, "the pieces are mixed up");
}

struct Sees(mpsc::UnboundedSender<Vec<u8>>);

impl TerminalSink for Sees {
    fn output(&self, bytes: Vec<u8>) {
        let _ = self.0.send(bytes);
    }
    fn state(&self, _: TerminalState) {}
    fn detached(&self, _: Option<Refusal>) {}
}

async fn shell(client: &Client, folder: &Path) -> String {
    let new = NewSession {
        cwd: folder.to_str().unwrap().into(),
        ..NewSession::default()
    };
    client.new_session(new).await.unwrap().unwrap().session
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_that_sends_and_takes_much_holds_up_no_terminal() {
    let home = Home::new("flood");
    let _hub = Hub::start(&home).await;
    let phone = phone(&home, true).await;
    let session = shell(&phone, &home.project()).await;
    let (sees, mut seen) = mpsc::unbounded_channel();
    let viewport = Viewport {
        cols: 80,
        rows: 24,
        dark: true,
    };
    let terminal = phone.attach(session, Some(viewport), Arc::new(Sees(sees)));
    let server = Server::start().await;
    let door = phone.page_door(DoorWay::Ports);
    let there = address(&door, &server.port.to_string()).await;

    // Some that read without end, and some that do not read at all.
    let mut floods = Vec::new();
    for n in 0..20 {
        let mut flood = TcpStream::connect(authority(&there)).await.unwrap();
        flood
            .write_all(b"GET /flood HTTP/1.1\r\n\r\n")
            .await
            .unwrap();
        floods.push(tokio::spawn(async move {
            if n % 2 == 0 {
                let _ = tokio::io::copy(&mut flood, &mut tokio::io::sink()).await;
            }
            std::future::pending::<()>().await;
        }));
    }
    let uploads = join_all((0..4).map(|_| echoes(&there, 8 << 20)));
    let types = async {
        for n in 0..10 {
            terminal.write(format!("echo $(({n} + 1000))\r").into_bytes());
            let shown = async {
                let mut text = String::new();
                while !text.contains(&format!("{}\r\n", n + 1000)) {
                    text.push_str(&String::from_utf8_lossy(&seen.recv().await.unwrap()));
                }
            };
            timeout(Duration::from_secs(5), shown)
                .await
                .expect("the terminal waits");
        }
    };
    tokio::join!(uploads, types);
    for flood in floods {
        flood.abort();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_is_found_where_it_is_or_said_to_be_gone() {
    let home = Home::new("where");
    let hub = Hub::start(&home).await;
    let phone = phone(&home, true).await;
    let door = phone.page_door(DoorWay::Ports);

    let v6 = Server::at("[::1]:0").await;
    let there = address(&door, &format!("http://localhost:{}", v6.port)).await;
    assert!(get(&there, "/six").await.contains("/six"));

    let refused = async |link: String| match timeout(WAIT, door.address(&link)).await.unwrap() {
        Ok(Err(refused)) => refused.why,
        other => panic!("{link}: {other:?}"),
    };
    let gone = Server::start().await.port;
    assert_eq!(refused(gone.to_string()).await, Some(Why::NoPage));
    // What is for devices alone is no page.
    let own = hub.addr.rsplit_once(':').unwrap().1;
    assert_eq!(refused(own.to_owned()).await, Some(Why::NoPage));
    let peer = fs::read_to_string(home.0.join("peer-port")).unwrap();
    assert_eq!(refused(peer.trim().to_owned()).await, Some(Why::NoPage));
    let elsewhere = refused("http://example.com:80".into()).await;
    assert_eq!(elsewhere, Some(Why::Missing));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_goes_on_when_the_hub_is_back() {
    let home = Home::new("back");
    let hub = Hub::start(&home).await;
    let phone = phone(&home, true).await;
    let server = Server::start().await;
    let door = phone.page_door(DoorWay::Ports);
    let there = address(&door, &server.port.to_string()).await;
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{}/ws", authority(&there)))
        .await
        .unwrap();
    let addr = hub.addr.clone();
    drop(hub);
    let ended = timeout(WAIT, ws.next()).await.expect("it never heard");
    assert!(!matches!(ended, Some(Ok(_))), "{ended:?}");
    let _hub = Hub::listen(&home, &addr).await;
    // As the page tries again by itself, and soon after.
    let page = async {
        loop {
            let mut stream = TcpStream::connect(authority(&there)).await.unwrap();
            let _ = stream
                .write_all(b"GET /again HTTP/1.1\r\nHost: localhost\r\n\r\n")
                .await;
            let mut start = [0; 15];
            if stream.read_exact(&mut start).await.is_ok() {
                return start;
            }
            sleep(Duration::from_millis(100)).await;
        }
    };
    let start = timeout(2 * WAIT, page).await.expect("it never came back");
    assert_eq!(&start, b"HTTP/1.1 200 OK");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_that_may_only_watch_sees_no_pages() {
    let home = Home::new("watch");
    let _hub = Hub::start(&home).await;
    let phone = phone(&home, false).await;
    let server = Server::start().await;
    for way in [DoorWay::Ports, DoorWay::Proxy] {
        let door = phone.page_door(way);
        let refused = door.address(&server.port.to_string()).await.unwrap();
        assert_eq!(refused.unwrap_err().why, Some(Why::WatchOnly));
        let refused = door.file("1", "a.html").await.unwrap();
        assert_eq!(refused.unwrap_err().why, Some(Why::WatchOnly));
    }
    // And the hub does not leave that to the app.
    assert!(phone.pages(None).await.unwrap().is_err());
    let refused = phone.tunnel(server.port).opened().await;
    assert_eq!(refused.unwrap_err().why, Some(Why::WatchOnly));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_that_sends_more_than_it_may_is_cut_off_there() {
    let home = Home::new("window");
    let hub = Hub::start(&home).await;
    // It never reads what it is sent.
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = server.local_addr().unwrap().port();
    let login = at(&hub.addr, pair(&home.0, "laptop", true));
    let mut device = Connection::open(&login, None).await.unwrap();
    let opened = device
        .call(Command::Connect { port, channel: 7 })
        .await
        .unwrap();
    assert!(matches!(opened, ServerMessage::Done { .. }), "{opened:?}");
    let (_held, _) = server.accept().await.unwrap();
    let twice = device
        .call(Command::Connect { port, channel: 7 })
        .await
        .unwrap();
    assert!(matches!(twice, ServerMessage::Failed { .. }), "{twice:?}");
    // The system takes some for the program, and the hub no more than its room.
    let bytes = &[0; 32 * 1024];
    for _ in 0..(16 << 20) / bytes.len() {
        device
            .send_frame(Frame::Data { channel: 7, bytes })
            .await
            .unwrap();
    }
    let cut = timeout(WAIT, async {
        loop {
            if let ServerMessage::Detached { channel, reason } = device.recv().await.unwrap() {
                return (channel, reason);
            }
        }
    });
    let (channel, reason) = cut.await.expect("the hub took it all");
    assert_eq!(channel, 7);
    assert!(reason.unwrap().contains("more than it may"));
    // The rest of the connection goes on.
    let devices = device.call(Command::Devices).await.unwrap();
    assert!(matches!(devices, ServerMessage::Devices { .. }));
}

/// A TLS server with a certificate that it made up itself.
async fn secure() -> (Server, tokio_rustls::TlsConnector) {
    use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
    let made = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap();
    let certificate = CertificateDer::from(made.cert.der().to_vec());
    let key = PrivatePkcs8KeyDer::from(made.signing_key.serialize_der());
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let server = rustls::ServerConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![certificate.clone()], key.into())
        .unwrap();
    let mut roots = rustls::RootCertStore::empty();
    roots.add(certificate).unwrap();
    let browser = rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(server));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let task = tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let Ok(mut stream) = acceptor.accept(stream).await else {
                continue;
            };
            let _ = stream.read(&mut [0; 4096]).await;
            let said = b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n<title>Safe</title>";
            let _ = stream.write_all(said).await;
            let _ = stream.shutdown().await;
        }
    });
    (
        Server { port, task },
        tokio_rustls::TlsConnector::from(Arc::new(browser)),
    )
}

async fn get_secure(stream: TcpStream, browser: &tokio_rustls::TlsConnector) -> String {
    let name = rustls::pki_types::ServerName::try_from("localhost").unwrap();
    let mut stream = browser.connect(name, stream).await.unwrap();
    stream.write_all(b"GET / HTTP/1.1\r\n\r\n").await.unwrap();
    let mut all = String::new();
    stream.read_to_string(&mut all).await.unwrap();
    all
}

/// What the proxy answers to `ask`, sent with the user's name and `password`.
async fn through(port: u16, password: Option<&str>, ask: &str) -> TcpStream {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let (first, rest) = ask.split_once("\r\n").unwrap();
    let mut asks = format!("{first}\r\n");
    if let Some(password) = password {
        let login = BASE64_STANDARD.encode(format!("miniphant:{password}"));
        asks += &format!("Proxy-Authorization: Basic {login}\r\n");
    }
    stream.write_all((asks + rest).as_bytes()).await.unwrap();
    stream
}

#[tokio::test(flavor = "multi_thread")]
async fn a_web_view_with_the_password_sees_pages_through_the_proxy_and_nobody_else() {
    let home = Home::new("proxy");
    let _hub = Hub::start(&home).await;
    let phone = phone(&home, true).await;
    let server = Server::start().await;
    let door = phone.page_door(DoorWay::Proxy);
    let proxy = door.proxy().unwrap();
    let link = format!("http://localhost:{}/shop", server.port);
    assert_eq!(address(&door, &link).await, link, "as at the machine");
    let host = format!("localhost:{}", server.port);
    let ask = format!(
        "GET http://{host}/shop?a=1 HTTP/1.1\r\nHost: {host}\r\nProxy-Connection: keep-alive\r\n\r\n"
    );
    let connect = format!("CONNECT {host} HTTP/1.1\r\nHost: {host}\r\n\r\n");

    for password in [None, Some("guess")] {
        for ask in [&ask, &connect] {
            let mut stream = through(proxy.port, password, ask).await;
            let mut start = [0; 12];
            stream.read_exact(&mut start).await.unwrap();
            assert_eq!(&start, b"HTTP/1.1 407");
        }
    }

    let password = Some(proxy.password.as_str());
    let page = read_all(through(proxy.port, password, &ask).await).await;
    assert!(page.contains("</title>/shop?a=1\n"), "{page}");
    // Neither the program hears the password, nor does the browser come back.
    assert!(
        !page.contains("Proxy-") && page.contains("Connection: close"),
        "{page}"
    );
    let post = format!(
        "POST http://{host}/echo HTTP/1.1\r\nHost: {host}\r\nContent-Length: 5\r\n\r\nhello"
    );
    let mut stream = through(proxy.port, password, &post).await;
    stream.shutdown().await.unwrap();
    assert!(read_all(stream).await.ends_with("\r\n\r\nhello"));
    let early = format!("GET http://{host}/early HTTP/1.1\r\n\r\n");
    let early = read_all(through(proxy.port, password, &early).await).await;
    assert!(!early.ends_with("half"), "it was taken for whole: {early}");

    let opened = async |ask: &str| {
        let mut stream = through(proxy.port, password, ask).await;
        let mut said = Vec::new();
        while !said.ends_with(b"\r\n\r\n") {
            said.push(stream.read_u8().await.unwrap());
        }
        assert!(said.starts_with(b"HTTP/1.1 200"));
        stream
    };
    let stream = opened(&connect).await;
    let ws = format!("ws://{host}/ws");
    let (mut ws, _) = tokio_tungstenite::client_async(ws, stream).await.unwrap();
    ws.send(Message::text("update")).await.unwrap();
    let said = timeout(WAIT, ws.next()).await.unwrap().unwrap().unwrap();
    assert_eq!(said.into_text().unwrap(), "update");
    let (secure, browser) = secure().await;
    let stream = opened(&format!(
        "CONNECT 127.0.0.1:{} HTTP/1.1\r\n\r\n",
        secure.port
    ))
    .await;
    assert!(get_secure(stream, &browser).await.contains("Safe"));

    // What the program did not say itself is marked.
    assert!(!page.contains("Proxy-Status"));
    let status = async |ask: String| {
        let said = read_all(through(proxy.port, password, &ask).await).await;
        assert!(said.contains("\r\nProxy-Status: miniphant\r\n"), "{said}");
        said.split(' ').nth(1).unwrap().to_owned()
    };
    for other in ["example.com:80", "192.168.0.1:80"] {
        assert_eq!(
            status(format!("GET http://{other}/ HTTP/1.1\r\n\r\n")).await,
            "403"
        );
        assert_eq!(
            status(format!("CONNECT {other} HTTP/1.1\r\n\r\n")).await,
            "403"
        );
    }
    drop(server);
    assert_eq!(status(ask).await, "502");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_over_tls_is_as_the_program_serves_it() {
    let home = Home::new("tls");
    let _hub = Hub::start(&home).await;
    let phone = phone(&home, true).await;
    let (server, browser) = secure().await;
    let door = phone.page_door(DoorWay::Ports);
    let there = address(&door, &format!("https://localhost:{}", server.port)).await;
    assert!(there.starts_with("https://localhost:"), "{there}");
    let stream = TcpStream::connect(authority(&there)).await.unwrap();
    assert!(
        get_secure(stream, &browser)
            .await
            .contains("<title>Safe</title>")
    );
}

/// Follows the first address of a file to the page as a web view does. Returns
/// where that is, and the cookie it has from then on.
async fn enter(first: &str) -> (String, String) {
    let path = &first[first.find(authority(first)).unwrap() + authority(first).len()..];
    let moved = get_with(first, path, "").await;
    let field = |name: &str| {
        let line = moved.lines().find_map(|line| line.strip_prefix(name));
        line.unwrap_or_else(|| panic!("no {name}in {moved}"))
            .to_owned()
    };
    let cookie = field("Set-Cookie: ");
    (
        field("Location: "),
        format!("Cookie: {}\r\n", cookie.split(';').next().unwrap()),
    )
}

async fn get_with(address: &str, path: &str, fields: &str) -> String {
    let mut stream = TcpStream::connect(authority(address)).await.unwrap();
    let ask =
        format!("GET {path} HTTP/1.1\r\nHost: localhost\r\n{fields}Connection: close\r\n\r\n");
    stream.write_all(ask.as_bytes()).await.unwrap();
    // The answer that moves on is not the end of the connection.
    let mut all = Vec::new();
    let read = async {
        while stream.read_buf(&mut all).await.unwrap() > 0 {
            if all.starts_with(b"HTTP/1.1 302") && all.ends_with(b"\r\n\r\n") {
                break;
            }
        }
    };
    timeout(WAIT, read).await.expect("the answer never ended");
    String::from_utf8_lossy(&all).into_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn html_files_are_served_with_all_that_is_beside_them_and_nothing_else() {
    let home = Home::new("files");
    let _hub = Hub::start(&home).await;
    let phone = phone(&home, true).await;
    let folder = home.project();
    for inner in ["dist/assets", "talk"] {
        fs::create_dir_all(folder.join(inner)).unwrap();
    }
    fs::write(folder.join("talk/index.html"), "<title>Talk</title>").unwrap();
    fs::write(folder.join("talk/a b.css"), "a {}").unwrap();
    fs::write(folder.join("dist/index.html"), "built").unwrap();
    fs::write(folder.join("dist/about us.html"), "about").unwrap();
    fs::write(folder.join("dist/assets/app.js"), "app()").unwrap();
    fs::write(home.user().join("secret.html"), "secret").unwrap();
    std::os::unix::fs::symlink(home.user().join("secret.html"), folder.join("link.html")).unwrap();
    // Longer than a file that is carried whole.
    let long: Vec<u8> = (0..40 << 20).map(|n: u32| (n >> 12) as u8).collect();
    fs::write(folder.join("film.mp4"), &long).unwrap();
    let session = shell(&phone, &folder).await;

    let door = phone.page_door(DoorWay::Ports);
    let file = async |path: &str| door.file(&session, path).await.unwrap().unwrap();
    let first = file("talk/index.html").await;
    // Whoever does not come from the app has no key.
    assert!(
        get(&first, "/talk/index.html")
            .await
            .starts_with("HTTP/1.1 403")
    );
    let (page, cookie) = enter(&first).await;
    assert_eq!(page, "/talk/index.html");
    let get = async |path: &str| get_with(&first, path, &cookie).await;
    let shown = get(&page).await;
    assert!(
        shown.contains("Content-Type: text/html; charset=utf-8\r\n"),
        "{shown}"
    );
    assert!(shown.contains("Cache-Control: no-store\r\n"), "{shown}");
    assert!(shown.ends_with("<title>Talk</title>"), "{shown}");
    let style = get("/talk/a%20b.css?v=1").await;
    assert!(
        style.contains("text/css") && style.ends_with("a {}"),
        "{style}"
    );
    assert!(
        get("/talk")
            .await
            .contains("301 Moved Permanently\r\nLocation: /talk/\r\n")
    );
    assert!(get("/talk/").await.ends_with("<title>Talk</title>"));
    assert!(get("/talk/none.png").await.starts_with("HTTP/1.1 404"));

    // What was built names its files as if its folder were all there is.
    assert!(get("/assets/app.js").await.starts_with("HTTP/1.1 404"));
    let built = site(&file("dist/index.html").await).await;
    let script = built("/assets/app.js").await;
    assert!(
        script.contains("text/javascript") && script.ends_with("app()"),
        "{script}"
    );
    // A page of it is at the path of its file, which the app shows and tells the agent.
    for (asked, file) in [
        ("/", "/dist/index.html"),
        ("/about%20us.html?a=1", "/dist/about%20us.html?a=1"),
    ] {
        let moved = built(asked).await;
        let to = format!("302 Found\r\nLocation: {file}\r\n");
        assert!(moved.contains(&to), "{asked}: {moved}");
    }
    assert!(built("/dist/about%20us.html").await.ends_with("about"));

    for out in [
        "/../secret.html",
        "/%2e%2e/secret.html",
        "/talk/../../secret.html",
        "/link.html",
    ] {
        let refused = get(out).await;
        assert_eq!(answered(&refused), ("404", "Nothing is there."), "{out}");
    }

    // The agent changed it.
    fs::write(folder.join("talk/index.html"), "<title>Talk 2</title>").unwrap();
    assert!(get(&page).await.ends_with("<title>Talk 2</title>"));

    let part = async |range: &str| {
        let fields = format!("{cookie}Range: bytes={range}\r\n");
        let mut stream = TcpStream::connect(authority(&first)).await.unwrap();
        let ask = format!("GET /film.mp4 HTTP/1.1\r\n{fields}Connection: close\r\n\r\n");
        stream.write_all(ask.as_bytes()).await.unwrap();
        let mut all = Vec::new();
        timeout(WAIT, stream.read_to_end(&mut all))
            .await
            .unwrap()
            .unwrap();
        let end = all.windows(4).position(|four| four == b"\r\n\r\n").unwrap() + 4;
        let body = all.split_off(end);
        (String::from_utf8(all).unwrap(), body)
    };
    let whole = long.len();
    for (range, from, to) in [
        ("0-1", 0, 2),
        ("5000000-", 5_000_000, whole),
        ("0-", 0, whole),
        ("-10", whole - 10, whole),
    ] {
        let (head, body) = part(range).await;
        assert!(head.starts_with("HTTP/1.1 206"), "{range}: {head}");
        let said = format!("Content-Range: bytes {from}-{}/{whole}\r\n", to - 1);
        assert!(
            head.contains(&said) && head.contains("video/mp4"),
            "{range}: {head}"
        );
        assert!(body == long[from..to], "{range}");
    }
    let (head, _) = part(&format!("{whole}-")).await;
    assert!(head.starts_with("HTTP/1.1 416"), "{head}");

    // Through the proxy the password is enough.
    let door = phone.page_door(DoorWay::Proxy);
    let proxy = door.proxy().unwrap();
    let address = door
        .file(&session, "talk/index.html")
        .await
        .unwrap()
        .unwrap();
    let ask = format!("GET {address} HTTP/1.1\r\n\r\n");
    let page = read_all(through(proxy.port, Some(&proxy.password), &ask).await).await;
    assert!(page.ends_with("<title>Talk 2</title>"), "{page}");
}

#[tokio::test(flavor = "multi_thread")]
async fn what_an_agent_serves_is_listed_with_its_session() {
    let home = Home::new("listed");
    let _hub = Hub::start(&home).await;
    let phone = phone(&home, true).await;
    let (web, other) = (home.project(), home.user().join("other"));
    fs::create_dir_all(&other).unwrap();
    fs::write(web.join("index.html"), "<title>My &amp; shop</title>").unwrap();
    let first = shell(&phone, &web).await;
    let second = shell(&phone, &other).await;
    let free = async || {
        let taken = TcpListener::bind("127.0.0.1:0").await.unwrap();
        taken.local_addr().unwrap().port()
    };
    let (one, two, three) = (free().await, free().await, free().await);
    let parts = free().await;
    // Python's own command asks for this machine's name first, which a Mac may
    // take half a minute over.
    let script = home.user().join("serve.py");
    let serves = "import http.server, socketserver, sys\n\
        handler = http.server.SimpleHTTPRequestHandler\n\
        socketserver.TCPServer(('127.0.0.1', int(sys.argv[1])), handler).serve_forever()\n";
    fs::write(&script, serves).unwrap();
    let python = |port: u16| format!("python3 {} {port}", script.display());
    let run = async |session: &str, line: String| {
        let typed = phone.prompt(session.to_owned(), line).await;
        typed.unwrap().unwrap();
    };
    run(&first, python(one)).await;
    // Neither started there nor by its parent any more, but it is noted.
    let left = format!("(cd /; {} >/dev/null 2>&1 &) ; true", python(two));
    run(&second, left).await;
    // Of nobody's session, below the home folder and not.
    let elsewhere = home.user().join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    let mut alone = std::process::Command::new("python3")
        .arg(&script)
        .arg(three.to_string())
        .current_dir(&elsewhere)
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    // An agent that listens there itself, for its own parts: that is no page. Perl,
    // unlike Python, goes by the name it is given on a Mac, too.
    let listens = "use IO::Socket::INET; \
        my $all = IO::Socket::INET->new(LocalAddr => '127.0.0.1', LocalPort => $ARGV[0], Listen => 9) or die; \
        while (my $one = $all->accept) { sysread($one, my $asked, 4096); \
        print $one \"HTTP/1.1 200 OK\\r\\n\\r\\n<title>Parts</title>\"; close $one }";
    let mut agent = std::process::Command::new("perl")
        .arg0("claude")
        .args(["-e", listens, &parts.to_string()])
        .current_dir(&elsewhere)
        .spawn()
        .unwrap();
    let answers = async {
        while TcpStream::connect(("127.0.0.1", parts)).await.is_err() {
            sleep(Duration::from_millis(20)).await;
        }
    };
    timeout(WAIT, answers).await.unwrap();
    let aside = Server::start().await;
    let mut last = Vec::new();
    let list = async {
        loop {
            last = phone.pages(None).await.unwrap().unwrap();
            last.retain(|page| [one, two, three, parts, aside.port].contains(&page.port));
            if last.len() == 3 && last.iter().all(|page| page.title.is_some()) {
                return;
            }
            sleep(Duration::from_millis(100)).await;
        }
    };
    let found = timeout(WAIT, list).await;
    // Two sessions work where one was started by neither: it is of both.
    let beside = [
        shell(&phone, &elsewhere).await,
        shell(&phone, &elsewhere).await,
    ];
    for session in &beside {
        let theirs = phone.pages(Some(session.clone())).await.unwrap().unwrap();
        assert_eq!(theirs.len(), 1);
        assert_eq!(
            (theirs[0].port, &theirs[0].session),
            (three, &Some(session.clone()))
        );
    }
    for other in [&mut alone, &mut agent] {
        let _ = other.kill();
        let _ = other.wait();
    }
    let list = last;
    assert!(
        found.is_ok(),
        "not all of {one}, {two} and {three}: {list:?}"
    );
    let of = |port: u16| list.iter().find(|page| page.port == port).unwrap();
    let served = |port, title: &str, session: Option<&String>| Page {
        port,
        https: false,
        title: Some(title.into()),
        program: "serve.py".into(),
        session: session.cloned(),
        silent: false,
    };
    assert_eq!(*of(one), served(one, "My & shop", Some(&first)));
    assert_eq!(of(two).session.as_ref(), Some(&second));
    assert_eq!(of(three).session, None);
    let own = phone.pages(Some(first)).await.unwrap().unwrap();
    assert_eq!(own.iter().map(|page| page.port).collect::<Vec<_>>(), [one]);
    let nobody = phone.pages(Some("99".into())).await.unwrap();
    assert_eq!(nobody.unwrap_err().why, Some(Why::NoSession));
}

/// The body of an answer, and its status.
fn answered(answer: &str) -> (&str, &str) {
    let (head, body) = answer.split_once("\r\n\r\n").unwrap_or((answer, ""));
    (head.split(' ').nth(1).unwrap_or(head), body)
}

/// The whole of the first page from `first` on, as a web view with its cookie
/// has it.
async fn site(first: &str) -> impl AsyncFn(&str) -> String + use<> {
    let (_, cookie) = enter(first).await;
    let first = first.to_owned();
    async move |path: &str| get_with(&first, path, &cookie).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_from_a_file_reads_nothing_that_is_hidden() {
    let home = Home::new("hidden");
    let _hub = Hub::start(&home).await;
    let phone = phone(&home, true).await;
    let folder = home.project();
    let write = |path: &str, text: &str| {
        let path = home.user().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    write("proj/docs/index.html", "docs");
    write("proj/docs/look.css", "a {}");
    write("proj/.env", "SECRET");
    write("proj/.git/config", "SECRET");
    write("proj/docs/.cache/key", "SECRET");
    write("proj/.well-known/app.json", "{}");
    write(".ssh/id_ed25519", "SECRET");
    write("other.txt", "SECRET");
    write("deck/index.html", "deck");
    write("deck/pictures/a.svg", "<svg/>");
    write("alone.html", "alone");
    write("alone.css", "b {}");
    let link = |to: &str, at: &str| std::os::unix::fs::symlink(to, folder.join(at)).unwrap();
    link(".env", "data");
    link(".git", "docs/history");
    let session = shell(&phone, &folder).await;

    let door = phone.page_door(DoorWay::Ports);
    let file = async |session: &str, path: &str| door.file(session, path).await.unwrap().unwrap();
    let get = site(&file(&session, "docs/index.html").await).await;
    assert_eq!(answered(&get("/docs/look.css").await), ("200", "a {}"));
    assert_eq!(answered(&get("/.well-known/app.json").await), ("200", "{}"));
    // It does not even learn what is there.
    let nothing = get("/none.txt").await;
    assert_eq!(answered(&nothing).0, "404");
    for hidden in [
        "/.env",
        "/%2eenv",
        "/.git/config",
        "/docs/.cache/key",
        "/data",
        "/docs/history/config",
        "/.git",
        "/../.ssh/id_ed25519",
    ] {
        assert_eq!(get(hidden).await, nothing, "{hidden}");
    }
    // What the user asks for himself is another matter.
    let own = phone.download(session, ".env".into()).await;
    assert_eq!(own.unwrap().unwrap(), b"SECRET");

    // In the home folder there is all that he has.
    let session = shell(&phone, &home.user()).await;
    let get = site(&file(&session, "deck/index.html").await).await;
    assert_eq!(
        answered(&get("/deck/pictures/a.svg").await),
        ("200", "<svg/>")
    );
    for outside in ["/other.txt", "/proj/docs/look.css", "/.ssh/id_ed25519"] {
        assert_eq!(answered(&get(outside).await).0, "404", "{outside}");
    }
    let get = site(&file(&session, "alone.html").await).await;
    assert_eq!(answered(&get("/alone.css").await), ("200", "b {}"));
    for outside in [
        "/deck/index.html",
        "/proj/docs/look.css",
        "/.ssh/id_ed25519",
    ] {
        assert_eq!(answered(&get(outside).await).0, "404", "{outside}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_from_a_file_is_one_of_the_folder() {
    let home = Home::new("outside");
    let _hub = Hub::start(&home).await;
    let phone = phone(&home, true).await;
    let secret = home.user().join("secret.html");
    fs::write(&secret, "SECRET").unwrap();
    let session = shell(&phone, &home.project()).await;
    for way in [DoorWay::Ports, DoorWay::Proxy] {
        let door = phone.page_door(way);
        for path in [
            secret.to_str().unwrap(),
            "/x.html",
            "../secret.html",
            "a/../../secret.html",
        ] {
            let refused = door.file(&session, path).await.unwrap();
            assert_eq!(refused.expect_err(path).why, Some(Why::Outside), "{path}");
        }
    }
}

/// What another user of this computer gets from there, as far as this one may
/// be another: on GitHub's machines he may, and says so when not.
fn as_another_user(address: &str, args: &[&str]) -> Option<String> {
    let run = |program: &[&str]| {
        let mut sudo = std::process::Command::new("sudo");
        sudo.args(["-n", "-u", "nobody"]).args(program).output()
    };
    if !run(&["true"]).is_ok_and(|tried| tried.status.success()) {
        eprintln!("not tried as another user: this one may not become him");
        return None;
    }
    let mut curl = vec!["/usr/bin/curl", "-sS", "--max-time", "10", address];
    curl.extend(args);
    let got = run(&curl).unwrap();
    Some(String::from_utf8_lossy(&got.stdout).into_owned())
}

#[tokio::test(flavor = "multi_thread")]
async fn another_user_of_the_computer_comes_through_no_door() {
    let home = Home::new("others");
    let _hub = Hub::start(&home).await;
    let phone = phone(&home, true).await;
    let server = Server::start().await;
    fs::write(home.project().join("a.html"), "mine").unwrap();
    let session = shell(&phone, &home.project()).await;
    let door = phone.page_door(DoorWay::Ports);
    let page = address(&door, &server.port.to_string()).await;
    let file = door.file(&session, "a.html").await.unwrap().unwrap();
    // The key is no use to him either.
    for address in [&page, &file] {
        if let Some(got) = as_another_user(address, &["-L", "-b", ""]) {
            assert_eq!(got, "");
        }
    }
    let proxied = phone.page_door(DoorWay::Proxy);
    let proxy = proxied.proxy().unwrap();
    let way = format!(
        "http://{}:{}@127.0.0.1:{}",
        proxy.user, proxy.password, proxy.port
    );
    let there = format!("http://localhost:{}/", server.port);
    if let Some(got) = as_another_user(&there, &["--proxy", &way]) {
        assert_eq!(got, "");
    }
    assert!(get(&page, "/own").await.contains("/own"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_site_of_the_internet_asks_nothing_of_a_page() {
    let home = Home::new("origins");
    let _hub = Hub::start(&home).await;
    let phone = phone(&home, true).await;
    let server = Server::start().await;
    let door = phone.page_door(DoorWay::Ports);
    let there = address(&door, &server.port.to_string()).await;
    let proxied = phone.page_door(DoorWay::Proxy);
    let proxy = proxied.proxy().unwrap();
    let status = async |ask: &str, fields: &str| {
        let (method, path) = ask.split_once(' ').unwrap();
        let mut said = Vec::new();
        for proxied in [false, true] {
            let mut stream = if proxied {
                let target = format!("http://localhost:{}{path}", server.port);
                let ask = format!("{method} {target} HTTP/1.1\r\n{fields}\r\n");
                through(proxy.port, Some(&proxy.password), &ask).await
            } else {
                let mut stream = TcpStream::connect(authority(&there)).await.unwrap();
                let ask = format!("{method} {path} HTTP/1.1\r\n{fields}\r\n");
                stream.write_all(ask.as_bytes()).await.unwrap();
                stream
            };
            let mut start = [0; 12];
            timeout(WAIT, stream.read_exact(&mut start))
                .await
                .unwrap()
                .unwrap();
            said.push(String::from_utf8_lossy(&start[9..]).into_owned());
        }
        assert_eq!(said[0], said[1], "{ask} with {fields}");
        said.remove(0)
    };
    let ws = "Upgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n";
    let host = "Host: localhost:5173\r\n";
    for fields in [
        "Host: localhost\r\n",
        "Host: 127.0.0.1:5173\r\nOrigin: http://localhost:3000\r\n",
        "Host: [::1]:5173\r\nOrigin: https://127.0.0.1\r\n",
        "Host: shop.localhost\r\nOrigin: http://shop.localhost:5173\r\n",
        "Host: localhost\r\nOrigin: null\r\n",
    ] {
        assert_eq!(status("GET /", fields).await, "200", "{fields}");
    }
    let own = format!("{host}Origin: http://localhost:5173\r\n");
    assert_eq!(
        status("POST /", &format!("{own}Content-Length: 0\r\n")).await,
        "200"
    );
    assert_eq!(status("GET /ws", &format!("{own}{ws}")).await, "101");
    assert_eq!(status("GET /ws", &format!("{host}{ws}")).await, "101");
    for fields in [
        // A name that leads to this device since a moment ago.
        "Host: evil.example:5173\r\n",
        "Host: localhost.evil.example\r\n",
        "Host: localhost\r\nHost: evil.example\r\n",
        "Host: localhost\r\nOrigin: https://evil.example\r\n",
        "Host: localhost\r\nOrigin: http://localhost.evil.example\r\n",
        "Host: localhost\r\nOrigin: file://\r\n",
    ] {
        assert_eq!(status("GET /", fields).await, "403", "{fields}");
        assert_eq!(status("odd /", fields).await, "403", "{fields}");
    }
    let foreign = format!("{host}Origin: https://evil.example\r\n");
    assert_eq!(
        status("POST /", &format!("{foreign}Content-Length: 0\r\n")).await,
        "403"
    );
    assert_eq!(status("GET /ws", &format!("{foreign}{ws}")).await, "403");
    // A frame without an origin is anybody's.
    let nobodys = format!("{host}Origin: null\r\n");
    assert_eq!(
        status("POST /", &format!("{nobodys}Content-Length: 0\r\n")).await,
        "403"
    );
    assert_eq!(status("GET /ws", &format!("{nobodys}{ws}")).await, "403");

    // A browser may ask more on the connection it has, for another site.
    let mut stream = TcpStream::connect(authority(&there)).await.unwrap();
    let first = "GET /first HTTP/1.1\r\nHost: localhost\r\n\r\n";
    stream.write_all(first.as_bytes()).await.unwrap();
    let said = async {
        let mut said = Vec::new();
        while !String::from_utf8_lossy(&said).contains("Host: localhost") {
            assert!(stream.read_buf(&mut said).await.unwrap() > 0);
        }
        let second = format!("POST /second HTTP/1.1\r\n{foreign}Content-Length: 0\r\n\r\n");
        let _ = stream.write_all(second.as_bytes()).await;
        let _ = stream.read_to_end(&mut said).await;
        String::from_utf8_lossy(&said).into_owned()
    };
    let said = timeout(WAIT, said)
        .await
        .expect("the connection stays open");
    assert!(
        said.contains("Connection: close") && !said.contains("/second"),
        "{said}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_key_of_the_files_is_for_no_page_of_localhost() {
    let home = Home::new("cookies");
    let _hub = Hub::start(&home).await;
    let phone = phone(&home, true).await;
    for folder in ["a", "b"] {
        fs::create_dir_all(home.project().join(folder)).unwrap();
        fs::write(home.project().join(folder).join("index.html"), folder).unwrap();
    }
    let session = shell(&phone, &home.project()).await;
    for way in [DoorWay::Ports, DoorWay::Proxy] {
        let door = phone.page_door(way);
        let file = async |path: &str| door.file(&session, path).await.unwrap().unwrap();
        let first = file("a/index.html").await;
        assert!(first.starts_with("http://127.0.0.1:"), "{first}");
        // What one stores is not for the other.
        assert_ne!(authority(&first), authority(&file("b/index.html").await));
        assert_eq!(authority(&first), authority(&file("./a/index.html").await));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn those_that_only_connect_keep_nobody_out() {
    let home = Home::new("idle");
    let _hub = Hub::start(&home).await;
    let phone = phone(&home, true).await;
    let server = Server::start().await;
    fs::write(home.project().join("a.html"), "mine").unwrap();
    let session = shell(&phone, &home.project()).await;
    let ports = phone.page_door(DoorWay::Ports);
    let page = address(&ports, &server.port.to_string()).await;
    let file = ports.file(&session, "a.html").await.unwrap().unwrap();
    let proxied = phone.page_door(DoorWay::Proxy);
    let proxy = proxied.proxy().unwrap();
    let mut idle = Vec::new();
    let at = format!("127.0.0.1:{}", proxy.port);
    for at in [&at, authority(&page), authority(&file)] {
        for n in 0..150 {
            let mut stream = TcpStream::connect(at).await.unwrap();
            // Some begin and do not go on, and some have no password.
            if n % 3 == 1 {
                let _ = stream.write_all(b"GET / HT").await;
            } else if n % 3 == 2 && at.ends_with(&proxy.port.to_string()) {
                let _ = stream
                    .write_all(b"GET http://localhost/ HTTP/1.1\r\n\r\n")
                    .await;
            }
            idle.push(stream);
        }
    }
    let host = format!("localhost:{}", server.port);
    let ask = format!("GET http://{host}/shop HTTP/1.1\r\nHost: {host}\r\n\r\n");
    let shown = read_all(through(proxy.port, Some(&proxy.password), &ask).await).await;
    assert!(shown.contains("</title>/shop"), "{shown}");
    assert!(get(&page, "/shop").await.contains("</title>/shop"));
    let get = site(&file).await;
    assert_eq!(answered(&get("/a.html").await), ("200", "mine"));
    // And none of them stays.
    let hang_up = async {
        for stream in &mut idle {
            while stream.read(&mut [0; 1024]).await.is_ok_and(|read| read > 0) {}
        }
    };
    timeout(Duration::from_secs(20), hang_up)
        .await
        .expect("some wait for ever");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_cannot_pass_for_the_proxy() {
    let home = Home::new("realm");
    let _hub = Hub::start(&home).await;
    let phone = phone(&home, true).await;
    let mut realms = Vec::new();
    for _ in 0..2 {
        let door = phone.page_door(DoorWay::Proxy);
        let port = door.proxy().unwrap().port;
        let mut stream = through(port, None, "GET http://localhost/ HTTP/1.1\r\n\r\n").await;
        let mut said = Vec::new();
        while !said.ends_with(b"\r\n\r\n") {
            said.push(stream.read_u8().await.unwrap());
        }
        let said = String::from_utf8(said).unwrap();
        let realm = said
            .split("realm=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap();
        realms.push(realm.to_owned());
    }
    assert_ne!(realms[0], realms[1], "a page can know it");
}
