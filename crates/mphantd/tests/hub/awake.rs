//! The computer is kept awake while an agent works, by stand-ins for the
//! programs that do so.

use std::path::Path;
use std::time::Duration;

use mphant_protocol::{Awake, AwakeNow, AwakeWhen, Command, ServerMessage, SessionStatus};
use tokio::time::{sleep, timeout};

use crate::common::{Home, Hub, program};
use crate::sessions::{Device, prompt};

/// Whether the one that was started last runs.
fn is_kept_awake(noted: &Path) -> bool {
    let noted = std::fs::read_to_string(noted).unwrap_or_default();
    let last = noted.lines().last().map(|pid| pid.parse().unwrap());
    // SAFETY: no signal is sent.
    last.is_some_and(|pid| unsafe { libc::kill(pid, 0) } == 0)
}

async fn until(what: &str, is_so: impl Fn() -> bool) {
    let comes = async {
        while !is_so() {
            sleep(Duration::from_millis(50)).await;
        }
    };
    assert!(
        timeout(Duration::from_secs(20), comes).await.is_ok(),
        "{what}"
    );
}

#[tokio::test]
async fn a_computer_is_awake_while_an_agent_works_and_until_the_hub_is_killed() {
    let home = Home::new("awake");
    let programs = home.user().join("inhibitors");
    std::fs::create_dir_all(&programs).unwrap();
    for name in ["caffeinate", "gnome-session-inhibit"] {
        // Its own options come before the command.
        let runs = "#!/bin/sh\necho $$ >>\"${0%/*}/on\"\nwhile [ \"$1\" != /bin/sh ]; do shift; done\n\"$@\"\n";
        program::write(&programs.join(name), runs);
    }
    program::write(
        &programs.join("pmset"),
        "#!/bin/sh\necho \"Now drawing from 'AC Power'\"\n",
    );
    let noted = programs.join("on");
    let path = format!("{}:/usr/bin:/bin:/usr/sbin:/sbin", programs.display());
    let mut mphd = home.mphd();
    mphd.env("PATH", path).env("MPHANT_LISTEN", "127.0.0.1:0");
    let hub = Hub::run(&home, &mut mphd).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let mut chosen = async |when| match laptop.ask(Command::Awake { when }).await {
        ServerMessage::Awake { awake, .. } => awake,
        other => panic!("{other:?}"),
    };
    let never = Awake {
        when: AwakeWhen::Never,
        now: AwakeNow::Free,
    };
    assert_eq!(chosen(None).await, never);
    let when = AwakeWhen::Agents;
    let now = AwakeNow::Free;
    assert_eq!(chosen(Some(when)).await, Awake { when, now });

    let session = laptop.open(&home.project(), Some("claude")).await;
    laptop.done(prompt(&session, "work")).await;
    laptop
        .until("the agent at work", |d| {
            let session = d.session(&session);
            session.is_some_and(|s| s.status == SessionStatus::Working)
        })
        .await;
    // Whoever saw that hears at once what it means.
    match laptop.ask(Command::Awake { when: None }).await {
        ServerMessage::Awake { awake, .. } => {
            let now = awake.now;
            assert!(
                matches!(now, AwakeNow::Works | AwakeNow::Unknown),
                "{now:?}"
            );
        }
        other => panic!("{other:?}"),
    }
    until("awake for the agent", || is_kept_awake(&noted)).await;
    std::fs::write(home.user().join("seen-at-work"), "").unwrap();
    until("asleep once it rests", || !is_kept_awake(&noted)).await;

    std::fs::remove_file(home.user().join("seen-at-work")).unwrap();
    laptop.done(prompt(&session, "work")).await;
    until("awake again", || is_kept_awake(&noted)).await;
    // With a SIGKILL.
    drop(hub);
    until("asleep without a hub", || !is_kept_awake(&noted)).await;

    // The choice outlives it, and `mphd awake` makes it without one.
    let said = home.mphd().arg("awake").output().unwrap();
    assert!(said.stdout.starts_with(b"agents:"), "{said:?}");
    assert!(
        home.mphd()
            .args(["awake", "never"])
            .status()
            .unwrap()
            .success()
    );
    let said = home.mphd().arg("awake").output().unwrap();
    assert!(said.stdout.starts_with(b"never:"), "{said:?}");
}
