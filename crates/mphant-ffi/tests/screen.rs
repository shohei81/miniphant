//! A terminal as a phone draws it, on a connection to a hub played here.

#![cfg(feature = "mobile")]

#[path = "../../mphant-client/tests/common/mod.rs"]
mod common;

use std::sync::Arc;

use common::{Hub, Sent, WAIT, Ws, done, request, send, send_data, sent};
use mphant_client::WantsIn;
use mphant_ffi::{
    Device, DeviceAdded, HubObserver, LiveScreen, LiveScreenListener, Machine, Notice, Route,
    ScreenSize, Status, generate_device_key, own_colors,
};
use mphant_protocol::{Command, Introduced, ServerMessage, TerminalState, Typing, Viewport};
use tokio::sync::mpsc;
use tokio::time::{Duration, Instant, timeout};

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

struct Listener(mpsc::UnboundedSender<Instant>);

impl LiveScreenListener for Listener {
    fn changed(&self) {
        let _ = self.0.send(Instant::now());
    }
    fn detached(&self, _: Option<String>) {}
}

struct Phone {
    _hub: Arc<mphant_ffi::Hub>,
    screen: Arc<LiveScreen>,
    ws: Ws,
    channel: u32,
    changes: mpsc::UnboundedReceiver<Instant>,
}

impl Phone {
    async fn new(size: Option<ScreenSize>) -> Self {
        let machine = Hub::start().await;
        let device = Device::new(generate_device_key()).unwrap();
        let login = machine.login.to_string();
        let hub = mphant_ffi::Hub::connect(login, device, Arc::new(Deaf)).unwrap();
        let mut ws = machine.accept().await;
        let (events, changes) = mpsc::unbounded_channel();
        let screen = hub.live_screen(
            "3".into(),
            size,
            own_colors(true),
            Arc::new(Listener(events)),
        );
        let asked = request(&mut ws).await;
        let Command::Attach {
            channel, viewport, ..
        } = asked.command
        else {
            panic!("{:?} instead of an attach", asked.command);
        };
        assert_eq!(viewport, size.map(viewport_of));
        send(&mut ws, &done(asked.id)).await;
        Self {
            _hub: hub,
            screen,
            ws,
            channel,
            changes,
        }
    }

    async fn tell(&mut self, cols: u16, rows: u16) {
        let state = TerminalState {
            cols,
            rows,
            typing: Typing::Insert,
            input: None,
            agent: None,
            starting: false,
        };
        let channel = self.channel;
        send(&mut self.ws, &ServerMessage::Terminal { channel, state }).await;
    }

    async fn print(&mut self, text: &str) {
        send_data(&mut self.ws, self.channel, text.as_bytes()).await;
    }

    /// Waits until the last line with text reads `last`.
    async fn shows(&mut self, last: &str) {
        timeout(WAIT, async {
            while self.lines().iter().rev().find(|line| !line.is_empty()) != Some(&last.to_owned())
            {
                self.changes.recv().await.unwrap();
            }
        })
        .await
        .unwrap_or_else(|_| panic!("{last:?} is not in {:?}", self.lines()));
    }

    fn lines(&self) -> Vec<String> {
        let all = self.screen.rows(0, self.screen.total());
        all.iter()
            .map(|line| {
                let text: String = line.runs.iter().map(|run| run.text.as_str()).collect();
                text.trim_end().to_owned()
            })
            .collect()
    }

    async fn typed(&mut self) -> String {
        match sent(&mut self.ws).await {
            Sent::Data(channel, bytes) if channel == self.channel => {
                String::from_utf8(bytes).unwrap()
            }
            other => panic!("{other:?} instead of keys"),
        }
    }
}

fn viewport_of(size: ScreenSize) -> Viewport {
    Viewport {
        cols: size.cols,
        rows: size.rows,
        dark: true,
    }
}

const SIZE: ScreenSize = ScreenSize { cols: 20, rows: 4 };

#[tokio::test]
async fn it_reads_as_styled_lines_with_the_scrollback_above() {
    let mut phone = Phone::new(Some(SIZE)).await;
    phone.tell(20, 4).await;
    phone
        .print("\x1bc1\r\n2\r\n3\r\n4\r\n\x1b[1;31m赤\x1b[0m $ ")
        .await;
    phone.shows("赤 $").await;
    assert_eq!(phone.screen.total(), 5);
    let last = &phone.screen.rows(4, 10)[0];
    assert_eq!((last.runs[0].text.as_str(), last.runs[0].cells), ("赤", 2));
    assert!(last.runs[0].bold && last.runs[0].fg.is_some());
    // Counted with the scrollback, as the rows are.
    let cursor = phone.screen.cursor().unwrap();
    assert_eq!((cursor.row, cursor.col), (4, 5));

    // Another device took it: it is shown at that size.
    phone.tell(6, 4).await;
    phone.print("\x1bcwide text\x1b[?25l").await;
    phone.shows("ext").await;
    assert_eq!(phone.screen.state().unwrap().cols, 6);
    assert_eq!(phone.screen.cursor(), None);
    phone.screen.fit(Some(SIZE));
    let resize = Command::Resize {
        channel: phone.channel,
        viewport: viewport_of(SIZE),
    };
    assert_eq!(request(&mut phone.ws).await.command, resize);
}

#[tokio::test]
async fn keys_go_as_the_program_asked_for_them() {
    let mut phone = Phone::new(None).await;
    phone.tell(20, 4).await;
    phone.print("\x1bcshell").await;
    phone.shows("shell").await;
    phone.screen.press("up".into(), false, false, false);
    assert_eq!(phone.typed().await, "\x1b[A");
    phone.screen.press("c".into(), true, false, false);
    assert_eq!(phone.typed().await, "\x03");
    phone.screen.text("ls\n".into());
    assert_eq!(phone.typed().await, "ls\r");
    // A shell's scrollback is the phone's to move through.
    assert!(!phone.screen.scroll(3));

    phone
        .print("\x1b[?1049h\x1b[H\x1b[?1h\x1b[?2004hpager")
        .await;
    phone.shows("pager").await;
    assert!(phone.screen.alternate());
    assert!(phone.screen.scroll(-2));
    assert_eq!(phone.typed().await, "\x1bOA\x1bOA");
    phone.screen.paste("a\nb".into());
    let pasted = phone.typed().await;
    assert!(
        pasted.starts_with("\x1b[200~a") && pasted.ends_with("b\x1b[201~"),
        "{pasted:?}"
    );

    phone.print("\x1b[?1000h\x1b[?1006hagent").await;
    phone.shows("pageragent").await;
    assert!(phone.screen.scroll(1));
    assert_eq!(phone.typed().await, "\x1b[<65;11;3M");
}

#[tokio::test]
async fn a_flood_is_drawn_no_more_often_than_a_phone_can() {
    let mut phone = Phone::new(Some(SIZE)).await;
    phone.tell(20, 4).await;
    for n in 0..200 {
        phone.print(&format!("{n}\r\n")).await;
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    phone.print("end").await;
    let mut drawn = Vec::new();
    timeout(WAIT, async {
        while !phone.lines().contains(&"end".to_owned()) || drawn.is_empty() {
            drawn.push(phone.changes.recv().await.unwrap());
        }
    })
    .await
    .expect("the end was not drawn");
    while let Ok(at) = phone.changes.try_recv() {
        drawn.push(at);
    }
    assert!(drawn.len() > 2, "drawn {} times", drawn.len());
    for two in drawn.windows(2) {
        assert!(
            two[1] - two[0] >= Duration::from_millis(30),
            "{:?}",
            two[1] - two[0]
        );
    }
}
