//! As much of HTTP/1.1 as the way to a page needs: the head of a request or an
//! answer, read, changed and written again. What it does not know goes on as it
//! came.

use std::io::{self, ErrorKind};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// The longest head, which is as much as browsers and servers take.
const LONGEST: usize = 256 * 1024;

pub(super) struct Head {
    /// The first line: `GET / HTTP/1.1`.
    pub first: String,
    /// The other lines.
    fields: Vec<Vec<u8>>,
}

impl Head {
    pub(super) fn new(first: &str) -> Self {
        Self {
            first: first.to_owned(),
            fields: Vec::new(),
        }
    }

    /// Reads the next one. What came behind it stays in `buffer`. None when the
    /// other side sends no more.
    pub(super) async fn read(
        stream: &mut (impl AsyncRead + Unpin),
        buffer: &mut Vec<u8>,
    ) -> io::Result<Option<Self>> {
        let mut seen = 0;
        let end = loop {
            // The four bytes may have come in two pieces.
            let from = usize::saturating_sub(seen, 3);
            if let Some(at) = buffer[from..]
                .windows(4)
                .position(|four| four == b"\r\n\r\n")
            {
                break from + at;
            }
            seen = buffer.len();
            if seen > LONGEST {
                return Err(malformed());
            }
            if stream.read_buf(buffer).await? == 0 {
                return match seen {
                    0 => Ok(None),
                    _ => Err(ErrorKind::UnexpectedEof.into()),
                };
            }
        };
        let head: Vec<u8> = buffer.drain(..end + 4).take(end).collect();
        let mut lines = head.split(|&b| b == b'\n');
        let mut lines = lines
            .by_ref()
            .map(|line| line.strip_suffix(b"\r").unwrap_or(line));
        let first = lines.next().unwrap_or_default();
        Ok(Some(Self {
            first: String::from_utf8(first.to_vec()).map_err(|_| malformed())?,
            fields: lines.map(<[u8]>::to_vec).collect(),
        }))
    }

    /// The three parts of the first line.
    pub(super) fn parts(&self) -> io::Result<(&str, &str, &str)> {
        let mut parts = self.first.splitn(3, ' ');
        let mut next = || parts.next().ok_or_else(malformed);
        Ok((next()?, next()?, next().unwrap_or_default()))
    }

    /// The status of an answer.
    pub(super) fn status(&self) -> io::Result<u16> {
        let (version, status, _) = self.parts()?;
        if !version.starts_with("HTTP/") {
            return Err(malformed());
        }
        status.parse().map_err(|_| malformed())
    }

    pub(super) fn get(&self, name: &str) -> Option<&str> {
        let field = self.fields.iter().find(|field| is(field, name))?;
        value(field, name)
    }

    /// Each time that it says something of this; none for what is no text.
    fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = Option<&'a str>> {
        let fields = self.fields.iter().filter(move |field| is(field, name));
        fields.map(move |field| value(field, name))
    }

    pub(super) fn remove(&mut self, name: &str) {
        self.fields.retain(|field| !is(field, name));
    }

    pub(super) fn add(&mut self, name: &str, value: impl std::fmt::Display) {
        self.fields.push(format!("{name}: {value}").into_bytes());
    }

    /// The same with `value` in place of what it said.
    pub(super) fn set(&mut self, name: &str, value: impl std::fmt::Display) {
        self.remove(name);
        self.add(name, value);
    }

    pub(super) fn write(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(1024);
        let first = std::iter::once(self.first.as_bytes());
        for line in first.chain(self.fields.iter().map(Vec::as_slice)) {
            out.extend_from_slice(line);
            out.extend_from_slice(b"\r\n");
        }
        out.extend_from_slice(b"\r\n");
        out
    }
}

/// How a connection begins.
pub(super) enum First {
    /// With a request, and what came behind its head.
    Request(Head, Vec<u8>),
    /// With something that is no HTTP/1, such as TLS.
    Other(Vec<u8>),
}

impl First {
    /// Hears it, of which `came` is there; none when the other side says nothing and
    /// hangs up.
    pub(super) async fn read(
        stream: &mut (impl AsyncRead + Unpin),
        mut came: Vec<u8>,
    ) -> io::Result<Option<Self>> {
        loop {
            let line = came.split(|&b| b == b'\n').next().unwrap_or_default();
            let method = line.split(|&b| b == b' ').next().unwrap_or_default();
            if !method.iter().all(|&b| is_token(b)) || came.len() > LONGEST {
                return Ok(Some(Self::Other(came)));
            }
            if line.len() < came.len() {
                let version = line.windows(8).any(|part| part == b" HTTP/1.");
                if !version {
                    return Ok(Some(Self::Other(came)));
                }
                let head = Head::read(stream, &mut came).await?;
                return Ok(head.map(|head| Self::Request(head, came)));
            }
            if stream.read_buf(&mut came).await? == 0 {
                return Ok((!came.is_empty()).then_some(Self::Other(came)));
            }
        }
    }
}

/// What the name of a method is made of.
fn is_token(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte)
}

/// Whether a request comes from a page of a machine itself, or from who typed its
/// address. A site of the internet can have a browser ask as well: by a name that
/// leads here since a moment ago, which shows in `Host`, or for its own page, which
/// shows in `Origin`. One that hides its origin may be any, and only reads.
pub(super) fn is_from_here(request: &Head) -> bool {
    let own = |authority: &str| super::link::own_port(authority, false).is_some();
    let hosts = request.all("Host").all(|host| host.is_some_and(own));
    let reads = matches!(request.parts(), Ok(("GET" | "HEAD", ..)))
        && request.all("Upgrade").next().is_none();
    let origins = request.all("Origin").all(|origin| match origin {
        Some("null") => reads,
        Some(origin) => origin.split_once("://").is_some_and(|(_, host)| own(host)),
        None => false,
    });
    hosts && origins
}

fn is(field: &[u8], name: &str) -> bool {
    let start = field.split_at_checked(name.len());
    start.is_some_and(|(start, rest)| {
        start.eq_ignore_ascii_case(name.as_bytes()) && rest.first() == Some(&b':')
    })
}

/// What a field of this `name` says, if that is text.
fn value<'a>(field: &'a [u8], name: &str) -> Option<&'a str> {
    let value = std::str::from_utf8(&field[name.len() + 1..]).ok()?;
    Some(value.trim())
}

pub(super) fn malformed() -> io::Error {
    io::Error::new(ErrorKind::InvalidData, "no HTTP")
}

/// Answers with a sentence and hangs up. `Proxy-Status` tells an app that it is
/// not the program that says so.
pub(super) async fn say(
    stream: &mut (impl AsyncWrite + Unpin),
    status: &str,
    sentence: &str,
) -> io::Result<()> {
    let mut head = Head::new(&format!("HTTP/1.1 {status}"));
    head.add("Content-Type", "text/plain; charset=utf-8");
    head.add("Content-Length", sentence.len());
    head.add("Cache-Control", "no-store");
    head.add("Proxy-Status", "miniphant");
    head.add("Connection", "close");
    let mut answer = head.write();
    answer.extend_from_slice(sentence.as_bytes());
    stream.write_all(&answer).await?;
    stream.shutdown().await
}

/// Text with its `%20` as what they stand for; none when that is no text.
pub(super) fn decoded(text: &str) -> Option<String> {
    let mut out = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        out.push(match byte {
            b'%' => {
                let mut digit = || char::from(bytes.next()?).to_digit(16);
                (digit()? << 4 | digit()?) as u8
            }
            byte => byte,
        });
    }
    String::from_utf8(out).ok()
}

/// A path as an address has it.
pub(super) fn encoded(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for byte in path.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'-' | b'.' | b'_' | b'~' => {
                out.push(byte.into());
            }
            byte => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_head_goes_on_as_it_came_but_for_what_was_changed() {
        let came =
            b"POST /a HTTP/1.1\r\nHost: localhost\r\nconnection: keep-alive\r\nX: \xe9\r\n\r\nbody";
        let mut buffer = came[..20].to_vec();
        let mut rest = &came[20..];
        let head = Head::read(&mut rest, &mut buffer).await.unwrap();
        let mut head = head.unwrap();
        assert_eq!(buffer, b"body");
        assert_eq!(head.parts().unwrap(), ("POST", "/a", "HTTP/1.1"));
        assert_eq!(head.get("Connection"), Some("keep-alive"));
        assert_eq!(head.get("Conn"), None);
        head.set("Connection", "close");
        assert_eq!(
            head.write(),
            b"POST /a HTTP/1.1\r\nHost: localhost\r\nX: \xe9\r\nConnection: close\r\n\r\n"
        );

        let read = async |came: &[u8]| Head::read(&mut &*came, &mut Vec::new()).await;
        assert!(read(b"").await.unwrap().is_none());
        assert!(read(b"GET / HT").await.is_err(), "cut short");
        assert!(read(&vec![b'a'; LONGEST + 9]).await.is_err(), "without end");
    }

    #[tokio::test]
    async fn only_what_is_no_http_goes_unheard() {
        let first = async |came: &[u8]| First::read(&mut &*came, Vec::new()).await.unwrap();
        let tls = b"\x16\x03\x01\x02\x00\x01\n HTTP/1.1\r\n\r\n";
        for other in [
            &tls[..],
            b"who?",
            b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n",
            b"abc",
        ] {
            let Some(First::Other(came)) = first(other).await else {
                panic!("{other:?} is a request");
            };
            assert_eq!(came, other);
        }
        assert!(first(b"").await.is_none());
        let odd = b"m-search /a HTTP/1.1\r\nHost: evil.example\r\n\r\nrest";
        let Some(First::Request(head, rest)) = first(odd).await else {
            panic!("a page may name its method as it likes");
        };
        assert_eq!(
            (head.get("host"), &*rest),
            (Some("evil.example"), &b"rest"[..])
        );
        assert!(!is_from_here(&head));
    }

    #[test]
    fn a_path_crosses_an_address_whole() {
        let path = "Bild ä#1/100%.html";
        let address = encoded(path);
        assert_eq!(address, "Bild%20%C3%A4%231/100%25.html");
        assert_eq!(decoded(&address).as_deref(), Some(path));
        for odd in ["%", "%2", "%zz", "%ff"] {
            assert_eq!(decoded(odd), None, "{odd}");
        }
    }
}
