//! Paired devices. Each device holds a bearer token; the hub stores only its
//! SHA-256, so reading the file does not let anyone connect.

use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Serialize, Deserialize)]
struct Device {
    name: String,
    token_sha256: String,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn digest(token: &str) -> String {
    hex(&Sha256::digest(token.as_bytes()))
}

fn home() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("MPHANT_HOME") {
        return Ok(dir.into());
    }
    let home = std::env::var_os("HOME").context("HOME is not set")?;
    Ok(PathBuf::from(home).join(".mphant"))
}

fn load() -> Result<Vec<Device>> {
    let path = home()?.join("devices.json");
    match fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .with_context(|| format!("{} is not valid", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
    }
}

/// Replaces the file atomically; it is readable by the owner only.
fn save(devices: &[Device]) -> Result<()> {
    let dir = home()?;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)?;
    let tmp = dir.join("devices.json.tmp");
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)?;
    file.write_all(&serde_json::to_vec_pretty(devices)?)?;
    file.sync_all()?;
    fs::rename(&tmp, dir.join("devices.json"))?;
    Ok(())
}

/// Registers a device and returns its token. The token cannot be shown again.
pub fn pair(name: &str) -> Result<String> {
    let mut devices = load()?;
    if devices.iter().any(|d| d.name == name) {
        bail!("a device named `{name}` is already paired; revoke it first");
    }
    let mut secret = [0u8; 32];
    getrandom::fill(&mut secret).context("no system randomness")?;
    let token = format!("mph_{}", hex(&secret));
    devices.push(Device {
        name: name.to_owned(),
        token_sha256: digest(&token),
    });
    save(&devices)?;
    Ok(token)
}

pub fn revoke(name: &str) -> Result<()> {
    let mut devices = load()?;
    let before = devices.len();
    devices.retain(|d| d.name != name);
    if devices.len() == before {
        bail!("no device named `{name}`");
    }
    save(&devices)
}

pub fn names() -> Result<Vec<String>> {
    Ok(load()?.into_iter().map(|d| d.name).collect())
}

/// Name of the device this token belongs to, if any.
pub fn authenticate(token: &str) -> Result<Option<String>> {
    let wanted = digest(token);
    Ok(load()?
        .into_iter()
        .find(|d| d.token_sha256 == wanted)
        .map(|d| d.name))
}
