//! Serving devices: the TLS and WebSocket handshake, one device's
//! connection, and the hub's own startup and accept loop.

use super::*;

impl Hub {
    /// TLS, then a WebSocket upgrade that only a paired device's bearer
    /// secret completes.
    pub(crate) async fn handshake<S>(
        &self,
        stream: S,
    ) -> Result<(WebSocketStream<TlsStream<S>>, Device)>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        let tls = self
            .acceptor
            .accept(stream)
            .await
            .context("TLS handshake")?;
        let mut device = None;
        let limits = WebSocketConfig::default()
            .max_message_size(Some(MAX_MESSAGE_BYTES))
            .max_frame_size(Some(MAX_MESSAGE_BYTES));
        let check = |upgrade: &Upgrade, response: Response| {
            let secret = upgrade
                .headers()
                .get(AUTHORIZATION)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.strip_prefix("Bearer "));
            let (status, reason) = match secret.map(|s| devices::authenticate(&self.config.home, s))
            {
                Some(Ok(Some(found))) => {
                    device = Some(found);
                    return Ok(response);
                }
                Some(Err(e)) => {
                    eprintln!("mphd: {e:#}");
                    (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "device registry unreadable",
                    )
                }
                _ => (StatusCode::UNAUTHORIZED, "unknown or missing token"),
            };
            let mut refusal = ErrorResponse::new(Some(reason.to_owned()));
            *refusal.status_mut() = status;
            Err(refusal)
        };
        let ws = tokio_tungstenite::accept_hdr_async_with_config(tls, check, Some(limits))
            .await
            .context("unauthorized or malformed upgrade")?;
        Ok((ws, device.context("upgrade accepted without a device")?))
    }

    /// Serves one device on `stream`: a TCP connection, or a pipe through
    /// the relay.
    pub(crate) async fn serve<S>(
        self: &Arc<Self>,
        stream: S,
        peer: impl std::fmt::Display,
    ) -> Result<()>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        let (ws, device) = timeout(HANDSHAKE_TIMEOUT, self.handshake(stream))
            .await
            .context("handshake timed out")??;
        eprintln!("mphd: {} connected from {peer}", device.name);
        // A bot's own device comes and goes with every call it makes, and
        // is not listed among the user's devices.
        let _presence =
            (!device.name.starts_with("bot:")).then(|| Presence::new(&self.config.home, &device));
        let (mut sink, mut source) = ws.split();
        let mut state = self.state.subscribe();
        let mut bots = self.bots_json.subscribe();
        let mut paired = self.paired.subscribe();
        let mut events = self.events.subscribe();
        let mut approvals = self.approvals_json.subscribe();
        let mut session_events = self.session_events.subscribe();
        let mut relay = self.relay.subscribe();
        // Whether this device asked to hear which relay the hub uses.
        let mut follows_relay = false;
        // The sessions this connection follows, each with the number of
        // the last update its history already held.
        let mut following: HashMap<String, (Arc<transcript::Follower>, u64)> = HashMap::new();
        let mut call: Option<Call> = None;
        // The archive this connection is fetching or sending, and the
        // request and transfer of a piece that was announced.
        let mut transfer: Option<Transfer> = None;
        let mut pushing: Option<(u64, u64)> = None;
        // The bot's browser this connection watches, and those it took over.
        let connection = self.browsers.connection();
        let mut watching: Option<browser::Watching> = None;
        let mut holding: HashMap<String, browser::Hold> = HashMap::new();
        let welcome = ServerMessage::Welcome {
            control: device.control,
            herdr_socket: self.config.herdr_socket.display().to_string(),
            protocol: PROTOCOL_VERSION,
            features: self
                .relay
                .borrow()
                .iter()
                .map(|_| FEATURE_RELAY.to_owned())
                .collect(),
        };
        sink.send(Message::text(serde_json::to_string(&welcome)?))
            .await?;
        // Then a new connection always hears the sessions, the bots, and
        // what waits for approval, in that order.
        let sessions = state.borrow_and_update().json.clone();
        sink.send(Message::text(&*sessions)).await?;
        let roster = bots.borrow_and_update().clone();
        sink.send(Message::text(&*roster)).await?;
        let pending = approvals.borrow_and_update().clone();
        sink.send(Message::text(&*pending)).await?;
        // And what was seen on other devices before it came.
        for seen in self.seen_so_far() {
            sink.send(Message::text(seen)).await?;
        }
        let (answers, mut outbox) = mpsc::channel::<Finished>(8);
        let mut calls = JoinSet::new();
        loop {
            tokio::select! {
                // In this order, so a revoked device hears nothing more, and
                // a bot's last message arrives before the news that it is
                // done.
                biased;
                changed = paired.changed() => {
                    changed?;
                    if !paired.borrow_and_update().contains(&device.token_sha256) {
                        eprintln!("mphd: {} was revoked; closing {peer}", device.name);
                        let frame = CloseFrame { code: CloseCode::Policy, reason: "device revoked".into() };
                        sink.send(Message::Close(Some(frame))).await?;
                        return Ok(());
                    }
                }
                event = events.recv() => match event {
                    Ok(json) => sink.send(Message::text(&*json)).await?,
                    // Chat messages were missed. The client reads them
                    // again when it reconnects.
                    Err(RecvError::Lagged(_)) => bail!("{} fell too far behind", device.name),
                    Err(RecvError::Closed) => return Ok(()),
                },
                event = session_events.recv() => match event {
                    Ok(event) => {
                        if following.get(&*event.session).is_some_and(|(_, rev)| event.rev > *rev) {
                            sink.send(Message::text(&*event.json)).await?;
                        }
                    }
                    Err(RecvError::Lagged(_)) if !following.is_empty() => {
                        bail!("{} fell too far behind", device.name);
                    }
                    Err(RecvError::Lagged(_)) => {}
                    Err(RecvError::Closed) => return Ok(()),
                },
                changed = state.changed() => {
                    changed?;
                    let json = state.borrow_and_update().json.clone();
                    sink.send(Message::text(&*json)).await?;
                }
                changed = relay.changed(), if follows_relay => {
                    changed?;
                    let host = relay.borrow_and_update().clone();
                    let json = serde_json::to_string(&ServerMessage::Relay { host })?;
                    sink.send(Message::text(json)).await?;
                }
                changed = bots.changed() => {
                    changed?;
                    let json = bots.borrow_and_update().clone();
                    sink.send(Message::text(&*json)).await?;
                }
                changed = approvals.changed() => {
                    changed?;
                    let json = approvals.borrow_and_update().clone();
                    sink.send(Message::text(&*json)).await?;
                }
                Some(finished) = outbox.recv() => {
                    // A new transfer takes the place of the one before.
                    if finished.transfer.is_some() {
                        transfer = finished.transfer;
                    }
                    lists_first(&mut sink, &mut bots, &mut approvals).await?;
                    sink.send(Message::text(finished.reply)).await?;
                }
                out = async {
                    match &mut call {
                        Some(call) => call.out.recv().await,
                        None => std::future::pending().await,
                    }
                } => match out {
                    Some(CallOut::Audio(said)) => sink.send(Message::binary(said)).await?,
                    Some(CallOut::Interrupted) => {
                        let json = serde_json::to_string(&ServerMessage::CallInterrupted)?;
                        sink.send(Message::text(json)).await?;
                    }
                    ended => {
                        call = None;
                        let reason = match ended {
                            Some(CallOut::Ended(reason)) => reason,
                            _ => None,
                        };
                        let json = serde_json::to_string(&ServerMessage::CallEnded { reason })?;
                        sink.send(Message::text(json)).await?;
                    }
                },
                changed = async {
                    match &mut watching {
                        Some(watched) => watched.screen.changed().await,
                        None => std::future::pending().await,
                    }
                } => {
                    let watched = watching.as_mut().expect("a browser is watched");
                    match changed.ok().and_then(|()| watched.next()) {
                        None => {
                            let bot = watched.bot.clone();
                            watching = None;
                            let json = serde_json::to_string(&ServerMessage::BrowserClosed { bot })?;
                            sink.send(Message::text(json)).await?;
                        }
                        // The newest frame goes once the last was seen.
                        Some(None) => {}
                        Some(Some(shot)) if watched.unseen.is_some() || shot.seq <= watched.sent => {}
                        Some(Some(shot)) => {
                            let frame = ServerMessage::BrowserFrame {
                                frame: BrowserFrame {
                                    bot: watched.bot.clone(),
                                    seq: shot.seq,
                                    width: shot.width,
                                    height: shot.height,
                                    url: shot.url.clone(),
                                    title: shot.title.clone(),
                                },
                                bytes: shot.jpeg.len() as u32,
                            };
                            watched.unseen = Some(shot.seq);
                            watched.sent = shot.seq;
                            // Back to back: nothing else is sent in between.
                            sink.send(Message::text(serde_json::to_string(&frame)?)).await?;
                            sink.send(Message::binary(shot.jpeg.clone())).await?;
                        }
                    }
                }
                incoming = source.next() => match incoming {
                    None | Some(Ok(Message::Close(_))) => return Ok(()),
                    Some(Ok(Message::Text(text))) => {
                        if let Some((announced, _)) = pushing.take() {
                            let reply = failed(announced, "the piece did not follow its announcement");
                            sink.send(Message::text(reply)).await?;
                        }
                        let Request { id, command } =
                            serde_json::from_str(&text).context("malformed request")?;
                        let reply = match command {
                            // A call lives and ends with this connection.
                            Command::StartCall { bot } => {
                                let reply = match self.start_call(&device, &bot) {
                                    Ok(started) => {
                                        call = Some(started);
                                        ServerMessage::Done { id, notice: None }
                                    }
                                    Err(e) => ServerMessage::Failed { id, message: format!("{e:#}"), refusal: None },
                                };
                                serde_json::to_string(&reply)?
                            }
                            Command::EndCall => {
                                call = None;
                                done(id)
                            }
                            Command::SessionChat { session, limit } => {
                                let opened = match permit(&device, &Command::SessionChat { session: session.clone(), limit }) {
                                    Err(e) => Err(e),
                                    Ok(()) if !following.contains_key(&session) && following.len() >= MAX_FOLLOWED => {
                                        Err(anyhow::anyhow!("this connection follows {MAX_FOLLOWED} sessions already"))
                                    }
                                    Ok(()) => self.session_history(&session, limit).await,
                                };
                                match opened {
                                    Ok((follower, rev, messages)) => {
                                        following.insert(session.clone(), (follower, rev));
                                        serde_json::to_string(&ServerMessage::SessionHistory { id, session, messages })?
                                    }
                                    Err(e) => failed(id, format!("{e:#}")),
                                }
                            }
                            Command::LeaveSessionChat { session } => {
                                following.remove(&session);
                                done(id)
                            }
                            Command::FollowRelay => {
                                follows_relay = true;
                                let host = relay.borrow_and_update().clone();
                                sink.send(Message::text(done(id))).await?;
                                serde_json::to_string(&ServerMessage::Relay { host })?
                            }
                            Command::WatchBrowser { bot } => match self.watch_browser(&device, &bot) {
                                Ok(started) => {
                                    watching = Some(started);
                                    done(id)
                                }
                                Err(e) => failed(id, format!("{e:#}")),
                            },
                            Command::LeaveBrowser { bot } => {
                                if watching.as_ref().is_some_and(|w| w.bot == bot) {
                                    watching = None;
                                }
                                done(id)
                            }
                            Command::FrameSeen { bot, seq } => {
                                if let Some(watched) = watching.as_mut().filter(|w| w.bot == bot && w.unseen == Some(seq)) {
                                    watched.unseen = None;
                                    // A newer frame may be waiting.
                                    watched.screen.mark_changed();
                                }
                                done(id)
                            }
                            Command::TakeOver { bot } => match self.take_over(&device, connection, &bot).await {
                                Ok(hold) => {
                                    holding.insert(bot, hold);
                                    done(id)
                                }
                                Err(e) => failed(id, format!("{e:#}")),
                            },
                            Command::BrowserInput { bot, input } => {
                                let put = match holding.get(&bot) {
                                    Some(hold) => self.browser_input(hold, input).await,
                                    None => Err(anyhow::anyhow!("this device has not taken over the browser of `{bot}`")),
                                };
                                match put {
                                    Ok(()) => done(id),
                                    Err(e) => failed(id, format!("{e:#}")),
                                }
                            }
                            Command::HandBack { bot } => {
                                holding.remove(&bot);
                                done(id)
                            }
                            Command::NewSession { .. }
                            | Command::AppCall { .. }
                            | Command::BotTools
                            | Command::BotTool { .. }
                            | Command::SignIn { .. }
                            | Command::FinishSignIn { .. }
                            | Command::AwaitSignIn { .. }
                            | Command::CheckConnector { .. }
                            | Command::Files { .. }
                            | Command::ReadFile { .. }
                            | Command::Diff { .. }
                            | Command::Usage
                            | Command::Question { .. }
                            | Command::Read { .. } => {
                                // An app call may wait minutes for the user,
                                // and listing a bot's tools starts its apps.
                                // Reading a folder, a diff, usage or a
                                // question's screen runs git or disk I/O, and
                                // may wait on the terminal. They run beside the
                                // connection so everything else keeps flowing,
                                // and end with the connection.
                                let hub = self.clone();
                                let device = device.clone();
                                let answers = answers.clone();
                                calls.spawn(async move {
                                    let reply = hub.reply(id, &device, command).await;
                                    let _ = answers.send(Finished { reply, transfer: None }).await;
                                });
                                continue;
                            }
                            Command::ExportBot { .. }
                            | Command::Pull { .. }
                            | Command::Upload { .. }
                            | Command::Push { .. }
                            | Command::ImportBot { .. }
                            | Command::EndTransfer { .. } => {
                                match self.transfer_step(id, &device, command, &mut transfer, &mut pushing) {
                                    Ok(Step::Reply(reply)) => serde_json::to_string(&reply)?,
                                    Ok(Step::Piece(reply, piece)) => {
                                        // Back to back: nothing else is
                                        // sent from here in between.
                                        sink.send(Message::text(serde_json::to_string(&reply)?)).await?;
                                        sink.send(Message::binary(piece)).await?;
                                        continue;
                                    }
                                    Ok(Step::Wait) => continue,
                                    // Packing and unpacking take a while;
                                    // like an app call they run beside the
                                    // connection and end with it.
                                    Ok(Step::Later(work)) => {
                                        let answers = answers.clone();
                                        calls.spawn(async move {
                                            let _ = answers.send(work.await).await;
                                        });
                                        continue;
                                    }
                                    Err(e) => failed(id, format!("{e:#}")),
                                }
                            }
                            command => self.reply(id, &device, command).await,
                        };
                        lists_first(&mut sink, &mut bots, &mut approvals).await?;
                        sink.send(Message::text(reply)).await?;
                    }
                    Some(Ok(Message::Binary(data))) => {
                        if let Some((id, wanted)) = pushing.take() {
                            let push = Command::Push { transfer: wanted };
                            let taken = permit(&device, &push)
                                .and_then(|()| named(&mut transfer, wanted)?.take(&data));
                            let reply = match taken {
                                Ok(()) => done(id),
                                Err(e) => failed(id, format!("{e:#}")),
                            };
                            sink.send(Message::text(reply)).await?;
                        } else if let Some(call) = &call {
                            // What the microphone hears. Audio that arrives
                            // faster than the provider takes it is dropped
                            // rather than played late.
                            let _ = call.mic.try_send(data.into());
                        }
                    }
                    // A client that just went away (app killed, network gone)
                    // is an ordinary disconnect, not a failure to report.
                    Some(Err(WsError::Io(_) | WsError::ConnectionClosed | WsError::AlreadyClosed))
                    | Some(Err(WsError::Protocol(ProtocolError::ResetWithoutClosingHandshake))) => {
                        return Ok(());
                    }
                    Some(other) => {
                        other?;
                    }
                },
            }
        }
    }
}

/// Sends the bot list and the approvals ahead of a reply, each when it
/// changed since the connection last heard it: the device whose command
/// changed one hears it before the answer ([`ServerMessage::Bots`],
/// [`ServerMessage::Approvals`]).
async fn lists_first(
    sink: &mut (impl futures_util::Sink<Message, Error = WsError> + Unpin),
    bots: &mut watch::Receiver<Arc<str>>,
    approvals: &mut watch::Receiver<Arc<str>>,
) -> Result<()> {
    for list in [bots, approvals] {
        if list.has_changed()? {
            let json = list.borrow_and_update().clone();
            sink.send(Message::text(&*json)).await?;
        }
    }
    Ok(())
}

/// Serves on `listener` until it fails.
pub async fn run(config: Config, listener: TcpListener) -> Result<()> {
    let mcp = match config.mcp_listen {
        Some(addr) => Some(mcp::bind(&config.home, addr).await?),
        None => {
            mcp::unbound(&config.home);
            None
        }
    };
    let identity = Identity::load_or_create(&config.home)?;
    let fingerprint = identity.fingerprint();
    let acceptor = TlsAcceptor::from(identity.server_config()?);
    let relay = relay::configured(&config.home)?;
    // Bots run on this machine; a hub bound to every interface is reached
    // over loopback.
    let mut addr = listener.local_addr()?;
    // `mphd pair` runs as a separate process and puts this in its links.
    store::write_private(&config.home.join("listen"), addr.to_string().as_bytes())?;
    if addr.ip().is_unspecified() {
        addr.set_ip(match addr {
            SocketAddr::V4(_) => std::net::Ipv4Addr::LOCALHOST.into(),
            SocketAddr::V6(_) => std::net::Ipv6Addr::LOCALHOST.into(),
        });
    }
    let paired = devices::digests(&config.home)?;
    let offline = serde_json::to_string(&ServerMessage::Sessions {
        machine: config.machine.clone(),
        online: false,
        sessions: Vec::new(),
    })?;
    transfer::sweep(&config.home);
    let hub = Arc::new(Hub {
        config,
        addr,
        fingerprint,
        identity,
        acceptor,
        relay: watch::Sender::new(relay),
        state: watch::Sender::new(Arc::new(Published {
            json: offline.into(),
            online: false,
            panes: HashMap::new(),
            chats: HashMap::new(),
            cwds: HashMap::new(),
            ready: HashSet::new(),
        })),
        paired: watch::Sender::new(Arc::new(paired)),
        bots: Mutex::new(Vec::new()),
        bots_json: watch::Sender::new("".into()),
        events: broadcast::Sender::new(EVENT_BACKLOG),
        chats: Mutex::new(HashMap::new()),
        followers: Mutex::new(HashMap::new()),
        session_events: broadcast::Sender::new(EVENT_BACKLOG),
        busy: Mutex::new(HashSet::new()),
        rereading: Mutex::new(Vec::new()),
        apps: tokio::sync::Mutex::new(HashMap::new()),
        // A sign-in is not sent on to another address: what was posted
        // there is for that one.
        http: reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .context("cannot set up HTTP")?,
        signins: Mutex::new(HashMap::new()),
        waiting: Mutex::new(BTreeMap::new()),
        approvals_json: watch::Sender::new("".into()),
        next_approval: AtomicU64::new(1),
        next_transfer: AtomicU64::new(1),
        notices: Mutex::new(seen::Notices::new()),
        browsers: browser::Browsers::default(),
        activity: Mutex::default(),
        turns: Arc::default(),
    });
    hub.reload_bots()?;
    hub.publish_approvals();

    tokio::spawn({
        let hub = hub.clone();
        async move { hub.follow_forever().await }
    });
    tokio::spawn({
        let hub = hub.clone();
        async move { hub.watch_devices().await }
    });
    tokio::spawn({
        let hub = hub.clone();
        async move { hub.run_routines().await }
    });
    tokio::spawn({
        let hub = hub.clone();
        async move { hub.close_idle_browsers().await }
    });
    if let Some(listener) = mcp {
        tokio::spawn(mcp::serve(hub.clone(), listener));
    }

    let connections = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    tokio::spawn({
        let hub = hub.clone();
        let connections = connections.clone();
        async move { hub.follow_relay(connections).await }
    });
    loop {
        let (stream, peer) = listener.accept().await?;
        let Ok(permit) = connections.clone().try_acquire_owned() else {
            eprintln!("mphd: too many connections; refusing {peer}");
            continue;
        };
        let hub = hub.clone();
        tokio::spawn(async move {
            let _permit = permit;
            if let Err(e) = hub.serve(stream, peer).await {
                eprintln!("mphd: {peer}: {e:#}");
            }
        });
    }
}
