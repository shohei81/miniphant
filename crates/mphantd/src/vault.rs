//! The vault: secrets that apps need and bots must not see.
//!
//! The names of the stored secrets are kept in `vault.json`, so they can be
//! listed without unlocking anything. The secrets themselves go to a
//! [`Backend`].
//!
//! A name is 1 to 64 of `a-z`, `0-9`, `-` and `.`. Names with a dot are the
//! hub's own: `<connector>.<key>` is what a connector was given, and
//! `<connector>.oauth` its sign-in.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::store;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    /// The macOS login keychain. It asks the user before handing an item to
    /// any program other than the one that stored it, so a bot cannot simply
    /// read it.
    #[cfg(target_os = "macos")]
    Keychain,
    /// The desktop's Secret Service (GNOME Keyring, KWallet), reached
    /// through libsecret's `secret-tool`. The secrets are encrypted at rest
    /// with the login password, but any program of the same user may ask
    /// for them while the keyring is unlocked: unlike the Keychain, it does
    /// not tell programs apart.
    #[cfg(target_os = "linux")]
    SecretService,
    /// A file only the owner can read. A bot running as the same user could
    /// read it too; run bots under another account where that matters.
    File,
}

impl Backend {
    /// The keychain on macOS, the file elsewhere. `MPHANT_VAULT=file` forces
    /// the file, for machines without a login session; on Linux,
    /// `MPHANT_VAULT=secret-service` chooses the desktop's keyring. Linux
    /// does not choose it by itself: a server has no keyring, and secrets
    /// stored in one backend are not found in the other.
    pub fn from_env() -> Self {
        let chosen = std::env::var("MPHANT_VAULT");
        #[cfg(target_os = "macos")]
        if chosen.as_deref() != Ok("file") {
            return Self::Keychain;
        }
        #[cfg(target_os = "linux")]
        if chosen.as_deref() == Ok("secret-service") {
            return Self::SecretService;
        }
        let _ = chosen;
        Self::File
    }
}

#[derive(Clone)]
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

/// Whether `name` can name a secret.
pub fn valid_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && !name.starts_with(['-', '.'])
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.')
}

fn check(name: &str) -> Result<()> {
    if !valid_name(name) {
        bail!("secret names are 1 to 64 of a-z, 0-9, `-` and `.`");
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

    /// The attributes that find a secret in the Secret Service: one set per
    /// hub home, so two hubs do not share secrets.
    #[cfg(target_os = "linux")]
    fn attributes(&self, name: &str) -> [std::ffi::OsString; 6] {
        [
            "service".into(),
            "dev.miniphant.vault".into(),
            "home".into(),
            self.home.as_os_str().to_owned(),
            "name".into(),
            name.into(),
        ]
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
            #[cfg(target_os = "linux")]
            Backend::SecretService => {
                let label = format!("Miniphant: {name}");
                let mut args = vec!["store".into(), "--label".into(), label.into()];
                args.extend(self.attributes(name));
                secret_tool(&args, Some(secret.as_bytes()))
                    .context("the Secret Service refused to store the secret")?;
            }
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
            bail!("no secret named `{name}` in the vault");
        }
        match self.backend {
            #[cfg(target_os = "macos")]
            Backend::Keychain => {
                let bytes =
                    security_framework::passwords::get_generic_password(&self.service(), name)
                        .context("the keychain did not release the secret")?;
                String::from_utf8(bytes).context("the secret is not text")
            }
            #[cfg(target_os = "linux")]
            Backend::SecretService => {
                let mut args = vec!["lookup".into()];
                args.extend(self.attributes(name));
                let bytes = secret_tool(&args, None)
                    .context("the Secret Service did not release the secret")?;
                if bytes.is_empty() {
                    bail!("the secret `{name}` is missing from the Secret Service");
                }
                String::from_utf8(bytes).context("the secret is not text")
            }
            Backend::File => self
                .file()?
                .remove(name)
                .context("the secret is missing from vault-secrets.json"),
        }
    }

    /// Whether a secret named `name` is stored. Unlocks nothing.
    pub fn has(&self, name: &str) -> bool {
        self.names().is_ok_and(|names| names.contains(name))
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
            #[cfg(target_os = "linux")]
            Backend::SecretService => {
                let mut args = vec!["clear".into()];
                args.extend(self.attributes(name));
                secret_tool(&args, None)
                    .context("the Secret Service refused to delete the secret")?;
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

/// Runs libsecret's `secret-tool` with `input` on its standard input and
/// returns what it printed. The secret never appears in its arguments,
/// which other users can read.
#[cfg(target_os = "linux")]
fn secret_tool(args: &[std::ffi::OsString], input: Option<&[u8]>) -> Result<Vec<u8>> {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let mut child = Command::new("secret-tool")
        .args(args)
        .stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| match e.kind() {
            ErrorKind::NotFound => anyhow::anyhow!(
                "secret-tool is not installed (Debian and Ubuntu: libsecret-tools; Fedora: libsecret)"
            ),
            _ => anyhow::Error::new(e).context("cannot run secret-tool"),
        })?;
    if let Some(input) = input {
        // Dropped at the end of the statement, which ends the input.
        child
            .stdin
            .take()
            .context("no input to secret-tool")?
            .write_all(input)?;
    }
    let output = child.wait_with_output()?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        bail!("secret-tool failed: {}", said.trim());
    }
    Ok(output.stdout)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    /// Needs `secret-tool` and an unlocked keyring on the session bus, so it
    /// runs only when asked: `cargo test -p mphantd -- --ignored secret_service`.
    #[test]
    #[ignore]
    fn secret_service_keeps_secrets_apart_per_hub() {
        let base = std::env::temp_dir().join(format!("mphantd-vault-{}", std::process::id()));
        let vault = |hub: &str| Vault {
            home: base.join(hub),
            backend: Backend::SecretService,
        };
        let (one, two) = (vault("one"), vault("two"));
        for vault in [&one, &two] {
            fs::create_dir_all(&vault.home).unwrap();
        }
        one.set("openai", "sk-one").unwrap();
        two.set("openai", "sk-two").unwrap();
        assert_eq!(one.get("openai").unwrap(), "sk-one");
        assert_eq!(two.get("openai").unwrap(), "sk-two");
        // Nothing of it is in a file.
        assert!(!one.home.join("vault-secrets.json").exists());

        one.remove("openai").unwrap();
        assert!(one.get("openai").is_err());
        assert_eq!(two.get("openai").unwrap(), "sk-two");
        two.remove("openai").unwrap();
        fs::remove_dir_all(&base).unwrap();
    }
}
