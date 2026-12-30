//! Whether what listens on a port serves pages, and the title of its first one:
//! asked as a browser asks, once.

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use mphant_protocol::ask::plain;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::time::{Instant, timeout_at};
use tokio_rustls::TlsConnector;

use crate::connect::reach;

/// How long it may take, and how much of its answer is read.
const PATIENCE: Duration = Duration::from_secs(1);
const MOST: u64 = 64 * 1024;
/// The most characters of a title.
const TITLE: usize = 200;

/// What came back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Heard {
    Page {
        https: bool,
        title: Option<String>,
    },
    /// Nothing yet. A server that builds its page first is that way.
    Silence,
    /// No HTTP, or nothing for people.
    Other,
}

pub(super) async fn of(port: u16) -> Heard {
    let until = Instant::now() + PATIENCE;
    let plain = ask(port, false, until).await;
    if !plain.as_deref().is_some_and(wants_tls) {
        return read(plain, false);
    }
    match read(ask(port, true, until).await, true) {
        // It answered before, though not to this.
        Heard::Silence => Heard::Other,
        heard => heard,
    }
}

/// How the server begins to answer; none when it says nothing until then. An
/// empty answer is one: it hung up.
async fn ask(port: u16, https: bool, until: Instant) -> Option<Vec<u8>> {
    let mut answer = Vec::new();
    let asked = async {
        let stream = reach(port).await.ok()?;
        if https {
            let name = ServerName::try_from("localhost").expect("static name is valid");
            let connector = TlsConnector::from(ANYBODY.clone());
            let stream = connector.connect(name, stream).await.ok()?;
            hear(stream, port, &mut answer).await;
        } else {
            hear(stream, port, &mut answer).await;
        }
        Some(())
    };
    match timeout_at(until, asked).await {
        Ok(Some(())) => Some(answer),
        Ok(None) => Some(Vec::new()),
        Err(_) => (!answer.is_empty()).then_some(answer),
    }
}

async fn hear(mut stream: impl AsyncRead + AsyncWrite + Unpin, port: u16, answer: &mut Vec<u8>) {
    let request = format!(
        "GET / HTTP/1.1\r\nHost: localhost:{port}\r\nAccept: text/html\r\nUser-Agent: Miniphant\r\nConnection: close\r\n\r\n"
    );
    if stream.write_all(request.as_bytes()).await.is_err() {
        return;
    }
    let mut stream = stream.take(MOST);
    while let Ok(1..) = stream.read_buf(answer).await {
        // The rest of the page may be long in coming.
        if title(answer).is_some() {
            return;
        }
    }
}

/// Whether this is how a server says that it speaks TLS: with an alert, by
/// hanging up, or in words.
fn wants_tls(answer: &[u8]) -> bool {
    let told = |answer: &[u8]| {
        let said = String::from_utf8_lossy(answer).to_ascii_lowercase();
        said.contains("https") || said.contains("ssl")
    };
    answer.is_empty()
        || answer.starts_with(b"\x15\x03")
        || status(answer) == Some(400) && told(answer)
}

fn status(answer: &[u8]) -> Option<u16> {
    let line = answer.strip_prefix(b"HTTP/1.")?.get(2..5)?;
    std::str::from_utf8(line).ok()?.parse().ok()
}

fn read(answer: Option<Vec<u8>>, https: bool) -> Heard {
    let Some(answer) = answer else {
        return Heard::Silence;
    };
    // Where a debugger waits for websockets, Node.js says this to a browser.
    let debugger = b"WebSockets request was expected";
    if status(&answer).is_none() || answer.windows(debugger.len()).any(|part| part == debugger) {
        return Heard::Other;
    }
    let title = title(&answer);
    Heard::Page { https, title }
}

/// The title of the page in an answer, once all of it is there.
fn title(answer: &[u8]) -> Option<String> {
    let find = |from: usize, what: &[u8]| {
        let mut parts = answer.get(from..)?.windows(what.len());
        let at = parts.position(|part| part.eq_ignore_ascii_case(what))?;
        Some(from + at)
    };
    let body = find(0, b"\r\n\r\n")? + 4;
    let start = find(find(body, b"<title")?, b">")? + 1;
    let end = find(start, b"</title")?;
    let is_chunked = find(0, b"transfer-encoding: chunked").is_some_and(|at| at < body);
    let text = String::from_utf8_lossy(&answer[start..end]);
    // Between two chunks stands how long the second is.
    let chunk = text.split_once("\r\n").filter(|_| is_chunked);
    let chunk = chunk.and_then(|(before, rest)| Some((before, rest.split_once("\r\n")?)));
    let text = match chunk {
        Some((before, (size, after))) if u32::from_str_radix(size, 16).is_ok() => {
            format!("{before}{after}")
        }
        _ => text.into_owned(),
    };
    let title = plain(&decoded(&text), TITLE);
    (!title.is_empty()).then_some(title)
}

/// Without the entities a title usually has.
fn decoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('&') {
        out.push_str(before);
        let sign = after.split_once(';').and_then(|(name, after)| {
            let sign = match name {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                "nbsp" => ' ',
                "middot" => '·',
                "ndash" => '–',
                "mdash" => '—',
                _ => {
                    let number = name.strip_prefix('#')?;
                    let number = match number.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16),
                        None => number.parse(),
                    };
                    char::from_u32(number.ok()?)?
                }
            };
            Some((sign, after))
        });
        rest = match sign {
            Some((sign, after)) => {
                out.push(sign);
                after
            }
            None => {
                out.push('&');
                after
            }
        };
    }
    out.push_str(rest);
    out
}

/// A server on this machine's loopback has whatever certificate it made up.
#[derive(Debug)]
struct Anybody;

static ANYBODY: LazyLock<Arc<ClientConfig>> = LazyLock::new(|| {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .expect("the provider has TLS 1.3")
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Anybody))
        .with_no_client_auth();
    Arc::new(config)
});

impl ServerCertVerifier for Anybody {
    fn verify_server_cert(
        &self,
        _shown: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _shown: &CertificateDer<'_>,
        _signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _shown: &CertificateDer<'_>,
        _signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        rustls::crypto::aws_lc_rs::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_is_read_as_a_browser_shows_it() {
        let titled = |head: &str, body: &str| title(format!("{head}\r\n\r\n{body}").as_bytes());
        let ok = "HTTP/1.1 200 OK";
        for (body, shown) in [
            ("<html><Title>My\n  shop</TITLE>", Some("My shop")),
            (
                "<title lang=\"en\">A &amp; B &#8211; &#x2713; &c;</title>",
                Some("A & B – ✓ &c;"),
            ),
            (
                "<title>A\x1b]52;c;eA==\x07 \u{9b}2J&#x202e;B</title>",
                Some("A]52;c;eA== 2JB"),
            ),
            ("<title>\x1b</title>", None),
            ("<title></title>", None),
            ("<title>cut", None),
            ("{\"title\":1}", None),
        ] {
            assert_eq!(titled(ok, body).as_deref(), shown, "{body}");
        }
        let chunked = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked";
        let cut = "9\r\n<title>My\r\n10\r\n shop</title>\r\n0\r\n";
        assert_eq!(titled(chunked, cut).as_deref(), Some("My shop"));
    }

    #[test]
    fn what_speaks_no_http_is_no_page() {
        let read = |answer: &[u8]| read(Some(answer.to_vec()), false);
        assert_eq!(read(b"-ERR unknown command 'GET'\r\n"), Heard::Other);
        let debugger = b"HTTP/1.0 400 Bad Request\r\n\r\nWebSockets request was expected\r\n";
        assert_eq!(read(debugger), Heard::Other);
        let missing = b"HTTP/1.1 404 Not Found\r\n\r\n{}";
        let title = None;
        assert_eq!(
            read(missing),
            Heard::Page {
                https: false,
                title
            }
        );
        assert!(wants_tls(b"\x15\x03\x01\0\x02"));
        assert!(wants_tls(
            b"HTTP/1.0 400 Bad Request\r\n\r\nClient sent an HTTP request to an HTTPS server.\n"
        ));
        assert!(!wants_tls(missing));
    }
}
