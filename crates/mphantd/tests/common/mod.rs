//! What the hub tests share: a hub of their own, run as the program it is,
//! whose terminals, shell and coding agent are nobody else's.
#![allow(dead_code)]

#[path = "../../../mphant-client/tests/common/program.rs"]
pub mod program;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use mphant_protocol::login::{Login, Reach};
use mphant_protocol::{DeviceKind, hex};
use mphantd::devices;

/// For what a machine busy with other work may take long over. A wait ends
/// as soon as what it waits for is seen, so only a failure waits this out.
pub const WAIT: Duration = Duration::from_secs(30);

/// The hub's private directory, with the home folder of its user in it.
/// Both, and the programs in its terminals, are gone when the test ends.
pub struct Home(pub PathBuf);

impl Home {
    pub fn new(test: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("mphantd-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        // Beside it, not in it: nobody reads in the hub's own folder.
        let user = beside(&dir);
        let _ = fs::remove_dir_all(&user);
        fs::create_dir_all(&dir).unwrap();
        fs::create_dir_all(user.join("bin")).unwrap();
        fs::write(
            user.join(".bash_profile"),
            "PATH=\"$HOME/bin:$PATH\"\nPS1='$ '\nexport BASH_SILENCE_DEPRECATION_WARNING=1\n",
        )
        .unwrap();
        let claude = user.join("bin/claude");
        program::write(&claude, include_str!("claude.sh"));
        // A Mac looks into each new program at its first start, one after the
        // other, which can take longer than the hub waits for an answer.
        if cfg!(target_os = "macos") {
            let first = Command::new(&claude).arg("--version").output().unwrap();
            assert!(first.status.success());
        }
        // The computer of whoever runs the tests may sleep.
        fs::write(dir.join("awake.json"), r#"{"when":"never"}"#).unwrap();
        Self(dir.canonicalize().unwrap())
    }

    pub fn user(&self) -> PathBuf {
        beside(&self.0)
    }

    /// A folder for a session to work in.
    pub fn project(&self) -> PathBuf {
        let folder = self.user().join("proj");
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// `mphd` for this home, with nothing of the environment of whoever
    /// runs the tests.
    pub fn mphd(&self) -> Command {
        self.run(Path::new(env!("CARGO_BIN_EXE_mphd")))
    }

    /// The same with another program, such as the `mphd` of another version.
    pub fn run(&self, program: &Path) -> Command {
        let mut command = Command::new(program);
        command
            .env_clear()
            .env("MPHANT_HOME", &self.0)
            .env("HOME", self.user())
            .env("SHELL", "/bin/bash")
            .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
            .env("LANG", "en_US.UTF-8")
            .stdin(Stdio::null());
        if let Some(dir) = std::env::var_os("TMPDIR") {
            command.env("TMPDIR", dir);
        }
        command
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let stopped = self.mphd().args(["terminals", "stop", "--yes"]).output();
        if let Ok(output) = stopped
            && !output.status.success()
        {
            eprintln!("{}", String::from_utf8_lossy(&output.stderr));
        }
        if std::thread::panicking()
            && let Ok(log) = fs::read_to_string(self.0.join("hub.log"))
        {
            eprintln!("--- the hub's log\n{log}");
        }
        let _ = fs::remove_dir_all(&self.0);
        let _ = fs::remove_dir_all(self.user());
    }
}

fn beside(home: &Path) -> PathBuf {
    home.with_extension("user")
}

/// A running hub. Dropped, it is killed, as by a crash; its terminals go on.
pub struct Hub {
    child: Child,
    pub addr: String,
}

impl Hub {
    pub async fn start(home: &Home) -> Self {
        Self::listen(home, "127.0.0.1:0").await
    }

    pub async fn listen(home: &Home, addr: &str) -> Self {
        Self::run(home, home.mphd().env("MPHANT_LISTEN", addr)).await
    }

    /// One that others with the same `port` on this machine see as nearby.
    pub async fn nearby(home: &Home, port: u16) -> Self {
        Self::nearby_at(home, home.mphd(), "127.0.0.1:0", port).await
    }

    /// The same of `mphd`, which may be of another version, at `addr`.
    pub async fn nearby_at(home: &Home, mut mphd: Command, addr: &str, port: u16) -> Self {
        // The hubs of other tests would all begin with the same one, and take it
        // while this one is started again.
        let kept = home.0.join("peer-port");
        if !kept.exists() {
            let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            fs::write(kept, free.local_addr().unwrap().port().to_string()).unwrap();
        }
        mphd.env("MPHANT_LISTEN", addr)
            .env("MPHANT_NEARBY_PORT", port.to_string());
        Self::run(home, &mut mphd).await
    }

    pub async fn run(home: &Home, mphd: &mut Command) -> Self {
        let told = home.0.join("listen");
        let _ = fs::remove_file(&told);
        let log = fs::File::options()
            .create(true)
            .append(true)
            .open(home.0.join("hub.log"))
            .unwrap();
        let child = mphd.stdout(Stdio::null()).stderr(log).spawn().unwrap();
        let mut hub = Self {
            child,
            addr: String::new(),
        };
        let deadline = tokio::time::Instant::now() + WAIT;
        while hub.addr.is_empty() {
            assert!(tokio::time::Instant::now() < deadline, "the hub never came");
            assert!(hub.child.try_wait().unwrap().is_none(), "the hub ended");
            tokio::time::sleep(Duration::from_millis(10)).await;
            hub.addr = fs::read_to_string(&told).unwrap_or_default();
        }
        hub
    }
}

impl Hub {
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Ends it as an update or a restart of the machine does.
    pub fn stop(mut self) {
        // SAFETY: the child is this test's and not yet waited for.
        unsafe { libc::kill(self.child.id() as libc::pid_t, libc::SIGTERM) };
        self.child.wait().unwrap();
    }
}

impl Drop for Hub {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A login on this machine, at the hub of this home that runs.
pub fn pair(home: &Path, name: &str, control: bool) -> Login {
    let secret = devices::join(home, name, DeviceKind::Phone, control).unwrap();
    let login = Login {
        reach: Reach::Local("127.0.0.1:0".parse().unwrap()),
        fingerprint: mphantd::fingerprint(home).unwrap(),
        secret: hex::decode(&secret).unwrap().try_into().unwrap(),
    };
    match fs::read_to_string(home.join("listen")) {
        Ok(addr) => at(&addr, login),
        Err(_) => login,
    }
}

/// The login at another address.
pub fn at(addr: &str, login: Login) -> Login {
    Login {
        reach: Reach::Local(addr.parse().unwrap()),
        ..login
    }
}
