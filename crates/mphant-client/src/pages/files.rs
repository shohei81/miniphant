//! The files of a session's folder, served to a web view as a web server would:
//! a page opened as `file://` may load no modules and fetch nothing.

use std::collections::BTreeSet;
use std::io::{self, ErrorKind};
use std::ops::Range;
use std::sync::Mutex;

use mphant_protocol::{Part, Why};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::Semaphore;
use tokio::task::AbortHandle;

use super::http::{Head, decoded, encoded, malformed, say};
use super::proxy::{same, secret};
use super::{DoorWay, Inner};
use crate::client::FilePart;
use crate::replies::Refusal;

/// How much of a file is asked for at once. A longer one comes in pieces, as
/// fast as the web view takes them.
const PIECE: u64 = 2 * 1024 * 1024;
/// How many are on their way at once. The hub has room for this many of a
/// connection, and for terminals beside them.
const AT_ONCE: usize = 16;

/// By what the first address lets the web view in.
const KEY: &str = "miniphant-key";

/// The files of one session, at a port of their own: to a web view what they keep
/// is apart from every other page.
pub(super) struct Site {
    pub session: String,
    pub port: u16,
    /// Another program of this device could go to the port, too. It is served
    /// only with this, which the web view gets as a cookie with the first page.
    key: String,
    /// The folders of the pages that were opened, `dist` for `dist/index.html`.
    /// What was built to be served from there names its files from `/` on.
    roots: Mutex<BTreeSet<String>>,
    reading: Semaphore,
    /// What serves it at the port, if something listens there.
    pub task: Mutex<Option<AbortHandle>>,
}

/// A port for files that nobody listens at.
pub(super) fn made_up_port() -> u16 {
    let mut bytes = [0; 2];
    aws_lc_rs::rand::fill(&mut bytes).expect("the system has random numbers");
    // Of those that are for passing use.
    u16::from_ne_bytes(bytes) | 0xc000
}

/// What a request is answered with.
enum Found {
    File {
        path: String,
        first: FilePart,
        range: Option<Range<u64>>,
    },
    /// It is a folder with a page in it, and is to be named as one.
    Folder,
    /// No part of the file is where the request says. It is this long.
    Beyond(u64),
}

impl Site {
    pub(super) fn new(session: &str, port: u16) -> Self {
        Self {
            session: session.to_owned(),
            port,
            key: secret(),
            roots: Mutex::default(),
            reading: Semaphore::new(AT_ONCE),
            task: Mutex::default(),
        }
    }

    /// Where the file at `path` is for the web view.
    pub(super) fn address(&self, path: &str, way: DoorWay) -> String {
        let path = path.trim_start_matches("./");
        if let Some((folder, _)) = path.rsplit_once('/') {
            let mut roots = self.roots.lock().expect("roots lock");
            roots.insert(folder.to_owned());
        }
        let (port, path) = (self.port, encoded(path));
        match way {
            DoorWay::Ports => format!("http://localhost:{port}/{path}?{KEY}={}", self.key),
            DoorWay::Proxy => format!("http://localhost:{port}/{path}"),
        }
    }

    /// Serves one connection to the port itself, as long as it lasts.
    pub(super) async fn serve(
        &self,
        inner: &Inner,
        stream: &mut (impl AsyncRead + AsyncWrite + Unpin),
    ) -> io::Result<()> {
        let mut buffer = Vec::new();
        while let Some(request) = Head::read(stream, &mut buffer).await? {
            let (_, target, _) = request.parts()?;
            let given = target.split_once('?').and_then(|(path, query)| {
                let key = query.strip_prefix(KEY)?.strip_prefix('=')?;
                same(key, &self.key).then_some(path)
            });
            // The page is not to see the key in its address.
            if let Some(path) = given {
                let mut answer = Head::new("HTTP/1.1 302 Found");
                answer.add("Location", path);
                let (cookie, key) = (self.cookie(), &self.key);
                answer.add(
                    "Set-Cookie",
                    format_args!("{cookie}={key}; Path=/; HttpOnly; SameSite=Lax"),
                );
                answer.add("Content-Length", 0);
                answer.add("Cache-Control", "no-store");
                stream.write_all(&answer.write()).await?;
                continue;
            }
            if !self.knows(&request) {
                let sentence = "Open this page in Miniphant.";
                return say(stream, "403 Forbidden", sentence).await;
            }
            if !self.answer(inner, stream, &request).await? {
                break;
            }
        }
        Ok(())
    }

    /// Cookies of one host are the same for all its ports.
    fn cookie(&self) -> String {
        format!("{KEY}-{}", self.port)
    }

    fn knows(&self, request: &Head) -> bool {
        let name = self.cookie();
        let mut cookies = request.get("Cookie").unwrap_or_default().split(';');
        cookies.any(|cookie| {
            let cookie = cookie.trim().split_once('=');
            cookie.is_some_and(|(its, key)| its == name && same(key, &self.key))
        })
    }

    /// Answers one request, and says whether another may follow.
    pub(super) async fn answer(
        &self,
        inner: &Inner,
        stream: &mut (impl AsyncWrite + Unpin),
        request: &Head,
    ) -> io::Result<bool> {
        let (method, target, _) = request.parts()?;
        if method != "GET" && method != "HEAD" {
            let sentence = "A file is only read.";
            say(stream, "405 Method Not Allowed", sentence).await?;
            return Ok(false);
        }
        let asked = target.split(['?', '#']).next().unwrap_or_default();
        let path = decoded(asked).ok_or_else(malformed)?;
        let path = path.trim_start_matches('/');
        let range = request.get("Range").and_then(Asked::read);
        let closes = request
            .get("Connection")
            .is_some_and(|c| c.eq_ignore_ascii_case("close"));

        let mut answer;
        let (path, first, range) = match self.find(inner, path, range).await {
            Ok(Found::File { path, first, range }) => (path, first, range),
            Ok(Found::Folder) => {
                answer = Head::new("HTTP/1.1 301 Moved Permanently");
                answer.add("Location", format_args!("{asked}/"));
                return end(stream, answer, closes).await;
            }
            Ok(Found::Beyond(whole)) => {
                answer = Head::new("HTTP/1.1 416 Range Not Satisfiable");
                answer.add("Content-Range", format_args!("bytes */{whole}"));
                return end(stream, answer, closes).await;
            }
            Err(refusal) => {
                let status = match refusal.why {
                    Some(Why::Missing) => "404 Not Found",
                    Some(Why::Outside | Why::Denied | Why::WatchOnly) => "403 Forbidden",
                    _ => "502 Bad Gateway",
                };
                say(stream, status, &refusal.message).await?;
                return Ok(false);
            }
        };
        let FilePart { bytes, whole } = first;
        let sends = match range {
            Some(range) => {
                answer = Head::new("HTTP/1.1 206 Partial Content");
                let last = range.end - 1;
                let said = format!("bytes {}-{last}/{whole}", range.start);
                answer.add("Content-Range", said);
                range
            }
            None => {
                answer = Head::new("HTTP/1.1 200 OK");
                0..whole
            }
        };
        answer.add("Content-Type", kind(&path));
        answer.add("Content-Length", sends.end - sends.start);
        answer.add("Accept-Ranges", "bytes");
        // The agent changes it any moment.
        answer.add("Cache-Control", "no-store");
        if closes {
            answer.add("Connection", "close");
        }
        stream.write_all(&answer.write()).await?;
        if method == "GET" {
            self.send(inner, stream, &path, sends, bytes, whole).await?;
        }
        if closes {
            stream.shutdown().await?;
        }
        Ok(!closes)
    }

    /// Sends this much of a file, of which `bytes` are the beginning.
    async fn send(
        &self,
        inner: &Inner,
        stream: &mut (impl AsyncWrite + Unpin),
        path: &str,
        sends: Range<u64>,
        mut bytes: Vec<u8>,
        whole: u64,
    ) -> io::Result<()> {
        let mut at = sends.start;
        loop {
            let left = usize::try_from(sends.end - at).unwrap_or(usize::MAX);
            bytes.truncate(left);
            stream.write_all(&bytes).await?;
            at += bytes.len() as u64;
            if at == sends.end {
                return Ok(());
            }
            let next = self.read(inner, path, at, PIECE).await;
            let next = next.map_err(|refusal| io::Error::other(refusal.message))?;
            // Two halves of two files are none.
            if next.whole != whole || next.bytes.is_empty() {
                return Err(ErrorKind::UnexpectedEof.into());
            }
            bytes = next.bytes;
        }
    }

    /// The file a page means with `path`: that one, the page of a folder, or one
    /// below the folder of a page that was opened.
    async fn find(
        &self,
        inner: &Inner,
        path: &str,
        range: Option<Asked>,
    ) -> Result<Found, Refusal> {
        let is_folder = path.is_empty() || path.ends_with('/');
        let named = match is_folder {
            true => format!("{path}index.html"),
            false => path.to_owned(),
        };
        let missing = match self.begin(inner, named, range).await {
            Err(refusal) if refusal.why == Some(Why::Missing) => refusal,
            found => return found,
        };
        if !is_folder {
            let page = format!("{path}/index.html");
            if self.read(inner, &page, 0, 0).await.is_ok() {
                return Ok(Found::Folder);
            }
        }
        let roots = self.roots.lock().expect("roots lock").clone();
        for root in roots {
            if !is_folder
                && let Ok(found) = self.begin(inner, format!("{root}/{path}"), range).await
            {
                return Ok(found);
            }
        }
        Err(missing)
    }

    /// The beginning of what is asked for of a file.
    async fn begin(
        &self,
        inner: &Inner,
        path: String,
        asked: Option<Asked>,
    ) -> Result<Found, Refusal> {
        let from = match asked {
            Some(Asked::Last(_)) => return self.last(inner, path, asked).await,
            Some(Asked::From(from, _)) => from,
            None => 0,
        };
        let most = match asked {
            Some(Asked::From(from, Some(last))) => PIECE.min((last - from).saturating_add(1)),
            _ => PIECE,
        };
        let first = self.read(inner, &path, from, most).await?;
        let range = match asked.map(|asked| asked.within(first.whole)) {
            Some(None) => return Ok(Found::Beyond(first.whole)),
            range => range.flatten(),
        };
        Ok(Found::File { path, first, range })
    }

    /// The same for so many bytes at its end: how long it is has to be known.
    async fn last(
        &self,
        inner: &Inner,
        path: String,
        asked: Option<Asked>,
    ) -> Result<Found, Refusal> {
        let whole = self.read(inner, &path, 0, 0).await?.whole;
        let Some(range) = asked.and_then(|asked| asked.within(whole)) else {
            return Ok(Found::Beyond(whole));
        };
        let first = self.read(inner, &path, range.start, PIECE).await?;
        let range = Some(range);
        Ok(Found::File { path, first, range })
    }

    async fn read(
        &self,
        inner: &Inner,
        path: &str,
        from: u64,
        most: u64,
    ) -> Result<FilePart, Refusal> {
        let away = |e: String| Refusal::from(e);
        let _room = self
            .reading
            .acquire()
            .await
            .map_err(|e| away(e.to_string()))?;
        let (client, _) = inner.client().await.map_err(|e| away(e.to_string()))?;
        let part = client.download_for_page(
            self.session.clone(),
            path.to_owned(),
            Part { from, most },
            String::new(),
        );
        part.await.map_err(|e| away(e.to_string()))?
    }
}

/// Answers without a body.
async fn end(
    stream: &mut (impl AsyncWrite + Unpin),
    mut answer: Head,
    closes: bool,
) -> io::Result<bool> {
    answer.add("Content-Length", 0);
    answer.add("Cache-Control", "no-store");
    if closes {
        answer.add("Connection", "close");
    }
    stream.write_all(&answer.write()).await?;
    if closes {
        stream.shutdown().await?;
    }
    Ok(!closes)
}

/// The part a request asks for. Of several it gets the whole file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asked {
    /// From here to there, both included, or to the end.
    From(u64, Option<u64>),
    Last(u64),
}

impl Asked {
    fn read(field: &str) -> Option<Self> {
        let (from, to) = field.strip_prefix("bytes=")?.split_once('-')?;
        let (from, to) = (from.trim(), to.trim());
        if from.is_empty() {
            return to.parse().ok().map(Self::Last);
        }
        let from = from.parse().ok()?;
        match to {
            "" => Some(Self::From(from, None)),
            to => to
                .parse()
                .ok()
                .filter(|&to| to >= from)
                .map(|to| Self::From(from, Some(to))),
        }
    }

    /// What of it is in a file this long.
    fn within(self, whole: u64) -> Option<Range<u64>> {
        let range = match self {
            Self::From(from, to) => from..to.map_or(whole, |to| to.saturating_add(1).min(whole)),
            Self::Last(count) => whole.saturating_sub(count)..whole,
        };
        (!range.is_empty()).then_some(range)
    }
}

/// What a file is, by its ending.
fn kind(path: &str) -> &'static str {
    let ending = path
        .rsplit('/')
        .next()
        .and_then(|name| name.rsplit_once('.'));
    let ending = ending.map_or(String::new(), |(_, ending)| ending.to_ascii_lowercase());
    match ending.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "xhtml" => "application/xhtml+xml; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" | "cjs" => "text/javascript; charset=utf-8",
        "json" | "map" => "application/json; charset=utf-8",
        "webmanifest" => "application/manifest+json; charset=utf-8",
        "txt" | "md" | "log" => "text/plain; charset=utf-8",
        "csv" => "text/csv; charset=utf-8",
        "vtt" => "text/vtt; charset=utf-8",
        "xml" => "text/xml; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "bmp" => "image/bmp",
        "mp4" | "m4v" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "ogv" => "video/ogg",
        "mp3" => "audio/mpeg",
        "m4a" | "aac" => "audio/mp4",
        "wav" => "audio/wav",
        "ogg" | "oga" | "opus" => "audio/ogg",
        "flac" => "audio/flac",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "wasm" => "application/wasm",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_is_what_the_file_has_of_it() {
        for (field, whole, range) in [
            ("bytes=0-1", 10, Some(0..2)),
            ("bytes=4-", 10, Some(4..10)),
            ("bytes=4-99", 10, Some(4..10)),
            ("bytes=-3", 10, Some(7..10)),
            ("bytes=-30", 10, Some(0..10)),
            ("bytes=10-", 10, None),
            ("bytes=0-", 0, None),
        ] {
            let asked = Asked::read(field).unwrap();
            assert_eq!(asked.within(whole), range, "{field} of {whole}");
        }
        for field in ["bytes=0-1,4-5", "bytes=5-4", "lines=1-2", "bytes=-"] {
            assert_eq!(Asked::read(field), None, "{field}");
        }
    }

    #[test]
    fn a_name_tells_what_a_file_is() {
        assert_eq!(kind("a/b.min.JS"), "text/javascript; charset=utf-8");
        assert_eq!(kind("a.mp4/README"), "application/octet-stream");
    }
}
