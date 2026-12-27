import AppKit

/// What this Mac's own network says.
enum LocalNetwork {
    /// Opens Privacy & Security in System Settings, where the user allows apps
    /// the local network. That page has no address of its own: on macOS 26 and
    /// 27 this one leads to the list it is in.
    @MainActor static func openSettings() {
        NSWorkspace.shared.open(
            URL(
                string:
                    "x-apple.systempreferences:com.apple.preference.security?Privacy_LocalNetwork")!
        )
    }

    /// Whether a TCP connection to `host:port` is accepted within a second.
    /// On this Mac's own addresses the answer is immediate either way.
    static func answers(_ address: String) async -> Bool {
        await withCheckedContinuation { continuation in
            DispatchQueue.global(qos: .userInitiated).async {
                continuation.resume(returning: connects(address))
            }
        }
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
