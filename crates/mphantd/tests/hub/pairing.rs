//! Paired devices: trust, revoking, reconnecting, and notices.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use mphant_client::{
    Client, Connection, DeviceAdded, Error, KeepAlive, Machine, Notice, Observer, Received, Route,
    Status,
};
use mphant_protocol::login::Login;
use mphant_protocol::{ChatMessage, Command, DeviceKind, Introduced, NewSession, ServerMessage};
use mphantd::{devices, store};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio::time::{sleep, timeout};

use crate::common::{Home, Hub, WAIT, at, pair};

/// Forwards everything a [`Client`] reports.
struct Recorder(mpsc::UnboundedSender<Seen>);

#[derive(Debug)]
enum Seen {
    Status(Status),
    Machine(Machine),
    Notice(Notice),
    NoticesViewed(Vec<u64>),
}

impl Observer for Recorder {
    fn status_changed(&self, status: Status) {
        let _ = self.0.send(Seen::Status(status));
    }

    fn machine_changed(&self, machine: Machine) {
        let _ = self.0.send(Seen::Machine(machine));
    }

    fn notice(&self, notice: Notice) {
        let _ = self.0.send(Seen::Notice(notice));
    }

    fn session_chat_message(&self, _: String, _: ChatMessage) {}

    fn session_chat_cleared(&self, _: String) {}

    fn notices_seen(&self, notices: Vec<u64>) {
        let _ = self.0.send(Seen::NoticesViewed(notices));
    }

    fn route_changed(&self, _: Route) {}

    fn login_changed(&self, _: Login) {}

    fn device_added(&self, _: DeviceAdded) {}

    fn introduced(&self, _: Vec<Introduced>) {}
    fn asked(&self, _: Option<mphant_client::WantsIn>) {}
    fn let_back(&self, _: mphant_protocol::Introduced) {}
    fn visible(&self, _: Option<String>) {}
}

async fn wait_for(seen: &mut mpsc::UnboundedReceiver<Seen>, wanted: impl Fn(&Seen) -> bool) {
    timeout(WAIT, async {
        while !wanted(&seen.recv().await.unwrap()) {}
    })
    .await
    .expect("never seen");
}

fn watch(addr: &str, home: &Home, device: &str) -> (Client, mpsc::UnboundedReceiver<Seen>) {
    let (events, seen) = mpsc::unbounded_channel();
    let login = at(addr, pair(&home.0, device, true));
    let client = Client::start(login, None, Arc::new(Recorder(events)));
    (client, seen)
}

#[tokio::test]
async fn unknown_secret_is_rejected() {
    let home = Home::new("rejected");
    let _hub = Hub::start(&home).await;
    let mut login = pair(&home.0, "phone", true);
    login.secret = [0; 32];

    let result = Connection::open(&login, None).await;
    assert!(matches!(result, Err(Error::Rejected)), "{:?}", result.err());
}

#[tokio::test]
async fn hub_with_another_certificate_is_not_trusted() {
    let home = Home::new("pinned");
    let impostor = Home::new("impostor");
    let login = pair(&home.0, "phone", true);
    // The impostor accepts the same secret but holds a different identity.
    std::fs::copy(home.0.join("devices.json"), impostor.0.join("devices.json")).unwrap();
    let hub = Hub::start(&impostor).await;

    let result = Connection::open(&at(&hub.addr, login), None).await;
    assert!(
        matches!(result, Err(Error::Untrusted(_))),
        "{:?}",
        result.err()
    );
}

#[tokio::test]
async fn revoking_a_device_closes_its_connection() {
    let home = Home::new("revoked");
    let _hub = Hub::start(&home).await;
    let login = pair(&home.0, "phone", true);
    let mut phone = Connection::open(&login, None).await.unwrap();
    timeout(WAIT, phone.recv()).await.unwrap().unwrap();

    devices::revoke(&home.0, "phone", devices::Revoker::Here).unwrap();

    // Whatever the hub had already sent still arrives; then it hangs up.
    let closed = loop {
        if let Err(e) = timeout(WAIT, phone.recv()).await.unwrap() {
            break e;
        }
    };
    assert!(matches!(closed, Error::Closed(_)), "{closed:?}");
    let again = Connection::open(&login, None).await;
    assert!(matches!(again, Err(Error::Rejected)), "{:?}", again.err());
}

#[tokio::test]
async fn client_connects_once_the_hub_appears() {
    let home = Home::new("late");
    let login = pair(&home.0, "phone", true);
    // A port held without accepting anything else: once it is let go, the
    // hub listens there.
    let held = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = held.local_addr().unwrap().to_string();
    let refusing = tokio::spawn({
        held.set_nonblocking(true).unwrap();
        let held = TcpListener::from_std(held).unwrap();
        async move {
            while let Ok((stream, _)) = held.accept().await {
                let _ = stream.set_zero_linger();
            }
        }
    });
    let (events, mut seen) = mpsc::unbounded_channel();
    let _client = Client::start(at(&addr, login), None, Arc::new(Recorder(events)));
    wait_for(&mut seen, |s| {
        matches!(s, Seen::Status(Status::Retrying(Error::Unreachable(_))))
    })
    .await;
    refusing.abort();
    let _ = refusing.await;
    let _hub = Hub::listen(&home, &addr).await;

    // After its backoff, which may be several attempts on a busy machine.
    wait_for(&mut seen, |s| matches!(s, Seen::Status(Status::Connected))).await;
    wait_for(&mut seen, |s| {
        matches!(s, Seen::Machine(m) if !m.name.is_empty()
            && m.protocol == mphant_protocol::PROTOCOL_VERSION
            && m.version.as_deref() == Some(env!("CARGO_PKG_VERSION"))
            && m.control
            && m.sessions.is_empty())
    })
    .await;
}

#[tokio::test]
async fn client_stops_for_good_once_revoked() {
    let home = Home::new("stopped");
    let hub = Hub::start(&home).await;
    let (client, mut seen) = watch(&hub.addr, &home, "phone");
    wait_for(&mut seen, |s| matches!(s, Seen::Machine(_))).await;

    devices::revoke(&home.0, "phone", devices::Revoker::Here).unwrap();

    wait_for(&mut seen, |s| {
        matches!(s, Seen::Status(Status::Stopped(Error::Rejected)))
    })
    .await;
    let read = Command::Read {
        session: "1".into(),
        lines: 1,
    };
    assert!(matches!(client.call(read).await, Err(Error::Closed(_))));
}

#[test]
fn devices_paired_at_once_are_all_kept() {
    let home = Home::new("pairmany");
    const DEVICES: usize = 32;
    let start = std::sync::Barrier::new(DEVICES);
    std::thread::scope(|scope| {
        for n in 0..DEVICES {
            let (home, start) = (&home.0, &start);
            scope.spawn(move || {
                start.wait();
                devices::join(home, &format!("phone {n}"), DeviceKind::Phone, true).unwrap();
            });
        }
    });
    let paired = devices::list(&home.0).unwrap();
    assert_eq!(paired.len(), DEVICES, "{paired:?}");

    // Revoking at once loses none either.
    let start = std::sync::Barrier::new(DEVICES / 2);
    std::thread::scope(|scope| {
        for n in 0..DEVICES / 2 {
            let (home, start) = (&home.0, &start);
            scope.spawn(move || {
                start.wait();
                devices::revoke(home, &format!("phone {n}"), devices::Revoker::Here).unwrap();
            });
        }
    });
    assert_eq!(devices::list(&home.0).unwrap().len(), DEVICES / 2);
}

#[tokio::test]
async fn devices_come_while_others_wait_for_the_registry_and_no_change_is_lost() {
    let home = Home::new("registry");
    let _hub = Hub::start(&home).await;
    let [laptop, phone, ..] =
        ["laptop", "phone", "tablet", "watch"].map(|name| pair(&home.0, name, true));
    let mut laptop = Connection::open(&laptop, None).await.unwrap();
    timeout(WAIT, laptop.recv()).await.unwrap().unwrap();

    // As `mphd` has it while it writes there.
    let held = store::lock(&home.0.join("devices.lock")).unwrap();
    let phone = Connection::open(&phone, None).await;
    let mut phone = phone.expect("it waits for the registry");

    let rename = |from: &str, to: &str| Command::RenameDevice {
        from: from.to_owned(),
        to: to.to_owned(),
    };
    let (one, other, ()) = timeout(WAIT, async {
        tokio::join!(
            laptop.call(rename("tablet", "slate")),
            phone.call(rename("watch", "clock")),
            async {
                sleep(Duration::from_millis(200)).await;
                drop(held);
            }
        )
    })
    .await
    .expect("nobody answers");
    // Whoever is told of a change finds it on the disk.
    let names = |answer: ServerMessage| -> Vec<String> {
        let ServerMessage::Devices { devices, .. } = answer else {
            panic!("no devices: {answer:?}");
        };
        devices.into_iter().map(|device| device.name).collect()
    };
    assert!(names(one.unwrap()).contains(&"slate".to_owned()));
    assert!(names(other.unwrap()).contains(&"clock".to_owned()));
    let kept = devices::list(&home.0).unwrap().into_iter();
    let mut kept: Vec<String> = kept.map(|device| device.name).collect();
    kept.sort();
    assert_eq!(kept, ["clock", "laptop", "phone", "slate"]);
}

#[tokio::test]
async fn a_device_was_last_connected_when_the_hub_stopped() {
    let home = Home::new("lastseen");
    let hub = Hub::start(&home).await;
    let login = pair(&home.0, "phone", true);
    let mut phone = Connection::open(&login, None).await.unwrap();
    timeout(WAIT, phone.recv()).await.unwrap().unwrap();
    let noted = || devices::last_seen(&home.0).unwrap().into_values().next();
    let came = timeout(WAIT, async {
        loop {
            if let Some(at) = noted() {
                return at;
            }
            sleep(Duration::from_millis(10)).await;
        }
    });
    let came = came.await.expect("it is never noted");
    sleep(Duration::from_millis(1100)).await;
    hub.stop();
    assert!(noted() > Some(came));
}

/// The notices some device saw, as the next report says.
async fn viewed(seen: &mut mpsc::UnboundedReceiver<Seen>) -> Vec<u64> {
    timeout(WAIT, async {
        loop {
            if let Seen::NoticesViewed(ids) = seen.recv().await.unwrap() {
                return ids;
            }
        }
    })
    .await
    .expect("no notice was seen")
}

/// The next notice titled `title`.
async fn notice(seen: &mut mpsc::UnboundedReceiver<Seen>, title: &str) -> Notice {
    timeout(WAIT, async {
        loop {
            if let Seen::Notice(notice) = seen.recv().await.unwrap()
                && notice.title == title
            {
                return notice;
            }
        }
    })
    .await
    .expect("the notice did not come")
}

fn notify(title: &str, session: Option<&str>) -> Command {
    Command::Notify {
        title: title.into(),
        body: String::new(),
        session: session.map(str::to_owned),
    }
}

#[tokio::test]
async fn what_one_device_saw_clears_the_notifications_of_all() {
    let home = Home::new("seen");
    let hub = Hub::start(&home).await;
    let (laptop, mut on_laptop) = watch(&hub.addr, &home, "laptop");
    let (phone, mut on_phone) = watch(&hub.addr, &home, "phone");
    wait_for(&mut on_phone, |s| matches!(s, Seen::Machine(_))).await;

    // A notice opened on one device is seen on all of them, once.
    laptop.call(notify("Backup done", None)).await.unwrap();
    let backup = notice(&mut on_phone, "Backup done").await.id;
    assert_eq!(notice(&mut on_laptop, "Backup done").await.id, backup);
    let opened = Command::SeenNotice { notice: backup };
    phone.call(opened.clone()).await.unwrap();
    assert_eq!(viewed(&mut on_laptop).await, [backup]);
    assert_eq!(viewed(&mut on_phone).await, [backup]);
    phone.call(opened).await.unwrap();

    // One about a session is seen with the session.
    let refused = laptop.call(notify("Built", Some("1"))).await.unwrap();
    assert!(
        matches!(&refused, ServerMessage::Failed { message, .. } if message == "no such session"),
        "{refused:?}"
    );
    let open = Command::NewSession(NewSession {
        cwd: home.project().to_str().unwrap().into(),
        ..NewSession::default()
    });
    let ServerMessage::SessionOpened { session, .. } = laptop.call(open).await.unwrap() else {
        panic!("no session opened");
    };
    laptop.call(notify("Built", Some(&session))).await.unwrap();
    laptop.call(notify("Unrelated", None)).await.unwrap();
    let built = notice(&mut on_phone, "Built").await;
    assert_eq!(built.session.as_deref(), Some(session.as_str()));
    phone.call(Command::Seen { session }).await.unwrap();
    assert_eq!(viewed(&mut on_laptop).await, [built.id]);

    // A device that connects later hears what was seen before it came.
    let (_tablet, mut on_tablet) = watch(&hub.addr, &home, "tablet");
    assert_eq!(viewed(&mut on_tablet).await, [backup, built.id]);
}

#[tokio::test]
async fn the_answer_to_a_notice_names_it_among_others_with_the_same_words() {
    let home = Home::new("samewords");
    let _hub = Hub::start(&home).await;
    let connect = async |device| {
        let login = pair(&home.0, device, true);
        Connection::open(&login, None).await.unwrap()
    };
    let (mut phone, mut laptop) = (connect("phone").await, connect("laptop").await);
    let named = |answer: ServerMessage| match answer {
        ServerMessage::Done {
            notice: Some(id), ..
        } => id,
        answer => panic!("the answer names no notice: {answer:?}"),
    };
    let (by_laptop, by_phone) = tokio::join!(
        laptop.call(notify("Backup done", None)),
        phone.call(notify("Backup done", None))
    );
    assert_ne!(named(by_laptop.unwrap()), named(by_phone.unwrap()));
}

/// Passes bytes between clients and the hub at `hub`. Once `cut` is set,
/// the connections open until then carry nothing more either way but stay
/// open, as when a NAT or a Wi-Fi network forgets them; new ones work.
async fn start_forgetful_network(hub: String, cut: Arc<AtomicBool>) -> String {
    use std::sync::atomic::AtomicU64;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let accepted = Arc::new(AtomicU64::new(0));
    let forgotten_below = Arc::new(AtomicU64::new(0));
    tokio::spawn(async move {
        loop {
            let (client, _) = listener.accept().await.unwrap();
            let number = accepted.fetch_add(1, Ordering::SeqCst);
            let server = tokio::net::TcpStream::connect(&hub).await.unwrap();
            let (cut, accepted, forgotten_below) =
                (cut.clone(), accepted.clone(), forgotten_below.clone());
            let forgotten = move || {
                if cut.swap(false, Ordering::SeqCst) {
                    forgotten_below.store(accepted.load(Ordering::SeqCst), Ordering::SeqCst);
                }
                number < forgotten_below.load(Ordering::SeqCst)
            };
            let pass = move |mut from: tokio::net::tcp::OwnedReadHalf,
                             mut to: tokio::net::tcp::OwnedWriteHalf| async move {
                let mut buffer = vec![0; 16 * 1024];
                loop {
                    let n = match from.read(&mut buffer).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => n,
                    };
                    if !forgotten() && to.write_all(&buffer[..n]).await.is_err() {
                        return;
                    }
                }
            };
            let (from_client, to_client) = client.into_split();
            let (from_hub, to_hub) = server.into_split();
            tokio::spawn(pass.clone()(from_client, to_hub));
            tokio::spawn(pass(from_hub, to_client));
        }
    });
    addr
}

#[tokio::test]
async fn a_connection_the_network_dropped_silently_is_noticed_and_made_again() {
    let home = Home::new("keepalive");
    let hub = Hub::start(&home).await;
    let cut = Arc::new(AtomicBool::new(false));
    let addr = start_forgetful_network(hub.addr.clone(), cut.clone()).await;
    let keep_alive = KeepAlive {
        after: Duration::from_millis(300),
        within: Duration::from_secs(4),
    };
    let (events, mut seen) = mpsc::unbounded_channel();
    let login = at(&addr, pair(&home.0, "phone", true));
    let client = Client::start_with(login, None, Arc::new(Recorder(events)), keep_alive);
    wait_for(&mut seen, |s| matches!(s, Seen::Machine(_))).await;

    // A quiet connection that works stays up, ping after ping.
    sleep(Duration::from_millis(1500)).await;
    while let Ok(event) = seen.try_recv() {
        assert!(!matches!(event, Seen::Status(_)), "{event:?}");
    }

    // The network forgets it: no error, no close, just nothing.
    cut.store(true, Ordering::SeqCst);
    let lost = tokio::time::Instant::now();
    wait_for(&mut seen, |s| {
        matches!(s, Seen::Status(Status::Retrying(Error::Unreachable(why)))
            if why == "the hub stopped answering")
    })
    .await;
    // It is its silence that tells, long before the network would.
    let noticed = lost.elapsed();
    assert!(noticed < keep_alive.within * 4, "{noticed:?}");

    // A new connection is made, and works.
    wait_for(&mut seen, |s| matches!(s, Seen::Status(Status::Connected))).await;
    assert!(matches!(
        client.call(notify("back", None)).await.unwrap(),
        ServerMessage::Done { .. }
    ));
}

#[tokio::test]
async fn a_device_that_may_only_watch_reads_no_files_of_a_session_at_home() {
    let home = Home::new("watch-home");
    let _hub = Hub::start(&home).await;
    std::fs::create_dir_all(home.user().join(".ssh")).unwrap();
    std::fs::write(home.user().join(".ssh/id_ed25519"), "the key\n").unwrap();
    let mut laptop = Connection::open(&pair(&home.0, "laptop", true), None)
        .await
        .unwrap();
    let opened = laptop
        .call(Command::NewSession(NewSession {
            cwd: home.user().to_str().unwrap().into(),
            ..NewSession::default()
        }))
        .await
        .unwrap();
    let ServerMessage::SessionOpened { session, .. } = opened else {
        panic!("{opened:?}");
    };
    let login = pair(&home.0, "tablet", false);
    let mut tablet = Connection::open(&login, None).await.unwrap();
    let path = ".ssh/id_ed25519";
    for command in [
        Command::Files {
            session: session.clone(),
            path: ".ssh".into(),
        },
        Command::ReadFile {
            session: session.clone(),
            path: path.into(),
        },
        Command::Download {
            session: session.clone(),
            path: path.into(),
            channel: 1,
            part: None,
            page: None,
        },
        Command::FindFiles {
            session: session.clone(),
            query: "id_".into(),
            limit: 10,
        },
        Command::FindText {
            session: session.clone(),
            query: "the key".into(),
            limit: 10,
        },
        Command::Diff {
            session: session.clone(),
            turn: None,
        },
    ] {
        let told = format!("{command:?}");
        let answer = tablet.call(command).await.unwrap();
        let ServerMessage::Failed { message, .. } = answer else {
            panic!("{told}: {answer:?}");
        };
        assert!(message.contains("may only watch"), "{told}: {message}");
    }
}

#[tokio::test]
async fn one_device_cannot_take_every_connection() {
    let home = Home::new("many");
    let _hub = Hub::start(&home).await;
    let login = pair(&home.0, "tablet", false);
    let mut open = Vec::new();
    let refused = loop {
        match Connection::open(&login, None).await {
            Ok(connection) => open.push(connection),
            Err(e) => break e,
        }
        assert!(open.len() < 64, "it has them all");
    };
    assert!(refused.to_string().contains("too many"), "{refused}");
    assert!(open.len() >= 16);
    let other = Connection::open(&pair(&home.0, "laptop", true), None).await;
    assert!(other.is_ok(), "{:?}", other.err());
    // One that leaves makes room.
    open.pop();
    timeout(WAIT, async {
        while Connection::open(&login, None).await.is_err() {
            sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn an_app_takes_a_file_back_while_it_is_sent() {
    let home = Home::new("upload");
    let hub = Hub::start(&home).await;
    let (client, mut seen) = watch(&hub.addr, &home, "phone");
    let connected = |s: &Seen| matches!(s, Seen::Status(Status::Connected));
    wait_for(&mut seen, connected).await;
    let signal = |signal| {
        // SAFETY: the hub is this test's own and still runs.
        unsafe { libc::kill(hub.pid() as libc::pid_t, signal) };
    };
    // The hub takes nothing for now, and the sockets between the two hold
    // only the beginning.
    signal(libc::SIGSTOP);
    let upload = client.upload("a.mov".into(), vec![7; 32 << 20]);
    let sent = timeout(Duration::from_millis(500), upload).await;
    signal(libc::SIGCONT);
    assert!(sent.is_err(), "{sent:?}");
    let asked = timeout(WAIT, client.call(Command::Usage { zone: None })).await;
    asked.unwrap().unwrap();
    let kept = std::fs::read_dir(home.0.join("uploads")).expect("it had begun");
    assert_eq!(kept.count(), 0);

    // The connection goes on, and brings the next one.
    let next = timeout(WAIT, client.upload("b.txt".into(), b"hi".to_vec()));
    let path = next.await.unwrap().unwrap().unwrap();
    assert_eq!(std::fs::read(path).unwrap(), b"hi");
    let again = std::iter::from_fn(|| seen.try_recv().ok());
    assert_eq!(again.filter(|s| matches!(s, Seen::Status(_))).count(), 0);
}

#[tokio::test]
async fn files_nobody_takes_do_not_pile_up_in_the_hub() {
    let home = Home::new("untaken");
    let _hub = Hub::start(&home).await;
    let folder = home.project();
    std::fs::File::create(folder.join("big"))
        .unwrap()
        .set_len(32 << 20)
        .unwrap();
    let login = pair(&home.0, "laptop", true);
    let mut laptop = Connection::open(&login, None).await.unwrap();
    let opened = laptop
        .call(Command::NewSession(NewSession {
            cwd: folder.to_str().unwrap().into(),
            ..NewSession::default()
        }))
        .await
        .unwrap();
    let ServerMessage::SessionOpened { session, .. } = opened else {
        panic!("{opened:?}");
    };
    for channel in 1..=5 {
        let command = Command::Download {
            session: session.clone(),
            path: "big".into(),
            channel,
            part: None,
            page: None,
        };
        laptop.send(command).await.unwrap();
    }
    // It never says that it has room for more of them.
    let mut answered = 0;
    let mut listen = async |wanted: usize| {
        while answered < wanted {
            if let Received::Message(ServerMessage::Download { .. }) =
                laptop.receive().await.unwrap()
            {
                answered += 1;
            }
        }
    };
    let two = timeout(WAIT, listen(2)).await;
    two.expect("it gets none");
    let third = timeout(Duration::from_secs(3), listen(3)).await;
    assert!(third.is_err(), "it gets more than two");
    // Nor does it get more on another connection.
    let mut again = Connection::open(&login, None).await.unwrap();
    let command = Command::Download {
        session,
        path: "big".into(),
        channel: 1,
        part: None,
        page: None,
    };
    let more = timeout(Duration::from_secs(1), again.call(command)).await;
    assert!(more.is_err(), "{more:?}");
    let devices = timeout(WAIT, laptop.call(Command::Devices)).await;
    assert!(devices.unwrap().is_ok(), "it hears nothing else any more");
}
