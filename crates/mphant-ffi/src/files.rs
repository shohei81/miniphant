//! A session's working folder for the apps, its files and its changes, and
//! files on their way between device and machine.

use std::future::pending;
use std::sync::Arc;

use mphant_client::{FoundFiles, FoundText};
use mphant_protocol as protocol;
use mphant_protocol::TextMatch;
use tokio::sync::Notify;

use crate::hub::{Hub, HubError, reply};

/// The files [`Hub::find_files`] found, the best first.
#[uniffi::remote(Record)]
pub struct FoundFiles {
    /// Relative to the working folder.
    pub files: Vec<String>,
    /// There are more.
    pub truncated: bool,
}

/// The lines [`Hub::find_text`] found.
#[uniffi::remote(Record)]
pub struct FoundText {
    pub matches: Vec<TextMatch>,
    /// There are more.
    pub truncated: bool,
}

/// A line that contains what was looked for.
#[uniffi::remote(Record)]
pub struct TextMatch {
    /// Relative to the working folder.
    pub path: String,
    /// From 1.
    pub line: u32,
    /// The line, cut when very long.
    pub text: String,
}

/// Ends the call it was given to. For Swift, where a cancelled task goes on
/// waiting for the call; Kotlin ends it by itself.
#[derive(Default, uniffi::Object)]
pub struct Cancellation(Notify);

#[uniffi::export]
impl Cancellation {
    #[uniffi::constructor]
    pub fn new() -> Self {
        Self::default()
    }

    /// Before the call began it counts, too.
    pub fn cancel(&self) {
        self.0.notify_one();
    }
}

#[uniffi::export]
impl Hub {
    /// One folder of the session's working folder, `path` relative to it
    /// (empty for the folder itself). What git ignores is left out.
    pub async fn files(&self, session: String, path: String) -> Result<Folder, HubError> {
        reply(self.client.files(session, path).await).map(Into::into)
    }

    /// A text file of the session's working folder, `path` as in
    /// [`files`](Self::files).
    pub async fn read_file(&self, session: String, path: String) -> Result<FileText, HubError> {
        reply(self.client.read_file(session, path).await).map(Into::into)
    }

    /// The files of the session's working folder whose path matches `query`
    /// loosely, its letters in order; every file when it is empty.
    pub async fn find_files(
        &self,
        session: String,
        query: String,
        limit: u32,
    ) -> Result<FoundFiles, HubError> {
        reply(self.client.find_files(session, query, limit).await)
    }

    /// The lines in the files of the session's working folder that contain
    /// `query`, in any case unless it has a capital letter.
    pub async fn find_text(
        &self,
        session: String,
        query: String,
        limit: u32,
    ) -> Result<FoundText, HubError> {
        reply(self.client.find_text(session, query, limit).await)
    }

    /// What changed in the session's working folder: the working tree
    /// against `HEAD` without `turn`, or during that turn.
    pub async fn diff(&self, session: String, turn: Option<u32>) -> Result<Changes, HubError> {
        reply(self.client.diff(session, turn).await).map(Into::into)
    }

    /// Reads a file as it is, e.g. a picture a message names: `path` is
    /// relative to the session's working folder or, with control access,
    /// absolute. At most 32 MB.
    pub async fn download(&self, session: String, path: String) -> Result<Vec<u8>, HubError> {
        reply(self.client.download(session, path).await)
    }

    /// Puts a file of this device on the machine for an agent to read, e.g.
    /// a photo, and returns its absolute path there, to name in a prompt.
    /// `name` says what it is called here. At most 32 MB; the hub deletes it
    /// after a week. A call that is cancelled while the file is sent takes it
    /// back: no more of it goes to the machine, and nothing of it stays.
    #[uniffi::method(default(cancellation = None))]
    pub async fn upload(
        &self,
        name: String,
        data: Vec<u8>,
        cancellation: Option<Arc<Cancellation>>,
    ) -> Result<String, HubError> {
        let cancelled = async {
            match &cancellation {
                Some(cancellation) => cancellation.0.notified().await,
                None => pending().await,
            }
        };
        tokio::select! {
            uploaded = self.client.upload(name, data) => reply(uploaded),
            () = cancelled => Err(HubError::Refused {
                message: "the upload was cancelled".into(),
            }),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FileKind {
    Folder,
    File,
    /// Points out of the working folder or nowhere: show it, but it does
    /// not open.
    Link,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FileEntry {
    pub name: String,
    pub kind: FileKind,
    /// In bytes, for a file.
    pub size: Option<u64>,
}

/// One folder of a session's working folder: folders first, then files.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Folder {
    /// Relative to the working folder; empty for the folder itself.
    pub path: String,
    pub entries: Vec<FileEntry>,
    /// It held more than these.
    pub truncated: bool,
}

/// A file's content, or why it is not shown.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum FileBody {
    Text { text: String },
    TooLarge,
    Binary,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FileText {
    pub path: String,
    /// In bytes.
    pub size: u64,
    pub body: FileBody,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum LineKind {
    Kept,
    Added,
    Removed,
}

/// A line of a unified diff with its numbers in the old and new file.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DiffLine {
    pub kind: LineKind,
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DiffHunk {
    /// As `git diff` writes it: `@@ -212,6 +212,10 @@ impl Call {`.
    pub header: String,
    pub lines: Vec<DiffLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FileDiff {
    /// Relative to the session's working folder.
    pub path: String,
    /// Where a renamed file was before.
    pub old_path: Option<String>,
    pub added: u32,
    pub removed: u32,
    /// Changed, but not as lines: no hunks.
    pub binary: bool,
    /// There are more changes than `hunks` has: they are the first, or none. The
    /// counts are of all.
    pub too_large: bool,
    pub hunks: Vec<DiffHunk>,
}

/// A turn of the session the hub saw, whose changes it can show.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DiffTurn {
    /// From 1, for "Turn 1".
    pub number: u32,
    /// Unix seconds.
    pub started_at: u64,
    /// How many files it changed; none while it goes on.
    pub files: Option<u32>,
}

/// The changes [`Hub::diff`] was asked for, and the turns there are.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Changes {
    pub files: Vec<FileDiff>,
    /// Oldest first.
    pub turns: Vec<DiffTurn>,
}

impl From<protocol::FileEntry> for FileEntry {
    fn from(e: protocol::FileEntry) -> Self {
        Self {
            name: e.name,
            kind: match e.kind {
                protocol::FileKind::Folder => FileKind::Folder,
                protocol::FileKind::File => FileKind::File,
                protocol::FileKind::Link | protocol::FileKind::Other => FileKind::Link,
            },
            size: e.size,
        }
    }
}

impl From<mphant_client::Folder> for Folder {
    fn from(f: mphant_client::Folder) -> Self {
        Self {
            path: f.path,
            entries: f.entries.into_iter().map(Into::into).collect(),
            truncated: f.truncated,
        }
    }
}

impl From<mphant_client::FileText> for FileText {
    fn from(f: mphant_client::FileText) -> Self {
        Self {
            path: f.path,
            size: f.size,
            body: f.body.into(),
        }
    }
}

impl From<mphant_client::Changes> for Changes {
    fn from(c: mphant_client::Changes) -> Self {
        Self {
            files: c.files.into_iter().map(Into::into).collect(),
            turns: c.turns.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<protocol::FileBody> for FileBody {
    fn from(body: protocol::FileBody) -> Self {
        match body {
            protocol::FileBody::Text { text } => Self::Text { text },
            protocol::FileBody::TooLarge => Self::TooLarge,
            protocol::FileBody::Binary | protocol::FileBody::Unknown => Self::Binary,
        }
    }
}

impl From<protocol::FileDiff> for FileDiff {
    fn from(f: protocol::FileDiff) -> Self {
        let hunks = f
            .hunks
            .iter()
            .map(|hunk| DiffHunk {
                header: hunk.header(),
                lines: hunk
                    .numbered()
                    .map(|line| DiffLine {
                        kind: match line.mark {
                            '+' => LineKind::Added,
                            '-' => LineKind::Removed,
                            _ => LineKind::Kept,
                        },
                        old: line.old,
                        new: line.new,
                        text: line.text.to_owned(),
                    })
                    .collect(),
            })
            .collect();
        Self {
            path: f.path,
            old_path: f.old_path,
            added: f.added,
            removed: f.removed,
            binary: f.binary,
            too_large: f.too_large,
            hunks,
        }
    }
}

impl From<protocol::DiffTurn> for DiffTurn {
    fn from(t: protocol::DiffTurn) -> Self {
        Self {
            number: t.number,
            started_at: t.started_at,
            files: t.files,
        }
    }
}
