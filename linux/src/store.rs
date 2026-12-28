//! What the app keeps between runs. The logins and the key of this device are
//! credentials, each a file of its own ([`Logins`]); the list of machines and
//! the state of the window go to another one. What the user writes is the
//! configuration file's ([`crate::config`]).

use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use mphant_protocol::hex;
use serde::{Deserialize, Serialize};

use crate::model::Tells;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Saved {
    #[serde(default)]
    pub machines: Vec<Record>,
    /// Other computers on the network do not see this one.
    #[serde(default = "yes")]
    pub hidden: bool,
    /// The app does not ask by itself whether there is a newer one.
    #[serde(default)]
    pub updates_off: bool,
    /// When it was last told, in seconds since the Unix epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updates_checked: Option<u64>,
    #[serde(default)]
    pub tells: Tells,
    /// The page of the first start was finished.
    #[serde(default)]
    pub welcomed: bool,
    /// What the app wore of Ghostty's configuration before it had a look of its
    /// own is written down.
    #[serde(default)]
    pub own_look: bool,
    /// The width the user dragged the sidebar to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidebar_width: Option<i32>,
    /// The window's size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<(i32, i32)>,
    /// The tabs and windows, as `Desk::save` wrote them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desk: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Record {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    /// What the machine calls itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hub_name: Option<String>,
    /// When it last answered, in seconds since the Unix epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answered: Option<u64>,
    /// The host of the SSH configuration it is reached through.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh: Option<String>,
    /// The fingerprint of its hub's certificate, hex: what it is known by
    /// when its login is gone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hub: Option<String>,
    /// It is this computer.
    #[serde(default)]
    pub here: bool,
    /// Its sessions do not show in this app.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub away: bool,
}

fn yes() -> bool {
    true
}

impl Default for Saved {
    fn default() -> Self {
        serde_json::from_str("{}").expect("every field has a default")
    }
}

fn path() -> PathBuf {
    gtk::glib::user_config_dir()
        .join("miniphant")
        .join("app.json")
}

pub fn load() -> Saved {
    fs::read(path())
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn save(saved: &Saved) -> io::Result<()> {
    let path = path();
    fs::create_dir_all(path.parent().expect("the file has a directory"))?;
    write(&path, &serde_json::to_vec_pretty(saved)?)
}

/// Written beside and renamed over the old file, for the user alone.
fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let name = path.file_name().expect("a file").to_string_lossy();
    let temporary = path.with_file_name(format!(".{name}.new"));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&temporary)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(temporary, path)
}

/// A new machine's identity in this app.
pub fn new_id() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("the system has randomness");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The logins of the machines and the key of this computer: whoever has them
/// is this device. Each is a file only the user can read, in a folder only
/// the user can enter, as SSH keeps its keys.
#[derive(Clone)]
pub struct Logins {
    folder: PathBuf,
}

/// The file of the key other machines know this device by. No machine's id
/// has a dash.
const DEVICE_KEY: &str = "device-key";
/// The same of what the user's devices know of each other, with the key this
/// one signs with.
pub const CIRCLE: &str = "device-circle";

impl Saved {
    /// There was an app here before that wrote it.
    pub fn was_used(&self) -> bool {
        self.welcomed || self.desk.is_some() || !self.machines.is_empty()
    }
}

impl Logins {
    /// Those of this app: in its data folder, which a Flatpak has for itself.
    pub fn new() -> Self {
        Self {
            folder: gtk::glib::user_data_dir().join("miniphant/logins"),
        }
    }

    /// The login kept for a machine.
    pub fn login(&self, id: &str) -> Result<Option<String>, String> {
        match fs::read_to_string(self.folder.join(id)) {
            Ok(text) => Ok(Some(text)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(self.failed(&e)),
        }
    }

    pub fn store(&self, id: &str, login: &str) -> Result<(), String> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.folder)
            // One that was there before may be open to others.
            .and_then(|()| fs::set_permissions(&self.folder, fs::Permissions::from_mode(0o700)))
            .and_then(|()| write(&self.folder.join(id), login.as_bytes()))
            .map_err(|e| self.failed(&e))
    }

    pub fn remove(&self, id: &str) -> Result<(), String> {
        match fs::remove_file(self.folder.join(id)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(self.failed(&e)),
            _ => Ok(()),
        }
    }

    /// The key other machines know this device by, made when there is none
    /// yet.
    pub fn device_key(&self) -> Result<[u8; 32], String> {
        let kept = self.login(DEVICE_KEY)?;
        if let Some(key) = kept.and_then(|key| hex::decode(key.trim())?.try_into().ok()) {
            return Ok(key);
        }
        let key = mphant_client::DeviceKey::generate().to_bytes();
        self.store(DEVICE_KEY, &hex::encode(&key))?;
        Ok(key)
    }

    fn failed(&self, e: &io::Error) -> String {
        crate::hub::system(e);
        let folder = self.folder.display();
        crate::l10n::tr(
            format!("Make {folder} readable and writable: it has the logins."),
            format!("ログインを保存する{folder}を読み書きできるようにしてください。"),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own for a test, gone at its end.
    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            Self(std::env::temp_dir().join(format!("miniphant-{}", new_id())))
        }

        fn logins(&self) -> Logins {
            Logins {
                folder: self.0.join("data/logins"),
            }
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn a_login_is_kept_for_the_user_alone_until_it_is_removed() {
        let folder = Folder::new();
        let logins = folder.logins();
        assert_eq!(logins.login("a"), Ok(None));
        logins.store("a", "first").unwrap();
        logins.store("a", "second").unwrap();
        logins.store("b", "other").unwrap();
        assert_eq!(logins.login("a"), Ok(Some("second".into())));
        assert_eq!(mode(&logins.folder), 0o700);
        assert_eq!(mode(&logins.folder.join("a")), 0o600);
        assert_eq!(fs::read_dir(&logins.folder).unwrap().count(), 2);
        logins.remove("a").unwrap();
        logins.remove("a").unwrap();
        assert_eq!(logins.login("a"), Ok(None));
        assert_eq!(logins.login("b"), Ok(Some("other".into())));
    }

    #[test]
    fn a_folder_open_to_others_is_closed() {
        let folder = Folder::new();
        let logins = folder.logins();
        fs::create_dir_all(&logins.folder).unwrap();
        fs::set_permissions(&logins.folder, fs::Permissions::from_mode(0o755)).unwrap();
        logins.store("a", "x").unwrap();
        assert_eq!(mode(&logins.folder), 0o700);
    }

    #[test]
    fn this_computer_stays_the_same_device() {
        let folder = Folder::new();
        let key = folder.logins().device_key().unwrap();
        assert_eq!(folder.logins().device_key(), Ok(key));
        // One that cannot be read is no reason to become another device.
        let unreadable = folder.logins().folder.join(DEVICE_KEY);
        fs::remove_file(&unreadable).unwrap();
        fs::create_dir(&unreadable).unwrap();
        assert!(folder.logins().device_key().is_err());
    }

    #[test]
    fn what_an_earlier_version_kept_is_read() {
        let kept = r#"{"theme":"dark","machines":[{"id":"ab","hub_name":"studio"}],"desk":"{}"}"#;
        let saved: Saved = serde_json::from_str(kept).unwrap();
        assert_eq!(saved.machines[0].hub_name.as_deref(), Some("studio"));
        assert!(!saved.machines[0].here && saved.machines[0].hub.is_none());
        assert!(saved.was_used() && !saved.own_look);
        assert!(!Saved::default().was_used());
    }
}
