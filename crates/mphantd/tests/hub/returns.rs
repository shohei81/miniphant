//! Sessions that come back by themselves once the process that held them is gone:
//! everything is killed as by a power cut, and a hub is started as after a login.

use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command as Program;
use std::time::Duration;

use mphant_protocol::returned::NotBackWhy;
use mphant_protocol::{
    Command, NewSession, Returned, Role, ServerMessage, Session, SessionStatus, Viewport, Why,
};
use serde_json::{Value, json};
use tokio::time::{sleep, timeout};

use crate::common::{Home, Hub, WAIT, program};
use crate::sessions::{CHANNEL, Device, prompt, viewport};

fn kill(pids: &[u32]) {
    for pid in pids {
        // SAFETY: only sends a signal to a process that this test started.
        unsafe { libc::kill(*pid as libc::pid_t, libc::SIGKILL) };
    }
}

/// The host of this home, and every process below it.
async fn all_of_host(home: &Home) -> Vec<u32> {
    let host = mphant_term::running(&home.0).await.unwrap().unwrap().pid;
    let listed = Program::new("ps").args(["-axo", "pid=,ppid="]).output();
    let listed = String::from_utf8(listed.unwrap().stdout).unwrap();
    let pairs: Vec<(u32, u32)> = listed
        .lines()
        .filter_map(|line| {
            let mut numbers = line.split_whitespace().map(|n| n.parse().unwrap());
            Some((numbers.next()?, numbers.next()?))
        })
        .collect();
    let mut all = vec![host];
    let mut at = 0;
    while at < all.len() {
        let children = pairs.iter().filter(|(_, parent)| *parent == all[at]);
        let children: Vec<u32> = children.map(|(pid, _)| *pid).collect();
        all.extend(children);
        at += 1;
    }
    all
}

/// Kills the hub, the host and all programs at once.
async fn cut_power(home: &Home, hub: Hub) {
    let mut all = all_of_host(home).await;
    all.insert(0, hub.pid());
    kill(&all);
    drop(hub);
}

fn written(home: &Home) -> Value {
    let text = fs::read(home.0.join("terminals/sessions.json")).unwrap();
    serde_json::from_slice(&text).unwrap()
}

/// Waits until what is on the disk is as `wanted`.
async fn until_written(home: &Home, wanted: impl Fn(&Value) -> bool) -> Value {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let path = home.0.join("terminals/sessions.json");
        let text = fs::read(path).unwrap_or_default();
        let now = serde_json::from_slice(&text).unwrap_or(Value::Null);
        if wanted(&now) {
            return now;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "never written: {now:#}"
        );
        sleep(Duration::from_millis(20)).await;
    }
}

fn of<'a>(written: &'a Value, id: &str) -> &'a Value {
    let id: u64 = id.parse().unwrap();
    let sessions = written["sessions"].as_array().into_iter().flatten();
    let mut sessions = sessions.filter(|one| one["id"] == id);
    sessions.next().unwrap_or(&Value::Null)
}

fn close(session: &str) -> Command {
    Command::CloseSession {
        session: session.into(),
        remove_worktree: false,
    }
}

fn is_back(d: &Device, id: &str) -> bool {
    d.session(id).is_some_and(|s| s.run.is_some())
}

/// What the notices say of sessions that came back.
fn returned(d: &Device) -> Vec<(&Returned, &str, &str, Option<&str>)> {
    let notices = d.notices.iter().filter_map(|notice| match notice {
        ServerMessage::Notice {
            returned: Some(returned),
            title,
            body,
            session,
            ..
        } => Some((returned, &**title, &**body, session.as_deref())),
        _ => None,
    });
    notices.collect()
}

fn notice_ids(d: &Device) -> Vec<u64> {
    let ids = d.notices.iter().filter_map(|notice| match notice {
        ServerMessage::Notice { id, .. } => Some(*id),
        _ => None,
    });
    ids.collect()
}

/// Whether the device heard that the notice was seen.
fn is_seen(d: &Device, id: u64) -> bool {
    let mut notices = d.notices.iter();
    notices.any(|notice| match notice {
        ServerMessage::NoticesSeen { notices } => notices.contains(&id),
        _ => false,
    })
}

/// Puts `script` in front of the stand-in for Claude Code, which it ends in.
fn before_claude(home: &Home, script: &str) {
    let real = home.user().join("real/claude");
    if !real.exists() {
        fs::create_dir_all(real.parent().unwrap()).unwrap();
        fs::rename(home.user().join("bin/claude"), &real).unwrap();
    }
    let text = format!("#!/bin/bash\n{script}\nexec \"$HOME/real/claude\" \"$@\"\n");
    program::write(&home.user().join("bin/claude"), text);
}

/// Says in `asked-for` which conversation it was started with, and waits as long
/// as there is a file `gate`. What the hub asks an agent before that is let by.
const GATE: &str = r#"case "$1" in --version | auth | -p) exec "$HOME/real/claude" "$@" ;; esac
echo "$2" >>"$HOME/asked-for"
while [ -e "$HOME/gate" ]; do sleep 0.02; done"#;

fn asked_for(home: &Home) -> Vec<String> {
    let text = fs::read_to_string(home.user().join("asked-for")).unwrap_or_default();
    text.lines().map(str::to_owned).collect()
}

/// A session of the stand-in in a folder of its own, in which something was said.
/// Returns its number and its conversation.
async fn open_and_say(home: &Home, laptop: &mut Device, name: &str) -> (String, String) {
    let folder = home.user().join(name);
    fs::create_dir_all(&folder).unwrap();
    let session = laptop.open(&folder, Some("claude")).await;
    laptop.done(prompt(&session, "hello")).await;
    let known = |d: &Device| {
        d.session(&session)
            .is_some_and(|s| s.conversation.is_some())
    };
    laptop.until("the conversation", known).await;
    let conversation = laptop.session(&session).unwrap().conversation.clone();
    (session, conversation.unwrap())
}

async fn said(d: &mut Device, session: &str) -> Vec<(Role, String)> {
    let chat = Command::SessionChat {
        session: session.into(),
        limit: 50,
    };
    let ServerMessage::SessionHistory { messages, .. } = d.ask(chat).await else {
        panic!("the conversation was not read");
    };
    messages.into_iter().map(|m| (m.role, m.text)).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn every_session_comes_back_as_it_was_after_a_power_cut() {
    let home = Home::new("power");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let (rests, conversation) = open_and_say(&home, &mut laptop, "web").await;
    let (works, _) = open_and_say(&home, &mut laptop, "miniphant").await;
    let (asks, _) = open_and_say(&home, &mut laptop, "notes").await;
    let shell = laptop.open(&home.project(), None).await;
    let fresh = laptop.open(&home.project(), Some("claude")).await;
    laptop
        .done(Command::RenameSession {
            session: rests.clone(),
            name: Some("Site".into()),
        })
        .await;
    laptop
        .done(Command::PinSession {
            session: rests.clone(),
            on: true,
        })
        .await;
    for session in [&rests, &works, &asks] {
        let session = session.clone();
        laptop.done(Command::Seen { session }).await;
    }
    laptop.done(prompt(&works, "work")).await;
    laptop.done(prompt(&asks, "permit")).await;
    until_written(&home, |now| {
        of(now, &works)["status"] == "working"
            && of(now, &asks)["status"] == "blocked"
            && of(now, &rests)["name"] == "Site"
            && !of(now, &fresh).is_null()
    })
    .await;
    let before = laptop.sessions.clone();
    drop(laptop);

    cut_power(&home, hub).await;
    // As long as none can start, they are on their way.
    before_claude(&home, GATE);
    fs::write(home.user().join("gate"), "").unwrap();
    let hub = Hub::start(&home).await;
    let mut phone = Device::connect(&home, &hub, "phone", true).await;
    phone.until("a list", |d| !d.lists.is_empty()).await;
    let what = |s: &Session| {
        let Session {
            id,
            name,
            agent,
            cwd,
            pinned,
            conversation,
            ..
        } = s.clone();
        (id, name, agent, cwd, pinned, conversation)
    };
    let first: Vec<_> = phone.lists[0].iter().map(what).collect();
    let was: Vec<_> = before.iter().map(what).collect();
    assert_eq!(first, was, "in the first list a device gets");
    let status = |id: &str| phone.session(id).unwrap().status;
    // What was cut off needs a look; what rested does not.
    assert_eq!(status(&works), SessionStatus::Done);
    assert_eq!(status(&asks), SessionStatus::Done);
    assert_eq!(status(&rests), SessionStatus::Idle);
    phone.attach(&rests, Some(viewport(80, 24))).await;
    assert!(phone.state().unwrap().starting);
    let all = [(Role::User, "hello"), (Role::Agent, "you said hello")];
    let all = all.map(|(role, text)| (role, text.to_owned()));
    assert_eq!(said(&mut phone, &rests).await, all);

    fs::remove_file(home.user().join("gate")).unwrap();
    phone
        .until("all to be back", |d| {
            [&rests, &works, &asks, &fresh]
                .iter()
                .all(|id| is_back(d, id))
        })
        .await;
    for list in &phone.lists {
        let listed: Vec<_> = list.iter().map(|s| (&s.id, &s.agent)).collect();
        let was: Vec<_> = before.iter().map(|s| (&s.id, &s.agent)).collect();
        assert_eq!(listed, was, "no list is without one of them");
    }
    // Its agent goes on with the same conversation.
    phone.done(prompt(&rests, "again")).await;
    let now = phone.session(&rests).unwrap();
    assert_eq!(now.conversation.as_ref(), Some(&conversation));
    let goes_on = |d: &Device| d.chat.iter().any(|m| m.text == "you said again");
    phone.until("its answer", goes_on).await;
    phone.done(Command::Detach { channel: CHANNEL }).await;
    phone.attach(&shell, Some(viewport(80, 24))).await;
    phone.write("basename \"$PWD\"\r").await;
    phone.row("proj").await;

    phone.until("the notice", |d| !returned(d).is_empty()).await;
    let (what, title, body, session) = returned(&phone)[0];
    assert!(!what.restarted, "the computer still runs");
    assert!(title.ends_with("were cut off"), "{title}");
    assert_eq!(
        body,
        "5 sessions are back; miniphant and notes were at work."
    );
    assert_eq!(session, Some(works.as_str()));
    // Nothing was said to them by the hub.
    assert_eq!(said(&mut phone, &works).await.len(), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn each_device_hears_once_what_came_back_until_it_was_seen() {
    let home = Home::new("told-once");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let (one, _) = open_and_say(&home, &mut laptop, "one").await;
    let (two, _) = open_and_say(&home, &mut laptop, "two").await;
    let (rests, _) = open_and_say(&home, &mut laptop, "three").await;
    for session in [&one, &two] {
        laptop.done(prompt(session, "work")).await;
    }
    until_written(&home, |now| {
        [&one, &two]
            .iter()
            .all(|id| of(now, id)["status"] == "working")
    })
    .await;
    cut_power(&home, hub).await;

    let hub = Hub::start(&home).await;
    until_written(&home, |now| now["report"]["over"] == true).await;
    // The hub is updated before anybody comes.
    hub.stop();
    let hub = Hub::start(&home).await;
    let mut phone = Device::connect(&home, &hub, "phone", true).await;
    phone.until("the notice", |d| !returned(d).is_empty()).await;
    let mut tablet = Device::connect(&home, &hub, "tablet", false).await;
    tablet
        .until("the notice", |d| !returned(d).is_empty())
        .await;
    // It has read on, which tells that it heard.
    phone.ask(Command::StartOptions).await;
    until_written(&home, |now| now["report"].is_null()).await;
    // It came by a broken connection, and hears nothing new.
    phone.reconnect().await;
    phone.done(Command::Seen { session: rests }).await;
    assert_eq!(returned(&phone).len(), 1);
    // It is about two sessions.
    let its = notice_ids(&phone)[0];
    let seen = |d: &Device| is_seen(d, its);
    phone.done(Command::Seen { session: one }).await;
    assert!(!seen(&phone));
    phone.done(close(&two)).await;
    phone.until("it is seen", seen).await;
    tablet.until("it is seen", seen).await;
    let mut late = Device::connect(&home, &hub, "late", true).await;
    late.until("a list", |d| !d.lists.is_empty()).await;
    late.ask(Command::StartOptions).await;
    assert!(returned(&late).is_empty());
}

/// The notice comes at any moment of their connecting.
#[tokio::test(flavor = "multi_thread")]
async fn devices_that_come_as_the_notice_does_hear_it_once() {
    let home = Home::new("told-meanwhile");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let (session, _) = open_and_say(&home, &mut laptop, "web").await;
    laptop.done(prompt(&session, "work")).await;
    until_written(&home, |now| of(now, &session)["status"] == "working").await;
    drop(laptop);
    cut_power(&home, hub).await;
    before_claude(&home, GATE);
    let gate = home.user().join("gate");
    fs::write(&gate, "").unwrap();

    let hub = Hub::start(&home).await;
    let come = async {
        let mut all = Vec::new();
        for n in 0..60 {
            if n == 10 {
                fs::remove_file(&gate).unwrap();
            }
            all.push(Device::connect(&home, &hub, &format!("d{n}"), true).await);
        }
        all
    };
    for mut device in come.await {
        device
            .until("the notice", |d| !returned(d).is_empty())
            .await;
        device.ask(Command::StartOptions).await;
        assert_eq!(returned(&device).len(), 1);
    }
}

/// A phone looks whether it also reaches the hub another way, and has two
/// connections for a while when its network changes.
#[tokio::test(flavor = "multi_thread")]
async fn one_connection_of_a_device_takes_no_notice_from_another() {
    let home = Home::new("told-twice");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let (session, _) = open_and_say(&home, &mut laptop, "web").await;
    laptop.done(prompt(&session, "work")).await;
    until_written(&home, |now| of(now, &session)["status"] == "working").await;
    drop(laptop);
    cut_power(&home, hub).await;
    before_claude(&home, GATE);
    let gate = home.user().join("gate");
    fs::write(&gate, "").unwrap();

    let hub = Hub::start(&home).await;
    let mut phone = Device::connect(&home, &hub, "phone", true).await;
    // These read nothing, as a connection that is dead or about to end.
    let others = [phone.another().await, phone.another().await];
    phone.reconnect().await;
    phone.until("a list", |d| !d.lists.is_empty()).await;
    fs::remove_file(&gate).unwrap();
    until_written(&home, |now| now["notice"].is_u64()).await;
    sleep(Duration::from_millis(300)).await;
    drop(others);
    // Nobody heard it yet: it is kept, and told to one that comes now.
    assert_eq!(written(&home)["report"]["over"], true);
    let mut late = phone.another().await;
    let heard = async {
        loop {
            if let ServerMessage::Notice { .. } = late.recv().await.unwrap() {
                break;
            }
        }
    };
    timeout(WAIT, heard).await.expect("the one that came late");
    drop(late);

    phone.until("the notice", |d| !returned(d).is_empty()).await;
    phone.ask(Command::StartOptions).await;
    until_written(&home, |now| now["report"].is_null()).await;
    assert_eq!(returned(&phone).len(), 1, "once on this connection");
    phone.reconnect().await;
    phone.ask(Command::StartOptions).await;
    assert_eq!(returned(&phone).len(), 1, "the device has heard it");
}

/// Nobody has looked yet, and the power goes again.
#[tokio::test(flavor = "multi_thread")]
async fn a_notice_takes_the_place_of_the_one_before() {
    let home = Home::new("told-anew");
    let mut hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let (session, _) = open_and_say(&home, &mut laptop, "web").await;
    drop(laptop);
    let mut told = None;
    for _ in 0..2 {
        let mut phone = Device::connect(&home, &hub, "phone", true).await;
        phone.done(prompt(&session, "work")).await;
        until_written(&home, |now| of(now, &session)["status"] == "working").await;
        drop(phone);
        cut_power(&home, hub).await;
        hub = Hub::start(&home).await;
        let mut phone = Device::connect(&home, &hub, "phone", true).await;
        phone.until("the notice", |d| !returned(d).is_empty()).await;
        if let Some(before) = told {
            phone
                .until("the old one to go", |d| is_seen(d, before))
                .await;
        }
        let new = notice_ids(&phone)[0];
        assert!(!is_seen(&phone, new));
        until_written(&home, |now| now["notice"] == new).await;
        told = Some(new);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn what_the_user_ended_stays_ended() {
    let home = Home::new("ended-stays");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let closed = laptop.open(&home.project(), None).await;
    let left = laptop.open(&home.project(), None).await;
    let (quit, _) = open_and_say(&home, &mut laptop, "web").await;
    until_written(&home, |now| {
        [&closed, &left, &quit]
            .iter()
            .all(|id| !of(now, id).is_null())
    })
    .await;
    // It is off the disk before the answer.
    laptop.done(close(&closed)).await;
    assert!(of(&written(&home), &closed).is_null());
    laptop.attach(&left, Some(viewport(80, 24))).await;
    laptop.write("exit\r").await;
    let gone = |d: &Device| d.session(&left).is_none();
    laptop.until("the end of the shell", gone).await;
    // The agent is quit, and leaves its shell.
    laptop.done(prompt(&quit, "quit")).await;
    until_written(&home, |now| {
        of(now, &left).is_null() && of(now, &quit)["agent"].is_null()
    })
    .await;
    cut_power(&home, hub).await;

    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    laptop.until("a list", |d| !d.lists.is_empty()).await;
    let first: Vec<_> = laptop.lists[0].iter().map(|s| (&s.id, &s.agent)).collect();
    assert_eq!(first, [(&quit, &None)]);
    until_written(&home, |now| now["sessions"][0]["away"].is_null()).await;

    // All at once, also those that did not come back yet.
    before_claude(&home, GATE);
    let (waits, _) = open_and_say(&home, &mut laptop, "api").await;
    until_written(&home, |now| of(now, &waits)["said"] == true).await;
    fs::write(home.user().join("gate"), "").unwrap();
    cut_power(&home, hub).await;
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    laptop.until("both", |d| d.sessions.len() == 2).await;
    let stopped = home.mphd().args(["terminals", "stop", "--yes"]).output();
    assert!(stopped.unwrap().status.success());
    let none = |d: &Device| d.sessions.is_empty();
    laptop.until("the end of all", none).await;
    fs::remove_file(home.user().join("gate")).unwrap();
    drop(hub);
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    laptop.until("a list", |d| !d.lists.is_empty()).await;
    laptop.ask(Command::StartOptions).await;
    assert!(laptop.lists.iter().all(Vec::is_empty));
    assert!(returned(&laptop).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shell_that_was_left_stays_ended() {
    let home = Home::new("left");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let left = laptop.open(&home.project(), None).await;
    let stays = laptop.open(&home.project(), None).await;
    until_written(&home, |now| !of(now, &stays).is_null()).await;
    laptop.attach(&left, Some(viewport(80, 24))).await;
    laptop.write("exit\r").await;
    let gone = |d: &Device| d.session(&left).is_none();
    laptop.until("the end of the shell", gone).await;
    sleep(Duration::from_secs(3)).await;
    cut_power(&home, hub).await;

    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    laptop.until("a list", |d| !d.lists.is_empty()).await;
    let ids: Vec<_> = laptop.lists[0].iter().map(|s| &s.id).collect();
    assert_eq!(ids, [&stays]);
}

/// Ends every program in the sessions, and after that the host and the hub, one of
/// them first and each `apart` from the one before. The hub is told to end or killed.
async fn shut_down(home: &Home, hub: Hub, host_first: bool, told: bool, apart: Duration) {
    let all = all_of_host(home).await;
    let (host, programs) = all.split_at(1);
    let end = |hub: Hub| match told {
        true => hub.stop(),
        false => drop(hub),
    };
    kill(programs);
    sleep(apart).await;
    if host_first {
        kill(host);
        sleep(apart).await;
        end(hub);
    } else {
        end(hub);
        sleep(apart).await;
        kill(host);
    }
    // The hub may have started another one before its own end came.
    if mphant_term::running(&home.0).await.unwrap().is_some() {
        kill(&all_of_host(home).await);
    }
}

/// Shuts the computer down in either order of the host and the hub, quickly and
/// slowly, and starts it again.
async fn all_are_back_after_a_shutdown(told: bool) {
    let how = if told { "told" } else { "killed" };
    for (host_first, apart) in [(true, 50), (false, 50), (true, 500), (false, 500)] {
        let case = format!("{how}-{host_first}-{apart}");
        let home = Home::new(&case);
        let hub = Hub::start(&home).await;
        let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
        let (works, conversation) = open_and_say(&home, &mut laptop, "web").await;
        let shell = laptop.open(&home.project(), None).await;
        laptop.done(prompt(&works, "work")).await;
        until_written(&home, |now| {
            of(now, &works)["status"] == "working" && !of(now, &shell).is_null()
        })
        .await;
        drop(laptop);
        let apart = Duration::from_millis(apart);
        shut_down(&home, hub, host_first, told, apart).await;

        let hub = Hub::start(&home).await;
        let mut phone = Device::connect(&home, &hub, "phone", true).await;
        phone.until("a list", |d| !d.lists.is_empty()).await;
        let first: Vec<_> = phone.lists[0].iter().map(|s| (&s.id, &s.agent)).collect();
        assert_eq!(
            first,
            [(&works, &Some("claude".into())), (&shell, &None)],
            "{case}"
        );
        phone.until("its agent", |d| is_back(d, &works)).await;
        let now = phone.session(&works).unwrap();
        assert_eq!(now.conversation.as_ref(), Some(&conversation), "{case}");
        phone.until("the notice", |d| !returned(d).is_empty()).await;
        assert_eq!(returned(&phone)[0].0.cut, ["web"], "{case}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn programs_that_end_before_the_hub_is_told_to_come_back() {
    all_are_back_after_a_shutdown(true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn programs_that_end_before_the_hub_is_killed_come_back() {
    all_are_back_after_a_shutdown(false).await;
}

/// Nobody runs a hub, and the host is gone.
#[tokio::test(flavor = "multi_thread")]
async fn those_that_would_come_back_are_ended_before_any_hub_runs() {
    let home = Home::new("ended-before");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let shell = laptop.open(&home.project(), None).await;
    until_written(&home, |now| !of(now, &shell).is_null()).await;
    cut_power(&home, hub).await;
    let asked = home.mphd().args(["terminals", "stop"]).output().unwrap();
    let asks = String::from_utf8_lossy(&asked.stderr);
    assert!(asks.contains("1 session will end"), "{asks}");
    let stopped = home.mphd().args(["terminals", "stop", "--yes"]).output();
    assert!(stopped.unwrap().status.success());
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    laptop.until("a list", |d| !d.lists.is_empty()).await;
    assert!(laptop.lists[0].is_empty());
}

/// The host goes on, and is what counts, whatever the hub wrote down.
#[tokio::test(flavor = "multi_thread")]
async fn what_ended_while_no_hub_was_there_is_no_loss() {
    let home = Home::new("ended-alone");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let ends = laptop.open(&home.project(), None).await;
    let stays = laptop.open(&home.project(), None).await;
    laptop.attach(&ends, Some(viewport(80, 24))).await;
    laptop
        .write("while [ ! -e over ]; do sleep 0.05; done; exit\r")
        .await;
    until_written(&home, |now| of(now, &ends)["status"] == "working").await;
    drop(hub);
    fs::write(home.project().join("over"), "").unwrap();
    let deadline = tokio::time::Instant::now() + WAIT;
    while mphant_term::running(&home.0)
        .await
        .unwrap()
        .unwrap()
        .terminals
        .len()
        > 1
    {
        assert!(tokio::time::Instant::now() < deadline, "it never ended");
        sleep(Duration::from_millis(20)).await;
    }
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    laptop.until("a list", |d| !d.lists.is_empty()).await;
    let ids: Vec<_> = laptop.lists[0].iter().map(|s| &s.id).collect();
    assert_eq!(ids, [&stays]);
    assert!(returned(&laptop).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_goes_on_while_the_host_is_gone() {
    let home = Home::new("host-gone");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let (agent, conversation) = open_and_say(&home, &mut laptop, "web").await;
    let (other, _) = open_and_say(&home, &mut laptop, "api").await;
    let shell = laptop.open(&home.project(), None).await;
    laptop.attach(&agent, Some(viewport(90, 30))).await;
    until_written(&home, |now| !of(now, &shell).is_null()).await;
    before_claude(&home, GATE);
    fs::write(home.user().join("gate"), "").unwrap();
    laptop.lists.clear();

    kill(&all_of_host(&home).await);
    let starts = |d: &Device| d.state().is_some_and(|state| state.starting);
    laptop.until("it starts", starts).await;
    // Nothing of this is refused: it works at once or waits.
    laptop
        .done(Command::RenameSession {
            session: agent.clone(),
            name: Some("Site".into()),
        })
        .await;
    laptop
        .done(Command::PinSession {
            session: other.clone(),
            on: true,
        })
        .await;
    laptop.done(close(&shell)).await;
    let mut phone = Device::connect(&home, &hub, "phone", true).await;
    phone.attach(&agent, Some(viewport(50, 20))).await;
    // Nor does it come back twice, whatever a device thinks that ended.
    let again = Command::NewSession(NewSession {
        cwd: home.user().join("web").to_str().unwrap().into(),
        harness: Some("claude".into()),
        resume: Some(conversation.clone()),
        was: Some(agent.clone()),
        ..NewSession::default()
    });
    let answer = laptop.ask(again).await;
    let ServerMessage::Failed { why, message, .. } = answer else {
        panic!("{answer:?}");
    };
    assert_eq!(why, Some(Why::Open), "{message}");
    let listed = Command::Conversations { limit: 10 };
    let ServerMessage::Conversations { conversations, .. } = laptop.ask(listed).await else {
        panic!("no conversations");
    };
    let mut its = conversations.iter().filter(|one| one.id == conversation);
    assert_eq!(its.next().unwrap().session.as_ref(), Some(&agent));

    let (home_user, answered) = (home.user(), laptop.done(prompt(&agent, "again")));
    let opens = async {
        sleep(Duration::from_millis(300)).await;
        fs::remove_file(home_user.join("gate")).unwrap();
    };
    tokio::join!(answered, opens);
    let back = |d: &Device| is_back(d, &agent) && is_back(d, &other);
    laptop.until("both to be back", back).await;
    assert_eq!(laptop.session(&agent).unwrap().name, "Site");
    assert!(laptop.session(&other).unwrap().pinned);
    let ids: HashSet<Vec<&str>> = (laptop.lists.iter())
        .map(|list| {
            list.iter()
                .map(|s| &*s.id)
                .filter(|id| *id != shell)
                .collect()
        })
        .collect();
    assert_eq!(ids, HashSet::from([vec![&*agent, &*other]]));
    let agents = laptop.lists.iter().flatten().filter(|s| s.id != shell);
    assert!(agents.into_iter().all(|s| s.agent.is_some()));
    let heard = said(&mut laptop, &agent).await;
    assert_eq!(heard.last().unwrap().1, "you said again");
    // They show it at the size of the one that used it last.
    phone
        .until("its terminal", |d| d.state().is_some_and(|s| !s.starting))
        .await;
    until_written(&home, |now| {
        of(now, &agent)["name"] == "Site"
            && of(now, &other)["pinned"] == true
            && of(now, &shell).is_null()
    })
    .await;
    assert!(returned(&laptop).is_empty(), "nothing was cut off");
}

#[tokio::test(flavor = "multi_thread")]
async fn one_that_cannot_come_back_keeps_nobody_back_and_is_named() {
    let home = Home::new("cannot");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let (stays, _) = open_and_say(&home, &mut laptop, "stays").await;
    let (_, moved) = open_and_say(&home, &mut laptop, "moved").await;
    let (forgets, forgotten) = open_and_say(&home, &mut laptop, "forgets").await;
    let (late, _) = open_and_say(&home, &mut laptop, "late").await;
    // Another agent, which is not on the machine any more afterwards.
    let codex = "#!/bin/bash\nprintf '\\033[H\\033[2J› \\n\\n  gpt · ~/x\\033[1;3H'\nread line\n";
    program::write(&home.user().join("bin/codex"), codex);
    let gone = laptop.open(&home.project(), None).await;
    laptop.attach(&gone, Some(viewport(80, 24))).await;
    laptop.write("exec codex\r").await;
    let runs = |d: &Device| d.session(&gone).is_some_and(|s| s.agent.is_some());
    laptop.until("the other agent", runs).await;
    until_written(&home, |now| {
        of(now, &gone)["agent"] == "codex"
            && [&stays, &forgets, &late]
                .iter()
                .all(|id| of(now, id)["said"] == true)
    })
    .await;
    cut_power(&home, hub).await;
    fs::remove_file(home.user().join("bin/codex")).unwrap();
    fs::rename(home.user().join("moved"), home.user().join("elsewhere")).unwrap();
    fs::rename(home.user().join("late"), home.user().join("not-yet")).unwrap();
    let transcripts = home.user().join(".claude/projects");
    for project in fs::read_dir(transcripts).unwrap() {
        let _ = fs::remove_file(project.unwrap().path().join(format!("{forgotten}.jsonl")));
    }

    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    laptop.until("the first", |d| is_back(d, &stays)).await;
    // The disk comes later than the hub.
    sleep(Duration::from_secs(2)).await;
    fs::rename(home.user().join("not-yet"), home.user().join("late")).unwrap();
    laptop.until("the late one", |d| is_back(d, &late)).await;
    laptop
        .until("the notice", |d| !returned(d).is_empty())
        .await;
    laptop.ask(Command::StartOptions).await;
    until_written(&home, |now| {
        now["report"].is_null() && now["round"]["tries"] == 1
    })
    .await;
    let (what, _, body, _) = returned(&laptop)[0];
    let mut lost: Vec<_> = what
        .lost
        .iter()
        .map(|lost| (&*lost.name, &lost.why))
        .collect();
    lost.sort_by_key(|(name, _)| *name);
    let path = "~/moved".to_owned();
    let agent = "Claude Code".to_owned();
    assert_eq!(
        lost,
        [
            ("forgets", &NotBackWhy::Conversation { agent }),
            ("moved", &NotBackWhy::Folder { path }),
            (
                "proj",
                &NotBackWhy::NotInstalled {
                    agent: "Codex".into()
                }
            ),
        ],
        "{body}"
    );
    assert_eq!(what.back, 2);
    let mut ids: Vec<_> = laptop.sessions.iter().map(|s| &s.id).collect();
    ids.sort();
    assert_eq!(ids, [&stays, &late]);
    // It is where all are that ended.
    let listed = Command::Conversations { limit: 10 };
    let ServerMessage::Conversations { conversations, .. } = laptop.ask(listed).await else {
        panic!("no conversations");
    };
    assert!(
        conversations
            .iter()
            .any(|one| one.id == moved && one.session.is_none())
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn two_come_back_at_a_time_pinned_ones_and_those_used_last_first() {
    let home = Home::new("order");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let mut all = Vec::new();
    for n in 0..12 {
        all.push(open_and_say(&home, &mut laptop, &format!("p{n}")).await);
    }
    let (pinned, _) = &all[3];
    laptop
        .done(Command::PinSession {
            session: pinned.clone(),
            on: true,
        })
        .await;
    until_written(&home, |now| of(now, pinned)["pinned"] == true).await;
    cut_power(&home, hub).await;
    // As if each had been used a while after the one before.
    let path = home.0.join("terminals/sessions.json");
    let mut on_disk = written(&home);
    for one in on_disk["sessions"].as_array_mut().unwrap() {
        one["active"] = json!(1_700_000_000 + one["id"].as_u64().unwrap());
    }
    fs::write(&path, on_disk.to_string()).unwrap();
    before_claude(&home, GATE);
    fs::write(home.user().join("gate"), "").unwrap();

    let hub = Hub::start(&home).await;
    let deadline = tokio::time::Instant::now() + WAIT;
    while asked_for(&home).len() < 2 {
        assert!(tokio::time::Instant::now() < deadline, "none comes back");
        sleep(Duration::from_millis(20)).await;
    }
    sleep(Duration::from_secs(1)).await;
    let first: HashSet<_> = asked_for(&home).into_iter().collect();
    assert_eq!(first, HashSet::from([all[3].1.clone(), all[11].1.clone()]));
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    laptop.until("a list", |d| !d.lists.is_empty()).await;
    assert_eq!(laptop.lists[0].len(), 12);
    fs::remove_file(home.user().join("gate")).unwrap();
    let back = |d: &Device| all.iter().all(|(id, _)| is_back(d, id));
    laptop.until("all to be back", back).await;
    let order = asked_for(&home);
    let place = |n: usize| order.iter().position(|id| *id == all[n].1).unwrap();
    assert!(place(10) < place(5) && place(5) < place(0), "{order:?}");
    assert_eq!(order.len(), 12, "each once");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hub_that_is_killed_while_they_come_back_leaves_that_to_the_next() {
    let home = Home::new("in-a-row");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let mut all = Vec::new();
    for n in 0..6 {
        all.push(open_and_say(&home, &mut laptop, &format!("p{n}")).await.0);
    }
    laptop.done(prompt(&all[0], "work")).await;
    until_written(&home, |now| {
        of(now, &all[0])["status"] == "working" && of(now, &all[5])["said"] == true
    })
    .await;
    let next = |written: &Value| written["sessions"].as_array().unwrap().len();
    assert_eq!(next(&written(&home)), 6);
    cut_power(&home, hub).await;
    for wait in [10, 150, 400, 900] {
        let hub = Hub::start(&home).await;
        sleep(Duration::from_millis(wait)).await;
        drop(hub);
    }
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let back = |d: &Device| all.iter().all(|id| is_back(d, id));
    laptop.until("all to be back", back).await;
    laptop
        .until("the notice", |d| !returned(d).is_empty())
        .await;
    let (what, ..) = returned(&laptop)[0];
    assert_eq!((what.back, &what.cut), (6, &vec!["p0".to_owned()]));
    every_list_has(&laptop, &all);
}

/// No list was ever without one of these, or had one twice under another number.
fn every_list_has(d: &Device, all: &[String]) {
    for list in &d.lists {
        let mut ids: Vec<_> = list.iter().map(|s| &s.id).collect();
        ids.sort();
        let names: Vec<_> = list.iter().map(|s| (&s.id, &s.name)).collect();
        assert!(ids.iter().copied().eq(all), "{names:?}");
    }
}

/// The host has the number of the next terminal from a file, and fails as long as
/// that makes no sense: no session is to blame for it.
#[tokio::test(flavor = "multi_thread")]
async fn one_that_the_host_fails_to_open_is_tried_again() {
    let home = Home::new("host-fails");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let (one, _) = open_and_say(&home, &mut laptop, "one").await;
    let (two, _) = open_and_say(&home, &mut laptop, "two").await;
    let all = [one, two];
    until_written(&home, |now| of(now, &all[1])["said"] == true).await;
    cut_power(&home, hub).await;
    let place = home.0.join("terminals/next");
    let numbers = fs::read(&place).unwrap();
    fs::write(&place, "none").unwrap();

    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    until_written(&home, |now| now["round"]["tries"] == 1).await;
    sleep(Duration::from_secs(2)).await;
    fs::write(&place, numbers).unwrap();
    let back = |d: &Device| all.iter().all(|id| is_back(d, id));
    laptop.until("both to be back", back).await;
    until_written(&home, |now| now["report"].is_null()).await;
    laptop.ask(Command::StartOptions).await;
    every_list_has(&laptop, &all);
    assert!(returned(&laptop).is_empty());
}

/// What asks the host to open one breaks off a moment before the hub hears that the
/// host is gone.
#[tokio::test(flavor = "multi_thread")]
async fn one_that_opens_as_the_host_goes_comes_with_the_next_one() {
    let home = Home::new("host-goes");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let mut all = Vec::new();
    for n in 0..3 {
        all.push(open_and_say(&home, &mut laptop, &format!("p{n}")).await.0);
    }
    until_written(&home, |now| of(now, &all[2])["said"] == true).await;
    cut_power(&home, hub).await;

    // The host waits with the first two as long as nobody writes there.
    let place = home.0.join("terminals/next");
    let kept = home.0.join("terminals/kept");
    fs::rename(&place, &kept).unwrap();
    let made = Program::new("mkfifo").arg(&place).status();
    assert!(made.unwrap().success());
    let hub = Hub::start(&home).await;
    let mut writes = fs::OpenOptions::new();
    // Fails until the host reads.
    writes.write(true).custom_flags(libc::O_NONBLOCK);
    let mut asked = writes.open(&place);
    while asked.is_err() {
        sleep(Duration::from_millis(5)).await;
        asked = writes.open(&place);
    }
    let host = all_of_host(&home).await[0];
    // From here on nobody answers who is asked for the third.
    let socket = home.0.join("terminals/host.sock");
    fs::remove_file(&socket).unwrap();
    let nobody = tokio::net::UnixListener::bind(&socket).unwrap();
    let numbers = fs::read(&kept).unwrap();
    fs::rename(&kept, &place).unwrap();
    asked.unwrap().write_all(&numbers).unwrap();
    let (asks, _) = timeout(WAIT, nobody.accept()).await.unwrap().unwrap();
    drop(asks);
    sleep(Duration::from_millis(300)).await;
    drop(nobody);
    kill(&[host]);

    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    until_written(&home, |now| now["round"]["tries"] == 2).await;
    let back = |d: &Device| all.iter().all(|id| is_back(d, id));
    laptop.until("all to be back", back).await;
    until_written(&home, |now| now["report"].is_null()).await;
    laptop.ask(Command::StartOptions).await;
    every_list_has(&laptop, &all);
    assert!(returned(&laptop).is_empty());
}

/// What an agent kept cannot be read for a moment.
#[tokio::test(flavor = "multi_thread")]
async fn a_conversation_that_is_not_found_at_once_is_looked_for_again() {
    let home = Home::new("looks-again");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let (one, _) = open_and_say(&home, &mut laptop, "one").await;
    until_written(&home, |now| of(now, &one)["said"] == true).await;
    cut_power(&home, hub).await;
    let projects = home.user().join(".claude/projects");
    let hidden = home.user().join("hidden");
    fs::rename(&projects, &hidden).unwrap();

    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    until_written(&home, |now| now["round"]["tries"] == 1).await;
    sleep(Duration::from_secs(2)).await;
    let _ = fs::remove_dir_all(&projects);
    fs::rename(&hidden, &projects).unwrap();
    laptop.until("it to be back", |d| is_back(d, &one)).await;
}

/// The host is still about to open two of them for the hub that was killed, as the
/// next one asks for the same.
#[tokio::test(flavor = "multi_thread")]
async fn one_that_opens_for_a_hub_that_is_gone_is_not_opened_twice() {
    let home = Home::new("in-flight");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let mut all = Vec::new();
    for n in 0..3 {
        all.push(open_and_say(&home, &mut laptop, &format!("p{n}")).await.0);
    }
    until_written(&home, |now| of(now, &all[2])["said"] == true).await;
    cut_power(&home, hub).await;

    // The host reads there which numbers it gave out, and waits as long as nobody
    // writes them.
    let place = home.0.join("terminals/next");
    let kept = home.0.join("terminals/kept");
    fs::rename(&place, &kept).unwrap();
    let made = Program::new("mkfifo").arg(&place).status();
    assert!(made.unwrap().success());
    let hub = Hub::start(&home).await;
    let mut writes = fs::OpenOptions::new();
    // Fails until the host reads.
    writes.write(true).custom_flags(libc::O_NONBLOCK);
    let mut asked = writes.open(&place);
    while asked.is_err() {
        sleep(Duration::from_millis(5)).await;
        asked = writes.open(&place);
    }
    drop(hub);
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    laptop.until("a list", |d| !d.lists.is_empty()).await;
    sleep(Duration::from_millis(500)).await;
    let numbers = fs::read(&kept).unwrap();
    fs::rename(&kept, &place).unwrap();
    asked.unwrap().write_all(&numbers).unwrap();

    let back = |d: &Device| all.iter().all(|id| is_back(d, id));
    laptop.until("all to be back", back).await;
    until_written(&home, |now| now["round"].is_object()).await;
    laptop.done(prompt(&all[0], "again")).await;
    every_list_has(&laptop, &all);
    let there = mphant_term::running(&home.0).await.unwrap().unwrap();
    assert_eq!(there.terminals.len(), 3, "{:?}", there.terminals);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_comes_back_as_it_was_started_whichever_hub_did_that() {
    let home = Home::new("as-started");
    fs::write(home.user().join("signed-in"), "").unwrap();
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let starts = Command::NewSession(NewSession {
        cwd: home.project().to_str().unwrap().into(),
        harness: Some("claude".into()),
        model: Some("opus".into()),
        effort: Some("high".into()),
        vim: true,
        text: Some("hello".into()),
        viewport: Some(Viewport {
            dark: false,
            ..viewport(80, 24)
        }),
        ..NewSession::default()
    });
    let ServerMessage::SessionOpened { session, .. } = laptop.ask(starts).await else {
        panic!("it did not start");
    };
    until_written(&home, |now| of(now, &session)["said"] == true).await;
    drop((laptop, hub));

    // The next hub only finds it running.
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let there = |d: &Device| is_back(d, &session);
    laptop.until("the session", there).await;
    laptop
        .done(Command::RenameSession {
            session: session.clone(),
            name: Some("Site".into()),
        })
        .await;
    until_written(&home, |now| of(now, &session)["name"] == "Site").await;
    drop(laptop);
    cut_power(&home, hub).await;

    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    laptop.until("the session", |d| is_back(d, &session)).await;
    let with = fs::read_to_string(home.user().join("started-with")).unwrap();
    for part in ["--resume ", "claude-vim.json", "--model opus --effort high"] {
        assert!(with.contains(part), "{with}");
    }
    until_written(&home, |now| {
        of(now, &session)["light"] == true && of(now, &session)["vim"] == true
    })
    .await;
}

/// Kills the host as often as a file says, from where the stand-in runs.
const KILLER: &str = r#"case "$1" in --version | auth | -p) exec "$HOME/real/claude" "$@" ;; esac
echo "$2" >>"$HOME/asked-for"
[ -e deadly ] && kill -9 "$(ps -o ppid= -p "$PPID" | tr -d ' ')" && sleep 5"#;

#[tokio::test(flavor = "multi_thread")]
async fn the_one_that_ends_the_host_is_left_out_and_the_others_come_back() {
    let home = Home::new("killer");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let (one, _) = open_and_say(&home, &mut laptop, "one").await;
    let (deadly, conversation) = open_and_say(&home, &mut laptop, "deadly").await;
    let (two, _) = open_and_say(&home, &mut laptop, "two").await;
    until_written(&home, |now| of(now, &two)["said"] == true).await;
    cut_power(&home, hub).await;
    before_claude(&home, KILLER);
    fs::write(home.user().join("deadly/deadly"), "").unwrap();

    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    laptop
        .until("the notice", |d| !returned(d).is_empty())
        .await;
    let (what, _, body, _) = returned(&laptop)[0];
    let lost: Vec<_> = what
        .lost
        .iter()
        .map(|lost| (&*lost.name, &lost.why))
        .collect();
    assert_eq!(lost, [("deadly", &NotBackWhy::Blamed)], "{body}");
    assert_eq!(what.back, 2);
    let mut ids: Vec<_> = laptop.sessions.iter().map(|s| &s.id).collect();
    ids.sort();
    assert_eq!(ids, [&one, &two]);
    let asked = asked_for(&home);
    let times = asked.iter().filter(|id| **id == conversation).count();
    assert!(times == 2, "it was opened {times} times");
    // The user may open it all the same.
    fs::remove_file(home.user().join("deadly/deadly")).unwrap();
    let open = Command::NewSession(NewSession {
        cwd: "/".into(),
        harness: Some("claude".into()),
        resume: Some(conversation),
        was: Some(deadly.clone()),
        ..NewSession::default()
    });
    let answer = laptop.ask(open).await;
    let ServerMessage::SessionOpened { session, .. } = &answer else {
        panic!("{answer:?}");
    };
    assert_eq!(*session, deadly);
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_comes_back_by_itself_once_that_failed_three_times() {
    let home = Home::new("no-loop");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    for name in ["one", "two", "three"] {
        open_and_say(&home, &mut laptop, name).await;
    }
    until_written(&home, |now| {
        let sessions = now["sessions"].as_array();
        sessions.is_some_and(|all| all.iter().all(|one| one["said"] == true))
    })
    .await;
    cut_power(&home, hub).await;
    before_claude(&home, KILLER);
    for name in ["one", "two", "three"] {
        fs::write(home.user().join(name).join("deadly"), "").unwrap();
    }
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    laptop
        .until("the notice", |d| !returned(d).is_empty())
        .await;
    let (what, ..) = returned(&laptop)[0];
    assert_eq!((what.back, what.lost.len()), (0, 3));
    let blamed = |lost: &&mphant_protocol::returned::NotBack| lost.why == NotBackWhy::Blamed;
    assert_eq!(what.lost.iter().filter(blamed).count(), 1);
    assert!(laptop.sessions.is_empty());
    let times = asked_for(&home).len();
    drop(hub);
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    laptop.until("a list", |d| !d.lists.is_empty()).await;
    sleep(Duration::from_secs(1)).await;
    assert_eq!(asked_for(&home).len(), times);
    // The hub works as ever.
    laptop.open(&home.project(), None).await;
}

/// Whoever restarts the computer again and again, for an update of it say, has
/// all of them each time.
#[tokio::test(flavor = "multi_thread")]
async fn a_computer_that_is_shut_down_is_held_against_no_session() {
    let home = Home::new("shut-down");
    let mut hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let (session, _) = open_and_say(&home, &mut laptop, "web").await;
    until_written(&home, |now| of(now, &session)["said"] == true).await;
    drop(laptop);
    for _ in 0..4 {
        // The programs may be gone a moment before the hub is.
        kill(&all_of_host(&home).await);
        hub.stop();
        let now = written(&home);
        assert!(now["round"].is_null(), "{now:#}");
        assert!(!of(&now, &session).is_null(), "{now:#}");
        hub = Hub::start(&home).await;
        let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
        laptop.until("the session", |d| is_back(d, &session)).await;
        until_written(&home, |now| now["round"]["tries"] == 1).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_conversation_that_two_sessions_had_comes_back_in_one() {
    let home = Home::new("shared");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let (one, conversation) = open_and_say(&home, &mut laptop, "web").await;
    let two = laptop.open(&home.project(), None).await;
    until_written(&home, |now| {
        of(now, &one)["said"] == true && !of(now, &two).is_null()
    })
    .await;
    cut_power(&home, hub).await;
    // The user went on with it by hand in the other one.
    let mut on_disk = written(&home);
    let number: u64 = two.parse().unwrap();
    for session in on_disk["sessions"].as_array_mut().unwrap() {
        if session["id"] == number {
            session["agent"] = json!("claude");
            session["conversation"] = json!(conversation);
            session["said"] = json!(true);
        }
    }
    fs::write(home.0.join("terminals/sessions.json"), on_disk.to_string()).unwrap();
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    laptop
        .until("the notice", |d| !returned(d).is_empty())
        .await;
    let (what, ..) = returned(&laptop)[0];
    assert_eq!((what.back, what.lost.len()), (1, 1));
    let left = laptop.sessions[0].id.clone();
    assert_eq!(what.lost[0].why, NotBackWhy::Open { session: left });
    assert_eq!(laptop.sessions.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hub_starts_whatever_stands_where_the_sessions_were_written() {
    let home = Home::new("unreadable");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let (_, conversation) = open_and_say(&home, &mut laptop, "web").await;
    let on_disk = until_written(&home, |now| now["sessions"][0]["said"] == true).await;
    cut_power(&home, hub).await;
    let path = home.0.join("terminals/sessions.json");
    let whole = on_disk.to_string();
    let mut later = on_disk.clone();
    // It may mean something else by the same words.
    later["version"] = json!(2);
    for text in [&whole[..whole.len() / 2], "", &later.to_string()] {
        fs::write(&path, text).unwrap();
        let hub = Hub::start(&home).await;
        let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
        laptop.until("a list", |d| !d.lists.is_empty()).await;
        assert!(laptop.lists[0].is_empty());
        let listed = Command::Conversations { limit: 10 };
        let ServerMessage::Conversations { conversations, .. } = laptop.ask(listed).await else {
            panic!("no conversations");
        };
        assert_eq!(conversations[0].id, conversation);
        // From then on it is written anew.
        let shell = laptop.open(&home.project(), None).await;
        until_written(&home, |now| !of(now, &shell).is_null()).await;
        laptop.done(close(&shell)).await;
    }
}

fn modified(path: &Path) -> std::time::SystemTime {
    fs::metadata(path).unwrap().modified().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_written_is_for_the_user_alone_and_nothing_while_sessions_rest() {
    let home = Home::new("rests");
    let hub = Hub::start(&home).await;
    let mut laptop = Device::connect(&home, &hub, "laptop", true).await;
    let (session, _) = open_and_say(&home, &mut laptop, "web").await;
    laptop.done(Command::Seen { session }).await;
    let path: PathBuf = home.0.join("terminals/sessions.json");
    until_written(&home, |now| now["sessions"][0]["status"] == "idle").await;
    let mode = fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let text = fs::read_to_string(&path).unwrap();
    assert!(
        !text.contains("hello") && !text.contains("you said"),
        "{text}"
    );
    // The keeper looks at a session for a few seconds after something happened.
    sleep(Duration::from_secs(8)).await;
    let before = modified(&path);
    sleep(Duration::from_secs(4)).await;
    assert_eq!(modified(&path), before);
}
