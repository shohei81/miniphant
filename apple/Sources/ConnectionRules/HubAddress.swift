import Foundation

/// What a `host:port` hub address, as a pairing link holds it, says about
/// where the hub is.
public enum HubAddress {
    /// Whether the address names this machine itself.
    public static func isLoopback(_ address: String) -> Bool {
        let host = self.host(of: address)
        if host.lowercased() == "localhost" { return true }

        var v4 = in_addr()
        if inet_pton(AF_INET, host, &v4) == 1 {
            // 127.0.0.0/8; the address is in network byte order.
            return UInt32(bigEndian: v4.s_addr) >> 24 == 127
        }
        var v6 = in6_addr()
        if inet_pton(AF_INET6, host, &v6) == 1 {
            var loopback = in6addr_loopback
            return memcmp(&v6, &loopback, MemoryLayout<in6_addr>.size) == 0
        }
        return false
    }

    /// Whether the address may be on the local network: a private or
    /// link-local IP, or a name, which can resolve to one. On a phone the
    /// local-network permission decides whether such an address answers.
    public static func mayBeLocal(_ address: String) -> Bool {
        let host = self.host(of: address).lowercased()
        guard !host.isEmpty else { return false }
        var v6 = in6_addr()
        if inet_pton(AF_INET6, host, &v6) == 1 {
            // fe80::/10 link-local, fc00::/7 unique local.
            let first = v6.__u6_addr.__u6_addr8.0
            let second = v6.__u6_addr.__u6_addr8.1
            return (first == 0xFE && second & 0xC0 == 0x80) || first & 0xFE == 0xFC
        }
        var v4 = in_addr()
        guard inet_pton(AF_INET, host, &v4) == 1 else { return true }
        let ip = UInt32(bigEndian: v4.s_addr)
        let (a, b) = (ip >> 24, (ip >> 16) & 0xFF)
        return a == 10 || (a == 172 && (16...31).contains(b)) || (a == 192 && b == 168)
            || (a == 169 && b == 254)
    }

    /// The host of `host:port`, without the brackets of an IPv6 address.
    static func host(of address: String) -> String {
        var host = address
        if host.hasPrefix("["), let close = host.firstIndex(of: "]") {
            return String(host[host.index(after: host.startIndex)..<close])
        }
        // A bare IPv6 address has colons of its own and no port.
        if host.filter({ $0 == ":" }).count == 1, let colon = host.lastIndex(of: ":") {
            host = String(host[..<colon])
        }
        return host
    }
}
