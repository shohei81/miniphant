//! Moving a bot's archive between a hub and a file on this device.
//!
//! The archive travels in pieces of at most
//! [`TRANSFER_CHUNK_BYTES`], one per round trip. Neither side holds more
//! than one piece in memory, and everything else on the connection keeps
//! flowing between two pieces.

use std::ffi::OsString;
use std::fmt;
use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use mphant_protocol::{Command, MAX_ARCHIVE_BYTES, Refusal, ServerMessage, TRANSFER_CHUNK_BYTES};

use crate::{Answer, Client, Connection, Error};

/// Something that carries commands to a hub: a [`Connection`], or a
/// [`Client`] that keeps one alive.
pub trait Transport: Send {
    /// Sends a command, with the bytes it speaks of if any, and waits for
    /// its answer.
    fn exchange(
        &mut self,
        command: Command,
        data: Option<Vec<u8>>,
    ) -> impl Future<Output = crate::Result<Answer>> + Send;
}

impl Transport for Connection {
    async fn exchange(&mut self, command: Command, data: Option<Vec<u8>>) -> crate::Result<Answer> {
        Connection::exchange(self, command, data).await
    }
}

impl Transport for &Client {
    async fn exchange(&mut self, command: Command, data: Option<Vec<u8>>) -> crate::Result<Answer> {
        Client::exchange(self, command, data).await
    }
}

#[derive(Debug, Clone)]
pub enum TransferError {
    /// The connection to the hub failed.
    Hub(Error),
    /// The hub refused, for the reason it gives.
    Refused(String),
    /// Nothing was imported: the hub has a bot named `name`, and the
    /// choices did not say to replace it. `message` is the hub's sentence.
    /// Hubs before protocol 6 say [`TransferError::Refused`] instead.
    NameTaken { name: String, message: String },
    /// The file on this device could not be read or written.
    File(String),
}

impl fmt::Display for TransferError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Hub(e) => e.fmt(f),
            Self::Refused(reason)
            | Self::File(reason)
            | Self::NameTaken {
                message: reason, ..
            } => f.write_str(reason),
        }
    }
}

impl std::error::Error for TransferError {}

impl From<Error> for TransferError {
    fn from(error: Error) -> Self {
        Self::Hub(error)
    }
}

type Result<T, E = TransferError> = std::result::Result<T, E>;

/// How an archive becomes a bot. The default is the careful choice each
/// time.
#[derive(Debug, Clone, Default)]
pub struct ImportChoices {
    /// The bot's name on the hub; the one in the archive when absent.
    pub name: Option<String>,
    /// Take the place of a bot with that name, which is deleted.
    pub replace: bool,
    /// The user vouches for the archive: it may name the program or address
    /// that answers for the bot, and bring files into the directory a
    /// harness works in.
    pub trust: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Imported {
    /// The bot exists on the hub now. `notes` are for the user to read.
    Bot { name: String, notes: Vec<String> },
    /// Nothing was imported: the archive asks for what `reasons` say, and
    /// only the user can vouch for that. Importing again with
    /// [`ImportChoices::trust`] accepts it.
    Untrusted { reasons: Vec<String> },
}

fn file_error(path: &Path, error: std::io::Error) -> TransferError {
    TransferError::File(format!("{}: {error}", path.display()))
}

fn unexpected() -> TransferError {
    Error::Protocol("the hub answered with something else".into()).into()
}

/// Sends a command and turns the hub's refusal into an error.
async fn ask(hub: &mut impl Transport, command: Command, data: Option<Vec<u8>>) -> Result<Answer> {
    match hub.exchange(command, data).await? {
        (ServerMessage::Failed { message, .. }, _) => Err(TransferError::Refused(message)),
        answer => Ok(answer),
    }
}

/// A file being written. It goes unless it was moved to its final name.
struct Partial(PathBuf);

impl Drop for Partial {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Creates the file a download is written to until it is whole: next to
/// `to`, so moving it there is one rename, and only its owner can read it,
/// as an archive holds a private conversation. Its name is one no file has
/// yet, so nothing already there is replaced, or removed if the download
/// fails.
fn stage(to: &Path) -> Result<(Partial, File)> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let name = to
        .file_name()
        .ok_or_else(|| TransferError::File(format!("{} is not a file name", to.display())))?;
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    loop {
        let mut staged = OsString::from(".");
        staged.push(name);
        staged.push(format!(
            ".{}-{}.part",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let path = to.with_file_name(staged);
        match options.open(&path) {
            Ok(file) => return Ok((Partial(path), file)),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(file_error(&path, e)),
        }
    }
}

async fn download(
    hub: &mut impl Transport,
    transfer: u64,
    bytes: u64,
    to: &Path,
    progress: &mut (dyn FnMut(u64, u64) + Send),
) -> Result<()> {
    // Under another name until it is whole, so a broken download never
    // looks like an archive.
    let (part, mut file) = stage(to)?;
    let mut done = 0;
    progress(done, bytes);
    while done < bytes {
        let pull = Command::Pull {
            transfer,
            offset: done,
        };
        let (_, piece) = ask(hub, pull, None).await?;
        if piece.is_empty() || piece.len() as u64 > bytes - done {
            return Err(Error::Protocol("the archive did not arrive as announced".into()).into());
        }
        file.write_all(&piece).map_err(|e| file_error(&part.0, e))?;
        done += piece.len() as u64;
        progress(done, bytes);
    }
    file.sync_all().map_err(|e| file_error(&part.0, e))?;
    fs::rename(&part.0, to).map_err(|e| file_error(to, e))
}

/// Has the hub pack the bot and writes the archive to `to`, replacing what
/// is there once the whole archive has arrived. `progress` is told how many
/// of how many bytes are written. Returns the archive's size.
pub async fn export_bot(
    hub: &mut impl Transport,
    bot: &str,
    to: &Path,
    progress: &mut (dyn FnMut(u64, u64) + Send),
) -> Result<u64> {
    let export = Command::ExportBot {
        bot: bot.to_owned(),
    };
    let (
        ServerMessage::Transfer {
            transfer, bytes, ..
        },
        _,
    ) = ask(hub, export, None).await?
    else {
        return Err(unexpected());
    };
    let downloaded = download(hub, transfer, bytes, to, progress).await;
    // The hub keeps the archive until it is told, or the connection ends.
    let _ = hub.exchange(Command::EndTransfer { transfer }, None).await;
    downloaded.map(|()| bytes)
}

async fn upload(
    hub: &mut impl Transport,
    transfer: u64,
    from: &Path,
    file: File,
    bytes: u64,
    progress: &mut (dyn FnMut(u64, u64) + Send),
) -> Result<()> {
    let mut rest = file.take(bytes);
    let mut done = 0;
    progress(done, bytes);
    loop {
        let mut piece = Vec::with_capacity(TRANSFER_CHUNK_BYTES);
        rest.by_ref()
            .take(TRANSFER_CHUNK_BYTES as u64)
            .read_to_end(&mut piece)
            .map_err(|e| file_error(from, e))?;
        if piece.is_empty() {
            return Ok(());
        }
        done += piece.len() as u64;
        ask(hub, Command::Push { transfer }, Some(piece)).await?;
        progress(done, bytes);
    }
}

/// Sends the archive at `from` to the hub and has it make a bot from it.
/// `progress` is told how many of how many bytes the hub has.
pub async fn import_bot(
    hub: &mut impl Transport,
    from: &Path,
    choices: ImportChoices,
    progress: &mut (dyn FnMut(u64, u64) + Send),
) -> Result<Imported> {
    let file = File::open(from).map_err(|e| file_error(from, e))?;
    let bytes = file.metadata().map_err(|e| file_error(from, e))?.len();
    if bytes > MAX_ARCHIVE_BYTES {
        return Err(TransferError::File(format!(
            "{} is larger than a bot archive can be ({} MiB)",
            from.display(),
            MAX_ARCHIVE_BYTES >> 20
        )));
    }
    let (ServerMessage::Transfer { transfer, .. }, _) =
        ask(hub, Command::Upload { bytes }, None).await?
    else {
        return Err(unexpected());
    };
    let import = Command::ImportBot {
        transfer,
        name: choices.name,
        replace: choices.replace,
        trust: choices.trust,
    };
    let imported = match upload(hub, transfer, from, file, bytes, progress).await {
        Ok(()) => hub
            .exchange(import, None)
            .await
            .map_err(TransferError::from),
        Err(e) => Err(e),
    };
    // Importing uses the upload up; anything that ended before leaves it.
    let _ = hub.exchange(Command::EndTransfer { transfer }, None).await;
    match imported?.0 {
        ServerMessage::Imported { bot, notes, .. } => Ok(Imported::Bot { name: bot, notes }),
        ServerMessage::Untrusted { reasons, .. } => Ok(Imported::Untrusted { reasons }),
        ServerMessage::Failed {
            message,
            refusal: Some(Refusal::NameTaken { name }),
            ..
        } => Err(TransferError::NameTaken { name, message }),
        ServerMessage::Failed { message, .. } => Err(TransferError::Refused(message)),
        _ => Err(unexpected()),
    }
}
