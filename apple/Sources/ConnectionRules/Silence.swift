import Foundation

/// A network by one of its addresses and how many bits of that all of them
/// share.
public struct Net: Equatable, Sendable {
    public let address: String
    public let bits: Int

    public init(address: String, bits: Int) {
        self.address = address
        self.bits = bits
    }

    public func holds(_ other: String) -> Bool {
        guard let here = numbers(address), let there = numbers(other), here.count == there.count
        else { return false }
        return (0..<bits).allSatisfy { bit in
            let differs = here[bit / 8] ^ there[bit / 8]
            return differs & (0x80 >> (bit % 8)) == 0
        }
    }
}

/// The address in numbers; `nil` for a name, which is not looked up.
private func numbers(_ address: String) -> [UInt8]? {
    var (four, six) = (in_addr(), in6_addr())
    if inet_pton(AF_INET, address, &four) == 1 { return withUnsafeBytes(of: four, Array.init) }
    if inet_pton(AF_INET6, address, &six) == 1 { return withUnsafeBytes(of: six, Array.init) }
    return nil
}

/// Whether Tailscale gave the address.
public func isTailscales(_ address: String) -> Bool {
    Net(address: "100.64.0.0", bits: 10).holds(address)
}

/// Where this phone is, as far as it matters for the way to a machine.
public struct Place: Equatable, Sendable {
    /// It has a network at all.
    public var online: Bool
    /// Tailscale is on here.
    public var tailscale: Bool
    /// The Wi-Fi or wired networks it is on.
    public var networks: [Net]

    public init(online: Bool = true, tailscale: Bool = false, networks: [Net] = []) {
        self.online = online
        self.tailscale = tailscale
        self.networks = networks
    }

    /// As the system lists its networks now. `online` is what it says itself,
    /// which a VPN makes true in airplane mode, too.
    public static func now(online: Bool) -> Place {
        var place = Place(online: false)
        var first: UnsafeMutablePointer<ifaddrs>?
        guard getifaddrs(&first) == 0 else { return place }
        defer { freeifaddrs(first) }
        for one in sequence(first: first, next: { $0?.pointee.ifa_next }) {
            guard let one = one?.pointee, one.ifa_flags & UInt32(IFF_UP) != 0,
                let at = one.ifa_addr
            else { continue }
            let name = String(cString: one.ifa_name)
            if name.hasPrefix("en") || name.hasPrefix("pdp_ip"), leadsOut(at) {
                place.online = online
            }
            guard at.pointee.sa_family == UInt8(AF_INET), let mask = one.ifa_netmask
            else { continue }
            let address = at.withMemoryRebound(to: sockaddr_in.self, capacity: 1) {
                String(cString: inet_ntoa($0.pointee.sin_addr))
            }
            let bits = mask.withMemoryRebound(to: sockaddr_in.self, capacity: 1) {
                $0.pointee.sin_addr.s_addr.nonzeroBitCount
            }
            if name.hasPrefix("utun") {
                place.tailscale = place.tailscale || isTailscales(address)
            } else if name.hasPrefix("en") {
                place.networks.append(Net(address: address, bits: bits))
            }
        }
        return place
    }
}

/// Whether the address is more than the one a network card gives itself.
private func leadsOut(_ address: UnsafeMutablePointer<sockaddr>) -> Bool {
    switch Int32(address.pointee.sa_family) {
    case AF_INET: true
    case AF_INET6:
        address.withMemoryRebound(to: sockaddr_in6.self, capacity: 1) {
            let first = withUnsafeBytes(of: $0.pointee.sin6_addr) { ($0[0], $0[1]) }
            return !(first.0 == 0xfe && first.1 & 0xc0 == 0x80)
        }
    default: false
    }
}

/// Why a machine does not answer, as far as this phone can tell.
public enum Silence: Equatable, Sendable {
    /// The phone has no network.
    case offline
    /// The way is there: the machine sleeps, is off, or its hub does not run.
    case asleep
    /// The machine is reached from anywhere, once Tailscale is on here.
    case tailscaleOff
    /// The machine is reached on its own network only, and the phone is
    /// elsewhere.
    case homeOnly

    /// For the machine with these addresses, as its login names them.
    public init(addresses: [String], from place: Place) {
        let local = addresses.filter { numbers($0) != nil && !isTailscales($0) }
        self =
            if !place.online {
                .offline
            } else if local.contains(where: { at in place.networks.contains { $0.holds(at) } }) {
                .asleep
            } else if addresses.contains(where: isTailscales) {
                place.tailscale ? .asleep : .tailscaleOff
            } else if local.isEmpty {
                // It has only a name, which says nothing of where it is.
                .asleep
            } else {
                .homeOnly
            }
    }
}
