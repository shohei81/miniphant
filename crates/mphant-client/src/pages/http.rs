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
        let value = std::str::from_utf8(&field[name.len() + 1..]).ok()?;
        Some(value.trim())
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

fn is(field: &[u8], name: &str) -> bool {
    let start = field.split_at_checked(name.len());
    start.is_some_and(|(start, rest)| {
        start.eq_ignore_ascii_case(name.as_bytes()) && rest.first() == Some(&b':')
    })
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
