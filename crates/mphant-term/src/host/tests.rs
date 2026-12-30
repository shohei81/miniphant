//! Real hosts, as processes of their own, with real terminals. Each test has a
//! home of its own and leaves nothing running.

use std::ffi::OsString;
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::os::fd::FromRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;

use tokio::sync::mpsc::Receiver;

use super::*;
use crate::{Host, Incompatible, Open, Running, Screen, report, running, stop};

const SIZE: Size = Size { cols: 80, rows: 24 };
/// No test needs as long unless something is wrong.
const LONG: Duration = Duration::from_secs(20);

/// Not a test: what the hosts of the tests run. This binary is the only one
/// there is with the code to test, so it starts itself; see [`Home::start`].
#[test]
fn a_host_for_the_other_tests() {
    let Some(home) = std::env::var_os("TEST_TERM_HOME") else {
        return;
    };
    let idle = std::env::var("TEST_TERM_IDLE").unwrap().parse().unwrap();
    let runtime = runtime();
    let served = runtime.block_on(serve_for(Path::new(&home), Duration::from_millis(idle)));
    // Not by way of the test harness, whose output nobody reads.
    if let Err(error) = served {
        eprintln!("{error:#}");
        std::process::exit(1);
    }
    std::process::exit(0);
}

fn runtime() -> tokio::runtime::Runtime {
    let mut builder = tokio::runtime::Builder::new_current_thread();
    builder.enable_all().build().unwrap()
}

struct Home {
    path: std::path::PathBuf,
    idle: u64,
}

impl Home {
    fn new(name: &str) -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        // The usual folder is too long for a socket.
        let folder = format!("/tmp/mphant-term-{}-{number}-{name}", std::process::id());
        let path = std::path::PathBuf::from(folder);
        fs::create_dir_all(&path).unwrap();
        // Long enough for a test, short enough should it fail.
        Self { path, idle: 5000 }
    }

    fn start(&self) -> Vec<OsString> {
        let mut home = OsString::from("TEST_TERM_HOME=");
        home.push(&self.path);
        vec![
            "/usr/bin/env".into(),
            home,
            format!("TEST_TERM_IDLE={}", self.idle).into(),
            std::env::current_exe().unwrap().into(),
            "--exact".into(),
            "host::tests::a_host_for_the_other_tests".into(),
            "--nocapture".into(),
        ]
    }

    async fn connect(&self) -> (Host, Receiver<HostEvent>) {
        Host::connect(&self.path, &self.start()).await.unwrap()
    }

    /// The host's process, if one runs.
    async fn host(&self) -> Option<u32> {
        running(&self.path).await.unwrap().map(|host| host.pid)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        // Also after a failure, when no runtime is there to ask.
        let home = self.path.clone();
        let stopped = std::thread::spawn(move || runtime().block_on(stop(&home)));
        let stopped = stopped.join();
        let _ = fs::remove_dir_all(&self.path);
        if !std::thread::panicking() {
            stopped.unwrap().unwrap();
        }
    }
}

fn shell(script: &str) -> Open {
    Open {
        argv: ["/bin/sh", "-c", script].map(str::to_owned).to_vec(),
        env: Vec::new(),
        cwd: std::env::temp_dir(),
        size: SIZE,
        labels: BTreeMap::new(),
        again: None,
    }
}

async fn next(events: &mut Receiver<HostEvent>) -> HostEvent {
    let event = timeout(LONG, events.recv()).await;
    event.expect("nothing happens").expect("no more events")
}

/// Everything until the hub knows all terminals there are.
async fn held(events: &mut Receiver<HostEvent>) -> Vec<Held> {
    let mut all = Vec::new();
    loop {
        match next(events).await {
            HostEvent::Held(held) => all.push(held),
            HostEvent::Ready => return all,
            HostEvent::Foreground { .. } => {}
            event => panic!("before all terminals were told: {event:?}"),
        }
    }
}

/// Collects output until `until` was printed. Nothing of it may be missing.
async fn output(events: &mut Receiver<HostEvent>, until: &str) -> String {
    let mut all = Vec::new();
    let mut expected = None;
    loop {
        if let HostEvent::Output { offset, bytes, .. } = next(events).await {
            assert_eq!(offset, expected.unwrap_or(offset), "a gap in the output");
            expected = Some(offset + bytes.len() as u64);
            // Only where it can be new: some tests print megabytes.
            let from = all.len().saturating_sub(until.len());
            all.extend(bytes);
            let mut parts = all[from..].windows(until.len());
            if parts.any(|part| part == until.as_bytes()) {
                return String::from_utf8_lossy(&all).into_owned();
            }
        }
    }
}

async fn exited(events: &mut Receiver<HostEvent>, id: u64) {
    while next(events).await != (HostEvent::Exited { id }) {}
}

fn is_alive(process: u32) -> bool {
    // A process that ended but that nobody asked about is not alive.
    let state = Command::new("ps")
        .args(["-o", "stat=", "-p", &process.to_string()])
        .output()
        .unwrap();
    let state = String::from_utf8_lossy(&state.stdout).trim().to_owned();
    !state.is_empty() && !state.starts_with('Z')
}

async fn eventually(what: &str, mut is: impl FnMut() -> bool) {
    let start = Instant::now();
    while !is() {
        assert!(start.elapsed() < LONG, "never: {what}");
        sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn a_program_has_a_terminal_of_its_own() {
    let home = Home::new("own");
    let (host, mut events) = home.connect().await;
    assert!(held(&mut events).await.is_empty());
    let mut open = shell(
        "tty; stty size; echo $TERM $MPHANT_SESSION $GIVEN; pwd; \
         test -t 0 && test -t 1 && test -t 2 && echo all; \
         (exec </dev/tty) && echo controls; \
         ls /dev/fd | wc -l; echo ready; read line; echo \"got $line\"; stty size; \
         sh -c 'echo last; exec sleep 100'",
    );
    open.env = vec![("GIVEN".into(), "値".into())];
    open.labels = [("name".to_owned(), "first".to_owned())].into();
    let id = host.open(open).await.unwrap();
    let HostEvent::Held(told) = next(&mut events).await else {
        panic!("a new terminal is told of first");
    };
    assert_eq!((told.id, id), (1, 1));
    assert_eq!(told.labels["name"], "first");
    assert_eq!((told.size, told.offset, told.fresh), (SIZE, 0, 0));

    let mut printed = output(&mut events, "ready").await;
    host.resize(
        id,
        Size {
            cols: 100,
            rows: 30,
        },
    );
    host.write(id, "日本\n".into());
    printed += &output(&mut events, "last").await;
    assert!(printed.contains("30 100"), "{printed}");
    assert!(printed.contains("24 80"), "{printed}");
    assert!(printed.contains("xterm-256color 1 値"), "{printed}");
    assert!(printed.contains("all\r\ncontrols"), "{printed}");
    assert!(printed.contains("got 日本"), "{printed}");
    // Standard input, output, error, and the folder `ls` reads.
    let open = printed
        .lines()
        .find_map(|line| line.trim().parse::<u32>().ok());
    assert!(open.is_some_and(|open| open <= 5), "{printed}");
    let socket = fs::metadata(home.path.join("terminals/host.sock")).unwrap();
    assert_eq!(
        socket.permissions().mode() & 0o077,
        0,
        "for its owner alone"
    );

    // Ctrl-C reaches it as from a keyboard.
    host.write(id, b"\x03".to_vec());
    exited(&mut events, id).await;

    let mut wrong = shell("");
    wrong.argv = vec!["/no/such/program".into()];
    let error = host.open(wrong).await.unwrap_err().to_string();
    assert!(error.contains("/no/such/program"), "{error}");
}

#[tokio::test]
async fn a_terminal_outlives_the_link_and_comes_back_whole() {
    let home = Home::new("outlives");
    let (host, mut events) = home.connect().await;
    held(&mut events).await;
    let mut open = shell(
        "printf '\\033[31mred\\033[0m\\r\\n'; read a; echo \"a is $a\"; \
         read b; printf 'b is %s\\033[?2004h\\033]2;title\\007' \"$b\"; read c; echo $c",
    );
    open.labels = [("agent".to_owned(), "claude".to_owned())].into();
    let id = host.open(open).await.unwrap();
    let mut screen = Screen::new(SIZE, 1000, true);
    let mut offset = 0;
    let mut printed = async |screen: &mut Screen, until: &str| {
        while !screen.text(99).contains(until) {
            if let HostEvent::Output {
                offset: start,
                bytes,
                ..
            } = next(&mut events).await
            {
                screen.feed(&bytes);
                offset = start + bytes.len() as u64;
            }
        }
        offset
    };
    printed(&mut screen, "red").await;
    host.write(id, b"1\n".to_vec());
    let seen = printed(&mut screen, "a is 1").await;
    host.checkpoint(id, seen, screen.checkpoint(1000));
    host.label(id, "agent", None);
    host.label(id, "name", Some("work"));
    host.write(id, b"2\n".to_vec());
    printed(&mut screen, "b is 2").await;
    let pid = home.host().await.unwrap();
    drop((host, events));

    let (host, mut events) = home.connect().await;
    assert_eq!(home.host().await, Some(pid), "the same host");
    let [back] = &held(&mut events).await[..] else {
        panic!("not one terminal");
    };
    assert_eq!(back.id, id);
    assert_eq!(back.labels, [("name".to_owned(), "work".to_owned())].into());
    assert!(is_alive(back.pid));
    // Whatever had not come yet when the first hub left.
    let mut copy = Screen::new(back.size, 1000, true);
    copy.feed(&back.replay);
    let mut until = back.offset;
    host.write(id, b"3\n".to_vec());
    while !copy.rows().iter().any(|row| row == "3") {
        match next(&mut events).await {
            HostEvent::Output { offset, bytes, .. } => {
                assert_eq!(offset, until, "it goes on where the replay ends");
                until += bytes.len() as u64;
                copy.feed(&bytes);
            }
            HostEvent::Exited { .. } => break,
            _ => {}
        }
    }
    let text = copy.text(99);
    for part in ["red", "a is 1", "b is 2", "3"] {
        assert_eq!(
            text.matches(part).count(),
            1 + usize::from(part == "3"),
            "{part}: {text}"
        );
    }
    assert_eq!(copy.title(), Some("title"));
    assert!(copy.modes().bracketed_paste);
    assert_ne!(copy.line(0)[0].fg, crate::Color::Default);
}

#[tokio::test]
async fn a_host_takes_nothing_from_the_hub_that_starts_it() {
    let home = Home::new("alone");
    // A descriptor any program would inherit.
    let mut pipe = [0; 2];
    // SAFETY: room for two numbers, which are then owned here alone.
    let (mut from, to) = unsafe {
        assert_eq!(libc::pipe(pipe.as_mut_ptr()), 0);
        (
            fs::File::from_raw_fd(pipe[0]),
            fs::File::from_raw_fd(pipe[1]),
        )
    };
    let (_host, _events) = home.connect().await;
    drop(to);
    let read = tokio::task::spawn_blocking(move || from.read(&mut [0]).unwrap());
    let read = timeout(LONG, read).await;
    assert_eq!(read.expect("the host holds it open").unwrap(), 0);

    // What ends the hub's session, such as a logout, does not reach it.
    let host = home.host().await.unwrap() as libc::pid_t;
    // SAFETY: takes and returns a number.
    assert_eq!(unsafe { libc::getsid(host) }, host);
}

#[tokio::test]
async fn output_without_a_hub_is_marked_as_unanswered() {
    let home = Home::new("fresh");
    let (host, mut events) = home.connect().await;
    held(&mut events).await;
    let gate = home.path.join("gate");
    let script = format!(
        "echo before; until [ -e {} ]; do sleep 0.05; done; printf '\\033[6nafter'; touch {}; sleep 100",
        gate.display(),
        home.path.join("done").display()
    );
    host.open(shell(&script)).await.unwrap();
    output(&mut events, "before\r\n").await;
    drop((host, events));
    fs::write(&gate, "").unwrap();
    eventually("the program goes on", || home.path.join("done").exists()).await;
    let (_host, mut events) = home.connect().await;
    let back = held(&mut events).await.remove(0);
    let (old, fresh) = back.replay.split_at(back.replay.len() - back.fresh);
    assert_eq!(old, b"before\r\n");
    assert_eq!(fresh, b"\x1b[6nafter");
}

#[tokio::test]
async fn ids_go_on_after_the_host_restarted() {
    let home = Home::new("ids");
    let (host, mut events) = home.connect().await;
    assert_eq!(host.open(shell("sleep 100")).await.unwrap(), 1);
    assert_eq!(host.open(shell("true")).await.unwrap(), 2);
    exited(&mut events, 2).await;
    let first = home.host().await.unwrap();
    stop(&home.path).await.unwrap();
    // It let go of its lock, and macOS lists it as ending for a moment.
    eventually("the host's process ends", || !is_alive(first)).await;
    assert_eq!(running(&home.path).await.unwrap(), None);
    while next(&mut events).await != HostEvent::Gone {}
    assert!(host.open(shell("true")).await.is_err());

    let (host, mut events) = home.connect().await;
    assert!(held(&mut events).await.is_empty());
    assert_eq!(host.open(shell("sleep 100")).await.unwrap(), 3);
    // And without a word from the one before: killed, its socket still there.
    let second = home.host().await.unwrap();
    let killed = Command::new("kill")
        .args(["-9", &second.to_string()])
        .status();
    assert!(killed.unwrap().success());
    while next(&mut events).await != HostEvent::Gone {}
    let (host, _events) = home.connect().await;
    assert_eq!(host.open(shell("true")).await.unwrap(), 4);
}

#[tokio::test]
async fn a_terminal_has_the_number_again_that_it_had() {
    let home = Home::new("again");
    let (host, mut events) = home.connect().await;
    held(&mut events).await;
    let again = |script: &str, id: u64| Open {
        again: Some(id),
        ..shell(script)
    };
    let first = host.open(shell("true")).await.unwrap();
    exited(&mut events, first).await;
    // However many ask for it, also while it opens, it is there once.
    let (one, other) = tokio::join!(
        host.open(again("sleep 60", first)),
        host.open(again("sleep 60", first))
    );
    assert_eq!((one.unwrap(), other.unwrap()), (first, first));
    let late = host.open(again("sleep 60", first)).await.unwrap();
    assert_eq!(late, first);
    let there = running(&home.path).await.unwrap().unwrap().terminals;
    assert_eq!(there, [first]);
    // Nobody has one that nobody had.
    let far = host.open(again("true", 99)).await.unwrap();
    assert_eq!(far, first + 1);
}

/// Has the host wait for the next number until it is written here.
struct Numbers(std::path::PathBuf);

impl Numbers {
    fn of(home: &Home) -> Self {
        let path = home.path.join("terminals/next");
        let _ = fs::remove_file(&path);
        let made = Command::new("mkfifo").arg(&path).status();
        assert!(made.unwrap().success());
        Self(path)
    }

    /// Once the host reads. Dropped, it reads that there is none.
    async fn asked(&self) -> fs::File {
        let mut open = OpenOptions::new();
        // Without a reader there is an error instead of a wait.
        open.write(true).custom_flags(libc::O_NONBLOCK);
        let mut asked = None;
        eventually("the host wants a number", || {
            asked = open.open(&self.0).ok();
            asked.is_some()
        })
        .await;
        asked.unwrap()
    }
}

#[tokio::test]
async fn terminals_go_on_while_another_one_opens() {
    let home = Home::new("opens");
    let (host, mut events) = home.connect().await;
    held(&mut events).await;
    let script = "while read line; do echo \"got $line\"; done";
    let id = host.open(shell(script)).await.unwrap();
    let numbers = Numbers::of(&home);
    let opening = tokio::spawn({
        let host = host.clone();
        async move { host.open(shell("true")).await }
    });
    let mut number = numbers.asked().await;
    host.write(id, b"this\n".to_vec());
    let goes_on = timeout(Duration::from_secs(3), output(&mut events, "got this")).await;
    assert!(goes_on.is_ok(), "it waits for the one that opens");
    number.write_all(b"7").unwrap();
    drop(number);
    assert_eq!(opening.await.unwrap().unwrap(), 7);

    // However many open at once, each has a number of its own.
    let mut all = JoinSet::new();
    for _ in 0..16 {
        let host = host.clone();
        all.spawn(async move { host.open(shell("true")).await.unwrap() });
    }
    let mut ids = timeout(LONG, all.join_all()).await.unwrap();
    ids.sort();
    assert_eq!(ids, (8..24).collect::<Vec<u64>>());
}

#[tokio::test]
async fn a_terminal_that_opens_as_the_host_is_stopped_ends_with_the_others() {
    let home = Home::new("ends");
    let (host, mut events) = home.connect().await;
    held(&mut events).await;
    let id = host.open(shell("sleep 100")).await.unwrap();
    let numbers = Numbers::of(&home);
    let opening = tokio::spawn({
        let host = host.clone();
        async move { host.open(shell("sleep 100")).await }
    });
    let mut number = numbers.asked().await;
    let stopping = tokio::spawn({
        let home = home.path.clone();
        async move { stop(&home).await }
    });
    let ended = timeout(Duration::from_secs(5), exited(&mut events, id)).await;
    assert!(ended.is_ok(), "it waits for the one that opens");
    number.write_all(b"7").unwrap();
    drop(number);
    let _ = opening.await.unwrap();
    let mut late = None;
    loop {
        match next(&mut events).await {
            HostEvent::Held(held) => late = Some(held.pid),
            HostEvent::Gone => break,
            _ => {}
        }
    }
    stopping.await.unwrap().unwrap();
    assert!(!is_alive(late.expect("it is told of before it ends")));
}

/// Prints a long sequence of numbers and then creates `done`.
fn flood(home: &Home, last: u32) -> (Open, std::path::PathBuf) {
    let done = home.path.join("done");
    let script = format!("seq -f %.0f 1 {last}; touch {}; sleep 100", done.display());
    (shell(&script), done)
}

#[tokio::test]
async fn a_slow_hub_makes_the_program_wait_and_misses_nothing() {
    let home = Home::new("slow");
    let (host, mut events) = home.connect().await;
    held(&mut events).await;
    let (open, done) = flood(&home, 1_000_000);
    let id = host.open(open).await.unwrap();
    // Nobody takes the output ...
    sleep(Duration::from_millis(700)).await;
    assert!(!done.exists(), "the program does not wait");
    // ... which keeps nobody from working with another terminal.
    let other = timeout(LONG, host.open(shell("sleep 100"))).await;
    assert_eq!(other.unwrap().unwrap(), 2);

    let (mut number, mut line, mut expected) = (0_u32, Vec::new(), 0);
    while number < 1_000_000 {
        let HostEvent::Output {
            id: from,
            offset,
            bytes,
        } = next(&mut events).await
        else {
            continue;
        };
        assert_eq!((from, offset), (id, expected));
        expected += bytes.len() as u64;
        for byte in bytes {
            match byte {
                b'\n' => {
                    number += 1;
                    assert_eq!(line, number.to_string().as_bytes());
                    line.clear();
                }
                b'\r' => {}
                _ => line.push(byte),
            }
        }
    }
    eventually("the program ends", || done.exists()).await;
}

#[tokio::test]
async fn a_hub_that_hangs_does_not_stop_the_next_one() {
    let home = Home::new("hangs");
    let (host, mut events) = home.connect().await;
    held(&mut events).await;
    let (open, done) = flood(&home, 1_000_000);
    host.open(open).await.unwrap();
    // It took nothing for so long that the program waits for it.
    sleep(Duration::from_millis(500)).await;
    let (_next, mut events_of_next) = home.connect().await;
    held(&mut events_of_next).await;
    output(&mut events_of_next, "1000000\r\n").await;
    eventually("the program ends", || done.exists()).await;
    assert!(home.host().await.is_some());
    drop((host, events));
}

#[test]
fn what_a_hub_ordered_last_is_there_for_the_next_one() {
    let home = Home::new("last-orders");
    // A process ends with all its tasks, wherever they are.
    let ends = runtime();
    let id = ends.block_on(async {
        let (host, mut events) = home.connect().await;
        held(&mut events).await;
        let id = host.open(shell("exec sleep 60")).await.unwrap();
        host.label(id, "name", Some("mine"));
        host.written().await;
        id
    });
    drop(ends);
    runtime().block_on(async {
        let (_host, mut events) = home.connect().await;
        let all = held(&mut events).await;
        assert_eq!(all[0].id, id);
        assert_eq!(all[0].labels.get("name").map(String::as_str), Some("mine"));
    });
}

#[tokio::test]
async fn ctrl_c_ends_a_flood() {
    let home = Home::new("ctrl-c");
    let (host, mut events) = home.connect().await;
    held(&mut events).await;
    let id = host.open(shell("yes")).await.unwrap();
    output(&mut events, "y\r\ny").await;
    // It does not stand in line behind what the hub has not read.
    sleep(Duration::from_millis(300)).await;
    host.write(id, b"\x03".to_vec());
    let mut left = 0;
    loop {
        match next(&mut events).await {
            HostEvent::Output { bytes, .. } => left += bytes.len(),
            HostEvent::Exited { .. } => break,
            _ => {}
        }
    }
    assert!(left < 4 << 20, "{left} bytes after it");
}

#[tokio::test]
async fn without_a_hub_a_flood_goes_on_and_its_end_is_kept() {
    let home = Home::new("absent");
    let (host, mut events) = home.connect().await;
    held(&mut events).await;
    let (open, done) = flood(&home, 2_000_000);
    host.open(open).await.unwrap();
    output(&mut events, "100\r\n").await;
    drop((host, events));
    eventually("the program ends", || done.exists()).await;
    let (_host, mut events) = home.connect().await;
    let back = held(&mut events).await.remove(0);
    assert!(back.replay.len() <= KEPT + 1 && back.replay.len() > KEPT / 2);
    assert!(back.replay.ends_with(b"1999999\r\n2000000\r\n"));
    assert!(back.offset > back.replay.len() as u64);
}

#[tokio::test]
async fn closing_ends_the_whole_session() {
    let home = Home::new("close");
    let (host, mut events) = home.connect().await;
    held(&mut events).await;
    // A child in a process group of its own, as a shell's background jobs
    // are, and one that does not care for the hang-up; both grandchildren.
    let script = "set -m; (sleep 100 & echo \"pid $!.\"; wait) & \
                  (trap '' HUP; sleep 101 & echo \"pid $!.\"; wait) & wait";
    let id = host.open(shell(script)).await.unwrap();
    let mut printed = String::new();
    while printed.matches('.').count() < 2 {
        printed += &output(&mut events, ".").await;
    }
    let children: Vec<u32> = printed
        .split("pid ")
        .skip(1)
        .map(|rest| rest.split('.').next().unwrap().parse().unwrap())
        .collect();
    assert_eq!(children.len(), 2, "{printed}");
    assert!(children.iter().all(|child| is_alive(*child)));
    host.close(id);
    exited(&mut events, id).await;
    eventually("all of it ends", || {
        !children.iter().any(|child| is_alive(*child))
    })
    .await;
    assert_eq!(
        running(&home.path).await.unwrap().unwrap().terminals,
        [0; 0]
    );
}

#[tokio::test]
async fn the_foreground_is_told_when_it_changes() {
    let home = Home::new("foreground");
    let (host, mut events) = home.connect().await;
    held(&mut events).await;
    let id = host
        .open(shell("set -m; read a; cat; read b"))
        .await
        .unwrap();
    let foreground = async |events: &mut Receiver<HostEvent>| loop {
        if let HostEvent::Foreground { pid, .. } = next(events).await {
            return pid;
        }
    };
    let shell = foreground(&mut events).await;
    host.write(id, b"\n".to_vec());
    let program = foreground(&mut events).await;
    assert_ne!(program, shell);
    // A hub that comes now hears of it at once.
    drop((host, events));
    let (host, mut events) = home.connect().await;
    assert_eq!(foreground(&mut events).await, program);
    // `cat` ends with its input.
    host.write(id, b"\x04".to_vec());
    assert_eq!(foreground(&mut events).await, shell);
}

#[tokio::test]
async fn a_program_in_a_terminal_reports_to_the_hub() {
    let home = Home::new("report");
    let (host, mut events) = home.connect().await;
    held(&mut events).await;
    let id = host
        .open(shell("echo \"<$MPHANT_TERMINAL_SOCKET>\"; sleep 100"))
        .await
        .unwrap();
    let printed = output(&mut events, ">").await;
    let socket = printed.split(['<', '>']).nth(1).unwrap().to_owned();
    let reported = tokio::task::spawn_blocking(move || {
        report(Path::new(&socket), id, "transcript", "/a/b.jsonl").unwrap();
        report(Path::new(&socket), 99, "transcript", "x")
            .unwrap_err()
            .to_string()
    });
    assert_eq!(reported.await.unwrap(), "there is no terminal 99");
    let expected = HostEvent::Labelled {
        id,
        key: "transcript".into(),
        value: "/a/b.jsonl".into(),
    };
    while next(&mut events).await != expected {}
    // A later hub finds it as a label.
    let (_host, mut events) = home.connect().await;
    assert_eq!(
        held(&mut events).await[0].labels["transcript"],
        "/a/b.jsonl"
    );
}

#[tokio::test]
async fn two_hubs_at_once_start_one_host() {
    let mut home = Home::new("two");
    home.idle = 300;
    let (one, two) = tokio::join!(home.connect(), home.connect());
    // The later one has it, the other one knows.
    let mut lost = 0;
    let (mut hosts, mut heard) = (Vec::new(), Vec::new());
    for (host, mut events) in [one, two] {
        held(&mut events).await;
        match timeout(Duration::from_millis(300), events.recv()).await {
            Ok(event) => {
                assert_eq!(event, Some(HostEvent::Gone));
                lost += 1;
            }
            Err(_) => {
                hosts.push(host);
                heard.push(events);
            }
        }
    }
    assert_eq!(lost, 1);
    let id = hosts[0].open(shell("true")).await.unwrap();
    exited(&mut heard[0], id).await;

    // With a hub it stays, however little there is to do.
    let pid = home.host().await.unwrap();
    sleep(Duration::from_millis(800)).await;
    assert_eq!(home.host().await, Some(pid));
    // Then it ends by itself, and cleans up.
    drop((hosts, heard));
    eventually("the host ends", || !is_alive(pid)).await;
    assert!(!home.path.join("terminals/host.sock").exists());
}

#[tokio::test]
async fn a_long_home_has_a_short_socket() {
    let mut home = Home::new("long");
    let parent = home.path.clone();
    home.path = parent.join("x".repeat(120));
    let (host, mut events) = home.connect().await;
    held(&mut events).await;
    let id = host
        .open(shell("echo \"<$MPHANT_TERMINAL_SOCKET>\""))
        .await
        .unwrap();
    let printed = output(&mut events, ">").await;
    let socket = printed.split(['<', '>']).nth(1).unwrap().to_owned();
    assert!(socket.starts_with("/tmp/mphant-"), "{socket}");
    let folder = fs::metadata(Path::new(&socket).parent().unwrap()).unwrap();
    assert_eq!(folder.permissions().mode() & 0o777, 0o700);
    exited(&mut events, id).await;
    drop((host, events, home));
    assert!(!Path::new(&socket).exists());
    fs::remove_dir_all(parent).unwrap();
    // Unless another host of this user is there.
    let _ = fs::remove_dir("/tmp/mphant-".to_owned() + &user().to_string());
}

fn user() -> u32 {
    // SAFETY: always succeeds and touches nothing.
    unsafe { libc::getuid() }
}

#[tokio::test]
async fn a_host_that_does_not_start_says_why() {
    let home = Home::new("broken");
    let start = ["/bin/sh", "-c", "echo no luck >&2; exit 3"].map(OsString::from);
    let Err(error) = Host::connect(&home.path, &start).await else {
        panic!("connected to nothing");
    };
    let error = format!("{error:#}");
    assert!(error.contains("no luck") && error.contains('3'), "{error}");
}

#[tokio::test]
async fn a_host_of_another_version_is_reported_and_can_be_stopped() {
    let home = Home::new("version");
    let place = Place::prepare(&home.path).unwrap();
    let lock = place.lock().unwrap().unwrap();
    let listener = UnixListener::bind(&place.socket).unwrap();
    let socket = place.socket.clone();
    let other = tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut greeting = [0; GREETING];
            stream.read_exact(&mut greeting).await.unwrap();
            let mut welcome = wire::welcome();
            welcome[8..12].copy_from_slice(&7_u32.to_be_bytes());
            stream.write_all(&welcome).await.unwrap();
            if wire::read_greeting(&greeting) == Some(Role::Stop) {
                fs::remove_file(&socket).unwrap();
                drop(lock);
                return;
            }
        }
    });
    let expected = Incompatible {
        host: 7,
        hub: wire::VERSION,
        pid: std::process::id(),
    };
    let connected = Host::connect(&home.path, &home.start()).await;
    let error = connected.err().unwrap();
    assert_eq!(error.downcast_ref(), Some(&expected));
    let error = running(&home.path).await.unwrap_err();
    assert_eq!(error.downcast_ref(), Some(&expected));
    stop(&home.path).await.unwrap();
    other.await.unwrap();
    assert_eq!(running(&home.path).await.unwrap(), None::<Running>);
}

#[tokio::test]
async fn a_long_paste_arrives_whole() {
    let home = Home::new("paste");
    let (host, mut events) = home.connect().await;
    held(&mut events).await;
    let script = "stty raw -echo; echo ready; head -c 1000000 | cksum; sleep 100";
    let id = host.open(shell(script)).await.unwrap();
    output(&mut events, "ready").await;
    let text: Vec<u8> = (0..1_000_000_u32).map(|n| b'a' + (n % 23) as u8).collect();
    let file = home.path.join("text");
    fs::write(&file, &text).unwrap();
    let sum = Command::new("cksum")
        .stdin(fs::File::open(&file).unwrap())
        .output()
        .unwrap();
    host.write(id, text);
    output(&mut events, String::from_utf8(sum.stdout).unwrap().trim()).await;
}

#[test]
fn a_checkpoint_stands_for_what_was_before_it() {
    let mut kept = Kept::default();
    kept.record(b"one two");
    assert_eq!(kept.replay(), b"one two");
    assert_eq!(kept.take_fresh(), 7);
    kept.checkpoint(4, b"[1]".to_vec());
    assert_eq!(kept.replay(), b"[1]two");
    kept.record(b" three");
    assert_eq!(kept.replay(), b"[1]two three");
    assert_eq!(kept.take_fresh(), 6);

    // Neither an older one, nor one of the future, nor one too long.
    kept.checkpoint(3, b"[0]".to_vec());
    kept.checkpoint(99, b"[9]".to_vec());
    kept.checkpoint(8, vec![0; LONGEST_STATE + 1]);
    assert_eq!(kept.replay(), b"[1]two three");
    kept.checkpoint(13, b"[2]".to_vec());
    assert_eq!(kept.replay(), b"[2]");
}

#[test]
fn too_much_output_loses_its_beginning() {
    let mut kept = Kept::default();
    kept.record(b"start");
    kept.checkpoint(5, b"[state]".to_vec());
    for line in 0..1_000_000 {
        kept.record(format!("line {line}\r\n").as_bytes());
    }
    let replay = kept.replay();
    assert!(replay.len() <= KEPT + 1);
    assert!(replay.len() > KEPT - 100);
    assert!(replay.starts_with(b"[state]\x18line "));
    assert!(replay.ends_with(b"line 999999\r\n"));
    assert_eq!(kept.take_fresh(), replay.len() - 8);

    // The hub saw it all, and says what it came to.
    kept.checkpoint(kept.end - 13, b"[later]".to_vec());
    assert_eq!(kept.replay(), b"[later]line 999999\r\n");
}
