//! What the app keeps between runs. Pairing links are credentials and go to
//! the Secret Service (the secret portal inside a Flatpak); the list of
//! machines and the choices made in the app go to a file of their own.

use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::model::{BotRef, SessionRef, Tab, Theme};
use crate::sidepane::SidePane;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Saved {
    #[serde(default)]
    pub theme: Theme,
    #[serde(default)]
    pub tab: Tab,
    #[serde(default)]
    pub machines: Vec<Record>,
    #[serde(default)]
    pub session: Option<SessionRef>,
    #[serde(default)]
    pub bot: Option<BotRef>,
    /// The width the user dragged the sidebar to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidebar_width: Option<i32>,
    /// Each session's right pane.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub side_panes: Vec<(SessionRef, SidePane)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Record {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    /// The relay chosen for the machine in the app, over its hub's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay: Option<String>,
    /// The folders sessions were opened in from this app, most recent first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folders: Vec<String>,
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
    format!("The keyring is not available: {e}")
}

/// The pairing link kept for a machine. Runs on the Tokio runtime.
pub async fn link(id: String) -> Result<Option<String>, String> {
    let keyring = oo7::Keyring::new().await.map_err(keyring_error)?;
    keyring.unlock().await.map_err(keyring_error)?;
    let items = keyring
        .search_items(&attributes(&id))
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

pub async fn store_link(id: String, name: String, link: String) -> Result<(), String> {
    let keyring = oo7::Keyring::new().await.map_err(keyring_error)?;
    keyring.unlock().await.map_err(keyring_error)?;
    let label = format!("Miniphant pairing: {name}");
    keyring
        .create_item(&label, &attributes(&id), link.as_bytes(), true)
        .await
        .map_err(keyring_error)
}

pub async fn remove_link(id: String) -> Result<(), String> {
    let keyring = oo7::Keyring::new().await.map_err(keyring_error)?;
    keyring
        .delete(&attributes(&id))
        .await
        .map_err(keyring_error)
}
