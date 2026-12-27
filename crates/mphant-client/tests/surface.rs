//! A terminal an app serves to a command: with a hub played here, and the
//! command (`mph attach --pipe`) played too.

#![cfg(all(unix, feature = "tty"))]

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::{Deaf, Hub, Sent, WAIT, Ws, done, request, send, send_data, sent};
use mphant_client::Client;
use mphant_client::surface::{Surface, SurfaceSink};
use mphant_protocol::{Command, ServerMessage, TerminalState, Typing, Viewport};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::sync::mpsc;
use tokio::time::timeout;

#[derive(Debug, PartialEq)]
enum Heard {
    Size(u16, u16),
    Detached(Option<String>),
}

struct Listener(mpsc::UnboundedSender<Heard>);

impl SurfaceSink for Listener {
    fn state(&self, state: TerminalState) {
        let _ = self.0.send(Heard::Size(state.cols, state.rows));
    }
    fn detached(&self, reason: Option<mphant_client::Refusal>) {
        let _ = self
            .0
            .send(Heard::Detached(reason.map(|refusal| refusal.message)));
    }
}

struct Stage {
    hub: Hub,
    client: Arc<Client>,
    ws: Ws,
    surface: Surface,
    heard: mpsc::UnboundedReceiver<Heard>,
}

async fn stage() -> Stage {
    let hub = Hub::start().await;
    let client = Arc::new(Client::start(hub.login.clone(), None, Arc::new(Deaf)));
    let ws = hub.accept().await;
    let (events, heard) = mpsc::unbounded_channel();
    let surface = Surface::open(&client, "3".into(), true, true, Arc::new(Listener(events)))
        .expect("it is served");
    Stage {
        hub,
        client,
        ws,
        surface,
        heard,
    }
}

impl Stage {
    async fn command(&self, cols: u16, rows: u16) -> UnixStream {
        let mut command = UnixStream::connect(self.surface.path()).await.unwrap();
        size(&mut command, cols, rows).await;
        command
    }

    async fn heard(&mut self) -> Heard {
        timeout(WAIT, self.heard.recv())
            .await
            .expect("the app heard nothing")
            .unwrap()
    }

    /// The hub shows the session, asked for at this size.
    async fn attached(&mut self, cols: u16, rows: u16) -> u32 {
        let asked = request(&mut self.ws).await;
        let Command::Attach {
            channel, viewport, ..
        } = asked.command
        else {
            panic!("{:?} instead of an attach", asked.command);
        };
        assert_eq!(viewport, Some(viewport_of(cols, rows)));
        send(&mut self.ws, &done(asked.id)).await;
        self.tell(channel, cols, rows).await;
        channel
    }

    async fn tell(&mut self, channel: u32, cols: u16, rows: u16) {
        let state = TerminalState {
            cols,
            rows,
            typing: Typing::Insert,
            input: None,
            agent: None,
            starting: false,
        };
        send(&mut self.ws, &ServerMessage::Terminal { channel, state }).await;
        assert_eq!(self.heard().await, Heard::Size(cols, rows));
    }

    async fn resized(&mut self, channel: u32, cols: u16, rows: u16) {
        let viewport = viewport_of(cols, rows);
        let resize = Command::Resize { channel, viewport };
        assert_eq!(request(&mut self.ws).await.command, resize);
    }
}

fn viewport_of(cols: u16, rows: u16) -> Viewport {
    Viewport {
        cols,
        rows,
        dark: true,
    }
}

async fn frame(command: &mut UnixStream, kind: u8, payload: &[u8]) {
    let mut frame = vec![kind];
    frame.extend((payload.len() as u32).to_be_bytes());
    frame.extend(payload);
    command.write_all(&frame).await.unwrap();
}

async fn size(command: &mut UnixStream, cols: u16, rows: u16) {
    let payload = [cols.to_be_bytes(), rows.to_be_bytes()].concat();
    frame(command, 0, &payload).await;
}

async fn keys(command: &mut UnixStream, keys: &[u8]) {
    frame(command, 1, keys).await;
}

async fn shows(command: &mut UnixStream, text: &[u8]) {
    let mut shown = vec![0; text.len()];
    timeout(WAIT, command.read_exact(&mut shown))
        .await
        .expect("nothing is shown")
        .unwrap();
    assert_eq!(shown, text);
}

/// The socket is closed on the command.
async fn ends(command: &mut UnixStream) {
    let mut rest = Vec::new();
    timeout(WAIT, command.read_to_end(&mut rest))
        .await
        .expect("the command would never end")
        .unwrap();
    assert_eq!(rest, b"");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_that_went_away_ends_the_showing_and_the_next_takes_its_place() {
    let mut stage = stage().await;
    let mut command = stage.command(100, 30).await;
    let channel = stage.attached(100, 30).await;
    send_data(&mut stage.ws, channel, b"\x1bc$ ").await;
    shows(&mut command, b"\x1bc$ ").await;
    keys(&mut command, b"ls\r").await;
    assert_eq!(
        sent(&mut stage.ws).await,
        Sent::Data(channel, b"ls\r".to_vec())
    );

    drop(command);
    let detach = Command::Detach { channel };
    assert_eq!(request(&mut stage.ws).await.command, detach);

    let mut next = stage.command(80, 24).await;
    let channel = stage.attached(80, 24).await;
    // The connection is lost and made again behind it.
    send_data(&mut stage.ws, channel, b"before").await;
    shows(&mut next, b"before").await;
    stage.ws.close(None).await.unwrap();
    stage.client.reconnect();
    stage.ws = stage.hub.accept().await;
    let channel = stage.attached(80, 24).await;
    send_data(&mut stage.ws, channel, b"after").await;
    shows(&mut next, b"after").await;

    // The session ends: so does the command, and the app hears it.
    let over = ServerMessage::Detached {
        channel,
        reason: None,
    };
    send(&mut stage.ws, &over).await;
    assert_eq!(stage.heard().await, Heard::Detached(None));
    ends(&mut next).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn another_devices_size_stands_until_it_is_claimed_back() {
    let mut stage = stage().await;
    let mut command = stage.command(100, 30).await;
    let channel = stage.attached(100, 30).await;

    // A window dragged: the hub's answers come behind the sizes.
    for cols in [101, 102, 103] {
        size(&mut command, cols, 30).await;
        stage.resized(channel, cols, 30).await;
    }
    stage.tell(channel, 101, 30).await;
    size(&mut command, 104, 30).await;
    stage.resized(channel, 104, 30).await;
    stage.tell(channel, 104, 30).await;

    // A phone takes the terminal, and the app makes its view as large as
    // the phone's, then larger: neither is this app's to say.
    stage.tell(channel, 50, 40).await;
    size(&mut command, 50, 40).await;
    size(&mut command, 60, 41).await;
    keys(&mut command, b"x").await;
    assert_eq!(
        sent(&mut stage.ws).await,
        Sent::Data(channel, b"x".to_vec())
    );
    stage.surface.claim(104, 30);
    stage.resized(channel, 104, 30).await;
    stage.tell(channel, 104, 30).await;
    size(&mut command, 104, 30).await;
    size(&mut command, 90, 20).await;
    stage.resized(channel, 90, 20).await;
    assert_eq!(stage.surface.state().unwrap().cols, 104);
}

#[tokio::test(flavor = "multi_thread")]
async fn behind_a_conversation_the_commands_size_is_nobodys() {
    let mut stage = stage().await;
    stage.surface.set_follows(false);
    let mut command = stage.command(100, 40).await;
    let asked = request(&mut stage.ws).await;
    let Command::Attach {
        channel, viewport, ..
    } = asked.command
    else {
        panic!("{:?} instead of an attach", asked.command);
    };
    assert_eq!(viewport, None);
    send(&mut stage.ws, &done(asked.id)).await;
    stage.tell(channel, 120, 50).await;
    // The view is made as large as the terminal, which another device then
    // has in a size too small for the agent.
    size(&mut command, 120, 50).await;
    stage.tell(channel, 50, 20).await;
    size(&mut command, 50, 20).await;
    stage.surface.claim(100, 40);
    stage.resized(channel, 100, 40).await;
    stage.tell(channel, 100, 40).await;

    // The user opens the agent's screen: it takes the size it has there.
    size(&mut command, 70, 30).await;
    keys(&mut command, b"x").await;
    assert_eq!(
        sent(&mut stage.ws).await,
        Sent::Data(channel, b"x".to_vec())
    );
    stage.surface.set_follows(true);
    stage.resized(channel, 70, 30).await;
    size(&mut command, 71, 30).await;
    stage.resized(channel, 71, 30).await;
    stage.surface.set_follows(false);
    // The next connection asks for no size either.
    stage.ws.close(None).await.unwrap();
    stage.client.reconnect();
    stage.ws = stage.hub.accept().await;
    let Command::Attach { viewport, .. } = request(&mut stage.ws).await.command else {
        panic!("it is not shown again");
    };
    assert_eq!(viewport, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn typing_passes_a_flood_the_command_does_not_read() {
    let mut stage = stage().await;
    let mut command = stage.command(100, 30).await;
    let channel = stage.attached(100, 30).await;
    let flood = vec![b'x'; 32 * 1024];
    for _ in 0..8 {
        send_data(&mut stage.ws, channel, &flood).await;
    }
    keys(&mut command, &[3]).await;
    assert_eq!(
        beside_credit(&mut stage.ws).await,
        Sent::Data(channel, vec![3])
    );

    // The app closes the terminal though the command still reads nothing.
    let path = stage.surface.path().to_owned();
    drop(stage.surface);
    let Sent::Request(asked) = beside_credit(&mut stage.ws).await else {
        panic!("the terminal is still shown");
    };
    assert_eq!(asked.command, Command::Detach { channel });
    assert!(!path.exists());
    let mut rest = Vec::new();
    timeout(Duration::from_secs(10), command.read_to_end(&mut rest))
        .await
        .expect("the command would never end")
        .unwrap();
}

/// The next thing from the device but credit, for what the socket's own
/// buffer took.
async fn beside_credit(ws: &mut Ws) -> Sent {
    loop {
        match sent(ws).await {
            Sent::Credit(..) => {}
            other => return other,
        }
    }
}
