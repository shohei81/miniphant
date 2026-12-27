//! A real `sshd` for a test: it listens on a port of its own on loopback, with
//! a host key and a configuration made for it, and lets the user who runs the
//! tests into a home folder that is not theirs. It needs no root, reads
//! nothing of the machine's own SSH, and runs nothing from the user's home.
#![allow(dead_code)]

use std::fs;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::os::fd::OwnedFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use mphant_client::ssh::{Auth, HostKey, Target};

/// What stands in for the login shell of the user's account, which nobody can
/// change for a test: `$SHELL`, used as `sshd` uses it.
const SHELL: &str = "#!/bin/sh
export PATH=/usr/bin:/bin:/usr/sbin:/sbin
if [ -n \"$SSH_ORIGINAL_COMMAND\" ]; then exec \"$SHELL\" -c \"$SSH_ORIGINAL_COMMAND\"; fi
exec \"$SHELL\" -l
";

pub struct Sshd {
    /// Holds the configuration, the keys and the log. Gone with the server.
    dir: PathBuf,
    /// The home folder of whoever signs in.
    pub home: PathBuf,
    pub addr: SocketAddr,
    pub host_key: HostKey,
    /// One `sshd` for each connection so far.
    connections: Arc<Mutex<Vec<Child>>>,
    ended: Arc<AtomicBool>,
    accepting: Option<JoinHandle<()>>,
}

impl Sshd {
    /// Keeps what it needs in `dir`. `env` is what a login finds beside `HOME`
    /// and `SHELL`; `options` are lines of its configuration that go before
    /// the usual ones.
    pub fn start(dir: &Path, home: &Path, env: &[(&str, &str)], options: &str) -> Self {
        fs::create_dir_all(dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        fs::create_dir_all(home.join(".ssh")).unwrap();
        keygen(&dir.join("host"), &["-t", "ed25519"], "");
        let shell = dir.join("shell");
        fs::write(&shell, SHELL).unwrap();
        fs::set_permissions(&shell, fs::Permissions::from_mode(0o755)).unwrap();
        let mut set = format!("SetEnv HOME={}", home.display());
        if !env.iter().any(|(name, _)| *name == "SHELL") {
            set.push_str(" SHELL=/bin/bash");
        }
        for (name, value) in env {
            set.push_str(&format!(" {name}={value}"));
        }
        let config = format!(
            "{options}\n\
             HostKey {dir}/host\n\
             AuthorizedKeysFile {home}/.ssh/authorized_keys\n\
             StrictModes no\n\
             UsePAM no\n\
             PasswordAuthentication yes\n\
             KbdInteractiveAuthentication no\n\
             PidFile none\n\
             LogLevel VERBOSE\n\
             AcceptEnv LANG LC_* COLORTERM\n\
             {set}\n\
             ForceCommand {dir}/shell\n",
            dir = dir.display(),
            home = home.display(),
        );
        fs::write(dir.join("config"), config).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let connections = Arc::new(Mutex::new(Vec::new()));
        let ended = Arc::new(AtomicBool::new(false));
        let accepting = std::thread::spawn({
            let (dir, connections, ended) = (dir.clone(), connections.clone(), ended.clone());
            move || {
                for stream in listener.incoming() {
                    if ended.load(Ordering::SeqCst) {
                        return;
                    }
                    let connection = serve(&dir, stream.unwrap());
                    connections.lock().unwrap().push(connection);
                }
            }
        });
        let host_key = fs::read_to_string(dir.join("host.pub")).unwrap();
        Self {
            home: home.to_owned(),
            addr,
            host_key: host_key.parse().unwrap(),
            dir,
            connections,
            ended,
            accepting: Some(accepting),
        }
    }

    /// Where to sign in, with the key it has.
    pub fn target(&self) -> Target {
        Target {
            host: "127.0.0.1".into(),
            port: self.addr.port(),
            user: user(),
            host_key: Some(self.host_key.clone()),
        }
    }

    /// Lets in the key with this public half.
    pub fn allow(&self, line: &str) {
        fs::write(self.home.join(".ssh/authorized_keys"), format!("{line}\n")).unwrap();
    }

    /// A key it lets in.
    pub fn key(&self) -> Auth {
        let key = mphant_client::ssh::generate_key("test").to_string();
        self.allow(&mphant_client::ssh::public_key(key.clone()).unwrap());
        Auth::key(key, None).unwrap()
    }

    /// Makes a key pair with `ssh-keygen` and returns the private half's text.
    pub fn keygen(&self, name: &str, options: &[&str], passphrase: &str) -> String {
        let path = self.dir.join(name);
        keygen(&path, options, passphrase);
        fs::read_to_string(path).unwrap()
    }

    pub fn log(&self) -> String {
        fs::read_to_string(self.dir.join("log")).unwrap_or_default()
    }

    /// How many connections there were so far.
    pub fn connections(&self) -> usize {
        self.connections.lock().unwrap().len()
    }

    /// How many of them have not ended.
    pub fn open(&self) -> usize {
        let mut open = 0;
        for connection in self.connections.lock().unwrap().iter_mut() {
            if connection.try_wait().unwrap().is_none() {
                open += 1;
            }
        }
        open
    }

    /// Ends the connections there are, as when the network breaks.
    pub fn cut(&self) {
        self.signal("KILL");
    }

    /// The connections there are stay open and carry nothing more, as when a
    /// NAT or a Wi-Fi network forgot them. New ones work.
    pub fn freeze(&self) {
        self.signal("STOP");
    }

    fn signal(&self, signal: &str) {
        for connection in self.connections.lock().unwrap().iter_mut() {
            if connection.try_wait().unwrap().is_none() {
                // The whole group: `sshd` works with processes of its own.
                let group = format!("-{}", connection.id());
                let _ = Command::new("/bin/kill")
                    .args([format!("-{signal}"), "--".into(), group])
                    .stderr(Stdio::null())
                    .status();
            }
        }
    }
}

impl Drop for Sshd {
    fn drop(&mut self) {
        self.ended.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.addr);
        if let Some(accepting) = self.accepting.take() {
            let _ = accepting.join();
        }
        self.cut();
        for connection in self.connections.lock().unwrap().iter_mut() {
            let _ = connection.wait();
        }
        if std::thread::panicking() {
            eprintln!("--- the log of sshd\n{}", self.log());
        }
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// One connection, handed to an `sshd` as `inetd` would.
fn serve(dir: &Path, stream: TcpStream) -> Child {
    let log = fs::File::options()
        .create(true)
        .append(true)
        .open(dir.join("log"))
        .unwrap();
    let answers = stream.try_clone().unwrap();
    Command::new("/usr/sbin/sshd")
        .args(["-i", "-e", "-f"])
        .arg(dir.join("config"))
        .stdin(OwnedFd::from(stream))
        .stdout(OwnedFd::from(answers))
        .stderr(log)
        .process_group(0)
        .spawn()
        .expect("these tests need OpenSSH's server, /usr/sbin/sshd (openssh-server on Debian)")
}

fn keygen(path: &Path, options: &[&str], passphrase: &str) {
    let _ = fs::remove_file(path);
    let made = Command::new("ssh-keygen")
        .args(["-q", "-C", "made for a test", "-N", passphrase, "-f"])
        .arg(path)
        .args(options)
        .stdin(Stdio::null())
        .output()
        .expect("these tests need ssh-keygen");
    assert!(made.status.success(), "{made:?}");
}

fn user() -> String {
    let output = Command::new("id").arg("-un").output().unwrap();
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}
