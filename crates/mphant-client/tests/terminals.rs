//! Terminals and files on a connection, with a hub played here: attached
//! again after a lost connection, credit for what was shown and no more,
//! typing that waits for nothing, and a hub that is too old.

mod common;

use std::net::SocketAddr;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use common::{Deaf, Hub, Sent, WAIT, Ws, done, request, send, send_data, sent};
use mphant_client::{
    Client, Connection, Device, DeviceAdded, DeviceKey, Error, KeepAlive, Machine, Notice,
    Observer, Route, Status, Terminal, TerminalSink,
};
use mphant_protocol::login::{Login, Reach};
use mphant_protocol::stream::{GRANT, MAX_DATA};
use mphant_protocol::{
    ChatMessage, Command, Introduced, ServerMessage, TerminalState, Typing, Viewport,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::time::timeout;

const SIZE: Viewport = Viewport {
    cols: 100,
    rows: 30,
    dark: true,
};

fn state(cols: u16, rows: u16) -> TerminalState {
    TerminalState {
        cols,
        rows,
        typing: Typing::Insert,
        input: None,
        agent: None,
        starting: false,
    }
}

#[derive(Debug, PartialEq)]
enum Heard {
    Output(Vec<u8>),
    State(u16, u16),
    Detached(Option<String>),
}

/// Records what the terminal shows; its output blocks while the gate is
/// shut, as an emulator that is slower than the program.
struct Recorder {
    heard: mpsc::UnboundedSender<Heard>,
    open: Mutex<bool>,
    opened: Condvar,
}

impl Recorder {
    fn new(open: bool) -> (Arc<Self>, mpsc::UnboundedReceiver<Heard>) {
        let (heard, events) = mpsc::unbounded_channel();
        let recorder = Self {
            heard,
            open: Mutex::new(open),
            opened: Condvar::new(),
        };
        (Arc::new(recorder), events)
    }

    fn open(&self) {
        *self.open.lock().unwrap() = true;
        self.opened.notify_all();
    }
}

impl TerminalSink for Recorder {
    fn output(&self, bytes: Vec<u8>) {
        let open = self.open.lock().unwrap();
        drop(self.opened.wait_while(open, |open| !*open).unwrap());
        let _ = self.heard.send(Heard::Output(bytes));
    }
    fn state(&self, state: TerminalState) {
        let _ = self.heard.send(Heard::State(state.cols, state.rows));
    }
    fn detached(&self, reason: Option<mphant_client::Refusal>) {
        let _ = self
            .heard
            .send(Heard::Detached(reason.map(|refusal| refusal.message)));
    }
}

async fn next(heard: &mut mpsc::UnboundedReceiver<Heard>) -> Heard {
    timeout(WAIT, heard.recv())
        .await
        .expect("nothing was heard")
        .unwrap()
}

/// Answers the request to show session 3 and returns its channel and the
/// size it came with.
async fn attached(ws: &mut Ws) -> (u32, Option<Viewport>) {
    let asked = request(ws).await;
    let Command::Attach {
        session,
        channel,
        viewport,
    } = asked.command
    else {
        panic!("{:?} instead of an attach", asked.command);
    };
    assert_eq!(session, "3");
    send(ws, &done(asked.id)).await;
    (channel, viewport)
}

async fn tell(ws: &mut Ws, channel: u32, cols: u16, rows: u16) {
    let state = state(cols, rows);
    send(ws, &ServerMessage::Terminal { channel, state }).await;
}

/// A session shown in a sink that takes everything at once, and the hub's
/// side of it.
async fn shown() -> (
    Hub,
    Client,
    Terminal,
    Ws,
    u32,
    mpsc::UnboundedReceiver<Heard>,
) {
    let hub = Hub::start().await;
    let client = Client::start(hub.login.clone(), None, Arc::new(Deaf));
    let (recorder, heard) = Recorder::new(true);
    // Asked for before there is a connection.
    let terminal = client.attach("3".into(), Some(SIZE), recorder);
    let mut ws = hub.accept().await;
    let (channel, viewport) = attached(&mut ws).await;
    assert_eq!(viewport, Some(SIZE));
    (hub, client, terminal, ws, channel, heard)
}

#[tokio::test]
async fn a_terminal_is_shown_again_after_a_lost_connection() {
    let (hub, client, terminal, mut ws, channel, mut heard) = shown().await;
    tell(&mut ws, channel, 100, 30).await;
    send_data(&mut ws, channel, b"\x1bc$ ").await;
    assert_eq!(next(&mut heard).await, Heard::State(100, 30));
    assert_eq!(next(&mut heard).await, Heard::Output(b"\x1bc$ ".to_vec()));
    terminal.write(b"ls\r".to_vec());
    assert_eq!(sent(&mut ws).await, Sent::Data(channel, b"ls\r".to_vec()));

    // Its size was this device's: it is asked for again.
    drop(ws);
    client.reconnect();
    let mut ws = hub.accept().await;
    let (again, viewport) = attached(&mut ws).await;
    assert_ne!(again, channel);
    assert_eq!(viewport, Some(SIZE));
    // Another device takes it; coming back does not take it from there, but
    // typing does.
    tell(&mut ws, again, 50, 40).await;
    assert_eq!(next(&mut heard).await, Heard::State(50, 40));
    drop(ws);
    client.reconnect();
    let mut ws = hub.accept().await;
    let (third, viewport) = attached(&mut ws).await;
    assert_eq!(viewport, None);
    terminal.write(b"x".to_vec());
    let resize = Command::Resize {
        channel: third,
        viewport: SIZE,
    };
    assert_eq!(request(&mut ws).await.command, resize);
    assert_eq!(sent(&mut ws).await, Sent::Data(third, b"x".to_vec()));

    // What is typed while there is no connection does not arrive late.
    tell(&mut ws, third, 100, 30).await;
    assert_eq!(next(&mut heard).await, Heard::State(100, 30));
    drop(ws);
    while client.call(Command::Usage { zone: None }).await.is_ok() {}
    terminal.write(b"rm -r build\r".to_vec());
    client.reconnect();
    let mut ws = hub.accept().await;
    let (fourth, _) = attached(&mut ws).await;
    drop(terminal);
    let detach = Command::Detach { channel: fourth };
    assert_eq!(request(&mut ws).await.command, detach);
}

#[tokio::test]
async fn a_session_that_ends_or_is_refused_says_why_once() {
    let (hub, client, _terminal, mut ws, channel, mut heard) = shown().await;
    send_data(&mut ws, channel, b"bye").await;
    let over = ServerMessage::Detached {
        channel,
        reason: None,
    };
    send(&mut ws, &over).await;
    assert_eq!(next(&mut heard).await, Heard::Output(b"bye".to_vec()));
    assert_eq!(next(&mut heard).await, Heard::Detached(None));

    let (recorder, mut other) = Recorder::new(true);
    let _refused = client.attach("9".into(), None, recorder);
    let asked = request(&mut ws).await;
    let refusal = ServerMessage::Failed {
        id: asked.id,
        message: "no session 9".into(),
        why: None,
    };
    send(&mut ws, &refusal).await;
    assert_eq!(
        next(&mut other).await,
        Heard::Detached(Some("no session 9".into()))
    );

    // Neither is asked for on the next connection.
    drop(ws);
    client.reconnect();
    let mut ws = hub.accept().await;
    let usage = client.usage(None);
    tokio::pin!(usage);
    assert!(futures_util::poll!(&mut usage).is_pending());
    assert_eq!(
        request(&mut ws).await.command,
        Command::Usage { zone: None }
    );
}

#[tokio::test]
async fn credit_is_for_what_was_shown_and_typing_waits_for_none_of_it() {
    let hub = Hub::start().await;
    let client = Client::start(hub.login.clone(), None, Arc::new(Deaf));
    let (recorder, mut heard) = Recorder::new(false);
    let terminal = client.attach("3".into(), Some(SIZE), recorder.clone());
    let mut ws = hub.accept().await;
    let (channel, _) = attached(&mut ws).await;

    // A flood the emulator takes nothing of.
    let piece = vec![b'x'; MAX_DATA];
    let pieces = 2 * GRANT as usize / MAX_DATA;
    for _ in 0..pieces {
        send_data(&mut ws, channel, &piece).await;
    }
    terminal.write(vec![3]);
    // The first thing the hub hears is Ctrl-C, not credit.
    assert_eq!(sent(&mut ws).await, Sent::Data(channel, vec![3]));
    let early = timeout(Duration::from_millis(200), sent(&mut ws)).await;
    assert!(early.is_err(), "{early:?} while nothing was shown");

    recorder.open();
    for _ in 0..pieces {
        assert_eq!(next(&mut heard).await, Heard::Output(piece.clone()));
    }
    assert_eq!(sent(&mut ws).await, Sent::Credit(channel, GRANT));
    assert_eq!(sent(&mut ws).await, Sent::Credit(channel, GRANT));
}

#[tokio::test]
async fn giving_the_size_up_shows_the_terminal_as_it_is() {
    let (_hub, _client, terminal, mut ws, channel, _heard) = shown().await;
    terminal.release();
    let detach = Command::Detach { channel };
    assert_eq!(request(&mut ws).await.command, detach);
    let (again, viewport) = attached(&mut ws).await;
    assert_eq!(viewport, None);
    terminal.write(b"x".to_vec());
    assert_eq!(sent(&mut ws).await, Sent::Data(again, b"x".to_vec()));
    terminal.resize(SIZE);
    let resize = Command::Resize {
        channel: again,
        viewport: SIZE,
    };
    assert_eq!(request(&mut ws).await.command, resize);
}

#[tokio::test]
async fn files_go_both_ways() {
    let hub = Hub::start().await;
    let client = Client::start(hub.login.clone(), None, Arc::new(Deaf));
    let mut ws = hub.accept().await;
    let file: Vec<u8> = (0..3 * GRANT).map(|i| (i % 251) as u8).collect();

    let (uploaded, ()) = tokio::join!(client.upload("a.png".into(), file.clone()), async {
        let asked = request(&mut ws).await;
        let Command::Upload {
            name,
            size,
            channel,
        } = asked.command
        else {
            panic!("{:?} instead of an upload", asked.command);
        };
        assert_eq!((name.as_str(), size), ("a.png", file.len() as u64));
        let mut got = Vec::new();
        while got.len() < file.len() {
            let Sent::Data(on, bytes) = sent(&mut ws).await else {
                panic!("no data");
            };
            assert_eq!(on, channel);
            got.extend(bytes);
        }
        assert_eq!(got, file);
        let there = ServerMessage::Uploaded {
            id: asked.id,
            path: "/tmp/a.png".into(),
        };
        send(&mut ws, &there).await;
    });
    assert_eq!(uploaded.unwrap(), Ok("/tmp/a.png".into()));

    let (downloaded, ()) = tokio::join!(client.download("3".into(), "a.png".into()), async {
        let asked = request(&mut ws).await;
        let Command::Download { channel, .. } = asked.command else {
            panic!("{:?} instead of a download", asked.command);
        };
        let size = file.len() as u64;
        send(
            &mut ws,
            &ServerMessage::Download {
                id: asked.id,
                size,
                whole: None,
            },
        )
        .await;
        for piece in file.chunks(MAX_DATA) {
            send_data(&mut ws, channel, piece).await;
        }
        assert_eq!(sent(&mut ws).await, Sent::Credit(channel, GRANT));
    });
    assert_eq!(downloaded.unwrap(), Ok(file.clone()));
}

#[tokio::test]
async fn a_refused_upload_stops_and_a_broken_download_says_why() {
    let hub = Hub::start().await;
    let client = Client::start(hub.login.clone(), None, Arc::new(Deaf));
    let mut ws = hub.accept().await;
    let fail = |id| ServerMessage::Failed {
        id,
        message: "the disk is full".into(),
        why: None,
    };

    // More than the sockets between the two hold.
    let large = vec![7; 32 << 20];
    let (uploaded, ()) = tokio::join!(client.upload("a.mov".into(), large), async {
        let asked = request(&mut ws).await;
        send(&mut ws, &fail(asked.id)).await;
    });
    assert_eq!(uploaded.unwrap(), Err("the disk is full".into()));
    let usage = client.usage(None);
    tokio::pin!(usage);
    assert!(futures_util::poll!(&mut usage).is_pending());
    let mut rest = 0;
    loop {
        match sent(&mut ws).await {
            Sent::Data(_, bytes) => rest += bytes.len(),
            Sent::Request(asked) => {
                assert_eq!(asked.command, Command::Usage { zone: None });
                break;
            }
            other => panic!("{other:?} for an upload"),
        }
    }
    assert!(rest < 32 << 20, "all of it was sent");

    let (downloaded, ()) = tokio::join!(client.download("3".into(), "a".into()), async {
        let asked = request(&mut ws).await;
        let Command::Download { channel, .. } = asked.command else {
            panic!("{:?} instead of a download", asked.command);
        };
        let size = 100;
        send(
            &mut ws,
            &ServerMessage::Download {
                id: asked.id,
                size,
                whole: None,
            },
        )
        .await;
        send_data(&mut ws, channel, b"half").await;
        let broken = ServerMessage::Detached {
            channel,
            reason: Some("the file changed".into()),
        };
        send(&mut ws, &broken).await;
    });
    assert_eq!(downloaded.unwrap(), Err("the file changed".into()));
}

#[tokio::test]
async fn an_upload_nobody_waits_for_stops() {
    let hub = Hub::start().await;
    let client = Client::start(hub.login.clone(), None, Arc::new(Deaf));
    let mut ws = hub.accept().await;

    // More than the sockets between the two hold.
    let size = 32 << 20;
    let mut upload = Box::pin(client.upload("a.mov".into(), vec![7; size]));
    assert!(futures_util::poll!(&mut upload).is_pending());
    let asked = request(&mut ws).await;
    let Command::Upload { channel, .. } = asked.command else {
        panic!("{:?} instead of an upload", asked.command);
    };
    drop(upload);
    let mut rest = 0;
    let detached = loop {
        match timeout(WAIT, sent(&mut ws)).await.unwrap() {
            Sent::Data(_, bytes) => rest += bytes.len(),
            Sent::Request(asked) => break asked,
            other => panic!("{other:?} for an upload"),
        }
        assert!(rest < size, "all of it was sent");
    };
    assert_eq!(detached.command, Command::Detach { channel });
    send(&mut ws, &done(detached.id)).await;

    // Nothing more of it comes before what is asked next.
    let (used, ()) = tokio::join!(client.call(Command::Usage { zone: None }), async {
        let asked = request(&mut ws).await;
        assert_eq!(asked.command, Command::Usage { zone: None });
        send(&mut ws, &done(asked.id)).await;
    });
    used.unwrap();
}

/// The id and the channel of the request for a file.
async fn download(ws: &mut Ws) -> (u64, u32) {
    let asked = request(ws).await;
    let Command::Download { channel, .. } = asked.command else {
        panic!("{:?} instead of a download", asked.command);
    };
    (asked.id, channel)
}

/// A file of `size` bytes still comes whole on the connection, in pieces of
/// which the last is not a full one.
async fn still_downloads(client: &Client, ws: &mut Ws, size: usize) {
    let file: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
    let (downloaded, ()) = tokio::join!(client.download("3".into(), "b".into()), async {
        let (id, channel) = download(ws).await;
        let size = file.len() as u64;
        send(
            ws,
            &ServerMessage::Download {
                id,
                size,
                whole: None,
            },
        )
        .await;
        for piece in file.chunks(MAX_DATA) {
            send_data(ws, channel, piece).await;
        }
    });
    assert_eq!(downloaded.unwrap(), Ok(file));
}

#[tokio::test]
async fn a_file_that_comes_before_its_size_is_refused() {
    let hub = Hub::start().await;
    let client = Client::start(hub.login.clone(), None, Arc::new(Deaf));
    let mut ws = hub.accept().await;

    let (downloaded, ()) = tokio::join!(client.download("3".into(), "a".into()), async {
        let (id, channel) = download(&mut ws).await;
        for _ in 0..2 * GRANT as usize / MAX_DATA {
            send_data(&mut ws, channel, &[b'x'; MAX_DATA]).await;
        }
        // The first thing the hub hears is that, not credit for more.
        let detach = Command::Detach { channel };
        assert_eq!(request(&mut ws).await.command, detach);
        // Too late.
        let size = 2 * u64::from(GRANT);
        send(
            &mut ws,
            &ServerMessage::Download {
                id,
                size,
                whole: None,
            },
        )
        .await;
    });
    assert!(
        matches!(downloaded, Err(Error::Protocol(_))),
        "{downloaded:?}"
    );

    // Neither the rest of it nor its size is taken for the next one's.
    still_downloads(&client, &mut ws, MAX_DATA + 1).await;
}

#[tokio::test]
async fn a_file_longer_than_its_size_is_refused() {
    let hub = Hub::start().await;
    let client = Client::start(hub.login.clone(), None, Arc::new(Deaf));
    let mut ws = hub.accept().await;

    for pieces in [&[101][..], &[60, 41]] {
        let (downloaded, channel) = tokio::join!(client.download("3".into(), "a".into()), async {
            let (id, channel) = download(&mut ws).await;
            send(
                &mut ws,
                &ServerMessage::Download {
                    id,
                    size: 100,
                    whole: None,
                },
            )
            .await;
            for &piece in pieces {
                send_data(&mut ws, channel, &vec![b'x'; piece]).await;
            }
            channel
        });
        assert!(
            matches!(downloaded, Err(Error::Protocol(_))),
            "{pieces:?}: {downloaded:?}"
        );
        let detach = Command::Detach { channel };
        assert_eq!(request(&mut ws).await.command, detach);
    }

    still_downloads(&client, &mut ws, 100).await;
    still_downloads(&client, &mut ws, 0).await;
}

struct Statuses(mpsc::UnboundedSender<Status>);

impl Observer for Statuses {
    fn status_changed(&self, status: Status) {
        let _ = self.0.send(status);
    }
    fn machine_changed(&self, _: Machine) {}
    fn notice(&self, _: Notice) {}
    fn session_chat_message(&self, _: String, _: ChatMessage) {}
    fn session_chat_cleared(&self, _: String) {}
    fn notices_seen(&self, _: Vec<u64>) {}
    fn route_changed(&self, _: Route) {}
    fn login_changed(&self, _: Login) {}
    fn device_added(&self, _: DeviceAdded) {}
    fn introduced(&self, _: Vec<Introduced>) {}
    fn asked(&self, _: Option<mphant_client::WantsIn>) {}
    fn let_back(&self, _: mphant_protocol::Introduced) {}
    fn visible(&self, _: Option<String>) {}
}

#[tokio::test]
async fn an_attempt_nobody_asked_for_is_not_told() {
    let hub = Hub::start().await;
    let login = hub.login.clone();
    drop(hub);
    let (statuses, mut status) = mpsc::unbounded_channel();
    let client = Client::start(login, None, Arc::new(Statuses(statuses)));
    let mut next = async || {
        timeout(WAIT, status.recv())
            .await
            .expect("nothing was said")
            .unwrap()
    };
    assert!(matches!(next().await, Status::Connecting));
    assert!(matches!(next().await, Status::Retrying(_)));
    assert!(matches!(next().await, Status::Retrying(_)));
    client.reconnect();
    assert!(matches!(next().await, Status::Connecting));
    assert!(matches!(next().await, Status::Retrying(_)));
}

/// Shorter than an attempt that gets no answer lasts by itself.
const SOON: Duration = Duration::from_secs(8);

#[tokio::test]
async fn an_attempt_without_an_answer_is_made_anew_when_asked() {
    let hub = Hub::start().await;
    let (statuses, mut status) = mpsc::unbounded_channel();
    let client = Client::start(hub.login.clone(), None, Arc::new(Statuses(statuses)));
    let _first = hub.ignore().await;
    // What is asked for meanwhile waits for the attempt that gets through.
    let (answer, _ws) = tokio::join!(client.call(Command::Devices), async {
        client.reconnect();
        let mut ws = timeout(SOON, hub.accept()).await.expect("it did not try");
        let asked = request(&mut ws).await;
        assert_eq!(asked.command, Command::Devices);
        send(&mut ws, &done(asked.id)).await;
        ws
    });
    assert!(
        matches!(answer, Ok(ServerMessage::Done { .. })),
        "{answer:?}"
    );
    loop {
        match status.recv().await.unwrap() {
            Status::Connecting => {}
            Status::Connected => break,
            other => panic!("{other:?}, though no attempt failed"),
        }
    }
}

#[tokio::test]
async fn an_attempt_from_the_network_before_is_made_anew_on_this_one() {
    let hub = Hub::start().await;
    let phone = Device::new(DeviceKey::generate());
    let _client = Client::start(hub.login_from_afar(), Some(phone.clone()), Arc::new(Deaf));
    let _first = hub.ignore().await;
    phone.network_changed();
    let second = timeout(SOON, hub.ignore()).await;
    second.expect("it held on to the network from before");
}

#[tokio::test]
async fn a_device_put_to_sleep_as_it_connects_lets_go_at_once() {
    let hub = Hub::start().await;
    let phone = Device::new(DeviceKey::generate());
    let (statuses, mut status) = mpsc::unbounded_channel();
    let client = Client::start(
        hub.login_from_afar(),
        Some(phone.clone()),
        Arc::new(Statuses(statuses)),
    );
    let mut first = hub.ignore().await;
    phone.sleep();
    let ended = timeout(SOON, first.read_to_end(&mut Vec::new())).await;
    ended.expect("it went on connecting").unwrap();
    assert!(matches!(status.recv().await, Some(Status::Connecting)));
    let slept = status.recv().await;
    assert!(
        matches!(slept, Some(Status::Retrying(Error::Closed(_)))),
        "{slept:?}"
    );
    // Not even when asked.
    client.reconnect();
    let again = timeout(Duration::from_millis(300), hub.ignore()).await;
    assert!(again.is_err(), "it connected in its sleep");
    phone.wake();
    let awake = timeout(SOON, hub.ignore()).await;
    awake.expect("it did not connect as it woke");
    assert!(matches!(status.recv().await, Some(Status::Connecting)));
}

#[tokio::test]
async fn an_outdated_hub_is_left_alone_until_it_was_updated() {
    let hub = Hub::start().await;
    let (statuses, mut status) = mpsc::unbounded_channel();
    let client = Client::start(hub.login.clone(), None, Arc::new(Statuses(statuses)));
    let _old = hub.accept_as(16).await;
    let error = timeout(WAIT, async {
        loop {
            match status.recv().await.unwrap() {
                Status::Connecting => {}
                Status::Retrying(e) => return e,
                other => panic!("{other:?} with a hub that is too old"),
            }
        }
    })
    .await
    .expect("nothing was said");
    assert!(matches!(error, Error::Outdated), "{error:?}");
    assert!(error.to_string().contains("update Miniphant on"), "{error}");
    // Not again within the seconds any other failure takes.
    let again = timeout(Duration::from_secs(3), status.recv()).await;
    assert!(again.is_err(), "{again:?}");

    // Updated, and the user asks to try again.
    client.reconnect();
    let _new = hub.accept().await;
    let connected = timeout(WAIT, async {
        while !matches!(status.recv().await.unwrap(), Status::Connected) {}
    });
    connected.await.expect("never connected");
}

#[tokio::test]
async fn checking_an_outdated_hub_says_so() {
    let hub = Hub::start().await;
    let login = hub.login.clone();
    let (checked, _ws) = tokio::join!(Connection::check(&login, None), hub.accept_as(16));
    let mphant_client::check::Checked::Unreached(unreached) = checked else {
        panic!("an old hub counts as reached");
    };
    assert_eq!(unreached.hints, [mphant_client::check::Hint::Outdated]);
}

/// A hub that is there and ends each connection soon, as one that a device
/// cannot keep up with does.
#[tokio::test]
async fn a_connection_that_never_lasts_is_made_less_and_less_often() {
    let hub = Hub::start().await;
    let _client = Client::start(hub.login.clone(), None, Arc::new(Deaf));
    let mut one = hub.accept().await;
    for least in [1, 2, 4] {
        let since = tokio::time::Instant::now();
        drop(one);
        one = hub.accept().await;
        let waited = since.elapsed();
        assert!(waited >= Duration::from_secs(least), "{waited:?}");
    }
}

/// Lets a tenth of a megabyte a second through, in pieces.
async fn slowly(from: SocketAddr) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((near, _)) = listener.accept().await {
            let (mut hears, mut says) = near.into_split();
            let (mut from, mut to) = TcpStream::connect(from).await.unwrap().into_split();
            tokio::spawn(async move { tokio::io::copy(&mut hears, &mut to).await });
            tokio::spawn(async move {
                let mut bytes = vec![0; 10_000];
                while let Ok(read @ 1..) = from.read(&mut bytes).await {
                    tokio::time::sleep(Duration::from_millis(read as u64 / 100)).await;
                    if says.write_all(&bytes[..read]).await.is_err() {
                        return;
                    }
                }
            });
        }
    });
    addr
}

#[tokio::test(flavor = "multi_thread")]
async fn one_long_answer_on_a_slow_line_is_no_silence() {
    let hub = Hub::start().await;
    let mut login = hub.login.clone();
    let Reach::Local(addr) = login.reach else {
        panic!("it is on this machine");
    };
    login.reach = Reach::Local(slowly(addr).await);
    let quick = KeepAlive {
        after: Duration::from_millis(500),
        within: Duration::from_secs(4),
    };
    let client = Client::start_with(login, None, Arc::new(Deaf), quick);
    let mut ws = hub.accept().await;
    let (read, ()) = tokio::join!(client.read("3".into(), 10), async {
        let asked = request(&mut ws).await;
        let text = "x".repeat(800_000);
        send(&mut ws, &ServerMessage::Text { id: asked.id, text }).await;
    });
    assert_eq!(read.unwrap().unwrap().len(), 800_000);
}
