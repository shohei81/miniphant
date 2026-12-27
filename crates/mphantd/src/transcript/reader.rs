//! Reads a transcript as it grows, and one entry of it again.

use std::fs::{self, File};
use std::io::{Read as _, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result};
use mphant_protocol::ChatMessage;
use serde_json::Value;

use super::find::{codex_history, codex_newer};
use super::messages::{Changes, Event, Open, Place, Spot, Transcript};
use super::step::{Detail, Record};
use super::{FIRST_READ, Format, LOOK_AGAIN, MAX_LINE, STEP_READ, Source};
use super::{agy, claude, codex, grok, omp, opencode};

/// What one read of a transcript found.
#[derive(Debug, PartialEq)]
pub(super) enum Read {
    /// Messages that are new or changed, in order.
    Changed(Vec<ChatMessage>),
    /// Messages were taken out: what the transcript holds now replaces
    /// what was sent.
    Replaced,
    /// The transcript was cut short or replaced by another file: read it
    /// again from the start.
    Again,
}

/// Reads the lines of one transcript, with what later lines depend on.
pub(super) enum Reader {
    Claude(claude::Chain),
    Codex(codex::Turns),
    Omp(omp::Tree),
}

impl Reader {
    pub(super) fn new(format: Format) -> Self {
        match format {
            Format::Claude => Self::Claude(claude::Chain::default()),
            Format::Codex => Self::Codex(codex::Turns::default()),
            Format::Omp => Self::Omp(omp::Tree::default()),
        }
    }

    /// For the transcript at `path`. Those of Claude Code's subagents lie in a
    /// folder of their own, and hold what is left out of others.
    pub(super) fn of(format: Format, path: &Path) -> Self {
        let subagents = path.parent().is_some_and(|dir| dir.ends_with("subagents"));
        match format {
            Format::Claude if subagents => Self::Claude(claude::Chain::of_subagent()),
            format => Self::new(format),
        }
    }

    /// Adds what the line at `spot` says to `events`.
    pub(super) fn parse(&mut self, line: &[u8], spot: &Spot, events: &mut Vec<Event>) {
        match self {
            Self::Claude(chain) => claude::parse(line, spot, events, chain),
            Self::Codex(turns) => codex::parse(line, spot, events, turns),
            Self::Omp(tree) => omp::parse(line, spot, events, tree),
        }
    }
}

/// Which file `meta` describes, to notice another put in its place.
#[cfg(unix)]
fn identity(meta: &fs::Metadata) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    Some((meta.dev(), meta.ino()))
}

#[cfg(not(unix))]
fn identity(_: &fs::Metadata) -> Option<(u64, u64)> {
    None
}

/// Reads one transcript as it grows.
pub(super) enum Follow {
    Lines(Lines),
    Opencode(opencode::Reading),
    Grok(grok::Reading),
    Agy(agy::Reading),
}

impl Follow {
    pub(super) fn new(source: Source) -> Self {
        match source {
            Source::File(format, path) => Self::Lines(Lines::new(format, path)),
            Source::Opencode { db, session } => Self::Opencode(opencode::Reading::new(db, session)),
            Source::Grok { db } => Self::Grok(grok::Reading::new(db)),
            Source::Agy { db } => Self::Agy(agy::Reading::new(db)),
        }
    }

    /// Reads what was added since the last call into `transcript` and
    /// returns what it changed.
    pub(super) fn read(&mut self, transcript: &mut Transcript) -> Result<Read> {
        match self {
            Self::Lines(lines) => lines.read(transcript),
            Self::Opencode(reading) => reading.read(transcript),
            Self::Grok(reading) => reading.read(transcript),
            Self::Agy(reading) => reading.read(transcript),
        }
    }

    /// The steps that go on in `transcript`, which this read.
    pub(super) fn open(&self, transcript: &Transcript) -> Vec<Open> {
        match self {
            Self::Grok(reading) => reading.open(),
            _ => transcript.open(),
        }
    }

    /// Whether the next read has more, though nothing is written meanwhile.
    pub(super) fn is_behind(&self) -> bool {
        matches!(self, Self::Lines(lines) if lines.behind)
    }

    /// The same transcript, from its start: after [`Read::Again`].
    pub(super) fn again(&self) -> Self {
        Self::new(match self {
            Self::Lines(lines) => Source::File(lines.format, lines.path.clone()),
            Self::Opencode(reading) => reading.source(),
            Self::Grok(reading) => reading.source(),
            Self::Agy(reading) => reading.source(),
        })
    }

    /// What it takes to read one step again without this.
    pub(super) fn store(&self) -> Store {
        match self {
            Self::Lines(lines) => Store::Lines {
                format: lines.format,
                path: lines.path.clone(),
                before: lines.before.clone(),
            },
            Self::Opencode(reading) => Store::Other(reading.source()),
            Self::Grok(reading) => Store::Other(reading.source()),
            Self::Agy(reading) => Store::Other(reading.source()),
        }
    }
}

/// Where the entries of a transcript are read from again.
pub(super) enum Store {
    Lines {
        format: Format,
        path: PathBuf,
        before: Vec<(PathBuf, u64)>,
    },
    Other(Source),
}

impl Store {
    /// Reads what `step` was given and what came of it. None when it is not
    /// there any more.
    pub(super) fn detail(&self, step: &Place, cwd: Option<&str>) -> Result<Option<Detail>> {
        Ok(self.record(step)?.map(|record| record.detail(cwd)))
    }

    pub(super) fn record(&self, step: &Place) -> Result<Option<Record>> {
        let key = step.key.as_str();
        Ok(match self {
            Self::Lines {
                format,
                path,
                before,
            } => {
                let entry = |spot: &Option<Spot>| match spot {
                    Some(Spot::Line { at, len }) => line_again(path, before, *at, *len),
                    _ => Ok(None),
                };
                let Some(call) = entry(&step.call)? else {
                    return Ok(None);
                };
                let result = entry(&step.result)?;
                match format {
                    Format::Claude => claude::record(key, &call, result.as_ref()),
                    Format::Codex => codex::record(key, &call, result.as_ref()),
                    Format::Omp => omp::record(key, &call, result.as_ref()),
                }
            }
            Self::Other(Source::Opencode { db, session }) => opencode::record(db, session, key)?,
            Self::Other(Source::Grok { db }) => grok::record(db, step)?,
            Self::Other(Source::Agy { db }) => agy::record(db, key)?,
            Self::Other(Source::File(..)) => None,
        })
    }
}

/// The entry on the line of `len` bytes at `at`. None when it is not there.
fn line_again(
    path: &Path,
    before: &[(PathBuf, u64)],
    at: u64,
    len: usize,
) -> Result<Option<Value>> {
    let mut start = 0;
    let part = before
        .iter()
        .find(|(_, part)| {
            let here = at < start + part;
            if !here {
                start += part;
            }
            here
        })
        .map_or(path, |(part, _)| part);
    let mut file = match File::open(part) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("cannot open {}", part.display())),
    };
    file.seek(SeekFrom::Start(at - start))?;
    let mut line = Vec::with_capacity(len);
    file.take(len as u64).read_to_end(&mut line)?;
    Ok(serde_json::from_slice(&line).ok())
}

/// Follows a transcript of JSON lines.
pub(super) struct Lines {
    format: Format,
    path: PathBuf,
    reader: Reader,
    /// Parts of earlier files the transcript goes on from, oldest first,
    /// with how many bytes of each (Codex after a rewind). They are read
    /// before the file itself.
    before: Vec<(PathBuf, u64)>,
    /// Where reading goes on, `before` counted first.
    offset: Option<u64>,
    /// There is more to read than was read at once.
    behind: bool,
    partial: Vec<u8>,
    /// Until the next line: the read began inside a line, or the line is
    /// too long.
    skipping: bool,
    /// The file first read, to notice one put in its place.
    identity: Option<(u64, u64)>,
    /// When a newer Codex rollout was last looked for.
    pub looked: Instant,
}

impl Lines {
    fn new(format: Format, path: PathBuf) -> Self {
        Self {
            format,
            reader: Reader::of(format, &path),
            path,
            before: Vec::new(),
            offset: None,
            behind: false,
            partial: Vec::new(),
            skipping: false,
            identity: None,
            looked: Instant::now(),
        }
    }

    fn read(&mut self, transcript: &mut Transcript) -> Result<Read> {
        // Codex goes on in a new rollout after a rewind, which holds part of
        // the one read so far: read that one from the start.
        if self.format == Format::Codex && self.looked.elapsed() >= LOOK_AGAIN {
            self.looked = Instant::now();
            if let Some(newer) = codex_newer(&self.path) {
                self.path = newer;
                return Ok(Read::Again);
            }
        }
        let Self {
            format,
            path,
            reader,
            before,
            offset,
            behind,
            partial,
            skipping,
            identity: first,
            ..
        } = self;
        let path = path.as_path();
        let mut changes = Changes::default();
        let mut file =
            File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
        let meta = file.metadata()?;
        match (*first, identity(&meta)) {
            (Some(first), Some(now)) if first != now => return Ok(Read::Again),
            (_, now) => *first = now,
        }
        if offset.is_none() && *format == Format::Codex {
            *before = codex_history(path);
        }
        let earlier: u64 = before.iter().map(|(_, len)| len).sum();
        let len = earlier + meta.len();
        let (from, most) = match *offset {
            Some(at) if len < at => return Ok(Read::Again),
            Some(at) => (at, STEP_READ),
            None if transcript.is_whole() => {
                if let Reader::Omp(tree) = reader {
                    tree.whole = true;
                }
                (0, STEP_READ)
            }
            None => {
                let at = len.saturating_sub(FIRST_READ);
                *skipping = at > 0;
                (at, FIRST_READ)
            }
        };
        let to = len.min(from + most);
        let mut bytes = Vec::new();
        let mut start = 0;
        for (part, part_len) in before.iter() {
            let end = start + part_len;
            if from < end && start < to {
                let mut part =
                    File::open(part).with_context(|| format!("cannot open {}", part.display()))?;
                let at = from.max(start);
                part.seek(SeekFrom::Start(at - start))?;
                part.take(to.min(end) - at).read_to_end(&mut bytes)?;
            }
            start = end;
        }
        if start < to {
            let at = from.max(start);
            file.seek(SeekFrom::Start(at - start))?;
            file.take(to - at).read_to_end(&mut bytes)?;
        }
        *offset = Some(from + bytes.len() as u64);
        *behind = to < len;
        let mut events = Vec::new();
        let mut rest = bytes.as_slice();
        while let Some(end) = rest.iter().position(|&b| b == b'\n') {
            let piece = &rest[..end];
            let start = from + (bytes.len() - rest.len()) as u64;
            rest = &rest[end + 1..];
            if std::mem::take(skipping) {
                partial.clear();
                continue;
            }
            let spot = Spot::Line {
                at: start - partial.len() as u64,
                len: partial.len() + piece.len(),
            };
            if partial.is_empty() {
                reader.parse(piece, &spot, &mut events);
            } else {
                partial.extend_from_slice(piece);
                reader.parse(partial, &spot, &mut events);
                partial.clear();
            }
            for event in events.drain(..) {
                changes.apply(transcript, event);
            }
        }
        if !*skipping {
            if partial.len() + rest.len() > MAX_LINE {
                partial.clear();
                *skipping = true;
            } else {
                partial.extend_from_slice(rest);
            }
        }
        Ok(changes.read())
    }
}
