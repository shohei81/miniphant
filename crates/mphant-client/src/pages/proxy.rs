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
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};

use super::Inner;
use super::http::{First, Head, is_from_here, malformed, say};
use super::link::own_port;
use super::relay::relay;

/// The user's name for the proxy. Browsers want one beside the password.
const USER: &str = "miniphant";

/// The proxy on this device's loopback, and what it asks for. The password is a
/// new one each time, and so is the realm it asks in: a page can ask for a password,
/// too, and is not to get this one.
#[derive(Clone, PartialEq, Eq)]
pub struct DoorProxy {
    pub port: u16,
    pub realm: String,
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
        realm: format!("{USER}-{}", secret()),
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

/// Hears a request of the browser that has the password, and what came behind it.
pub(super) async fn hear(
    proxy: &DoorProxy,
    stream: &mut TcpStream,
) -> io::Result<Option<(Head, Vec<u8>)>> {
    let mut buffer = Vec::new();
    loop {
        let Some(request) = Head::read(stream, &mut buffer).await? else {
            return Ok(None);
        };
        if proxy.lets_in(&request) {
            return Ok(Some((request, buffer)));
        }
        let has_body =
            request.get("Content-Length").is_some() || request.get("Transfer-Encoding").is_some();
        let mut answer = Head::new("HTTP/1.1 407 Proxy Authentication Required");
        let realm = &proxy.realm;
        answer.add(
            "Proxy-Authenticate",
            format_args!("Basic realm=\"{realm}\""),
        );
        answer.add("Content-Length", 0);
        // What follows then is no request.
        if has_body {
            answer.add("Connection", "close");
        }
        stream.write_all(&answer.write()).await?;
        if has_body {
            stream.shutdown().await?;
            return Ok(None);
        }
    }
}

/// Answers a request that has the password. `sent` came behind it.
pub(super) async fn serve(
    inner: &Inner,
    stream: &mut TcpStream,
    mut request: Head,
    sent: Vec<u8>,
) -> io::Result<()> {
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
    let Some(port) = own_port(authority, connects) else {
        let sentence = "Only pages of this machine are here.";
        return say(stream, "403 Forbidden", sentence).await;
    };
    if connects {
        return connect(inner, stream, port, sent).await;
    }
    let slash = if path.starts_with('/') { "" } else { "/" };
    let first = format!("{method} {slash}{path} {version}");
    request.first = first;
    request.remove("Proxy-Authorization");
    request.remove("Proxy-Connection");
    let site = inner.sites().iter().find(|site| site.port == port).cloned();
    match site {
        Some(_) if !is_from_here(&request) => {
            say(
                stream,
                "403 Forbidden",
                "Only pages of this machine ask here.",
            )
            .await
        }
        Some(site) => site.answer(inner, stream, &request).await,
        None => {
            let tunnel = inner.tunnel(port).await?;
            relay(stream, tunnel, First::Request(request, sent), true).await
        }
    }
}

/// The browser speaks to the program from here on: a websocket, which is a request
/// of its own, or TLS. `sent` came already.
async fn connect(
    inner: &Inner,
    stream: &mut TcpStream,
    port: u16,
    sent: Vec<u8>,
) -> io::Result<()> {
    let mut tunnel = inner.tunnel(port).await?;
    if let Err(refusal) = tunnel.opened().await {
        return say(stream, "502 Bad Gateway", &refusal.message).await;
    }
    stream
        .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
        .await?;
    match First::read(stream, sent).await? {
        Some(first) => relay(stream, tunnel, first, true).await,
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_password_is_needed_and_not_shown() {
        let proxy = DoorProxy {
            port: 1,
            realm: secret(),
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
