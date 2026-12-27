//! Where the host of a home is found.
//!
//! A host may be older or newer than the hub that looks for it, so nothing
//! here can change once released: not the names, not what they mean.

use std::fs::{self, DirBuilder, File, OpenOptions, Permissions, TryLockError};
use std::io::{ErrorKind, Write};
use std::mem::{offset_of, size_of};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

pub(crate) struct Place {
    folder: PathBuf,
    /// Only its owner can connect.
    pub(crate) socket: PathBuf,
}

impl Place {
    /// None when no host ever ran for `home`.
    pub(crate) fn find(home: &Path) -> Result<Option<Self>> {
        let folder = home.join("terminals");
        // However the home is written, it is the same one.
        let folder = match folder.canonicalize() {
            Ok(folder) => folder,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error).with_context(|| folder.display().to_string()),
        };
        let mut socket = folder.join("host.sock");
        // Its end is marked with a zero.
        let longest = size_of::<libc::sockaddr_un>() - offset_of!(libc::sockaddr_un, sun_path) - 1;
        if socket.as_os_str().len() > longest {
            socket = PathBuf::from(format!(
                "/tmp/mphant-{}/{:016x}.sock",
                user(),
                hash(folder.as_os_str().as_bytes())
            ));
        }
        Ok(Some(Self { folder, socket }))
    }

    /// Creates what is missing.
    pub(crate) fn prepare(home: &Path) -> Result<Self> {
        let folder = home.join("terminals");
        private_folder(&folder)?;
        // Another part of the hub may have made it, for everybody to see.
        fs::set_permissions(&folder, Permissions::from_mode(0o700))
            .with_context(|| folder.display().to_string())?;
        let place = Self::find(home)?.with_context(|| format!("{} is gone", folder.display()))?;
        if let Some(parent) = place
            .socket
            .parent()
            .filter(|parent| *parent != place.folder)
        {
            private_folder(parent)?;
            // Anybody may have made it before.
            let made = fs::symlink_metadata(parent)?;
            if !made.is_dir() || made.uid() != user() || made.mode() & 0o077 != 0 {
                bail!("{} is not a folder of this user alone", parent.display());
            }
        }
        Ok(place)
    }

    /// Held by a host as long as it lives. None while another one does.
    pub(crate) fn lock(&self) -> Result<Option<File>> {
        let path = self.folder.join("host.lock");
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(&path)
            .with_context(|| path.display().to_string())?;
        match file.try_lock() {
            Ok(()) => Ok(Some(file)),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => {
                Err(error).with_context(|| path.display().to_string())
            }
        }
    }

    /// The id for the next terminal. It is written down before it is used,
    /// so that none comes twice, whatever happens then.
    pub(crate) fn next_id(&mut self) -> Result<u64> {
        let path = self.folder.join("next");
        let id = read_next(&path)?;
        let written = self.folder.join("next.new");
        (|| {
            let mut file = File::create(&written)?;
            writeln!(file, "{}", id + 1)?;
            file.sync_all()?;
            fs::rename(&written, &path)
        })()
        .with_context(|| format!("cannot write {}", path.display()))?;
        Ok(id)
    }

    /// Whether a terminal had this id once.
    pub(crate) fn was_given(&self, id: u64) -> bool {
        read_next(&self.folder.join("next")).is_ok_and(|next| (1..next).contains(&id))
    }

    /// Where a host says why it could not go on.
    pub(crate) fn log(&self) -> PathBuf {
        self.folder.join("host.log")
    }
}

fn read_next(path: &Path) -> Result<u64> {
    match fs::read_to_string(path) {
        Ok(text) => (text.trim().parse())
            .with_context(|| format!("{} does not hold a number", path.display())),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(1),
        Err(error) => Err(error).with_context(|| path.display().to_string()),
    }
}

fn private_folder(path: &Path) -> Result<()> {
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
        .with_context(|| format!("cannot create {}", path.display()))
}

fn user() -> u32 {
    // SAFETY: always succeeds and touches nothing.
    unsafe { libc::getuid() }
}

/// FNV-1a: the same in every version, unlike the standard library's.
fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}
