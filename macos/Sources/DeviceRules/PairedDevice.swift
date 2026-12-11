import Foundation

/// A device paired with the hub on this Mac, as `mphd devices` lists it.
public struct PairedDevice: Identifiable, Equatable, Sendable {
    public let name: String
    /// May send prompts and keys; otherwise it can only watch.
    public let control: Bool
    /// When it last connected or left; `nil` when it never connected.
    public let lastSeen: Date?

    public var id: String { name }

    public init(name: String, control: Bool, lastSeen: Date?) {
        self.name = name
        self.control = control
        self.lastSeen = lastSeen
    }

    /// A bot reaches the hub as a device of its own, which goes with the
    /// bot and is not the user's to rename or revoke.
    public var isBot: Bool { name.hasPrefix("bot:") }
}

/// The devices in what `mphd devices` printed: a line per device with its
/// name, `control` or `read-only`, and when it was last connected, as an
/// ISO 8601 time or `never`.
public func pairedDevices(in output: String) -> [PairedDevice] {
    let times = ISO8601DateFormatter()
    return output.split(whereSeparator: \.isNewline).compactMap { line in
        let fields = line.split(separator: "\t", omittingEmptySubsequences: false)
        guard fields.count >= 2 else { return nil }
        return PairedDevice(
            name: String(fields[0]), control: fields[1] == "control",
            lastSeen: fields.count > 2 ? times.date(from: String(fields[2])) : nil)
    }
}

/// Why `name` cannot be a device's new name, or `nil` when it can. `taken`
/// holds the names of the other devices.
public func deviceNameProblem(_ name: String, taken: Set<String>) -> String? {
    if name.isEmpty { return "Give the device a name" }
    if name.hasPrefix("-") { return "A device's name cannot start with “-”" }
    if name.hasPrefix("bot:") { return "Names starting with “bot:” are for bots" }
    if taken.contains(name) { return "Another device is called “\(name)”" }
    return nil
}

/// When a device was last connected, as its row says it: "Last seen 5
/// minutes ago".
public func lastSeenText(_ date: Date?, now: Date) -> String {
    guard let date else { return "Never connected" }
    if now.timeIntervalSince(date) < 60 { return "Last seen just now" }
    let relative = RelativeDateTimeFormatter()
    relative.locale = Locale(identifier: "en_US_POSIX")
    relative.unitsStyle = .full
    return "Last seen \(relative.localizedString(for: date, relativeTo: now))"
}
