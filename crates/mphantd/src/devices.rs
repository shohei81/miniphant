//! Paired devices. Each device holds a bearer secret; the hub stores only its
//! SHA-256, so reading the file does not let anyone connect.

use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context, Result, bail};
use mphant_protocol::hex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::store;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Device {
    pub name: String,
    pub token_sha256: String,
    /// May send prompts and keys. Without it the device can only watch.
    pub control: bool,
}

fn path(home: &Path) -> PathBuf {
    home.join("devices.json")
}

fn digest(secret: &str) -> String {
    hex::encode(&Sha256::digest(secret.as_bytes()))
}

pub fn list(home: &Path) -> Result<Vec<Device>> {
    let path = path(home);
    match fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .with_context(|| format!("{} is not valid", path.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
    }
}

fn save(home: &Path, devices: &[Device]) -> Result<()> {
    store::write_private(&path(home), &serde_json::to_vec_pretty(devices)?)
}

/// Holds the registry for one read, change and rewrite, across the hub and
/// `mphantd pair`/`revoke`, so that two changes at once both stay. Released
/// when dropped.
fn lock(home: &Path) -> Result<fs::File> {
    let path = home.join("devices.lock");
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(&path)
        .with_context(|| format!("cannot open {}", path.display()))?;
    file.lock()
        .with_context(|| format!("cannot lock {}", path.display()))?;
    Ok(file)
}

/// Refuses a device name that would read as an option on a command line,
/// as `mphd pair --help` once paired a device called `--help`.
pub fn check_name(name: &str) -> Result<()> {
    if name.is_empty() || name.starts_with('-') {
        bail!("a device name cannot be empty or start with `-`");
    }
    Ok(())
}

/// Registers a device and returns its secret, which cannot be shown again.
pub fn pair(home: &Path, name: &str, control: bool) -> Result<String> {
    check_name(name)?;
    let _held = lock(home)?;
    let mut devices = list(home)?;
    if devices.iter().any(|d| d.name == name) {
        bail!("a device named `{name}` is already paired; revoke it first");
    }
    let mut secret = [0u8; 32];
    getrandom::fill(&mut secret).context("no system randomness")?;
    let secret = hex::encode(&secret);
    devices.push(Device {
        name: name.to_owned(),
        token_sha256: digest(&secret),
        control,
    });
    save(home, &devices)?;
    Ok(secret)
}

pub fn revoke(home: &Path, name: &str) -> Result<()> {
    let _held = lock(home)?;
    let mut devices = list(home)?;
    let before = devices.len();
    devices.retain(|d| d.name != name);
    if devices.len() == before {
        bail!("no device named `{name}`");
    }
    save(home, &devices)
}

/// The device this secret belongs to, if any.
///
/// Digests are compared with `==`: the secret is 256 random bits, so timing
/// can at most reveal a digest, from which the secret cannot be recovered.
pub fn authenticate(home: &Path, secret: &str) -> Result<Option<Device>> {
    let wanted = digest(secret);
    Ok(list(home)?.into_iter().find(|d| d.token_sha256 == wanted))
}

/// Digests of every paired device, for dropping connections of revoked ones.
pub fn digests(home: &Path) -> Result<HashSet<String>> {
    Ok(list(home)?.into_iter().map(|d| d.token_sha256).collect())
}

/// Changes whenever the registry is rewritten.
pub fn modified(home: &Path) -> Option<SystemTime> {
    fs::metadata(path(home)).and_then(|m| m.modified()).ok()
}
