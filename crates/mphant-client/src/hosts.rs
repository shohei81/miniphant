//! Machines a computer reaches through its own `ssh`: with the user's
//! configuration, keys, agent and jump hosts, whatever those are.
//!
//! Nothing is asked for on the way (`BatchMode`). Where a person is needed, for
//! a password or a host key nobody has seen, the app runs a command in a
//! terminal window ([`HostError::NeedsPerson`]): `ssh` itself, asking in its
//! own words. It leaves a connection behind at a socket of ours, which only
//! this user can open, and everything after it goes through that one.
//!
//! The hub is reached with `ssh -W` at its loopback address. Inside is the
//! same pinned session as everywhere.

mod config;

pub use config::{SshHost, ssh_hosts, ssh_hosts_in};

use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::Stdio;
use std::task::{Context, Poll};
use std::time::Duration;

use mphant_protocol::{self as protocol, DeviceKind};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, ReadBuf};
use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command};
use tokio::task::JoinHandle;
use tokio::time::timeout;

use crate::join::{self, JoinError, Joined, Output, Step};
use crate::{Connection, Error};

/// The time joining has: signing in, perhaps through other machines, a login
/// shell's start-up files, and a hub that is started.
const COMMAND: Duration = Duration::from_secs(90);
/// How long `ssh` may take to read the configuration, and the most machines it
/// goes through on the way to another.
const READING: Duration = Duration::from_secs(5);
const MAX_JUMPS: usize = 8;
/// How long `ssh` may take to say why it gave up, once its stream has ended.
const LAST_WORDS: Duration = Duration::from_secs(2);
/// The most read of what a command prints.
const MAX_OUTPUT: u64 = 64 * 1024;
/// How long the connection a person signed in for waits for another use.
const PERSIST: &str = "12h";

const INSTALL: &str = concat!(
    r#"script="$(curl -fsSL https://shohei81.github.io/miniphant/install.sh)" && "#,
    r#"printf "%s\n" "$script" | sh -s -- --no-app"#,
);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostError {
    /// Not the name of a host.
    Invalid,
    /// `ssh` has something to ask: a password, a passphrase, whether a host
    /// key is right. Run `command` in a terminal window, and try again once it
    /// ended with 0.
    NeedsPerson { command: Vec<String> },
    /// The machine shows another host key than the one `ssh` knows it by.
    /// Whether that is right, and what to do then, `ssh` tells in a terminal.
    HostKeyChanged,
    /// The machine hung up as `ssh` signed in: mostly it lets in some users
    /// only, as a Mac does with *Remote Login*.
    HungUp,
    /// There is no Miniphant on the machine. `install`, run in a terminal
    /// window, puts it there.
    NoHub { install: Vec<String> },
    /// The Miniphant there is too old for this version.
    HubTooOld,
    /// The machine was reached, but its hub does not run. [`ssh_add`] starts
    /// it.
    HubStopped,
    /// The machine's SSH server forwards no connections. Through a connection
    /// a person signed in for, `ssh` does not tell this from
    /// [`HubStopped`](Self::HubStopped).
    ForwardingOff,
    /// The machine could not do what it was asked; a sentence that says why.
    Failed(String),
    /// The machine was not reached; what `ssh` said.
    Unreachable(String),
}

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid => f.write_str("this is not the name of a host"),
            Self::NeedsPerson { .. } => f.write_str("ssh has something to ask you"),
            Self::HostKeyChanged => f.write_str(
                "the machine shows another SSH key than before: it was set up anew, \
                 or something else answers in its place",
            ),
            Self::HungUp => {
                f.write_str("the machine hung up as ssh signed in; it may let in other users only")
            }
            Self::NoHub { .. } => JoinError::NoHub.fmt(f),
            Self::HubTooOld => JoinError::Outdated.fmt(f),
            Self::HubStopped => f.write_str("Miniphant's hub is not running on that machine"),
            Self::ForwardingOff => f.write_str(
                "the machine's SSH server forwards no connections; \
                 set AllowTcpForwarding yes in its sshd_config",
            ),
            Self::Failed(why) => f.write_str(why),
            Self::Unreachable(why) => write!(f, "cannot reach the machine: {why}"),
        }
    }
}

impl std::error::Error for HostError {}

impl HostError {
    /// As [`crate::Error::trouble`].
    pub fn trouble(&self) -> protocol::Trouble {
        use protocol::Trouble;
        match self {
            Self::Invalid => Trouble::NoHost,
            Self::NeedsPerson { .. } => Trouble::SignIn,
            Self::HostKeyChanged => Trouble::HostKey,
            Self::HungUp => Trouble::HungUp,
            Self::NoHub { .. } => Trouble::NoHub,
            Self::HubTooOld => Trouble::Outdated,
            Self::HubStopped => Trouble::HubStopped,
            Self::ForwardingOff => Trouble::ForwardingOff,
            Self::Failed(_) => Trouble::Other,
            Self::Unreachable(_) => Trouble::Away,
        }
    }
}

impl From<HostError> for crate::Error {
    fn from(error: HostError) -> Self {
        match error {
            HostError::Unreachable(why) => Self::Unreachable(why),
            HostError::HubTooOld => Self::Outdated,
            error => Self::Host(error),
        }
    }
}

/// Has the machine make sure that its hub runs, and gets a login for `device`
/// there, in place of the one an earlier call got. The login is proven: a
/// hub with that certificate took it, on this way. The machine's word alone is
/// not enough for an app to put it in the place of another. `host` is one of
/// [`ssh_hosts`], or what a person would type after `ssh`: `box`, `user@box`.
pub async fn ssh_add(
    host: &str,
    device: &str,
    step: &(dyn Fn(Step) + Send + Sync),
) -> Result<Joined, HostError> {
    Host::new(host)?.join(device, step).await
}

/// The address or name this computer itself connects to on the way to `host`:
/// the machine's own, or that of the first one `ssh` goes through. None when a
/// command of the user's leads there.
pub async fn first_hop(host: &str) -> Option<String> {
    Host::new(host).ok()?.first_hop().await
}

/// `argv` as one line for a shell.
pub fn command_line(argv: &[String]) -> String {
    let words: Vec<String> = argv.iter().map(|word| join::quote(word)).collect();
    words.join(" ")
}

/// A machine as the user's `ssh` knows it.
#[derive(Debug, Clone)]
pub struct Host {
    name: String,
    /// Read in place of the user's own configuration and the system's.
    config: Option<PathBuf>,
    /// Where the connection a person signed in for is found.
    socket: PathBuf,
}

impl Host {
    pub fn new(name: &str) -> Result<Self, HostError> {
        // Short, as a socket's path may only be. The user's runtime folder has
        // one name for all, so that a Flatpak can share it with the terminal.
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").filter(|dir| !dir.is_empty());
        let sockets = runtime.map_or_else(
            || std::env::temp_dir().join(format!("mph-{}", rustix::process::getuid().as_raw())),
            |dir| PathBuf::from(dir).join("mph"),
        );
        Self::with(name, None, &sockets)
    }

    /// Like [`new`](Self::new), with the configuration `config` alone, and
    /// sockets in the folder `sockets`.
    pub fn with(name: &str, config: Option<&Path>, sockets: &Path) -> Result<Self, HostError> {
        let name = name.trim();
        if !is_host(name) {
            return Err(HostError::Invalid);
        }
        let mut id = Sha256::new();
        id.update(name);
        if let Some(config) = config {
            id.update(config.as_os_str().as_encoded_bytes());
        }
        let id = mphant_protocol::hex::encode(&id.finalize()[..6]);
        Ok(Self {
            name: name.to_owned(),
            config: config.map(Path::to_owned),
            socket: sockets.join(id),
        })
    }

    /// See [`ssh_add`].
    pub async fn join(
        &self,
        device: &str,
        step: &(dyn Fn(Step) + Send + Sync),
    ) -> Result<Joined, HostError> {
        step(Step::Connecting);
        let mut ssh = self
            .quiet()
            .arg("--")
            .arg(&self.name)
            .arg(join::join(device, DeviceKind::Computer))
            .stdin(Stdio::null())
            .spawn()
            .map_err(no_ssh)?;
        let mut stdout = ssh.stdout.take().expect("is piped").take(MAX_OUTPUT);
        let stderr = listen(ssh.stderr.take().expect("is piped"));
        let ran = async {
            let mut said = Vec::new();
            // The machine says something as soon as it let us in.
            if stdout.read_buf(&mut said).await? > 0 {
                step(Step::Joining);
                stdout.read_to_end(&mut said).await?;
            }
            let status = ssh.wait().await?;
            io::Result::Ok((said, status.code()))
        };
        let (stdout, status) = timeout(COMMAND, ran)
            .await
            .map_err(|_| HostError::Unreachable("timed out".into()))?
            .map_err(|e| HostError::Failed(e.to_string()))?;
        let stderr = last_words(stderr).await;
        let output = Output {
            status: status.and_then(|code| code.try_into().ok()),
            stdout: String::from_utf8_lossy(&stdout).into_owned(),
            stderr,
        };
        // What `ssh` itself ends with when it fails.
        if output.status == Some(255) {
            return Err(self.trouble(&output.stderr));
        }
        let joined = join::joined(&output).map_err(|error| match error {
            JoinError::NoHub => HostError::NoHub {
                install: self.in_terminal(&["-t"], &join::script(INSTALL, &[])),
            },
            JoinError::Outdated => HostError::HubTooOld,
            JoinError::Failed(why) => HostError::Failed(why),
        })?;
        // The machine may say anything. That the hub is there which it names,
        // and knows this login, only the hub itself can show.
        match Connection::connect_host(self, &joined.login).await {
            Ok(_) => Ok(joined),
            // It ran a moment ago, so it is the way there that is closed.
            Err(Error::Host(HostError::HubStopped)) => Err(HostError::ForwardingOff),
            Err(Error::Host(error)) => Err(error),
            Err(Error::Outdated) => Err(HostError::HubTooOld),
            Err(Error::Unreachable(why)) => Err(HostError::Unreachable(why)),
            Err(error) => Err(HostError::Failed(error.to_string())),
        }
    }

    /// See [`first_hop`].
    pub async fn first_hop(&self) -> Option<String> {
        let mut name = self.name.clone();
        for _ in 0..MAX_JUMPS {
            let mut ssh = Command::new("ssh");
            ssh.args(self.options())
                .args(["-G", "--", &name])
                .stdin(Stdio::null())
                .kill_on_drop(true);
            let said = timeout(READING, ssh.output()).await.ok()?.ok()?.stdout;
            let said = String::from_utf8_lossy(&said);
            let value = |key: &str| {
                let mut lines = said.lines().filter_map(|line| line.split_once(' '));
                let value = lines.find(|(found, _)| *found == key)?.1;
                (value != "none").then(|| value.to_owned())
            };
            if value("proxycommand").is_some() {
                return None;
            }
            let Some(jumps) = value("proxyjump") else {
                return value("hostname");
            };
            name = jump_host(jumps.split(',').next()?)?;
        }
        None
    }

    /// A stream to `addr` as the machine itself reaches it.
    pub(crate) fn tunnel(&self, addr: &str) -> Result<(Tunnel, Trouble), HostError> {
        let mut ssh = self
            .quiet()
            .args(["-W", addr, "--"])
            .arg(&self.name)
            .stdin(Stdio::piped())
            .spawn()
            .map_err(no_ssh)?;
        let trouble = Trouble {
            host: self.clone(),
            stderr: listen(ssh.stderr.take().expect("is piped")),
        };
        let tunnel = Tunnel {
            stdin: ssh.stdin.take().expect("is piped"),
            stdout: ssh.stdout.take().expect("is piped"),
            _ssh: ssh,
        };
        Ok((tunnel, trouble))
    }

    /// `ssh` that asks nothing. A connection it finds is used, the user's own
    /// too, but it leaves none behind: that one would hold on to its output.
    fn quiet(&self) -> Command {
        let mut ssh = Command::new("ssh");
        ssh.args(self.options());
        for option in [
            "BatchMode=yes",
            "ConnectTimeout=15",
            "ControlMaster=no",
            "LogLevel=INFO",
            "RequestTTY=no",
        ] {
            ssh.args(["-o", option]);
        }
        // In a folder of somebody else's it would be their connection.
        if self.socket.parent().is_some_and(is_private) && self.socket.exists() {
            ssh.arg("-o").arg(self.control_path());
        }
        ssh.stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        ssh
    }

    /// What every call has, over what the configuration says: nothing of this
    /// computer is offered to the machine, and nothing else is started.
    fn options(&self) -> Vec<OsString> {
        let mut options = Vec::new();
        if let Some(config) = &self.config {
            options.extend(["-F".into(), config.clone().into_os_string()]);
        }
        for option in [
            "ClearAllForwardings=yes",
            "ForwardAgent=no",
            "ForwardX11=no",
            "PermitLocalCommand=no",
            "RemoteCommand=none",
        ] {
            options.extend(["-o".into(), option.into()]);
        }
        options
    }

    fn control_path(&self) -> String {
        // `ssh` puts names in the place of what begins with a percent sign.
        let path = self.socket.to_string_lossy().replace('%', "%%");
        format!("ControlPath=\"{path}\"")
    }

    /// The command for a terminal window that runs `remote` there and leaves
    /// its connection behind.
    fn in_terminal(&self, flags: &[&str], remote: &str) -> Vec<String> {
        let mut argv = vec!["ssh".to_owned()];
        argv.extend(flags.iter().map(|&flag| flag.to_owned()));
        let options = self.options().into_iter();
        argv.extend(options.map(|option| option.to_string_lossy().into_owned()));
        // Without a folder nobody else can touch, no connection is left there;
        // the command still says what is wrong.
        if private(self.socket.parent().unwrap_or(Path::new("/"))).is_ok() {
            for option in [
                "ControlMaster=auto".to_owned(),
                self.control_path(),
                format!("ControlPersist={PERSIST}"),
                "ServerAliveInterval=15".to_owned(),
                "ServerAliveCountMax=2".to_owned(),
            ] {
                argv.extend(["-o".to_owned(), option]);
            }
        }
        argv.extend(["--".to_owned(), self.name.clone(), remote.to_owned()]);
        argv
    }

    /// What `ssh` means by what it said.
    fn trouble(&self, said: &str) -> HostError {
        let has = |text: &str| said.contains(text);
        if has("REMOTE HOST IDENTIFICATION HAS CHANGED") {
            HostError::HostKeyChanged
        } else if has("Permission denied")
            || has("Host key verification failed")
            || has("Too many authentication failures")
        {
            HostError::NeedsPerson {
                command: self.in_terminal(&[], "true"),
            }
        } else if has("administratively prohibited") {
            HostError::ForwardingOff
        } else if has("open failed: connect failed")
            // All there is to hear through a connection that was there
            // before. Mostly it is the hub.
            || has("Session open refused by peer")
        {
            HostError::HubStopped
        } else {
            let mut lines = said.lines().rev().map(str::trim);
            match lines.find(|line| !line.is_empty()) {
                Some(line) if hung_up(line) && !has("kex_exchange_identification") => {
                    HostError::HungUp
                }
                Some(line) => HostError::Unreachable(line.to_owned()),
                None => HostError::Unreachable("ssh did not say why".into()),
            }
        }
    }
}

/// Whether `ssh` says so that the machine ended the connection. Of one that
/// broke it says why; behind a command of the user's it knows no address.
fn hung_up(line: &str) -> bool {
    ["Connection closed by ", "Connection reset by "]
        .iter()
        .any(|start| line.starts_with(start))
        && line.contains(" port ")
        && !line.contains("UNKNOWN")
}

fn no_ssh(error: io::Error) -> HostError {
    HostError::Failed(format!("cannot run ssh: {error}"))
}

/// The host of one machine of `ProxyJump`: `[user@]host[:port]`, or the same as
/// an `ssh://` address.
fn jump_host(jump: &str) -> Option<String> {
    let jump = jump.strip_prefix("ssh://").unwrap_or(jump);
    let place = jump.rsplit_once('@').map_or(jump, |(_, place)| place);
    let host = match place.strip_prefix('[') {
        Some(rest) => rest.split_once(']')?.0,
        // Without brackets, more than one colon is an IPv6 address.
        None => match place.split_once(':') {
            Some((host, port)) if !port.contains(':') => host,
            _ => place,
        },
    };
    is_host(host).then(|| host.to_owned())
}

/// Whether `name` can be handed to `ssh`. No more than host and user names are
/// made of: the configuration may put it into a command of its own
/// (`ProxyCommand`), and nothing that begins with `-` is taken for a name.
fn is_host(name: &str) -> bool {
    !name.is_empty()
        && name.split('@').all(|part| !part.starts_with('-'))
        && !name.starts_with('@')
        && !name.ends_with('@')
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || "._-+@:[]".contains(c))
}

/// Makes sure that `dir` is there and only this user's.
fn private(dir: &Path) -> io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    is_private(dir)
        .then_some(())
        .ok_or_else(|| io::ErrorKind::PermissionDenied.into())
}

/// Whether `dir` is a folder of this user's, itself and not a link to one, that
/// nobody else can look into or change.
fn is_private(dir: &Path) -> bool {
    fs::symlink_metadata(dir).is_ok_and(|found| {
        found.is_dir()
            && found.uid() == rustix::process::getuid().as_raw()
            && found.mode() & 0o077 == 0
    })
}

type Words = JoinHandle<String>;

fn listen(stderr: ChildStderr) -> Words {
    tokio::spawn(async move {
        let mut said = Vec::new();
        let mut stderr = stderr;
        let _ = (&mut stderr).take(MAX_OUTPUT).read_to_end(&mut said).await;
        // Nothing it says later may hold it up.
        let _ = tokio::io::copy(&mut stderr, &mut tokio::io::sink()).await;
        String::from_utf8_lossy(&said).into_owned()
    })
}

async fn last_words(mut words: Words) -> String {
    match timeout(LAST_WORDS, &mut words).await {
        Ok(said) => said.unwrap_or_default(),
        Err(_) => {
            words.abort();
            String::new()
        }
    }
}

/// Tells why a [`Tunnel`] led nowhere.
pub(crate) struct Trouble {
    host: Host,
    stderr: Words,
}

impl Trouble {
    /// None when `ssh` had nothing to say, or still runs.
    pub async fn explain(self) -> Option<HostError> {
        let said = last_words(self.stderr).await;
        (!said.trim().is_empty()).then(|| self.host.trouble(&said))
    }
}

/// What goes through `ssh -W`. Dropped, it ends that.
pub(crate) struct Tunnel {
    stdin: ChildStdin,
    stdout: ChildStdout,
    _ssh: Child,
}

impl AsyncRead for Tunnel {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stdout).poll_read(cx, buf)
    }
}

impl AsyncWrite for Tunnel {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stdin).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stdin).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stdin).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_first_machine_on_the_way_is_found_as_ssh_finds_it() {
        let dir = std::env::temp_dir().join(format!("mphant-hops-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let config = dir.join("config");
        let text = "Host studio\n HostName studio-mini.local\n\
                    Host inner\n HostName 10.1.2.3\n ProxyJump me@door:2222,other\n\
                    Host door\n HostName 192.168.1.9\n\
                    Host six\n ProxyJump me@[fe80::9]:2222\n\
                    Host own\n ProxyCommand nc %h %p\n\
                    Host ring\n ProxyJump gnir\nHost gnir\n ProxyJump ring\n";
        fs::write(&config, text).unwrap();
        for (host, hop) in [
            ("studio", Some("studio-mini.local")),
            ("me@studio", Some("studio-mini.local")),
            ("inner", Some("192.168.1.9")),
            ("six", Some("fe80::9")),
            ("192.168.1.20", Some("192.168.1.20")),
            ("own", None),
            ("ring", None),
        ] {
            let host = Host::with(host, Some(&config), &dir).unwrap();
            assert_eq!(host.first_hop().await.as_deref(), hop, "{}", host.name);
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_names_of_hosts_reach_ssh() {
        for good in ["box", "me@box.example", "10.0.0.7", "fe80::1", "ビルド"] {
            assert!(is_host(good), "{good}");
        }
        for bad in [
            "",
            "-oProxyCommand=id",
            "me@-oProxyCommand=id",
            "-l@box",
            "@box",
            "me@",
            "box;id",
            "$(id)",
            "`id`",
            "a b",
            "a\nb",
            "box'",
            "%h",
            "*",
        ] {
            assert_eq!(Host::new(bad).err(), Some(HostError::Invalid), "{bad}");
        }
    }
}
