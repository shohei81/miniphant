//! Whose program is at the other end of a connection on this device's loopback.
//! On a computer several users may be at work, and the way to another machine is
//! for one of them.

use std::io;
use std::net::SocketAddr;

use tokio::net::TcpStream;

/// Whether it is one of this user. Phones have one user, and ask nobody.
pub(super) async fn is_own(stream: &TcpStream) -> io::Result<bool> {
    let (at, from) = (stream.local_addr()?, stream.peer_addr()?);
    // The system lists every connection there is, which takes a moment.
    let own = tokio::task::spawn_blocking(move || system::is_own(from, at));
    own.await.map_err(io::Error::other)
}

#[cfg(target_os = "macos")]
mod system {
    use super::*;
    use std::net::IpAddr;
    use std::ptr::null_mut;

    /// Where what is said here is in `struct xtcpcb64` of `<netinet/tcp_var.h>`,
    /// each of which begins with its length: the ports, which IP it speaks, the
    /// addresses and whose it is. The first and the last thing in the list is a
    /// shorter `struct xinpgen`.
    const FAR_PORT: usize = 20;
    const NEAR_PORT: usize = 22;
    const VERSION: usize = 96;
    const FAR: usize = 100;
    const NEAR: usize = 116;
    const USER: usize = 252;
    const LONGEST_END: usize = 24;
    const IPV4: u8 = 1;

    /// Whether this user has the end at `near` of the connection to `far`.
    pub(super) fn is_own(near: SocketAddr, far: SocketAddr) -> bool {
        // SAFETY: only asks for a number.
        let user = unsafe { libc::getuid() };
        let list = list();
        let mut rest = list.as_slice();
        while let Some(size) = number(rest, 0) {
            let size = size as usize;
            let Some(one) = rest.get(..size).filter(|_| size > 0) else {
                return false;
            };
            rest = &rest[size..];
            if size > LONGEST_END
                && address(one, NEAR, NEAR_PORT) == Some(near)
                && address(one, FAR, FAR_PORT) == Some(far)
            {
                return number(one, USER) == Some(user);
            }
        }
        false
    }

    fn number(bytes: &[u8], at: usize) -> Option<u32> {
        let four = bytes.get(at..at + 4)?.try_into().ok()?;
        Some(u32::from_ne_bytes(four))
    }

    fn address(one: &[u8], at: usize, port: usize) -> Option<SocketAddr> {
        let port = u16::from_be_bytes(one.get(port..port + 2)?.try_into().ok()?);
        let bytes: [u8; 16] = one.get(at..at + 16)?.try_into().ok()?;
        let ip = if one.get(VERSION)? & IPV4 != 0 {
            let [.., a, b, c, d] = bytes;
            IpAddr::from([a, b, c, d])
        } else {
            IpAddr::from(bytes)
        };
        Some(SocketAddr::new(ip.to_canonical(), port))
    }

    /// Every TCP connection of the computer; nothing when the system does not tell.
    fn list() -> Vec<u8> {
        let fill = |into: *mut libc::c_void, size: &mut usize| {
            let name = c"net.inet.tcp.pcblist64".as_ptr();
            // SAFETY: the buffer is none or as large as `size` says, which then
            // says how much of it was filled.
            unsafe { libc::sysctlbyname(name, into, size, null_mut(), 0) == 0 }
        };
        let mut size = 0;
        if !fill(null_mut(), &mut size) {
            return Vec::new();
        }
        // Some may come in between.
        size += size / 4;
        let mut list = vec![0; size];
        if !fill(list.as_mut_ptr().cast(), &mut size) {
            return Vec::new();
        }
        list.truncate(size);
        list
    }
}

#[cfg(target_os = "linux")]
mod system {
    use super::*;
    use std::fs;

    /// Whether this user has the end at `near` of the connection to `far`.
    pub(super) fn is_own(near: SocketAddr, far: SocketAddr) -> bool {
        // SAFETY: only asks for a number.
        let user = unsafe { libc::getuid() };
        // A program that speaks both has its IPv4 connections in the other list.
        let mut tables = [
            ("/proc/net/tcp6", "0000000000000000FFFF0000"),
            ("/proc/net/tcp", ""),
        ];
        if near.is_ipv4() {
            tables.reverse();
        }
        tables.iter().any(|(table, mapped)| {
            let mapped = if near.is_ipv4() { mapped } else { "" };
            let ends = format!("{mapped}{} {mapped}{}", named(near), named(far));
            let table = fs::read_to_string(table).unwrap_or_default();
            let line = table.lines().find(|line| {
                let ends_at = line.split_once(": ").map(|(_, rest)| rest);
                ends_at.is_some_and(|rest| rest.starts_with(&ends))
            });
            line.is_some_and(|line| {
                let mut fields = line.split_whitespace().skip(7);
                let (its, _, socket) = (fields.next(), fields.next(), fields.next());
                // One that was closed already is nobody's, and says root.
                its.and_then(|its| its.parse().ok()) == Some(user) && socket != Some("0")
            })
        })
    }

    /// As the list has it: in words of four bytes, each as the processor has it.
    fn named(at: SocketAddr) -> String {
        let bytes = match at {
            SocketAddr::V4(at) => at.ip().octets().to_vec(),
            SocketAddr::V6(at) => at.ip().octets().to_vec(),
        };
        let words = bytes.as_chunks::<4>().0.iter();
        let words: String = words
            .map(|word| format!("{:08X}", u32::from_ne_bytes(*word)))
            .collect();
        format!("{words}:{:04X}", at.port())
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod system {
    use super::*;

    pub(super) fn is_own(_: SocketAddr, _: SocketAddr) -> bool {
        true
    }
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod tests {
    use std::net::Ipv6Addr;

    use tokio::net::TcpListener;

    use super::*;

    #[tokio::test]
    async fn a_connection_is_known_by_both_its_ends() {
        for at in ["127.0.0.1:0", "[::1]:0"] {
            let Ok(listener) = TcpListener::bind(at).await else {
                continue;
            };
            let at = listener.local_addr().unwrap();
            let near = TcpStream::connect(at).await.unwrap();
            let (far, _) = listener.accept().await.unwrap();
            assert!(is_own(&far).await.unwrap(), "{at}");
            // Nobody has such a one.
            let mut other = near.local_addr().unwrap();
            other.set_port(1);
            assert!(!system::is_own(other, at), "{at}");
            assert!(!system::is_own(near.local_addr().unwrap(), other), "{at}");
        }
    }

    #[tokio::test]
    async fn a_program_that_speaks_both_is_known_too() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let mapped = Ipv6Addr::new(0, 0, 0, 0, 0, 0xffff, 0x7f00, 1);
        let Ok(_near) = TcpStream::connect((mapped, port)).await else {
            return;
        };
        let (far, _) = listener.accept().await.unwrap();
        assert!(is_own(&far).await.unwrap());
    }
}
