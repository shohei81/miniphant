//! The keys of both sides: what a device signs in with, and what a machine
//! shows it is known by.

use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

use rsa::pkcs1::DecodeRsaPrivateKey;
use rsa::pkcs8::DecodePrivateKey;
use russh::keys::key::safe_rng;
use russh::keys::{Algorithm, HashAlg, PrivateKey, PublicKey};
use ssh_key::LineEnding;
use ssh_key::private::{KeypairData, RsaKeypair};
use zeroize::Zeroizing;

use crate::join;

/// What a device signs in with. Wiped from memory with the last copy.
#[derive(Clone)]
pub enum Auth {
    /// Holds a key that is not locked.
    Key(Arc<PrivateKey>),
    Password(Arc<Zeroizing<String>>),
}

impl fmt::Debug for Auth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Key(_) => "Key",
            Self::Password(_) => "Password",
        })
    }
}

impl Auth {
    /// A private key as [`public_key`] reads it. Unlocking one takes a moment,
    /// by design.
    pub fn key(text: String, passphrase: Option<String>) -> Result<Self, KeyError> {
        let text = Zeroizing::new(text);
        let passphrase = passphrase.map(Zeroizing::new);
        let key = unlock(read(&text)?, passphrase.as_ref().map(|p| p.as_str()))?;
        Ok(Self::Key(Arc::new(key)))
    }

    pub fn password(password: String) -> Self {
        Self::Password(Arc::new(Zeroizing::new(password)))
    }

    /// Whether both let the same one in.
    pub(super) fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Key(a), Self::Key(b)) => a.public_key().key_data() == b.public_key().key_data(),
            (Self::Password(a), Self::Password(b)) => a == b,
            _ => false,
        }
    }
}

/// Why a private key cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyError {
    /// The text is no private key.
    NotAKey,
    /// The key is locked with a passphrase, and none was given.
    Locked,
    /// The passphrase does not open the key.
    WrongPassphrase,
    /// A key in a form, or of a kind, that is not read here.
    Unsupported,
}

impl fmt::Display for KeyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotAKey => "this is not a private key",
            Self::Locked => "the key is locked with a passphrase",
            Self::WrongPassphrase => "the passphrase does not open the key",
            Self::Unsupported => {
                "this kind of key cannot be used; `ssh-keygen -p -f <file>` writes one in OpenSSH's own form"
            }
        })
    }
}

impl std::error::Error for KeyError {}

/// Makes an Ed25519 key and returns its private half in OpenSSH's form.
/// `comment` tells it from others in `authorized_keys`: the device's name.
pub fn generate_key(comment: &str) -> Zeroizing<String> {
    let mut key = PrivateKey::random(&mut safe_rng(), Algorithm::Ed25519)
        .expect("the system has randomness for a key");
    key.set_comment(comment.split_whitespace().collect::<Vec<_>>().join(" "));
    key.to_openssh(LineEnding::LF)
        .expect("a new key can be written down")
}

/// The public half of a private key, locked or not, as a line of
/// `authorized_keys`. Reads OpenSSH's form, as `ssh-keygen` writes it, and RSA
/// keys in PEM, as cloud providers hand them out.
pub fn public_key(text: String) -> Result<String, KeyError> {
    read(&Zeroizing::new(text))?
        .public_key()
        .to_openssh()
        .map_err(|_| KeyError::Unsupported)
}

/// What to run on a machine, in any shell there, so that it lets in the key
/// whose public half is `line`.
pub fn authorize_command(line: &str) -> String {
    format!(
        "umask 077; mkdir -p ~/.ssh; printf '\\n%s\\n' {} >> ~/.ssh/authorized_keys",
        join::quote(line.trim())
    )
}

fn read(text: &str) -> Result<PrivateKey, KeyError> {
    let text = text.trim();
    let label = text
        .strip_prefix("-----BEGIN ")
        .and_then(|rest| rest.split_once("-----"))
        .map(|(label, _)| label);
    let rsa = match label {
        Some("OPENSSH PRIVATE KEY") => {
            return PrivateKey::from_openssh(text).map_err(|error| match error {
                ssh_key::Error::AlgorithmUnknown | ssh_key::Error::AlgorithmUnsupported { .. } => {
                    KeyError::Unsupported
                }
                _ => KeyError::NotAKey,
            });
        }
        Some("RSA PRIVATE KEY") => rsa::PrivateKey::from_pkcs1_pem(text).ok(),
        Some("PRIVATE KEY") => rsa::PrivateKey::from_pkcs8_pem(text).ok(),
        Some(label) if label.ends_with("PRIVATE KEY") => None,
        _ if text.starts_with("PuTTY-User-Key-File-") => None,
        _ => return Err(KeyError::NotAKey),
    };
    rsa.and_then(|key| RsaKeypair::try_from(key).ok())
        .and_then(|key| PrivateKey::new(KeypairData::Rsa(key), "").ok())
        .ok_or(KeyError::Unsupported)
}

fn unlock(key: PrivateKey, passphrase: Option<&str>) -> Result<PrivateKey, KeyError> {
    if !key.is_encrypted() {
        // A hardware key's file holds only a handle to it.
        return match key.key_data() {
            KeypairData::Ed25519(_) | KeypairData::Rsa(_) => Ok(key),
            _ => Err(KeyError::Unsupported),
        };
    }
    let passphrase = passphrase.ok_or(KeyError::Locked)?;
    let key = key.decrypt(passphrase).map_err(|error| match error {
        ssh_key::Error::Crypto => KeyError::WrongPassphrase,
        _ => KeyError::Unsupported,
    })?;
    unlock(key, None)
}

/// The key a machine shows, or is known by. Written as `ssh-keyscan` does it,
/// without the host: `ssh-ed25519 AAAA…`.
#[derive(Clone, PartialEq, Eq)]
pub struct HostKey(Arc<PublicKey>);

impl HostKey {
    /// As `ssh` and `ssh-keygen -l` show it: `SHA256:…`.
    pub fn fingerprint(&self) -> String {
        self.0.fingerprint(HashAlg::Sha256).to_string()
    }

    /// Whether signatures by `algorithm` are this key's.
    pub(super) fn is_of(&self, algorithm: &Algorithm) -> bool {
        match (self.0.algorithm(), algorithm) {
            (Algorithm::Rsa { .. }, Algorithm::Rsa { .. }) => true,
            (own, algorithm) => own == *algorithm,
        }
    }
}

impl From<PublicKey> for HostKey {
    fn from(key: PublicKey) -> Self {
        Self(Arc::new(PublicKey::new(key.key_data().clone(), "")))
    }
}

impl fmt::Display for HostKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.to_openssh().map_err(|_| fmt::Error)?)
    }
}

impl fmt::Debug for HostKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.fingerprint())
    }
}

impl FromStr for HostKey {
    type Err = KeyError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        PublicKey::from_openssh(text.trim())
            .map(Self::from)
            .map_err(|_| KeyError::NotAKey)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_key_has_a_public_half_that_names_its_device() {
        let key = generate_key("Shohei's\niPhone");
        let line = public_key(key.to_string()).unwrap();
        assert!(line.starts_with("ssh-ed25519 AAAA"), "{line}");
        assert!(line.ends_with(" Shohei's iPhone"), "{line}");
        assert_ne!(*key, *generate_key("Shohei's iPhone"));
        let auth = Auth::key(key.to_string(), None).unwrap();
        assert_eq!(format!("{auth:?}"), "Key");
        assert_eq!(
            format!("{:?}", Auth::password("hunter2".into())),
            "Password"
        );
        assert_eq!(
            authorize_command("ssh-ed25519 AAAA it's"),
            "umask 077; mkdir -p ~/.ssh; printf '\\n%s\\n' 'ssh-ed25519 AAAA it'\\''s' >> ~/.ssh/authorized_keys"
        );
    }

    #[test]
    fn what_is_no_usable_key_says_which_way() {
        for (text, error) in [
            ("", KeyError::NotAKey),
            ("ssh-ed25519 AAAA", KeyError::NotAKey),
            (
                "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----",
                KeyError::NotAKey,
            ),
            ("PuTTY-User-Key-File-3: ssh-ed25519", KeyError::Unsupported),
            (
                "-----BEGIN EC PRIVATE KEY-----\nAAAA\n-----END EC PRIVATE KEY-----",
                KeyError::Unsupported,
            ),
        ] {
            assert_eq!(public_key(text.into()), Err(error), "{text}");
        }
    }

    #[test]
    fn a_host_key_is_kept_as_a_line_and_known_by_its_fingerprint() {
        let line =
            "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIDFBz3kZ2xBdcCEXI3WbwX5rtRF9y2bV1b2pzD5V1b8m";
        let key: HostKey = format!("{line} root@box\n").parse().unwrap();
        assert_eq!(key.to_string(), line);
        assert!(key.fingerprint().starts_with("SHA256:"));
        assert!("SHA256:abc".parse::<HostKey>().is_err());
    }
}
