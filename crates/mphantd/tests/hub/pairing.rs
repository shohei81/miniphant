//! Paired devices: trust, revoking, read-only access, reconnecting, and
//! notifications seen on one device.

use super::*;

#[tokio::test]
async fn paired_device_sees_offline_machine_without_herdr() {
    let home = Home::new("offline");
    let addr = start_hub(&home.0).await;
    let code = pair(&home.0, "phone", true);

    let mut hub = Connection::connect(&addr, &code).await.unwrap();
    let first = timeout(WAIT, hub.recv()).await.unwrap().unwrap();
    assert_eq!(
        first,
        ServerMessage::Sessions {
            machine: "testbox".into(),
            online: false,
            sessions: vec![],
        }
    );
}

#[tokio::test]
async fn unknown_secret_is_rejected() {
    let home = Home::new("rejected");
    let addr = start_hub(&home.0).await;
    let mut code = pair(&home.0, "phone", true);
    code.secret = "0".repeat(64);

    let result = Connection::connect(&addr, &code).await;
    assert!(matches!(result, Err(Error::Rejected)), "{:?}", result.err());
}

#[tokio::test]
async fn hub_with_another_certificate_is_not_trusted() {
    let home = Home::new("pinned");
    let impostor = Home::new("impostor");
    let code = pair(&home.0, "phone", true);
    // The impostor accepts the same secret but holds a different identity.
    std::fs::copy(home.0.join("devices.json"), impostor.0.join("devices.json")).unwrap();
    let addr = start_hub(&impostor.0).await;

    let result = Connection::connect(&addr, &code).await;
    assert!(
        matches!(result, Err(Error::Untrusted(_))),
        "{:?}",
        result.err()
    );
}

#[tokio::test]
async fn revoking_a_device_closes_its_connection() {
    let home = Home::new("revoked");
    let addr = start_hub(&home.0).await;
    let code = pair(&home.0, "phone", true);
    let mut hub = Connection::connect(&addr, &code).await.unwrap();
    timeout(WAIT, hub.recv()).await.unwrap().unwrap();

    devices::revoke(&home.0, "phone").unwrap();

    // Whatever the hub had already sent still arrives; then it hangs up.
    let closed = loop {
        if let Err(e) = timeout(WAIT, hub.recv()).await.unwrap() {
            break e;
        }
    };
    assert!(matches!(closed, Error::Closed(_)), "{closed:?}");
    let again = Connection::connect(&addr, &code).await;
    assert!(matches!(again, Err(Error::Rejected)), "{:?}", again.err());
}

#[tokio::test]
async fn read_only_device_can_read_but_not_control() {
    let home = Home::new("readonly");
    let mut herdr = start_herdr(&home.0);
    let addr = start_hub(&home.0).await;
    let code = pair(&home.0, "tablet", false);
    let mut hub = Connection::connect(&addr, &code).await.unwrap();
    let session = online_session_id(&mut hub).await;

    for refused in [
        Command::Prompt {
            session: session.clone(),
            text: "rm -rf".into(),
        },
        Command::Keys {
            session: session.clone(),
            keys: vec!["enter".into()],
        },
    ] {
        let ServerMessage::Failed { message, .. } = hub.call(refused).await.unwrap() else {
            panic!("read-only device was allowed to control");
        };
        assert_eq!(message, "this device is paired read-only");
    }

    let read = Command::Read { session, lines: 5 };
    assert!(matches!(
        hub.call(read).await.unwrap(),
        ServerMessage::Text { .. }
    ));
    // Only the read reached herdr.
    let sent = timeout(WAIT, herdr.recv()).await.unwrap().unwrap();
    assert_eq!(sent["method"], "agent.read");
    assert!(herdr.try_recv().is_err());
}

/// Like [`wait_for`], within [`LONG_WAIT`] in all.
async fn wait_long(seen: &mut mpsc::UnboundedReceiver<Seen>, wanted: impl Fn(&Seen) -> bool) {
    timeout(LONG_WAIT, async {
        while !wanted(&seen.recv().await.unwrap()) {}
    })
    .await
    .expect("never seen");
}

#[tokio::test]
async fn client_connects_once_the_hub_appears() {
    let home = Home::new("late");
    let code = pair(&home.0, "phone", true);
    // A port bound without listening refuses the client until the hub
    // listens on it. One merely left free could be taken by another test
    // meanwhile, and the client would meet that one instead.
    let port = tokio::net::TcpSocket::new_v4().unwrap();
    port.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let addr = port.local_addr().unwrap();

    let (events, mut seen) = mpsc::unbounded_channel();
    let _client = Client::start(direct(addr.to_string(), code), Arc::new(Recorder(events)));
    wait_long(&mut seen, |s| {
        matches!(s, Seen::Status(Status::Retrying(Error::Unreachable(_))))
    })
    .await;

    let config = config(&home.0);
    let listener = port.listen(1024).unwrap();
    tokio::spawn(async move { mphantd::run(config, listener).await });

    // After its backoff, which may be several attempts on a busy machine.
    wait_long(&mut seen, |s| matches!(s, Seen::Status(Status::Connected))).await;
    // The machine says what this device may do and which herdr it follows.
    let herdr_socket = common::herdr_socket(&home.0);
    wait_long(&mut seen, |s| {
        matches!(s, Seen::Machine(m) if m.name == "testbox"
            && m.protocol == mphant_protocol::PROTOCOL_VERSION
            && m.control
            && Path::new(&m.herdr_socket) == herdr_socket)
    })
    .await;
}

#[tokio::test]
async fn client_stops_for_good_once_revoked() {
    let home = Home::new("stopped");
    let addr = start_hub(&home.0).await;
    let code = pair(&home.0, "phone", true);
    let (events, mut seen) = mpsc::unbounded_channel();
    let client = Client::start(direct(addr, code), Arc::new(Recorder(events)));
    wait_for(&mut seen, |s| matches!(s, Seen::Machine(_))).await;

    devices::revoke(&home.0, "phone").unwrap();

    wait_for(&mut seen, |s| {
        matches!(s, Seen::Status(Status::Stopped(Error::Rejected)))
    })
    .await;
    let read = Command::Read {
        session: "term_a".into(),
        lines: 1,
    };
    assert!(matches!(client.call(read).await, Err(Error::Closed(_))));
}

#[test]
fn devices_paired_at_once_are_all_kept() {
    let home = Home::new("pairmany");
    // Bots log in as devices of their own, so several may pair at once,
    // with each other and with `mphantd pair`.
    const DEVICES: usize = 32;
    let start = std::sync::Barrier::new(DEVICES);
    std::thread::scope(|scope| {
        for n in 0..DEVICES {
            let (home, start) = (&home.0, &start);
            scope.spawn(move || {
                start.wait();
                devices::pair(home, &format!("bot:b{n}"), true).unwrap();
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
                devices::revoke(home, &format!("bot:b{n}")).unwrap();
            });
        }
    });
    assert_eq!(devices::list(&home.0).unwrap().len(), DEVICES / 2);
}

#[tokio::test]
async fn read_only_device_can_read_a_chat_but_not_take_part() {
    let home = Home::new("botro");
    let (client, mut seen) = observed(&home.0, "tablet", false).await;
    wait_for(&mut seen, |s| matches!(s, Seen::Machine(m) if !m.control)).await;
    for command in [
        create_bot("mail", "codex", None),
        Command::RemoveBot { bot: "mail".into() },
        Command::Say {
            bot: "mail".into(),
            text: "hi".into(),
        },
        Command::Stop { bot: "mail".into() },
        Command::NewChat { bot: "mail".into() },
        Command::Notify {
            title: "hi".into(),
            body: String::new(),
        },
    ] {
        assert_eq!(
            refusal(&client, command).await,
            "this device is paired read-only"
        );
    }
    assert!(!home.0.join("bots").exists());
    // Reading is allowed; there is just no such bot.
    let history = Command::History {
        bot: "mail".into(),
        limit: 10,
    };
    assert_eq!(refusal(&client, history).await, "no bot named `mail`");
}

/// The next report of what was seen on some device, skipping the rest.
async fn next_seen(seen: &mut mpsc::UnboundedReceiver<Seen>) -> Seen {
    loop {
        if let report @ (Seen::Viewed(..) | Seen::NoticesViewed(_)) =
            timeout(WAIT, seen.recv()).await.unwrap().unwrap()
        {
            return report;
        }
    }
}

/// The id of the next notice titled `title`.
async fn notice_id(seen: &mut mpsc::UnboundedReceiver<Seen>, title: &str) -> u64 {
    loop {
        if let Seen::Notice(notice) = timeout(WAIT, seen.recv()).await.unwrap().unwrap()
            && notice.title == title
        {
            assert!(notice.id > 0);
            return notice.id;
        }
    }
}

#[tokio::test]
async fn what_one_device_saw_clears_the_notifications_of_all() {
    let home = Home::new("seen");
    let (laptop, mut on_laptop) = observed(&home.0, "laptop", true).await;
    create_fake_bot(&laptop, &home.0).await;
    let addr = std::fs::read_to_string(home.0.join("listen")).unwrap();
    let watch = |device: &str, control: bool| {
        let (events, seen) = mpsc::unbounded_channel();
        let code = pair(&home.0, device, control);
        let client = Client::start(direct(addr.clone(), code), Arc::new(Recorder(events)));
        (client, seen)
    };
    // Seeing is reading: a read-only phone may say what it showed.
    let (phone, mut on_phone) = watch("phone", false);
    wait_for(&mut on_phone, |s| matches!(s, Seen::Approvals(_))).await;

    laptop.call(say("hi")).await.unwrap();
    bot_says(&mut on_laptop).await;
    let last = history(&laptop).await.last().unwrap().seq;
    let seen_to = |seq| Command::Seen {
        bot: "pal".into(),
        seq,
    };

    // The phone showed the chat to its end. Every device hears how far,
    // and no further than what was said.
    assert!(matches!(
        phone.call(seen_to(last + 10)).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    for events in [&mut on_laptop, &mut on_phone] {
        let report = next_seen(events).await;
        assert!(
            matches!(&report, Seen::Viewed(bot, seq) if bot == "pal" && *seq == last),
            "{report:?}"
        );
    }
    // Having seen less, or the same, again is no news.
    phone.call(seen_to(1)).await.unwrap();
    phone.call(seen_to(last)).await.unwrap();

    // A notice opened on one device is seen on all of them, once.
    let notify = |title: &str| Command::Notify {
        title: title.into(),
        body: String::new(),
    };
    laptop.call(notify("Backup done")).await.unwrap();
    let backup = notice_id(&mut on_phone, "Backup done").await;
    assert_eq!(notice_id(&mut on_laptop, "Backup done").await, backup);
    let opened = Command::SeenNotice { notice: backup };
    assert!(matches!(
        phone.call(opened.clone()).await.unwrap(),
        ServerMessage::Done { .. }
    ));
    for events in [&mut on_laptop, &mut on_phone] {
        let report = next_seen(events).await;
        assert!(
            matches!(&report, Seen::NoticesViewed(ids) if *ids == [backup]),
            "{report:?}"
        );
    }
    phone.call(opened).await.unwrap();

    // A bot's notice is seen with its conversation, even when nothing new
    // was said there since.
    let link: PairingLink = std::fs::read_to_string(home.0.join("bots/pal/.mphant/login"))
        .unwrap()
        .parse()
        .unwrap();
    let mut bot = Connection::connect(&link.addr, &link.code).await.unwrap();
    bot.call(notify("Inbox sorted")).await.unwrap();
    let sorted = notice_id(&mut on_laptop, "Inbox sorted").await;
    laptop.call(seen_to(last)).await.unwrap();
    let report = next_seen(&mut on_laptop).await;
    assert!(
        matches!(&report, Seen::NoticesViewed(ids) if *ids == [sorted]),
        "{report:?}"
    );
    // Only the user says what the user saw, and only of what exists.
    let ServerMessage::Failed { message, .. } = bot.call(seen_to(last)).await.unwrap() else {
        panic!("a bot said what the user saw");
    };
    assert_eq!(message, "bots cannot say what the user has seen");
    let elsewhere = Command::Seen {
        bot: "nobody".into(),
        seq: 1,
    };
    assert!(matches!(
        laptop.call(elsewhere).await.unwrap(),
        ServerMessage::Failed { .. }
    ));

    // A device that connects later hears what was seen before it came.
    let (_tablet, mut on_tablet) = watch("tablet", true);
    let report = next_seen(&mut on_tablet).await;
    assert!(
        matches!(&report, Seen::Viewed(bot, seq) if bot == "pal" && *seq == last),
        "{report:?}"
    );
    let report = next_seen(&mut on_tablet).await;
    assert!(
        matches!(&report, Seen::NoticesViewed(ids) if *ids == [backup, sorted]),
        "{report:?}"
    );

    // A conversation started over has not been seen.
    laptop
        .call(Command::NewChat { bot: "pal".into() })
        .await
        .unwrap();
    wait_for(
        &mut on_laptop,
        |s| matches!(s, Seen::Cleared(bot) if bot == "pal"),
    )
    .await;
    let (_watch, mut on_watch) = watch("watch", false);
    let report = next_seen(&mut on_watch).await;
    assert!(matches!(report, Seen::NoticesViewed(_)), "{report:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_answer_to_a_notice_names_it_among_others_with_the_same_words() {
    let home = Home::new("samewords");
    let addr = start_hub(&home.0).await;
    let code = |device| pair(&home.0, device, true);
    let mut phone = Connection::connect(&addr, &code("phone")).await.unwrap();
    let mut laptop = Connection::connect(&addr, &code("laptop")).await.unwrap();
    let mut bot = Connection::connect(&addr, &code("bot:pal")).await.unwrap();
    let notify = || Command::Notify {
        title: "Backup done".into(),
        body: "All of it.".into(),
    };
    let named = |answer: ServerMessage| match answer {
        ServerMessage::Done {
            notice: Some(id), ..
        } => id,
        answer => panic!("the answer names no notice: {answer:?}"),
    };

    // Shown at the same moment by two devices, with the same words.
    let (by_laptop, by_bot) = tokio::join!(laptop.call(notify()), bot.call(notify()));
    let (by_laptop, by_bot) = (named(by_laptop.unwrap()), named(by_bot.unwrap()));
    assert_ne!(by_laptop, by_bot);

    // Each answer names the notice its device showed, as every device got it.
    let mut heard = std::collections::HashMap::new();
    timeout(WAIT, async {
        while heard.len() < 2 {
            if let ServerMessage::Notice {
                bot,
                title,
                body,
                id,
            } = phone.recv().await.unwrap()
            {
                assert_eq!(
                    (title.as_str(), body.as_str()),
                    ("Backup done", "All of it.")
                );
                heard.insert(id, bot);
            }
        }
    })
    .await
    .expect("the phone did not hear both notices");
    assert_eq!(heard[&by_laptop], None);
    assert_eq!(heard[&by_bot].as_deref(), Some("pal"));
}

/// Passes bytes between clients and the hub at `hub`. Once `cut` is set,
/// the connections open until then carry nothing more either way but stay
/// open, as when a NAT or a Wi-Fi network forgets them; new ones work.
async fn start_forgetful_network(hub: String, cut: Arc<AtomicBool>) -> String {
    use std::sync::atomic::AtomicU64;
    use tokio::io::AsyncReadExt;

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
    let hub = start_hub(&home.0).await;
    let cut = Arc::new(AtomicBool::new(false));
    let addr = start_forgetful_network(hub, cut.clone()).await;
    let keep_alive = KeepAlive {
        after: Duration::from_millis(300),
        within: Duration::from_millis(300),
    };
    let (events, mut seen) = mpsc::unbounded_channel();
    let code = pair(&home.0, "phone", true);
    let client = Client::start_with(direct(addr, code), Arc::new(Recorder(events)), keep_alive);
    wait_for(&mut seen, |s| matches!(s, Seen::Approvals(_))).await;

    // A quiet connection that works stays up, ping after ping.
    tokio::time::sleep(Duration::from_millis(1500)).await;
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
    // Within the bound, give or take a check that had just been made.
    let noticed = lost.elapsed();
    assert!(noticed < Duration::from_millis(1200), "{noticed:?}");

    // A new connection is made, and works.
    wait_for(&mut seen, |s| matches!(s, Seen::Status(Status::Connected))).await;
    assert!(matches!(
        client.call(Command::Engines).await.unwrap(),
        ServerMessage::Engines { .. }
    ));
}
