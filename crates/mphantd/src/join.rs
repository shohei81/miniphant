//! `mphd join`: what a phone runs over SSH the first time it comes to this
//! machine. Makes sure the hub runs, gives the device a login and prints it as
//! one line of JSON. Whoever may run it has the machine already, so it gives
//! away nothing they could not take.

use std::fs;
use std::io::Read;
use std::net::{SocketAddr, TcpListener};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use mphant_client::{Connection, Error};
use mphant_protocol::login::{Login, Reach};
use mphant_protocol::{DEFAULT_ADDR, DeviceKind, hex};
use serde::Serialize;
use tokio::time::{Instant, sleep, timeout};

use crate::{devices, doctor, fingerprint, listen, store};

/// How long a hub that was started may take until it answers.
const START: Duration = Duration::from_secs(20);
/// How long one that runs may take: it is on this machine.
const ANSWER: Duration = Duration::from_secs(5);

/// What tells of the connection this was run over, and is nothing to the
/// hub's sessions.
const CONNECTION: &[&str] = &[
    "SSH_AUTH_SOCK",
    "SSH_CLIENT",
    "SSH_CONNECTION",
    "SSH_ORIGINAL_COMMAND",
    "SSH_TTY",
];

#[derive(Serialize)]
#[serde(untagged)]
enum Answer {
    Joined {
        /// A `Login`, as text.
        login: String,
        /// Of Miniphant, and of the protocol the hub speaks.
        version: &'static str,
        protocol: u32,
        machine: String,
    },
    Problem {
        problem: String,
    },
}

/// Prints the answer. False when it is a problem.
pub async fn run(args: &[&str], machine: Result<String>) -> bool {
    let answer = match joined(args, machine).await {
        Ok(answer) => answer,
        Err(e) => Answer::Problem {
            problem: format!("{e:#}"),
        },
    };
    println!(
        "{}",
        serde_json::to_string(&answer).expect("an answer is JSON")
    );
    matches!(answer, Answer::Joined { .. })
}

async fn joined(args: &[&str], machine: Result<String>) -> Result<Answer> {
    let (mut name, mut kind, mut control) = (None, DeviceKind::Phone, true);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match *arg {
            "--name" => name = args.next().copied(),
            "--kind" => {
                kind = match args.next().copied() {
                    Some("phone") => DeviceKind::Phone,
                    Some("tablet") => DeviceKind::Tablet,
                    Some("computer") => DeviceKind::Computer,
                    _ => bail!("--kind is phone, tablet or computer"),
                }
            }
            "--read-only" => control = false,
            other => bail!("unknown option `{other}`"),
        }
    }
    let name = name.context("say which device joins with --name")?;
    devices::check_name(name)?;
    let home = store::default_home()?;
    let fingerprint = fingerprint(&home)?;
    let addr = hub(&home, fingerprint).await?;
    let secret = devices::join(&home, name, kind, control)?;
    let login = Login {
        reach: Reach::Local(addr),
        fingerprint,
        secret: hex::decode(&secret)
            .and_then(|secret| secret.try_into().ok())
            .context("the login has no secret")?,
    };
    let hub = Connection::open(&login, None).await.map_err(|e| match e {
        Error::Outdated => anyhow::anyhow!(
            "the hub that runs there is older than the Miniphant installed; restart the hub"
        ),
        e => e.into(),
    })?;
    Ok(Answer::Joined {
        login: login.to_string(),
        version: env!("CARGO_PKG_VERSION"),
        protocol: hub.protocol(),
        machine: machine?,
    })
}

/// Where this home's hub answers, started if it does not run.
pub async fn hub(home: &Path, fingerprint: [u8; 32]) -> Result<SocketAddr> {
    // Of two that ask at once, one starts it.
    let _held = store::lock(&home.join("join.lock"))?;
    match answering(home, fingerprint).await {
        Some(addr) => Ok(addr),
        None => start(home, fingerprint).await,
    }
}

/// Where this home's hub answers on this machine, if it runs. Something else
/// that listens there does not hold its certificate.
async fn answering(home: &Path, fingerprint: [u8; 32]) -> Option<SocketAddr> {
    let addr = listen(&fs::read_to_string(home.join("listen")).ok()?).ok()?;
    // No device has this secret, so the hub says no, and with that that it
    // is there.
    let nobody = Login {
        reach: Reach::Local(addr),
        fingerprint,
        secret: [0; 32],
    };
    let refused = timeout(ANSWER, Connection::open(&nobody, None)).await;
    matches!(refused, Ok(Err(Error::Rejected))).then_some(addr)
}

/// Starts the hub, as the service it is installed as or else by itself, and
/// waits until it answers.
async fn start(home: &Path, fingerprint: [u8; 32]) -> Result<SocketAddr> {
    let mut hub = if doctor::start_service().await {
        None
    } else {
        Some(Launched::new(home)?)
    };
    let deadline = Instant::now() + START;
    loop {
        if let Some(addr) = answering(home, fingerprint).await {
            return Ok(addr);
        }
        if let Some(hub) = &mut hub
            && hub.process.try_wait()?.is_some()
        {
            bail!("the hub ended as it started: {}", hub.last_words());
        }
        if Instant::now() > deadline {
            bail!("the hub was started and does not answer; `mphd doctor` may say why");
        }
        sleep(Duration::from_millis(100)).await;
    }
}

/// A hub started without a service. It goes on after this process and the
/// connection that ran it, until the machine is restarted.
struct Launched {
    process: Child,
    log: PathBuf,
    /// How long the log was before.
    logged: u64,
}

impl Launched {
    fn new(home: &Path) -> Result<Self> {
        let path = home.join("hub.log");
        let log = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(&path)
            .with_context(|| format!("cannot open {}", path.display()))?;
        let logged = log.metadata()?.len();
        let mut hub = Command::new(std::env::current_exe()?);
        hub.env("MPHANT_HOME", home)
            .env("MPHANT_LISTEN", address(home))
            // No folder is kept from being removed.
            .current_dir("/")
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log);
        for name in CONNECTION {
            hub.env_remove(name);
        }
        // SAFETY: setsid may be called between fork and exec.
        unsafe {
            hub.pre_exec(|| match libc::setsid() {
                -1 => Err(std::io::Error::last_os_error()),
                _ => Ok(()),
            });
        }
        Ok(Self {
            process: hub.spawn().context("cannot start the hub")?,
            log: path,
            logged,
        })
    }

    fn last_words(&self) -> String {
        let mut log = String::new();
        let read = fs::File::open(&self.log).and_then(|mut file| {
            use std::io::Seek;
            file.seek(std::io::SeekFrom::Start(self.logged))?;
            file.read_to_string(&mut log)
        });
        log.lines()
            .rev()
            .find(|line| read.is_ok() && !line.trim().is_empty())
            .map_or_else(|| format!("see {}", self.log.display()), str::to_owned)
    }
}

/// Where a hub without a service listens: where it did the last time, so that
/// the logins it gave go on leading to it, else at the usual port, else, as
/// when another user's hub has that one, at any.
fn address(home: &Path) -> String {
    if let Ok(listen) = std::env::var("MPHANT_LISTEN") {
        return listen;
    }
    let last = fs::read_to_string(home.join("listen")).ok();
    let last = last.and_then(|last| Some(listen(&last).ok()?.to_string()));
    last.into_iter()
        .chain([DEFAULT_ADDR.to_owned()])
        .find(|addr| TcpListener::bind(addr).is_ok())
        .unwrap_or_else(|| "127.0.0.1:0".to_owned())
}
