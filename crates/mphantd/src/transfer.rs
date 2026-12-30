//! Files between a device and the hub's machine: what a device puts there
//! for an agent to read ([`Command::Upload`]), and what it fetches
//! ([`Command::Download`]). Their bytes go over the connection as
//! [`stream`] data.
//!
//! [`Command::Upload`]: mphant_protocol::Command::Upload
//! [`Command::Download`]: mphant_protocol::Command::Download
//! [`stream`]: mphant_protocol::stream

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result};
use mphant_protocol::ask::shown_name;
use mphant_protocol::stream::{MAX_DATA, WINDOW};
use mphant_protocol::{MAX_TRANSFER_BYTES, Part, Why, hex};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::refusal::refuse;
use crate::store;
use crate::worktree::Reader;

/// How long an upload stays.
const KEPT: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// How often uploads that stayed long enough are looked for.
const SWEEP: Duration = Duration::from_secs(60 * 60);

fn folder(home: &Path) -> PathBuf {
    home.join("uploads")
}

/// A file arriving from a device. Dropped before it is whole, it is gone.
pub(crate) struct Upload {
    /// The request to answer once it is whole.
    pub id: u64,
    file: File,
    /// Where it is written, and where it goes once whole.
    part: PathBuf,
    path: PathBuf,
    /// What the device calls it.
    called: Option<String>,
    left: u64,
}

impl Upload {
    pub(crate) fn start(home: &Path, id: u64, name: &str, size: u64) -> Result<Self> {
        if size > MAX_TRANSFER_BYTES {
            refuse!(
                Why::TooLarge,
                "a file has at most {} MiB",
                MAX_TRANSFER_BYTES >> 20
            );
        }
        let folder = folder(home);
        store::create_private_dir(&folder)?;
        let mut random = [0u8; 8];
        getrandom::fill(&mut random).context("no system randomness")?;
        let called = shown_name(name);
        let name = format!("{}{}", hex::encode(&random), extension(name));
        let part = folder.join(format!(".{name}"));
        Ok(Self {
            id,
            file: create(&part)?,
            part,
            path: folder.join(name),
            called,
            left: size,
        })
    }

    /// Takes the next bytes of the file.
    pub(crate) fn take(&mut self, bytes: &[u8]) -> Result<()> {
        self.left = self
            .left
            .checked_sub(bytes.len() as u64)
            .context("the file is larger than announced")?;
        self.file
            .write_all(bytes)
            .context("cannot write the file on the hub's machine")
    }

    pub(crate) fn whole(&self) -> bool {
        self.left == 0
    }

    /// Puts the whole file in its place and says where that is.
    pub(crate) fn finish(self) -> Result<String> {
        if let Some(called) = &self.called {
            // It need not outlive a power cut any more than the file does.
            create(&name_file(&self.path))?.write_all(called.as_bytes())?;
        }
        fs::rename(&self.part, &self.path)
            .with_context(|| format!("cannot create {}", self.path.display()))?;
        self.path
            .to_str()
            .map(str::to_owned)
            .context("the hub's folder has a name that is not text")
    }
}

impl Drop for Upload {
    fn drop(&mut self) {
        // Nothing is there any more once it is in its place.
        let _ = fs::remove_file(&self.part);
    }
}

/// A new file for its owner only.
fn create(path: &Path) -> Result<File> {
    File::options()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .with_context(|| format!("cannot create {}", path.display()))
}

/// Keeps `bytes` as if a device had sent them in a file called `name`, and
/// says where.
pub(crate) fn keep(home: &Path, name: &str, bytes: &[u8]) -> Result<String> {
    let mut upload = Upload::start(home, 0, name, bytes.len() as u64)?;
    upload.take(bytes)?;
    upload.finish()
}

/// Where it is kept what the device calls the upload at `path`. An agent gets
/// a path without anything odd in it.
fn name_file(path: &Path) -> PathBuf {
    let mut name = OsString::from(".");
    name.push(path.file_name().unwrap_or_default());
    name.push(".name");
    path.with_file_name(name)
}

/// What the device that sent the file at `path` calls it, if one did.
pub(crate) fn uploaded_as(path: &Path) -> Option<String> {
    is_upload(path.to_str()?)
        .then(|| fs::read_to_string(name_file(path)).ok())
        .flatten()
}

/// Whether [`Upload`] made this path, though the file may be gone by now.
pub(crate) fn is_upload(path: &str) -> bool {
    let Some((folder, name)) = path.rsplit_once('/') else {
        return false;
    };
    let (stem, extension) = name.split_once('.').unwrap_or((name, ""));
    folder.starts_with('/')
        && folder.ends_with("/uploads")
        && stem.len() == 16
        && hex::decode(stem).is_some()
        && extension.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// The extension of the device's `name`, with its dot, by which an agent
/// tells what a file is; none when it has none or an odd one.
fn extension(name: &str) -> String {
    Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str())
        .filter(|e| e.len() <= 16 && e.bytes().all(|b| b.is_ascii_alphanumeric()))
        .map(|e| format!(".{}", e.to_ascii_lowercase()))
        .unwrap_or_default()
}

/// Deletes the uploads that are older than [`KEPT`] at `now`.
fn sweep(home: &Path, now: SystemTime) -> std::io::Result<()> {
    let entries = match fs::read_dir(folder(home)) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        entries => entries?,
    };
    for entry in entries {
        let entry = entry?;
        let old = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .is_ok_and(|at| now.duration_since(at).is_ok_and(|age| age > KEPT));
        if old {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

/// Deletes old uploads for as long as the hub runs.
pub(crate) async fn sweep_forever(home: PathBuf) {
    loop {
        if let Err(e) = sweep(&home, SystemTime::now()) {
            eprintln!("mphd: cannot delete old uploads: {e}");
        }
        tokio::time::sleep(SWEEP).await;
    }
}

/// A file, or a part of one, on its way to a device.
pub(crate) struct Download {
    /// How long the file is, when it is a part.
    pub whole: Option<u64>,
    bytes: Vec<u8>,
    sent: usize,
    /// What the device has room for.
    credit: u64,
    /// Its part of what is held for the device.
    _room: Room,
}

/// How much of files is held for a device that it did not take yet, in MiB. The next file is read once there is room.
pub(crate) const HELD: usize = 2 * MOST;
const MOST: usize = (MAX_TRANSFER_BYTES >> 20) as usize;

/// Room for one file, given back when it is dropped.
pub(crate) type Room = OwnedSemaphorePermit;

/// Room for the largest file, or for `part`; [`Download::new`] gives back what is
/// too much.
pub(crate) async fn room(held: Arc<Semaphore>, part: Option<Part>) -> Result<Room> {
    let most = part.map_or(MAX_TRANSFER_BYTES, |part| part.most.min(MAX_TRANSFER_BYTES));
    let needed = most.div_ceil(1 << 20).max(1);
    Ok(held.acquire_many_owned(needed as u32).await?)
}

impl Download {
    pub(crate) fn new(bytes: Vec<u8>, whole: Option<u64>, mut room: Room) -> Self {
        let needed = bytes.len().div_ceil(1 << 20).max(1);
        drop(room.split(room.num_permits().saturating_sub(needed)));
        Self {
            whole,
            _room: room,
            bytes,
            sent: 0,
            credit: WINDOW.into(),
        }
    }

    pub(crate) fn credit(&mut self, bytes: u32) {
        self.credit = self.credit.saturating_add(bytes.into());
    }

    /// The next bytes to send; `None` while the device has no room.
    pub(crate) fn next(&mut self) -> Option<&[u8]> {
        let size = (self.bytes.len() - self.sent)
            .min(MAX_DATA)
            .min(usize::try_from(self.credit).unwrap_or(usize::MAX));
        if size == 0 {
            return None;
        }
        let from = self.sent;
        self.sent += size;
        self.credit -= size as u64;
        Some(&self.bytes[from..self.sent])
    }

    pub(crate) fn size(&self) -> u64 {
        self.bytes.len() as u64
    }

    pub(crate) fn done(&self) -> bool {
        self.sent == self.bytes.len()
    }
}

/// Reads the file `path` for a device: one inside the session's folder
/// `cwd`, or, when it is absolute, any the device may read. For a page from the
/// folder `page` it is one that [`Reader::for_page`] gives. With `part` that alone,
/// and how long the whole file is.
pub(crate) fn read(
    reader: &Reader,
    cwd: &str,
    path: &str,
    part: Option<Part>,
    page: Option<&str>,
) -> Result<(Vec<u8>, Option<u64>)> {
    let file = match page {
        Some(folder) => reader.for_page(cwd, path, folder)?,
        None if Path::new(path).is_absolute() => reader.anywhere(path)?,
        None => reader.path(cwd, path)?,
    };
    let meta = fs::metadata(&file).with_context(|| format!("cannot read `{path}`"))?;
    if !meta.is_file() {
        refuse!(Why::Missing, "`{path}` is not a file");
    }
    if let Some(Part { from, most }) = part {
        let most = most.min(MAX_TRANSFER_BYTES);
        let left = meta.len().saturating_sub(from);
        let mut bytes = Vec::with_capacity(left.min(most) as usize);
        File::open(&file)
            .and_then(|mut file| {
                file.seek(SeekFrom::Start(from))?;
                file.take(most).read_to_end(&mut bytes)
            })
            .with_context(|| format!("cannot read `{path}`"))?;
        return Ok((bytes, Some(meta.len())));
    }
    let mut bytes = Vec::with_capacity(meta.len().min(MAX_TRANSFER_BYTES) as usize);
    File::open(&file)
        .and_then(|file| file.take(MAX_TRANSFER_BYTES + 1).read_to_end(&mut bytes))
        .with_context(|| format!("cannot read `{path}`"))?;
    if bytes.len() as u64 > MAX_TRANSFER_BYTES {
        refuse!(
            Why::TooLarge,
            "`{path}` is larger than {} MiB",
            MAX_TRANSFER_BYTES >> 20
        );
    }
    Ok((bytes, None))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(test: &str) -> PathBuf {
        let home =
            std::env::temp_dir().join(format!("mphantd-transfer-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(&home).unwrap();
        home
    }

    #[test]
    fn uploads_are_deleted_after_a_week() {
        let home = home("sweep");
        // Nothing was ever uploaded.
        sweep(&home, SystemTime::now()).unwrap();
        let mut upload = Upload::start(&home, 1, "photo.JPG", 2).unwrap();
        upload.take(b"hi").unwrap();
        let path = PathBuf::from(upload.finish().unwrap());
        assert_eq!(path.extension().unwrap(), "jpg");
        assert_eq!(uploaded_as(&path).as_deref(), Some("photo.JPG"));

        let day = Duration::from_secs(24 * 60 * 60);
        sweep(&home, SystemTime::now() + 6 * day).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"hi");
        sweep(&home, SystemTime::now() + 8 * day).unwrap();
        assert!(!path.exists());
        assert_eq!(fs::read_dir(folder(&home)).unwrap().count(), 0);
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn what_the_hub_writes_is_private_and_called_what_it_is() {
        use std::os::unix::fs::PermissionsExt;
        let home = home("keep");
        let path = keep(&home, "conversation.md", b"# hi").unwrap();
        assert!(is_upload(&path) && path.ends_with(".md"), "{path}");
        assert_ne!(path, keep(&home, "conversation.md", b"# hi").unwrap());
        let path = Path::new(&path);
        assert_eq!(uploaded_as(path).as_deref(), Some("conversation.md"));
        assert_eq!(
            fs::metadata(path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn an_uploads_name_leaves_only_a_plain_extension() {
        for (name, kept) in [
            ("a.png", ".png"),
            ("../../etc/passwd", ""),
            ("x.$(reboot)", ""),
            ("notes.tar.gz", ".gz"),
            ("photo", ""),
            (".profile", ""),
        ] {
            assert_eq!(extension(name), kept, "{name}");
        }
    }
}
