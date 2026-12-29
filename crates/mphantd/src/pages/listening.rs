//! Who of this user's processes listens on ports that loopback leads to.

pub(super) use system::all;

#[cfg(target_os = "macos")]
mod system {
    use std::ffi::{c_int, c_void};
    use std::net::{IpAddr, Ipv6Addr};
    use std::ptr::null_mut;

    /// `PROC_UID_ONLY` and `PROC_PIDFDSOCKETINFO` of `<sys/proc_info.h>`.
    const OF_USER: u32 = 4;
    const SOCKET: c_int = 3;
    /// `struct socket_fdinfo`: how long it is, and where in it is the kind of the
    /// socket, its port, which IP it speaks, its address and its state.
    const SIZE: usize = 792;
    const KIND: usize = 256;
    const PORT: usize = 268;
    const VERSION: usize = 288;
    const ADDRESS: usize = 312;
    const STATE: usize = 344;
    /// `SOCKINFO_TCP`, `TSI_S_LISTEN` and `INI_IPV4`.
    const TCP: u32 = 2;
    const LISTENS: u32 = 1;
    const IPV4: u8 = 1;

    /// Each process that listens, with its ports.
    pub(crate) fn all() -> Vec<(u32, Vec<u16>)> {
        let mut found: Vec<_> = processes()
            .into_iter()
            .map(|pid| (pid as u32, ports(pid)))
            .collect();
        found.retain(|(_, ports)| !ports.is_empty());
        found
    }

    fn processes() -> Vec<libc::pid_t> {
        // SAFETY: only asks for a number.
        let user = unsafe { libc::getuid() };
        // SAFETY: as `list` calls it, with a buffer as large as said or none.
        list(|into, size| unsafe { libc::proc_listpids(OF_USER, user, into, size) })
    }

    fn ports(pid: libc::pid_t) -> Vec<u16> {
        // SAFETY: as above.
        let open: Vec<libc::proc_fdinfo> = list(|into, size| unsafe {
            libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, into, size)
        });
        let sockets = open
            .iter()
            .filter(|open| open.proc_fdtype == libc::PROX_FDTYPE_SOCKET as u32);
        let mut ports: Vec<u16> = sockets.filter_map(|open| port(pid, open.proc_fd)).collect();
        ports.sort_unstable();
        ports.dedup();
        ports
    }

    /// The port of a socket that listens where loopback leads to.
    fn port(pid: libc::pid_t, socket: i32) -> Option<u16> {
        let mut about = [0u8; SIZE];
        // SAFETY: the buffer is as large as said.
        let read = unsafe {
            let into = about.as_mut_ptr().cast();
            libc::proc_pidfdinfo(pid, socket, SOCKET, into, SIZE as c_int)
        };
        let number = |at: usize| u32::from_ne_bytes(about[at..at + 4].try_into().expect("four"));
        if read != SIZE as c_int || number(KIND) != TCP || number(STATE) != LISTENS {
            return None;
        }
        let address: [u8; 16] = about[ADDRESS..ADDRESS + 16].try_into().expect("sixteen");
        let address = if about[VERSION] & IPV4 != 0 {
            let [.., a, b, c, d] = address;
            IpAddr::from([a, b, c, d])
        } else {
            IpAddr::V6(Ipv6Addr::from(address)).to_canonical()
        };
        // As the network has it, in the first two bytes.
        let port = u16::from_be_bytes([about[PORT], about[PORT + 1]]);
        (address.is_loopback() || address.is_unspecified()).then_some(port)
    }

    /// What `fill` writes, which without a buffer says how large one has to be.
    fn list<T>(fill: impl Fn(*mut c_void, c_int) -> c_int) -> Vec<T> {
        let count = |bytes: c_int| usize::try_from(bytes).unwrap_or(0) / size_of::<T>();
        // Some may come in between.
        let mut list = Vec::<T>::with_capacity(count(fill(null_mut(), 0)) + 16);
        let size = (list.capacity() * size_of::<T>()) as c_int;
        let filled = count(fill(list.as_mut_ptr().cast(), size));
        // SAFETY: the system says how much of the buffer it filled, with the
        // plain integers `T` is made of.
        unsafe { list.set_len(filled.min(list.capacity())) };
        list
    }
}

#[cfg(target_os = "linux")]
mod system {
    use std::collections::HashMap;
    use std::fs;
    use std::net::{IpAddr, Ipv6Addr};
    use std::os::unix::fs::MetadataExt;

    use crate::agents;

    /// Each process that listens, with its ports.
    pub(crate) fn all() -> Vec<(u32, Vec<u16>)> {
        // SAFETY: only asks for a number.
        let user = unsafe { libc::getuid() };
        let mut sockets = HashMap::new();
        for table in ["/proc/net/tcp", "/proc/net/tcp6"] {
            let table = fs::read_to_string(table).unwrap_or_default();
            let lines = table.lines().skip(1);
            sockets.extend(lines.filter_map(|line| listens(line, user)));
        }
        if sockets.is_empty() {
            return Vec::new();
        }
        let processes = fs::read_dir("/proc").into_iter().flatten().flatten();
        let own = processes.filter(|one| one.metadata().is_ok_and(|about| about.uid() == user));
        let pids = own.filter_map(|one| one.file_name().to_str()?.parse::<u32>().ok());
        let found = pids.filter_map(|pid| {
            let open = agents::open_files(pid).into_iter();
            let mut ports: Vec<u16> = open
                .filter_map(|open| {
                    let socket = open.to_str()?.strip_prefix("socket:[")?;
                    sockets.get(socket.strip_suffix(']')?).copied()
                })
                .collect();
            ports.sort_unstable();
            ports.dedup();
            (!ports.is_empty()).then_some((pid, ports))
        });
        found.collect()
    }

    /// The number of the socket in a line of the table and its port, if it is
    /// the user's and listens where loopback leads to.
    pub(super) fn listens(line: &str, user: u32) -> Option<(String, u16)> {
        let mut fields = line.split_whitespace().skip(1);
        let (address, port) = fields.next()?.split_once(':')?;
        let state = fields.nth(1)?;
        let its = fields.nth(3)?;
        let socket = fields.nth(1)?;
        // `TCP_LISTEN`
        if state != "0A" || its.parse() != Ok(user) {
            return None;
        }
        // In words of four bytes, each as the processor has it.
        let words = address.as_bytes().chunks(8).map(|word| {
            let word = std::str::from_utf8(word).ok()?;
            Some(u32::from_str_radix(word, 16).ok()?.to_ne_bytes())
        });
        let words: Vec<[u8; 4]> = words.collect::<Option<_>>()?;
        let address = match *words {
            [word] => IpAddr::from(word),
            _ => {
                let bytes: [u8; 16] = words.as_flattened().try_into().ok()?;
                IpAddr::V6(Ipv6Addr::from(bytes)).to_canonical()
            }
        };
        let port = u16::from_str_radix(port, 16).ok()?;
        (address.is_loopback() || address.is_unspecified()).then(|| (socket.to_owned(), port))
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    #[test]
    fn a_port_is_found_with_the_process_that_listens_there() {
        let taken: Vec<_> = ["127.0.0.1:0", "0.0.0.0:0", "[::1]:0", "[::]:0"]
            .iter()
            .filter_map(|at| TcpListener::bind(at).ok())
            .collect();
        assert!(taken.len() >= 2);
        let all = super::all();
        let own = all.iter().find(|(pid, _)| *pid == std::process::id());
        let (_, ports) = own.expect("this process listens");
        for one in &taken {
            let port = one.local_addr().unwrap().port();
            assert!(ports.contains(&port), "{port} in {ports:?}");
        }
        drop(taken);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn only_what_listens_on_loopback_counts() {
        let line = |address: &str, state: &str, user: u32| {
            format!(
                "   0: {address} 00000000:0000 {state} 00000000:00000000 00:00000000 00000000  {user}        0 4711 1 0000000000000000 100 0 0 10 0"
            )
        };
        let found = Some(("4711".to_owned(), 5173));
        let listens = |line: String| super::system::listens(&line, 1000);
        assert_eq!(listens(line("0100007F:1435", "0A", 1000)), found);
        assert_eq!(listens(line("00000000:1435", "0A", 1000)), found);
        let v6 = "00000000000000000000000001000000:1435";
        assert_eq!(listens(line(v6, "0A", 1000)), found);
        assert_eq!(listens(line("0101A8C0:1435", "0A", 1000)), None);
        assert_eq!(listens(line("0100007F:1435", "01", 1000)), None);
        assert_eq!(listens(line("0100007F:1435", "0A", 0)), None);
    }
}
