//! Paired devices. Each device holds a bearer secret; the hub stores only its
//! SHA-256, so reading the file does not let anyone connect.
//!
//! When each device was last connected is kept apart, in
//! `devices-seen.json`: the hub rereads the registry whenever it changes, to
//! drop the connections of revoked devices.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use mphant_protocol::ask::shown_name;
use mphant_protocol::login::{Enroll, MAX_KEYS};
use mphant_protocol::{DeviceInfo, DeviceKind, hex};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::store;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Device {
    pub name: String,
    pub token_sha256: String,
    /// May start, type into and end sessions. Without it the device can only
    /// look.
    pub control: bool,
    /// Got its login over SSH (`mphd join`), and gets another the same way.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub joined: bool,
    #[serde(default)]
    pub kind: DeviceKind,
    /// Its system, as it said when it was paired.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
    /// The keys it comes with from other machines, in hex. One without comes
    /// from this machine only, over SSH or because it is here.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<String>,
    /// The hub on its own computer, as it says: [`DeviceInfo::machine`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own_hub: Option<String>,
}

/// Who may connect: the digests of the devices' secrets, and by the keys of
/// those on other machines, whose digest is whose.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Paired {
    pub digests: HashSet<String>,
    pub peers: HashMap<[u8; 32], String>,
}

/// What the names of bots' logins started with.
const BOT: &str = "bot:";

fn path(home: &Path) -> PathBuf {
    home.join("devices.json")
}

pub(crate) fn digest(secret: &str) -> String {
    hex::encode(&Sha256::digest(secret.as_bytes()))
}

/// The paired devices. The logins of bots, which hubs before protocol 17
/// kept among them, are left out: they would open more to whoever finds one
/// than they ever did, so they are refused, and gone from the file with the
/// next change to it.
pub fn list(home: &Path) -> Result<Vec<Device>> {
    let path = path(home);
    let mut devices: Vec<Device> = match fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .with_context(|| format!("{} is not valid", path.display()))?,
        Err(e) if e.kind() == ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e).with_context(|| format!("cannot read {}", path.display())),
    };
    devices.retain(|device| !device.name.starts_with(BOT));
    Ok(devices)
}

fn save(home: &Path, devices: &[Device]) -> Result<()> {
    store::write_private(&path(home), &serde_json::to_vec_pretty(devices)?)
}

/// Holds the registry for one read, change and rewrite, across the hub and
/// `mphd join`/`revoke`, so that two changes at once both stay. Released
/// when dropped.
fn lock(home: &Path) -> Result<fs::File> {
    store::lock(&home.join("devices.lock"))
}

/// Refuses a device name that would read as an option on a command line, or
/// as the login of a bot, which [`list`] leaves out.
pub fn check_name(name: &str) -> Result<()> {
    if name.is_empty() || name.starts_with('-') {
        bail!("a device name cannot be empty or start with `-`");
    }
    if name.starts_with(BOT) {
        bail!("a device name cannot start with `{BOT}`");
    }
    Ok(())
}

/// Pairs the device that came with the key `peer` and an invitation. Returns
/// it as it is kept and its secret, which cannot be shown again. One
/// that was paired gets another login in place of the one it had, and keeps
/// the name it has here.
pub fn enroll(
    home: &Path,
    peer: [u8; 32],
    asks: &Enroll,
    control: bool,
) -> Result<(Device, String)> {
    let peer = hex::encode(&peer);
    let _held = lock(home)?;
    let mut devices = list(home)?;
    let before = devices.iter().position(|d| d.keys.contains(&peer));
    let (name, own_hub) = match before {
        Some(before) => {
            let before = devices.remove(before);
            (before.name, before.own_hub)
        }
        None => {
            let asked = shown_name(&asks.name).filter(|name| check_name(name).is_ok());
            let name = asked.unwrap_or_else(|| {
                let kind = match asks.kind {
                    DeviceKind::Phone => "Phone",
                    DeviceKind::Tablet => "Tablet",
                    DeviceKind::Computer => "Computer",
                };
                kind.to_owned()
            });
            (free_name(&devices, name), None)
        }
    };
    // Its other keys are only its word: one that is another device's stays
    // that one's.
    let mut keys = vec![peer];
    for key in &asks.keys {
        let taken = |key| keys.contains(key) || devices.iter().any(|d| d.keys.contains(key));
        if keys.len() < MAX_KEYS && key_of(key).is_some() && !taken(key) {
            keys.push(key.clone());
        }
    }
    let secret = new_secret()?;
    let device = Device {
        name,
        token_sha256: digest(&secret),
        control,
        joined: false,
        kind: asks.kind,
        platform: asks.platform.as_deref().and_then(shown_name),
        keys,
        own_hub,
    };
    devices.push(device.clone());
    save(home, &devices)?;
    Ok((device, secret))
}

/// `name`, or with the first number behind it that makes it nobody else's.
fn free_name(devices: &[Device], name: String) -> String {
    let taken = |name: &str| devices.iter().any(|d| d.name == name);
    if !taken(&name) {
        return name;
    }
    (2..)
        .map(|n| format!("{name} {n}"))
        .find(|name| !taken(name))
        .expect("there are more numbers than devices")
}

pub(crate) fn key_of(text: &str) -> Option<[u8; 32]> {
    hex::decode(text)?.try_into().ok()
}

fn new_secret() -> Result<String> {
    let mut secret = [0u8; 32];
    getrandom::fill(&mut secret).context("no system randomness")?;
    Ok(hex::encode(&secret))
}

/// Registers a device that came over SSH and returns its secret, in place of
/// the one it got that way before. A device that was paired keeps its login:
/// another that happens to have its name must not end it.
pub fn join(home: &Path, name: &str, kind: DeviceKind, control: bool) -> Result<String> {
    check_name(name)?;
    let _held = lock(home)?;
    let mut devices = list(home)?;
    if devices.iter().any(|d| d.name == name && !d.joined) {
        bail!(
            "a device named `{name}` is paired with this machine already; use another name, or end that pairing first"
        );
    }
    devices.retain(|d| d.name != name);
    let secret = new_secret()?;
    devices.push(Device {
        name: name.to_owned(),
        token_sha256: digest(&secret),
        control,
        joined: true,
        kind,
        platform: None,
        keys: Vec::new(),
        own_hub: None,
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

/// Keeps what the device with this digest says of the hub on its own
/// computer. One that is not in the registry, as `mphd` itself, is on this
/// one.
pub fn set_own_hub(home: &Path, token_sha256: &str, hub: Option<String>) -> Result<()> {
    if hub.as_deref().is_some_and(|hub| key_of(hub).is_none()) {
        bail!("that is no hub's fingerprint");
    }
    let _held = lock(home)?;
    let mut devices = list(home)?;
    let mut all = devices.iter_mut();
    match all.find(|d| d.token_sha256 == token_sha256 && d.own_hub != hub) {
        Some(device) => device.own_hub = hub,
        None => return Ok(()),
    }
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

/// Who may connect, for dropping the connections of whoever may not any more.
pub fn paired(home: &Path) -> Result<Paired> {
    let mut paired = Paired::default();
    for device in list(home)? {
        for key in device.keys.iter().filter_map(|key| key_of(key)) {
            paired.peers.insert(key, device.token_sha256.clone());
        }
        paired.digests.insert(device.token_sha256);
    }
    Ok(paired)
}

/// The devices as an app lists them to the one with the digest `this`;
/// `connected` tells which are, by theirs.
pub fn info(home: &Path, this: &str, connected: impl Fn(&str) -> bool) -> Result<Vec<DeviceInfo>> {
    let seen = last_seen(home)?;
    let info = |device: Device| DeviceInfo {
        last_seen: seen.get(&device.token_sha256).copied(),
        connected: connected(&device.token_sha256),
        this: device.token_sha256 == this,
        // Any of its processes may have come first here.
        id: device.keys.iter().min().map(|key| digest(key)),
        machine: device.own_hub,
        name: device.name,
        kind: device.kind,
        platform: device.platform,
        control: device.control,
    };
    Ok(list(home)?.into_iter().map(info).collect())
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

    const PHONE: DeviceKind = DeviceKind::Phone;

    fn asks(name: &str) -> Enroll {
        Enroll {
            name: name.into(),
            kind: PHONE,
            platform: Some("iOS".into()),
            keys: Vec::new(),
        }
    }

    #[test]
    fn a_name_that_is_taken_or_none_gets_one_that_is_free() {
        let home = home("names");
        let named =
            |peer: u8, name: &str| enroll(&home, [peer; 32], &asks(name), true).unwrap().0.name;
        assert_eq!(named(1, "iPhone"), "iPhone");
        assert_eq!(named(2, "iPhone"), "iPhone 2");
        assert_eq!(named(3, " iPhone\n"), "iPhone 3");
        for (peer, odd) in [(4, ""), (5, "--help"), (6, "bot:mail")] {
            assert!(named(peer, odd).starts_with("Phone"), "{odd}");
        }
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_device_that_enrolls_again_gets_another_login_and_no_second_entry() {
        let home = home("again");
        let (_, first) = enroll(&home, [1; 32], &asks("iPhone"), true).unwrap();
        rename(&home, "iPhone", "pocket").unwrap();
        let (device, second) = enroll(&home, [1; 32], &asks("iPhone"), false).unwrap();
        assert_eq!(device.name, "pocket");
        assert!(authenticate(&home, &first).unwrap().is_none());
        assert!(!authenticate(&home, &second).unwrap().unwrap().control);
        assert_eq!(list(&home).unwrap().len(), 1);
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_device_brings_its_own_further_keys_and_not_anothers() {
        let home = home("keys");
        enroll(&home, [1; 32], &asks("phone"), true).unwrap();
        let mut mph = asks("mph");
        mph.keys = [1, 2, 3].map(|n| hex::encode(&[n; 32])).to_vec();
        mph.keys.push("no key".into());
        enroll(&home, [2; 32], &mph, true).unwrap();
        let devices = list(&home).unwrap();
        assert_eq!(devices[1].keys, [2, 3].map(|n| hex::encode(&[n; 32])));
        // Another of its processes is the same device.
        enroll(&home, [3; 32], &mph, true).unwrap();
        assert_eq!(list(&home).unwrap().len(), 2);
        assert_eq!(super::paired(&home).unwrap().peers.len(), 3);
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_device_that_joins_again_gets_a_new_login_and_ends_no_other() {
        let home = home("join");
        let (_, paired) = enroll(&home, [1; 32], &asks("tablet"), true).unwrap();
        let error = join(&home, "tablet", PHONE, true).unwrap_err().to_string();
        assert!(error.contains("is paired"), "{error}");
        assert!(authenticate(&home, &paired).unwrap().is_some());

        let first = join(&home, "phone", PHONE, true).unwrap();
        let second = join(&home, "phone", PHONE, false).unwrap();
        assert!(authenticate(&home, &first).unwrap().is_none());
        assert!(!authenticate(&home, &second).unwrap().unwrap().control);
        assert_eq!(list(&home).unwrap().len(), 2);
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_renamed_device_keeps_its_secret_and_last_connection() {
        let home = home("rename");
        let secret = join(&home, "phone", PHONE, false).unwrap();
        join(&home, "tablet", PHONE, true).unwrap();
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
    fn a_rename_onto_a_taken_or_odd_name_or_of_no_device_is_refused() {
        let home = home("refused");
        join(&home, "phone", PHONE, true).unwrap();
        join(&home, "tablet", PHONE, true).unwrap();
        for (from, to, said) in [
            ("phone", "tablet", "already paired"),
            ("phone", "-x", "cannot be empty"),
            ("phone", "", "cannot be empty"),
            ("phone", "bot:mail", "cannot start with `bot:`"),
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
    fn the_login_of_a_bot_opens_nothing_and_goes_with_the_next_change() {
        let home = home("bots");
        let secret = join(&home, "mail", PHONE, true).unwrap();
        // As a hub that kept bots wrote it.
        let kept = fs::read_to_string(path(&home)).unwrap();
        fs::write(path(&home), kept.replace("\"mail\"", "\"bot:mail\"")).unwrap();

        assert!(authenticate(&home, &secret).unwrap().is_none());
        assert_eq!(super::paired(&home).unwrap(), Paired::default());
        let phone = join(&home, "phone", PHONE, true).unwrap();
        assert!(authenticate(&home, &phone).unwrap().is_some());
        let kept = fs::read_to_string(path(&home)).unwrap();
        assert!(!kept.contains("bot:"), "{kept}");
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_device_is_the_same_one_on_every_machine_whichever_key_it_came_with() {
        let ids = ["here", "there"].map(|machine| {
            let home = home(machine);
            let peer = if machine == "here" { 2 } else { 3 };
            let mut mph = asks("mph");
            mph.keys = [2, 3].map(|n| hex::encode(&[n; 32])).to_vec();
            let (device, _) = enroll(&home, [peer; 32], &mph, true).unwrap();
            enroll(&home, [9; 32], &asks("other"), true).unwrap();
            let own = "ab".repeat(32);
            set_own_hub(&home, &device.token_sha256, Some(own.clone())).unwrap();
            assert!(set_own_hub(&home, &device.token_sha256, Some("ab".into())).is_err());
            // Paired anew, it does not have to say it again.
            enroll(&home, [peer; 32], &mph, true).unwrap();
            let listed = info(&home, "", |_| false).unwrap();
            let (mine, other): (Vec<_>, Vec<_>) = listed.iter().partition(|d| d.name == "mph");
            assert_eq!(mine[0].machine, Some(own));
            assert_ne!(mine[0].id, other[0].id);
            fs::remove_dir_all(&home).unwrap();
            mine[0].id.clone().unwrap()
        });
        assert_eq!(ids[0], ids[1]);
    }

    #[test]
    fn a_revoked_device_is_not_seen_again() {
        let home = home("revoked");
        let secret = join(&home, "phone", PHONE, true).unwrap();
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
