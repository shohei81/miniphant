//! A phone at a machine it reaches over SSH: a real `sshd`, and a hub played
//! here behind it.

#![cfg(feature = "mobile")]

#[path = "../../mphant-client/tests/common/mod.rs"]
mod common;
mod foreign;
#[path = "../../mphant-client/tests/common/program.rs"]
mod program;
#[path = "../../mphant-client/tests/common/sshd.rs"]
mod sshd;

use std::sync::Arc;
use std::time::Duration;

use common::WAIT;
use foreign::from_the_app;
use mphant_client::WantsIn;
use mphant_ffi::{
    Away, Device, DeviceAdded, Hub, HubObserver, LiveScreen, LiveScreenListener, Machine, Notice,
    Route, ScreenSize, SshAuth, SshError, SshTarget, Status, generate_device_key, generate_ssh_key,
    own_colors, ssh_check, ssh_public_key, ssh_terminal,
};
use mphant_protocol::Introduced;
use sshd::Sshd;
use tokio::sync::mpsc;
use tokio::time::timeout;

const SIZE: ScreenSize = ScreenSize { cols: 40, rows: 6 };

struct Remote {
    sshd: Sshd,
}

impl Remote {
    fn new(test: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("mphant-ffi-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let home = dir.join("home");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join(".bash_profile"), "PS1='$ '\n").unwrap();
        Self {
            sshd: Sshd::start(&dir, &home, &[], ""),
        }
    }

    fn target(&self) -> SshTarget {
        let target = self.sshd.target();
        SshTarget {
            host: target.host,
            port: target.port,
            user: target.user,
            host_key: target.host_key.map(|key| key.to_string()),
        }
    }

    /// A key of the phone's that the machine lets in.
    fn auth(&self) -> Arc<SshAuth> {
        let key = generate_ssh_key("phone".into());
        self.sshd.allow(&ssh_public_key(key.clone()).unwrap());
        SshAuth::key(key).unwrap()
    }
}

enum Drawn {
    Changed,
    Detached(Option<String>),
}

struct Listener(mpsc::UnboundedSender<Drawn>);

impl LiveScreenListener for Listener {
    fn changed(&self) {
        let _ = self.0.send(Drawn::Changed);
    }
    fn detached(&self, reason: Option<String>) {
        let _ = self.0.send(Drawn::Detached(reason));
    }
}

async fn terminal(
    target: SshTarget,
    auth: Arc<SshAuth>,
) -> Result<(Arc<LiveScreen>, mpsc::UnboundedReceiver<Drawn>), SshError> {
    let (events, drawn) = mpsc::unbounded_channel();
    let listener = Arc::new(Listener(events));
    let screen = ssh_terminal(target, auth, SIZE, own_colors(true), listener).await?;
    Ok((screen, drawn))
}

/// Waits until some line reads `wanted`.
async fn shows(screen: &LiveScreen, drawn: &mut mpsc::UnboundedReceiver<Drawn>, wanted: &str) {
    let lines = || -> Vec<String> {
        let rows = screen.rows(0, screen.total());
        let text = |runs: &[mphant_ffi::ScreenRun]| -> String {
            runs.iter().map(|run| run.text.as_str()).collect()
        };
        rows.iter()
            .map(|line| text(&line.runs).trim_end().to_owned())
            .collect()
    };
    timeout(WAIT, async {
        while !lines().iter().any(|line| line == wanted) {
            drawn.recv().await.unwrap();
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{wanted:?} is not in {:?}", lines()));
}

#[tokio::test]
async fn a_shell_without_a_hub_is_drawn_and_typed_into_like_a_session() {
    let remote = Remote::new("terminal");
    let auth = remote.auth();
    // The first contact: the app asks, and connects again with the key.
    let mut target = remote.target();
    target.host_key = None;
    let asked = terminal(target.clone(), auth.clone()).await.err();
    let Some(SshError::HostKeyUnknown {
        host_key,
        fingerprint,
    }) = asked
    else {
        panic!("{asked:?} instead of a question");
    };
    assert_eq!(fingerprint, remote.sshd.host_key.fingerprint());
    target.host_key = Some(host_key);

    let (screen, mut drawn) = terminal(target, auth).await.unwrap();
    assert_eq!(screen.state().unwrap().cols, 40);
    screen.text("stty size\n".into());
    shows(&screen, &mut drawn, "6 40").await;
    // Programs that ask where the cursor is hear it from the phone's screen.
    screen.text("clear; printf '\\033[6n'; read -rsd R at; echo; echo \"at ${at#*;}\"\n".into());
    shows(&screen, &mut drawn, "at 1").await;
    screen.fit(Some(ScreenSize { cols: 50, rows: 9 }));
    assert_eq!(screen.state().unwrap().rows, 9);
    screen.text("stty size\n".into());
    shows(&screen, &mut drawn, "9 50").await;
    // Ctrl-C once the program runs, and more once the shell asks again: the
    // terminal throws away what was typed ahead of a Ctrl-C.
    screen.text("sh -c 'echo on; exec sleep 60'\n".into());
    shows(&screen, &mut drawn, "on").await;
    screen.press("c".into(), true, false, false);
    shows(&screen, &mut drawn, "$").await;
    screen.text("exit\n".into());
    let ended = timeout(WAIT, async {
        loop {
            if let Some(Drawn::Detached(reason)) = drawn.recv().await {
                return reason;
            }
        }
    });
    assert_eq!(ended.await.expect("the shell never ended"), None);
}

struct Statuses(mpsc::UnboundedSender<Status>);

impl HubObserver for Statuses {
    fn status_changed(&self, status: Status) {
        let _ = self.0.send(status);
    }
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

/// The first status after connecting began.
async fn status(statuses: &mut mpsc::UnboundedReceiver<Status>) -> Status {
    timeout(WAIT, async {
        loop {
            match statuses.recv().await.unwrap() {
                Status::Connecting => {}
                status => return status,
            }
        }
    })
    .await
    .expect("nothing was said")
}

#[tokio::test]
async fn a_hub_and_a_shell_share_the_connection_and_each_trouble_has_its_name() {
    let remote = Remote::new("hub");
    let auth = remote.auth();
    let hub = common::Hub::start().await;
    let login = hub.login.to_string();
    let device = Device::new(generate_device_key()).unwrap();
    let connect = |target: SshTarget, auth: &Arc<SshAuth>| {
        let (events, statuses) = mpsc::unbounded_channel();
        let (auth, observer) = (auth.clone(), Arc::new(Statuses(events)));
        let hub = Hub::new_ssh(login.clone(), target, auth, device.clone(), observer).unwrap();
        (hub, statuses)
    };
    let (phone, mut statuses) = connect(remote.target(), &auth);
    let _ws = hub.accept().await;
    assert!(matches!(status(&mut statuses).await, Status::Connected));
    assert_eq!(phone.route(), Some(Route::Ssh));
    // An object of its own, as an app that starts again makes one.
    let (screen, mut drawn) = terminal(remote.target(), auth.clone()).await.unwrap();
    screen.text("echo be''side\n".into());
    shows(&screen, &mut drawn, "beside").await;
    let check = from_the_app(ssh_check(login.clone(), remote.target(), auth.clone()));
    let (checked, _ws) = tokio::join!(check, hub.accept());
    assert_eq!(checked, Ok(true));
    assert_eq!(remote.sshd.connections(), 1);

    // Another sign-in is another connection: it is tried, not taken over.
    let (_phone, mut refused) = connect(remote.target(), &SshAuth::password("wrong".into()));
    assert!(matches!(status(&mut refused).await, Status::SignInRefused));
    let mut changed = remote.target();
    changed.host_key = ssh_public_key(generate_ssh_key(String::new())).ok();
    let (_phone, mut statuses) = connect(changed.clone(), &auth);
    match status(&mut statuses).await {
        Status::HostKeyChanged { fingerprint, .. } => {
            assert_eq!(fingerprint, remote.sshd.host_key.fingerprint());
        }
        other => panic!("{other:?}"),
    }
    let checked = ssh_check(login.clone(), changed, auth.clone()).await;
    assert!(
        matches!(checked, Err(SshError::HostKeyChanged { .. })),
        "{checked:?}"
    );

    drop(hub);
    let (_phone, mut statuses) = connect(remote.target(), &auth);
    assert!(matches!(status(&mut statuses).await, Status::HubStopped));
}

#[tokio::test]
async fn a_hub_over_ssh_is_let_go_of_while_the_phone_sleeps() {
    let remote = Remote::new("sleep");
    let auth = remote.auth();
    let hub = common::Hub::start().await;
    let device = Device::new(generate_device_key()).unwrap();
    device.sleep();
    let (events, mut statuses) = mpsc::unbounded_channel();
    let observer = Arc::new(Statuses(events));
    let login = hub.login.to_string();
    let _phone = Hub::new_ssh(login, remote.target(), auth, device.clone(), observer).unwrap();
    let asleep = status(&mut statuses).await;
    assert!(
        matches!(
            asleep,
            Status::Retrying {
                trouble: Away::Silent,
                ..
            }
        ),
        "{asleep:?}"
    );
    assert_eq!(remote.sshd.connections(), 0);

    device.wake();
    let _ws = hub.accept().await;
    assert!(matches!(status(&mut statuses).await, Status::Connected));
    assert_eq!(remote.sshd.open(), 1);
    device.sleep();
    let asleep = status(&mut statuses).await;
    assert!(
        matches!(
            asleep,
            Status::Retrying {
                trouble: Away::Silent,
                ..
            }
        ),
        "{asleep:?}"
    );
    // The connection to the machine goes with the one to its hub.
    timeout(WAIT, async {
        while remote.sshd.open() > 0 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("it stayed connected");
}
