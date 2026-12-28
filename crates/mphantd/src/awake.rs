//! Keeping this computer awake while that is of use ([`AwakeWhen`]), by the
//! system's own programs. Each keeps it awake for as long as a command of ours
//! runs, and that ends with the hub, however the hub ends. The screen may go
//! dark, and none of them asks for a password or a permission:
//! `systemd-inhibit` would for `sleep`, as a hub that is a service belongs to no
//! session, but not for `idle`. The desktops do not heed that one, so theirs
//! come first.

use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result, bail};
use mphant_protocol::diagnostics::TroubleKind;
use mphant_protocol::{Awake, AwakeNow, AwakeWhen, Session, SessionStatus};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, ChildStderr, ChildStdout, Command};
use tokio::sync::watch;
use tokio::time::{Instant, sleep, timeout};

use crate::diagnostics::Troubles;
use crate::{start, store};

/// How long an agent that waits for an answer keeps a computer on battery
/// awake.
const WAITS_ON_BATTERY: Duration = Duration::from_secs(30 * 60);
/// How often it looks where the power comes from, and for a better program.
const LOOK: Duration = Duration::from_secs(60);
/// How long a program may take to answer.
const ANSWER: Duration = Duration::from_secs(10);
/// How long a program may take to end once what it runs has.
const ENDS: Duration = Duration::from_secs(2);
/// Says that the computer is kept awake and by which process, and ends when that
/// is told to, or within seconds of the process `$1`.
const WHILE_THE_HUB_RUNS: &str = r#"trap 'kill "$s" 2>/dev/null; exit 0' TERM
echo "held $$"
while kill -0 "$1" 2>/dev/null; do sleep 3 & s=$!; wait "$s"; done"#;

const MAC: &[&[&str]] = &[&["caffeinate", "-i"]];
const LINUX: &[&[&str]] = &[
    &[
        "gnome-session-inhibit",
        "--app-id",
        "dev.miniphant.Miniphant",
        "--reason",
        "An agent works or waits for you",
        "--inhibit",
        "suspend",
    ],
    &["kde-inhibit", "--power"],
    &[
        "systemd-inhibit",
        "--what=idle",
        "--who=Miniphant",
        "--why=An agent works or waits for you",
    ],
];

/// What the hub keeps of it in its home.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Saved {
    when: AwakeWhen,
}

fn path(home: &Path) -> PathBuf {
    home.join("awake.json")
}

/// What the user chose.
pub fn read(home: &Path) -> Result<AwakeWhen> {
    let path = path(home);
    let text = match fs::read(&path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(AwakeWhen::default()),
        text => text.with_context(|| format!("cannot read {}", path.display()))?,
    };
    let saved: Saved =
        serde_json::from_slice(&text).with_context(|| format!("cannot read {}", path.display()))?;
    Ok(saved.when)
}

/// Keeps what the user chose. A hub that runs follows it.
pub fn choose(home: &Path, when: AwakeWhen) -> Result<()> {
    if when == AwakeWhen::Unknown {
        bail!("this hub does not know that choice");
    }
    store::write_private(&path(home), &serde_json::to_vec(&Saved { when })?)
}

pub(crate) fn modified(home: &Path) -> Option<SystemTime> {
    fs::metadata(path(home)).and_then(|m| m.modified()).ok()
}

/// How this system is kept awake.
pub(crate) struct Ways {
    /// Programs that take a command and keep it awake while that runs, the best
    /// first.
    programs: Vec<Vec<OsString>>,
    power: Power,
    look: Duration,
    waits: Duration,
}

/// Where this system says whether it is plugged in.
enum Power {
    /// `pmset`, or what stands in for it.
    Pmset(OsString),
    /// The folder with what gives power.
    Supplies(PathBuf),
}

impl Ways {
    pub fn of_this_system() -> Self {
        let (programs, power) = if cfg!(target_os = "macos") {
            (MAC, Power::Pmset("pmset".into()))
        } else {
            (LINUX, Power::Supplies("/sys/class/power_supply".into()))
        };
        let program = |parts: &&[&str]| parts.iter().map(OsString::from).collect();
        Self {
            programs: programs.iter().map(program).collect(),
            power,
            look: LOOK,
            waits: WAITS_ON_BATTERY,
        }
    }
}

impl Power {
    /// A computer that does not say is plugged in: it has no battery.
    async fn is_plugged_in(&self) -> bool {
        match self {
            Self::Pmset(program) => {
                let mut command = Command::new(program);
                command
                    .args(["-g", "batt"])
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null())
                    .kill_on_drop(true);
                match timeout(ANSWER, start::output(&mut command)).await {
                    Ok(Ok(said)) => {
                        !String::from_utf8_lossy(&said.stdout).contains("'Battery Power'")
                    }
                    _ => true,
                }
            }
            Self::Supplies(folder) => {
                let supplies = fs::read_dir(folder).into_iter().flatten().flatten();
                let mut discharges = false;
                for supply in supplies {
                    let says = |name| {
                        let said = fs::read_to_string(supply.path().join(name));
                        said.unwrap_or_default().trim().to_owned()
                    };
                    // The battery of a mouse, say.
                    if says("scope") == "Device" {
                        continue;
                    }
                    if says("online") == "1" {
                        return true;
                    }
                    discharges |= says("type") == "Battery" && says("status") == "Discharging";
                }
                !discharges
            }
        }
    }
}

/// What the agents do, all in all.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Agents {
    #[default]
    Rest,
    Wait,
    Work,
}

impl Agents {
    /// A shell does not count: a server that runs in one never rests.
    pub fn of(sessions: &[Session]) -> Self {
        let agents = sessions.iter().filter(|session| session.agent.is_some());
        let mut all = Self::Rest;
        for agent in agents {
            match agent.status {
                SessionStatus::Working => return Self::Work,
                SessionStatus::Blocked => all = Self::Wait,
                _ => {}
            }
        }
        all
    }
}

/// `too_long`: an agent has waited on battery for long enough.
fn decide(when: AwakeWhen, agents: Agents, plugged_in: bool, too_long: bool) -> AwakeNow {
    match (when, agents) {
        (AwakeWhen::Never | AwakeWhen::Unknown, _) => AwakeNow::Free,
        (AwakeWhen::PluggedIn, _) if plugged_in => AwakeNow::PluggedIn,
        (_, Agents::Work) => AwakeNow::Works,
        (_, Agents::Wait) if too_long => AwakeNow::WaitedLong,
        (_, Agents::Wait) => AwakeNow::Waits,
        (_, Agents::Rest) => AwakeNow::Free,
    }
}

/// What is done, and what the agents did when it was decided.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Settled {
    pub awake: Awake,
    pub agents: Agents,
}

/// A program that keeps the computer awake.
struct Held {
    child: Child,
    /// What it runs, until that was told to end. Some have it in a process group
    /// of its own, and it would go on without them.
    runs: Option<libc::pid_t>,
    /// Its place among [`Ways::programs`].
    place: usize,
    /// It could not say anything any more, and might end over it.
    _says: (BufReader<ChildStdout>, BufReader<ChildStderr>),
}

impl Held {
    /// The first of `programs` that does it.
    async fn by(programs: &[Vec<OsString>]) -> Result<Self> {
        let mut why = Vec::new();
        for (place, program) in programs.iter().enumerate() {
            match Self::by_one(program, place).await {
                Ok(held) => return Ok(held),
                Err(e) => why.push(format!("{}: {e:#}", program[0].to_string_lossy())),
            }
        }
        bail!("{}", why.join("; "))
    }

    async fn by_one(program: &[OsString], place: usize) -> Result<Self> {
        let mut command = Command::new(&program[0]);
        command
            .args(&program[1..])
            .args(["/bin/sh", "-c", WHILE_THE_HUB_RUNS, "sh"])
            .arg(std::process::id().to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // It is ended with all in it.
            .process_group(0);
        let mut child = start::spawn(&mut command).await?;
        let mut out = BufReader::new(child.stdout.take().context("it has no output")?);
        let mut err = BufReader::new(child.stderr.take().context("it has no output")?);
        let mut said = String::new();
        let answered = timeout(ANSWER, out.read_line(&mut said)).await;
        // KDE's runs the command also when it was refused, and says so before.
        let mut complaint = String::new();
        let _ = timeout(Duration::from_millis(200), err.read_line(&mut complaint)).await;
        let runs = said.trim().strip_prefix("held ");
        let runs = runs.and_then(|pid| pid.parse().ok()).filter(|pid| *pid > 1);
        let is_held = matches!(answered, Ok(Ok(_)))
            && runs.is_some()
            && !complaint.contains("Inhibit failed");
        let held = Self {
            child,
            runs,
            place,
            _says: (out, err),
        };
        if is_held {
            return Ok(held);
        }
        held.end().await;
        match complaint.trim() {
            "" => bail!("it did not say that it does"),
            complaint => bail!("{complaint}"),
        }
    }

    async fn ended(&mut self) -> std::io::Result<ExitStatus> {
        self.child.wait().await
    }

    async fn end(mut self) {
        self.let_go();
        if timeout(ENDS, self.child.wait()).await.is_err() {
            self.kill();
            let _ = self.child.wait().await;
        }
    }

    /// Ends what it runs, for which alone it keeps the computer awake.
    fn let_go(&mut self) {
        if let Some(pid) = self.runs.take() {
            // SAFETY: it only sends a signal.
            unsafe { libc::kill(pid, libc::SIGTERM) };
        }
    }

    fn kill(&self) {
        // None once it was waited for: the number may be another's then.
        if let Some(pid) = self.child.id() {
            // SAFETY: it only sends a signal, to the group the child leads.
            unsafe { libc::kill(-(pid as libc::pid_t), libc::SIGKILL) };
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.let_go();
        self.kill();
    }
}

/// Keeps the computer awake for `sessions` as `when` has it, and says in `now`
/// what it does.
pub(crate) async fn keep(
    ways: Ways,
    mut sessions: watch::Receiver<Arc<[Session]>>,
    mut when: watch::Receiver<AwakeWhen>,
    now: watch::Sender<Settled>,
    troubles: Arc<Troubles>,
) {
    let mut held: Option<Held> = None;
    let mut waits_since = None;
    let mut has_said = false;
    loop {
        let choice = *when.borrow_and_update();
        let agents = Agents::of(&sessions.borrow_and_update());
        let asks_for_power =
            choice == AwakeWhen::PluggedIn || choice == AwakeWhen::Agents && agents == Agents::Wait;
        let plugged_in = !asks_for_power || ways.power.is_plugged_in().await;
        let waits = agents == Agents::Wait && !plugged_in;
        waits_since = waits.then(|| waits_since.unwrap_or_else(Instant::now));
        let too_long = waits_since.is_some_and(|since| since.elapsed() >= ways.waits);

        let mut does = decide(choice, agents, plugged_in, too_long);
        let mut may_do_better = false;
        if matches!(does, AwakeNow::Free | AwakeNow::WaitedLong) {
            if let Some(held) = held.take() {
                held.end().await;
            }
        } else {
            // The desktop may have come up since, with a program of its own.
            let better = held.as_ref().map_or(ways.programs.len(), |held| held.place);
            if better > 0 {
                match Held::by(&ways.programs[..better]).await {
                    Ok(new) => {
                        if let Some(before) = held.replace(new) {
                            before.end().await;
                        }
                    }
                    Err(e) if held.is_none() && !has_said => {
                        has_said = true;
                        eprintln!("mphd: cannot keep this computer awake: {e:#}");
                        let what = format!("cannot keep this computer awake: {e:#}");
                        troubles.note(TroubleKind::Awake, None, what);
                    }
                    Err(_) => {}
                }
            }
            match &held {
                Some(held) => may_do_better = held.place > 0,
                None => {
                    may_do_better = true;
                    does = AwakeNow::Unable;
                }
            }
        }
        let awake = Awake {
            when: choice,
            now: does,
        };
        now.send_replace(Settled { awake, agents });

        let ended = async {
            match &mut held {
                Some(held) => held.ended().await.is_ok(),
                None => std::future::pending().await,
            }
        };
        let is_over = tokio::select! {
            changed = sessions.changed() => {
                if changed.is_err() {
                    return;
                }
                false
            }
            changed = when.changed() => {
                if changed.is_err() {
                    return;
                }
                false
            }
            () = sleep(ways.look), if asks_for_power || may_do_better => false,
            _ = ended => true,
        };
        if is_over {
            held = None;
            // Not again and again when somebody ends it.
            sleep(ways.look.min(Duration::from_secs(5))).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::program;

    /// Keeps something awake while a command runs, and notes its process in
    /// `on`; `pmset` says what stands in `power`.
    const INHIBITS: &str = "#!/bin/sh\necho $$ >>\"${0%/*}/on\"\n\"$@\"\n";
    const REFUSES: &str = "#!/bin/sh\necho 'Failed to inhibit: Access denied' >&2\nexit 1\n";
    /// As KDE's does.
    const ONLY_COMPLAINS: &str = "#!/bin/sh\necho 'Inhibit failed no such service' >&2\n\"$@\"\n";
    const PMSET: &str = "#!/bin/sh\ncat \"${0%/*}/power\"\n";

    struct Computer {
        folder: PathBuf,
        sessions: watch::Sender<Arc<[Session]>>,
        when: watch::Sender<AwakeWhen>,
        now: watch::Receiver<Settled>,
        troubles: Arc<Troubles>,
        keeps: tokio::task::JoinHandle<()>,
    }

    impl Drop for Computer {
        fn drop(&mut self) {
            self.keeps.abort();
            let _ = fs::remove_dir_all(&self.folder);
        }
    }

    impl Computer {
        fn new(test: &str, programs: &[&str]) -> Self {
            let folder =
                std::env::temp_dir().join(format!("mphantd-awake-{test}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("power"), "Now drawing from 'AC Power'\n").unwrap();
            program::write(&folder.join("pmset"), PMSET);
            let mut taken = Vec::new();
            for (n, script) in programs.iter().enumerate() {
                let path = folder.join(format!("inhibits{n}"));
                program::write(&path, script);
                taken.push(vec![path.into_os_string()]);
            }
            let ways = Ways {
                programs: taken,
                power: Power::Pmset(folder.join("pmset").into_os_string()),
                look: Duration::from_millis(50),
                waits: Duration::from_millis(1500),
            };
            let sessions = watch::Sender::new(Arc::default());
            let when = watch::Sender::new(AwakeWhen::default());
            let (says, now) = watch::channel(Settled::default());
            let troubles = Arc::<Troubles>::default();
            let keeps = tokio::spawn(keep(
                ways,
                sessions.subscribe(),
                when.subscribe(),
                says,
                troubles.clone(),
            ));
            Self {
                folder,
                sessions,
                when,
                now,
                troubles,
                keeps,
            }
        }

        fn does(&self, all: &[(Option<&str>, SessionStatus)]) {
            let session = |(agent, status): &(Option<&str>, SessionStatus)| -> Session {
                let session = serde_json::json!({
                    "id": "1", "name": "proj", "agent": agent, "status": status,
                });
                serde_json::from_value(session).unwrap()
            };
            self.sessions
                .send_replace(all.iter().map(session).collect());
        }

        fn unplug(&self) {
            fs::write(
                self.folder.join("power"),
                "Now drawing from 'Battery Power'\n",
            )
            .unwrap();
        }

        async fn says(&mut self, wanted: AwakeNow) {
            let says = self.now.wait_for(|now| now.awake.now == wanted);
            let said = timeout(Duration::from_secs(20), says).await.is_ok();
            assert!(said, "{wanted:?}, and not {:?}", *self.now.borrow());
            let is_held = !matches!(
                wanted,
                AwakeNow::Free | AwakeNow::WaitedLong | AwakeNow::Unable
            );
            // One takes over from another before that ends.
            self.runs(usize::from(is_held)).await;
        }

        async fn runs(&self, programs: usize) {
            let so_many = async {
                while self.running() != programs {
                    sleep(Duration::from_millis(20)).await;
                }
            };
            let is_so = timeout(Duration::from_secs(20), so_many).await.is_ok();
            assert!(is_so, "{} run, not {programs}", self.running());
        }

        /// How many of the programs run.
        fn running(&self) -> usize {
            let on = fs::read_to_string(self.folder.join("on")).unwrap_or_default();
            let pids = on.lines().map(|pid| pid.parse().unwrap());
            // SAFETY: no signal is sent.
            pids.filter(|pid| unsafe { libc::kill(*pid, 0) } == 0)
                .count()
        }
    }

    const CLAUDE: Option<&str> = Some("claude");

    #[tokio::test(flavor = "multi_thread")]
    async fn it_is_awake_while_an_agent_works_or_waits() {
        let mut mac = Computer::new("works", &[INHIBITS]);
        // A server in a shell never rests.
        mac.does(&[
            (None, SessionStatus::Working),
            (CLAUDE, SessionStatus::Idle),
        ]);
        mac.says(AwakeNow::Free).await;
        mac.does(&[
            (CLAUDE, SessionStatus::Working),
            (CLAUDE, SessionStatus::Blocked),
        ]);
        mac.says(AwakeNow::Works).await;
        mac.does(&[
            (CLAUDE, SessionStatus::Done),
            (CLAUDE, SessionStatus::Blocked),
        ]);
        mac.says(AwakeNow::Waits).await;
        mac.does(&[(CLAUDE, SessionStatus::Done), (CLAUDE, SessionStatus::Idle)]);
        mac.says(AwakeNow::Free).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn on_battery_an_agent_that_waits_keeps_it_awake_for_a_while() {
        let mut mac = Computer::new("battery", &[INHIBITS]);
        mac.does(&[(CLAUDE, SessionStatus::Blocked)]);
        mac.says(AwakeNow::Waits).await;
        // Plugged in it may take as long as it likes.
        sleep(Duration::from_secs(2)).await;
        mac.says(AwakeNow::Waits).await;
        mac.unplug();
        mac.says(AwakeNow::WaitedLong).await;
        mac.does(&[(CLAUDE, SessionStatus::Working)]);
        mac.says(AwakeNow::Works).await;
        sleep(Duration::from_secs(2)).await;
        mac.says(AwakeNow::Works).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn it_follows_the_choice_and_the_power() {
        let mut mac = Computer::new("choice", &[INHIBITS]);
        mac.when.send_replace(AwakeWhen::PluggedIn);
        mac.says(AwakeNow::PluggedIn).await;
        mac.unplug();
        mac.says(AwakeNow::Free).await;
        mac.does(&[(CLAUDE, SessionStatus::Working)]);
        mac.says(AwakeNow::Works).await;
        mac.when.send_replace(AwakeWhen::Never);
        mac.says(AwakeNow::Free).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_next_program_does_it_where_one_does_not() {
        let mut desk = Computer::new("next", &[REFUSES, ONLY_COMPLAINS, INHIBITS]);
        desk.does(&[(CLAUDE, SessionStatus::Working)]);
        desk.says(AwakeNow::Works).await;
        // The desktop is there now, and its own is the better one.
        program::write(&desk.folder.join("inhibits0"), INHIBITS);
        let took_over = async {
            let on = desk.folder.join("on");
            while fs::read_to_string(&on).unwrap().lines().count() < 2 {
                sleep(Duration::from_millis(20)).await;
            }
        };
        let is_so = timeout(Duration::from_secs(20), took_over).await.is_ok();
        assert!(is_so, "the better one was not taken");
        desk.says(AwakeNow::Works).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_computer_without_such_a_program_says_so_once() {
        let mut server = Computer::new("without", &[REFUSES]);
        for _ in 0..2 {
            server.does(&[(CLAUDE, SessionStatus::Working)]);
            server.says(AwakeNow::Unable).await;
            sleep(Duration::from_millis(500)).await;
            server.does(&[]);
            server.says(AwakeNow::Free).await;
        }
        let said = server.troubles.latest();
        assert_eq!((said.len(), said[0].times), (1, 1), "{said:?}");
        assert!(said[0].what.contains("Access denied"), "{said:?}");
    }

    /// Each has what it runs in a process group of its own, as some do.
    #[tokio::test(flavor = "multi_thread")]
    async fn nothing_stays_once_it_is_let_go() {
        let folder =
            std::env::temp_dir().join(format!("mphantd-awake-stays-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let groups = || -> Vec<libc::pid_t> {
            let on = fs::read_to_string(folder.join("on")).unwrap_or_default();
            on.lines().map(|pid| pid.parse().unwrap()).collect()
        };
        // SAFETY: no signal is sent.
        let left = || {
            let runs = |group: &libc::pid_t| unsafe { libc::kill(-group, 0) } == 0;
            groups().into_iter().filter(runs).count()
        };
        let until_left = async |wanted| {
            let is_so = async {
                while left() != wanted {
                    sleep(Duration::from_millis(10)).await;
                }
            };
            timeout(Duration::from_secs(20), is_so).await.is_ok()
        };
        const APART: &str = "#!/bin/bash\nset -m\n\
            while [ \"$1\" != /bin/sh ]; do shift; done\n\
            \"$@\" &\necho $! >>\"${0%/*}/on\"\nwait\n";
        let programs: Vec<_> = MAC.iter().chain(LINUX).collect();
        for program in &programs {
            let path = folder.join(program[0]);
            program::write(&path, APART);
            let options = program[1..].iter().map(OsString::from);
            let stands_in: Vec<OsString> = [path.into()].into_iter().chain(options).collect();
            for round in 0..4 {
                let held = Held::by_one(&stands_in, 0).await.unwrap();
                let is_there = until_left(1).await;
                assert!(is_there, "{}: {} run", program[0], left());
                // As it is let go, and as the hub drops it.
                if round % 2 == 0 {
                    held.end().await;
                } else {
                    drop(held);
                }
                let is_so = until_left(0).await;
                assert!(is_so, "{}: {} stay", program[0], left());
            }
        }
        assert_eq!(groups().len(), 4 * programs.len());
        fs::remove_dir_all(&folder).unwrap();
    }

    #[tokio::test]
    async fn linux_tells_a_battery_that_empties_from_all_else() {
        let folder =
            std::env::temp_dir().join(format!("mphantd-awake-supplies-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let power = Power::Supplies(folder.clone());
        assert!(power.is_plugged_in().await, "a desktop");
        let put = |supply: &str, all: &[(&str, &str)]| {
            fs::create_dir_all(folder.join(supply)).unwrap();
            for (name, value) in all {
                fs::write(folder.join(supply).join(name), format!("{value}\n")).unwrap();
            }
        };
        let empties = [("type", "Battery"), ("status", "Discharging")];
        put("mouse", &empties);
        put("mouse", &[("scope", "Device")]);
        assert!(power.is_plugged_in().await, "a mouse");
        put("BAT0", &empties);
        put("AC", &[("type", "Mains"), ("online", "0")]);
        assert!(!power.is_plugged_in().await);
        put("AC", &[("online", "1")]);
        assert!(power.is_plugged_in().await);
        fs::remove_dir_all(&folder).unwrap();
    }
}
