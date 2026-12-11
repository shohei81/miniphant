//! Paired devices. Each device holds a bearer secret; the hub stores only its
//! SHA-256, so reading the file does not let anyone connect.
//!
//! When each device was last connected is kept apart, in
//! `devices-seen.json`: the hub rereads the registry whenever it changes, to
//! drop the connections of revoked devices.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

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
    let Some(index) = devices.iter().position(|d| d.name == name) else {
        bail!("no device named `{name}`");
    };
    let gone = devices.remove(index);
    save(home, &devices)?;
    let mut seen = last_seen(home)?;
    if seen.remove(&gone.token_sha256).is_some() {
        save_seen(home, &seen)?;
    }
    Ok(())
}

/// Gives a device another name; its secret, access and last connection stay.
pub fn rename(home: &Path, from: &str, to: &str) -> Result<()> {
    check_name(to)?;
    if from.starts_with("bot:") || to.starts_with("bot:") {
        bail!("device names starting with `bot:` are reserved for bots");
    }
    let _held = lock(home)?;
    let mut devices = list(home)?;
    if devices.iter().any(|d| d.name == to) {
        bail!("a device named `{to}` is already paired");
    }
    let device = devices
        .iter_mut()
        .find(|d| d.name == from)
        .with_context(|| format!("no device named `{from}`"))?;
    device.name = to.to_owned();
    save(home, &devices)
}

fn seen_path(home: &Path) -> PathBuf {
    home.join("devices-seen.json")
}

/// When each device was last connected, in seconds since the Unix epoch, by
/// the digest of its secret. A device that never connected is missing.
pub fn last_seen(home: &Path) -> Result<HashMap<String, u64>> {
    let path = seen_path(home);
    match fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .with_context(|| format!("{} is not valid", path.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(HashMap::new()),
        Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
    }
}

fn save_seen(home: &Path, seen: &HashMap<String, u64>) -> Result<()> {
    store::write_private(&seen_path(home), &serde_json::to_vec_pretty(seen)?)
}

/// Notes that the device with this digest is connected now, or has just
/// left. A device revoked meanwhile is not brought back.
pub fn mark_seen(home: &Path, token_sha256: &str) -> Result<()> {
    let _held = lock(home)?;
    let paired = list(home)?;
    let mut seen = last_seen(home)?;
    seen.retain(|digest, _| paired.iter().any(|d| d.token_sha256 == *digest));
    if paired.iter().any(|d| d.token_sha256 == token_sha256) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        seen.insert(token_sha256.to_owned(), now);
    }
    save_seen(home, &seen)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn home(test: &str) -> PathBuf {
        let home =
            std::env::temp_dir().join(format!("mphantd-devices-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(&home).unwrap();
        home
    }

    #[test]
    fn a_renamed_device_keeps_its_secret_and_last_connection() {
        let home = home("rename");
        let secret = pair(&home, "phone", false).unwrap();
        pair(&home, "tablet", true).unwrap();
        let phone = authenticate(&home, &secret).unwrap().unwrap();
        mark_seen(&home, &phone.token_sha256).unwrap();

        rename(&home, "phone", "pixel").unwrap();

        let renamed = authenticate(&home, &secret).unwrap().unwrap();
        assert_eq!(renamed.name, "pixel");
        assert!(!renamed.control);
        assert!(
            last_seen(&home)
                .unwrap()
                .contains_key(&renamed.token_sha256)
        );
        let names: Vec<_> = list(&home).unwrap().into_iter().map(|d| d.name).collect();
        assert_eq!(names, ["pixel", "tablet"]);
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_rename_onto_a_taken_or_reserved_name_or_of_no_device_is_refused() {
        let home = home("refused");
        pair(&home, "phone", true).unwrap();
        pair(&home, "tablet", true).unwrap();
        for (from, to, said) in [
            ("phone", "tablet", "already paired"),
            ("phone", "-x", "cannot be empty"),
            ("phone", "", "cannot be empty"),
            ("phone", "bot:mail", "reserved"),
            ("laptop", "desk", "no device named `laptop`"),
        ] {
            let error = rename(&home, from, to).unwrap_err().to_string();
            assert!(error.contains(said), "{from} -> {to}: {error}");
        }
        let names: Vec<_> = list(&home).unwrap().into_iter().map(|d| d.name).collect();
        assert_eq!(names, ["phone", "tablet"]);
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_revoked_device_is_not_seen_again() {
        let home = home("revoked");
        let secret = pair(&home, "phone", true).unwrap();
        let phone = authenticate(&home, &secret).unwrap().unwrap();
        mark_seen(&home, &phone.token_sha256).unwrap();

        revoke(&home, "phone").unwrap();
        assert!(last_seen(&home).unwrap().is_empty());
        // Its connection ends after the revocation.
        mark_seen(&home, &phone.token_sha256).unwrap();
        assert!(last_seen(&home).unwrap().is_empty());
        fs::remove_dir_all(&home).unwrap();
    }
}
