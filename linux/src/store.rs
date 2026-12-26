//! What the app keeps between runs. The logins and the key of this device are
//! credentials and go to the Secret Service (the secret portal inside a Flatpak); the list of
//! machines and the state of the window go to a file of their own. What the
//! user writes is the configuration file's ([`crate::config`]).

use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

use mphant_protocol::hex;
use serde::{Deserialize, Serialize};

use crate::model::Theme;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Saved {
    #[serde(default)]
    pub theme: Theme,
    /// The app's own colours, not the terminal's.
    #[serde(default)]
    pub own_colors: bool,
    #[serde(default)]
    pub machines: Vec<Record>,
    /// Other computers on the network do not see this one.
    #[serde(default)]
    pub hidden: bool,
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

/// Written beside and renamed over the old file, owner-only.
pub fn save(saved: &Saved) -> std::io::Result<()> {
    let path = path();
    let dir = path.parent().expect("the file has a directory");
    fs::create_dir_all(dir)?;
    let temporary = dir.join(".app.json.new");
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&temporary)?;
    file.write_all(&serde_json::to_vec_pretty(saved)?)?;
    file.sync_all()?;
    fs::rename(temporary, path)
}

/// A new machine's identity in this app.
pub fn new_id() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("the system has randomness");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn attributes(id: &str) -> HashMap<&str, &str> {
    HashMap::from([("application", crate::APP_ID), ("machine", id)])
}

fn keyring_error(e: oo7::Error) -> String {
    crate::l10n::tr(
        format!("The keyring is not available: {e}"),
        format!("キーリングを使えません: {e}"),
    )
}

/// The login kept for a machine. Runs on the Tokio runtime, as the others do.
pub async fn login(id: String) -> Result<Option<String>, String> {
    read(&attributes(&id)).await
}

async fn read(attributes: &HashMap<&str, &str>) -> Result<Option<String>, String> {
    let keyring = open().await?;
    let items = keyring
        .search_items(attributes)
        .await
        .map_err(keyring_error)?;
    let Some(item) = items.first() else {
        return Ok(None);
    };
    let secret = item.secret().await.map_err(keyring_error)?;
    Ok(std::str::from_utf8(secret.as_bytes())
        .ok()
        .map(str::to_owned))
}

async fn open() -> Result<oo7::Keyring, String> {
    let keyring = oo7::Keyring::new().await.map_err(keyring_error)?;
    keyring.unlock().await.map_err(keyring_error)?;
    Ok(keyring)
}

/// The key other machines know this device by, made when there is none yet.
pub async fn device_key() -> Result<[u8; 32], String> {
    let attributes = HashMap::from([("application", crate::APP_ID), ("device", "key")]);
    let kept = read(&attributes).await?;
    let kept = kept.and_then(|key| hex::decode(&key)?.try_into().ok());
    if let Some(key) = kept {
        return Ok(key);
    }
    let key = mphant_client::DeviceKey::generate().to_bytes();
    open()
        .await?
        .create_item(
            "Miniphant: key of this computer",
            &attributes,
            hex::encode(&key).as_bytes(),
            true,
        )
        .await
        .map_err(keyring_error)?;
    Ok(key)
}

pub async fn store_login(id: String, name: String, login: String) -> Result<(), String> {
    let label = format!("Miniphant: {name}");
    open()
        .await?
        .create_item(&label, &attributes(&id), login.as_bytes(), true)
        .await
        .map_err(keyring_error)
}

pub async fn remove_login(id: String) -> Result<(), String> {
    let keyring = oo7::Keyring::new().await.map_err(keyring_error)?;
    keyring
        .delete(&attributes(&id))
        .await
        .map_err(keyring_error)
}
