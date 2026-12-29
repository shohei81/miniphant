//! The HTTP proxy of [`DoorWay::Proxy`](super::DoorWay::Proxy). A browser sends
//! it plain requests with their whole address, and `CONNECT` for a websocket and
//! for TLS. Each request but `CONNECT` is a connection of its own to the program,
//! which ends with the answer: the next one of the browser may be for another
//! port.

use std::io;
use std::net::Ipv4Addr;

use aws_lc_rs::{constant_time, rand};
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use mphant_protocol::hex;
use tokio::io::{AsyncWriteExt, copy, copy_bidirectional_with_sizes, split};
use tokio::net::{TcpListener, TcpStream};

use super::http::{Head, malformed, say};
use super::link::loopback;
use super::{Inner, PIECE, usual_port};
use crate::tunnel::Tunnel;

/// The user's name for the proxy. Browsers want one beside the password.
const USER: &str = "miniphant";

/// The proxy on this device's loopback, and what it asks for. The password is a
/// new one each time.
#[derive(Clone, PartialEq, Eq)]
pub struct DoorProxy {
    pub port: u16,
    pub user: String,
    pub password: String,
}

impl std::fmt::Debug for DoorProxy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "DoorProxy({})", self.port)
    }
}

/// Listens where there is room.
pub(super) fn bind() -> io::Result<(DoorProxy, TcpListener)> {
    let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let proxy = DoorProxy {
        port: listener.local_addr()?.port(),
        user: USER.to_owned(),
        password: secret(),
    };
    Ok((proxy, TcpListener::from_std(listener)?))
}

/// Something nobody guesses.
pub(super) fn secret() -> String {
    let mut bytes = [0; 16];
    rand::fill(&mut bytes).expect("the system has random numbers");
    hex::encode(&bytes)
}

pub(super) fn same(one: &str, other: &str) -> bool {
    constant_time::verify_slices_are_equal(one.as_bytes(), other.as_bytes()).is_ok()
}

impl DoorProxy {
    /// Whether a request has the password.
    fn lets_in(&self, request: &Head) -> bool {
        let given = request.get("Proxy-Authorization").and_then(|given| {
            let (kind, given) = given.split_once(' ')?;
            let given = BASE64_STANDARD.decode(given.trim()).ok()?;
            let given = String::from_utf8(given).ok()?;
            kind.eq_ignore_ascii_case("Basic").then_some(given)
        });
        given.is_some_and(|given| same(&given, &format!("{}:{}", self.user, self.password)))
    }
}

/// Serves one connection of the browser.
pub(super) async fn serve(inner: &Inner, stream: &mut TcpStream) -> io::Result<()> {
    let proxy = inner.proxy.as_ref().expect("the way is a proxy");
    let mut buffer = Vec::new();
    let mut request = loop {
        let Some(request) = Head::read(stream, &mut buffer).await? else {
            return Ok(());
        };
        if proxy.lets_in(&request) {
            break request;
        }
        let has_body =
            request.get("Content-Length").is_some() || request.get("Transfer-Encoding").is_some();
        let mut answer = Head::new("HTTP/1.1 407 Proxy Authentication Required");
        answer.add("Proxy-Authenticate", "Basic realm=\"Miniphant\"");
        answer.add("Content-Length", 0);
        // What follows then is no request.
        if has_body {
            answer.add("Connection", "close");
        }
        stream.write_all(&answer.write()).await?;
        if has_body {
            return stream.shutdown().await;
        }
    };
    let (method, target, version) = request.parts()?;
    let connects = method == "CONNECT";
    let (authority, path) = if connects {
        (target, "")
    } else {
        let scheme = target
            .get(..7)
            .filter(|scheme| scheme.eq_ignore_ascii_case("http://"));
        let rest = &target[scheme.ok_or_else(malformed)?.len()..];
        rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()))
    };
    let Some(port) = port(authority, connects) else {
        let sentence = "Only pages of this machine are here.";
        return say(stream, "403 Forbidden", sentence).await;
    };
    if connects {
        return connect(inner, stream, port, &buffer).await;
    }
    let slash = if path.starts_with('/') { "" } else { "/" };
    let first = format!("{method} {slash}{path} {version}");
    request.first = first;
    request.remove("Proxy-Authorization");
    request.remove("Proxy-Connection");
    if request.get("Upgrade").is_none() {
        request.set("Connection", "close");
    }
    let site = inner.sites().iter().find(|site| site.port == port).cloned();
    if let Some(site) = site {
        return site.answer(inner, stream, &request).await.map(drop);
    }
    buffer.splice(..0, request.write());
    pass_on(stream, inner.tunnel(port).await?, &buffer).await
}

/// The port of the machine that `host:port` stands for, if it is the machine
/// itself.
fn port(authority: &str, https: bool) -> Option<u16> {
    let (host, port) = match authority.rfind(':') {
        Some(colon) if !authority[colon..].contains(']') => {
            (&authority[..colon], authority[colon + 1..].parse().ok()?)
        }
        _ => (authority, usual_port(https)),
    };
    let own = host.to_ascii_lowercase().ends_with(".localhost") || loopback(host).is_some();
    own.then_some(port)
}

/// The browser speaks to the program itself from here on. `sent` came already.
async fn connect(inner: &Inner, stream: &mut TcpStream, port: u16, sent: &[u8]) -> io::Result<()> {
    let mut tunnel = inner.tunnel(port).await?;
    if let Err(refusal) = tunnel.opened().await {
        return say(stream, "502 Bad Gateway", &refusal.message).await;
    }
    stream
        .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
        .await?;
    tunnel.write_all(sent).await?;
    copy_bidirectional_with_sizes(stream, &mut tunnel, PIECE, PIECE).await?;
    Ok(())
}

/// One request, whose head `sent` begins with, and its answer.
async fn pass_on(stream: &mut TcpStream, mut tunnel: Tunnel, sent: &[u8]) -> io::Result<()> {
    if let Err(e) = tunnel.write_all(sent).await {
        return say(stream, "502 Bad Gateway", &e.to_string()).await;
    }
    let mut came = Vec::new();
    let (mut from_browser, mut to_browser) = stream.split();
    let (mut from_program, mut to_program) = split(tunnel);
    let asks = async {
        // The rest of what is sent. A program may answer before the end of it.
        let asked = copy(&mut from_browser, &mut to_program).await;
        let _ = to_program.shutdown().await;
        asked
    };
    let answers = async {
        loop {
            let mut answer = match Head::read(&mut from_program, &mut came).await {
                Ok(Some(answer)) => answer,
                Ok(None) => {
                    let sentence = "The program hung up without an answer.";
                    say(&mut to_browser, "502 Bad Gateway", sentence).await?;
                    return Ok(false);
                }
                Err(e) => {
                    say(&mut to_browser, "502 Bad Gateway", &e.to_string()).await?;
                    return Ok(false);
                }
            };
            let status = answer.status()?;
            let goes_on = status == 101;
            // Or the browser would send the next request the same way.
            if !goes_on && status >= 200 {
                answer.remove("Keep-Alive");
                answer.set("Connection", "close");
            }
            to_browser.write_all(&answer.write()).await?;
            if goes_on || status >= 200 {
                break;
            }
        }
        to_browser.write_all(&came).await?;
        copy(&mut from_program, &mut to_browser).await?;
        to_browser.shutdown().await?;
        io::Result::Ok(true)
    };
    tokio::pin!(asks, answers);
    tokio::select! {
        answered = &mut answers => answered.map(drop),
        // It has all that was asked: its answer is still to come.
        _ = &mut asks => answers.await.map(drop),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_machine_itself_is_behind_the_proxy() {
        for (authority, https, leads) in [
            ("localhost:5173", false, Some(5173)),
            ("localhost", false, Some(80)),
            ("[::1]:3000", true, Some(3000)),
            ("127.0.0.1", true, Some(443)),
            ("shop.localhost:3000", false, Some(3000)),
            ("example.com:80", false, None),
            ("localhost.example.com:80", false, None),
            ("192.168.0.7:80", false, None),
            ("localhost:x", false, None),
        ] {
            assert_eq!(port(authority, https), leads, "{authority}");
        }
    }

    #[test]
    fn the_password_is_needed_and_not_shown() {
        let proxy = DoorProxy {
            port: 1,
            user: USER.into(),
            password: secret(),
        };
        assert!(!format!("{proxy:?}").contains(&proxy.password));
        let with = |user: &str, password: &str| {
            let mut head = Head::new("GET http://localhost/ HTTP/1.1");
            let given = BASE64_STANDARD.encode(format!("{user}:{password}"));
            head.add("Proxy-Authorization", format!("Basic {given}"));
            proxy.lets_in(&head)
        };
        assert!(with(USER, &proxy.password));
        assert!(!with(USER, ""));
        assert!(!with(USER, &secret()));
        assert!(!with("", &proxy.password));
        assert!(!proxy.lets_in(&Head::new("GET http://localhost/ HTTP/1.1")));
    }
}
