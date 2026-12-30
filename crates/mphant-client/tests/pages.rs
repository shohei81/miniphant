//! Where a page is on this device when its machine is another one: a hub played
//! by the test has the programs, so that their ports are free here.

mod common;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{Deaf, Hub, Sent, WAIT, Ws, done, send, send_data, sent};
use futures_util::SinkExt;
use mphant_client::pages::{DoorWay, PageDoor};
use mphant_client::{Client, Device, DeviceKey};
use mphant_protocol::stream::{Frame, WINDOW};
use mphant_protocol::{Command, Page, ServerMessage, Why};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::{sleep, timeout};
use tokio_tungstenite::tungstenite::Message;

/// The programs of the machine, each answering with its port.
type Programs = Arc<Mutex<Vec<Page>>>;

async fn plays(mut ws: Ws, programs: Programs) {
    let mut open = HashMap::new();
    loop {
        match sent(&mut ws).await {
            Sent::Request(asked) => match asked.command {
                Command::Pages { known, .. } => {
                    assert!(known, "each is asked again and again");
                    let pages = programs.lock().unwrap().clone();
                    send(
                        &mut ws,
                        &ServerMessage::Pages {
                            id: asked.id,
                            pages,
                        },
                    )
                    .await;
                }
                Command::Connect { port, channel } => {
                    let is_there = programs
                        .lock()
                        .unwrap()
                        .iter()
                        .any(|page| page.port == port);
                    if is_there {
                        open.insert(channel, port);
                        send(&mut ws, &done(asked.id)).await;
                    } else {
                        let refused = ServerMessage::Failed {
                            id: asked.id,
                            message: "nothing listens there".into(),
                            why: Some(Why::NoPage),
                        };
                        send(&mut ws, &refused).await;
                    }
                }
                _ => send(&mut ws, &done(asked.id)).await,
            },
            Sent::Data(channel, _) => {
                let said = format!("I am {}", open[&channel]);
                send_data(&mut ws, channel, said.as_bytes()).await;
                let end = Frame::End { channel }.write();
                ws.send(Message::binary(end)).await.unwrap();
            }
            Sent::Credit(..) | Sent::End(_) => {}
        }
    }
}

/// A client on another machine than its hub, which is what `accept` plays.
async fn afar(hub: &Hub) -> (Arc<Client>, Ws) {
    let login = hub.login_from_afar();
    let mphant_protocol::login::Reach::Peer(address) = login.reach.clone() else {
        unreachable!("it is afar");
    };
    let device = Device::new(DeviceKey::generate());
    let client = Client::start(login, Some(device), Arc::new(Deaf));
    let mut ws = hub.accept().await;
    send(&mut ws, &ServerMessage::Reach(address)).await;
    (Arc::new(client), ws)
}

async fn free() -> u16 {
    let taken = TcpListener::bind("127.0.0.1:0").await.unwrap();
    taken.local_addr().unwrap().port()
}

fn page(port: u16, session: Option<&str>) -> Page {
    Page {
        port,
        program: "vite".into(),
        session: session.map(str::to_owned),
        ..Page::default()
    }
}

async fn asks(host: &str, port: u16) -> std::io::Result<String> {
    let mut stream = TcpStream::connect((host, port)).await?;
    stream.write_all(b"who?").await?;
    let mut said = String::new();
    timeout(WAIT, stream.read_to_string(&mut said))
        .await
        .unwrap()?;
    Ok(said)
}

async fn address(door: &PageDoor, link: String) -> String {
    let address = timeout(WAIT, door.address(&link)).await.unwrap();
    address.unwrap().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_and_those_beside_it_have_their_own_ports_here() {
    let hub = Hub::for_others().await;
    let (client, ws) = afar(&hub).await;
    let (web, api, later, other) = (free().await, free().await, free().await, free().await);
    // Another program has this one here, for all addresses.
    let taken = TcpListener::bind("0.0.0.0:0").await.unwrap();
    let busy = taken.local_addr().unwrap().port();
    let pages = [
        page(web, Some("3")),
        page(api, Some("3")),
        page(busy, Some("3")),
        page(other, Some("4")),
    ];
    let programs = Programs::new(Mutex::new(pages.to_vec()));
    let plays = tokio::spawn(plays(ws, programs.clone()));

    let door = client.page_door(DoorWay::Ports);
    let link = format!("http://localhost:{web}/a");
    assert_eq!(
        address(&door, link.clone()).await,
        link,
        "as at the machine"
    );
    for host in ["127.0.0.1", "::1"] {
        assert_eq!(asks(host, web).await.unwrap(), format!("I am {web}"));
        assert_eq!(asks(host, api).await.unwrap(), format!("I am {api}"));
    }
    assert!(
        asks("127.0.0.1", other).await.is_err(),
        "it is of no page on show"
    );

    // One that is taken is at another port, and the program here has its own.
    let elsewhere = address(&door, busy.to_string()).await;
    assert_ne!(elsewhere, format!("http://localhost:{busy}/"));
    let port = elsewhere.trim_end_matches('/').rsplit_once(':').unwrap().1;
    let said = asks("127.0.0.1", port.parse().unwrap()).await;
    assert_eq!(said.unwrap(), format!("I am {busy}"));
    let mut own = TcpStream::connect(("127.0.0.1", busy)).await.unwrap();
    own.write_all(b"!").await.unwrap();
    let hears = async {
        // The door looked first whether somebody is there.
        while !matches!(taken.accept().await.unwrap().0.read_u8().await, Ok(b'!')) {}
    };
    timeout(WAIT, hears).await.expect("it went elsewhere");

    // The agent starts one more.
    programs.lock().unwrap().push(page(later, Some("3")));
    let comes = async {
        while asks("127.0.0.1", later).await.is_err() {
            sleep(Duration::from_millis(100)).await;
        }
    };
    timeout(WAIT, comes).await.expect("it is never found");

    // All that has the door shares it, and the last one closes it.
    let same = client.page_door(DoorWay::Ports);
    assert!(Arc::ptr_eq(&door, &same));
    drop(door);
    assert!(asks("127.0.0.1", web).await.is_ok());
    drop(same);
    let closes = async {
        while TcpStream::connect(("127.0.0.1", web)).await.is_ok() {
            sleep(Duration::from_millis(20)).await;
        }
    };
    timeout(WAIT, closes).await.expect("it still listens");
    plays.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_door_without_its_client_leads_nowhere() {
    let hub = Hub::for_others().await;
    let (client, ws) = afar(&hub).await;
    let port = free().await;
    let programs = Programs::new(Mutex::new(vec![page(port, None)]));
    let plays = tokio::spawn(plays(ws, programs));
    let door = client.page_door(DoorWay::Ports);
    address(&door, port.to_string()).await;
    drop(client);
    plays.abort();
    let closes = async {
        while TcpStream::connect(("127.0.0.1", port)).await.is_ok() {
            sleep(Duration::from_millis(20)).await;
        }
    };
    timeout(WAIT, closes).await.expect("it still listens");
    assert!(door.address(&port.to_string()).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hub_from_before_is_not_asked_for_pages() {
    let hub = Hub::start().await;
    let client = Arc::new(Client::start(hub.login.clone(), None, Arc::new(Deaf)));
    let mut ws = hub.accept_as(23).await;
    let door = client.page_door(DoorWay::Proxy);
    let outdated = Some(Why::Outdated);
    let refused = door.address("5173").await.unwrap();
    assert_eq!(refused.unwrap_err().why, outdated);
    let refused = door.file("1", "a.html").await.unwrap();
    assert_eq!(refused.unwrap_err().why, outdated);
    let refused = client.pages(None).await.unwrap();
    assert_eq!(refused.unwrap_err().why, outdated);
    let refused = client.tunnel(5173).opened().await;
    assert_eq!(refused.unwrap_err().why, outdated);
    // It would have taken that for a broken connection.
    let heard = tokio::spawn(async move { sent(&mut ws).await });
    let _ = timeout(WAIT, client.devices()).await;
    assert!(
        matches!(heard.await.unwrap(), Sent::Request(asked) if asked.command == Command::Devices)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_is_sent_no_more_than_it_takes_and_sends_no_more_than_is_read() {
    let hub = Hub::start().await;
    let client = Client::start(hub.login.clone(), None, Arc::new(Deaf));
    let mut ws = hub.accept().await;
    let mut tunnel = client.tunnel(5173);
    let Sent::Request(asked) = sent(&mut ws).await else {
        panic!("it asks nothing");
    };
    let Command::Connect {
        channel,
        port: 5173,
    } = asked.command
    else {
        panic!("{asked:?}");
    };
    // What is written before the answer goes along.
    let much = vec![b'x'; WINDOW as usize + 5];
    let writes = tokio::spawn(async move {
        tunnel.write_all(&much).await.unwrap();
        tunnel
    });
    let mut came = 0;
    while came < WINDOW as usize {
        match sent(&mut ws).await {
            Sent::Data(on, bytes) if on == channel => came += bytes.len(),
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(came, WINDOW as usize);
    let more = timeout(Duration::from_millis(200), sent(&mut ws)).await;
    assert!(more.is_err(), "{more:?}");
    let credit = Frame::Credit {
        channel,
        bytes: 100,
    };
    ws.send(Message::binary(credit.write())).await.unwrap();
    assert_eq!(sent(&mut ws).await, Sent::Data(channel, b"xxxxx".to_vec()));

    // The other way: room is given for what was read, and one that sends
    // without it is cut off.
    let mut tunnel = writes.await.unwrap();
    send(&mut ws, &done(asked.id)).await;
    tunnel.opened().await.unwrap();
    for _ in 0..8 {
        send_data(&mut ws, channel, &[b'y'; WINDOW as usize / 8]).await;
    }
    let mut read = vec![0; WINDOW as usize / 4];
    tunnel.read_exact(&mut read).await.unwrap();
    assert_eq!(sent(&mut ws).await, Sent::Credit(channel, WINDOW / 4));
    for _ in 0..3 {
        send_data(&mut ws, channel, &[b'z'; WINDOW as usize / 8]).await;
    }
    let Sent::Request(asked) = sent(&mut ws).await else {
        panic!("it goes on");
    };
    assert_eq!(asked.command, Command::Detach { channel });
    let mut rest = Vec::new();
    assert!(
        tunnel.read_to_end(&mut rest).await.is_err(),
        "it was cut off"
    );
    assert!(rest.len() <= WINDOW as usize);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_does_not_choose_how_many_ports_are_open_here() {
    let hub = Hub::for_others().await;
    let (client, ws) = afar(&hub).await;
    // Taken together, or the system may give the same one twice.
    let taken: Vec<_> = (0..42)
        .map(|_| std::net::TcpListener::bind("127.0.0.1:0").unwrap())
        .collect();
    let mut more: Vec<_> = taken
        .iter()
        .map(|one| one.local_addr().unwrap().port())
        .collect();
    drop(taken);
    let [web, silent] = [more.pop().unwrap(), more.pop().unwrap()];
    let mut pages = vec![page(web, Some("3"))];
    // One took the connection and said nothing.
    let said = json!({ "port": silent, "program": "nc", "session": "3", "silent": true });
    pages.push(serde_json::from_value(said).unwrap());
    pages.extend(more.iter().map(|port| page(*port, Some("3"))));
    let programs = Programs::new(Mutex::new(pages));
    let plays = tokio::spawn(plays(ws, programs));
    let door = client.page_door(DoorWay::Ports);
    address(&door, web.to_string()).await;
    assert!(
        asks("127.0.0.1", silent).await.is_err(),
        "nobody knows what it is"
    );
    let mut open = Vec::new();
    for &port in &more {
        if asks("127.0.0.1", port).await.is_ok() {
            open.push(port);
        }
    }
    assert_eq!(open.len(), 15, "with the one on show 16");
    // The user asked for this one, and gets it.
    let last = more.iter().rfind(|port| !open.contains(port)).unwrap();
    address(&door, last.to_string()).await;
    assert_eq!(
        asks("127.0.0.1", *last).await.unwrap(),
        format!("I am {last}")
    );
    plays.abort();
}
