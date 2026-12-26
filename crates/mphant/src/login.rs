//! Which hub `mph` speaks to, and as which device: what `mph login` keeps in
//! `~/.mphant`.

use std::fs::{self, File, TryLockError};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::Command as Process;
use std::sync::{Arc, OnceLock};

use anyhow::{Context, Result, bail};
use mphant_client::{Connection, Device, DeviceKey};
use mphant_protocol::login::{Invitation, Login, MAX_KEYS, Reach};
use mphant_protocol::{DeviceKind, hex};

/// This process as a device, once it spoke to another machine, and the lock
/// that keeps its key from other processes.
static DEVICE: OnceLock<(Arc<Device>, File)> = OnceLock::new();

fn dir() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("MPHANT_HOME") {
        return Ok(PathBuf::from(dir));
    }
    let home = std::env::var_os("HOME").context("HOME is not set")?;
    Ok(PathBuf::from(home).join(".mphant"))
}

/// Writes a file for the owner only, whole or not at all.
fn write(path: &Path, text: &str) -> Result<()> {
    let new = path.with_extension(format!("{}.new", std::process::id()));
    let written = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&new)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .and_then(|()| fs::rename(&new, path));
    if written.is_err() {
        let _ = fs::remove_file(&new);
    }
    written.with_context(|| format!("cannot write {}", path.display()))
}

/// Keeps the login for the commands that follow.
pub fn store(login: &Login) -> Result<()> {
    write(&dir()?.join("login"), &login.to_string())
}

/// The login that `mph login` kept.
pub fn stored() -> Result<Login> {
    let path = dir()?.join("login");
    let saved = fs::read_to_string(&path).context("not logged in; run `mph login`")?;
    saved.parse().with_context(|| {
        format!(
            "{} does not count any more; run `mph login`",
            path.display()
        )
    })
}

/// This process as a device of its own among up to [`MAX_KEYS`] that run at
/// once, with the keys the hub learned when `mph login` paired them.
fn device() -> Result<Arc<Device>> {
    if let Some((device, _)) = DEVICE.get() {
        return Ok(device.clone());
    }
    let dir = dir()?;
    let key = key(&dir.join("device-key"))?;
    let locks = dir.join("device-locks");
    create(&locks)?;
    for n in 0..MAX_KEYS {
        let path = locks.join(n.to_string());
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(&path)
            .with_context(|| format!("cannot open {}", path.display()))?;
        match lock.try_lock() {
            Ok(()) => {
                // For the tests, as for `mphd`: this machine only.
                let device = if std::env::var_os("MPHANT_NEARBY_PORT").is_some() {
                    Device::nth_on_this_machine(&key, n)
                } else {
                    Device::nth(&key, n)
                };
                let _ = DEVICE.set((device.clone(), lock));
                return Ok(device);
            }
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(e)) => {
                return Err(e).with_context(|| format!("cannot lock {}", path.display()));
            }
        }
    }
    bail!("{MAX_KEYS} `mph` commands speak to other machines already; end one of them")
}

/// This device's key, made the first time it is needed.
fn key(path: &Path) -> Result<DeviceKey> {
    // Of two that make it at once, both take the one that is there first.
    let new = path.with_extension(format!("{}.new", std::process::id()));
    if !path.exists() {
        write(&new, &hex::encode(&DeviceKey::generate().to_bytes()))?;
        let linked = fs::hard_link(&new, path);
        let _ = fs::remove_file(&new);
        if let Err(e) = linked
            && !path.exists()
        {
            return Err(e).with_context(|| format!("cannot write {}", path.display()));
        }
    }
    let text =
        fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
    let key = hex::decode(text.trim())
        .and_then(|key| key.try_into().ok())
        .with_context(|| format!("{} holds no key", path.display()))?;
    Ok(DeviceKey::from_bytes(key))
}

fn create(dir: &Path) -> Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .with_context(|| format!("cannot create {}", dir.display()))
}

/// The login, and this process as the device it was given to, when the hub is
/// on another machine.
pub fn login() -> Result<(Login, Option<Arc<Device>>)> {
    let login = stored()?;
    let device = match login.reach {
        Reach::Local(_) => None,
        Reach::Peer { .. } => Some(device()?),
    };
    Ok((login, device))
}

pub async fn connect() -> Result<Connection> {
    let (login, device) = login()?;
    let hub = Connection::open(&login, device.as_ref())
        .await
        .with_context(|| place(&login))?;
    // The hub says where to find it next time.
    if *hub.login() != login {
        store(hub.login())?;
    }
    Ok(hub)
}

/// Which hub could not be reached, for an error.
pub fn place(login: &Login) -> &'static str {
    match login.reach {
        Reach::Local(_) => "the hub on this machine",
        Reach::Peer { .. } => "the hub on another machine",
    }
}

/// Says goodbye to the hub, if it is on another machine.
pub async fn leave() {
    if let Some((device, _)) = DEVICE.get() {
        device.close().await;
    }
}

/// `mph login [link]`: pairs with the machine that showed the link, or with
/// the hub on this one.
pub async fn run(link: Option<&str>) -> Result<()> {
    create(&dir()?)?;
    let Some(link) = link else {
        store(&here()?)?;
        println!("Logged in to the hub on this machine.");
        return Ok(());
    };
    let invitation: Invitation = link.parse()?;
    let enrolled = device()?
        .enroll(
            &invitation,
            mphant_client::LinkFrom::User,
            &name(),
            DeviceKind::Computer,
        )
        .await?;
    store(&enrolled.login)?;
    let access = if enrolled.control {
        ""
    } else {
        ", which lets it only watch"
    };
    println!(
        "Logged in to {} as {}{access}.",
        enrolled.machine, enrolled.name
    );
    Ok(())
}

/// What the other machine calls this one in its list of devices.
fn name() -> String {
    let system = rustix::system::uname();
    let name = system.nodename().to_string_lossy();
    match name.split('.').next() {
        Some(name) if !name.is_empty() && !name.starts_with('-') => name.to_owned(),
        _ => "computer".to_owned(),
    }
}

/// A login from the hub of this machine, which `mphd` gives whoever may read
/// its home, and starts if it does not run.
fn here() -> Result<Login> {
    let beside = std::env::current_exe()
        .and_then(fs::canonicalize)
        .map(|mph| mph.with_file_name("mphd"))
        .ok()
        .filter(|mphd| mphd.exists());
    let mphd = beside.unwrap_or_else(|| "mphd".into());
    let output = Process::new(&mphd)
        .args(["join", "--name", "mph", "--kind", "computer"])
        .output()
        .with_context(|| format!("cannot run {}", mphd.display()))?;
    let answer: serde_json::Value =
        serde_json::from_slice(&output.stdout).context("mphd gave no login")?;
    if let Some(problem) = answer["problem"].as_str() {
        bail!("{problem}");
    }
    let login = answer["login"].as_str().context("mphd gave no login")?;
    Ok(login.parse()?)
}
