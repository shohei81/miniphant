//! Archives on their way between the hub and a device.
//!
//! An archive is a file in `<home>/transfers/` while it travels: packed
//! there before a device fetches it, collected there before it becomes a
//! bot. It moves in pieces the device asks for or sends one at a time, so
//! the hub holds one piece in memory, and everything else on the connection
//! goes on between two pieces. A connection has one transfer; its file goes
//! when the transfer does.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use mphant_protocol::TRANSFER_CHUNK_BYTES;

use crate::store;

fn dir(home: &Path) -> PathBuf {
    home.join("transfers")
}

/// Removes what transfers left behind when the hub last stopped.
pub(crate) fn sweep(home: &Path) {
    let _ = fs::remove_dir_all(dir(home));
}

pub(crate) struct Transfer {
    pub(crate) id: u64,
    path: PathBuf,
    file: File,
    /// The size of the whole archive.
    pub(crate) bytes: u64,
    /// How much of it the device has sent; `None` for one the hub made.
    arrived: Option<u64>,
}

impl Transfer {
    fn create(home: &Path, id: u64, bytes: u64, arrived: Option<u64>) -> Result<Self> {
        let dir = dir(home);
        store::create_private_dir(&dir)?;
        let path = dir.join(format!("{}-{id}.zip", std::process::id()));
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .with_context(|| format!("cannot create {}", path.display()))?;
        Ok(Self {
            id,
            path,
            file,
            bytes,
            arrived,
        })
    }

    /// An archive the hub is about to write into [`file`](Self::file).
    pub(crate) fn outgoing(home: &Path, id: u64) -> Result<Self> {
        Self::create(home, id, 0, None)
    }

    /// An archive of `bytes` bytes a device is about to send.
    pub(crate) fn incoming(home: &Path, id: u64, bytes: u64) -> Result<Self> {
        Self::create(home, id, bytes, Some(0))
    }

    pub(crate) fn file(&mut self) -> &mut File {
        &mut self.file
    }

    /// A directory next to the archive, for what is unpacked from it.
    pub(crate) fn beside(&self, extension: &str) -> PathBuf {
        self.path.with_extension(extension)
    }

    /// Ends the writing of an archive the hub made.
    pub(crate) fn seal(&mut self) -> Result<()> {
        self.bytes = self.file.metadata()?.len();
        Ok(())
    }

    /// The piece of a download that starts at `offset`.
    pub(crate) fn piece(&mut self, offset: u64) -> Result<Vec<u8>> {
        ensure!(self.arrived.is_none(), "an upload cannot be read back");
        ensure!(
            offset < self.bytes,
            "the archive ends at {} bytes",
            self.bytes
        );
        let len = (self.bytes - offset).min(TRANSFER_CHUNK_BYTES as u64) as usize;
        let mut piece = vec![0; len];
        self.file.seek(SeekFrom::Start(offset))?;
        self.file.read_exact(&mut piece)?;
        Ok(piece)
    }

    /// Adds the next piece of an upload.
    pub(crate) fn take(&mut self, piece: &[u8]) -> Result<()> {
        let Some(arrived) = &mut self.arrived else {
            bail!("nothing can be added to a download");
        };
        ensure!(
            !piece.is_empty() && piece.len() <= TRANSFER_CHUNK_BYTES,
            "a piece has 1 to {TRANSFER_CHUNK_BYTES} bytes"
        );
        ensure!(
            piece.len() as u64 <= self.bytes - *arrived,
            "that is more than the {} bytes announced",
            self.bytes
        );
        self.file.write_all(piece)?;
        *arrived += piece.len() as u64;
        Ok(())
    }

    /// Fails unless every announced byte of an upload has arrived.
    pub(crate) fn whole(&self) -> Result<()> {
        match self.arrived {
            Some(arrived) if arrived == self.bytes => Ok(()),
            Some(arrived) => bail!("only {arrived} of {} bytes have arrived", self.bytes),
            None => bail!("a download cannot be imported"),
        }
    }
}

impl Drop for Transfer {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}
