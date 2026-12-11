//! Zip archives, as far as a bot's archive needs them.
//!
//! The writer makes the plainest archive there is: deflated entries, UTF-8
//! names, no extensions, so anything that opens a zip file opens it. The
//! reader takes what common tools write and refuses the rest by name:
//! encrypted entries, archives in several parts, the zip64 extension (a bot
//! archive is far below the 4 GiB it is for) and compression other than
//! deflate. It never holds more in memory than the list of entries, whose
//! length the caller bounds, and it never writes more for an entry than the
//! archive's directory announced.

use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};

use anyhow::{Context, Result, bail, ensure};
use chrono::{Datelike, NaiveDateTime, Timelike};
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::{Compression, Crc};

const LOCAL_HEADER: u32 = 0x0403_4b50;
const DIRECTORY_HEADER: u32 = 0x0201_4b50;
const END_OF_DIRECTORY: u32 = 0x0605_4b50;
const ZIP64_LOCATOR: u32 = 0x0706_4b50;
const LOCAL_HEADER_BYTES: u64 = 30;
const DIRECTORY_HEADER_BYTES: usize = 46;
const END_BYTES: usize = 22;
/// Version 2.0: directories and deflate.
const VERSION: u16 = 20;
const UTF8_NAMES: u16 = 1 << 11;
/// Encrypted, strongly encrypted, or with a masked directory.
const ENCRYPTED: u16 = 1 | 1 << 6 | 1 << 13;
const STORED: u16 = 0;
const DEFLATED: u16 = 8;

/// A date and time the way zip keeps them: local, from 1980, in steps of
/// two seconds.
fn dos_time(at: NaiveDateTime) -> (u16, u16) {
    let year = at.year().clamp(1980, 2107) as u32 - 1980;
    let date = year << 9 | at.month() << 5 | at.day();
    let time = at.hour() << 11 | at.minute() << 5 | (at.second() / 2);
    (time as u16, date as u16)
}

fn narrow(value: u64) -> Result<u32> {
    u32::try_from(value)
        .ok()
        .filter(|v| *v != u32::MAX)
        .context("too large for a zip archive")
}

/// An entry that is complete in the output.
struct Written {
    name: String,
    time: (u16, u16),
    crc: u32,
    compressed: u32,
    size: u32,
    offset: u32,
}

/// The entry being written.
struct Open<W: Write> {
    encoder: DeflateEncoder<W>,
    name: String,
    time: (u16, u16),
    offset: u64,
    crc: Crc,
    size: u64,
}

pub(crate) struct Writer<W: Write + Seek> {
    /// The output, while no entry holds it.
    out: Option<W>,
    open: Option<Open<W>>,
    written: Vec<Written>,
}

impl<W: Write + Seek> Writer<W> {
    pub(crate) fn new(out: W) -> Self {
        Self {
            out: Some(out),
            open: None,
            written: Vec::new(),
        }
    }

    /// Begins the entry `name`; what is written next is its content.
    pub(crate) fn start(&mut self, name: &str, modified: NaiveDateTime) -> Result<()> {
        self.end_entry()?;
        ensure!(
            self.written.len() < usize::from(u16::MAX) - 1,
            "too many files for a zip archive"
        );
        let name_bytes = u16::try_from(name.len())
            .ok()
            .context("a name is too long for a zip archive")?;
        let mut out = self.out.take().context("the archive is broken")?;
        let offset = out.stream_position()?;
        let time = dos_time(modified);
        let mut header = Vec::with_capacity(LOCAL_HEADER_BYTES as usize + name.len());
        header.extend(LOCAL_HEADER.to_le_bytes());
        header.extend(VERSION.to_le_bytes());
        header.extend(UTF8_NAMES.to_le_bytes());
        header.extend(DEFLATED.to_le_bytes());
        header.extend(time.0.to_le_bytes());
        header.extend(time.1.to_le_bytes());
        // Checksum and sizes, filled in when the entry ends.
        header.extend([0; 12]);
        header.extend(name_bytes.to_le_bytes());
        header.extend(0u16.to_le_bytes());
        header.extend(name.as_bytes());
        out.write_all(&header)?;
        self.open = Some(Open {
            encoder: DeflateEncoder::new(out, Compression::default()),
            name: name.to_owned(),
            time,
            offset,
            crc: Crc::new(),
            size: 0,
        });
        Ok(())
    }

    fn end_entry(&mut self) -> Result<()> {
        let Some(open) = self.open.take() else {
            return Ok(());
        };
        let mut out = open.encoder.finish()?;
        let end = out.stream_position()?;
        let data = open.offset + LOCAL_HEADER_BYTES + open.name.len() as u64;
        let entry = Written {
            crc: open.crc.sum(),
            compressed: narrow(end - data)?,
            size: narrow(open.size)?,
            offset: narrow(open.offset)?,
            name: open.name,
            time: open.time,
        };
        out.seek(SeekFrom::Start(open.offset + 14))?;
        out.write_all(&entry.crc.to_le_bytes())?;
        out.write_all(&entry.compressed.to_le_bytes())?;
        out.write_all(&entry.size.to_le_bytes())?;
        out.seek(SeekFrom::Start(end))?;
        self.written.push(entry);
        self.out = Some(out);
        Ok(())
    }

    /// Writes the directory that makes the entries an archive.
    pub(crate) fn finish(mut self) -> Result<W> {
        self.end_entry()?;
        let mut out = self.out.take().context("the archive is broken")?;
        let start = out.stream_position()?;
        let mut directory = Vec::new();
        for entry in &self.written {
            directory.extend(DIRECTORY_HEADER.to_le_bytes());
            directory.extend(VERSION.to_le_bytes());
            directory.extend(VERSION.to_le_bytes());
            directory.extend(UTF8_NAMES.to_le_bytes());
            directory.extend(DEFLATED.to_le_bytes());
            directory.extend(entry.time.0.to_le_bytes());
            directory.extend(entry.time.1.to_le_bytes());
            directory.extend(entry.crc.to_le_bytes());
            directory.extend(entry.compressed.to_le_bytes());
            directory.extend(entry.size.to_le_bytes());
            directory.extend((entry.name.len() as u16).to_le_bytes());
            // No extra field, no comment, first disk, no attributes.
            directory.extend([0; 12]);
            directory.extend(entry.offset.to_le_bytes());
            directory.extend(entry.name.as_bytes());
        }
        let count = self.written.len() as u16;
        directory.extend(END_OF_DIRECTORY.to_le_bytes());
        directory.extend([0; 4]);
        directory.extend(count.to_le_bytes());
        directory.extend(count.to_le_bytes());
        directory.extend(narrow(directory.len() as u64 - 12)?.to_le_bytes());
        directory.extend(narrow(start)?.to_le_bytes());
        directory.extend(0u16.to_le_bytes());
        out.write_all(&directory)?;
        out.flush()?;
        Ok(out)
    }
}

impl<W: Write + Seek> Write for Writer<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let open = self
            .open
            .as_mut()
            .ok_or_else(|| io::Error::other("no entry was started"))?;
        let taken = open.encoder.write(bytes)?;
        open.crc.update(&bytes[..taken]);
        open.size += taken as u64;
        Ok(taken)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// What an entry says it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    File,
    Directory,
    /// A symbolic link: its content would be the path it points to.
    Link,
    /// A device, pipe or socket.
    Special,
}

#[derive(Debug, Clone)]
pub(crate) struct Entry {
    pub(crate) name: String,
    /// Its size once unpacked.
    pub(crate) size: u64,
    pub(crate) kind: Kind,
    compressed: u64,
    crc: u32,
    method: u16,
    offset: u64,
}

pub(crate) struct Reader<R> {
    input: R,
    entries: Vec<Entry>,
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

fn zip64() -> anyhow::Error {
    anyhow::anyhow!(
        "the archive uses the extension for archives over 4 GiB, which a bot archive never needs"
    )
}

impl<R: Read + Seek> Reader<R> {
    /// Reads the archive's directory. An archive with more than
    /// `max_entries` entries, or a name longer than `max_name` bytes, is
    /// refused before anything is kept for it.
    pub(crate) fn open(mut input: R, max_entries: usize, max_name: usize) -> Result<Self> {
        let not_zip = "not a zip archive";
        let len = input.seek(SeekFrom::End(0))?;
        // The end record is the last thing in the file, before a comment of
        // at most 64 KiB.
        let tail_len = len.min((END_BYTES + usize::from(u16::MAX)) as u64);
        input.seek(SeekFrom::Start(len - tail_len))?;
        let mut tail = vec![0; tail_len as usize];
        input.read_exact(&mut tail)?;
        let at = (0..=tail.len().saturating_sub(END_BYTES))
            .rev()
            .find(|&at| {
                tail.len() >= END_BYTES
                    && u32_at(&tail, at) == END_OF_DIRECTORY
                    && at + END_BYTES + usize::from(u16_at(&tail, at + 20)) == tail.len()
            })
            .context(not_zip)?;
        let end = &tail[at..];
        let (disk, directory_disk) = (u16_at(end, 4), u16_at(end, 6));
        let (here, count) = (u16_at(end, 8), u16_at(end, 10));
        let (directory_bytes, directory_at) = (u32_at(end, 12), u32_at(end, 16));
        if count == u16::MAX
            || directory_bytes == u32::MAX
            || directory_at == u32::MAX
            || (at >= 20 && u32_at(&tail, at - 20) == ZIP64_LOCATOR)
        {
            return Err(zip64());
        }
        ensure!(
            disk == 0 && directory_disk == 0 && here == count,
            "the archive comes in several parts"
        );
        let count = usize::from(count);
        ensure!(
            count <= max_entries,
            "the archive holds more than {max_entries} entries"
        );
        let end_at = len - tail_len + at as u64;
        let (directory_at, directory_bytes) = (u64::from(directory_at), u64::from(directory_bytes));
        ensure!(directory_at + directory_bytes <= end_at, not_zip);

        input.seek(SeekFrom::Start(directory_at))?;
        let mut directory = BufReader::new((&mut input).take(directory_bytes));
        let mut entries = Vec::with_capacity(count);
        for _ in 0..count {
            let mut header = [0; DIRECTORY_HEADER_BYTES];
            directory.read_exact(&mut header).context(not_zip)?;
            ensure!(u32_at(&header, 0) == DIRECTORY_HEADER, not_zip);
            let (flags, method) = (u16_at(&header, 8), u16_at(&header, 10));
            let (compressed, size) = (u32_at(&header, 20), u32_at(&header, 24));
            let name_bytes = usize::from(u16_at(&header, 28));
            let skipped = u64::from(u16_at(&header, 30)) + u64::from(u16_at(&header, 32));
            let (attributes, offset) = (u32_at(&header, 38), u32_at(&header, 42));
            if compressed == u32::MAX || size == u32::MAX || offset == u32::MAX {
                return Err(zip64());
            }
            ensure!(
                u16_at(&header, 34) == 0,
                "the archive comes in several parts"
            );
            ensure!(
                (1..=max_name).contains(&name_bytes),
                "a name in the archive is empty or longer than {max_name} bytes"
            );
            let mut name = vec![0; name_bytes];
            directory.read_exact(&mut name).context(not_zip)?;
            let name = String::from_utf8(name)
                .ok()
                .context("a name in the archive is not UTF-8")?;
            let passed = io::copy(&mut directory.by_ref().take(skipped), &mut io::sink())?;
            ensure!(passed == skipped, not_zip);
            ensure!(flags & ENCRYPTED == 0, "`{name}` is encrypted");
            ensure!(
                method == DEFLATED || (method == STORED && compressed == size),
                "`{name}` is compressed in a way that is not read here"
            );
            let (compressed, offset) = (u64::from(compressed), u64::from(offset));
            ensure!(
                offset + LOCAL_HEADER_BYTES + compressed <= directory_at,
                not_zip
            );
            // Unix keeps the kind of file in the upper half; other systems
            // leave it empty and mark directories in the lower.
            let kind = match attributes >> 16 & 0o170000 {
                0o120000 => Kind::Link,
                0o040000 => Kind::Directory,
                0 | 0o100000 if name.ends_with('/') || attributes & 0x10 != 0 => Kind::Directory,
                0 | 0o100000 => Kind::File,
                _ => Kind::Special,
            };
            entries.push(Entry {
                name,
                size: u64::from(size),
                kind,
                compressed,
                crc: u32_at(&header, 16),
                method,
                offset,
            });
        }
        Ok(Self { input, entries })
    }

    pub(crate) fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Unpacks an entry into `out`: exactly as many bytes as the directory
    /// announced, and only if they are the ones that were packed.
    pub(crate) fn extract(&mut self, index: usize, out: &mut impl Write) -> Result<()> {
        let entry = &self.entries[index];
        let name = &entry.name;
        self.input.seek(SeekFrom::Start(entry.offset))?;
        let mut header = [0; LOCAL_HEADER_BYTES as usize];
        self.input.read_exact(&mut header)?;
        ensure!(u32_at(&header, 0) == LOCAL_HEADER, "`{name}` is damaged");
        let skipped = i64::from(u16_at(&header, 26)) + i64::from(u16_at(&header, 28));
        self.input.seek(SeekFrom::Current(skipped))?;
        let packed = (&mut self.input).take(entry.compressed);
        let mut content: Box<dyn Read + '_> = match entry.method {
            STORED => Box::new(packed),
            _ => Box::new(DeflateDecoder::new(packed)),
        };
        let mut crc = Crc::new();
        let mut size = 0;
        let mut piece = vec![0; 64 * 1024];
        loop {
            let read = content
                .read(&mut piece)
                .with_context(|| format!("`{name}` is damaged"))?;
            if read == 0 {
                break;
            }
            size += read as u64;
            if size > entry.size {
                bail!("`{name}` is larger than the archive says");
            }
            crc.update(&piece[..read]);
            out.write_all(&piece[..read])?;
        }
        ensure!(
            size == entry.size && crc.sum() == entry.crc,
            "`{name}` is damaged"
        );
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::Cursor;

    use chrono::NaiveDate;

    use super::*;

    fn noon() -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, 10)
            .unwrap()
            .and_hms_opt(12, 0, 0)
            .unwrap()
    }

    /// An archive with these entries.
    pub(crate) fn archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut zip = Writer::new(Cursor::new(Vec::new()));
        for (name, content) in entries {
            zip.start(name, noon()).unwrap();
            zip.write_all(content).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    fn open(bytes: Vec<u8>) -> Result<Reader<Cursor<Vec<u8>>>> {
        Reader::open(Cursor::new(bytes), 100, 200)
    }

    fn content(zip: &mut Reader<Cursor<Vec<u8>>>, index: usize) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        zip.extract(index, &mut out)?;
        Ok(out)
    }

    /// Where the directory's header for the entry `index` starts.
    pub(crate) fn directory_header(bytes: &[u8], index: usize) -> usize {
        let signature = DIRECTORY_HEADER.to_le_bytes();
        (0..bytes.len() - 4)
            .filter(|&at| bytes[at..at + 4] == signature)
            .nth(index)
            .unwrap()
    }

    /// Makes the entry `index` say it is a file of the Unix kind `mode`.
    pub(crate) fn set_mode(bytes: &mut [u8], index: usize, mode: u32) {
        let at = directory_header(bytes, index);
        bytes[at + 38..at + 42].copy_from_slice(&(mode << 16).to_le_bytes());
    }

    #[test]
    fn what_is_written_is_read_back() {
        let long = "all work and no play ".repeat(50_000);
        let entries: [(&str, &[u8]); 4] = [
            ("empty", b""),
            ("notes/ünïcode.md", "# Notes\n".as_bytes()),
            ("long.txt", long.as_bytes()),
            ("noise.bin", &[0, 255, 7, 13, 10, 26]),
        ];
        let bytes = archive(&entries);
        // The long text was worth compressing.
        assert!(bytes.len() < long.len() / 10, "{}", bytes.len());

        let mut zip = open(bytes).unwrap();
        let names: Vec<&str> = zip.entries().iter().map(|e| e.name.as_str()).collect();
        assert_eq!(
            names,
            ["empty", "notes/ünïcode.md", "long.txt", "noise.bin"]
        );
        for (index, (_, expected)) in entries.iter().enumerate() {
            assert_eq!(zip.entries()[index].kind, Kind::File);
            assert_eq!(zip.entries()[index].size, expected.len() as u64);
            assert_eq!(content(&mut zip, index).unwrap(), *expected);
        }
    }

    #[test]
    fn what_is_not_an_archive_is_refused() {
        for junk in [Vec::new(), b"hello".to_vec(), vec![0; 100_000]] {
            let refused = open(junk).err().unwrap().to_string();
            assert_eq!(refused, "not a zip archive");
        }
        // Cut off anywhere, an archive is not one.
        let whole = archive(&[("a", b"one"), ("b", b"two")]);
        for len in [whole.len() - 1, whole.len() / 2, 30] {
            assert!(open(whole[..len].to_vec()).is_err(), "{len}");
        }
    }

    #[test]
    fn more_entries_or_longer_names_than_allowed_are_refused() {
        let bytes = archive(&[("a", b""), ("b", b""), ("c", b"")]);
        let refused = Reader::open(Cursor::new(bytes.clone()), 2, 200)
            .err()
            .unwrap();
        assert_eq!(refused.to_string(), "the archive holds more than 2 entries");
        assert!(Reader::open(Cursor::new(bytes), 3, 200).is_ok());

        let named = archive(&[("a-rather-long-name", b"")]);
        let refused = Reader::open(Cursor::new(named), 3, 10).err().unwrap();
        assert!(
            refused.to_string().contains("longer than 10 bytes"),
            "{refused}"
        );
    }

    #[test]
    fn an_entry_never_unpacks_to_more_than_it_announced() {
        let text = "again and again ".repeat(10_000);
        let mut small = archive(&[("bomb", text.as_bytes())]);
        // The directory claims ten bytes; the data unpacks to far more.
        let at = directory_header(&small, 0);
        small[at + 24..at + 28].copy_from_slice(&10u32.to_le_bytes());
        let mut zip = open(small).unwrap();
        assert_eq!(zip.entries()[0].size, 10);
        let mut out = Vec::new();
        let refused = zip.extract(0, &mut out).err().unwrap().to_string();
        assert_eq!(refused, "`bomb` is larger than the archive says");
        assert!(out.len() <= 10, "{}", out.len());
    }

    #[test]
    fn changed_content_is_noticed() {
        let mut bytes = archive(&[("a", b"some text that is long enough to change")]);
        // Inside the entry's data, behind its header and name.
        bytes[40] ^= 0x55;
        let mut zip = open(bytes).unwrap();
        let refused = content(&mut zip, 0).err().unwrap().to_string();
        assert_eq!(refused, "`a` is damaged");
    }

    #[test]
    fn links_and_other_special_files_are_told_apart() {
        let mut bytes = archive(&[
            ("link", b"/etc/passwd"),
            ("dir/", b""),
            ("pipe", b""),
            ("file", b"x"),
        ]);
        set_mode(&mut bytes, 0, 0o120777);
        set_mode(&mut bytes, 2, 0o010644);
        set_mode(&mut bytes, 3, 0o100755);
        let zip = open(bytes).unwrap();
        let kinds: Vec<Kind> = zip.entries().iter().map(|e| e.kind).collect();
        assert_eq!(
            kinds,
            [Kind::Link, Kind::Directory, Kind::Special, Kind::File]
        );
    }

    #[test]
    fn encrypted_and_oversized_formats_are_refused() {
        let plain = archive(&[("a", b"secret")]);
        let at = directory_header(&plain, 0);

        let mut encrypted = plain.clone();
        encrypted[at + 8] |= 1;
        assert_eq!(
            open(encrypted).err().unwrap().to_string(),
            "`a` is encrypted"
        );

        // A count of 65535 says the real one is in the zip64 records.
        let mut huge = plain.clone();
        let end = huge.len() - END_BYTES;
        huge[end + 8..end + 12].copy_from_slice(&[0xff; 4]);
        assert!(open(huge).err().unwrap().to_string().contains("over 4 GiB"));

        let mut method = plain;
        method[at + 10] = 12;
        let refused = open(method).err().unwrap().to_string();
        assert!(refused.contains("compressed in a way"), "{refused}");
    }
}
