//! The vault: secrets that apps need and bots must not see.
//!
//! The names of the stored secrets are kept in `vault.json`, so they can be
//! listed without unlocking anything. The secrets themselves go to a
//! [`Backend`].

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::bots::valid_name;
use crate::store;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    /// The macOS login keychain. It asks the user before handing an item to
    /// any program other than the one that stored it, so a bot cannot simply
    /// read it.
    #[cfg(target_os = "macos")]
    Keychain,
    /// A file only the owner can read. A bot running as the same user could
    /// read it too; run bots under another account where that matters.
    File,
}

impl Backend {
    /// The keychain on macOS, the file elsewhere. `MPHANT_VAULT=file` forces
    /// the file, for machines without a login session.
    pub fn from_env() -> Self {
        #[cfg(target_os = "macos")]
        if std::env::var("MPHANT_VAULT").as_deref() != Ok("file") {
            return Self::Keychain;
        }
        Self::File
    }
}

pub struct Vault {
    pub home: PathBuf,
    pub backend: Backend,
}

fn read_json<T: serde::de::DeserializeOwned + Default>(path: &Path) -> Result<T> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .with_context(|| format!("{} is not valid", path.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
    }
}

fn check(name: &str) -> Result<()> {
    if !valid_name(name) {
        bail!("secret names are 1 to 32 of a-z, 0-9 and `-`");
    }
    Ok(())
}

impl Vault {
    fn names_path(&self) -> PathBuf {
        self.home.join("vault.json")
    }

    fn secrets_path(&self) -> PathBuf {
        self.home.join("vault-secrets.json")
    }

    /// One keychain service per hub home, so two hubs do not share secrets.
    #[cfg(target_os = "macos")]
    fn service(&self) -> String {
        format!("dev.miniphant.vault:{}", self.home.display())
    }

    pub fn names(&self) -> Result<BTreeSet<String>> {
        read_json(&self.names_path())
    }

    fn save_names(&self, names: &BTreeSet<String>) -> Result<()> {
        store::write_private(&self.names_path(), &serde_json::to_vec(names)?)
    }

    fn file(&self) -> Result<BTreeMap<String, String>> {
        read_json(&self.secrets_path())
    }

    fn save_file(&self, secrets: &BTreeMap<String, String>) -> Result<()> {
        store::write_private(&self.secrets_path(), &serde_json::to_vec(secrets)?)
    }

    pub fn set(&self, name: &str, secret: &str) -> Result<()> {
        check(name)?;
        if secret.is_empty() {
            bail!("the secret is empty");
        }
        match self.backend {
            #[cfg(target_os = "macos")]
            Backend::Keychain => security_framework::passwords::set_generic_password(
                &self.service(),
                name,
                secret.as_bytes(),
            )
            .context("the keychain refused to store the secret")?,
            Backend::File => {
                let mut secrets = self.file()?;
                secrets.insert(name.to_owned(), secret.to_owned());
                self.save_file(&secrets)?;
            }
        }
        let mut names = self.names()?;
        names.insert(name.to_owned());
        self.save_names(&names)
    }

    pub fn get(&self, name: &str) -> Result<String> {
        check(name)?;
        if !self.names()?.contains(name) {
            bail!("no secret named `{name}` in the vault; add it with `mphantd vault set {name}`");
        }
        match self.backend {
            #[cfg(target_os = "macos")]
            Backend::Keychain => {
                let bytes =
                    security_framework::passwords::get_generic_password(&self.service(), name)
                        .context("the keychain did not release the secret")?;
                String::from_utf8(bytes).context("the secret is not text")
            }
            Backend::File => self
                .file()?
                .remove(name)
                .context("the secret is missing from vault-secrets.json"),
        }
    }

    pub fn remove(&self, name: &str) -> Result<()> {
        check(name)?;
        let mut names = self.names()?;
        if !names.remove(name) {
            bail!("no secret named `{name}` in the vault");
        }
        match self.backend {
            #[cfg(target_os = "macos")]
            Backend::Keychain => {
                security_framework::passwords::delete_generic_password(&self.service(), name)
                    .context("the keychain refused to delete the secret")?;
            }
            Backend::File => {
                let mut secrets = self.file()?;
                secrets.remove(name);
                self.save_file(&secrets)?;
            }
        }
        self.save_names(&names)
    }
}
