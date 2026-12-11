import Foundation

/// What this Mac's own network says: whether something answers at an
/// address, and whether the Mac is on a tailnet.
enum LocalNetwork {
    /// Whether a TCP connection to `host:port` is accepted within a second.
    /// On this Mac's own addresses the answer is immediate either way.
    static func answers(_ address: String) async -> Bool {
        await withCheckedContinuation { continuation in
            DispatchQueue.global(qos: .userInitiated).async {
                continuation.resume(returning: connects(address))
            }
        }
    }

    /// This Mac's address on its tailnet, if Tailscale is on: Tailscale
    /// gives every device one from 100.64.0.0/10, on a tunnel interface.
    static var tailscaleAddress: String? {
        var list: UnsafeMutablePointer<ifaddrs>?
        guard getifaddrs(&list) == 0 else { return nil }
        defer { freeifaddrs(list) }
        var next = list
        while let interface = next {
            defer { next = interface.pointee.ifa_next }
            guard let address = interface.pointee.ifa_addr,
                address.pointee.sa_family == sa_family_t(AF_INET),
                interface.pointee.ifa_flags & UInt32(IFF_UP) != 0
            else { continue }
            let v4 = address.withMemoryRebound(to: sockaddr_in.self, capacity: 1) {
                $0.pointee.sin_addr
            }
            // The first ten bits of 100.64.0.0.
            let bits = UInt32(bigEndian: v4.s_addr)
            guard bits >> 22 == 100 << 2 | 1 else { continue }
            return (0..<4).map { String(bits >> (24 - 8 * $0) & 0xff) }.joined(separator: ".")
        }
        return nil
    }

    private static func connects(_ address: String) -> Bool {
        guard let colon = address.lastIndex(of: ":") else { return false }
        let host = address[..<colon].trimmingCharacters(in: CharacterSet(charactersIn: "[]"))
        let port = String(address[address.index(after: colon)...])
        var hints = addrinfo()
        hints.ai_socktype = SOCK_STREAM
        hints.ai_flags = AI_NUMERICHOST | AI_NUMERICSERV
        var found: UnsafeMutablePointer<addrinfo>?
        guard getaddrinfo(host, port, &hints, &found) == 0, let info = found else { return false }
        defer { freeaddrinfo(found) }
        let socket = Darwin.socket(info.pointee.ai_family, SOCK_STREAM, 0)
        guard socket >= 0 else { return false }
        defer { close(socket) }
        // Without blocking, so an address nothing routes to costs a second
        // and not the system's connect timeout.
        _ = fcntl(socket, F_SETFL, fcntl(socket, F_GETFL) | O_NONBLOCK)
        if connect(socket, info.pointee.ai_addr, info.pointee.ai_addrlen) == 0 { return true }
        guard errno == EINPROGRESS else { return false }
        var waiting = pollfd(fd: socket, events: Int16(POLLOUT), revents: 0)
        guard poll(&waiting, 1, 1000) == 1 else { return false }
        var failure: Int32 = 0
        var size = socklen_t(MemoryLayout<Int32>.size)
        return getsockopt(socket, SOL_SOCKET, SO_ERROR, &failure, &size) == 0 && failure == 0
    }
}
